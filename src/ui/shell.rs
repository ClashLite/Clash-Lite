use super::*;
#[cfg(not(target_os = "macos"))]
#[derive(Clone, Copy)]
struct SidebarAnim {
    width: Signal<f32>,
    /// Visual collapsed state kept in sync with the curtain glide so labels
    /// slide out/in cleanly under the opaque content pane.
    shown_small: Signal<bool>,
    target_small: Signal<bool>,
    generation: Signal<u64>,
    owner: Owner,
}

#[cfg(not(target_os = "macos"))]
impl SidebarAnim {
    fn new(initial_small: bool) -> Self {
        Self {
            width: signal(if initial_small {
                SIDEBAR_COLLAPSED_WIDTH
            } else {
                SIDEBAR_WIDTH
            }),
            shown_small: signal(initial_small),
            target_small: signal(initial_small),
            generation: signal(0),
            owner: Owner::current(),
        }
    }

    fn set_small(self, small: bool, animate: bool) {
        if small == self.target_small.get_untracked() && animate {
            return;
        }
        self.target_small.set(small);
        let target = if small {
            SIDEBAR_COLLAPSED_WIDTH
        } else {
            SIDEBAR_WIDTH
        };
        let from = self.width.get_untracked();
        let id = self.generation.get_untracked().wrapping_add(1);
        self.generation.set(id);
        if !animate || reduce_motion() || (target - from).abs() < 0.5 {
            self.width.set(target);
            self.shown_small.set(small);
            return;
        }
        // When expanding, reveal labels under the sliding pane immediately so
        // they glide into view. When collapsing, keep labels drawn until the
        // pane finishes covering them so text never jumps or clips mid-motion.
        if !small {
            self.shown_small.set(false);
        }
        let start = std::time::Instant::now();
        let duration_ms = MOTION_ENTER;
        let step = std::rc::Rc::new(std::cell::RefCell::new(None::<Box<dyn Fn()>>));
        let step_ref = step.clone();
        *step.borrow_mut() = Some(Box::new(move || {
            let step_inner = step_ref.clone();
            self.owner.run(|| {
                request_animation_frame(move |now| {
                    if self.generation.get_untracked() != id {
                        return;
                    }
                    let t = (now.saturating_duration_since(start).as_secs_f32() * 1000.
                        / duration_ms)
                        .min(1.);
                    let eased = 1. - (1. - t).powi(3);
                    self.width.set(from + (target - from) * eased);
                    if t < 1. {
                        if let Some(next) = step_inner.borrow().as_ref() {
                            next();
                        }
                    } else if small {
                        self.shown_small.set(true);
                    }
                });
            });
        }));
        if let Some(first) = step.borrow().as_ref() {
            first();
        }
    }
}

#[cfg(not(target_os = "macos"))]
fn header_actions(current: Page, inputs: Inputs, status: &crate::service::Status) -> AnyElement {
    let dash = status.prefs.dashboard;
    match current {
        Page::Settings => view()
            .w(px(240.))
            .flex_row()
            .child(field(inputs.settings_query, t().shell.search_settings))
            .into_element(),
        Page::Home => compact(t().shell.edit_cards, true, move || {
            inputs.dashboard.set(Some(dash))
        })
        .into_element(),
        _ => view().into_element(),
    }
}

#[cfg(not(target_os = "macos"))]
fn full_page_header(page: Signal<Page>, rev: Signal<u64>, inputs: Inputs) -> impl IntoElement {
    dynamic(move || {
        let _ = rev.get();
        let current = page.get();
        let status = session::status();
        let title = pages().iter().find(|p| p.0 == current).unwrap().1;
        let subtitle = match current {
            Page::Home | Page::Logs | Page::Settings => None,
            Page::Files => Some(t().shell.profile_count(status.library.cards.len())),
            _ if status.yaml.is_empty() => Some(t().dashboard.not_imported.to_owned()),
            _ => Some(status.yaml.clone()),
        };
        view()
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
            .when(matches!(current, Page::Settings | Page::Home), |v| {
                v.child(header_actions(current, inputs, &status))
            })
    })
}

pub(super) fn shell(
    open: Signal<bool>,
    page: Signal<Page>,
    rev: Signal<u64>,
    collapsed: Signal<bool>,
    inputs: Inputs,
) -> impl IntoElement {
    let _ = &open;
    #[cfg(not(target_os = "macos"))]
    let laid_out = signal(false);
    #[cfg(not(target_os = "macos"))]
    let sidebar_anim = SidebarAnim::new(collapsed.get_untracked() || inputs.narrow.get_untracked());
    let make_body_frame = move || {
        view().flex_1().items_center().child(
            view()
                .flex_1()
                .w_full()
                .max_w(px(CONTENT_MAX_WIDTH))
                .rounded(px(SUBCARD_RADIUS))
                .overflow_hidden()
                .on_layout(move |frame: &nsh_core::Bounds<nsh_core::Points>| {
                    let width = frame.size.width.0 as usize;
                    if width == 0 {
                        return;
                    }
                    let set_bool = |sig: Signal<bool>, next: bool| {
                        if next != sig.get_untracked() {
                            sig.set(next);
                        }
                    };
                    let set_usize = |sig: Signal<usize>, next: usize| {
                        if next != sig.get_untracked() {
                            sig.set(next);
                        }
                    };
                    // Update each page's breakpoint signal independently so dragging
                    // or gliding the sidebar never triggers pixel-by-pixel page rebuilds.
                    set_bool(inputs.home_two_col, dashboard::is_two_columns(width));
                    set_usize(inputs.probe_cols, pages::site_columns(width));
                    set_usize(inputs.profile_cols, pages::profile_columns(width));
                    // Keep the compact process column switch below the 860px
                    // auto-collapse band (~630px expanded <-> ~753px collapsed).
                    let links_tier = u8::from(width >= 1010) | (u8::from(width < 600) << 1);
                    if links_tier != inputs.links_tier.get_untracked() {
                        inputs.links_tier.set(links_tier);
                    }
                    set_bool(inputs.rules_wide, width >= 980);
                    set_bool(inputs.settings_wide, width >= 860);
                })
                .child(dynamic(move || {
                    let _ = rev.get();
                    let current = page.get();
                    let status = session::status();
                    let content = if current == Page::Home {
                        home(page, inputs).into_element()
                    } else {
                        page_body(page, inputs)
                    };
                    page_content(current, content, status.save_failed)
                })),
        )
    };
    #[cfg(not(target_os = "macos"))]
    let root = {
        // Continuous full-width lightweight top bar: brand mark + sidebar toggle
        // on the left, window controls on the right. The rounded content pane
        // and 20px page header sit cleanly underneath it.
        let top_bar = title_bar()
            .test_id("content-title-bar")
            .h(px(40.))
            .flex_row()
            .items_center()
            .bg(rgb(rail()))
            .pl_4()
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .text_color(rgb(accent()))
                    .child(
                        svg(nsh_core::element::ImageSrc::svg_markup(LOGO_MARK))
                            .w(px(18.))
                            .h(px(18.)),
                    )
                    .child(
                        text("Clash Lite")
                            .number_of_lines(1)
                            .text_size(px(TEXT_SMALL))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(ink())),
                    ),
            )
            .child(view().pl_2().window_drag(false).child(dynamic(move || {
                let _ = rev.get();
                let is_narrow = inputs.narrow.get();
                let small = collapsed.get() || is_narrow;
                top_sidebar_toggle(small, !is_narrow, move || {
                    let next = !collapsed.get_untracked();
                    collapsed.set(next);
                    sidebar_anim.set_small(next || inputs.narrow.get_untracked(), true);
                })
            })))
            .child(view().flex_1())
            .child(dynamic(move || {
                let _ = rev.get();
                window_buttons()
            }));
        let pane = view()
            .flex_1()
            .bg(rgb(backdrop()))
            .border_t_1()
            .border_l_1()
            .border_color(rgb(edge()))
            .rounded_tl(px(14.))
            .child(
                view().items_center().px_5().pt_4().pb_2().child(
                    view()
                        .w_full()
                        .max_w(px(CONTENT_MAX_WIDTH))
                        .child(full_page_header(page, rev, inputs)),
                ),
            )
            .child(
                view()
                    .flex_1()
                    .px_5()
                    .pb_5()
                    .pt_1()
                    .child(make_body_frame()),
            );
        view()
            .flex_1()
            .bg(rgb(rail()))
            .text_color(rgb(ink()))
            .text_size(px(TEXT_BODY))
            .on_layout(move |frame: &nsh_core::Bounds<nsh_core::Points>| {
                if frame.size.width.0 <= 0. {
                    return;
                }
                let first = !laid_out.get_untracked();
                if first {
                    laid_out.set(true);
                }
                let narrow = frame.size.width.0 < NARROW_WINDOW;
                if narrow != inputs.narrow.get_untracked() {
                    inputs.narrow.set(narrow);
                    // Drive the sidebar width directly via vsync ticks instead of a
                    // global LayoutAnimation, which OS resize events immediately
                    // cancel (causing the content pane and hero button to snap).
                    sidebar_anim.set_small(collapsed.get_untracked() || narrow, !first);
                }
            })
            .child(top_bar)
            .child(
                view()
                    .flex_1()
                    .flex_row()
                    .child(dynamic(move || view().w(px(sidebar_anim.width.get()))))
                    .child(sidebar_overlay(page, rev, sidebar_anim))
                    .child(pane),
            )
    };
    #[cfg(target_os = "macos")]
    let page_header = dynamic(move || {
        let _ = rev.get();
        let current = page.get();
        let status = session::status();
        let title = pages().iter().find(|p| p.0 == current).unwrap().1;
        let subtitle = match current {
            Page::Home | Page::Logs | Page::Settings => None,
            Page::Files => Some(t().shell.profile_count(status.library.cards.len())),
            _ if status.yaml.is_empty() => Some(t().dashboard.not_imported.to_owned()),
            _ => Some(status.yaml.clone()),
        };
        // The subtitle sits beside the title so every page starts its content at the same height.
        view()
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
            })
    });
    #[cfg(target_os = "macos")]
    let root = {
        let page_header = view().items_center().child(
            view()
                .w_full()
                .max_w(px(CONTENT_MAX_WIDTH))
                .child(page_header),
        );
        let bar = title_bar()
            .test_id("content-title-bar")
            .h(px(TITLE_BAR_HEIGHT))
            .items_center()
            .child(page_header.flex_1().px_5());
        let pane = view()
            .flex_1()
            .bg(rgb(backdrop()))
            .border_l_1()
            .border_color(rgb(edge()))
            .rounded_tl(px(22.))
            .rounded_bl(px(22.))
            .child(bar)
            .child(
                view()
                    .flex_1()
                    .px_5()
                    .pb_5()
                    .pt_1()
                    .child(make_body_frame()),
            );
        let laid_out = signal(false);
        view()
            .flex_1()
            .flex_row()
            .bg(rgb(rail()))
            .text_color(rgb(ink()))
            .text_size(px(TEXT_BODY))
            .on_layout(move |frame: &nsh_core::Bounds<nsh_core::Points>| {
                if frame.size.width.0 <= 0. {
                    return;
                }
                let first = !laid_out.get_untracked();
                if first {
                    laid_out.set(true);
                }
                let narrow = frame.size.width.0 < NARROW_WINDOW;
                if narrow != inputs.narrow.get_untracked() {
                    if !first {
                        animate_resize();
                    }
                    inputs.narrow.set(narrow);
                }
            })
            .child(sidebar(page, rev, collapsed, inputs.narrow))
            .child(pane)
    };
    root.child(dynamic(move || {
        let _ = rev.get();
        let current = page.get();
        let status = session::status();
        view()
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
    }))
    .child(dynamic(move || {
        let (_, msg) = inputs.toast.get();
        view().when(!msg.is_empty(), |v| {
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
                            .child(text(msg).text_color(rgb(ink())).text_size(px(TEXT_SMALL))),
                    ),
            )
        })
    }))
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
        .child(
            view()
                .w(px(18.))
                .items_center()
                .justify_center()
                .child(status_dot(color, 8.).when(busy_dot(&status), |d| d.animate_pulse())),
        )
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
#[cfg(not(target_os = "macos"))]
fn sidebar_overlay(page: Signal<Page>, rev: Signal<u64>, anim: SidebarAnim) -> impl IntoElement {
    let nav_items = move |small: bool| {
        dynamic(move || {
            let _ = rev.get();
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
            items
        })
    };
    let footer_status = move |small: bool| {
        dynamic(move || {
            let _ = rev.get();
            service_status(page, small)
        })
    };
    let settings_item = move |small: bool| {
        dynamic(move || {
            let _ = rev.get();
            nav_button(
                Page::Settings,
                t().pages.settings,
                page.get() == Page::Settings,
                small,
                move || navigate(page, Page::Settings),
            )
        })
    };
    // Rendered behind `pane` with `position: absolute` so `pane` smoothly
    // curtains over/away from the sidebar labels as the empty spacer glides.
    view()
        .absolute()
        .top_0()
        .bottom_0()
        .left_0()
        .overflow_hidden()
        .bg(rgb(rail()))
        .child(dynamic(move || {
            let small = anim.shown_small.get();
            view()
                .w(px(if small {
                    SIDEBAR_COLLAPSED_WIDTH
                } else {
                    SIDEBAR_WIDTH
                }))
                .h_full()
                .px_3()
                .pt_1()
                .pb_3()
                .gap_3()
                .bg(rgb(rail()))
                .child(scroll().flex_1().child(nav_items(small)))
                .child(footer_status(small))
                .child(divider())
                .child(settings_item(small))
        }))
}

#[cfg(target_os = "macos")]
fn sidebar(
    page: Signal<Page>,
    rev: Signal<u64>,
    collapsed: Signal<bool>,
    narrow: Signal<bool>,
) -> impl IntoElement {
    // Only width/collapse changes rebuild the sidebar frame and header; page
    // switches and service ticks update only their own fine-grained slots below.
    dynamic(move || {
        let is_narrow = narrow.get();
        let small = collapsed.get() || is_narrow;
        let nav_items = dynamic(move || {
            let _ = rev.get();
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
            items
        });
        let footer_status = dynamic(move || {
            let _ = rev.get();
            service_status(page, small)
        });
        let settings_item = dynamic(move || {
            let _ = rev.get();
            nav_button(
                Page::Settings,
                t().pages.settings,
                page.get() == Page::Settings,
                small,
                move || navigate(page, Page::Settings),
            )
        });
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
                        .child(scroll().flex_1().child(nav_items))
                        .child(footer_status)
                        .child(divider())
                        .child(settings_item),
                )
        }
        #[cfg(not(target_os = "macos"))]
        {
            // Keep the logo permanently in the header (no conflict with the
            // collapse button) and align logo, nav icons, status dot, settings,
            // and the bottom toggle on the same axis (cx = 33px).
            let header = title_bar()
                .test_id("sidebar-title-bar")
                .flex_row()
                .items_center()
                .when(small, |v| v.justify_center())
                .when(!small, |v| v.pl(px(9.)).gap_2())
                .h(px(TITLE_BAR_HEIGHT))
                .child(
                    svg(nsh_core::element::ImageSrc::svg_markup(LOGO))
                        .w(px(24.))
                        .h(px(24.)),
                )
                .when(!small, |v| {
                    v.child(
                        text("Clash Lite")
                            .number_of_lines(1)
                            .text_size(px(TEXT_TITLE))
                            .font_weight(FontWeight::BOLD)
                            .flex_1(),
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
                .child(scroll().flex_1().child(nav_items))
                .child(footer_status)
                .child(divider())
                .child(settings_item)
                .child(sidebar_toggle_row(collapsed, small, !is_narrow))
        }
    })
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
