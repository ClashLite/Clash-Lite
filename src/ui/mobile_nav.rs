//! Floating Android dock and the four secondary destinations.
use super::*;

const PRIMARY_TABS: [Page; 4] = [Page::Home, Page::Proxy, Page::Files, Page::Rules];
const MORE_PAGES: [Page; 4] = [Page::Links, Page::Test, Page::Logs, Page::Settings];

pub(super) fn vpn_action(
    active: bool,
    busy: bool,
    has_err: bool,
    empty: bool,
    press: impl Fn() + 'static,
) -> impl IntoElement {
    let dot_color = if active {
        mint()
    } else if has_err {
        danger_color()
    } else {
        accent()
    };
    let pill_bg = if active {
        with_alpha(mint(), 28)
    } else if has_err {
        with_alpha(danger_color(), 24)
    } else {
        surface_alt()
    };
    let pill_border = if active {
        with_alpha(mint(), 84)
    } else if has_err {
        with_alpha(danger_color(), 80)
    } else {
        edge()
    };
    let label = if busy {
        t().settings.android_vpn.connecting
    } else if active {
        t().settings.android_vpn.disconnect
    } else if empty {
        t().common.import_subscription
    } else {
        t().settings.android_vpn.connect
    };
    button()
        .test_id("mobile-vpn-action")
        .accessibility_label(label)
        .disabled(busy)
        .min_h(px(40.))
        .px(px(12.))
        .rounded_full()
        .bg(pill_bg)
        .border_1()
        .border_color(pill_border)
        .flex_row()
        .items_center()
        .gap(px(6.))
        .active(|st| st.opacity(PRESSED_OPACITY).scale(PRESSED_SCALE))
        .on_press(press)
        .child(symbol(pages::settings::ICON_STARTUP, 16., dot_color))
        .child(
            text(label)
                .number_of_lines(1)
                .text_size(px(TEXT_CAPTION))
                .font_weight(FontWeight::MEDIUM)
                .text_color(if active { mint() } else { ink() }),
        )
}
pub(super) fn listen_back(
    page: Signal<Page>,
    inputs: Inputs,
    more_open: Signal<bool>,
    picker: Signal<bool>,
    sections: [Signal<Option<features::Tab>>; 2],
) {
    on_back_press(move || {
        let status = session::status();
        if status.update_prompt || status.update_confirm {
            session::send(Message::Update(clashlite::updater::Action::Dismiss));
            return true;
        }
        if more_open.get_untracked() {
            more_open.set(false);
            return true;
        }
        if picker.get_untracked() {
            picker.set(false);
            return true;
        }
        if inputs.dashboard.get_untracked().is_some() {
            inputs.dashboard.set(None);
            return true;
        }
        if inputs.accent_dialog.get_untracked() {
            inputs.accent_dialog.set(false);
            return true;
        }
        if page.get_untracked() == Page::Settings {
            if inputs.generated_config.get_untracked().is_some() {
                inputs.generated_config.set(None);
                return true;
            }
            for prompt in [
                inputs.confirm_reset,
                inputs.confirm_fail_open,
                #[cfg(unix)]
                inputs.vault_off,
            ] {
                if prompt.get_untracked() {
                    prompt.set(false);
                    return true;
                }
            }
            if features::back(sections[1]) {
                return true;
            }
        }
        if inputs.settings_search_open.get_untracked() && page.get_untracked() == Page::Settings {
            inputs.settings_search_open.set(false);
            inputs.settings_query.set(String::new());
            return true;
        }
        if page.get_untracked() == Page::Links {
            if inputs.links_close_confirm.get_untracked() {
                inputs.links_close_confirm.set(false);
                return true;
            }
            if inputs.flow_detail.get_untracked().is_some() {
                inputs.flow_detail.set(None);
                return true;
            }
        }
        if page.get_untracked() == Page::Rules && inputs.route_open.get_untracked() {
            inputs.route_open.set(false);
            return true;
        }
        if page.get_untracked() == Page::Test && inputs.confirm_repair.get_untracked() {
            inputs.confirm_repair.set(false);
            return true;
        }
        if page.get_untracked() == Page::Logs && inputs.log_expanded.get_untracked().is_some() {
            inputs.log_expanded.set(None);
            return true;
        }
        if page.get_untracked() == Page::Home && inputs.traffic_history.get_untracked() {
            inputs.traffic_history.set(false);
            return true;
        }
        if page.get_untracked() == Page::Files
            && (features::back(sections[0]) || inputs.files.back())
        {
            return true;
        }
        if page.get_untracked() == Page::Proxy && inputs.node_detail.get_untracked().is_some() {
            inputs.node_detail.set(None);
            return true;
        }
        if page.get_untracked() == Page::Proxy && inputs.proxy_modal.get_untracked().is_some() {
            inputs.proxy_modal.set(None);
            return true;
        }
        if page.get_untracked() == Page::Settings {
            if !inputs.settings_query.get_untracked().is_empty() {
                inputs.settings_query.set(String::new());
                inputs.settings_search_open.set(false);
                return true;
            }
            if inputs.settings_mobile_detail.get_untracked() {
                inputs.settings_mobile_detail.set(false);
                return true;
            }
        }
        if page.get_untracked() == Page::Proxy && inputs.proxy_search_open.get_untracked() {
            inputs.proxy_search_open.set(false);
            let group = inputs.selected_group.get_untracked();
            let mut queries = inputs.group_queries.get_untracked();
            queries.remove(&group);
            inputs.group_queries.set(queries);
            return true;
        }
        if page.get_untracked() != Page::Home {
            navigate(page, Page::Home);
            return true;
        }
        // On Home, yield to Android so the activity moves to background while
        // the foreground VPN service continues running.
        false
    });
}

pub(super) fn minimal_page(page: Page, enabled: bool) -> bool {
    enabled && page == Page::Home
}

#[test]
fn minimal_layout_is_limited_to_the_home_tab() {
    for page in PRIMARY_TABS.into_iter().chain(MORE_PAGES) {
        assert!(!minimal_page(page, false));
        assert_eq!(minimal_page(page, true), page == Page::Home);
    }
}

pub(super) fn dock_space() -> f32 {
    safe_area().bottom.0 + 86.
}

const ICON_MORE_TAB: &str = r#"<svg viewBox="0 0 24 24" fill="currentColor"><circle cx="5" cy="12" r="2"/><circle cx="12" cy="12" r="2"/><circle cx="19" cy="12" r="2"/></svg>"#;

pub(super) fn page_label(id: Page) -> &'static str {
    let p = &t().pages;
    match id {
        Page::Home => p.home,
        Page::Proxy => p.proxy,
        Page::Files => p.files,
        Page::Links => p.links,
        Page::Rules => p.rules,
        Page::Logs => p.logs,
        Page::Test => p.test,
        Page::Settings => p.settings,
    }
}

pub(super) fn navigation(
    inputs: Inputs,
    page: Signal<Page>,
    more_open: Signal<bool>,
    shell_width: Signal<f32>,
    reset_settings: impl Fn() + Copy + 'static,
) -> (AnyElement, AnyElement, AnyElement) {
    let more_scrim = dynamic(move || {
        if !more_open.get() {
            return view().into_element();
        }
        button()
            .absolute()
            .inset_0()
            .bg(with_alpha(tone(0x000000, 0x000000), 96))
            .on_press(move || more_open.set(false))
            .into_element()
    });

    let more_sheet = dynamic(move || {
        let _ = inputs.locale_rev.get();
        if !more_open.get() {
            return view().into_element();
        }
        let mut grid = view()
            .flex_row()
            .flex_wrap()
            .gap(px(10.))
            .px_4()
            .pt_3()
            .pb_4();
        for target in MORE_PAGES {
            let selected = page.get() == target;
            grid = grid.child(
                button()
                    .test_id(&format!("mobile-more-{target:?}"))
                    .min_w(px(110.))
                    .min_h(px(64.))
                    .flex_1()
                    .px_3()
                    .py_2()
                    .rounded(px(SUBCARD_RADIUS))
                    .bg(if selected {
                        selected_fill()
                    } else {
                        surface_alt()
                    })
                    .border_1()
                    .border_color(if selected { accent() } else { edge() })
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(6.))
                    .active(|st| st.opacity(PRESSED_OPACITY).scale(PRESSED_SCALE))
                    .on_press(move || {
                        more_open.set(false);
                        if target == Page::Settings {
                            inputs.settings_mobile_detail.set(false);
                            inputs.settings_tab.set(0);
                            reset_settings();
                            inputs.settings_search_open.set(false);
                            inputs.settings_query.set(String::new());
                        }
                        navigate(page, target);
                    })
                    .child(
                        view()
                            .text_color(if selected { accent() } else { muted() })
                            .child(glyph(target)),
                    )
                    .child(
                        text(page_label(target))
                            .text_size(px(TEXT_CAPTION))
                            .font_weight(if selected {
                                FontWeight::MEDIUM
                            } else {
                                FontWeight::NORMAL
                            })
                            .text_color(if selected { accent() } else { ink() })
                            .number_of_lines(1),
                    ),
            );
        }
        view()
            .absolute()
            .bottom(px(0.))
            .w_full()
            .bg(surface())
            .border_t_1()
            .border_color(edge())
            .rounded_tl(px(CARD_RADIUS))
            .rounded_tr(px(CARD_RADIUS))
            .child(
                view().w_full().items_center().pt(px(8.)).child(
                    view()
                        .w(px(36.))
                        .h(px(4.))
                        .rounded_full()
                        .bg(with_alpha(muted(), 90)),
                ),
            )
            .pb(move || px(dock_space()))
            .child(grid)
            .into_element()
    });

    // Keep the touch target mounted during a drag. Only the indicator follows the finger.
    let drag = signal(None::<f32>);
    let bottom_bar = dynamic(move || {
        let _ = inputs.locale_rev.get();
        let select = move |index: usize| {
            if let Some(&target) = PRIMARY_TABS.get(index) {
                more_open.set(false);
                navigate(page, target);
            } else {
                more_open.set(!more_open.get_untracked());
            }
        };
        let selected = move || {
            if more_open.get() {
                return PRIMARY_TABS.len();
            }
            PRIMARY_TABS
                .iter()
                .position(|id| *id == page.get())
                .unwrap_or(PRIMARY_TABS.len())
        };
        let width = (shell_width.get() - 32.).clamp(12., 360.);
        let slot = (width - 12.) / (PRIMARY_TABS.len() + 1) as f32;
        let position = move |e: &ResponderEvent| {
            (e.location.x.0 / slot.max(1.) - 0.5).clamp(0., PRIMARY_TABS.len() as f32)
        };
        let pill = dynamic(move || {
            let finger = drag.get();
            let pill_w = (slot - 10.).clamp(32., 50.);
            let x = finger.unwrap_or_else(|| selected() as f32) * slot + (slot - pill_w) * 0.5;
            view()
                .key("mobile-dock-pill")
                .absolute()
                .left(px(0.))
                .top(px(5.))
                .w(px(pill_w))
                .h(px(40.))
                .rounded_full()
                .bg(with_alpha(accent(), 34))
                .pointer_events(PointerEvents::None)
                .transition()
                .ease_spring(pill_spring())
                .translate_x(px(x))
        });
        let mut track = view()
            .flex_row()
            .w_full()
            .h(px(50.))
            .claim_touches(TouchClaim::on_pan(PanActivation::horizontal(px(6.), px(8.))).capture())
            .keep_touches(true)
            .on_responder_grant(move |e: &ResponderEvent| drag.set(Some(position(e))))
            .on_responder_move(move |e: &ResponderEvent| drag.set(Some(position(e))))
            .on_responder_release(move |e: &ResponderEvent| {
                drag.set(None);
                select(position(e).round() as usize);
            })
            .on_responder_terminate(move |_: &ResponderEvent| drag.set(None))
            .child(pill);
        for index in 0..=PRIMARY_TABS.len() {
            let target = PRIMARY_TABS.get(index).copied();
            track = track.child(
                button()
                    .test_id(&format!("mobile-tab-{index}"))
                    .w(px(slot))
                    .h(px(50.))
                    .hover(|st| st.opacity(0.78))
                    .rounded_full()
                    .items_center()
                    .justify_center()
                    .accessibility_label(move || {
                        let _ = inputs.locale_rev.get();
                        Some(SharedString::from(
                            target.map(page_label).unwrap_or(t().tray.more),
                        ))
                    })
                    .active(|st| st.opacity(PRESSED_OPACITY).scale(PRESSED_SCALE))
                    .on_press(move || select(index))
                    .child(dynamic(move || {
                        let active = drag
                            .get()
                            .map_or_else(|| selected() == index, |x| x.round() as usize == index);
                        let color = if active { accent() } else { muted() };
                        match target {
                            Some(id) => view()
                                .text_color(color)
                                .scale(24. / 18.)
                                .child(glyph(id))
                                .into_element(),
                            None => symbol(ICON_MORE_TAB, 24., color).into_element(),
                        }
                    })),
            );
        }
        view()
            .absolute()
            .bottom(move || px(safe_area().bottom.0 + 12.))
            .left(px((shell_width.get() - width) / 2.))
            .w(px(width))
            .h(px(62.))
            .p(px(5.))
            .rounded_full()
            .shadow_md()
            .backdrop_blur(px(15.))
            .bg(with_alpha(surface(), 224))
            .border_1()
            .border_color(with_alpha(accent(), 40))
            .child(track)
            .into_element()
    });

    (
        more_scrim.into_element(),
        more_sheet.into_element(),
        bottom_bar.into_element(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mobile_back_in_real_extension_modal_keeps_edit_until_confirmed() {
        #[component]
        fn ExtensionPreview() -> impl IntoElement {
            let i = Inputs::new();
            let page = signal(Page::Files);
            let section = signal(Some(features::Tab::Enhance));
            listen_back(
                page,
                i,
                signal(false),
                signal(false),
                [section, signal(None)],
            );
            features::section(Page::Files, i, section, move || {
                dynamic(move || text(format!("destination-{:?}", page.get()))).into_element()
            })
        }
        let _guard = crate::ui::tests::preview_session();
        let config = nsh_engine::EngineConfig {
            ui_sets: vec![widget_registry()],
            ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<ExtensionPreview>())
        };
        let mut app = nsh_testing::Headless::start(config).unwrap();
        app.set_environment("Android back", |env| {
            env.os = nsh_core::platform::Os::Android
        })
        .unwrap();
        app.set_viewport(nsh_core::Size::new(px(393.), px(851.)))
            .unwrap();
        app.wait_for("id:enhance-empty-card-0").unwrap();
        app.press("id:enhance-empty-card-0").unwrap();
        app.wait_for("id:enhance-name-input").unwrap();
        app.type_text("id:enhance-name-input", "pending").unwrap();
        app.back().unwrap();
        app.wait_for("id:enhance-discard-confirm").unwrap();
        app.back().unwrap();
        app.wait_for_gone(
            "id:enhance-discard-confirm",
            std::time::Duration::from_secs(1),
        )
        .unwrap();
        app.wait_for("id:enhance-name-input").unwrap();
        app.back().unwrap();
        app.press("id:enhance-discard-confirm").unwrap();
        app.wait_for("id:enhance-list-view").unwrap();
        app.back().unwrap();
        app.wait_for_gone("id:enhance-v4-panel", std::time::Duration::from_secs(1))
            .unwrap();
        app.wait_for("destination-Files").unwrap();
        app.back().unwrap();
        app.wait_for("destination-Home").unwrap();
    }

    #[component]
    fn VpnActionPreview() -> impl IntoElement {
        let active = signal(false);
        view()
            .size_full()
            .flex_row()
            .items_center()
            .justify_between()
            .child(text(t().pages.proxy))
            .child(dynamic(move || {
                vpn_action(active.get(), false, false, false, move || {
                    active.set(!active.get_untracked())
                })
            }))
    }

    #[test]
    fn mobile_vpn_action_shows_the_next_action_and_accepts_taps() {
        let _guard = crate::ui::tests::preview_session();
        let config = nsh_engine::EngineConfig {
            ui_sets: vec![widget_registry()],
            ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<VpnActionPreview>())
        };
        let mut app = nsh_testing::Headless::start(config).unwrap();
        for width in [320., 393.] {
            app.set_viewport(nsh_core::Size::new(px(width), px(720.)))
                .unwrap();
            let strings = &t().settings.android_vpn;
            for label in [strings.connect, strings.disconnect] {
                app.wait_for(label).unwrap();
                let bounds = app
                    .screen()
                    .layout("id:mobile-vpn-action")
                    .unwrap()
                    .unwrap()
                    .bounds;
                assert!(bounds.size.height.0 >= 40.);
                assert!(bounds.origin.x.0 + bounds.size.width.0 <= width + 1.);
                app.press("id:mobile-vpn-action").unwrap();
            }
        }
    }

    #[component]
    fn MobileNavigationPreview() -> impl IntoElement {
        let i = Inputs::new();
        let page = signal(Page::Home);
        let more = signal(false);
        let width = signal(360.);
        i.settings_mobile_detail.set(true);
        i.settings_query.set("old search".into());
        let (scrim, sheet, bar) = navigation(i, page, more, width, || {});
        view()
            .size_full()
            .on_layout(move |e: &nsh_core::Bounds<nsh_core::Points>| {
                if e.size.width.0 != width.get_untracked() {
                    width.set(e.size.width.0)
                }
            })
            .child(dynamic(move || {
                let stale = i.settings_mobile_detail.get() || !i.settings_query.get().is_empty();
                text(format!("{:?}-{stale}", page.get()))
            }))
            .child(scrim)
            .child(sheet)
            .child(bar)
    }

    #[test]
    fn mobile_dock_and_more_keep_hit_targets_and_reset_settings() {
        let _guard = crate::ui::tests::preview_session();
        let config = nsh_engine::EngineConfig {
            ui_sets: vec![widget_registry()],
            ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<MobileNavigationPreview>())
        };
        let mut app = nsh_testing::Headless::start(config).unwrap();
        for width in [320., 393., 800.] {
            app.set_viewport(nsh_core::Size::new(px(width), px(720.)))
                .unwrap();
            app.wait_for("id:mobile-tab-4").unwrap();
            let mut right = 0.;
            for index in 0..5 {
                let id = format!("id:mobile-tab-{index}");
                let rect = app.screen().layout(&id).unwrap().unwrap().bounds;
                assert!(rect.size.width.0 >= 48. && rect.size.height.0 >= 48.);
                assert!(rect.origin.x.0 >= right - 1.);
                right = rect.origin.x.0 + rect.size.width.0;
                assert!(right <= width && rect.origin.y.0 > 630.);
                app.press(&id).unwrap();
            }
            app.wait_for("id:mobile-more-Settings").unwrap();
            for page in MORE_PAGES {
                let id = format!("id:mobile-more-{page:?}");
                let rect = app.screen().layout(&id).unwrap().unwrap().bounds;
                assert!(rect.origin.x.0 >= 0. && rect.origin.x.0 + rect.size.width.0 <= width + 1.);
                assert!(rect.origin.y.0 + rect.size.height.0 <= 634.);
            }
            app.press("id:mobile-more-Settings").unwrap();
            app.wait_for("Settings-false").unwrap();
        }
    }
}

#[cfg(all(test, not(target_os = "android")))]
#[path = "mobile_home.rs"]
mod home_preview;

#[cfg(all(test, not(target_os = "android")))]
fn toggle_android_vpn(_: Inputs) {
    panic!("headless navigation must not request a VPN")
}

#[cfg(all(test, not(target_os = "android")))]
mod home_tests {
    use super::*;

    #[component]
    fn MinimalPreview() -> impl IntoElement {
        let mut i = Inputs::new();
        i.ip.fetch = |_| Err("fixture".into());
        i.mobile_width.set(360.);
        let page = signal(Page::Home);
        view().size_full().child(home_preview::home_view(
            page,
            i,
            signal(false),
            signal(String::new()),
        ))
    }

    #[test]
    fn mobile_home_opens_the_first_node_above_the_trigger() {
        let _guard = crate::ui::tests::preview_session();
        crate::ui::tests::install_demo_session();
        let prior = session::status();
        let old_groups = session::groups();
        session::note_status(clashlite::service::Status {
            yaml: "qa.yaml".into(),
            phase: Phase::Running,
            available: true,
            ..Default::default()
        });
        let names: Vec<_> = (0..120).map(|n| format!("Choice-{n:03}")).collect();
        session::note_groups(Ok(clashlite::proxy::Snapshot {
            groups: vec![clashlite::proxy::Group {
                name: "Proxy".into(),
                kind: "Selector".into(),
                now: names[119].clone(),
                members: names,
                ..Default::default()
            }],
            ..Default::default()
        }));
        let config = nsh_engine::EngineConfig {
            ui_sets: vec![widget_registry()],
            ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<MinimalPreview>())
        };
        let mut app = nsh_testing::Headless::start(config).unwrap();
        app.set_viewport(nsh_core::Size::new(px(360.), px(840.)))
            .unwrap();
        app.wait_for("Choice-119").unwrap();
        assert!(!app.shows("Choice-000"));
        app.press("Choice-119").unwrap();
        app.wait_for("Choice-000").unwrap();
        let top = app.screen().layout("Choice-000").unwrap().unwrap().bounds;
        let trigger = app.screen().layout("Choice-119").unwrap().unwrap().bounds;
        assert!(top.origin.y.0 > 0. && top.origin.y.0 + top.size.height.0 < trigger.origin.y.0);
        assert!(trigger.origin.y.0 + trigger.size.height.0 < 840. - 86.);
        app.press("Choice-119").unwrap();
        app.wait_for_gone("Choice-000", std::time::Duration::from_secs(2))
            .unwrap();
        session::note_status((*prior).clone());
        session::note_groups(Ok(old_groups.as_deref().cloned().unwrap_or_default()));
    }
}
