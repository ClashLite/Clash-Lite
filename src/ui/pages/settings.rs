use super::*;
use crate::ui::features::Tab;
use std::rc::Rc;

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
    let state = |f: fn(Inputs, &crate::service::Status) -> AnyElement| -> Build {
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
            build: state(general),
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
            build: state(startup),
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
            build: Rc::new(move |i| network(i, &session::status(), selected)),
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
            build: state(security),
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
                view().pt_3().pb_4().child(dns_card(i, &s)).into_element()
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
                view().pt_3().pb_4().child(geo_card(i, &s)).into_element()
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
            build: state(advanced),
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
            build: Rc::new(move |i: Inputs| storage(selected, i).into_element()),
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
                about_card(&s.version).into_element()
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
            crate::updater::State::Available(pkg) => Some(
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
                        session::send(Message::Update(crate::updater::Action::Download))
                    }))
                    .into_element(),
            ),
            crate::updater::State::Ready(pkg) => Some(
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
                        session::send(Message::Update(crate::updater::Action::Open))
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
            crate::updater::State::Available(pkg) | crate::updater::State::Ready(pkg) => {
                Some((format!("v{}", pkg.version), true))
            }
            _ => Some((format!("v{}", s.version), false)),
        },
        9 => Some((format!("v{}", s.version), false)),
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
const STARTUP_WINDOW_PNG: &[u8] = include_bytes!("../../../assets/settings/startup-window@3x.png");
const STARTUP_TRAY_PNG: &[u8] = include_bytes!("../../../assets/settings/startup-tray@3x.png");
const THEME_LIGHT_SVG: &str = include_str!("../../../assets/settings/theme-light.svg");
const THEME_DARK_SVG: &str = include_str!("../../../assets/settings/theme-dark.svg");
const THEME_SYSTEM_SVG: &str = include_str!("../../../assets/settings/theme-system.svg");

fn startup_scene_image(tray: bool) -> nsh_core::element::ImageSrc {
    thread_local! {
        static SCENES: std::cell::OnceCell<[nsh_core::element::ImageSrc; 2]> =
            const { std::cell::OnceCell::new() };
    }
    SCENES.with(|cell| {
        let pair = cell.get_or_init(|| {
            let decode = |bytes: &[u8]| {
                let img = image::load_from_memory(bytes)
                    .expect("bundled settings startup illustration")
                    .into_rgba8();
                let (w, h) = img.dimensions();
                nsh_core::element::ImageSrc::rgba(w, h, img.into_raw())
            };
            [decode(STARTUP_WINDOW_PNG), decode(STARTUP_TRAY_PNG)]
        });
        pair[usize::from(tray)].clone()
    })
}

fn theme_preview_markup(choice: Option<bool>, accent_rgb: u32) -> String {
    let raw = match choice {
        Some(false) => THEME_LIGHT_SVG,
        Some(true) => THEME_DARK_SVG,
        None => THEME_SYSTEM_SVG,
    };
    raw.replace("#589dff", &format!("#{accent_rgb:06x}"))
}

fn theme_preview_image(choice: Option<bool>, accent_rgb: u32) -> nsh_core::element::ImageSrc {
    use std::cell::RefCell;
    use std::collections::HashMap;
    thread_local! {
        static CACHE: RefCell<HashMap<(u8, u32), nsh_core::element::ImageSrc>> =
            RefCell::default();
    }
    let kind = match choice {
        Some(false) => 0,
        Some(true) => 1,
        None => 2,
    };
    CACHE.with_borrow_mut(|cache| {
        if let Some(src) = cache.get(&(kind, accent_rgb)) {
            return src.clone();
        }
        if cache.len() >= 24 {
            cache.clear();
        }
        let markup = theme_preview_markup(choice, accent_rgb);
        let src = nsh_core::element::ImageSrc::svg_markup(&markup);
        cache.insert((kind, accent_rgb), src.clone());
        src
    })
}

fn visual_choice_card(
    id: &'static str,
    label: &'static str,
    selected: bool,
    tip: Option<&'static str>,
    size: (f32, f32),
    preview: AnyElement,
    press: impl Fn() + 'static,
) -> impl IntoElement {
    let (width, height) = size;
    button()
        .test_id(id)
        .accessibility_label(label)
        .cursor_pointer()
        .flex_col()
        .items_center()
        .gap(px(10.))
        .w(px(width + 8.))
        .rounded(px(12.))
        .when_some(tip, |b, help| b.tooltip(setting_tip(help)))
        .active(|b| b.opacity(PRESSED_OPACITY))
        .on_press(press)
        .child(
            view()
                .p(px(2.))
                .rounded(px(10.))
                .border(px(2.))
                .border_color(if selected {
                    accent()
                } else {
                    with_alpha(accent(), 0)
                })
                .child(
                    view()
                        .w(px(width))
                        .h(px(height))
                        .rounded(px(8.))
                        .overflow_hidden()
                        .border_1()
                        .border_color(if selected {
                            with_alpha(edge(), 0)
                        } else {
                            edge()
                        })
                        .child(preview),
                ),
        )
        .child(
            text(label)
                .text_size(px(TEXT_BODY))
                .font_weight(if selected {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::MEDIUM
                })
                .text_color(if selected { ink() } else { muted() }),
        )
}

fn theme_selector(current: Option<bool>) -> impl IntoElement {
    let st = &t().settings.basic;
    let accent_rgb = accent_hex();
    let width_bucket = signal(540u16);
    view()
        .w_full()
        .py(px(10.))
        .gap(px(10.))
        .on_layout(move |frame: &nsh_core::Bounds<nsh_core::Points>| {
            let w = frame.size.width.0;
            if w <= 0. {
                return;
            }
            let bucket = ((w / 16.).floor() as u16).max(1) * 16;
            if bucket != width_bucket.get_untracked() {
                width_bucket.set(bucket);
            }
        })
        .child(
            text(st.theme)
                .font_weight(FontWeight::MEDIUM)
                .text_size(px(TEXT_BODY)),
        )
        .child(dynamic(move || {
            let avail = f32::from(width_bucket.get()).min(564.);
            let gap = if avail < 360. { 8. } else { 12. };
            // 3 equal-width cards, each with 8px ring+padding overhead.
            let card_w = ((avail - gap * 2.) / 3. - 8.).clamp(72., 172.);
            let card_h = (card_w * 84. / 180.).round();
            let options = [
                ("theme-choice-light", st.light, Some(false)),
                ("theme-choice-dark", st.dark, Some(true)),
                ("theme-choice-system", st.system, None),
            ];
            let mut row = view().flex_row().flex_wrap().items_start().gap(px(gap));
            for (id, label, value) in options {
                let src = theme_preview_image(value, accent_rgb);
                let preview = svg(src).w(px(card_w)).h(px(card_h)).into_element();
                row = row.child(visual_choice_card(
                    id,
                    label,
                    current == value,
                    None,
                    (card_w, card_h),
                    preview,
                    move || {
                        set_color_scheme(appearance(value));
                        if session::status().prefs.dark != value {
                            session::send(Message::Set(Change::Theme(value)));
                        }
                    },
                ));
            }
            row
        }))
}

fn general(i: Inputs, s: &crate::service::Status) -> AnyElement {
    let st = &t().settings;
    let mut rows = Vec::new();
    #[cfg(target_os = "macos")]
    rows.push(
        setting_toggle(
            st.basic.dock_icon,
            hint(st.basic.dock_icon_hint),
            s.prefs.keep_in_dock,
            true,
            || {
                session::send(Message::Set(Change::KeepInDock(
                    !session::status().prefs.keep_in_dock,
                )))
            },
        )
        .into_element(),
    );
    rows.extend([
        setting_row(t().language.title, None, language_control(s.prefs.language)).into_element(),
        theme_selector(s.prefs.dark).into_element(),
        setting_row(st.basic.accent, None, accent_control(s.prefs.accent, i)).into_element(),
        setting_toggle(
            st.basic.shortcuts,
            hint(if cfg!(target_os = "linux") {
                st.basic.shortcuts_hint_linux
            } else {
                st.basic.shortcuts_hint
            }),
            s.prefs.global_shortcuts,
            true,
            || {
                session::send(Message::Set(Change::GlobalShortcuts(
                    !session::status().prefs.global_shortcuts,
                )))
            },
        )
        .into_element(),
    ]);
    rows_body(rows).into_element()
}
fn accent_control(current: Option<u32>, i: Inputs) -> impl IntoElement {
    let st = &t().settings.basic;
    let active_rgb = current.unwrap_or(crate::preferences::ACCENT_PRESETS[0]);
    let mut swatches = view()
        .flex_row()
        .flex_wrap()
        .items_center()
        .justify_end()
        .gap(px(6.));
    for (idx, rgb) in crate::preferences::ACCENT_PRESETS.into_iter().enumerate() {
        let selected = active_rgb == rgb && (current.is_some() || idx == 0);
        let value = if idx == 0 { None } else { Some(rgb) };
        let swatch = nsh_base::button()
            .w(px(22.))
            .h(px(22.))
            .rounded(px(PILL_RADIUS))
            .bg(AdaptiveColor::rgb(rgb, rgb))
            .border(px(if selected { 2. } else { 1. }))
            .border_color(if selected { ink() } else { edge() })
            .cursor_pointer()
            .on_press(move || {
                i.accent_error.set(false);
                session::send(Message::Set(Change::Accent(value)));
            });
        swatches = swatches.child(swatch);
    }
    let apply_hex = move || {
        let raw = i.accent_hex.get_untracked();
        if raw.trim().is_empty() {
            i.accent_error.set(false);
            session::send(Message::Set(Change::Accent(None)));
            return;
        }
        if let Some(rgb) = crate::preferences::parse_accent_hex(&raw) {
            i.accent_error.set(false);
            session::send(Message::Set(Change::Accent(Some(rgb))));
        } else {
            i.accent_error.set(true);
            i.notify(t().settings.basic.accent_invalid);
        }
    };
    let preview_rgb =
        crate::preferences::parse_accent_hex(&i.accent_hex.get()).unwrap_or(active_rgb);
    let invalid = i.accent_error.get();
    view().gap(px(6.)).items_end().child(swatches).child(
        view()
            .flex_row()
            .flex_wrap()
            .items_center()
            .justify_end()
            .gap(px(6.))
            .child(
                view()
                    .w(px(16.))
                    .h(px(16.))
                    .rounded(px(PILL_RADIUS))
                    .bg(AdaptiveColor::rgb(preview_rgb, preview_rgb))
                    .border_1()
                    .border_color(if invalid { danger_color() } else { edge() }),
            )
            .child(
                view()
                    .w(px(100.))
                    .rounded(px(CONTROL_RADIUS))
                    .when(invalid, |v| v.border_1().border_color(danger_color()))
                    .child(field_submit(i.accent_hex, st.accent_hex, apply_hex)),
            )
            .child(compact(t().common.save, true, apply_hex))
            .when(current.is_some(), |v| {
                v.child(compact(st.accent_reset, true, move || {
                    i.accent_error.set(false);
                    session::send(Message::Set(Change::Accent(None)));
                }))
            }),
    )
}
fn compact_toggle_track(active: bool) -> impl IntoElement {
    view()
        .w(px(34.))
        .h(px(20.))
        .p(px(2.))
        .flex_row()
        .items_center()
        .rounded(px(PILL_RADIUS))
        .bg(if active {
            primary_fill()
        } else {
            tone(0x4a505b, 0xb9c1cd)
        })
        .transition_colors()
        .duration(MOTION_FAST)
        .child(
            view()
                .w(px(16.))
                .h(px(16.))
                .rounded(px(PILL_RADIUS))
                .bg(rgb(0xffffff))
                .transition_transform()
                .duration(MOTION_FAST)
                .ease_out()
                .translate_x(px(if active { 14. } else { 0. })),
        )
}

/// Left-aligned switch row used in Startup preferences so the switch and label
/// share one click target and emit a single action per activation.
fn left_toggle(
    label: &'static str,
    tip: Option<&'static str>,
    active: bool,
    enabled: bool,
    press: impl Fn() + 'static,
) -> impl IntoElement {
    let hover = hover_fill();
    button()
        .accessibility_label(label)
        .flex_row()
        .items_center()
        .gap(px(13.))
        .min_h(px(36.))
        .py(px(4.))
        .px(px(6.))
        .mx(px(-6.))
        .rounded(px(CONTROL_RADIUS))
        .disabled(!enabled)
        .transition()
        .duration(MOTION_FAST)
        .when(enabled, |b| {
            b.cursor_pointer()
                .hover(move |s| s.bg(hover))
                .active(|s| s.opacity(PRESSED_OPACITY))
        })
        .when(!enabled, |b| b.opacity(DISABLED_OPACITY))
        .when_some(tip, |b, help| b.tooltip(setting_tip(help)))
        .on_press(press)
        .child(compact_toggle_track(active))
        .child(
            text(label)
                .flex_1()
                .text_size(px(TEXT_BODY))
                .text_color(ink()),
        )
}

fn startup_group(
    stacked: bool,
    label: &'static str,
    content: impl IntoElement,
) -> impl IntoElement {
    if stacked {
        view()
            .w_full()
            .gap(px(8.))
            .child(
                text(label)
                    .font_weight(FontWeight::MEDIUM)
                    .text_size(px(TEXT_BODY))
                    .text_color(muted()),
            )
            .child(content)
    } else {
        view()
            .w_full()
            .flex_row()
            .items_start()
            .gap(px(10.))
            .child(
                view().w(px(107.)).pt(px(4.)).child(
                    text(label)
                        .font_weight(FontWeight::MEDIUM)
                        .text_size(px(TEXT_BODY))
                        .text_color(muted()),
                ),
            )
            .child(view().flex_1().min_w(px(0.)).child(content))
    }
}

fn startup(i: Inputs, s: &crate::service::Status) -> AnyElement {
    let st = &t().settings;
    let sys = &st.system;
    let silent = s.prefs.silent_start;
    let startup_proxy = s.prefs.startup_proxy;
    let auto_restart = s.prefs.auto_restart;
    let page = s.prefs.page;
    let login = i.login.get();
    let width_bucket = signal(624u16);
    let tray_tip = if cfg!(target_os = "linux") {
        st.startup.silent_hint_linux
    } else {
        st.startup.silent_hint
    };

    view()
        .w_full()
        .max_w(px(624.))
        .py_3()
        .on_layout(move |frame: &nsh_core::Bounds<nsh_core::Points>| {
            let w = frame.size.width.0;
            if w <= 0. {
                return;
            }
            let bucket = ((w / 16.).floor() as u16).max(1) * 16;
            if bucket != width_bucket.get_untracked() {
                width_bucket.set(bucket);
            }
        })
        .child(dynamic(move || {
            let avail = f32::from(width_bucket.get()).min(624.);
            let stacked = avail < 506.;
            let single_col = avail < 300.;
            let right_w = if stacked {
                avail
            } else {
                (avail - 107. - 10.).max(200.)
            };
            let gap = if stacked { 11. } else { 17. };
            let card_outer = if single_col {
                right_w.min(230.)
            } else {
                ((right_w - gap) / 2.).clamp(116., 230.)
            };
            let img_w = (card_outer - 8.).max(96.);
            let img_h = (img_w * 106. / 204.).round();
            let current_page = move || {
                pages()
                    .iter()
                    .find(|(id, _)| *id == page)
                    .map_or("", |(_, label)| *label)
            };

            let window_card = visual_choice_card(
                "startup-choice-window",
                st.startup.show_window,
                !silent,
                None,
                (img_w, img_h),
                image(startup_scene_image(false))
                    .w(px(img_w))
                    .h(px(img_h))
                    .into_element(),
                || {
                    if session::status().prefs.silent_start {
                        session::send(Message::Set(Change::SilentStart(false)));
                    }
                },
            );
            let tray_card = visual_choice_card(
                "startup-choice-tray",
                st.startup.tray_only,
                silent,
                Some(tray_tip),
                (img_w, img_h),
                image(startup_scene_image(true))
                    .w(px(img_w))
                    .h(px(img_h))
                    .into_element(),
                || {
                    if !session::status().prefs.silent_start {
                        session::send(Message::Set(Change::SilentStart(true)));
                    }
                },
            );

            let gallery = if single_col {
                view().gap(px(12.)).child(window_card).child(tray_card)
            } else {
                view()
                    .flex_row()
                    .items_start()
                    .gap(px(gap))
                    .child(window_card)
                    .child(tray_card)
            };

            let start_page_row = view()
                .pt(px(if stacked { 14. } else { 18. }))
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(14.))
                .child(
                    text(if silent {
                        st.startup.when_window_opens
                    } else {
                        st.startup.default_open
                    })
                    .text_size(px(TEXT_BODY))
                    .text_color(muted()),
                )
                .child(
                    dropdown(move || current_page().to_owned())
                        .items(
                            pages()
                                .iter()
                                .map(|(_, label)| nsh_base::SelectItem::new(*label, *label))
                                .collect::<Vec<_>>(),
                        )
                        .value(Some(SharedString::from(current_page())))
                        .on_change(|value: &Option<SharedString>| {
                            if let Some((id, _)) = pages()
                                .iter()
                                .find(|(_, name)| value.as_deref() == Some(*name))
                            {
                                session::send(Message::Set(Change::Open(*id)));
                            }
                        })
                        .w(px(146.)),
                );

            let display_section = startup_group(
                stacked,
                st.startup.window_display,
                view().child(gallery).child(start_page_row),
            );

            let behavior_section = startup_group(
                stacked,
                st.startup.behavior,
                view()
                    .gap(px(6.))
                    .child(left_toggle(
                        sys.login,
                        Some(sys.login_hint),
                        login.unwrap_or(false),
                        login.is_some(),
                        move || i.toggle_login(),
                    ))
                    .child(left_toggle(
                        sys.startup_proxy,
                        Some(sys.startup_proxy_hint),
                        startup_proxy,
                        crate::network::supported(),
                        || {
                            session::send(Message::Set(Change::StartupProxy(
                                !session::status().prefs.startup_proxy,
                            )))
                        },
                    )),
            );

            let recovery_section = startup_group(
                stacked,
                st.startup.recovery,
                view()
                    .gap(px(2.))
                    .child(left_toggle(
                        sys.auto_restart,
                        None,
                        auto_restart,
                        true,
                        || {
                            session::send(Message::Set(Change::AutoRestart(
                                !session::status().prefs.auto_restart,
                            )))
                        },
                    ))
                    .child(
                        view().pl(px(47.)).child(
                            text(sys.auto_restart_hint)
                                .text_size(px(TEXT_SMALL))
                                .text_color(muted()),
                        ),
                    ),
            );

            view()
                .w_full()
                .child(display_section)
                .child(view().py(px(16.)).child(divider()))
                .child(behavior_section)
                .child(view().py(px(16.)).child(divider()))
                .child(recovery_section)
        }))
        .into_element()
}
/// What the system proxy switch changes on this platform and desktop.
fn proxy_hint() -> &'static str {
    let n = &t().settings.network;
    if cfg!(windows) {
        n.proxy_windows
    } else if cfg!(target_os = "macos") {
        n.proxy_mac
    } else if crate::network::experimental() {
        n.proxy_experimental
    } else if crate::network::supported() {
        n.proxy_linux
    } else {
        n.proxy_unsupported
    }
}
fn tun_hint() -> &'static str {
    let n = &t().settings.network;
    if cfg!(windows) {
        n.tun_windows
    } else if cfg!(target_os = "macos") {
        n.tun_mac
    } else {
        n.tun_linux
    }
}
fn network(i: Inputs, s: &crate::service::Status, selected: Signal<Option<Tab>>) -> AnyElement {
    let st = &t().settings;
    let mut takeover = Vec::new();
    for (key, label, active, detail) in [
        (
            "system",
            t().common.system_proxy,
            s.network.system(),
            proxy_hint(),
        ),
        ("tun", st.system.tun, s.network.tun(), tun_hint()),
    ] {
        if key == "tun" && !crate::network::tun_supported() {
            continue;
        }
        takeover.push(
            setting_toggle(
                label,
                hint(detail).with_status(match key {
                    "tun" if !active && cfg!(windows) => Some(st.admin_needed),
                    "tun" if !active => Some(st.authorization),
                    "system" if !crate::network::supported() || crate::network::experimental() => {
                        Some(detail)
                    }
                    "system" if !active && cfg!(target_os = "macos") => Some(st.authorization),
                    _ => None,
                }),
                active,
                commands::can_toggle(s, key, active),
                move || {
                    if let Some(msg) = commands::command(key, &session::status()) {
                        session::send(msg);
                    }
                },
            )
            .into_element(),
        );
    }
    if crate::network::supported() {
        takeover.push(bypass_row(i, s));
    }
    takeover.push(
        setting_nav(t().studio.network, move || selected.set(Some(Tab::Network))).into_element(),
    );
    let port = i.port;
    let saved = s
        .prefs
        .mixed_port
        .map(|p| p.to_string())
        .unwrap_or_default();
    let settled = s.phase != Phase::Starting;
    let listening = (s.phase == Phase::Running)
        .then(|| st.network.listening(s.endpoint.replace("127.0.0.1:", "")));
    let port_row = view()
        .child(setting_row(
            st.network.port,
            listening,
            view()
                .w(px(150.))
                .flex_row()
                .child(field(port, st.network.follow_profile)),
        ))
        .child(dynamic(move || {
            view().gap_2().when(port.get() != saved, |v| {
                v.pb_2()
                    .child(subtle(t().settings.network.port_hint))
                    .child(
                        view()
                            .flex_row()
                            .gap_2()
                            .justify_end()
                            .child(action(t().common.cancel, true, {
                                let original = saved.clone();
                                move || {
                                    port.set(original.clone());
                                    i.port_error.set(false);
                                }
                            }))
                            .child(primary_action(
                                t().settings.network.save_port,
                                settled,
                                move || {
                                    let raw = port.get_untracked();
                                    let raw = raw.trim();
                                    let parsed = (raw.len() <= 5
                                        && raw.bytes().all(|c| c.is_ascii_digit()))
                                    .then(|| raw.parse().ok())
                                    .flatten();
                                    let err = !raw.is_empty() && parsed.is_none();
                                    i.port_error.set(err);
                                    if !err {
                                        session::send(Message::Set(Change::MixedPort(parsed)));
                                    }
                                },
                            )),
                    )
            })
        }))
        .when(i.port_error.get(), |v| {
            v.child(warning(st.network.port_invalid))
        });
    view()
        .pb_1()
        .child(sub_group(st.network.takeover, takeover))
        .child(divider())
        .child(sub_group(
            st.network.ports,
            vec![
                port_row.into_element(),
                setting_toggle(
                    st.network.fallback,
                    hint(st.network.fallback_hint),
                    s.prefs.fallback,
                    true,
                    || {
                        session::send(Message::Set(Change::Fallback(
                            !session::status().prefs.fallback,
                        )))
                    },
                )
                .into_element(),
                setting_toggle(
                    st.network.allow_lan,
                    if s.prefs.allow_lan {
                        SettingHint::from(Some(lan_hint(s)))
                    } else {
                        hint(st.lan.off).restart(s.phase == Phase::Running)
                    },
                    s.prefs.allow_lan,
                    !s.library.busy && s.phase != Phase::Starting,
                    || {
                        session::send(Message::Set(Change::AllowLan(
                            !session::status().prefs.allow_lan,
                        )))
                    },
                )
                .into_element(),
                setting_toggle(
                    st.network.ipv6,
                    hint(st.network.ipv6_hint).restart(s.phase == Phase::Running),
                    s.prefs.ipv6,
                    !s.library.busy && s.phase != Phase::Starting,
                    || session::send(Message::Set(Change::Ipv6(!session::status().prefs.ipv6))),
                )
                .into_element(),
                setting_toggle(
                    st.network.sniffer,
                    hint(st.network.sniffer_hint).restart(s.phase == Phase::Running),
                    s.prefs.sniffer,
                    !s.library.busy && s.phase != Phase::Starting,
                    || {
                        session::send(Message::Set(Change::Sniffer(
                            !session::status().prefs.sniffer,
                        )))
                    },
                )
                .into_element(),
            ],
        ))
        .into_element()
}
/// Hosts that skip the system proxy; saving re-applies a system proxy that is on.
fn bypass_row(i: Inputs, s: &crate::service::Status) -> AnyElement {
    let n = &t().settings.network;
    let value = i.bypass;
    let saved = s.bypass.join(", ");
    let active = s.network.system();
    let ready =
        s.phase != Phase::Starting && !s.proxy_authorizing && !s.tun_authorizing && !s.recovery;
    view()
        .child(setting_row(
            n.bypass,
            hint(if cfg!(windows) {
                n.bypass_hint_windows
            } else {
                n.bypass_hint_linux
            }),
            view()
                .w(px(240.))
                .flex_row()
                .child(field(value, n.bypass_placeholder)),
        ))
        .child(dynamic(move || {
            view().when(value.get() != saved, |v| {
                let v = v.when(active, |v| v.child(subtle(n.bypass_apply)));
                v.pb_2().child(
                    view()
                        .flex_row()
                        .gap_2()
                        .justify_end()
                        .child(action(t().common.cancel, true, {
                            let original = saved.clone();
                            move || {
                                value.set(original.clone());
                                i.bypass_error.set(false);
                            }
                        }))
                        .child(primary_action(t().common.save, ready, move || {
                            match crate::network::parse_bypass(&value.get_untracked()) {
                                Ok(list) => {
                                    i.bypass_error.set(false);
                                    session::send(Message::Bypass(list));
                                }
                                Err(_) => i.bypass_error.set(true),
                            }
                        })),
                )
            })
        }))
        .when(i.bypass_error.get(), |v| v.child(warning(n.bypass_invalid)))
        .into_element()
}
/// A destructive change waits under its row for a second, explicit press.
fn confirm(
    message: &'static str,
    apply: &'static str,
    cancel: impl Fn() + 'static,
    ok: impl Fn() + 'static,
) -> impl IntoElement {
    view()
        .gap_2()
        .pb_2()
        .child(
            text(message)
                .text_size(px(TEXT_CAPTION))
                .text_color(warn_color()),
        )
        .child(
            view()
                .flex_row()
                .gap_2()
                .justify_end()
                .child(action(t().common.cancel, true, cancel))
                .child(danger_action(apply, true, ok)),
        )
}
fn security(i: Inputs, s: &crate::service::Status) -> AnyElement {
    let st = &t().settings.system;
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut rows = vec![
        view()
            .child(setting_toggle(
                st.fail_closed,
                hint(st.fail_closed_hint),
                s.prefs.fail_closed,
                crate::network::supported(),
                move || {
                    if session::status().prefs.fail_closed {
                        i.confirm_fail_open.set(true);
                    } else {
                        session::send(Message::Set(Change::FailClosed(true)));
                    }
                },
            ))
            .when(s.prefs.fail_closed && i.confirm_fail_open.get(), |v| {
                v.child(confirm(
                    st.fail_closed_confirm,
                    st.fail_closed_disable,
                    move || i.confirm_fail_open.set(false),
                    move || {
                        i.confirm_fail_open.set(false);
                        session::send(Message::Set(Change::FailClosed(false)));
                    },
                ))
            })
            .into_element(),
        setting_toggle(
            st.secure_dns,
            if s.dns.custom {
                hint(st.secure_dns_hint).with_status(Some(t().settings.dns.custom_priority))
            } else {
                hint(st.secure_dns_hint).restart(s.phase == Phase::Running)
            },
            s.prefs.secure_dns,
            !s.library.busy && s.phase != Phase::Starting && !s.dns.custom,
            || {
                session::send(Message::Set(Change::SecureDns(
                    !session::status().prefs.secure_dns,
                )))
            },
        )
        .into_element(),
    ];
    #[cfg(unix)]
    {
        let enabled = s.prefs.vault.is_some();
        let previous = s.prefs.previous_vault;
        let busy = s.library.busy;
        rows.push(
            view()
                .child(setting_toggle(
                    st.vault,
                    hint(if cfg!(target_os = "macos") {
                        st.vault_mac
                    } else {
                        st.vault_linux
                    }),
                    enabled,
                    !busy && !i.vault_busy.get(),
                    move || {
                        if enabled {
                            i.vault_off.set(true);
                            return;
                        }
                        i.vault_busy.set(true);
                        let (tx, rx) = async_channel::bounded(1);
                        std::thread::spawn(move || {
                            let _ = tx.send_blocking(crate::subscriptions::vault::create(previous));
                        });
                        run_task(i.owner, async move {
                            let created = rx.recv().await;
                            i.vault_busy.set(false);
                            match created {
                                Ok(Ok(id)) => session::send(Message::Set(Change::Vault(Some(id)))),
                                _ => i.notify(t().settings.system.vault_unavailable),
                            }
                        });
                    },
                ))
                .when(enabled && i.vault_off.get() && !busy, |v| {
                    v.child(confirm(
                        st.vault_off_confirm,
                        st.vault_off_apply,
                        move || i.vault_off.set(false),
                        move || {
                            i.vault_off.set(false);
                            session::send(Message::Set(Change::Vault(None)));
                        },
                    ))
                })
                .into_element(),
        );
    }
    rows_body(rows).into_element()
}
fn advanced(i: Inputs, s: &crate::service::Status) -> AnyElement {
    let gt = &t().groups;
    let at = &t().settings.advanced;
    let prefs = s.prefs;
    let idle = !s.testing();
    let settled = !s.library.busy && s.phase != Phase::Starting;
    let reset = view()
        .child(setting_row(
            at.reset,
            Some(at.reset_hint.to_owned()),
            danger_action(at.reset_action, settled, move || i.confirm_reset.set(true)),
        ))
        .when(i.confirm_reset.get() && settled, |v| {
            v.child(confirm(
                at.reset_confirm,
                at.reset_action,
                move || i.confirm_reset.set(false),
                move || {
                    i.confirm_reset.set(false);
                    i.port.set(String::new());
                    session::send(Message::Set(Change::Reset));
                    session::send(Message::Bypass(Vec::new()));
                    i.notify(t().settings.advanced.reset_done);
                },
            ))
        });
    let mut rows = vec![
        setting_row(
            t().logs.record_level,
            hint(t().settings.advanced.core_log_hint),
            options_bar(
                crate::logs::Level::ALL.map(|level| (level.label().to_owned(), level)),
                prefs.core_log,
                true,
                |level| session::send(Message::Set(Change::CoreLog(level))),
            ),
        )
        .into_element(),
        setting_row(
            gt.probe_target,
            hint(t().settings.advanced.probe_hint),
            segmented_bar(
                crate::proxy::ProbeTarget::ALL
                    .into_iter()
                    .map(|target| {
                        segment_button_with_icon(
                            target.label(),
                            Some(icons::probe_mark(i, target, 16.)),
                            prefs.probe_target == target,
                            idle,
                            move || {
                                let ms = session::status().prefs.probe_timeout_ms;
                                session::send(Message::Set(Change::Probe(target, ms)));
                            },
                        )
                        .into_element()
                    })
                    .collect(),
            ),
        )
        .into_element(),
        setting_row(
            gt.timeout,
            None,
            options_bar(
                crate::proxy::PROBE_TIMEOUTS.map(|ms| (format!("{} s", f32::from(ms) / 1000.), ms)),
                prefs.probe_timeout_ms,
                idle,
                |ms| {
                    let target = session::status().prefs.probe_target;
                    session::send(Message::Set(Change::Probe(target, ms)))
                },
            ),
        )
        .into_element(),
    ];
    #[cfg(windows)]
    rows.push(
        setting_row(
            at.uwp,
            hint(at.uwp_hint).with_status(Some(t().settings.admin_needed)),
            action(at.uwp_action, !i.loopback_busy.get(), move || {
                i.loopback_busy.set(true);
                let (tx, rx) = async_channel::bounded(1);
                std::thread::spawn(move || {
                    let _ = tx.send_blocking(crate::platform::exempt_loopback());
                });
                run_task(i.owner, async move {
                    let result = rx.recv().await;
                    i.loopback_busy.set(false);
                    let at = &t().settings.advanced;
                    use crate::platform::Loopback;
                    let msg = match result {
                        Ok(Ok(Loopback::Exempted)) => at.uwp_done,
                        Ok(Ok(Loopback::NoApps)) => at.uwp_none,
                        Ok(Ok(Loopback::Cancelled)) => at.uwp_cancelled,
                        Ok(Ok(Loopback::Partial)) => at.uwp_partial,
                        Ok(Err(e)) => e,
                        Err(_) => at.uwp_failed,
                    };
                    i.notify(msg);
                });
            }),
        )
        .into_element(),
    );
    rows.push(
        setting_row(
            at.view_config,
            hint(at.view_config_hint),
            action(at.view_config_action, !s.yaml.is_empty(), move || {
                let (tx, rx) = async_channel::bounded(1);
                session::send(Message::RenderConfig(tx));
                run_task(i.owner, async move {
                    match rx.recv().await {
                        Ok(Ok(yaml)) => i.generated_config.set(Some(yaml)),
                        Ok(Err(e)) => i.notify(&e),
                        Err(_) => i.notify(t().settings.advanced.view_config_empty),
                    }
                });
            }),
        )
        .into_element(),
    );
    rows.push(reset.into_element());
    let viewer = i.generated_config.get().map(|yaml| {
        let copy_text = yaml.clone();
        popup(
            view()
                .gap_3()
                .child(title(at.view_config_title))
                .child(
                    scroll()
                        .max_h(px(360.))
                        .p_3()
                        .rounded(px(CONTROL_RADIUS))
                        .bg(surface_alt())
                        .child(text(yaml).text_size(px(TEXT_CAPTION))),
                )
                .child(dialog_footer(vec![
                    action(at.view_config_copy, true, move || {
                        let text = copy_text.clone();
                        run_task(i.owner, async move {
                            let _ = nsh_core::element::set_clipboard_text(text).await;
                            i.notify(t().settings.advanced.view_config_copied);
                        });
                    })
                    .into_element(),
                    primary_action(t().common.close, true, move || i.generated_config.set(None))
                        .into_element(),
                ])),
            move || i.generated_config.set(None),
        )
    });
    view()
        .child(rows_body(rows))
        .when_some(viewer, |v, p| v.child(p))
        .into_element()
}
fn storage(selected: Signal<Option<Tab>>, i: Inputs) -> impl IntoElement {
    let mut rows: Vec<_> = [
        (t().tray.data_folder, "data"),
        (t().tray.profiles_folder, "profiles"),
        (t().tray.app_folder, "bin"),
    ]
    .into_iter()
    .map(|(label, key)| setting_nav(label, move || reveal(key)).into_element())
    .collect();
    rows.insert(
        0,
        setting_nav(t().studio.migration, move || {
            selected.set(Some(Tab::Migration))
        })
        .into_element(),
    );
    // The guide is a page of its own and can be reopened any time; it does not replace
    // the migration panel next to it. An import that is not finished continues where it
    // stopped instead of starting over.
    let resume = crate::features::onboarding::unfinished();
    rows.insert(
        1,
        setting_nav(
            if resume {
                t().onboarding.resume
            } else {
                t().onboarding.reopen
            },
            move || {
                crate::ui::features::open_onboarding(&i, i.page, !resume);
            },
        )
        .into_element(),
    );
    let s = session::status();
    let ready = !s.library.busy && s.phase != Phase::Starting;
    view()
        .child(rows_body(rows))
        .child(divider())
        .child(super::library::backup_controls(i, ready))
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
/// Wide enough for the longest page and language names in every locale.
const SETTING_CHOICE_WIDTH: f32 = 156.;
const SOURCE_URL: &str = "https://github.com/ClashLite/Clash-Lite";
const RELEASES_URL: &str = "https://github.com/ClashLite/Clash-Lite/releases";
const WEBSITE_URL: &str = "https://clashlite.github.io/ClashLite-web/";
const COMMUNITY_URL: &str = "https://t.me/+aDylVteIMMJhZGU1";
/// Bundled programs and assets whose licenses ask to be credited where users can see them.
const NOTICES: [(&str, &str); 5] = [
    ("Concord", "GPL-3.0-or-later"),
    ("Lucide", "ISC"),
    ("Twemoji", "CC-BY 4.0"),
    ("Devicon", "MIT"),
    ("Simple Icons", "CC0 1.0"),
];
/// A label/value row in the About card, padded like the Settings rows above it.
fn about_info_row(label: impl Into<String>, value: impl Into<String>) -> AnyElement {
    view()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_3()
        .py(px(10.))
        .child(text(label.into()))
        .child(
            text(value.into())
                .text_size(px(TEXT_SMALL))
                .text_color(muted()),
        )
        .into_element()
}
fn about_card(core_version: &str) -> impl IntoElement {
    let a = &t().settings.about;
    let link = |label: &'static str, url: &'static str| {
        action(label, true, move || commands::open_url(url))
    };
    let core = if core_version.is_empty() {
        "—".to_owned()
    } else {
        format!("Concord {core_version}")
    };
    let details = rows_body(vec![
        about_info_row(a.core, core),
        about_info_row(
            a.ui,
            format!("NSH {}", nsh_core::element::description::VERSION),
        ),
        about_info_row(a.license, "PolyForm Noncommercial 1.0.0"),
    ]);
    let notices = view().gap_2().child(title(a.notices)).child(rows_body(
        NOTICES
            .into_iter()
            .map(|(name, license)| about_info_row(name, license))
            .collect(),
    ));
    view()
        .pt_3()
        .pb_4()
        .gap_3()
        .child(
            view()
                .flex_row()
                .items_center()
                .gap_3()
                .child(
                    svg(nsh_core::element::ImageSrc::svg_markup(LOGO))
                        .w(px(44.))
                        .h(px(44.)),
                )
                .child(
                    view()
                        .flex_1()
                        .gap(px(2.))
                        .child(
                            text("Clash Lite")
                                .text_size(px(TEXT_TITLE))
                                .font_weight(FontWeight::BOLD),
                        )
                        .child(subtle(a.tagline)),
                )
                .child(status_badge(
                    a.version(env!("CARGO_PKG_VERSION")),
                    accent(),
                    false,
                )),
        )
        .child(details)
        .child(subtle(a.license_note))
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .gap_2()
                .child(link(a.source, SOURCE_URL))
                .child(link(a.website, WEBSITE_URL))
                .child(link(a.community, COMMUNITY_URL))
                .child(link(t().update.releases, RELEASES_URL)),
        )
        .child(divider())
        .child(notices)
}
fn language_control(choice: crate::i18n::Language) -> impl IntoElement {
    use crate::i18n::{Language, languages};
    let mut options = vec![(Language::SYSTEM, t().language.follow_system)];
    options.extend(languages().map(|(tag, name)| (Language::fixed(tag), name)));
    let current = options
        .iter()
        .find(|(value, _)| *value == choice)
        .map_or(t().language.follow_system, |(_, name)| *name);
    view()
        .flex_row()
        .items_center()
        .gap_2()
        .child(emoji(language_flag(choice.tag()), 18.))
        .child(
            dropdown(move || current.to_owned())
                .items(
                    options
                        .iter()
                        .map(|(_, name)| nsh_base::SelectItem::new(*name, *name))
                        .collect::<Vec<_>>(),
                )
                .value(Some(SharedString::from(current)))
                .on_change(move |value: &Option<SharedString>| {
                    if let Some((lang, _)) = options
                        .iter()
                        .find(|(_, name)| value.as_deref() == Some(*name))
                    {
                        session::send(Message::Set(Change::Language(*lang)))
                    }
                })
                .w(px(SETTING_CHOICE_WIDTH)),
        )
}
/// Flags are emoji text, kept out of the translations so every locale shows the same set.
fn language_flag(tag: Option<&str>) -> &'static str {
    match tag {
        Some("zh-CN") => "🇨🇳",
        Some("en") => "🇺🇸",
        _ => "🌐",
    }
}
fn lan_hint(s: &crate::service::Status) -> String {
    let lan = &t().settings.lan;
    let state = match (
        s.phase == Phase::Running,
        crate::core::lan_address(),
        s.http_port,
    ) {
        (true, Some(ip), Some(port)) => lan.address(ip, port),
        _ => lan.pending.into(),
    };
    format!("{state}{}", lan.private_only)
}
impl Inputs {
    pub(in crate::ui) fn reset_dns(self, dns: &crate::dns::Settings) {
        self.dns_main
            .set(crate::dns::format_servers(&dns.nameserver));
        self.dns_fallback
            .set(crate::dns::format_servers(&dns.fallback));
        self.dns_policy.set(crate::dns::format_policy(&dns.policy));
        self.dns_filter
            .set(crate::dns::format_filter(&dns.fake_ip_filter));
        self.dns_error.set(String::new());
    }
    fn edited_dns(self, base: &crate::dns::Settings) -> Result<crate::dns::Settings, &'static str> {
        let next = crate::dns::Settings {
            custom: base.custom,
            nameserver: crate::dns::parse_servers(&self.dns_main.get_untracked())?,
            fallback: crate::dns::parse_servers(&self.dns_fallback.get_untracked())?,
            policy: crate::dns::parse_policy(&self.dns_policy.get_untracked())?,
            fake_ip: base.fake_ip,
            fake_ip_filter: crate::dns::parse_filter(&self.dns_filter.get_untracked())?,
            advanced: base.advanced.clone(),
        };
        next.validate()?;
        Ok(next)
    }
}
fn labeled_field(
    label: &'static str,
    value: Signal<String>,
    hint: &'static str,
) -> impl IntoElement {
    view()
        .flex_row()
        .items_center()
        .gap_2()
        .child(text(label).w(px(104.)))
        .child(field(value, hint))
}
fn dns_card(i: Inputs, s: &crate::service::Status) -> impl IntoElement {
    let saved = s.dns.clone();
    let running = s.phase == Phase::Running;
    let ready = !s.library.busy && s.phase != Phase::Starting;
    let d = &t().settings.dns;
    let mut body = view().gap_3().child(setting_toggle(
        d.custom,
        hint(if saved.custom {
            d.custom_on
        } else {
            d.custom_off
        })
        .with_status(
            match (!saved.custom && i.dns_main.get().trim().is_empty(), running) {
                (true, true) => Some(d.main_restart),
                (true, false) => Some(d.main_needed),
                (false, true) => Some(t().settings.restart_notice),
                _ => None,
            },
        ),
        saved.custom,
        ready,
        {
            let saved = saved.clone();
            move || {
                if saved.custom {
                    session::send(Message::Dns(crate::dns::Settings {
                        custom: false,
                        ..saved.clone()
                    }));
                    return;
                }
                match i.edited_dns(&crate::dns::Settings {
                    custom: true,
                    ..saved.clone()
                }) {
                    Ok(next) => {
                        i.dns_error.set(String::new());
                        session::send(Message::Dns(next));
                    }
                    Err(e) => i.dns_error.set(e.into()),
                }
            }
        },
    ));
    body = body
        .child(labeled_field(
            d.main,
            i.dns_main,
            "223.5.5.5, https://dns.example/dns-query",
        ))
        .child(labeled_field(d.fallback, i.dns_fallback, d.optional))
        .child(labeled_field(
            d.policy,
            i.dns_policy,
            "+.corp.example=192.0.2.1; geosite:cn=223.5.5.5",
        ))
        .child(labeled_field(
            d.fake_ip_filter,
            i.dns_filter,
            "*.lan, +.local, time.*.com",
        ));
    if crate::dns::FAKE_IP_SUPPORTED {
        let fake = saved.fake_ip;
        let base = saved.clone();
        body = body.child(setting_toggle(
            d.fake_ip,
            hint(d.fake_ip_hint).with_status(if !saved.custom {
                Some(d.custom_needed)
            } else if running {
                Some(t().settings.restart_notice)
            } else {
                None
            }),
            fake,
            ready && saved.custom,
            move || {
                session::send(Message::Dns(crate::dns::Settings {
                    fake_ip: !fake,
                    ..base.clone()
                }))
            },
        ));
    }
    let edited = i.dns_main.get() != crate::dns::format_servers(&saved.nameserver)
        || i.dns_fallback.get() != crate::dns::format_servers(&saved.fallback)
        || i.dns_policy.get() != crate::dns::format_policy(&saved.policy)
        || i.dns_filter.get() != crate::dns::format_filter(&saved.fake_ip_filter);
    let error = i.dns_error.get();
    body.when(!error.is_empty(), |v| v.child(warning(error)))
        .child(
            view()
                .flex_row()
                .gap_2()
                .justify_end()
                .when(edited, |v| {
                    let original = saved.clone();
                    let base = saved.clone();
                    v.child(action(t().common.cancel, true, move || {
                        i.reset_dns(&original)
                    }))
                    .child(primary_action(d.save, ready, move || {
                        match i.edited_dns(&base) {
                            Ok(next) => {
                                i.dns_error.set(String::new());
                                session::send(Message::Dns(next));
                            }
                            Err(e) => i.dns_error.set(e.into()),
                        }
                    }))
                })
                .child(action(d.flush, running, || {
                    session::send(Message::FlushDns)
                })),
        )
}
#[test]
fn settings_illustrations_load_and_rasterize() {
    for bytes in [STARTUP_WINDOW_PNG, STARTUP_TRAY_PNG] {
        let img = image::load_from_memory(bytes).expect("decode startup png");
        assert_eq!((img.width(), img.height()), (612, 318));
    }
    let accent = 0x1689fa;
    let mut rendered = Vec::new();
    for choice in [Some(false), Some(true), None] {
        let markup = theme_preview_markup(choice, accent);
        assert!(!markup.contains("#589dff"));
        assert!(markup.contains("#1689fa"));
        let raster = nsh_core::svg::rasterize(markup.as_bytes(), 180).expect("rasterize theme svg");
        assert_eq!(raster.width, 180);
        assert!(raster.height >= 80);
        let img = image::RgbaImage::from_raw(raster.width, raster.height, raster.pixels)
            .expect("theme raster dimensions");
        rendered.push(img);
    }
    // Verify light is bright, dark is dark, and system splits light on left / dark on right.
    let luma = |px: &image::Rgba<u8>| u16::from(px[0]) + u16::from(px[1]) + u16::from(px[2]);
    let light_left = luma(rendered[0].get_pixel(20, 42));
    let dark_right = luma(rendered[1].get_pixel(160, 42));
    let sys_left = luma(rendered[2].get_pixel(20, 42));
    let sys_right = luma(rendered[2].get_pixel(160, 42));
    assert!(
        light_left > 500,
        "light theme should be bright: {light_left}"
    );
    assert!(dark_right < 300, "dark theme should be dark: {dark_right}");
    assert!(
        sys_left > 500,
        "system left half should be light: {sys_left}"
    );
    assert!(
        sys_right < 300,
        "system right half should be dark: {sys_right}"
    );
}

#[test]
fn every_language_flag_is_in_the_bundled_font() {
    let kept: Vec<_> = include_str!("../../../assets/emoji/emoji.txt")
        .lines()
        .map(|l| l.split('#').next().unwrap_or_default().trim())
        .filter(|l| !l.is_empty())
        .collect();
    let globe = language_flag(None);
    assert!(kept.contains(&globe));
    for (tag, _) in crate::i18n::languages() {
        let flag = language_flag(Some(tag));
        assert_ne!(flag, globe, "{tag} needs a flag");
        assert!(kept.contains(&flag), "{tag}: {flag} is not in emoji.txt");
    }
}

fn geo_card(i: Inputs, s: &crate::service::Status) -> impl IntoElement {
    use crate::service::GeoRequest;
    let g = &t().geo;
    let state = s.geo.clone();
    let meta = &state.meta;
    let status = if meta.updated == 0 {
        g.bundled.to_owned()
    } else {
        let (y, m, d) = crate::logs::civil((meta.updated / 86400) as i64);
        g.updated(format!("{y}-{m:02}-{d:02}"))
    };
    let (site, mmdb) = (meta.site_url.clone(), meta.mmdb_url.clone());
    let custom: Vec<String> = [&site, &mmdb]
        .into_iter()
        .filter(|u| !u.is_empty())
        .cloned()
        .collect();
    // Blank fields keep the saved sources, so a later update needn't retype them.
    let source = |typed: String, saved: &str| {
        let typed = typed.trim().to_owned();
        if typed.is_empty() {
            saved.to_owned()
        } else {
            typed
        }
    };
    view()
        .gap_3()
        .child(
            view()
                .flex_row()
                .items_center()
                .gap_3()
                .child(view().flex_1().child(subtle(g.hint)))
                .child(status_badge(status, muted(), false)),
        )
        .child(setting_row(
            g.schedule,
            hint(g.schedule_hint),
            segmented_bar(
                [(0, g.off), (1, g.daily), (7, g.weekly), (30, g.monthly)]
                    .into_iter()
                    .map(|(days, label)| {
                        segment_button(label, s.prefs.geo_days == days, !state.busy, move || {
                            session::send(Message::Set(Change::GeoDays(days)))
                        })
                        .into_element()
                    })
                    .collect(),
            ),
        ))
        .child(view().flex_row().child(field(i.geo_site, g.site_url)))
        .child(view().flex_row().child(field(i.geo_mmdb, g.mmdb_url)))
        .when(!custom.is_empty(), |v| {
            v.child(subtle(custom.join("  ·  ")))
        })
        .child(
            view()
                .flex_row()
                .gap_2()
                .child(primary_action(
                    if state.busy { g.updating } else { g.update },
                    !state.busy,
                    move || {
                        session::send(Message::Geo(GeoRequest::Update {
                            site: source(i.geo_site.get_untracked(), &site),
                            mmdb: source(i.geo_mmdb.get_untracked(), &mmdb),
                        }))
                    },
                ))
                .child(action(g.reset, !state.busy && meta.updated != 0, || {
                    session::send(Message::Geo(GeoRequest::Reset))
                })),
        )
}
