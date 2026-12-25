use super::*;
use crate::ui::features::Tab;

mod network;
mod system;

const SETTINGS_MAX_W: f32 = 750.;
const LEFT_COL_W: f32 = 156.;

const ICON_SEARCH: &str = r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><circle cx="11" cy="11" r="7"/><path d="m20 20-3.5-3.5"/></svg>"#;
const ICON_CLOSE: &str = r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M18 6 6 18M6 6l12 12"/></svg>"#;
const ICON_CHEVRON: &str = r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="m9 6 6 6-6 6"/></svg>"#;

pub(super) const ICON_APPEARANCE: &str = r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linejoin="round" stroke-linecap="round"><path d="M2 7l10-5 10 5-10 5zM2 12l10 5 10-5M2 17l10 5 10-5"/></svg>"#;
pub(super) const ICON_STARTUP: &str = r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><path d="M18.36 6.64a9 9 0 1 1-12.73 0"/><line x1="12" y1="2" x2="12" y2="12"/></svg>"#;
pub(super) const ICON_KEYBOARD: &str = r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M4 5h16q2 0 2 2v10q0 2-2 2H4q-2 0-2-2V7q0-2 2-2ZM6 9h.2M10 9h.2M14 9h.2M18 9h.2M6 12h.2M10 12h.2M14 12h.2M18 12h.2M8 15h8"/></svg>"#;
pub(super) const ICON_GLOBE: &str = r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linejoin="round" stroke-linecap="round"><circle cx="12" cy="12" r="10"/><path d="M2 12h20M12 2a15.3 15.3 0 0 1 4 10 15.3 15.3 0 0 1-4 10 15.3 15.3 0 0 1-4-10 15.3 15.3 0 0 1 4-10Z"/></svg>"#;
pub(super) const ICON_LINK: &str = r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><path d="M10 6H8a6 6 0 1 0 0 12h2M14 6h2a6 6 0 1 1 0 12h-2"/><path d="M8 12h8"/></svg>"#;
pub(super) const ICON_SHIELD: &str = r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M12 2 3.5 5v6q0 7 8.5 11 8.5-4 8.5-11V5Z"/></svg>"#;
pub(super) const ICON_DNS: &str = r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><path d="M2.75 6.5a2.75 2.75 0 1 0 5.5 0 2.75 2.75 0 1 0-5.5 0M2.75 17.5a2.75 2.75 0 1 0 5.5 0 2.75 2.75 0 1 0-5.5 0"/><path d="M13.5 6.5h7.75M13.5 17.5h7.75"/></svg>"#;
pub(super) const ICON_BACKUP: &str = r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M12 4v11"/><path d="M7.5 11.5 12 16l4.5-4.5"/><path d="M4 17v2a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-2"/></svg>"#;
pub(super) const ICON_FOLDER: &str = r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M2 7q0-3 3-3h5l2 3h7q3 0 3 3v7q0 3-3 3H5q-3 0-3-3ZM2 10h20"/></svg>"#;
pub(super) const ICON_ACTIVITY: &str = r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><path d="M2.5 12H6q1 0 1.4-1l2-5q.75-1.8 1.35.1l3 11.8q.6 1.9 1.35.1l2-5q.4-1 1.4-1h3"/></svg>"#;
pub(super) const ICON_CODE: &str = r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="m8 6-6 6 6 6m8-12 6 6-6 6"/></svg>"#;
pub(super) const ICON_REFRESH: &str = r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M3 11a9 9 0 0 1 16-5L21 8M21 3v5h-5M21 13a9 9 0 0 1-16 5l-2-2M3 21v-5h5"/></svg>"#;
pub(super) const ICON_INFO: &str = r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M22 12a10 10 0 1 1-20 0 10 10 0 1 1 20 0M12 11v5M12 7v.5"/></svg>"#;
pub(super) const ICON_ARROW_UP_RIGHT: &str = r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><path d="M7 17 17 7M9 7h8v8"/></svg>"#;

pub(in crate::ui) fn settings(
    i: Inputs,
    rev: Signal<u64>,
    selected: Signal<Option<Tab>>,
) -> impl IntoElement {
    let stacked = signal(false);
    view()
        .w_full()
        .items_center()
        .on_layout(move |frame: &nsh_core::Bounds<nsh_core::Points>| {
            let next = frame.size.width.0 > 0. && frame.size.width.0 < 520.;
            if next != stacked.get_untracked() {
                stacked.set(next);
            }
        })
        .child(
            view()
                .w_full()
                .max_w(px(SETTINGS_MAX_W))
                .child(settings_header(i))
                .child(failure_and_update_banners(rev))
                .child(dynamic(move || {
                    let _ = i.locale_rev.get();
                    let query = i.settings_query.get();
                    let trimmed = query.trim().to_lowercase();
                    if !trimmed.is_empty() {
                        return search_results_view(i, &trimmed).into_element();
                    }
                    let tab = i.settings_tab.get();
                    let narrow = stacked.get();
                    tab_page(i, tab, narrow, selected)
                })),
        )
}

fn tab_labels() -> [&'static str; 6] {
    let st = &t().settings;
    [
        st.tab_general,
        st.tab_network,
        st.tab_security,
        st.tab_data,
        st.tab_advanced,
        st.tab_about,
    ]
}

fn settings_header(i: Inputs) -> impl IntoElement {
    dynamic(move || {
        let _ = i.locale_rev.get();
        let active_tab = i.settings_tab.get();
        let searching = i.settings_search_open.get() || !i.settings_query.get().is_empty();
        let labels = tab_labels();
        let search_btn_bg = tone(0x2e3034, 0xf0f1f3);
        let search_hover_bg = selected_fill();

        view()
            .flex_row()
            .items_center()
            .gap_3()
            .pt_3()
            .pb_4()
            .min_h(px(64.))
            .child(
                text(t().pages.settings)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(21.))
                    .text_color(ink())
                    .number_of_lines(1),
            )
            .when(!searching, |row| {
                row.child(
                    view()
                        .flex_1()
                        .min_w(px(0.))
                        .items_center()
                        .child(sliding_segmented(
                            "settings-tabs",
                            labels
                                .into_iter()
                                .enumerate()
                                .map(|(idx, label)| {
                                    SegmentSpec::new(label, idx == active_tab, true, move || {
                                        i.settings_tab.set(idx);
                                    })
                                })
                                .collect(),
                        )),
                )
                .child(
                    button()
                        .test_id("settings-search-open")
                        .accessibility_label(t().shell.search_settings)
                        .w(px(34.))
                        .h(px(34.))
                        .rounded(px(17.))
                        .bg(search_btn_bg)
                        .text_color(muted())
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .tooltip(icon_tooltip(t().shell.search_settings))
                        .transition()
                        .duration(MOTION_FAST)
                        .hover(move |s| s.bg(search_hover_bg).text_color(accent()))
                        .on_press(move || i.settings_search_open.set(true))
                        .child(symbol(ICON_SEARCH, 16., muted())),
                )
            })
            .when(searching, |row| {
                row.child(
                    view()
                        .test_id("settings-search")
                        .flex_1()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(
                            view()
                                .flex_1()
                                .child(field(i.settings_query, t().shell.search_settings)),
                        )
                        .child(
                            button()
                                .test_id("settings-search-close")
                                .accessibility_label(t().common.close)
                                .w(px(30.))
                                .h(px(30.))
                                .rounded(px(15.))
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .text_color(muted())
                                .hover(|s| s.bg(hover_fill()).text_color(ink()))
                                .on_press(move || {
                                    i.settings_query.set(String::new());
                                    i.settings_search_open.set(false);
                                })
                                .child(symbol(ICON_CLOSE, 15., muted())),
                        ),
                )
            })
    })
}

fn failure_and_update_banners(rev: Signal<u64>) -> impl IntoElement {
    view()
        .gap_3()
        .child(dynamic(move || {
            let _ = rev.get();
            let s = session::status();
            s.error
                .clone()
                .or_else(|| s.network_error.clone())
                .map(|e| {
                    view()
                        .mb_3()
                        .p_3()
                        .rounded(px(CONTROL_RADIUS))
                        .bg(surface_alt())
                        .border_1()
                        .border_color(danger_color())
                        .child(text(e).text_size(px(TEXT_SMALL)).text_color(danger_color()))
                        .into_element()
                })
        }))
        .child(dynamic(move || {
            let _ = rev.get();
            let s = session::status();
            let u = &t().update;
            match s.update.as_ref() {
                clashlite::updater::State::Available(pkg) => Some(
                    view()
                        .mb_3()
                        .p_4()
                        .rounded(px(CARD_RADIUS))
                        .bg(selected_fill())
                        .border_1()
                        .border_color(selected_edge())
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap_3()
                        .child(
                            view()
                                .flex_1()
                                .min_w(px(200.))
                                .gap(px(2.))
                                .child(
                                    text(u.available(&pkg.version, bytes(pkg.size)))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_size(px(TEXT_BODY)),
                                )
                                .child(subtle(u.title)),
                        )
                        .child(primary_action(u.download, true, || {
                            session::send(Message::Update(clashlite::updater::Action::Download))
                        }))
                        .into_element(),
                ),
                clashlite::updater::State::Ready(pkg) => Some(
                    view()
                        .mb_3()
                        .p_4()
                        .rounded(px(CARD_RADIUS))
                        .bg(selected_fill())
                        .border_1()
                        .border_color(selected_edge())
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap_3()
                        .child(
                            view()
                                .flex_1()
                                .min_w(px(200.))
                                .gap(px(2.))
                                .child(
                                    text(format!("v{}", pkg.version))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_size(px(TEXT_BODY)),
                                )
                                .child(subtle(u.title)),
                        )
                        .child(action(u.open_folder, true, || {
                            session::send(Message::Update(clashlite::updater::Action::Open))
                        }))
                        .into_element(),
                ),
                _ => None,
            }
        }))
}

fn section_region(
    i: Inputs,
    section_idx: usize,
    build: impl Fn(Inputs) -> AnyElement + 'static,
) -> AnyElement {
    dynamic(move || {
        let _ = i.settings_section_rev[section_idx].get();
        build(i)
    })
    .into_element()
}

fn tab_page(i: Inputs, tab: usize, narrow: bool, selected: Signal<Option<Tab>>) -> AnyElement {
    match tab {
        0 => view()
            .test_id("settings-page-general")
            .pb_6()
            .child(section_region(i, 0, move |i| {
                system::appearance_section(i, &session::status(), narrow)
            }))
            .child(section_region(i, 1, move |i| {
                system::startup_section(i, &session::status(), narrow)
            }))
            .child(section_region(i, 0, move |_| {
                system::shortcuts_section(&session::status(), narrow)
            }))
            .into_element(),
        1 => view()
            .test_id("settings-page-network")
            .pb_6()
            .child(section_region(i, 2, move |i| {
                network::network_tab(i, &session::status(), selected, narrow)
            }))
            .into_element(),
        2 => view()
            .test_id("settings-page-security")
            .pb_6()
            .child(section_region(i, 3, move |i| {
                system::security_section(i, &session::status(), narrow)
            }))
            .child(section_region(i, 4, move |i| {
                network::dns_section(i, &session::status(), narrow)
            }))
            .into_element(),
        3 => view()
            .test_id("settings-page-data")
            .pb_6()
            .child(section_region(i, 7, move |i| {
                system::data_sections(selected, i, narrow)
            }))
            .child(section_region(i, 5, move |i| {
                network::geo_section(i, &session::status(), narrow)
            }))
            .into_element(),
        4 => view()
            .test_id("settings-page-advanced")
            .pb_6()
            .child(section_region(i, 6, move |i| {
                system::advanced_sections(i, &session::status(), narrow)
            }))
            .into_element(),
        _ => view()
            .test_id("settings-page-about")
            .pb_6()
            .child(section_region(i, 9, move |_| {
                system::about_hero(&session::status())
            }))
            .child(section_region(i, 8, move |_| {
                split_section(
                    ICON_REFRESH,
                    t().update.title,
                    true,
                    false,
                    narrow,
                    update_controls().into_element(),
                )
                .into_element()
            }))
            .child(section_region(i, 9, move |_| {
                system::about_info_sections(&session::status().version, narrow)
            }))
            .into_element(),
    }
}

struct SearchEntry {
    tab: usize,
    section: &'static str,
    label: &'static str,
    keywords: &'static str,
}

fn search_results_view(i: Inputs, query: &str) -> impl IntoElement {
    let st = &t().settings;
    let labels = tab_labels();
    let entries = [
        SearchEntry {
            tab: 0,
            section: st.section_appearance,
            label: st.basic.theme,
            keywords: st.basic.keywords,
        },
        SearchEntry {
            tab: 0,
            section: st.section_appearance,
            label: st.basic.accent,
            keywords: st.basic.accent_keywords,
        },
        SearchEntry {
            tab: 0,
            section: st.section_appearance,
            label: st.basic.ui_font,
            keywords: st.basic.ui_font_keywords,
        },
        SearchEntry {
            tab: 0,
            section: st.section_appearance,
            label: t().language.title,
            keywords: t().language.follow_system,
        },
        SearchEntry {
            tab: 0,
            section: st.startup.title,
            label: st.startup.window_display,
            keywords: st.startup.keywords,
        },
        SearchEntry {
            tab: 0,
            section: st.startup.title,
            label: st.system.login,
            keywords: st.startup.keywords,
        },
        SearchEntry {
            tab: 0,
            section: st.startup.title,
            label: st.system.startup_proxy,
            keywords: st.startup.keywords,
        },
        #[cfg(target_os = "macos")]
        SearchEntry {
            tab: 0,
            section: st.startup.title,
            label: st.basic.dock_icon,
            keywords: st.basic.dock_icon_hint,
        },
        SearchEntry {
            tab: 0,
            section: st.startup.title,
            label: st.system.auto_restart,
            keywords: st.system.auto_restart_hint,
        },
        SearchEntry {
            tab: 0,
            section: st.section_shortcuts,
            label: st.basic.shortcuts,
            keywords: st.basic.shortcuts_hint,
        },
        SearchEntry {
            tab: 1,
            section: st.network.takeover,
            label: st.network.bypass,
            keywords: st.network.keywords,
        },
        SearchEntry {
            tab: 1,
            section: st.network.takeover,
            label: t().studio.network,
            keywords: "dns tun",
        },
        SearchEntry {
            tab: 1,
            section: st.network.ports,
            label: st.network.port,
            keywords: st.network.keywords,
        },
        SearchEntry {
            tab: 1,
            section: st.network.ports,
            label: st.network.fallback,
            keywords: st.network.fallback_hint,
        },
        SearchEntry {
            tab: 1,
            section: st.network.ports,
            label: st.network.allow_lan,
            keywords: st.network.allow_lan_keywords,
        },
        SearchEntry {
            tab: 1,
            section: st.network.ports,
            label: st.network.ipv6,
            keywords: "ipv6",
        },
        SearchEntry {
            tab: 1,
            section: st.network.ports,
            label: st.network.sniffer,
            keywords: st.network.sniffer_keywords,
        },
        SearchEntry {
            tab: 2,
            section: st.security.title,
            label: st.system.fail_closed,
            keywords: st.security.keywords,
        },
        SearchEntry {
            tab: 2,
            section: st.security.title,
            label: st.system.vault,
            keywords: st.system.keywords,
        },
        SearchEntry {
            tab: 2,
            section: st.dns.title,
            label: st.system.secure_dns,
            keywords: "doh dot dns",
        },
        SearchEntry {
            tab: 2,
            section: st.dns.title,
            label: st.dns.custom,
            keywords: st.dns.keywords,
        },
        SearchEntry {
            tab: 3,
            section: t().files.backup.title,
            label: t().studio.migration,
            keywords: t().studio.migration_keywords,
        },
        SearchEntry {
            tab: 3,
            section: st.folders.title,
            label: t().tray.data_folder,
            keywords: "data profiles bin",
        },
        SearchEntry {
            tab: 3,
            section: t().geo.title,
            label: t().geo.title,
            keywords: "geoip geosite mmdb",
        },
        SearchEntry {
            tab: 4,
            section: t().groups.probe_settings,
            label: t().groups.probe_target,
            keywords: st.advanced.keywords,
        },
        SearchEntry {
            tab: 4,
            section: st.advanced.view_config,
            label: st.advanced.view_config,
            keywords: "yaml config",
        },
        SearchEntry {
            tab: 4,
            section: st.section_reset,
            label: st.advanced.reset,
            keywords: st.advanced.reset_keywords,
        },
        SearchEntry {
            tab: 5,
            section: t().update.title,
            label: t().update.auto_check,
            keywords: t().update.keywords,
        },
        SearchEntry {
            tab: 5,
            section: st.about.title,
            label: st.about.license,
            keywords: st.about.keywords,
        },
    ];

    let mut list = view().pt_2().pb_6().gap_1().child(
        text(st.search_results)
            .text_size(px(14.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(ink())
            .pb_2(),
    );
    let mut hits = 0usize;
    for entry in entries {
        let tab_name = labels[entry.tab];
        let hay = format!(
            "{} {} {} {}",
            tab_name, entry.section, entry.label, entry.keywords
        )
        .to_lowercase();
        if !hay.contains(query) {
            continue;
        }
        hits += 1;
        let target_tab = entry.tab;
        list = list.child(
            button()
                .w_full()
                .min_h(px(44.))
                .px(px(10.))
                .mx(px(-10.))
                .rounded(px(7.))
                .flex_row()
                .items_center()
                .justify_between()
                .gap_3()
                .cursor_pointer()
                .hover(|s| s.bg(hover_fill()))
                .on_press(move || {
                    i.settings_tab.set(target_tab);
                    i.settings_query.set(String::new());
                    i.settings_search_open.set(false);
                })
                .child(
                    text(entry.label)
                        .text_size(px(13.5))
                        .text_color(ink())
                        .number_of_lines(1),
                )
                .child(
                    text(format!("{tab_name} › {}", entry.section))
                        .text_size(px(12.))
                        .text_color(muted())
                        .number_of_lines(1),
                ),
        );
    }
    if hits == 0 {
        list = list.child(view().py_6().child(subtle(st.no_match)));
    }
    list
}

/// B4 two-column split section: ~22% left column with linear icon + title,
/// ~78% right column with a single cardless column of settings. Consecutive
/// groups are separated by one faint hairline; nothing divides a group inside.
pub(super) fn split_section(
    icon: &'static str,
    heading: &'static str,
    first: bool,
    align_top: bool,
    narrow: bool,
    body: AnyElement,
) -> impl IntoElement {
    let left = view()
        .flex_row()
        .items_center()
        .gap(px(8.))
        .when(!narrow, |v| {
            v.w(px(LEFT_COL_W))
                .flex_shrink(0.)
                .pt(px(if align_top { 0. } else { 11. }))
        })
        .when(narrow, |v| v.pb_2())
        .child(symbol(icon, 17., muted()))
        .child(
            text(heading)
                .text_size(px(14.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(ink())
                .number_of_lines(1),
        );

    let outer = view().test_id("settings-group").w_full();
    // A hairline belongs to the group that follows it and spans both columns.
    let outer = if first {
        outer.pt(px(10.))
    } else {
        outer
            .mt(px(16.))
            .pt(px(16.))
            .border_t_1()
            .border_color(group_rule())
    };
    if narrow {
        outer.child(left).child(view().w_full().child(body))
    } else {
        outer
            .flex_row()
            .items_start()
            .gap(px(18.))
            .child(left)
            .child(view().flex_1().min_w(px(0.)).child(body))
    }
}

/// Tactile B4 slide switch: 40x22 rounded-rectangle track with `|` / `○` state
/// marks and a 19x18 white thumb with 3 subtle vertical grip bars.
pub(super) fn b4_toggle_track(active: bool) -> impl IntoElement {
    let track_bg = if active {
        primary_fill()
    } else {
        tone(0x3a3e44, 0xd4d9e0)
    };
    let track_edge = if active {
        primary_fill()
    } else {
        tone(0x4a4f57, 0xc3c9d1)
    };
    let grip = tone(0xadb4be, 0xbbc1c9);
    let ring = tone(0x8b94a1, 0x8b94a1);
    view()
        .w(px(40.))
        .h(px(22.))
        .rounded(px(8.))
        .bg(track_bg)
        .border_1()
        .border_color(track_edge)
        .flex_shrink(0.)
        .transition_colors()
        .duration(160.)
        // Left vertical bar when ON.
        .when(active, |v| {
            v.child(
                view()
                    .absolute()
                    .left(px(8.))
                    .top(px(6.5))
                    .w(px(1.6))
                    .h(px(7.))
                    .rounded(px(1.))
                    .bg(rgb(0xffffff)),
            )
        })
        // Right hollow circle when OFF.
        .when(!active, |v| {
            v.child(
                view()
                    .absolute()
                    .right(px(6.))
                    .top(px(6.5))
                    .w(px(7.))
                    .h(px(7.))
                    .rounded(px(3.5))
                    .border(px(1.4))
                    .border_color(ring),
            )
        })
        // Sliding thumb with 3 tiny grip lines.
        .child(
            view()
                .absolute()
                .left(px(1.5))
                .top(px(1.))
                .w(px(19.))
                .h(px(18.))
                .rounded(px(6.))
                .bg(rgb(0xffffff))
                .shadow_sm()
                .flex_row()
                .items_center()
                .justify_center()
                .gap(px(2.))
                .transition_transform()
                .duration(180.)
                .ease_out()
                .translate_x(px(if active { 17. } else { 0. }))
                .child(view().w(px(1.)).h(px(6.)).rounded(px(1.)).bg(grip))
                .child(view().w(px(1.)).h(px(6.)).rounded(px(1.)).bg(grip))
                .child(view().w(px(1.)).h(px(6.)).rounded(px(1.)).bg(grip)),
        )
}

/// Cardless, dividerless 44px toggle row with right-aligned tactile switch.
pub(super) fn b4_toggle(
    label: &'static str,
    subtitle: Option<String>,
    active: bool,
    enabled: bool,
    press: impl Fn() + 'static,
) -> impl IntoElement {
    let hover = hover_fill();
    let has_sub = subtitle.as_ref().is_some_and(|s| !s.is_empty());
    button()
        .accessibility_label(label)
        .w_full()
        .min_h(px(if has_sub { 54. } else { 44. }))
        .py(px(if has_sub { 8. } else { 5. }))
        .px(px(8.))
        .mx(px(-8.))
        .rounded(px(7.))
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(16.))
        .disabled(!enabled)
        .transition()
        .duration(MOTION_FAST)
        .when(enabled, move |b| {
            b.cursor_pointer()
                .hover(move |s| s.bg(hover))
                .active(|s| s.opacity(PRESSED_OPACITY))
        })
        .when(!enabled, |b| b.opacity(DISABLED_OPACITY))
        .on_press(press)
        .child(
            view()
                .flex_1()
                .min_w(px(0.))
                .gap(px(2.))
                .child(
                    text(label)
                        .text_size(px(13.5))
                        .text_color(ink())
                        .number_of_lines(1),
                )
                .when_some(subtitle.filter(|s| !s.is_empty()), |v, sub| {
                    v.child(text(sub).text_size(px(12.)).text_color(muted()))
                }),
        )
        .child(b4_toggle_track(active))
}

/// Cardless, dividerless 44px setting row with right-aligned control.
pub(super) fn b4_row(
    label: &'static str,
    subtitle: Option<String>,
    control: impl IntoElement,
) -> impl IntoElement {
    let has_sub = subtitle.as_ref().is_some_and(|s| !s.is_empty());
    view()
        .w_full()
        .min_h(px(if has_sub { 54. } else { 44. }))
        .py(px(if has_sub { 8. } else { 5. }))
        .px(px(8.))
        .mx(px(-8.))
        .rounded(px(7.))
        .flex_row()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(px(14.))
        .child(
            view()
                .flex_1()
                .min_w(px(120.))
                .gap(px(2.))
                .child(
                    text(label)
                        .text_size(px(13.5))
                        .text_color(ink())
                        .number_of_lines(1),
                )
                .when_some(subtitle.filter(|s| !s.is_empty()), |v, sub| {
                    v.child(text(sub).text_size(px(12.)).text_color(muted()))
                }),
        )
        .child(control)
}

pub(super) fn b4_nav(label: &'static str, press: impl Fn() + 'static) -> impl IntoElement {
    button()
        .accessibility_label(label)
        .w_full()
        .min_h(px(44.))
        .px(px(8.))
        .mx(px(-8.))
        .rounded(px(7.))
        .flex_row()
        .items_center()
        .justify_between()
        .gap_3()
        .cursor_pointer()
        .hover(|s| s.bg(hover_fill()))
        .active(|s| s.opacity(PRESSED_OPACITY))
        .on_press(press)
        .child(
            text(label)
                .text_size(px(13.5))
                .text_color(ink())
                .number_of_lines(1),
        )
        .child(symbol(ICON_CHEVRON, 15., muted()))
}

pub(super) fn b4_info_row(label: impl Into<String>, value: impl Into<String>) -> AnyElement {
    view()
        .w_full()
        .min_h(px(40.))
        .px(px(8.))
        .mx(px(-8.))
        .flex_row()
        .items_center()
        .justify_between()
        .gap_3()
        .child(text(label.into()).text_size(px(13.5)).text_color(ink()))
        .child(
            text(value.into())
                .text_size(px(12.5))
                .text_color(muted())
                .number_of_lines(1),
        )
        .into_element()
}

pub(super) fn b4_collapsible(
    label: &'static str,
    open: Signal<bool>,
    body: impl Fn() -> AnyElement + 'static,
) -> impl IntoElement {
    dynamic(move || {
        let expanded = open.get();
        view()
            .w_full()
            .child(
                button()
                    .accessibility_label(label)
                    .w_full()
                    .min_h(px(44.))
                    .px(px(8.))
                    .mx(px(-8.))
                    .rounded(px(7.))
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .cursor_pointer()
                    .hover(|s| s.bg(hover_fill()))
                    .on_press(move || open.set(!open.get_untracked()))
                    .child(
                        text(label)
                            .text_size(px(13.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(ink()),
                    )
                    .child(
                        view()
                            .rotate(nsh_core::geometry::deg(if expanded { 90. } else { 0. }))
                            .transition_transform()
                            .duration(140.)
                            .child(symbol(ICON_CHEVRON, 15., muted())),
                    ),
            )
            .when(expanded, |v| {
                v.child(view().pl(px(14.)).pt_1().pb_2().child(body()))
            })
    })
}

#[test]
fn settings_b4_icons_parse_cleanly() {
    for icon in [
        ICON_SEARCH,
        ICON_CLOSE,
        ICON_CHEVRON,
        ICON_APPEARANCE,
        ICON_STARTUP,
        ICON_KEYBOARD,
        ICON_GLOBE,
        ICON_LINK,
        ICON_SHIELD,
        ICON_DNS,
        ICON_BACKUP,
        ICON_FOLDER,
        ICON_ACTIVITY,
        ICON_CODE,
        ICON_REFRESH,
        ICON_INFO,
        ICON_ARROW_UP_RIGHT,
    ] {
        assert!(nsh_core::svg::drawing(icon).is_ok());
    }
}
