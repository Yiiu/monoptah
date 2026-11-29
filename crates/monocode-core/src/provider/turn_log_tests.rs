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
            Phase::ProcessSpawnFailed,
            Phase::PromptWriteStart,
            Phase::PromptWriteFailed,
        ]
    );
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
    let script = dir.path().join("stream.py");
    std::fs::write(&script, r#"#!/usr/bin/env python3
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
"#).unwrap();
    #[cfg(unix)]
    let binary = {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o700)).unwrap();
        script
    };
    #[cfg(windows)]
    let binary = {
        let wrapper = dir.path().join("stream.cmd");
        std::fs::write(&wrapper, "@python -u \"%~dp0stream.py\"\r\n").unwrap();
        wrapper
    };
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
    let pid = match first[3] {
        Phase::ProcessReady { pid, reused: false } => pid,
        other => panic!("expected cold process, got {other:?}"),
    };
    assert_eq!(
        first,
        [
            Phase::TurnStart,
            Phase::ProcessLookup,
            Phase::ProviderStart,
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
