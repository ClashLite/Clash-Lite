//! v4 Subscription Extensions workbench entry point: single-layer `812×576`
//! native panel routing List, 4 structured editors, Preview, and overlays,
//! with Escape layering and owned snapshot polling.

mod dialogs;
mod editors;
mod list;
mod preview;
mod state;

use crate::ui::components::{edge, ink, surface};
use nsh_core::prelude::*;

pub(crate) use state::open;

#[cfg(test)]
use state::{
    PollSettle, applied_belongs, draft_is_published, poll_delay, preview_belongs, preview_current,
    preview_target_profile, should_poll, snapshot_differs,
};

/// Handles Escape hierarchically inside the single Enhance modal shell.
/// Returns `true` when Escape was consumed by an inner overlay or editor back action.
pub(super) fn handle_escape() -> bool {
    let Some(st) = state::current_active_state() else {
        return false;
    };
    if st.overlay.get_untracked().is_some() {
        st.overlay.set(None);
        return true;
    }
    if st.view.get_untracked() != state::EnhanceView::List {
        st.request_back();
        return true;
    }
    false
}

/// Renders the v4 Subscription Extensions single-layer surface.
pub(crate) fn panel(open_files: impl Fn() + Copy + 'static) -> AnyElement {
    state::arm_polling();
    let opened_source = state::take_open_source();
    let st = state::EnhanceState::new(opened_source);
    state::register_active_state(st);

    let active_view = dynamic(move || match st.view.get() {
        state::EnhanceView::List => list::list_view(st, open_files, open_files).into_element(),
        state::EnhanceView::RuleEditor => editors::rule_editor(st).into_element(),
        state::EnhanceView::NodesEditor => editors::nodes_editor(st).into_element(),
        state::EnhanceView::ConfigEditor => editors::config_editor(st).into_element(),
        state::EnhanceView::ScriptEditor => editors::script_editor(st).into_element(),
        state::EnhanceView::Preview => preview::preview_view(st).into_element(),
    });

    view()
        .test_id("enhance-v4-panel")
        .relative()
        .w_full()
        .max_w(px(812.))
        .h(relative(0.84))
        .min_h(px(400.))
        .max_h(px(620.))
        .rounded(px(15.))
        .border_1()
        .border_color(edge())
        .bg(surface())
        .text_color(ink())
        .shadow_lg()
        .overflow_hidden()
        .on_layout(move |bounds: &nsh_core::Bounds<nsh_core::Points>| {
            let w = bounds.size.width.0;
            let h = bounds.size.height.0;
            if w > 0. && (w - st.panel_width.get_untracked()).abs() > 2. {
                st.panel_width.set(w);
            }
            if h > 0. && (h - st.panel_height.get_untracked()).abs() > 2. {
                st.panel_height.set(h);
            }
        })
        .flex_col()
        .child(active_view)
        .child(dialogs::overlay_layer(st))
        .into_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn mobile_back_preserves_extension_draft_and_returns_to_files() {
        #[component]
        fn BackPreview() -> impl IntoElement {
            use crate::ui::{Inputs, Page, features::Tab, mobile_nav};
            let page = signal(Page::Files);
            let section = signal(Some(Tab::Enhance));
            let st = state::EnhanceState::new(Some(("7".into(), "Sample".into())));
            state::register_active_state(st);
            st.open_new(state::DisplayKind::Script, false);
            st.draft_name.set("pending".into());
            mobile_nav::listen_back(
                page,
                Inputs::new(),
                signal(false),
                signal(false),
                [section, signal(None)],
            );
            view()
                .size_full()
                .child(dynamic(move || {
                    text(if page.get() == Page::Home {
                        "returned-home"
                    } else if section.get().is_none() {
                        "returned-files"
                    } else if matches!(st.overlay.get(), Some(state::Overlay::DiscardConfirm)) {
                        "confirm-discard"
                    } else if st.view.get() == state::EnhanceView::List {
                        "extension-list"
                    } else if st.draft_name.get() == "pending" {
                        "editing-pending"
                    } else {
                        "editing-clean"
                    })
                }))
                .child(
                    view()
                        .w(px(80.))
                        .h(px(50.))
                        .test_id("clear-edit")
                        .on_press(move || st.draft_name.set(String::new())),
                )
        }
        let _guard = crate::ui::tests::preview_session();
        let config = nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<BackPreview>());
        let mut app = nsh_testing::Headless::start(config).unwrap();
        app.set_environment("Android back", |env| {
            env.os = nsh_core::platform::Os::Android
        })
        .unwrap();
        app.wait_for("editing-pending").unwrap();
        for expected in ["confirm-discard", "editing-pending"] {
            app.back().unwrap();
            assert!(app.shows(expected), "expected {expected}");
        }
        app.press("id:clear-edit").unwrap();
        app.wait_for("editing-clean").unwrap();
        for expected in ["extension-list", "returned-files", "returned-home"] {
            app.back().unwrap();
            assert!(app.shows(expected), "expected {expected}");
        }
    }

    #[test]
    fn clicked_source_crosses_the_panel_handoff_once() {
        open(Some(("7".into(), "Work".into())));
        assert_eq!(state::take_open_source(), Some(("7".into(), "Work".into())));
        assert_eq!(state::take_open_source(), None);
    }

    #[test]
    fn preview_and_confirmation_only_follow_their_selected_source() {
        assert_eq!(preview_target_profile("7").as_deref(), Some("native-7"));
        let p = json!({
            "profile_id": "native-7",
            "base_revision": 4,
            "status": "ready"
        });
        assert!(preview_belongs(&p, Some("native-7")));
        assert!(!preview_belongs(&p, Some("native-8")));
        assert!(preview_current(&p, 4));
        assert!(!preview_current(&p, 5));
        let applied = json!({"enhanced": {"profile_id": "native-7"}});
        assert!(applied_belongs(&applied, Some("native-7")));
        assert!(!applied_belongs(&applied, Some("native-8")));
    }

    #[test]
    fn published_copy_requires_both_key_and_digest_to_match() {
        let draft = Some(("enhanced:native-1".to_owned(), "abc".to_owned()));
        assert!(draft_is_published(&draft, "enhanced:native-1", "abc"));
        assert!(!draft_is_published(&draft, "enhanced:native-1", "def"));
        assert!(!draft_is_published(&draft, "enhanced:native-2", "abc"));
    }

    #[test]
    fn rule_definition_round_trips_cleanly() {
        let def =
            state::build_rule_definition("DOMAIN-SUFFIX", "office.example", "DIRECT", false, "top");
        let parsed = state::parse_rule_from_definition(&def).expect("parsed rule");
        assert_eq!(
            parsed,
            (
                "DOMAIN-SUFFIX".into(),
                "office.example".into(),
                "DIRECT".into(),
                false,
                "top".into(),
            )
        );
    }

    #[test]
    fn config_path_distinguishes_keys_and_indices() {
        let segs = state::parse_path_text("proxies[0].name").expect("path");
        assert_eq!(segs, vec![json!("proxies"), json!(0), json!("name")]);
        assert_eq!(state::format_path_json(&json!(segs)), "proxies[0].name");
    }

    #[test]
    fn refresh_ui_snapshot_deduplicates_identical_values() {
        let a = json!({"revision": 42});
        let b = json!({"revision": 42});
        let c = json!({"revision": 43});
        assert!(!snapshot_differs(&a, &b));
        assert!(snapshot_differs(&a, &c));
    }

    #[test]
    fn idle_snapshot_never_polls() {
        // `last_dry_run`/`last_precheck` are settled results, not in-flight
        // state: presenting one must not keep the 80ms timer alive.
        for snap in [
            json!({}),
            json!({"preview": null}),
            json!({"preview": {"status": "ready"}}),
            json!({"preview": {"status": "failed"}}),
            json!({"preview": {"status": "cancelled"}}),
            json!({"last_dry_run": {"ok": true}, "last_precheck": {"results": []}}),
        ] {
            assert_eq!(poll_delay(&snap), None, "{snap}");
            assert!(!should_poll(&snap), "{snap}");
        }
    }

    #[test]
    fn busy_preview_polls_at_80ms() {
        for status in ["running", "cancelling"] {
            let snap = json!({"preview": {"status": status}});
            assert_eq!(
                poll_delay(&snap),
                Some(std::time::Duration::from_millis(80)),
                "{status}"
            );
            assert!(should_poll(&snap), "{status}");
        }
    }

    #[test]
    fn settle_waits_for_the_reply_then_stops_without_a_timer() {
        let before = json!({"revision": 1, "last_event": {"request_id": "r1"}});
        let after = json!({"revision": 1, "last_event": {"request_id": "r2"}});
        let mut settle = PollSettle::new();
        // Re-armed by send with the pre-send snapshot as baseline: the worker
        // has not replied yet, so polling continues.
        settle.kick(&before, 375);
        assert_eq!(
            settle.on_snapshot(&before),
            Some(state::POLL_INTERVAL),
            "reply still in flight"
        );
        // The reply changed the snapshot: settle and leave no timer running.
        assert_eq!(settle.on_snapshot(&after), None);
        assert_eq!(settle.on_snapshot(&after), None);
        // A later send re-arms the same way.
        settle.kick(&after, 375);
        assert_eq!(settle.on_snapshot(&after), Some(state::POLL_INTERVAL));
        assert_eq!(
            settle.on_snapshot(&json!({"revision": 2})),
            None,
            "second reply also settles"
        );
    }

    #[test]
    fn settle_expires_without_a_change_and_stays_stopped() {
        let snap = json!({"revision": 1});
        let mut settle = PollSettle::new();
        settle.kick(&snap, 3);
        assert_eq!(settle.on_snapshot(&snap), Some(state::POLL_INTERVAL));
        assert_eq!(settle.on_snapshot(&snap), Some(state::POLL_INTERVAL));
        assert_eq!(settle.on_snapshot(&snap), Some(state::POLL_INTERVAL));
        // Budget exhausted (e.g. a dropped command): stop instead of spinning.
        assert_eq!(settle.on_snapshot(&snap), None);
        assert_eq!(settle.on_snapshot(&snap), None);
    }

    #[test]
    fn busy_preview_keeps_polling_until_it_settles_then_stops() {
        let idle = json!({"preview": {"status": "ready"}, "revision": 1});
        let running = json!({"preview": {"status": "running"}, "revision": 1});
        let cancelling = json!({"preview": {"status": "cancelling"}, "revision": 1});
        let settled = json!({"preview": {"status": "ready"}, "revision": 2});
        let mut settle = PollSettle::new();
        settle.kick(&idle, 375);
        assert_eq!(settle.on_snapshot(&running), Some(state::POLL_INTERVAL));
        assert_eq!(settle.on_snapshot(&cancelling), Some(state::POLL_INTERVAL));
        assert_eq!(settle.on_snapshot(&settled), None);
        assert_eq!(settle.on_snapshot(&settled), None);
        // Opening the panel while a preview is already running also polls,
        // even without a preceding send.
        let mut fresh = PollSettle::new();
        assert_eq!(fresh.on_snapshot(&running), Some(state::POLL_INTERVAL));
        assert_eq!(fresh.on_snapshot(&idle), None);
    }
}
