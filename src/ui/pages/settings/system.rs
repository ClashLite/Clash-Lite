use super::*;
use crate::ui::features::Tab;

const THEME_LIGHT_SVG: &str = include_str!("../../../../assets/settings/theme-light.svg");
const THEME_DARK_SVG: &str = include_str!("../../../../assets/settings/theme-dark.svg");
const THEME_SYSTEM_SVG: &str = include_str!("../../../../assets/settings/theme-system.svg");

const ICON_CHECK: &str = r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round"><path d="m5 13 4 4L19 7"/></svg>"#;
const ICON_FOLDER_COLORED: &str = r##"<svg viewBox="0 0 24 24" fill="none"><path d="M2 6a2 2 0 0 1 2-2h5l2 2h9a2 2 0 0 1 2 2v10a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2z" fill="#4895df"/><rect x="3" y="8" width="18" height="9" rx="1" fill="#dcf3ff"/><rect x="1.5" y="9" width="21" height="11.4" rx="2" fill="#78c4fa"/></svg>"##;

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

fn theme_selector(current: Option<bool>) -> impl IntoElement {
    let st = &t().settings.basic;
    let accent_rgb = accent_hex();
    let width_bucket = signal(520u16);
    view()
        .w_full()
        .pb(px(10.))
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
            let avail = f32::from(width_bucket.get()).min(560.);
            let gap = if avail < 360. { 10. } else { 16. };
            // 3 equal-width cards, each with 8px ring+padding overhead.
            let card_w = ((avail - gap * 2.) / 3. - 8.).clamp(72., 164.);
            let card_h = (card_w * 92. / 180.).round();
            let options = [
                ("theme-choice-light", st.light, Some(false)),
                ("theme-choice-dark", st.dark, Some(true)),
                ("theme-choice-system", st.system, None),
            ];
            let mut row = view().flex_row().items_start().gap(px(gap));
            for (id, label, value) in options {
                let selected = current == value;
                let src = theme_preview_image(value, accent_rgb);
                let card = button()
                    .test_id(id)
                    .accessibility_label(label)
                    .cursor_pointer()
                    .flex_col()
                    .items_center()
                    .gap(px(9.))
                    .w(px(card_w + 8.))
                    .rounded(px(12.))
                    .active(|b| b.opacity(PRESSED_OPACITY))
                    .on_press(move || {
                        set_color_scheme(appearance(value));
                        if session::status().prefs.dark != value {
                            session::send(Message::Set(Change::Theme(value)));
                        }
                    })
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
                                    .w(px(card_w))
                                    .h(px(card_h))
                                    .rounded(px(8.))
                                    .overflow_hidden()
                                    .border_1()
                                    .border_color(if selected {
                                        with_alpha(edge(), 0)
                                    } else {
                                        edge()
                                    })
                                    .child(svg(src).w(px(card_w)).h(px(card_h))),
                            ),
                    )
                    .child(
                        text(label)
                            .text_size(px(12.5))
                            .font_weight(if selected {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::MEDIUM
                            })
                            .text_color(if selected { ink() } else { muted() }),
                    );
                row = row.child(card);
            }
            row
        }))
}

fn accent_control(current: Option<u32>, i: Inputs) -> impl IntoElement {
    let st = &t().settings.basic;
    let active_rgb = current.unwrap_or(clashlite::preferences::ACCENT_PRESETS[0]);
    let show_hex = signal(false);

    let mut swatches = view()
        .flex_row()
        .flex_wrap()
        .items_center()
        .justify_end()
        .gap(px(9.));
    for (idx, preset) in clashlite::preferences::ACCENT_PRESETS
        .into_iter()
        .enumerate()
    {
        let selected = active_rgb == preset && (current.is_some() || idx == 0);
        let value = if idx == 0 { None } else { Some(preset) };
        let color = AdaptiveColor::rgb(preset, preset);
        let swatch = button()
            .w(px(24.))
            .h(px(24.))
            .rounded(px(12.))
            .items_center()
            .justify_center()
            .border(px(if selected { 1.5 } else { 0. }))
            .border_color(color)
            .cursor_pointer()
            .on_press(move || {
                i.accent_error.set(false);
                session::send(Message::Set(Change::Accent(value)));
            })
            .child(
                view()
                    .w(px(19.))
                    .h(px(19.))
                    .rounded(px(9.5))
                    .bg(color)
                    .items_center()
                    .justify_center()
                    .when(selected, |v| {
                        v.child(symbol(ICON_CHECK, 12., tone(0xffffff, 0xffffff)))
                    }),
            );
        swatches = swatches.child(swatch);
    }

    // Custom hex ring trigger button.
    let custom_ring = button()
        .w(px(22.))
        .h(px(22.))
        .rounded(px(11.))
        .border(px(2.5))
        .border_color(accent())
        .bg(surface())
        .cursor_pointer()
        .tooltip(icon_tooltip(t().settings.custom_accent))
        .on_press(move || show_hex.set(!show_hex.get_untracked()));
    swatches = swatches.child(custom_ring);

    let apply_hex = move || {
        let raw = i.accent_hex.get_untracked();
        if raw.trim().is_empty() {
            i.accent_error.set(false);
            session::send(Message::Set(Change::Accent(None)));
            return;
        }
        if let Some(val) = clashlite::preferences::parse_accent_hex(&raw) {
            i.accent_error.set(false);
            session::send(Message::Set(Change::Accent(Some(val))));
        } else {
            i.accent_error.set(true);
            i.notify(t().settings.basic.accent_invalid);
        }
    };

    view()
        .gap_2()
        .items_end()
        .child(swatches)
        .child(dynamic(move || {
            let open = show_hex.get() || i.accent_error.get();
            let invalid = i.accent_error.get();
            let preview_rgb =
                clashlite::preferences::parse_accent_hex(&i.accent_hex.get()).unwrap_or(active_rgb);
            view().when(open, |v| {
                v.flex_row()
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
                    })
            })
        }))
}

pub(super) fn appearance_section(
    i: Inputs,
    s: &clashlite::service::Status,
    narrow: bool,
) -> AnyElement {
    let st = &t().settings;
    let body = view()
        .gap(px(2.))
        .child(theme_selector(s.prefs.dark))
        .child(b4_row(
            st.basic.accent,
            None,
            accent_control(s.prefs.accent, i),
        ))
        .child(b4_row(
            st.basic.ui_font,
            match s.prefs.ui_font {
                UiFont::MiSans => Some(st.basic.misans_hint.to_owned()),
                UiFont::MacOs if !cfg!(target_os = "macos") => Some(st.basic.macos_hint.to_owned()),
                _ => None,
            },
            font_control(s.prefs.ui_font),
        ))
        .child(b4_row(
            t().language.title,
            None,
            language_control(s.prefs.language),
        ));
    split_section(
        ICON_APPEARANCE,
        st.section_appearance,
        true,
        true,
        narrow,
        body.into_element(),
    )
    .into_element()
}

pub(super) fn startup_section(
    i: Inputs,
    s: &clashlite::service::Status,
    narrow: bool,
) -> AnyElement {
    let st = &t().settings;
    let sys = &st.system;
    let silent = s.prefs.silent_start;
    let page = s.prefs.page;
    let login = i.login.get();

    let mode_label = if silent {
        st.startup.tray_only
    } else {
        st.startup.show_window
    };
    let mode_dropdown = dropdown(move || mode_label.to_owned())
        .items(vec![
            nsh_base::SelectItem::new(st.startup.show_window, st.startup.show_window),
            nsh_base::SelectItem::new(st.startup.tray_only, st.startup.tray_only),
        ])
        .value(Some(SharedString::from(mode_label)))
        .on_change(|value: &Option<SharedString>| {
            let next_silent = value.as_deref() == Some(t().settings.startup.tray_only);
            if session::status().prefs.silent_start != next_silent {
                session::send(Message::Set(Change::SilentStart(next_silent)));
            }
        })
        .w(px(160.));

    let current_page = move || {
        pages()
            .iter()
            .find(|(id, _)| *id == page)
            .map_or("", |(_, label)| *label)
    };
    let page_dropdown = dropdown(move || current_page().to_owned())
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
        .w(px(160.));

    let mut body = view()
        .gap(px(2.))
        .child(b4_row(st.startup.window_display, None, mode_dropdown))
        .child(b4_row(
            if silent {
                st.startup.when_window_opens
            } else {
                st.startup.default_open
            },
            None,
            page_dropdown,
        ))
        .child(b4_toggle(
            sys.login,
            None,
            login.unwrap_or(false),
            login.is_some(),
            move || i.toggle_login(),
        ))
        .child(b4_toggle(
            sys.startup_proxy,
            Some(sys.startup_proxy_hint.into()),
            s.prefs.startup_proxy,
            clashlite::network::supported(),
            || {
                session::send(Message::Set(Change::StartupProxy(
                    !session::status().prefs.startup_proxy,
                )))
            },
        ));

    #[cfg(target_os = "macos")]
    {
        body = body.child(b4_toggle(
            st.basic.dock_icon,
            None,
            s.prefs.keep_in_dock,
            true,
            || {
                session::send(Message::Set(Change::KeepInDock(
                    !session::status().prefs.keep_in_dock,
                )))
            },
        ));
    }

    body = body.child(b4_toggle(
        sys.auto_restart,
        Some(sys.auto_restart_hint.to_owned()),
        s.prefs.auto_restart,
        true,
        || {
            session::send(Message::Set(Change::AutoRestart(
                !session::status().prefs.auto_restart,
            )))
        },
    ));

    split_section(
        ICON_STARTUP,
        st.startup.title,
        false,
        false,
        narrow,
        body.into_element(),
    )
    .into_element()
}

pub(super) fn shortcuts_section(s: &clashlite::service::Status, narrow: bool) -> AnyElement {
    let st = &t().settings;
    let body = b4_toggle(
        st.basic.shortcuts,
        Some(
            if cfg!(target_os = "linux") {
                st.basic.shortcuts_hint_linux
            } else {
                st.basic.shortcuts_hint
            }
            .to_owned(),
        ),
        s.prefs.global_shortcuts,
        true,
        || {
            session::send(Message::Set(Change::GlobalShortcuts(
                !session::status().prefs.global_shortcuts,
            )))
        },
    );
    split_section(
        ICON_KEYBOARD,
        st.section_shortcuts,
        false,
        false,
        narrow,
        body.into_element(),
    )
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
        .p_3()
        .my_1()
        .rounded(px(CONTROL_RADIUS))
        .bg(surface_alt())
        .border_1()
        .border_color(edge())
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

pub(super) fn security_section(
    i: Inputs,
    s: &clashlite::service::Status,
    narrow: bool,
) -> AnyElement {
    let st = &t().settings.system;
    let body = view().gap(px(2.)).child(
        view()
            .child(b4_toggle(
                st.fail_closed,
                Some(st.fail_closed_hint.to_owned()),
                s.prefs.fail_closed,
                clashlite::network::supported(),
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
            }),
    );

    // The vault toggle exists on unix only, so `body` is shadowed here instead
    // of being declared `mut`: Windows would never reassign it.
    #[cfg(unix)]
    let body = {
        let enabled = s.prefs.vault.is_some();
        let previous = s.prefs.previous_vault;
        let busy = s.library.busy;
        body.child(
            view()
                .child(b4_toggle(
                    st.vault,
                    Some(
                        if cfg!(target_os = "macos") {
                            st.vault_mac
                        } else {
                            st.vault_linux
                        }
                        .to_owned(),
                    ),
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
                            let _ =
                                tx.send_blocking(clashlite::subscriptions::vault::create(previous));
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
                }),
        )
    };

    split_section(
        ICON_SHIELD,
        t().settings.security.title,
        true,
        false,
        narrow,
        body.into_element(),
    )
    .into_element()
}

pub(super) fn data_sections(selected: Signal<Option<Tab>>, i: Inputs, narrow: bool) -> AnyElement {
    let s = session::status();
    let ready = !s.library.busy && s.phase != Phase::Starting;

    let backup_body = view()
        .gap_2()
        .child(super::super::library::backup_controls(i, ready))
        .child(b4_nav(t().studio.migration, move || {
            selected.set(Some(Tab::Migration))
        }));

    let mut folders_row = view()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(20.))
        .py(px(6.));
    for (label, key) in [
        (t().tray.data_folder, "data"),
        (t().tray.profiles_folder, "profiles"),
        (t().tray.app_folder, "bin"),
    ] {
        folders_row = folders_row.child(
            button()
                .h(px(34.))
                .flex_row()
                .items_center()
                .gap(px(7.))
                .cursor_pointer()
                .text_color(ink())
                .hover(|s| s.text_color(accent()))
                .on_press(move || reveal(key))
                .child(
                    svg(nsh_core::element::ImageSrc::svg_markup(ICON_FOLDER_COLORED))
                        .w(px(20.))
                        .h(px(20.)),
                )
                .child(
                    text(label)
                        .text_size(px(13.))
                        .font_weight(FontWeight::MEDIUM),
                )
                .child(symbol(ICON_ARROW_UP_RIGHT, 12., muted())),
        );
    }

    view()
        .child(split_section(
            ICON_BACKUP,
            t().files.backup.title,
            true,
            true,
            narrow,
            backup_body.into_element(),
        ))
        .child(split_section(
            ICON_FOLDER,
            t().settings.folders.title,
            false,
            false,
            narrow,
            folders_row.into_element(),
        ))
        .into_element()
}

pub(super) fn advanced_sections(
    i: Inputs,
    s: &clashlite::service::Status,
    narrow: bool,
) -> AnyElement {
    let gt = &t().groups;
    let at = &t().settings.advanced;
    let prefs = s.prefs;
    let idle = !s.testing();
    let settled = !s.library.busy && s.phase != Phase::Starting;

    let probe_body = view()
        .gap(px(2.))
        .child(b4_row(
            gt.probe_target,
            Some(at.probe_hint.to_owned()),
            sliding_segmented(
                "settings-probe-target",
                clashlite::proxy::ProbeTarget::ALL
                    .into_iter()
                    .map(|target| {
                        SegmentSpec::new(
                            target.label(),
                            prefs.probe_target == target,
                            idle,
                            move || {
                                let ms = session::status().prefs.probe_timeout_ms;
                                session::send(Message::Set(Change::Probe(target, ms)));
                            },
                        )
                        .icon(Some(icons::probe_mark(i, target, 16.)))
                    })
                    .collect(),
            ),
        ))
        .child(b4_row(
            gt.timeout,
            None,
            options_bar(
                clashlite::proxy::PROBE_TIMEOUTS
                    .map(|ms| (format!("{} s", f32::from(ms) / 1000.), ms)),
                prefs.probe_timeout_ms,
                idle,
                |ms| {
                    let target = session::status().prefs.probe_target;
                    session::send(Message::Set(Change::Probe(target, ms)))
                },
            ),
        ));

    #[cfg_attr(not(windows), allow(unused_mut))]
    let mut config_body = view().gap(px(4.)).child(b4_row(
        at.view_config,
        Some(at.view_config_hint.to_owned()),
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
    ));

    #[cfg(windows)]
    {
        config_body = config_body.child(b4_row(
            at.uwp,
            Some(at.uwp_hint.to_owned()),
            action(at.uwp_action, !i.loopback_busy.get(), move || {
                i.loopback_busy.set(true);
                let (tx, rx) = async_channel::bounded(1);
                std::thread::spawn(move || {
                    let _ = tx.send_blocking(clashlite::platform::exempt_loopback());
                });
                run_task(i.owner, async move {
                    let result = rx.recv().await;
                    i.loopback_busy.set(false);
                    let at = &t().settings.advanced;
                    use clashlite::platform::Loopback;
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
        ));
    }

    let reset_body = view()
        .child(b4_row(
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
        .child(split_section(
            ICON_ACTIVITY,
            gt.probe_settings,
            true,
            false,
            narrow,
            probe_body.into_element(),
        ))
        .child(split_section(
            ICON_CODE,
            at.view_config,
            false,
            false,
            narrow,
            config_body.into_element(),
        ))
        .child(split_section(
            ICON_REFRESH,
            t().settings.section_reset,
            false,
            false,
            narrow,
            reset_body.into_element(),
        ))
        .when_some(viewer, |v, p| v.child(p))
        .into_element()
}

/// Wide enough for the longest page and language names in every locale.
const SETTING_CHOICE_WIDTH: f32 = 160.;
const SOURCE_URL: &str = "https://github.com/ClashLite/Clash-Lite";
const RELEASES_URL: &str = "https://github.com/ClashLite/Clash-Lite/releases";
const WEBSITE_URL: &str = "https://clashlite.github.io/ClashLite-web/";
const COMMUNITY_URL: &str = "https://t.me/+aDylVteIMMJhZGU1";
/// Bundled programs and assets whose licenses ask to be credited where users can see them.
const NOTICES: [(&str, &str); 8] = [
    ("MiSans VF", "Xiaomi MiSans"),
    ("Geist", "OFL 1.1"),
    ("Inter", "OFL 1.1"),
    ("Concord", "GPL-3.0-or-later"),
    ("Lucide", "ISC"),
    ("Twemoji", "CC-BY 4.0"),
    ("Devicon", "MIT"),
    ("Simple Icons", "CC0 1.0"),
];

pub(super) fn about_hero(s: &clashlite::service::Status) -> AnyElement {
    let a = &t().settings.about;
    let u = &t().update;
    let busy = matches!(
        s.update.as_ref(),
        clashlite::updater::State::Checking
            | clashlite::updater::State::Verifying(_)
            | clashlite::updater::State::Downloading { .. }
    );
    view()
        .w_full()
        .flex_row()
        .items_center()
        .gap(px(16.))
        .pt(px(10.))
        .pb(px(18.))
        .child(
            svg(nsh_core::element::ImageSrc::svg_markup(LOGO))
                .w(px(56.))
                .h(px(56.)),
        )
        .child(
            view()
                .flex_1()
                .min_w(px(0.))
                .gap(px(3.))
                .child(
                    text("Clash Lite")
                        .text_size(px(21.))
                        .font_weight(FontWeight::BOLD)
                        .text_color(ink()),
                )
                .child(
                    text(format!(
                        "{}  ·  {}",
                        a.version(env!("CARGO_PKG_VERSION")),
                        a.tagline
                    ))
                    .text_size(px(12.5))
                    .text_color(muted()),
                ),
        )
        .when(
            !matches!(
                s.update.as_ref(),
                clashlite::updater::State::Available(_)
                    | clashlite::updater::State::Downloading { .. }
                    | clashlite::updater::State::Ready(_)
            ),
            |v| {
                v.child(
                    action(if busy { u.checking } else { u.check }, !busy, || {
                        session::send(Message::Update(clashlite::updater::Action::Check))
                    })
                    .test_id("about-check-update"),
                )
            },
        )
        .into_element()
}

pub(super) fn about_info_sections(core_version: &str, narrow: bool) -> AnyElement {
    let a = &t().settings.about;
    let core = if core_version.is_empty() {
        "—".to_owned()
    } else {
        format!("Concord {core_version}")
    };
    let notices_open = signal(false);

    let info_body = view()
        .gap(px(2.))
        .child(b4_info_row(a.core, core))
        .child(b4_info_row(
            a.ui,
            format!("NSH {}", nsh_core::element::description::VERSION),
        ))
        .child(b4_info_row(a.license, "PolyForm Noncommercial 1.0.0"))
        .child(b4_collapsible(a.notices, notices_open, move || {
            let mut rows = view().gap(px(2.));
            for (name, license) in NOTICES {
                rows = rows.child(b4_info_row(name, license));
            }
            rows.into_element()
        }));

    let mut links_row = view()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(18.))
        .py(px(8.));
    for (label, url) in [
        (a.website, WEBSITE_URL),
        (a.source, SOURCE_URL),
        (t().update.releases, RELEASES_URL),
        (a.community, COMMUNITY_URL),
    ] {
        links_row = links_row.child(
            button()
                .h(px(30.))
                .flex_row()
                .items_center()
                .gap(px(3.))
                .cursor_pointer()
                .text_color(accent())
                .hover(|s| s.opacity(PRESSED_OPACITY))
                .on_press(move || commands::open_url(url))
                .child(
                    text(label)
                        .text_size(px(13.))
                        .font_weight(FontWeight::MEDIUM),
                )
                .child(symbol(ICON_ARROW_UP_RIGHT, 13., accent())),
        );
    }

    view()
        .child(split_section(
            ICON_INFO,
            t().settings.section_info,
            false,
            false,
            narrow,
            info_body.into_element(),
        ))
        .child(split_section(
            ICON_LINK,
            t().settings.section_links,
            false,
            false,
            narrow,
            links_row.into_element(),
        ))
        .into_element()
}

fn font_control(choice: UiFont) -> impl IntoElement {
    let options = [
        (UiFont::Inter, "Inter"),
        (UiFont::MiSans, "MiSans"),
        (UiFont::MacOs, "macOS"),
    ];
    let current = options.iter().find(|(font, _)| *font == choice).unwrap().1;
    dropdown(move || current.to_owned())
        .accessibility_label(t().settings.basic.ui_font)
        .items(
            options
                .iter()
                .map(|(_, name)| nsh_base::SelectItem::new(*name, *name))
                .collect::<Vec<_>>(),
        )
        .value(Some(SharedString::from(current)))
        .on_change(move |value: &Option<SharedString>| {
            if let Some(&(font, _)) = options
                .iter()
                .find(|(_, name)| value.as_deref() == Some(*name))
                && font != choice
            {
                session::send(Message::Set(Change::UiFont(font)))
            }
        })
        .w(px(SETTING_CHOICE_WIDTH))
}

fn language_control(choice: clashlite::i18n::Language) -> impl IntoElement {
    use clashlite::i18n::{Language, languages};
    let mut options = vec![(Language::SYSTEM, t().language.follow_system)];
    options.extend(languages().map(|(tag, name)| (Language::fixed(tag), name)));
    let current = options
        .iter()
        .find(|(value, _)| *value == choice)
        .map_or(t().language.follow_system, |(_, name)| *name);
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
        .w(px(SETTING_CHOICE_WIDTH))
}

/// Flags are emoji text, kept out of the translations so every locale shows the same set.
#[cfg(test)]
fn language_flag(tag: Option<&str>) -> &'static str {
    match tag {
        Some("zh-CN") => "🇨🇳",
        Some("en") => "🇺🇸",
        _ => "🌐",
    }
}

#[test]
fn settings_illustrations_load_and_rasterize() {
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
    let kept: Vec<_> = include_str!("../../../../assets/emoji/emoji.txt")
        .lines()
        .map(|l| l.split('#').next().unwrap_or_default().trim())
        .filter(|l| !l.is_empty())
        .collect();
    let globe = language_flag(None);
    assert!(kept.contains(&globe));
    for (tag, _) in clashlite::i18n::languages() {
        let flag = language_flag(Some(tag));
        assert_ne!(flag, globe, "{tag} needs a flag");
        assert!(kept.contains(&flag), "{tag}: {flag} is not in emoji.txt");
    }
}
