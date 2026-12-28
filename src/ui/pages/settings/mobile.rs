//! Mobile two-level Settings UI inspired by Wmimo.
//!
//! Level 1 presents grouped, touch-friendly category rows with inline search.
//! Level 2 opens the focused category sub-page with a sticky back bar (and
//! Android hardware/gesture Back returns to Level 1 via `settings_mobile_detail`).

use super::*;

const ICON_BACK: &str = r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="m15 18-6-6 6-6"/></svg>"#;

struct CategoryItem {
    tab: usize,
    icon: &'static str,
    label: &'static str,
    tint: AdaptiveColor,
}

fn category_row(i: Inputs, item: CategoryItem, show_divider: bool) -> AnyElement {
    let tab = item.tab;
    let row = button()
        .test_id(&format!("mobile-category-{tab}"))
        .w_full()
        .min_h(px(56.))
        .px(px(14.))
        .py(px(10.))
        .flex_row()
        .items_center()
        .gap(px(12.))
        .hover(|st| st.bg(hover_fill()))
        .active(|st| st.opacity(PRESSED_OPACITY))
        .on_press(move || {
            i.settings_tab.set(tab);
            i.settings_mobile_detail.set(true);
        })
        .child(
            view()
                .w(px(34.))
                .h(px(34.))
                .rounded(px(9.))
                .bg(with_alpha(item.tint, 34))
                .items_center()
                .justify_center()
                .child(symbol(item.icon, 18., item.tint)),
        )
        .child(
            text(item.label)
                .flex_1()
                .text_size(px(TEXT_BODY))
                .font_weight(FontWeight::MEDIUM)
                .text_color(ink())
                .number_of_lines(1),
        )
        .child(symbol(ICON_CHEVRON, 16., muted()));

    view()
        .w_full()
        .when(show_divider, |v| {
            v.border_b_1().border_color(with_alpha(edge(), 180))
        })
        .child(row)
        .into_element()
}

fn category_group(i: Inputs, items: Vec<CategoryItem>) -> AnyElement {
    let len = items.len();
    let mut inner = view().w_full();
    for (idx, item) in items.into_iter().enumerate() {
        inner = inner.child(category_row(i, item, idx + 1 < len));
    }
    view()
        .w_full()
        .rounded(px(CARD_RADIUS))
        .bg(surface())
        .border_1()
        .border_color(edge())
        .overflow_hidden()
        .child(inner)
        .into_element()
}

pub(super) fn settings_mobile(
    i: Inputs,
    rev: Signal<u64>,
    selected: Signal<Option<Tab>>,
) -> AnyElement {
    let scroll_ref = element_ref();
    effect(move || {
        let _ = i.settings_mobile_detail.get();
        let _ = i.settings_tab.get();
        scroll_ref.scroll_to_offset(px(0.), false);
    });

    let save_banner = move || {
        dynamic(move || {
            if !i.save_failed.get() {
                return view().into_element();
            }
            view()
                .px_3()
                .py(px(10.))
                .rounded(px(CONTROL_RADIUS))
                .bg(with_alpha(danger_color(), 24))
                .border_1()
                .border_color(danger_color())
                .child(text(t().shell.save_failed).text_color(danger_color()))
                .into_element()
        })
    };

    dynamic(move || {
        let _ = i.locale_rev.get();
        let query = i.settings_query.get();
        let trimmed = query.trim().to_lowercase();
        let detail_open = i.settings_mobile_detail.get();
        let active_tab = i.settings_tab.get();
        let labels = tab_labels();
        let current_label = labels.get(active_tab).copied().unwrap_or(labels[0]);

        if detail_open && trimmed.is_empty() {
            let back_bar = view()
                .w_full()
                .px_3()
                .py(px(8.))
                .bg(rail())
                .border_b_1()
                .border_color(edge())
                .flex_row()
                .items_center()
                .gap(px(8.))
                .child(
                    button()
                        .test_id("mobile-category-back")
                        .min_h(px(38.))
                        .px(px(10.))
                        .rounded(px(CONTROL_RADIUS))
                        .bg(surface_alt())
                        .border_1()
                        .border_color(edge())
                        .flex_row()
                        .items_center()
                        .gap(px(4.))
                        .active(|st| st.opacity(PRESSED_OPACITY).scale(PRESSED_SCALE))
                        .on_press(move || i.settings_mobile_detail.set(false))
                        .child(symbol(ICON_BACK, 16., ink()))
                        .child(
                            text(t().pages.settings)
                                .text_size(px(TEXT_SMALL))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(ink()),
                        ),
                )
                .child(
                    text(current_label)
                        .flex_1()
                        .text_size(px(TEXT_TITLE))
                        .font_weight(weight_semibold())
                        .text_color(ink())
                        .number_of_lines(1),
                );

            return view()
                .flex_1()
                .w_full()
                .child(back_bar)
                .child(
                    scroll()
                        .element_ref(&scroll_ref)
                        .test_id("settings-scroll")
                        .flex_1()
                        .scrollbar(false)
                        .child(
                            view()
                                .w_full()
                                .px_3()
                                .pt_3()
                                .pb(move || px(crate::ui::mobile_nav::dock_space()))
                                .gap_3()
                                .child(save_banner())
                                .child(tab_page(i, active_tab, true, selected)),
                        ),
                )
                .into_element();
        }

        let search_bar = view()
            .w_full()
            .flex_row()
            .items_center()
            .gap_2()
            .child(
                view()
                    .flex_1()
                    .child(field(i.settings_query, t().shell.search_settings)),
            )
            .when(!trimmed.is_empty(), |v| {
                v.child(icon_button(
                    ICON_CLOSE,
                    38.,
                    16.,
                    true,
                    false,
                    false,
                    t().common.close,
                    move || {
                        i.settings_query.set(String::new());
                        i.settings_search_open.set(false);
                    },
                ))
            });

        let body: AnyElement = if !trimmed.is_empty() {
            search_rows(i, &trimmed, true, clashlite::IS_RELEASE).into_element()
        } else {
            let group_core = category_group(
                i,
                vec![
                    CategoryItem {
                        tab: 0,
                        icon: ICON_APPEARANCE,
                        label: labels[0],
                        tint: accent(),
                    },
                    CategoryItem {
                        tab: 1,
                        icon: ICON_GLOBE,
                        label: labels[1],
                        tint: mint(),
                    },
                ],
            );
            let group_security = category_group(
                i,
                vec![
                    CategoryItem {
                        tab: 2,
                        icon: ICON_SHIELD,
                        label: labels[2],
                        tint: tone(0x818cf8, 0x4f46e5),
                    },
                    CategoryItem {
                        tab: 3,
                        icon: ICON_FOLDER,
                        label: labels[3],
                        tint: tone(0xfbbf24, 0xd97706),
                    },
                ],
            );
            let group_other = category_group(
                i,
                vec![
                    CategoryItem {
                        tab: 4,
                        icon: ICON_CODE,
                        label: labels[4],
                        tint: tone(0x94a3b8, 0x475569),
                    },
                    CategoryItem {
                        tab: 5,
                        icon: ICON_INFO,
                        label: labels[5],
                        tint: muted(),
                    },
                ],
            );
            view()
                .w_full()
                .gap(px(12.))
                .child(group_core)
                .child(group_security)
                .child(group_other)
                .child(
                    view().w_full().items_center().pt(px(8.)).child(
                        text(format!("Clash Lite v{}", env!("CARGO_PKG_VERSION")))
                            .text_size(px(TEXT_CAPTION))
                            .text_color(muted()),
                    ),
                )
                .into_element()
        };

        scroll()
            .element_ref(&scroll_ref)
            .test_id("settings-scroll")
            .flex_1()
            .scrollbar(false)
            .child(
                view()
                    .w_full()
                    .px_3()
                    .pt_3()
                    .pb(move || px(crate::ui::mobile_nav::dock_space()))
                    .gap(px(12.))
                    .child(save_banner())
                    .child(update_banners(rev))
                    .child(search_bar)
                    .child(body),
            )
            .into_element()
    })
    .into_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[component]
    fn CategoryPreview() -> impl IntoElement {
        let i = Inputs::new();
        let page = signal(Page::Settings);
        let sections = [signal(None), signal(None)];
        crate::ui::mobile_nav::listen_back(page, i, signal(false), signal(false), sections);
        view().size_full().child(dynamic(move || {
            if page.get() == Page::Home {
                return text("home-after-settings").into_element();
            }
            settings_mobile(i, signal(0), sections[1]).into_element()
        }))
    }

    #[test]
    fn mobile_category_rows_and_back_fit_narrow_screen() {
        let _guard = crate::ui::tests::preview_session();
        let config = nsh_engine::EngineConfig {
            ui_sets: vec![widget_registry()],
            ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<CategoryPreview>())
        };
        let mut app = nsh_testing::Headless::start(config).unwrap();
        app.set_viewport(nsh_core::Size::new(px(320.), px(800.)))
            .unwrap();
        app.set_environment("Android back", |env| {
            env.os = nsh_core::platform::Os::Android
        })
        .unwrap();
        use nsh_core::platform::ColorScheme;
        for scheme in [ColorScheme::Light, ColorScheme::Dark] {
            app.set_environment("settings scheme", |env| env.color_scheme = scheme)
                .unwrap();
            app.wait_for("id:mobile-category-5").unwrap();
            let mut bottom = 0.;
            for tab in 0..6 {
                let id = format!("id:mobile-category-{tab}");
                let rect = app.screen().layout(&id).unwrap().unwrap().bounds;
                assert!(rect.origin.x.0 >= 8. && rect.origin.x.0 + rect.size.width.0 <= 312.);
                assert!(rect.origin.y.0 >= bottom - 1. && rect.size.height.0 >= 48.);
                bottom = rect.origin.y.0 + rect.size.height.0;
            }
            assert!(bottom <= 714.);
            app.press("id:mobile-category-0").unwrap();
            app.wait_for("id:mobile-category-back").unwrap();
            app.press("id:mobile-category-back").unwrap();
            app.wait_for("id:mobile-category-5").unwrap();
            app.press("id:mobile-category-0").unwrap();
            app.wait_for("id:mobile-category-back").unwrap();
            app.back().unwrap();
            app.wait_for("id:mobile-category-5").unwrap();
        }
        app.back().unwrap();
        app.wait_for("home-after-settings").unwrap();
    }

    #[component]
    fn SearchPreview() -> impl IntoElement {
        let i = Inputs::new();
        let term = t().update.auto_check.to_lowercase();
        view()
            .size_full()
            .child(
                view()
                    .test_id("mobile-dev")
                    .child(search_rows(i, &term, true, false)),
            )
            .child(
                view()
                    .test_id("mobile-release")
                    .child(search_rows(i, &term, true, true)),
            )
    }

    #[test]
    fn mobile_search_matches_build_and_stacks_the_path() {
        let _guard = crate::ui::tests::preview_session();
        let config = nsh_engine::EngineConfig {
            ui_sets: vec![widget_registry()],
            ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<SearchPreview>())
        };
        let mut app = nsh_testing::Headless::start(config).unwrap();
        app.set_viewport(nsh_core::Size::new(px(320.), px(640.)))
            .unwrap();
        app.wait_for("id:mobile-release >> id:settings-hit-1")
            .unwrap();
        assert_eq!(
            app.screen()
                .count("id:mobile-dev >> id:settings-hit-1")
                .unwrap(),
            0
        );
        let row = app
            .screen()
            .layout("id:mobile-release >> id:settings-hit-1")
            .unwrap()
            .unwrap()
            .bounds;
        assert!(row.origin.x.0 >= 0. && row.origin.x.0 + row.size.width.0 <= 321.);
        assert!(row.size.height.0 >= 56.);
    }
    #[test]
    fn mobile_search_only_exposes_available_controls() {
        let _guard = crate::ui::tests::preview_session();
        let s = &t().settings;
        for label in [s.startup.default_open, s.android_vpn.boot_remind] {
            let hits = search_entries(true, false)
                .filter(|row| row.label == label)
                .map(|row| (row.tab, row.section))
                .collect::<Vec<_>>();
            assert_eq!(hits, [(0, s.startup.title)]);
        }
        let list: Vec<_> = search_entries(true, false).map(|row| row.label).collect();
        for hidden in [
            s.startup.window_display,
            s.system.login,
            s.system.startup_proxy,
            s.basic.shortcuts,
            s.network.bypass,
            s.network.allow_lan,
            t().tray.data_folder,
            t().update.auto_check,
        ] {
            assert!(!list.contains(&hidden), "{hidden}");
        }
        for shown in [
            s.startup.default_open,
            s.android_vpn.boot_remind,
            s.android_vpn.per_app,
            s.android_vpn.battery,
            s.android_vpn.mtu,
            s.minimal_home,
            t().shell.edit_cards,
            t().logs.export_title,
            s.network.port,
        ] {
            assert!(list.contains(&shown), "{shown}");
        }
    }
}
