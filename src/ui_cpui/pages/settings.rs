//! Settings page (all six tabs): static counterpart of
//! `src/ui/pages/settings.rs` + `system.rs` + `network.rs`.
//!
//! Draft state lives in `CpuiApp::drafts`: the dedicated text fields are
//! seeded from the saved status whenever a saved-value signature changes
//! (see [`seed_drafts`]), and the small extras the shared `Drafts` struct
//! has no named field for (geo sources, confirmations, policy-modal rows,
//! flags) live in `drafts.shortcut_texts` under `settings:`-style keys.

use crate::ui_cpui::components as c;
use crate::ui_cpui::theme::Palette;
use crate::ui_cpui::{CpuiApp, toast::ToastLevel};
use crate::ui_shared::{ids, tokens};
use clashlite::preferences::{Change, Page, ShortcutAction, ShortcutKey, UiBackend};
use clashlite::service::{Message, Phase};
use cpui::{Color, FileDialog, Gradient, Place, Rect, Sizing, Style, Ui};
use std::cell::RefCell;

thread_local! {
    static CONFIG_PENDING: RefCell<
        Option<async_channel::Receiver<Result<String, String>>>,
    > = const { RefCell::new(None) };
}

const THEME_LIGHT_SVG: &str = include_str!("../../../assets/settings/theme-light.svg");
const THEME_DARK_SVG: &str = include_str!("../../../assets/settings/theme-dark.svg");
const THEME_SYSTEM_SVG: &str = include_str!("../../../assets/settings/theme-system.svg");
const ABOUT_SCENE_LIGHT: &str = include_str!("../../../assets/settings/about-scene-light.svg");
const ABOUT_SCENE_DARK: &str = include_str!("../../../assets/settings/about-scene-dark.svg");
const LOGO: &str = include_str!("../../../icons/icon.svg");
const ICON_UPDATE_REFRESH: &str = include_str!("../../../assets/ui/refresh.svg");
const ICON_UPDATE_CHECK: &str = include_str!("../../../assets/ui/check.svg");
const ICON_UPDATE_DOWNLOAD: &str = include_str!("../../../assets/ui/download.svg");

const ICON_APPEARANCE: &str = r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linejoin="round" stroke-linecap="round"><path d="M2 7l10-5 10 5-10 5zM2 12l10 5 10-5M2 17l10 5 10-5"/></svg>"#;
const ICON_STARTUP: &str = r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><path d="M18.36 6.64a9 9 0 1 1-12.73 0"/><line x1="12" y1="2" x2="12" y2="12"/></svg>"#;
const ICON_KEYBOARD: &str = r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M4 5h16q2 0 2 2v10q0 2-2 2H4q-2 0-2-2V7q0-2 2-2ZM6 9h.2M10 9h.2M14 9h.2M18 9h.2M6 12h.2M10 12h.2M14 12h.2M18 12h.2M8 15h8"/></svg>"#;
const ICON_GLOBE: &str = r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linejoin="round" stroke-linecap="round"><circle cx="12" cy="12" r="10"/><path d="M2 12h20M12 2a15.3 15.3 0 0 1 4 10 15.3 15.3 0 0 1-4 10 15.3 15.3 0 0 1 4-10 15.3 15.3 0 0 1-4-10Z"/></svg>"#;
const ICON_LINK: &str = r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><path d="M10 6H8a6 6 0 1 0 0 12h2M14 6h2a6 6 0 1 1 0 12h-2"/><path d="M8 12h8"/></svg>"#;
const ICON_SHIELD: &str = r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M12 2 3.5 5v6q0 7 8.5 11 8.5-4 8.5-11V5Z"/></svg>"#;
const ICON_DNS: &str = r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><path d="M2.75 6.5a2.75 2.75 0 1 0 5.5 0 2.75 2.75 0 1 0-5.5 0M2.75 17.5a2.75 2.75 0 1 0 5.5 0 2.75 2.75 0 1 0-5.5 0"/><path d="M13.5 6.5h7.75M13.5 17.5h7.75"/></svg>"#;
const ICON_FOLDER: &str = r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M2 7q0-3 3-3h5l2 3h7q3 0 3 3v7q0 3-3 3H5q-3 0-3-3ZM2 10h20"/></svg>"#;
const ICON_REFRESH: &str = r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M3 11a9 9 0 0 1 16-5L21 8M21 3v5h-5M21 13a9 9 0 0 1-16 5l-2-2M3 21v-5h5"/></svg>"#;
const ICON_INFO: &str = r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M22 12a10 10 0 1 1-20 0 10 10 0 1 1 20 0M12 11v5M12 7v.5"/></svg>"#;
const ICON_SLIDERS: &str = r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round"><path d="M4 6h10M18 6h2M4 12h4M12 12h8M4 18h13M20 18h0"/><circle cx="16" cy="6" r="2"/><circle cx="10" cy="12" r="2"/><circle cx="19" cy="18" r="2"/></svg>"#;
const ICON_BACKUP: &str = r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M12 3v12m0 0 4-4m-4 4-4-4"/><path d="M4 17v2a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-2"/></svg>"#;

// --- draft-store helpers ----------------------------------------------------

fn store<'a>(app: &'a mut CpuiApp, key: &str) -> &'a mut String {
    app.drafts.shortcut_texts.entry(key.to_owned()).or_default()
}

fn get_store(app: &CpuiApp, key: &str) -> String {
    app.drafts
        .shortcut_texts
        .get(key)
        .cloned()
        .unwrap_or_default()
}

fn set_store(app: &mut CpuiApp, key: &str, value: impl Into<String>) {
    app.drafts
        .shortcut_texts
        .insert(key.to_owned(), value.into());
}

fn flag(app: &CpuiApp, key: &str) -> bool {
    get_store(app, key) == "1"
}

fn set_flag(app: &mut CpuiApp, key: &str, on: bool) {
    set_store(app, key, if on { "1" } else { "0" });
}

/// Effective resolution mode: 0 follow profile, 1 encrypted, 2 custom.
/// Custom wins when both legacy flags are on, matching `core::prepare`.
fn dns_mode_of(custom: bool, secure: bool) -> usize {
    if custom {
        2
    } else if secure {
        1
    } else {
        0
    }
}

fn server_count(text: &str) -> usize {
    if let Ok(list) = clashlite::dns::parse_servers(text) {
        return list.len();
    }
    text.split(|c: char| matches!(c, ',' | ';') || c.is_whitespace())
        .filter(|s| !s.is_empty())
        .count()
}

fn policy_entry_count(text: &str) -> usize {
    if let Ok(list) = clashlite::dns::parse_policy(text) {
        return list.len();
    }
    text.split([';', '\n'])
        .filter(|e| !e.trim().is_empty())
        .count()
}

fn bypass_entry_count(text: &str) -> usize {
    if let Ok(list) = clashlite::network::parse_bypass(text) {
        return list.len();
    }
    let mut seen: Vec<String> = Vec::new();
    for host in text.split(|c: char| matches!(c, ',' | ';') || c.is_whitespace()) {
        if !host.is_empty() && !seen.iter().any(|h| h.eq_ignore_ascii_case(host)) {
            seen.push(host.to_owned());
        }
    }
    seen.len()
}

/// Seeds the text drafts from the saved status whenever the saved values
/// change (first render, a successful save, or an external restore). While
/// the saved signature is stable, in-progress edits are never clobbered.
fn seed_drafts(app: &mut CpuiApp) {
    let (signature, bypass, prefs, dns) = {
        let st = &app.status;
        (
            format!(
                "{:?}|{:?}|{:?}|{}|{:?}",
                st.bypass, st.prefs.mixed_port, st.dns, st.prefs.secure_dns, st.prefs.ui_backend
            ),
            st.bypass.clone(),
            st.prefs,
            st.dns.clone(),
        )
    };
    if get_store(app, "settings:sig") == signature {
        return;
    }
    set_store(app, "settings:sig", signature);
    // Bypass text follows the saved list only while the field is untouched
    // (mirrors `accent_hex_text` below so an unrelated status signature
    // change never wipes in-progress edits).
    let bypass_joined = bypass.join("\n");
    if app.drafts.bypass_text == get_store(app, "settings:bypass_seeded") {
        app.drafts.bypass_text.clone_from(&bypass_joined);
        set_store(app, "settings:bypass_seeded", bypass_joined);
    } else if app.drafts.bypass_text == bypass_joined {
        set_store(app, "settings:bypass_seeded", bypass_joined);
    }
    app.drafts.port_text = prefs
        .mixed_port
        .map(|p| p.get().to_string())
        .unwrap_or_default();
    set_flag(app, "settings:port_custom", prefs.mixed_port.is_some());
    app.drafts.dns_nameserver_text = dns.nameserver.join("\n");
    app.drafts.dns_fallback_text = dns.fallback.join("\n");
    app.drafts.dns_policy_text = clashlite::dns::format_policy(&dns.policy);
    app.drafts.dns_fake_ip_filter_text = clashlite::dns::format_filter(&dns.fake_ip_filter);
    app.drafts.dns_mode = dns_mode_of(dns.custom, prefs.secure_dns);
    set_flag(app, "settings:dns_fake_ip", dns.fake_ip);
    app.drafts.ui_engine_index = match prefs.ui_backend {
        UiBackend::Cpui => 1,
        UiBackend::Nsh => 0,
    };
    // Accent hex follows the saved accent only while the field is untouched.
    let formatted = prefs
        .accent
        .map(clashlite::preferences::format_accent_hex)
        .unwrap_or_default();
    if app.drafts.accent_hex_text == get_store(app, "settings:accent_seeded") {
        app.drafts.accent_hex_text.clone_from(&formatted);
        set_store(app, "settings:accent_seeded", formatted);
    }
    for key in [
        "settings:bypass_error",
        "settings:port_error",
        "settings:dns_error",
        "settings:dns_saving",
        "settings:accent_error",
    ] {
        set_store(app, key, "");
    }
}

fn reset_dns_drafts(app: &mut CpuiApp, dns: &clashlite::dns::Settings, secure: bool) {
    app.drafts.dns_nameserver_text = dns.nameserver.join("\n");
    app.drafts.dns_fallback_text = dns.fallback.join("\n");
    app.drafts.dns_policy_text = clashlite::dns::format_policy(&dns.policy);
    app.drafts.dns_fake_ip_filter_text = clashlite::dns::format_filter(&dns.fake_ip_filter);
    app.drafts.dns_mode = dns_mode_of(dns.custom, secure);
    set_flag(app, "settings:dns_fake_ip", dns.fake_ip);
    set_store(app, "settings:dns_error", "");
    set_store(app, "settings:dns_saving", "0");
    if app.drafts.dialog_open("dns-policy") || app.drafts.dialog_open("dns-filter") {
        app.drafts.close_dialog();
    }
}

fn edited_dns(
    app: &CpuiApp,
    base: &clashlite::dns::Settings,
) -> Result<clashlite::dns::Settings, String> {
    let next = clashlite::dns::Settings {
        custom: base.custom,
        explicit_mode: base.explicit_mode,
        nameserver: clashlite::dns::parse_servers(&app.drafts.dns_nameserver_text)
            .map_err(str::to_owned)?,
        fallback: clashlite::dns::parse_servers(&app.drafts.dns_fallback_text)
            .map_err(str::to_owned)?,
        policy: clashlite::dns::parse_policy(&app.drafts.dns_policy_text).map_err(str::to_owned)?,
        fake_ip: flag(app, "settings:dns_fake_ip"),
        fake_ip_filter: clashlite::dns::parse_filter(&app.drafts.dns_fake_ip_filter_text)
            .map_err(str::to_owned)?,
        advanced: base.advanced.clone(),
    };
    next.validate().map_err(str::to_owned)?;
    Ok(next)
}

/// Builds the atomic (secure flag, settings) pair for a draft mode while
/// keeping the saved custom payload intact in follow/secure modes.
fn edited_dns_mode(
    app: &CpuiApp,
    mode: usize,
    base: &clashlite::dns::Settings,
) -> Result<(bool, clashlite::dns::Settings), String> {
    match mode {
        1 => Ok((
            true,
            clashlite::dns::Settings {
                custom: false,
                ..base.clone()
            },
        )),
        2 => {
            let mut next = edited_dns(app, base)?;
            next.custom = true;
            next.validate().map_err(str::to_owned)?;
            Ok((false, next))
        }
        _ => Ok((
            false,
            clashlite::dns::Settings {
                custom: false,
                ..base.clone()
            },
        )),
    }
}

fn dns_edited(app: &CpuiApp) -> bool {
    let saved = &app.status.dns;
    let saved_mode = dns_mode_of(saved.custom, app.status.prefs.secure_dns);
    if app.drafts.dns_mode != saved_mode {
        return true;
    }
    app.drafts.dns_mode == 2
        && (app.drafts.dns_nameserver_text != saved.nameserver.join("\n")
            || app.drafts.dns_fallback_text != saved.fallback.join("\n")
            || app.drafts.dns_policy_text != clashlite::dns::format_policy(&saved.policy)
            || app.drafts.dns_fake_ip_filter_text
                != clashlite::dns::format_filter(&saved.fake_ip_filter)
            || flag(app, "settings:dns_fake_ip") != saved.fake_ip)
}

// --- small shared widgets ---------------------------------------------------

fn content_width(ui: &Ui<'_>, app: &CpuiApp) -> f32 {
    let (window_w, _) = ui.window_size();
    let sidebar = if app.sidebar_collapsed || window_w < tokens::NARROW_WINDOW {
        tokens::SIDEBAR_COLLAPSED_WIDTH
    } else {
        tokens::SIDEBAR_WIDTH
    };
    (window_w - sidebar - 40.0).clamp(200.0, tokens::SETTINGS_MAX_W)
}

/// NSH `b4_row` (`src/ui/pages/settings.rs`): cardless setting row, 44px
/// tall (54px with a subtitle), 5px vertical padding (8px with subtitle),
/// 12px gap, label at TEXT_BODY Medium ([`c::row_label`]) over a muted
/// TEXT_SMALL subtitle, control right-aligned.
pub(super) fn setting_row(
    ui: &mut Ui<'_>,
    pal: &Palette,
    label: &str,
    subtitle: Option<&str>,
    control: impl FnOnce(&mut Ui<'_>),
) {
    let has_sub = subtitle.is_some_and(|s| !s.is_empty());
    ui.container(
        Style::row()
            .w(Sizing::FILL)
            .min_h(if has_sub { 54.0 } else { 44.0 })
            .py(if has_sub { 8.0 } else { 5.0 })
            .gap(12.0)
            .items_center()
            .justify_between(),
    )
    .children(|ui| {
        ui.column().fill().min_w(0.0).gap(2.0).children(|ui| {
            c::row_label(ui, pal, label);
            if let Some(sub) = subtitle.filter(|s| !s.is_empty()) {
                ui.text(sub.to_owned())
                    .text_size(tokens::TEXT_SMALL)
                    .text_color(pal.muted)
                    .tabular_nums(true);
            }
        });
        control(ui);
    });
}

/// NSH `b4_toggle`: cardless toggle row with the same 44/54px + 5/8px
/// vertical rhythm as [`setting_row`], `hover_fill` on hover, and the
/// NSH-exact [`c::toggle`] track (40×22) at the trailing edge.
pub(super) fn setting_toggle(
    ui: &mut Ui<'_>,
    pal: &Palette,
    label: &str,
    detail: Option<&str>,
    on: &mut bool,
    enabled: bool,
) -> bool {
    let has_sub = detail.is_some_and(|s| !s.is_empty());
    let mut container = ui.container(
        Style::row()
            .w(Sizing::FILL)
            .min_h(if has_sub { 54.0 } else { 44.0 })
            .py(if has_sub { 8.0 } else { 5.0 })
            .gap(16.0)
            .rounded(tokens::CONTROL_RADIUS)
            .items_center()
            .justify_between(),
    );
    if enabled {
        container = c::hover_fill_look(container, pal);
    } else {
        container = container.opacity(tokens::DISABLED_OPACITY);
    }
    let mut changed = false;
    container.children(|ui| {
        ui.column().fill().min_w(0.0).gap(2.0).children(|ui| {
            c::row_label(ui, pal, label);
            if let Some(sub) = detail.filter(|s| !s.is_empty()) {
                ui.text(sub.to_owned())
                    .text_size(tokens::TEXT_SMALL)
                    .text_color(pal.muted)
                    .tabular_nums(true);
            }
        });
        changed = c::toggle(ui, pal, label, on, enabled);
    });
    changed
}

#[allow(clippy::too_many_arguments)]
fn section(
    ui: &mut Ui<'_>,
    app: &mut CpuiApp,
    pal: &Palette,
    width: f32,
    first: bool,
    icon: &str,
    title: &str,
    right: impl FnOnce(&mut Ui<'_>, &mut CpuiApp),
) {
    section_inner(ui, app, pal, width, first, false, icon, title, right);
}

/// [`section`] with the left title aligned near the top (NSH
/// `split_section(.., align_top=true)` for 外观 / 备份， whose bodies start
/// with tall preview/button content instead of a plain row).
#[allow(clippy::too_many_arguments)]
fn section_top(
    ui: &mut Ui<'_>,
    app: &mut CpuiApp,
    pal: &Palette,
    width: f32,
    first: bool,
    icon: &str,
    title: &str,
    right: impl FnOnce(&mut Ui<'_>, &mut CpuiApp),
) {
    section_inner(ui, app, pal, width, first, true, icon, title, right);
}

#[allow(clippy::too_many_arguments)]
fn section_inner(
    ui: &mut Ui<'_>,
    app: &mut CpuiApp,
    pal: &Palette,
    width: f32,
    first: bool,
    align_top: bool,
    icon: &str,
    title: &str,
    right: impl FnOnce(&mut Ui<'_>, &mut CpuiApp),
) {
    // NSH `split_section` vertical rhythm: first group pt 12; later groups
    // mt 16 + hairline + pt 16. Own split layout (same geometry as
    // `components::split_section`) so the left and right closures can both
    // use `app` sequentially. The right column packs rows at gap 2 (NSH
    // body `gap(px(2.))`) so a full tab fits 1100×720 without half-clipped
    // trailing rows.
    let left = |ui: &mut Ui<'_>, app: &mut CpuiApp| {
        ui.row().gap(8.0).items_center().children(|ui| {
            c::svg_icon(
                ui,
                &mut app.assets,
                &format!("settings-icon-{title}"),
                icon,
                17,
                Some(pal.muted),
            );
            c::section_label(ui, pal, title);
        });
    };
    ui.container(
        Style::column()
            .w(Sizing::FILL)
            .mt(if first { 0.0 } else { 16.0 }),
    )
    .children(|ui| {
        if !first {
            c::divider(ui, pal);
        }
        ui.container(
            Style::column()
                .w(Sizing::FILL)
                .pt(if first { 12.0 } else { 16.0 }),
        )
        .children(|ui| {
            if width < 520.0 {
                ui.column().gap(8.0).children(|ui| {
                    left(ui, app);
                    ui.container(Style::column().w(Sizing::FILL).gap(2.0))
                        .children(|ui| right(ui, app));
                });
            } else {
                let left_w = (width * 0.22).clamp(118.0, 180.0);
                ui.row()
                    .w(Sizing::FILL)
                    .gap(16.0)
                    .items_start()
                    .children(|ui| {
                        ui.container(
                            Style::column()
                                .w(left_w)
                                .gap(8.0)
                                .justify_start()
                                .pt(if align_top { 10.0 } else { 16.0 }),
                        )
                        .children(|ui| left(ui, app));
                        ui.container(Style::column().fill().gap(2.0))
                            .children(|ui| right(ui, app));
                    });
            }
        });
    });
}

fn subtle(ui: &mut Ui<'_>, pal: &Palette, text: &str) {
    ui.text(text.to_owned())
        .text_size(tokens::TEXT_SMALL)
        .text_color(pal.muted);
}

fn warning(ui: &mut Ui<'_>, pal: &Palette, text: &str) {
    ui.text(text.to_owned())
        .text_size(tokens::TEXT_SMALL)
        .text_color(pal.warn);
}

/// Inline destructive-change confirmation under its row.
fn confirm_box(
    ui: &mut Ui<'_>,
    app: &mut CpuiApp,
    pal: &Palette,
    message: &str,
    apply: &str,
) -> (bool, bool) {
    let mut cancel = false;
    let mut ok = false;
    // NSH `confirm`: caption-sized warn text in a p12 box with 4px vertical
    // margin inside the settings body (`my_1`), buttons at gap 8, end-aligned.
    ui.container(
        Style::column()
            .w(Sizing::FILL)
            .mt(4.0)
            .mb(4.0)
            .p(12.0)
            .gap(8.0)
            .rounded(tokens::CONTROL_RADIUS)
            .bg(pal.surface_alt)
            .border(1.0, pal.edge),
    )
    .children(|ui| {
        ui.text(message.to_owned())
            .text_size(tokens::TEXT_CAPTION)
            .text_color(pal.warn);
        ui.row()
            .w(Sizing::FILL)
            .gap(8.0)
            .justify_end()
            .children(|ui| {
                cancel = c::action(ui, clashlite::i18n::t().common.cancel, true);
                ok = c::danger_action(ui, apply, true);
            });
    });
    let _ = app;
    (cancel, ok)
}

/// NSH `modal_shell` padded frame, as the pinned-footer variant the DNS
/// dialogs need: outer inset 20, panel capped at 92% of the window height,
/// p20/gap12 panel whose body scrolls while the footer stays pinned below
/// it (NSH keeps the footer after the shrinkable scroll areas). Body and
/// footer receive `app` from here so callers need no second mutable borrow.
/// Returns true when the backdrop itself was clicked (NSH closes on any
/// backdrop press).
fn modal(
    ui: &mut Ui<'_>,
    app: &mut CpuiApp,
    pal: &Palette,
    max_w: f32,
    header: impl FnOnce(&mut Ui<'_>),
    body: impl FnOnce(&mut Ui<'_>, &mut CpuiApp),
    footer: impl FnOnce(&mut Ui<'_>, &mut CpuiApp),
) -> bool {
    let (ww, wh) = ui.window_size();
    let panel_w = max_w.min((ww - 40.0).max(240.0));
    let max_h = (wh * 0.92).max(200.0);
    let body_max_h = (max_h - 128.0).max(160.0);
    let mut backdrop = false;
    ui.overlay(Place::Fill)
        .w(Sizing::FILL)
        .h(Sizing::FILL)
        .bg(Color::hex(0x000000).alpha(0.47))
        .items_center()
        .justify_center()
        .p(20.0)
        .children(|ui| {
            backdrop = c::overlay_click(ui, clashlite::i18n::t().common.close, true);
            ui.container(
                Style::column()
                    .w(panel_w)
                    .max_h(max_h)
                    .p(20.0)
                    .gap(12.0)
                    .rounded(tokens::CARD_RADIUS)
                    .bg(pal.surface)
                    .border(1.0, pal.edge)
                    .overflow_hidden(),
            )
            .children(|ui| {
                header(ui);
                ui.scroll()
                    .w(Sizing::FILL)
                    .max_h(body_max_h)
                    .children(|ui| {
                        ui.column()
                            .w(Sizing::FILL)
                            .gap(12.0)
                            .children(|ui| body(ui, app));
                    });
                footer(ui, app);
            });
        });
    backdrop
}

/// NSH dialog `warning(..)`: danger-coloured body text (not the amber
/// caption used by inline confirms).
fn dialog_warning(ui: &mut Ui<'_>, pal: &Palette, text: &str) {
    ui.text(text.to_owned())
        .text_size(tokens::TEXT_BODY)
        .text_color(pal.danger);
}

/// NSH `multiline_field` at an exact pixel height: monospace, 12px side
/// padding, grows-by-internal-scroll instead of the row-count box.
fn dialog_multiline(ui: &mut Ui<'_>, app: &mut CpuiApp, key: &str, hint: &str, height: f32) {
    let text = store(app, key);
    let input = ui
        .textarea(text)
        .placeholder(hint.to_owned())
        .multiline(1)
        .h(height)
        .mono();
    let _ = input.changed();
}

/// DNS policy / Fake-IP filter dialogs, rendered by the shell's top overlay
/// layer so they cover the window instead of following the settings scroll.
pub fn render_dialogs(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette) {
    if app.drafts.dialog_open("dns-policy") {
        policy_modal(ui, app, pal);
    }
    if app.drafts.dialog_open("dns-filter") {
        filter_modal(ui, app, pal);
    }
}

fn dropdown_index(
    ui: &mut Ui<'_>,
    pal: &Palette,
    label: &str,
    options: &[(usize, String)],
    current: usize,
) -> Option<usize> {
    let mut idx = options
        .iter()
        .position(|(id, _)| *id == current)
        .unwrap_or(0);
    if c::dropdown(ui, pal, label, &mut idx, options) {
        Some(options[idx].0)
    } else {
        None
    }
}

fn copy_text(ui: &mut Ui<'_>, app: &mut CpuiApp, text: &str) {
    ui.copy_text(text.to_owned());
    app.notify(ToastLevel::Info, clashlite::i18n::t().common.copy);
}

// --- entry point ------------------------------------------------------------

pub fn render(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette) {
    seed_drafts(app);
    let strings = clashlite::i18n::t();
    let width = content_width(ui, app);
    let query = app.drafts.settings_search.trim().to_owned();

    let tab_items = [
        strings.settings.tab_general,
        strings.settings.tab_network,
        strings.settings.tab_security,
        strings.settings.tab_data,
        strings.settings.tab_advanced,
        strings.settings.tab_about,
    ];
    // Single-row header (NSH): title + centered tabs + search icon/field,
    // centered inside the same 750px column as the body and DNS footer.
    ui.container(
        Style::row()
            .w(Sizing::FILL)
            .px(20.0)
            .pt(16.0)
            .pb(8.0)
            .justify_center(),
    )
    .children(|ui| {
        ui.container(
            Style::column()
                .w(Sizing::FILL)
                .max_w(tokens::SETTINGS_MAX_W)
                .gap(12.0),
        )
        .children(|ui| {
            ui.row()
                .w(Sizing::FILL)
                .min_h(c::PAGE_HEADER_H)
                .gap(12.0)
                .items_center()
                .flex_wrap()
                .children(|ui| {
                    c::page_title(ui, pal, strings.pages.settings);
                    let searching =
                        flag(app, "settings:search_open") || !app.drafts.settings_search.is_empty();
                    if !searching {
                        ui.container(Style::row().fill().min_w(0.0).justify_center())
                            .children(|ui| {
                                c::segmented_bar(
                                    ui,
                                    pal,
                                    strings.pages.settings,
                                    &mut app.settings_tab,
                                    &tab_items,
                                );
                            });
                    }
                    // Search: collapsed to an icon button until opened (NSH), the
                    // field stays while it has text or was explicitly opened.
                    let search_open = flag(app, "settings:search_open");
                    if search_open || !app.drafts.settings_search.is_empty() {
                        ui.container(Style::row().fill()).children(|ui| {
                            c::search_field(
                                ui,
                                pal,
                                &mut app.drafts.settings_search,
                                strings.shell.search_settings,
                            );
                        });
                        if app.drafts.settings_search.is_empty()
                            && c::icon_button(ui, pal, "✕", strings.common.close, true, false)
                        {
                            set_flag(app, "settings:search_open", false);
                        }
                    } else if c::circle_icon_button(
                        ui,
                        pal,
                        &mut app.assets,
                        "settings-search",
                        include_str!("../../../assets/ui/search.svg"),
                        strings.shell.search_settings,
                        true,
                    ) {
                        // NSH `settings-search-open`: opens the header search field.
                        set_flag(app, "settings:search_open", true);
                    }
                });
        });
    });

    // Bounded scroll viewport (the shell column sizes to content, so a fill
    // height would grow past the window); below the fixed header/tabs.
    // Title bar (40) + header (pt16 + 32 + pb8) sit above the viewport; the
    // fixed DNS footer bar takes its height when the security tab is shown.
    let (_, window_h) = ui.window_size();
    let footer_h = if app.settings_tab == 2 && query.is_empty() {
        57.0
    } else {
        0.0
    };
    let viewport_h = (window_h - 96.0 - footer_h).max(200.0);
    ui.scroll().w(Sizing::FILL).h(viewport_h).children(|ui| {
        ui.container(
            Style::row()
                .w(Sizing::FILL)
                .px(20.0)
                .pt(4.0)
                .pb(20.0)
                .justify_center(),
        )
        .children(|ui| {
            ui.container(
                // Sections own their mt16/pt16 rhythm (see `section_inner`), so
                // the tab body itself packs at gap 0 like NSH `tab_page`.
                Style::column()
                    .w(Sizing::FILL)
                    .max_w(tokens::SETTINGS_MAX_W)
                    .gap(0.0),
            )
            .children(|ui| {
                update_banner(ui, app, pal);
                if !query.is_empty() {
                    search_results(ui, app, pal, &query.to_lowercase());
                } else {
                    match app.settings_tab {
                        0 => tab_general(ui, app, pal, width),
                        1 => tab_network(ui, app, pal, width),
                        2 => tab_security(ui, app, pal, width),
                        3 => tab_data(ui, app, pal, width),
                        // NSH advanced tab: only probe settings, generated
                        // config and reset. Feature editors open as overlays
                        // from their entry rows on other tabs/pages.
                        4 => tab_advanced_extra(ui, app, pal, width),
                        _ => tab_about(ui, app, pal, width),
                    }
                }
            });
        });
    });

    if app.settings_tab == 2 && query.is_empty() {
        c::divider(ui, pal);
        // Align the footer with the right settings content column (NSH
        // `settings-dns-footer-bar`): same max-width track as the scroll
        // body, with the 22% left column as a spacer on wide pages.
        // NSH `settings-dns-footer-bar`: py 12 (3) bottom breathing room so
        // the flush/save row never sits flush against the window edge.
        ui.container(
            Style::row()
                .w(Sizing::FILL)
                .px(20.0)
                .py(12.0)
                .justify_center(),
        )
        .children(|ui| {
            ui.container(
                Style::column()
                    .w(Sizing::FILL)
                    .max_w(tokens::SETTINGS_MAX_W),
            )
            .children(|ui| {
                if width < 520.0 {
                    dns_footer(ui, app, pal);
                } else {
                    let left_w = (width * 0.22).clamp(118.0, 180.0);
                    ui.row()
                        .w(Sizing::FILL)
                        .gap(16.0)
                        .items_start()
                        .children(|ui| {
                            ui.container(Style::column().w(left_w)).children(|_| {});
                            ui.container(Style::column().fill()).children(|ui| {
                                dns_footer(ui, app, pal);
                            });
                        });
                }
            });
        });
    }
}

fn update_banner(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette) {
    let u = &clashlite::i18n::t().update;
    let state = app.status.update.clone();
    let (line, action_label, is_download) = match state.as_ref() {
        clashlite::updater::State::Available(pkg) => (
            u.available(&pkg.version, super::update::bytes(pkg.size)),
            u.download,
            true,
        ),
        clashlite::updater::State::Ready(pkg) => {
            (format!("v{}", pkg.version), u.open_folder, false)
        }
        _ => return,
    };
    ui.container(
        Style::row()
            .w(Sizing::FILL)
            .gap(12.0)
            .items_center()
            .rounded(tokens::CARD_RADIUS)
            .bg(pal.selected_fill)
            .border(1.0, pal.selected_edge)
            .p(16.0)
            .mb(12.0),
    )
    .children(|ui| {
        ui.column().fill().gap(2.0).children(|ui| {
            ui.text(line.clone())
                .text_size(tokens::TEXT_BODY)
                .font_semibold()
                .text_color(pal.ink)
                .tabular_nums(true);
            subtle(ui, pal, u.title);
        });
        if c::primary_action(ui, action_label, true) {
            if is_download {
                clashlite::session::send(Message::Update(clashlite::updater::Action::Download));
            } else {
                clashlite::session::send(Message::Update(clashlite::updater::Action::Open));
            }
        }
    });
}

// --- search -----------------------------------------------------------------

struct SearchEntry {
    tab: usize,
    section: &'static str,
    label: &'static str,
    keywords: &'static str,
}

fn search_entries() -> Vec<SearchEntry> {
    let st = &clashlite::i18n::t().settings;
    let t = clashlite::i18n::t();
    #[cfg_attr(not(target_os = "macos"), allow(unused_mut))]
    let mut v = vec![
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
            label: t.language.title,
            keywords: t.language.follow_system,
        },
        SearchEntry {
            tab: 0,
            section: st.section_appearance,
            label: st.basic.ui_engine,
            keywords: st.basic.ui_engine_keywords,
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
            section: st.network.takeover,
            label: t.studio.network,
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
            section: t.files.backup.title,
            label: t.studio.migration,
            keywords: t.studio.migration_keywords,
        },
        SearchEntry {
            tab: 3,
            section: st.folders.title,
            label: t.tray.data_folder,
            keywords: "data profiles bin",
        },
        SearchEntry {
            tab: 3,
            section: t.geo.title,
            label: t.geo.title,
            keywords: "geoip geosite mmdb",
        },
        SearchEntry {
            tab: 4,
            section: t.groups.probe_settings,
            label: t.groups.probe_target,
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
            section: t.update.title,
            label: t.update.auto_check,
            keywords: t.update.keywords,
        },
        SearchEntry {
            tab: 5,
            section: st.about.title,
            label: st.about.license,
            keywords: st.about.keywords,
        },
    ];
    #[cfg(target_os = "macos")]
    v.push(SearchEntry {
        tab: 0,
        section: st.startup.title,
        label: st.basic.dock_icon,
        keywords: st.basic.dock_icon_hint,
    });
    v
}

fn search_results(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette, query: &str) {
    let strings = clashlite::i18n::t();
    let labels = [
        strings.settings.tab_general,
        strings.settings.tab_network,
        strings.settings.tab_security,
        strings.settings.tab_data,
        strings.settings.tab_advanced,
        strings.settings.tab_about,
    ];
    c::section_label(ui, pal, strings.settings.search_results);
    let mut hits = 0usize;
    let mut jump: Option<usize> = None;
    for entry in search_entries() {
        let hay = format!(
            "{} {} {} {}",
            labels[entry.tab], entry.section, entry.label, entry.keywords
        )
        .to_lowercase();
        if !hay.contains(query) {
            continue;
        }
        hits += 1;
        let meta = format!("{} · {}", entry.section, labels[entry.tab]);
        if c::b4_nav(ui, pal, entry.label, Some(&meta)) {
            jump = Some(entry.tab);
        }
    }
    if hits == 0 {
        subtle(ui, pal, strings.settings.no_match);
    }
    if let Some(tab) = jump {
        app.settings_tab = tab;
        app.drafts.settings_search.clear();
    }
}

// --- General tab ------------------------------------------------------------

fn tab_advanced_extra(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette, width: f32) {
    let strings = clashlite::i18n::t();
    let at = &strings.settings.advanced;
    let gt = &strings.groups;
    // Poll the generated-config reply (sent via RenderConfig).
    let pending = CONFIG_PENDING.with(|p| p.borrow_mut().take());
    if let Some(rx) = pending {
        match rx.try_recv() {
            Ok(Ok(yaml)) => {
                set_store(app, "settings:generated_config", yaml);
                set_flag(app, "settings:config_open", true);
            }
            Ok(Err(e)) => app.notify(ToastLevel::Warn, e),
            Err(async_channel::TryRecvError::Empty) => {
                CONFIG_PENDING.with(|p| *p.borrow_mut() = Some(rx));
            }
            Err(_) => app.notify(ToastLevel::Warn, at.view_config_empty),
        }
    }
    let idle = !app.status.testing();
    let settled = !app.status.library.busy && app.status.phase != Phase::Starting;
    section(
        ui,
        app,
        pal,
        width,
        true,
        include_str!("../../../assets/ui/activity.svg"),
        gt.probe_settings,
        |ui, app| {
            setting_row(ui, pal, gt.probe_target, Some(at.probe_hint), |ui| {
                let prefs = app.status.prefs;
                let mut idx = clashlite::proxy::ProbeTarget::ALL
                    .iter()
                    .position(|t| *t == prefs.probe_target)
                    .unwrap_or(0);
                let items: Vec<&str> = clashlite::proxy::ProbeTarget::ALL
                    .iter()
                    .map(|t| t.label())
                    .collect();
                if c::segmented_bar(ui, pal, gt.probe_target, &mut idx, &items) && idle {
                    let target = clashlite::proxy::ProbeTarget::ALL[idx];
                    clashlite::session::send(Message::Set(Change::Probe(
                        target,
                        prefs.probe_timeout_ms,
                    )));
                }
            });
            setting_row(ui, pal, gt.timeout, None, |ui| {
                let prefs = app.status.prefs;
                let mut idx = clashlite::proxy::PROBE_TIMEOUTS
                    .iter()
                    .position(|ms| *ms == prefs.probe_timeout_ms)
                    .unwrap_or(1);
                let items: Vec<String> = clashlite::proxy::PROBE_TIMEOUTS
                    .iter()
                    .map(|ms| format!("{} s", f32::from(*ms) / 1000.0))
                    .collect();
                let refs: Vec<&str> = items.iter().map(String::as_str).collect();
                if c::segmented_bar(ui, pal, gt.timeout, &mut idx, &refs) && idle {
                    let ms = clashlite::proxy::PROBE_TIMEOUTS[idx];
                    clashlite::session::send(Message::Set(Change::Probe(prefs.probe_target, ms)));
                }
            });
        },
    );
    section(
        ui,
        app,
        pal,
        width,
        false,
        include_str!("../../../assets/ui/code.svg"),
        at.view_config,
        |ui, app| {
            setting_row(ui, pal, at.view_config, Some(at.view_config_hint), |ui| {
                if c::action(ui, at.view_config_action, !app.status.yaml.is_empty()) {
                    let (tx, rx) = async_channel::bounded(1);
                    clashlite::session::send(Message::RenderConfig(tx));
                    CONFIG_PENDING.with(|p| *p.borrow_mut() = Some(rx));
                }
            });
        },
    );
    section(
        ui,
        app,
        pal,
        width,
        false,
        ICON_REFRESH,
        strings.settings.section_reset,
        |ui, app| {
            setting_row(ui, pal, at.reset, Some(at.reset_hint), |ui| {
                if c::danger_action(ui, at.reset_action, settled) {
                    set_flag(app, "settings:reset_confirm", true);
                }
            });
            if flag(app, "settings:reset_confirm") && settled {
                // NSH advanced reset uses the same boxed `confirm` as the
                // security toggles, not an inline text row.
                let (cancel, ok) = confirm_box(ui, app, pal, at.reset_confirm, at.reset_action);
                if cancel {
                    set_flag(app, "settings:reset_confirm", false);
                }
                if ok {
                    set_flag(app, "settings:reset_confirm", false);
                    app.drafts.port_text.clear();
                    clashlite::session::send(Message::Set(Change::Reset));
                    clashlite::session::send(Message::Bypass(Vec::new()));
                    app.notify(ToastLevel::Success, at.reset_done);
                }
            }
        },
    );
    if flag(app, "settings:config_open") {
        let config_text = get_store(app, "settings:generated_config");
        let mut close_clicked = false;
        // NSH viewer: popup(580) with modal_header_close (TEXT_TITLE medium,
        // 28px close), a 360px surface_alt scroll box at caption size (not
        // mono), and a lone Copy in dialog_footer (pt 8, no Close button).
        let backdrop = modal(
            ui,
            app,
            pal,
            580.0,
            |ui| {
                ui.row()
                    .w(Sizing::FILL)
                    .gap(12.0)
                    .items_start()
                    .justify_between()
                    .children(|ui| {
                        ui.container(Style::row().fill()).children(|ui| {
                            ui.text(at.view_config_title.to_owned())
                                .text_size(tokens::TEXT_TITLE)
                                .font_weight(crate::ui_cpui::theme::weight_medium())
                                .text_color(pal.ink);
                        });
                        close_clicked = c::close_button(ui, pal, clashlite::i18n::t().common.close);
                    });
            },
            |ui, _app| {
                ui.scroll().w(Sizing::FILL).max_h(360.0).children(|ui| {
                    ui.container(
                        Style::column()
                            .w(Sizing::FILL)
                            .p(12.0)
                            .rounded(tokens::CONTROL_RADIUS)
                            .bg(pal.surface_alt),
                    )
                    .children(|ui| {
                        ui.text(config_text.clone())
                            .text_size(tokens::TEXT_CAPTION)
                            .text_color(pal.ink);
                    });
                });
            },
            |ui, app| {
                ui.row()
                    .w(Sizing::FILL)
                    .gap(8.0)
                    .justify_end()
                    .pt(8.0)
                    .children(|ui| {
                        if c::action(ui, at.view_config_copy, true) {
                            ui.copy_text(config_text.clone());
                            app.notify(ToastLevel::Success, at.view_config_copied);
                        }
                    });
            },
        );
        if backdrop || close_clicked {
            set_flag(app, "settings:config_open", false);
        }
    }
}

fn tab_general(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette, width: f32) {
    appearance_section(ui, app, pal, width, true);
    startup_section(ui, app, pal, width, false);
    shortcuts_section(ui, app, pal, width, false);
}

fn theme_preview_markup(choice: Option<bool>, accent_rgb: u32) -> String {
    let raw = match choice {
        Some(false) => THEME_LIGHT_SVG,
        Some(true) => THEME_DARK_SVG,
        None => THEME_SYSTEM_SVG,
    };
    raw.replace("#589dff", &format!("#{accent_rgb:06x}"))
}

fn appearance_section(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette, width: f32, first: bool) {
    let strings = clashlite::i18n::t();
    let st = &strings.settings;
    let basic = &st.basic;
    // NSH appearance uses align_top (pt 10 under the tall theme cards).
    section_top(
        ui,
        app,
        pal,
        width,
        first,
        ICON_APPEARANCE,
        st.section_appearance,
        |ui, app| {
            // Theme preview cards.
            let current = app.status.prefs.dark;
            let accent_rgb = app
                .status
                .prefs
                .accent
                .unwrap_or(clashlite::preferences::ACCENT_PRESETS[0]);
            let options = [
                (Some(false), basic.light),
                (Some(true), basic.dark),
                (None, basic.system),
            ];
            // NSH theme cards: preview image in a ring frame + label below.
            let avail = (width - 196.0).clamp(240.0, 560.0);
            let gap = if avail < 360.0 { 10.0 } else { 16.0 };
            let card_w = ((avail - gap * 2.0) / 3.0 - 8.0).clamp(72.0, 164.0);
            let card_h = (card_w * 92.0 / 180.0).round();
            ui.row()
                .w(Sizing::FILL)
                .gap(gap)
                .items_start()
                .pb(12.0)
                .children(|ui| {
                    for (i, (value, label)) in options.iter().enumerate() {
                        let selected = current == *value;
                        let markup = theme_preview_markup(*value, accent_rgb);
                        let key = format!("theme-preview-{i}-{accent_rgb:06x}");
                        let bitmap = app.assets.bitmap_rect(&key, &markup, 360, 184, None);
                        let mut clicked = false;
                        c::hover_fill_look(
                            ui.container(
                                Style::column()
                                    .w(card_w + 8.0)
                                    .p(4.0)
                                    .gap(8.0)
                                    .items_center()
                                    .rounded(tokens::SUBCARD_RADIUS),
                            ),
                            pal,
                        )
                        .children(|ui| {
                            ui.container(
                                Style::column()
                                    .p(2.0)
                                    .rounded(tokens::SUBCARD_RADIUS)
                                    .border(
                                        2.0,
                                        if selected {
                                            pal.accent
                                        } else {
                                            pal.accent.alpha(0.0)
                                        },
                                    ),
                            )
                            .children(|ui| {
                                ui.container(
                                    Style::column()
                                        .w(card_w)
                                        .h(card_h)
                                        .rounded(tokens::CONTROL_RADIUS)
                                        .border(1.0, pal.edge),
                                )
                                .children(|ui| {
                                    if let Some(bitmap) = &bitmap {
                                        ui.image(bitmap)
                                            .size(card_w, card_h)
                                            .alt((*label).to_owned());
                                    }
                                });
                            });
                            ui.text((*label).to_owned())
                                .text_size(tokens::TEXT_SMALL)
                                .font_medium()
                                .text_color(if selected { pal.ink } else { pal.muted });
                            clicked =
                                c::overlay_response(ui, label, true, Some((*label).to_owned()))
                                    .clicked();
                        });
                        if clicked && app.status.prefs.dark != *value {
                            clashlite::session::send(Message::Set(Change::Theme(*value)));
                        }
                    }
                });

            accent_control(ui, app, pal);

            // UI engine segmented + immediate switch.
            setting_row(ui, pal, basic.ui_engine, Some(basic.ui_engine_hint), |ui| {
                let items = [ids::UI_ENGINE_NSH_LABEL, ids::UI_ENGINE_CPUI_LABEL];
                let changed = c::segmented_bar(
                    ui,
                    pal,
                    basic.ui_engine,
                    &mut app.drafts.ui_engine_index,
                    &items,
                );
                if changed {
                    let backend = if app.drafts.ui_engine_index == 1 {
                        UiBackend::Cpui
                    } else {
                        UiBackend::Nsh
                    };
                    if backend == UiBackend::Nsh {
                        set_store(app, "settings:engine_relaunch", "1");
                    }
                    if app.status.prefs.ui_backend != backend {
                        clashlite::session::send(Message::Set(Change::UiBackend(backend)));
                    }
                    app.notify(ToastLevel::Success, strings.common.saved);
                }
            });
            // This CPUI process is the running frontend; offer the relaunch
            // whenever the user selects NSH (the other renderer).
            if app.drafts.ui_engine_index == 0 {
                setting_row(ui, pal, "", None, |ui| {
                    if c::primary_action(ui, basic.ui_engine_switch_now, true) {
                        set_store(app, "settings:engine_relaunch", "");
                        app.notify(ToastLevel::Success, basic.ui_engine_switch_now);
                        crate::relaunch_with_backend(
                            app.dir.clone(),
                            UiBackend::Nsh,
                            Page::Settings,
                        );
                    }
                });
            }

            // Language dropdown.
            setting_row(ui, pal, strings.language.title, None, |ui| {
                let mut all = vec![clashlite::i18n::Language::SYSTEM];
                all.extend(
                    clashlite::i18n::languages()
                        .map(|(tag, _)| clashlite::i18n::Language::fixed(tag)),
                );
                let options: Vec<(usize, String)> =
                    std::iter::once(strings.language.follow_system.to_owned())
                        .chain(clashlite::i18n::languages().map(|(_, name)| name.to_owned()))
                        .enumerate()
                        .collect();
                let current = all
                    .iter()
                    .position(|l| *l == app.status.prefs.language)
                    .unwrap_or(0);
                if let Some(next) =
                    dropdown_index(ui, pal, strings.language.title, &options, current)
                    && next != current
                {
                    clashlite::session::send(Message::Set(Change::Language(all[next])));
                }
            });
        },
    );
}

fn accent_control(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette) {
    let strings = clashlite::i18n::t();
    let basic = &strings.settings.basic;
    let current = app.status.prefs.accent;
    // Exact shared presets (`preferences::ACCENT_PRESETS`, the same RGBs NSH
    // renders) — no CPUI-local accent colors.
    let active_rgb = current.unwrap_or(clashlite::preferences::ACCENT_PRESETS[0]);
    setting_row(ui, pal, basic.accent, None, |ui| {
        ui.row()
            .w(Sizing::FILL)
            .gap(8.0)
            .items_center()
            .justify_end()
            .children(|ui| {
                for (idx, preset) in clashlite::preferences::ACCENT_PRESETS
                    .into_iter()
                    .enumerate()
                {
                    let selected = active_rgb == preset && (current.is_some() || idx == 0);
                    let value = preset;
                    let resp = ui
                        .canvas(24.0, 24.0)
                        .aria_label(format!("#{preset:06X}"))
                        .paint(move |p| {
                            let (w, h) = p.size();
                            let fill = Color::hex(preset);
                            let center = (w / 2.0, h / 2.0);
                            if selected {
                                p.circle(center, 11.25, 1.5, fill);
                                p.rounded(
                                    Rect::new(center.0 - 9.5, center.1 - 9.5, 19.0, 19.0),
                                    9.5,
                                    fill,
                                );
                                let check = if (0x299 * ((preset >> 16) & 0xff)
                                    + 0x587 * ((preset >> 8) & 0xff)
                                    + 0x114 * (preset & 0xff))
                                    > 0x80000
                                {
                                    Color::hex(0x16181d)
                                } else {
                                    Color::hex(0xffffff)
                                };
                                p.line((8.0, 12.5), (11.0, 15.5), 1.8, check);
                                p.line((11.0, 15.5), (16.5, 8.5), 1.8, check);
                            } else {
                                p.rounded(
                                    Rect::new(center.0 - 9.5, center.1 - 9.5, 19.0, 19.0),
                                    9.5,
                                    fill,
                                );
                            }
                        });
                    if resp.clicked() {
                        set_store(app, "settings:accent_error", "");
                        let value = if idx == 0 { None } else { Some(value) };
                        clashlite::session::send(Message::Set(Change::Accent(value)));
                    }
                }
                // Custom-accent trigger: a full-size hollow ring matching
                // the preset swatches' 19px diameter (NSH custom ring).
                let ring = if flag(app, "settings:hex_open") {
                    Color::hex(active_rgb)
                } else {
                    pal.accent
                };
                let resp = ui
                    .canvas(24.0, 24.0)
                    .aria_label(strings.settings.custom_accent.to_owned())
                    .paint(move |p| {
                        let (w, h) = p.size();
                        p.circle((w / 2.0, h / 2.0), 9.5, 2.2, ring);
                    });
                if resp.clicked() {
                    let open = !flag(app, "settings:hex_open");
                    set_flag(app, "settings:hex_open", open);
                }
            });
    });

    if flag(app, "settings:hex_open") || flag(app, "settings:accent_error") {
        let invalid = flag(app, "settings:accent_error");
        ui.row()
            .w(Sizing::FILL)
            .gap(6.0)
            .items_center()
            .justify_end()
            .children(|ui| {
                let preview_rgb =
                    clashlite::preferences::parse_accent_hex(&app.drafts.accent_hex_text)
                        .unwrap_or(active_rgb);
                let _ = preview_rgb;
                ui.container(Style::row().w(120.0)).children(|ui| {
                    c::field(
                        ui,
                        pal,
                        &mut app.drafts.accent_hex_text,
                        basic.accent_hex,
                        invalid,
                    );
                });
                if c::compact(ui, strings.common.save, true) {
                    let raw = app.drafts.accent_hex_text.clone();
                    if raw.trim().is_empty() {
                        set_store(app, "settings:accent_error", "");
                        clashlite::session::send(Message::Set(Change::Accent(None)));
                    } else if let Some(val) = clashlite::preferences::parse_accent_hex(&raw) {
                        set_store(app, "settings:accent_error", "");
                        clashlite::session::send(Message::Set(Change::Accent(Some(val))));
                    } else {
                        set_store(app, "settings:accent_error", "1");
                        app.notify(ToastLevel::Warn, basic.accent_invalid);
                    }
                }
                if current.is_some() && c::compact(ui, basic.accent_reset, true) {
                    set_store(app, "settings:accent_error", "");
                    clashlite::session::send(Message::Set(Change::Accent(None)));
                }
            });
        if invalid {
            warning(ui, pal, basic.accent_invalid);
        }
    }
}

// --- login-at-startup helpers (no shared backend in the CPUI build) ---------

#[cfg(target_os = "macos")]
fn login_plist() -> Option<std::path::PathBuf> {
    dirs::home_dir().map(|h| h.join("Library/LaunchAgents/app.clashlite.desktop.plist"))
}

#[cfg(target_os = "macos")]
fn macos_in_app_bundle() -> bool {
    std::env::current_exe()
        .ok()
        .is_some_and(|p| p.to_string_lossy().contains(".app/Contents/MacOS/"))
}

#[cfg(target_os = "macos")]
fn login_enabled() -> Option<bool> {
    if !macos_in_app_bundle() {
        return None;
    }
    login_plist().map(|p| p.is_file())
}

#[cfg(windows)]
fn login_enabled() -> Option<bool> {
    let out = std::process::Command::new("reg")
        .args([
            "query",
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
            "/v",
            "Clash Lite",
        ])
        .output()
        .ok()?;
    Some(out.status.success())
}

#[cfg(target_os = "linux")]
fn login_desktop_file() -> Option<std::path::PathBuf> {
    dirs::home_dir().map(|h| h.join(".config/autostart/clashlite.desktop"))
}

#[cfg(target_os = "linux")]
fn login_enabled() -> Option<bool> {
    login_desktop_file().map(|p| p.is_file())
}

#[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
fn login_enabled() -> Option<bool> {
    None
}

fn set_login(on: bool) -> bool {
    #[cfg(target_os = "macos")]
    {
        if !macos_in_app_bundle() {
            return false;
        }
        let Some(plist) = login_plist() else {
            return false;
        };
        if on {
            let Ok(exe) = std::env::current_exe() else {
                return false;
            };
            if let Some(parent) = plist.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let body = format!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<plist version=\"1.0\"><dict><key>Label</key><string>app.clashlite.desktop</string><key>ProgramArguments</key><array><string>{}</string></array><key>RunAtLoad</key><true/></dict></plist>\n",
                exe.display()
            );
            if std::fs::write(&plist, body).is_err() {
                return false;
            }
        } else {
            let _ = std::fs::remove_file(&plist);
        }
        login_enabled() == Some(on)
    }
    #[cfg(windows)]
    {
        let ok = if on {
            let Ok(exe) = std::env::current_exe() else {
                return false;
            };
            std::process::Command::new("reg")
                .args([
                    "add",
                    r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
                    "/v",
                    "Clash Lite",
                    "/t",
                    "REG_SZ",
                    "/d",
                    &format!("\"{}\"", exe.display()),
                    "/f",
                ])
                .status()
                .is_ok_and(|s| s.success())
        } else {
            std::process::Command::new("reg")
                .args([
                    "delete",
                    r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
                    "/v",
                    "Clash Lite",
                    "/f",
                ])
                .status()
                .is_ok_and(|s| s.success())
        };
        ok && login_enabled() == Some(on)
    }
    #[cfg(target_os = "linux")]
    {
        let Some(file) = login_desktop_file() else {
            return false;
        };
        if on {
            let Ok(exe) = std::env::current_exe() else {
                return false;
            };
            if let Some(parent) = file.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let body = format!(
                "[Desktop Entry]\nType=Application\nName=Clash Lite\nExec={}\nX-GNOME-Autostart-enabled=true\n",
                exe.display()
            );
            std::fs::write(&file, body).is_ok()
        } else {
            std::fs::remove_file(&file).is_ok() || !file.exists()
        }
    }
    #[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
    {
        let _ = on;
        false
    }
}

fn startup_section(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette, width: f32, first: bool) {
    let strings = clashlite::i18n::t();
    let st = &strings.settings;
    let sys = &st.system;
    section(
        ui,
        app,
        pal,
        width,
        first,
        ICON_STARTUP,
        st.startup.title,
        |ui, app| {
            let silent = app.status.prefs.silent_start;
            let silent_hint = if cfg!(target_os = "linux") {
                st.startup.silent_hint_linux
            } else {
                st.startup.silent_hint
            };
            setting_row(
                ui,
                pal,
                st.startup.window_display,
                Some(silent_hint),
                |ui| {
                    let options = vec![
                        (0usize, st.startup.show_window.to_owned()),
                        (1usize, st.startup.tray_only.to_owned()),
                    ];
                    let current = usize::from(silent);
                    if let Some(next) =
                        dropdown_index(ui, pal, st.startup.window_display, &options, current)
                        && next != current
                    {
                        clashlite::session::send(Message::Set(Change::SilentStart(next == 1)));
                    }
                },
            );
            let page_label = if silent {
                st.startup.when_window_opens
            } else {
                st.startup.default_open
            };
            setting_row(ui, pal, page_label, None, |ui| {
                let labels = [
                    strings.pages.home,
                    strings.pages.proxy,
                    strings.pages.files,
                    strings.pages.links,
                    strings.pages.rules,
                    strings.pages.logs,
                    strings.pages.test,
                    strings.pages.settings,
                ];
                let options: Vec<(usize, String)> = labels
                    .iter()
                    .enumerate()
                    .map(|(i, l)| (i, (*l).to_owned()))
                    .collect();
                let pages_all = [
                    Page::Home,
                    Page::Proxy,
                    Page::Files,
                    Page::Links,
                    Page::Rules,
                    Page::Logs,
                    Page::Test,
                    Page::Settings,
                ];
                let current = pages_all
                    .iter()
                    .position(|p| *p == app.status.prefs.page)
                    .unwrap_or(0);
                if let Some(next) = dropdown_index(ui, pal, page_label, &options, current)
                    && next != current
                {
                    clashlite::session::send(Message::Set(Change::Open(pages_all[next])));
                }
            });

            // Login-at-startup toggle (state queried once, then cached).
            if !app
                .drafts
                .shortcut_texts
                .contains_key("settings:login_state")
            {
                let initial = match login_enabled() {
                    Some(true) => "1",
                    Some(false) => "0",
                    None => "",
                };
                set_store(app, "settings:login_state", initial);
            }
            // NSH disables this while its launch-at-login query is pending
            // (Signal::None), which is permanent in preview rendering.
            let login_known = !app.preview && !get_store(app, "settings:login_state").is_empty();
            let mut login_on = get_store(app, "settings:login_state") == "1";
            if setting_toggle(ui, pal, sys.login, None, &mut login_on, login_known) {
                if set_login(login_on) {
                    set_store(
                        app,
                        "settings:login_state",
                        if login_on { "1" } else { "0" },
                    );
                    app.notify(
                        ToastLevel::Success,
                        if login_on {
                            strings.shell.login_on
                        } else {
                            strings.shell.login_off
                        },
                    );
                } else {
                    app.notify(ToastLevel::Error, strings.shell.login_check);
                }
            }

            let mut startup_proxy = app.status.prefs.startup_proxy;
            if setting_toggle(
                ui,
                pal,
                sys.startup_proxy,
                Some(sys.startup_proxy_hint),
                &mut startup_proxy,
                clashlite::network::supported(),
            ) {
                clashlite::session::send(Message::Set(Change::StartupProxy(startup_proxy)));
            }

            #[cfg(target_os = "macos")]
            {
                let mut dock = app.status.prefs.keep_in_dock;
                if setting_toggle(ui, pal, st.basic.dock_icon, None, &mut dock, true) {
                    clashlite::session::send(Message::Set(Change::KeepInDock(dock)));
                }
            }

            let mut auto_restart = app.status.prefs.auto_restart;
            if setting_toggle(
                ui,
                pal,
                sys.auto_restart,
                Some(sys.auto_restart_hint),
                &mut auto_restart,
                true,
            ) {
                clashlite::session::send(Message::Set(Change::AutoRestart(auto_restart)));
            }

            #[cfg(windows)]
            {
                use clashlite::preferences::EnvType;
                setting_row(
                    ui,
                    pal,
                    st.network.env_type,
                    Some(st.network.env_type_hint),
                    |ui| {
                        let options: Vec<(usize, String)> = EnvType::ALL
                            .iter()
                            .enumerate()
                            .map(|(i, k)| (i, k.label().to_owned()))
                            .collect();
                        let current = EnvType::ALL
                            .iter()
                            .position(|k| *k == app.status.prefs.env_type)
                            .unwrap_or(0);
                        if let Some(next) =
                            dropdown_index(ui, pal, st.network.env_type, &options, current)
                            && next != current
                        {
                            clashlite::session::send(Message::Set(Change::EnvType(
                                EnvType::ALL[next],
                            )));
                        }
                    },
                );
            }
        },
    );
}

fn shortcut_action_label(action: ShortcutAction) -> &'static str {
    let sc = &clashlite::i18n::t().settings.shortcuts;
    match action {
        ShortcutAction::Show => sc.show,
        ShortcutAction::System => sc.system,
        ShortcutAction::Tun => sc.tun,
        ShortcutAction::NextMode => sc.next_mode,
    }
}

enum ShortcutError {
    Invalid,
    NeedModifier,
    Conflict(ShortcutAction),
}

/// Pure-text counterpart of NSH `commands::validate_shortcut_for` (which is
/// gated on the `ui` feature): requires Ctrl/Alt/Cmd-style modifier or an
/// F-key, and rejects duplicates of the other bindings.
fn validate_shortcut(
    action: ShortcutAction,
    raw: &str,
    bindings: clashlite::preferences::ShortcutBindings,
) -> Result<ShortcutKey, ShortcutError> {
    let Some(key) = ShortcutKey::parse(raw) else {
        return Err(ShortcutError::Invalid);
    };
    if key.is_empty() {
        return Ok(ShortcutKey::EMPTY);
    }
    if crate::ui_cpui::shortcuts::ShortcutsState::parse_binding(key.as_str()).is_none() {
        return Err(ShortcutError::Invalid);
    }
    let parts: Vec<&str> = key.as_str().split('+').map(str::trim).collect();
    let (mods, main) = parts.split_at(parts.len().saturating_sub(1));
    let known_mod = |m: &str| {
        matches!(
            m,
            "ctrl" | "control" | "alt" | "cmd" | "command" | "meta" | "win" | "super" | "shift"
        )
    };
    if main.first().is_none_or(|m| m.is_empty()) || !mods.iter().all(|m| known_mod(m)) {
        return Err(ShortcutError::Invalid);
    }
    let has_safe = mods.iter().any(|m| {
        matches!(
            *m,
            "ctrl" | "control" | "alt" | "cmd" | "command" | "meta" | "win" | "super"
        )
    });
    let main_key = main[0];
    let is_fn = main_key
        .strip_prefix('f')
        .and_then(|n| n.parse::<u32>().ok())
        .is_some_and(|n| (1..=24).contains(&n));
    if !has_safe && !is_fn {
        return Err(ShortcutError::NeedModifier);
    }
    let normalize = |s: &str| s.chars().filter(|c| !c.is_whitespace()).collect::<String>();
    for other in ShortcutAction::ALL {
        if other == action {
            continue;
        }
        let existing = bindings.get(other);
        if !existing.is_empty() && normalize(existing.as_str()) == normalize(key.as_str()) {
            return Err(ShortcutError::Conflict(other));
        }
    }
    Ok(key)
}

fn shortcuts_section(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette, width: f32, first: bool) {
    let strings = clashlite::i18n::t();
    let st = &strings.settings;
    let sc = &st.shortcuts;
    section(
        ui,
        app,
        pal,
        width,
        first,
        ICON_KEYBOARD,
        st.section_shortcuts,
        |ui, app| {
            let hint = if cfg!(target_os = "linux") {
                st.basic.shortcuts_hint_linux
            } else {
                st.basic.shortcuts_hint
            };
            let mut enabled = app.status.prefs.global_shortcuts;
            if setting_toggle(ui, pal, st.basic.shortcuts, Some(hint), &mut enabled, true) {
                clashlite::session::send(Message::Set(Change::GlobalShortcuts(enabled)));
            }
            if !app.status.prefs.global_shortcuts {
                return;
            }
            let bindings = app.status.prefs.shortcuts;
            for action in ShortcutAction::ALL {
                let label = shortcut_action_label(action);
                let key = format!("settings:shortcut:{}", action.id());
                if !app.drafts.shortcut_texts.contains_key(&key) {
                    let value = bindings.get(action).as_str().to_owned();
                    set_store(app, &key, value);
                }
                let mut text = get_store(app, &key);
                setting_row(ui, pal, label, None, |ui| {
                    ui.row().gap(8.0).items_center().children(|ui| {
                        ui.container(Style::row().w(150.0)).children(|ui| {
                            if c::field(ui, pal, &mut text, sc.placeholder, false) {
                                set_store(app, &key, text.clone());
                            }
                        });
                        if c::compact(ui, strings.common.save, true) {
                            set_store(app, &key, text.clone());
                            match validate_shortcut(action, &text, bindings) {
                                Ok(parsed) => {
                                    if parsed != bindings.get(action) {
                                        clashlite::session::send(Message::Set(Change::Shortcut(
                                            action, parsed,
                                        )));
                                    }
                                }
                                Err(ShortcutError::NeedModifier) => {
                                    app.notify(ToastLevel::Warn, sc.need_modifier);
                                }
                                Err(ShortcutError::Invalid) => {
                                    app.notify(ToastLevel::Warn, sc.invalid);
                                }
                                Err(ShortcutError::Conflict(other)) => {
                                    app.notify(
                                        ToastLevel::Warn,
                                        sc.conflict(shortcut_action_label(other)),
                                    );
                                }
                            }
                        }
                    });
                });
            }
            ui.row()
                .w(Sizing::FILL)
                .gap(8.0)
                .items_center()
                .justify_between()
                .children(|ui| {
                    ui.container(Style::column().fill()).children(|ui| {
                        subtle(ui, pal, sc.record_hint);
                    });
                    if !bindings.is_default() && c::compact(ui, sc.reset, true) {
                        for action in ShortcutAction::ALL {
                            app.drafts
                                .shortcut_texts
                                .remove(&format!("settings:shortcut:{}", action.id()));
                        }
                        clashlite::session::send(Message::Set(Change::ResetShortcuts));
                    }
                });
        },
    );
}

// --- Network tab ------------------------------------------------------------

fn tab_network(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette, width: f32) {
    if clashlite::network::supported() {
        bypass_section(ui, app, pal, width, true);
    }
    ports_section(ui, app, pal, width, clashlite::network::supported());
    traffic_section(ui, app, pal, width, false);
}

fn bypass_section(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette, width: f32, first: bool) {
    let strings = clashlite::i18n::t();
    let n = &strings.settings.network;
    section(
        ui,
        app,
        pal,
        width,
        first,
        ICON_GLOBE,
        strings.settings.network.takeover,
        |ui, app| {
            let saved = app.status.bypass.join("\n");
            let active = app.status.network.system();
            let ready = app.status.phase != Phase::Starting
                && !app.status.proxy_authorizing
                && !app.status.tun_authorizing
                && !app.status.recovery;
            ui.container(Style::column().w(Sizing::FILL).gap(8.0).pb(8.0))
                .children(|ui| {
                    ui.row()
                        .w(Sizing::FILL)
                        .gap(8.0)
                        .items_center()
                        .justify_between()
                        .children(|ui| {
                            c::row_label(ui, pal, n.bypass);
                            ui.text(format!(
                                "{} / 64",
                                bypass_entry_count(&app.drafts.bypass_text)
                            ))
                            .text_size(tokens::TEXT_SMALL)
                            .text_color(pal.muted)
                            .tabular_nums(true);
                        });
                    subtle(ui, pal, n.bypass_tun_hint);
                    c::multiline_field(
                        ui,
                        pal,
                        &mut app.drafts.bypass_text,
                        n.bypass_placeholder,
                        4,
                        true,
                    );
                    let edited = app.drafts.bypass_text != saved;
                    if edited {
                        ui.row()
                            .w(Sizing::FILL)
                            .pt(4.0)
                            .gap(8.0)
                            .items_center()
                            .children(|ui| {
                                if active {
                                    subtle(ui, pal, n.bypass_apply);
                                }
                                ui.container(Style::row().fill()).children(|_| {});
                                if c::action(ui, strings.common.cancel, true) {
                                    app.drafts.bypass_text.clone_from(&saved);
                                    set_store(app, "settings:bypass_error", "");
                                }
                                if c::primary_action(ui, n.bypass_save, ready) {
                                    let text = app.drafts.bypass_text.clone();
                                    if bypass_entry_count(&text) > 64 {
                                        set_store(app, "settings:bypass_error", "too_many");
                                        app.notify(ToastLevel::Warn, n.bypass_too_many);
                                    } else {
                                        match clashlite::network::parse_bypass(&text) {
                                            Ok(list) => {
                                                set_store(app, "settings:bypass_error", "");
                                                clashlite::session::send(Message::Bypass(list));
                                                app.notify(
                                                    ToastLevel::Success,
                                                    strings.common.saved,
                                                );
                                            }
                                            Err(_) => {
                                                set_store(app, "settings:bypass_error", "invalid");
                                                app.notify(ToastLevel::Warn, n.bypass_invalid);
                                            }
                                        }
                                    }
                                }
                            });
                    } else {
                        subtle(ui, pal, n.bypass_format_hint);
                    }
                    match get_store(app, "settings:bypass_error").as_str() {
                        "too_many" => warning(ui, pal, n.bypass_too_many),
                        "invalid" => warning(ui, pal, n.bypass_invalid),
                        _ => {}
                    }
                });
        },
    );
}

fn copy_button(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette, text: &str) {
    if c::icon_button(ui, pal, "⧉", clashlite::i18n::t().common.copy, true, false) {
        copy_text(ui, app, text);
    }
}

fn ports_section(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette, width: f32, first: bool) {
    let strings = clashlite::i18n::t();
    let n = &strings.settings.network;
    section(ui, app, pal, width, first, ICON_LINK, n.ports, |ui, app| {
        port_row(ui, app, pal);
        let mut fallback = app.status.prefs.fallback;
        if setting_toggle(
            ui,
            pal,
            n.fallback,
            Some(n.fallback_hint),
            &mut fallback,
            true,
        ) {
            clashlite::session::send(Message::Set(Change::Fallback(fallback)));
        }
        lan_row(ui, app, pal);
    });
}

fn port_row(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette) {
    let strings = clashlite::i18n::t();
    let n = &strings.settings.network;
    let saved_text = app
        .status
        .prefs
        .mixed_port
        .map(|p| p.get().to_string())
        .unwrap_or_default();
    let saved_custom = app.status.prefs.mixed_port.is_some();
    let mut custom = flag(app, "settings:port_custom");
    let settled = app.status.phase != Phase::Starting;
    let seed = app
        .status
        .http_port
        .map(|p| p.to_string())
        .unwrap_or_else(|| saved_text.clone());

    setting_row(ui, pal, n.port, None, |ui| {
        ui.row().gap(8.0).items_center().children(|ui| {
            let items = [
                (0usize, n.follow_profile.to_owned()),
                (1usize, n.port_custom.to_owned()),
            ];
            let mode = usize::from(custom);
            if let Some(next) = dropdown_index(ui, pal, n.port, &items, mode) {
                custom = next == 1;
                set_flag(app, "settings:port_custom", custom);
                if custom && app.drafts.port_text.trim().is_empty() {
                    app.drafts.port_text.clone_from(&seed);
                }
            }
            if flag(app, "settings:port_custom") {
                ui.container(Style::row().w(96.0)).children(|ui| {
                    c::field(ui, pal, &mut app.drafts.port_text, "7890", false);
                });
            }
        });
    });

    // Listening address (bold) with one-click copy, or the pending note.
    if app.status.phase == Phase::Running && !app.status.endpoint.is_empty() {
        let endpoint = app
            .status
            .endpoint
            .split(" · ")
            .map(|seg| seg.rsplit(' ').next().unwrap_or(seg).to_owned())
            .collect::<Vec<_>>()
            .join(" · ");
        ui.row().gap(6.0).items_center().children(|ui| {
            c::status_dot(ui, pal.mint, 8.0);
            subtle(ui, pal, n.listening_label);
            ui.text(endpoint.clone())
                .text_size(tokens::TEXT_SMALL)
                .text_color(pal.ink)
                .font_semibold();
            copy_button(ui, app, pal, &endpoint);
        });
    } else {
        subtle(ui, pal, n.port_pending);
    }
    if let Some(configured) = app.status.prefs.mixed_port.and_then(|p| {
        let actual = app.status.http_port?;
        (p.get() != actual && app.status.phase == Phase::Running)
            .then(|| n.port_configured(p.to_string()))
    }) {
        subtle(ui, pal, &configured);
    }

    let custom_now = flag(app, "settings:port_custom");
    let target_edited = if custom_now {
        saved_text.is_empty() || app.drafts.port_text.trim() != saved_text
    } else {
        saved_custom
    };
    let mode_edited = custom_now != saved_custom;
    if target_edited || mode_edited {
        ui.row()
            .w(Sizing::FILL)
            .gap(8.0)
            .items_center()
            .justify_between()
            .children(|ui| {
                subtle(ui, pal, n.port_change_hint);
                ui.row().gap(8.0).children(|ui| {
                    if c::action(ui, strings.common.cancel, true) {
                        app.drafts.port_text.clone_from(&saved_text);
                        set_flag(app, "settings:port_custom", saved_custom);
                        set_store(app, "settings:port_error", "");
                    }
                    if c::primary_action(ui, n.save_port, settled) {
                        let parsed = if flag(app, "settings:port_custom") {
                            let raw = app.drafts.port_text.trim();
                            let ok = !raw.is_empty()
                                && raw.len() <= 5
                                && raw.bytes().all(|c| c.is_ascii_digit());
                            if ok {
                                raw.parse::<std::num::NonZeroU16>().ok().map(Some)
                            } else {
                                None
                            }
                        } else {
                            Some(None)
                        };
                        match parsed {
                            Some(value) => {
                                set_store(app, "settings:port_error", "");
                                clashlite::session::send(Message::Set(Change::MixedPort(value)));
                                app.notify(ToastLevel::Success, strings.common.saved);
                            }
                            None => {
                                set_store(app, "settings:port_error", "1");
                                app.notify(ToastLevel::Warn, n.port_invalid);
                            }
                        }
                    }
                });
            });
    }
    if flag(app, "settings:port_error") {
        warning(ui, pal, n.port_invalid);
    }
}

fn lan_hint(app: &CpuiApp) -> String {
    let lan = &clashlite::i18n::t().settings.lan;
    let state = match (
        app.status.phase == Phase::Running,
        clashlite::core::lan_address(),
        app.status.http_port,
    ) {
        (true, Some(ip), Some(port)) => lan.address(ip, port),
        _ => lan.pending.to_owned(),
    };
    format!("{state}{}", lan.private_only)
}

fn lan_row(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette) {
    let strings = clashlite::i18n::t();
    let lan = &strings.settings.lan;
    let n = &strings.settings.network;
    let on = app.status.prefs.allow_lan;
    let subtitle = if on {
        lan_hint(app)
    } else {
        lan.off.to_owned()
    };
    let mut value = on;
    if setting_toggle(
        ui,
        pal,
        n.allow_lan,
        Some(&subtitle),
        &mut value,
        !app.status.library.busy && app.status.phase != Phase::Starting,
    ) {
        clashlite::session::send(Message::Set(Change::AllowLan(value)));
    }
    if on
        && app.status.phase == Phase::Running
        && let (Some(ip), Some(port)) = (clashlite::core::lan_address(), app.status.http_port)
    {
        let addr = format!("{ip}:{port}");
        ui.row().gap(6.0).items_center().children(|ui| {
            ui.text(addr.clone())
                .text_size(tokens::TEXT_SMALL)
                .text_color(pal.ink)
                .tabular_nums(true);
            copy_button(ui, app, pal, &addr);
        });
    }
}

fn advanced_nav_row(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette) {
    let strings = clashlite::i18n::t();
    if c::b4_nav_sub(
        ui,
        pal,
        strings.studio.network,
        Some(strings.settings.network.advanced_subtitle),
    ) {
        super::features::open(app, 1);
    }
}

fn traffic_section(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette, width: f32, first: bool) {
    let strings = clashlite::i18n::t();
    let n = &strings.settings.network;
    section(
        ui,
        app,
        pal,
        width,
        first,
        ICON_SLIDERS,
        n.traffic,
        |ui, app| {
            let ready = !app.status.library.busy && app.status.phase != Phase::Starting;
            let mut ipv6 = app.status.prefs.ipv6;
            if setting_toggle(ui, pal, n.ipv6, Some(n.ipv6_hint), &mut ipv6, ready) {
                clashlite::session::send(Message::Set(Change::Ipv6(ipv6)));
            }
            let mut sniffer = app.status.prefs.sniffer;
            if setting_toggle(
                ui,
                pal,
                n.sniffer,
                Some(n.sniffer_hint),
                &mut sniffer,
                ready,
            ) {
                clashlite::session::send(Message::Set(Change::Sniffer(sniffer)));
            }
            advanced_nav_row(ui, app, pal);
        },
    );
}

// --- Security & DNS tab -----------------------------------------------------

fn tab_security(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette, width: f32) {
    security_section(ui, app, pal, width, true);
    dns_section(ui, app, pal, width, false);
}

fn security_section(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette, width: f32, first: bool) {
    let strings = clashlite::i18n::t();
    let sys = &strings.settings.system;
    section(
        ui,
        app,
        pal,
        width,
        first,
        ICON_SHIELD,
        strings.settings.security.title,
        |ui, app| {
            let mut fail_closed = app.status.prefs.fail_closed;
            if setting_toggle(
                ui,
                pal,
                sys.fail_closed,
                Some(sys.fail_closed_hint),
                &mut fail_closed,
                clashlite::network::supported(),
            ) && !fail_closed
            {
                set_store(app, "settings:confirm_fail_open", "1");
            } else if fail_closed && app.status.prefs.fail_closed {
                // already on path handled below
            }
            if fail_closed && !app.status.prefs.fail_closed {
                clashlite::session::send(Message::Set(Change::FailClosed(true)));
            }
            if app.status.prefs.fail_closed && flag(app, "settings:confirm_fail_open") {
                let (cancel, ok) = confirm_box(
                    ui,
                    app,
                    pal,
                    sys.fail_closed_confirm,
                    sys.fail_closed_disable,
                );
                if cancel {
                    set_store(app, "settings:confirm_fail_open", "");
                }
                if ok {
                    set_store(app, "settings:confirm_fail_open", "");
                    clashlite::session::send(Message::Set(Change::FailClosed(false)));
                }
            }

            #[cfg(unix)]
            {
                let enabled = app.status.prefs.vault.is_some();
                let previous = app.status.prefs.previous_vault;
                let busy = app.status.library.busy;
                let hint = if cfg!(target_os = "macos") {
                    sys.vault_mac
                } else if cfg!(windows) {
                    sys.vault_windows
                } else {
                    sys.vault_linux
                };
                let mut vault_on = enabled;
                if setting_toggle(ui, pal, sys.vault, Some(hint), &mut vault_on, !busy) {
                    if !vault_on {
                        set_store(app, "settings:confirm_vault_off", "1");
                    } else if !enabled {
                        match clashlite::subscriptions::vault::create(previous) {
                            Ok(id) => {
                                clashlite::session::send(Message::Set(Change::Vault(Some(id))));
                            }
                            Err(_) => {
                                app.notify(ToastLevel::Error, sys.vault_unavailable);
                            }
                        }
                    }
                }
                if enabled && flag(app, "settings:confirm_vault_off") && !busy {
                    let (cancel, ok) =
                        confirm_box(ui, app, pal, sys.vault_off_confirm, sys.vault_off_apply);
                    if cancel {
                        set_store(app, "settings:confirm_vault_off", "");
                    }
                    if ok {
                        set_store(app, "settings:confirm_vault_off", "");
                        clashlite::session::send(Message::Set(Change::Vault(None)));
                    }
                }
            }
            #[cfg(not(unix))]
            let _ = sys;
        },
    );
}

fn dns_field_header(ui: &mut Ui<'_>, pal: &Palette, label: &str, right: String) {
    ui.row()
        .w(Sizing::FILL)
        .gap(8.0)
        .items_center()
        .justify_between()
        .children(|ui| {
            c::row_label(ui, pal, label);
            ui.text(right)
                .text_size(tokens::TEXT_SMALL)
                .text_color(pal.muted)
                .tabular_nums(true);
        });
}

fn dns_section(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette, width: f32, first: bool) {
    let strings = clashlite::i18n::t();
    let d = &strings.settings.dns;
    let sys = &strings.settings.system;
    section(
        ui,
        app,
        pal,
        width,
        first,
        ICON_DNS,
        strings.settings.dns.title,
        |ui, app| {
            let ready = !app.status.library.busy && app.status.phase != Phase::Starting;
            let mode_hint = match app.drafts.dns_mode {
                1 => d.secure_detail,
                2 => d.custom_hint,
                _ => d.follow_hint,
            };
            setting_row(ui, pal, d.mode, None, |ui| {
                let items = [d.mode_follow, sys.secure_dns, d.mode_custom];
                if c::segmented_bar(ui, pal, d.mode, &mut app.drafts.dns_mode, &items) {
                    set_store(app, "settings:dns_error", "");
                }
            });
            subtle(ui, pal, mode_hint);

            if app.drafts.dns_mode == 0 {
                let status_text = if app.status.dns.nameserver.is_empty() {
                    d.custom_unset.to_owned()
                } else {
                    d.custom_configured(app.status.dns.nameserver.len())
                };
                let meta = status_text;
                if c::b4_nav(ui, pal, d.edit_custom, Some(&meta)) {
                    app.drafts.dns_mode = 2;
                    set_store(app, "settings:dns_error", "");
                }
            }

            if app.drafts.dns_mode == 2 {
                dns_field_header(
                    ui,
                    pal,
                    d.main,
                    format!(
                        "{}  {} / 8",
                        d.required,
                        server_count(&app.drafts.dns_nameserver_text.clone())
                    ),
                );
                c::multiline_field(
                    ui,
                    pal,
                    &mut app.drafts.dns_nameserver_text,
                    "223.5.5.5",
                    3,
                    true,
                );
                dns_field_header(
                    ui,
                    pal,
                    d.fallback,
                    format!(
                        "{}  {} / {}",
                        d.optional,
                        server_count(&app.drafts.dns_fallback_text.clone()),
                        clashlite::dns::MAX_SERVERS
                    ),
                );
                c::multiline_field(
                    ui,
                    pal,
                    &mut app.drafts.dns_fallback_text,
                    d.optional,
                    2,
                    true,
                );

                // Domain policy row.
                let policy_meta =
                    d.policy_count(policy_entry_count(&app.drafts.dns_policy_text.clone()));
                if c::b4_nav(ui, pal, d.policy, Some(&policy_meta)) && ready {
                    set_store(
                        app,
                        "settings:policy_modal_text",
                        app.drafts.dns_policy_text.clone(),
                    );
                    set_store(app, "settings:policy_batch", "0");
                    set_store(app, "settings:policy_error", "");
                    app.drafts.open_dialog("dns-policy");
                }

                if clashlite::dns::FAKE_IP_SUPPORTED {
                    let mut fake_ip = flag(app, "settings:dns_fake_ip");
                    if setting_toggle(
                        ui,
                        pal,
                        d.fake_ip,
                        Some(d.fake_ip_hint),
                        &mut fake_ip,
                        ready,
                    ) {
                        set_flag(app, "settings:dns_fake_ip", fake_ip);
                    }
                }

                let filter_label = if app.drafts.dns_fake_ip_filter_text.trim().is_empty() {
                    d.filter_builtin(clashlite::dns::FAKE_IP_FILTER.len())
                } else {
                    d.filter_custom(server_count(&app.drafts.dns_fake_ip_filter_text.clone()))
                };
                let filter_meta = filter_label;
                if c::b4_nav(ui, pal, d.fake_ip_filter, Some(&filter_meta)) && ready {
                    let draft = if app.drafts.dns_fake_ip_filter_text.trim().is_empty() {
                        clashlite::dns::FAKE_IP_FILTER.join("\n")
                    } else {
                        app.drafts.dns_fake_ip_filter_text.clone()
                    };
                    set_store(app, "settings:filter_draft", draft);
                    set_store(app, "settings:filter_error", "");
                    app.drafts.open_dialog("dns-filter");
                }
            }

            advanced_nav_row(ui, app, pal);
        },
    );
}

fn dns_footer(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette) {
    let d = &clashlite::i18n::t().settings.dns;
    let strings = clashlite::i18n::t();
    let running = app.status.phase == Phase::Running;
    let saving = flag(app, "settings:dns_saving");
    let ready = !app.status.library.busy && app.status.phase != Phase::Starting && !saving;
    let edited = dns_edited(app);
    let error = get_store(app, "settings:dns_error");
    if !error.is_empty() {
        warning(ui, pal, &error);
    }
    ui.row()
        .w(Sizing::FILL)
        .gap(8.0)
        .items_center()
        .children(|ui| {
            if c::icon_action(
                ui,
                pal,
                &mut app.assets,
                "settings-dns-flush",
                ICON_REFRESH,
                d.flush,
                running && !saving,
            ) {
                clashlite::session::send(Message::FlushDns);
            }
            ui.container(Style::row().fill()).children(|_| {});
            if edited {
                if c::action(ui, strings.common.cancel, !saving) {
                    let dns = app.status.dns.clone();
                    let secure = app.status.prefs.secure_dns;
                    reset_dns_drafts(app, &dns, secure);
                }
                if c::primary_action(ui, d.save, ready) {
                    let base = app.status.dns.clone();
                    let mode = app.drafts.dns_mode;
                    match edited_dns_mode(app, mode, &base) {
                        Ok((secure, settings)) => {
                            set_store(app, "settings:dns_error", "");
                            set_store(app, "settings:dns_saving", "1");
                            clashlite::session::send(Message::DnsMode(secure, settings));
                            app.notify(ToastLevel::Success, strings.common.saved);
                        }
                        Err(e) => {
                            set_store(app, "settings:dns_error", e);
                        }
                    }
                }
            }
        });
}

fn policy_modal(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette) {
    let strings = clashlite::i18n::t();
    let d = &strings.settings.dns;
    // Direct opens (preview fixtures) bypass the row click that seeds the
    // modal text; fall back to the saved draft once, before any edit.
    if !app
        .drafts
        .shortcut_texts
        .contains_key("settings:policy_modal_text")
    {
        let seeded = app.drafts.dns_policy_text.clone();
        set_store(app, "settings:policy_modal_text", seeded);
    }
    let batch = flag(app, "settings:policy_batch");
    let error = get_store(app, "settings:policy_error");

    // Rows are parsed from the modal text each frame; edits are written back
    // to the stored text immediately so both editors stay in sync.
    let parse_rows = |text: &str| -> Vec<(String, String)> {
        clashlite::dns::parse_policy(text).map_or_else(
            |_| {
                text.split([';', '\n'])
                    .map(str::trim)
                    .filter(|e| !e.is_empty())
                    .filter_map(|e| {
                        e.split_once('=')
                            .map(|(p, s)| (p.trim().to_owned(), s.trim().to_owned()))
                    })
                    .collect()
            },
            |list| {
                list.into_iter()
                    .map(|(p, srv)| (p, srv.join(", ")))
                    .collect()
            },
        )
    };
    let modal_text = get_store(app, "settings:policy_modal_text");
    // RefCell so the modal body (edit) and footer (validate) closures can
    // share the rows without two mutable captures.
    let rows = std::cell::RefCell::new(parse_rows(&modal_text));
    let encode = |rows: &Vec<(String, String)>| -> String {
        rows.iter()
            .filter(|(p, s)| !p.trim().is_empty() || !s.trim().is_empty())
            .map(|(p, s)| format!("{}={}", p.trim(), s.trim()))
            .collect::<Vec<_>>()
            .join("\n")
    };

    let mut structural_changed = false;
    let count_text = format!("{} / {}", rows.borrow().len(), clashlite::dns::MAX_POLICIES);
    // NSH header row: title at gap 12, count at TEXT_SMALL muted right.
    let backdrop = modal(
        ui,
        app,
        pal,
        580.0,
        |ui| {
            ui.row()
                .w(Sizing::FILL)
                .gap(12.0)
                .items_center()
                .justify_between()
                .children(|ui| {
                    c::card_title(ui, pal, d.policy);
                    ui.text(count_text)
                        .text_size(tokens::TEXT_SMALL)
                        .text_color(pal.muted)
                        .truncate();
                });
        },
        |ui, app| {
            subtle(ui, pal, d.policy_hint);
            if batch {
                dialog_multiline(
                    ui,
                    app,
                    "settings:policy_modal_text",
                    "+.corp.example=192.0.2.1",
                    160.0,
                );
                subtle(ui, pal, d.policy_batch_hint);
            } else {
                ui.row().w(Sizing::FILL).gap(8.0).children(|ui| {
                    ui.container(Style::row().fill()).children(|ui| {
                        ui.text(d.policy_domain.to_owned())
                            .text_size(tokens::TEXT_SMALL)
                            .text_color(pal.muted);
                    });
                    ui.container(Style::row().fill()).children(|ui| {
                        ui.text(d.policy_server.to_owned())
                            .text_size(tokens::TEXT_SMALL)
                            .text_color(pal.muted);
                    });
                    // NSH trailing spacer matches the 32px remove button.
                    ui.container(Style::row().w(32.0)).children(|_| {});
                });
                let mut remove_idx: Option<usize> = None;
                ui.scroll().w(Sizing::FILL).max_h(280.0).children(|ui| {
                    ui.column().w(Sizing::FILL).gap(8.0).children(|ui| {
                        for (idx, (orig_pattern, orig_servers)) in
                            rows.borrow().clone().into_iter().enumerate()
                        {
                            let mut pattern = orig_pattern.clone();
                            let mut servers = orig_servers.clone();
                            let mut row_remove = false;
                            ui.row()
                                .w(Sizing::FILL)
                                .gap(8.0)
                                .items_center()
                                .children(|ui| {
                                    ui.container(Style::row().fill()).children(|ui| {
                                        c::field(ui, pal, &mut pattern, "+.corp.example", false);
                                    });
                                    ui.container(Style::row().fill()).children(|ui| {
                                        c::field(ui, pal, &mut servers, "192.0.2.1", false);
                                    });
                                    row_remove =
                                        c::icon_button(ui, pal, "−", d.policy_remove, true, false);
                                });
                            if pattern != orig_pattern || servers != orig_servers {
                                rows.borrow_mut()[idx] = (pattern, servers);
                                structural_changed = true;
                            }
                            if row_remove {
                                remove_idx = Some(idx);
                            }
                        }
                    });
                });
                if let Some(idx) = remove_idx {
                    let mut borrowed = rows.borrow_mut();
                    let at = idx.min(borrowed.len().saturating_sub(1));
                    borrowed.remove(at);
                    structural_changed = true;
                }
                // NSH add row: leading `+` glyph + label, hover fill.
                let mut add_clicked = false;
                c::hover_fill_look(
                    ui.container(
                        Style::row()
                            .h(32.0)
                            .px(8.0)
                            .gap(6.0)
                            .items_center()
                            .rounded(tokens::CONTROL_RADIUS),
                    ),
                    pal,
                )
                .children(|ui| {
                    // NSH add glyph is the 14px PLUS symbol.
                    ui.text("+".to_owned())
                        .text_size(14.0)
                        .text_color(pal.muted);
                    ui.text(d.policy_add.to_owned())
                        .text_size(tokens::TEXT_SMALL)
                        .text_color(pal.ink);
                    add_clicked = c::overlay_click(ui, d.policy_add, true);
                });
                if add_clicked {
                    rows.borrow_mut().push((String::new(), String::new()));
                    structural_changed = true;
                }
                subtle(ui, pal, d.policy_servers_hint);
            }
            if !error.is_empty() {
                dialog_warning(ui, pal, &error);
            }
        },
        |ui, app| {
            c::divider(ui, pal);
            ui.row()
                .w(Sizing::FILL)
                .gap(8.0)
                .items_center()
                .children(|ui| {
                    if batch {
                        if c::ghost_action(ui, d.policy_structured, true) {
                            let text = get_store(app, "settings:policy_modal_text");
                            match clashlite::dns::parse_policy(&text) {
                                Ok(_) => {
                                    set_flag(app, "settings:policy_batch", false);
                                    set_store(app, "settings:policy_error", "");
                                }
                                Err(e) => set_store(app, "settings:policy_error", e),
                            }
                        }
                    } else if c::ghost_action(ui, d.policy_batch, true) {
                        set_store(app, "settings:policy_modal_text", encode(&rows.borrow()));
                        set_flag(app, "settings:policy_batch", true);
                        set_store(app, "settings:policy_error", "");
                    }
                    ui.container(Style::row().fill()).children(|_| {});
                    if c::action(ui, strings.common.cancel, true) {
                        app.drafts.close_dialog();
                    }
                    if c::primary_action(ui, d.policy_complete, true) {
                        if flag(app, "settings:policy_batch") {
                            let text = get_store(app, "settings:policy_modal_text");
                            match clashlite::dns::parse_policy(&text) {
                                Ok(parsed) => {
                                    app.drafts.dns_policy_text =
                                        clashlite::dns::format_policy(&parsed);
                                    app.drafts.close_dialog();
                                }
                                Err(e) => set_store(app, "settings:policy_error", e),
                            }
                        } else {
                            let text = encode(&rows.borrow());
                            // Per-entry validation gives the row number, like NSH.
                            let mut failure: Option<String> = None;
                            for (idx, (pattern, servers)) in rows.borrow().iter().enumerate() {
                                if pattern.trim().is_empty() && servers.trim().is_empty() {
                                    continue;
                                }
                                let line = format!("{}={}", pattern.trim(), servers.trim());
                                if let Err(e) = clashlite::dns::parse_policy(&line) {
                                    failure = Some(format!("{} · {}", idx + 1, e));
                                    break;
                                }
                            }
                            match failure {
                                Some(msg) => set_store(app, "settings:policy_error", msg),
                                None => match clashlite::dns::parse_policy(&text) {
                                    Ok(parsed) => {
                                        app.drafts.dns_policy_text =
                                            clashlite::dns::format_policy(&parsed);
                                        app.drafts.close_dialog();
                                    }
                                    Err(e) => set_store(app, "settings:policy_error", e),
                                },
                            }
                        }
                    }
                });
        },
    );
    if backdrop {
        app.drafts.close_dialog();
    }
    if structural_changed && !batch {
        set_store(app, "settings:policy_modal_text", encode(&rows.borrow()));
    }
}

fn filter_modal(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette) {
    let strings = clashlite::i18n::t();
    let d = &strings.settings.dns;
    // Direct opens (preview fixtures) bypass the row click that seeds the
    // draft; fall back to the saved draft (or the built-in list) once.
    if !app
        .drafts
        .shortcut_texts
        .contains_key("settings:filter_draft")
    {
        let seeded = if app.drafts.dns_fake_ip_filter_text.trim().is_empty() {
            clashlite::dns::FAKE_IP_FILTER.join("\n")
        } else {
            app.drafts.dns_fake_ip_filter_text.clone()
        };
        set_store(app, "settings:filter_draft", seeded);
    }
    let draft_snapshot = get_store(app, "settings:filter_draft");
    let count = clashlite::dns::parse_filter(&draft_snapshot)
        .map(|l| l.len())
        .unwrap_or_else(|_| server_count(&draft_snapshot));
    let error = get_store(app, "settings:filter_error");
    let builtin_text = clashlite::dns::FAKE_IP_FILTER.join(", ");
    let count_text = format!("{count} / {}", clashlite::dns::MAX_POLICIES);
    let backdrop = modal(
        ui,
        app,
        pal,
        580.0,
        |ui| {
            ui.row()
                .w(Sizing::FILL)
                .gap(12.0)
                .items_center()
                .justify_between()
                .children(|ui| {
                    c::card_title(ui, pal, d.fake_ip_filter);
                    ui.text(count_text)
                        .text_size(tokens::TEXT_SMALL)
                        .text_color(pal.muted)
                        .truncate();
                });
        },
        |ui, app| {
            subtle(ui, pal, d.filter_hint);
            dialog_multiline(ui, app, "settings:filter_draft", "*.lan", 150.0);
            // NSH built-in panel: label and list 4px apart (`gap_1`), the
            // list scrolling at most 110px.
            ui.column().w(Sizing::FILL).gap(4.0).children(|ui| {
                ui.text(d.filter_builtin_list(clashlite::dns::FAKE_IP_FILTER.len()))
                    .text_size(tokens::TEXT_SMALL)
                    .text_color(pal.muted)
                    .truncate();
                ui.scroll().w(Sizing::FILL).max_h(110.0).children(|ui| {
                    ui.column().w(Sizing::FILL).children(|ui| {
                        subtle(ui, pal, &builtin_text);
                    });
                });
            });
            if !error.is_empty() {
                dialog_warning(ui, pal, &error);
            }
        },
        |ui, app| {
            c::divider(ui, pal);
            ui.row()
                .w(Sizing::FILL)
                .gap(8.0)
                .items_center()
                .children(|ui| {
                    if c::action(ui, d.filter_restore, true) {
                        set_store(
                            app,
                            "settings:filter_draft",
                            clashlite::dns::FAKE_IP_FILTER.join("\n"),
                        );
                        set_store(app, "settings:filter_error", "");
                    }
                    ui.container(Style::row().fill()).children(|_| {});
                    if c::action(ui, strings.common.cancel, true) {
                        app.drafts.close_dialog();
                    }
                    if c::primary_action(ui, d.policy_complete, true) {
                        let text = get_store(app, "settings:filter_draft");
                        match clashlite::dns::parse_filter(&text) {
                            Ok(parsed) => {
                                app.drafts.dns_fake_ip_filter_text =
                                    clashlite::dns::format_filter(&parsed);
                                app.drafts.close_dialog();
                            }
                            Err(e) => set_store(app, "settings:filter_error", e),
                        }
                    }
                });
        },
    );
    if backdrop {
        app.drafts.close_dialog();
    }
}

// --- Data tab ---------------------------------------------------------------

fn tab_data(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette, width: f32) {
    data_sections(ui, app, pal, width);
    geo_section(ui, app, pal, width, false);
    reset_section(ui, app, pal, width, false);
}

fn data_sections(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette, width: f32) {
    let strings = clashlite::i18n::t();
    backup_section(ui, app, pal, width, true);
    folders_section(ui, app, pal, width, false);
    let _ = strings;
}

const BACKUP_EXPORT_KEY: &str = "settings-backup-export";
const BACKUP_RESTORE_KEY: &str = "settings-backup-restore";

fn backup_section(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette, width: f32, first: bool) {
    let b = &clashlite::i18n::t().files.backup;
    let strings = clashlite::i18n::t();
    // NSH backup uses align_top (pt 10).
    section_top(
        ui,
        app,
        pal,
        width,
        first,
        ICON_BACKUP,
        b.title,
        |ui, app| {
            let ready = !app.status.library.busy && app.status.phase != Phase::Starting;
            // File-dialog results arrive on a later frame; handle once each.
            if let Some(path) = ui
                .file_dialog_result(BACKUP_EXPORT_KEY)
                .and_then(|s| s.first().cloned())
            {
                let shown = get_store(app, "settings:backup_export_sent");
                if shown != path.to_string_lossy() {
                    set_store(
                        app,
                        "settings:backup_export_sent",
                        path.to_string_lossy().into_owned(),
                    );
                    let links = if app
                        .drafts
                        .shortcut_texts
                        .contains_key("settings:backup_links")
                    {
                        flag(app, "settings:backup_links")
                    } else {
                        // NSH default: off.
                        false
                    };
                    if path.extension().is_none() {
                        let mut p = path.clone();
                        p.set_extension("json");
                        clashlite::session::send(Message::Backup { path: p, links });
                    } else {
                        clashlite::session::send(Message::Backup { path, links });
                    }
                }
            }
            if let Some(paths) = ui.file_dialog_result(BACKUP_RESTORE_KEY)
                && let Some(path) = paths.first()
            {
                let value = path.to_string_lossy().into_owned();
                if get_store(app, "settings:backup_restore_path") != value {
                    set_store(app, "settings:backup_restore_path", value);
                }
            }

            subtle(ui, pal, b.hint);
            if !app
                .drafts
                .shortcut_texts
                .contains_key("settings:backup_links")
            {
                // NSH default: 包含订阅链接 off.
                set_store(app, "settings:backup_links", "0");
            }
            let mut links = flag(app, "settings:backup_links");
            if setting_toggle(ui, pal, b.links, None, &mut links, ready) {
                set_flag(app, "settings:backup_links", links);
            }
            ui.row().gap(8.0).children(|ui| {
                if c::action(ui, b.export, ready) {
                    ui.show_file_dialog(
                        BACKUP_EXPORT_KEY,
                        FileDialog::save_file()
                            .title(b.export_title.to_owned())
                            .file_name("clash-lite-backup.json")
                            .filter("JSON", &["json"]),
                    );
                }
                if c::action(ui, b.restore, ready) {
                    ui.show_file_dialog(
                        BACKUP_RESTORE_KEY,
                        FileDialog::open_file()
                            .title(b.restore_title.to_owned())
                            .filter("JSON", &["json"]),
                    );
                }
            });
            let restore_path = get_store(app, "settings:backup_restore_path");
            if !restore_path.is_empty() {
                let name = std::path::Path::new(&restore_path)
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned();
                // NSH backup confirm: caption warn text, buttons start-aligned
                // (the row carries no justify_end).
                ui.text(b.restore_confirm(&name))
                    .text_size(tokens::TEXT_CAPTION)
                    .text_color(pal.warn);
                ui.row().gap(8.0).children(|ui| {
                    if c::action(ui, strings.common.cancel, true) {
                        set_store(app, "settings:backup_restore_path", "");
                    }
                    if c::danger_action(ui, b.restore_apply, ready) {
                        set_store(app, "settings:backup_restore_path", "");
                        clashlite::session::send(Message::Restore(std::path::PathBuf::from(
                            &restore_path,
                        )));
                    }
                });
            }
            if c::b4_nav(ui, pal, strings.studio.migration, None) {
                super::features::open(app, 3);
            }
        },
    );
}

fn folders_section(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette, width: f32, first: bool) {
    let strings = clashlite::i18n::t();
    section(
        ui,
        app,
        pal,
        width,
        first,
        ICON_FOLDER,
        strings.settings.folders.title,
        |ui, app| {
            ui.row()
                .w(Sizing::FILL)
                .gap(16.0)
                .flex_wrap()
                .children(|ui| {
                    for (label, key) in [
                        (strings.tray.data_folder, "data"),
                        (strings.tray.profiles_folder, "profiles"),
                        (strings.tray.app_folder, "bin"),
                    ] {
                        if c::action(ui, &format!("▸ {label} ↗"), true) {
                            let dir = clashlite::session::data_dir();
                            let folder = match key {
                                "bin" => std::env::current_exe()
                                    .ok()
                                    .and_then(|p| p.parent().map(std::path::PathBuf::from))
                                    .unwrap_or(dir),
                                "profiles" => dir.join("profiles"),
                                _ => dir,
                            };
                            clashlite::commands::reveal_folder(&folder);
                        }
                    }
                });
            let _ = app;
        },
    );
}

fn geo_section(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette, width: f32, first: bool) {
    use clashlite::service::GeoRequest;
    let g = &clashlite::i18n::t().geo;
    section(
        ui,
        app,
        pal,
        width,
        first,
        ICON_GLOBE,
        g.title,
        |ui, app| {
            let state = app.status.geo.clone();
            let meta = &state.meta;
            let status = if meta.updated == 0 {
                g.bundled.to_owned()
            } else {
                let (y, m, d) = clashlite::logs::civil((meta.updated / 86400) as i64);
                g.updated(format!("{y}-{m:02}-{d:02}"))
            };
            let (site, mmdb) = (meta.site_url.clone(), meta.mmdb_url.clone());
            let custom: Vec<String> = [&site, &mmdb]
                .into_iter()
                .filter(|u| !u.is_empty())
                .cloned()
                .collect();
            setting_row(ui, pal, "GeoSite & GeoIP", Some(g.hint), |ui| {
                // Top-right single line, never wrapped/truncated (NSH):
                // reserve the full text width so the hint column cannot
                // squeeze it into an ellipsis.
                ui.container(Style::row().w(92.0).items_center().justify_end())
                    .children(|ui| {
                        ui.text(status.clone())
                            .text_size(tokens::TEXT_SMALL)
                            .text_color(pal.muted)
                            .tabular_nums(true)
                            .truncate();
                    });
            });
            setting_row(ui, pal, g.schedule, None, |ui| {
                let days = [0u8, 1, 7, 30];
                let labels = [g.off, g.daily, g.weekly, g.monthly];
                let mut idx = days
                    .iter()
                    .position(|d| *d == app.status.prefs.geo_days)
                    .unwrap_or(2);
                if c::segmented_bar(ui, pal, g.schedule, &mut idx, &labels)
                    && days[idx] != app.status.prefs.geo_days
                {
                    clashlite::session::send(Message::Set(Change::GeoDays(days[idx])));
                }
            });
            {
                let site_text = store(app, "settings:geo_site");
                c::field(ui, pal, site_text, g.site_url, false);
            }
            {
                let mmdb_text = store(app, "settings:geo_mmdb");
                c::field(ui, pal, mmdb_text, g.mmdb_url, false);
            }
            if !custom.is_empty() {
                subtle(ui, pal, &custom.join("  ·  "));
            }
            if let Some(result) = &state.result {
                match result {
                    Ok(msg) => subtle(ui, pal, msg),
                    Err(e) => warning(ui, pal, e),
                }
            }
            ui.row()
                .w(Sizing::FILL)
                .gap(8.0)
                .items_center()
                .children(|ui| {
                    if c::action(ui, g.reset, !state.busy && meta.updated != 0) {
                        clashlite::session::send(Message::Geo(GeoRequest::Reset));
                    }
                    ui.container(Style::row().fill()).children(|_| {});
                    let label = if state.busy { g.updating } else { g.update };
                    if c::primary_action(ui, label, !state.busy) {
                        let source = |key: &str, saved: &str| {
                            let typed = get_store(app, key);
                            let typed = typed.trim();
                            if typed.is_empty() {
                                saved.to_owned()
                            } else {
                                typed.to_owned()
                            }
                        };
                        clashlite::session::send(Message::Geo(GeoRequest::Update {
                            site: source("settings:geo_site", &site),
                            mmdb: source("settings:geo_mmdb", &mmdb),
                        }));
                    }
                });
        },
    );
}

fn reset_section(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette, width: f32, first: bool) {
    let strings = clashlite::i18n::t();
    let at = &strings.settings.advanced;
    section(
        ui,
        app,
        pal,
        width,
        first,
        ICON_REFRESH,
        strings.settings.section_reset,
        |ui, app| {
            let settled = !app.status.library.busy && app.status.phase != Phase::Starting;
            setting_row(ui, pal, at.reset, Some(at.reset_hint), |ui| {
                if c::danger_action(ui, at.reset_action, settled) {
                    set_store(app, "settings:confirm_reset", "1");
                }
            });
            if settled && flag(app, "settings:confirm_reset") {
                let (cancel, ok) = confirm_box(ui, app, pal, at.reset_confirm, at.reset_action);
                if cancel {
                    set_store(app, "settings:confirm_reset", "");
                }
                if ok {
                    set_store(app, "settings:confirm_reset", "");
                    app.drafts.port_text.clear();
                    clashlite::session::send(Message::Set(Change::Reset));
                    clashlite::session::send(Message::Bypass(Vec::new()));
                    app.notify(ToastLevel::Success, at.reset_done);
                }
            }
        },
    );
}

// --- About tab --------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CheckVisual {
    Idle,
    Checking,
    UpToDate,
    Available,
    Downloading,
    Verifying,
    Ready,
    Error,
}

fn check_button_visual(state: &clashlite::updater::State, hold_up_to_date: bool) -> CheckVisual {
    use clashlite::updater::State;
    match state {
        State::Checking => CheckVisual::Checking,
        State::Available(_) => CheckVisual::Available,
        State::Downloading { .. } => CheckVisual::Downloading,
        State::Verifying(_) => CheckVisual::Verifying,
        State::Ready(_) => CheckVisual::Ready,
        State::Failed(_) | State::Missing(_) => CheckVisual::Error,
        State::Current | State::Empty if hold_up_to_date => CheckVisual::UpToDate,
        State::Idle | State::Current | State::Empty => CheckVisual::Idle,
    }
}

const SOURCE_URL: &str = "https://github.com/ClashLite/Clash-Lite";
const RELEASES_URL: &str = "https://github.com/ClashLite/Clash-Lite/releases";
const WEBSITE_URL: &str = "https://clashlite.github.io/ClashLite-web/";
const COMMUNITY_URL: &str = "https://t.me/+aDylVteIMMJhZGU1";
const NOTICES: [(&str, &str); 6] = [
    ("MiSans VF", "Xiaomi MiSans"),
    ("Concord", "GPL-3.0-or-later"),
    ("Lucide", "ISC"),
    ("Twemoji", "CC-BY 4.0"),
    ("Devicon", "MIT"),
    ("Simple Icons", "CC0 1.0"),
];

fn tab_about(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette, width: f32) {
    let strings = clashlite::i18n::t();
    about_hero(ui, app, pal, width);
    section(
        ui,
        app,
        pal,
        width,
        true,
        ICON_REFRESH,
        strings.update.title,
        |ui, app| {
            super::update::render_controls(ui, app, pal);
        },
    );
    about_info_sections(ui, app, pal, width);
}

fn about_hero(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette, _width: f32) {
    let strings = clashlite::i18n::t();
    let u = &strings.update;
    let a = &strings.settings.about;
    let version_line = if clashlite::IS_RELEASE || app.preview {
        format!(
            "{}  ·  {}",
            a.version(clashlite::DISPLAY_VERSION),
            a.tagline
        )
    } else {
        format!("{}  ·  {}", clashlite::DISPLAY_VERSION, a.tagline)
    };
    let dark = pal.dark;
    let scene_svg = if dark {
        ABOUT_SCENE_DARK
    } else {
        ABOUT_SCENE_LIGHT
    };
    let scene_key = if dark {
        "about-scene-hero-dark"
    } else {
        "about-scene-hero-light"
    };
    // NSH `0f2385e`: in dev builds the check button stays visible but
    // disabled at DISABLED_OPACITY instead of tracking updater state.
    let dev_build = !clashlite::IS_RELEASE && !app.preview;
    let state = app.status.update.clone();
    let visual = if dev_build {
        CheckVisual::Idle
    } else {
        check_button_visual(&state, flag(app, "settings:about_up_to_date"))
    };
    let tone = |night: u32, day: u32| Color::hex(if dark { night } else { day });
    let (bg, hover_bg, border_c, fg, label, icon_key, icon_svg): (
        Color,
        Color,
        Color,
        Color,
        &str,
        &str,
        &str,
    ) = match visual {
        CheckVisual::Idle => (
            pal.primary_fill,
            tone(0x3096ff, 0x1e84f0),
            tone(0x284e78, 0x1677e6),
            pal.on_primary,
            u.check,
            "about-check-refresh",
            ICON_UPDATE_REFRESH,
        ),
        CheckVisual::Checking => (
            tone(0x1c334d, 0xe8f3ff),
            tone(0x1c334d, 0xe8f3ff),
            pal.accent.alpha(64.0 / 255.0),
            tone(0x7ebfff, 0x146cd6),
            u.checking,
            "about-check-refresh",
            ICON_UPDATE_REFRESH,
        ),
        CheckVisual::UpToDate => (
            tone(0x17372e, 0xe6f7f1),
            tone(0x17372e, 0xe6f7f1),
            pal.mint.alpha(64.0 / 255.0),
            tone(0x58dab2, 0x0e8363),
            u.up_to_date,
            "about-check-check",
            ICON_UPDATE_CHECK,
        ),
        CheckVisual::Available => (
            pal.primary_fill,
            tone(0x3096ff, 0x1e84f0),
            tone(0x284e78, 0x1677e6),
            pal.on_primary,
            u.found,
            "about-check-download",
            ICON_UPDATE_DOWNLOAD,
        ),
        CheckVisual::Downloading => (
            tone(0x1c334d, 0xe8f3ff),
            tone(0x233f5e, 0xd8ebff),
            pal.accent.alpha(64.0 / 255.0),
            tone(0x7ebfff, 0x146cd6),
            u.progress,
            "about-check-refresh",
            ICON_UPDATE_REFRESH,
        ),
        CheckVisual::Verifying => (
            tone(0x1c334d, 0xe8f3ff),
            tone(0x1c334d, 0xe8f3ff),
            pal.accent.alpha(64.0 / 255.0),
            tone(0x7ebfff, 0x146cd6),
            u.verifying,
            "about-check-refresh",
            ICON_UPDATE_REFRESH,
        ),
        CheckVisual::Ready => (
            tone(0x17372e, 0xe6f7f1),
            tone(0x1d4338, 0xd6efe5),
            pal.mint.alpha(64.0 / 255.0),
            tone(0x58dab2, 0x0e8363),
            u.downloaded,
            "about-check-check",
            ICON_UPDATE_CHECK,
        ),
        CheckVisual::Error => (
            tone(0x45282b, 0xfdebec),
            tone(0x543034, 0xfadadd),
            pal.danger.alpha(64.0 / 255.0),
            tone(0xffada5, 0xc83741),
            u.retry,
            "about-check-refresh",
            ICON_UPDATE_REFRESH,
        ),
    };
    let clickable = !dev_build
        && matches!(
            visual,
            CheckVisual::Idle
                | CheckVisual::Error
                | CheckVisual::Available
                | CheckVisual::Downloading
                | CheckVisual::Ready
        );
    let icon_bitmap = app.assets.bitmap(icon_key, icon_svg, 30, Some(fg));
    // 460x136 display box rasterized at 2x with right-aligned cover slice
    // (matching SVG `preserveAspectRatio="xMaxYMid slice"`).
    let scene_bitmap = app
        .assets
        .bitmap_rect_cover_right(scene_key, scene_svg, 920, 272, None);

    ui.container(
        Style::column()
            .w(Sizing::FILL)
            .h(136.0)
            .mb(8.0)
            .rounded(tokens::CARD_RADIUS)
            .bg(pal.surface)
            .border(1.0, pal.edge.alpha(140.0 / 255.0))
            .overflow_hidden(),
    )
    .children(|ui| {
        if let Some(bitmap) = &scene_bitmap {
            ui.container(
                Style::default()
                    .absolute()
                    .right(0.0)
                    .top(0.0)
                    .w(460.0)
                    .h(136.0)
                    .overflow_hidden(),
            )
            .children(|ui| {
                ui.image(bitmap)
                    .size(460.0, 136.0)
                    .alt("about-scene".to_owned());
            });
        }
        // Seamless left fade: solid surface through 36%, then to transparent.
        ui.container(
            Style::default()
                .absolute()
                .left(0.0)
                .top(0.0)
                .right(0.0)
                .h(136.0)
                .bg_gradient(
                    Gradient::linear(90.0, pal.surface, pal.surface.alpha(0.0))
                        .via(pal.surface)
                        .via_at(0.36),
                ),
        )
        .children(|_| {});
        ui.row()
            .w(Sizing::FILL)
            .h(136.0)
            .px(24.0)
            .gap(20.0)
            .items_center()
            .children(|ui| {
                c::svg_icon(ui, &mut app.assets, "app-logo-about", LOGO, 56, None);
                ui.column().gap(2.0).children(|ui| {
                    ui.text("Clash Lite".to_owned())
                        .text_size(tokens::TEXT_PAGE)
                        .font_bold()
                        .text_color(pal.ink);
                    ui.text(version_line.clone())
                        .text_size(tokens::TEXT_SMALL)
                        .text_color(pal.muted)
                        .tabular_nums(true)
                        .truncate();
                    ui.container(Style::column().pt(10.0)).children(|ui| {
                        let mut btn_style = Style::row()
                            .h(tokens::BTN_H)
                            .px(14.0)
                            .gap(6.0)
                            .items_center()
                            .justify_center()
                            .rounded(tokens::CONTROL_RADIUS)
                            .bg(bg)
                            .border(1.0, border_c);
                        if dev_build {
                            btn_style = btn_style.opacity(tokens::DISABLED_OPACITY);
                        }
                        let btn_container = ui.container(btn_style);
                        let btn_container = if clickable {
                            btn_container
                                .hover(move |s| s.bg(hover_bg))
                                .active(|s| s.opacity(tokens::PRESSED_OPACITY))
                        } else {
                            btn_container
                        };
                        let mut clicked = false;
                        btn_container.children(|ui| {
                            if let Some(bitmap) = &icon_bitmap {
                                ui.image(bitmap).size(15.0, 15.0).alt(label.to_owned());
                            }
                            ui.text(label.to_owned())
                                .text_size(tokens::TEXT_BODY)
                                .font_semibold()
                                .text_color(fg);
                            clicked = c::overlay_click(ui, label, clickable);
                        });
                        if clicked {
                            match visual {
                                CheckVisual::Idle | CheckVisual::Error => {
                                    set_store(app, "settings:about_up_to_date", "");
                                    clashlite::session::send(Message::Update(
                                        clashlite::updater::Action::Check,
                                    ));
                                }
                                CheckVisual::Available
                                | CheckVisual::Downloading
                                | CheckVisual::Ready => {
                                    clashlite::session::send(Message::Update(
                                        clashlite::updater::Action::Details,
                                    ));
                                    app.drafts.open_dialog("update");
                                }
                                _ => {}
                            }
                        }
                    });
                });
            });
    });
}

fn about_info_sections(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette, width: f32) {
    let strings = clashlite::i18n::t();
    let a = &strings.settings.about;
    section(
        ui,
        app,
        pal,
        width,
        false,
        ICON_INFO,
        strings.settings.section_info,
        |ui, app| {
            let core_version = app.status.version.clone();
            let core = if core_version.is_empty() {
                "—".to_owned()
            } else {
                format!("Concord {core_version}")
            };
            c::b4_info_row(ui, pal, a.core, &core);
            c::b4_info_row(ui, pal, a.ui, "CPUI 0.4.3");
            c::b4_info_row(ui, pal, a.license, "PolyForm Noncommercial 1.0.0");
            let open = flag(app, "settings:notices_open");
            if c::b4_nav(ui, pal, a.notices, None) {
                set_flag(app, "settings:notices_open", !open);
            }
            if open {
                for (name, license) in NOTICES {
                    c::b4_info_row(ui, pal, name, license);
                }
            }
        },
    );
    section(
        ui,
        app,
        pal,
        width,
        false,
        ICON_LINK,
        strings.settings.section_links,
        |ui, _app| {
            ui.row()
                .w(Sizing::FILL)
                .gap(8.0)
                .flex_wrap()
                .children(|ui| {
                    for (label, url) in [
                        (a.website, WEBSITE_URL),
                        (a.source, SOURCE_URL),
                        (strings.update.releases, RELEASES_URL),
                        (a.community, COMMUNITY_URL),
                    ] {
                        // NSH project links: muted medium label + arrow at
                        // rest, on a visible hover pill (hover_fill).
                        let mut clicked = false;
                        c::hover_fill_look(
                            ui.container(
                                Style::row()
                                    .h(32.0)
                                    .px(12.0)
                                    .gap(6.0)
                                    .items_center()
                                    .justify_center()
                                    .rounded(tokens::CONTROL_RADIUS),
                            ),
                            pal,
                        )
                        .children(|ui| {
                            ui.text(format!("{label} ↗"))
                                .text_size(tokens::TEXT_BODY)
                                .font_medium()
                                .text_color(pal.muted);
                            clicked = c::overlay_click(ui, label, true);
                        });
                        if clicked {
                            clashlite::commands::open_url(url);
                        }
                    }
                });
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dns_mode_precedence() {
        assert_eq!(dns_mode_of(true, true), 2);
        assert_eq!(dns_mode_of(true, false), 2);
        assert_eq!(dns_mode_of(false, true), 1);
        assert_eq!(dns_mode_of(false, false), 0);
    }

    #[test]
    fn check_button_visual_maps_every_updater_state() {
        use clashlite::updater::State;
        assert_eq!(check_button_visual(&State::Idle, false), CheckVisual::Idle);
        assert_eq!(
            check_button_visual(&State::Current, false),
            CheckVisual::Idle
        );
        assert_eq!(
            check_button_visual(&State::Current, true),
            CheckVisual::UpToDate
        );
        assert_eq!(
            check_button_visual(&State::Empty, true),
            CheckVisual::UpToDate
        );
        assert_eq!(
            check_button_visual(&State::Checking, true),
            CheckVisual::Checking
        );
        assert_eq!(
            check_button_visual(&State::Failed("err".into()), true),
            CheckVisual::Error
        );
        assert_eq!(
            check_button_visual(&State::Verifying("0.7.0".into()), false),
            CheckVisual::Verifying
        );
    }

    #[test]
    fn theme_preview_replaces_accent() {
        for choice in [Some(false), Some(true), None] {
            let markup = theme_preview_markup(choice, 0x1689fa);
            assert!(!markup.contains("#589dff"));
            assert!(markup.contains("#1689fa"));
        }
    }

    #[test]
    fn shortcut_validation_requires_modifier_or_fn() {
        let bindings = clashlite::preferences::ShortcutBindings::default();
        assert!(validate_shortcut(ShortcutAction::Show, "ctrl+alt+x", bindings).is_ok());
        assert!(matches!(
            validate_shortcut(ShortcutAction::Show, "x", bindings),
            Err(ShortcutError::NeedModifier)
        ));
        assert!(validate_shortcut(ShortcutAction::Show, "f5", bindings).is_ok());
        assert!(matches!(
            validate_shortcut(ShortcutAction::Show, "ctrl+alt+p", bindings),
            Err(ShortcutError::Conflict(ShortcutAction::System))
        ));
        assert!(validate_shortcut(ShortcutAction::Show, "", bindings).is_ok());
    }

    #[test]
    fn lan_hint_reports_pending_when_not_running() {
        let app = CpuiApp::for_test();
        let lan = &clashlite::i18n::t().settings.lan;
        let expected = format!("{}{}", lan.pending, lan.private_only);
        assert_eq!(lan_hint(&app), expected);
    }

    #[test]
    fn dns_mode_payload_retention_and_validation() {
        let mut app = CpuiApp::for_test();
        let base = clashlite::dns::Settings {
            custom: true,
            nameserver: vec!["223.5.5.5".into()],
            ..Default::default()
        };
        app.drafts.dns_nameserver_text = "223.5.5.5".into();
        let (secure, follow) = edited_dns_mode(&app, 0, &base).unwrap();
        assert!(!secure && !follow.custom);
        assert_eq!(follow.nameserver, base.nameserver);
        let (secure, encrypted) = edited_dns_mode(&app, 1, &base).unwrap();
        assert!(secure && !encrypted.custom);
        assert_eq!(encrypted.nameserver, base.nameserver);
        let (secure, custom) = edited_dns_mode(&app, 2, &base).unwrap();
        assert!(!secure && custom.custom);
        app.drafts.dns_nameserver_text = "not a server".into();
        assert!(edited_dns_mode(&app, 2, &base).is_err());
    }

    fn settings_harness() -> cpui_test::Harness<CpuiApp> {
        use cpui_test::Role;
        let mut harness = cpui_test::Harness::new(CpuiApp::for_test());
        // Tall window so deep rows (port save, DNS policy) sit inside the
        // settings scroll viewport and stay clickable.
        harness.resize(1200, 1400);
        harness.click(Role::Button, clashlite::i18n::t().pages.settings);
        harness
    }

    #[test]
    fn six_tabs_switch_and_render_their_sections() {
        use cpui_test::Role;
        let s = clashlite::i18n::t();
        let mut harness = settings_harness();
        assert_eq!(harness.app.settings_tab, 0);
        assert!(
            harness.find(Role::Button, s.settings.basic.light).is_some(),
            "theme preview cards render on the general tab"
        );

        harness.click(Role::RadioButton, s.settings.tab_network);
        assert_eq!(harness.app.settings_tab, 1);
        if clashlite::network::supported() {
            assert!(
                harness
                    .find(Role::Label, s.settings.network.bypass)
                    .is_some()
            );
        }

        harness.click(Role::RadioButton, s.settings.tab_security);
        assert_eq!(harness.app.settings_tab, 2);
        assert!(harness.find(Role::Label, s.settings.dns.mode).is_some());
        assert!(
            harness
                .all(Role::Button)
                .iter()
                .any(|e| e.name().is_some_and(|n| n.contains(s.settings.dns.flush))),
            "DNS footer bar with the cache-flush action is present"
        );

        harness.click(Role::RadioButton, s.settings.tab_data);
        assert_eq!(harness.app.settings_tab, 3);
        assert!(harness.find(Role::Label, s.geo.title).is_some());

        harness.click(Role::RadioButton, s.settings.tab_advanced);
        assert_eq!(harness.app.settings_tab, 4);

        harness.click(Role::RadioButton, s.settings.tab_about);
        assert_eq!(harness.app.settings_tab, 5);
        assert!(
            harness
                .all(Role::Label)
                .iter()
                .any(|e| e.name() == Some("Clash Lite")),
            "about hero brand renders (the shell title bar carries the same text)"
        );
        assert!(
            harness
                .find(Role::Label, s.settings.about.license)
                .is_some()
        );
    }

    #[test]
    fn search_filters_entries_and_jumps_to_the_tab() {
        use cpui_test::Role;
        let s = clashlite::i18n::t();
        let mut harness = settings_harness();
        harness.app.drafts.settings_search = "dns".into();
        harness.frame();
        assert!(
            harness
                .find(Role::Label, s.settings.system.secure_dns)
                .is_some()
        );
        harness.click(Role::Button, s.settings.system.secure_dns);
        assert_eq!(harness.app.settings_tab, 2);
        assert!(harness.app.drafts.settings_search.is_empty());
    }

    #[test]
    fn bypass_save_validates_and_confirms() {
        if !clashlite::network::supported() {
            return;
        }
        use cpui_test::Role;
        let s = clashlite::i18n::t();
        let mut harness = settings_harness();
        harness.click(Role::RadioButton, s.settings.tab_network);
        harness.app.drafts.bypass_text = "*.corp.example".into();
        harness.frame();
        harness.click(Role::Button, s.settings.network.bypass_save);
        assert!(
            harness
                .app
                .toasts
                .iter()
                .any(|t| t.message == s.common.saved),
            "saving the bypass list confirms with the saved toast"
        );
        harness.app.drafts.bypass_text = "bad host!".into();
        harness.frame();
        harness.click(Role::Button, s.settings.network.bypass_save);
        // The warning row and the toast carry the same text.
        assert!(
            harness
                .all(Role::Label)
                .iter()
                .any(|e| e.name() == Some(s.settings.network.bypass_invalid))
        );
    }

    #[test]
    fn port_custom_save_validates_range() {
        use cpui_test::Role;
        let s = clashlite::i18n::t();
        let mut harness = settings_harness();
        harness.click(Role::RadioButton, s.settings.tab_network);
        set_flag(&mut harness.app, "settings:port_custom", true);
        harness.app.drafts.port_text = "0".into();
        harness.frame();
        harness.click(Role::Button, s.settings.network.save_port);
        assert!(
            harness
                .all(Role::Label)
                .iter()
                .any(|e| e.name() == Some(s.settings.network.port_invalid))
        );
        harness.app.drafts.port_text = "7890".into();
        harness.frame();
        harness.click(Role::Button, s.settings.network.save_port);
        assert!(
            harness
                .app
                .toasts
                .iter()
                .any(|t| t.message == s.common.saved)
        );
    }

    #[test]
    fn dns_modes_and_both_sub_dialogs() {
        use cpui_test::Role;
        let s = clashlite::i18n::t();
        let mut harness = settings_harness();
        harness.click(Role::RadioButton, s.settings.tab_security);
        assert_eq!(harness.app.drafts.dns_mode, 0);

        harness.click(Role::RadioButton, s.settings.system.secure_dns);
        assert_eq!(harness.app.drafts.dns_mode, 1);
        assert!(
            harness
                .find(Role::Label, s.settings.dns.secure_detail)
                .is_some()
        );

        harness.click(Role::RadioButton, s.settings.dns.mode_custom);
        assert_eq!(harness.app.drafts.dns_mode, 2);
        harness.app.drafts.dns_nameserver_text = "223.5.5.5".into();
        harness.app.drafts.dns_policy_text = "+.corp.example=192.0.2.1".into();
        harness.frame();
        assert!(harness.find(Role::Label, s.settings.dns.main).is_some());

        // Domain-policy dialog: structured -> batch -> complete round-trips.
        harness.click(Role::Button, s.settings.dns.policy);
        assert!(harness.app.drafts.dialog_open("dns-policy"));
        harness.click(Role::Button, s.settings.dns.policy_batch);
        harness.click(Role::Button, s.settings.dns.policy_complete);
        assert!(!harness.app.drafts.dialog_open("dns-policy"));
        assert!(
            harness
                .app
                .drafts
                .dns_policy_text
                .contains("+.corp.example"),
            "policy survives the dialog round-trip: {}",
            harness.app.drafts.dns_policy_text
        );

        // Fake-IP filter dialog: restore the built-in list and complete.
        harness.click(Role::Button, s.settings.dns.fake_ip_filter);
        assert!(harness.app.drafts.dialog_open("dns-filter"));
        harness.click(Role::Button, s.settings.dns.filter_restore);
        harness.click(Role::Button, s.settings.dns.policy_complete);
        assert!(!harness.app.drafts.dialog_open("dns-filter"));
        assert!(harness.app.drafts.dns_fake_ip_filter_text.contains("*.lan"));
        assert_eq!(
            clashlite::dns::FAKE_IP_FILTER.len(),
            22,
            "the built-in list shown in the dialog includes the Tailscale exclusions"
        );
    }
}
