use super::*;
use crate::turn_log::{with_test_sink, Record};

fn request(cwd: &Path, binary: PathBuf) -> Request {
    Request {
        kind: Kind::Claude,
        binary,
        cwd: cwd.into(),
        prompt: "quiet".into(),
        provider_id: Some("11111111-1111-4111-8111-111111111111".into()),
        model: None,
        settings: Default::default(),
    }
}

fn python_fixture(dir: &Path, script: &str) -> PathBuf {
    let source = dir.join("stream.py");
    std::fs::write(&source, script).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&source, std::fs::Permissions::from_mode(0o700)).unwrap();
        source
    }
    #[cfg(windows)]
    {
        let wrapper = dir.join("stream.cmd");
        std::fs::write(&wrapper, "@python -u \"%~dp0stream.py\"\r\n").unwrap();
        wrapper
    }
}

#[test]
fn failed_spawn_or_stdin_flush_never_claims_the_prompt_was_written() {
    struct BrokenFlush;
    impl Write for BrokenFlush {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Err(std::io::ErrorKind::BrokenPipe.into())
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let req = request(dir.path(), dir.path().join("missing"));
    let (tx, rx) = mpsc::channel();
    with_test_sink(
        move |r| tx.send(r.phase).unwrap(),
        || {
            TurnTrace::start(1, Kind::Claude).scope(|| {
                assert!(run(req.clone(), Arc::default(), |_| Ok(())).is_err());
                let mut protocol = Protocol::new(req);
                protocol.request.settings.text_only = true;
                assert!(protocol.claude_prompt(&mut BrokenFlush).is_err());
            });
        },
    );
    assert_eq!(
        rx.try_iter().collect::<Vec<_>>(),
        [
            Phase::TurnStart,
            Phase::ProcessLookup,
            Phase::ProviderStart,
            Phase::ClaudeResumeStart,
            Phase::ProcessSpawnFailed,
            Phase::PromptWriteStart,
            Phase::PromptWriteFailed,
        ]
    );
}

#[test]
fn codex_resume_write_and_acceptance_use_separate_protocol_evidence() {
    let dir = tempfile::tempdir().unwrap();
    let mut req = request(dir.path(), dir.path().join("unused"));
    req.kind = Kind::Codex;
    let mut protocol = Protocol::new(req);
    let mut stdin = Vec::new();
    let (tx, rx) = mpsc::channel();
    let trace = with_test_sink(
        move |record| tx.send(record.phase.to_string()).unwrap(),
        || TurnTrace::start(3, Kind::Codex),
    );
    let handoff_id = protocol.request.provider_id.clone().unwrap();
    trace.scope(|| {
        protocol.frame(json!({"id":1,"result":{}}), &mut stdin).unwrap();
        protocol.frame(json!({"id":2,"result":{"thread":{"id":handoff_id}}}), &mut stdin).unwrap();
        protocol
            .frame(
                json!({"method":"turn/started","params":{"threadId":handoff_id,"turn":{"id":"unrelated"}}}),
                &mut stdin,
            )
            .unwrap();
    });
    assert_eq!(
        rx.try_iter().collect::<Vec<_>>(),
        [
            "turn_start",
            "codex_thread_request resume=true",
            "codex_thread_ready",
            "prompt_write_start",
            "prompt_written",
        ]
    );
    let unrelated = json!({"params":{"threadId":handoff_id,"turnId":"unrelated"}});
    assert_eq!(
        protocol.codex_reply_candidate(&unrelated),
        Some("unrelated")
    );
    assert!(protocol.codex_turn_accepted.is_none());
    trace.scope(|| {
        protocol
            .frame(json!({"id":3,"result":{"turn":{"id":"current"}}}), &mut stdin)
            .unwrap();
        protocol
            .frame(
                json!({"method":"turn/started","params":{"threadId":handoff_id,"turn":{"id":"current"}}}),
                &mut stdin,
            )
            .unwrap();
    });
    assert_eq!(rx.try_iter().collect::<Vec<_>>(), ["codex_turn_accepted"]);
    assert_eq!(protocol.codex_turn_accepted.as_deref(), Some("current"));
    assert_eq!(protocol.codex_reply_candidate(&unrelated), None);
}

#[test]
fn codex_first_response_requires_output_correlated_to_the_accepted_turn() {
    let dir = tempfile::tempdir().unwrap();
    let binary = python_fixture(
        dir.path(),
        r#"#!/usr/bin/env python3
import json, sys
def emit(frame):
    print(json.dumps(frame), flush=True)
def reply(thread, turn):
    emit({"method":"turn/started","params":{"threadId":thread,"turn":{"id":turn}}})
    emit({"method":"item/agentMessage/delta","params":{"threadId":thread,"turnId":turn,"itemId":turn,"delta":"answer"}})
for line in sys.stdin:
    frame = json.loads(line)
    if frame.get("id") == 1:
        emit({"id":1,"result":{}})
    elif frame.get("id") == 2:
        thread = frame["params"]["threadId"]
        emit({"id":2,"result":{"thread":{"id":thread}}})
    elif frame.get("id") == 3:
        reply(thread, "unrelated")
        if "answer" in json.dumps(frame["params"]["input"]):
            reply(thread, "current")
        emit({"id":3,"result":{"turn":{"id":"current"}}})
        emit({"method":"turn/completed","params":{"threadId":thread,"turn":{"id":"current","status":"completed"}}})
"#,
    );
    for (prompt, expected) in [("quiet", false), ("answer", true)] {
        let mut req = request(dir.path(), binary.clone());
        req.kind = Kind::Codex;
        req.prompt = prompt.into();
        let (tx, rx) = mpsc::channel();
        with_test_sink(
            move |record| {
                let _ = tx.send(record.phase);
            },
            || {
                TurnTrace::start(4, Kind::Codex)
                    .scope(|| run(req, Arc::default(), |_| Ok(())).unwrap());
            },
        );
        let phases: Vec<_> = rx.try_iter().collect();
        let accepted = phases
            .iter()
            .position(|&phase| phase == Phase::CodexTurnAccepted);
        let first = phases
            .iter()
            .position(|&phase| phase == Phase::FirstResponse);
        assert!(accepted.is_some(), "turn was never accepted: {phases:?}");
        assert_eq!(first, accepted.filter(|_| expected).map(|index| index + 1));
    }
}

#[test]
fn codex_tracks_the_start_reply_after_the_terminal_notification() {
    struct Tracker(mpsc::Sender<(String, String, SendOutcome)>);

    impl SendTracker for Tracker {
        fn begin(
            &self,
            message: Option<&crate::follow_up::Message>,
            binding: Option<&str>,
        ) -> Result<SendingAttempt, String> {
            assert!(message.is_none());
            assert_eq!(binding, Some("11111111-1111-4111-8111-111111111111"));
            Ok(SendingAttempt {
                message_id: "message".into(),
                id: "attempt".into(),
            })
        }

        fn settle(&self, attempt: &SendingAttempt, outcome: SendOutcome) {
            self.0
                .send((attempt.message_id.clone(), attempt.id.clone(), outcome))
                .unwrap();
        }
    }

    let dir = tempfile::tempdir().unwrap();
    let binary = python_fixture(
        dir.path(),
        r#"#!/usr/bin/env python3
import json, sys, time
def emit(frame):
    print(json.dumps(frame), flush=True)
for line in sys.stdin:
    frame = json.loads(line)
    if frame.get("id") == 1:
        emit({"id":1,"result":{}})
    elif frame.get("id") == 2:
        thread = frame["params"]["threadId"]
        emit({"id":2,"result":{"thread":{"id":thread}}})
    elif frame.get("id") == 3:
        test_case = frame["params"]["input"][0]["text"]
        status = "failed" if test_case == "failed" else "completed"
        emit({"method":"turn/started","params":{"threadId":thread,"turn":{"id":"current"}}})
        emit({"method":"turn/completed","params":{"threadId":thread,"turn":{"id":"current","status":status}}})
        emit({"id":9,"result":{"turn":{"id":"unrelated"}}})
        if test_case != "missing":
            time.sleep(0.05)
            emit({"id":3,"result":{"turn":{"id":"current"}}})
"#,
    );
    for test_case in ["completed", "failed", "missing"] {
        let mut req = request(dir.path(), binary.clone());
        req.kind = Kind::Codex;
        req.prompt = test_case.into();
        req.settings.text_only = true;
        let (tx, rx) = mpsc::channel();
        let result = run_with_tracked_send(
            req,
            Arc::default(),
            None,
            None,
            Some(Arc::new(Tracker(tx))),
            |_| Ok(()),
        );
        assert_eq!(result.is_ok(), test_case != "failed");
        let expected = if test_case == "missing" {
            Vec::new()
        } else {
            vec![("message".into(), "attempt".into(), SendOutcome::Delivered)]
        };
        assert_eq!(
            rx.try_iter().collect::<Vec<_>>(),
            expected,
            "unexpected delivery evidence for {test_case}",
        );
    }
}

#[test]
fn cold_and_warm_turns_record_only_real_frames_and_the_last_owner_records_exit() {
    // Configure the app-wide warm-process pool in an isolated test process.
    const ISOLATED: &str = "MONOCODE_TEST_TURN_TRACE_CHILD";
    if std::env::var_os(ISOLATED).is_none() {
        let result = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "provider::turn_log_tests::cold_and_warm_turns_record_only_real_frames_and_the_last_owner_records_exit", "--nocapture"])
            .env(ISOLATED, "1").output().unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let binary = python_fixture(
        dir.path(),
        r#"#!/usr/bin/env python3
import json, sys
def emit(frame):
    print(json.dumps(frame), flush=True)
for line in sys.stdin:
    frame = json.loads(line)
    if frame["type"] == "control_request":
        emit({"type":"control_response","response":{"request_id":"native-init"}})
    elif frame["type"] == "user":
        text = json.dumps(frame["message"]["content"])
        emit({"type":"assistant","parent_tool_use_id":"child","message":{"content":[{"type":"text","text":"child"}]}})
        if "answer" in text:
            for s in ["first", "second"]:
                emit({"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":s}}})
        emit({"type":"result","subtype":"success","result":""})
"#,
    );
    let (tx, rx) = mpsc::channel();
    with_test_sink(
        move |record| {
            let _ = tx.send(record);
        },
        || {
            configure_idle_agents(1);
            let mut req = request(dir.path(), binary);
            for text in ["quiet", "answer"] {
                req.prompt = text.into();
                TurnTrace::start(2, Kind::Claude)
                    .scope(|| run(req.clone(), Arc::default(), |_| Ok(())).unwrap());
            }
            configure_idle_agents(0);
        },
    );
    let mut records = Vec::new();
    loop {
        let record = rx.recv_timeout(Duration::from_secs(10)).unwrap();
        let ended = matches!(record.phase, Phase::ProcessEnded { .. });
        records.push(record);
        if ended {
            break;
        }
    }
    let cold = records[0].turn;
    let phases = |cold_turn| {
        records
            .iter()
            .filter(|r| (r.turn == cold) == cold_turn)
            .map(|r: &Record| r.phase)
            .collect::<Vec<_>>()
    };
    let first = phases(true);
    let pid = match first[4] {
        Phase::ProcessReady { pid, reused: false } => pid,
        other => panic!("expected cold process, got {other:?}"),
    };
    assert_eq!(
        first,
        [
            Phase::TurnStart,
            Phase::ProcessLookup,
            Phase::ProviderStart,
            Phase::ClaudeResumeStart,
            Phase::ProcessReady { pid, reused: false },
            Phase::FirstFrame,
            Phase::PromptWriteStart,
            Phase::PromptWritten,
        ]
    );
    let second = phases(false);
    let (end, frames) = second.split_last().unwrap();
    assert_eq!(
        frames,
        [
            Phase::TurnStart,
            Phase::ProcessLookup,
            Phase::ProcessReady { pid, reused: true },
            Phase::PromptWriteStart,
            Phase::PromptWritten,
            Phase::FirstFrame,
            Phase::FirstResponse,
        ]
    );
    assert!(
        matches!(*end, Phase::ProcessEnded { pid: ended, reason: ProcessEnd::Idle, .. } if ended == pid)
    );
}
