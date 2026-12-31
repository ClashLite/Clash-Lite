use super::*;
use crate::ui::features::Tab;
pub(super) use crate::ui::icons::{ICON_ARROW_UP_RIGHT, ICON_CHEVRON, ICON_EXPORT as ICON_BACKUP};

#[cfg(target_os = "android")]
mod android_vpn;
#[cfg(any(target_os = "android", test))]
mod mobile;
mod network;
#[cfg(any(target_os = "android", test))]
mod palette;

/// Mount at the window root, outside scrollable settings cards and the dock.
#[cfg(any(target_os = "android", test))]
pub(in crate::ui) fn appearance_overlays(i: Inputs) -> impl IntoElement {
    view()
        .child(dynamic(move || {
            view().when_some(i.dashboard.get(), |v, draft| {
                v.child(crate::ui::dashboard::editor(i.dashboard, draft))
            })
        }))
        .child(palette::dialog(i))
}

mod system;

use crate::ui_shared::tokens::SETTINGS_MAX_W;
const LEFT_COL_W: f32 = 156.;
const SETTINGS_HEADER_H: f32 = if cfg!(target_os = "android") {
    74.
} else {
    64.
};
const SETTINGS_TITLE_FADE_PX: f32 = 32.;
const SETTINGS_FADE_SOLID_H: f32 = 56.;
const SETTINGS_FADE_TAIL_H: f32 = 40.;

/// Opacity for the main Settings title: fades linearly from 1 to 0 over 0–32px
/// of scroll so the category pills and search button remain anchored in place.
fn header_title_opacity(scroll_y: f32) -> f32 {
    1. - (scroll_y / SETTINGS_TITLE_FADE_PX).clamp(0., 1.)
}

/// Opacity for the soft gradient tail below the floating header: stays hidden
/// at rest so the first section heading is untouched, and fades in over 0–32px.
fn header_veil_opacity(scroll_y: f32) -> f32 {
    (scroll_y / SETTINGS_TITLE_FADE_PX).clamp(0., 1.)
}

pub(in crate::ui) const ICON_SEARCH: &str = r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><circle cx="11" cy="11" r="7"/><path d="m20 20-3.5-3.5"/></svg>"#;
const ICON_CLOSE: &str = r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M18 6 6 18M6 6l12 12"/></svg>"#;

pub(super) const ICON_APPEARANCE: &str = r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linejoin="round" stroke-linecap="round"><path d="M2 7l10-5 10 5-10 5zM2 12l10 5 10-5M2 17l10 5 10-5"/></svg>"#;
pub(in crate::ui) const ICON_STARTUP: &str = r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><path d="M18.36 6.64a9 9 0 1 1-12.73 0"/><line x1="12" y1="2" x2="12" y2="12"/></svg>"#;
pub(super) const ICON_KEYBOARD: &str = r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M4 5h16q2 0 2 2v10q0 2-2 2H4q-2 0-2-2V7q0-2 2-2ZM6 9h.2M10 9h.2M14 9h.2M18 9h.2M6 12h.2M10 12h.2M14 12h.2M18 12h.2M8 15h8"/></svg>"#;
pub(super) const ICON_GLOBE: &str = r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linejoin="round" stroke-linecap="round"><circle cx="12" cy="12" r="10"/><path d="M2 12h20M12 2a15.3 15.3 0 0 1 4 10 15.3 15.3 0 0 1-4 10 15.3 15.3 0 0 1-4-10 15.3 15.3 0 0 1 4-10Z"/></svg>"#;
pub(super) const ICON_LINK: &str = r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><path d="M10 6H8a6 6 0 1 0 0 12h2M14 6h2a6 6 0 1 1 0 12h-2"/><path d="M8 12h8"/></svg>"#;
pub(super) const ICON_SHIELD: &str = r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M12 2 3.5 5v6q0 7 8.5 11 8.5-4 8.5-11V5Z"/></svg>"#;
pub(super) const ICON_DNS: &str = r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><path d="M2.75 6.5a2.75 2.75 0 1 0 5.5 0 2.75 2.75 0 1 0-5.5 0M2.75 17.5a2.75 2.75 0 1 0 5.5 0 2.75 2.75 0 1 0-5.5 0"/><path d="M13.5 6.5h7.75M13.5 17.5h7.75"/></svg>"#;
pub(super) const ICON_FOLDER: &str = r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M2 7q0-3 3-3h5l2 3h7q3 0 3 3v7q0 3-3 3H5q-3 0-3-3ZM2 10h20"/></svg>"#;
pub(super) const ICON_ACTIVITY: &str = r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><path d="M2.5 12H6q1 0 1.4-1l2-5q.75-1.8 1.35.1l3 11.8q.6 1.9 1.35.1l2-5q.4-1 1.4-1h3"/></svg>"#;
pub(super) const ICON_CODE: &str = r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="m8 6-6 6 6 6m8-12 6 6-6 6"/></svg>"#;
pub(super) const ICON_REFRESH: &str = r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M3 11a9 9 0 0 1 16-5L21 8M21 3v5h-5M21 13a9 9 0 0 1-16 5l-2-2M3 21v-5h5"/></svg>"#;
pub(super) const ICON_INFO: &str = r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M22 12a10 10 0 1 1-20 0 10 10 0 1 1 20 0M12 11v5M12 7v.5"/></svg>"#;

pub(in crate::ui) fn settings(
    i: Inputs,
    rev: Signal<u64>,
    selected: Signal<Option<Tab>>,
) -> AnyElement {
    #[cfg(target_os = "android")]
    {
        mobile::settings_mobile(i, rev, selected)
    }
    #[cfg(not(target_os = "android"))]
    {
        let stacked = signal(false);
        let scroll_y = signal(0f32);
        let scroll_ref = element_ref();
        #[cfg(feature = "ui-preview")]
        if crate::ui::preview::scroll_bottom() {
            let bottom_ref = scroll_ref;
            set_timeout(std::time::Duration::from_millis(400), move || {
                bottom_ref.scroll_to_offset(px(100000.), false);
            });
        }
        let prev_searching = stored(false);
        effect(move || {
            let searching = i.settings_search_open.get() || !i.settings_query.get().is_empty();
            let was = prev_searching.replace(searching);
            if searching && !was {
                scroll_y.set(0.);
                scroll_ref.scroll_to_offset(px(0.), false);
            }
        });
        let save_banner = dynamic(move || {
            if !i.save_failed.get() {
                return view().into_element();
            }
            view()
                .mb_3()
                .px_4()
                .py_3()
                .rounded(px(CONTROL_RADIUS))
                .bg(with_alpha(danger_color(), 24))
                .border_1()
                .border_color(danger_color())
                .child(text(t().shell.save_failed).text_color(danger_color()))
                .into_element()
        });
        let scroll_body = scroll()
            .element_ref(&scroll_ref)
            .test_id("settings-scroll")
            .flex_1()
            .scrollbar(true)
            .event_throttle(16.)
            .on_scroll(move |e: &nsh_core::element::ScrollEvent| {
                let y = e.offset.y.0.max(0.);
                if (y - scroll_y.get_untracked()).abs() > 0.25 {
                    scroll_y.set(y);
                }
            })
            .child(
                view()
                    .px_5()
                    .pt(px(SETTINGS_HEADER_H))
                    .pb_5()
                    .items_center()
                    .child(
                        view()
                            .w_full()
                            .max_w(px(SETTINGS_MAX_W))
                            .child(save_banner)
                            .child(update_banners(rev))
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
                    ),
            );
        // Solid backing hides scrolled content behind the anchored pills/search
        // button; the soft tail fades in only after scrolling starts so the first
        // heading stays crisp at rest.
        let top_fade = view()
            .absolute()
            .top(px(0.))
            .left(px(0.))
            .right(px(0.))
            .pointer_events(PointerEvents::None)
            .child(view().h(px(SETTINGS_FADE_SOLID_H)).w_full().bg(backdrop()))
            .child(
                view()
                    .test_id("settings-header-veil")
                    .h(px(SETTINGS_FADE_TAIL_H))
                    .w_full()
                    .opacity(move || header_veil_opacity(scroll_y.get()))
                    .bg_linear_to_b()
                    .gradient_from(backdrop())
                    .gradient_to(with_alpha(backdrop(), 0)),
            );
        let floating_header = view()
            .absolute()
            .top(px(0.))
            .left(px(0.))
            .right(px(0.))
            .pointer_events(PointerEvents::BoxNone)
            .px_5()
            .items_center()
            .child(
                view()
                    .w_full()
                    .max_w(px(SETTINGS_MAX_W))
                    .pointer_events(PointerEvents::BoxNone)
                    .child(settings_header(i, scroll_y, scroll_ref)),
            );
        view()
            .flex_1()
            // Discrete <520px breakpoint only; guarded set keeps drags from
            // rebuilding the settings tree per pixel (no shell signal covers it).
            .on_layout(move |frame: &nsh_core::Bounds<nsh_core::Points>| {
                let next = frame.size.width.0 > 0. && frame.size.width.0 < 520.;
                if next != stacked.get_untracked() {
                    stacked.set(next);
                }
            })
            .child(scroll_body)
            .child(dynamic(move || {
                let searching = i.settings_search_open.get() || !i.settings_query.get().is_empty();
                if searching || i.settings_tab.get() != 2 {
                    return view().into_element();
                }
                let narrow = stacked.get();
                let footer = network::dns_footer(i, &session::status());
                let inner = if narrow {
                    view()
                        .w_full()
                        .max_w(px(SETTINGS_MAX_W))
                        .py_3()
                        .child(footer)
                } else {
                    view()
                        .w_full()
                        .max_w(px(SETTINGS_MAX_W))
                        .py_3()
                        .flex_row()
                        .items_center()
                        .gap(px(16.))
                        .child(
                            view()
                                .w(relative(0.22))
                                .min_w(px(118.))
                                .max_w(px(LEFT_COL_W + 24.))
                                .flex_shrink(0.),
                        )
                        .child(view().flex_1().min_w(px(0.)).child(footer))
                };
                view()
                    .test_id("settings-dns-footer-bar")
                    .w_full()
                    .px_5()
                    .items_center()
                    .bg(backdrop())
                    .border_t_1()
                    .border_color(edge())
                    .child(inner)
                    .into_element()
            }))
            .child(top_fade)
            .child(floating_header)
            .into_element()
    }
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

fn settings_header(i: Inputs, scroll_y: Signal<f32>, scroll_ref: ElementRef) -> impl IntoElement {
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
            .pt(px(if cfg!(target_os = "android") {
                18.
            } else {
                16.
            }))
            .pb_3()
            .min_h(px(SETTINGS_HEADER_H))
            .pointer_events(PointerEvents::BoxNone)
            .when(!cfg!(target_os = "android"), |v| {
                v.child(
                    text(t().pages.settings)
                        .test_id("settings-title")
                        .font_weight(crate::ui::components::weight_semibold())
                        .text_size(px(TEXT_PAGE))
                        .text_color(ink())
                        .number_of_lines(1)
                        .pointer_events(PointerEvents::None)
                        .opacity(move || header_title_opacity(scroll_y.get())),
                )
            })
            .when(!searching || cfg!(target_os = "android"), |row| {
                // Keep the horizontal scroll position while search overlays the tabs.
                row.child(
                    view()
                        .flex_row()
                        .flex_1()
                        .min_w(px(0.))
                        .items_center()
                        .gap_3()
                        .when(searching, |v| {
                            v.opacity(0.).pointer_events(PointerEvents::None)
                        })
                        .child(
                            view()
                                .flex_1()
                                .min_w(px(0.))
                                .items_center()
                                .pointer_events(PointerEvents::BoxNone)
                                .child(page_tabs(
                                    i,
                                    "settings-tabs",
                                    labels
                                        .into_iter()
                                        .enumerate()
                                        .map(|(idx, label)| {
                                            SegmentSpec::new(
                                                label,
                                                idx == active_tab,
                                                true,
                                                move || {
                                                    i.settings_tab.set(idx);
                                                    scroll_y.set(0.);
                                                    scroll_ref.scroll_to_offset(px(0.), false);
                                                },
                                            )
                                        })
                                        .collect(),
                                )),
                        )
                        .child(
                            button()
                                .test_id("settings-search-open")
                                .accessibility_label(t().shell.search_settings)
                                .w(px(if cfg!(target_os = "android") {
                                    40.
                                } else {
                                    34.
                                }))
                                .h(px(if cfg!(target_os = "android") {
                                    40.
                                } else {
                                    34.
                                }))
                                .rounded(px(if cfg!(target_os = "android") {
                                    20.
                                } else {
                                    CARD_RADIUS
                                }))
                                .when(cfg!(target_os = "android"), |b| {
                                    b.flex_shrink(0.).border_1().border_color(edge())
                                })
                                .bg(search_btn_bg)
                                .text_color(muted())
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .tooltip(icon_tooltip(t().shell.search_settings))
                                .transition()
                                .duration(MOTION_FAST)
                                .hover(move |s| s.bg(search_hover_bg).text_color(accent()))
                                .on_press(move || {
                                    i.settings_search_open.set(true);
                                    scroll_y.set(0.);
                                    scroll_ref.scroll_to_offset(px(0.), false);
                                })
                                .child(symbol(
                                    ICON_SEARCH,
                                    if cfg!(target_os = "android") {
                                        18.
                                    } else {
                                        16.
                                    },
                                    muted(),
                                )),
                        ),
                )
            })
            .when(searching, |row| {
                row.child(
                    view()
                        .test_id("settings-search")
                        .when(cfg!(target_os = "android"), |v| {
                            v.absolute()
                                .left(px(0.))
                                .right(px(0.))
                                .top(px(18.))
                                .h(px(40.))
                        })
                        .flex_1()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(
                            view()
                                .flex_1()
                                .flex_row()
                                .child(field(i.settings_query, t().shell.search_settings)),
                        )
                        .child(
                            icon_button(
                                ICON_CLOSE,
                                30.,
                                15.,
                                true,
                                false,
                                false,
                                t().common.close,
                                move || {
                                    i.settings_query.set(String::new());
                                    i.settings_search_open.set(false);
                                },
                            )
                            .test_id("settings-search-close"),
                        ),
                )
            })
    })
}

fn update_banners(rev: Signal<u64>) -> impl IntoElement {
    view().gap_3().child(dynamic(move || {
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
                                    .font_weight(crate::ui::components::weight_semibold())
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
                                    .font_weight(crate::ui::components::weight_semibold())
                                    .text_size(px(TEXT_BODY)),
                            )
                            .child(subtle(u.title)),
                    )
                    .child(action(
                        if cfg!(target_os = "android") {
                            u.install
                        } else {
                            u.open_folder
                        },
                        true,
                        || {
                            #[cfg(target_os = "android")]
                            session::send(Message::Update(clashlite::updater::Action::Details));
                            #[cfg(not(target_os = "android"))]
                            session::send(Message::Update(clashlite::updater::Action::Open));
                        },
                    ))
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
            .when(!cfg!(target_os = "android"), |v| {
                v.child(section_region(i, 0, move |i| {
                    system::shortcuts_section(i, &session::status(), narrow)
                }))
            })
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
                network::dns_section(i, &session::status(), narrow, selected)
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
            .child(system::about_hero(i))
            .when(!cfg!(target_os = "android") || clashlite::IS_RELEASE, |v| {
                v.child(section_region(i, 8, move |_| {
                    split_section(
                        ICON_REFRESH,
                        t().update.title,
                        false,
                        false,
                        narrow,
                        update_controls().into_element(),
                    )
                    .into_element()
                }))
            })
            .child(section_region(i, 9, move |_| {
                system::about_info_sections(i, &session::status().version, narrow)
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

#[cfg(not(target_os = "android"))]
fn search_results_view(i: Inputs, query: &str) -> impl IntoElement {
    search_rows(i, query, cfg!(target_os = "android"), clashlite::IS_RELEASE)
}

fn search_entries(mobile: bool, release: bool) -> impl Iterator<Item = SearchEntry> {
    let st = &t().settings;
    let common = [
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
            label: t().language.title,
            keywords: t().language.follow_system,
        },
        SearchEntry {
            tab: 0,
            section: st.startup.title,
            label: st.system.auto_restart,
            keywords: st.system.auto_restart_hint,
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
            tab: 1,
            section: st.network.traffic,
            label: st.network.sub_ua,
            keywords: st.network.sub_ua_keywords,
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
            section: st.about.title,
            label: st.about.license,
            keywords: st.about.keywords,
        },
    ];
    let phone = [
        SearchEntry {
            tab: 0,
            section: st.section_appearance,
            label: t().shell.edit_cards,
            keywords: "",
        },
        SearchEntry {
            tab: 3,
            section: t().files.backup.title,
            label: t().logs.export_title,
            keywords: "",
        },
        SearchEntry {
            tab: 0,
            section: st.section_appearance,
            label: st.minimal_home,
            keywords: "",
        },
        SearchEntry {
            tab: 0,
            section: st.startup.title,
            label: st.startup.default_open,
            keywords: "",
        },
        SearchEntry {
            tab: 0,
            section: st.startup.title,
            label: st.android_vpn.boot_remind,
            keywords: st.android_vpn.boot_remind_hint,
        },
        SearchEntry {
            tab: 1,
            section: st.android_vpn.title,
            label: st.android_vpn.mtu,
            keywords: st.android_vpn.mtu_hint,
        },
        SearchEntry {
            tab: 1,
            section: st.android_vpn.title,
            label: st.android_vpn.per_app,
            keywords: st.android_vpn.per_app_hint,
        },
        SearchEntry {
            tab: 1,
            section: st.android_vpn.title,
            label: st.android_vpn.battery,
            keywords: st.android_vpn.battery_hint,
        },
    ];
    let desktop = [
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
            section: st.section_shortcuts,
            label: st.basic.shortcuts,
            keywords: st.basic.shortcuts_hint,
        },
        SearchEntry {
            tab: 0,
            section: st.section_shortcuts,
            label: st.shortcuts.show,
            keywords: st.basic.shortcuts,
        },
        SearchEntry {
            tab: 0,
            section: st.section_shortcuts,
            label: st.shortcuts.system,
            keywords: st.basic.shortcuts,
        },
        SearchEntry {
            tab: 0,
            section: st.section_shortcuts,
            label: st.shortcuts.tun,
            keywords: st.basic.shortcuts,
        },
        SearchEntry {
            tab: 0,
            section: st.section_shortcuts,
            label: st.shortcuts.next_mode,
            keywords: st.basic.shortcuts,
        },
        SearchEntry {
            tab: 1,
            section: st.network.takeover,
            label: st.network.bypass,
            keywords: st.network.keywords,
        },
        SearchEntry {
            tab: 1,
            section: st.network.ports,
            label: st.network.allow_lan,
            keywords: st.network.allow_lan_keywords,
        },
        SearchEntry {
            tab: 3,
            section: st.folders.title,
            label: t().tray.data_folder,
            keywords: "data profiles bin",
        },
    ];
    let updates = (!mobile || release).then_some(SearchEntry {
        tab: 5,
        section: t().update.title,
        label: t().update.auto_check,
        keywords: t().update.keywords,
    });
    common
        .into_iter()
        .chain(mobile.then_some(phone).into_iter().flatten())
        .chain((!mobile).then_some(desktop).into_iter().flatten())
        .chain(updates)
}

fn search_rows(i: Inputs, query: &str, mobile: bool, release: bool) -> impl IntoElement {
    let st = &t().settings;
    let labels = tab_labels();
    let mut list = view().pt_2().pb_6().gap_1().child(
        text(st.search_results)
            .text_size(px(TEXT_BODY))
            .font_weight(crate::ui::components::weight_semibold())
            .text_color(ink())
            .pb_2(),
    );
    let mut hits = 0usize;
    for entry in search_entries(mobile, release) {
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
                .test_id(&format!("settings-hit-{hits}"))
                .min_h(px(if mobile { 56. } else { 44. }))
                .px(px(12.))
                .when(!mobile, |v| v.mx(px(-10.)))
                .rounded(px(CONTROL_RADIUS))
                .when(mobile, |v| {
                    v.flex_col().items_start().justify_center().gap_1().py_2()
                })
                .when(!mobile, |v| {
                    v.flex_row().items_center().justify_between().gap_3()
                })
                .cursor_pointer()
                .hover(|s| s.bg(hover_fill()))
                .on_press(move || {
                    i.settings_tab.set(target_tab);
                    i.settings_mobile_detail.set(true);
                    i.settings_query.set(String::new());
                    i.settings_search_open.set(false);
                })
                .child(
                    text(entry.label)
                        .when(mobile, |v| v.w_full())
                        .text_size(px(TEXT_BODY))
                        .text_color(ink())
                        .number_of_lines(1),
                )
                .child(
                    text(format!("{tab_name} › {}", entry.section))
                        .when(mobile, |v| v.w_full())
                        .text_size(px(TEXT_SMALL))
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
/// groups use a desktop header rule or Android item separators.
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
            // Keep left-aligned so icons across groups of varying title widths
            // share a single vertical axis aligned with the page title and logo.
            // The column flexes (22%, clamped) so the right-hand inputs keep
            // priority at every width instead of a fixed pixel slice.
            v.w(relative(0.22))
                .min_w(px(118.))
                .max_w(px(LEFT_COL_W + 24.))
                .flex_shrink(0.)
                .pt(px(if align_top { 10. } else { 16. }))
        })
        .when(narrow, |v| v.pb_2())
        .child(
            view()
                .test_id(&format!("settings-group-icon-{heading}"))
                .w(px(17.))
                .h(px(17.))
                .flex_none()
                .items_center()
                .justify_center()
                .child(symbol(icon, 17., muted())),
        )
        .child(
            text(heading)
                .text_size(px(TEXT_BODY))
                .font_weight(crate::ui::components::weight_semibold())
                .text_color(ink())
                .number_of_lines(1),
        );

    let outer = view().test_id("settings-group").w_full();
    let outer = if cfg!(target_os = "android") {
        outer
            .mt(px(if first { 4. } else { 14. }))
            .px(px(14.))
            .py(px(14.))
            .rounded(px(20.))
            .bg(surface())
            .border_1()
            .border_color(edge())
    } else if first {
        outer.pt(px(12.))
    } else {
        outer
            .mt(px(16.))
            .pt(px(16.))
            .border_t_1()
            .border_color(group_rule())
    };
    if narrow {
        outer.child(left).child(
            view()
                .w_full()
                .when(cfg!(target_os = "android"), |v| v.overflow_hidden())
                .child(body),
        )
    } else {
        outer
            .flex_row()
            .items_start()
            .gap(px(16.))
            .child(left)
            .child(
                view()
                    .flex_1()
                    .min_w(px(0.))
                    .when(cfg!(target_os = "android"), |v| v.overflow_hidden())
                    .child(body),
            )
    }
}

// Draw immediately above each row. The card body clips the first rule, so
// dynamic rows never need to know whether they are last.
fn setting_item(row: impl IntoElement) -> impl IntoElement {
    #[cfg(target_os = "android")]
    {
        view().relative().w_full().child(row).child(
            view()
                .absolute()
                .top(px(-1.))
                .left(px(0.))
                .w_full()
                .h(px(1.))
                .bg(group_rule())
                .pointer_events(PointerEvents::None),
        )
    }
    #[cfg(not(target_os = "android"))]
    {
        row
    }
}

pub(super) fn b4_toggle(
    label: impl Into<String>,
    subtitle: Option<String>,
    active: bool,
    enabled: bool,
    press: impl Fn() + 'static,
) -> impl IntoElement {
    let label = label.into();
    let hover = hover_fill();
    let has_sub = subtitle.as_ref().is_some_and(|s| !s.is_empty());
    setting_item(
        button()
            .accessibility_label(label.clone())
            .w_full()
            .min_h(px(if has_sub {
                54.
            } else if cfg!(target_os = "android") {
                50.
            } else {
                44.
            }))
            .py(px(if has_sub { 8. } else { 5. }))
            .rounded(px(CONTROL_RADIUS))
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
                            .text_size(px(TEXT_BODY))
                            .text_color(ink())
                            .number_of_lines(1),
                    )
                    .when_some(subtitle.filter(|s| !s.is_empty()), |v, sub| {
                        v.child(text(sub).text_size(px(TEXT_SMALL)).text_color(muted()))
                    }),
            )
            .child(toggle_track(active)),
    )
}

/// Setting row with right-aligned control.
pub(super) fn b4_row(
    label: &'static str,
    subtitle: Option<String>,
    control: impl IntoElement,
) -> impl IntoElement {
    let has_sub = subtitle.as_ref().is_some_and(|s| !s.is_empty());
    setting_item(
        view()
            .w_full()
            .min_h(px(if has_sub {
                54.
            } else if cfg!(target_os = "android") {
                50.
            } else {
                44.
            }))
            .py(px(if has_sub { 8. } else { 5. }))
            .rounded(px(CONTROL_RADIUS))
            .flex_row()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .child(
                view()
                    .flex_1()
                    .min_w(px(if cfg!(target_os = "android") {
                        86.
                    } else {
                        120.
                    }))
                    .gap(px(2.))
                    .child(
                        text(label)
                            .text_size(px(TEXT_BODY))
                            .text_color(ink())
                            .number_of_lines(1),
                    )
                    .when_some(subtitle.filter(|s| !s.is_empty()), |v, sub| {
                        v.child(text(sub).text_size(px(TEXT_SMALL)).text_color(muted()))
                    }),
            )
            .child(control),
    )
}

pub(super) fn b4_nav(label: &'static str, press: impl Fn() + 'static) -> impl IntoElement {
    setting_item(
        button()
            .accessibility_label(label)
            .w_full()
            .min_h(px(44.))
            .rounded(px(CONTROL_RADIUS))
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
                    .text_size(px(TEXT_BODY))
                    .text_color(ink())
                    .number_of_lines(1),
            )
            .child(symbol(ICON_CHEVRON, 15., muted())),
    )
}

pub(super) fn b4_nav_sub(
    label: &'static str,
    subtitle: Option<String>,
    press: impl Fn() + 'static,
) -> impl IntoElement {
    let has_sub = subtitle.as_ref().is_some_and(|s| !s.is_empty());
    button()
        .accessibility_label(label)
        .w_full()
        .min_h(px(if has_sub { 54. } else { 44. }))
        .py(px(if has_sub { 8. } else { 5. }))
        .rounded(px(CONTROL_RADIUS))
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(16.))
        .cursor_pointer()
        .hover(|s| s.bg(hover_fill()))
        .active(|s| s.opacity(PRESSED_OPACITY))
        .on_press(press)
        .child(
            view()
                .flex_1()
                .min_w(px(0.))
                .gap(px(2.))
                .child(
                    text(label)
                        .text_size(px(TEXT_BODY))
                        .text_color(ink())
                        .number_of_lines(1),
                )
                .when_some(subtitle.filter(|s| !s.is_empty()), |v, sub| {
                    v.child(text(sub).text_size(px(TEXT_SMALL)).text_color(muted()))
                }),
        )
        .child(symbol(ICON_CHEVRON, 15., muted()))
}

pub(super) fn b4_info_row(label: impl Into<String>, value: impl Into<String>) -> AnyElement {
    setting_item(
        view()
            .w_full()
            .min_h(px(40.))
            .flex_row()
            .items_center()
            .justify_between()
            .gap_3()
            .child(
                text(label.into())
                    .text_size(px(TEXT_BODY))
                    .text_color(ink()),
            )
            .child(
                text(value.into())
                    .flex_1()
                    .min_w(px(0.))
                    .text_right()
                    .text_size(px(TEXT_SMALL))
                    .text_color(muted()),
            ),
    )
    .into_element()
}

pub(super) fn b4_collapsible(
    label: &'static str,
    open: Signal<bool>,
    body: impl Fn() -> AnyElement + 'static,
) -> impl IntoElement {
    let body_motion = motion();
    let was_open = signal(open.get_untracked());
    setting_item(dynamic(move || {
        let expanded = open.get();
        if expanded && !was_open.get_untracked() {
            body_motion.entering(expand_enter_spec());
        }
        was_open.set(expanded);
        view()
            .w_full()
            .child(
                button()
                    .accessibility_label(label)
                    .w_full()
                    .min_h(px(44.))
                    .rounded(px(CONTROL_RADIUS))
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .cursor_pointer()
                    .hover(|s| s.bg(hover_fill()))
                    .on_press(move || open.set(!open.get_untracked()))
                    .child(
                        text(label)
                            .text_size(px(TEXT_BODY))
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
                v.child(
                    view()
                        .pl(px(12.))
                        .pt_1()
                        .pb_2()
                        .bind_motion(&body_motion)
                        .child(body()),
                )
            })
    }))
}

#[test]
fn settings_header_fade_maps_scroll_range() {
    assert_eq!(header_title_opacity(-10.), 1.);
    assert_eq!(header_title_opacity(0.), 1.);
    assert!((header_title_opacity(16.) - 0.5).abs() < 1e-6);
    assert_eq!(header_title_opacity(32.), 0.);
    assert_eq!(header_title_opacity(200.), 0.);

    assert_eq!(header_veil_opacity(-10.), 0.);
    assert_eq!(header_veil_opacity(0.), 0.);
    assert!((header_veil_opacity(16.) - 0.5).abs() < 1e-6);
    assert_eq!(header_veil_opacity(32.), 1.);
    assert_eq!(header_veil_opacity(200.), 1.);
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

#[test]
fn settings_left_column_icons_share_vertical_axis() {
    #[component]
    fn Probe() -> impl IntoElement {
        view()
            .w(px(SETTINGS_MAX_W))
            .child(split_section(
                ICON_REFRESH,
                "版本与更新",
                true,
                false,
                false,
                view().h(px(24.)).into_element(),
            ))
            .child(split_section(
                ICON_INFO,
                "软件信息",
                false,
                false,
                false,
                view().h(px(24.)).into_element(),
            ))
            .child(split_section(
                ICON_LINK,
                "项目链接",
                false,
                false,
                false,
                view().h(px(24.)).into_element(),
            ))
            .child(text("icons-aligned"))
    }
    let config = nsh_engine::EngineConfig {
        ui_sets: vec![crate::ui::widget_registry()],
        ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<Probe>())
    };
    let mut app = nsh_testing::Headless::start(config).unwrap();
    app.set_viewport(nsh_core::Size::new(px(900.), px(600.)))
        .unwrap();
    app.wait_for("icons-aligned").unwrap();
    let xs: Vec<f32> = ["版本与更新", "软件信息", "项目链接"]
        .iter()
        .map(|h| {
            let sel = format!("id:settings-group-icon-{h}");
            app.screen()
                .layout(&sel)
                .unwrap()
                .unwrap()
                .bounds
                .origin
                .x
                .0
        })
        .collect();
    assert!(
        (xs[0] - xs[1]).abs() < 0.01 && (xs[1] - xs[2]).abs() < 0.01,
        "expected left-column icons on one vertical line, got x={xs:?}"
    );
}
