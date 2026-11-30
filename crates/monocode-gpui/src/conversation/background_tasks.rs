//! LiveFoldTitle's "running in background": once the agent has answered with
//! commands or subagents still going, the composer keeps their status visible
//! until they finish or the agent picks the thread back up.
use super::*;
use monocode_core::provider::BackgroundTask;

/// More rows than this scroll inside the card.
const VISIBLE_ROWS: f32 = 4.;

#[derive(Default)]
pub(super) struct BackgroundTasks {
    pub tasks: Vec<BackgroundTask>,
    pub motion: composer_shelf::Motion,
}

impl Conversation {
    pub(super) fn set_background(&mut self, tasks: Vec<BackgroundTask>, cx: &mut Context<Self>) {
        let animate = !cx.reduce_motion();
        for task in &tasks {
            if !self.background.tasks.iter().any(|old| old.id == task.id) {
                self.background
                    .motion
                    .insert(&task.id, self.background.tasks.is_empty(), animate);
            }
        }
        self.background.tasks = tasks;
        cx.notify();
    }

    pub(super) fn clear_background(&mut self) {
        self.background.tasks.clear();
    }

    pub(super) fn background_shelf(
        &self,
        expanded: bool,
        details: &crate::disclosure::Disclosure,
        now: Instant,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let width = self.composer_anchor.get().map(|bounds| bounds.size.width);
        let tasks = &self.background.tasks;
        self.background.motion.retain(
            tasks.iter().map(|task| task.id.as_str()),
            !cx.reduce_motion() && width.is_some(),
        );
        if tasks.is_empty() {
            return None;
        }
        let row_width = (width.unwrap_or_default() - px(2.)).max(px(0.));
        let label = if tasks.len() == 1 {
            "1 background task".to_owned()
        } else {
            format!("{} background tasks", tasks.len())
        };
        let header = composer_dock::dock_header(
            composer_dock::DockSection::Background,
            &label,
            expanded,
            cx,
        )
        .when(!expanded, |d| {
            d.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(content(0.45))
                    .child(
                        tasks
                            .iter()
                            .map(|task| task.description.as_str())
                            .collect::<Vec<_>>()
                            .join(", "),
                    ),
            )
            .children(
                tasks
                    .iter()
                    .min_by_key(|task| task.started_at)
                    .map(live_clock),
            )
        });
        let section = div()
            .id("background-tasks-card")
            .role(Role::Group)
            .aria_label("Background tasks")
            .text_size(px(12.))
            .child(header)
            .children(
                details
                    .mounted(now)
                    .then(|| {
                        details.render(
                            div()
                                .id("background-tasks-rows")
                                .max_h(px(composer_dock::BACKGROUND_ROW_HEIGHT * VISIBLE_ROWS))
                                .overflow_y_scroll()
                                .children(tasks.iter().map(|task| {
                                    self.background.motion.row(
                                        &task.id,
                                        background_row(task),
                                        row_width,
                                        window,
                                    )
                                })),
                            now,
                        )
                    })
                    .flatten(),
            );
        Some(self.background.motion.card(section, row_width, window))
    }
}

fn background_row(task: &BackgroundTask) -> gpui::Stateful<gpui::Div> {
    div()
        .id(SharedString::from(format!("background-{}", task.id)))
        .debug_selector({
            let id = task.id.clone();
            move || format!("background-task-{id}")
        })
        .role(Role::Group)
        .aria_label(format!("Background task: {}", task.description))
        .h(px(composer_dock::BACKGROUND_ROW_HEIGHT))
        .px_3()
        .flex()
        .items_center()
        .gap(px(10.))
        .border_b_1()
        .border_color(content(0.08))
        .child(
            div()
                .size(px(24.))
                .flex_shrink_0()
                .rounded(px(7.))
                .bg(content(0.07))
                .text_color(content(0.6))
                .flex()
                .items_center()
                .justify_center()
                .child(icon(if task.agent { "bot" } else { "terminal" }, 13.)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(
                    div()
                        .truncate()
                        .text_color(content(0.8))
                        .child(task.description.clone()),
                )
                .when_some(task.command.clone(), |d, command| {
                    d.child(
                        div()
                            .truncate()
                            .font_family(crate::fonts::mono())
                            .text_size(px(11.))
                            .text_color(content(0.4))
                            .child(format!("$ {}", first_line(&command))),
                    )
                }),
        )
        .child(live_clock(task))
}

/// Elapsed time beside a breathing green dot.
fn live_clock(task: &BackgroundTask) -> impl IntoElement {
    let started_at = task.started_at;
    crate::pulse::looping(
        SharedString::from(format!("background-clock-{}", task.id)),
        std::time::Duration::from_millis(2_000),
        crate::pulse::Rate::Low,
        move |phase| {
            let ms = monocode_core::time::now_ms().saturating_sub(started_at);
            // A slow breath: the dot swells and its halo fades out.
            let breath = 0.5 - 0.5 * (phase * std::f32::consts::TAU).cos();
            let live = success_color();
            div()
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    div()
                        .text_size(px(11.))
                        .font_features(crate::right_panel::tabular())
                        .text_color(content(0.45))
                        .child(elapsed(ms)),
                )
                .child(
                    div()
                        .size(px(12.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .bg(live.opacity(0.25 * (1. - breath)))
                        .child(
                            div()
                                .size(px(6.))
                                .rounded_full()
                                .bg(live.opacity(0.65 + 0.35 * breath)),
                        ),
                )
        },
    )
}

fn first_line(command: &str) -> &str {
    command
        .lines()
        .find(|line| !line.trim().is_empty())
        .unwrap_or(command)
        .trim()
}

/// A ticking clock, so seconds stay padded once minutes appear.
fn elapsed(ms: u64) -> String {
    let seconds = ms / 1000;
    if seconds < 60 {
        return format!("{seconds}s");
    }
    let (minutes, rest) = (seconds / 60, seconds % 60);
    if minutes < 60 {
        return format!("{minutes}m {rest:02}s");
    }
    format!("{}h {:02}m", minutes / 60, minutes % 60)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{TestAppContext, VisualTestContext};
    use monocode_core::store::Store;
    use std::sync::Mutex;

    fn task(id: &str, agent: bool) -> BackgroundTask {
        BackgroundTask {
            id: id.into(),
            description: format!("Task {id}"),
            kind: if agent {
                monocode_core::provider::TaskKind::Agent
            } else {
                monocode_core::provider::TaskKind::Shell
            },
            agent,
            command: (!agent).then(|| "npm run dev".into()),
            started_at: monocode_core::time::now_ms(),
        }
    }

    #[gpui::test]
    fn background_work_sits_on_the_ledge_steers_new_messages_and_clears_on_stop(
        cx: &mut TestAppContext,
    ) {
        let store = Store::open(Path::new(":memory:")).unwrap();
        let summary = store.create("claude", "/tmp").unwrap();
        let window = cx.update(|cx| {
            input::bind(cx);
            cx.set_reduce_motion(true);
            cx.set_global(crate::settings::Preferences {
                follow_up: "queue".into(),
                ..Default::default()
            });
            cx.open_window(Default::default(), |_, cx| {
                cx.new(|cx| {
                    let mut view = Conversation::new(summary, Arc::new(Mutex::new(store)), cx);
                    view.loaded = true;
                    view.summary.has_messages = true;
                    view.busy = true;
                    view.set_background(vec![task("dev", false), task("review", true)], cx);
                    view
                })
            })
            .unwrap()
        });
        let visual = &mut VisualTestContext::from_window(window.into(), cx);
        visual.refresh().unwrap();
        assert!(visual.debug_bounds("background-task-dev").is_some());
        assert!(visual.debug_bounds("background-task-review").is_some());

        let header = visual.debug_bounds("dock-background-header").unwrap();
        visual.simulate_click(header.center(), Default::default());
        visual.refresh().unwrap();
        assert!(visual.debug_bounds("background-task-dev").is_none());
        assert!(visual.debug_bounds("dock-background-header").is_some());

        window
            .update(visual, |view, _, cx| {
                view.enqueue_follow_up("Is the server up?".into(), None, cx);
                assert!(
                    view.follow_ups.state.messages[0].steer,
                    "a message must not wait behind a server that never ends"
                );
                view.stop(cx);
                assert!(view.background.tasks.is_empty());
            })
            .unwrap();
        visual.refresh().unwrap();
        assert!(visual.debug_bounds("dock-background-header").is_none());
    }

    #[gpui::test]
    fn a_lone_task_has_a_disclosure_header(cx: &mut TestAppContext) {
        let store = Store::open(Path::new(":memory:")).unwrap();
        let summary = store.create("claude", "/tmp").unwrap();
        let window = cx.update(|cx| {
            cx.set_reduce_motion(true);
            cx.open_window(Default::default(), |_, cx| {
                cx.new(|cx| {
                    let mut view = Conversation::new(summary, Arc::new(Mutex::new(store)), cx);
                    view.loaded = true;
                    view.summary.has_messages = true;
                    view.set_background(vec![task("dev", false)], cx);
                    view
                })
            })
            .unwrap()
        });
        let visual = &mut VisualTestContext::from_window(window.into(), cx);
        visual.refresh().unwrap();
        let header = visual.debug_bounds("dock-background-header").unwrap();
        assert!(visual.debug_bounds("background-task-dev").is_some());
        visual.simulate_click(header.center(), Default::default());
        visual.refresh().unwrap();
        assert!(visual.debug_bounds("background-task-dev").is_none());
    }

    #[test]
    fn elapsed_reads_as_a_running_clock() {
        assert_eq!(elapsed(4_200), "4s");
        assert_eq!(elapsed(72_000), "1m 12s");
        assert_eq!(elapsed(3_660_000), "1h 01m");
        assert_eq!(first_line("\n  npm run dev\nsecond"), "npm run dev");
    }
}
