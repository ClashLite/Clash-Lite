use super::settings::{b4_row, b4_toggle};
use super::*;
use clashlite::updater::{Action as Update, Package, State};

pub(super) fn update_controls() -> impl IntoElement {
    let s = session::status();
    let u = &t().update;
    if !clashlite::IS_RELEASE {
        let actions = view()
            .flex_row()
            .items_center()
            .gap_2()
            .flex_wrap()
            .child(action(u.releases, true, || {
                clashlite::commands::open_url("https://github.com/ClashLite/Clash-Lite/releases");
            }))
            .child(action(u.repository, true, || {
                clashlite::commands::open_url("https://github.com/ClashLite/ClashLite-web");
            }));
        return view().gap_3().child(subtle(u.latest)).child(actions);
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
            update.child(action(u.open_folder, true, || {
                session::send(Message::Update(Update::Open))
            }))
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
    let mut actions = view().flex_row().items_center().gap_2().flex_wrap();
    if package(&s.update).is_some() || processing {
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
    }
    actions = actions
        .child(action(u.releases, true, || {
            clashlite::commands::open_url("https://github.com/ClashLite/Clash-Lite/releases");
        }))
        .child(action(u.repository, true, || {
            clashlite::commands::open_url("https://github.com/ClashLite/ClashLite-web");
        }));
    update.child(actions)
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
    view()
        .gap_2()
        .child(
            view().h(px(6.)).rounded(px(3.)).bg(edge()).child(
                view()
                    .w(relative(percent))
                    .h(px(6.))
                    .rounded(px(3.))
                    .bg(accent()),
            ),
        )
        .child(subtle(format!(
            "{:.1}%   {} / {}    {}/s",
            percent * 100.,
            bytes(received),
            bytes(package.size),
            bytes(speed.unwrap_or_default())
        )))
}
/// The hint and button label for handing a downloaded package to the system installer.
fn installer(pkg: &Package) -> Option<(&'static str, &'static str)> {
    let u = &t().update;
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
/// Our release notes end almost every item with this; only platform-specific notes keep theirs.
const EVERY_PLATFORM: [&str; 2] = ["适用于 Windows 和 Linux。", "Applies to Windows and Linux."]; // l10n: data
/// Five titled notes fit; anything longer scrolls inside the dialog.
const NOTES_MAX_HEIGHT: f32 = 400.;

/// Splits release notes into (title, detail) items; the updater already turned `**title**：` into `title：`.
fn note_items(notes: &str) -> Vec<(Option<&str>, &str)> {
    notes
        .lines()
        .map(str::trim)
        .filter_map(|line| {
            let plain = line.trim_start_matches(|c: char| c.is_ascii_digit());
            let line = plain
                .strip_prefix(". ")
                .or_else(|| plain.strip_prefix("、"))
                .unwrap_or(line);
            let line = ["- ", "• ", "* "]
                .iter()
                .find_map(|p| line.strip_prefix(p))
                .unwrap_or(line);
            let (title, detail) = match line.split_once('：') {
                Some((title, detail)) if title.chars().count() <= 24 => {
                    (Some(title.trim()), detail.trim())
                }
                _ => (None, line),
            };
            let detail = EVERY_PLATFORM
                .iter()
                .find_map(|s| detail.strip_suffix(s))
                .unwrap_or(detail)
                .trim_end();
            (title.is_some() || !detail.is_empty()).then_some((title, detail))
        })
        .collect()
}
fn release_notes(notes: &str) -> impl IntoElement {
    let mut list = view();
    for (n, (heading, detail)) in note_items(notes).into_iter().enumerate() {
        let number = n + 1;
        if n > 0 {
            list = list.child(divider());
        }
        list = list.child(
            view()
                .py(px(12.))
                .gap_1()
                .when_some(heading, |v, h| {
                    v.child(
                        text(format!("{number}. {h}"))
                            .font_weight(crate::ui::components::weight_semibold())
                            .text_size(px(TEXT_BODY)),
                    )
                })
                .when(heading.is_none() && !detail.is_empty(), |v| {
                    v.child(subtle(format!("{number}. {detail}")))
                })
                .when(heading.is_some() && !detail.is_empty(), |v| {
                    v.child(subtle(detail.to_owned()))
                }),
        );
    }
    list
}
pub(in crate::ui) fn update_dialog() -> impl IntoElement {
    let s = session::status();
    let close = || session::send(Message::Update(Update::Dismiss));
    let u = &t().update;
    if s.update_confirm
        && let State::Ready(pkg) = s.update.as_ref()
    {
        let installs =
            pkg.installer && cfg!(any(windows, target_os = "macos", target_os = "linux"));
        return modal_shell(
            370.,
            None,
            true,
            close,
            view()
                .gap_3()
                .child(dialog_title(
                    if installs {
                        u.confirm_install
                    } else {
                        u.downloaded
                    },
                    close,
                ))
                .child(subtle(if installs {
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
    let header = view()
        .gap_1()
        .child(dialog_title(
            if pkg.is_some() { u.found } else { u.title },
            close,
        ))
        .child(match pkg {
            Some(pkg) => view()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(subtle(format!(
                    "{} → {}  ·  {}",
                    clashlite::DISPLAY_VERSION,
                    pkg.version,
                    bytes(pkg.size)
                )))
                .when(pkg.version.contains('-'), |v| {
                    v.child(tag(u.beta, accent()))
                })
                .into_element(),
            None if failed => warning(update_label(&s.update)).into_element(),
            None => subtle(update_label(&s.update)).into_element(),
        });
    let notes = pkg.map(|p| p.notes.trim()).filter(|n| !n.is_empty());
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
        } => Some(
            view()
                .gap_2()
                .child(subtle(route(*retries, *port, s.prefs.update_mirror)))
                .child(progress(*received, *speed, package))
                .into_element(),
        ),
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
    modal_shell(
        520.,
        None,
        true,
        close,
        view()
            .gap_3()
            .flex_shrink(1.)
            .min_h(px(0.))
            .child(header)
            .when_some(notes, |v, notes| {
                v.child(divider())
                    .child(
                        scroll()
                            .test_id("update-details")
                            .flex_shrink(1.)
                            .min_h(px(0.))
                            .max_h(px(NOTES_MAX_HEIGHT))
                            .scrollbar(true)
                            .child(release_notes(notes)),
                    )
                    .child(divider())
            })
            .when_some(status, |v, status| v.child(status))
            .child(dialog_footer(buttons)),
    )
    .into_element()
}
#[test]
fn release_notes_split_into_titled_items() {
    assert_eq!(
        note_items(
            "1. 重启：自动重启。适用于 Windows 和 Linux。\n\n- 新功能\n2. 托盘：仅适用于 Linux。"
        ),
        [
            (Some("重启"), "自动重启。"),
            (None, "新功能"),
            (Some("托盘"), "仅适用于 Linux。"),
        ]
    );
    assert_eq!(
        note_items("Faster：quicker checks. Applies to Windows and Linux."),
        [(Some("Faster"), "quicker checks.")]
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
