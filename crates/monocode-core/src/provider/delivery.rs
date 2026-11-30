//! Native may persist a send attempt before it crosses the transport boundary.
use super::*;
use crate::follow_up::Message;

const CODEX_START_RECEIPT_GRACE: Duration = Duration::from_secs(1);

#[derive(Debug)]
pub struct SendingAttempt {
    pub message_id: String,
    pub id: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SendOutcome {
    Delivered,
    Rejected,
}

/// Invalid RPC method/parameters/request proves the message was rejected
/// before execution. An internal failure may be reported after side effects.
pub(super) fn rpc_rejected(error: &Value) -> bool {
    matches!(error["code"].as_i64(), Some(-32602..=-32600))
}

pub trait SendTracker: Send + Sync {
    /// Persist the exact attempt before writing any of its bytes. None denotes
    /// this turn's initial prompt. An error means the writer must not send it.
    fn begin(
        &self,
        message: Option<&Message>,
        binding: Option<&str>,
    ) -> Result<SendingAttempt, String>;

    /// Only protocol-correlated acceptance or rejection reaches this callback.
    /// Failure to save a receipt must leave the previous attempt unresolved;
    /// it cannot undo a frame the provider has already processed.
    fn settle(&self, attempt: &SendingAttempt, outcome: SendOutcome);
}

impl Protocol {
    pub(super) fn write_tracked_prompt(
        &mut self,
        stdin: &mut impl Write,
        mut frame: Value,
    ) -> Result<(), String> {
        if let Some(tracker) = &self.send_tracker {
            let attempt = tracker.begin(None, self.request.provider_id.as_deref())?;
            if self.request.kind == Kind::Claude {
                frame["uuid"] = json!(attempt.id);
            }
            self.initial_send = Some(attempt);
        }
        write_initial_prompt(stdin, frame)
    }

    pub(super) fn settle_initial_send(&mut self, outcome: SendOutcome) {
        if let (Some(tracker), Some(attempt)) = (&self.send_tracker, self.initial_send.take()) {
            tracker.settle(&attempt, outcome);
        }
    }

    /// Codex can finish a turn before it replies to turn/start. Read only the
    /// request's response within a fixed deadline, preserving the terminal
    /// outcome and leaving delivery unresolved when there is no proof.
    pub(super) fn drain_codex_start_response(
        &mut self,
        rx: &mpsc::Receiver<Result<Vec<u8>, String>>,
        stdin: &mut impl Write,
    ) -> Vec<Event> {
        let deadline = Instant::now() + CODEX_START_RECEIPT_GRACE;
        while let Some(remaining) = deadline.checked_duration_since(Instant::now()) {
            let Ok(Ok(line)) = rx.recv_timeout(remaining) else {
                break;
            };
            let Ok(value) = serde_json::from_slice::<Value>(&line) else {
                continue;
            };
            if value["id"] == 3 && value.get("method").is_none() {
                return self.frame(value, stdin).unwrap_or_default();
            }
        }
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[derive(Default)]
    struct Recorder {
        deny_write: bool,
        completed: Mutex<Vec<SendOutcome>>,
    }

    impl SendTracker for Recorder {
        fn begin(
            &self,
            message: Option<&crate::follow_up::Message>,
            _binding: Option<&str>,
        ) -> Result<SendingAttempt, String> {
            if let Some(message) = message {
                assert_eq!(message.id, "message-1");
            }
            if self.deny_write {
                return Err("fixture rejected the durable boundary".into());
            }
            Ok(SendingAttempt {
                message_id: "message-1".into(),
                id: "84849ca7-b130-4193-8c49-80862dc61a80".into(),
            })
        }

        fn settle(&self, attempt: &SendingAttempt, outcome: SendOutcome) {
            assert_eq!(attempt.message_id, "message-1");
            self.completed.lock().unwrap().push(outcome);
        }
    }

    fn protocol(kind: Kind, tracker: &Arc<Recorder>) -> Protocol {
        let mut protocol = Protocol::new(Request {
            kind,
            binary: PathBuf::new(),
            cwd: PathBuf::new(),
            prompt: "fixture prompt".into(),
            provider_id: Some("fixture-thread".into()),
            model: None,
            settings: Settings {
                text_only: true,
                ..Default::default()
            },
        });
        protocol.send_tracker = Some(tracker.clone());
        protocol
    }

    #[test]
    fn tracked_initial_prompt_stops_before_the_wire_if_the_boundary_isnt_saved() {
        let tracker = Arc::new(Recorder {
            deny_write: true,
            ..Default::default()
        });
        let mut stdin = Vec::new();
        let mut claude = protocol(Kind::Claude, &tracker);
        assert_eq!(
            claude.claude_prompt(&mut stdin).unwrap_err(),
            "fixture rejected the durable boundary"
        );
        assert!(stdin.is_empty());

        let mut codex = protocol(Kind::Codex, &tracker);
        assert_eq!(
            codex
                .frame(
                    json!({"id":2,"result":{"thread":{"id":"fixture-thread"}}}),
                    &mut stdin
                )
                .unwrap_err(),
            "fixture rejected the durable boundary"
        );
        assert!(stdin.is_empty());
        assert!(tracker.completed.lock().unwrap().is_empty());
    }

    #[test]
    fn a_tracked_claude_write_needs_the_exact_main_message_replay() {
        let tracker = Arc::new(Recorder::default());
        let mut provider = protocol(Kind::Claude, &tracker);
        let mut stdin = Vec::new();
        provider.claude_prompt(&mut stdin).unwrap();
        assert!(tracker.completed.lock().unwrap().is_empty());
        let written: Value = serde_json::from_slice(&stdin).unwrap();
        let uuid = written["uuid"].as_str().unwrap();
        let replay = |uuid: &str, parent: Value| {
            json!({
                "type": "user", "uuid": uuid, "parent_tool_use_id": parent,
                "isReplay": true, "message": {"role":"user","content":"fixture prompt"}
            })
        };
        provider
            .frame(replay("other", Value::Null), &mut stdin)
            .unwrap();
        provider
            .frame(replay(uuid, "subagent".into()), &mut stdin)
            .unwrap();
        assert!(tracker.completed.lock().unwrap().is_empty());
        provider
            .frame(replay(uuid, Value::Null), &mut stdin)
            .unwrap();
        provider
            .frame(replay(uuid, Value::Null), &mut stdin)
            .unwrap();
        assert_eq!(*tracker.completed.lock().unwrap(), [SendOutcome::Delivered]);
    }

    #[test]
    fn a_tracked_codex_write_waits_for_its_rpc_result_and_keeps_a_failed_binding() {
        let tracker = Arc::new(Recorder::default());
        let mut provider = protocol(Kind::Codex, &tracker);
        let mut stdin = Vec::new();
        let missing =
            json!({"id":2,"error":{"message":"no rollout found for thread id fixture-thread"}});
        assert!(provider.frame(missing, &mut stdin).is_err());
        assert_eq!(
            provider.request.provider_id.as_deref(),
            Some("fixture-thread")
        );
        assert!(stdin.is_empty());

        provider
            .frame(
                json!({"id":2,"result":{"thread":{"id":"fixture-thread"}}}),
                &mut stdin,
            )
            .unwrap();
        provider
            .frame(
                json!({"method":"turn/started","params":{"turn":{"id":"turn"}}}),
                &mut stdin,
            )
            .unwrap();
        assert!(tracker.completed.lock().unwrap().is_empty());
        provider
            .frame(json!({"id":3,"result":{"turn":{"id":"turn"}}}), &mut stdin)
            .unwrap();
        assert_eq!(*tracker.completed.lock().unwrap(), [SendOutcome::Delivered]);
    }

    #[test]
    fn tracked_claude_steer_waits_for_its_replay_before_publishing_a_receipt() {
        let tracker = Arc::new(Recorder::default());
        let mut provider = protocol(Kind::Claude, &tracker);
        provider.follow_up_ready = true;
        let mut stdin = Vec::new();
        let message = Message {
            id: "message-1".into(),
            text: "fixture".into(),
            ..Default::default()
        };
        assert!(provider
            .steer(message.clone(), &mut stdin)
            .unwrap()
            .is_empty());
        assert!(tracker.completed.lock().unwrap().is_empty());
        let mut echo: Value = serde_json::from_slice(&stdin).unwrap();
        echo["isReplay"] = true.into();
        let events = provider.frame(echo, &mut stdin).unwrap();
        assert!(events.contains(&Event::FollowUp(message)));
        assert_eq!(*tracker.completed.lock().unwrap(), [SendOutcome::Delivered]);
    }
}
