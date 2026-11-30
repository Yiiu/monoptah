mod retained_reply;

use super::*;
use gpui::{TestAppContext, WindowHandle};
use monocode_core::{provider::Kind, store::Store};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::Mutex,
    time::{Duration, Instant},
};

/// A separate process that only replies after it reads the submitted marker on stdin.
/// Use an isolated project and Claude config for both conversations.
struct Project(PathBuf);

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Project {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(monocode_core::mono::new_id());
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }

    fn install_transport(&self) -> PathBuf {
        let script = self.0.join("reply.py");
        fs::write(
            &script,
            r#"#!/usr/bin/env python3
import json, os, pathlib, re, sys, time, uuid
here = pathlib.Path(__file__).parent
mode = next((flag for flag in ("--resume", "--session-id") if flag in sys.argv), "new")
session = str(uuid.uuid4()) if mode == "new" else sys.argv[sys.argv.index(mode) + 1]
def emit(frame):
    print(json.dumps(frame), flush=True)
for line in sys.stdin:
    msg = json.loads(line)
    if msg["type"] == "control_request":
        emit({"type":"control_response","response":{"subtype":"success","request_id":msg["request_id"],"response":{}}})
    if msg["type"] == "user":
        marker = re.search(r"check-[a-e]\b", json.dumps(msg["message"]["content"])).group()
        with (here / "wire-receipts").open("a", encoding="utf-8") as receipts:
            receipts.write(f"{marker} {mode} {session} {os.getpid()}\n")
        if msg.get("uuid"):
            emit(dict(msg, isReplay=True, session_id=session))
        if marker == "check-a" and (here / "hold-neighbour").exists():
            (here / "neighbour-reading").write_text(str(os.getpid()))
            deadline = time.monotonic() + 30
            while not (here / "release-neighbour").exists():
                if time.monotonic() >= deadline:
                    sys.exit(2)
                time.sleep(0.02)
        if marker == "check-d":
            assert "--no-session-persistence" not in sys.argv
            (here / "original-session").write_text(session)
            emit({"type":"system","subtype":"init","session_id":session})
            emit({"type":"assistant","session_id":session,"message":{"role":"assistant","content":[{"type":"text","text":"partial reply"}]}})
            # Keep this turn open while the test invokes the conversation's Stop.
            continue
        if marker == "check-e":
            assert "--no-session-persistence" not in sys.argv
            assert mode == "--resume" and (here / "original-session").read_text() == session
        if marker == "check-b":
            emit({"type":"system","subtype":"init","session_id":session})
            (here / "prompt-read").touch()
            deadline = time.monotonic() + 30
            while not (here / "release-reply").exists():
                if time.monotonic() >= deadline:
                    sys.exit(2)
                time.sleep(0.02)
        answer = "received " + marker
        emit({"type":"assistant","session_id":session,"message":{"role":"assistant","content":[{"type":"text","text":answer}]}})
        emit({"type":"result","subtype":"success","session_id":session,"result":answer})
        break
"#,
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&script, fs::Permissions::from_mode(0o700)).unwrap();
            script
        }
        #[cfg(windows)]
        {
            // Full Claude chat passes a multiline system prompt. Windows rejects
            // that argument for a .cmd launcher; use a real argv boundary.
            let wrapper = self.0.join("claude-test.exe");
            let source = self.0.join("launcher.rs");
            fs::write(
                &source,
                r#"
fn main() {
    let script = std::env::current_exe().unwrap().with_file_name("reply.py");
    let status = std::process::Command::new("python").arg("-u").arg(script)
        .args(std::env::args_os().skip(1)).status().unwrap();
    std::process::exit(status.code().unwrap_or(1));
}
"#,
            )
            .unwrap();
            let built = Command::new("rustc")
                .arg(&source)
                .arg("-o")
                .arg(&wrapper)
                .output()
                .unwrap();
            assert!(
                built.status.success(),
                "{}",
                String::from_utf8_lossy(&built.stderr)
            );
            wrapper
        }
    }

    fn install_stuck_filter(&self) {
        let git = |args: &[&str]| {
            let out = Command::new("git")
                .current_dir(&self.0)
                .args(args)
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "{}",
                String::from_utf8_lossy(&out.stderr)
            );
        };
        git(&["init", "-q"]);
        git(&[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
            "-c",
            "commit.gpgSign=false",
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            "base",
        ]);
        let filter = if cfg!(windows) {
            "python .git/filter.py"
        } else {
            "python3 .git/filter.py"
        };
        git(&["config", "filter.stuck.clean", filter]);
        git(&["config", "filter.stuck.required", "true"]);
        fs::write(self.0.join(".gitattributes"), "sample.txt filter=stuck\n").unwrap();
        fs::write(self.0.join("sample.txt"), "exercise the filter").unwrap();
        fs::write(
            self.0.join(".git/filter.py"),
            "import time\nwith open('.git/attempts','ab') as f: f.write(b'x')\ntime.sleep(60)\n",
        )
        .unwrap();
    }
}

fn chat(
    cx: &mut TestAppContext,
    store: &crate::runtime::Database,
    project: &Project,
) -> WindowHandle<Conversation> {
    let summary = locked(store)
        .unwrap()
        .create("claude", project.0.to_str().unwrap())
        .unwrap();
    cx.update(|cx| {
        cx.open_window(Default::default(), |_, cx| {
            cx.new(|cx| {
                let mut view = Conversation::new(summary, store.clone(), cx);
                view.loaded = true;
                view.settings.text_only = true;
                view.settings.environment.insert(
                    "CLAUDE_CONFIG_DIR".into(),
                    project.0.join("config").to_string_lossy().into_owned(),
                );
                view
            })
        })
        .unwrap()
    })
}

fn send(window: &WindowHandle<Conversation>, text: &str, cx: &mut TestAppContext) {
    window
        .update(cx, |view, _, cx| {
            view.input
                .update(cx, |input, cx| input.set_text(text.into(), cx));
            view.send(cx);
        })
        .unwrap();
    cx.run_until_parked();
}

fn expect_reply(window: &WindowHandle<Conversation>, marker: &str, cx: &mut TestAppContext) {
    window
        .read_with(cx, |view, cx| {
            let receipt = format!("received {marker}");
            let history = locked(&view.store).unwrap().load(view.summary.id).unwrap();
            for rows in [&history.rows[..], view.transcript.read(cx).source_rows()] {
                assert!(
                    rows.iter()
                        .any(|r| r.role == "assistant" && r.text == receipt),
                    "provider reply missing; status={}",
                    view.status
                );
            }
            assert!(!view.busy && !view.stopping);
        })
        .unwrap();
}

#[gpui::test]
fn forced_stop_recovers_a_direct_send_by_attempt_id_without_replaying_it(cx: &mut TestAppContext) {
    use monocode_core::follow_up::{Message, SendSettings, SendState};

    let project = Project::new();
    let store = Arc::new(Mutex::new(
        Store::open_monocode(&project.0.join("test.db")).unwrap(),
    ));
    cx.update(input::bind);
    let window = chat(cx, &store, &project);
    let session = window
        .update(cx, |view, _, _| {
            view.hold_turn_worker = true;
            view.summary.id
        })
        .unwrap();
    send(&window, "identical text", cx);

    {
        let store = locked(&store).unwrap();
        for id in ["unconfirmed-attempt", "delivered-attempt"] {
            let attempt = store
                .prepare_send_attempt(
                    session,
                    Message {
                        id: id.into(),
                        text: "identical text".into(),
                        ..Default::default()
                    },
                    SendSettings::capture(None, &Default::default()),
                    Kind::Claude,
                    Some("original-session"),
                )
                .unwrap();
            store
                .mark_send_writing(session, id, &attempt.id, Some("original-session"))
                .unwrap();
            if id == "delivered-attempt" {
                assert!(
                    store
                        .settle_send_attempt(session, id, &attempt.id, SendState::Delivered)
                        .unwrap()
                );
            }
        }
    }
    window.update(cx, |view, _, cx| view.stop(cx)).unwrap();
    cx.executor().advance_clock(STOP_GRACE);
    cx.run_until_parked();
    window
        .read_with(cx, |view, _| {
            assert!(!view.stopping && !view.recovering_stop);
            let [message] = view.follow_ups.state.messages.as_slice() else {
                panic!("only the uncertain message should remain in the queue");
            };
            assert_eq!(message.id, "unconfirmed-attempt");
            assert!(message.delivery_unconfirmed());
        })
        .unwrap();

    send(&window, "independent next send", cx);
    window
        .read_with(cx, |view, _| {
            assert_eq!(view.launched, ["identical text", "independent next send"]);
            assert_eq!(view.follow_ups.state.messages.len(), 1);
            assert_eq!(view.follow_ups.state.messages[0].id, "unconfirmed-attempt");
        })
        .unwrap();
}

#[gpui::test]
fn forced_stop_then_send_reaches_claude_and_the_other_chat_still_replies(cx: &mut TestAppContext) {
    let logs = Project::new();
    let log = logs.0.join("native.log");
    let (blocked, resumed) =
        crate::native_log::with_test_log(&logs.0, || exercise_stop_and_retry(cx, &log));
    let text = fs::read_to_string(log).unwrap();
    for turn in [&blocked, &resumed] {
        let events = phases(&text, turn);
        assert_eq!(
            events
                .iter()
                .filter(|event| **event == "turn_ended")
                .count(),
            1,
            "{events:?}"
        );
    }
    assert!(
        text.lines()
            .any(|line| field(line, "turn") == Some(&blocked)
                && field(line, "phase") == Some("forced_stop")
                && field(line, "since_stop_ms").is_some())
    );
    for private in [
        "stopped before delivery",
        "check-a",
        "check-b",
        "check-c",
        "received check",
    ] {
        assert!(!text.contains(private), "turn log disclosed message text");
    }
}

fn field<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    line.split_whitespace()
        .filter_map(|field| field.split_once('='))
        .find_map(|(name, value)| (name == key).then_some(value))
}

fn wait_for_phase(log: &Path, session: i64, phase: &str) -> (String, String) {
    let session = session.to_string();
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let text = fs::read_to_string(log).unwrap_or_default();
        if let Some(turn) = text.lines().find_map(|line| {
            (field(line, "session") == Some(session.as_str())
                && field(line, "phase") == Some(phase))
            .then(|| field(line, "turn"))
            .flatten()
        }) {
            return (turn.to_owned(), text);
        }
        assert!(
            Instant::now() < deadline,
            "session {session} did not log {phase}: {text}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn phases<'a>(text: &'a str, turn: &str) -> Vec<&'a str> {
    text.lines()
        .filter(|line| field(line, "turn") == Some(turn))
        .filter_map(|line| field(line, "phase"))
        .collect()
}

// Withhold worker updates to exercise the race between saving the provider's
// identity and the view consuming it. The worker, store, and CLI are real.
fn background_worker(
    window: &WindowHandle<Conversation>,
    cx: &mut TestAppContext,
    checkpoints: monocode_core::checkpoint::Store,
    prompt: &'static str,
    live: Option<async_channel::Sender<crate::runtime::Update>>,
) -> std::thread::JoinHandle<Option<String>> {
    window
        .read_with(cx, |v, _| {
            let lease = v.turn_lease.clone().unwrap();
            let (summary, settings, store, cancel) = (
                v.summary.clone(),
                v.settings.clone(),
                v.store.clone(),
                v.cancel.clone(),
            );
            std::thread::spawn(move || {
                let (_control, controls) = std::sync::mpsc::channel();
                let (updates, unpublished) = async_channel::unbounded();
                crate::runtime::with_test_checkpoint(checkpoints, Duration::from_secs(45), || {
                    crate::runtime::run_leased_turn(
                        lease,
                        summary,
                        prompt.into(),
                        settings,
                        controls,
                        store,
                        cancel,
                        live.unwrap_or(updates),
                    );
                });
                std::iter::from_fn(|| unpublished.try_recv().ok())
                    .last()
                    .map(|update| update.status)
            })
        })
        .unwrap()
}

fn stop_unpublished_worker(window: &WindowHandle<Conversation>, cx: &mut TestAppContext) {
    window
        .update(cx, |v, _, cx| {
            v.stop(cx);
            v.hold_turn_worker = false;
            assert!(v.stopping);
        })
        .unwrap();
    cx.executor().advance_clock(STOP_GRACE);
    cx.run_until_parked();
    cx.executor().advance_clock(STOP_FINISH_GRACE);
    cx.run_until_parked();
}

#[gpui::test]
fn forced_stop_resumes_the_live_claude_session_and_delivers_the_next_prompt_once(
    cx: &mut TestAppContext,
) {
    let project = Project::new();
    let transport = project.install_transport();
    let _restore = crate::shell::surface_tests::NoClis::new();
    unsafe { std::env::set_var("MONOCODE_CLAUDE_BINARY", transport) };
    let store = Arc::new(Mutex::new(
        Store::open_monocode(&project.0.join("test.db")).unwrap(),
    ));
    cx.update(input::bind);
    let stuck = chat(cx, &store, &project);
    let neighbour = chat(cx, &store, &project);
    neighbour
        .update(cx, |v, _, _| {
            v.settings.text_only = false;
            v.hold_turn_worker = true;
        })
        .unwrap();
    let session = stuck
        .update(cx, |v, _, _| {
            v.settings.text_only = false;
            v.retire_test_processes = true;
            v.hold_turn_worker = true;
            v.summary.id
        })
        .unwrap();
    send(&stuck, "check-d", cx);
    let worker = background_worker(
        &stuck,
        cx,
        monocode_core::checkpoint::Store::new(project.0.join("checkpoints")),
        "check-d",
        None,
    );
    let deadline = Instant::now() + Duration::from_secs(25);
    let original = loop {
        let saved = locked(&store).unwrap().sessions().unwrap();
        if let Some(id) = saved
            .into_iter()
            .find(|s| s.id == session)
            .unwrap()
            .provider_id
            && project.0.join("original-session").is_file()
        {
            break id;
        }
        if worker.is_finished() {
            let receipts = fs::read_to_string(project.0.join("wire-receipts"));
            panic!(
                "Claude exited before recording its session: {:?}; {receipts:?}",
                worker.join().unwrap()
            );
        }
        assert!(
            Instant::now() < deadline,
            "Claude session ID was never saved"
        );
        std::thread::sleep(Duration::from_millis(20));
    };
    assert!(
        stuck
            .read_with(cx, |v, _| v.summary.provider_id.is_none())
            .unwrap()
    );
    fs::write(project.0.join("hold-neighbour"), []).unwrap();
    send(&neighbour, "check-a", cx);
    let publish = neighbour
        .read_with(cx, |v, _| v.held_workers.last().unwrap().clone())
        .unwrap();
    let (from_worker, to_view) = async_channel::unbounded();
    let peer = background_worker(
        &neighbour,
        cx,
        monocode_core::checkpoint::Store::new(project.0.join("peer-checkpoints")),
        "check-a",
        Some(from_worker),
    );
    let deadline = Instant::now() + Duration::from_secs(25);
    while !project.0.join("neighbour-reading").exists() {
        assert!(
            Instant::now() < deadline && !peer.is_finished(),
            "neighbour failed to start"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    stop_unpublished_worker(&stuck, cx);
    worker.join().unwrap();
    fs::write(project.0.join("release-neighbour"), []).unwrap();
    peer.join().unwrap();
    // The deterministic GPUI test scheduler must be woken on its own thread.
    while let Ok(update) = to_view.try_recv() {
        publish.try_send(update).unwrap();
        cx.run_until_parked();
    }
    expect_reply(&neighbour, "check-a", cx);
    neighbour
        .update(cx, |v, _, _| v.hold_turn_worker = false)
        .unwrap();
    send(&stuck, "check-e", cx);
    expect_reply(&stuck, "check-e", cx);
    send(&neighbour, "check-c", cx);
    expect_reply(&neighbour, "check-c", cx);

    let receipts = fs::read_to_string(project.0.join("wire-receipts")).unwrap();
    let entries: Vec<_> = receipts
        .lines()
        .map(|s| s.split_whitespace().collect::<Vec<_>>())
        .collect();
    assert_eq!(entries.len(), 4, "{receipts}");
    assert_eq!(entries[0][..3], ["check-d", "--session-id", &original]);
    assert_eq!(entries[2][..3], ["check-e", "--resume", &original]);
    assert_eq!(&entries[1][..2], ["check-a", "--session-id"]);
    assert_ne!(entries[1][2], original);
    assert_eq!(entries[3][0], "check-c");
    assert_eq!(entries[3][2], entries[1][2]);
    assert_eq!(
        entries[1][3],
        fs::read_to_string(project.0.join("neighbour-reading")).unwrap()
    );
}

fn exercise_stop_and_retry(cx: &mut TestAppContext, log: &Path) -> (String, String) {
    let project = Project::new();
    let transport = project.install_transport();
    let _restore = crate::shell::surface_tests::NoClis::new();
    // NoClis restores the environment. Native tests run one per process or serially.
    unsafe { std::env::set_var("MONOCODE_CLAUDE_BINARY", &transport) };
    assert_eq!(
        monocode_core::provider::resolve(Kind::Claude),
        Some(transport)
    );
    let store = Arc::new(Mutex::new(
        Store::open_monocode(&project.0.join("test.db")).unwrap(),
    ));
    cx.update(input::bind);
    let affected_project = Project::new();
    affected_project.install_stuck_filter();
    let checkpoints = monocode_core::checkpoint::Store::new(project.0.join("checkpoints"));
    let stuck = chat(cx, &store, &affected_project);
    let neighbour = chat(cx, &store, &project);
    let session = stuck.read_with(cx, |v, _| v.summary.id).unwrap();
    stuck
        .update(cx, |v, _, _| v.hold_turn_worker = true)
        .unwrap();
    send(&stuck, "stopped before delivery", cx);
    send(&neighbour, "check-a", cx);
    expect_reply(&neighbour, "check-a", cx);

    // Run the blocked worker on a real OS thread. Withhold its updates so Stop
    // must also take the UI deadline path, even when the Git cleanup succeeds.
    let worker = background_worker(
        &stuck,
        cx,
        checkpoints.clone(),
        "stopped before delivery",
        None,
    );
    let attempts = affected_project.0.join(".git/attempts");
    let deadline = Instant::now() + Duration::from_secs(30);
    while !attempts.exists() {
        if worker.is_finished() {
            let status = worker.join().unwrap();
            let review = stuck
                .read_with(cx, |v, _| {
                    checkpoints.status(&v.summary.id.to_string(), &v.summary.cwd)
                })
                .unwrap();
            panic!("first turn exited before its Git filter: {status:?}, {review:?}");
        }
        assert!(Instant::now() < deadline, "first turn did not reach Git");
        std::thread::sleep(Duration::from_millis(20));
    }
    let (blocked_turn, text) = wait_for_phase(log, session, "checkpoint_acquired");
    let blocked = phases(&text, &blocked_turn);
    assert!(blocked.contains(&"checkpoint_start"));
    assert!(!blocked.contains(&"prompt_written"));

    stop_unpublished_worker(&stuck, cx);
    worker.join().unwrap();
    stuck
        .read_with(cx, |v, _| {
            assert_eq!(v.retired_sessions, [v.summary.id]);
            assert!(!v.stopping && !v.busy, "{}", v.status);
        })
        .unwrap();
    // Leave the broken filter installed. A second capture must time out and
    // the normal worker must still send the replacement prompt to the CLI.
    let (retry_turn, waiting) = std::thread::scope(|threads| {
        let observer = threads.spawn(|| {
            let deadline = Instant::now() + Duration::from_secs(25);
            while !project.0.join("prompt-read").is_file() {
                assert!(
                    Instant::now() < deadline,
                    "CLI never read the replacement prompt"
                );
                std::thread::sleep(Duration::from_millis(20));
            }
            wait_for_phase(log, session, "first_frame");
            let observations = wait_for_phase(log, session, "prompt_written");
            fs::write(project.0.join("release-reply"), []).unwrap();
            observations
        });
        crate::runtime::with_test_checkpoint(checkpoints.clone(), Duration::from_secs(4), || {
            send(&stuck, "check-b", cx);
        });
        observer.join().unwrap()
    });
    assert_ne!(blocked_turn, retry_turn);
    let waiting = phases(&waiting, &retry_turn);
    assert!(waiting.contains(&"checkpoint_skipped"));
    assert!(waiting.contains(&"process_ready"));
    assert!(waiting.contains(&"prompt_written"));
    assert!(!waiting.contains(&"first_response"));
    assert!(
        fs::read(attempts).unwrap().len() >= 2,
        "replacement did not retry the checkpoint"
    );
    expect_reply(&stuck, "check-b", cx);
    stuck
        .read_with(cx, |v, _| {
            let reason = checkpoints
                .status(&v.summary.id.to_string(), &v.summary.cwd)
                .unwrap_err();
            assert!(reason.contains("timed out"), "{reason}");
            let saved = locked(&v.store).unwrap().load(v.summary.id).unwrap();
            let prompts: Vec<_> = saved
                .rows
                .iter()
                .filter(|r| r.is_prompt())
                .map(|r| r.text.as_str())
                .collect();
            assert_eq!(prompts, ["stopped before delivery", "check-b"]);
        })
        .unwrap();
    send(&neighbour, "check-c", cx);
    expect_reply(&neighbour, "check-c", cx);
    let (responded, text) = wait_for_phase(log, session, "first_response");
    assert_eq!(responded, retry_turn);
    let stopped = phases(&text, &blocked_turn);
    assert!(stopped.contains(&"stop_requested") && stopped.contains(&"forced_stop"));
    assert!(!stopped.contains(&"prompt_written"));
    (blocked_turn, retry_turn)
}
