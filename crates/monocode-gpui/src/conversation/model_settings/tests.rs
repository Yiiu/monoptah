use super::*;
use gpui::{TestAppContext, VisualTestContext, WindowHandle, point};
use monocode_core::agent::MonoContext;
use std::path::PathBuf;

fn model(id: &str, name: &str) -> Model {
    Model {
        id: id.into(),
        name: name.into(),
        alias_target: None,
        efforts: Vec::new(),
        default_effort: None,
        fast: false,
        thinking: false,
        default: false,
        tiers: Vec::new(),
        controls: Vec::new(),
    }
}

fn claude_models() -> Vec<Model> {
    let mut opus = model("opus", "Claude Opus");
    opus.default = true;
    opus.efforts = vec!["low".into(), "high".into(), "max".into()];
    opus.default_effort = Some("high".into());
    opus.fast = true;
    let mut sonnet = model("sonnet", "Claude Sonnet");
    sonnet.fast = true;
    vec![opus, sonnet, model("haiku", "Claude Haiku")]
}

fn codex_models() -> Vec<Model> {
    let mut codex = model("gpt-6.1-sol", "GPT-6.1 Sol");
    codex.default = true;
    codex.efforts = vec!["low".into(), "high".into()];
    codex.default_effort = Some("high".into());
    codex.fast = true;
    codex.thinking = true;
    codex.tiers = vec![("priority".into(), "Priority".into())];
    codex.controls.push(catalog::ModelControl {
        id: "context".into(),
        name: "Context".into(),
        current: "standard".into(),
        choices: vec![
            ("standard".into(), "Standard".into()),
            ("extended".into(), "Extended".into()),
        ],
    });
    vec![codex]
}

fn conversation(cx: &mut TestAppContext) -> WindowHandle<Conversation> {
    cx.update(|cx| {
        crate::shell::bind_keys(cx);
        cx.set_reduce_motion(true);
    });
    let window = super::super::menu_tests::conversation(cx);
    window
        .update(cx, |view, _, cx| {
            view.model = Some("opus".into());
            view.catalog = claude_models();
            view.settings.effort = None;
            cx.notify();
        })
        .unwrap();
    window
}

fn click(visual: &mut VisualTestContext, selector: &'static str) {
    let at = visual
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("missing {selector}"))
        .center();
    visual.simulate_click(at, Default::default());
    visual.run_until_parked();
}

fn open_picker(
    window: WindowHandle<Conversation>,
    visual: &mut VisualTestContext,
    trigger: &'static str,
    claude: Vec<Model>,
) {
    visual.refresh().unwrap();
    click(visual, trigger);
    window
        .update(visual, |view, _, cx| {
            let picker = view.mono_ui.models.as_ref().unwrap();
            picker.list.update(cx, |list, cx| {
                list.insert_test_catalog(Kind::Claude, claude, cx);
                list.insert_test_catalog(Kind::Codex, codex_models(), cx);
            });
        })
        .unwrap();
    visual.run_until_parked();
}

#[gpui::test]
fn model_picker_footer_follows_model_and_provider_picks(cx: &mut TestAppContext) {
    let window = conversation(cx);
    let visual = &mut VisualTestContext::from_window(window.into(), cx);
    open_picker(window, visual, "composer-model", claude_models());

    assert!(visual.debug_bounds("model-picker-effort-slider").is_some());
    let fast = visual.debug_bounds("model-picker-fast").unwrap();
    let reset = visual.debug_bounds("model-picker-reset").unwrap();
    assert_eq!(fast.size.height, px(24.));
    assert_eq!(reset.size, gpui::size(px(24.), px(24.)));
    assert_eq!(fast.top(), reset.top());
    assert_eq!(reset.left() - fast.right(), px(6.));

    visual.simulate_keystrokes("secondary-3");
    visual.run_until_parked();
    window
        .update(visual, |view, _, _| {
            assert_eq!(view.model.as_deref(), Some("sonnet"))
        })
        .unwrap();
    assert!(visual.debug_bounds("model-picker-footer").is_some());
    assert!(visual.debug_bounds("model-picker-fast").is_some());
    assert!(visual.debug_bounds("model-picker-effort-slider").is_none());

    visual.simulate_keystrokes("secondary-4");
    visual.run_until_parked();
    window
        .update(visual, |view, _, _| {
            assert_eq!(view.model.as_deref(), Some("haiku"))
        })
        .unwrap();
    assert!(visual.debug_bounds("model-picker").is_some());
    assert!(visual.debug_bounds("model-picker-footer").is_none());

    click(visual, "model-tab-codex");
    visual.simulate_keystrokes("secondary-2");
    visual.run_until_parked();
    window
        .update(visual, |view, _, _| {
            assert_eq!(view.summary.provider, "codex");
            assert_eq!(view.effort_setting_label(), "Reasoning");
            assert_eq!(view.model.as_deref(), Some("gpt-6.1-sol"));
        })
        .unwrap();
    assert!(visual.debug_bounds("model-picker-effort-slider").is_some());
    assert!(visual.debug_bounds("model-picker-fast").is_some());
    click(visual, "model-picker-chip-service-tier");
    assert!(visual.debug_bounds("menu-action-tier:priority").is_some());
    visual.simulate_keystrokes("escape");
    visual.run_until_parked();
    assert!(visual.debug_bounds("menu-action-tier:priority").is_none());
    assert!(visual.debug_bounds("model-picker").is_some());
    click(visual, "model-picker-chip-service-tier");
    click(visual, "menu-action-tier:priority");
    window
        .update(visual, |view, _, _| {
            assert_eq!(view.settings.service_tier.as_deref(), Some("priority"))
        })
        .unwrap();
    assert!(visual.debug_bounds("model-picker").is_some());
    click(visual, "model-picker-fast");
    click(visual, "model-picker-chip-thinking");
    click(visual, "model-picker-chip-model-control:context");
    click(
        visual,
        "menu-action-model-setting:[\"context\",\"extended\"]",
    );
    window
        .update(visual, |view, _, _| {
            assert!(view.settings.fast);
            assert_eq!(view.settings.thinking, Some(true));
            assert_eq!(
                view.settings
                    .model_settings
                    .get("context")
                    .map(String::as_str),
                Some("extended")
            );
            view.settings
                .model_settings
                .insert("unrelated".into(), "keep".into());
        })
        .unwrap();
    click(visual, "model-picker-reset");
    window
        .update(visual, |view, _, _| {
            assert!(!view.settings.fast);
            assert_eq!(view.settings.thinking, None);
            assert_eq!(view.settings.service_tier, None);
            assert!(!view.settings.model_settings.contains_key("context"));
            assert_eq!(
                view.settings
                    .model_settings
                    .get("unrelated")
                    .map(String::as_str),
                Some("keep")
            );
        })
        .unwrap();
}

#[gpui::test]
fn model_picker_effort_drag_persists_and_reset_restores_the_model_default(cx: &mut TestAppContext) {
    let window = conversation(cx);
    let visual = &mut VisualTestContext::from_window(window.into(), cx);
    open_picker(window, visual, "composer-model", claude_models());
    let slider = visual.debug_bounds("model-picker-effort-slider").unwrap();
    assert_eq!(slider.size.height, px(22.));
    let labels = [
        "model-picker-effort-slider-label-0",
        "model-picker-effort-slider-label-1",
        "model-picker-effort-slider-label-2",
    ]
    .map(|selector| visual.debug_bounds(selector).unwrap());
    assert!((labels[0].left() - slider.left() - px(2.)).abs() < px(1.));
    assert!((slider.right() - labels[2].right() - px(2.)).abs() < px(1.));
    let left_gap = labels[1].left() - labels[0].right();
    let right_gap = labels[2].left() - labels[1].right();
    assert!((left_gap - right_gap).abs() < px(1.));
    for label in labels {
        assert!((label.top() - slider.bottom() - px(6.)).abs() < px(1.));
    }
    let stops = [
        "model-picker-effort-slider-stop-0",
        "model-picker-effort-slider-stop-1",
        "model-picker-effort-slider-stop-2",
    ]
    .map(|selector| visual.debug_bounds(selector).unwrap());
    let stop_centers = stops.map(|stop| stop.center().x);
    assert!((stop_centers[0] - slider.left() - px(13.)).abs() < px(1.));
    assert!((stop_centers[1] - slider.center().x).abs() < px(1.));
    assert!((slider.right() - stop_centers[2] - px(13.)).abs() < px(1.));
    for stop in stops {
        assert_eq!(stop.size, gpui::size(px(4.), px(4.)));
        assert!((stop.center().y - slider.center().y).abs() < px(1.));
    }
    let thumb = visual
        .debug_bounds("model-picker-effort-slider-thumb")
        .unwrap();
    assert_eq!(thumb.size, gpui::size(px(26.), px(26.)));
    assert!((thumb.center().x - stop_centers[1]).abs() < px(1.));
    assert!((thumb.center().y - slider.center().y).abs() < px(1.));
    let fill = visual
        .debug_bounds("model-picker-effort-slider-fill")
        .unwrap();
    assert!((fill.left() - slider.left()).abs() < px(1.));
    assert!((fill.right() - thumb.right()).abs() < px(1.));
    assert_eq!(fill.size.height, slider.size.height);
    let end = point(slider.right() - px(2.), slider.center().y);
    visual.simulate_mouse_down(slider.center(), MouseButton::Left, Default::default());
    visual.simulate_mouse_move(end, MouseButton::Left, Default::default());
    visual.simulate_mouse_up(end, MouseButton::Left, Default::default());
    visual.run_until_parked();
    let thumb = visual
        .debug_bounds("model-picker-effort-slider-thumb")
        .unwrap();
    assert!((thumb.center().x - stop_centers[2]).abs() < px(1.));
    let (summary, store) = window
        .update(visual, |view, _, _| {
            assert_eq!(view.settings.effort.as_deref(), Some("max"));
            assert_eq!(view.trigger_effort_label().as_deref(), Some("Max"));
            (view.summary.clone(), view.store.clone())
        })
        .unwrap();
    let reopened = visual.update(|_, cx| {
        cx.new(|cx| {
            let mut view = Conversation::new(summary, store, cx);
            view.load(cx);
            view
        })
    });
    visual.run_until_parked();
    visual.update(|_, cx| {
        assert_eq!(reopened.read(cx).settings.effort.as_deref(), Some("max"));
    });

    visual.simulate_keystrokes("left");
    visual.run_until_parked();
    window
        .update(visual, |view, _, _| {
            assert_eq!(view.settings.effort.as_deref(), Some("high"))
        })
        .unwrap();
    click(visual, "model-picker-reset");
    let revision = window
        .update(visual, |view, window, cx| {
            assert!(view.model_picker_search_focused(window, cx));
            assert_eq!(view.settings.effort, None);
            assert_eq!(view.trigger_effort_label().as_deref(), Some("High"));
            view.settings.revision
        })
        .unwrap();
    click(visual, "model-picker-reset");
    window
        .update(visual, |view, _, _| {
            assert_eq!(view.settings.revision, revision)
        })
        .unwrap();
}

#[gpui::test]
fn model_picker_effort_control_preserves_remote_effort_key_restrictions(cx: &mut TestAppContext) {
    let window = conversation(cx);
    let mut models = claude_models();
    models[0].efforts.clear();
    models[0].default_effort = None;
    models[0].controls.push(catalog::ModelControl {
        id: "reasoning_effort".into(),
        name: "Reasoning effort".into(),
        current: "high".into(),
        choices: vec![("high".into(), "High".into()), ("max".into(), "Max".into())],
    });
    window
        .update(cx, |view, _, cx| {
            view.summary.cwd = "remote://fixture".into();
            view.catalog.clone_from(&models);
            cx.notify();
        })
        .unwrap();
    let visual = &mut VisualTestContext::from_window(window.into(), cx);
    open_picker(window, visual, "composer-model", models);
    let slider = visual.debug_bounds("model-picker-effort-slider").unwrap();
    visual.simulate_click(
        point(slider.right() - px(2.), slider.center().y),
        Default::default(),
    );
    visual.run_until_parked();
    window
        .update(visual, |view, _, _| {
            assert_eq!(
                view.settings.effort, None,
                "remote reasoning_effort is a provider control"
            );
            assert_eq!(
                view.settings
                    .model_settings
                    .get("reasoning_effort")
                    .map(String::as_str),
                Some("max")
            );
            let saved = locked(&view.store)
                .unwrap()
                .agent_settings(view.summary.id)
                .unwrap()
                .unwrap();
            assert_eq!(saved.effort, None);
            assert_eq!(
                saved
                    .model_settings
                    .get("reasoning_effort")
                    .map(String::as_str),
                Some("max")
            );
        })
        .unwrap();
}

#[gpui::test]
fn model_picker_in_beside_mode_keeps_settings_in_the_toolbar(cx: &mut TestAppContext) {
    let window = conversation(cx);
    window
        .update(cx, |_, _, cx| {
            cx.set_global(crate::settings::Preferences {
                model_controls: "beside".into(),
                ..Default::default()
            });
            cx.notify();
        })
        .unwrap();
    let visual = &mut VisualTestContext::from_window(window.into(), cx);
    open_picker(window, visual, "composer-model", claude_models());
    assert!(visual.debug_bounds("model-picker").is_some());
    assert!(visual.debug_bounds("model-picker-footer").is_none());
    window
        .update(visual, |view, _, _| {
            assert!(view.mono_ui.setting_anchors[0].get().is_some())
        })
        .unwrap();
}

#[gpui::test]
fn model_picker_tracks_when_the_current_turn_blocks_provider_changes(cx: &mut TestAppContext) {
    let window = conversation(cx);
    let visual = &mut VisualTestContext::from_window(window.into(), cx);
    open_picker(window, visual, "composer-model", claude_models());
    window
        .update(visual, |view, _, cx| {
            view.busy = true;
            cx.notify();
        })
        .unwrap();
    visual.run_until_parked();
    click(visual, "model-tab-codex");
    assert!(
        visual
            .debug_bounds("model-provider-switch-blocked")
            .is_some()
    );
    visual.simulate_keystrokes("secondary-2");
    visual.run_until_parked();
    window
        .update(visual, |view, _, cx| {
            assert_eq!(view.summary.provider, "claude");
            assert_eq!(view.model.as_deref(), Some("opus"));
            view.busy = false;
            cx.notify();
        })
        .unwrap();
    visual.run_until_parked();
    assert!(
        visual
            .debug_bounds("model-provider-switch-blocked")
            .is_none()
    );
    visual.simulate_keystrokes("secondary-2");
    visual.run_until_parked();
    window
        .update(visual, |view, _, _| {
            assert_eq!(view.summary.provider, "codex");
            assert_eq!(view.model.as_deref(), Some("gpt-6.1-sol"));
        })
        .unwrap();
}

#[gpui::test]
fn mono_conversation_model_picker_has_no_footer_and_closes_after_a_pick(cx: &mut TestAppContext) {
    let window = conversation(cx);
    window
        .update(cx, |view, _, cx| {
            view.settings.mono = Some(MonoContext {
                mono: Default::default(),
                root: PathBuf::new(),
                executable: PathBuf::new(),
            });
            cx.notify();
        })
        .unwrap();
    let visual = &mut VisualTestContext::from_window(window.into(), cx);
    open_picker(window, visual, "mono-model", claude_models());
    assert!(visual.debug_bounds("model-tab-claude").is_some());
    assert!(visual.debug_bounds("model-picker-footer").is_none());
    visual.simulate_keystrokes("secondary-3");
    visual.run_until_parked();
    window
        .update(visual, |view, w, cx| {
            assert_eq!(view.model.as_deref(), Some("sonnet"));
            assert!(view.input.focus_handle(cx).is_focused(w));
        })
        .unwrap();
    assert!(visual.debug_bounds("model-picker").is_none());
}
