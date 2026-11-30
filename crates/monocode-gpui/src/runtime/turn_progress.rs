//! Presentable phases derived from the same payload-free observations as native.log.
use monocode_core::{
    provider::Kind,
    turn_log::{Phase, Record},
};
use std::{
    collections::VecDeque,
    fmt::Write as _,
    sync::Mutex,
    time::{Duration, Instant},
};

const STAGE_DELAY: Duration = Duration::from_secs(2);
const FIRST_REPLY_DELAY: Duration = Duration::from_secs(60);
const TRACE_CAPACITY: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TurnPhase {
    Preparing,
    WaitingForCheckpoint,
    CreatingCheckpoint,
    StartingProvider(Kind),
    ResumingClaude,
    ResumingCodex,
    Sending,
    WaitingForCodexAcceptance,
    WaitingForReply(Kind),
    Responding,
    Finishing,
    SavingReply,
    WaitingForCheckpointFinish,
    SavingCheckpoint,
    Stopping,
    Ended,
}

impl TurnPhase {
    fn wait_threshold(self) -> Option<Duration> {
        Some(match self {
            Self::WaitingForReply(_) => FIRST_REPLY_DELAY,
            Self::Responding | Self::Ended => return None,
            Self::Stopping => Duration::ZERO,
            _ => STAGE_DELAY,
        })
    }

    pub(crate) fn message_status(self) -> Option<MessageStatus> {
        let (label, pending) = match self {
            Self::Preparing
            | Self::WaitingForCheckpoint
            | Self::CreatingCheckpoint
            | Self::StartingProvider(_)
            | Self::ResumingClaude
            | Self::ResumingCodex => ("Preparing…", true),
            Self::Sending => ("Sending…", true),
            Self::WaitingForCodexAcceptance => ("Waiting for Codex confirmation…", true),
            Self::WaitingForReply(Kind::Claude) => ("Written to Claude", false),
            Self::WaitingForReply(Kind::Codex) => ("Accepted by Codex", false),
            _ => return None,
        };
        Some(MessageStatus { label, pending })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct MessageStatus {
    pub(crate) label: &'static str,
    pub(crate) pending: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct WaitReason(TurnPhase);

impl WaitReason {
    pub(crate) fn label(self) -> &'static str {
        use TurnPhase::*;
        match self.0 {
            Preparing => "Preparing conversation…",
            WaitingForCheckpoint => "Waiting for Git checkpoint…",
            CreatingCheckpoint => "Creating Git checkpoint…",
            StartingProvider(Kind::Claude) => "Starting Claude…",
            StartingProvider(Kind::Codex) => "Starting Codex…",
            StartingProvider(_) => "Starting agent…",
            ResumingClaude => "Resuming Claude…",
            ResumingCodex => "Resuming Codex…",
            Sending => "Sending message…",
            WaitingForCodexAcceptance => "Waiting for Codex confirmation…",
            WaitingForReply(Kind::Claude) => "No reply from Claude yet",
            WaitingForReply(Kind::Codex) => "No reply from Codex yet",
            WaitingForReply(_) => "Waiting for a reply…",
            Finishing => "Finishing this turn…",
            SavingReply => "Saving reply…",
            WaitingForCheckpointFinish => "Waiting to save Git checkpoint…",
            SavingCheckpoint => "Saving Git checkpoint…",
            Stopping => "Stopping…",
            Responding | Ended => unreachable!("only phases with a wait threshold produce reasons"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TurnProgress {
    pub(crate) phase: TurnPhase,
    pub(crate) reason: Option<WaitReason>,
    pub(crate) since: Instant,
    pub(crate) diagnostics: bool,
}

impl TurnProgress {
    pub(crate) fn wait_remaining(self, now: Instant) -> Option<Duration> {
        self.phase
            .wait_threshold()?
            .checked_sub(now.saturating_duration_since(self.since))
            .filter(|remaining| !remaining.is_zero())
    }
}

#[derive(Default, Debug)]
struct Timeline {
    phase: Option<(TurnPhase, Instant)>,
    records: VecDeque<(Instant, Record)>,
}

#[derive(Debug)]
pub(super) struct ProgressState {
    timeline: Mutex<Timeline>,
    changed: async_channel::Sender<()>,
    changes: async_channel::Receiver<()>,
}

impl ProgressState {
    pub(super) fn new() -> Self {
        let (changed, changes) = async_channel::bounded(1);
        Self {
            timeline: Mutex::default(),
            changed,
            changes,
        }
    }

    pub(super) fn changes(&self) -> async_channel::Receiver<()> {
        self.changes.clone()
    }

    pub(super) fn observe(&self, at: Instant, record: Record) {
        use TurnPhase::*;
        let mut timeline = self.timeline.lock().unwrap_or_else(|err| err.into_inner());
        let phase = timeline.phase.map(|(phase, _)| phase);
        let next = match record.phase {
            Phase::TurnStart | Phase::PromptPrepareStart => Some(Preparing),
            Phase::CheckpointStart => Some(WaitingForCheckpoint),
            Phase::CheckpointAcquired => Some(CreatingCheckpoint),
            Phase::ProviderResolveStart | Phase::ProviderRunStart | Phase::ProviderStart => {
                Some(StartingProvider(record.provider))
            }
            Phase::ClaudeResumeStart => Some(ResumingClaude),
            Phase::CodexThreadRequest { resume: true } => Some(ResumingCodex),
            Phase::CodexThreadRequest { resume: false } => Some(StartingProvider(Kind::Codex)),
            Phase::PromptWriteStart => Some(Sending),
            Phase::PromptWritten if record.provider == Kind::Codex => {
                Some(WaitingForCodexAcceptance)
            }
            Phase::PromptWritten => Some(WaitingForReply(record.provider)),
            Phase::CodexTurnAccepted if phase != Some(Responding) => {
                Some(WaitingForReply(Kind::Codex))
            }
            Phase::FirstResponse => Some(Responding),
            Phase::ReplySaveStart {
                reply_completed: true,
            } => Some(SavingReply),
            Phase::ProviderCompleted | Phase::FinalizeStart => Some(Finishing),
            Phase::CheckpointFinishEnd
            | Phase::CheckpointFinishTimedOut
            | Phase::CheckpointFinishFailed
            | Phase::ReplySaveEnd { .. } => Some(Finishing),
            Phase::CheckpointFinishStart => Some(WaitingForCheckpointFinish),
            Phase::CheckpointFinishAcquired => Some(SavingCheckpoint),
            Phase::StopRequested | Phase::ForcedStop => Some(Stopping),
            Phase::TurnEnded(_) | Phase::RoutedToHost => Some(Ended),
            _ => None,
        };
        if timeline.records.len() == TRACE_CAPACITY {
            timeline.records.pop_front();
        }
        timeline.records.push_back((at, record));
        if let Some(next) = next
            && phase != Some(next)
            && phase != Some(Ended)
            && (phase != Some(Stopping) || next == Ended)
            && (matches!(next, Stopping | Ended)
                || timeline.phase.is_none_or(|(_, since)| at >= since))
        {
            timeline.phase = Some((next, at));
            drop(timeline);
            // A slow view can always read the newest snapshot. Never wait for it.
            let _ = self.changed.try_send(());
        }
    }

    pub(super) fn progress(&self, now: Instant) -> Option<TurnProgress> {
        let timeline = self.timeline.lock().unwrap_or_else(|err| err.into_inner());
        let (phase, since) = timeline.phase?;
        let reason = phase
            .wait_threshold()
            .filter(|threshold| now.saturating_duration_since(since) >= *threshold)
            .map(|_| WaitReason(phase));
        Some(TurnProgress {
            phase,
            since,
            reason,
            diagnostics: reason.is_some(),
        })
    }

    pub(super) fn diagnostics(&self, now: Instant) -> Option<String> {
        let mut records = {
            let timeline = self.timeline.lock().unwrap_or_else(|err| err.into_inner());
            timeline.records.iter().cloned().collect::<Vec<_>>()
        };
        records.sort_by_key(|(at, _)| *at);
        let mut report = String::new();
        for (index, (at, record)) in records.iter().enumerate() {
            let following = records.get(index + 1).map_or_else(
                || {
                    if matches!(record.phase, Phase::TurnEnded(_)) {
                        *at
                    } else {
                        now
                    }
                },
                |(next, _)| *next,
            );
            let duration = following.saturating_duration_since(*at);
            let _ = writeln!(report, "{record} duration_ms={}", duration.as_millis());
        }
        (!report.is_empty()).then_some(report)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use monocode_core::{agent_status::Outcome, turn_log::TurnTrace};
    use std::sync::Arc;

    #[test]
    fn waits_use_actual_boundaries_and_stop_ignores_late_output() {
        let state = Arc::new(ProgressState::new());
        let tracker = state.clone();
        let trace = TurnTrace::start_observed(19, Kind::Claude, move |at, record| {
            tracker.observe(at, record);
        });
        for (observation, phase, delay, text) in [
            (
                Phase::CheckpointStart,
                TurnPhase::WaitingForCheckpoint,
                STAGE_DELAY,
                "Waiting for Git checkpoint…",
            ),
            (
                Phase::CheckpointAcquired,
                TurnPhase::CreatingCheckpoint,
                STAGE_DELAY,
                "Creating Git checkpoint…",
            ),
            (
                Phase::ClaudeResumeStart,
                TurnPhase::ResumingClaude,
                STAGE_DELAY,
                "Resuming Claude…",
            ),
            (
                Phase::PromptWritten,
                TurnPhase::WaitingForReply(Kind::Claude),
                FIRST_REPLY_DELAY,
                "No reply from Claude yet",
            ),
            (
                Phase::ReplySaveStart {
                    reply_completed: true,
                },
                TurnPhase::SavingReply,
                STAGE_DELAY,
                "Saving reply…",
            ),
        ] {
            trace.record(observation);
            let progress = state.progress(Instant::now()).unwrap();
            assert_eq!(progress.phase, phase);
            assert_eq!(progress.reason, None);
            assert_eq!(progress.wait_remaining(progress.since), Some(delay));
            let visible = state.progress(progress.since + delay).unwrap();
            assert_eq!(visible.reason.unwrap().label(), text);
            assert!(visible.diagnostics);
        }
        trace.record(Phase::StopRequested);
        trace.record(Phase::FirstResponse);
        let stopping = state.progress(Instant::now()).unwrap();
        assert_eq!(stopping.phase, TurnPhase::Stopping);
        assert_eq!(stopping.reason.unwrap().label(), "Stopping…");
        trace.record(Phase::TurnEnded(Outcome::Interrupted));
        trace.record(Phase::PromptWritten);
        let ended = state.progress(Instant::now()).unwrap();
        assert_eq!(ended.phase, TurnPhase::Ended);
        assert_eq!(ended.reason, None);
    }

    #[test]
    fn stop_and_terminal_observations_win_even_if_their_callbacks_arrive_late() {
        let state = Arc::new(ProgressState::new());
        let tracker = state.clone();
        let began = Instant::now();
        let trace = TurnTrace::start_observed(21, Kind::Claude, move |_, record| {
            let delay = match record.phase {
                Phase::FirstResponse => 30,
                Phase::StopRequested => 20,
                Phase::TurnEnded(_) => 10,
                _ => 0,
            };
            tracker.observe(began + Duration::from_millis(delay), record);
        });
        trace.record(Phase::FirstResponse);
        trace.record(Phase::StopRequested);
        assert_eq!(
            state
                .progress(began + Duration::from_millis(50))
                .unwrap()
                .phase,
            TurnPhase::Stopping
        );
        trace.record(Phase::TurnEnded(Outcome::Interrupted));
        assert_eq!(
            state
                .progress(began + Duration::from_millis(50))
                .unwrap()
                .phase,
            TurnPhase::Ended
        );
    }

    #[test]
    fn a_codex_handshake_does_not_end_a_wait_for_real_output() {
        let state = Arc::new(ProgressState::new());
        let tracker = state.clone();
        let trace = TurnTrace::start_observed(20, Kind::Codex, move |at, record| {
            tracker.observe(at, record);
        });
        trace.record(Phase::PromptWritten);
        assert_eq!(
            state.progress(Instant::now()).unwrap().phase,
            TurnPhase::WaitingForCodexAcceptance
        );
        trace.record(Phase::CodexTurnAccepted);
        let accepted = state.progress(Instant::now()).unwrap();
        trace.record(Phase::FirstFrame);
        assert_eq!(
            state
                .progress(accepted.since + FIRST_REPLY_DELAY)
                .unwrap()
                .reason
                .unwrap()
                .label(),
            "No reply from Codex yet"
        );
        trace.record(Phase::FirstResponse);
        trace.record(Phase::CodexTurnAccepted);
        let responding = state.progress(Instant::now()).unwrap();
        assert_eq!(responding.phase, TurnPhase::Responding);
        assert_eq!(responding.reason, None);
    }
}
