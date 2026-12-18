use super::*;
pub(super) fn shell(
    open: Signal<bool>,
    page: Signal<Page>,
    rev: Signal<u64>,
    collapsed: Signal<bool>,
    inputs: Inputs,
) -> impl IntoElement {
    let _ = rev.get();
    let _ = open.get();
    let current = page.get();
    let status = session::status();
    let title = pages().iter().find(|p| p.0 == current).unwrap().1;
    let content = if current == Page::Home {
        home(page, inputs).into_element()
    } else {
        page_body(page, inputs)
    };
    let subtitle = match current {
        Page::Home | Page::Logs | Page::Settings => None,
        Page::Files => Some(t().shell.profile_count(status.library.cards.len())),
        _ if status.yaml.is_empty() => Some(t().dashboard.not_imported.to_owned()),
        _ => Some(status.yaml.clone()),
    };
    // The subtitle sits beside the title so every page starts its content at the same height.
    let page_header = view()
        .flex_row()
        .items_center()
        .gap_3()
        .min_h(px(BTN_H))
        .child(
            text(title)
                .number_of_lines(1)
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(px(TEXT_PAGE)),
        )
        .child(
            view()
                .flex_1()
                .flex_row()
                .min_w(px(0.))
                .when_some(subtitle, |v, s| {
                    v.child(
                        text(s)
                            .number_of_lines(1)
                            .px_2()
                            .py(px(2.))
                            .rounded(px(CHIP_RADIUS))
                            .bg(rgb(control()))
                            .text_size(px(TEXT_CAPTION))
                            .text_color(rgb(muted())),
                    )
                }),
        )
        .when(current == Page::Settings, |v| {
            v.child(
                view()
                    .w(px(240.))
                    .flex_row()
                    .child(field(inputs.settings_query, t().shell.search_settings)),
            )
        })
        .when(current == Page::Home, |v| {
            v.child(compact(t().shell.edit_cards, true, move || {
                inputs.dashboard.set(Some(status.prefs.dashboard))
            }))
        });
    // Wide windows keep a readable line length instead of stretching every card.
    let body_frame = view().flex_1().items_center().child(
        view()
            .flex_1()
            .w_full()
            .max_w(px(CONTENT_MAX_WIDTH))
            .rounded(px(SUBCARD_RADIUS))
            .overflow_hidden()
            .on_layout(move |frame: &nsh_core::Bounds<nsh_core::Points>| {
                let width = frame.size.width.0 as usize;
                if width > 0 && width != inputs.layout.get_untracked() {
                    inputs.layout.set(width);
                }
            })
            .child(page_content(current, content, status.save_failed)),
    );
    let page_header = view().items_center().child(
        view()
            .w_full()
            .max_w(px(CONTENT_MAX_WIDTH))
            .child(page_header),
    );
    // The page header is the window's title bar: its background drags the window.
    let bar = title_bar()
        .test_id("content-title-bar")
        .h(px(TITLE_BAR_HEIGHT))
        .items_center()
        .child(page_header.flex_1().px_5());
    #[cfg(not(target_os = "macos"))]
    let bar = bar.child(window_buttons());
    let pane = view()
        .flex_1()
        .bg(rgb(backdrop()))
        .border_l_1()
        .border_color(rgb(edge()))
        .rounded_tl(px(22.))
        .rounded_bl(px(22.))
        .child(bar)
        .child(view().flex_1().px_5().pb_5().pt_1().child(body_frame));
    view()
        .flex_1()
        .flex_row()
        .bg(rgb(rail()))
        .text_color(rgb(ink()))
        .text_size(px(TEXT_BODY))
        .on_layout(move |frame: &nsh_core::Bounds<nsh_core::Points>| {
            let narrow = frame.size.width.0 < NARROW_WINDOW;
            if frame.size.width.0 > 0. && narrow != inputs.narrow.get_untracked() {
                inputs.narrow.set(narrow);
            }
        })
        .child(sidebar(page, collapsed, inputs.narrow.get()))
        .child(pane)
        .when(
            current == Page::Home && !status.update_prompt && !status.update_confirm,
            |v| {
                v.when_some(inputs.dashboard.get(), |v, draft| {
                    v.child(dashboard::editor(inputs.dashboard, draft))
                })
            },
        )
        .when(status.update_prompt || status.update_confirm, |v| {
            v.child(pages::update_dialog())
        })
        .when(!inputs.toast.get().1.is_empty(), |v| {
            v.child(
                view()
                    .absolute()
                    .inset_0()
                    .h(px(62.))
                    .pt_4()
                    .items_center()
                    .child(
                        view()
                            .bg(rgb(surface_alt()))
                            .rounded(px(PILL_RADIUS))
                            .border_1()
                            .border_color(rgb(edge()))
                            .px_4()
                            .py_2()
                            .child(
                                text(inputs.toast.get().1)
                                    .text_color(rgb(ink()))
                                    .text_size(px(TEXT_SMALL)),
                            ),
                    ),
            )
        })
}
fn page_content(current: Page, content: AnyElement, save_failed: bool) -> AnyElement {
    let banner = |v: View| {
        v.when(save_failed, |v| {
            v.child(
                view()
                    .px_4()
                    .py_3()
                    .rounded(px(CONTROL_RADIUS))
                    .bg(rgba((danger_color() << 8) | 24))
                    .border_1()
                    .border_color(rgb(danger_color()))
                    .child(text(t().shell.save_failed).text_color(rgb(danger_color()))),
            )
        })
    };
    // Connection and log lists scroll their own rows so the toolbar above them stays put.
    if matches!(current, Page::Links | Page::Logs) {
        return banner(view().flex_1().gap_3())
            .child(content)
            .into_element();
    }
    scroll()
        .flex_1()
        .child(banner(view().gap_3().pb_3()).child(content))
        .into_element()
}
/// Service state for the sidebar footer, visible on every page. Pressing it opens Home.
fn service_status(page: Signal<Page>, small: bool) -> impl IntoElement {
    let status = session::status();
    let running = status.phase == Phase::Running;
    let color = if status.error.is_some() || status.network_error.is_some() {
        danger_color()
    } else if commands::takeover_warning(&status).is_some() {
        warn_color()
    } else if running && (status.network.system() || status.network.tun()) {
        mint()
    } else if running {
        accent()
    } else {
        muted()
    };
    let label = commands::phase_label(&status);
    let prefix = t().phase.running_warning("");
    let label = label
        .strip_prefix(prefix.as_str())
        .unwrap_or(&label)
        .to_owned();
    interactive(button())
        .accessibility_label(label.clone())
        .on_press(move || navigate(page, Page::Home))
        .flex_row()
        .items_center()
        .gap_2()
        .min_h(px(36.))
        .rounded(px(CONTROL_RADIUS))
        .when(small, |b| b.justify_center())
        .when(!small, |b| b.px_3().py(px(6.)).bg(rgba((color << 8) | 24)))
        .child(status_dot(color, 8.).when(busy_dot(&status), |d| d.animate_pulse()))
        .when(!small, |b| {
            b.child(
                view()
                    .flex_1()
                    .gap(px(2.))
                    .child(
                        text(label)
                            .number_of_lines(2)
                            .text_size(px(TEXT_CAPTION))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(color)),
                    )
                    .when_some(status.rate.filter(|_| running), |v, r| {
                        let figure = |s: String| {
                            text(s)
                                .number_of_lines(1)
                                .text_size(px(TEXT_CAPTION))
                                .text_color(rgb(muted()))
                        };
                        v.child(
                            view()
                                .flex_row()
                                .flex_wrap()
                                .gap_x(px(8.))
                                .child(figure(format!("↓ {}", dashboard::rate(r.down))))
                                .child(figure(format!("↑ {}", dashboard::rate(r.up)))),
                        )
                    }),
            )
        })
}
fn sidebar(page: Signal<Page>, collapsed: Signal<bool>, narrow: bool) -> impl IntoElement {
    let small = collapsed.get() || narrow;
    let nav = move |id, label: &'static str| {
        nav_button(id, label, page.get() == id, small, move || {
            navigate(page, id)
        })
    };
    let mut items = view().gap_1();
    for (id, label) in pages() {
        if id == Page::Settings {
            continue;
        }
        if id == Page::Links {
            items = items.child(view().my_2().child(divider()));
        }
        items = items.child(nav(id, label));
    }
    #[cfg(target_os = "macos")]
    {
        let brand_row = if small {
            view()
                .flex_row()
                .items_center()
                .justify_center()
                .h(px(40.))
                .child(sidebar_toggle(collapsed))
        } else {
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .h(px(40.))
                .px_1()
                .child(
                    svg(nsh_core::element::ImageSrc::svg_markup(LOGO))
                        .w(px(30.))
                        .h(px(30.)),
                )
                .child(
                    text("Clash Lite")
                        .text_size(px(TEXT_TITLE))
                        .font_weight(FontWeight::BOLD)
                        .flex_1(),
                )
        };
        let top_bar = title_bar()
            .test_id("sidebar-title-bar")
            .h(px(TITLE_BAR_HEIGHT))
            .when(!small, |bar| {
                bar.child(
                    view()
                        .flex_1()
                        .flex_row()
                        .items_center()
                        .justify_end()
                        .pr_3()
                        .child(sidebar_toggle(collapsed)),
                )
            });
        view()
            .w(px(if small {
                SIDEBAR_COLLAPSED_WIDTH
            } else {
                SIDEBAR_WIDTH
            }))
            .bg(rgb(rail()))
            .child(top_bar)
            .child(
                view()
                    .flex_1()
                    .px_3()
                    .pb_4()
                    .gap_4()
                    .child(brand_row)
                    .child(scroll().flex_1().child(items))
                    .child(service_status(page, small))
                    .child(divider())
                    .child(nav(Page::Settings, t().pages.settings)),
            )
    }
    #[cfg(not(target_os = "macos"))]
    {
        let header = title_bar()
            .test_id("sidebar-title-bar")
            .flex_row()
            .items_center()
            .justify_center()
            .gap_2()
            .h(px(TITLE_BAR_HEIGHT))
            .when(!small, |v| {
                v.child(
                    svg(nsh_core::element::ImageSrc::svg_markup(LOGO))
                        .w(px(28.))
                        .h(px(28.)),
                )
                .child(
                    text("Clash Lite")
                        .number_of_lines(1)
                        .text_size(px(TEXT_TITLE))
                        .font_weight(FontWeight::BOLD)
                        .flex_1(),
                )
            })
            .when(!narrow, |v| v.child(sidebar_toggle(collapsed)))
            .when(narrow, |v| {
                v.child(
                    svg(nsh_core::element::ImageSrc::svg_markup(LOGO))
                        .w(px(28.))
                        .h(px(28.)),
                )
            });
        view()
            .w(px(if small {
                SIDEBAR_COLLAPSED_WIDTH
            } else {
                SIDEBAR_WIDTH
            }))
            .px_3()
            .pb_3()
            .gap_3()
            .bg(rgb(rail()))
            .child(header)
            .child(scroll().flex_1().child(items))
            .child(service_status(page, small))
            .child(divider())
            .child(nav(Page::Settings, t().pages.settings))
    }
}
fn page_body(page: Signal<Page>, inputs: Inputs) -> AnyElement {
    match page.get() {
        Page::Home => unreachable!(),
        Page::Proxy => proxies(inputs, page).into_element(),
        Page::Files => files(inputs).into_element(),
        Page::Links => links(inputs, page).into_element(),
        Page::Rules => rules(inputs, page).into_element(),
        Page::Logs => logs(inputs).into_element(),
        Page::Test => tests(inputs, page).into_element(),
        Page::Settings => settings(inputs).into_element(),
    }
}

/// Minimize, maximize and close for the title bar the app draws on Windows and Linux.
/// The platform runs each press, so close still only hides the window.
#[cfg(not(target_os = "macos"))]
fn window_buttons() -> impl IntoElement {
    use nsh_core::desktop::{WindowControl, WindowMode};
    let maximized = desktop::window_state().is_some_and(|s| s.mode == WindowMode::Maximized);
    let n = &t().nav;
    let mut row = view().flex_row().items_center().h_full().window_drag(false);
    for (control, label, icon) in [
        (WindowControl::Minimize, n.minimize, WIN_MINIMIZE),
        (
            WindowControl::Maximize,
            if maximized { n.restore } else { n.maximize },
            if maximized { WIN_RESTORE } else { WIN_MAXIMIZE },
        ),
        (WindowControl::Close, n.close, WIN_CLOSE),
    ] {
        let close = control == WindowControl::Close;
        let hover = if close { danger_fill() } else { hover_fill() };
        row = row.child(
            view()
                .window_control(control)
                .accessible(true)
                .label(label)
                .w(px(46.))
                .h_full()
                .items_center()
                .justify_center()
                .text_color(rgb(muted()))
                .transition()
                .duration(MOTION_FAST)
                .hover(move |s| {
                    let s = s.bg(rgb(hover));
                    if close {
                        s.text_color(rgb(0xffffff))
                    } else {
                        s.text_color(rgb(ink()))
                    }
                })
                .child(
                    svg(nsh_core::element::ImageSrc::svg_markup(icon))
                        .w(px(14.))
                        .h(px(14.)),
                ),
        );
    }
    row
}
