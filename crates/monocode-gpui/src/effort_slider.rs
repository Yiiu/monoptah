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
        const INSET: f32 = 10.;
        let last = labels.len().saturating_sub(1);
        let index = index.min(last);
        let fraction = |step: usize| step as f32 / last.max(1) as f32;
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
                let width = (bounds.size.width - px(INSET * 2.)).max(px(1.));
                let ratio = ((x - bounds.origin.x - px(INSET)) / width).clamp(0., 1.);
                Some((ratio * last as f32).round() as usize)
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
                            .left_0()
                            .right_0()
                            .top(px(6.))
                            .h(px(12.))
                            .rounded_full()
                            .overflow_hidden()
                            .bg(content(0.15))
                            .child(
                                div()
                                    .h_full()
                                    .w(relative(fraction(index)))
                                    .bg(accent_color()),
                            ),
                    )
                    .child(
                        div()
                            .absolute()
                            .left(px(INSET))
                            .right(px(INSET))
                            .top(px(12.))
                            .children((0..labels.len()).map(|step| {
                                div()
                                    .absolute()
                                    .left(relative(fraction(step)))
                                    .ml(px(-2.))
                                    .top(px(-2.))
                                    .size(px(4.))
                                    .rounded_full()
                                    .bg(content(if step <= index { 0.45 } else { 0.25 }))
                            })),
                    )
                    .child(
                        div()
                            .absolute()
                            .left(px(INSET))
                            .right(px(INSET))
                            .top(px(2.))
                            .child(
                                div()
                                    .absolute()
                                    .left(relative(fraction(index)))
                                    .ml(px(-10.))
                                    .size(px(20.))
                                    .rounded_full()
                                    .border_1()
                                    .border_color(floating_fill())
                                    .bg(content(0.95)),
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
            .child(div().flex().justify_between().text_size(px(10.)).children(
                labels.iter().cloned().enumerate().map(|(step, name)| {
                    div()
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
