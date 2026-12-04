use crate::{
    popover::AnchorSlot,
    theme::{accent_color, content, floating_fill},
};
use gpui::{
    App, DispatchPhase, Div, FocusHandle, KeyDownEvent, MouseButton, MouseMoveEvent, MouseUpEvent,
    Pixels, Role, SharedString, Window, canvas, div, prelude::*, px, relative,
};
use std::{cell::Cell, rc::Rc};

/// The discrete effort control shared by the session and Quick Composer pickers.
pub(crate) struct EffortSlider {
    track: AnchorSlot,
    focus: FocusHandle,
    dragging: Rc<Cell<Option<usize>>>,
}

impl EffortSlider {
    pub(crate) fn new(focus: FocusHandle) -> Self {
        Self {
            track: AnchorSlot::default(),
            focus: focus.tab_stop(true),
            dragging: Rc::new(Cell::new(None)),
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
        // Labels occupy equal-width cells. The rail and pointer use those same cells.
        let center = |step: usize| (step as f32 + 0.5) / steps as f32;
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
        let pointer_events = {
            let dragging = self.dragging.clone();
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
                            select(&next, window, cx);
                        }
                    });
                },
            )
            .absolute()
            .size_full()
        };
        let click = select.clone();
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
                    .child(
                        div()
                            .absolute()
                            .left(relative(center(0)))
                            .right(relative(center(0)))
                            .top(px(8.))
                            .h(px(8.))
                            .rounded_full()
                            .bg(content(0.12))
                            .child(
                                div()
                                    .h_full()
                                    .w(relative(index as f32 / last.max(1) as f32))
                                    .rounded_full()
                                    .bg(if is_default {
                                        content(0.22)
                                    } else {
                                        accent_color()
                                    }),
                            ),
                    )
                    .child(div().absolute().left_0().right_0().top(px(12.)).children(
                        (0..labels.len()).map(|step| {
                            div()
                                .absolute()
                                .debug_selector(move || format!("{id}-stop-{step}"))
                                .left(relative(center(step)))
                                .ml(px(-1.5))
                                .top(px(-1.5))
                                .size(px(3.))
                                .rounded_full()
                                .bg(content(if step <= index { 0.45 } else { 0.27 }))
                        }),
                    ))
                    .child(
                        div().absolute().left_0().right_0().top(px(3.)).child(
                            div()
                                .absolute()
                                .debug_selector(move || format!("{id}-thumb"))
                                .left(relative(center(index)))
                                .ml(px(-9.))
                                .size(px(18.))
                                .rounded_full()
                                .border_2()
                                .border_color(if is_default {
                                    content(0.48)
                                } else {
                                    accent_color()
                                })
                                .bg(floating_fill()),
                        ),
                    )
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
                            select(&next, window, cx);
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
