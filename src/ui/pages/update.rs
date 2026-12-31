use super::settings::{b4_row, b4_toggle};
use super::*;
use clashlite::updater::{Action as Update, Package, State};

pub(super) fn update_controls() -> impl IntoElement {
    let s = session::status();
    let u = &t().update;
    #[cfg(feature = "ui-preview")]
    let release_ui = clashlite::IS_RELEASE || crate::ui::preview::enabled();
    #[cfg(not(feature = "ui-preview"))]
    let release_ui = clashlite::IS_RELEASE;
    if !release_ui {
        return view()
            .min_h(px(32.))
            .pt(px(14.))
            .justify_center()
            .child(subtle(u.latest));
    }
    let checking = matches!(s.update.as_ref(), State::Checking);
    let rows = view()
        .gap(px(2.))
        .child(b4_toggle(
            u.auto_check,
            None,
            s.prefs.auto_update_check,
            true,
            || {
                session::send(Message::Set(Change::AutoUpdateCheck(
                    !session::status().prefs.auto_update_check,
                )))
            },
        ))
        .child(
            view()
                .when(checking, |v| v.opacity(DISABLED_OPACITY))
                .child(b4_row(
                    u.channel,
                    Some(u.channel_hint.to_owned()),
                    update_channel(s.prefs.update_channel, checking),
                )),
        )
        .child(b4_row(
            u.mirror,
            Some(u.mirror_hint.to_owned()),
            update_mirror(s.prefs.update_mirror),
        ));
    let mut update = view().gap_3().child(rows).when(
        matches!(s.update.as_ref(), State::Available(_) | State::Ready(_)),
        |v| v.child(subtle(update_label(&s.update))),
    );
    update = match s.update.as_ref() {
        State::Available(pkg) => update
            .child(subtle(u.available(&pkg.version, bytes(pkg.size))))
            .child(primary_action(u.download, true, || {
                session::send(Message::Update(Update::Download))
            })),
        State::Downloading {
            received,
            speed,
            package,
            retries,
            port,
        } => update
            .child(subtle(format!(
                "v{} · {}",
                package.version,
                route(*retries, *port, s.prefs.update_mirror)
            )))
            .child(progress(*received, *speed, package))
            .child(danger_action(u.cancel_download, true, || {
                session::send(Message::Update(Update::Cancel))
            })),
        State::Ready(pkg) => {
            if let Some((hint, label)) = installer(pkg) {
                update = update
                    .child(subtle(hint))
                    .child(primary_action(label, true, install));
            }
            update.when(!cfg!(target_os = "android"), |v| {
                v.child(action(u.open_folder, true, || {
                    session::send(Message::Update(Update::Open))
                }))
            })
        }
        State::Verifying(_) => update.child(subtle(u.verify_package)),
        // Checking and retry live in the About header. One-shot results use the
        // service notice queue so fast checks cannot disappear between frames.
        _ => update,
    };

    let processing = matches!(
        s.update.as_ref(),
        State::Downloading { .. } | State::Verifying(_)
    );
    if package(&s.update).is_some() || processing {
        let mut actions = view().flex_row().items_center().gap_2().flex_wrap();
        actions = actions.child(action(
            if processing { u.progress } else { u.notes },
            true,
            || session::send(Message::Update(Update::Details)),
        ));
        if !processing {
            actions = actions.child(action(u.check, true, || {
                session::send(Message::Update(Update::Check))
            }));
        }
        update = update.child(actions);
    }
    update
}
fn package(state: &State) -> Option<&Package> {
    match state {
        State::Available(pkg) | State::Ready(pkg) | State::Downloading { package: pkg, .. } => {
            Some(pkg)
        }
        _ => None,
    }
}
fn route(retries: u8, port: Option<u16>, mirror: clashlite::preferences::UpdateMirror) -> String {
    let u = &t().update;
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
fn progress(received: u64, speed: Option<u64>, package: &Package) -> impl IntoElement {
    let percent = (received as f32 / package.size.max(1) as f32).clamp(0., 1.);
    let label = |value: String| {
        text(value)
            .text_size(px(TEXT_BODY))
            .font_weight(weight_semibold())
    };
    view()
        .gap_2()
        .child(
            view()
                .flex_row()
                .justify_between()
                .child(label(t().update.transfer.into()))
                .child(label(format!("{:.1}%", percent * 100.))),
        )
        .child(
            view().h(px(6.)).rounded(px(3.)).bg(edge()).child(
                view()
                    .w(relative(percent))
                    .h(px(6.))
                    .rounded(px(3.))
                    .bg(accent()),
            ),
        )
        .child(
            view()
                .flex_row()
                .justify_between()
                .items_center()
                .child(subtle(format!(
                    "{} / {}",
                    bytes(received),
                    bytes(package.size)
                )))
                .when_some(speed, |v, speed| {
                    v.child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap_1()
                            .child(symbol(ARROW_DOWN_LINE, 16., muted()))
                            .child(subtle(format!("{}/s", bytes(speed)))),
                    )
                }),
        )
}
/// The hint and button label for handing a downloaded package to the system installer.
fn installer(pkg: &Package) -> Option<(&'static str, &'static str)> {
    let u = &t().update;
    if !pkg.installer {
        None
    } else if cfg!(target_os = "android") {
        Some((u.android_hint, u.install))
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
    #[cfg(any(
        windows,
        target_os = "macos",
        target_os = "linux",
        target_os = "android"
    ))]
    session::send(Message::Update(Update::Install));
}
fn update_channel(
    channel: clashlite::preferences::UpdateChannel,
    checking: bool,
) -> impl IntoElement {
    use clashlite::preferences::UpdateChannel;
    let u = &t().update;
    let label = move || {
        match channel {
            UpdateChannel::Beta => u.beta,
            UpdateChannel::Stable => u.stable,
        }
        .to_owned()
    };
    view().flex_row().child(
        dropdown_state(label, !checking)
            .test_id("update-channel")
            .items(vec![
                nsh_base::SelectItem::new("stable", u.stable),
                nsh_base::SelectItem::new("beta", u.beta),
            ])
            .value(Some(SharedString::from(match channel {
                UpdateChannel::Beta => "beta",
                UpdateChannel::Stable => "stable",
            })))
            .on_change(move |value: &Option<SharedString>| {
                if checking {
                    return;
                }
                let next = match value.as_deref() {
                    Some("beta") => UpdateChannel::Beta,
                    _ => UpdateChannel::Stable,
                };
                session::send(Message::Set(Change::UpdateChannel(next)));
            }),
    )
}
fn update_mirror(mirror: clashlite::preferences::UpdateMirror) -> impl IntoElement {
    use clashlite::preferences::UpdateMirror;
    let u = &t().update;
    let label = move || mirror.host().unwrap_or(u.mirror_direct).to_owned();
    let items: Vec<_> = UpdateMirror::ALL
        .into_iter()
        .map(|m| nsh_base::SelectItem::new(m.id(), m.host().unwrap_or(u.mirror_direct)))
        .collect();
    view().flex_row().child(
        dropdown(label)
            .items(items)
            .value(Some(SharedString::from(mirror.id())))
            .on_change(|value: &Option<SharedString>| {
                let next = value
                    .as_deref()
                    .map(UpdateMirror::from_id)
                    .unwrap_or_default();
                session::send(Message::Set(Change::UpdateMirror(next)));
            }),
    )
}
const NOTES_MAX_HEIGHT: f32 = 296.;
const PLATFORM_SUFFIXES: [&str; 2] = [
    "适用于 Windows、macOS 和 Linux。", // l10n: data
    "Applies to Windows, macOS and Linux.",
];

// Match only the module. A feature name mentioning another module must not change its icon.
fn note_icon(module: &str) -> &'static str {
    match module {
        "代理组" | "代理" | "节点" | "Proxies" | "Proxy groups" => EARTH, // l10n: data
        "订阅" | "订阅扩展" | "自定义分组" => LAYERS,                     // l10n: data
        "Subscriptions" | "Subscription extensions" => LAYERS,
        "规则" | "分流" | "路由" | "Rules" => ROUTE, // l10n: data
        "连接" | "网络" | "链式代理" | "Connections" | "Network" => GIT_BRANCH, // l10n: data
        "设置" | "Settings" => SLIDERS,              // l10n: data
        "脚本" | "开发工具" | "Scripts" => CODE,     // l10n: data
        "更新" | "下载" | "Update" | "Updates" => DOWNLOAD, // l10n: data
        "界面" | "侧栏" | "首页" | "托盘" | "UI" => APP_WINDOW, // l10n: data
        "通知" | "Notifications" => MESSAGE_CIRCLE,  // l10n: data
        _ => ALIGN_LEFT,
    }
}

fn note_heading(heading: &str) -> (&'static str, &str) {
    let (module, label) = heading.split_once('·').unwrap_or((heading, heading));
    let icon = note_icon(module.trim());
    // Unknown modules are still useful context when the glyph cannot identify them.
    (
        icon,
        if icon == ALIGN_LEFT || label.trim().is_empty() {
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

fn release_notes(notes: &str, expanded: Signal<Option<usize>>) -> impl IntoElement {
    let items = note_items(notes);
    // Only lift the platform qualifier when it applies to every entry.
    let common = PLATFORM_SUFFIXES.iter().find(|suffix| {
        items
            .iter()
            .all(|(_, d)| d.ends_with(**suffix) && d.len() > suffix.len())
    });
    let mut list = view().px_6();
    let selected = expanded.get();
    for (n, (heading, detail)) in items.into_iter().enumerate() {
        let detail = common
            .and_then(|s| detail.strip_suffix(*s))
            .unwrap_or(detail)
            .trim_end();
        let (icon, label) = note_heading(heading.unwrap_or_default());
        let open = selected == Some(n);
        let expandable = !detail.is_empty();
        if n > 0 {
            list = list.child(divider());
        }
        let row = view()
            .flex_row()
            .items_center()
            .gap_3()
            .min_h(px(68.))
            .py_3()
            .child(
                view()
                    .w(px(36.))
                    .h(px(36.))
                    .items_center()
                    .justify_center()
                    .rounded(px(SUBCARD_RADIUS))
                    .bg(control())
                    .child(symbol(icon, 20., muted())),
            )
            .child(
                view()
                    .flex_1()
                    .min_w(px(0.))
                    .gap_1()
                    .when(heading.is_some(), |v| {
                        v.child(
                            text(label.to_owned())
                                .font_weight(weight_semibold())
                                .text_size(px(TEXT_BODY)),
                        )
                    })
                    .when(expandable, |v| {
                        v.child(
                            text(detail.to_owned())
                                .text_size(px(TEXT_SMALL))
                                .text_color(muted())
                                .when(!open, |s| s.truncate()),
                        )
                    }),
            )
            .when(expandable, |v| v.child(chevron(open)));
        if expandable {
            list = list.child(
                interactive(button())
                    .test_id(&format!("update-note-{n}"))
                    .accessibility_label(heading.unwrap_or(detail).to_owned())
                    .mx(px(-8.))
                    .px_2()
                    .rounded(px(CONTROL_RADIUS))
                    .child(row.w_full())
                    .on_press(move || {
                        animate_next(true);
                        expanded.set((!open).then_some(n));
                    }),
            );
        } else {
            list = list.child(row);
        }
    }
    view()
        .flex_shrink(1.)
        .min_h(px(0.))
        .pt_5()
        .gap_2()
        .child(
            view()
                .px_6()
                .flex_row()
                .items_center()
                .justify_between()
                .flex_wrap()
                .child(title(t().update.whats_new))
                .when(common.is_some(), |v| {
                    v.child(
                        text(t().update.all_platforms)
                            .text_size(px(TEXT_CAPTION))
                            .text_color(muted()),
                    )
                }),
        )
        .child(
            scroll()
                .test_id("update-details")
                .flex_shrink(1.)
                .min_h(px(0.))
                .max_h(px(NOTES_MAX_HEIGHT))
                .scrollbar(true)
                .child(list.pb_4()),
        )
}

fn version_header(pkg: &Package) -> impl IntoElement {
    let u = &t().update;
    view()
        .flex_row()
        .items_center()
        .px_6()
        .py(px(28.))
        .gap_4()
        .bg_linear_to_r()
        .gradient_from(surface())
        .gradient_to(with_alpha(accent(), 24))
        .child(
            view().absolute().right(px(0.)).top(px(0.)).child(
                svg(cached_svg(UPDATE_WAVE))
                    .w(px(272.))
                    .h(px(108.))
                    .text_color(with_alpha(accent(), 60)),
            ),
        )
        .child(
            view()
                .absolute()
                .inset_0()
                .bg_linear_to_r()
                .gradient_from(surface())
                .gradient_via(surface())
                .gradient_via_position(nsh_core::geometry::Percentage(if clashlite::IS_RELEASE {
                    0.48
                } else {
                    0.74
                }))
                .gradient_to(with_alpha(surface(), 0)),
        )
        .child(svg(cached_svg(LOGO)).w(px(52.)).h(px(52.)))
        .child(
            view()
                .gap_1()
                .flex_1()
                .min_w(px(0.))
                .child(
                    view()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(
                            text(format!("Clash Lite {}", pkg.version))
                                .text_size(px(TEXT_PAGE))
                                .font_weight(weight_semibold()),
                        )
                        .when(pkg.version.contains('-'), |v| {
                            v.child(tag(u.beta, accent()))
                        }),
                )
                .child(subtle(format!(
                    "{} {}   ·   {}",
                    u.current_version,
                    clashlite::DISPLAY_VERSION,
                    bytes(pkg.size)
                ))),
        )
}
pub(in crate::ui) fn update_dialog(expanded: Signal<Option<usize>>) -> impl IntoElement {
    let s = session::status();
    let close = || session::send(Message::Update(Update::Dismiss));
    let u = &t().update;
    if s.update_confirm
        && let State::Ready(pkg) = s.update.as_ref()
    {
        let installs = pkg.installer
            && cfg!(any(
                windows,
                target_os = "macos",
                target_os = "linux",
                target_os = "android"
            ));
        return modal_shell(
            370.,
            None,
            true,
            close,
            view()
                .gap_3()
                .child(title(if installs {
                    u.confirm_install
                } else {
                    u.downloaded
                }))
                .child(subtle(if installs {
                    if cfg!(target_os = "android") {
                        u.android_hint
                    } else if cfg!(windows) {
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
                }))
                .child(dialog_footer(vec![
                    action(t().common.cancel, true, close).into_element(),
                    primary_action(t().common.confirm, true, move || {
                        if installs {
                            install();
                            return;
                        }
                        session::send(Message::Update(Update::Open))
                    })
                    .into_element(),
                ])),
        )
        .into_element();
    }
    let pkg = package(&s.update);
    let failed = matches!(s.update.as_ref(), State::Missing(_) | State::Failed(_));
    let header = if let Some(pkg) = pkg {
        version_header(pkg).into_element()
    } else {
        view()
            .p_5()
            .gap_1()
            .child(title(u.title))
            .child(if failed {
                warning(update_label(&s.update)).into_element()
            } else {
                subtle(update_label(&s.update)).into_element()
            })
            .into_element()
    };
    let notes = pkg.map(|p| p.notes.trim()).filter(|n| !n.is_empty());
    let mut network = None;
    let status = match s.update.as_ref() {
        State::Available(_) => {
            Some(setting_row(u.mirror, None, update_mirror(s.prefs.update_mirror)).into_element())
        }
        State::Downloading {
            received,
            speed,
            package,
            retries,
            port,
        } => {
            network = Some(route(*retries, *port, s.prefs.update_mirror));
            Some(progress(*received, *speed, package).into_element())
        }
        State::Ready(pkg) => installer(pkg).map(|(hint, _)| subtle(hint).into_element()),
        _ => None,
    };
    let buttons = match s.update.as_ref() {
        State::Available(_) => vec![
            action(u.later, true, close).into_element(),
            primary_action(u.download, true, || {
                session::send(Message::Update(Update::Download))
            })
            .into_element(),
        ],
        State::Downloading { .. } => vec![
            action(u.cancel_download, true, || {
                session::send(Message::Update(Update::Cancel))
            })
            .into_element(),
            primary_action(u.background, true, close).into_element(),
        ],
        State::Verifying(_) => vec![action(u.background, true, close).into_element()],
        State::Ready(pkg) => {
            let mut buttons = vec![
                action(u.later, true, close).into_element(),
                #[cfg(not(target_os = "android"))]
                action(u.open_folder, true, || {
                    session::send(Message::Update(Update::Open))
                })
                .into_element(),
            ];
            if let Some((_, label)) = installer(pkg) {
                buttons.push(primary_action(label, true, install).into_element());
            }
            buttons
        }
        State::Missing(_) | State::Failed(_) => vec![
            action(t().common.close, true, close).into_element(),
            primary_action(u.retry, true, || {
                session::send(Message::Update(Update::Check))
            })
            .into_element(),
        ],
        _ => vec![action(t().common.close, true, close).into_element()],
    };
    let footer = view()
        .bg(control())
        .px_6()
        .py_5()
        .gap_3()
        .when_some(status, |v, status| v.child(status))
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_end()
                .flex_wrap()
                .gap_2()
                .when_some(network, |v, route| {
                    v.child(
                        view()
                            .flex_row()
                            .flex_1()
                            .min_w(px(120.))
                            .items_center()
                            .gap_1()
                            .child(symbol(GIT_BRANCH, 16., muted()))
                            .child(
                                text(route)
                                    .flex_1()
                                    .text_color(muted())
                                    .text_size(px(TEXT_CAPTION)),
                            ),
                    )
                })
                .child(dialog_footer(buttons)),
        );
    modal_frame(
        532.,
        None,
        true,
        close,
        false,
        view()
            .flex_shrink(1.)
            .min_h(px(0.))
            .child(header)
            .when_some(notes, |v, notes| v.child(release_notes(notes, expanded)))
            .child(divider())
            .child(footer),
    )
    .into_element()
}
#[test]
fn release_note_icons_follow_only_the_module() {
    assert_eq!(note_heading("代理组·地区显示"), (EARTH, "地区显示"));
    assert_eq!(
        note_heading("订阅扩展 · 代理组设置"),
        (LAYERS, "代理组设置")
    );
    assert_eq!(note_heading("订阅扩展·脚本"), (LAYERS, "脚本"));
    assert_eq!(note_heading("未知·订阅"), (ALIGN_LEFT, "未知·订阅"));
    assert_eq!(note_heading(""), (ALIGN_LEFT, ""));
}
#[test]
fn release_notes_split_into_titled_items() {
    assert_eq!(
        note_items(
            "1. 重启：自动重启。适用于 Windows 和 Linux。\n\n- 新功能\n2. 托盘：仅适用于 Linux。"
        ),
        [
            (Some("重启"), "自动重启。适用于 Windows 和 Linux。"),
            (None, "新功能"),
            (Some("托盘"), "仅适用于 Linux。"),
        ]
    );
    assert_eq!(
        note_items("Faster：quicker checks. Applies to Windows and Linux."),
        [(
            Some("Faster"),
            "quicker checks. Applies to Windows and Linux."
        )]
    );
}
fn update_label(state: &State) -> String {
    use State::*;
    let u = &t().update_state;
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
