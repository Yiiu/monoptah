//! Release inactive transcript payloads while the composer and provider live on.
use super::*;

/// A restart can obtain the same exact receipt from Claude's local history.
/// An unacknowledged Steer has no local prompt row, so keep its message visible
/// until a runtime receipt can also add the row to its original turn.
pub(super) fn reconcile_claude_sends(
    store: &crate::runtime::Database,
    summary: &monocode_core::store::Session,
    environment: &std::collections::HashMap<String, String>,
) {
    use monocode_core::follow_up::{SendAttempt, SendState};

    let candidates = || {
        let db = locked(store)?;
        if db.cloud_location(summary.id)?.is_cloud() {
            return Ok(None);
        }
        Ok::<_, String>(Some((
            db.data_dir().map(Path::to_path_buf),
            db.send_attempts(summary.id)?,
        )))
    };
    let Ok(Some((root, attempts))) = candidates() else {
        return;
    };
    let mut bindings = std::collections::HashMap::<_, Vec<SendAttempt>>::new();
    for attempt in attempts {
        if attempt.provider == Kind::Claude.id()
            && attempt.state == SendState::Writing
            && !attempt.message.steer
            && let Some(binding) = &attempt.binding
        {
            bindings
                .entry((binding.clone(), attempt.settings.account_id.clone()))
                .or_default()
                .push(attempt);
        }
    }
    for ((binding, account), attempts) in bindings {
        let settings = monocode_core::agent::Settings {
            account: monocode_core::accounts::Profile {
                id: account,
                root: root.clone(),
            },
            environment: environment.clone(),
            ..Default::default()
        };
        let ids: Vec<_> = attempts.iter().map(|attempt| attempt.id.as_str()).collect();
        let evidence = monocode_core::provider::recover_claude_send_receipts(
            Path::new(&summary.cwd),
            &binding,
            &settings,
            &ids,
        );
        if evidence.is_empty() {
            continue;
        }
        let Ok(db) = locked(store) else { return };
        for attempt in attempts {
            if evidence.contains(&attempt.id)
                && let Err(error) = db.settle_send_attempt(
                    summary.id,
                    &attempt.message.id,
                    &attempt.id,
                    SendState::Delivered,
                )
            {
                eprintln!("Could not restore the Claude message receipt: {error}");
            }
        }
    }
}

pub(super) type HistoryAction = Box<dyn FnOnce(&mut Conversation, &mut Context<Conversation>)>;

/// Commit disk evidence only while the local binding and transcript it was
/// scanned for still match. Another load may already have appended the notice.
pub(super) fn finish_goal_recovery(
    db: &mut monocode_core::store::Store,
    id: i64,
    session: &str,
    cwd: &str,
    config: &Settings,
    history: &mut monocode_core::transcript::Transcript,
    notice: &GoalNotice,
) -> Result<(), String> {
    if db.cloud_location(id)?.is_cloud() {
        return Ok(());
    }
    let current = db.load(id)?;
    if current.rows != history.rows {
        *history = current;
        return Ok(());
    }
    let saved = db.agent_settings(id)?.unwrap_or_default();
    if saved.account.id != config.account.id
        || saved.environment.get("CLAUDE_CONFIG_DIR") != config.environment.get("CLAUDE_CONFIG_DIR")
        || !db.sessions()?.iter().any(|s| {
            s.id == id
                && s.provider == Kind::Claude.id()
                && s.provider_id.as_deref() == Some(session)
                && saved.worktree_cwd.as_deref().unwrap_or(&s.cwd) == cwd
        })
    {
        return Ok(());
    }
    let text = serde_json::to_string(notice).map_err(|e| e.to_string())?;
    let at = history.begin("goal");
    history.append(&text);
    if let Err(error) = db.write_rows(id, at, &history.rows[at..]) {
        history.rows.truncate(at);
        eprintln!("Could not save recovered Claude Goal state: {error}");
    }
    Ok(())
}

impl Conversation {
    pub(super) fn history_ready(&self) -> bool {
        self.loaded && !self.history_unloaded && !self.loading
    }
    /// Whether `settings` came from the store or the user. Before the first
    /// load they are only `Conversation::new`'s defaults (the current account
    /// selection, not the account the session ran on).
    pub(crate) fn settings_loaded(&self) -> bool {
        self.loaded
    }
    pub(crate) fn needs_history_restore(&self) -> bool {
        self.history_unloaded || self.loading || (!self.loaded && self.summary.has_messages)
    }
    pub(crate) fn defer_history_action(
        &mut self,
        action: impl FnOnce(&mut Conversation, &mut Context<Conversation>) + 'static,
        cx: &mut Context<Self>,
    ) {
        self.history_actions.push_back(Box::new(action));
        self.load(cx);
    }
    pub(super) fn run_history_actions(&mut self, cx: &mut Context<Self>) {
        self.flush_wake_send(cx);
        while self.history_ready() && !self.stopping && !self.editing_last_turn.pending() {
            let Some(action) = self.history_actions.pop_front() else {
                break;
            };
            action(self, cx);
        }
    }

    pub(super) fn preserve_new_composer(&self, cx: &gpui::App) -> bool {
        self.settings.mono.is_none()
            && (!self.input.read(cx).content.is_empty() || !self.attachments.is_empty())
    }
    pub(super) fn enqueue_restored_prompt(&mut self, prompt: String, cx: &mut Context<Self>) {
        // The accepted prompt predates this composer draft. Queue it without
        // taking any files the user attached while history was restoring.
        let attachments = std::mem::take(&mut self.attachments);
        self.attachments = std::mem::take(&mut self.settings.attachments);
        let mode = if self.settings.orchestrator {
            Some("orchestrator")
        } else if self.settings.plan {
            Some("plan")
        } else if self.settings.operator {
            Some("operator")
        } else {
            None
        };
        self.enqueue_follow_up(prompt, mode.map(str::to_owned), cx);
        self.attachments = attachments;
    }
    pub(crate) fn history_loaded(&self) -> bool {
        self.loaded && !self.history_unloaded
    }
    pub(crate) fn history_weight(&self, cx: &gpui::App) -> usize {
        self.transcript.read(cx).history_weight()
    }

    pub(super) fn history_preparation_anchor(&self, cx: &gpui::App) -> Option<usize> {
        self.pending_search
            .as_ref()
            .map(|(row, _)| *row)
            .or_else(|| self.transcript.read(cx).saved_history_anchor())
    }

    /// Paint a saved window while the authoritative history and write guard load.
    /// The window never becomes the Conversation's source or receives its actions.
    pub(super) fn load_history_preview(&self, cx: &mut Context<Self>) -> gpui::Task<()> {
        if self.settings.mono.is_some()
            || !self.summary.has_messages
            || self.pending_search.is_some()
        {
            return gpui::Task::ready(());
        }
        let store = self.store.clone();
        let id = self.summary.id;
        let anchor = self.transcript.read(cx).saved_history_anchor();
        let work = cx.background_executor().spawn(async move {
            let page = locked(&store).and_then(|db| {
                db.chunked_history_window(id, anchor, monocode_core::store::PAGE_TURNS)
            });
            page.ok().flatten().and_then(|(first, rows)| {
                (!rows.is_empty() && (first > 0 || anchor.is_some()))
                    .then(|| (first, crate::transcript::PreparedHistory::full(rows)))
            })
        });
        cx.spawn(async move |this, cx| {
            let Some((first, history)) = work.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                if !this.loading
                    || this.pending_search.is_some()
                    || !this.transcript.read(cx).source_rows().is_empty()
                {
                    return;
                }
                let preview = this.transcript.read(cx).loading_preview(first);
                this.history_preview = Some((
                    first,
                    cx.new(|cx| {
                        let mut preview = preview;
                        preview.install_prepared_history(history, cx);
                        preview
                    }),
                ));
                cx.notify();
            });
        })
    }

    pub(super) fn finish_history_preview(
        &mut self,
        history: Option<&crate::transcript::PreparedHistory>,
        cx: &mut Context<Self>,
    ) {
        if let Some((first, preview)) = self.history_preview.take() {
            if let Some(position) =
                history.and_then(|history| preview.read(cx).preview_position(first, history))
            {
                self.transcript
                    .update(cx, |view, _| view.set_history_position(position));
            }
            cx.notify();
        }
    }
    /// Only a settled, saved conversation can lose its reconstructible payload.
    /// Keep drafts, queued messages and their edits in the live entity, and pin
    /// their history so row positions remain valid during background saves.
    pub(crate) fn unload_history(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.history_loaded()
            || self.loading
            || self.busy
            || self.stopping
            || self.editing_last_turn.pending()
            || self
                .btw
                .as_ref()
                .is_some_and(|sheet| sheet.read(cx).is_open() || sheet.read(cx).is_running())
            || self.status != "Ready"
            || self.settings.mono.is_some()
            || self.account_switching
            || self.preparing_worktree
            || self.planning_orchestration
            || self.orchestration_plan.is_some()
            || self.orchestration_progress.is_some()
            || self.settings.usage_limit.is_some()
            || !self.history_actions.is_empty()
            || self.mono_ui.external.is_some()
            || self.controls.is_some()
            || self.needs_approval()
            || self.attaching
            || !self.attachments.is_empty()
            || !self.input.read(cx).content.is_empty()
            || self.input.read(cx).is_composing()
            || self.follow_ups.state.revision != self.follow_ups.persisted
            || !self.follow_ups.state.messages.is_empty()
            || self.follow_ups.state.draft.is_some()
            || self.follow_ups.edit.is_some()
            || self.follow_ups.sending.is_some()
            || self.follow_ups.requested.is_some()
            || self.pending_search.is_some()
            || self.response_request.is_some()
            || self.response_menu.is_some()
        {
            return false;
        }
        let suspended = self
            .transcript
            .update(cx, |view, cx| view.suspend_history(cx));
        self.history_unloaded = suspended;
        if suspended && self.is_remote() {
            self.release_remote_snapshot();
        }
        suspended
    }
    /// The retiring writer has been fenced. Recover its accepted message and rows
    /// together before allowing the next worker to choose its append position.
    fn resync_stopped_turn(&mut self, retry: bool, cx: &mut Context<Self>) {
        use monocode_core::follow_up::{DELIVERY_UNCONFIRMED, NOT_DELIVERED, SendState};

        self.loading = true;
        let id = self.summary.id;
        let store = self.store.clone();
        let mono = self.settings.mono.is_some();
        let view = self.transcript.read(cx);
        let (start, shown) = view.live_window_rows();
        let shown = shown.to_vec();
        let cursor = view.older_history_cursor();
        let sending = self.follow_ups.sending.clone();
        let stopped_turns = self.settings.turns.clone();
        let anchor = self.history_preparation_anchor(cx);
        let delay = retry.then(|| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(200))
        });
        let work = cx.background_executor().spawn(async move {
            if let Some(delay) = delay {
                delay.await;
            }
            let (history, before, delivery, attempts, binding, settings, recovery) = {
                let mut db = locked(&store)?;
                let mut history = db.load(id)?;
                let before = db.history_before(id)?;
                let binding = db.local_provider_binding(id)?;
                let settings = db.agent_settings(id)?.unwrap_or_default();
                // The retained final reply already owns this baseline. Its
                // transaction will persist the overlay once the store can write.
                let recovery = crate::runtime::recovery::overlay(&store, id, &mut history.rows);
                if recovery.is_none() && before == cursor {
                    let merged = reconcile_stopped_rows(&mut history.rows, start, &shown);
                    let cancelled =
                        cancel_stopped_tools(&mut history.rows, start, &shown, &settings.turns);
                    if let Some(changed) = merged.into_iter().chain(cancelled).min() {
                        db.write_rows(id, changed, &history.rows[changed..])?;
                    }
                }
                // The view's stopped receipt is saved only after the confirmed
                // provider binding is recovered. Apply its timestamps to this read too.
                if !db.uses_monocode_schema() {
                    history.restore_prompt_times(&stopped_turns);
                }
                let attempts = if mono {
                    Vec::new()
                } else {
                    db.send_attempts(id)?
                };
                let delivery = sending
                    .filter(|message| {
                        !attempts
                            .iter()
                            .any(|attempt| &attempt.message.id == message)
                    })
                    .map(|message| {
                        db.message_delivered(id, &message)
                            .map(|accepted| (message, accepted))
                    })
                    .transpose()?;
                (
                    history, before, delivery, attempts, binding, settings, recovery,
                )
            };
            Ok::<_, String>((
                crate::transcript::PreparedHistory::at(history.rows, mono, anchor),
                before,
                delivery,
                attempts,
                binding,
                settings,
                recovery,
            ))
        });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                this.loading = false;
                match result {
                    Ok((
                        history,
                        before,
                        delivery,
                        attempts,
                        (provider, provider_id),
                        settings,
                        recovery,
                    )) => {
                        // An incoming turn can have completed its handoff on disk before
                        // the view saw the update. Replaying that handoff would reset its
                        // newly captured session ID. A newer user selection owns its switch.
                        if this.summary.provider == provider
                            && this.settings.account.id == settings.account.id
                            && this.settings.revision == settings.revision
                            && this.settings.pending_provider_switch.is_some()
                            && settings.pending_provider_switch.is_none()
                        {
                            this.settings.pending_provider_switch = None;
                            this.settings.handoff = settings.handoff;
                        }
                        this.set_provider_binding(&provider, &settings.account.id, provider_id);
                        if let Some(pending) = settings.pending_provider_switch {
                            this.set_provider_binding(
                                &pending.from,
                                &pending.account.id,
                                pending.provider_id,
                            );
                        }
                        this.save_settings(cx);
                        let pager = this.history_pager();
                        this.transcript.update(cx, |view, cx| {
                            view.restore_prepared_history(history, cx);
                            view.set_history_pager(before, Some(pager));
                        });
                        if let Some((id, accepted)) = delivery {
                            if accepted {
                                this.follow_up_delivered(&id, cx);
                            } else {
                                this.stopped_before_receipt(&id, cx);
                            }
                        }
                        for attempt in attempts {
                            let mut message = attempt.message;
                            let error = match attempt.state {
                                SendState::Delivered | SendState::Discarded => {
                                    this.follow_up_delivered(&message.id, cx);
                                    continue;
                                }
                                SendState::Writing => DELIVERY_UNCONFIRMED,
                                SendState::Prepared | SendState::Rejected => NOT_DELIVERED,
                            };
                            message.error = Some(error.into());
                            this.restore_unsettled_send(message, cx);
                        }
                        this.recovering_stop = false;
                        this.history_unloaded = false;
                        this.status = FORCED_STOP_STATUS.into();
                        this.show_recovery_status(recovery, cx);
                        this.sync_review(cx);
                        if let Some((row, query)) = this.pending_search.take() {
                            this.reveal_search(row, query, cx);
                        }
                        this.run_history_actions(cx);
                        this.pump_follow_ups(cx);
                        this.mono_flush_external(cx);
                    }
                    Err(error) => {
                        this.status = error;
                        // A Send that arrived during this read already queued its action.
                        // Retry the read once, leaving the action in place until it succeeds.
                        if !retry
                            && (!this.history_actions.is_empty() || this.pending_search.is_some())
                        {
                            this.resync_stopped_turn(true, cx);
                        }
                    }
                }
                cx.emit(SessionChanged);
                cx.notify();
            });
        })
        .detach();
    }
    /// Restore only the payload. A history cache miss must not replace live
    /// settings, queued state, composer text, attachments or provider controls.
    pub(super) fn reload_history(&mut self, cx: &mut Context<Self>) {
        if self.is_remote() {
            self.refresh_remote_snapshot(cx);
            return;
        }
        if self.loading || !self.history_unloaded {
            return;
        }
        if self.recovering_stop {
            self.resync_stopped_turn(false, cx);
            return;
        }
        self.loading = true;
        let id = self.summary.id;
        let store = self.store.clone();
        let mono = self.settings.mono.is_some();
        let anchor = self.history_preparation_anchor(cx);
        let preview = self.load_history_preview(cx);
        let work = cx.background_executor().spawn(async move {
            preview.await;
            let (history, recovery) = crate::runtime::recovery::load_history(&store, id)?;
            let (turns, before) = {
                let store = locked(&store)?;
                (
                    store.agent_settings(id)?.unwrap_or_default().turns,
                    store.history_before(id)?,
                )
            };
            Ok::<_, String>((
                crate::transcript::PreparedHistory::at(history.rows, mono, anchor),
                turns,
                before,
                recovery,
            ))
        });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                this.finish_history_preview(
                    result.as_ref().ok().map(|(history, _, _, _)| history),
                    cx,
                );
                this.loading = false;
                match result {
                    Ok((history, turns, before, recovery)) => {
                        this.settings.turns = turns.clone();
                        let pager = this.history_pager();
                        this.transcript.update(cx, |view, cx| {
                            view.set_turns(turns);
                            view.restore_prepared_history(history, cx);
                            view.set_history_pager(before, Some(pager));
                        });
                        this.history_unloaded = false;
                        this.sync_review(cx);
                        this.show_recovery_status(recovery, cx);
                        if let Some((row, query)) = this.pending_search.take() {
                            this.reveal_search(row, query, cx);
                        }
                        this.run_history_actions(cx);
                        this.pump_follow_ups(cx);
                        this.mono_flush_external(cx);
                    }
                    Err(error) => this.status = error,
                }
                cx.emit(SessionChanged);
                cx.notify();
            });
        })
        .detach();
    }
    pub(super) fn show_recovery_status(
        &mut self,
        notice: Option<crate::runtime::recovery::PendingNotice>,
        cx: &mut Context<Self>,
    ) {
        self.status = match (self.status.starts_with(FORCED_STOP_STATUS), &notice) {
            (true, Some(n)) => format!("{FORCED_STOP_STATUS} · {}", n.status),
            (true, None) => FORCED_STOP_STATUS.into(),
            (false, Some(n)) => n.status.into(),
            (false, None) => "Ready".into(),
        };
        if let Some(notice) = notice {
            self.watch_reply_save(Some(notice), cx);
        }
    }

    // A settled journal can have been saved or superseded by a newer
    // history. Read the durable rows again before dismissing its warning.
    pub(super) fn watch_reply_save(
        &self,
        notice: Option<crate::runtime::recovery::PendingNotice>,
        cx: &mut Context<Self>,
    ) {
        let generation = self.submission_generation;
        let warning = self.status.clone();
        cx.spawn(async move |this, cx| {
            if let Some(notice) = notice {
                let _ = notice.settled.recv().await;
            }
            let _ = this.update(cx, |this, cx| {
                if this.submission_generation == generation
                    && !this.busy
                    && !this.loading
                    && this.status == warning
                    && crate::runtime::recovery::is_retained_status(&this.status)
                {
                    this.history_unloaded = true;
                    this.reload_history(cx);
                }
            });
        })
        .detach();
    }
}

/// Ordinary streaming rows can be painted before a save. Keep the unsaved suffix
/// (including a prompt's attachments) and longer streamed text. Saved tool states,
/// receipts and edits to rows already present in storage remain authoritative.
fn reconcile_stopped_rows(
    rows: &mut Vec<monocode_core::transcript::Row>,
    start: usize,
    shown: &[monocode_core::transcript::Row],
) -> Option<usize> {
    let prompt = shown.first().filter(|row| row.first && row.is_prompt())?;
    let stored = rows.get(start..)?;
    // Do not append rows belonging to a different turn if another window changed
    // the history. On a never-started turn there is no stored prompt to compare.
    if stored.len() > shown.len()
        || stored.first().is_some_and(|row| row != prompt)
        || stored
            .iter()
            .zip(shown)
            .any(|(a, b)| a.role != b.role || a.first != b.first)
    {
        return None;
    }
    let mut changed = None;
    for (offset, (saved, visible)) in rows[start..].iter_mut().zip(shown).enumerate() {
        if matches!(saved.role.as_str(), "assistant" | "reasoning")
            && visible.text.len() > saved.text.len()
            && visible.text.starts_with(&saved.text)
        {
            saved.text.clone_from(&visible.text);
            changed.get_or_insert(start + offset);
        }
    }
    let overlap = rows.len() - start;
    if overlap < shown.len() {
        changed.get_or_insert(rows.len());
        rows.extend_from_slice(&shown[overlap..]);
    }
    changed
}

/// A steer belongs to the original worker. A new prompt persisted by another
/// window does not. For an unseen follow-up consult its durable joined-turn receipt.
fn cancel_stopped_tools(
    rows: &mut [monocode_core::transcript::Row],
    start: usize,
    shown: &[monocode_core::transcript::Row],
    turns: &std::collections::HashMap<usize, monocode_core::agent::TurnInfo>,
) -> Option<usize> {
    let tail = rows.get_mut(start..)?;
    if !shown
        .first()
        .is_some_and(|r| r.is_prompt() && tail.first() == Some(r))
    {
        return None;
    }
    let mut end = tail.len();
    let unseen: Vec<_> = (1..end)
        .filter(|&i| tail[i].first && tail[i].is_prompt() && shown.get(i) != Some(&tail[i]))
        .collect();
    if !unseen.is_empty() {
        let receipt =
            |i: usize| start + i + tail[i..].iter().take_while(|row| row.is_prompt()).count();
        let root = receipt(0);
        end = unseen
            .into_iter()
            .find(|&i| turns.get(&receipt(i)).and_then(|info| info.joined_turn) != Some(root))
            .unwrap_or(end);
    }
    let mut changed = None;
    for (i, row) in tail[..end].iter_mut().enumerate() {
        if row.cancel_running_tool() {
            changed.get_or_insert(start + i);
        }
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;
    use monocode_core::{store::Store, transcript::Row};
    use std::sync::Mutex;

    #[gpui::test]
    fn saving_a_retained_reply_clears_only_the_warning_for_its_turn(cx: &mut TestAppContext) {
        use crate::runtime::recovery::{PendingNotice, REPLY_IN_MEMORY};
        let mut store = Store::open(Path::new(":memory:")).unwrap();
        let session = store.create("claude", "/project").unwrap();
        let row = Row {
            role: "assistant".into(),
            text: "Recovered reply".into(),
            first: true,
            sent_at: None,
        };
        store
            .write_rows(session.id, 0, std::slice::from_ref(&row))
            .unwrap();
        let chat = cx.new(|cx| Conversation::new(session, Arc::new(Mutex::new(store)), cx));
        let watch = |cx: &mut TestAppContext| {
            let (saved, settled) = async_channel::bounded(1);
            chat.update(cx, |chat, cx| {
                chat.loaded = true;
                chat.show_recovery_status(
                    Some(PendingNotice {
                        status: REPLY_IN_MEMORY,
                        settled,
                    }),
                    cx,
                );
            });
            saved
        };
        let saved = watch(cx);
        drop(saved);
        cx.run_until_parked();
        chat.read_with(cx, |chat, cx| {
            assert_eq!(chat.status, "Ready");
            assert_eq!(chat.transcript.read(cx).source_rows(), &[row]);
        });
        let old_save = watch(cx);
        chat.update(cx, |chat, _| chat.submission_generation += 1);
        drop(old_save);
        cx.run_until_parked();
        chat.read_with(cx, |chat, _| assert_eq!(chat.status, REPLY_IN_MEMORY));
    }

    #[gpui::test]
    fn history_eviction_keeps_live_state_and_pins_drafts_running_and_failed_saves(
        cx: &mut TestAppContext,
    ) {
        let store = Store::open(Path::new(":memory:")).unwrap();
        let session = store.create("codex", "/project").unwrap();
        let chat = cx.new(|cx| Conversation::new(session, Arc::new(Mutex::new(store)), cx));
        chat.update(cx, |chat, cx| {
            chat.loaded = true;
            chat.status = "Ready".into();
            chat.settings.revision = 7;
            chat.settings.model = Some("chosen-model".into());
            chat.transcript.update(cx, |view, cx| {
                view.visible(false, cx);
                view.patch(
                    0,
                    vec![Row {
                        role: "assistant".into(),
                        text: "Saved answer".into(),
                        first: true,
                        sent_at: None,
                    }],
                    cx,
                );
            });
            chat.busy = true;
            assert!(!chat.unload_history(cx));
            chat.busy = false;
            chat.status = "Could not save history".into();
            assert!(!chat.unload_history(cx));
            chat.status = "Ready".into();
            chat.attachments.push("/tmp/unsent-image.png".into());
            assert!(!chat.unload_history(cx));
            chat.attachments.clear();
            chat.input
                .update(cx, |input, cx| input.set_text("Unsent draft".into(), cx));
            assert!(!chat.unload_history(cx));
            assert_eq!(chat.input.read(cx).content, "Unsent draft");
            chat.input
                .update(cx, |input, cx| input.set_text(String::new(), cx));
            chat.follow_ups.state.revision = 2;
            chat.follow_ups.persisted = 1;
            assert!(!chat.unload_history(cx));
            chat.follow_ups.persisted = 2;
            assert!(chat.unload_history(cx));
            assert!(!chat.history_loaded());
            assert!(chat.loaded, "composer/settings lifecycle remains loaded");
            assert_eq!(chat.settings.revision, 7);
            assert_eq!(chat.settings.model.as_deref(), Some("chosen-model"));
            assert_eq!(chat.follow_ups.state.revision, 2);
            assert_eq!(chat.history_weight(cx), 0);
        });
    }

    #[gpui::test]
    fn hidden_mutations_wait_for_history_without_changing_settings_or_receipts(
        cx: &mut TestAppContext,
    ) {
        let store = Store::open(Path::new(":memory:")).unwrap();
        let session = store.create("codex", "/project").unwrap();
        let chat = cx.new(|cx| Conversation::new(session, Arc::new(Mutex::new(store)), cx));
        chat.update(cx, |chat, cx| {
            chat.loaded = true;
            chat.history_unloaded = true;
            // Keep the test's restore under its own control; no provider runs.
            chat.loading = true;
            chat.settings.revision = 17;
            chat.settings.mono_message_id = Some("delivery-receipt".into());
            chat.model = Some("original-model".into());
            chat.input
                .update(cx, |input, cx| input.set_text("Unsent draft".into(), cx));
            let transfer = Settings {
                revision: 99,
                model: Some("new-model".into()),
                ..Default::default()
            };
            chat.quick_submit("Queued API prompt".into(), transfer, cx);
            assert!(!chat.busy);
            assert_eq!(chat.settings.revision, 17);
            assert_eq!(chat.model.as_deref(), Some("original-model"));
            assert_eq!(
                chat.settings.mono_message_id.as_deref(),
                Some("delivery-receipt")
            );
            assert_eq!(chat.input.read(cx).content, "Unsent draft");
            assert_eq!(chat.history_actions.len(), 1);
            assert!(!chat.ready_for_external(cx));
            assert!(chat.mono_post("assistant", "Report".into(), cx).is_err());
            assert!(chat.transcript.read(cx).source_rows().is_empty());
            // Replace the launch intent with observable, provider-free work to
            // verify FIFO actions cannot run against the empty suspended view.
            chat.history_actions.clear();
            chat.defer_history_action(
                |chat, cx| {
                    assert_eq!(
                        chat.transcript.read(cx).source_rows()[0].text,
                        "Restored history"
                    );
                    chat.settings.revision += 1;
                },
                cx,
            );
            chat.defer_history_action(
                |chat, _| {
                    assert_eq!(chat.settings.revision, 18);
                    chat.settings.revision += 1;
                },
                cx,
            );
            chat.run_history_actions(cx);
            assert_eq!(chat.settings.revision, 17);
            assert_eq!(chat.history_actions.len(), 2);
            chat.transcript.update(cx, |view, cx| {
                view.restore_history(
                    vec![Row {
                        role: "user".into(),
                        text: "Restored history".into(),
                        first: true,
                        sent_at: None,
                    }],
                    cx,
                )
            });
            chat.history_unloaded = false;
            chat.loading = false;
            chat.run_history_actions(cx);
            assert_eq!(chat.settings.revision, 19);
            assert!(chat.history_actions.is_empty());
            assert_eq!(
                chat.settings.mono_message_id.as_deref(),
                Some("delivery-receipt")
            );
            chat.follow_ups.state.paused = true;
            chat.attachments.push("/tmp/new-composer-image.png".into());
            assert!(chat.preserve_new_composer(cx));
            chat.enqueue_restored_prompt("Accepted before restore".into(), cx);
            assert_eq!(chat.input.read(cx).content, "Unsent draft");
            assert_eq!(
                chat.attachments,
                vec![std::path::PathBuf::from("/tmp/new-composer-image.png")]
            );
            assert_eq!(
                chat.follow_ups.state.messages[0].text,
                "Accepted before restore"
            );
            assert!(chat.follow_ups.state.messages[0].attachments.is_empty());
        });
    }

    #[gpui::test]
    fn restored_external_prompt_keeps_its_files_separate_from_new_composer_files(
        cx: &mut TestAppContext,
    ) {
        let store = Store::open(Path::new(":memory:")).unwrap();
        let session = store.create("codex", "/project").unwrap();
        let chat = cx.new(|cx| Conversation::new(session, Arc::new(Mutex::new(store)), cx));
        chat.update(cx, |chat, cx| {
            chat.loaded = true;
            chat.follow_ups.state.paused = true;
            chat.input
                .update(cx, |input, cx| input.set_text("New draft".into(), cx));
            chat.attachments.push("/tmp/new-draft.png".into());
            chat.settings
                .attachments
                .push("/tmp/accepted-prompt.png".into());
            chat.enqueue_restored_prompt("Accepted prompt".into(), cx);
            assert_eq!(chat.input.read(cx).content, "New draft");
            assert_eq!(
                chat.attachments,
                vec![std::path::PathBuf::from("/tmp/new-draft.png")]
            );
            assert!(chat.settings.attachments.is_empty());
            let queued = &chat.follow_ups.state.messages[0];
            assert_eq!(queued.text, "Accepted prompt");
            assert_eq!(
                queued.attachments,
                vec![std::path::PathBuf::from("/tmp/accepted-prompt.png")]
            );
            assert!(!chat.busy);
        });
    }
}
