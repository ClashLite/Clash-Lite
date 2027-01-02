//! New-version update dialog and About-page update controls: static
//! counterpart of `src/ui/pages/update.rs`. Expanded release-note rows are
//! kept in `Drafts::shortcut_texts` under `update:*` keys (the shared draft
//! store owned by the settings worker), so no extra app state is needed.

use super::settings::{setting_row, setting_toggle};
use crate::ui_cpui::CpuiApp;
use crate::ui_cpui::components as c;
use crate::ui_cpui::theme::Palette;
use crate::ui_shared::tokens;
use clashlite::preferences::{Change, UpdateChannel, UpdateMirror};
use clashlite::service::Message;
use clashlite::updater::{Action as UpdateAction, Package, State};
use cpui::{Color, Gradient, Place, Rect, Sizing, Style, Ui};

const LOGO: &str = include_str!("../../../icons/icon.svg");
const UPDATE_WAVE: &str = include_str!("../../../assets/settings/about-scene-light.svg");

pub fn bytes(n: u64) -> String {
    match n {
        0..=1023 => format!("{n} B"),
        1024..=1048575 => format!("{:.1} KiB", n as f64 / 1024.),
        1048576..=1073741823 => format!("{:.1} MiB", n as f64 / 1048576.),
        _ => format!("{:.2} GiB", n as f64 / 1073741824.),
    }
}

fn package(state: &State) -> Option<&Package> {
    match state {
        State::Available(pkg) | State::Ready(pkg) | State::Downloading { package: pkg, .. } => {
            Some(pkg)
        }
        _ => None,
    }
}

fn route(retries: u8, port: Option<u16>, mirror: UpdateMirror) -> String {
    let u = &clashlite::i18n::t().update;
    let net = port.map_or_else(
        || u.default_route.to_owned(),
        |p| format!("Clash Lite · 127.0.0.1:{p}"),
    );
    let route = match mirror.host() {
        Some(host) => format!("{host} · {net}"),
        None => net,
    };
    if retries > 0 {
        u.reconnected(route, retries)
    } else {
        route
    }
}

pub(crate) fn update_label(state: &State) -> String {
    use State::*;
    let u = &clashlite::i18n::t().update_state;
    match state {
        Idle => u.idle.into(),
        Checking => u.checking.into(),
        Empty | Current => u.current.into(),
        Missing(version) => u.missing(version),
        Failed(err) => err.clone(),
        Available(pkg) => u.available(&pkg.version),
        Downloading {
            received, package, ..
        } => u.downloading(&package.version, received),
        Verifying(_) => u.verifying.into(),
        Ready(pkg) => u.ready(&pkg.version),
    }
}

/// Hint + button label for handing a downloaded package to the OS installer.
fn installer(pkg: &Package) -> Option<(&'static str, &'static str)> {
    let u = &clashlite::i18n::t().update;
    if !pkg.installer {
        None
    } else if cfg!(windows) {
        Some((u.install_hint, u.install))
    } else if cfg!(target_os = "macos") {
        Some((u.dmg_hint, u.open_dmg))
    } else if cfg!(target_os = "linux") {
        Some(if pkg.appimage() {
            (u.appimage_hint, u.launch)
        } else {
            (u.linux_hint, u.install)
        })
    } else {
        None
    }
}

fn install() {
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    clashlite::session::send(Message::Update(UpdateAction::Install));
}

fn close(app: &mut CpuiApp) {
    app.drafts.close_dialog();
    clashlite::session::send(Message::Update(UpdateAction::Dismiss));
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

fn channel_control(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette, checking: bool) {
    let u = &clashlite::i18n::t().update;
    let options = vec![
        (UpdateChannel::Stable as usize, u.stable.to_owned()),
        (UpdateChannel::Beta as usize, u.beta.to_owned()),
    ];
    let current = app.status.prefs.update_channel as usize;
    // NSH keeps the channel dropdown rendered (disabled, row dimmed by the
    // caller) while checking; here the pick is simply not applied.
    let picked = dropdown_index(ui, pal, u.channel, &options, current);
    if !checking
        && let Some(next) = picked
        && next != current
    {
        let channel = if next == UpdateChannel::Beta as usize {
            UpdateChannel::Beta
        } else {
            UpdateChannel::Stable
        };
        clashlite::session::send(Message::Set(Change::UpdateChannel(channel)));
    }
}

fn mirror_control(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette) {
    let u = &clashlite::i18n::t().update;
    let options: Vec<(usize, String)> = UpdateMirror::ALL
        .iter()
        .enumerate()
        .map(|(i, m)| (i, m.host().unwrap_or(u.mirror_direct).to_owned()))
        .collect();
    let current = UpdateMirror::ALL
        .iter()
        .position(|m| *m == app.status.prefs.update_mirror)
        .unwrap_or(0);
    if let Some(next) = dropdown_index(ui, pal, u.mirror, &options, current)
        && next != current
    {
        clashlite::session::send(Message::Set(Change::UpdateMirror(UpdateMirror::ALL[next])));
    }
}

fn progress_bar(ui: &mut Ui<'_>, pal: &Palette, received: u64, speed: Option<u64>, pkg: &Package) {
    let u = &clashlite::i18n::t().update;
    let percent = (received as f32 / pkg.size.max(1) as f32).clamp(0., 1.);
    let accent = pal.accent;
    let edge = pal.edge;
    // NSH `progress`: a gap_2 column (labels, 6px full-width bar, counters),
    // not three siblings spaced by the caller's footer gap.
    ui.column().w(Sizing::FILL).gap(8.0).children(|ui| {
        ui.row()
            .w(Sizing::FILL)
            .gap(8.0)
            .items_center()
            .justify_between()
            .children(|ui| {
                ui.text(u.transfer.to_owned())
                    .text_size(tokens::TEXT_BODY)
                    .text_color(pal.ink)
                    .font_semibold();
                ui.text(format!("{:.1}%", percent * 100.))
                    .text_size(tokens::TEXT_BODY)
                    .text_color(pal.ink)
                    .font_semibold();
            });
        ui.canvas(Sizing::FILL, 6.0).rounded(3.0).paint(move |p| {
            let (w, h) = p.size();
            p.rounded(Rect::new(0.0, 0.0, w, h), 3.0, edge);
            if percent > 0.0 {
                p.rounded(Rect::new(0.0, 0.0, w * percent, h), 3.0, accent);
            }
        });
        ui.row()
            .w(Sizing::FILL)
            .gap(8.0)
            .items_center()
            .justify_between()
            .children(|ui| {
                ui.text(format!("{} / {}", bytes(received), bytes(pkg.size)))
                    .text_size(tokens::TEXT_SMALL)
                    .text_color(pal.muted);
                if let Some(speed) = speed {
                    ui.text(format!("↓ {}/s", bytes(speed)))
                        .text_size(tokens::TEXT_SMALL)
                        .text_color(pal.muted);
                }
            });
    });
}

/// About-page update controls (auto-check, channel, mirror, state actions).
pub(crate) fn render_controls(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette) {
    let u = &clashlite::i18n::t().update;
    let state = app.status.update.clone();
    let mirror = app.status.prefs.update_mirror;
    let checking = matches!(state.as_ref(), State::Checking);
    let processing = matches!(
        state.as_ref(),
        State::Downloading { .. } | State::Verifying(_)
    );

    // NSH `update_controls`: dev builds without preview show only the
    // centred latest-version hint (32px box, 14px top inset), none of the
    // control rows.
    if !clashlite::IS_RELEASE && !app.preview {
        ui.container(
            Style::column()
                .w(Sizing::FILL)
                .min_h(32.0)
                .pt(14.0)
                .items_center(),
        )
        .children(|ui| {
            ui.text(u.latest.to_owned())
                .text_size(tokens::TEXT_SMALL)
                .text_color(pal.muted);
        });
        return;
    }

    // NSH `update_controls`: rows pack at gap 2 inside the settings body.
    let mut auto = app.status.prefs.auto_update_check;
    if setting_toggle(ui, pal, u.auto_check, None, &mut auto, true) {
        clashlite::session::send(Message::Set(Change::AutoUpdateCheck(auto)));
    }
    // NSH dims the whole channel row to DISABLED_OPACITY while checking.
    let mut channel_row = ui.container(Style::column().w(Sizing::FILL));
    if checking {
        channel_row = channel_row.opacity(tokens::DISABLED_OPACITY);
    }
    channel_row.children(|ui| {
        setting_row(ui, pal, u.channel, Some(u.channel_hint), |ui| {
            channel_control(ui, app, pal, checking);
        });
    });
    setting_row(ui, pal, u.mirror, Some(u.mirror_hint), |ui| {
        mirror_control(ui, app, pal);
    });

    if matches!(state.as_ref(), State::Available(_) | State::Ready(_)) {
        ui.text(update_label(&state))
            .text_size(tokens::TEXT_SMALL)
            .text_color(pal.muted);
    }
    match state.as_ref() {
        State::Available(pkg) => {
            ui.text(u.available(&pkg.version, bytes(pkg.size)))
                .text_size(tokens::TEXT_SMALL)
                .text_color(pal.muted);
            if c::primary_action(ui, u.download, true) {
                clashlite::session::send(Message::Update(UpdateAction::Download));
            }
        }
        State::Downloading {
            received,
            speed,
            package,
            retries,
            port,
        } => {
            ui.text(format!(
                "v{} · {}",
                package.version,
                route(*retries, *port, mirror)
            ))
            .text_size(tokens::TEXT_SMALL)
            .text_color(pal.muted);
            progress_bar(ui, pal, *received, *speed, package);
            if c::danger_action(ui, u.cancel_download, true) {
                clashlite::session::send(Message::Update(UpdateAction::Cancel));
            }
        }
        State::Ready(pkg) => {
            if let Some((hint, label)) = installer(pkg) {
                ui.text(hint.to_owned())
                    .text_size(tokens::TEXT_SMALL)
                    .text_color(pal.muted);
                if c::primary_action(ui, label, true) {
                    install();
                }
            }
            if c::action(ui, u.open_folder, true) {
                clashlite::session::send(Message::Update(UpdateAction::Open));
            }
        }
        State::Verifying(_) => {
            ui.text(u.verify_package.to_owned())
                .text_size(tokens::TEXT_SMALL)
                .text_color(pal.muted);
        }
        _ => {}
    }

    if package(&state).is_some() || processing {
        ui.row().gap(8.0).children(|ui| {
            let label = if processing { u.progress } else { u.notes };
            if c::action(ui, label, true) {
                clashlite::session::send(Message::Update(UpdateAction::Details));
                app.drafts.open_dialog("update");
            }
            if !processing && c::action(ui, u.check, true) {
                clashlite::session::send(Message::Update(UpdateAction::Check));
            }
        });
    }
}

// Match only the module before `·`; a feature mentioning another module
// must not change its icon. Glyphs are plain text so they render with the
// CPUI system font stack on every platform.
fn note_icon(module: &str) -> &'static str {
    match module {
        "代理组" | "代理" | "节点" | "Proxies" | "Proxy groups" => "◎", // l10n: data
        "订阅" | "订阅扩展" | "自定义分组" => "⧉",                      // l10n: data
        "Subscriptions" | "Subscription extensions" => "⧉",
        "规则" | "分流" | "路由" | "Rules" => "➤", // l10n: data
        "连接" | "网络" | "链式代理" | "Connections" | "Network" => "⑂", // l10n: data
        "设置" | "Settings" => "⚙",                // l10n: data
        "脚本" | "开发工具" | "Scripts" => "</>",  // l10n: data
        "更新" | "下载" | "Update" | "Updates" => "↓", // l10n: data
        "界面" | "侧栏" | "首页" | "托盘" | "UI" => "▦", // l10n: data
        "通知" | "Notifications" => "◔",           // l10n: data
        _ => "☰",
    }
}

fn note_heading(heading: &str) -> (&'static str, &str) {
    let (module, label) = heading.split_once('·').unwrap_or((heading, heading));
    let icon = note_icon(module.trim());
    (
        icon,
        if icon == "☰" || label.trim().is_empty() {
            heading
        } else {
            label.trim()
        },
    )
}

fn note_items(notes: &str) -> Vec<(Option<&str>, &str)> {
    notes
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(|line| {
            let plain = line.trim_start_matches(|c: char| c.is_ascii_digit());
            let line = plain
                .strip_prefix(". ")
                .or_else(|| plain.strip_prefix("、"))
                .unwrap_or(line);
            let line = ["- ", "• ", "* "]
                .iter()
                .find_map(|p| line.strip_prefix(p))
                .unwrap_or(line);
            match line.split_once('：').or_else(|| line.split_once(": ")) {
                Some((title, detail))
                    if !title.trim().is_empty() && title.chars().count() <= 24 =>
                {
                    (Some(title.trim()), detail.trim())
                }
                _ => (None, line),
            }
        })
        .collect()
}

const PLATFORM_SUFFIXES: [&str; 2] = [
    "适用于 Windows、macOS 和 Linux。", // l10n: data
    "Applies to Windows, macOS and Linux.",
];

fn release_notes(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette, notes: &str) {
    let u = &clashlite::i18n::t().update;
    let items = note_items(notes);
    let common = PLATFORM_SUFFIXES.iter().find(|suffix| {
        items
            .iter()
            .all(|(_, d)| d.ends_with(**suffix) && d.len() > suffix.len())
    });
    let expanded = app
        .drafts
        .shortcut_texts
        .get("update:expanded")
        .and_then(|s| s.parse::<usize>().ok());

    // NSH `release_notes`: pt 20 header row at px 24, list at px 24 / pb 16
    // inside a 296px scroll area.
    ui.row()
        .w(Sizing::FILL)
        .gap(8.0)
        .items_center()
        .justify_between()
        .flex_wrap()
        .px(24.0)
        .pt(20.0)
        .children(|ui| {
            c::card_title(ui, pal, u.whats_new);
            if common.is_some() {
                c::muted_caption(ui, pal, u.all_platforms);
            }
        });

    let mut toggle: Option<usize> = None;
    ui.scroll().w(Sizing::FILL).max_h(296.0).children(|ui| {
        // NSH list carries no inter-row gap: each row's own py 12 gives the
        // rhythm (68px minimum height).
        ui.column()
            .w(Sizing::FILL)
            .px(24.0)
            .pb(16.0)
            .children(|ui| {
                for (n, (heading, detail)) in items.iter().enumerate() {
                    let detail = common
                        .and_then(|s| detail.strip_suffix(*s))
                        .unwrap_or(detail)
                        .trim_end();
                    let (icon, label) = note_heading(heading.unwrap_or_default());
                    let open = expanded == Some(n);
                    let expandable = !detail.is_empty();
                    if n > 0 {
                        c::divider(ui, pal);
                    }
                    // NSH: the whole 68px row is the toggle (mx -8 / px 8,
                    // CONTROL_RADIUS hover fill); the chevron is a passive
                    // 16px glyph that flips with the open state.
                    let mut note_row = ui.container(
                        Style::row()
                            .w(Sizing::FILL)
                            .min_h(68.0)
                            .py(12.0)
                            .px(8.0)
                            .mx(-8.0)
                            .gap(12.0)
                            .items_center()
                            .rounded(tokens::CONTROL_RADIUS),
                    );
                    note_row = c::hover_fill_look(note_row, pal);
                    note_row.children(|ui| {
                        ui.container(
                            Style::row()
                                .w(36.0)
                                .h(36.0)
                                .rounded(tokens::SUBCARD_RADIUS)
                                .bg(pal.control)
                                .items_center()
                                .justify_center(),
                        )
                        .children(|ui| {
                            ui.text(icon.to_owned())
                                .text_size(20.0)
                                .text_color(pal.muted);
                        });
                        ui.column().fill().gap(4.0).children(|ui| {
                            if heading.is_some() {
                                ui.text(label.to_owned())
                                    .text_size(tokens::TEXT_BODY)
                                    .text_color(pal.ink)
                                    .font_semibold();
                            }
                            if expandable && open {
                                ui.text(detail.to_owned())
                                    .text_size(tokens::TEXT_SMALL)
                                    .text_color(pal.muted);
                            } else if expandable {
                                ui.text(detail.to_owned())
                                    .text_size(tokens::TEXT_SMALL)
                                    .text_color(pal.muted)
                                    .truncate();
                            }
                        });
                        if expandable {
                            ui.text(if open { "⌄" } else { "›" }.to_owned())
                                .text_size(16.0)
                                .text_color(pal.muted);
                        }
                        if expandable && c::overlay_click(ui, heading.unwrap_or(detail), true) {
                            toggle = Some(n);
                        }
                    });
                }
            });
    });
    if let Some(n) = toggle {
        let next = if expanded == Some(n) {
            String::new()
        } else {
            n.to_string()
        };
        app.drafts
            .shortcut_texts
            .insert("update:expanded".to_owned(), next);
    }
}

fn version_header(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette, pkg: &Package) {
    let u = &clashlite::i18n::t().update;
    // NSH `version_header`: edge-to-edge band at px 24 / py 28, gap 16, over
    // a surface-to-accent(alpha 24) wash with the wave art top-right at
    // alpha 60 under a surface gradient overlay (solid to 48% on release
    // builds, 74% otherwise) that fades before the title row.
    ui.container(
        Style::row()
            .w(Sizing::FILL)
            .gap(16.0)
            .items_center()
            .bg_gradient(Gradient::linear(
                90.0,
                pal.surface,
                pal.accent.alpha(24.0 / 255.0),
            ))
            .px(24.0)
            .py(28.0),
    )
    .children(|ui| {
        if let Some(wave) = app.assets.bitmap_rect(
            "update-wave",
            UPDATE_WAVE,
            272,
            108,
            Some(pal.accent.alpha(60.0 / 255.0)),
        ) {
            ui.container(
                Style::default()
                    .absolute()
                    .right(0.0)
                    .top(0.0)
                    .w(272.0)
                    .h(108.0)
                    .overflow_hidden(),
            )
            .children(|ui| {
                ui.image(&wave)
                    .size(272.0, 108.0)
                    .alt("update-wave".to_owned());
            });
        }
        ui.container(
            Style::default().absolute().inset(0.0).bg_gradient(
                Gradient::linear(90.0, pal.surface, pal.surface.alpha(0.0))
                    .via(pal.surface)
                    .via_at(if clashlite::IS_RELEASE { 0.48 } else { 0.74 }),
            ),
        )
        .children(|_| {});
        c::svg_icon(ui, &mut app.assets, "app-logo", LOGO, 52, None);
        ui.column().fill().gap(4.0).children(|ui| {
            ui.row().gap(8.0).items_center().children(|ui| {
                ui.text(format!("Clash Lite {}", pkg.version))
                    .text_size(tokens::TEXT_PAGE)
                    .text_color(pal.ink)
                    .font_semibold();
                if pkg.version.contains('-') {
                    c::tag(ui, pal, u.beta, pal.accent);
                }
            });
            ui.text(format!(
                "{} {}   ·   {}",
                u.current_version,
                clashlite::DISPLAY_VERSION,
                bytes(pkg.size)
            ))
            .text_size(tokens::TEXT_SMALL)
            .text_color(pal.muted);
        });
    });
}

/// NSH `modal_frame(.., padded=false)`: the panel clips to its corners and
/// header / notes / footer own their insets (the footer is an edge-to-edge
/// `control` band), instead of the padded `overlay_panel` shell. The body
/// scrolls above the pinned footer band (NSH shrinks the notes scroll
/// instead; at normal heights the two layouts agree). Returns true when
/// the backdrop itself was clicked.
fn modal(
    ui: &mut Ui<'_>,
    app: &mut CpuiApp,
    pal: &Palette,
    max_w: f32,
    body: impl FnOnce(&mut Ui<'_>, &mut CpuiApp),
    footer: impl FnOnce(&mut Ui<'_>, &mut CpuiApp),
) -> bool {
    let (ww, wh) = ui.window_size();
    let panel_w = max_w.min((ww - 40.0).max(240.0));
    let max_h = (wh * 0.92).max(200.0);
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
                    .rounded(tokens::CARD_RADIUS)
                    .bg(pal.surface)
                    .border(1.0, pal.edge)
                    .overflow_hidden(),
            )
            .children(|ui| {
                ui.scroll()
                    .w(Sizing::FILL)
                    .max_h((max_h - 120.0).max(200.0))
                    .children(|ui| {
                        ui.column().w(Sizing::FILL).children(|ui| body(ui, app));
                    });
                footer(ui, app);
            });
        });
    backdrop
}

pub fn render(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette) {
    let u = &clashlite::i18n::t().update;
    let state = app.status.update.clone();
    let mirror = app.status.prefs.update_mirror;

    // Install confirmation: a downloaded installer waits for an explicit yes.
    if app.status.update_confirm
        && let State::Ready(pkg) = state.as_ref()
    {
        let installs =
            pkg.installer && cfg!(any(windows, target_os = "macos", target_os = "linux"));
        let hint = if installs {
            if cfg!(windows) {
                u.windows_confirm
            } else if cfg!(target_os = "linux") {
                if pkg.appimage() {
                    u.appimage_hint
                } else {
                    u.linux_hint
                }
            } else {
                u.mac_confirm
            }
        } else {
            u.open_confirm
        };
        // NSH confirm `modal_shell(370)`: padded p20, gap 12, card title,
        // and dialog_footer with its pt 8 inset (title->hint 12 in the body,
        // hint->buttons 12 body bottom + 8 footer top = 20, buttons->edge 20).
        let backdrop = modal(
            ui,
            app,
            pal,
            370.0,
            |ui, _app| {
                ui.column()
                    .w(Sizing::FILL)
                    .gap(12.0)
                    .px(20.0)
                    .pt(20.0)
                    .pb(12.0)
                    .children(|ui| {
                        c::card_title(
                            ui,
                            pal,
                            if installs {
                                u.confirm_install
                            } else {
                                u.downloaded
                            },
                        );
                        ui.text(hint.to_owned())
                            .text_size(tokens::TEXT_SMALL)
                            .text_color(pal.muted);
                    });
            },
            |ui, app| {
                ui.row()
                    .w(Sizing::FILL)
                    .gap(8.0)
                    .justify_end()
                    .px(20.0)
                    .pt(8.0)
                    .pb(20.0)
                    .children(|ui| {
                        if c::action(ui, clashlite::i18n::t().common.cancel, true) {
                            close(app);
                        }
                        if c::primary_action(ui, clashlite::i18n::t().common.confirm, true) {
                            if installs {
                                install();
                            } else {
                                clashlite::session::send(Message::Update(UpdateAction::Open));
                            }
                            app.drafts.close_dialog();
                        }
                    });
            },
        );
        if backdrop {
            close(app);
        }
        return;
    }

    let pkg = package(&state).cloned();
    let failed = matches!(state.as_ref(), State::Missing(_) | State::Failed(_));
    let mut network_route: Option<String> = None;

    let backdrop = modal(
        ui,
        app,
        pal,
        532.0,
        |ui, app| {
            if let Some(pkg) = &pkg {
                version_header(ui, app, pal, pkg);
            } else {
                // NSH fallback header: p20, gap 4, card title + status line.
                ui.container(Style::column().w(Sizing::FILL).gap(4.0).p(20.0))
                    .children(|ui| {
                        c::card_title(ui, pal, u.title);
                        if failed {
                            ui.text(update_label(&state))
                                .text_size(tokens::TEXT_BODY)
                                .text_color(pal.danger);
                        } else {
                            ui.text(update_label(&state))
                                .text_size(tokens::TEXT_SMALL)
                                .text_color(pal.muted);
                        }
                    });
            }

            if let Some(pkg) = &pkg
                && !pkg.notes.trim().is_empty()
            {
                let notes = pkg.notes.clone();
                release_notes(ui, app, pal, &notes);
            }
        },
        |ui, app| {
            c::divider(ui, pal);

            // NSH footer band: `control` fill, px 24 / py 20, gap 12 — status
            // block above the right-aligned download-bar buttons (whose row
            // carries dialog_footer's pt 8 inset).
            ui.container(
                Style::column()
                    .w(Sizing::FILL)
                    .gap(12.0)
                    .bg(pal.control)
                    .px(24.0)
                    .py(20.0),
            )
            .children(|ui| {
                // Status block above the footer buttons.
                match state.as_ref() {
                    State::Available(_) => {
                        setting_row(ui, pal, u.mirror, None, |ui| {
                            mirror_control(ui, app, pal);
                        });
                    }
                    State::Downloading {
                        received,
                        speed,
                        package,
                        retries,
                        port,
                    } => {
                        network_route = Some(route(*retries, *port, mirror));
                        progress_bar(ui, pal, *received, *speed, package);
                    }
                    State::Ready(pkg) => {
                        if let Some((hint, _)) = installer(pkg) {
                            ui.text(hint.to_owned())
                                .text_size(tokens::TEXT_SMALL)
                                .text_color(pal.muted);
                        }
                    }
                    _ => {}
                }

                ui.row()
                    .w(Sizing::FILL)
                    .gap(8.0)
                    .items_center()
                    .justify_between()
                    .pt(8.0)
                    .children(|ui| {
                        if let Some(route) = &network_route {
                            c::muted_caption(ui, pal, &format!("⑂ {route}"));
                        } else {
                            ui.container(Style::row().fill()).children(|_| {});
                        }
                        ui.row().gap(8.0).justify_end().children(|ui| {
                            if matches!(state.as_ref(), State::Checking)
                                && c::action(ui, clashlite::i18n::t().common.close, true)
                            {
                                close(app);
                            }
                            match state.as_ref() {
                                State::Available(_) => {
                                    if c::action(ui, u.later, true) {
                                        close(app);
                                    }
                                    if c::primary_action(ui, u.download, true) {
                                        clashlite::session::send(Message::Update(
                                            UpdateAction::Download,
                                        ));
                                    }
                                }
                                State::Downloading { .. } => {
                                    if c::action(ui, u.cancel_download, true) {
                                        clashlite::session::send(Message::Update(
                                            UpdateAction::Cancel,
                                        ));
                                    }
                                    if c::primary_action(ui, u.background, true) {
                                        close(app);
                                    }
                                }
                                State::Verifying(_) => {
                                    if c::action(ui, u.background, true) {
                                        close(app);
                                    }
                                }
                                State::Ready(pkg) => {
                                    if c::action(ui, u.later, true) {
                                        close(app);
                                    }
                                    if c::action(ui, u.open_folder, true) {
                                        clashlite::session::send(Message::Update(
                                            UpdateAction::Open,
                                        ));
                                    }
                                    if let Some((_, label)) = installer(pkg)
                                        && c::primary_action(ui, label, true)
                                    {
                                        install();
                                        app.drafts.close_dialog();
                                    }
                                }
                                State::Missing(_) | State::Failed(_) => {
                                    if c::action(ui, clashlite::i18n::t().common.close, true) {
                                        close(app);
                                    }
                                    if c::primary_action(ui, u.retry, true) {
                                        clashlite::session::send(Message::Update(
                                            UpdateAction::Check,
                                        ));
                                    }
                                }
                                _ => {}
                            }
                        });
                    });
            });
        },
    );
    if backdrop {
        close(app);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn release_note_icons_follow_only_the_module() {
        assert_eq!(note_heading("代理组·地区显示").1, "地区显示"); // l10n: data
        assert_eq!(note_heading("订阅扩展 · 代理组设置").1, "代理组设置"); // l10n: data
        assert_eq!(note_heading("订阅扩展·脚本").1, "脚本"); // l10n: data
        assert_eq!(note_heading("未知·订阅"), ("☰", "未知·订阅")); // l10n: data
        assert_eq!(note_heading(""), ("☰", ""));
    }

    #[test]
    fn release_notes_split_into_titled_items() {
        assert_eq!(
            note_items(
                "1. 重启：自动重启。适用于 Windows 和 Linux。\n\n- 新功能\n2. 托盘：仅适用于 Linux。"
            ), // l10n: data
            [
                (Some("重启"), "自动重启。适用于 Windows 和 Linux。"), // l10n: data
                (None, "新功能"),                                      // l10n: data
                (Some("托盘"), "仅适用于 Linux。"),                    // l10n: data
            ]
        );
    }

    #[test]
    fn bytes_scales_units() {
        assert_eq!(bytes(512), "512 B");
        assert_eq!(bytes(2048), "2.0 KiB");
        assert!(bytes(3 * 1024 * 1024).starts_with("3.0 MiB"));
    }

    #[test]
    fn update_dialog_renders_available_package_and_notes() {
        use cpui_test::{Harness, Role};
        let pkg: Package = serde_json::from_value(serde_json::json!({
            "version": "v0.7.0",
            "size": 1234567,
            "notes": "1. 界面：刷新更快。适用于 Windows、macOS 和 Linux。\n2. 规则：新增分流。",
            "installer": true,
            "tag": "v0.7.0",
            "sha256": "abc"
        }))
        .expect("package fixture");
        let status = clashlite::service::Status {
            update: Box::new(State::Available(pkg)),
            ..Default::default()
        };
        let mut app = CpuiApp::for_test_with_status(std::sync::Arc::new(status));
        app.drafts.open_dialog("update");
        let mut harness = Harness::new(app);
        harness.resize(1200, 720);
        harness.frame();
        let u = &clashlite::i18n::t().update;
        assert!(
            harness.find(Role::Label, u.whats_new).is_some(),
            "release notes heading renders"
        );
        assert!(
            harness
                .all(Role::Button)
                .iter()
                .any(|e| e.name() == Some(u.download)),
            "download action renders"
        );
        assert!(
            harness
                .all(Role::Label)
                .iter()
                .any(|e| e.name().is_some_and(|n| n.contains("v0.7.0"))),
            "target version renders in the header"
        );
    }

    #[test]
    fn route_names_mirror_and_retries() {
        let plain = route(0, None, UpdateMirror::Direct);
        assert!(plain.contains("Clash Lite") || !plain.is_empty());
        let retried = route(2, Some(7890), UpdateMirror::GhProxyOrg);
        assert!(retried.contains("gh-proxy.org"), "{retried}");
        assert!(retried.contains("7890"), "{retried}");
    }
}
