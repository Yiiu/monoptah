use crate::{
    popover::AnchorSlot,
    reveal::bezier,
    theme::{accent_color, content, floating_fill},
};
use gpui::{
    App, DispatchPhase, Div, FocusHandle, KeyDownEvent, MouseButton, MouseMoveEvent, MouseUpEvent,
    Pixels, Role, SharedString, Window, canvas, div, prelude::*, px, relative,
};
use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};

const EFFORT_TRANSITION: Duration = Duration::from_millis(160);

#[derive(Clone, Copy)]
struct EffortMotion {
    from: f32,
    to: usize,
    steps: usize,
    started: Instant,
}

impl EffortMotion {
    fn position(self, now: Instant) -> f32 {
        let elapsed = now.saturating_duration_since(self.started);
        let progress = bezier(
            elapsed.as_secs_f32() / EFFORT_TRANSITION.as_secs_f32(),
            0.2,
            0.,
            0.,
            1.,
        );
        self.from + (self.to as f32 - self.from) * progress
    }
}

/// The discrete effort control shared by the session and Quick Composer pickers.
pub(crate) struct EffortSlider {
    track: AnchorSlot,
    focus: FocusHandle,
    dragging: Rc<Cell<Option<usize>>>,
    motion: Rc<Cell<Option<EffortMotion>>>,
}

impl EffortSlider {
    pub(crate) fn new(focus: FocusHandle) -> Self {
        Self {
            track: AnchorSlot::default(),
            focus: focus.tab_stop(true),
            dragging: Rc::new(Cell::new(None)),
            motion: Rc::new(Cell::new(None)),
        }
    }

    pub(crate) fn render(
        &self,
        id: &'static str,
        label: &'static str,
        labels: &[SharedString],
        index: usize,
        is_default: bool,
        on_select: impl Fn(&usize, &mut Window, &mut App) + 'static,
    ) -> Div {
        let steps = labels.len().max(1);
        let last = steps - 1;
        let index = index.min(last);
        let selected = labels.get(index).cloned().unwrap_or_default();
        let value = if is_default {
            format!("Default ({selected})").into()
        } else {
            selected
        };
        let index_at = {
            let track = self.track.clone();
            move |x: Pixels| {
                let bounds = track.get()?;
                let width = bounds.size.width.max(px(1.));
                let ratio = ((x - bounds.origin.x) / width).clamp(0., 1.);
                Some(((ratio * steps as f32) as usize).min(last))
            }
        };
        let select = Rc::new(on_select);
        let animate_select = {
            let select = select.clone();
            let motion = self.motion.clone();
            move |next: &usize, window: &mut Window, cx: &mut App| {
                if *next != index && !cx.reduce_motion() {
                    let now = cx.background_executor().now();
                    let from = motion
                        .get()
                        .filter(|motion| motion.to == index && motion.steps == steps)
                        .map_or(index as f32, |motion| motion.position(now));
                    motion.set(Some(EffortMotion {
                        from,
                        to: *next,
                        steps,
                        started: now,
                    }));
                }
                select(next, window, cx);
            }
        };
        let pointer_events = {
            let dragging = self.dragging.clone();
            let motion = self.motion.clone();
            let index_at = index_at.clone();
            let select = select.clone();
            canvas(
                |_, _, _| {},
                move |_, _, window, _| {
                    let released = dragging.clone();
                    window.on_mouse_event(move |event: &MouseUpEvent, phase, _, _| {
                        if phase == DispatchPhase::Capture && event.button == MouseButton::Left {
                            released.set(None);
                        }
                    });
                    window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                        if phase != DispatchPhase::Capture || dragging.get().is_none() {
                            return;
                        }
                        if event.pressed_button != Some(MouseButton::Left) {
                            dragging.set(None);
                        } else if let Some(next) = index_at(event.position.x)
                            && dragging.replace(Some(next)) != Some(next)
                        {
                            motion.set(None);
                            select(&next, window, cx);
                        }
                    });
                },
            )
            .absolute()
            .size_full()
        };
        let click = animate_select.clone();
        let focus = self.focus.clone();
        let dragging = self.dragging.clone();
        div()
            .flex()
            .flex_col()
            .child(
                div()
                    .id(id)
                    .debug_selector(move || id.into())
                    .role(Role::Slider)
                    .aria_label(label)
                    .aria_value(value)
                    .aria_numeric_value(index as f64)
                    .aria_min_numeric_value(0.)
                    .aria_max_numeric_value(last as f64)
                    .aria_numeric_value_step(1.)
                    .track_focus(&self.focus)
                    .focus_visible(|s| s.rounded_full().bg(content(0.08)))
                    .relative()
                    .h(px(24.))
                    .cursor_pointer()
                    .child(self.track.probe())
                    .child(pointer_events)
                    .child(EffortRail {
                        id,
                        steps,
                        index,
                        is_default,
                        motion: self.motion.clone(),
                    })
                    .on_mouse_down(MouseButton::Left, move |event, window, cx| {
                        window.focus(&focus, cx);
                        if let Some(next) = index_at(event.position.x) {
                            dragging.set(Some(next));
                            click(&next, window, cx);
                        }
                        cx.stop_propagation();
                    })
                    .on_key_down(move |event: &KeyDownEvent, window, cx| {
                        if event.keystroke.modifiers.modified() {
                            return;
                        }
                        let next = match event.keystroke.key.as_str() {
                            "left" => index.saturating_sub(1),
                            "right" => (index + 1).min(last),
                            _ => return,
                        };
                        if next != index {
                            animate_select(&next, window, cx);
                        }
                        cx.stop_propagation();
                    }),
            )
            .child(div().flex().text_size(px(10.)).children(
                labels.iter().cloned().enumerate().map(|(step, name)| {
                    div()
                        .debug_selector(move || format!("{id}-label-{step}"))
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_center()
                        .when(step == index, |d| d.font_weight(gpui::FontWeight::MEDIUM))
                        .text_color(if step == index {
                            content(0.9)
                        } else {
                            content(0.55)
                        })
                        .child(name)
                }),
            ))
    }
}

#[derive(IntoElement)]
struct EffortRail {
    id: &'static str,
    steps: usize,
    index: usize,
    is_default: bool,
    motion: Rc<Cell<Option<EffortMotion>>>,
}

impl RenderOnce for EffortRail {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Self {
            id,
            steps,
            index,
            is_default,
            motion,
        } = self;
        let now = cx.background_executor().now();
        let position = if let Some(transition) = motion.get()
            && transition.to == index
            && transition.steps == steps
            && !cx.reduce_motion()
            && now.saturating_duration_since(transition.started) < EFFORT_TRANSITION
        {
            window.request_animation_frame();
            transition.position(now)
        } else {
            motion.set(None);
            index as f32
        };
        // The handle and dots use the same equal-width cells as labels and hit testing.
        let center = |step: f32| (step + 0.5) / steps as f32;
        let handle = center(position);
        let first = center(0.);
        let last = center((steps - 1) as f32);
        let selected = if is_default {
            content(0.54)
        } else {
            accent_color()
        };
        div()
            .absolute()
            .size_full()
            .when(handle > first, |d| {
                d.child(
                    div()
                        .absolute()
                        .left(relative(first))
                        .right(relative(1. - handle))
                        .top(px(10.))
                        .ml(px(-3.))
                        .mr(px(8.))
                        .h(px(4.))
                        .rounded_full()
                        .bg(selected),
                )
            })
            .when(handle < last, |d| {
                d.child(
                    div()
                        .absolute()
                        .left(relative(handle))
                        .right(relative(1. - last))
                        .top(px(10.))
                        .ml(px(8.))
                        .mr(px(-3.))
                        .h(px(4.))
                        .rounded_full()
                        .bg(content(0.15)),
                )
            })
            .children((0..steps).map(|step| {
                let step_position = step as f32;
                div()
                    .absolute()
                    .debug_selector(move || format!("{id}-stop-{step}"))
                    .left(relative(center(step_position)))
                    .ml(px(-1.5))
                    .top(px(10.5))
                    .size(px(3.))
                    .rounded_full()
                    .bg(if (step_position - position).abs() < 0.16 {
                        content(0.)
                    } else if step_position < position {
                        floating_fill().opacity(0.85)
                    } else {
                        content(0.36)
                    })
            }))
            .child(
                div()
                    .absolute()
                    .debug_selector(move || format!("{id}-thumb"))
                    .left(relative(handle))
                    .ml(px(-4.))
                    .top(px(2.))
                    .w(px(8.))
                    .h(px(20.))
                    .rounded_full()
                    .bg(selected),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{Context, TestAppContext, VisualTestContext};

    struct SliderHost {
        slider: EffortSlider,
        index: usize,
    }

    impl Render for SliderHost {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            div().w(px(300.)).child(self.slider.render(
                "effort",
                "Effort",
                &["Low".into(), "Medium".into(), "High".into()],
                self.index,
                false,
                cx.listener(|this, index, _, cx| {
                    this.index = *index;
                    cx.notify();
                }),
            ))
        }
    }

    #[gpui::test]
    fn effort_slider_animates_from_its_current_position_and_respects_reduced_motion(
        cx: &mut TestAppContext,
    ) {
        cx.update(|cx| cx.set_reduce_motion(false));
        let window = cx.add_window(|_, cx| SliderHost {
            slider: EffortSlider::new(cx.focus_handle()),
            index: 0,
        });
        let visual = &mut VisualTestContext::from_window(window.into(), cx);
        let thumb = |visual: &mut VisualTestContext| {
            visual.update(|window, cx| {
                window.simulate_next_frame(cx);
                window.draw(cx).clear(cx);
            });
            visual.debug_bounds("effort-thumb").unwrap().center().x
        };
        let start = thumb(visual);
        let middle = visual.debug_bounds("effort-stop-1").unwrap().center();
        visual.simulate_click(middle, Default::default());
        assert_eq!(window.read_with(visual, |view, _| view.index).unwrap(), 1);
        assert_eq!(thumb(visual), start);

        visual.executor().advance_clock(EFFORT_TRANSITION / 4);
        let moving = thumb(visual);
        assert!(
            moving > start && moving < middle.x,
            "{start} → {moving} → {}",
            middle.x
        );
        visual.simulate_keystrokes("right");
        assert_eq!(window.read_with(visual, |view, _| view.index).unwrap(), 2);
        assert_eq!(thumb(visual), moving);

        visual.executor().advance_clock(EFFORT_TRANSITION);
        let end = visual.debug_bounds("effort-stop-2").unwrap().center().x;
        assert!((thumb(visual) - end).abs() < px(1.));

        visual.update(|_, cx| cx.set_reduce_motion(true));
        visual.simulate_keystrokes("left");
        assert!((thumb(visual) - middle.x).abs() < px(1.));
    }
}
