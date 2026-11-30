//! Sections of the Native conversation's shared composer card.
mod fold;

use super::*;
use crate::disclosure::Disclosure;
use gpui::{Div, Render, Stateful, WeakEntity};
use std::time::Duration;

use fold::{ALERT_HEIGHT, DockSizes, HEADER_HEIGHT, STATUS_HEIGHT, dock_budget, fold};
pub(super) use fold::{
    BACKGROUND_ROW_HEIGHT, DockOverrides, GOAL_HEIGHT, MORE_HEIGHT, QUEUE_ROW_HEIGHT, QueueFold,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ToolbarWidth {
    Full,
    Compact,
    Icons,
}

impl ToolbarWidth {
    pub(super) fn from_available(width: f32) -> Self {
        if width < 340. {
            Self::Icons
        } else if width < 420. {
            Self::Compact
        } else {
            Self::Full
        }
    }
}

pub(super) fn send_hint(alternate_action: &'static str, modifier_held: bool) -> Stateful<Div> {
    let modifier = if cfg!(target_os = "macos") {
        "⌘"
    } else {
        "Ctrl"
    };
    let action = alternate_action.to_ascii_lowercase();
    div()
        .id("send-hint")
        .debug_selector(|| "send-hint".into())
        .role(Role::Label)
        .aria_label(if modifier_held {
            format!("Enter to {action}")
        } else {
            format!("{modifier} Enter to {action}")
        })
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap_1()
        .text_size(px(11.))
        .text_color(content(0.42))
        .when(!modifier_held, |d| d.child(crate::search::keycap(modifier)))
        .child(crate::search::keycap("Enter"))
        .child(
            div()
                .debug_selector(move || {
                    format!("send-hint-{alternate_action}").to_ascii_lowercase()
                })
                .child(action),
        )
}

#[derive(Clone, Copy)]
pub(super) enum DockSection {
    Queue,
    Background,
}

#[derive(Default)]
pub(super) struct DockDisclosures {
    queue: Option<QueueDisclosures>,
    background: Option<Disclosure>,
}

pub(super) struct QueueDisclosures {
    pub(super) first: Disclosure,
    pub(super) rest: Disclosure,
    pub(super) summary: Disclosure,
}

impl QueueDisclosures {
    fn new(fold: QueueFold) -> Self {
        Self {
            first: Disclosure::new(fold != QueueFold::Header),
            rest: Disclosure::new(fold == QueueFold::Expanded),
            summary: Disclosure::new(fold == QueueFold::Next),
        }
    }

    fn update(&mut self, fold: QueueFold, animate: bool, now: Instant) {
        self.first.set(fold != QueueFold::Header, animate, now);
        self.rest.set(fold == QueueFold::Expanded, animate, now);
        self.summary.set(fold == QueueFold::Next, animate, now);
    }

    fn animating(&self, now: Instant) -> bool {
        [&self.first, &self.rest, &self.summary]
            .iter()
            .any(|part| part.animating(now))
    }
}

impl DockDisclosures {
    fn update(
        &mut self,
        queue: QueueFold,
        background: bool,
        animate: bool,
        now: Instant,
        window: &Window,
    ) {
        let queue_regions = self
            .queue
            .get_or_insert_with(|| QueueDisclosures::new(queue));
        queue_regions.update(queue, animate, now);
        let background_region = self
            .background
            .get_or_insert_with(|| Disclosure::new(background));
        background_region.set(background, animate, now);
        if queue_regions.animating(now) || background_region.animating(now) {
            window.request_animation_frame();
        }
    }
}

impl Conversation {
    pub(super) fn dock_pane_probe(&self, cx: &Context<Self>) -> impl IntoElement {
        let previous = self.dock_budget;
        let entity = cx.entity().downgrade();
        canvas(
            move |bounds, _, cx| {
                let budget = dock_budget(bounds.size.height.as_f32());
                if previous != Some(budget) {
                    cx.defer(move |cx| {
                        let _ = entity.update(cx, |this, cx| {
                            if this.dock_budget != Some(budget) {
                                this.dock_budget = Some(budget);
                                cx.notify();
                            }
                        });
                    });
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0()
    }

    pub(super) fn dock_toolbar_probe(&self, cx: &Context<Self>) -> impl IntoElement {
        let previous = self.dock_toolbar_width;
        let entity = cx.entity().downgrade();
        canvas(
            move |bounds, _, cx| {
                let width = ToolbarWidth::from_available(bounds.size.width.as_f32() - 16.);
                if previous != Some(width) {
                    cx.defer(move |cx| {
                        let _ = entity.update(cx, |this, cx| {
                            if this.dock_toolbar_width != Some(width) {
                                this.dock_toolbar_width = Some(width);
                                cx.notify();
                            }
                        });
                    });
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0()
    }

    pub(super) fn dock_sections(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let status = self.composer_status(cx);
        let goal = self.goal_shelf(cx);
        let alerts = self.dock_alerts(cx);
        let sizes = DockSizes {
            status: status.is_some(),
            alerts: alerts.len(),
            goal: goal.is_some(),
            queue: self.follow_ups.state.messages.len(),
            background: self.background.tasks.len(),
        };
        let budget = self
            .dock_budget
            .unwrap_or_else(|| dock_budget(window.viewport_size().height.as_f32()));
        let mut folded = fold(&sizes, budget, &self.dock_overrides);
        if self.follow_ups.edit.is_some() && self.dock_overrides.queue_expanded != Some(false) {
            folded.queue = QueueFold::Expanded;
        }
        let now = Instant::now();
        self.dock_disclosures.update(
            folded.queue,
            folded.background_expanded,
            !cx.reduce_motion(),
            now,
            window,
        );
        let queue = self.message_queue(
            folded.queue,
            self.dock_disclosures.queue.as_ref().unwrap(),
            now,
            window,
            cx,
        );
        let background = self.background_shelf(
            folded.background_expanded,
            self.dock_disclosures.background.as_ref().unwrap(),
            now,
            window,
            cx,
        );
        status
            .into_iter()
            .chain(alerts)
            .chain(goal)
            .chain(queue)
            .chain(background)
            .collect()
    }

    fn dock_alerts(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        [
            self.queue_alert(cx),
            (!self.is_remote()).then(|| self.usage_notice(false, cx)).flatten(),
            self.remote_notice(cx),
            self.cloud_sync_notice(cx),
            self.move_notice(cx),
            (!self.is_remote()).then(|| self.auth_alert(cx)).flatten(),
            self.settings.worktree_removed.then(|| {
                alert_row("dock-alert-worktree", "Worktree deleted")
                    .child(icon("circle-alert", 14.).text_color(warning_color()))
                    .child(alert_text("Worktree deleted. Select a branch or worktree to continue this conversation."))
                    .child(
                        tool_pill("reattach-worktree", "Select worktree")
                            .map(focus_dock_action)
                            .child("Select worktree")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_git(GitMode::Worktree, window, cx);
                            })),
                    )
                    .into_any_element()
            }),
            self.settings.handoff.as_ref().map(|handoff| {
                alert_row("dock-alert-handoff", "Handoff")
                    .child(icon("response-handoff", 14.))
                    .child(alert_text(format!(
                        "Handoff from {} · Add your next instruction below",
                        Kind::from_id(&handoff.from).label()
                    )))
                    .child(
                        tool_pill("dismiss-handoff", "Dismiss handoff")
                            .map(focus_dock_action)
                            .child(icon("close", 12.))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.settings.handoff = None;
                                this.save_settings(cx);
                                cx.notify();
                            })),
                    )
                    .into_any_element()
            }),
        ]
        .into_iter()
        .flatten()
        .collect()
    }

    pub(super) fn toggle_dock_section(
        &mut self,
        section: DockSection,
        expanded: bool,
        cx: &mut Context<Self>,
    ) {
        let target = match section {
            DockSection::Queue => &mut self.dock_overrides.queue_expanded,
            DockSection::Background => &mut self.dock_overrides.background_expanded,
        };
        *target = Some(expanded);
        cx.notify();
    }

    pub(crate) fn reset_dock_overrides(&mut self, cx: &mut Context<Self>) {
        if self.dock_overrides != DockOverrides::default() {
            self.dock_overrides = DockOverrides::default();
            self.dock_disclosures = DockDisclosures::default();
            cx.notify();
        }
    }

    fn composer_status(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (phase, diagnostics) =
            if let Some((label, diagnostics)) = self.composer_provider_status() {
                (Some(label), diagnostics)
            } else if self.loading
                || (self.cloud_start_blocks() && self.status == "Loading conversation…")
                || self.settings.usage_limit.is_some()
            {
                (None, false)
            } else if self.stopping {
                (Some("Stopping…".into()), false)
            } else if self.busy
                && matches!(
                    self.status.as_str(),
                    "Ready" | "Loading conversation…" | "Thinking…"
                )
            {
                (Some("Working".into()), false)
            } else if self.busy || self.status != "Ready" {
                (Some(self.status.clone().into()), false)
            } else {
                (None, false)
            };
        if phase.is_none() && !self.busy && self.dock_status.is_none() {
            return None;
        }
        let transcript = self.transcript.clone();
        let parent = cx.entity().downgrade();
        let status = self
            .dock_status
            .get_or_insert_with(|| cx.new(|cx| StatusLine::new(parent, transcript, cx)))
            .clone();
        let cwd = self.execution_cwd().to_owned();
        status.update(cx, |status, cx| {
            status.configure(
                StatusState {
                    phase: phase.clone(),
                    diagnostics,
                    busy: self.busy,
                    stopping: self.stopping,
                    started_at: self.dock_turn_started_at.filter(|_| self.busy),
                    background: self.background.tasks.len(),
                    cwd,
                },
                cx,
            );
        });
        phase.map(|_| {
            status
                .cached(
                    StyleRefinement::default()
                        .w_full()
                        .h(px(STATUS_HEIGHT))
                        .flex_shrink_0(),
                )
                .into_any_element()
        })
    }
}

pub(super) fn dock_row(height: f32) -> Div {
    div()
        .w_full()
        .h(px(height))
        .flex_shrink_0()
        .border_b_1()
        .border_color(content(0.08))
        .flex()
        .items_center()
        .gap_2()
        .px_3()
        .text_size(px(12.))
        .text_color(content(0.7))
}

pub(super) fn alert_row(id: &'static str, label: impl Into<SharedString>) -> Stateful<Div> {
    dock_row(ALERT_HEIGHT)
        .id(id)
        .debug_selector(move || id.into())
        .role(Role::Alert)
        .aria_label(label)
}

pub(super) fn focus_dock_action(button: Stateful<Div>) -> Stateful<Div> {
    button
        .tab_index(0)
        .focus_visible(|style| style.border_1().border_color(content(0.65)))
}

pub(super) fn alert_text(text: impl Into<SharedString>) -> Div {
    let text = text.into();
    div().min_w_0().flex_1().truncate().child(text)
}

pub(super) fn dock_header(
    section: DockSection,
    label: &str,
    expanded: bool,
    cx: &Context<Conversation>,
) -> Stateful<Div> {
    let (id, glyph) = match section {
        DockSection::Queue => ("dock-queue-header", "queue-list"),
        DockSection::Background => ("dock-background-header", "layers"),
    };
    dock_row(HEADER_HEIGHT)
        .id(id)
        .debug_selector(move || id.into())
        .role(Role::Button)
        .aria_label(label.to_owned())
        .aria_expanded(expanded)
        .tab_index(0)
        .focus_visible(|s| s.border_color(content(0.65)))
        .hover(|s| s.bg(content(0.05)))
        .child(icon(
            if expanded {
                "chevron-down"
            } else {
                "chevron-right"
            },
            12.,
        ))
        .child(icon(glyph, 14.))
        .child(
            div()
                .flex_shrink_0()
                .font_weight(gpui::FontWeight::MEDIUM)
                .child(label.to_owned()),
        )
        .on_click(cx.listener(move |this, _, _, cx| {
            this.toggle_dock_section(section, !expanded, cx);
        }))
}

#[derive(Default, PartialEq, Eq)]
struct StatusState {
    phase: Option<SharedString>,
    diagnostics: bool,
    busy: bool,
    stopping: bool,
    started_at: Option<Instant>,
    background: usize,
    cwd: String,
}

pub(super) struct StatusLine {
    conversation: WeakEntity<Conversation>,
    transcript: Entity<TranscriptView>,
    _transcript_observer: Subscription,
    live_step: crate::transcript::LiveStep,
    state: StatusState,
    clock: Option<gpui::Task<()>>,
}

impl StatusLine {
    fn new(
        conversation: WeakEntity<Conversation>,
        transcript: Entity<TranscriptView>,
        cx: &mut Context<Self>,
    ) -> Self {
        let observer = cx.observe(&transcript, |this, _, cx| {
            if this.state.busy && this.state.phase.is_some() {
                cx.notify();
            }
        });
        Self {
            conversation,
            transcript,
            _transcript_observer: observer,
            live_step: Default::default(),
            state: StatusState::default(),
            clock: None,
        }
    }

    fn configure(&mut self, state: StatusState, cx: &mut Context<Self>) {
        if self.state != state {
            self.state = state;
            cx.notify();
        }

        if !self.state.busy || self.state.phase.is_none() {
            self.clock = None;
        } else if self.clock.is_none() {
            self.clock = Some(cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(Duration::from_secs(1)).await;
                    if this.update(cx, |_, cx| cx.notify()).is_err() {
                        break;
                    }
                }
            }));
        }
    }
}

impl Render for StatusLine {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let phase = self.state.phase.clone().unwrap_or_default();
        let elapsed = self
            .state
            .started_at
            .map(|start| crate::shell::live_elapsed(start.elapsed().as_millis() as u64));
        let step = (self.state.busy && !self.state.stopping)
            .then(|| {
                let transcript = self.transcript.read(cx);
                transcript.active_turn()?;
                transcript.live_turn(
                    &self.state.cwd,
                    monocode_core::time::now_ms(),
                    &mut self.live_step,
                )
            })
            .flatten();
        let background = self.state.background;
        let parent = self.conversation.clone();
        let diagnostics_parent = self.conversation.clone();
        dock_row(STATUS_HEIGHT)
            .id("dock-status")
            .debug_selector(|| "dock-status".into())
            .when(self.state.busy, |d| {
                d.child(crate::session_mark::spinner(
                    "dock-status-spinner",
                    crate::pulse::Rate::Half,
                ))
            })
            .child(
                div()
                    .id("provider-status")
                    .debug_selector(|| "provider-status".into())
                    .role(Role::Status)
                    .aria_label(phase.clone())
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(div().min_w_0().truncate().child(phase))
                    .when_some(elapsed, |d, elapsed| {
                        d.child(
                            div()
                                .id("dock-elapsed")
                                .debug_selector(|| "dock-elapsed".into())
                                .flex_shrink_0()
                                .font_features(crate::right_panel::tabular())
                                .text_color(content(0.55))
                                .child(elapsed),
                        )
                    }),
            )
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .truncate()
                    .text_color(content(0.48))
                    .children(step.map(|step| format!("· {step}"))),
            )
            .when(self.state.diagnostics, |d| {
                d.child(
                    icon_button("copy-turn-diagnostics", "Copy turn diagnostics", "copy")
                        .debug_selector(|| "copy-turn-diagnostics".into())
                        .on_click(move |_, _, cx| {
                            let _ = diagnostics_parent
                                .update(cx, |this, cx| this.copy_turn_diagnostics(cx));
                        }),
                )
            })
            .when(background > 0, |d| {
                d.child(
                    tool_pill("dock-status-background", "Show background tasks")
                        .map(focus_dock_action)
                        .h(px(22.))
                        .child(format!("{background} background"))
                        .on_click(move |_, _, cx| {
                            let _ = parent.update(cx, |this, cx| {
                                this.toggle_dock_section(DockSection::Background, true, cx);
                            });
                        }),
                )
            })
            .when(self.state.busy && !self.state.stopping, |d| {
                d.child(
                    div()
                        .flex_shrink_0()
                        .text_color(content(0.45))
                        .child("Esc to stop"),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{
        Bounds, TestAppContext, VisualTestContext, WindowBounds, WindowHandle, WindowOptions,
    };
    use monocode_core::{follow_up::Message, provider::BackgroundTask, store::Store, usage::Limit};
    use std::sync::Mutex;

    fn conversation(height: f32, cx: &mut TestAppContext) -> WindowHandle<Conversation> {
        let store = Store::open(Path::new(":memory:")).unwrap();
        let mut summary = store.create("claude", "/workspace").unwrap();
        summary.has_messages = true;
        cx.update(|cx| {
            cx.set_reduce_motion(true);
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        gpui::point(px(0.), px(0.)),
                        gpui::size(px(900.), px(height)),
                    ))),
                    ..Default::default()
                },
                |_, cx| {
                    cx.new(|cx| {
                        let mut view = Conversation::new(summary, Arc::new(Mutex::new(store)), cx);
                        view.loaded = true;
                        view.status = "Ready".into();
                        view
                    })
                },
            )
            .unwrap()
        })
    }

    #[gpui::test]
    fn a_single_queued_message_collapses_to_its_header(cx: &mut TestAppContext) {
        let window = conversation(900., cx);
        let visual = &mut VisualTestContext::from_window(window.into(), cx);
        window
            .update(visual, |view, _, cx| {
                view.follow_ups.state.paused = true;
                view.follow_ups.state.messages = vec![Message {
                    id: "single".into(),
                    text: "A queued message".into(),
                    ..Default::default()
                }];
                cx.notify();
            })
            .unwrap();
        visual.refresh().unwrap();
        assert!(visual.debug_bounds("queued-single").is_some());
        let header = visual.debug_bounds("dock-queue-header").unwrap();
        visual.simulate_click(header.center(), Default::default());
        visual.refresh().unwrap();
        assert!(visual.debug_bounds("queued-single").is_none());

        let header = visual.debug_bounds("dock-queue-header").unwrap();
        visual.simulate_click(header.center(), Default::default());
        visual.refresh().unwrap();
        assert!(visual.debug_bounds("queued-single").is_some());
    }

    #[test]
    fn queue_regions_animate_across_manual_collapse_and_automatic_preview() {
        let now = Instant::now();
        let middle = now + crate::disclosure::DURATION / 2;
        let end = now + crate::disclosure::DURATION;
        let in_motion = |value| 0. < value && value < 1.;

        let mut regions = QueueDisclosures::new(QueueFold::Expanded);
        regions.update(QueueFold::Header, true, now);
        assert!(regions.animating(middle));
        assert!(in_motion(regions.first.fraction(middle)));
        assert!(in_motion(regions.rest.fraction(middle)));
        assert!(!regions.first.mounted(end));
        assert!(!regions.rest.mounted(end));

        regions.update(QueueFold::Expanded, true, end);
        assert!(in_motion(
            regions
                .first
                .fraction(end + crate::disclosure::DURATION / 2)
        ));
        let automatic = end + crate::disclosure::DURATION;
        regions.update(QueueFold::Next, true, automatic);
        let automatic_middle = automatic + crate::disclosure::DURATION / 2;
        assert_eq!(regions.first.fraction(automatic_middle), 1.);
        assert!(in_motion(regions.rest.fraction(automatic_middle)));
        assert!(in_motion(regions.summary.fraction(automatic_middle)));

        regions.update(QueueFold::Header, false, automatic_middle);
        let rest = automatic + crate::disclosure::DURATION;
        assert!(!regions.animating(rest));
        assert!(!regions.first.mounted(rest));
        assert!(!regions.summary.mounted(rest));
    }

    #[gpui::test]
    fn composer_clock_updates_the_status_without_rerendering_the_transcript(
        cx: &mut TestAppContext,
    ) {
        let window = conversation(900., cx);
        let visual = &mut VisualTestContext::from_window(window.into(), cx);
        visual.refresh().unwrap();
        assert!(visual.debug_bounds("dock-status").is_none());
        let transcript = window
            .update(visual, |view, _, cx| {
                view.begin_turn(cx);
                cx.notify();
                view.transcript.clone()
            })
            .unwrap();
        visual.run_until_parked();
        visual.refresh().unwrap();
        let status = visual.debug_bounds("dock-status").unwrap();
        let composer = visual.debug_bounds("composer-box").unwrap();
        let field = visual.debug_bounds("composer-field").unwrap();
        assert_eq!(status.top(), composer.top() + px(1.));
        assert_eq!(status.size.height, px(STATUS_HEIGHT));
        assert!(status.bottom() <= field.top());
        let renders = visual.update(|_, cx| transcript.read(cx).render_passes);
        let elapsed_width = visual.debug_bounds("dock-elapsed").unwrap().size.width;
        window
            .update(visual, |view, _, cx| {
                let started_at = Some(Instant::now() - Duration::from_secs(80));
                view.dock_turn_started_at = started_at;
                view.dock_status.as_ref().unwrap().update(cx, |status, _| {
                    status.state.started_at = started_at;
                });
            })
            .unwrap();
        visual.executor().advance_clock(Duration::from_secs(1));
        visual.run_until_parked();
        assert!(visual.debug_bounds("dock-elapsed").unwrap().size.width > elapsed_width);
        assert_eq!(visual.debug_bounds("dock-status"), Some(status));
        assert_eq!(visual.debug_bounds("composer-field"), Some(field));
        assert_eq!(
            visual.update(|_, cx| transcript.read(cx).render_passes),
            renders
        );

        window
            .update(visual, |view, _, cx| {
                view.busy = false;
                cx.notify();
            })
            .unwrap();
        visual.refresh().unwrap();
        assert!(visual.debug_bounds("dock-status").is_none());
    }

    #[gpui::test]
    fn alerts_stay_visible_when_a_short_pane_folds_its_queue_and_background(
        cx: &mut TestAppContext,
    ) {
        let window = conversation(600., cx);
        let visual = &mut VisualTestContext::from_window(window.into(), cx);
        window
            .update(visual, |view, _, cx| {
                view.settings.usage_limit = Some(Limit {
                    resets_at: None,
                    resume_at_reset: false,
                    no_wake: false,
                });
                view.follow_ups.state.paused = true;
                view.follow_ups.state.messages = (0..4)
                    .map(|index| Message {
                        id: format!("fixture-{index}"),
                        text: format!("Queued prompt {index}"),
                        error: (index == 0).then(|| "Send failed".into()),
                        ..Default::default()
                    })
                    .collect();
                view.set_background(
                    (0..2)
                        .map(|index| BackgroundTask {
                            id: format!("fixture-task-{index}"),
                            description: format!("Task {index}"),
                            kind: monocode_core::provider::TaskKind::Shell,
                            agent: false,
                            command: None,
                            started_at: monocode_core::time::now_ms(),
                        })
                        .collect(),
                    cx,
                );
            })
            .unwrap();
        visual.run_until_parked();
        visual.refresh().unwrap();
        let queue_alert = visual.debug_bounds("dock-alert-queue").unwrap();
        let usage_alert = visual.debug_bounds("dock-alert-usage").unwrap();
        let queue = visual.debug_bounds("dock-queue-header").unwrap();
        assert!(queue_alert.bottom() <= usage_alert.top());
        assert!(usage_alert.bottom() <= queue.top());
        assert!(visual.debug_bounds("dock-status").is_none());
        assert!(visual.debug_bounds("queued-fixture-0").is_some());
        assert!(visual.debug_bounds("queued-fixture-1").is_none());
        assert!(
            visual
                .debug_bounds("background-task-fixture-task-0")
                .is_none()
        );

        visual.simulate_click(queue.center(), Default::default());
        visual.refresh().unwrap();
        assert!(visual.debug_bounds("queued-fixture-1").is_some());
        assert!(visual.debug_bounds("dock-alert-queue").is_some());
        assert!(visual.debug_bounds("dock-alert-usage").is_some());
        window
            .update(visual, |view, _, cx| {
                view.follow_ups.state.messages[0].error =
                    Some(monocode_core::follow_up::DELIVERY_UNCONFIRMED.into());
                view.reset_dock_overrides(cx);
            })
            .unwrap();
        visual.refresh().unwrap();
        assert!(visual.debug_bounds("queued-fixture-0").is_none());
        assert!(visual.debug_bounds("queued-fixture-1").is_some());
        assert!(visual.debug_bounds("queue-steer").is_some());
    }
}
