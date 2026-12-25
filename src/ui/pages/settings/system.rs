use super::*;
use crate::ui::features::Tab;

const STARTUP_WINDOW_PNG: &[u8] =
    include_bytes!("../../../../assets/settings/startup-window@3x.png");
const STARTUP_TRAY_PNG: &[u8] = include_bytes!("../../../../assets/settings/startup-tray@3x.png");
const THEME_LIGHT_SVG: &str = include_str!("../../../../assets/settings/theme-light.svg");
const THEME_DARK_SVG: &str = include_str!("../../../../assets/settings/theme-dark.svg");
const THEME_SYSTEM_SVG: &str = include_str!("../../../../assets/settings/theme-system.svg");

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

pub(super) fn general(i: Inputs, s: &clashlite::service::Status) -> AnyElement {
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
    let active_rgb = current.unwrap_or(clashlite::preferences::ACCENT_PRESETS[0]);
    let mut swatches = view()
        .flex_row()
        .flex_wrap()
        .items_center()
        .justify_end()
        .gap(px(6.));
    for (idx, rgb) in clashlite::preferences::ACCENT_PRESETS
        .into_iter()
        .enumerate()
    {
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
        if let Some(rgb) = clashlite::preferences::parse_accent_hex(&raw) {
            i.accent_error.set(false);
            session::send(Message::Set(Change::Accent(Some(rgb))));
        } else {
            i.accent_error.set(true);
            i.notify(t().settings.basic.accent_invalid);
        }
    };
    let preview_rgb =
        clashlite::preferences::parse_accent_hex(&i.accent_hex.get()).unwrap_or(active_rgb);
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
        .when(enabled, |b| pressable(b).hover(move |s| s.bg(hover)))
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

pub(super) fn startup(i: Inputs, s: &clashlite::service::Status) -> AnyElement {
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
                        clashlite::network::supported(),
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
pub(super) fn security(i: Inputs, s: &clashlite::service::Status) -> AnyElement {
    let st = &t().settings.system;
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut rows = vec![
        view()
            .child(setting_toggle(
                st.fail_closed,
                hint(st.fail_closed_hint),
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
                })
                .into_element(),
        );
    }
    rows_body(rows).into_element()
}
pub(super) fn advanced(i: Inputs, s: &clashlite::service::Status) -> AnyElement {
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
                clashlite::logs::Level::ALL.map(|level| (level.label().to_owned(), level)),
                prefs.core_log,
                true,
                |level| session::send(Message::Set(Change::CoreLog(level))),
            ),
        )
        .into_element(),
        setting_row(
            gt.probe_target,
            hint(t().settings.advanced.probe_hint),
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
        )
        .into_element(),
        setting_row(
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
pub(super) fn storage(selected: Signal<Option<Tab>>, i: Inputs) -> impl IntoElement {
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
    let resume = clashlite::features::onboarding::unfinished();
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
        .child(super::super::library::backup_controls(i, ready))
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
pub(super) fn about_card(core_version: &str) -> impl IntoElement {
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
fn language_control(choice: clashlite::i18n::Language) -> impl IntoElement {
    use clashlite::i18n::{Language, languages};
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
