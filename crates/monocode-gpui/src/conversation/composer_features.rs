use super::*;
use std::path::PathBuf;
pub(crate) struct StartOrchestration(pub monocode_core::orchestration::Plan);
pub(crate) struct StopOrchestration;

#[cfg(test)]
#[gpui::test]
fn attachment_validation_resumes_when_shutdown_fails(test: &mut gpui::TestAppContext) {
    use monocode_core::store::Store;
    use std::sync::Mutex;

    let root = std::env::current_dir().unwrap();
    let selected = root.join("Cargo.toml");
    let queued = root.join("Cargo.lock");
    let store = Store::open(std::path::Path::new(":memory:")).unwrap();
    let summary = store.create("codex", "/project").unwrap();
    let window = test.update(|cx| {
        crate::input::bind(cx);
        cx.default_global::<crate::QuitGate>()
            .0
            .store(true, std::sync::atomic::Ordering::SeqCst);
        cx.open_window(Default::default(), |_, cx| {
            cx.new(|cx| Conversation::new(summary, Arc::new(Mutex::new(store)), cx))
        })
        .unwrap()
    });
    window
        .update(test, |view, _, cx| {
            view.attaching = true;
            view.pending_attachments.push(queued.clone());
            view.finish_attachment_read(Ok(vec![selected.clone()]), cx);
            view.add_attachments(vec!["ignored-during-shutdown".into()], cx);
            assert!(view.attachments.is_empty());
            assert!(view.attaching);
        })
        .unwrap();
    test.update(crate::cancel_shutdown);
    test.run_until_parked();
    window
        .update(test, |view, _, _| {
            assert_eq!(view.attachments, [selected, queued]);
            assert!(!view.attaching);
        })
        .unwrap();
}

impl Conversation {
    pub(crate) fn request_folder(&mut self, cx: &mut Context<Self>) {
        if self.settings.mono.is_none() {
            self.completion
                .update(cx, |completion, cx| completion.dismiss(cx));
            cx.emit(ChooseFolder(self.composer_anchor.clone()));
            cx.notify();
        }
    }
    pub(crate) fn folder_chosen(&mut self, cx: &mut Context<Self>) {
        self.folder_selected = true;
        let text = self.input.read(cx).content.clone();
        if text.trim().eq_ignore_ascii_case("/add-to-folder") {
            self.input
                .update(cx, |input, cx| input.set_text(format!("{text} "), cx));
        }
    }
    pub(crate) fn set_app_environment(
        &mut self,
        environment: std::collections::HashMap<String, String>,
    ) {
        self.app_environment = environment;
    }
    fn has_local_goal_provider(&self) -> bool {
        self.summary.provider == Kind::Claude.id()
            && self.settings.mono.is_none()
            && !self.is_remote()
    }

    pub(super) fn goal_available(&self) -> bool {
        self.goal_advertised
            && self.settings.pending_provider_switch.is_none()
            && self.has_local_goal_provider()
    }

    pub(super) fn goal_active(&self, cx: &gpui::App) -> bool {
        self.has_local_goal_provider()
            && input::Command::leading(self.input.read(cx).content.trim_start())
                == Some(input::Command::Goal)
    }

    pub(super) fn goal_command(&self, cx: &gpui::App) -> bool {
        self.goal_active(cx)
            || (self.has_local_goal_provider() && self.input.read(cx).content.trim() == "/goal")
    }

    pub(super) fn enter_goal(&mut self, condition: &str, cx: &mut Context<Self>) {
        self.goal_open = false;
        self.follow_ups.draft_selected = false;
        self.clear_submitted_mode(cx);
        self.input.update(cx, |input, cx| {
            input.set_text(format!("/goal {condition}"), cx);
        });
    }

    pub(super) fn toggle_goal(&mut self, cx: &mut Context<Self>) {
        let text = self.input.read(cx).content.to_string();
        if let Some(condition) = monocode_core::composer::consume_command(&text, "goal") {
            if self.goal_active(cx) {
                self.input
                    .update(cx, |input, cx| input.set_text(condition.to_owned(), cx));
            } else {
                self.enter_goal(condition, cx);
            }
            return;
        }
        let body = input::Command::leading(&text).map_or(text.as_str(), |mode| {
            text[mode.name().len() + 1..].trim_start()
        });
        self.enter_goal(body, cx);
    }

    pub(super) fn clear_goal(&mut self, cx: &mut Context<Self>) {
        const CLEAR: &str = "/goal clear";
        self.goal_open = false;
        if self.busy || self.stopping {
            if !self
                .follow_ups
                .state
                .messages
                .iter()
                .any(|message| message.text.trim() == CLEAR)
            {
                let message = self.message(CLEAR.into(), Vec::new(), Some("goal".into()), cx);
                self.insert_queue_message(message, 0, cx);
            }
        } else if !self.history_ready() {
            // Defer the operation so the launch still isolates any newer draft files.
            self.defer_history_action(Self::clear_goal, cx);
        } else {
            let message = self.message(CLEAR.into(), Vec::new(), Some("goal".into()), cx);
            self.launch_message(message, cx);
        }
        cx.notify();
    }

    pub(crate) fn enable_mode(&mut self, id: &str, cx: &mut Context<Self>) {
        let enabled = match id {
            "draft" => self.follow_ups.draft_selected,
            "plan" => self.settings.plan,
            "operator" => self.settings.operator,
            "orchestrator" => self.settings.orchestrator,
            _ => true,
        };
        if !enabled {
            self.toggle_mode(id, cx);
        }
    }
    pub(crate) fn clear_mode(&mut self, id: &str, cx: &mut Context<Self>) {
        let enabled = match id {
            "draft" => &mut self.follow_ups.draft_selected,
            "plan" => &mut self.settings.plan,
            "operator" => &mut self.settings.operator,
            "orchestrator" => &mut self.settings.orchestrator,
            _ => return,
        };
        if *enabled {
            // The input has already been edited. Clearing its old mode must
            // preserve the replacement text and the user's caret position.
            *enabled = false;
            self.save_settings(cx);
            cx.notify();
        }
    }
    pub(super) fn clear_submitted_mode(&mut self, cx: &mut Context<Self>) {
        // The accepted turn or queue item already owns its mode. The empty
        // composer starts a fresh draft, matching Composer.tsx's submit reset.
        self.settings.plan = false;
        self.settings.operator = false;
        self.settings.orchestrator = false;
        self.input
            .update(cx, |input, cx| input.selected_command(None, cx));
        // Stop recovery saves these settings after restoring the provider binding.
        if !self.recovering_stop {
            self.save_settings(cx);
        }
        cx.notify();
    }
    pub(crate) fn toggle_mode(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.is_remote() && matches!(id, "operator" | "orchestrator") {
            self.status = "This mode is not available on remote projects.".into();
            cx.notify();
            return;
        }
        if id != "draft" {
            self.follow_ups.draft_selected = false;
        }
        match id {
            "draft" => {
                self.follow_ups.draft_selected = !self.follow_ups.draft_selected;
                self.settings.plan = false;
                self.settings.operator = false;
                self.settings.orchestrator = false;
            }
            "plan" => {
                self.settings.plan = !self.settings.plan;
                self.settings.orchestrator = false;
                self.settings.operator = false;
            }
            "operator" => {
                self.settings.operator = !self.settings.operator;
                self.settings.plan = false;
                self.settings.orchestrator = false;
            }
            "orchestrator" => {
                self.settings.orchestrator = !self.settings.orchestrator;
                self.settings.plan = false;
                self.settings.operator = false;
            }
            _ => return,
        }
        let selected = if self.follow_ups.draft_selected {
            Some("draft")
        } else if self.settings.orchestrator {
            Some("orchestrator")
        } else if self.settings.plan {
            Some("plan")
        } else if self.settings.operator {
            Some("operator")
        } else {
            None
        };
        self.input.update(cx, |input, cx| {
            let leading = input::Command::leading(&input.content);
            if leading.map(input::Command::name) != selected {
                let body = leading.map_or(input.content.as_ref(), |mode| {
                    input.content[mode.name().len() + 1..].trim_start()
                });
                let next =
                    selected.map_or_else(|| body.to_owned(), |name| format!("/{name} {body}"));
                input.set_text(next, cx);
            }
        });
        self.save_settings(cx);
        cx.notify();
    }
    pub(super) fn consume_mode_command(
        &mut self,
        mut text: String,
        cx: &mut Context<Self>,
    ) -> String {
        for mode in ["plan", "operator", "orchestrator"] {
            if let Some(rest) = monocode_core::composer::consume_command(&text, mode) {
                let rest = rest.to_owned();
                match mode {
                    "plan" => {
                        self.settings.plan = true;
                        self.settings.orchestrator = false;
                        self.settings.operator = false;
                    }
                    "operator" => {
                        self.settings.operator = true;
                        self.settings.plan = false;
                        self.settings.orchestrator = false;
                    }
                    _ => {
                        self.settings.orchestrator = true;
                        self.settings.plan = false;
                        self.settings.operator = false;
                    }
                }
                self.save_settings(cx);
                text = if rest.is_empty() && mode == "operator" {
                    "Explain what you can do in Monoptah with the app CLI.".into()
                } else {
                    rest
                };
                break;
            }
        }
        text
    }
    pub(super) fn choose_attachments(&mut self, cx: &mut Context<Self>) {
        let paths = crate::attachment_tray::pick_files(cx);
        cx.spawn(async move |this, cx| {
            if let Some(paths) = paths.await {
                let _ = this.update(cx, |this, cx| this.add_attachments(paths, cx));
            }
        })
        .detach();
    }
    pub(super) fn paste_attachments(&mut self, cx: &mut Context<Self>) -> bool {
        use crate::attachment_tray::Pasted;
        let images = match crate::attachment_tray::pasted(cx) {
            None => return false,
            Some(Pasted::Paths(paths)) => {
                self.add_attachments(paths, cx);
                return true;
            }
            Some(Pasted::Images(images)) => images,
        };
        if self.attaching {
            return true;
        }
        self.attaching = true;
        let store = self.store.clone();
        let id = self.summary.id;
        let mut all = self.attachments.clone();
        let existing = all.len();
        let allow_folders = !self.is_remote();
        let work = cx.background_executor().spawn(async move {
            if all.len() + images.len() > monocode_core::composer::MAX_ATTACHMENTS
                || images.iter().map(|i| i.bytes().len() as u64).sum::<u64>()
                    > monocode_core::composer::MAX_EMBED_BYTES
            {
                return Err("Attach up to 20 files totalling 20 MB.".to_owned());
            }
            // Kept with the conversation so deleting it removes them.
            let root = locked(&store)?
                .thread_attachments_dir(id)?
                .unwrap_or_else(|| std::env::temp_dir().join("monocode-attachments"));
            std::fs::create_dir_all(&root).map_err(|e| e.to_string())?;
            for image in images {
                let path = root.join(format!(
                    "pasted-{}.{}",
                    monocode_core::mono::new_id(),
                    image.format().extension()
                ));
                std::fs::write(&path, image.bytes()).map_err(|e| e.to_string())?;
                all.push(path);
            }
            monocode_core::composer::validate_attachment_paths(&all, allow_folders)?;
            Ok(all.split_off(existing))
        });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                this.finish_attachment_read(result, cx);
            });
        })
        .detach();
        cx.notify();
        true
    }
    pub(super) fn add_attachments(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        if crate::saving_for_shutdown(cx) {
            return;
        }
        for path in paths {
            if !self.attachments.contains(&path) && !self.pending_attachments.contains(&path) {
                self.pending_attachments.push(path);
            }
        }
        // Rapid successive drops must wait for the active read, rather than
        // silently losing the later files (including during an image paste).
        if self.attaching || self.pending_attachments.is_empty() {
            return;
        }
        let incoming = std::mem::take(&mut self.pending_attachments);
        let mut all = self.attachments.clone();
        all.extend(incoming.iter().cloned());
        self.attaching = true;
        let allow_folders = !self.is_remote();
        let work = cx.background_executor().spawn(async move {
            monocode_core::composer::validate_attachment_paths(&all, allow_folders)
                .map(|_| incoming)
        });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                this.finish_attachment_read(result, cx);
            });
        })
        .detach();
        cx.notify();
    }
    fn finish_attachment_read(
        &mut self,
        result: Result<Vec<PathBuf>, String>,
        cx: &mut Context<Self>,
    ) {
        if crate::saving_for_shutdown(cx) {
            let view = cx.entity().downgrade();
            crate::resume_if_quit_fails(cx, move |cx| {
                let _ = view.update(cx, |this, cx| this.finish_attachment_read(result, cx));
            });
            return;
        }
        self.attaching = false;
        match result {
            Ok(paths) => {
                // Keep removals made while the background validation ran.
                for path in paths {
                    if !self.attachments.contains(&path) {
                        self.attachments.push(path);
                    }
                }
                self.attachment_error = None;
            }
            Err(error) => self.attachment_error = Some(error),
        }
        let pending = std::mem::take(&mut self.pending_attachments);
        self.add_attachments(pending, cx);
        cx.notify();
    }
    pub(super) fn attachment_chips(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        use crate::attachment_tray::{Ids, Tray, sync_photos, tray};
        sync_photos(&self.attachments, &mut self.attachment_photos, cx);
        let this = cx.entity().downgrade();
        let remove: crate::attachment_tray::OnRemove = std::rc::Rc::new(move |ix, _, cx| {
            let _ = this.update(cx, |this, cx| {
                if !crate::saving_for_shutdown(cx) && ix < this.attachments.len() {
                    this.attachments.remove(ix);
                    if this.attachments.is_empty() {
                        cx.emit(SessionChanged);
                    }
                    cx.notify();
                }
            });
        });
        let open: crate::attachment_tray::OnOpen = std::rc::Rc::new(|path, window, cx| {
            let preview = crate::image_lightbox::Open {
                source: crate::image_lightbox::Source::Path(path.to_path_buf()),
                alt: path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_string()
                    .into(),
            };
            window.dispatch_action(Box::new(preview), cx);
        });
        tray(
            Tray {
                paths: &self.attachments,
                photos: &self.attachment_photos,
                attaching: self.attaching,
                error: self.attachment_error.as_deref(),
                ids: Ids {
                    tray: "composer-attachments",
                    image: "composer-image",
                    file: "composer-file",
                    remove: "remove-attachment",
                },
                open_label: |label| format!("Open {label} full screen"),
            },
            remove,
            open,
        )
    }
    pub(super) fn finish_orchestration_plan(&mut self, cx: &mut Context<Self>) {
        if !self.planning_orchestration {
            return;
        }
        self.planning_orchestration = false;
        let rows = self.transcript.read(cx).source_rows();
        let start = rows.iter().rposition(|row| row.role == "user").unwrap_or(0);
        let text: String = rows[start..]
            .iter()
            .filter(|row| row.role == "assistant")
            .map(|row| row.text.as_str())
            .collect();
        match monocode_core::orchestration::parse(&text) {
            Ok(plan) => self.orchestration_plan = Some(plan),
            Err(error) => self.orchestration_error = Some(error),
        }
    }
    pub(crate) fn set_orchestration_progress(
        &mut self,
        progress: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.orchestration_progress = progress;
        if self.needs_history_restore() {
            self.load(cx);
        }
        cx.notify();
    }
    fn completed_successfully(&self) -> bool {
        self.status == "Ready"
            || (self.agent_outcome == Some(monocode_core::agent_status::Outcome::Completed)
                && crate::runtime::recovery::is_retained_status(&self.status))
    }
    pub(crate) fn external_outcome(&self, cx: &gpui::App) -> (bool, String) {
        let rows = self.transcript.read(cx).source_rows();
        let start = rows.iter().rposition(|row| row.role == "user").unwrap_or(0);
        let text = monocode_core::response::prose(&rows[start..]);
        (
            self.completed_successfully(),
            monocode_core::response::limit(&format!("{}\n{}", self.status, text), 12_000),
        )
    }
    pub(crate) fn worker_outcome(&self) -> Option<monocode_core::store::WorkerOutcome> {
        use monocode_core::store::WorkerOutcome;
        if self.busy || !self.history_loaded() {
            return None;
        }
        if self.notification_cancelled {
            return Some(WorkerOutcome::Stopped);
        }
        // A saved app launch can be idle briefly before its queue starts the turn.
        if self.external_submission_pending()
            || self.follow_ups.requested.is_some()
            || self.follow_ups.sending.is_some()
        {
            return None;
        }
        if !self.completed_successfully() {
            Some(WorkerOutcome::Failed)
        } else if self.summary.has_messages {
            Some(WorkerOutcome::Completed)
        } else {
            None
        }
    }
    pub(crate) fn ready_for_external(&self, cx: &gpui::App) -> bool {
        !crate::saving_for_shutdown(cx)
            && self.history_ready()
            && !self.editing_last_turn.pending()
            && !self.busy
            && !self.stopping
            && !self.preparing_worktree
            && !self.attaching
            && self.input.read(cx).content.is_empty()
            && self.attachments.is_empty()
    }
    /// Managed runs must wait for history restoration and worktree setup as
    /// well as the provider, including submissions deferred by the editor.
    pub(crate) fn external_submission_pending(&self) -> bool {
        self.busy
            || self.stopping
            || self.preparing_worktree
            || self.attaching
            || self.account_switching
            || self.loading
            || (!self.history_actions.is_empty() && self.history_ready())
            || self.editing_last_turn.pending()
            || self.mono_external_pending()
    }
    /// An evicted history can be restored for a managed run; a user's draft
    /// or an already accepted message must keep ownership of this composer.
    pub(crate) fn available_for_managed_run(&self, cx: &gpui::App) -> bool {
        !self.busy
            && !self.stopping
            && !self.preparing_worktree
            && !self.attaching
            && !self.account_switching
            && !self.editing_last_turn.pending()
            && !self.mono_external_pending()
            && self.input.read(cx).content.is_empty()
            && self.attachments.is_empty()
            && self.follow_ups.state.messages.is_empty()
            && self.follow_ups.state.draft.is_none()
            && !self.settings.worktree_removed
    }
    pub(crate) fn ready_for_coordinator_report(&self, cx: &gpui::App) -> bool {
        !self.is_remote()
            && self.cloud_location.located.is_none()
            && !self.move_locked
            && !self.cloud_locked
            && !self.auto_stopping
            && !self.external_submission_pending()
            && !self.reset_in_progress()
            && self.ready_for_external(cx)
            && self.available_for_managed_run(cx)
            && (self.settings.account.id == monocode_core::accounts::DEFAULT
                || crate::accounts::get(cx).is_none_or(|center| {
                    center.read(cx).book.exists(
                        Kind::from_id(&self.summary.provider),
                        &self.settings.account.id,
                    )
                }))
    }
    /// The runtime commits this message ID with the report's first transcript rows.
    pub(crate) fn send_operator_report(
        &mut self,
        id: String,
        prompt: String,
        cx: &mut Context<Self>,
    ) {
        debug_assert!(self.ready_for_coordinator_report(cx));
        let previous = self.settings.mono_message_id.replace(id);
        self.send_coordinator_report(prompt, cx);
        self.settings.mono_message_id = previous;
    }
    pub(crate) fn send_coordinator_report(&mut self, prompt: String, cx: &mut Context<Self>) {
        if !self.history_ready() || self.stopping {
            self.defer_history_action(move |this, cx| this.send_coordinator_report(prompt, cx), cx);
            return;
        }
        let internal = self.settings.internal_message;
        self.settings.internal_message = true;
        self.launch_prompt(prompt, cx);
        self.settings.internal_message = internal;
    }
    pub(super) fn orchestration_card(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.orchestration_plan.is_none()
            && self.orchestration_error.is_none()
            && self.orchestration_progress.is_none()
        {
            return None;
        }
        let mut card = composer_shelf::panel_frame(self.classic_layout)
            .id("orchestration-card")
            .p_3()
            .flex()
            .flex_col()
            .gap_2()
            .text_size(px(12.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(icon("share", 16.).text_color(tint(FUCHSIA_300, 0.8)))
                    .child(
                        self.orchestration_plan
                            .as_ref()
                            .map(|p| p.title.clone())
                            .unwrap_or_else(|| "Orchestrator".into()),
                    ),
            );
        if let Some(plan) = &self.orchestration_plan {
            card = card
                .child(
                    div()
                        .text_color(content(0.6))
                        .child(monocode_core::response::limit(&plan.summary, 600)),
                )
                .child(
                    div()
                        .id("orchestration-tasks")
                        .max_h(px(200.))
                        .overflow_y_scroll()
                        .children(plan.tasks.iter().map(|task| {
                            div()
                                .py_1()
                                .child(format!("{} · {}", task.id, task.title))
                                .child(div().text_size(px(10.)).text_color(content(0.4)).child(
                                    format!(
                                        "{}{}",
                                        task.files.join(", "),
                                        if task.depends_on.is_empty() {
                                            String::new()
                                        } else {
                                            format!(" · after {}", task.depends_on.join(", "))
                                        }
                                    ),
                                ))
                        })),
                );
            if self.orchestration_progress.is_none() {
                card = card.child(
                    div()
                        .flex()
                        .gap_2()
                        .child(
                            tool_pill("start-orchestration", "Start agents")
                                .bg(content(0.1))
                                .child("Start agents")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if let Some(plan) = this.orchestration_plan.clone() {
                                        cx.emit(StartOrchestration(plan));
                                    }
                                })),
                        )
                        .child(
                            tool_pill("dismiss-orchestration", "Dismiss plan")
                                .child("Dismiss")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.orchestration_plan = None;
                                    cx.notify();
                                })),
                        ),
                );
            }
        }
        if let Some(error) = &self.orchestration_error {
            card = card
                .child(div().text_color(tint(AMBER_400, 0.9)).child(error.clone()))
                .child(
                    tool_pill("dismiss-plan-error", "Dismiss")
                        .child("Dismiss")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.orchestration_error = None;
                            cx.notify();
                        })),
                );
        }
        if let Some(progress) = &self.orchestration_progress {
            card = card
                .child(div().text_color(content(0.6)).child(progress.clone()))
                .child(
                    tool_pill("stop-orchestration", "Stop agents")
                        .child("Stop agents")
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(StopOrchestration))),
                );
        }
        Some(card.into_any_element())
    }
}
