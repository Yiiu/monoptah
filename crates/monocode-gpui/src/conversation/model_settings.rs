use super::*;
use crate::{effort_slider::EffortSlider, pickers::ModelListDismissed};
use gpui::{Div, FocusHandle, Stateful, Toggled};

pub(super) struct OpenModelPicker {
    list: Entity<ModelList>,
    focus: FocusHandle,
    slider: EffortSlider,
    setting: Option<OpenSetting>,
    _events: [Subscription; 2],
}

struct OpenSetting {
    id: SharedString,
    anchor: AnchorSlot,
    menu: Entity<Menu>,
    _events: Subscription,
}

struct ModelSettings {
    effort: Option<EffortSetting>,
    fast: Option<bool>,
    chips: Vec<MenuAction>,
}

struct EffortSetting {
    options: Vec<MenuAction>,
    index: usize,
    is_default: bool,
}

impl EffortSetting {
    fn new(options: Vec<MenuAction>, is_default: bool, default_id: Option<&str>) -> Self {
        let selected = options.iter().position(|option| option.checked);
        let index = selected
            .or_else(|| {
                options
                    .iter()
                    .position(|option| Some(option.id.as_ref()) == default_id)
            })
            .unwrap_or(0);
        Self {
            options,
            index,
            is_default: is_default || selected.is_none(),
        }
    }
}

pub(super) fn trigger_effort_control(model: &Model) -> Option<&catalog::ModelControl> {
    model.controls.iter().find(|control| {
        !model_control_toggle(control)
            && matches!(
                control.id.as_str(),
                "effort"
                    | "reasoning"
                    | "reasoningEffort"
                    | "reasoning_effort"
                    | "thinking"
                    | "variant"
            )
    })
}

fn model_setting_id(key: &str, value: &str) -> String {
    format!(
        "model-setting:{}",
        serde_json::to_string(&(key, value)).unwrap()
    )
}

fn setting_order(action: &MenuAction, kind: Kind) -> u8 {
    let key = action
        .id
        .strip_prefix("model-control:")
        .or_else(|| action.id.strip_prefix("model-toggle:"))
        .unwrap_or(&action.id);
    match key {
        "fast" => 0,
        "lead" => 1,
        "effort" => 2,
        "sidekick" => 3,
        "reasoning" if kind == Kind::Codex => 5,
        "reasoning" => 4,
        "reasoningEffort" | "reasoning_effort" => 5,
        "service-tier" | "serviceTier" => 6,
        "thinking" => 7,
        "variant" => 8,
        "agent" => 9,
        "context" => 10,
        _ => 99,
    }
}

impl Conversation {
    #[cfg(test)]
    pub(super) fn model_picker_search_focused(&self, window: &Window, cx: &gpui::App) -> bool {
        self.mono_ui
            .models
            .as_ref()
            .is_some_and(|picker| picker.list.read(cx).search_focus(cx).is_focused(window))
    }

    fn can_switch_picker_provider(&self) -> bool {
        !self.busy && !self.stopping
    }

    pub(super) fn toggle_model_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.close_model_picker(window, cx) {
            return;
        }
        self.menu = None;
        self.completion
            .update(cx, |completion, cx| completion.dismiss(cx));
        self.git_picker = None;
        self.git_events = None;
        self.close_cloud_picker();
        let provider = Kind::from_id(&self.summary.provider);
        let cloud = self.is_cloud_session();
        let list = cx.new(|cx| {
            let list = ModelList::new_for(
                provider,
                self.model.clone(),
                &self.summary.cwd,
                self.settings.account.clone(),
                cx,
            )
            .allow_provider_switch(self.can_switch_picker_provider());
            if cloud { list.only_provider() } else { list }
        });
        let events = [
            cx.subscribe_in(
                &list,
                window,
                |this, list, picked: &ModelPicked, window, cx| {
                    let provider_changed = this.summary.provider != picked.0.id();
                    if provider_changed
                        && (!this.can_switch_picker_provider() || this.is_cloud_session())
                    {
                        return;
                    }
                    let model = list.read(cx).model_for_pick(picked.0, picked.1.as_deref());
                    if this.apply_model_pick(picked, cx) {
                        if this.settings.mono.is_some() {
                            this.close_model_picker(window, cx);
                            return;
                        }
                        this.close_model_setting(window, cx);
                        // The picker just showed this catalog entry. Use it while the
                        // conversation refreshes the selected provider's catalog.
                        if this.model_info().is_none()
                            && let Some(model) = model
                        {
                            this.catalog.push(model);
                        }
                        list.update(cx, |list, cx| {
                            list.set_current(picked.0, picked.1.clone(), cx)
                        });
                        window.focus(&list.read(cx).search_focus(cx), cx);
                        cx.notify();
                    }
                },
            ),
            cx.subscribe_in(
                &list,
                window,
                |this, _, _: &ModelListDismissed, window, cx| {
                    this.close_model_picker(window, cx);
                },
            ),
        ];
        window.focus(&list.read(cx).search_focus(cx), cx);
        self.mono_ui.models = Some(OpenModelPicker {
            list,
            focus: cx.focus_handle(),
            slider: EffortSlider::new(cx.focus_handle()),
            setting: None,
            _events: events,
        });
        cx.notify();
    }

    pub(super) fn model_list_popover(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let picker = self.mono_ui.models.as_ref()?;
        picker.list.update(cx, |list, cx| {
            list.set_current(
                Kind::from_id(&self.summary.provider),
                self.model.clone(),
                cx,
            );
            list.set_switch_allowed(self.can_switch_picker_provider(), cx);
        });
        let this = cx.weak_entity();
        Some(
            popover("composer-models", Anchor::Slot(self.model_anchor.clone()))
                .side(Side::Top)
                .align(Align::Start)
                .width(ModelList::WIDTH)
                .on_dismiss(move |window, cx| {
                    let _ = this.update(cx, |this, cx| this.close_model_picker(window, cx));
                })
                .child(
                    ModelList::action_scope(&picker.list)
                        .track_focus(&picker.focus)
                        .capture_action(cx.listener(
                            |this, _: &crate::shell::FocusNext, window, cx| {
                                this.move_picker_focus(true, window, cx);
                            },
                        ))
                        .capture_action(cx.listener(
                            |this, _: &crate::shell::FocusPrevious, window, cx| {
                                this.move_picker_focus(false, window, cx);
                            },
                        ))
                        .flex()
                        .flex_col()
                        .min_h_0()
                        .child(picker.list.clone())
                        .children(self.model_settings_footer(picker, cx)),
                )
                .into_any_element(),
        )
    }

    fn move_picker_focus(&self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(picker) = self.mono_ui.models.as_ref() else {
            cx.propagate();
            return;
        };
        if forward {
            window.focus_next(cx);
        } else {
            window.focus_prev(cx);
        }
        if !picker.focus.contains_focused(window, cx) {
            window.focus(&picker.list.read(cx).search_focus(cx), cx);
        }
        cx.stop_propagation();
    }

    pub(super) fn close_model_picker(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.close_model_setting(window, cx);
        if self.mono_ui.models.take().is_none() {
            return false;
        }
        window.focus(&self.input.focus_handle(cx), cx);
        cx.notify();
        true
    }

    pub(super) fn close_model_setting(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(setting) = self
            .mono_ui
            .models
            .as_mut()
            .and_then(|picker| picker.setting.take())
        else {
            return false;
        };
        setting
            .menu
            .update(cx, |menu, cx| menu.finish(MenuEvent::Dismissed, window, cx));
        cx.notify();
        true
    }

    fn open_model_setting(
        &mut self,
        id: SharedString,
        label: SharedString,
        anchor: AnchorSlot,
        options: Vec<MenuAction>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(picker) = self.mono_ui.models.as_ref() else {
            return;
        };
        let already_open = picker
            .setting
            .as_ref()
            .is_some_and(|setting| setting.id == id);
        self.close_model_setting(window, cx);
        if already_open {
            return;
        }
        let checked = options
            .iter()
            .find(|option| option.checked)
            .map(|option| option.id.clone());
        let menu = cx.new(|cx| {
            let menu = Menu::new(
                label,
                options.into_iter().map(MenuItem::from).collect(),
                window,
                cx,
            )
            .width(210.);
            match checked {
                Some(id) => menu.select_value(&id),
                None => menu,
            }
        });
        let events = cx.subscribe_in(&menu, window, |this, menu, event: &MenuEvent, _, cx| {
            let Some(picker) = this.mono_ui.models.as_mut() else {
                return;
            };
            if picker
                .setting
                .as_ref()
                .is_none_or(|setting| &setting.menu != menu)
            {
                return;
            }
            picker.setting = None;
            if let MenuEvent::Picked(id, _) = event {
                this.menu_choice(id, cx);
            }
            cx.notify();
        });
        if let Some(picker) = self.mono_ui.models.as_mut() {
            picker.setting = Some(OpenSetting {
                id,
                anchor,
                menu,
                _events: events,
            });
        }
        cx.notify();
    }

    pub(super) fn tier_items(&self, model: &Model) -> Vec<MenuAction> {
        let selected = self.selected_tier();
        let mut options = vec![MenuAction::new("tier:", "Standard").checked(selected.is_none())];
        options.extend(model.tiers.iter().map(|(id, name)| {
            MenuAction::new(format!("tier:{id}"), name.clone())
                .checked(selected == Some(id.as_str()))
        }));
        options
    }

    fn model_control_value<'a>(&'a self, control: &'a catalog::ModelControl) -> &'a str {
        self.settings
            .model_settings
            .get(&control.id)
            .unwrap_or(&control.current)
    }

    pub(super) fn model_control_items(&self, control: &catalog::ModelControl) -> Vec<MenuAction> {
        let selected = self.model_control_value(control);
        control
            .choices
            .iter()
            .map(|(value, name)| {
                MenuAction::new(model_setting_id(&control.id, value), name.clone())
                    .checked(selected == value)
            })
            .collect()
    }

    fn model_settings(&self, model: &Model) -> ModelSettings {
        let kind = Kind::from_id(&self.summary.provider);
        let effort = (!model.efforts.is_empty()).then(|| {
            let default_id = model
                .default_effort
                .as_ref()
                .map(|value| format!("effort:{value}"));
            EffortSetting::new(
                self.effort_items(),
                self.configured_effort().is_none(),
                default_id.as_deref(),
            )
        });
        let mut chips = Vec::new();
        if !model.tiers.is_empty() {
            let selected = self.selected_tier();
            let value = selected
                .and_then(|id| model.tiers.iter().find(|(key, _)| key == id))
                .map_or_else(
                    || selected.unwrap_or("Standard"),
                    |(_, label)| label.as_str(),
                );
            chips.push(
                MenuAction::new("service-tier", "Service Tier")
                    .value(value.to_owned())
                    .submenu(self.tier_items(model)),
            );
        }
        if model.thinking {
            chips.push(
                MenuAction::new("thinking", "Thinking")
                    .toggle(self.settings.thinking.unwrap_or(false)),
            );
        }
        for control in &model.controls {
            if kind == Kind::OpenCode && control.id == "agent" {
                continue;
            }
            let selected = self.model_control_value(control);
            let label = match control.id.as_str() {
                "effort" | "reasoning" => "Effort",
                _ => &control.name,
            };
            if model_control_toggle(control) {
                chips.push(
                    MenuAction::new(format!("model-toggle:{}", control.id), label.to_owned())
                        .toggle(selected == "true"),
                );
                continue;
            }
            let value = control
                .choices
                .iter()
                .find(|(value, _)| value == selected)
                .map_or(selected, |(_, name)| name.as_str());
            chips.push(
                MenuAction::new(format!("model-control:{}", control.id), label.to_owned())
                    .value(value.to_owned())
                    .submenu(self.model_control_items(control)),
            );
        }
        chips.sort_by_key(|action| setting_order(action, kind));
        ModelSettings {
            effort,
            fast: model.fast.then_some(self.settings.fast),
            chips,
        }
    }

    pub(crate) fn mono_model_options(&self) -> Vec<MenuItem> {
        let Some(model) = self.model_info() else {
            return Vec::new();
        };
        let ModelSettings {
            effort,
            fast,
            mut chips,
        } = self.model_settings(model);
        if let Some(fast) = fast {
            chips.push(MenuAction::new("fast", "Fast").toggle(fast));
        }
        if let Some(effort) = effort {
            chips.insert(
                0,
                MenuAction::new("reasoning", self.effort_setting_label())
                    .value(self.effort_label())
                    .submenu(effort.options),
            );
        }
        chips.sort_by_key(|action| setting_order(action, Kind::from_id(&self.summary.provider)));
        chips.into_iter().map(MenuItem::from).collect()
    }

    fn model_settings_modified(&self, model: &Model) -> bool {
        self.settings.effort.is_some()
            || self.settings.fast
            || self.settings.service_tier.is_some()
            || self.settings.thinking.is_some()
            || self.settings.model_settings.keys().any(|key| {
                is_effort_key(key)
                    || key == "serviceTier"
                    || model.controls.iter().any(|control| control.id == *key)
            })
    }

    pub(super) fn reset_model_settings(&mut self) {
        let controls = self
            .model_info()
            .map(|model| {
                model
                    .controls
                    .iter()
                    .map(|control| control.id.clone())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        self.settings.effort = None;
        self.settings.fast = false;
        self.settings.service_tier = None;
        self.settings.thinking = None;
        self.settings.model_settings.retain(|key, _| {
            !is_effort_key(key) && key != "serviceTier" && !controls.contains(key)
        });
    }

    fn model_settings_footer(
        &self,
        picker: &OpenModelPicker,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if self.settings.mono.is_some()
            || cx
                .try_global::<crate::settings::Preferences>()
                .is_some_and(|prefs| prefs.model_controls == "beside")
        {
            return None;
        }
        let model = self.model_info()?;
        let ModelSettings {
            mut effort,
            fast,
            mut chips,
        } = self.model_settings(model);
        if let Some(control) = trigger_effort_control(model)
            && !control.choices.is_empty()
            && let Some(index) = chips.iter().position(|chip| {
                chip.id.strip_prefix("model-control:") == Some(control.id.as_str())
            })
        {
            let options = chips.remove(index).submenu;
            let default_id = model_setting_id(&control.id, &control.current);
            effort = Some(EffortSetting::new(
                options,
                !self.settings.model_settings.contains_key(&control.id),
                Some(&default_id),
            ));
        }
        if effort.is_none() && fast.is_none() && chips.is_empty() {
            return None;
        }
        let modified = self.model_settings_modified(model);
        let header = div()
            .flex()
            .items_center()
            .gap(px(4.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .children(effort.as_ref().map(|effort| {
                        let value = effort.options[effort.index].label.clone();
                        div()
                            .debug_selector(|| "model-picker-effort-value".into())
                            .flex()
                            .items_center()
                            .gap(px(4.))
                            .child(
                                div()
                                    .text_color(content(0.55))
                                    .child(self.effort_setting_label()),
                            )
                            .when(effort.is_default && value != "Default", |d| {
                                d.child(div().text_color(accent_color()).child("Default"))
                            })
                            .child(
                                div()
                                    .text_color(if effort.is_default && value != "Default" {
                                        content(0.55)
                                    } else {
                                        accent_color()
                                    })
                                    .child(value),
                            )
                    })),
            )
            .children(fast.map(|on| {
                let tint = |opacity| {
                    if on {
                        accent_color().opacity(opacity)
                    } else {
                        content(opacity)
                    }
                };
                setting_button_base("model-picker-fast".into())
                    .text_color(if on { accent_color() } else { content(0.65) })
                    .bg(tint(if on { 0.18 } else { 0. }))
                    .hover(|s| s.bg(tint(if on { 0.24 } else { 0.08 })))
                    .focus_visible(|s| s.bg(tint(if on { 0.28 } else { 0.12 })))
                    .role(Role::Switch)
                    .aria_label("Fast mode")
                    .aria_toggled(toggled(on))
                    .child(icon("zap", 12.))
                    .child("Fast")
                    .on_click(cx.listener(|this, _, _, cx| this.menu_choice("fast", cx)))
            }))
            .child(
                div()
                    .id("model-picker-reset")
                    .debug_selector(|| "model-picker-reset".into())
                    .role(Role::Button)
                    .aria_label("Reset model settings")
                    .size(px(24.))
                    .rounded_md()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(content(if modified { 0.65 } else { 0.3 }))
                    .child(icon("rotate-ccw", 13.))
                    .when(modified, |d| {
                        d.focusable()
                            .tab_stop(true)
                            .cursor_pointer()
                            .hover(|s| s.bg(content(0.08)).text_color(content(1.)))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.menu_choice("reset-model-settings", cx);
                                if let Some(picker) = this.mono_ui.models.as_ref() {
                                    window.focus(&picker.list.read(cx).search_focus(cx), cx);
                                }
                            }))
                    }),
            );
        let slider = effort.map(|effort| {
            let labels = effort
                .options
                .iter()
                .map(|action| action.label.clone())
                .collect::<Vec<_>>();
            let save = cx.listener(move |this, index: &usize, _, cx| {
                this.menu_choice(&effort.options[*index].id, cx)
            });
            picker
                .slider
                .render(
                    "model-picker-effort-slider",
                    self.effort_setting_label(),
                    &labels,
                    effort.index,
                    effort.is_default,
                    save,
                )
                .into_any_element()
        });
        Some(
            div()
                .debug_selector(|| "model-picker-footer".into())
                .flex_shrink_0()
                .border_t_1()
                .border_color(content(0.08))
                .px_3()
                .py_2()
                .flex()
                .flex_col()
                .gap(px(6.))
                .text_size(px(11.))
                .child(header)
                .children(slider)
                .when(!chips.is_empty(), |footer| {
                    footer.child(
                        div().flex().flex_wrap().gap(px(6.)).children(
                            chips
                                .into_iter()
                                .map(|action| self.model_setting_chip(picker, action, cx)),
                        ),
                    )
                })
                .children(picker.setting.as_ref().map(|setting| {
                    menu_popover(&setting.menu, Anchor::Slot(setting.anchor.clone()), cx)
                        .side(Side::Top)
                        .align(Align::Start)
                        .allow_outside_press()
                }))
                .into_any_element(),
        )
    }

    fn model_setting_chip(
        &self,
        picker: &OpenModelPicker,
        action: MenuAction,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let id = format!("model-picker-chip-{}", action.id).into();
        if action.switch {
            return setting_button(id, action.checked)
                .role(Role::Switch)
                .aria_label(action.label.clone())
                .aria_toggled(toggled(action.checked))
                .child(action.label)
                .on_click(cx.listener(move |this, _, _, cx| this.menu_choice(&action.id, cx)));
        }
        let open = picker
            .setting
            .as_ref()
            .filter(|setting| setting.id == action.id);
        let anchor = open.map_or_else(AnchorSlot::default, |setting| setting.anchor.clone());
        let label = action.label;
        let value = action.value.unwrap_or_default();
        let active = if action.id == "service-tier" {
            self.selected_tier().is_some()
        } else {
            action
                .id
                .strip_prefix("model-control:")
                .is_some_and(|key| self.settings.model_settings.contains_key(key))
        };
        let button = setting_button(id, open.is_some() || active)
            .role(Role::Button)
            .aria_label(format!("{label}: {value}"))
            .aria_expanded(open.is_some())
            .child(anchor.probe())
            .child(label.clone())
            .child(div().min_w_0().truncate().child(value))
            .child(icon("chevron-down", 10.));
        button.on_click(cx.listener(move |this, _, window, cx| {
            this.open_model_setting(
                action.id.clone(),
                label.clone(),
                anchor.clone(),
                action.submenu.clone(),
                window,
                cx,
            );
        }))
    }
}

fn setting_button(id: SharedString, selected: bool) -> Stateful<Div> {
    setting_button_base(id)
        .text_color(if selected {
            accent_color()
        } else {
            content(0.65)
        })
        .bg(if selected {
            accent_color().opacity(0.12)
        } else {
            content(0.06)
        })
        .hover(|s| s.bg(content(0.12)))
        .focus_visible(|s| s.bg(content(0.12)).text_color(content(1.)))
}

fn setting_button_base(id: SharedString) -> Stateful<Div> {
    div()
        .id(id.clone())
        .debug_selector(move || id.to_string())
        .focusable()
        .tab_stop(true)
        .cursor_pointer()
        .flex()
        .items_center()
        .gap(px(4.))
        .max_w(gpui::relative(1.))
        .px(px(6.))
        .h(px(24.))
        .rounded_md()
}

fn toggled(on: bool) -> Toggled {
    if on { Toggled::True } else { Toggled::False }
}

#[cfg(test)]
mod tests;
