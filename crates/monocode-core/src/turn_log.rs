//! Payload-free diagnostics for a single local turn. The app installs a bounded
//! queue consumer. Timestamps are captured before enqueueing, so a delayed file
//! writer does not change the observed timing of a stalled turn.
use crate::{agent_status::Outcome, provider::Kind};
use std::{
    cell::RefCell,
    fmt,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, OnceLock,
    },
    time::{Duration, Instant, SystemTime},
};
use uuid::Uuid;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProcessEnd {
    Exited,
    Stopped,
    ForcedStop,
    Idle,
    Retired,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckpointOperation {
    Capture,
    Finalize,
    ReviewStatus,
    ReviewDiff,
    Undo,
    Keep,
    Forget,
}

impl fmt::Display for CheckpointOperation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Capture => "capture",
            Self::Finalize => "finalize",
            Self::ReviewStatus => "review_status",
            Self::ReviewDiff => "review_diff",
            Self::Undo => "undo",
            Self::Keep => "keep",
            Self::Forget => "forget",
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    TurnStart,
    StoreRouteStart,
    RoutedToHost,
    StoreLoadStart,
    StoreLoadEnd,
    ProviderResolveStart,
    ProviderResolveEnd,
    RestoreContextStart,
    RestoreContextEnd,
    PromptSaved,
    CheckpointStart,
    CheckpointAcquired,
    CheckpointGateTimeout(Option<(CheckpointOperation, Duration)>),
    CheckpointReady,
    CheckpointSkipped,
    CheckpointFailed,
    CheckpointCancelled,
    PromptPrepareStart,
    ProviderRunStart,
    ProcessLookup,
    ProviderStart,
    ClaudeResumeStart,
    ProcessSpawnFailed,
    ProcessReady {
        pid: u32,
        reused: bool,
    },
    CodexThreadRequest {
        resume: bool,
    },
    CodexThreadReady,
    CodexTurnAccepted,
    PromptWriteStart,
    PromptWriteFailed,
    PromptWritten,
    FirstFrame,
    FirstResponse,
    ProviderCompleted,
    FinalizeStart,
    CheckpointFinishStart,
    CheckpointFinishAcquired,
    CheckpointFinishEnd,
    CheckpointFinishTimedOut,
    CheckpointFinishFailed,
    ReplySaveStart {
        reply_completed: bool,
    },
    ReplySaveEnd {
        saved: bool,
        recoverable: bool,
    },
    StopRequested,
    ForcedStop,
    ProcessEnded {
        pid: u32,
        code: Option<i32>,
        reason: ProcessEnd,
        stderr_bytes: usize,
    },
    TurnEnded(Outcome),
}

impl fmt::Display for Phase {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = match self {
            Self::TurnStart => "turn_start",
            Self::StoreRouteStart => "store_route_start",
            Self::RoutedToHost => "routed_to_host",
            Self::StoreLoadStart => "store_load_start",
            Self::StoreLoadEnd => "store_load_end",
            Self::ProviderResolveStart => "provider_resolve_start",
            Self::ProviderResolveEnd => "provider_resolve_end",
            Self::RestoreContextStart => "restore_context_start",
            Self::RestoreContextEnd => "restore_context_end",
            Self::PromptSaved => "prompt_saved",
            Self::CheckpointStart => "checkpoint_start",
            Self::CheckpointAcquired => "checkpoint_acquired",
            Self::CheckpointGateTimeout(Some((holder, held))) => {
                return write!(
                    f,
                    "checkpoint_gate_timeout holder={holder} held_ms={}",
                    held.as_millis()
                );
            }
            Self::CheckpointGateTimeout(None) => "checkpoint_gate_timeout holder=unknown",
            Self::CheckpointReady => "checkpoint_ready",
            Self::CheckpointSkipped => "checkpoint_skipped",
            Self::CheckpointFailed => "checkpoint_failed",
            Self::CheckpointCancelled => "checkpoint_cancelled",
            Self::PromptPrepareStart => "prompt_prepare_start",
            Self::ProviderRunStart => "provider_run_start",
            Self::ProcessLookup => "process_lookup",
            Self::ProviderStart => "provider_start",
            Self::ClaudeResumeStart => "claude_resume_start",
            Self::ProcessSpawnFailed => "process_spawn_failed",
            Self::CodexThreadRequest { resume } => {
                return write!(f, "codex_thread_request resume={resume}");
            }
            Self::CodexThreadReady => "codex_thread_ready",
            Self::CodexTurnAccepted => "codex_turn_accepted",
            Self::PromptWriteStart => "prompt_write_start",
            Self::PromptWriteFailed => "prompt_write_failed",
            Self::PromptWritten => "prompt_written",
            Self::FirstFrame => "first_frame",
            Self::FirstResponse => "first_response",
            Self::ProviderCompleted => "provider_completed",
            Self::FinalizeStart => "finalize_start",
            Self::CheckpointFinishStart => "checkpoint_finish_start",
            Self::CheckpointFinishAcquired => "checkpoint_finish_acquired",
            Self::CheckpointFinishEnd => "checkpoint_finish_end",
            Self::CheckpointFinishTimedOut => "checkpoint_finish_timed_out",
            Self::CheckpointFinishFailed => "checkpoint_finish_failed",
            Self::ReplySaveStart { reply_completed } => {
                return write!(f, "reply_save_start reply_completed={reply_completed}");
            }
            Self::ReplySaveEnd { saved, recoverable } => {
                return write!(f, "reply_save_end saved={saved} recoverable={recoverable}");
            }
            Self::StopRequested => "stop_requested",
            Self::ForcedStop => "forced_stop",
            Self::ProcessReady { pid, reused } => {
                return write!(f, "process_ready pid={pid} reused={reused}");
            }
            Self::ProcessEnded {
                pid,
                code,
                reason,
                stderr_bytes,
            } => {
                let reason = match reason {
                    ProcessEnd::Exited => "exited",
                    ProcessEnd::Stopped => "stopped",
                    ProcessEnd::ForcedStop => "forced_stop",
                    ProcessEnd::Idle => "idle",
                    ProcessEnd::Retired => "retired",
                };
                write!(
                    f,
                    "process_ended pid={pid} reason={reason} stderr_bytes={stderr_bytes}"
                )?;
                return match code {
                    Some(code) => write!(f, " exit_code={code}"),
                    None => f.write_str(" exit_code=unknown"),
                };
            }
            Self::TurnEnded(outcome) => {
                let outcome = match outcome {
                    Outcome::Completed => "completed",
                    Outcome::Failed => "failed",
                    Outcome::Interrupted => "interrupted",
                };
                return write!(f, "turn_ended outcome={outcome}");
            }
        };
        f.write_str(name)
    }
}

/// No field can contain a prompt, a path, a provider frame or free-form stderr.
#[derive(Debug, Clone)]
pub struct Record {
    pub at: SystemTime,
    pub session: i64,
    pub turn: Uuid,
    pub provider: Kind,
    pub elapsed: Duration,
    pub since_stop: Option<Duration>,
    pub phase: Phase,
}

impl fmt::Display for Record {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "session={} turn={} provider={} elapsed_ms={} phase={}",
            self.session,
            self.turn,
            self.provider.id(),
            self.elapsed.as_millis(),
            self.phase
        )?;
        if let Some(duration) = self.since_stop {
            write!(f, " since_stop_ms={}", duration.as_millis())?;
        }
        Ok(())
    }
}

type Observer = Arc<dyn Fn(Record) + Send + Sync>;
type TurnObserver = Box<dyn Fn(Instant, Record) + Send + Sync>;
static SINK: OnceLock<Observer> = OnceLock::new();

pub fn enabled() -> bool {
    #[cfg(any(test, feature = "test-support"))]
    if TEST_SINK.with_borrow(Option::is_some) {
        return true;
    }
    SINK.get().is_some()
}

/// The production callback must only try to enqueue. It runs on the caller.
pub fn install_sink(sink: impl Fn(Record) + Send + Sync + 'static) {
    let _ = SINK.set(Arc::new(sink));
}

struct Turn {
    session: i64,
    id: Uuid,
    provider: Kind,
    start: Instant,
    stopped: OnceLock<Instant>,
    forced: AtomicBool,
    ended: AtomicBool,
    sink: Option<Observer>,
    observer: Option<TurnObserver>,
}

#[derive(Clone)]
pub struct TurnTrace(Arc<Turn>);

impl fmt::Debug for TurnTrace {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("TurnTrace").field(&self.0.id).finish()
    }
}

thread_local! {
    static CURRENT: RefCell<Option<TurnTrace>> = const { RefCell::new(None) };
}

impl TurnTrace {
    pub fn start(session: i64, provider: Kind) -> Self {
        Self::new(session, provider, None)
    }

    /// Observe the same phase and monotonic timestamp that feed the optional
    /// log sink. The callback runs on the caller and must not do I/O.
    pub fn start_observed(
        session: i64,
        provider: Kind,
        observer: impl Fn(Instant, Record) + Send + Sync + 'static,
    ) -> Self {
        Self::new(session, provider, Some(Box::new(observer)))
    }

    fn new(session: i64, provider: Kind, observer: Option<TurnObserver>) -> Self {
        let sink = SINK.get().cloned();
        #[cfg(any(test, feature = "test-support"))]
        let sink = TEST_SINK.with_borrow(Clone::clone).or(sink);
        let trace = Self(Arc::new(Turn {
            session,
            id: Uuid::new_v4(),
            provider,
            start: Instant::now(),
            stopped: OnceLock::new(),
            forced: AtomicBool::new(false),
            ended: AtomicBool::new(false),
            sink,
            observer,
        }));
        trace.record(Phase::TurnStart);
        trace
    }

    /// Bind an existing turn to synchronous Git or transport work on this thread.
    pub fn scope<T>(&self, run: impl FnOnce() -> T) -> T {
        struct Restore(Option<TurnTrace>);
        impl Drop for Restore {
            fn drop(&mut self) {
                CURRENT.replace(self.0.take());
            }
        }
        let _restore = Restore(CURRENT.replace(Some(self.clone())));
        run()
    }

    pub fn current() -> Option<Self> {
        CURRENT.with_borrow(Clone::clone)
    }

    pub fn forced_stop_requested(&self) -> bool {
        self.0.forced.load(Ordering::Relaxed)
    }

    pub fn record(&self, phase: Phase) {
        let turn = &self.0;
        let now = Instant::now();
        match phase {
            Phase::StopRequested if turn.stopped.set(now).is_err() => return,
            Phase::ForcedStop if turn.forced.swap(true, Ordering::Relaxed) => return,
            Phase::TurnEnded(_) if turn.ended.swap(true, Ordering::Relaxed) => return,
            _ => {}
        }
        if turn.sink.is_none() && turn.observer.is_none() {
            return;
        }
        let record = Record {
            at: SystemTime::now(),
            session: turn.session,
            turn: turn.id,
            provider: turn.provider,
            elapsed: now.saturating_duration_since(turn.start),
            since_stop: turn
                .stopped
                .get()
                .map(|stop| now.saturating_duration_since(*stop)),
            phase,
        };
        if let Some(observer) = &turn.observer {
            observer(now, record.clone());
        }
        if let Some(sink) = &turn.sink {
            sink(record);
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    static TEST_SINK: RefCell<Option<Observer>> = const { RefCell::new(None) };
}

/// Traces created in the scope retain its observer when sent to another thread.
#[cfg(any(test, feature = "test-support"))]
pub fn with_test_sink<T>(
    observer: impl Fn(Record) + Send + Sync + 'static,
    run: impl FnOnce() -> T,
) -> T {
    struct Restore(Option<Observer>);
    impl Drop for Restore {
        fn drop(&mut self) {
            TEST_SINK.replace(self.0.take());
        }
    }
    let _restore = Restore(TEST_SINK.replace(Some(Arc::new(observer))));
    run()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    #[test]
    fn stop_and_end_are_recorded_once_across_threads_and_a_late_process_exit_is_visible() {
        let (tx, rx) = channel();
        let trace = with_test_sink(
            move |record| tx.send(record).unwrap(),
            || TurnTrace::start(27, Kind::Claude),
        );
        trace.record(Phase::StopRequested);
        let worker = trace.clone();
        std::thread::spawn(move || {
            worker.record(Phase::StopRequested);
            worker.record(Phase::ForcedStop);
            worker.record(Phase::TurnEnded(Outcome::Interrupted));
        })
        .join()
        .unwrap();
        assert!(trace.forced_stop_requested());
        trace.record(Phase::ForcedStop);
        trace.record(Phase::TurnEnded(Outcome::Completed));
        trace.record(Phase::ProcessEnded {
            pid: 12,
            code: None,
            reason: ProcessEnd::ForcedStop,
            stderr_bytes: 41,
        });
        let records: Vec<_> = rx.try_iter().collect();
        assert_eq!(records.len(), 5);
        assert!(records
            .iter()
            .all(|r| r.turn == records[0].turn && r.session == 27));
        assert_eq!(records[0].phase, Phase::TurnStart);
        assert_eq!(records[0].since_stop, None);
        assert!(records[1..].iter().all(|r| r.since_stop.is_some()));
        assert_eq!(records[3].phase, Phase::TurnEnded(Outcome::Interrupted));
        assert!(records[4].to_string().contains(
            "phase=process_ended pid=12 reason=forced_stop stderr_bytes=41 exit_code=unknown since_stop_ms="
        ));
    }

    #[test]
    fn nested_trace_scopes_restore_the_worker_and_next_turn_gets_a_fresh_id() {
        let first = TurnTrace::start(42, Kind::Claude);
        let next = TurnTrace::start(42, Kind::Claude);
        assert_ne!(first.0.id, next.0.id);
        first.scope(|| {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                next.scope(|| {
                    assert_eq!(TurnTrace::current().unwrap().0.id, next.0.id);
                    panic!("end inner scope");
                })
            }));
            assert!(result.is_err());
            assert_eq!(TurnTrace::current().unwrap().0.id, first.0.id);
        });
        assert!(TurnTrace::current().is_none());
    }
}
