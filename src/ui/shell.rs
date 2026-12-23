use super::*;
#[derive(Clone, Copy)]
struct SidebarMotion {
    id: u64,
    from: f32,
    target: f32,
    small: bool,
    start: std::time::Instant,
    duration_ms: f32,
}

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
        self.schedule_frame(SidebarMotion {
            id,
            from,
            target,
            small,
            start: std::time::Instant::now(),
            duration_ms: MOTION_PANEL,
        });
    }

    /// Drives one vsync step without a self-referential Rc closure so both
    /// completion and generation cancellation drop the callback immediately.
    fn schedule_frame(self, motion: SidebarMotion) {
        self.owner.run(|| {
            request_animation_frame(move |now| {
                if self.advance_frame(motion, now) {
                    self.schedule_frame(motion);
                }
            });
        });
    }

    fn advance_frame(self, motion: SidebarMotion, now: std::time::Instant) -> bool {
        if self.generation.get_untracked() != motion.id {
            return false;
        }
        let t = (now.saturating_duration_since(motion.start).as_secs_f32() * 1000.
            / motion.duration_ms)
            .min(1.);
        let eased = ease_out_expo(t);
        self.width
            .set(motion.from + (motion.target - motion.from) * eased);
        if t < 1. {
            return true;
        }
        if motion.small {
            self.shown_small.set(true);
        }
        false
    }
}

fn header_actions(
    current: Page,
    rev: Signal<u64>,
    section: Signal<Option<features::Tab>>,
    inputs: Inputs,
) -> AnyElement {
    match current {
        Page::Proxy => pages::groups::header_controls(inputs, rev).into_element(),
        Page::Settings => view()
            .flex_row()
            .items_center()
            .gap_2()
            .child(dynamic(move || {
                let _ = inputs.locale_rev.get();
                let cards = inputs.settings_cards.get();
                sliding_segmented(
                    "settings-view-mode",
                    vec![
                        SegmentSpec::new(t().settings.view_cards, cards, true, move || {
                            inputs.set_settings_cards(true);
                        }),
                        SegmentSpec::new(t().settings.view_fold, !cards, true, move || {
                            inputs.set_settings_cards(false);
                        }),
                    ],
                )
            }))
            .child(
                view()
                    .test_id("settings-search")
                    .w(px(240.))
                    .flex_row()
                    .child(field(inputs.settings_query, t().shell.search_settings)),
            )
            .into_element(),
        Page::Home => compact(t().shell.edit_cards, true, move || {
            inputs
                .dashboard
                .set(Some(session::status().prefs.dashboard))
        })
        .into_element(),
        Page::Files => pages::library::header_controls(inputs, rev, section).into_element(),
        Page::Logs => pages::logs::header_controls(inputs).into_element(),
        _ => view().into_element(),
    }
}

fn full_page_header(
    sections: [Signal<Option<features::Tab>>; 2],
    page: Signal<Page>,
    rev: Signal<u64>,
    inputs: Inputs,
) -> impl IntoElement {
    dynamic(move || {
        let _ = inputs.locale_rev.get();
        let current = page.get();
        let active_section = match current {
            Page::Files => sections[0],
            _ => sections[1],
        };
        // The Links page draws its own header (count, pause and more actions)
        // so the unified title would only duplicate it.
        if current == Page::Links {
            return view().into_element();
        }
        let title = match current {
            Page::Proxy => t().groups.title,
            _ => pages()
                .iter()
                .find(|p| p.0 == current)
                .map_or(t().studio.onboarding, |p| p.1),
        };
        let row = view()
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
            .child(view().flex_1().min_w(px(0.)))
            .when(
                matches!(current, Page::Home | Page::Proxy | Page::Logs)
                    || (matches!(current, Page::Files | Page::Settings)
                        && active_section.get().is_none()),
                |v| v.child(header_actions(current, rev, active_section, inputs)),
            );
        if current == Page::Proxy {
            view().gap_3().child(row).child(divider()).into_element()
        } else {
            row.into_element()
        }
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
    effect(move || {
        let pages = [
            ("mod+1", Page::Home),
            ("mod+2", Page::Proxy),
            ("mod+3", Page::Files),
            ("mod+4", Page::Links),
            ("mod+5", Page::Rules),
            ("mod+6", Page::Logs),
            ("mod+7", Page::Test),
            ("mod+8", Page::Settings),
        ];
        for (keys, target) in pages {
            on_key_with(
                keys,
                KeyOptions {
                    when: nsh_core::keymap::When::Always,
                    ..Default::default()
                },
                move |_| navigate(page, target),
            );
        }
    });
    effect(move || {
        if page.get() == Page::Files && inputs.files.is_dismissible() {
            on_key_with(
                "escape",
                KeyOptions {
                    when: nsh_core::keymap::When::Always,
                    ..Default::default()
                },
                move |_| inputs.files.dismiss(),
            );
        }
    });
    effect(move || {
        if page.get() == Page::Proxy {
            on_key_with(
                "escape",
                KeyOptions {
                    when: nsh_core::keymap::When::Always,
                    ..Default::default()
                },
                move |_| {
                    if inputs.proxy_modal.get_untracked().is_some() {
                        inputs.proxy_modal.set(None);
                    }
                },
            );
            on_key_with(
                "mod+f",
                KeyOptions {
                    when: nsh_core::keymap::When::Always,
                    ..Default::default()
                },
                move |_| {
                    if !session::status().yaml.is_empty() {
                        inputs.proxy_search_open.set(true);
                        inputs
                            .proxy_search_focus
                            .set(inputs.proxy_search_focus.get_untracked().wrapping_add(1));
                    }
                },
            );
        }
    });
    effect(move || {
        if page.get() == Page::Proxy
            && inputs.proxy_search_open.get()
            && !inputs.custom.modal_open()
            && inputs.node_detail.get().is_none()
            && page.get() != Page::Welcome
        {
            on_key_with(
                "escape",
                KeyOptions {
                    when: nsh_core::keymap::When::Always,
                    ..Default::default()
                },
                move |_| {
                    inputs.proxy.clear();
                    inputs.proxy_search_open.set(false);
                },
            );
        }
    });
    // Esc on the onboarding page is a close: it counts as skipping and returns to the
    // page the user came from.
    let escape_inputs = inputs;
    effect(move || {
        if page.get() == Page::Welcome {
            on_key_with(
                "escape",
                KeyOptions {
                    when: nsh_core::keymap::When::Always,
                    ..Default::default()
                },
                move |_| {
                    features::close_onboarding(&escape_inputs, page);
                },
            );
        }
    });
    // Rebuilding content on a service notification must not close the editor.
    let sections = [signal(None), signal(None)];
    let laid_out = signal(false);
    let sidebar_anim = SidebarAnim::new(collapsed.get_untracked() || inputs.narrow.get_untracked());
    let page_track = MotionTrack::new(MOTION_PAGE + 60.);
    let last_page = signal(page.get_untracked());
    let make_body_frame = move || {
        view().flex_1().child(
            view()
                .flex_1()
                .w_full()
                .on_layout(move |frame: &nsh_core::Bounds<nsh_core::Points>| {
                    let width = (frame.size.width.0 - 40.).clamp(0., CONTENT_MAX_WIDTH) as usize;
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
                    // Keep the service and traffic cards side by side a little earlier so
                    // small windows do not stack two wide, sparse cards.
                    set_bool(inputs.home_top_split, width >= 940);
                    set_usize(inputs.probe_cols, pages::site_columns(width));
                    set_usize(inputs.profile_cols, pages::profile_columns(width));
                    set_usize(inputs.columns, pages::node_columns(width as f32));
                    // Keep the compact process column switch below the 860px
                    // auto-collapse band (~630px expanded <-> ~753px collapsed).
                    let links_tier = u8::from(width >= 1010) | (u8::from(width < 600) << 1);
                    if links_tier != inputs.links_tier.get_untracked() {
                        inputs.links_tier.set(links_tier);
                    }
                    set_bool(inputs.rules_wide, width >= 980);
                })
                .child(dynamic(move || {
                    let current = page.get();
                    if current != last_page.get_untracked() {
                        last_page.set(current);
                        page_track.trigger(MOTION_PAGE + 60.);
                    }
                    // Settings has its own per-section revisions and keeps its
                    // mounted controls across service updates; rebuilding the
                    // whole page here would make every label flicker.
                    if current != Page::Settings || sections[1].get().is_some() {
                        let _ = rev.get();
                    }
                    let _ = inputs.locale_rev.get();
                    let save_failed = inputs.save_failed.get();
                    let content = if current == Page::Home {
                        home(page, inputs).into_element()
                    } else {
                        page_body(page, inputs, sections, rev)
                    };
                    let body = page_content(current, content, save_failed);
                    view()
                        .flex_1()
                        .opacity(move || {
                            let p = follow_progress(page_track.elapsed(), 55., MOTION_PAGE);
                            p.powf(0.75)
                        })
                        .translate_y(move || {
                            let p = follow_progress(page_track.elapsed(), 55., MOTION_PAGE);
                            px(10. * (1. - ease_out_expo(p)))
                        })
                        .child(body)
                })),
        )
    };
    let make_root = move || {
        // Continuous full-width lightweight top bar. On macOS the traffic lights
        // sit at the left with the sidebar toggle right beside them, while the
        // brand row sits underneath in the sidebar aligned with the nav items.
        let toggle = view().window_drag(false).child(dynamic(move || {
            let _ = inputs.locale_rev.get();
            let is_narrow = inputs.narrow.get();
            if page.get() == Page::Welcome {
                return view().into_element();
            }
            let small = collapsed.get() || is_narrow;
            top_sidebar_toggle(small, true, move || {
                let was_small = collapsed.get_untracked() || inputs.narrow.get_untracked();
                if was_small {
                    collapsed.set(false);
                    if inputs.narrow.get_untracked() {
                        desktop::current_window().set_bounds(nsh_core::desktop::WindowFrame {
                            x: None,
                            y: None,
                            width: Some(px(NARROW_WINDOW)),
                            height: None,
                            animated: Some(true),
                        });
                        inputs.narrow.set(false);
                    }
                    sidebar_anim.set_small(false, true);
                } else {
                    collapsed.set(true);
                    sidebar_anim.set_small(true, true);
                }
            })
            .into_element()
        }));
        #[cfg(target_os = "macos")]
        let top_bar = title_bar()
            .test_id("content-title-bar")
            .h(px(TITLE_BAR_HEIGHT))
            .flex_row()
            .items_center()
            .bg(rail())
            .pl(px(86.))
            .child(toggle)
            .child(view().flex_1());
        #[cfg(not(target_os = "macos"))]
        let top_bar = title_bar()
            .test_id("content-title-bar")
            .h(px(TITLE_BAR_HEIGHT))
            .flex_row()
            .items_center()
            .bg(rail())
            // 22px padding + 22px logo / 2 = 33px, matching the nav icon column axis.
            .pl(px(22.))
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .text_color(accent())
                    .child(image(icons::app_icon()).w(px(22.)).h(px(22.)))
                    .child(
                        text("Clash Lite")
                            .number_of_lines(1)
                            .text_size(px(TEXT_SMALL))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(ink()),
                    ),
            )
            .child(view().pl_2().child(toggle))
            .child(view().flex_1())
            .child(dynamic(move || {
                let _ = inputs.locale_rev.get();
                window_buttons()
            }));
        #[cfg(target_os = "macos")]
        let pane = view()
            .test_id("content-pane")
            .flex_1()
            .bg(backdrop())
            .border_l_1()
            .border_color(edge())
            .child(title_bar().h(px(16.)).w_full())
            .child(
                view().items_center().px_5().pb_2().child(
                    view()
                        .w_full()
                        .max_w(px(CONTENT_MAX_WIDTH))
                        .child(full_page_header(sections, page, rev, inputs)),
                ),
            )
            .child(view().flex_1().pb_5().pt_1().child(make_body_frame()));
        #[cfg(not(target_os = "macos"))]
        let pane = view()
            .test_id("content-pane")
            .flex_1()
            .bg(backdrop())
            .border_t_1()
            .border_l_1()
            .border_color(edge())
            .rounded_tl(px(14.))
            .child(
                view().items_center().px_5().pt_4().pb_2().child(
                    view()
                        .w_full()
                        .max_w(px(CONTENT_MAX_WIDTH))
                        .child(full_page_header(sections, page, rev, inputs)),
                ),
            )
            .child(view().flex_1().pb_5().pt_1().child(make_body_frame()));
        let frame = view().flex_1();
        #[cfg(not(windows))]
        let frame = frame.bg(rail());
        // NSH on Windows clips disjoint damage (sidebar speed and plot) through
        // a Direct2D layer spanning both. Repaint one opaque background instead.
        // Only this leaf changes identity; the controls and scroll view stay mounted.
        #[cfg(windows)]
        let frame = frame.child(dynamic(move || {
            let revision = if page.get() == Page::Home {
                rev.get().wrapping_add(inputs.home_tick.get())
            } else {
                0
            };
            let key = if revision.is_multiple_of(2) {
                "rail-a"
            } else {
                "rail-b"
            };
            view()
                .key(key)
                .absolute()
                .inset_0()
                .pointer_events(PointerEvents::None)
                .bg(rail())
        }));
        let frame = frame
            .text_color(ink())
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
            });
        #[cfg(target_os = "macos")]
        let frame = frame.flex_row().child(
            view()
                .flex_1()
                .flex_row()
                .child(
                    view()
                        .child(top_bar)
                        .child(dynamic(move || {
                            if page.get() == Page::Welcome {
                                view().into_element()
                            } else {
                                view()
                                    .flex_1()
                                    .flex_row()
                                    .child(dynamic(move || view().w(px(sidebar_anim.width.get()))))
                                    .child(sidebar_overlay(page, sidebar_anim, inputs))
                                    .into_element()
                            }
                        })),
                )
                .child(pane),
        );
        #[cfg(not(target_os = "macos"))]
        let frame = frame.child(top_bar).child(
            view()
                .flex_1()
                .flex_row()
                .child(dynamic(move || {
                    if page.get() == Page::Welcome {
                        view().into_element()
                    } else {
                        view()
                            .flex_row()
                            .child(dynamic(move || view().w(px(sidebar_anim.width.get()))))
                            .child(sidebar_overlay(page, sidebar_anim, inputs))
                            .into_element()
                    }
                }))
                .child(pane),
        );
        frame
    };
    // Palette colors are adaptive, so flipping the theme patches styles in
    // place without rebuilding the frame or the mounted page.
    view()
        .flex_1()
        .child(with_overlays(make_root(), page, inputs))
}

fn with_overlays(root: View, page: Signal<Page>, inputs: Inputs) -> View {
    let toast_track = MotionTrack::new(MOTION_TOAST);
    let last_toast_seq = signal(0u64);
    root.child(dynamic(move || {
        let _ = inputs.update_overlay_rev.get();
        let _ = inputs.locale_rev.get();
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
        let (seq, msg) = inputs.toast.get();
        if !msg.is_empty() && seq != last_toast_seq.get_untracked() {
            last_toast_seq.set(seq);
            toast_track.trigger(MOTION_TOAST);
        }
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
                            .bg(surface_alt())
                            .rounded(px(PILL_RADIUS))
                            .border_1()
                            .border_color(edge())
                            .px_4()
                            .py_2()
                            .opacity(move || {
                                let p = (toast_track.elapsed() / (MOTION_TOAST * 0.5)).clamp(0., 1.);
                                p.powf(0.75)
                            })
                            .scale(move || {
                                let p = (toast_track.elapsed() / MOTION_TOAST).clamp(0., 1.);
                                0.94 + 0.06 * spring_once(p)
                            })
                            .translate_y(move || {
                                let p = (toast_track.elapsed() / MOTION_TOAST).clamp(0., 1.);
                                px(-14. * (1. - ease_out_expo(p)))
                            })
                            .child(
                                text(msg)
                                    .text_color(ink())
                                    .text_size(px(TEXT_SMALL))
                                    .opacity(move || {
                                        follow_progress(toast_track.elapsed(), 55., MOTION_TOAST - 55.)
                                    }),
                            ),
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
                    .bg(with_alpha(danger_color(), 24))
                    .border_1()
                    .border_color(danger_color())
                    .child(text(t().shell.save_failed).text_color(danger_color())),
            )
        })
    };
    // Connections scrolls a virtualized table inside its card so the toolbar and
    // table header stay put.
    if current == Page::Links {
        let frame = view().flex_1().px_5().items_center();
        let panel = view().flex_1().w_full().max_w(px(CONTENT_MAX_WIDTH));
        return frame
            .child(panel.child(banner(view().flex_1().gap_3()).child(content)))
            .into_element();
    }
    // Logs pins its filter toolbar at the top while keeping its scroll track flush
    // with the right edge of the pane.
    if current == Page::Logs {
        return view()
            .flex_1()
            .gap_3()
            .when(save_failed, |v| {
                v.child(
                    view()
                        .px_5()
                        .items_center()
                        .child(banner(view().w_full().max_w(px(CONTENT_MAX_WIDTH)))),
                )
            })
            .child(content)
            .into_element();
    }
    // Keep the scroll track flush with the right edge of the pane on every
    // scrollable page while page content stays centered inside `CONTENT_MAX_WIDTH`.
    let scroll_id = match current {
        Page::Home => "home-scroll",
        Page::Proxy => "proxy-scroll",
        Page::Files => "files-scroll",
        Page::Rules => "rules-scroll",
        Page::Test => "test-scroll",
        Page::Welcome => "welcome-scroll",
        Page::Settings => "settings-scroll",
        Page::Links | Page::Logs => unreachable!(),
    };
    scroll()
        .test_id(scroll_id)
        .flex_1()
        .scrollbar(true)
        .child(view().px_5().items_center().child(
            banner(view().w_full().max_w(px(CONTENT_MAX_WIDTH)).gap_3().pb_3()).child(content),
        ))
        .into_element()
}
/// Service state for the sidebar footer, visible on every page. Pressing it opens Home.
fn service_status(page: Signal<Page>, small: bool, home_tick: Signal<u64>) -> impl IntoElement {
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
    let row = |id: &'static str, label: &'static str| {
        view()
            .test_id(id)
            .flex_row()
            .items_center()
            .justify_between()
            .child(text(label).text_size(px(TEXT_CAPTION)).text_color(muted()))
    };
    let mode = |id, label, enabled| {
        let value = if enabled {
            t().common.on
        } else {
            t().common.off
        };
        row(id, label).child(
            text(value)
                .text_size(px(TEXT_CAPTION))
                .font_weight(if enabled {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::NORMAL
                })
                .text_color(if enabled { mint() } else { muted() }),
        )
    };
    let speed = |id, label, down: bool| {
        row(id, label).child(
            text(move || {
                let _ = home_tick.get();
                match session::rate() {
                    Some(rate) if running => {
                        dashboard::rate(if down { rate.down } else { rate.up })
                    }
                    _ => "—".to_owned(),
                }
            })
            .number_of_lines(1)
            .text_size(px(TEXT_CAPTION))
            .font_weight(FontWeight::MEDIUM)
            .text_color(if running { ink() } else { muted() }),
        )
    };
    let hover = rail_hover();
    button()
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .active(|s| s.opacity(PRESSED_OPACITY))
        .accessibility_label(commands::phase_label(&status))
        .on_press(move || navigate(page, Page::Home))
        .flex_row()
        .items_center()
        .min_h(px(36.))
        .rounded(px(SUBCARD_RADIUS))
        .when(small, |b| {
            b.justify_center()
                .child(status_dot(color, 8.).when(busy_dot(&status), |d| d.animate_pulse()))
        })
        .when(!small, |b| {
            b.px_2().py(px(6.)).child(
                view()
                    .flex_1()
                    .gap(px(5.))
                    .child(mode(
                        "sidebar-system",
                        t().common.system_proxy,
                        status.network.system(),
                    ))
                    .child(mode(
                        "sidebar-tun",
                        t().common.tun_mode,
                        status.network.tun(),
                    ))
                    .child(speed("sidebar-upload", t().links.up_speed, false))
                    .child(speed("sidebar-download", t().links.down_speed, true)),
            )
        })
}
fn sidebar_overlay(page: Signal<Page>, anim: SidebarAnim, inputs: Inputs) -> impl IntoElement {
    let nav_items = move |small: bool| {
        dynamic(move || {
            let _ = inputs.locale_rev.get();
            let nav = move |id, label: &'static str| {
                nav_button(id, label, page.get() == id, small, move || {
                    navigate(page, id)
                })
            };
            let mut items = view().gap(px(2.));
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
            let _ = inputs.sidebar_status_rev.get();
            let _ = inputs.locale_rev.get();
            service_status(page, small, inputs.home_tick)
        })
    };
    let settings_item = move |small: bool| {
        dynamic(move || {
            let _ = inputs.locale_rev.get();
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
        .bg(rail())
        .child(dynamic(move || {
            let small = anim.shown_small.get();
            let body = view()
                .w(px(if small {
                    SIDEBAR_COLLAPSED_WIDTH
                } else {
                    SIDEBAR_WIDTH
                }))
                .h_full()
                .px_3()
                .pt_2()
                .pb_3()
                .gap_3()
                .bg(rail());
            #[cfg(target_os = "macos")]
            let body = body.child(
                view()
                    .flex_row()
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .h(px(44.))
                    .child(
                        view()
                            .w(px(28.))
                            .h(px(28.))
                            .items_center()
                            .justify_center()
                            .text_color(accent())
                            .child(image(icons::app_icon()).w(px(28.)).h(px(28.))),
                    )
                    .when(!small, |v| {
                        v.child(
                            text("Clash Lite")
                                .number_of_lines(1)
                                .text_size(px(18.))
                                .font_weight(FontWeight::BOLD)
                                .text_color(ink()),
                        )
                    }),
            );
            body.child(scroll().flex_1().child(nav_items(small)))
                .child(divider())
                .child(footer_status(small))
                .child(divider())
                .child(settings_item(small))
        }))
}

fn page_body(
    page: Signal<Page>,
    inputs: Inputs,
    sections: [Signal<Option<features::Tab>>; 2],
    rev: Signal<u64>,
) -> AnyElement {
    match page.get() {
        Page::Home => unreachable!(),
        Page::Proxy => proxies(inputs, page).into_element(),
        Page::Files => features::section(Page::Files, page, sections[0], move || {
            files(inputs, sections[0]).into_element()
        }),
        Page::Links => links(inputs, page).into_element(),
        Page::Rules => rules(inputs, page).into_element(),
        Page::Logs => logs(inputs).into_element(),
        Page::Test => tests(inputs, page).into_element(),
        Page::Welcome => features::welcome(inputs, page),
        Page::Settings => features::section(Page::Settings, page, sections[1], move || {
            settings(inputs, rev, sections[1]).into_element()
        }),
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
                .text_color(muted())
                .transition()
                .duration(MOTION_FAST)
                .hover(move |s| {
                    let s = s.bg(hover);
                    if close {
                        s.text_color(rgb(0xffffff))
                    } else {
                        s.text_color(ink())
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[component]
    fn SidebarAnimProbe() -> impl IntoElement {
        let anim = SidebarAnim::new(false);
        let start = Instant::now();
        anim.generation.set(1);

        let first = SidebarMotion {
            id: 1,
            from: SIDEBAR_WIDTH,
            target: SIDEBAR_COLLAPSED_WIDTH,
            small: true,
            start,
            duration_ms: MOTION_ENTER,
        };

        // Mid-collapse: continues scheduling while keeping labels visible.
        assert!(anim.advance_frame(
            first,
            start + Duration::from_millis((MOTION_ENTER / 2.) as u64),
        ));
        let mid = anim.width.get_untracked();
        assert!(mid < SIDEBAR_WIDTH && mid > SIDEBAR_COLLAPSED_WIDTH);
        assert!(!anim.shown_small.get_untracked());

        // Stale generation (cancelled mid-flight): stops without mutating state.
        anim.generation.set(2);
        assert!(!anim.advance_frame(first, start + Duration::from_millis(MOTION_ENTER as u64)));
        assert_eq!(anim.width.get_untracked(), mid);
        assert!(!anim.shown_small.get_untracked());

        // Completion on active generation: snaps to target, hides labels, stops.
        let second = SidebarMotion {
            id: 2,
            from: mid,
            ..first
        };
        assert!(!anim.advance_frame(
            second,
            start + Duration::from_millis(MOTION_ENTER as u64 + 10),
        ));
        assert_eq!(anim.width.get_untracked(), SIDEBAR_COLLAPSED_WIDTH);
        assert!(anim.shown_small.get_untracked());

        text("sidebar-anim-ok")
    }

    #[test]
    fn sidebar_anim_advances_to_completion_and_stops_on_cancellation() {
        let config = nsh_engine::EngineConfig {
            ui_sets: vec![widget_registry()],
            ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<SidebarAnimProbe>())
        };
        let mut app = nsh_testing::Headless::start(config).unwrap();
        app.wait_for("sidebar-anim-ok").unwrap();
    }
}
