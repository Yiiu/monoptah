//! Permission requests take over the Native composer. Mono retains its shelf.
use super::*;
use gpui::{FocusHandle, KeyDownEvent, WeakEntity};
use std::{cell::RefCell, time::Duration};

const ENTER_GUARD: Duration = Duration::from_millis(600);

#[derive(Default)]
pub(super) struct State {
    current: RefCell<Option<String>>,
    motion: composer_shelf::Motion,
    takeover: Takeover,
}

struct Takeover {
    card: Option<Entity<ApprovalCard>>,
    visible_request: Option<String>,
    ordinal: usize,
    overlay: crate::questions::Overlay<ApprovalCard>,
}

impl Default for Takeover {
    fn default() -> Self {
        Self {
            card: None,
            visible_request: None,
            ordinal: 0,
            overlay: crate::questions::Overlay::named("composer-under-approval"),
        }
    }
}

impl State {
    fn sync(&self, id: Option<&str>, animate: bool) {
        let mut current = self.current.borrow_mut();
        if current.as_deref() != id {
            *current = id.map(str::to_owned);
            if let Some(id) = id {
                self.motion.insert(id, true, animate);
            }
        }
        self.motion.retain(id.into_iter(), animate);
    }
}

impl Conversation {
    pub(crate) fn active_composer_focus(&self, cx: &gpui::App) -> FocusHandle {
        if self.settings.mono.is_none() {
            if let Some((question, _)) = self.questions.front() {
                return question.focus_handle(cx);
            }
            if let Some(card) = &self.approval_ui.takeover.card {
                let card = card.read(cx);
                if self
                    .approvals
                    .front()
                    .is_some_and(|request| request.id == card.request.id)
                {
                    return card.preferred_focus(cx);
                }
            }
        }
        self.input.focus_handle(cx)
    }

    pub(super) fn dismiss_visible_approval(&mut self, cx: &mut Context<Self>) -> bool {
        if self.settings.mono.is_some() {
            return false;
        }
        let seen = self.approval_ui.takeover.visible_request.clone();
        if let Some(id) = seen {
            // The request displayed under the pointer/focus may have just been
            // resolved on another device. Escape cannot decide its successor.
            if self
                .approvals
                .front()
                .is_some_and(|approval| approval.id == id)
            {
                self.decide_notification_request(&id, Decision::Deny, cx);
            }
            return true;
        }
        // A newly arrived approval can precede the frame that takes focus.
        // Consume Escape without stopping the turn or deciding an unseen request.
        self.questions.is_empty() && !self.approvals.is_empty()
    }

    pub(super) fn wrap_approval(
        &mut self,
        composer: AnyElement,
        visible: bool,
        composer_focus: &FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let parent = cx.entity().downgrade();
        let takeover = &mut self.approval_ui.takeover;
        let pending = self.approvals.len();
        let previous = takeover.card.take();
        takeover.card = match self.approvals.front() {
            Some(request) => {
                if let Some(previous) =
                    previous.filter(|card| card.read(cx).request.id == request.id)
                {
                    previous.update(cx, |card, cx| {
                        card.configure(visible, takeover.ordinal + pending - 1, cx);
                    });
                    Some(previous)
                } else {
                    takeover.ordinal += 1;
                    let total = takeover.ordinal + pending - 1;
                    let request = request.clone();
                    Some(cx.new(|cx| {
                        ApprovalCard::new(parent, request, takeover.ordinal, total, visible, cx)
                    }))
                }
            }
            None => {
                takeover.ordinal = 0;
                if visible
                    && previous.as_ref().is_some_and(|card| {
                        card.read(cx).focus_handle(cx).contains_focused(window, cx)
                    })
                {
                    let focus = composer_focus.clone();
                    window.defer(cx, move |window, cx| window.focus(&focus, cx));
                }
                None
            }
        };
        let visible_request = self
            .approvals
            .front()
            .filter(|_| visible)
            .map(|request| request.id.as_str());
        if takeover.visible_request.as_deref() != visible_request {
            takeover.visible_request = visible_request.map(str::to_owned);
        }
        let card = takeover.card.as_ref().filter(|_| visible);
        takeover
            .overlay
            .wrap(composer, card, composer_focus, window, cx)
    }

    pub(super) fn approval_shelf(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let width = self.composer_anchor.get().map(|bounds| bounds.size.width);
        self.approval_ui.sync(
            self.approvals.front().map(|approval| approval.id.as_str()),
            !cx.reduce_motion() && width.is_some(),
        );
        let Some(approval) = self.approvals.front() else {
            return div().into_any_element();
        };
        let mut ink = shell_fill();
        ink.a = 1.;
        let deny_id = approval.id.clone();
        let session_id = approval.id.clone();
        let allow_id = approval.id.clone();
        let actions = div()
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(6.))
            .child(
                approval_button("approval-deny", "Deny")
                    .text_color(content(0.5))
                    .hover(|s| s.bg(content(0.08)).text_color(content(0.9)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.decide_notification_request(&deny_id, Decision::Deny, cx);
                    })),
            )
            .when(approval.can_remember, |d| {
                d.child(
                    approval_button("approval-session", "Allow for this session")
                        .bg(content(0.06))
                        .hover(|s| s.bg(content(0.1)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.decide_notification_request(&session_id, Decision::Session, cx);
                        })),
                )
            })
            .child(
                approval_button("approval-allow", "Allow once")
                    .bg(content(1.))
                    .text_color(ink)
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .hover(move |s| s.bg(content(0.85)).text_color(ink))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.decide_notification_request(&allow_id, Decision::Allow, cx);
                    })),
            );
        // The question and its answers share one row; any detail follows below.
        let card = composer_shelf::card("approval-request", self.classic_layout)
            .role(Role::Group)
            .aria_label(approval.title.clone())
            .child(
                div()
                    .debug_selector(|| "approval-header".into())
                    .min_h(px(32.))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(icon("square-lock", 14.).text_color(gpui::rgb(0xfbbf24)))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .py_1()
                            .text_color(content(0.75))
                            .child(approval.title.clone()),
                    )
                    .child(actions),
            )
            .when(!approval.detail.is_empty(), |card| {
                card.child(
                    div()
                        .id("approval-detail")
                        .role(Role::Label)
                        .aria_label(approval.detail.clone())
                        .border_t_1()
                        .border_color(content(0.05))
                        .py_1()
                        .max_h(px(180.))
                        .overflow_y_scroll()
                        .font_family(crate::fonts::mono())
                        .text_size(px(12.))
                        .line_height(px(18.))
                        .text_color(content(0.75))
                        .child(approval.detail.clone()),
                )
            });
        let card_width = (width.unwrap_or_default() - px(16.)).max(px(0.));
        composer_shelf::shelf("approval-shelf")
            .debug_selector(|| "approval-shelf".into())
            .child(self.approval_ui.motion.card(card, card_width, window))
            .into_any_element()
    }
}

struct ApprovalCard {
    conversation: WeakEntity<Conversation>,
    request: Approval,
    ordinal: usize,
    total: usize,
    focus: FocusHandle,
    visible: bool,
    focus_pending: bool,
    note: Option<Entity<input::Input>>,
    _note_observer: Option<Subscription>,
    enter_ready: bool,
    _guard: Option<gpui::Task<()>>,
}

impl Focusable for ApprovalCard {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}

impl ApprovalCard {
    fn new(
        conversation: WeakEntity<Conversation>,
        request: Approval,
        ordinal: usize,
        total: usize,
        visible: bool,
        cx: &mut Context<Self>,
    ) -> Self {
        let note = request.can_deny_with_message.then(|| {
            cx.new(|cx| {
                input::Input::field(
                    "Denial explanation",
                    "Tell the agent what to do instead…",
                    content(0.45),
                    cx,
                )
            })
        });
        let note_observer = note
            .as_ref()
            .map(|note| cx.observe(note, |_, _, cx| cx.notify()));
        Self {
            conversation,
            request,
            ordinal,
            total,
            focus: cx.focus_handle(),
            visible,
            focus_pending: visible,
            note,
            _note_observer: note_observer,
            enter_ready: false,
            _guard: None,
        }
    }

    fn preferred_focus(&self, cx: &gpui::App) -> FocusHandle {
        self.note
            .as_ref()
            .map_or_else(|| self.focus.clone(), |note| note.focus_handle(cx))
    }

    fn configure(&mut self, visible: bool, total: usize, cx: &mut Context<Self>) {
        if visible && !self.visible {
            self.focus_pending = true;
            self.enter_ready = false;
            self._guard = None;
        }
        if self.visible != visible || self.total != total {
            self.visible = visible;
            self.total = total;
            cx.notify();
        }
    }

    fn decide(&self, decision: Decision, cx: &mut Context<Self>) {
        let _ = self.conversation.update(cx, |conversation, cx| {
            conversation.decide_notification_request(&self.request.id, decision, cx);
        });
    }

    fn note(&self, cx: &gpui::App) -> Option<String> {
        let text = self.note.as_ref()?.read(cx).content.trim();
        (!text.is_empty()).then(|| text.to_owned())
    }

    fn enter(&self, cx: &mut Context<Self>) {
        if !self.enter_ready
            || self
                .note
                .as_ref()
                .is_some_and(|note| note.read(cx).is_composing())
        {
            return;
        }
        if let Some(note) = self.note(cx) {
            self.decide(Decision::DenyWith(note), cx);
        } else if self.request.can_allow_once {
            self.decide(Decision::Allow, cx);
        }
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let modifiers = event.keystroke.modifiers;
        if modifiers.platform || modifiers.control || modifiers.alt || modifiers.shift {
            return;
        }
        match event.keystroke.key.as_str() {
            "enter" | "space"
                if !self.focus.is_focused(window)
                    && !self.preferred_focus(cx).is_focused(window) =>
            {
                // A fresh activation belongs to the focused button.
                if self.enter_ready && !event.is_held {
                    return;
                }
            }
            "enter" if !event.is_held => self.enter(cx),
            "escape" if !event.is_held => {
                let _ = self.conversation.update(cx, |conversation, cx| {
                    conversation.dismiss_transient(window, cx);
                });
            }
            "enter" | "escape" => {}
            _ => return,
        }
        window.prevent_default();
        cx.stop_propagation();
    }
}

impl Render for ApprovalCard {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.focus_pending {
            self.focus_pending = false;
            let focus = self.preferred_focus(cx);
            window.defer(cx, move |window, cx| window.focus(&focus, cx));
        }
        if self._guard.is_none() {
            self._guard = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(ENTER_GUARD).await;
                let _ = this.update(cx, |card, cx| {
                    card.enter_ready = true;
                    cx.notify();
                });
            }));
        }
        let (fill, ink) = primary_action(true).unwrap_or_else(|| {
            let (fill, ink) = crate::composer_box::inverse_ink();
            (fill(1.), ink(1.))
        });
        let button = |id, label| approval_button(id, label).map(composer_dock::focus_dock_action);
        let has_note = self
            .note
            .as_ref()
            .is_some_and(|note| !note.read(cx).content.trim().is_empty());
        let deny_label = if has_note { "Deny with note" } else { "Deny" };
        crate::questions::takeover_frame()
            .id("approval-card")
            .debug_selector(|| "approval-card".into())
            .role(Role::Group)
            .aria_label(self.request.title.clone())
            .key_context("ApprovalCard")
            .track_focus(&self.focus)
            .capture_key_down(cx.listener(Self::key))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .px_3()
                    .pt_3()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .text_size(px(13.))
                            .child(icon("square-lock", 14.).text_color(warning_color()))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .child(self.request.title.clone()),
                            )
                            .when(self.total > 1, |d| {
                                d.child(
                                    div()
                                        .id("approval-position")
                                        .debug_selector(|| "approval-position".into())
                                        .role(Role::Status)
                                        .aria_label(format!(
                                            "Approval {} of {}",
                                            self.ordinal, self.total
                                        ))
                                        .flex_shrink_0()
                                        .font_features(crate::right_panel::tabular())
                                        .text_size(px(11.))
                                        .text_color(content(0.48))
                                        .child(format!("{} of {}", self.ordinal, self.total)),
                                )
                            }),
                    )
                    .when(!self.request.detail.is_empty(), |d| {
                        d.child(
                            div()
                                .id("approval-takeover-detail")
                                .role(Role::Label)
                                .aria_label(self.request.detail.clone())
                                .max_h(px(180.))
                                .overflow_y_scroll()
                                .rounded_md()
                                .bg(content(0.06))
                                .px_2()
                                .py_1()
                                .font_family(crate::fonts::mono())
                                .text_size(px(12.))
                                .line_height(px(18.))
                                .text_color(content(0.68))
                                .child(self.request.detail.clone()),
                        )
                    }),
            )
            .when_some(self.note.as_ref(), |d, note| {
                d.child(
                    div()
                        .id("approval-explanation")
                        .debug_selector(|| "approval-explanation".into())
                        .mx_3()
                        .mt_2()
                        .px_2()
                        .py_1()
                        .rounded_md()
                        .border_1()
                        .border_color(content(0.1))
                        .child(note.clone()),
                )
            })
            .child(
                div()
                    .flex()
                    .justify_end()
                    .items_center()
                    .flex_wrap()
                    .gap_1()
                    .p_3()
                    .child(
                        button("approval-deny", deny_label)
                            .gap_1()
                            .bg(content(0.06))
                            .hover(|style| style.bg(content(0.1)))
                            .when(has_note, |button| {
                                button.aria_description("Esc denies without sending the note")
                            })
                            .child(
                                crate::search::keycap(if has_note { "Enter" } else { "Esc" })
                                    .debug_selector(|| "approval-deny-shortcut".into()),
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                let decision =
                                    this.note(cx).map_or(Decision::Deny, Decision::DenyWith);
                                this.decide(decision, cx);
                            })),
                    )
                    .when(self.request.can_remember, |d| {
                        d.child(
                            button("approval-session", "Allow for this session")
                                .bg(content(0.06))
                                .hover(|style| style.bg(content(0.1)))
                                .on_click(
                                    cx.listener(|this, _, _, cx| {
                                        this.decide(Decision::Session, cx)
                                    }),
                                ),
                        )
                    })
                    .when(self.request.can_allow_once, |d| {
                        d.child(
                            button("approval-allow", "Allow once")
                                .gap_1()
                                .bg(fill)
                                .text_color(ink)
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .hover(move |style| style.bg(fill.blend(content(0.12))))
                                .when(!has_note, |button| {
                                    button.child(
                                        crate::search::keycap("Enter")
                                            .text_color(ink)
                                            .debug_selector(|| "approval-allow-shortcut".into()),
                                    )
                                })
                                .on_click(
                                    cx.listener(|this, _, _, cx| this.decide(Decision::Allow, cx)),
                                ),
                        )
                    }),
            )
    }
}

fn approval_button(id: &'static str, label: &'static str) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .debug_selector(move || id.into())
        .role(Role::Button)
        .aria_label(label)
        .cursor_pointer()
        .flex_shrink_0()
        .h(px(26.))
        .px(px(10.))
        .rounded_md()
        .flex()
        .items_center()
        .text_size(px(12.))
        .child(label)
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{TestAppContext, VisualTestContext, WindowHandle};
    use monocode_core::store::Store;
    use std::sync::Mutex;

    fn conversation(cx: &mut TestAppContext) -> WindowHandle<Conversation> {
        let store = Store::open(Path::new(":memory:")).unwrap();
        let summary = store.create("codex", "/tmp").unwrap();
        cx.update(|cx| {
            input::bind(cx);
            cx.set_global(crate::settings::Preferences {
                composer_mascot: false,
                follow_up: "queue".into(),
                ..Default::default()
            });
            cx.open_window(Default::default(), |_, cx| {
                cx.new(|cx| {
                    let mut view = Conversation::new(summary, Arc::new(Mutex::new(store)), cx);
                    view.loaded = true;
                    view.summary.has_messages = true;
                    view.busy = true;
                    view.follow_ups.state.paused = true;
                    view
                })
            })
            .unwrap()
        })
    }

    fn request(id: &str, can_remember: bool) -> Approval {
        Approval {
            id: id.into(),
            title: "Run a command?".into(),
            detail: "git status --short".into(),
            can_remember,
            can_allow_once: true,
            can_deny_with_message: false,
        }
    }

    fn held_enter(visual: &mut VisualTestContext) {
        visual.simulate_event(KeyDownEvent {
            keystroke: gpui::Keystroke::parse("enter").unwrap(),
            is_held: true,
            prefer_character_input: false,
        });
    }

    #[gpui::test]
    fn an_external_decision_cannot_make_escape_deny_the_unseen_next_request(
        cx: &mut TestAppContext,
    ) {
        let window = conversation(cx);
        cx.update(|cx| cx.set_reduce_motion(true));
        let (send, receive) = std::sync::mpsc::channel();
        let visual = &mut VisualTestContext::from_window(window.into(), cx);
        window
            .update(visual, |view, _, cx| {
                view.controls = Some(send);
                view.approvals
                    .extend([request("visible", false), request("unseen", false)]);
                cx.notify();
            })
            .unwrap();
        visual.run_until_parked();
        visual.refresh().unwrap();
        window
            .update(visual, |view, w, cx| {
                assert_eq!(view.approvals.pop_front().unwrap().id, "visible");
                assert!(view.dismiss_transient(w, cx));
                assert_eq!(view.approvals.front().unwrap().id, "unseen");
                assert!(view.responding());
                cx.notify();
            })
            .unwrap();
        assert!(receive.try_recv().is_err());
    }

    #[gpui::test]
    fn approval_enter_waits_for_each_request_and_preserves_the_composer_draft(
        cx: &mut TestAppContext,
    ) {
        let window = conversation(cx);
        cx.update(|cx| cx.set_reduce_motion(true));
        let (send, receive) = std::sync::mpsc::channel();
        let visual = &mut VisualTestContext::from_window(window.into(), cx);
        window
            .update(visual, |view, w, cx| {
                view.controls = Some(send);
                view.input
                    .update(cx, |input, cx| input.set_text("Keep this draft".into(), cx));
                w.focus(&view.input.focus_handle(cx), cx);
                cx.notify();
            })
            .unwrap();
        visual.run_until_parked();
        visual.refresh().unwrap();
        let transcript = window
            .update(visual, |view, _, cx| {
                view.transcript.read(cx).list.viewport_bounds()
            })
            .unwrap();
        window
            .update(visual, |view, _, cx| {
                view.approvals
                    .extend([request("first", true), request("next", false)]);
                cx.notify();
            })
            .unwrap();
        visual.run_until_parked();
        visual.refresh().unwrap();
        assert!(visual.debug_bounds("approval-card").is_some());
        assert!(visual.debug_bounds("approval-position").is_some());
        assert!(visual.debug_bounds("approval-explanation").is_none());
        window
            .update(visual, |view, w, cx| {
                assert!(!view.input.focus_handle(cx).is_focused(w));
                assert_eq!(view.transcript.read(cx).list.viewport_bounds(), transcript);
            })
            .unwrap();
        for id in ["first", "next"] {
            visual.simulate_keystrokes("enter");
            assert!(
                receive.try_recv().is_err(),
                "{id} should have its own enter guard"
            );
            visual.executor().advance_clock(ENTER_GUARD);
            visual.run_until_parked();
            held_enter(visual);
            assert!(receive.try_recv().is_err());
            visual.simulate_keystrokes("enter");
            let control = receive.try_recv().unwrap();
            assert_eq!(control.id, id);
            assert!(matches!(control.decision, Decision::Allow));
        }
        visual.run_until_parked();
        visual.refresh().unwrap();
        assert!(visual.debug_bounds("approval-card").is_none());
        window
            .update(visual, |view, w, cx| {
                assert!(view.input.focus_handle(cx).is_focused(w));
                assert_eq!(view.input.read(cx).content, "Keep this draft");
                assert!(view.responding());
            })
            .unwrap();
    }

    #[gpui::test]
    fn approval_enter_activates_the_focused_deny_button(cx: &mut TestAppContext) {
        let window = conversation(cx);
        cx.update(|cx| cx.set_reduce_motion(true));
        let (send, receive) = std::sync::mpsc::channel();
        let visual = &mut VisualTestContext::from_window(window.into(), cx);
        window
            .update(visual, |view, _, cx| {
                view.controls = Some(send);
                view.approvals.push_back(Approval {
                    can_deny_with_message: true,
                    ..request("deny", true)
                });
                cx.notify();
            })
            .unwrap();
        visual.run_until_parked();
        visual.refresh().unwrap();
        window
            .update(visual, |view, w, cx| {
                let card = view.approval_ui.takeover.card.as_ref().unwrap().read(cx);
                let note = card.preferred_focus(cx);
                let card = card.focus.clone();
                assert!(note.is_focused(w));
                w.focus_next(cx);
                assert!(!note.is_focused(w));
                assert!(card.contains_focused(w, cx));
            })
            .unwrap();
        visual.refresh().unwrap();

        let release_enter = |visual: &mut VisualTestContext| {
            visual.simulate_event(gpui::KeyUpEvent {
                keystroke: gpui::Keystroke::parse("enter").unwrap(),
            });
        };
        visual.simulate_keystrokes("enter");
        release_enter(visual);
        assert!(receive.try_recv().is_err());
        visual.executor().advance_clock(ENTER_GUARD);
        visual.run_until_parked();
        held_enter(visual);
        release_enter(visual);
        assert!(receive.try_recv().is_err());

        visual.simulate_keystrokes("enter");
        release_enter(visual);
        let control = receive.try_recv().unwrap();
        assert_eq!(control.id, "deny");
        assert!(matches!(control.decision, Decision::Deny));
        assert!(receive.try_recv().is_err());
    }

    #[gpui::test]
    fn approval_supports_feedback_and_escape_without_stopping(cx: &mut TestAppContext) {
        let window = conversation(cx);
        cx.update(|cx| cx.set_reduce_motion(true));
        let (send, receive) = std::sync::mpsc::channel();
        let visual = &mut VisualTestContext::from_window(window.into(), cx);
        window
            .update(visual, |view, _, cx| {
                view.controls = Some(send);
                view.approvals.extend([
                    Approval {
                        can_deny_with_message: true,
                        ..request("feedback", false)
                    },
                    Approval {
                        can_allow_once: false,
                        ..request("escape", false)
                    },
                    request("resolved-elsewhere", false),
                ]);
                cx.notify();
            })
            .unwrap();
        visual.run_until_parked();
        visual.refresh().unwrap();
        assert!(visual.debug_bounds("approval-explanation").is_some());
        assert!(visual.debug_bounds("approval-allow-shortcut").is_some());
        window
            .update(visual, |view, w, cx| {
                let card = view.approval_ui.takeover.card.as_ref().unwrap();
                let note = card.read(cx).note.as_ref().unwrap().clone();
                assert!(note.focus_handle(cx).is_focused(w));
                let outside = cx.focus_handle();
                w.focus(&outside, cx);
                w.focus(&view.active_composer_focus(cx), cx);
                assert!(note.focus_handle(cx).is_focused(w));
                note.update(cx, |note, cx| {
                    note.set_text("Try the read-only command".into(), cx)
                });
            })
            .unwrap();
        visual.refresh().unwrap();
        assert!(visual.debug_bounds("approval-deny-shortcut").is_some());
        assert!(visual.debug_bounds("approval-allow-shortcut").is_none());
        visual.simulate_keystrokes("enter");
        assert!(receive.try_recv().is_err());
        visual.executor().advance_clock(ENTER_GUARD);
        visual.run_until_parked();
        held_enter(visual);
        assert!(receive.try_recv().is_err());
        visual.simulate_keystrokes("enter");
        let control = receive.try_recv().unwrap();
        assert_eq!(control.id, "feedback");
        assert!(
            matches!(control.decision, Decision::DenyWith(note) if note == "Try the read-only command")
        );

        visual.executor().advance_clock(ENTER_GUARD);
        visual.run_until_parked();
        visual.simulate_keystrokes("enter");
        assert!(receive.try_recv().is_err());
        assert!(visual.debug_bounds("approval-allow").is_none());
        visual.simulate_keystrokes("escape");
        let control = receive.try_recv().unwrap();
        assert_eq!(control.id, "escape");
        assert!(matches!(control.decision, Decision::Deny));

        window
            .update(visual, |view, _, cx| {
                assert!(view.responding());
                // Desktop can receive this removal from a notification or device.
                view.approvals
                    .retain(|approval| approval.id != "resolved-elsewhere");
                cx.notify();
            })
            .unwrap();
        visual.run_until_parked();
        visual.refresh().unwrap();
        assert!(visual.debug_bounds("approval-card").is_none());
        window
            .update(visual, |view, w, cx| {
                assert!(view.input.focus_handle(cx).is_focused(w))
            })
            .unwrap();
    }

    #[gpui::test]
    fn approval_card_buttons_resolve_each_request_with_the_selected_decision(
        cx: &mut TestAppContext,
    ) {
        let window = conversation(cx);
        cx.update(|cx| cx.set_reduce_motion(true));
        let (send, receive) = std::sync::mpsc::channel();
        window
            .update(cx, |view, _, cx| {
                view.controls = Some(send);
                view.approvals.extend([
                    request("once", true),
                    request("session", true),
                    request("denied", false),
                ]);
                cx.notify();
            })
            .unwrap();
        let visual = &mut VisualTestContext::from_window(window.into(), cx);
        visual.refresh().unwrap();
        let card = visual.debug_bounds("approval-card").unwrap();
        for button in ["approval-deny", "approval-session", "approval-allow"] {
            let bounds = visual.debug_bounds(button).unwrap();
            assert!(bounds.top() >= card.top() && bounds.bottom() <= card.bottom());
        }
        for (button, id) in [
            ("approval-allow", "once"),
            ("approval-session", "session"),
            ("approval-deny", "denied"),
        ] {
            if id == "denied" {
                assert!(visual.debug_bounds("approval-session").is_none());
            }
            let bounds = visual.debug_bounds(button).unwrap();
            visual.simulate_click(bounds.center(), Default::default());
            visual.refresh().unwrap();
            let control = receive.try_recv().unwrap();
            assert_eq!(control.id, id);
            assert!(matches!(
                (id, control.decision),
                ("once", Decision::Allow)
                    | ("session", Decision::Session)
                    | ("denied", Decision::Deny)
            ));
            assert!(receive.try_recv().is_err());
        }
        assert!(visual.debug_bounds("approval-card").is_none());
        window
            .read_with(visual, |view, _| assert!(view.approvals.is_empty()))
            .unwrap();
    }
}
