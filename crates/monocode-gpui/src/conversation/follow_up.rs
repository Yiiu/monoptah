//! Composer.tsx / MessageQueue.tsx's durable follow-ups and saved user draft.
use super::*;
use monocode_core::follow_up::{Message, State};

fn trace(session: i64, message: &str, stage: &str) {
    if std::env::var_os("MONOCODE_NATIVE_TRACE").is_some() {
        eprintln!("follow-up session={session} message={message} stage={stage}");
    }
}

#[derive(Default)]
pub(super) struct FollowUps {
    pub state: State,
    pub motion: super::composer_shelf::Motion,
    pub persisted: u64,
    pub sending: Option<String>,
    // A new turn commits its initial prompt before contacting the provider.
    // A steer can reach the provider before its receipt is committed.
    sending_as_turn: bool,
    pub requested: Option<String>,
    pub continuations: std::collections::VecDeque<String>,
    pub resuming: bool,
    pub ready: bool,
    pub draft_selected: bool,
    pub edit: Option<QueueEdit>,
}
pub(super) struct QueueEdit {
    id: String,
    input: Entity<input::Input>,
    _submit: Subscription,
}

#[derive(Clone)]
struct QueuedDrag {
    session: i64,
    id: String,
    label: String,
}

impl gpui::Render for QueuedDrag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .max_w(px(280.))
            .rounded_md()
            .bg(floating_fill())
            .border_1()
            .border_color(content(0.15))
            .px_2()
            .py_1()
            .text_size(px(12.))
            .text_color(content(0.85))
            .truncate()
            .child(self.label.clone())
    }
}

impl Conversation {
    pub(super) fn draft_active(&self, cx: &gpui::App) -> bool {
        self.follow_ups.draft_selected
            || monocode_core::composer::consume_command(&self.input.read(cx).content, "draft")
                .is_some()
    }
    pub(super) fn message(
        &mut self,
        text: String,
        mut attachments: Vec<std::path::PathBuf>,
        mode: Option<String>,
        cx: &gpui::App,
    ) -> Message {
        static SEQUENCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let prepared = self.completion.read(cx).prepare_prompt(&text);
        let images = self.completion.read(cx).today_turn_images(
            &text,
            &attachments,
            !self.settings.internal_message,
        );
        attachments.extend(images);
        Message {
            prepared_prompt: (prepared != text).then_some(prepared),
            id: format!(
                "composer-{}-{}-{}",
                self.summary.id,
                monocode_core::time::now_ms(),
                SEQUENCE.fetch_add(1, Ordering::Relaxed)
            ),
            text,
            attachments,
            mode,
            ..Default::default()
        }
    }
    pub(super) fn save_follow_ups(&mut self, cx: &mut Context<Self>) {
        self.follow_ups.state.revision += 1;
        let mut snapshot = self.follow_ups.state.clone();
        // The prompt held for a cloud create belongs to the session being created, never to
        // this local draft: it is shown but not stored, and put back after the save.
        let held = self
            .cloud_draft
            .as_ref()
            .and_then(|draft| draft.queued.clone())
            .and_then(|id| {
                let at = snapshot.messages.iter().position(|m| m.id == id)?;
                Some((at, snapshot.messages.remove(at)))
            });
        let revision = snapshot.revision;
        let store = self.store.clone();
        let id = self.summary.id;
        let work = cx.background_executor().spawn(async move {
            let directory = locked(&store)?.data_dir().map(Path::to_path_buf);
            snapshot.retain_attachments(id, directory.as_deref())?;
            locked(&store)?.save_follow_ups(id, &snapshot)?;
            Ok::<_, String>(snapshot)
        });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(snapshot) => {
                        if this.follow_ups.state.revision == revision {
                            this.follow_ups.state = snapshot;
                            // Only while the create still holds it: once it finished the prompt
                            // belongs to the new session (or the composer), not this queue.
                            if let Some((at, message)) = held
                                && this
                                    .cloud_draft
                                    .as_ref()
                                    .is_some_and(|d| d.queued.as_deref() == Some(&message.id))
                                && !this
                                    .follow_ups
                                    .state
                                    .messages
                                    .iter()
                                    .any(|m| m.id == message.id)
                            {
                                let at = at.min(this.follow_ups.state.messages.len());
                                this.follow_ups.state.messages.insert(at, message);
                            }
                            let draft = this.follow_ups.state.draft.clone();
                            this.transcript
                                .update(cx, |view, cx| view.set_saved_draft(draft, cx));
                        }
                        this.follow_ups.persisted = this.follow_ups.persisted.max(revision);
                        if let Some(id) = &this.follow_ups.requested
                            && this.follow_ups.persisted >= this.follow_ups.state.revision
                        {
                            trace(this.summary.id, id, "queue-saved");
                        }
                        this.pump_follow_ups(cx);
                    }
                    Err(error) if this.follow_ups.state.revision == revision => {
                        this.follow_ups.state.paused = true;
                        this.status = format!("Could not save messages: {error}");
                        if let Some(head) = this.follow_ups.state.messages.first_mut()
                            && !head.delivery_unconfirmed()
                        {
                            head.error = Some(this.status.clone());
                        }
                    }
                    Err(_) => {}
                }
                cx.emit(SessionChanged);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    pub(super) fn enqueue_follow_up(
        &mut self,
        prompt: String,
        mode: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.enqueue_follow_up_inverted(prompt, mode, false, cx);
    }
    /// Whether a plain follow-up sent now steers the turn rather than queuing;
    /// `invert` flips the preference, as Cmd+Enter does.
    pub(super) fn steers_follow_up(&self, invert: bool, cx: &gpui::App) -> bool {
        let prefers_steer = cx
            .try_global::<crate::settings::Preferences>()
            .is_none_or(|prefs| prefs.follow_up == "steer");
        // Once the agent has answered and only background work is left, which
        // may never end (a dev server), queuing would park the message behind
        // it, so hand it to the agent now.
        (prefers_steer != invert || !self.background.tasks.is_empty())
            && Kind::from_id(&self.summary.provider).can_steer()
            && !self
                .turn_lease
                .as_ref()
                .is_some_and(|lease| lease.finishing())
    }
    /// `invert` flips the follow-up preference for this message (Cmd+Enter).
    pub(super) fn enqueue_follow_up_inverted(
        &mut self,
        prompt: String,
        mode: Option<String>,
        invert: bool,
        cx: &mut Context<Self>,
    ) {
        let attachments = std::mem::take(&mut self.attachments);
        let mut message = self.message(prompt, attachments, mode, cx);
        message.steer = message.can_steer() && self.steers_follow_up(invert, cx);
        if invert && self.busy && message.steer {
            self.follow_ups.requested = Some(message.id.clone());
        }
        self.queue_message(message, cx);
    }
    pub(super) fn continue_after_stop(&mut self, id: String) {
        self.follow_ups.continuations.push_back(id);
        if self.follow_ups.requested.is_none() {
            self.follow_ups.requested = self.follow_ups.continuations.front().cloned();
        }
    }
    pub(super) fn queue_message(&mut self, message: Message, cx: &mut Context<Self>) {
        let index = self.follow_ups.state.messages.len();
        self.insert_queue_message(message, index, cx);
    }

    pub(super) fn insert_queue_message(
        &mut self,
        message: Message,
        index: usize,
        cx: &mut Context<Self>,
    ) {
        self.follow_ups.motion.insert(
            &message.id,
            self.follow_ups.state.messages.is_empty(),
            !cx.reduce_motion(),
        );
        self.follow_ups.state.messages.insert(index, message);
        self.save_follow_ups(cx);
    }
    pub(super) fn restore_unsettled_send(&mut self, message: Message, cx: &mut Context<Self>) {
        if let Some(queued) = self
            .follow_ups
            .state
            .messages
            .iter()
            .find(|queued| queued.id == message.id)
        {
            if (queued.error != message.error
                || self.follow_ups.sending.as_ref() == Some(&message.id))
                && let Some(error) = message.error
            {
                self.fail_follow_up(&message.id, error, cx);
            }
        } else {
            self.follow_ups.state.paused = true;
            self.queue_message(message, cx);
        }
    }
    pub(super) fn save_message_draft(&mut self, cx: &mut Context<Self>) {
        if self.is_remote() {
            self.remote_save_draft(cx);
            return;
        }
        if self.needs_history_restore() {
            self.defer_history_action(|this, cx| this.save_message_draft(cx), cx);
            return;
        }
        if self.busy
            || self.follow_ups.state.draft.is_some()
            || !self.loaded
            || self.attaching
            || self.input.read(cx).is_composing()
        {
            return;
        }
        let raw = self.input.read(cx).content.to_string();
        let text = monocode_core::composer::consume_command(&raw, "draft")
            .unwrap_or(&raw)
            .to_owned();
        if text.trim().is_empty() && self.attachments.is_empty() {
            return;
        }
        self.input.update(cx, |i, cx| i.set_text(String::new(), cx));
        let attachments = std::mem::take(&mut self.attachments);
        let mut message = self.message(text, attachments, None, cx);
        message.at = self.transcript.read(cx).source_rows().len();
        if self.summary.title.starts_with("New ") {
            self.summary.title = message
                .label()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .chars()
                .take(42)
                .collect();
            let (store, id, title) = (
                self.store.clone(),
                self.summary.id,
                self.summary.title.clone(),
            );
            cx.background_executor()
                .spawn(async move {
                    let _ = locked(&store).and_then(|s| s.title(id, &title));
                })
                .detach();
        }
        if !self.summary.has_messages {
            self.composer_motion.capture(self.composer_anchor.get());
        }
        self.summary.has_messages = true;
        self.follow_ups.draft_selected = false;
        self.settings.plan = false;
        self.settings.operator = false;
        self.settings.orchestrator = false;
        self.save_settings(cx);
        self.follow_ups.state.draft = Some(message.clone());
        self.transcript
            .update(cx, |view, cx| view.introduce_saved_draft(message, cx));
        self.completion
            .update(cx, |completion, cx| completion.dismiss(cx));
        self.save_follow_ups(cx);
        cx.emit(SessionChanged);
    }
    pub(super) fn draft_action(&mut self, send: bool, cx: &mut Context<Self>) {
        if self.is_remote() {
            self.remote_draft_action(send, cx);
            return;
        }
        if self.needs_history_restore() {
            self.defer_history_action(move |this, cx| this.draft_action(send, cx), cx);
            return;
        }
        if send && (!self.loaded || self.preparing_worktree) {
            return;
        }
        let Some(mut message) = self.follow_ups.state.draft.take() else {
            return;
        };
        if send {
            message.steer = cx
                .try_global::<crate::settings::Preferences>()
                .is_none_or(|prefs| prefs.follow_up == "steer")
                && Kind::from_id(&self.summary.provider).can_steer();
            if !self.busy {
                self.follow_ups.requested = Some(message.id.clone());
            }
            self.follow_ups.motion.insert(
                &message.id,
                self.follow_ups.state.messages.is_empty(),
                !cx.reduce_motion(),
            );
            self.follow_ups.state.messages.push(message);
        }
        self.summary.has_messages = !self.transcript.read(cx).source_rows().is_empty() || send;
        self.transcript
            .update(cx, |view, cx| view.set_saved_draft(None, cx));
        self.save_follow_ups(cx);
        cx.emit(SessionChanged);
    }
    pub(super) fn follow_up_delivered(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.follow_ups.sending.as_deref() == Some(id) {
            self.follow_ups.sending = None;
        }
        if self.follow_ups.requested.as_deref() == Some(id) {
            self.follow_ups.requested = None;
        }
        self.follow_ups
            .continuations
            .retain(|message| message != id);
        if self.follow_ups.requested.is_none() {
            self.follow_ups.requested = self.follow_ups.continuations.front().cloned();
        }
        let before = self.follow_ups.state.messages.len();
        self.follow_ups
            .state
            .messages
            .retain(|message| message.id != id);
        if before != self.follow_ups.state.messages.len() {
            trace(self.summary.id, id, "accepted");
            self.save_follow_ups(cx);
        }
    }
    pub(super) fn fail_follow_up(&mut self, id: &str, error: String, cx: &mut Context<Self>) {
        if let Some(message) = self
            .follow_ups
            .state
            .messages
            .iter_mut()
            .find(|m| m.id == id)
        {
            if message.error.as_deref() == Some(error.as_str())
                && self.follow_ups.sending.as_deref() != Some(id)
                && self.follow_ups.requested.as_deref() != Some(id)
            {
                return;
            }
            let stage = if error == monocode_core::follow_up::DELIVERY_UNCONFIRMED {
                "delivery-unconfirmed"
            } else {
                "rejected"
            };
            trace(self.summary.id, id, stage);
            message.error = Some(error);
            self.follow_ups.state.paused = true;
            if self
                .follow_ups
                .continuations
                .iter()
                .any(|message| message == id)
            {
                self.follow_ups.continuations.clear();
            }
            if self.follow_ups.sending.as_deref() == Some(id) {
                self.follow_ups.sending = None;
            }
            if self.follow_ups.requested.as_deref() == Some(id) {
                self.follow_ups.requested = None;
            }
            self.save_follow_ups(cx);
        }
    }
    pub(super) fn stopped_before_receipt(&mut self, id: &str, cx: &mut Context<Self>) {
        let error = if self.follow_ups.sending_as_turn {
            "The turn ended before this message was accepted"
        } else {
            monocode_core::follow_up::DELIVERY_UNCONFIRMED
        };
        self.fail_follow_up(id, error.into(), cx);
    }
    fn next_queued(&self) -> Option<&Message> {
        let mut eligible = self.follow_ups.state.messages.iter().filter(|message| {
            !message.delivery_unconfirmed()
                && (!message.requires_explicit_retry()
                    || self.follow_ups.requested.as_deref() == Some(message.id.as_str()))
        });
        self.follow_ups
            .requested
            .as_deref()
            .and_then(|id| eligible.clone().find(|message| message.id == id))
            .or_else(|| {
                self.busy
                    .then(|| eligible.clone().find(|message| message.steer))
                    .flatten()
            })
            .or_else(|| eligible.next())
    }

    pub(super) fn pump_follow_ups(&mut self, cx: &mut Context<Self>) {
        if self.editing_last_turn.pending() || self.stopping || self.move_locked {
            return;
        }
        if !self.history_ready() {
            // Persistence callbacks can arrive while a hidden history reloads.
            // The load completion pumps the durable queue after restoring rows.
            return;
        }
        if self.settings.usage_limit.is_some()
            || self.settings.worktree_removed
            || self.account_switching
            || self.settings.mono.is_some()
            || !self.loaded
            || self.preparing_worktree
            || self.follow_ups.sending.is_some()
            || self.follow_ups.resuming
            || self.follow_ups.persisted < self.follow_ups.state.revision
        {
            return;
        }
        let Some(message) = self.next_queued().cloned() else {
            return;
        };
        let requested = self.follow_ups.requested.as_deref() == Some(message.id.as_str());
        if self.follow_ups.state.paused && !requested {
            return;
        }
        if self
            .follow_ups
            .edit
            .as_ref()
            .is_some_and(|edit| edit.id == message.id)
        {
            return;
        }
        if self.busy {
            if self
                .turn_lease
                .as_ref()
                .is_some_and(|lease| lease.finishing())
            {
                return;
            }
            if self.settings.pending_provider_switch.is_some() {
                if requested {
                    self.stop(cx);
                    self.follow_ups.requested = Some(message.id.clone());
                    self.follow_ups.continuations.push_back(message.id);
                }
                return;
            }
            if !message.steer
                || !Kind::from_id(&self.summary.provider).can_steer()
                || !message.can_steer()
                || !self.follow_ups.ready
                || (!requested
                    && self
                        .questions
                        .iter()
                        .any(|(card, _)| card.read(cx).blocks_steering()))
            {
                return;
            }
            let id = message.id.clone();
            if self.controls.as_ref().is_some_and(|controls| {
                controls
                    .send(Control {
                        id: id.clone(),
                        decision: Decision::Steer(message),
                    })
                    .is_ok()
            }) {
                trace(self.summary.id, &id, "dispatched-to-runner");
                self.follow_ups.sending_as_turn = false;
                self.follow_ups.sending = Some(id);
            } else {
                self.fail_follow_up(
                    &id,
                    "The provider disconnected before accepting this message".into(),
                    cx,
                );
            }
        } else {
            // A message a remote device queued without consent to wake runs without waking.
            // The id stays until the run launches (`launch_prompt`), so a send that returns early
            // or is deferred keeps the flag.
            let carried = self.mobile_no_wake_ids.contains(&message.id);
            let outer = std::mem::replace(&mut self.mobile_no_wake, carried);
            if self.is_remote() {
                self.drain_remote_follow_up(message, cx);
                self.mobile_no_wake = outer;
                return;
            }
            if self.settings.new_worktree && self.settings.worktree_cwd.is_none() {
                self.mobile_no_wake = outer;
                self.prepare_worktree(Some(message.id), cx);
                return;
            }
            self.follow_ups.sending_as_turn = true;
            self.follow_ups.sending = Some(message.id.clone());
            let message_id = message.id.clone();
            self.settings.mono_message_id = Some(message.id.clone());
            self.launch_message(message, cx);
            self.mobile_no_wake = outer;
            self.settings.mono_message_id = None;
            if !self.busy {
                self.fail_follow_up(&message_id, self.status.clone(), cx);
            }
        }
        cx.notify();
    }
    /// Starts `message` with its own one-shot mode, attachments and prompt.
    /// The user's next composer selection must not change a message already
    /// queued, and the message must not take the composer's.
    pub(super) fn launch_message(&mut self, message: Message, cx: &mut Context<Self>) {
        let previous = (
            self.settings.plan,
            self.settings.operator,
            self.settings.orchestrator,
        );
        self.settings.plan = message.mode.as_deref() == Some("plan");
        self.settings.operator = message.mode.as_deref() == Some("operator");
        self.settings.orchestrator = message.mode.as_deref() == Some("orchestrator");
        self.planning_orchestration = self.settings.orchestrator;
        self.orchestration_plan = None;
        self.orchestration_error = None;
        let composer_attachments = std::mem::take(&mut self.attachments);
        self.settings.attachments = message.attachments;
        let previous_prepared = self.settings.prepared_prompt.take();
        self.settings.prepared_prompt = message.prepared_prompt;
        self.launch_prompt(message.text, cx);
        self.settings.prepared_prompt = previous_prepared;
        self.attachments = composer_attachments;
        self.settings.attachments.clear();
        (
            self.settings.plan,
            self.settings.operator,
            self.settings.orchestrator,
        ) = previous;
    }
    pub(super) fn resume_queue(&mut self, cx: &mut Context<Self>) {
        if self.stopping || self.recovering_stop {
            self.defer_history_action(|this, cx| this.resume_queue(cx), cx);
            return;
        }
        if self.busy
            || !self.follow_ups.state.paused
            || self
                .follow_ups
                .state
                .messages
                .iter()
                .all(|message| message.delivery_unconfirmed() || message.requires_explicit_retry())
        {
            return;
        }
        if self.is_remote() {
            // The cloud agent keeps its own history: a synthetic "continue" prompt would be
            // sent to it as a real message. Retry just releases the queue.
            self.follow_ups.state.paused = false;
            for message in &mut self.follow_ups.state.messages {
                if !message.delivery_unconfirmed() && !message.requires_explicit_retry() {
                    message.error = None;
                }
            }
            self.save_follow_ups(cx);
            self.pump_follow_ups(cx);
            cx.notify();
            return;
        }
        // Resume the interrupted provider turn before releasing its outbox,
        // matching App.tsx's queueStatus = "resuming" continuation.
        self.follow_ups.resuming = true;
        self.launch_prompt("Continue from where you left off.".into(), cx);
        if !self.busy {
            self.follow_ups.resuming = false;
        }
        cx.notify();
    }
    fn edit_queued(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.follow_ups.sending.as_ref() == Some(&id) {
            return;
        }
        let Some(message) = self
            .follow_ups
            .state
            .messages
            .iter()
            .find(|message| message.id == id && !message.delivery_unconfirmed())
        else {
            return;
        };
        let text = message.text.clone();
        let input = cx.new(|cx| {
            let mut input = input::Input::queued_message(cx);
            input.set_text(text, cx);
            input
        });
        let submit = cx.subscribe_in(
            &input,
            window,
            |this, _, _: &input::Submitted, window, cx| this.finish_queue_edit(true, window, cx),
        );
        window.focus(&input.focus_handle(cx), cx);
        self.follow_ups.edit = Some(QueueEdit {
            id,
            input,
            _submit: submit,
        });
        cx.notify();
    }
    fn finish_queue_edit(&mut self, save: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(edit) = &self.follow_ups.edit else {
            return;
        };
        if edit.input.read(cx).is_composing() {
            return;
        }
        if save {
            let text = edit.input.read(cx).content.to_string();
            let prepared = self.completion.read(cx).prepare_prompt(&text);
            // Images of the notes of an `@today/<key>` mention follow the text:
            // those of the old text go (matched by their unique stored file
            // name, as the queue keeps renamed copies), those of the new come.
            let old = self
                .follow_ups
                .state
                .messages
                .iter()
                .find(|m| m.id == edit.id)
                .map(|m| (m.text.clone(), m.attachments.clone()));
            let attachments = old.map(|(old_text, mut kept)| {
                let completion = self.completion.read(cx);
                let gone: Vec<_> = completion
                    .today_turn_images(&old_text, &[], true)
                    .iter()
                    .filter_map(|path| path.file_name().map(ToOwned::to_owned))
                    .collect();
                kept.retain(|path| {
                    path.file_name()
                        .is_none_or(|name| !gone.contains(&name.to_owned()))
                });
                let added = completion.today_turn_images(&text, &kept, true);
                kept.extend(added);
                kept
            });
            if let Some(message) = self
                .follow_ups
                .state
                .messages
                .iter_mut()
                .find(|m| m.id == edit.id)
            {
                if text.trim().is_empty() && message.attachments.is_empty() {
                    return;
                }
                if let Some(attachments) = attachments {
                    message.attachments = attachments;
                }
                message.replace_text(text, prepared);
                if !message.requires_explicit_retry() {
                    message.error = None;
                }
            }
        }
        self.follow_ups.edit = None;
        window.focus(&self.input.focus_handle(cx), cx);
        if save {
            self.save_follow_ups(cx);
        } else {
            self.pump_follow_ups(cx);
        }
        cx.notify();
    }
    fn queue_message_locked(&self, message: &Message) -> bool {
        let id = message.id.as_str();
        message.delivery_unconfirmed()
            || self.follow_ups.sending.as_deref() == Some(id)
            || self.follow_ups.requested.as_deref() == Some(id)
            || self
                .follow_ups
                .continuations
                .iter()
                .any(|pending| pending == id)
            || self
                .follow_ups
                .edit
                .as_ref()
                .is_some_and(|edit| edit.id == id)
            || self
                .cloud_draft
                .as_ref()
                .is_some_and(|draft| draft.queued.as_deref() == Some(id))
    }

    fn reorder_queued(&mut self, from: &str, to: &str, cx: &mut Context<Self>) {
        let messages = &self.follow_ups.state.messages;
        let index = |id: &str| {
            messages
                .iter()
                .position(|message| message.id == id && !self.queue_message_locked(message))
        };
        let (Some(from), Some(to)) = (index(from), index(to)) else {
            return;
        };
        if from == to {
            return;
        }
        // A picked continuation or a request already at the provider keeps its place.
        if messages[from.min(to)..=from.max(to)]
            .iter()
            .any(|message| self.queue_message_locked(message))
        {
            return;
        }
        let messages = &mut self.follow_ups.state.messages;
        let moving = messages.remove(from);
        messages.insert(to, moving);
        self.save_follow_ups(cx);
    }

    fn nudge_queued(&mut self, id: &str, direction: isize, cx: &mut Context<Self>) {
        let messages = &self.follow_ups.state.messages;
        let Some(index) = messages.iter().position(|message| message.id == id) else {
            return;
        };
        let neighbour = index
            .checked_add_signed(direction)
            .and_then(|index| messages.get(index));
        if let Some(neighbour) = neighbour {
            let target = neighbour.id.clone();
            self.reorder_queued(id, &target, cx);
        }
    }

    fn clear_queue_allowed(&self) -> bool {
        !self.follow_ups.resuming
            && !self.follow_ups.state.messages.is_empty()
            && !self.follow_ups.state.messages.iter().any(|message| {
                message.requires_explicit_retry() || self.queue_message_locked(message)
            })
    }

    fn clear_queue(&mut self, cx: &mut Context<Self>) {
        if self.clear_queue_allowed() {
            for message in self.follow_ups.state.messages.drain(..) {
                self.mobile_no_wake_ids.remove(&message.id);
            }
            self.follow_ups.state.paused = false;
            self.save_follow_ups(cx);
        }
    }

    pub(super) fn message_queue(
        &self,
        folded: composer_dock::QueueFold,
        details: &composer_dock::QueueDisclosures,
        now: Instant,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        use composer_dock::{DockSection, QueueFold};

        let width = self.composer_anchor.get().map(|bounds| bounds.size.width);
        self.follow_ups.motion.retain(
            self.follow_ups
                .state
                .messages
                .iter()
                .map(|message| message.id.as_str()),
            !cx.reduce_motion() && width.is_some(),
        );
        let count = self.follow_ups.state.messages.len();
        if count == 0 {
            return None;
        }
        let card_width = (width.unwrap_or_default() - px(2.)).max(px(0.));
        let row_width = card_width;
        let render_row = |message: &Message| {
            let id = message.id.clone();
            let movable =
                folded == QueueFold::Expanded && count > 1 && !self.queue_message_locked(message);
            let editing = self.follow_ups.edit.as_ref().filter(|edit| edit.id == id);
            let sending = self.follow_ups.sending.as_ref() == Some(&id);
            let unconfirmed = message.delivery_unconfirmed();
            let retryable = message.requires_explicit_retry();
            let waiting = if sending {
                Some("Waiting for agent confirmation…")
            } else if self.follow_ups.requested.as_ref() == Some(&id) && message.error.is_none() {
                Some("Waiting to send…")
            } else {
                None
            };
            div()
                .id(SharedString::from(format!("queued-{id}")))
                .debug_selector({
                    let id = id.clone();
                    move || format!("queued-{id}")
                })
                .role(Role::Group)
                .aria_label(format!("Queued message: {}", message.label()))
                .min_h(px(composer_dock::QUEUE_ROW_HEIGHT))
                .px_3()
                .flex()
                .items_center()
                .gap(px(10.))
                .border_b_1()
                .border_color(content(0.08))
                .map(|row| {
                    if !movable {
                        return row.child(icon("queue-list", 14.).text_color(content(0.35)));
                    }
                    let target = id.clone();
                    let keyboard = id.clone();
                    let session = self.summary.id;
                    let grip = div()
                        .id("queue-reorder")
                        .role(Role::Button)
                        .aria_label("Reorder queued message")
                        .aria_description("Move up or down with the arrow keys")
                        .tab_index(0)
                        .focus_visible(|style| style.bg(content(0.12)))
                        .rounded_md()
                        .cursor(gpui::CursorStyle::OpenHand)
                        .text_color(content(0.42))
                        .child(icon("grip-vertical", 14.))
                        .on_key_down(cx.listener(move |this, event: &gpui::KeyDownEvent, _, cx| {
                            let direction = match event.keystroke.key.as_str() {
                                "up" => -1,
                                "down" => 1,
                                _ => return,
                            };
                            this.nudge_queued(&keyboard, direction, cx);
                            cx.stop_propagation();
                        }))
                        .on_drag(
                            QueuedDrag {
                                session,
                                id: id.clone(),
                                label: message.label(),
                            },
                            |drag, _, _, cx| cx.new(|_| drag.clone()),
                        );
                    row.child(grip)
                        .on_drop(cx.listener(move |this, drag: &QueuedDrag, _, cx| {
                            if this.summary.id == drag.session {
                                this.reorder_queued(&drag.id, &target, cx);
                            }
                        }))
                })
                .map(|row| {
                    if let Some(edit) = editing {
                        row.child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .px(px(6.))
                                .py(px(2.))
                                .rounded_md()
                                .border_1()
                                .border_color(content(0.3))
                                .bg(content(0.05))
                                .on_action(cx.listener(
                                    |this, _: &crate::shell::DismissMenu, window, cx| {
                                        this.finish_queue_edit(false, window, cx);
                                        cx.stop_propagation();
                                    },
                                ))
                                .child(edit.input.clone()),
                        )
                        .child(
                            queue_button("queue-save", "Save queued message", "check").on_click(
                                cx.listener(|this, _, window, cx| {
                                    this.finish_queue_edit(true, window, cx)
                                }),
                            ),
                        )
                        .child(
                            queue_button("queue-cancel", "Cancel queued message edit", "close")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.finish_queue_edit(false, window, cx)
                                })),
                        )
                    } else {
                        let (steer, edit, remove) = (id.clone(), id.clone(), id);
                        let label = message.label();
                        let copy = message.text.clone();
                        let retry = remove.clone();
                        let can_steer = !unconfirmed
                            && !retryable
                            && message.can_steer()
                            && Kind::from_id(&self.summary.provider).can_steer()
                            && !self.is_remote();
                        let description = div()
                            .flex_1()
                            .min_w_0()
                            .py_1()
                            .child(
                                div()
                                    .id("queued-message-text")
                                    .role(Role::Label)
                                    .aria_label(label.clone())
                                    .truncate()
                                    .text_color(content(0.75))
                                    .child(label),
                            )
                            .when_some(message.error.clone(), |d, error| {
                                d.child(
                                    div()
                                        .id("queue-error")
                                        .role(Role::Alert)
                                        .text_color(danger_color())
                                        .child(error),
                                )
                            })
                            .when_some(waiting, |d, label| {
                                d.child(
                                    div()
                                        .id("queue-status")
                                        .role(Role::Status)
                                        .text_color(content(0.55))
                                        .child(label),
                                )
                            });
                        row.child(description)
                            .when(retryable && !sending, |d| {
                                d.child(
                                    queue_button("queue-retry", "Retry this message", "queue-play")
                                        .w_auto()
                                        .px_2()
                                        .gap(px(6.))
                                        .child("Retry")
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.request_retry(&retry, cx)
                                        })),
                                )
                            })
                            .when(unconfirmed && !copy.is_empty(), |d| {
                                d.child(
                                    queue_button("queue-copy", "Copy unconfirmed message", "copy")
                                        .on_click(move |_, _, cx| {
                                            cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                                                copy.clone(),
                                            ));
                                        }),
                                )
                            })
                            .when(can_steer, |d| {
                                d.child(
                                    queue_button(
                                        "queue-steer",
                                        "Steer queued message",
                                        "queue-steer",
                                    )
                                    .w_auto()
                                    .px_2()
                                    .gap(px(6.))
                                    .opacity(if sending { 0.4 } else { 1. })
                                    .child("Steer")
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            if !sending {
                                                this.request_steer(&steer, cx);
                                            }
                                        },
                                    )),
                                )
                            })
                            .when(!unconfirmed, |d| {
                                d.child(
                                    queue_button(
                                        "queue-edit",
                                        "Edit queued message",
                                        "pencil-edit",
                                    )
                                    .opacity(if sending { 0.4 } else { 1. })
                                    .on_click(cx.listener(
                                        move |this, _, window, cx| {
                                            if !sending {
                                                this.edit_queued(edit.clone(), window, cx);
                                            }
                                        },
                                    )),
                                )
                            })
                            .when(!unconfirmed, |d| {
                                d.child(
                                    queue_button("queue-remove", "Remove queued message", "trash")
                                        .opacity(if sending { 0.4 } else { 1. })
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if !sending {
                                                this.remove_queued(&remove, retryable, cx);
                                            }
                                        })),
                                )
                            })
                    }
                })
                .map(|row| {
                    self.follow_ups
                        .motion
                        .row(&message.id, row, row_width, window)
                })
        };
        let messages = &self.follow_ups.state.messages;
        let preview = if folded == QueueFold::Next
            || (folded == QueueFold::Header && details.summary.mounted(now))
        {
            self.next_queued().or_else(|| messages.first())
        } else {
            messages.first()
        };
        let card = div()
            .id("message-queue-card")
            .debug_selector(|| "message-queue-card".into())
            .role(Role::Group)
            .aria_label("Queued messages")
            .w_full()
            .text_size(px(12.))
            .child(
                div()
                    .relative()
                    .child(composer_dock::dock_header(
                        DockSection::Queue,
                        &format!("{count} queued"),
                        folded == QueueFold::Expanded,
                        cx,
                    ))
                    .when(self.clear_queue_allowed(), |header| {
                        header.child(
                            div().absolute().right_3().top(px(3.)).child(
                                tool_pill("dock-queue-clear", "Clear all queued messages")
                                    .map(composer_dock::focus_dock_action)
                                    .debug_selector(|| "dock-queue-clear".into())
                                    .h(px(22.))
                                    .text_size(px(11.))
                                    .child("Clear all")
                                    .on_click(cx.listener(|this, _, _, cx| this.clear_queue(cx))),
                            ),
                        )
                    }),
            )
            .children(
                preview
                    .filter(|_| details.first.mounted(now))
                    .and_then(|message| details.first.render(render_row(message), now)),
            )
            .children(
                (count > 1 && details.rest.mounted(now))
                    .then(|| {
                        let rest = messages.iter().filter(|message| {
                            preview.is_none_or(|preview| message.id != preview.id)
                        });
                        details
                            .rest
                            .render(div().children(rest.map(render_row)), now)
                    })
                    .flatten(),
            )
            .children(
                (count > 1 && details.summary.mounted(now))
                    .then(|| {
                        details.summary.render(
                            composer_dock::dock_row(composer_dock::MORE_HEIGHT)
                                .text_size(px(11.))
                                .text_color(content(0.48))
                                .child(format!("+{} more", count - 1)),
                            now,
                        )
                    })
                    .flatten(),
            );
        Some(self.follow_ups.motion.card(card, card_width, window))
    }

    pub(super) fn queue_alert(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.follow_ups.state.paused || self.follow_ups.resuming {
            return None;
        }
        let messages = &self.follow_ups.state.messages;
        if messages.is_empty() {
            return None;
        }
        let failed = messages.iter().any(|message| {
            message.error.is_some()
                && !message.delivery_unconfirmed()
                && !message.requires_explicit_retry()
        });
        let has_sendable = messages
            .iter()
            .any(|message| !message.delivery_unconfirmed() && !message.requires_explicit_retry());
        let text = if failed {
            "A message couldn't be sent"
        } else {
            "Queue paused"
        };
        Some(
            composer_dock::alert_row("dock-alert-queue", text)
                .child(icon("queue-pause", 14.).text_color(warning_color()))
                .child(composer_dock::alert_text(text))
                .when(has_sendable, |d| {
                    d.child(
                        queue_button(
                            "queue-resume",
                            if failed {
                                "Retry queue"
                            } else {
                                "Resume queue"
                            },
                            "queue-play",
                        )
                        .w_auto()
                        .px(px(6.))
                        .gap(px(6.))
                        .child(if failed { "Retry" } else { "Resume" })
                        .on_click(cx.listener(|this, _, _, cx| this.resume_queue(cx))),
                    )
                })
                .into_any_element(),
        )
    }

    fn request_steer(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(message) = self.follow_ups.state.messages.iter_mut().find(|message| {
            message.id == id
                && !message.delivery_unconfirmed()
                && !message.requires_explicit_retry()
        }) else {
            return;
        };
        if self.busy && !message.can_steer() {
            return;
        }
        trace(self.summary.id, id, "requested");
        message.steer = true;
        message.error = None;
        self.follow_ups.requested = Some(id.to_owned());
        self.save_follow_ups(cx);
    }

    fn request_retry(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.follow_ups.sending.as_deref() == Some(id) {
            return;
        }
        if let Some(message) = self
            .follow_ups
            .state
            .messages
            .iter_mut()
            .find(|message| message.id == id && message.requires_explicit_retry())
        {
            message.steer = false;
            self.continue_after_stop(id.to_owned());
            self.save_follow_ups(cx);
        }
    }

    fn remove_queued(&mut self, id: &str, retryable: bool, cx: &mut Context<Self>) {
        if !retryable {
            self.forget_queued(id, cx);
            return;
        }
        let store = self.store.clone();
        let session = self.summary.id;
        let id = id.to_owned();
        let discarded = id.clone();
        let work = cx
            .background_executor()
            .spawn(async move { locked(&store)?.discard_send_attempt(session, &discarded) });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| match result {
                Ok(true) => this.forget_queued(&id, cx),
                Ok(false) => {}
                Err(error) => {
                    this.status = format!("Could not remove this message: {error}");
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn forget_queued(&mut self, id: &str, cx: &mut Context<Self>) {
        self.mobile_no_wake_ids.remove(id);
        self.follow_ups
            .state
            .messages
            .retain(|message| message.id != id);
        self.follow_ups
            .continuations
            .retain(|message| message != id);
        if self.follow_ups.requested.as_deref() == Some(id) {
            self.follow_ups.requested = self.follow_ups.continuations.front().cloned();
        }
        self.save_follow_ups(cx);
    }
}

fn queue_button(
    id: &'static str,
    label: &'static str,
    glyph: &'static str,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .debug_selector(move || id.into())
        .role(Role::Button)
        .aria_label(label)
        .tab_index(0)
        .focus_visible(|style| style.border_1().border_color(content(0.65)))
        .size(px(24.))
        .flex_shrink_0()
        .rounded_md()
        .flex()
        .items_center()
        .justify_center()
        .text_color(content(0.5))
        .hover(|s| s.bg(content(0.08)).text_color(content(0.9)))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(icon(glyph, 14.))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{TestAppContext, WindowHandle};
    use monocode_core::store::Store;
    use std::sync::Mutex;

    fn conversation(cx: &mut TestAppContext) -> WindowHandle<Conversation> {
        conversation_at_width(cx, None)
    }

    fn conversation_at_width(
        cx: &mut TestAppContext,
        width: Option<f32>,
    ) -> WindowHandle<Conversation> {
        let store = Store::open(Path::new(":memory:")).unwrap();
        let summary = store.create("codex", "/tmp").unwrap();
        cx.update(|cx| {
            input::bind(cx);
            cx.set_global(crate::settings::Preferences {
                follow_up: "queue".into(),
                ..Default::default()
            });
            cx.open_window(
                gpui::WindowOptions {
                    window_bounds: width.map(|width| {
                        gpui::WindowBounds::Windowed(gpui::Bounds::new(
                            gpui::point(px(0.), px(0.)),
                            gpui::size(px(width), px(700.)),
                        ))
                    }),
                    ..Default::default()
                },
                |_, cx| {
                    cx.new(|cx| {
                        let mut view = Conversation::new(summary, Arc::new(Mutex::new(store)), cx);
                        view.loaded = true;
                        view
                    })
                },
            )
            .unwrap()
        })
    }

    #[gpui::test]
    fn queue_entrances_slide_above_a_stationary_composer_for_the_first_and_later_messages(
        cx: &mut TestAppContext,
    ) {
        use std::time::Duration;
        let window = conversation(cx);
        cx.run_until_parked();
        window
            .update(cx, |view, _, cx| {
                view.summary.has_messages = true;
                view.busy = true;
                view.follow_ups.state.paused = true;
                cx.notify();
            })
            .unwrap();
        let cx = &mut gpui::VisualTestContext::from_window(window.into(), cx);
        cx.refresh().unwrap();
        let bounds = |cx: &mut gpui::VisualTestContext| {
            (
                cx.debug_bounds("composer-box").unwrap().top().as_f32(),
                cx.debug_bounds("composer-field").unwrap().top().as_f32(),
            )
        };
        let (mut queue_top, input_top) = bounds(cx);
        for (index, text) in ["First queued message", "A second queued message"]
            .into_iter()
            .enumerate()
        {
            window
                .update(cx, |view, _, cx| {
                    view.enqueue_follow_up(text.into(), None, cx);
                    view.follow_ups.motion.elapsed(Duration::ZERO);
                    cx.notify();
                })
                .unwrap();
            cx.refresh().unwrap();
            let (starting, composer) = bounds(cx);
            assert!(
                (composer - input_top).abs() < 1.,
                "the input must stay still"
            );
            // The paused alert appears immediately. The queue section still starts
            // by the input and slides independently of that fixed alert.
            let alert_height = if index == 0 {
                cx.debug_bounds("dock-alert-queue")
                    .unwrap()
                    .size
                    .height
                    .as_f32()
            } else {
                0.
            };
            assert!(
                (starting - queue_top + alert_height).abs() < 8.,
                "the queue starts near the field"
            );

            window
                .update(cx, |view, _, cx| {
                    view.follow_ups.motion.elapsed(Duration::from_millis(40));
                    cx.notify();
                })
                .unwrap();
            cx.refresh().unwrap();
            let (middle, composer) = bounds(cx);
            assert!((composer - input_top).abs() < 1.);
            assert!(middle < starting - 5., "the queue must slide upward");

            window
                .update(cx, |view, _, cx| {
                    view.follow_ups.motion.elapsed(Duration::from_secs(1));
                    cx.notify();
                })
                .unwrap();
            cx.refresh().unwrap();
            let (settled, composer) = bounds(cx);
            assert!((composer - input_top).abs() < 1.);
            assert!(
                settled < middle - 5.,
                "the spring must settle into the full row height"
            );
            assert!(queue_top - settled >= if index == 0 { 60. } else { 30. });
            queue_top = settled;
        }
        cx.update(|_, cx| cx.set_reduce_motion(true));
        window
            .update(cx, |view, _, cx| {
                view.enqueue_follow_up("Reduced motion".into(), None, cx);
                cx.notify();
            })
            .unwrap();
        cx.refresh().unwrap();
        let (settled, composer) = bounds(cx);
        assert!((composer - input_top).abs() < 1.);
        assert!(
            queue_top - settled >= 30.,
            "Reduce Motion must reveal the full row immediately"
        );
    }

    #[gpui::test]
    fn queue_reorder_and_clear_keep_messages_with_unknown_delivery(cx: &mut TestAppContext) {
        let window = conversation(cx);
        window
            .update(cx, |view, _, cx| {
                view.busy = true;
                view.follow_ups.state.paused = true;
                view.follow_ups.state.messages = ["first", "second", "pending", "last"]
                    .into_iter()
                    .map(|id| Message {
                        id: id.into(),
                        text: id.into(),
                        error: (id == "pending")
                            .then(|| monocode_core::follow_up::DELIVERY_UNCONFIRMED.into()),
                        ..Default::default()
                    })
                    .collect();

                view.reorder_queued("first", "last", cx);
                view.clear_queue(cx);
                assert_eq!(view.follow_ups.state.messages[0].id, "first");
                assert_eq!(view.follow_ups.state.messages.len(), 4);

                view.nudge_queued("first", 1, cx);
                assert_eq!(view.follow_ups.state.messages[0].id, "second");
                assert_eq!(view.follow_ups.state.messages[1].id, "first");
                assert!(view.follow_ups.state.messages[2].delivery_unconfirmed());

                view.follow_ups.state.messages.remove(2);
                view.clear_queue(cx);
                assert!(view.follow_ups.state.messages.is_empty());
            })
            .unwrap();
    }

    #[gpui::test]
    fn submitted_modes_clear_after_queueing_and_do_not_leak_into_the_next_message(
        cx: &mut TestAppContext,
    ) {
        for mode in ["operator", "orchestrator", "plan"] {
            let window = conversation(cx);
            cx.run_until_parked();
            window
                .update(cx, |view, _, cx| {
                    view.busy = true;
                    view.follow_ups.state.paused = true;
                    view.toggle_mode(mode, cx);
                    let selected = view.input.read(cx).content.clone();
                    view.send(cx);
                    assert_eq!(
                        view.input.read(cx).content,
                        selected,
                        "an empty submission keeps its mode"
                    );
                    view.input
                        .update(cx, |i, cx| i.set_text(format!("/{mode} first message"), cx));
                    view.send(cx);
                    assert!(view.input.read(cx).content.is_empty());
                    assert!(
                        !view.settings.plan
                            && !view.settings.operator
                            && !view.settings.orchestrator
                    );
                    view.input
                        .update(cx, |i, cx| i.set_text("ordinary follow-up".into(), cx));
                    view.send(cx);
                    let messages = &view.follow_ups.state.messages;
                    assert_eq!(messages[0].mode.as_deref(), Some(mode));
                    assert_eq!(messages[0].text, "first message");
                    assert_eq!(messages[1].mode, None);
                    assert_eq!(messages[1].text, "ordinary follow-up");
                })
                .unwrap();
            cx.run_until_parked();
            window
                .update(cx, |view, _, _| {
                    let store = locked(&view.store).unwrap();
                    let saved = store.agent_settings(view.summary.id).unwrap().unwrap();
                    assert!(!saved.plan && !saved.operator && !saved.orchestrator);
                    let queue = store.follow_ups(view.summary.id).unwrap();
                    assert_eq!(queue.messages[0].mode.as_deref(), Some(mode));
                    assert_eq!(queue.messages[1].mode, None);
                })
                .unwrap();
        }
    }

    #[gpui::test]
    fn busy_sends_keep_their_order_attachments_and_edits_until_accepted(cx: &mut TestAppContext) {
        let window = conversation(cx);
        let (controls, received) = std::sync::mpsc::channel();
        window
            .update(cx, |view, _, cx| {
                view.busy = true;
                view.controls = Some(controls);
                view.input
                    .update(cx, |i, cx| i.set_text("first".into(), cx));
                view.attachments.push("/tmp/image.png".into());
                view.send(cx);
                view.input
                    .update(cx, |i, cx| i.set_text("second".into(), cx));
                view.send(cx);
                assert!(view.input.read(cx).content.is_empty());
                assert_eq!(
                    view.follow_ups
                        .state
                        .messages
                        .iter()
                        .map(|m| m.text.as_str())
                        .collect::<Vec<_>>(),
                    ["first", "second"]
                );
            })
            .unwrap();
        cx.run_until_parked();
        assert!(received.try_recv().is_err());
        window
            .update(cx, |view, w, cx| {
                let id = view.follow_ups.state.messages[0].id.clone();
                view.edit_queued(id, w, cx);
                view.follow_ups
                    .edit
                    .as_ref()
                    .unwrap()
                    .input
                    .update(cx, |i, cx| i.set_text("edited 🙂\nwith detail".into(), cx));
                view.follow_ups.ready = true;
                view.follow_ups.state.messages[0].steer = true;
                view.pump_follow_ups(cx);
                assert!(
                    received.try_recv().is_err(),
                    "editing the head must block delivery"
                );
                view.finish_queue_edit(true, w, cx);
            })
            .unwrap();
        cx.run_until_parked();
        let control = received.try_recv().unwrap();
        let Decision::Steer(message) = control.decision else {
            panic!("expected steering");
        };
        assert_eq!(message.text, "edited 🙂\nwith detail");
        assert_eq!(
            message.attachments,
            [std::path::PathBuf::from("/tmp/image.png")]
        );
        window
            .update(cx, |view, _, cx| {
                assert_eq!(
                    view.follow_ups.state.messages.len(),
                    2,
                    "a write to the control channel is not an acceptance"
                );
                view.follow_up_delivered(&message.id, cx);
                assert_eq!(view.follow_ups.state.messages[0].text, "second");
                assert!(view.follow_ups.sending.is_none());
            })
            .unwrap();
    }

    #[gpui::test]
    fn stop_pauses_the_queue_and_retires_its_controls(cx: &mut TestAppContext) {
        let window = conversation(cx);
        let (controls, received) = std::sync::mpsc::channel();
        window
            .update(cx, |view, _, cx| {
                view.busy = true;
                view.controls = Some(controls);
                view.input
                    .update(cx, |input, cx| input.set_text("keep this".into(), cx));
                view.send(cx);
                view.stop(cx);
                assert!(view.stopping);
                assert_eq!(view.status, "Stopping…");
                assert!(view.follow_ups.state.paused);
                assert!(!view.follow_ups.ready);
                assert!(view.controls.is_none());
                assert_eq!(view.follow_ups.state.messages[0].text, "keep this");
            })
            .unwrap();
        cx.run_until_parked();
        assert!(matches!(
            received.try_recv(),
            Err(std::sync::mpsc::TryRecvError::Disconnected)
        ));
    }

    #[gpui::test]
    fn a_rejected_steer_keeps_its_text_for_retry(cx: &mut TestAppContext) {
        let window = conversation(cx);
        cx.update(|cx| {
            cx.update_global::<crate::settings::Preferences, _>(|prefs, _| {
                prefs.follow_up = "steer".into()
            });
        });
        let (controls, received) = std::sync::mpsc::channel();
        window
            .update(cx, |view, _, cx| {
                view.busy = true;
                view.controls = Some(controls);
                view.follow_ups.ready = true;
                view.input
                    .update(cx, |input, cx| input.set_text("keep this".into(), cx));
                view.send(cx);
            })
            .unwrap();
        cx.run_until_parked();
        let id = received.try_recv().unwrap().id;
        window
            .update(cx, |view, _, cx| {
                view.fail_follow_up(&id, "Rejected by provider".into(), cx);
                assert!(view.follow_ups.state.paused);
                assert_eq!(view.follow_ups.state.messages[0].text, "keep this");
                assert_eq!(
                    view.follow_ups.state.messages[0].error.as_deref(),
                    Some("Rejected by provider")
                );
            })
            .unwrap();
    }

    #[gpui::test]
    fn worktree_failure_belongs_to_the_sendable_message(cx: &mut TestAppContext) {
        let window = conversation(cx);
        let missing_project = std::env::temp_dir().join(format!(
            "monoptah-missing-repo-{}",
            monocode_core::mono::new_id()
        ));
        window
            .update(cx, |view, _, cx| {
                view.summary.cwd = missing_project.to_string_lossy().into_owned();
                view.settings.new_worktree = true;
                view.follow_ups.state.messages.extend([
                    Message {
                        id: "unconfirmed".into(),
                        error: Some(monocode_core::follow_up::DELIVERY_UNCONFIRMED.into()),
                        ..Default::default()
                    },
                    Message {
                        id: "sendable".into(),
                        text: "next turn".into(),
                        ..Default::default()
                    },
                ]);
                view.pump_follow_ups(cx);
                assert!(view.preparing_worktree);
            })
            .unwrap();
        cx.run_until_parked();
        window
            .update(cx, |view, _, _| {
                let messages = &view.follow_ups.state.messages;
                assert!(!view.preparing_worktree);
                assert!(messages[0].delivery_unconfirmed());
                assert_eq!(messages[1].error.as_deref(), Some(view.status.as_str()));
                assert!(view.follow_ups.state.paused);
            })
            .unwrap();
    }

    #[gpui::test]
    fn a_forced_stop_without_a_steer_receipt_blocks_resend_after_reopen(cx: &mut TestAppContext) {
        let window = conversation(cx);
        let (controls, received) = std::sync::mpsc::channel();
        window
            .update(cx, |view, _, cx| {
                view.hold_turn_worker = true;
                view.input
                    .update(cx, |i, cx| i.set_text("First turn".into(), cx));
                view.send(cx);
                view.controls = Some(controls);
                view.follow_ups.ready = true;
                view.enqueue_follow_up_inverted("Only once".into(), None, true, cx);
            })
            .unwrap();
        cx.run_until_parked();
        let submitted = received.try_recv().unwrap().id;
        let (summary, store) = window
            .update(cx, |view, _, cx| {
                assert_eq!(view.follow_ups.sending.as_ref(), Some(&submitted));
                view.stop(cx);
                view.force_stop(cx);
                (view.summary.clone(), view.store.clone())
            })
            .unwrap();
        cx.run_until_parked();
        let reopened = cx.new(|cx| Conversation::new(summary, store, cx));
        reopened.update(cx, |view, cx| {
            view.hold_turn_worker = true;
            view.load(cx);
        });
        cx.run_until_parked();
        reopened.update(cx, |view, cx| {
            let queue = &view.follow_ups.state.messages;
            assert_eq!(queue.len(), 1);
            assert_eq!(queue[0].id, submitted);
            assert!(queue[0].delivery_unconfirmed());
            view.request_steer(&submitted, cx);
            view.resume_queue(cx);
            view.pump_follow_ups(cx);
            assert!(view.follow_ups.requested.is_none());
            assert!(view.held_workers.is_empty());
        });
        assert!(received.try_recv().is_err());
    }

    #[gpui::test]
    fn an_unconfirmed_steer_cannot_dispatch_again(cx: &mut TestAppContext) {
        let window = conversation(cx);
        let (controls, received) = std::sync::mpsc::channel();
        window
            .update(cx, |view, _, cx| {
                view.busy = true;
                view.controls = Some(controls);
                view.follow_ups.ready = true;
                view.follow_ups.state.messages.push(Message {
                    id: "unconfirmed".into(),
                    text: "retained".into(),
                    error: Some(monocode_core::follow_up::DELIVERY_UNCONFIRMED.into()),
                    steer: true,
                    ..Default::default()
                });
                view.follow_ups.requested = Some("unconfirmed".into());
                view.pump_follow_ups(cx);
                assert!(
                    received.try_recv().is_err(),
                    "a missing receipt must not cause another write"
                );
                assert_eq!(view.follow_ups.state.messages.len(), 1);
                view.follow_up_delivered("unconfirmed", cx);
                assert!(
                    view.follow_ups.state.messages.is_empty(),
                    "a late receipt still settles the message"
                );
            })
            .unwrap();
    }

    #[gpui::test]
    fn a_recovered_unsent_message_requires_its_own_retry(cx: &mut TestAppContext) {
        let window = conversation(cx);
        window
            .update(cx, |view, _, cx| {
                view.hold_turn_worker = true;
                view.follow_ups.state.paused = true;
                view.follow_ups.state.messages.push(Message {
                    id: "unsent".into(),
                    text: "retained".into(),
                    error: Some(monocode_core::follow_up::NOT_DELIVERED.into()),
                    ..Default::default()
                });
                view.resume_queue(cx);
                view.request_steer("unsent", cx);
                view.pump_follow_ups(cx);
                assert!(!view.busy);
                assert!(view.follow_ups.requested.is_none());
                assert!(view.held_workers.is_empty());
                view.request_retry("unsent", cx);
                assert_eq!(view.follow_ups.requested.as_deref(), Some("unsent"));
            })
            .unwrap();
    }

    fn alternate_send(cx: &mut TestAppContext, follow_up: &str, text: &str) -> bool {
        let window = conversation(cx);
        cx.update(|cx| {
            cx.update_global::<crate::settings::Preferences, _>(|prefs, _| {
                prefs.follow_up = follow_up.into()
            })
        });
        window
            .update(cx, |view, window, cx| {
                view.busy = true;
                view.input
                    .update(cx, |input, cx| input.set_text(text.into(), cx));
                window.focus(&view.input.focus_handle(cx), cx);
            })
            .unwrap();
        cx.run_until_parked();
        let modifier = if cfg!(target_os = "macos") {
            "cmd"
        } else {
            "ctrl"
        };
        cx.simulate_keystrokes(window.into(), &format!("{modifier}-enter"));
        cx.run_until_parked();
        window
            .update(cx, |view, _, cx| {
                assert!(view.input.read(cx).content.is_empty());
                let messages = &view.follow_ups.state.messages;
                assert_eq!(messages.len(), 1);
                assert!(text.ends_with(messages[0].text.as_str()));
                messages[0].steer
            })
            .unwrap()
    }

    #[gpui::test]
    fn the_submit_icon_shows_whether_enter_steers_or_queues(cx: &mut TestAppContext) {
        let window = conversation(cx);
        let action = |cx: &mut TestAppContext, follow_up: &str, alternate: bool| {
            cx.update(|cx| {
                cx.update_global::<crate::settings::Preferences, _>(|prefs, _| {
                    prefs.follow_up = follow_up.into()
                })
            });
            window
                .update(cx, |view, _, cx| view.follow_up_action(alternate, cx))
                .unwrap()
                .map(|(label, _)| label)
        };
        assert_eq!(action(cx, "steer", false), None, "idle sends start a turn");
        window.update(cx, |view, _, _| view.busy = true).unwrap();
        assert_eq!(action(cx, "steer", false), Some("Steer"));
        assert_eq!(action(cx, "steer", true), Some("Queue"));
        assert_eq!(action(cx, "queue", false), Some("Queue"));
        assert_eq!(action(cx, "queue", true), Some("Steer"));
        window
            .update(cx, |view, _, _| view.settings.plan = true)
            .unwrap();
        assert_eq!(
            action(cx, "queue", true),
            Some("Queue"),
            "modes always queue"
        );
    }

    #[gpui::test]
    fn alternate_steer_delivers_past_queued_message(cx: &mut TestAppContext) {
        let window = conversation(cx);
        let (controls, received) = std::sync::mpsc::channel();
        window
            .update(cx, |view, _, cx| {
                view.busy = true;
                view.controls = Some(controls);
                view.follow_ups.ready = true;
                view.input
                    .update(cx, |input, cx| input.set_text("queued".into(), cx));
                view.send(cx);
                view.input
                    .update(cx, |input, cx| input.set_text("steering".into(), cx));
                view.send_follow_up(true, cx);
            })
            .unwrap();
        cx.run_until_parked();
        let control = received
            .try_recv()
            .expect("steering message must be delivered");
        let Decision::Steer(message) = control.decision else {
            panic!("expected steering")
        };
        assert_eq!(message.text, "steering");
        window
            .update(cx, |view, _, cx| {
                view.follow_up_delivered(&message.id, cx);
                assert_eq!(view.follow_ups.state.messages[0].text, "queued");
            })
            .unwrap();
    }

    #[gpui::test]
    fn plain_steer_delivers_past_queued_message(cx: &mut TestAppContext) {
        let window = conversation(cx);
        cx.update(|cx| {
            cx.update_global::<crate::settings::Preferences, _>(|prefs, _| {
                prefs.follow_up = "steer".into()
            })
        });
        let (controls, received) = std::sync::mpsc::channel();
        window
            .update(cx, |view, _, cx| {
                view.busy = true;
                view.controls = Some(controls);
                view.follow_ups.ready = true;
                view.input
                    .update(cx, |input, cx| input.set_text("queued".into(), cx));
                view.send_follow_up(true, cx);
                view.input
                    .update(cx, |input, cx| input.set_text("steering".into(), cx));
                view.send(cx);
            })
            .unwrap();
        cx.run_until_parked();
        let control = received
            .try_recv()
            .expect("steering message must be delivered");
        let Decision::Steer(message) = control.decision else {
            panic!("expected steering")
        };
        assert_eq!(message.text, "steering");
        window
            .update(cx, |view, _, cx| {
                view.follow_up_delivered(&message.id, cx);
                assert_eq!(view.follow_ups.state.messages[0].text, "queued");
            })
            .unwrap();
    }

    #[gpui::test]
    fn busy_composer_only_shows_the_alternate_shortcut_when_it_can_fit(cx: &mut TestAppContext) {
        let window = conversation(cx);
        cx.update(|cx| {
            cx.set_reduce_motion(true);
            cx.update_global::<crate::settings::Preferences, _>(|prefs, _| {
                prefs.follow_up = "steer".into()
            });
        });
        let visual = &mut gpui::VisualTestContext::from_window(window.into(), cx);
        window
            .update(visual, |view, w, cx| {
                view.summary.has_messages = true;
                view.busy = true;
                view.input
                    .update(cx, |input, cx| input.set_text("Next".into(), cx));
                w.focus(&view.input.focus_handle(cx), cx);
                cx.notify();
            })
            .unwrap();
        visual.run_until_parked();
        visual.refresh().unwrap();
        assert!(visual.debug_bounds("send-hint-queue").is_some());

        visual.simulate_event(gpui::ModifiersChangedEvent {
            modifiers: gpui::Modifiers {
                platform: cfg!(target_os = "macos"),
                control: !cfg!(target_os = "macos"),
                ..Default::default()
            },
            capslock: Default::default(),
        });
        assert!(visual.debug_bounds("send-hint-steer").is_some());
        assert!(visual.debug_bounds("send-hint-queue").is_none());

        window
            .update(visual, |view, _, cx| {
                view.input
                    .update(cx, |input, cx| input.set_text("/plan Next".into(), cx));
                cx.notify();
            })
            .unwrap();
        visual.refresh().unwrap();
        assert!(visual.debug_bounds("send-hint").is_none());

        let narrow = conversation_at_width(cx, Some(410.));
        let visual = &mut gpui::VisualTestContext::from_window(narrow.into(), cx);
        narrow
            .update(visual, |view, w, cx| {
                view.summary.has_messages = true;
                view.busy = true;
                view.input
                    .update(cx, |input, cx| input.set_text("Next".into(), cx));
                w.focus(&view.input.focus_handle(cx), cx);
                cx.notify();
            })
            .unwrap();
        visual.run_until_parked();
        visual.refresh().unwrap();
        assert!(visual.debug_bounds("send-hint").is_none());
        assert!(visual.debug_bounds("send-or-stop").is_some());
    }

    #[gpui::test]
    fn modifier_click_inverts_both_follow_up_preferences(cx: &mut TestAppContext) {
        for (preference, expected) in [("steer", false), ("queue", true)] {
            let window = conversation(cx);
            cx.update(|cx| {
                cx.update_global::<crate::settings::Preferences, _>(|prefs, _| {
                    prefs.follow_up = preference.into()
                })
            });
            window
                .update(cx, |view, _, cx| {
                    view.summary.has_messages = true;
                    view.busy = true;
                    view.input
                        .update(cx, |input, cx| input.set_text("message".into(), cx));
                    cx.notify();
                })
                .unwrap();
            let visual = &mut gpui::VisualTestContext::from_window(window.into(), cx);
            visual.refresh().unwrap();
            let bounds = visual.debug_bounds("send-or-stop").unwrap();
            let modifiers = gpui::Modifiers {
                platform: cfg!(target_os = "macos"),
                control: !cfg!(target_os = "macos"),
                ..Default::default()
            };
            visual.simulate_click(bounds.center(), modifiers);
            visual.run_until_parked();
            window
                .update(visual, |view, _, _| {
                    assert_eq!(view.follow_ups.state.messages[0].steer, expected)
                })
                .unwrap();
        }
    }

    #[gpui::test]
    fn cmd_enter_queues_when_follow_ups_steer(cx: &mut TestAppContext) {
        assert!(!alternate_send(cx, "steer", "after this turn"));
    }

    #[gpui::test]
    fn cmd_enter_steers_when_follow_ups_queue(cx: &mut TestAppContext) {
        assert!(alternate_send(cx, "queue", "change course"));
    }

    #[gpui::test]
    fn cmd_enter_cannot_steer_a_mode_turn(cx: &mut TestAppContext) {
        assert!(!alternate_send(cx, "queue", "/plan sketch it first"));
    }

    #[gpui::test]
    fn draft_commands_save_without_starting_an_agent_and_remove_restores_a_blank(
        cx: &mut TestAppContext,
    ) {
        let window = conversation(cx);
        window
            .update(cx, |view, _, cx| {
                view.input.update(cx, |i, cx| {
                    i.set_text(" /DRAFT Explore this later".into(), cx)
                });
                view.attachments.push("/tmp/note.txt".into());
                view.send(cx);
                assert!(!view.busy);
                assert!(view.summary.has_messages);
                assert!(
                    view.transcript.read(cx).source_rows().is_empty(),
                    "saved drafts must never enter provider history"
                );
                assert_eq!(
                    view.follow_ups.state.draft.as_ref().unwrap().text,
                    "Explore this later"
                );
                assert!(view.input.read(cx).content.is_empty());
            })
            .unwrap();
        cx.run_until_parked();
        window
            .update(cx, |view, _, cx| {
                let saved = locked(&view.store)
                    .unwrap()
                    .follow_ups(view.summary.id)
                    .unwrap();
                assert_eq!(
                    saved.draft.unwrap().attachments,
                    [std::path::PathBuf::from("/tmp/note.txt")]
                );
                view.input
                    .update(cx, |i, cx| i.set_text("my next message".into(), cx));
                view.draft_action(false, cx);
                assert!(!view.summary.has_messages);
                assert_eq!(view.input.read(cx).content, "my next message");
            })
            .unwrap();
        cx.run_until_parked();
        window
            .update(cx, |view, _, _| {
                assert!(!locked(&view.store).unwrap().sessions().unwrap()[0].has_messages);
            })
            .unwrap();
    }

    #[gpui::test]
    fn unsent_composer_draft_survives_reopening_without_changing_manual_drafts(
        cx: &mut TestAppContext,
    ) {
        let file = std::env::current_exe().unwrap();
        let window = conversation(cx);
        let (summary, store) = window
            .update(cx, |view, _, cx| {
                view.input
                    .update(cx, |input, cx| input.set_text("first version".into(), cx));
                view.attachments.push(file.clone());
                cx.notify();
                (view.summary.clone(), view.store.clone())
            })
            .unwrap();
        cx.run_until_parked();
        let stored = || {
            locked(&store)
                .unwrap()
                .read_composer_draft(summary.id)
                .unwrap()
        };
        cx.background_executor
            .advance_clock(std::time::Duration::from_millis(100));
        cx.run_until_parked();
        assert!(stored().is_none());
        window
            .update(cx, |view, _, cx| {
                view.input
                    .update(cx, |input, cx| input.set_text("unsent text".into(), cx));
            })
            .unwrap();
        cx.run_until_parked();
        cx.background_executor
            .advance_clock(std::time::Duration::from_millis(100));
        cx.run_until_parked();
        assert!(
            stored().is_none(),
            "the pause is measured from the latest edit"
        );
        cx.background_executor
            .advance_clock(std::time::Duration::from_millis(100));
        cx.run_until_parked();
        assert!(stored().is_some());
        let restored = cx.new(|cx| Conversation::new(summary.clone(), store.clone(), cx));
        cx.run_until_parked();
        restored.update(cx, |view, cx| {
            assert_eq!(view.input.read(cx).content, "unsent text");
            assert_eq!(view.attachments.as_slice(), std::slice::from_ref(&file));
            assert!(view.follow_ups.state.draft.is_none());
            view.attachments.clear();
            view.input
                .update(cx, |input, cx| input.set_text(String::new(), cx));
        });
        cx.run_until_parked();
        cx.background_executor
            .advance_clock(std::time::Duration::from_millis(200));
        cx.run_until_parked();
        assert!(stored().is_none());
    }

    #[gpui::test]
    fn sending_a_saved_draft_preserves_the_new_composer(cx: &mut TestAppContext) {
        let window = conversation(cx);
        cx.update(|cx| {
            cx.update_global::<crate::settings::Preferences, _>(|prefs, _| {
                prefs.follow_up = "steer".into()
            })
        });
        let (controls, received) = std::sync::mpsc::channel();
        window
            .update(cx, |view, _, cx| {
                view.input
                    .update(cx, |i, cx| i.set_text("/draft send later".into(), cx));
                view.send(cx);
                view.busy = true;
                view.follow_ups.ready = true;
                view.controls = Some(controls);
                view.input
                    .update(cx, |i, cx| i.set_text("keep typing".into(), cx));
                view.attachments.push("/tmp/new-file.txt".into());
                view.draft_action(true, cx);
            })
            .unwrap();
        cx.run_until_parked();
        let control = received.try_recv().unwrap();
        let Decision::Steer(message) = control.decision else {
            panic!("expected saved draft");
        };
        assert_eq!(message.text, "send later");
        assert!(message.attachments.is_empty());
        window
            .update(cx, |view, _, cx| {
                assert_eq!(view.input.read(cx).content, "keep typing");
                assert_eq!(
                    view.attachments,
                    [std::path::PathBuf::from("/tmp/new-file.txt")]
                );
                assert!(view.follow_ups.state.draft.is_none());
            })
            .unwrap();
    }
}
