use super::*;
const HORIZON: &str = include_str!("../../../assets/horizon.svg");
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
        accent()
    } else {
        muted()
    };
    let active_remote = s
        .library
        .cards
        .iter()
        .find(|c| c.active && c.remote)
        .map(|c| c.id);
    let active_node = running.then(session::groups).flatten().and_then(|snap| {
        dashboard::exit_node(&snap, s.mode).map(|(_, name)| {
            let node = snap.nodes.get(&name);
            let flag = regions::node_flag(&name, node.map(|n| n.kind.as_str()));
            let delay = node.and_then(|n| n.delay).filter(|&ms| ms > 0);
            (name, flag, delay)
        })
    });
    let state = view()
        .flex_1()
        .min_w(px(200.))
        .gap(px(2.))
        .child(
            view()
                .flex_row()
                .gap_2()
                .items_center()
                .child(status_dot(hero_color, 10.).when(busy_dot(&s), |d| d.animate_pulse()))
                .child(title(phase)),
        )
        .when(running && s.started_at != 0, |v| {
            let started_at = s.started_at;
            v.child(
                text(move || {
                    let _ = inputs.home_tick.get();
                    let time = crate::subscriptions::now().saturating_sub(started_at);
                    format!("{:02}:{:02}:{:02}", time / 3600, time / 60 % 60, time % 60)
                })
                .text_size(px(TEXT_PAGE))
                .font_weight(FontWeight::BOLD),
            )
        })
        .child(subtle(hint))
        .when(active_node.is_some() || active_remote.is_some(), |v| {
            let refresh_ready = !s.library.busy && s.phase != Phase::Starting;
            let mut bar = view().flex_row().flex_wrap().items_center().gap_2().pt_1();
            if let Some((node_name, flag, delay)) = active_node {
                let display = regions::without_flag(&node_name).to_owned();
                let ping_name = node_name.clone();
                bar = bar
                    .child(
                        button()
                            .px_2()
                            .py(px(3.))
                            .rounded(px(CHIP_RADIUS))
                            .bg(surface_alt())
                            .border_1()
                            .border_color(edge())
                            .flex_row()
                            .items_center()
                            .gap(px(6.))
                            .when(true, interactive)
                            .on_press(move || navigate(page, Page::Proxy))
                            .when_some(flag, |b, f| b.child(emoji(f, TEXT_SMALL)))
                            .child(
                                text(display)
                                    .number_of_lines(1)
                                    .text_size(px(TEXT_SMALL))
                                    .font_weight(FontWeight::MEDIUM),
                            )
                            .child(
                                text(delay.map_or_else(|| "--".into(), |ms| format!("{ms} ms")))
                                    .text_size(px(TEXT_CAPTION))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(delay.map_or_else(muted, pages::latency)),
                            ),
                    )
                    .child(compact(
                        if s.testing() {
                            t().home.testing_delay
                        } else {
                            t().home.test_delay
                        },
                        !s.testing(),
                        move || {
                            session::send(Message::Proxy(crate::proxy::Request::NodeDelay(
                                ping_name.clone(),
                            )))
                        },
                    ));
            }
            if let Some(id) = active_remote {
                bar = bar.child(compact(
                    t().home.refresh_profile,
                    refresh_ready,
                    move || session::send(Message::Subscription(Operation::Update(id))),
                ));
            }
            v.child(bar)
        });
    let hero_row = view()
        .flex_row()
        .items_center()
        .flex_wrap()
        .gap_3()
        .child(state)
        .when(inputs.home_top_split.get(), |v| {
            v.child(
                svg(nsh_core::element::ImageSrc::svg_markup(HORIZON))
                    .w(px(110.))
                    .h(px(80.)),
            )
        })
        .child(if empty && s.phase == Phase::Idle {
            task_action(
                t().common.import_subscription,
                true,
                s.library.busy,
                true,
                move || navigate(page, Page::Files),
            )
        } else {
            power_button(
                running,
                can_start(&s),
                s.phase == Phase::Starting,
                move || {
                    session::send(Message::Run(if running {
                        Action::Stop
                    } else {
                        Action::Start
                    }))
                },
            )
        });
    let mut switches = view().flex_row().flex_wrap().gap_2();
    for (key, label, active) in [
        ("system", t().common.system_proxy, s.network.system()),
        ("tun", t().common.tun_mode, s.network.tun()),
    ] {
        if key == "tun" && !crate::network::tun_supported() {
            continue;
        }
        let enabled = commands::can_toggle(&s, key, active);
        let detail =
            if (key == "tun" && s.tun_authorizing) || (key == "system" && s.proxy_authorizing) {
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
        let detail = detail.unwrap_or(if active {
            t().common.on
        } else {
            t().common.off
        });
        switches = switches.child(switch_with_detail(
            label,
            detail,
            active,
            enabled,
            move || {
                if let Some(msg) = commands::command(key, &session::status()) {
                    session::send(msg);
                }
            },
        ));
    }
    let hero = view()
        .gap_3()
        .child(hero_row)
        .child(mode_bar_wide(s.mode, running))
        .child(switches);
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
        .when(
            s.system_proxy.is_some() || (cfg!(target_os = "macos") && s.network.system()),
            |v| {
                v.child(system_proxy_status(
                    s.system_proxy.as_ref(),
                    s.network.system(),
                ))
            },
        )
        .when(
            !(cfg!(windows)
                && !s.recovery
                && ((!running && !empty) || (running && s.network.system() && !s.network.tun()))),
            |v| {
                v.child(
                    text({
                        let n = &t().home.note;
                        if s.recovery {
                            n.recovery
                        } else if cfg!(target_os = "macos") {
                            if warning == Some(t().phase.takeover_unknown) {
                                n.mac_unknown
                            } else if warning.is_some() {
                                n.mac_external
                            } else if s.network.tun() {
                                n.mac_tun
                            } else if s.network.system() {
                                n.mac_active
                            } else {
                                n.mac_hint
                            }
                        } else if !cfg!(windows) && s.network.tun() {
                            n.tun
                        } else if crate::network::experimental() {
                            n.experimental
                        } else if !cfg!(windows) && crate::network::supported() {
                            n.desktop
                        } else if !cfg!(windows) {
                            n.manual
                        } else if empty {
                            n.empty
                        } else if !running {
                            n.idle
                        } else if s.network.tun() {
                            n.tun
                        } else if s.network.system() {
                            n.system
                        } else {
                            n.neither
                        }
                    })
                    .number_of_lines(2)
                    .text_color(muted())
                    .text_size(px(TEXT_CAPTION)),
                )
            },
        );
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
        .rounded(px(CONTROL_RADIUS))
        .bg(if warn { warn_soft() } else { control() })
        .border_1()
        .border_color(if warn { warn_edge() } else { edge() })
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
