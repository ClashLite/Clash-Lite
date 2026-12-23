use super::*;
pub(in crate::ui) fn home(page: Signal<Page>, inputs: Inputs) -> impl IntoElement {
    let s = session::status();
    let dashboard = inputs.dashboard.get().unwrap_or(s.prefs.dashboard);
    let running = s.phase == Phase::Running;
    let warning = commands::takeover_warning(&s);
    let empty = s.yaml.is_empty();
    let phase = match s.phase {
        Phase::Running => t().home.service,
        Phase::Starting => t().home.starting,
        Phase::Idle if s.library.busy => t().phase.processing,
        Phase::Idle if empty => t().phase.no_profile,
        Phase::Idle if s.error.is_some() => t().phase.stopped,
        Phase::Idle if s.available && !empty => t().home.ready,
        Phase::Idle => t().home.idle,
        Phase::Connecting => t().home.connecting,
    };
    let hint = if running {
        t().home.hint_running(s.mode.label(), &s.endpoint)
    } else if s.phase == Phase::Starting {
        t().home.hint_starting.into()
    } else if s.library.busy {
        t().home.hint_processing.into()
    } else if empty {
        t().home.hint_empty.into()
    } else {
        s.prefs.mixed_port.map_or_else(
            || t().home.profile_ports.to_string(),
            |p| t().home.mixed_port(p),
        )
    };
    let hero_color = if s.error.is_some() || s.network_error.is_some() {
        danger_color()
    } else if running {
        mint()
    } else {
        muted()
    };
    let active_node = running.then(session::groups).flatten().and_then(|snap| {
        dashboard::exit_node(&snap, s.mode).map(|(_, name)| {
            let node = snap.nodes.get(&name);
            let kind = node.map(|n| n.kind.as_str());
            let flag = regions::node_flag(&name, kind);
            let delay = node.and_then(|n| n.delay).filter(|&ms| ms > 0);
            let region = regions::node_region(&name, kind);
            (name, flag, delay, region)
        })
    });
    let map_widget = active_node
        .as_ref()
        .and_then(|(_, _, _, code)| code.as_deref())
        .and_then(region_map::region_map_view);
    let state = view()
        .flex_1()
        .min_w(px(180.))
        .gap(px(6.))
        .child(
            view()
                .flex_row()
                .gap_2()
                .items_center()
                .child(status_dot(hero_color, 8.).when(busy_dot(&s), |d| d.animate_pulse()))
                .child(
                    text(phase)
                        .text_size(px(TEXT_SMALL))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(ink()),
                )
                .when(running && s.started_at != 0, |v| {
                    let started_at = s.started_at;
                    v.child(
                        text(move || {
                            let _ = inputs.home_tick.get();
                            let time = crate::subscriptions::now().saturating_sub(started_at);
                            format!("{:02}:{:02}:{:02}", time / 3600, time / 60 % 60, time % 60)
                        })
                        .text_size(px(TEXT_SMALL))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(muted()),
                    )
                }),
        )
        .when(active_node.is_none(), |v| v.child(subtle(hint)))
        .when_some(active_node, |v, (node_name, flag, delay, _)| {
            let display = regions::without_flag(&node_name).to_owned();
            let ping_name = node_name.clone();
            let testing = s.testing();
            v.child(
                button()
                    .self_start()
                    .rounded(px(CONTROL_RADIUS))
                    .px(px(2.))
                    .py(px(1.))
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .cursor_pointer()
                    .hover(|s| s.opacity(PRESSED_OPACITY))
                    .on_press(move || navigate(page, Page::Proxy))
                    .when_some(flag, |b, f| b.child(emoji(f, 20.)))
                    .child(
                        text(display)
                            .number_of_lines(1)
                            .text_size(px(19.))
                            .font_weight(FontWeight::BOLD)
                            .text_color(ink()),
                    )
                    .child(chevron(true)),
            )
            .child(
                view()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap_3()
                    .child(
                        text(delay.map_or_else(|| "--".into(), |ms| format!("{ms} ms")))
                            .text_size(px(TEXT_SMALL))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(delay.map_or_else(muted, pages::latency)),
                    )
                    .child(
                        button()
                            .disabled(testing)
                            .h(px(28.))
                            .px(px(10.))
                            .rounded(px(CONTROL_RADIUS))
                            .bg(selected_fill())
                            .text_color(accent())
                            .text_size(px(TEXT_SMALL))
                            .font_weight(FontWeight::MEDIUM)
                            .flex_row()
                            .items_center()
                            .gap(px(5.))
                            .when(!testing, |b| {
                                b.cursor_pointer()
                                    .transition()
                                    .duration(MOTION_FAST)
                                    .hover(|s| s.opacity(0.88))
                                    .active(|s| s.opacity(PRESSED_OPACITY))
                            })
                            .when(testing, |b| b.opacity(DISABLED_OPACITY))
                            .on_press(move || {
                                session::send(Message::Proxy(crate::proxy::Request::NodeDelay(
                                    ping_name.clone(),
                                )))
                            })
                            .child(
                                svg(nsh_core::element::ImageSrc::svg_markup(if testing {
                                    LOADER
                                } else {
                                    ZAP
                                }))
                                .w(px(13.))
                                .h(px(13.))
                                .text_color(accent())
                                .when(testing, |s| s.animate_spin()),
                            )
                            .child(text(if testing {
                                t().home.testing_delay
                            } else {
                                t().home.test_delay
                            })),
                    ),
            )
        });
    let hero_row = view()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_3()
        .child(state)
        .when_some(map_widget, |v, map| v.child(map))
        .when(empty && s.phase == Phase::Idle, |v| {
            v.child(task_action(
                t().common.import_subscription,
                true,
                s.library.busy,
                true,
                move || navigate(page, Page::Files),
            ))
        });
    let mut switches = view().flex_row().flex_wrap().items_center().gap_2();
    for (key, id, icon, label, active) in [
        (
            "system",
            "home-switch-system",
            Page::Links,
            t().common.system_proxy,
            s.network.system(),
        ),
        (
            "tun",
            "home-switch-tun",
            Page::Rules,
            t().common.tun_mode,
            s.network.tun(),
        ),
    ] {
        if key == "tun" && !crate::network::tun_supported() {
            continue;
        }
        let enabled = commands::can_toggle(&s, key, active);
        let authorizing =
            (key == "tun" && s.tun_authorizing) || (key == "system" && s.proxy_authorizing);
        let detail = if authorizing {
            Some(t().home.waiting_auth)
        } else if key == "system" && cfg!(target_os = "macos") {
            Some(if active {
                warning.unwrap_or(t().home.takeover_active)
            } else {
                t().home.takeover_off
            })
        } else {
            None
        };
        // Only an authorization wait or a real takeover warning earns the
        // extra line in styles without a status caption; the routine macOS
        // takeover state stays in `detail`, which the detailed style alone
        // shows, so the other styles keep their normal height.
        let note = if authorizing {
            Some(t().home.waiting_auth)
        } else if key == "system" {
            warning
        } else {
            None
        };
        let detail = detail.unwrap_or(if active {
            t().common.on
        } else {
            t().common.off
        });
        let tip = (cfg!(target_os = "macos") && !s.network.system() && !s.network.tun())
            .then_some(t().home.note.mac_hint);
        switches = switches.child(proxy_switch(
            dashboard.proxy_switch_style,
            id,
            icon,
            label,
            detail,
            note,
            active,
            enabled,
            tip,
            move || {
                if let Some(msg) = commands::command(key, &session::status()) {
                    session::send(msg);
                }
            },
        ));
    }
    let controls = view()
        .flex_row()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap_2()
        .child(switches)
        .child(mode_bar_wide(s.mode, running));
    let hero = view()
        .gap_3()
        .child(hero_row)
        .child(divider())
        .child(controls);
    let show_proxy_warn = warning.is_some()
        || s.system_proxy.as_ref().is_some_and(|p| {
            matches!(
                p.owner,
                crate::network::ProxyOwner::External | crate::network::ProxyOwner::Unknown
            ) || (s.network.system() && p.owner == crate::network::ProxyOwner::None)
        });
    let status = view()
        .gap_3()
        .child(hero)
        .when_some(
            s.error.clone().or_else(|| s.network_error.clone()),
            |v, e| {
                v.child(
                    view()
                        .px_3()
                        .py_2()
                        .rounded(px(CONTROL_RADIUS))
                        .bg(with_alpha(danger_color(), 22))
                        .gap_2()
                        .child(text(e).text_size(px(TEXT_SMALL)).text_color(danger_color()))
                        .when(s.restart_exhausted, |v| {
                            v.child(view().flex_row().child(action(
                                t().home.retry_now,
                                can_start(&s),
                                || session::send(Message::Run(Action::Start)),
                            )))
                        }),
                )
            },
        )
        .when(show_proxy_warn, |v| {
            v.child(system_proxy_status(
                s.system_proxy.as_ref(),
                s.network.system(),
            ))
        })
        .when(s.recovery, |v| {
            v.child(
                text(t().home.note.recovery)
                    .number_of_lines(2)
                    .text_color(warn_color())
                    .text_size(px(TEXT_CAPTION)),
            )
        });
    dashboard::layout(page, inputs, &s, dashboard, status.into_element())
}
fn system_proxy_detail(proxy: &crate::network::SystemProxy) -> String {
    let mut parts = Vec::new();
    if !proxy.endpoints.is_empty() {
        parts.push(
            t().system_proxy
                .current(proxy.endpoints.join(t().common.list_separator)),
        );
    }
    if proxy.automatic {
        parts.push(t().system_proxy.automatic.into());
    }
    if proxy.incomplete {
        parts.push(t().system_proxy.incomplete.into());
    }
    if parts.is_empty() {
        t().system_proxy.no_address.into()
    } else {
        parts.join(" · ")
    }
}
pub(in crate::ui) fn system_proxy_status(
    proxy: Option<&crate::network::SystemProxy>,
    takeover_on: bool,
) -> impl IntoElement {
    use crate::network::ProxyOwner;
    let (warn, color, label, detail) = match proxy {
        None => (
            true,
            warn_color(),
            t().system_proxy.unknown,
            t().system_proxy.unknown_detail.to_string(),
        ),
        Some(proxy) => match proxy.owner {
            ProxyOwner::None if takeover_on => (
                true,
                warn_color(),
                t().system_proxy.inactive,
                t().system_proxy.inactive_detail.to_string(),
            ),
            ProxyOwner::None => (
                false,
                muted(),
                t().system_proxy.off,
                t().system_proxy.mac_none.to_string(),
            ),
            ProxyOwner::Ours => (
                false,
                accent(),
                t().system_proxy.managed,
                system_proxy_detail(proxy),
            ),
            ProxyOwner::Unknown => (
                true,
                warn_color(),
                t().system_proxy.owner_unknown,
                t().system_proxy
                    .owner_unknown_detail(system_proxy_detail(proxy)),
            ),
            ProxyOwner::External => (
                true,
                warn_color(),
                t().system_proxy.external_app,
                system_proxy_detail(proxy),
            ),
        },
    };
    view()
        .p_3()
        .rounded(px(SUBCARD_RADIUS))
        .bg(if warn { warn_soft() } else { surface_alt() })
        .flex_row()
        .gap_2()
        .items_start()
        .child(status_dot(color, 8.))
        .child(
            view()
                .flex_1()
                .gap(px(2.))
                .child(
                    text(label)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_size(px(TEXT_SMALL))
                        .text_color(if warn { warn_color() } else { ink() }),
                )
                .child(
                    text(detail)
                        .text_size(px(TEXT_CAPTION))
                        .text_color(muted())
                        .number_of_lines(2),
                ),
        )
}
