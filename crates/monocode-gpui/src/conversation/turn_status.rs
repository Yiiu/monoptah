use super::*;
use crate::runtime::{TurnLease, TurnProgress, turn_progress::TurnPhase};
use std::{future::Future as _, pin::pin, task::Poll};

impl Conversation {
    pub(crate) fn app_actions_read_only(&self) -> bool {
        self.app_read_only
            || self.settings.plan
            || self.settings.access == AccessMode::ReadOnly
            || self
                .turn_lease
                .as_ref()
                .is_some_and(TurnLease::app_actions_read_only)
    }

    pub(crate) fn turn_progress(&self) -> Option<TurnProgress> {
        if self.settings.mono.is_some() || self.is_remote() || self.cloud_location.located.is_some()
        {
            return None;
        }
        self.turn_lease.as_ref()?.progress(Instant::now())
    }

    pub(crate) fn copy_turn_diagnostics(&self, cx: &mut Context<Self>) {
        let text = self
            .turn_lease
            .as_ref()
            .or(self.last_turn_diagnostics.as_ref())
            .and_then(|lease| lease.diagnostics(Instant::now()));
        if let Some(text) = text {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
        }
    }

    pub(super) fn composer_provider_status(&self) -> Option<(SharedString, bool)> {
        if self.loading
            || self.settings.usage_limit.is_some()
            || (self.cloud_start_blocks() && self.status == "Loading conversation…")
        {
            return None;
        }
        if !self.needs_approval()
            && let Some(progress) = self.turn_progress()
            && let Some(reason) = progress.reason
        {
            return Some((reason.label().into(), progress.diagnostics));
        }
        (!self.busy && self.status != "Ready").then(|| {
            (
                self.status.clone().into(),
                self.last_turn_diagnostics.is_some(),
            )
        })
    }

    pub(super) fn observe_turn_progress(
        &mut self,
        lease: &TurnLease,
        prompt_row: Option<usize>,
        generation: u64,
        cx: &mut Context<Self>,
    ) {
        let Some(changes) = lease
            .progress_changes()
            .filter(|_| self.settings.mono.is_none())
        else {
            return;
        };
        let lease = lease.clone();
        self.turn_progress_task = Some(cx.spawn(async move |this, cx| {
            let mut previous = None;
            loop {
                let now = Instant::now();
                let Some(progress) = lease.progress(now) else {
                    return;
                };
                if previous != Some(progress) {
                    previous = Some(progress);
                    let current = this.update(cx, |this, cx| {
                        if this.submission_generation != generation {
                            return false;
                        }
                        let message_status = prompt_row.zip(progress.phase.message_status());
                        this.transcript.update(cx, |view, cx| {
                            view.prompt_delivery_status(message_status, cx);
                        });
                        cx.notify();
                        true
                    });
                    if !matches!(current, Ok(true)) {
                        return;
                    }
                }
                if progress.phase == TurnPhase::Ended {
                    return;
                }

                // One alarm at the phase's threshold. Future phase changes wake
                // the task immediately and replace the alarm.
                let change = pin!(changes.recv());
                let remaining = progress.wait_remaining(now);
                if let Some(remaining) = remaining {
                    let mut timer = pin!(cx.background_executor().timer(remaining));
                    let mut change = change;
                    if !std::future::poll_fn(|cx| match change.as_mut().poll(cx) {
                        Poll::Ready(result) => Poll::Ready(result.is_ok()),
                        Poll::Pending => timer.as_mut().poll(cx).map(|_| true),
                    })
                    .await
                    {
                        return;
                    }
                } else if change.await.is_err() {
                    return;
                }
            }
        }));
    }
}
