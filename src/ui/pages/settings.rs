use super::*;
use crate::ui::features::Tab;
use std::rc::Rc;

mod network;
mod system;

/// Card layout balance weights for each Settings section (general, startup,
/// network, security, DNS, geo, advanced, folders, update, about). Measured
/// from the expanded cards; keeping them as weights avoids remounting cards
/// when a card grows or shrinks.
const CARD_WEIGHTS: [f32; SETTINGS_SECTIONS] =
    [418., 476., 604., 223., 430., 380., 471., 420., 311., 506.];
const UPDATE_INDEX: usize = 8;
const ABOUT_INDEX: usize = 9;

pub(in crate::ui) fn settings(
    i: Inputs,
    rev: Signal<u64>,
    selected: Signal<Option<Tab>>,
) -> impl IntoElement {
    // The outer region only tracks layout-level signals. Section bodies are
    // separate regions driven by their own revision signal, so editing a
    // control or receiving a service update never rebuilds the whole page.
    dynamic(move || settings_content(i, rev, selected))
}
type Build = Rc<dyn Fn(Inputs) -> AnyElement>;
struct Section {
    label: &'static str,
    icon: &'static str,
    shown: bool,
    build: Build,
}
fn hint(text: &'static str) -> SettingHint {
    SettingHint {
        status: None,
        help: Some(text),
    }
}

impl SettingHint {
    fn with_status(mut self, status: Option<&str>) -> Self {
        self.status = status.map(str::to_owned);
        self
    }
    fn restart(self, running: bool) -> Self {
        self.with_status(running.then_some(t().settings.restart_notice))
    }
}
fn section_body(i: Inputs, k: usize, build: &Build) -> AnyElement {
    let build = build.clone();
    dynamic(move || {
        let _ = i.settings_section_rev[k].get();
        build(i)
    })
    .into_element()
}
fn settings_content(
    i: Inputs,
    rev: Signal<u64>,
    selected: Signal<Option<Tab>>,
) -> impl IntoElement {
    let query = i.settings_query.get().trim().to_lowercase();
    let show = |words: &[&str]| words.join(" ").to_lowercase().contains(&query);
    let st = &t().settings;
    let state = |f: fn(Inputs, &clashlite::service::Status) -> AnyElement| -> Build {
        Rc::new(move |i| {
            let s = session::status();
            f(i, &s)
        })
    };
    let sections = [
        Section {
            label: st.basic.title,
            icon: ICON_GENERAL,
            shown: show(&[
                st.basic.title,
                st.basic.keywords,
                st.basic.theme,
                st.basic.light,
                st.basic.dark,
                st.basic.system,
                st.basic.accent,
                t().language.title,
                t().language.follow_system,
                st.basic.shortcuts,
                st.basic.dock_icon,
                st.basic.dock_icon_hint,
            ]),
            build: state(system::general),
        },
        Section {
            label: st.startup.title,
            icon: ICON_STARTUP,
            shown: show(&[
                st.startup.title,
                st.startup.keywords,
                st.startup.silent,
                st.startup.window_display,
                st.startup.show_window,
                st.startup.tray_only,
                st.startup.default_open,
                st.startup.when_window_opens,
                st.startup.behavior,
                st.startup.recovery,
                st.basic.start_page,
                st.system.login,
                st.system.startup_proxy,
                st.system.auto_restart,
                st.system.auto_restart_hint,
            ]),
            build: state(system::startup),
        },
        Section {
            label: st.network.title,
            icon: ICON_NETWORK,
            shown: show(&[
                st.network.title,
                t().studio.network,
                st.network.keywords,
                st.network.port,
                st.network.follow_profile,
                st.network.fallback,
                st.network.allow_lan,
                st.network.bypass,
                st.system.tun,
                t().common.system_proxy,
                t().common.tun_mode,
                st.system.keywords,
            ]),
            build: Rc::new(move |i| network::network(i, &session::status(), selected)),
        },
        Section {
            label: st.security.title,
            icon: ICON_SECURITY,
            shown: show(&[
                st.security.title,
                st.security.keywords,
                st.system.fail_closed,
                st.system.secure_dns,
                st.system.vault,
            ]),
            build: state(system::security),
        },
        Section {
            label: st.dns.title,
            icon: ICON_DNS,
            shown: show(&[
                "dns",
                st.dns.keywords,
                st.dns.custom,
                st.dns.main,
                st.dns.fallback,
                st.dns.policy,
                st.dns.fake_ip_filter,
                st.dns.flush,
            ]),
            build: Rc::new(|i| {
                let s = session::status();
                view()
                    .pt_3()
                    .pb_4()
                    .child(network::dns_card(i, &s))
                    .into_element()
            }),
        },
        Section {
            label: t().geo.title,
            icon: ICON_GEO,
            shown: show(&[
                t().geo.title,
                "geoip geosite mmdb",
                t().geo.update,
                t().geo.schedule,
                t().geo.reset,
            ]),
            build: Rc::new(|i| {
                let s = session::status();
                view()
                    .pt_3()
                    .pb_4()
                    .child(network::geo_card(i, &s))
                    .into_element()
            }),
        },
        Section {
            label: st.advanced.title,
            icon: ICON_ADVANCED,
            shown: show(&[
                st.advanced.title,
                st.advanced.keywords,
                t().logs.record_level,
                t().groups.probe_settings,
                t().groups.probe_target,
                t().groups.timeout,
            ]),
            build: state(system::advanced),
        },
        Section {
            label: st.folders.title,
            icon: ICON_STORAGE,
            shown: show(&[
                st.folders.title,
                t().studio.migration,
                t().onboarding.reopen,
                t().onboarding.reopen_hint,
                t().onboarding.resume,
                t().onboarding.unfinished_hint,
                "WebDAV",
                t().studio.migration_keywords,
                t().tray.data_folder,
                t().tray.profiles_folder,
                t().tray.app_folder,
                t().files.backup.title,
                t().files.backup.export,
                t().files.backup.restore,
            ]),
            build: Rc::new(move |i: Inputs| system::storage(selected, i).into_element()),
        },
        Section {
            label: t().update.title,
            icon: ICON_UPDATE,
            shown: show(&[
                t().update.title,
                t().update.keywords,
                t().update.auto_check,
                t().update.channel,
                t().update.stable,
                t().update.beta,
            ]),
            build: Rc::new(|_| view().pt_3().pb_4().child(update_controls()).into_element()),
        },
        Section {
            label: st.about.title,
            icon: ICON_ABOUT,
            shown: show(&[
                st.about.title,
                st.about.keywords,
                st.about.license,
                st.about.notices,
                st.about.community,
            ]),
            build: Rc::new(|_| {
                let s = session::status();
                system::about_card(&s.version).into_element()
            }),
        },
    ];
    let shown: Vec<_> = sections
        .into_iter()
        .enumerate()
        .filter(|(_, section)| section.shown)
        .collect();
    let any = !shown.is_empty();
    let searching = !query.is_empty();
    let cards = i.settings_cards.get();
    // Fold mode never reads the card breakpoint, so resizing across it does
    // not rebuild the fold list; the same holds for section bodies below.
    let two_col = cards && i.home_two_col.get();
    let panel = if cards {
        open_cards(shown, two_col, i)
    } else {
        fold_cards(shown, searching, i)
    };
    // The header badge is replaced by search here, so restart and rollback failures need their own line.
    let failure = dynamic(move || {
        let _ = rev.get();
        let s = session::status();
        s.error
            .clone()
            .or_else(|| s.network_error.clone())
            .map(|e| {
                card(text(e).text_size(px(TEXT_SMALL)).text_color(danger_color())).into_element()
            })
    });
    let update_banner = dynamic(move || {
        let _ = rev.get();
        let s = session::status();
        let u = &t().update;
        match s.update.as_ref() {
            clashlite::updater::State::Available(pkg) => Some(
                view()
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
    });
    view()
        .w_full()
        .gap_4()
        .child(failure)
        .child(update_banner)
        .when(any, |v| v.child(panel))
        .when(!any, |v| v.child(card(subtle(st.no_match))))
}
fn section_heading(icon: &'static str, label: &'static str, accented: bool) -> impl IntoElement {
    view()
        .flex_row()
        .items_center()
        .gap_2()
        .child(
            view()
                .text_color(if accented { accent() } else { muted() })
                .child(section_icon(icon)),
        )
        .child(
            text(label)
                .flex_1()
                .number_of_lines(1)
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(px(TEXT_TITLE)),
        )
}
/// Open cards fill the page width. Wide windows balance the cards between two
/// independent columns by content weight so no mid-column gap appears when one
/// side grows, with Update and About anchored at the bottom of the two columns.
fn open_cards(shown: Vec<(usize, Section)>, two_col: bool, i: Inputs) -> AnyElement {
    let mut items = Vec::new();
    let mut pair = Vec::new();
    for (k, section) in shown {
        let card = open_card(k, &section, i);
        if k == UPDATE_INDEX || k == ABOUT_INDEX {
            pair.push((k, card));
        } else {
            items.push((k, card));
        }
    }
    let total = items.len() + pair.len();
    if two_col && total > 1 {
        let mut left = Vec::new();
        let mut right = Vec::new();
        let (mut lh, mut rh) = (0f32, 0f32);
        // Place General (0), Network (2), Geo (5) and Folders (7) in the left
        // column and Startup (1), Security (3), DNS (4) and Advanced (6) in the
        // right column so General and Startup sit side by side at the top while
        // keeping both columns balanced across macOS (Dock), Linux, and Windows (UWP).
        let full = items.len() == UPDATE_INDEX;
        for (k, card) in items {
            let weight = CARD_WEIGHTS[k];
            let use_left = if full {
                matches!(k, 0 | 2 | 5 | 7)
            } else {
                lh <= rh
            };
            if use_left {
                left.push(card);
                lh += weight;
            } else {
                right.push(card);
                rh += weight;
            }
        }
        // Keep Update on the left and About on the right at the bottom of the
        // two columns so no horizontal barrier creates an empty gap above About
        // when the two columns differ in rendered height.
        match pair.len() {
            2 => {
                let mut iter = pair.into_iter();
                let (_, first) = iter.next().unwrap();
                let (_, second) = iter.next().unwrap();
                left.push(first);
                right.push(second);
            }
            1 => {
                let (_, card) = pair.into_iter().next().unwrap();
                if lh <= rh {
                    left.push(card);
                } else {
                    right.push(card);
                }
            }
            _ => {}
        }
        let mut lcol = view().flex_1().min_w(px(0.)).gap_4();
        for card in left {
            lcol = lcol.child(card);
        }
        let mut rcol = view().flex_1().min_w(px(0.)).gap_4();
        for card in right {
            rcol = rcol.child(card);
        }
        return view()
            .key("settings-grid")
            .w_full()
            .flex_row()
            .gap_4()
            .items_start()
            .child(lcol.key("settings-col-left"))
            .child(rcol.key("settings-col-right"))
            .into_element();
    }
    let mut panel = view().key("settings-grid").w_full().gap_3();
    for (_, card) in items.into_iter().chain(pair) {
        panel = panel.child(card);
    }
    panel.into_element()
}
fn open_card(k: usize, section: &Section, i: Inputs) -> View {
    card(
        view()
            .gap_3()
            .child(section_heading(section.icon, section.label, true))
            .child(section_body(i, k, &section.build)),
    )
    .key(format!("settings-card-{k}"))
    .test_id(&format!("settings-card-{k}"))
}
fn section_group(k: usize) -> usize {
    match k {
        0 | 1 => 0,
        2..=5 => 1,
        6 | 7 => 2,
        _ => 3,
    }
}
fn section_group_label(group: usize) -> &'static str {
    let st = &t().settings;
    match group {
        0 => st.group_general,
        1 => st.group_network,
        2 => st.group_data,
        _ => st.group_about,
    }
}
fn section_summary(k: usize, i: Inputs) -> Option<(String, bool)> {
    let s = session::status();
    let st = &t().settings;
    let c = &t().common;
    match k {
        0 => Some((
            match s.prefs.dark {
                Some(false) => st.basic.light,
                Some(true) => st.basic.dark,
                None => st.basic.system,
            }
            .to_owned(),
            false,
        )),
        1 => i
            .login
            .get()
            .map(|on| (if on { c.on } else { c.off }.to_owned(), on)),
        2 => Some((
            s.prefs
                .mixed_port
                .map_or_else(|| st.network.follow_profile.to_owned(), |p| format!(":{p}")),
            false,
        )),
        3 => {
            let count = usize::from(s.prefs.fail_closed) + usize::from(s.prefs.secure_dns);
            if count == 0 {
                Some((c.off.to_owned(), false))
            } else {
                Some((format!("{} ({count})", c.on), true))
            }
        }
        4 => Some((
            if s.dns.custom { c.on } else { c.off }.to_owned(),
            s.dns.custom,
        )),
        6 => Some((s.prefs.probe_target.label().to_owned(), false)),
        8 => match s.update.as_ref() {
            clashlite::updater::State::Available(pkg) | clashlite::updater::State::Ready(pkg) => {
                Some((format!("v{}", pkg.version.trim_start_matches('v')), true))
            }
            _ => Some((format!("v{}", env!("CARGO_PKG_VERSION")), false)),
        },
        _ => None,
    }
}
/// Fold view: groups sections into 4 clear top-level categories (General &
/// startup, Network & security, Advanced & data, Updates & about) with live
/// trailing summaries, while keeping each card in its own reactive region.
fn fold_cards(shown: Vec<(usize, Section)>, searching: bool, i: Inputs) -> AnyElement {
    let mut panel = view().w_full().gap_3();
    let first = shown.first().map(|(k, _)| *k);
    let mut current_group: Option<usize> = None;
    for (k, section) in shown {
        let group = section_group(k);
        if current_group != Some(group) {
            let first_group = current_group.is_none();
            current_group = Some(group);
            panel = panel.child(
                view().when(!first_group, |v| v.pt_2()).px_1().child(
                    text(section_group_label(group))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_size(px(TEXT_SMALL))
                        .text_color(accent()),
                ),
            );
        }
        let open = computed(move || searching || (i.settings_open.get() & (1 << k)) != 0);
        let build = section.build.clone();
        let (label, icon) = (section.label, section.icon);
        let is_first = Some(k) == first;
        let section_card = dynamic(move || {
            let expanded = open.get();
            let toggle = move || {
                animate_next(false);
                i.toggle_settings_section(k);
            };
            let summary = dynamic(move || {
                let _ = i.settings_section_rev[k].get();
                (!expanded)
                    .then(|| section_summary(k, i))
                    .flatten()
                    .map(|(value, highlight)| {
                        text(value)
                            .number_of_lines(1)
                            .text_size(px(TEXT_CAPTION))
                            .text_color(if highlight { accent() } else { muted() })
                    })
            });
            let header = button()
                .on_press(toggle)
                .accessibility_label(label)
                .cursor_pointer()
                .flex_row()
                .items_center()
                .gap_2()
                .h(px(48.))
                .px_4()
                .text_color(ink())
                .hover(|v| v.bg(hover_fill()))
                .active(|v| v.opacity(PRESSED_OPACITY))
                .child(
                    view()
                        .flex_1()
                        .child(section_heading(icon, label, expanded)),
                )
                .child(summary)
                .child(chevron(expanded));
            let mut section_card = view()
                .key(format!("settings-card-{k}"))
                .rounded(px(CARD_RADIUS))
                .border_1()
                .border_color(edge())
                .bg(surface())
                .overflow_hidden()
                .child(header);
            section_card = section_card.test_id(&format!("settings-card-{k}"));
            if expanded {
                let line = view()
                    .when(is_first, |v| v.test_id("settings-header-divider"))
                    .child(divider());
                section_card = section_card
                    .child(line)
                    .child(view().px_4().child(section_body(i, k, &build)));
            }
            section_card
        });
        panel = panel.child(section_card);
    }
    panel.into_element()
}
fn rows_body(rows: Vec<AnyElement>) -> View {
    let mut body = view().py_1();
    for (n, row) in rows.into_iter().enumerate() {
        if n > 0 {
            body = body.child(divider());
        }
        body = body.child(row);
    }
    body
}
fn sub_group(heading: &'static str, rows: Vec<AnyElement>) -> View {
    view()
        .pt_3()
        .child(
            text(heading)
                .number_of_lines(1)
                .font_weight(FontWeight::MEDIUM)
                .text_size(px(TEXT_SMALL))
                .text_color(muted()),
        )
        .child(rows_body(rows))
}

const ICON_GENERAL: &str =
    "M4 21V14M4 10V3M12 21V12M12 8V3M20 21V16M20 12V3M1 14H7M9 8H15M17 16H23";
const ICON_STARTUP: &str = "M12 2V12M18.4 6.6A9 9 0 1 1 5.6 6.6";
const ICON_NETWORK: &str =
    "M12 2A10 10 0 1 0 12 22A10 10 0 1 0 12 2ZM2 12H22M12 2A15 15 0 0 1 12 22A15 15 0 0 1 12 2Z";
const ICON_SECURITY: &str = "M12 22S20 18 20 12V5L12 2L4 5V12C4 18 12 22 12 22Z";
const ICON_DNS: &str = "M3 4H21V10H3ZM3 14H21V20H3ZM7 7H7.01M7 17H7.01";
const ICON_GEO: &str = "M12 22S19 15 19 9A7 7 0 0 0 5 9C5 15 12 22 12 22ZM12 11.5A2.5 2.5 0 1 0 12 6.5A2.5 2.5 0 1 0 12 11.5Z";
const ICON_ADVANCED: &str = "M16 18L22 12L16 6M8 6L2 12L8 18";
const ICON_STORAGE: &str = "M12 8C16.97 8 21 6.66 21 5S16.97 2 12 2S3 3.34 3 5S7.03 8 12 8ZM3 5V19C3 20.66 7.03 22 12 22S21 20.66 21 19V5M3 12C3 13.66 7.03 15 12 15S21 13.66 21 12";
const ICON_UPDATE: &str =
    "M21 12A9 9 0 0 1 5.6 18.4L3 16M3 12A9 9 0 0 1 18.4 5.6L21 8M21 3V8H16M3 21V16H8";
const ICON_ABOUT: &str = "M12 22A10 10 0 1 0 12 2A10 10 0 1 0 12 22ZM12 16V12M12 8H12.01";
fn section_icon(path: &str) -> impl IntoElement {
    svg(nsh_core::element::ImageSrc::svg_markup(&format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="{path}" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/></svg>"#
    )))
    .w(px(16.))
    .h(px(16.))
}
