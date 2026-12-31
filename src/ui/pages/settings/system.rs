use super::*;
use crate::ui::features::Tab;

const THEME_LIGHT_SVG: &str = include_str!("../../../../assets/settings/theme-light.svg");
const THEME_DARK_SVG: &str = include_str!("../../../../assets/settings/theme-dark.svg");
const THEME_SYSTEM_SVG: &str = include_str!("../../../../assets/settings/theme-system.svg");
const ABOUT_SCENE_LIGHT: &str = include_str!("../../../../assets/settings/about-scene-light.svg");
const ABOUT_SCENE_DARK: &str = include_str!("../../../../assets/settings/about-scene-dark.svg");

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
        .pb(px(12.))
        // 16px width buckets only: card arithmetic needs the real available
        // width, and the guarded set keeps drags from rebuilding per pixel.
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
                    .gap(px(8.))
                    .w(px(card_w + 8.))
                    .rounded(px(CARD_RADIUS))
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
                            .rounded(px(SUBCARD_RADIUS))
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
                                    .rounded(px(CONTROL_RADIUS))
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
                            .text_size(px(TEXT_SMALL))
                            .font_weight(if selected {
                                FontWeight::MEDIUM
                            } else {
                                crate::ui::components::weight_medium()
                            })
                            .text_color(if selected { ink() } else { muted() }),
                    );
                row = row.child(card);
            }
            row
        }))
}

#[cfg(target_os = "android")]
fn accent_control(current: Option<u32>, i: Inputs) -> impl IntoElement {
    let color = current.unwrap_or_else(accent_hex);
    button()
        .flex_row()
        .items_center()
        .gap_2()
        .min_h(px(40.))
        .accessibility_label(t().settings.custom_accent)
        .on_press(move || {
            i.accent_hex
                .set(clashlite::preferences::format_accent_hex(color));
            i.accent_dialog.set(true);
        })
        .child(
            view()
                .w(px(24.))
                .h(px(24.))
                .rounded_full()
                .bg(fixed(color))
                .border_1()
                .border_color(edge()),
        )
        .child(text(clashlite::preferences::format_accent_hex(color)).text_color(ink()))
        .child(symbol(ICON_CHEVRON, 16., muted()))
}

#[cfg(not(target_os = "android"))]
fn accent_control(current: Option<u32>, i: Inputs) -> impl IntoElement {
    let st = &t().settings.basic;
    let active_rgb = current.unwrap_or(clashlite::preferences::ACCENT_PRESETS[0]);
    let show_hex = signal(false);

    let mut swatches = view()
        .flex_row()
        .flex_wrap()
        .items_center()
        .justify_end()
        .gap(px(8.));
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
            .rounded(px(CARD_RADIUS))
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
                    .rounded(px(PILL_RADIUS))
                    .bg(color)
                    .items_center()
                    .justify_center()
                    .when(selected, |v| v.child(symbol(ICON_CHECK, 12., on_primary()))),
            );
        swatches = swatches.child(swatch);
    }

    // Custom hex ring trigger button.
    let custom_ring = button()
        .w(px(22.))
        .h(px(22.))
        .rounded(px(SUBCARD_RADIUS))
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
            i.clear_field_warn("settings-accent");
            session::send(Message::Set(Change::Accent(Some(val))));
        } else {
            i.accent_error.set(true);
            i.notify_field_warn("settings-accent", t().settings.basic.accent_invalid, true);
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
                            .bind_motion(&feedback::field_shake_motion(
                                i.feedback,
                                "settings-accent",
                            ))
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
    let engine = s.prefs.ui_backend;
    let engine_selector = view()
        .flex_row()
        .gap(px(4.))
        .child(
            segment_button(
                crate::ui_shared::ids::UI_ENGINE_NSH_LABEL,
                engine == clashlite::preferences::UiBackend::Nsh,
                true,
                || {
                    if session::status().prefs.ui_backend != clashlite::preferences::UiBackend::Nsh
                    {
                        session::send(Message::Set(Change::UiBackend(
                            clashlite::preferences::UiBackend::Nsh,
                        )));
                    }
                },
            )
            .test_id(crate::ui_shared::ids::UI_ENGINE_NSH)
            .accessibility_label(crate::ui_shared::ids::UI_ENGINE_NSH_LABEL),
        )
        .child(
            segment_button(
                crate::ui_shared::ids::UI_ENGINE_CPUI_LABEL,
                engine == clashlite::preferences::UiBackend::Cpui,
                true,
                || {
                    if session::status().prefs.ui_backend != clashlite::preferences::UiBackend::Cpui
                    {
                        session::send(Message::Set(Change::UiBackend(
                            clashlite::preferences::UiBackend::Cpui,
                        )));
                    }
                },
            )
            .test_id(crate::ui_shared::ids::UI_ENGINE_CPUI)
            .accessibility_label(crate::ui_shared::ids::UI_ENGINE_CPUI_LABEL),
        );
    let mut body = view()
        .gap(px(2.))
        .child(theme_selector(s.prefs.dark))
        .child(b4_row(
            st.basic.accent,
            None,
            accent_control(s.prefs.accent, i),
        ))
        .child(b4_row(
            st.basic.ui_engine,
            Some(st.basic.ui_engine_hint.into()),
            engine_selector,
        ));
    // This NSH process is the running frontend; offer the relaunch when the
    // saved choice points at the other renderer.
    if engine != clashlite::preferences::UiBackend::Nsh {
        body = body.child(b4_row(
            "",
            None,
            primary_action(st.basic.ui_engine_switch_now, true, move || {
                i.notify(st.basic.ui_engine_switch_now);
                crate::relaunch_with_backend(
                    session::data_dir(),
                    clashlite::preferences::UiBackend::Cpui,
                    clashlite::preferences::Page::Settings,
                );
            })
            .test_id(crate::ui_shared::ids::UI_ENGINE_SWITCH_NOW),
        ));
    }
    let body = body.child(b4_row(
        t().language.title,
        None,
        language_control(s.prefs.language),
    ));
    #[cfg(target_os = "android")]
    let body = body
        .child(dynamic(move || {
            let active = i.minimal_home.get();
            b4_toggle(t().settings.minimal_home, None, active, true, move || {
                let saved = clashlite::platform::android::data_dir().is_some_and(|dir| {
                    clashlite::platform::android::set_minimal_home(dir, !active).is_ok()
                });
                if saved {
                    i.minimal_home.set(!active);
                    i.notify_success(t().shell.settings_saved);
                } else {
                    i.notify_error(t().shell.settings_save_failed);
                }
            })
        }))
        .child(b4_nav(t().shell.edit_cards, move || {
            i.dashboard.set(Some(session::status().prefs.dashboard))
        }));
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

#[cfg(test)]
mod startup_tests {
    use super::*;

    #[component]
    fn MobileStartupPreview() -> impl IntoElement {
        let i = Inputs::new();
        let enabled = signal(false);
        let reminder = dynamic(move || {
            boot_reminder(enabled.get(), true, move || {
                enabled.set(!enabled.get_untracked())
            })
        });
        let mut status = clashlite::service::Status::default();
        status.prefs.silent_start = true;
        status.prefs.startup_proxy = true;
        view()
            .size_full()
            .child(startup_layout(
                i,
                &status,
                true,
                Some(reminder.into_element()),
            ))
            .child(dynamic(move || {
                text(if enabled.get() {
                    "reminder-on"
                } else {
                    "reminder-off"
                })
            }))
    }

    #[test]
    fn mobile_startup_keeps_page_and_reminder_without_desktop_controls() {
        let _guard = crate::ui::tests::preview_session();
        let config = nsh_engine::EngineConfig {
            ui_sets: vec![widget_registry()],
            ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<MobileStartupPreview>())
        };
        let mut app = nsh_testing::Headless::start(config).unwrap();
        app.set_viewport(nsh_core::Size::new(px(360.), px(800.)))
            .unwrap();
        let st = &t().settings;
        app.wait_for(st.startup.default_open).unwrap();
        app.wait_for(st.android_vpn.boot_remind).unwrap();
        for hidden in [
            st.startup.tray_only,
            st.startup.show_window,
            st.startup.login_window_display,
            st.startup.window_display,
            st.startup.when_window_opens,
            st.system.login,
            st.system.startup_proxy,
        ] {
            assert!(!app.shows(hidden), "{hidden}");
        }
        app.press(st.android_vpn.boot_remind).unwrap();
        app.wait_for("reminder-on").unwrap();
        app.press(st.android_vpn.boot_remind).unwrap();
        app.wait_for("reminder-off").unwrap();
    }
}

pub(super) fn startup_section(
    i: Inputs,
    s: &clashlite::service::Status,
    narrow: bool,
) -> AnyElement {
    #[cfg(target_os = "android")]
    let reminder = Some(super::android_vpn::boot_row(i));
    #[cfg(not(target_os = "android"))]
    let reminder = None;
    startup_layout(i, s, narrow, reminder)
}

#[cfg(any(target_os = "android", test))]
pub(super) fn boot_reminder(
    active: bool,
    available: bool,
    press: impl Fn() + 'static,
) -> impl IntoElement {
    let a = &t().settings.android_vpn;
    b4_toggle(
        a.boot_remind,
        Some(a.boot_remind_hint.to_owned()),
        active,
        available,
        press,
    )
}

fn startup_layout(
    i: Inputs,
    s: &clashlite::service::Status,
    narrow: bool,
    reminder: Option<AnyElement>,
) -> AnyElement {
    let desktop = reminder.is_none();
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
        .when(desktop, |v| {
            v.child(b4_row(
                st.startup.window_display,
                Some(
                    if cfg!(target_os = "linux") {
                        st.startup.silent_hint_linux
                    } else {
                        st.startup.silent_hint
                    }
                    .to_owned(),
                ),
                mode_dropdown,
            ))
        })
        .child(b4_row(
            if silent && desktop {
                st.startup.when_window_opens
            } else {
                st.startup.default_open
            },
            None,
            page_dropdown,
        ))
        .when(desktop, |v| {
            v.child(b4_toggle(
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
            ))
        });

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

    if let Some(row) = reminder {
        body = body.child(row);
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

fn shortcut_action_label(action: clashlite::preferences::ShortcutAction) -> &'static str {
    let sc = &t().settings.shortcuts;
    match action {
        clashlite::preferences::ShortcutAction::Show => sc.show,
        clashlite::preferences::ShortcutAction::System => sc.system,
        clashlite::preferences::ShortcutAction::Tun => sc.tun,
        clashlite::preferences::ShortcutAction::NextMode => sc.next_mode,
    }
}

pub(super) fn shortcuts_section(
    i: Inputs,
    s: &clashlite::service::Status,
    narrow: bool,
) -> AnyElement {
    use clashlite::preferences::ShortcutAction;
    let st = &t().settings;
    let sc = &st.shortcuts;
    let enabled = s.prefs.global_shortcuts;
    let bindings = s.prefs.shortcuts;
    let is_mac = cfg!(target_os = "macos");

    let mut body = view().w_full().gap(px(2.)).child(b4_toggle(
        st.basic.shortcuts,
        Some(
            if cfg!(target_os = "linux") {
                st.basic.shortcuts_hint_linux
            } else {
                st.basic.shortcuts_hint
            }
            .to_owned(),
        ),
        enabled,
        true,
        move || {
            let next = !session::status().prefs.global_shortcuts;
            if !next {
                i.shortcut_recording.set(None);
            }
            session::send(Message::Set(Change::GlobalShortcuts(next)));
        },
    ));

    if enabled {
        let mut rows = view().w_full().pt(px(4.)).gap(px(2.));
        for action in ShortcutAction::ALL {
            let label = shortcut_action_label(action);
            let value_str = bindings.get(action).as_str().to_owned();
            let tid = match action {
                ShortcutAction::Show => "shortcut-input-show",
                ShortcutAction::System => "shortcut-input-system",
                ShortcutAction::Tun => "shortcut-input-tun",
                ShortcutAction::NextMode => "shortcut-input-next_mode",
            };
            let input_ctrl = nsh_base::shortcut_input()
                .test_id(tid)
                .value(Some(SharedString::from(value_str)))
                .placeholder(sc.placeholder)
                .accessibility_label(label)
                .h(px(32.))
                .min_w(px(140.))
                .px(px(10.))
                .rounded(px(CONTROL_RADIUS))
                .border_1()
                .border_color(move || {
                    if i.shortcut_recording.get() == Some(action) {
                        accent()
                    } else {
                        edge()
                    }
                })
                .bg(move || {
                    if i.shortcut_recording.get() == Some(action) {
                        surface()
                    } else {
                        surface_alt()
                    }
                })
                .items_center()
                .justify_center()
                .text_size(px(TEXT_SMALL))
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || {
                    if i.shortcut_recording.get() == Some(action) {
                        accent()
                    } else {
                        ink()
                    }
                })
                .cursor_pointer()
                .on_focus(move || i.shortcut_recording.set(Some(action)))
                .on_blur(move || {
                    if i.shortcut_recording.get_untracked() == Some(action) {
                        i.shortcut_recording.set(None);
                    }
                })
                .on_change(move |raw: &SharedString| {
                    let sc = &t().settings.shortcuts;
                    let current_bindings = session::status().prefs.shortcuts;
                    match commands::validate_shortcut_for(
                        action,
                        raw.as_str(),
                        current_bindings,
                        is_mac,
                    ) {
                        Ok(key) => {
                            i.shortcut_recording.set(None);
                            if key != current_bindings.get(action) {
                                session::send(Message::Set(Change::Shortcut(action, key)));
                            }
                        }
                        Err(commands::ShortcutValidationError::NeedModifier) => {
                            i.notify_warn(sc.need_modifier);
                        }
                        Err(commands::ShortcutValidationError::Invalid) => {
                            i.notify_warn(sc.invalid);
                        }
                        Err(commands::ShortcutValidationError::Conflict(other)) => {
                            i.notify_warn(&sc.conflict(shortcut_action_label(other)));
                        }
                    }
                });

            let row = view()
                .w_full()
                .min_h(px(44.))
                .py(px(5.))
                .rounded(px(CONTROL_RADIUS))
                .flex_row()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(12.))
                .child(
                    view()
                        .flex_1()
                        .min_w(px(120.))
                        .gap(px(2.))
                        .child(
                            text(label)
                                .text_size(px(TEXT_BODY))
                                .text_color(ink())
                                .number_of_lines(1),
                        )
                        .child(dynamic(move || {
                            let failed = i.shortcut_failed.get()[action.index()];
                            view().when(failed, |v| {
                                v.child(
                                    text(t().settings.shortcuts.register_failed)
                                        .text_size(px(TEXT_CAPTION))
                                        .text_color(warn_color()),
                                )
                            })
                        })),
                )
                .child(input_ctrl);
            rows = rows.child(row);
        }
        let footer = view()
            .w_full()
            .pt(px(6.))
            .flex_row()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(8.))
            .child(
                text(sc.record_hint)
                    .flex_1()
                    .min_w(px(180.))
                    .text_size(px(TEXT_CAPTION))
                    .text_color(muted()),
            )
            .when(!bindings.is_default(), |v| {
                v.child(
                    compact(sc.reset, true, move || {
                        i.shortcut_recording.set(None);
                        session::send(Message::Set(Change::ResetShortcuts));
                    })
                    .test_id("shortcuts-reset"),
                )
            });
        rows = rows.child(footer);
        body = body.child(rows);
    }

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
                        if cfg!(target_os = "android") {
                            st.vault_android
                        } else if cfg!(target_os = "macos") {
                            st.vault_mac
                        } else if cfg!(target_os = "windows") {
                            st.vault_windows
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
                                _ => i.notify_error(if cfg!(target_os = "android") {
                                    st.vault_unavailable_android
                                } else {
                                    st.vault_unavailable
                                }),
                            }
                        });
                    },
                ))
                .when(enabled && i.vault_off.get() && !busy, |v| {
                    v.child(confirm(
                        if cfg!(target_os = "android") {
                            st.vault_off_confirm_android
                        } else {
                            st.vault_off_confirm
                        },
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

    #[cfg(target_os = "android")]
    let backup_body = backup_body.child(b4_nav(t().logs.export_title, move || {
        super::super::logs::diagnostic(i, None);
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
                .gap(px(8.))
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
                        .text_size(px(TEXT_BODY))
                        .font_weight(FontWeight::MEDIUM),
                )
                .child(symbol(ICON_ARROW_UP_RIGHT, 12., muted())),
        );
    }

    let folders_body = view().gap(px(4.)).child(folders_row);

    view()
        .child(split_section(
            ICON_BACKUP,
            t().files.backup.title,
            true,
            true,
            narrow,
            backup_body.into_element(),
        ))
        .when(!cfg!(target_os = "android"), |v| {
            v.child(split_section(
                ICON_FOLDER,
                t().settings.folders.title,
                false,
                false,
                narrow,
                folders_body.into_element(),
            ))
        })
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
                    Ok(Err(e)) => i.notify_error(&e),
                    Err(_) => i.notify_warn(t().settings.advanced.view_config_empty),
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
                    i.notify_success(t().settings.advanced.reset_done);
                },
            ))
        });

    let viewer = i.generated_config.get().map(|yaml| {
        let copy_text = yaml.clone();
        popup(
            view()
                .gap_3()
                .child(modal_header_close(at.view_config_title, move || {
                    i.generated_config.set(None)
                }))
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
                            let res = nsh_core::element::set_clipboard_text(text).await;
                            if matches!(res, nsh_core::element::ClipboardWrite::Failed) {
                                i.notify_error(t().files.copy_failed);
                            } else {
                                i.notify_info(t().settings.advanced.view_config_copied);
                            }
                        });
                    })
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
const NOTICES: [(&str, &str); 6] = [
    ("MiSans VF", "Xiaomi MiSans"),
    ("Concord", "GPL-3.0-or-later"),
    ("Lucide", "ISC"),
    ("Twemoji", "CC-BY 4.0"),
    ("Devicon", "MIT"),
    ("Simple Icons", "CC0 1.0"),
];

/// Visual state of the centered "Check for updates" button on Settings → About.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CheckVisual {
    Idle,
    Checking,
    UpToDate,
    Available,
    Downloading,
    Verifying,
    Ready,
    Error,
}

/// Maps the real updater service state (plus a transient manual-check
/// confirmation hold) into the About hero button's visual state.
pub(super) fn check_button_visual(
    state: &clashlite::updater::State,
    hold_up_to_date: bool,
) -> CheckVisual {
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

fn hero_enter_spec(delay_ms: f32, scale_from: Option<f32>) -> nsh_core::animation::MotionSpec {
    use nsh_core::animation::{Easing, KeyframeTiming, MotionChannel, MotionSpec};
    if reduce_motion() {
        return MotionSpec::new(KeyframeTiming::new(120.).easing(Easing::EaseOut))
            .values(MotionChannel::Opacity, [0., 1.]);
    }
    let spec = MotionSpec::new(
        KeyframeTiming::new(220.)
            .delay(delay_ms)
            .easing(crate::ui::motion::EASE_OUT_EXPO),
    )
    .values(MotionChannel::Opacity, [0., 1.]);
    match scale_from {
        Some(from) => spec.values(MotionChannel::Scale, [from, 1.]),
        None => spec.values(MotionChannel::TranslateY, [6., 0.]),
    }
}

const UP_TO_DATE_HOLD_MS: u64 = 1800;

/// About brand header card: logo, name, version and the update-check button
/// on the left, a faint layered scene clipped to the card on the right.
/// The button binds to the real updater lifecycle; in development builds it
/// renders disabled instead of being hidden. Release-only update UI is also
/// shown in the synthetic preview so its screenshots can cover the full
/// About page without changing real builds.
pub(super) fn preview_release() -> bool {
    #[cfg(feature = "ui-preview")]
    {
        crate::ui::preview::enabled()
    }
    #[cfg(not(feature = "ui-preview"))]
    {
        false
    }
}

pub(super) fn about_hero(i: Inputs) -> AnyElement {
    let manual_pending = signal(false);
    let hold_up_to_date = signal(false);
    let hold_gen = signal(0u64);

    // Cancel any pending up-to-date hold when leaving the About tab.
    cleanup(move || {
        hold_gen.set(hold_gen.get_untracked().wrapping_add(1));
    });

    // Observe real updater state transitions to show a brief "Up to date"
    // confirmation ONLY after an explicit user click (never on background checks).
    effect(move || {
        let _ = i.settings_section_rev[8].get();
        let _ = i.update_overlay_rev.get();
        let status = session::status();
        let state = &status.update;
        match state.as_ref() {
            clashlite::updater::State::Checking => {}
            clashlite::updater::State::Current | clashlite::updater::State::Empty => {
                if manual_pending.get_untracked() {
                    manual_pending.set(false);
                    hold_up_to_date.set(true);
                    let token = hold_gen.get_untracked().wrapping_add(1);
                    hold_gen.set(token);
                    set_timeout(
                        std::time::Duration::from_millis(UP_TO_DATE_HOLD_MS),
                        move || {
                            if hold_gen.get_untracked() == token {
                                hold_up_to_date.set(false);
                            }
                        },
                    );
                }
            }
            _ => {
                if manual_pending.get_untracked() {
                    manual_pending.set(false);
                }
                if hold_up_to_date.get_untracked() {
                    hold_up_to_date.set(false);
                    hold_gen.set(hold_gen.get_untracked().wrapping_add(1));
                }
            }
        }
    });

    let logo_motion = motion();
    logo_motion.entering(hero_enter_spec(0., Some(0.96)));
    let name_motion = motion();
    name_motion.entering(hero_enter_spec(30., None));
    let ver_motion = motion();
    ver_motion.entering(hero_enter_spec(50., None));
    let btn_motion = motion();
    btn_motion.entering(hero_enter_spec(70., None));

    let logo = view()
        .bind_motion(&logo_motion)
        .child(svg(cached_svg(LOGO)).w(px(56.)).h(px(56.)));

    let app_name = text("Clash Lite")
        .text_size(px(TEXT_PAGE))
        .font_weight(crate::ui::components::weight_bold())
        .text_color(ink())
        .number_of_lines(1)
        .bind_motion(&name_motion);

    let version_line = dynamic(move || {
        let _ = i.locale_rev.get();
        let a = &t().settings.about;
        let ver_str = if clashlite::IS_RELEASE || preview_release() {
            a.version(clashlite::DISPLAY_VERSION)
        } else {
            clashlite::DISPLAY_VERSION.to_owned()
        };
        text(format!("{ver_str}  ·  {}", a.tagline))
            .text_size(px(TEXT_SMALL))
            .text_color(muted())
    });

    let action_slot = view()
        .mt(px(10.))
        .items_start()
        .bind_motion(&btn_motion)
        .child(dynamic(move || {
            let _ = i.locale_rev.get();
            let _ = i.settings_section_rev[8].get();
            let _ = i.update_overlay_rev.get();
            let u = &t().update;
            let status = session::status();
            let state = &status.update;
            let dev_build = !clashlite::IS_RELEASE && !preview_release();
            let visual = if dev_build {
                CheckVisual::Idle
            } else {
                check_button_visual(state.as_ref(), hold_up_to_date.get())
            };
            let (bg, hover_bg, border, fg, label, icon_svg, clickable, spins, check_pop) =
                match visual {
                    CheckVisual::Idle => (
                        primary_fill(),
                        tone(0x3096ff, 0x1e84f0),
                        tone(0x284e78, 0x1677e6),
                        on_primary(),
                        u.check,
                        REFRESH,
                        true,
                        false,
                        false,
                    ),
                    CheckVisual::Checking => (
                        tone(0x1c334d, 0xe8f3ff),
                        tone(0x1c334d, 0xe8f3ff),
                        with_alpha(accent(), 64),
                        tone(0x7ebfff, 0x146cd6),
                        u.checking,
                        REFRESH,
                        false,
                        true,
                        false,
                    ),
                    CheckVisual::UpToDate => (
                        tone(0x17372e, 0xe6f7f1),
                        tone(0x17372e, 0xe6f7f1),
                        with_alpha(mint(), 64),
                        tone(0x58dab2, 0x0e8363),
                        u.up_to_date,
                        CHECK,
                        false,
                        false,
                        true,
                    ),
                    CheckVisual::Available => (
                        primary_fill(),
                        tone(0x3096ff, 0x1e84f0),
                        tone(0x284e78, 0x1677e6),
                        on_primary(),
                        u.found,
                        DOWNLOAD,
                        true,
                        false,
                        false,
                    ),
                    CheckVisual::Downloading => (
                        tone(0x1c334d, 0xe8f3ff),
                        tone(0x233f5e, 0xd8ebff),
                        with_alpha(accent(), 64),
                        tone(0x7ebfff, 0x146cd6),
                        u.progress,
                        REFRESH,
                        true,
                        true,
                        false,
                    ),
                    CheckVisual::Verifying => (
                        tone(0x1c334d, 0xe8f3ff),
                        tone(0x1c334d, 0xe8f3ff),
                        with_alpha(accent(), 64),
                        tone(0x7ebfff, 0x146cd6),
                        u.verifying,
                        REFRESH,
                        false,
                        true,
                        false,
                    ),
                    CheckVisual::Ready => (
                        tone(0x17372e, 0xe6f7f1),
                        tone(0x1d4338, 0xd6efe5),
                        with_alpha(mint(), 64),
                        tone(0x58dab2, 0x0e8363),
                        u.downloaded,
                        CHECK,
                        true,
                        false,
                        true,
                    ),
                    CheckVisual::Error => (
                        tone(0x45282b, 0xfdebec),
                        tone(0x543034, 0xfadadd),
                        with_alpha(danger_color(), 64),
                        tone(0xffada5, 0xc83741),
                        u.retry,
                        REFRESH,
                        true,
                        false,
                        false,
                    ),
                };

            let icon_motion = motion();
            if spins && !reduce_motion() {
                use nsh_core::animation::{Easing, KeyframeTiming, MotionChannel, MotionSpec};
                icon_motion.play(
                    MotionSpec::new(KeyframeTiming::new(850.).infinite().easing(Easing::Linear))
                        .values(MotionChannel::Rotate, [0., 360.]),
                );
            } else if check_pop && !reduce_motion() {
                use nsh_core::animation::{Easing, KeyframeTiming, MotionChannel, MotionSpec};
                icon_motion.entering(
                    MotionSpec::new(
                        KeyframeTiming::new(200.).easing(crate::ui::motion::EASE_OUT_EXPO),
                    )
                    .values(MotionChannel::Opacity, [0., 1.])
                    .values(MotionChannel::Scale, [0.85, 1.]),
                );
                let _ = Easing::EaseOut;
            }

            let label_motion = motion();
            if !reduce_motion() {
                use nsh_core::animation::{KeyframeTiming, MotionChannel, MotionSpec};
                label_motion.entering(
                    MotionSpec::new(
                        KeyframeTiming::new(165.).easing(crate::ui::motion::EASE_OUT_EXPO),
                    )
                    .values(MotionChannel::Opacity, [0., 1.])
                    .values(MotionChannel::TranslateY, [2., 0.]),
                );
            }

            let clickable = clickable && !dev_build;
            let icon_node = view()
                .w(px(15.))
                .h(px(15.))
                .flex_shrink(0.)
                .items_center()
                .justify_center()
                .bind_motion(&icon_motion)
                .child(symbol(icon_svg, 15., fg));

            let btn = button()
                .test_id("about-check-update")
                .h(px(BTN_H))
                .px(px(14.))
                .rounded(px(CONTROL_RADIUS))
                .border_1()
                .border_color(border)
                .bg(bg)
                .flex_row()
                .items_center()
                .justify_center()
                .gap(px(7.))
                .accessibility_label(label)
                .disabled(!clickable)
                .transition()
                .duration(160.)
                .ease_out()
                .when(clickable, move |b| {
                    b.cursor_pointer()
                        .hover(move |s| s.bg(hover_bg))
                        .active(|s| s.opacity(PRESSED_OPACITY).scale(PRESSED_SCALE))
                })
                .on_press(move || {
                    if dev_build {
                        return;
                    }
                    match visual {
                        CheckVisual::Idle | CheckVisual::Error => {
                            hold_up_to_date.set(false);
                            hold_gen.set(hold_gen.get_untracked().wrapping_add(1));
                            manual_pending.set(true);
                            session::send(Message::Update(clashlite::updater::Action::Check));
                        }
                        CheckVisual::Available | CheckVisual::Downloading | CheckVisual::Ready => {
                            session::send(Message::Update(clashlite::updater::Action::Details));
                        }
                        CheckVisual::Checking | CheckVisual::UpToDate | CheckVisual::Verifying => {}
                    }
                })
                .child(icon_node)
                .child(
                    text(label)
                        .number_of_lines(1)
                        .text_size(px(13.))
                        .font_weight(crate::ui::components::weight_semibold())
                        .text_color(fg)
                        .bind_motion(&label_motion),
                );
            let btn = if dev_build {
                btn.opacity(DISABLED_OPACITY)
            } else {
                btn
            };
            btn.into_element()
        }));

    let scene = dynamic(move || {
        let scene_dark = nsh_core::prelude::dark();
        let bg = surface();
        view()
            .test_id("about-scene")
            .absolute()
            .inset_0()
            .overflow_hidden()
            .pointer_events(PointerEvents::None)
            .child(
                view()
                    .absolute()
                    .right_0()
                    .top_0()
                    .bottom_0()
                    .w(px(460.))
                    .child(
                        svg(cached_svg(if scene_dark {
                            ABOUT_SCENE_DARK
                        } else {
                            ABOUT_SCENE_LIGHT
                        }))
                        .w_full()
                        .h_full(),
                    ),
            )
            .child(
                view()
                    .absolute()
                    .inset_0()
                    .bg_linear_to_r()
                    .gradient_from(bg)
                    .gradient_via(bg)
                    .gradient_via_position(nsh_core::geometry::Percentage(0.36))
                    .gradient_to(with_alpha(bg, 0)),
            )
    })
    .into_element();

    view()
        .test_id("about-hero")
        .w_full()
        .mb(px(6.))
        .flex_row()
        .items_center()
        .rounded(px(CARD_RADIUS))
        .border_1()
        .border_color(with_alpha(edge(), 140))
        .bg(surface())
        .overflow_hidden()
        .child(scene)
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(20.))
                .px(px(24.))
                .py(px(22.))
                .flex_shrink(0.)
                .child(logo)
                .child(
                    view()
                        .gap(px(2.))
                        .child(app_name)
                        .child(view().bind_motion(&ver_motion).child(version_line))
                        .child(action_slot),
                ),
        )
        .into_element()
}

pub(super) fn about_info_sections(i: Inputs, core_version: &str, narrow: bool) -> AnyElement {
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

    let links_row = project_links(
        cfg!(target_os = "android"),
        [a.website, a.source, t().update.releases, a.community],
        move |url| {
            if !commands::try_open_url(url) {
                i.notify_warn(a.link_failed);
            }
        },
    );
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
            links_row,
        ))
        .into_element()
}

fn project_links(
    mobile: bool,
    labels: [&'static str; 4],
    open: impl Fn(&'static str) + Copy + 'static,
) -> AnyElement {
    let link_color = tone(0xb8c1cf, 0x4b5563);
    let arrow_idle = tone(0x858d9a, 0x7b8391);
    let mut links_row = if mobile {
        view().w_full()
    } else {
        view()
            .w_full()
            .flex_row()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_y(px(8.))
            .py(px(6.))
    };
    for (idx, (label, url)) in labels
        .into_iter()
        .zip([WEBSITE_URL, SOURCE_URL, RELEASES_URL, COMMUNITY_URL])
        .enumerate()
    {
        let hov = signal(false);
        let icon_el: AnyElement = match idx {
            1 => svg(github_svg())
                .w(px(15.))
                .h(px(15.))
                .text_color(move || if hov.get() { accent() } else { link_color })
                .into_element(),
            2 => svg(cached_svg(TAG))
                .w(px(15.))
                .h(px(15.))
                .text_color(move || if hov.get() { accent() } else { link_color })
                .into_element(),
            3 => svg(cached_svg(MESSAGE_CIRCLE))
                .w(px(15.))
                .h(px(15.))
                .text_color(move || if hov.get() { accent() } else { link_color })
                .into_element(),
            _ => svg(cached_svg(EARTH))
                .w(px(15.))
                .h(px(15.))
                .text_color(move || if hov.get() { accent() } else { link_color })
                .into_element(),
        };
        let link = button()
            .when(mobile, |b| {
                b.w_full()
                    .min_h(px(48.))
                    .px(px(4.))
                    .rounded(px(CONTROL_RADIUS))
                    .hover(|st| st.bg(hover_fill()))
                    .active(|st| st.opacity(PRESSED_OPACITY))
            })
            .when(!mobile, |b| b.h(px(32.)).flex_1().justify_center())
            .flex_row()
            .items_center()
            .gap(px(if mobile { 10. } else { 5. }))
            .cursor_pointer()
            .accessibility_label(label)
            .on_mouse_enter(move |_: &MouseEvent| hov.set(true))
            .on_mouse_leave(move |_: &MouseEvent| hov.set(false))
            .on_press(move || open(url))
            .child(icon_el)
            .child(
                text(label)
                    .when(mobile, |v| v.flex_1().min_w(px(0.)))
                    .when(!mobile, |v| v.number_of_lines(1))
                    .text_size(px(if mobile { TEXT_BODY } else { 13. }))
                    .font_weight(FontWeight::MEDIUM)
                    .transition()
                    .duration(150.)
                    .ease_out()
                    .text_color(move || if hov.get() { accent() } else { link_color }),
            )
            .child(
                view()
                    .transition()
                    .duration(160.)
                    .ease_out()
                    .translate_x(move || {
                        if hov.get() && !reduce_motion() {
                            px(1.5)
                        } else {
                            px(0.)
                        }
                    })
                    .translate_y(move || {
                        if hov.get() && !reduce_motion() {
                            px(-1.5)
                        } else {
                            px(0.)
                        }
                    })
                    .child(
                        svg(cached_svg(ICON_ARROW_UP_RIGHT))
                            .w(px(12.))
                            .h(px(12.))
                            .text_color(move || if hov.get() { accent() } else { arrow_idle }),
                    ),
            );
        links_row = links_row.child(setting_item(link));
    }

    links_row.into_element()
}

#[cfg(test)]
mod about_tests {
    use super::*;
    use clashlite::updater::State;

    #[test]
    fn mobile_links_fit_and_open_the_corresponding_destination() {
        #[component]
        fn LinkPreview() -> impl IntoElement {
            let dest = signal("");
            view()
                .size_full()
                .px(px(30.))
                .child(project_links(
                    true,
                    ["Website", "Source repository", "Release page", "Community"],
                    move |url| dest.set(url),
                ))
                .child(project_links(
                    true,
                    ["官网", "源码仓库", "发布页面", "交流群"],
                    move |url| dest.set(url),
                ))
                .child(dynamic(move || text(dest.get()).into_element()))
        }
        let _guard = crate::ui::tests::preview_session();
        let config = nsh_engine::EngineConfig {
            ui_sets: vec![widget_registry()],
            ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<LinkPreview>())
        };
        let mut app = nsh_testing::Headless::start(config).unwrap();
        app.set_viewport(nsh_core::Size::new(px(320.), px(700.)))
            .unwrap();
        use nsh_core::platform::ColorScheme;
        for scheme in [ColorScheme::Light, ColorScheme::Dark] {
            app.set_environment("settings scheme", |env| env.color_scheme = scheme)
                .unwrap();
            app.wait_for("Website").unwrap();
            let mut bottom = 0.;
            for (label, url) in [
                "Website",
                "Source repository",
                "Release page",
                "Community",
                "官网",
                "源码仓库",
                "发布页面",
                "交流群",
            ]
            .into_iter()
            .zip(
                [WEBSITE_URL, SOURCE_URL, RELEASES_URL, COMMUNITY_URL]
                    .into_iter()
                    .cycle(),
            ) {
                let rect = app.screen().layout(label).unwrap().unwrap().bounds;
                assert!(
                    rect.origin.x.0 >= 29. && rect.origin.x.0 + rect.size.width.0 <= 291.,
                    "{label}: {rect:?}"
                );
                assert!(
                    rect.origin.y.0 >= bottom && rect.size.height.0 >= 48.,
                    "{label}: {rect:?}"
                );
                bottom = rect.origin.y.0 + rect.size.height.0;
                app.press(label).unwrap();
                app.wait_for(&format!("text:{url}")).unwrap();
            }
        }
    }

    #[test]
    fn about_values_wrap_and_keep_a_common_right_edge() {
        #[component]
        fn InfoPreview() -> impl IntoElement {
            view()
                .size_full()
                .px(px(30.))
                .child(b4_info_row("License", "PolyForm Noncommercial 1.0.0"))
                .child(b4_info_row("界面框架", "NSH 0.1.0"))
                .child(b4_info_row("Core", "Concord v0.6.2 (arm64-v8a)"))
                .child(
                    view()
                        .pl(px(12.))
                        .child(b4_info_row("Concord", "GPL-3.0-or-later")),
                )
        }
        let _guard = crate::ui::tests::preview_session();
        let config = nsh_engine::EngineConfig {
            ui_sets: vec![widget_registry()],
            ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<InfoPreview>())
        };
        let mut app = nsh_testing::Headless::start(config).unwrap();
        for width in [280., 320., 390.] {
            app.set_viewport(nsh_core::Size::new(px(width), px(600.)))
                .unwrap();
            app.wait_for("License").unwrap();
            for (label, value) in [
                ("License", "PolyForm Noncommercial 1.0.0"),
                ("界面框架", "NSH 0.1.0"),
                ("Core", "Concord v0.6.2 (arm64-v8a)"),
                ("Concord", "GPL-3.0-or-later"),
            ] {
                let label = app
                    .screen()
                    .layout(&format!("text:{label}"))
                    .unwrap()
                    .unwrap()
                    .bounds;
                let rect = app
                    .screen()
                    .layout(&format!("text:{value}"))
                    .unwrap()
                    .unwrap()
                    .bounds;
                assert!(
                    (rect.origin.x.0 + rect.size.width.0 - (width - 30.)).abs() <= 1.,
                    "{value}: {rect:?}"
                );
                assert!(
                    rect.origin.x.0 >= label.origin.x.0 + label.size.width.0 + 6.,
                    "{value}: {rect:?}"
                );
                if width == 280. && value.starts_with("PolyForm") {
                    assert!(rect.size.height.0 > 22., "{value}: {rect:?}");
                }
            }
        }
    }

    #[test]
    fn check_button_visual_maps_every_updater_state() {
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
            check_button_visual(&State::Missing("none".into()), false),
            CheckVisual::Error
        );
        assert_eq!(
            check_button_visual(&State::Verifying("v0.7.0".into()), false),
            CheckVisual::Verifying
        );
    }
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
        .accessibility_label(t().language.title)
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
    for scene in [ABOUT_SCENE_LIGHT, ABOUT_SCENE_DARK] {
        let drawing = nsh_core::svg::drawing(scene).expect("about scene must parse");
        assert!(!drawing.ops.is_empty(), "about scene must draw");
        let raster = nsh_core::svg::rasterize(scene.as_bytes(), 256).expect("rasterize scene");
        assert!(
            raster
                .pixels
                .as_chunks::<4>()
                .0
                .iter()
                .any(|pixel| pixel[3] > 0),
            "about scene must be visible"
        );
    }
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
