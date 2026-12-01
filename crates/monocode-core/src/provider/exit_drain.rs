//! Ending a turn when the provider process exits.
//!
//! A turn normally ends when the provider's stdout reaches EOF. On Windows a
//! process the agent started (a dev server, a detached app) inherits the pipe
//! handles, so EOF may never arrive after the provider is gone. The turn
//! therefore also watches the direct child: once it has exited and no frame
//! has arrived for [`EXIT_DRAIN`], the turn ends. Frames that keep arriving
//! (a launcher that exits while the real agent streams on) reset the wait.

use std::process::{Child, ExitStatus};
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use super::Kind;

/// How long output may keep arriving after the provider process exits.
pub(super) const EXIT_DRAIN: Duration = Duration::from_secs(2);
/// How often the turn asks whether the provider process has exited.
const EXIT_POLL: Duration = Duration::from_millis(250);
/// How much of the stderr tail an exit error shows.
const SHOWN_STDERR: usize = 2000;
/// How many queued lines one look-ahead for a protocol frame may skip.
const SKIP_LIMIT: usize = 256;

pub(super) struct ExitDrain {
    exited: Option<(Instant, Option<i32>)>,
    last_frame: Instant,
    last_poll: Option<Instant>,
}

impl ExitDrain {
    pub(super) fn new(now: Instant) -> Self {
        Self {
            exited: None,
            last_frame: now,
            last_poll: None,
        }
    }

    /// Checks the child at most every [`EXIT_POLL`]. Returns its status the
    /// first time it is seen to have exited.
    pub(super) fn poll(&mut self, child: &mut Child, now: Instant) -> Option<ExitStatus> {
        if self.exited.is_some()
            || self
                .last_poll
                .is_some_and(|at| now.duration_since(at) < EXIT_POLL)
        {
            return None;
        }
        self.last_poll = Some(now);
        let status = child.try_wait().ok().flatten()?;
        self.exited(now, status.code());
        Some(status)
    }

    pub(super) fn exited(&mut self, now: Instant, code: Option<i32>) {
        self.exited.get_or_insert((now, code));
    }

    /// A protocol frame arrived. Lines that are not JSON (a dev server
    /// logging to the inherited stdout) must not call this, or the turn
    /// would wait for as long as that process keeps printing.
    pub(super) fn frame(&mut self, now: Instant) {
        self.last_frame = now;
    }

    /// The exit code, once the child has exited and output has stopped for
    /// [`EXIT_DRAIN`].
    pub(super) fn expired(&self, now: Instant) -> Option<Option<i32>> {
        let (at, code) = self.exited?;
        (now.saturating_duration_since(at.max(self.last_frame)) >= EXIT_DRAIN).then_some(code)
    }
}

/// Whether a stdout line is meant as a protocol frame. Other lines (startup
/// banners, a dev server logging to the inherited pipe) are ignored.
pub(super) fn looks_like_json(line: &[u8]) -> bool {
    line.iter()
        .copied()
        .find(|b| !b.is_ascii_whitespace())
        .is_some_and(|b| b == b'{')
}

/// After the drain has expired: the first protocol frame already queued,
/// skipping at most [`SKIP_LIMIT`] ignored lines. `None` ends the turn.
///
/// Ending wins over completeness here: a frame that is behind more than
/// [`SKIP_LIMIT`] ignored lines, or still in the OS pipe because the reader
/// has not queued it yet, is dropped and the turn ends with the exit error.
/// That needs an exited provider and more than [`SKIP_LIMIT`] ignored lines
/// ahead of the frame: either a process kept printing until a frame came
/// after [`EXIT_DRAIN`], or the consumer (`emit`) blocked past the deadline
/// while that many lines and the frame were already queued.
pub(super) fn next_frame(rx: &Receiver<Result<Vec<u8>, String>>) -> Option<Vec<u8>> {
    for _ in 0..SKIP_LIMIT {
        match rx.try_recv() {
            Ok(Ok(line)) if looks_like_json(&line) => return Some(line),
            Ok(Ok(_)) => {}
            Ok(Err(_)) | Err(_) => return None,
        }
    }
    None
}

/// The error for a provider that exited before the turn finished.
pub(super) fn exit_message(kind: Kind, code: Option<i32>, stderr: &[u8]) -> String {
    let mut message = match code {
        Some(code) => format!(
            "{} exited before finishing the reply (exit code {code}).",
            kind.label()
        ),
        None => format!("{} exited before finishing the reply.", kind.label()),
    };
    let stderr = String::from_utf8_lossy(stderr);
    let stderr = stderr.trim();
    if !stderr.is_empty() {
        let mut start = stderr.len().saturating_sub(SHOWN_STDERR);
        while !stderr.is_char_boundary(start) {
            start += 1;
        }
        message.push_str("\n\n");
        message.push_str(stderr[start..].trim_start());
    }
    message
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_turn_waits_for_output_to_stop_after_the_provider_exits() {
        let start = Instant::now();
        let mut drain = ExitDrain::new(start);
        assert_eq!(drain.expired(start + Duration::from_secs(60)), None);

        let exit = start + Duration::from_secs(1);
        drain.exited(exit, Some(3));
        assert_eq!(
            drain.expired(exit + EXIT_DRAIN - Duration::from_millis(1)),
            None
        );
        assert_eq!(drain.expired(exit + EXIT_DRAIN), Some(Some(3)));

        // A launcher exited while its agent keeps writing: each frame restarts the wait.
        let frame = exit + Duration::from_millis(1500);
        drain.frame(frame);
        assert_eq!(drain.expired(exit + EXIT_DRAIN), None);
        assert_eq!(drain.expired(frame + EXIT_DRAIN), Some(Some(3)));
    }

    #[test]
    fn frames_before_the_exit_do_not_shorten_the_drain() {
        let start = Instant::now();
        let mut drain = ExitDrain::new(start);
        drain.frame(start);
        let exit = start + Duration::from_secs(10);
        drain.exited(exit, None);
        assert_eq!(drain.expired(exit + Duration::from_secs(1)), None);
        assert_eq!(drain.expired(exit + EXIT_DRAIN), Some(None));
        // The first exit seen is kept.
        drain.exited(exit + Duration::from_secs(5), Some(1));
        assert_eq!(drain.expired(exit + EXIT_DRAIN), Some(None));
    }

    #[test]
    fn the_look_ahead_finds_a_queued_frame_behind_ignored_output() {
        let (tx, rx) = std::sync::mpsc::channel();
        assert_eq!(next_frame(&rx), None);
        tx.send(Ok(b"server listening on :3000".to_vec())).unwrap();
        tx.send(Ok(b"  {\"type\":\"result\"}".to_vec())).unwrap();
        tx.send(Ok(b"{\"type\":\"later\"}".to_vec())).unwrap();
        assert_eq!(next_frame(&rx), Some(b"  {\"type\":\"result\"}".to_vec()));

        // Endless ignored output: the look-ahead gives up instead of spinning,
        // and a frame behind more than SKIP_LIMIT ignored lines is dropped.
        let (tx, rx) = std::sync::mpsc::channel();
        for _ in 0..SKIP_LIMIT {
            tx.send(Ok(b"log".to_vec())).unwrap();
        }
        tx.send(Ok(b"{}".to_vec())).unwrap();
        assert_eq!(next_frame(&rx), None);
        assert!(!looks_like_json(
            b"  
"
        ));
    }

    #[test]
    fn the_exit_message_names_the_agent_code_and_the_end_of_stderr() {
        assert_eq!(
            exit_message(Kind::Claude, Some(3), b"  \n"),
            "Claude Code exited before finishing the reply (exit code 3)."
        );
        assert_eq!(
            exit_message(Kind::Codex, None, b"fatal: boom\n"),
            "Codex exited before finishing the reply.\n\nfatal: boom"
        );
        let long = format!("{}é{}", "a".repeat(10), "b".repeat(SHOWN_STDERR));
        let message = exit_message(Kind::Codex, None, long.as_bytes());
        assert!(message.ends_with(&"b".repeat(SHOWN_STDERR)));
        assert!(!message.contains('a'));
    }
}

#[cfg(all(test, any(unix, windows)))]
mod process_tests {
    use super::*;
    use crate::provider::{run, Event, Request};
    use std::path::{Path, PathBuf};
    use std::sync::atomic::AtomicBool;
    use std::sync::Arc;

    fn python_fixture(dir: &Path, name: &str, script: &str) -> PathBuf {
        let source = dir.join(format!("{name}.py"));
        // Unix runs the file directly, so it needs the interpreter line.
        std::fs::write(&source, format!("#!/usr/bin/env python3\n{script}")).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&source, std::fs::Permissions::from_mode(0o700)).unwrap();
            source
        }
        #[cfg(windows)]
        {
            let wrapper = dir.join(format!("{name}.cmd"));
            std::fs::write(&wrapper, format!("@python -u \"%~dp0{name}.py\"\r\n")).unwrap();
            wrapper
        }
    }

    /// Ends the process whose pid the fixture wrote, even when an assertion fails.
    struct KillPidFile(PathBuf);
    impl Drop for KillPidFile {
        fn drop(&mut self) {
            let Ok(pid) = std::fs::read_to_string(&self.0) else {
                return;
            };
            let pid = pid.trim();
            #[cfg(windows)]
            let _ = std::process::Command::new("taskkill")
                .args(["/PID", pid, "/T", "/F"])
                .output();
            #[cfg(unix)]
            let _ = std::process::Command::new("kill")
                .args(["-9", pid])
                .output();
        }
    }

    /// Shared by both fixtures: answers `initialize` and streams Claude frames.
    const CLAUDE: &str = r#"
import json, os, subprocess, sys, time
def send(value):
    sys.stdout.write(json.dumps(value) + "\n")
    sys.stdout.flush()
def text(id, value):
    send({'type': 'assistant', 'parent_tool_use_id': None, 'message': {'id': id, 'content': [{'type': 'text', 'text': value}]}})
"#;

    /// `stall` blocks the consumer on the first text, as a busy viewport does.
    fn claude_turn(
        binary: PathBuf,
        cwd: &Path,
        stall: Option<Duration>,
    ) -> (Result<(), String>, String, Option<Instant>) {
        let mut output = String::new();
        let mut first_text = None;
        let mut settings = crate::agent::Settings::default();
        // The provider gets the GUI search path, which need not include the
        // Python that runs this fixture.
        if let Ok(path) = std::env::var("PATH") {
            settings.environment.insert("PATH".into(), path);
        }
        let result = run(
            Request {
                kind: Kind::Claude,
                binary,
                cwd: cwd.into(),
                prompt: "question".into(),
                provider_id: None,
                model: None,
                settings,
            },
            Arc::new(AtomicBool::new(false)),
            |events| {
                for event in events {
                    if let Event::Text(text) = event {
                        if first_text.is_none() {
                            first_text = Some(Instant::now());
                            if let Some(stall) = stall {
                                std::thread::sleep(stall);
                            }
                        }
                        output.push_str(&text);
                    }
                }
                Ok(())
            },
        );
        (result, output, first_text)
    }

    /// The provider dies mid-turn while a process it started keeps its
    /// stdout open, so EOF never arrives. The turn still ends, with the
    /// output written just before the exit and the end of stderr.
    #[test]
    fn a_provider_that_exits_while_a_grandchild_holds_stdout_ends_the_turn() {
        let dir = tempfile::tempdir().unwrap();
        let pid_file = dir.path().join("holder.pid");
        let _holder = KillPidFile(pid_file.clone());
        let binary = python_fixture(
            dir.path(),
            "provider",
            &format!(
                r#"{CLAUDE}
for line in sys.stdin:
    frame = json.loads(line)
    if frame['type'] == 'control_request' and frame['request']['subtype'] == 'initialize':
        send({{'type': 'control_response', 'response': {{'subtype': 'success', 'request_id': frame['request_id']}}}})
    elif frame['type'] == 'user':
        send({{'type': 'system', 'subtype': 'init', 'session_id': 's'}})
        holder = subprocess.Popen([sys.executable, '-c', 'import time; time.sleep(20)'],
            stdin=subprocess.DEVNULL, stdout=sys.stdout, stderr=sys.stderr)
        open({pid_file:?}, 'w').write(str(holder.pid))
        text('m', 'LAST WORDS')
        sys.stderr.write('fatal: boom\n')
        sys.stderr.flush()
        os._exit(3)
"#
            ),
        );
        let (result, output, first_text) = claude_turn(binary, dir.path(), None);
        let ended = Instant::now();
        assert_eq!(output, "LAST WORDS");
        let error = result.unwrap_err();
        assert!(
            error.starts_with("Claude Code exited before finishing the reply (exit code 3)."),
            "{error}"
        );
        assert!(error.contains("fatal: boom"), "{error}");
        let waited = ended.duration_since(first_text.unwrap());
        assert!(
            waited < EXIT_DRAIN + Duration::from_secs(1),
            "the turn ended {waited:?} after the last output"
        );
    }

    /// A launcher that exits as soon as it has started the real agent must
    /// not end the turn while the agent is still writing.
    #[test]
    fn a_launcher_that_exits_while_its_agent_keeps_streaming_does_not_end_the_turn() {
        let dir = tempfile::tempdir().unwrap();
        let pid_file = dir.path().join("agent.pid");
        let _agent = KillPidFile(pid_file.clone());
        let agent = dir.path().join("agent.py");
        std::fs::write(
            &agent,
            format!(
                r#"{CLAUDE}
send({{'type': 'system', 'subtype': 'init', 'session_id': 's'}})
for part in range(6):
    time.sleep(0.4)
    text('m%d' % part, 'p%d ' % part)
send({{'type': 'result', 'subtype': 'success', 'num_turns': 1}})
"#
            ),
        )
        .unwrap();
        let binary = python_fixture(
            dir.path(),
            "launcher",
            &format!(
                r#"{CLAUDE}
for line in sys.stdin:
    frame = json.loads(line)
    if frame['type'] == 'control_request' and frame['request']['subtype'] == 'initialize':
        send({{'type': 'control_response', 'response': {{'subtype': 'success', 'request_id': frame['request_id']}}}})
    elif frame['type'] == 'user':
        agent = subprocess.Popen([sys.executable, '-u', {agent:?}],
            stdin=subprocess.DEVNULL, stdout=sys.stdout, stderr=sys.stderr)
        open({pid_file:?}, 'w').write(str(agent.pid))
        os._exit(0)
"#
            ),
        );
        let (result, output, _) = claude_turn(binary, dir.path(), None);
        result.unwrap();
        assert_eq!(output, "p0 p1 p2 p3 p4 p5 ");
    }

    /// A process left holding the pipe that prints non-JSON lines without
    /// pause must not keep the exited turn open.
    #[test]
    fn continuous_ignored_output_does_not_keep_an_exited_turn_open() {
        let dir = tempfile::tempdir().unwrap();
        let pid_file = dir.path().join("logger.pid");
        let _logger = KillPidFile(pid_file.clone());
        let binary = python_fixture(
            dir.path(),
            "provider",
            &format!(
                r#"{CLAUDE}
LOGGER = '''
import sys, time
end = time.time() + 10
while time.time() < end:
    sys.stdout.write('dev server: compiled\\n' * 100)
    sys.stdout.flush()
'''
for line in sys.stdin:
    frame = json.loads(line)
    if frame['type'] == 'control_request' and frame['request']['subtype'] == 'initialize':
        send({{'type': 'control_response', 'response': {{'subtype': 'success', 'request_id': frame['request_id']}}}})
    elif frame['type'] == 'user':
        send({{'type': 'system', 'subtype': 'init', 'session_id': 's'}})
        logger = subprocess.Popen([sys.executable, '-c', LOGGER],
            stdin=subprocess.DEVNULL, stdout=sys.stdout, stderr=sys.stderr)
        open({pid_file:?}, 'w').write(str(logger.pid))
        text('m', 'started')
        os._exit(3)
"#
            ),
        );
        let (result, output, first_text) = claude_turn(binary, dir.path(), None);
        let ended = Instant::now();
        assert_eq!(output, "started");
        let error = result.unwrap_err();
        assert!(error.contains("(exit code 3)"), "{error}");
        let waited = ended.duration_since(first_text.unwrap());
        assert!(
            waited < EXIT_DRAIN + Duration::from_secs(1),
            "the turn ended {waited:?} after the last output"
        );
    }

    /// The consumer may block longer than [`EXIT_DRAIN`] after the provider
    /// is gone. Frames that queued meanwhile, the end of the turn among them,
    /// are still handled instead of being dropped as an unfinished reply.
    #[test]
    fn frames_queued_while_the_consumer_is_busy_are_not_lost_after_the_exit() {
        let dir = tempfile::tempdir().unwrap();
        let pid_file = dir.path().join("agent.pid");
        let _agent = KillPidFile(pid_file.clone());
        let agent = dir.path().join("agent.py");
        std::fs::write(
            &agent,
            format!(
                r#"{CLAUDE}
send({{'type': 'system', 'subtype': 'init', 'session_id': 's'}})
time.sleep(0.5)
text('a', 'first ')
time.sleep(0.5)
text('b', 'second')
send({{'type': 'result', 'subtype': 'success', 'num_turns': 1}})
"#
            ),
        )
        .unwrap();
        let binary = python_fixture(
            dir.path(),
            "launcher",
            &format!(
                r#"{CLAUDE}
for line in sys.stdin:
    frame = json.loads(line)
    if frame['type'] == 'control_request' and frame['request']['subtype'] == 'initialize':
        send({{'type': 'control_response', 'response': {{'subtype': 'success', 'request_id': frame['request_id']}}}})
    elif frame['type'] == 'user':
        agent = subprocess.Popen([sys.executable, '-u', {agent:?}],
            stdin=subprocess.DEVNULL, stdout=sys.stdout, stderr=sys.stderr)
        open({pid_file:?}, 'w').write(str(agent.pid))
        os._exit(0)
"#
            ),
        );
        let (result, output, _) = claude_turn(
            binary,
            dir.path(),
            Some(EXIT_DRAIN + Duration::from_secs(1)),
        );
        result.unwrap();
        assert_eq!(output, "first second");
    }
}
