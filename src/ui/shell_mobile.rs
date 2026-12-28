//! Mobile navigation shell for Android.
//!
//! Reuses `Inputs`, `home`, `glyph`, `shell::page_body`, `shell::page_content`,
//! `shell::with_overlays`, and `shell::update_breakpoints` so all pages and
//! components stay unified with desktop while replacing the desktop sidebar,
//! window chrome, and tray with a safe-area-aware bottom tab bar, header quick
//! VPN toggle pill, icon-backed "More" sheet, and back-key handling.

use super::*;

const PRIMARY_TABS: [Page; 3] = [Page::Home, Page::Proxy, Page::Files];
const MORE_PAGES: [Page; 5] = [
    Page::Links,
    Page::Rules,
    Page::Test,
    Page::Logs,
    Page::Settings,
];

const ICON_MORE_TAB: &str = r#"<svg viewBox="0 0 24 24" fill="currentColor"><circle cx="5" cy="12" r="2"/><circle cx="12" cy="12" r="2"/><circle cx="19" cy="12" r="2"/></svg>"#;
const ICON_POWER: &str = r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round"><path d="M12 3v9"/><path d="M18.36 6.64a9 9 0 1 1-12.72 0"/></svg>"#;

/// Wmimo-inspired hero connection card shown at the top of the mobile Home tab.
fn mobile_home_hero(inputs: Inputs) -> impl IntoElement {
    dynamic(move || {
        let _ = inputs.sidebar_status_rev.get();
        let _ = inputs.locale_rev.get();
        let s = session::status();
        let (up, down) = inputs
            .live_rate
            .get()
            .map(|r| (r.up, r.down))
            .unwrap_or((0, 0));
        let active = s.phase == Phase::Running && s.network.tun();
        let running = s.phase == Phase::Running;
        let busy = s.phase == Phase::Starting;
        let has_err = s.error.is_some() || s.network_error.is_some();
        let ring_color = if active {
            mint()
        } else if has_err {
            danger_color()
        } else {
            accent()
        };
        let btn_bg = if active {
            with_alpha(mint(), 34)
        } else if has_err {
            with_alpha(danger_color(), 26)
        } else {
            surface_alt()
        };
        let mode = session::groups()
            .map(|g| g.mode)
            .unwrap_or(clashlite::proxy::ProxyMode::Rule);
        let status_text = if active {
            t().common.on
        } else if busy {
            "…"
        } else {
            t().common.off
        };
        let card_border = if active {
            with_alpha(mint(), 72)
        } else if has_err {
            with_alpha(danger_color(), 72)
        } else {
            edge()
        };
        card_tinted(
            surface(),
            card_border,
            view()
                .w_full()
                .gap(px(14.))
                .items_center()
                .child(
                    view()
                        .w_full()
                        .flex_row()
                        .items_center()
                        .gap(px(14.))
                        .child(
                            button()
                                .w(px(64.))
                                .h(px(64.))
                                .rounded_full()
                                .bg(btn_bg)
                                .border_1()
                                .border_color(ring_color)
                                .items_center()
                                .justify_center()
                                .active(|st| st.opacity(PRESSED_OPACITY).scale(PRESSED_SCALE))
                                .on_press(move || {
                                    if busy {
                                        return;
                                    }
                                    let status = session::status();
                                    if let Some(msg) = clashlite::commands::command("tun", &status)
                                    {
                                        session::send(msg);
                                    }
                                })
                                .child(symbol(ICON_POWER, 28., ring_color)),
                        )
                        .child(
                            view()
                                .flex_1()
                                .gap(px(4.))
                                .child(
                                    text(status_text)
                                        .text_size(px(TEXT_PAGE))
                                        .font_weight(weight_bold())
                                        .text_color(if active { mint() } else { ink() }),
                                )
                                .child(
                                    view()
                                        .flex_row()
                                        .flex_wrap()
                                        .items_center()
                                        .gap(px(10.))
                                        .child(
                                            text(format!("↑ {}", dashboard::rate(up)))
                                                .text_size(px(TEXT_SMALL))
                                                .text_color(muted()),
                                        )
                                        .child(
                                            text(format!("↓ {}", dashboard::rate(down)))
                                                .text_size(px(TEXT_SMALL))
                                                .text_color(muted()),
                                        ),
                                ),
                        ),
                )
                .child(
                    view()
                        .w_full()
                        .child(pages::groups::mode_bar_wide(mode, running)),
                ),
        )
    })
}

fn page_label(id: Page) -> &'static str {
    let p = &t().pages;
    match id {
        Page::Home => p.home,
        Page::Proxy => p.proxy,
        Page::Files => p.files,
        Page::Links => p.links,
        Page::Rules => p.rules,
        Page::Logs => p.logs,
        Page::Test => p.test,
        Page::Settings => p.settings,
    }
}

pub(super) fn shell_mobile(
    page: Signal<Page>,
    rev: Signal<u64>,
    inputs: Inputs,
) -> impl IntoElement {
    let more_open = signal(false);
    let shell_width = signal(390.0_f32);
    let sections = [signal(None), signal(None)];

    effect(move || {
        let _ = inputs.home_tick.get();
        inputs.live_rate.set(session::rate());
    });

    on_back_press(move || {
        if more_open.get_untracked() {
            more_open.set(false);
            return true;
        }
        if page.get_untracked() == Page::Files && inputs.files.is_dismissible() {
            inputs.files.dismiss();
            return true;
        }
        if page.get_untracked() == Page::Proxy && inputs.proxy_modal.get_untracked().is_some() {
            inputs.proxy_modal.set(None);
            return true;
        }
        if page.get_untracked() == Page::Settings {
            if sections[1].get_untracked().is_some() {
                sections[1].set(None);
                return true;
            }
            if !inputs.settings_query.get_untracked().is_empty() {
                inputs.settings_query.set(String::new());
                inputs.settings_search_open.set(false);
                return true;
            }
            if inputs.settings_mobile_detail.get_untracked() {
                inputs.settings_mobile_detail.set(false);
                return true;
            }
        }
        if page.get_untracked() != Page::Home {
            navigate(page, Page::Home);
            return true;
        }
        // On Home, yield to Android so the activity moves to background while
        // the foreground VPN service continues running.
        false
    });

    let header = view()
        .w_full()
        .flex_row()
        .items_center()
        .justify_between()
        .px_4()
        .pt(move || px(safe_area().top.0.max(10.)))
        .pb(px(10.))
        .bg(rail())
        .border_b_1()
        .border_color(edge())
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(10.))
                .child(image(icons::app_icon()).w(px(26.)).h(px(26.)))
                .child(dynamic(move || {
                    let _ = inputs.locale_rev.get();
                    text(page_label(page.get()))
                        .text_size(px(TEXT_TITLE))
                        .font_weight(weight_bold())
                        .text_color(ink())
                })),
        )
        .child(dynamic(move || {
            let _ = inputs.sidebar_status_rev.get();
            let _ = inputs.locale_rev.get();
            let s = session::status();
            let active = s.phase == Phase::Running && s.network.tun();
            let has_err = s.error.is_some() || s.network_error.is_some();
            let busy = s.phase == Phase::Starting;
            let dot_color = if active {
                mint()
            } else if has_err {
                danger_color()
            } else {
                muted()
            };
            let pill_bg = if active {
                with_alpha(mint(), 28)
            } else if has_err {
                with_alpha(danger_color(), 24)
            } else {
                surface_alt()
            };
            let pill_border = if active {
                with_alpha(mint(), 84)
            } else if has_err {
                with_alpha(danger_color(), 80)
            } else {
                edge()
            };
            let label = if active {
                t().common.on
            } else {
                t().common.off
            };
            button()
                .min_h(px(34.))
                .px(px(12.))
                .rounded_full()
                .bg(pill_bg)
                .border_1()
                .border_color(pill_border)
                .flex_row()
                .items_center()
                .gap(px(6.))
                .active(|st| st.opacity(PRESSED_OPACITY).scale(PRESSED_SCALE))
                .on_press(move || {
                    if busy {
                        return;
                    }
                    let status = session::status();
                    if let Some(msg) = clashlite::commands::command("tun", &status) {
                        session::send(msg);
                    }
                })
                .child(status_dot(dot_color, 8.))
                .child(
                    text(label)
                        .text_size(px(TEXT_CAPTION))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(if active { mint() } else { ink() }),
                )
        }));

    let body = view()
        .flex_1()
        .w_full()
        .on_layout(move |frame: &nsh_core::Bounds<nsh_core::Points>| {
            if frame.size.width.0 > 0.
                && (frame.size.width.0 - shell_width.get_untracked()).abs() >= 0.5
            {
                shell_width.set(frame.size.width.0);
            }
            let width = (frame.size.width.0 - 24.).clamp(0., CONTENT_MAX_WIDTH) as usize;
            if width == 0 {
                return;
            }
            shell::update_breakpoints(inputs, width, frame.size.height.0);
        })
        .child(dynamic(move || {
            let current = page.get();
            if current == Page::Proxy {
                let _ = inputs.proxy_rev.get();
            } else if (current != Page::Settings || sections[1].get().is_some())
                && current != Page::Logs
            {
                let _ = rev.get();
            }
            let _ = inputs.locale_rev.get();
            let save_failed = inputs.save_failed.get();
            let main_settings = current == Page::Settings && sections[1].get().is_none();
            let content = if current == Page::Home {
                view()
                    .w_full()
                    .gap(px(12.))
                    .child(mobile_home_hero(inputs))
                    .child(home(page, inputs))
                    .into_element()
            } else {
                shell::page_body(page, inputs, sections, rev)
            };
            shell::page_content(current, content, save_failed, main_settings)
        }));

    let more_scrim = dynamic(move || {
        if !more_open.get() {
            return view().into_element();
        }
        button()
            .absolute()
            .inset_0()
            .bg(with_alpha(tone(0x000000, 0x000000), 96))
            .on_press(move || more_open.set(false))
            .into_element()
    });

    let more_sheet = dynamic(move || {
        let _ = inputs.locale_rev.get();
        if !more_open.get() {
            return view().into_element();
        }
        let mut grid = view()
            .flex_row()
            .flex_wrap()
            .gap(px(10.))
            .px_4()
            .pt_3()
            .pb_4();
        for target in MORE_PAGES {
            let selected = page.get() == target;
            grid = grid.child(
                button()
                    .min_w(px(96.))
                    .min_h(px(64.))
                    .flex_1()
                    .px_3()
                    .py_2()
                    .rounded(px(SUBCARD_RADIUS))
                    .bg(if selected {
                        tone(0x1f3654, 0xd8e8ff)
                    } else {
                        surface_alt()
                    })
                    .border_1()
                    .border_color(if selected { accent() } else { edge() })
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(6.))
                    .active(|st| st.opacity(PRESSED_OPACITY).scale(PRESSED_SCALE))
                    .on_press(move || {
                        more_open.set(false);
                        navigate(page, target);
                    })
                    .child(
                        view()
                            .text_color(if selected { accent() } else { muted() })
                            .child(glyph(target)),
                    )
                    .child(
                        text(page_label(target))
                            .text_size(px(TEXT_CAPTION))
                            .font_weight(if selected {
                                FontWeight::MEDIUM
                            } else {
                                FontWeight::NORMAL
                            })
                            .text_color(if selected { accent() } else { ink() })
                            .number_of_lines(1),
                    ),
            );
        }
        view()
            .w_full()
            .bg(surface())
            .border_t_1()
            .border_color(edge())
            .rounded_tl(px(CARD_RADIUS))
            .rounded_tr(px(CARD_RADIUS))
            .child(
                view().w_full().items_center().pt(px(8.)).child(
                    view()
                        .w(px(36.))
                        .h(px(4.))
                        .rounded_full()
                        .bg(with_alpha(muted(), 90)),
                ),
            )
            .child(grid)
            .into_element()
    });

    let bottom_bar = dynamic(move || {
        let _ = inputs.locale_rev.get();
        let current = page.get();
        let in_more = MORE_PAGES.contains(&current);
        let mut row = view()
            .w_full()
            .flex_row()
            .items_center()
            .justify_around()
            .pt(px(6.))
            .pb(move || px(safe_area().bottom.0.max(8.)))
            .bg(rail())
            .border_t_1()
            .border_color(edge());
        for target in PRIMARY_TABS {
            let active = current == target && !more_open.get();
            row = row.child(
                button()
                    .flex_1()
                    .min_h(px(54.))
                    .items_center()
                    .justify_center()
                    .gap(px(3.))
                    .active(|st| st.opacity(PRESSED_OPACITY))
                    .on_press(move || {
                        more_open.set(false);
                        navigate(page, target);
                    })
                    .child(
                        view()
                            .w(px(52.))
                            .h(px(28.))
                            .rounded_full()
                            .items_center()
                            .justify_center()
                            .bg(if active {
                                tone(0x1f3654, 0xd8e8ff)
                            } else {
                                with_alpha(tone(0x000000, 0x000000), 0)
                            })
                            .text_color(if active { accent() } else { muted() })
                            .child(glyph(target)),
                    )
                    .child(
                        text(page_label(target))
                            .text_size(px(TEXT_CAPTION))
                            .font_weight(if active {
                                FontWeight::MEDIUM
                            } else {
                                FontWeight::NORMAL
                            })
                            .text_color(if active { accent() } else { muted() })
                            .number_of_lines(1),
                    ),
            );
        }
        let more_label = t().tray.more;
        let more_active = in_more || more_open.get();
        row = row.child(
            button()
                .flex_1()
                .min_h(px(54.))
                .items_center()
                .justify_center()
                .gap(px(3.))
                .active(|st| st.opacity(PRESSED_OPACITY))
                .on_press(move || more_open.set(!more_open.get_untracked()))
                .child(
                    view()
                        .w(px(52.))
                        .h(px(28.))
                        .rounded_full()
                        .items_center()
                        .justify_center()
                        .bg(if more_active {
                            tone(0x1f3654, 0xd8e8ff)
                        } else {
                            with_alpha(tone(0x000000, 0x000000), 0)
                        })
                        .text_color(if more_active { accent() } else { muted() })
                        .child(symbol(
                            ICON_MORE_TAB,
                            18.,
                            if more_active { accent() } else { muted() },
                        )),
                )
                .child(
                    text(more_label)
                        .text_size(px(TEXT_CAPTION))
                        .font_weight(if more_active {
                            FontWeight::MEDIUM
                        } else {
                            FontWeight::NORMAL
                        })
                        .text_color(if more_active { accent() } else { muted() })
                        .number_of_lines(1),
                ),
        );
        row
    });

    let root = view()
        .size_full()
        .bg(backdrop())
        .flex_col()
        .child(header)
        .child(view().flex_1().w_full().child(body).child(more_scrim))
        .child(more_sheet)
        .child(bottom_bar);
    shell::with_overlays(root, page, inputs, shell_width)
}
