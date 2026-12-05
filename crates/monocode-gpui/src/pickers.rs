// Model and project selectors own a search field with list navigation.
use crate::{input, theme::*, workspace::project_name};
use gpui::{
    AnyElement, Context, Entity, EventEmitter, FocusHandle, Focusable, Role, SharedString,
    Subscription, Window, div, prelude::*, px,
};
use monocode_core::catalog::{self, Model};
use monocode_core::provider::{self, Kind};

/// Friendly names used before a provider's live catalog arrives.
pub(crate) const CLAUDE_MODELS: &[(&str, &str)] = &[
    ("claude-sonnet-5", "Claude Sonnet 5"),
    ("claude-opus-5", "Claude Opus 5"),
    ("claude-opus-5-5", "Claude Opus 5.5"),
    ("claude-fable-5", "Claude Fable 5"),
    ("claude-opus-4-6", "Opus 4.6"),
    ("claude-sonnet-4-6", "Sonnet 4.6"),
    ("claude-haiku-4-5", "Haiku 4.5"),
    ("claude-opus-4-5", "Opus 4.5"),
];

/// The display name for a model id; `None` is the provider's default.
pub(crate) fn model_name(kind: Kind, model: Option<&str>) -> SharedString {
    if model.is_some_and(contains_account_id) {
        return kind.label().into();
    }
    match model {
        None => kind.label().into(),
        Some("sonnet") => "Sonnet".into(),
        Some("opus") => "Opus".into(),
        Some("haiku") => "Haiku".into(),
        Some(id) => CLAUDE_MODELS
            .iter()
            .find(|(model, _)| *model == id)
            .map_or_else(
                || {
                    if let Some(name) = id.strip_prefix("gpt-") {
                        let parts = name
                            .split('-')
                            .map(|part| match part {
                                "codex" => "Codex".into(),
                                "sol" => "Sol".into(),
                                "astra" => "Astra".into(),
                                "mini" => "Mini".into(),
                                "max" => "Max".into(),
                                other => other.to_owned(),
                            })
                            .collect::<Vec<String>>()
                            .join("-");
                        format!("GPT-{parts}").into()
                    } else {
                        id.to_owned().into()
                    }
                },
                |(_, name)| (*name).into(),
            ),
    }
}

/// Account metadata is never a model label, including stale fixture responses.
pub(crate) fn model_display_name(kind: Kind, id: &str, name: &str) -> SharedString {
    if name.trim().is_empty() || contains_account_id(name) {
        model_name(kind, Some(id))
    } else {
        name.to_owned().into()
    }
}
/// A model's name from a cached catalog, else its friendly fallback.
pub(crate) fn cached_model_name(kind: Kind, id: Option<&str>) -> SharedString {
    id.and_then(|id| catalog::cached_name(kind, id).map(|name| model_display_name(kind, id, &name)))
        .unwrap_or_else(|| model_name(kind, id))
}
/// saveRecentModelChoice: the pick moves to the front of the six recents.
pub(crate) fn remember_model(kind: Kind, model: Option<String>, cx: &mut gpui::App) {
    if cx.has_global::<crate::settings::Preferences>() {
        cx.update_global::<crate::settings::Preferences, _>(|prefs, _| {
            let choice = crate::settings::ModelChoice {
                provider: kind.id().into(),
                model,
            };
            prefs.recent_models.retain(|old| old != &choice);
            prefs.recent_models.insert(0, choice);
            prefs.recent_models.truncate(6);
        });
    }
}
/// The accessible name of a row's favorite star.
fn favorite_label(starred: bool, name: &str) -> String {
    if starred {
        format!("Remove {name} from favorites")
    } else {
        format!("Add {name} to favorites")
    }
}
fn contains_account_id(value: &str) -> bool {
    value.match_indices("account-").any(|(offset, _)| {
        let tail = &value[offset + "account-".len()..];
        let end = tail
            .find(|c: char| !c.is_ascii_hexdigit() && c != '-')
            .unwrap_or(tail.len());
        let token = tail[..end].trim_end_matches('-');
        let canonical = token.len() == 36
            && token.bytes().enumerate().all(|(i, b)| {
                if [8, 13, 18, 23].contains(&i) {
                    b == b'-'
                } else {
                    b.is_ascii_hexdigit()
                }
            });
        (token.len() == 32 && token.bytes().all(|b| b.is_ascii_hexdigit())) || canonical
    })
}

#[cfg(test)]
mod model_label_tests {
    use super::*;

    #[gpui::test]
    fn remote_model_availability_comes_from_the_host(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            cx.set_global(crate::settings::Preferences {
                hidden_providers: vec!["claude".into()],
                ..Default::default()
            });
            let list = cx.new(|cx| {
                ModelList::new_for(
                    Kind::Codex,
                    None,
                    "remote://env/home/code",
                    Default::default(),
                    cx,
                )
            });
            list.update(cx, |list, cx| {
                list.remote_providers = Some(vec![Kind::Claude]);
                list.missing = vec![Kind::Codex];
                list.tab = ModelTab::Harness(Kind::Claude);
                assert!(list.hidden.is_empty());
                assert!(list.enabled(Kind::Claude));
                assert!(!list.enabled(Kind::Codex));
                assert!(!list.enabled(Kind::Cursor));
                // Until its host catalog arrives, no local Claude aliases
                // are advertised as available remote models.
                let entries = list.entries(cx);
                assert_eq!(entries.len(), 1);
                assert_eq!(entries[0].id, None);
            });
        });
    }

    #[test]
    fn account_metadata_never_becomes_a_model_label() {
        for id in [
            "account-de37caea9106642f26b59835a2e9aa4f",
            "fixture-account-de37caea-9106-642f-26b5-9835a2e9aa4f",
        ] {
            let label = format!("{id} model");
            assert_eq!(model_name(Kind::Codex, Some(id)).as_ref(), "Codex");
            assert_eq!(
                model_display_name(Kind::Codex, id, &label).as_ref(),
                "Codex"
            );
            assert_eq!(
                model_display_name(Kind::Codex, "gpt-6.1-sol", &label).as_ref(),
                "GPT-6.1-Sol"
            );
        }
        assert_eq!(
            model_display_name(Kind::Codex, "custom-model", "My custom model").as_ref(),
            "My custom model"
        );
        assert_eq!(
            model_name(Kind::Codex, Some("custom-model")).as_ref(),
            "custom-model"
        );
    }

    #[gpui::test]
    fn remembered_favorites_and_recents_keep_provider_identity_and_busy_rules(
        cx: &mut gpui::TestAppContext,
    ) {
        cx.update(|cx| {
            let prefs = crate::settings::Preferences {
                model_picker_tab: Some("favorites".into()),
                favorite_models: vec![
                    crate::settings::ModelChoice {
                        provider: "codex".into(),
                        model: Some("gpt-saved".into()),
                    },
                    crate::settings::ModelChoice {
                        provider: "claude".into(),
                        model: Some("opus".into()),
                    },
                ],
                recent_models: vec![crate::settings::ModelChoice {
                    provider: "codex".into(),
                    model: Some("gpt-recent".into()),
                }],
                ..Default::default()
            };
            cx.set_global(prefs);
            let list = cx.new(|cx| {
                ModelList::new_for(
                    Kind::Codex,
                    Some("gpt-saved".into()),
                    "/work",
                    Default::default(),
                    cx,
                )
                .allow_provider_switch(false)
            });
            assert_eq!(list.read(cx).tab, ModelTab::Harness(Kind::Codex));
            list.update(cx, |list, _| list.tab = ModelTab::Favorites);
            let favorites = list.read(cx).entries(cx);
            assert_eq!(favorites.len(), 2);
            assert_eq!(favorites[0].kind, Kind::Codex);
            assert!(favorites[0].enabled);
            assert_eq!(favorites[1].kind, Kind::Claude);
            assert!(!favorites[1].enabled);
            assert_eq!(favorites[1].name.as_ref(), "Opus");
            assert_eq!(favorites[1].accessible_name().as_ref(), "Claude Code Opus");
            assert_eq!(
                cx.global::<crate::settings::Preferences>()
                    .model_picker_tab
                    .as_deref(),
                Some("favorites")
            );
            list.update(cx, |list, _| list.tab = ModelTab::Harness(Kind::Codex));
            let rows = list.read(cx).entries(cx);
            assert_eq!(rows[1].id.as_deref(), Some("gpt-recent"));
            assert_eq!(rows[2].id.as_deref(), Some("gpt-saved"));
            assert_eq!(list.read(cx).current_index(cx), 2);
        });
    }

    type Picks = std::rc::Rc<std::cell::RefCell<Vec<(&'static str, Option<String>)>>>;

    fn fixture_model(id: &str, name: &str) -> Model {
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

    /// A rendered picker over `project`, with `models` as `kind`'s live catalog.
    fn rendered_picker(
        cx: &mut gpui::TestAppContext,
        kind: Kind,
        project: &str,
        models: &[&str],
    ) -> (gpui::WindowHandle<ModelList>, Picks, Subscription) {
        let window = cx.update(|cx| {
            cx.open_window(Default::default(), |_, cx| {
                cx.new(|cx| ModelList::new_for(kind, None, project, Default::default(), cx))
            })
            .unwrap()
        });
        let picks = Picks::default();
        let output = picks.clone();
        let events = window
            .update(cx, |list, window, cx| {
                list.remote_providers = list.remote_project.is_some().then(|| vec![kind]);
                let models = models.iter().map(|id| fixture_model(id, id)).collect();
                list.insert_test_catalog(kind, models, cx);
                window.focus(&list.search_focus(cx), cx);
                cx.subscribe(&cx.entity(), move |_, _, picked: &ModelPicked, _| {
                    output.borrow_mut().push((picked.0.id(), picked.1.clone()))
                })
            })
            .unwrap();
        (window, picks, events)
    }
    #[gpui::test]
    fn current_provider_tab_opens_with_search_focus_and_hover_does_not_switch(
        cx: &mut gpui::TestAppContext,
    ) {
        let (window, _picks, _events) = rendered_picker(cx, Kind::Claude, "/work", &["opus"]);
        let visual = &mut gpui::VisualTestContext::from_window(window.into(), cx);
        visual.refresh().unwrap();
        let claude = visual.debug_bounds("model-tab-claude").unwrap();
        let codex = visual.debug_bounds("model-tab-codex").unwrap();
        let providers = visual.debug_bounds("model-providers").unwrap();
        let search = visual.debug_bounds("model-search-bar").unwrap();
        let underline = visual.debug_bounds("model-tab-indicator").unwrap();
        assert_eq!(providers.size.height, px(44.));
        assert_eq!(search.size.height, px(40.));
        assert_eq!(claude.size.width, px(32.));
        assert_eq!(codex.left() - claude.right(), px(2.));
        assert_eq!(underline.size.height, px(2.));
        assert_eq!(underline.top() - claude.bottom(), px(4.));
        assert_eq!(
            claude.top(),
            codex.top(),
            "providers share a horizontal row"
        );
        visual.simulate_mouse_move(codex.center(), None, Default::default());
        visual.refresh().unwrap();
        window
            .update(visual, |list, window, cx| {
                assert_eq!(list.tab, ModelTab::Harness(Kind::Claude));
                assert!(list.search_focus(cx).is_focused(window));
            })
            .unwrap();
        assert!(visual.debug_bounds("model-current-0").is_some());
        visual.simulate_click(codex.center(), Default::default());
        window
            .update(visual, |list, _, _| {
                assert_eq!(list.tab, ModelTab::Harness(Kind::Codex))
            })
            .unwrap();
    }

    #[gpui::test]
    fn search_crosses_provider_tabs_includes_late_catalogs_and_clear_restores_tab(
        cx: &mut gpui::TestAppContext,
    ) {
        let (window, _picks, _events) = rendered_picker(cx, Kind::Claude, "/work", &["opus"]);
        window
            .update(cx, |list, _, cx| {
                list.hidden = vec!["cursor".into()];
                list.insert_test_catalog(
                    Kind::Cursor,
                    vec![fixture_model("gpt-hidden", "GPT Hidden")],
                    cx,
                );
                list.loading = vec![Kind::Codex];
            })
            .unwrap();
        let visual = &mut gpui::VisualTestContext::from_window(window.into(), cx);
        visual.refresh().unwrap();
        let before = visual.debug_bounds("model-list-region").unwrap();
        visual.simulate_input("gpt");
        visual.refresh().unwrap();
        assert!(visual.debug_bounds("model-list-loading").is_some());
        assert!(visual.debug_bounds("model-search-scope").is_some());
        assert!(visual.debug_bounds("model-option-0").is_none());

        window
            .update(visual, |list, _, cx| {
                list.insert_test_catalog(
                    Kind::Codex,
                    vec![fixture_model("gpt-live", "GPT Live")],
                    cx,
                );
                let rows = list.entries(cx);
                assert_eq!(rows.len(), 1);
                assert_eq!(rows[0].kind, Kind::Codex);
                assert_eq!(rows[0].id.as_deref(), Some("gpt-live"));
                assert_eq!(rows[0].name.as_ref(), "GPT Live");
            })
            .unwrap();
        visual.refresh().unwrap();
        assert!(visual.debug_bounds("model-list-loading").is_none());
        assert!(visual.debug_bounds("model-provider-icon-0").is_some());
        window
            .update(visual, |list, _, cx| {
                list.insert_test_catalog(
                    Kind::Claude,
                    vec![
                        fixture_model("opus", "Opus"),
                        fixture_model("gpt-late", "GPT Late"),
                    ],
                    cx,
                );
                let selected = &list.entries(cx)[list.highlighted];
                assert_eq!(selected.id.as_deref(), Some("gpt-live"));
            })
            .unwrap();
        let clear = visual.debug_bounds("model-clear-search").unwrap();
        visual.simulate_click(clear.center(), Default::default());
        visual.refresh().unwrap();
        assert!(visual.debug_bounds("model-search-scope").is_none());
        assert!(visual.debug_bounds("model-provider-icon-0").is_none());
        assert_eq!(visual.debug_bounds("model-list-region").unwrap(), before);
        window
            .update(visual, |list, window, cx| {
                assert_eq!(list.tab, ModelTab::Harness(Kind::Claude));
                assert_eq!(list.entries(cx)[1].id.as_deref(), Some("opus"));
                assert!(list.search_focus(cx).is_focused(window));
            })
            .unwrap();
    }

    #[gpui::test]
    fn disabled_favorites_skip_shortcut_numbers_and_arrow_highlights(
        cx: &mut gpui::TestAppContext,
    ) {
        cx.update(|cx| {
            crate::shell::bind_keys(cx);
            input::bind(cx);
            cx.set_global(crate::settings::Preferences {
                favorite_models: [
                    ("codex", "gpt-disabled"),
                    ("claude", "opus"),
                    ("codex", "gpt-also-disabled"),
                    ("claude", "sonnet"),
                ]
                .into_iter()
                .map(|(provider, model)| crate::settings::ModelChoice {
                    provider: provider.into(),
                    model: Some(model.into()),
                })
                .collect(),
                ..Default::default()
            });
        });
        let (window, picks, _events) =
            rendered_picker(cx, Kind::Claude, "/work", &["opus", "sonnet"]);
        window
            .update(cx, |list, _, cx| list.set_switch_allowed(false, cx))
            .unwrap();
        let visual = &mut gpui::VisualTestContext::from_window(window.into(), cx);
        visual.refresh().unwrap();
        let favorites = visual.debug_bounds("model-tab-favorites").unwrap();
        visual.simulate_click(favorites.center(), Default::default());
        visual.refresh().unwrap();
        assert!(
            visual
                .debug_bounds("model-provider-switch-blocked")
                .is_some()
        );
        let row = visual.debug_bounds("model-option-1").unwrap();
        visual.simulate_mouse_move(row.center(), None, Default::default());
        visual.refresh().unwrap();
        for selector in [
            "model-shortcut-0",
            "model-shortcut-1",
            "model-shortcut-2",
            "model-shortcut-3",
        ] {
            assert!(visual.debug_bounds(selector).is_none());
        }
        visual.simulate_keystrokes("secondary-2 secondary-3 down enter up enter");
        assert_eq!(
            *picks.borrow(),
            vec![
                ("claude", Some("sonnet".to_owned())),
                ("claude", Some("sonnet".to_owned())),
                ("claude", Some("opus".to_owned())),
            ]
        );
    }

    #[gpui::test]
    fn picker_statuses_share_fixed_height_across_tabs_and_search(cx: &mut gpui::TestAppContext) {
        let (window, _picks, _events) = rendered_picker(cx, Kind::Codex, "/work", &[]);
        let visual = &mut gpui::VisualTestContext::from_window(window.into(), cx);
        visual.refresh().unwrap();
        let size = visual.debug_bounds("model-list-region").unwrap().size;
        assert_eq!(size.height, px(LIST_HEIGHT));
        window
            .update(visual, |list, _, cx| {
                list.loading = vec![Kind::Codex];
                cx.notify();
            })
            .unwrap();
        visual.refresh().unwrap();
        assert!(visual.debug_bounds("model-list-loading").is_some());
        assert_eq!(visual.debug_bounds("model-list-region").unwrap().size, size);
        window
            .update(visual, |list, _, cx| {
                list.loading.clear();
                list.errors
                    .push((Kind::Codex, "Catalog unavailable".into()));
                cx.notify();
            })
            .unwrap();
        visual.refresh().unwrap();
        assert!(visual.debug_bounds("model-list-error").is_some());
        assert!(visual.debug_bounds("retry-models").is_some());
        assert_eq!(visual.debug_bounds("model-list-region").unwrap().size, size);
        let favorites = visual.debug_bounds("model-tab-favorites").unwrap().center();
        visual.simulate_click(favorites, Default::default());
        visual.refresh().unwrap();
        assert!(visual.debug_bounds("model-list-empty").is_some());
        assert!(visual.debug_bounds("retry-models").is_none());
        visual.simulate_input("no matching model");
        visual.refresh().unwrap();
        assert!(visual.debug_bounds("model-search-scope").is_some());
        assert!(visual.debug_bounds("model-list-empty").is_some());
        assert_eq!(visual.debug_bounds("model-list-region").unwrap().size, size);
    }

    #[gpui::test]
    fn cloud_picker_tabs_and_search_exclude_other_providers(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            let list = cx.new(|cx| {
                ModelList::new_for(Kind::Claude, None, "/work", Default::default(), cx)
                    .only_provider()
            });
            list.update(cx, |list, cx| {
                list.insert_test_catalog(
                    Kind::Claude,
                    vec![fixture_model("claude-match", "Match one")],
                    cx,
                );
                list.insert_test_catalog(
                    Kind::Codex,
                    vec![fixture_model("codex-match", "Match two")],
                    cx,
                );
                assert_eq!(
                    list.tabs().collect::<Vec<_>>(),
                    [ModelTab::Harness(Kind::Claude)]
                );
                list.search
                    .update(cx, |search, cx| search.set_text("match".into(), cx));
                let rows = list.entries(cx);
                assert_eq!(rows.len(), 1);
                assert_eq!(rows[0].id.as_deref(), Some("claude-match"));
            });
        });
    }

    #[gpui::test]
    fn model_details_show_default_target_and_context_once(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            let list = cx
                .new(|cx| ModelList::new_for(Kind::Claude, None, "/work", Default::default(), cx));
            list.update(cx, |list, cx| {
                let opus = Model {
                    default: true,
                    ..fixture_model("opus", "Opus 5.5")
                };
                let extended = fixture_model("opus-extended", "Opus 5.5 (1M context)");
                list.insert_test_catalog(Kind::Claude, vec![opus, extended], cx);
                let rows = list.entries(cx);
                assert_eq!(rows[0].name.as_ref(), "Default");
                assert_eq!(rows[0].detail.as_deref(), Some("Opus 5.5"));
                assert_eq!(rows[1].name.as_ref(), "Opus 5.5");
                assert_eq!(rows[1].detail, None);
                assert_eq!(rows[2].name.as_ref(), "Opus 5.5");
                assert_eq!(rows[2].detail.as_deref(), Some("1M context"));
            });
        });
    }

    /// Debug selectors are `'static`; leaking a few test strings is fine.
    fn star(ix: usize) -> &'static str {
        Box::leak(format!("model-star-{ix}").into_boxed_str())
    }
    fn click_star(visual: &mut gpui::VisualTestContext, ix: usize) {
        visual.refresh().unwrap();
        let bounds = visual
            .debug_bounds(star(ix))
            .unwrap_or_else(|| panic!("{} is rendered", star(ix)));
        visual.simulate_click(bounds.center(), Default::default());
        visual.refresh().unwrap();
    }
    fn favorites(cx: &gpui::App) -> Vec<(String, Option<String>)> {
        cx.global::<crate::settings::Preferences>()
            .favorite_models
            .iter()
            .map(|choice| (choice.provider.clone(), choice.model.clone()))
            .collect()
    }

    #[test]
    fn favorite_star_names_say_what_the_click_does() {
        assert_eq!(favorite_label(false, "Fast"), "Add Fast to favorites");
        assert_eq!(favorite_label(true, "Fast"), "Remove Fast from favorites");
    }

    #[gpui::test]
    fn star_toggles_a_favorite_without_picking_the_row(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| cx.set_global(crate::settings::Preferences::default()));
        let (window, picks, _events) =
            rendered_picker(cx, Kind::Codex, "/work", &["example-model"]);
        let visual = &mut gpui::VisualTestContext::from_window(window.into(), cx);
        // Default (0) and the catalog's model (1) both get a star.
        visual.refresh().unwrap();
        assert!(visual.debug_bounds("model-star-0").is_some());
        click_star(visual, 1);
        visual.update(|_, cx| {
            assert_eq!(
                favorites(cx),
                vec![("codex".into(), Some("example-model".into()))]
            )
        });
        assert!(picks.borrow().is_empty(), "the star never picks the row");
        window
            .update(visual, |list, _, cx| {
                assert_eq!(list.current, None);
                assert!(list.favorite(Kind::Codex, Some("example-model"), cx));
                assert!(
                    !cx.global::<crate::settings::Preferences>()
                        .recent_models
                        .iter()
                        .any(|c| c.model.is_some())
                );
                // The Favorites tab now lists it.
                list.tab = ModelTab::Favorites;
                let entries = list.entries(cx);
                assert_eq!(entries.len(), 1);
                assert_eq!(entries[0].id.as_deref(), Some("example-model"));
                assert_eq!(entries[0].kind, Kind::Codex);
                cx.notify();
            })
            .unwrap();
        // Un-starring from the Favorites tab removes it again.
        click_star(visual, 0);
        visual.update(|_, cx| assert!(favorites(cx).is_empty()));
        assert!(picks.borrow().is_empty());
        window
            .update(visual, |list, _, cx| assert!(list.entries(cx).is_empty()))
            .unwrap();
    }

    #[gpui::test]
    fn picking_the_option_still_picks_and_leaves_favorites_alone(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| cx.set_global(crate::settings::Preferences::default()));
        let (window, picks, _events) =
            rendered_picker(cx, Kind::Codex, "/work", &["example-model"]);
        let visual = &mut gpui::VisualTestContext::from_window(window.into(), cx);
        visual.refresh().unwrap();
        // The option sits left of its star, so aim at the row's left edge.
        let star = visual.debug_bounds("model-star-1").unwrap();
        visual.simulate_click(
            gpui::point(star.left() - gpui::px(80.), star.center().y),
            Default::default(),
        );
        assert_eq!(
            *picks.borrow(),
            vec![("codex", Some("example-model".to_owned()))]
        );
        visual.update(|_, cx| assert!(favorites(cx).is_empty()));
    }

    #[gpui::test]
    fn every_favorite_row_has_a_star(cx: &mut gpui::TestAppContext) {
        let prefs = crate::settings::Preferences {
            favorite_models: vec![
                crate::settings::ModelChoice {
                    provider: "codex".into(),
                    model: Some("example-model".into()),
                },
                crate::settings::ModelChoice {
                    provider: "claude".into(),
                    model: None,
                },
            ],
            ..Default::default()
        };
        cx.update(|cx| cx.set_global(prefs));
        let (window, _picks, _events) = rendered_picker(cx, Kind::Codex, "/work", &[]);
        window
            .update(cx, |list, _, cx| {
                list.tab = ModelTab::Favorites;
                assert_eq!(list.entries(cx).len(), 2);
                cx.notify();
            })
            .unwrap();
        let visual = &mut gpui::VisualTestContext::from_window(window.into(), cx);
        visual.refresh().unwrap();
        assert!(visual.debug_bounds(star(0)).is_some());
        assert!(visual.debug_bounds(star(1)).is_some());
        assert!(visual.debug_bounds(star(2)).is_none());
        assert!(visual.debug_bounds("model-provider-icon-0").is_some());
        assert!(visual.debug_bounds("model-provider-icon-1").is_some());
    }

    #[gpui::test]
    fn remote_prefixed_model_is_favorited_and_picked_by_its_full_id(cx: &mut gpui::TestAppContext) {
        const REMOTE: &str = "hermes:example-vendor:example-model";
        cx.update(|cx| cx.set_global(crate::settings::Preferences::default()));
        let (window, picks, _events) =
            rendered_picker(cx, Kind::Hermes, "remote://env/home/code", &[REMOTE]);
        let visual = &mut gpui::VisualTestContext::from_window(window.into(), cx);
        // Default (0), then the host's model (1).
        click_star(visual, 1);
        visual.update(|_, cx| {
            assert_eq!(favorites(cx), vec![("hermes".into(), Some(REMOTE.into()))])
        });
        window
            .update(visual, |list, _, cx| {
                list.tab = ModelTab::Favorites;
                let entries = list.entries(cx);
                assert_eq!(entries.len(), 1);
                assert_eq!(entries[0].kind, Kind::Hermes);
                assert_eq!(entries[0].id.as_deref(), Some(REMOTE));
                assert!(entries[0].enabled);
                list.pick(0, cx);
                cx.notify();
            })
            .unwrap();
        assert_eq!(*picks.borrow(), vec![("hermes", Some(REMOTE.to_owned()))]);
        // Toggling again from the Favorites row removes it.
        click_star(visual, 0);
        visual.update(|_, cx| assert!(favorites(cx).is_empty()));
        window
            .update(visual, |list, _, cx| {
                assert!(list.entries(cx).is_empty());
                assert!(!list.favorite(Kind::Hermes, Some(REMOTE), cx));
            })
            .unwrap();
    }
}

fn search_field<T: 'static>(
    label: &'static str,
    placeholder: &'static str,
    placeholder_alpha: f32,
    cx: &mut Context<T>,
) -> Entity<input::Input> {
    cx.new(|cx| input::Input::field(label, placeholder, content(placeholder_alpha), cx))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ModelTab {
    Favorites,
    Harness(Kind),
}

struct ModelEntry {
    kind: Kind,
    id: Option<String>,
    name: SharedString,
    detail: Option<SharedString>,
    enabled: bool,
}
impl ModelEntry {
    fn accessible_name(&self) -> SharedString {
        let label = self.kind.label();
        if self.name.starts_with(label) {
            return self.name.clone();
        }
        format!("{label} {}", self.name).into()
    }
}

/// The model the next turn uses. A missing ID is the provider's default.
pub(crate) struct ModelPicked(pub Kind, pub Option<String>);
pub(crate) struct ModelListDismissed;

gpui::actions!(
    model_picker,
    [NextModelTab, PreviousModelTab, DismissModelList]
);

#[derive(Clone, Debug, PartialEq, gpui::Action)]
#[action(namespace = model_picker, no_json)]
pub(crate) struct PickModelRow(pub usize);

const TABS_HEIGHT: f32 = 44.;
const SEARCH_HEIGHT: f32 = 40.;
const LIST_HEIGHT: f32 = 272.;
const SWITCH_WAIT: &str = "Wait for the current turn to finish before switching providers";

/// Model provider tabs, search, and a fixed-height list for choosing a model.
pub(crate) struct ModelList {
    provider: Kind,
    remote_project: Option<String>,
    remote_providers: Option<Vec<Kind>>,
    current: Option<String>,
    profiles: std::collections::HashMap<Kind, monocode_core::accounts::Profile>,
    catalogs: Vec<(Kind, Vec<Model>)>,
    errors: Vec<(Kind, String)>,
    loading: Vec<Kind>,
    missing: Vec<Kind>,
    switch_allowed: bool,
    provider_only: bool,
    local_probe_pending: bool,
    parent_dismisses: bool,
    hidden: Vec<String>,
    tab: ModelTab,
    highlighted: usize,
    searching: bool,
    scroll: gpui::ScrollHandle,
    search: Entity<input::Input>,
    _changed: Subscription,
}
impl EventEmitter<ModelPicked> for ModelList {}
impl EventEmitter<ModelListDismissed> for ModelList {}
impl ModelList {
    pub(crate) const WIDTH: f32 = 340.;

    pub(crate) fn new_for(
        provider: Kind,
        current: Option<String>,
        project: &str,
        profile: monocode_core::accounts::Profile,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut profiles = crate::accounts::get(cx)
            .map(|center| {
                Kind::ALL
                    .into_iter()
                    .map(|kind| (kind, center.read(cx).selected(kind, project)))
                    .collect::<std::collections::HashMap<_, _>>()
            })
            .unwrap_or_default();
        profiles.insert(provider, profile);
        let remote_project =
            monocode_core::remote::parse_remote_path(project).map(|_| project.to_owned());
        let local = remote_project.is_none();
        let local_probe_pending = !cfg!(test) && local;
        let hidden = if local {
            cx.try_global::<crate::settings::Preferences>()
                .map(|prefs| prefs.hidden_for(project))
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        let search = search_field("Search models", "Search models", 0.35, cx);
        let changed = cx.subscribe(&search, |this, _, _: &input::Changed, cx| {
            let searching = !this.query(cx).is_empty();
            if searching && !this.searching {
                this.discover_visible(cx);
            }
            this.searching = searching;
            this.reset_highlight(cx);
        });
        let mut list = Self {
            provider,
            remote_project,
            remote_providers: None,
            current,
            profiles,
            catalogs: Vec::new(),
            errors: Vec::new(),
            loading: Vec::new(),
            missing: Vec::new(),
            switch_allowed: true,
            provider_only: false,
            local_probe_pending,
            parent_dismisses: false,
            hidden,
            tab: ModelTab::Harness(provider),
            highlighted: 0,
            searching: false,
            scroll: gpui::ScrollHandle::new(),
            search,
            _changed: changed,
        };
        list.probe_installed(cx);
        list.discover(provider, cx);
        list.reset_highlight(cx);
        list
    }
    /// Cloud sessions can change models only within their original provider.
    pub(crate) fn only_provider(mut self) -> Self {
        self.provider_only = true;
        self
    }
    /// Let a surrounding Menu handle Escape and restore its previous focus.
    pub(crate) fn let_menu_dismiss(mut self) -> Self {
        self.parent_dismisses = true;
        self
    }
    pub(crate) fn allow_provider_switch(mut self, allowed: bool) -> Self {
        self.switch_allowed = allowed;
        self
    }
    pub(crate) fn set_switch_allowed(&mut self, allowed: bool, cx: &mut Context<Self>) {
        if self.switch_allowed != allowed {
            self.switch_allowed = allowed;
            self.reset_highlight(cx);
        }
    }
    /// Follow a pick made through this list, keeping the current tab and query.
    pub(crate) fn set_current(
        &mut self,
        kind: Kind,
        model: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if self.provider != kind || self.current != model {
            self.provider = kind;
            self.current = model;
            self.reconcile_tab(cx);
        }
    }
    /// Apply the picker shortcuts around the list and its optional settings footer.
    pub(crate) fn action_scope(list: &Entity<Self>) -> gpui::Div {
        let pick = list.downgrade();
        let next = pick.clone();
        let previous = pick.clone();
        let dismiss = pick.clone();
        div()
            .key_context("ModelList")
            .on_action(move |action: &PickModelRow, _, cx| {
                let _ = pick.update(cx, |list, cx| list.pick_number(action.0, cx));
            })
            .on_action(move |_: &NextModelTab, window, cx| {
                let _ = next.update(cx, |list, cx| list.step_tab(1, window, cx));
            })
            .on_action(move |_: &PreviousModelTab, window, cx| {
                let _ = previous.update(cx, |list, cx| list.step_tab(-1, window, cx));
            })
            .on_action(move |_: &DismissModelList, _, cx| {
                let _ = dismiss.update(cx, |list, cx| {
                    if list.parent_dismisses {
                        cx.propagate();
                    } else {
                        cx.emit(ModelListDismissed);
                    }
                });
            })
    }
    /// The live catalog entry behind a choice, once discovery has run.
    pub(crate) fn catalog_model(&self, kind: Kind, id: Option<&str>) -> Option<&Model> {
        let models = &self.catalogs.iter().find(|(k, _)| *k == kind)?.1;
        Self::find_catalog_model(models, id)
    }

    /// Saved favorites can refer to a catalog that this popover has not opened yet.
    pub(crate) fn model_for_pick(&self, kind: Kind, id: Option<&str>) -> Option<Model> {
        self.catalog_model(kind, id).cloned().or_else(|| {
            if self.remote_project.is_some() {
                return None;
            }
            let profile = self.profiles.get(&kind).cloned().unwrap_or_default();
            let models = catalog::cached_models_for(kind, &profile)?;
            Self::find_catalog_model(&models, id).cloned()
        })
    }

    fn find_catalog_model<'a>(models: &'a [Model], id: Option<&str>) -> Option<&'a Model> {
        match id {
            Some(id) => models.iter().find(|m| m.id == id),
            None => models.iter().find(|m| m.default).or(models.first()),
        }
    }
    #[cfg(test)]
    pub(crate) fn insert_test_catalog(
        &mut self,
        kind: Kind,
        models: Vec<Model>,
        cx: &mut Context<Self>,
    ) {
        let highlighted = self.highlighted_search_entry(cx);
        self.set_catalog(kind, models);
        self.loading.retain(|k| *k != kind);
        self.reconcile_catalog_update(highlighted, cx);
    }
    fn set_catalog(&mut self, kind: Kind, models: Vec<Model>) {
        self.catalogs.retain(|(k, _)| *k != kind);
        self.catalogs.push((kind, models));
    }
    fn favorite(&self, kind: Kind, id: Option<&str>, cx: &gpui::App) -> bool {
        cx.try_global::<crate::settings::Preferences>()
            .is_some_and(|prefs| {
                prefs
                    .favorite_models
                    .iter()
                    .any(|c| c.provider == kind.id() && c.model.as_deref() == id)
            })
    }
    fn toggle_favorite(&mut self, kind: Kind, id: Option<String>, cx: &mut Context<Self>) {
        if !cx.has_global::<crate::settings::Preferences>() {
            return;
        }
        cx.update_global::<crate::settings::Preferences, _>(|prefs, _| {
            let before = prefs.favorite_models.len();
            prefs
                .favorite_models
                .retain(|c| !(c.provider == kind.id() && c.model == id));
            if prefs.favorite_models.len() == before {
                prefs.favorite_models.push(crate::settings::ModelChoice {
                    provider: kind.id().into(),
                    model: id,
                });
            }
        });
        if self.tab == ModelTab::Favorites && !self.searching {
            self.highlighted = self.current_index(cx);
        }
        cx.notify();
    }
    /// Hide providers without an installed CLI when the local probe settles.
    fn probe_installed(&mut self, cx: &mut Context<Self>) {
        if cfg!(test) || self.remote_project.is_some() {
            return;
        }
        let work = cx.background_executor().spawn(async move {
            Kind::ALL
                .into_iter()
                .filter(|kind| provider::resolve(*kind).is_none())
                .collect::<Vec<_>>()
        });
        cx.spawn(async move |this, cx| {
            let missing = work.await;
            let _ = this.update(cx, |this, cx| {
                let highlighted = this.highlighted_search_entry(cx);
                this.local_probe_pending = false;
                for kind in missing {
                    if !this.missing.contains(&kind) {
                        this.missing.push(kind);
                    }
                }
                if this.searching {
                    this.discover_visible(cx);
                }
                this.reconcile_catalog_update(highlighted, cx);
            });
        })
        .detach();
    }
    fn reconcile_tab(&mut self, cx: &mut Context<Self>) {
        if let ModelTab::Harness(selected) = self.tab
            && !self.visible_providers().any(|kind| kind == selected)
        {
            self.tab = ModelTab::Harness(self.provider);
        }
        self.reset_highlight(cx);
    }
    fn highlighted_search_entry(&self, cx: &gpui::App) -> Option<ModelEntry> {
        if !self.searching {
            return None;
        }
        self.entries(cx).into_iter().nth(self.highlighted)
    }
    fn reconcile_catalog_update(&mut self, previous: Option<ModelEntry>, cx: &mut Context<Self>) {
        if let Some(previous) = previous
            && let Some(index) = self.entries(cx).iter().position(|entry| {
                entry.enabled && entry.kind == previous.kind && entry.id == previous.id
            })
        {
            // A delayed result can insert rows ahead of the keyboard selection.
            self.highlighted = index;
            self.scroll.scroll_to_item(index);
            cx.notify();
        } else {
            self.reconcile_tab(cx);
        }
    }
    fn discover_visible(&mut self, cx: &mut Context<Self>) {
        let providers: Vec<_> = self.visible_providers().collect();
        for kind in providers {
            if !self.catalogs.iter().any(|(loaded, _)| *loaded == kind) {
                self.discover(kind, cx);
            }
        }
    }
    fn discover_if_needed(&mut self, kind: Kind, cx: &mut Context<Self>) {
        if !self.catalogs.iter().any(|(k, _)| *k == kind)
            && !self.errors.iter().any(|(k, _)| *k == kind)
        {
            self.discover(kind, cx);
        }
    }
    fn discover(&mut self, kind: Kind, cx: &mut Context<Self>) {
        if cfg!(test) || self.loading.contains(&kind) {
            return;
        }
        if let Some(project) = self.remote_project.clone() {
            self.loading = Kind::ALL.to_vec();
            self.errors.clear();
            let work = cx
                .background_executor()
                .spawn(async move { catalog::remote_catalog(&project) });
            cx.spawn(async move |this, cx| {
                let result = work.await;
                let _ = this.update(cx, |this, cx| {
                    let highlighted = this.highlighted_search_entry(cx);
                    this.loading.clear();
                    match result {
                        Ok(catalog) => {
                            this.missing = Kind::ALL
                                .into_iter()
                                .filter(|kind| !catalog.providers.contains(kind))
                                .collect();
                            this.remote_providers = Some(catalog.providers);
                            this.catalogs = catalog.models.into_iter().collect();
                            this.errors = catalog.errors.into_iter().collect();
                        }
                        Err(error) => {
                            this.errors = Kind::ALL
                                .into_iter()
                                .map(|kind| (kind, error.clone()))
                                .collect();
                        }
                    }
                    this.reconcile_catalog_update(highlighted, cx);
                });
            })
            .detach();
            return;
        }
        self.loading.push(kind);
        self.errors.retain(|(k, _)| *k != kind);
        let work = cx.background_executor().spawn({
            let profile = self.profiles.get(&kind).cloned().unwrap_or_default();
            async move {
                let result = catalog::models_for(kind, &profile);
                // Missing means the provider's binary could not be resolved.
                let missing = result.is_err() && provider::resolve(kind).is_none();
                (result, missing)
            }
        });
        cx.spawn(async move |this, cx| {
            let (result, missing) = work.await;
            let _ = this.update(cx, |this, cx| {
                let highlighted = this.highlighted_search_entry(cx);
                this.loading.retain(|k| *k != kind);
                match result {
                    Ok(models) => this.set_catalog(kind, models),
                    Err(error) => this.errors.push((kind, error)),
                }
                this.missing.retain(|k| *k != kind);
                if missing {
                    this.missing.push(kind);
                }
                this.reconcile_catalog_update(highlighted, cx);
            });
        })
        .detach();
    }

    pub(crate) fn search_focus(&self, cx: &gpui::App) -> FocusHandle {
        self.search.focus_handle(cx)
    }
    fn query(&self, cx: &gpui::App) -> String {
        self.search.read(cx).content.to_lowercase()
    }
    fn clear_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.search.read(cx).content.is_empty() {
            self.search
                .update(cx, |search, cx| search.set_text(String::new(), cx));
        }
        window.focus(&self.search.focus_handle(cx), cx);
    }
    fn visible_providers(&self) -> impl Iterator<Item = Kind> + '_ {
        Kind::ALL.into_iter().filter(|kind| {
            if *kind == self.provider {
                return true;
            }
            if self.provider_only || self.local_probe_pending {
                return false;
            }
            if self.remote_project.is_some() {
                self.remote_providers
                    .as_ref()
                    .is_some_and(|providers| providers.contains(kind))
            } else {
                !self.hidden.iter().any(|id| id == kind.id()) && !self.missing.contains(kind)
            }
        })
    }
    fn tabs(&self) -> impl Iterator<Item = ModelTab> + '_ {
        (!self.provider_only)
            .then_some(ModelTab::Favorites)
            .into_iter()
            .chain(self.visible_providers().map(ModelTab::Harness))
    }
    fn entries(&self, cx: &gpui::App) -> Vec<ModelEntry> {
        let query = self.query(cx);
        if !query.is_empty() {
            return self
                .visible_providers()
                .flat_map(|kind| self.provider_entries(kind, false, cx))
                .filter(|entry| {
                    format!(
                        "{} {} {}",
                        entry.name,
                        entry.kind.label(),
                        entry.detail.as_deref().unwrap_or_default()
                    )
                    .to_lowercase()
                    .contains(&query)
                })
                .collect();
        }
        match self.tab {
            ModelTab::Harness(kind) => self.provider_entries(kind, true, cx),
            ModelTab::Favorites => cx
                .try_global::<crate::settings::Preferences>()
                .into_iter()
                .flat_map(|prefs| &prefs.favorite_models)
                .filter_map(|choice| {
                    let kind = Kind::parse(&choice.provider)?;
                    if kind != self.provider && self.hidden.iter().any(|id| id == kind.id()) {
                        return None;
                    }
                    Some(self.entry(kind, choice.model.clone()))
                })
                .collect(),
        }
    }
    fn provider_entries(
        &self,
        kind: Kind,
        include_default: bool,
        cx: &gpui::App,
    ) -> Vec<ModelEntry> {
        let mut entries = Vec::new();
        if include_default {
            entries.push(self.entry(kind, None));
        }
        if let Some(prefs) = cx.try_global::<crate::settings::Preferences>() {
            for choice in &prefs.recent_models {
                if choice.provider == kind.id()
                    && choice.model.is_some()
                    && !entries.iter().any(|entry| entry.id == choice.model)
                {
                    entries.push(self.entry(kind, choice.model.clone()));
                }
            }
        }
        if let Some((_, catalog)) = self.catalogs.iter().find(|(k, _)| *k == kind) {
            for model in catalog {
                if model.id != "default"
                    && !entries
                        .iter()
                        .any(|entry| entry.id.as_deref() == Some(model.id.as_str()))
                {
                    entries.push(self.entry(kind, Some(model.id.clone())));
                }
            }
        } else if kind == Kind::Claude && self.remote_project.is_none() {
            // Stable CLI aliases remain usable while discovery is loading.
            for id in ["sonnet", "opus", "haiku"] {
                if !entries.iter().any(|entry| entry.id.as_deref() == Some(id)) {
                    entries.push(self.entry(kind, Some(id.into())));
                }
            }
        }
        // An override from the environment that the catalog doesn't name.
        if kind == self.provider
            && let Some(id) = &self.current
            && !entries.iter().any(|entry| entry.id.as_ref() == Some(id))
        {
            entries.push(self.entry(kind, Some(id.clone())));
        }
        entries
    }
    fn entry(&self, kind: Kind, id: Option<String>) -> ModelEntry {
        let (name, detail) = match id.as_deref() {
            None => {
                let default_name = self
                    .catalogs
                    .iter()
                    .find(|(provider, _)| *provider == kind)
                    .and_then(|(_, models)| models.iter().find(|model| model.default))
                    .map(|model| model_display_name(kind, &model.id, &model.name))
                    .filter(|name| !name.eq_ignore_ascii_case("Default"));
                ("Default".into(), default_name)
            }
            Some(id) => self.catalog_model(kind, Some(id)).map_or_else(
                || (model_name(kind, Some(id)), None),
                |model| {
                    let name = model_display_name(kind, id, &model.name);
                    if let Some(base) = name.strip_suffix(" (1M context)") {
                        return (base.to_owned().into(), Some("1M context".into()));
                    }
                    let detail = (model
                        .controls
                        .iter()
                        .any(|control| control.id == "context" && control.current == "1m")
                        && !name.to_lowercase().contains("1m"))
                    .then(|| "1M context".into());
                    (name, detail)
                },
            ),
        };
        ModelEntry {
            kind,
            id,
            name,
            detail,
            enabled: self.enabled(kind),
        }
    }
    fn enabled(&self, kind: Kind) -> bool {
        (kind == self.provider || (self.switch_allowed && !self.provider_only))
            && !self.missing.contains(&kind)
            && (self.remote_project.is_none()
                || self
                    .remote_providers
                    .as_ref()
                    .is_some_and(|providers| providers.contains(&kind)))
    }
    fn current_index(&self, cx: &gpui::App) -> usize {
        let entries = self.entries(cx);
        entries
            .iter()
            .position(|entry| {
                entry.enabled && entry.kind == self.provider && entry.id == self.current
            })
            .or_else(|| entries.iter().position(|entry| entry.enabled))
            .unwrap_or(0)
    }
    fn reset_highlight(&mut self, cx: &mut Context<Self>) {
        self.highlighted = self.current_index(cx);
        self.scroll.set_offset(gpui::Point::default());
        self.scroll.scroll_to_item(self.highlighted);
        cx.notify();
    }
    fn select_tab(&mut self, tab: ModelTab, window: &mut Window, cx: &mut Context<Self>) {
        if self.tab != tab {
            self.tab = tab;
            if let ModelTab::Harness(kind) = tab {
                self.discover_if_needed(kind, cx);
            }
            self.reset_highlight(cx);
        }
        self.clear_search(window, cx);
    }
    fn step_tab(&mut self, direction: isize, window: &mut Window, cx: &mut Context<Self>) {
        let tabs: Vec<_> = self.tabs().collect();
        let index = tabs.iter().position(|tab| *tab == self.tab).unwrap_or(0);
        let next = (index as isize + direction).rem_euclid(tabs.len() as isize) as usize;
        if next != index {
            self.select_tab(tabs[next], window, cx);
        }
    }
    fn step(&mut self, direction: isize, cx: &mut Context<Self>) {
        let entries = self.entries(cx);
        let mut enabled = entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| entry.enabled);
        let next = if direction < 0 {
            enabled.rfind(|(index, _)| *index < self.highlighted)
        } else {
            enabled.find(|(index, _)| *index > self.highlighted)
        };
        if let Some((index, _)) = next {
            self.highlighted = index;
            self.scroll.scroll_to_item(index);
            cx.notify();
        }
    }
    fn pick(&mut self, ix: usize, cx: &mut Context<Self>) {
        if let Some(entry) = self.entries(cx).into_iter().nth(ix)
            && entry.enabled
        {
            Self::emit_pick(entry.kind, entry.id, cx);
        }
    }
    fn pick_number(&mut self, number: usize, cx: &mut Context<Self>) {
        if let Some(index) = number.checked_sub(1)
            && let Some(entry) = self
                .entries(cx)
                .into_iter()
                .filter(|entry| entry.enabled)
                .nth(index)
        {
            Self::emit_pick(entry.kind, entry.id, cx);
        }
    }
    fn emit_pick(kind: Kind, id: Option<String>, cx: &mut Context<Self>) {
        remember_model(kind, id.clone(), cx);
        cx.emit(ModelPicked(kind, id));
    }
    fn tab_button(&self, tab: ModelTab, searching: bool, cx: &mut Context<Self>) -> AnyElement {
        let selected = !searching && self.tab == tab;
        let (id, label) = match tab {
            ModelTab::Favorites => ("model-tab-favorites".into(), "Favorites"),
            ModelTab::Harness(kind) => (format!("model-tab-{}", kind.id()), kind.label()),
        };
        div()
            .id(SharedString::from(id.clone()))
            .debug_selector(move || id.clone())
            .role(Role::Tab)
            .aria_label(label)
            .aria_selected(selected)
            .relative()
            .cursor_pointer()
            .flex_shrink_0()
            .size(px(32.))
            .rounded(px(8.))
            .flex()
            .items_center()
            .justify_center()
            .when(selected, |d| {
                d.bg(content(0.1)).child(
                    div()
                        .absolute()
                        .debug_selector(|| "model-tab-indicator".into())
                        .bottom(px(-6.))
                        .w(px(14.))
                        .h(px(2.))
                        .rounded(px(2.))
                        .bg(accent_color()),
                )
            })
            .when(!selected, |d| {
                d.opacity(if searching { 0.25 } else { 0.45 }).hover(|s| {
                    s.opacity(if searching { 0.25 } else { 1. })
                        .bg(content(0.06))
                })
            })
            .child(match tab {
                ModelTab::Favorites => icon("star", 16.).text_color(content(1.)).into_any_element(),
                ModelTab::Harness(kind) => provider_icon(kind.id(), 16.).into_any_element(),
            })
            .on_click(cx.listener(move |this, _, window, cx| this.select_tab(tab, window, cx)))
            .into_any_element()
    }
    fn model_row(
        &self,
        entry: ModelEntry,
        index: usize,
        shortcut: Option<usize>,
        with_provider: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let highlighted = self.highlighted == index && entry.enabled;
        let current = entry.kind == self.provider && entry.id == self.current;
        let starred = self.favorite(entry.kind, entry.id.as_deref(), cx);
        let accessible_name = entry.accessible_name();
        let disabled_reason = if self.missing.contains(&entry.kind) {
            if self.remote_project.is_some() {
                "This provider is not installed on the connected machine."
            } else {
                "This provider is not installed."
            }
        } else if !self.switch_allowed && entry.kind != self.provider {
            SWITCH_WAIT
        } else {
            "This provider is unavailable."
        };
        let row_group: SharedString = format!("model-row-{index}").into();
        let star_group: SharedString = format!("model-star-{index}").into();
        let kind = entry.kind;
        let model = entry.id.clone();
        div()
            .id(("model-row", index))
            .group(row_group.clone())
            .flex_shrink_0()
            .h(px(32.))
            .rounded(px(8.))
            .pr(px(4.))
            .flex()
            .items_center()
            .when(highlighted, |d| d.bg(content(0.1)))
            .when(!highlighted && entry.enabled, |d| {
                d.hover(|s| s.bg(content(0.06)))
            })
            .when(entry.enabled, |d| {
                d.on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                    if *hovered && this.highlighted != index {
                        this.highlighted = index;
                        cx.notify();
                    }
                }))
            })
            .child(
                div()
                    .id(("model-option", index))
                    .debug_selector(move || format!("model-option-{index}"))
                    .role(Role::ListBoxOption)
                    .aria_label(accessible_name.clone())
                    .aria_selected(current)
                    .when_some(shortcut, |d, number| {
                        let modifier = if cfg!(target_os = "macos") {
                            "Meta"
                        } else {
                            "Control"
                        };
                        d.aria_keyshortcuts(format!("{modifier}+{number}"))
                    })
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .px_2()
                    .flex()
                    .items_center()
                    .gap_2()
                    .text_size(px(13.))
                    .text_color(content(1.))
                    .when(!entry.enabled, |d| {
                        d.opacity(0.35).aria_description(disabled_reason)
                    })
                    .when(entry.enabled, |d| {
                        d.cursor_pointer()
                            .when_some(entry.detail.clone(), |d, detail| d.aria_description(detail))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if this.enabled(kind) {
                                    Self::emit_pick(kind, model.clone(), cx);
                                }
                            }))
                    })
                    .when(with_provider, |d| {
                        d.child(
                            div()
                                .debug_selector(move || format!("model-provider-icon-{index}"))
                                .flex_shrink_0()
                                .child(provider_icon(entry.kind.id(), 14.)),
                        )
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(div().min_w_0().truncate().child(entry.name))
                            .when_some(entry.detail, |d, detail| {
                                d.child(
                                    div()
                                        .min_w_0()
                                        .truncate()
                                        .text_color(content(0.4))
                                        .debug_selector(move || format!("model-detail-{index}"))
                                        .child(detail),
                                )
                            }),
                    )
                    .when(current, |d| {
                        d.child(
                            div()
                                .debug_selector(move || format!("model-current-{index}"))
                                .flex_shrink_0()
                                .child(icon("check-2", 14.).text_color(accent_color())),
                        )
                    }),
            )
            .child(
                div()
                    .id(("model-star", index))
                    .debug_selector(move || format!("model-star-{index}"))
                    .group(star_group.clone())
                    .role(Role::Button)
                    .aria_label(favorite_label(starred, &accessible_name))
                    .cursor_pointer()
                    .size(px(24.))
                    .rounded(px(6.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .hover(|s| s.bg(content(0.08)))
                    .when(!starred, |d| {
                        d.opacity(0.).group_hover(row_group, |s| s.opacity(1.))
                    })
                    .child(
                        icon(if starred { "star-filled" } else { "star" }, 14.)
                            .text_color(content(if starred { 0.7 } else { 0.35 }))
                            .group_hover(star_group, |s| s.text_color(content(1.))),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.toggle_favorite(entry.kind, entry.id.clone(), cx)
                    })),
            )
            .into_any_element()
    }
}

fn list_status(selector: &'static str, text: impl Into<SharedString>) -> gpui::Div {
    div()
        .debug_selector(move || selector.into())
        .px_2()
        .py_2()
        .text_size(px(12.))
        .text_color(content(0.5))
        .flex_shrink_0()
        .child(text.into())
}

impl Render for ModelList {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let entries = self.entries(cx);
        let count = entries.len();
        let searching = !self.query(cx).is_empty();
        let loading: Vec<_> = if searching {
            self.visible_providers()
                .filter(|kind| self.loading.contains(kind))
                .collect()
        } else {
            self.loading
                .iter()
                .copied()
                .filter(|kind| self.tab == ModelTab::Harness(*kind))
                .collect()
        };
        let error = match self.tab {
            ModelTab::Harness(kind) if !searching => self
                .errors
                .iter()
                .find(|(k, _)| *k == kind)
                .map(|(_, error)| (kind, error.clone())),
            _ => None,
        };
        let empty =
            (entries.is_empty() && loading.is_empty() && error.is_none()).then_some(if searching {
                "No matching models"
            } else if self.tab == ModelTab::Favorites {
                "No favorite models"
            } else {
                "No models"
            });
        let with_provider = searching || self.tab == ModelTab::Favorites;
        let mut shortcut = 0;
        let rows: Vec<_> = entries
            .into_iter()
            .enumerate()
            .map(|(index, entry)| {
                let number = if entry.enabled {
                    shortcut += 1;
                    (shortcut <= 9).then_some(shortcut)
                } else {
                    None
                };
                self.model_row(entry, index, number, with_provider, cx)
            })
            .collect();
        let tabs: Vec<_> = self.tabs().collect();
        Self::action_scope(&cx.entity())
            .id("model-picker")
            .debug_selector(|| "model-picker".into())
            .role(Role::Group)
            .aria_label("Model selector")
            .w_full()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .capture_action(cx.listener(|this, _: &input::Up, _, cx| {
                this.step(-1, cx);
                cx.stop_propagation();
            }))
            .capture_action(cx.listener(|this, _: &input::Down, _, cx| {
                this.step(1, cx);
                cx.stop_propagation();
            }))
            .capture_action(cx.listener(|this, _: &input::Submit, _, cx| {
                this.pick(this.highlighted, cx);
                cx.stop_propagation();
            }))
            .child(
                div()
                    .id("model-providers")
                    .debug_selector(|| "model-providers".into())
                    .role(Role::TabList)
                    .aria_label("Providers")
                    .h(px(TABS_HEIGHT))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_2()
                    .border_b_1()
                    .border_color(content(0.08))
                    .child(
                        div()
                            .id("model-provider-tabs")
                            .flex()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .items_center()
                            .overflow_x_scroll()
                            .gap(px(2.))
                            .children(
                                tabs.into_iter()
                                    .map(|tab| self.tab_button(tab, searching, cx)),
                            ),
                    )
                    .when(searching, |d| {
                        d.child(
                            div()
                                .debug_selector(|| "model-search-scope".into())
                                .flex_shrink_0()
                                .pr(px(4.))
                                .text_size(px(11.))
                                .text_color(content(0.45))
                                .child(format!("All providers \u{b7} {count}")),
                        )
                    }),
            )
            .child(
                div()
                    .h(px(SEARCH_HEIGHT))
                    .debug_selector(|| "model-search-bar".into())
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px(px(14.))
                    .border_b_1()
                    .border_color(content(0.08))
                    .text_size(px(13.))
                    .text_color(content(1.))
                    .child(icon("search", 14.).text_color(content(0.4)))
                    .child(div().flex_1().min_w_0().child(self.search.clone()))
                    .when(searching, |d| {
                        d.child(
                            div()
                                .id("model-clear-search")
                                .group("model-clear-search")
                                .debug_selector(|| "model-clear-search".into())
                                .role(Role::Button)
                                .aria_label("Clear model search")
                                .size(px(20.))
                                .rounded(px(5.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .hover(|s| s.bg(content(0.08)))
                                .child(
                                    icon("close", 13.)
                                        .text_color(content(0.4))
                                        .group_hover("model-clear-search", |s| {
                                            s.text_color(content(1.))
                                        }),
                                )
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.clear_search(window, cx);
                                })),
                        )
                    }),
            )
            .when(!self.switch_allowed && !self.provider_only, |d| {
                d.child(
                    div()
                        .debug_selector(|| "model-provider-switch-blocked".into())
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .mx(px(6.))
                        .mt(px(2.))
                        .mb(px(6.))
                        .px(px(8.))
                        .py(px(7.))
                        .rounded(px(8.))
                        .bg(content(0.05))
                        .text_size(px(12.))
                        .text_color(content(0.6))
                        .child(icon("clock", 13.).text_color(content(0.6)))
                        .child(SWITCH_WAIT),
                )
            })
            .child(
                div()
                    .id("model-list-region")
                    .h(px(LIST_HEIGHT))
                    .debug_selector(|| "model-list-region".into())
                    .flex_shrink_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .id("model-list")
                            .debug_selector(|| "model-list".into())
                            .role(Role::ListBox)
                            .aria_label("Models")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll)
                            .p(px(6.))
                            .flex()
                            .flex_col()
                            .when_some(empty, |d, text| {
                                d.child(
                                    list_status("model-list-empty", text)
                                        .py(px(22.))
                                        .text_center(),
                                )
                            })
                            .children(rows)
                            .children(loading.into_iter().map(|kind| {
                                list_status(
                                    "model-list-loading",
                                    if searching {
                                        format!("Loading {}\u{2026}", kind.label())
                                    } else {
                                        "Loading models\u{2026}".to_owned()
                                    },
                                )
                            }))
                            .when_some(error, |d, (kind, error)| {
                                d.child(
                                    list_status("model-list-error", error).child(
                                        div()
                                            .id("retry-models")
                                            .debug_selector(|| "retry-models".into())
                                            .role(Role::Button)
                                            .aria_label("Retry model discovery")
                                            .cursor_pointer()
                                            .py_2()
                                            .text_color(accent_color())
                                            .child("Retry")
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.discover(kind, cx);
                                                cx.notify();
                                            })),
                                    ),
                                )
                            }),
                    ),
            )
    }
}

pub(crate) enum ProjectPicked {
    Project(String),
    Mono(String),
    New,
    Remote,
}

pub(crate) struct PickerMono {
    pub id: String,
    pub name: String,
    pub mascot: String,
    pub color: u32,
}

/// ProjectPickerPopover: a search field over the projects, the current one
/// first and checked, and "New project" at the foot.
pub(crate) struct ProjectPicker {
    appearance:
        std::collections::HashMap<String, monocode_core::project_appearance::ProjectAppearance>,
    projects: Vec<String>,
    monos: Vec<PickerMono>,
    active_mono: Option<String>,
    current: String,
    active: usize,
    allow_remote: bool,
    search: Entity<input::Input>,
    _changed: Subscription,
}
impl EventEmitter<ProjectPicked> for ProjectPicker {}
impl ProjectPicker {
    pub(crate) fn new(projects: &[String], current: &str, cx: &mut Context<Self>) -> Self {
        let search = search_field("Search projects", "Search projects...", 0.35, cx);
        let changed = cx.subscribe(&search, |this, _, _: &input::Changed, cx| {
            this.active = 0;
            cx.notify();
        });
        let mut projects: Vec<String> = projects.to_vec();
        if let Some(ix) = projects.iter().position(|p| p == current) {
            let first = projects.remove(ix);
            projects.insert(0, first);
        }
        Self {
            appearance: Default::default(),
            projects,
            monos: Vec::new(),
            active_mono: None,
            current: current.into(),
            active: 0,
            allow_remote: false,
            search,
            _changed: changed,
        }
    }
    pub(crate) fn search_focus(&self, cx: &gpui::App) -> FocusHandle {
        self.search.focus_handle(cx)
    }
    pub(crate) fn allow_remote(mut self) -> Self {
        self.allow_remote = true;
        self
    }
    pub(crate) fn appearance(
        mut self,
        appearance: std::collections::HashMap<
            String,
            monocode_core::project_appearance::ProjectAppearance,
        >,
    ) -> Self {
        self.appearance = appearance;
        self
    }
    pub(crate) fn monos(
        mut self,
        monos: Vec<PickerMono>,
        active: Option<String>,
        cx: &mut Context<Self>,
    ) -> Self {
        self.active_mono = active.filter(|id| monos.iter().any(|mono| &mono.id == id));
        if !monos.is_empty() {
            self.search.update(cx, |search, cx| {
                search.set_placeholder("Search monos and projects...", cx)
            });
        }
        self.monos = monos;
        self
    }
    fn matching_monos(&self, cx: &gpui::App) -> Vec<&PickerMono> {
        let query = self.search.read(cx).content.trim().to_lowercase();
        self.monos
            .iter()
            .filter(|mono| mono.name.to_lowercase().contains(&query))
            .collect()
    }
    fn label(&self, path: &str) -> String {
        self.appearance
            .get(path)
            .map_or_else(|| project_name(path), |a| a.label(path))
    }
    fn matches(&self, cx: &gpui::App) -> Vec<String> {
        let query = self.search.read(cx).content.to_lowercase();
        self.projects
            .iter()
            .filter(|path| {
                query.is_empty()
                    || format!("{}\n{}", self.label(path), path)
                        .to_lowercase()
                        .contains(&query)
            })
            .cloned()
            .collect()
    }
    fn step(&mut self, direction: isize, cx: &mut Context<Self>) {
        let count = self.matching_monos(cx).len() + self.matches(cx).len();
        if count > 0 {
            self.active = (self.active as isize + direction).clamp(0, count as isize - 1) as usize;
            cx.notify();
        }
    }
    fn pick(&mut self, ix: usize, cx: &mut Context<Self>) {
        let monos = self.matching_monos(cx);
        if let Some(mono) = monos.get(ix) {
            cx.emit(ProjectPicked::Mono(mono.id.clone()));
        } else if let Some(path) = self
            .matches(cx)
            .into_iter()
            .nth(ix.saturating_sub(monos.len()))
        {
            cx.emit(ProjectPicked::Project(path));
        }
    }
}
/// `prettyParent`: the folder holding a project, with the home folder as `~`.
pub(crate) fn pretty_parent(path: &str) -> String {
    let parent = std::path::Path::new(path)
        .parent()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    match std::env::var("HOME") {
        Ok(home) if !home.is_empty() && parent.starts_with(&home) => {
            format!("~{}", &parent[home.len()..])
        }
        _ => parent,
    }
}
impl Render for ProjectPicker {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let matches = self.matches(cx);
        let focused = self.search.focus_handle(cx).is_focused(window);
        let matching_monos = self.matching_monos(cx);
        let mono_count = matching_monos.len();
        let mut rows: Vec<AnyElement> = matching_monos
            .into_iter()
            .enumerate()
            .map(|(ix, mono)| {
                let active = self.active == ix;
                let current = self.active_mono.as_ref() == Some(&mono.id);
                div()
                    .id(("project-picker-mono", ix))
                    .debug_selector({
                        let id = mono.id.clone();
                        move || format!("project-picker-mono-{id}")
                    })
                    .role(Role::ListBoxOption)
                    .aria_label(format!("{}, Mono", mono.name))
                    .aria_selected(current)
                    .cursor_pointer()
                    .flex_shrink_0()
                    .h(px(36.))
                    .px(px(10.))
                    .gap(px(10.))
                    .rounded(px(8.))
                    .flex()
                    .items_center()
                    .text_color(content(if active { 1. } else { 0.75 }))
                    .when(active, |d| d.bg(content(0.1)))
                    .when(!active, |d| {
                        d.hover(|s| s.bg(content(0.05)).text_color(content(1.)))
                    })
                    .child(
                        div()
                            .size(px(16.))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(if current {
                                icon("check-2", 14.)
                                    .text_color(content(1.))
                                    .into_any_element()
                            } else {
                                crate::monos::avatar::avatar(
                                    &mono.mascot,
                                    mono.color,
                                    "idle",
                                    16.,
                                    true,
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(13.))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .child(mono.name.clone()),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_size(px(11.))
                            .text_color(content(0.4))
                            .child("Mono"),
                    )
                    .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                        if *hovered {
                            this.active = ix;
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(move |this, _, _, cx| this.pick(ix, cx)))
                    .into_any_element()
            })
            .collect();
        rows.extend(matches.into_iter().enumerate().map(|(project_ix, path)| {
            let ix = mono_count + project_ix;
            let active = self.active == ix;
            let current = self.active_mono.is_none() && path == self.current;
            div()
                .id(("project-option", ix))
                .debug_selector(move || format!("project-picker-project-{project_ix}"))
                .role(Role::ListBoxOption)
                .aria_label(self.label(&path))
                .aria_description(path.clone())
                .aria_selected(current)
                .cursor_pointer()
                .flex_shrink_0()
                .h(px(36.))
                .px(px(10.))
                .gap(px(10.))
                .rounded(px(8.))
                .flex()
                .items_center()
                .text_color(content(if active { 1. } else { 0.75 }))
                .when(active, |d| d.bg(content(0.1)))
                .when(!active, |d| {
                    d.hover(|s| s.bg(content(0.05)).text_color(content(1.)))
                })
                .child(
                    div()
                        .size(px(16.))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(if current {
                            icon("check-2", 14.)
                                .text_color(content(1.))
                                .into_any_element()
                        } else {
                            if path.starts_with("remote://") {
                                icon("globe", 14.)
                                    .text_color(content(0.6))
                                    .into_any_element()
                            } else {
                                crate::project_settings::project_icon(
                                    &self.appearance.get(&path).cloned().unwrap_or_default(),
                                    &path,
                                    14.,
                                )
                            }
                        }),
                )
                .child(
                    div()
                        .min_w_0()
                        .flex_shrink_0()
                        .max_w(px(286. - 12. - 20. - 36.))
                        .truncate()
                        .text_size(px(13.))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .child(self.label(&path)),
                )
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .max_w(px(112.))
                        .truncate()
                        .font_family("Menlo")
                        .text_size(px(11.))
                        .text_color(content(0.4))
                        .child(pretty_parent(&path)),
                )
                .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                    if *hovered {
                        this.active = ix;
                        cx.notify();
                    }
                }))
                .on_click(cx.listener(move |this, _, _, cx| this.pick(ix, cx)))
                .into_any()
        }));
        let empty = rows.is_empty();
        div()
            .id("project-picker")
            .debug_selector(|| "project-picker".into())
            .role(Role::Dialog)
            .aria_label("Project picker")
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .overflow_hidden()
            .capture_action(cx.listener(|this, _: &input::Up, _, cx| {
                this.step(-1, cx);
                cx.stop_propagation();
            }))
            .capture_action(cx.listener(|this, _: &input::Down, _, cx| {
                this.step(1, cx);
                cx.stop_propagation();
            }))
            .capture_action(cx.listener(|this, _: &input::Submit, _, cx| {
                this.pick(this.active, cx);
                cx.stop_propagation();
            }))
            .child(
                div()
                    .h(px(44.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .px_3()
                    .border_b_1()
                    .border_color(content(0.07))
                    .text_color(content(1.))
                    .child(icon("search", 16.).text_color(content(if focused {
                        0.7
                    } else {
                        0.45
                    })))
                    .child(div().flex_1().min_w_0().child(self.search.clone())),
            )
            .child(
                div()
                    .id("project-list")
                    .role(Role::ListBox)
                    .aria_label(if self.monos.is_empty() {
                        "Projects"
                    } else {
                        "Monos and projects"
                    })
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p(px(6.))
                    .flex()
                    .flex_col()
                    .when(empty, |d| {
                        d.child(
                            div()
                                .px(px(10.))
                                .py(px(20.))
                                .flex()
                                .justify_center()
                                .text_size(px(12.))
                                .text_color(content(0.45))
                                .child(if self.monos.is_empty() {
                                    "No projects found"
                                } else {
                                    "No monos or projects found"
                                }),
                        )
                    })
                    .children(rows),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .border_t_1()
                    .border_color(content(0.07))
                    .p(px(6.))
                    .child(
                        div()
                            .id("project-new")
                            .role(Role::Button)
                            .aria_label("New project")
                            .group("project-new")
                            .cursor_pointer()
                            .h(px(36.))
                            .px(px(10.))
                            .gap(px(10.))
                            .rounded(px(8.))
                            .flex()
                            .items_center()
                            .text_size(px(13.))
                            .text_color(content(0.75))
                            .hover(|s| s.bg(content(0.08)).text_color(content(1.)))
                            .child(
                                icon("plus", 16.)
                                    .text_color(content(0.75))
                                    .group_hover("project-new", |s| s.text_color(content(1.))),
                            )
                            .child("New project")
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(ProjectPicked::New))),
                    )
                    .when(self.allow_remote, |d| {
                        d.child(
                            div()
                                .id("project-remote")
                                .role(Role::Button)
                                .aria_label("Open folder on a machine")
                                .cursor_pointer()
                                .h(px(36.))
                                .px(px(10.))
                                .gap(px(10.))
                                .rounded(px(8.))
                                .flex()
                                .items_center()
                                .text_size(px(13.))
                                .text_color(content(0.75))
                                .hover(|s| s.bg(content(0.08)).text_color(content(1.)))
                                .child(icon("globe", 16.).text_color(content(0.75)))
                                .child("Open folder on a machine…")
                                .on_click(
                                    cx.listener(|_, _, _, cx| cx.emit(ProjectPicked::Remote)),
                                ),
                        )
                    }),
            )
    }
}
