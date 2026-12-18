use super::*;
pub(super) fn update_controls(dialog: bool) -> impl IntoElement {
    use crate::updater::{Action as Update, State};
    let s = session::status();
    let u = &t().update;
    let mut update = view()
        .gap_3()
        .child(section_header(
            u.title,
            // Settings lists the versions under About; the standalone dialog still needs them.
            dialog.then(|| {
                format!(
                    "Clash Lite {}  ·  Concord {}",
                    env!("CARGO_PKG_VERSION"),
                    s.version
                )
            }),
            None,
        ))
        .child(setting_switch(
            u.auto_check,
            s.prefs.auto_update_check,
            true,
            || {
                session::send(Message::Set(Change::AutoUpdateCheck(
                    !session::status().prefs.auto_update_check,
                )))
            },
        ))
        .child(update_channel(s.prefs.update_channel))
        .child(subtle(u.channel_hint))
        .when(
            matches!(s.update.as_ref(), State::Available(_) | State::Ready(_)),
            |v| v.child(subtle(update_label(&s.update))),
        );
    let package = match s.update.as_ref() {
        State::Available(pkg) | State::Ready(pkg) | State::Downloading { package: pkg, .. } => {
            Some(pkg)
        }
        _ => None,
    };
    if dialog
        && let Some(pkg) = package
        && !pkg.notes.trim().is_empty()
    {
        update = update.child(text(numbered_notes(&pkg.notes)));
    }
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
        } => {
            let route = port.map_or_else(
                || u.default_route.to_owned(),
                |p| format!("Clash Lite · 127.0.0.1:{p}"),
            );
            let route = if *retries > 0 {
                u.reconnected(route, retries)
            } else {
                route
            };
            let percent = (*received as f32 / package.size.max(1) as f32).clamp(0., 1.);
            update
                .child(subtle(format!("v{} · {route}", package.version)))
                .child(
                    view().h(px(6.)).rounded(px(3.)).bg(rgb(edge())).child(
                        view()
                            .w(relative(percent))
                            .h(px(6.))
                            .rounded(px(3.))
                            .bg(rgb(accent())),
                    ),
                )
                .child(subtle(format!(
                    "{:.1}%   {} / {}    {}/s",
                    percent * 100.,
                    bytes(*received),
                    bytes(package.size),
                    bytes(speed.unwrap_or_default())
                )))
                .child(danger_action(u.cancel_download, true, || {
                    session::send(Message::Update(Update::Cancel))
                }))
        }
        State::Ready(_pkg) => {
            #[cfg(target_os = "macos")]
            if _pkg.installer {
                update = update.child(subtle(u.dmg_hint)).child(primary_action(
                    u.open_dmg,
                    true,
                    || session::send(Message::Update(Update::Install)),
                ));
            }
            #[cfg(target_os = "linux")]
            if _pkg.installer {
                let appimage = _pkg.appimage();
                update = update
                    .child(subtle(if appimage {
                        u.appimage_hint
                    } else {
                        u.linux_hint
                    }))
                    .child(primary_action(
                        if appimage { u.launch } else { u.install },
                        true,
                        || session::send(Message::Update(Update::Install)),
                    ));
            }
            #[cfg(windows)]
            if _pkg.installer {
                update = update.child(subtle(u.install_hint)).child(primary_action(
                    u.install,
                    true,
                    || session::send(Message::Update(Update::Install)),
                ));
            }
            update.child(action(u.open_folder, true, || {
                session::send(Message::Update(Update::Open))
            }))
        }
        state => {
            let busy = matches!(state, State::Checking | State::Verifying(_));
            let failed = matches!(state, State::Missing(_) | State::Failed(_));
            let label = match state {
                State::Checking => u.checking,
                State::Verifying(_) => u.verifying,
                State::Missing(_) | State::Failed(_) => u.retry,
                _ => u.check,
            };
            let status = match state {
                State::Idle | State::Checking => u.software,
                State::Empty => u.no_release,
                State::Verifying(_) => u.verify_package,
                State::Missing(_) | State::Failed(_) => u.failed,
                _ => u.latest,
            };
            update
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .h(px(42.))
                        .child(text(status))
                        .child(view().flex_1())
                        .child(compact(label, !busy, || {
                            session::send(Message::Update(Update::Check))
                        })),
                )
                .when(failed, |v| v.child(warning(update_label(state))))
        }
    };

    let processing = matches!(
        s.update.as_ref(),
        State::Downloading { .. } | State::Verifying(_)
    );
    if !dialog && (package.is_some() || processing) {
        update = update.child(
            view()
                .flex_row()
                .gap_2()
                .flex_wrap()
                .child(action(
                    if processing { u.progress } else { u.notes },
                    true,
                    || session::send(Message::Update(Update::Details)),
                ))
                .when(!processing, |v| {
                    v.child(action(u.check, true, || {
                        session::send(Message::Update(Update::Check))
                    }))
                }),
        );
    }
    update.child(
        view()
            .flex_row()
            .gap_2()
            .child(action(u.releases, true, || {
                crate::commands::open_url("https://github.com/ClashLite/Clash-Lite/releases");
            }))
            .child(action(u.repository, true, || {
                crate::commands::open_url("https://github.com/ClashLite/ClashLite-web");
            })),
    )
}
fn update_channel(channel: crate::preferences::UpdateChannel) -> impl IntoElement {
    use crate::preferences::UpdateChannel;
    let u = &t().update;
    let label = move || {
        match channel {
            UpdateChannel::Beta => u.beta,
            UpdateChannel::Stable => u.stable,
        }
        .to_owned()
    };
    view()
        .flex_row()
        .items_center()
        .gap_2()
        .child(text(u.channel))
        .child(view().flex_1())
        .child(
            dropdown(label)
                .items(vec![
                    nsh_base::SelectItem::new("stable", u.stable),
                    nsh_base::SelectItem::new("beta", u.beta),
                ])
                .value(Some(SharedString::from(match channel {
                    UpdateChannel::Beta => "beta",
                    UpdateChannel::Stable => "stable",
                })))
                .on_change(|value: &Option<SharedString>| {
                    let next = match value.as_deref() {
                        Some("beta") => UpdateChannel::Beta,
                        _ => UpdateChannel::Stable,
                    };
                    session::send(Message::Set(Change::UpdateChannel(next)));
                }),
        )
}
fn numbered_notes(notes: &str) -> String {
    notes
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .enumerate()
        .map(|(n, s)| {
            let plain = s.trim_start_matches(|c: char| c.is_ascii_digit());
            let label = plain
                .strip_prefix(". ")
                .or_else(|| plain.strip_prefix("、"))
                .unwrap_or(s);
            format!(
                "{}. {}",
                n + 1,
                ["- ", "• ", "* "]
                    .iter()
                    .find_map(|p| label.strip_prefix(p))
                    .unwrap_or(label)
            )
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}
pub(in crate::ui) fn update_dialog() -> impl IntoElement {
    use crate::updater::{Action, State};
    let s = session::status();
    let close = || session::send(Message::Update(Action::Dismiss));
    let u = &t().update;
    if s.update_confirm
        && let State::Ready(pkg) = s.update.as_ref()
    {
        let install = pkg.installer && cfg!(any(windows, target_os = "macos", target_os = "linux"));
        return modal_shell(
            370.,
            None,
            true,
            close,
            view()
                .gap_3()
                .child(title(if install {
                    u.confirm_install
                } else {
                    u.downloaded
                }))
                .child(subtle(if install {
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
                        #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
                        if install {
                            session::send(Message::Update(Action::Install));
                            return;
                        }
                        session::send(Message::Update(Action::Open))
                    })
                    .into_element(),
                ])),
        )
        .into_element();
    }
    let busy = matches!(
        s.update.as_ref(),
        State::Downloading { .. } | State::Verifying(_)
    );
    modal_shell(
        580.,
        None,
        true,
        close,
        view()
            .gap_3()
            .child(scroll().child(update_controls(true)))
            .child(dialog_footer(vec![
                action(
                    if busy { u.background } else { t().common.close },
                    true,
                    close,
                )
                .into_element(),
            ])),
    )
    .into_element()
}
#[test]
fn release_notes_are_numbered_once() {
    assert_eq!(
        numbered_notes("1. 修复\n\n- 新功能"),
        "1. 修复\n\n2. 新功能"
    );
}
fn update_label(state: &crate::updater::State) -> String {
    use crate::updater::State::*;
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
