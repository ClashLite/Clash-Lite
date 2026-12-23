use super::*;
pub(in crate::ui) fn home(page: Signal<Page>, inputs: Inputs) -> impl IntoElement {
    let s = session::status();
    let dashboard = inputs.dashboard.get().unwrap_or(s.prefs.dashboard);
    let running = s.phase == Phase::Running;
    let warning = commands::takeover_warning(&s);
    let empty = s.yaml.is_empty();
    let phase = match s.phase {
        Phase::Running if s.network.system() || s.network.tun() => t().dashboard.connected,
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
    let persistent_error = s.error.as_deref().or_else(|| {
        s.network_error
            .as_deref()
            .filter(|msg| !crate::i18n::proxy_conflict(msg))
    });
    let hero_color = if persistent_error.is_some() {
        danger_color()
    } else if running {
        mint()
    } else {
        muted()
    };
    let state = view()
        .flex_1()
        .min_w(px(180.))
        .gap(px(8.))
        .child(
            view().flex_row().gap_2().items_center().child(
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(6.))
                    .px(px(10.))
                    .py(px(4.))
                    .rounded(px(PILL_RADIUS))
                    .bg(with_alpha(hero_color, 26))
                    .child(status_dot(hero_color, 7.).when(busy_dot(&s), |d| d.animate_pulse()))
                    .child(
                        text(phase)
                            .text_size(px(TEXT_CAPTION))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(hero_color),
                    ),
            ),
        )
        .child({
            let started_at = s.started_at;
            text(move || {
                let _ = inputs.home_tick.get();
                if running && started_at != 0 {
                    let time = crate::subscriptions::now().saturating_sub(started_at);
                    format!("{:02}:{:02}:{:02}", time / 3600, time / 60 % 60, time % 60)
                } else {
                    "00:00:00".to_owned()
                }
            })
            .number_of_lines(1)
            .text_size(px(35.))
            .font_weight(FontWeight::BOLD)
            .text_color(if running { ink() } else { muted() })
        })
        .child(
            text(if running && !dashboard.subscription {
                format!("{hint} · {}", s.yaml)
            } else {
                hint
            })
            .text_size(px(12.))
            .text_color(muted())
            .number_of_lines(1),
        );
    let power_busy = s.phase == Phase::Starting;
    let power_enabled = if running { !power_busy } else { can_start(&s) };
    let hero_row = view()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_3()
        .child(state)
        .when(inputs.home_map_fits.get() && running, |v| {
            v.when_some(
                session::groups().and_then(|snap| {
                    let (_, name) = dashboard::exit_node(&snap, s.mode)?;
                    let region = regions::node_region(
                        &name,
                        snap.nodes.get(&name).map(|n| n.kind.as_str()),
                    )?;
                    region_map::region_map_view(&region)
                }),
                |v, map| v.child(map),
            )
        })
        .when(empty && s.phase == Phase::Idle, |v| {
            v.child(task_action(
                t().common.import_subscription,
                true,
                s.library.busy,
                true,
                move || navigate(page, Page::Files),
            ))
        })
        .when(!empty, |v| {
            v.child(power_toggle_action(
                running,
                power_busy,
                power_enabled,
                move || {
                    session::send(Message::Run(if running {
                        Action::Stop
                    } else {
                        Action::Start
                    }))
                },
            ))
        });
    let mut switches = view().flex_row().flex_wrap().items_center().gap_3();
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
        let detail = detail.unwrap_or(match (key, active) {
            ("system", true) => t().home.system_on,
            ("system", false) => t().home.system_off,
            (_, true) => t().home.tun_on,
            (_, false) => t().home.tun_off,
        });
        let tip = (cfg!(target_os = "macos") && !s.network.system() && !s.network.tun())
            .then_some(t().home.note.mac_hint);
        let press = move || {
            if let Some(msg) = commands::command(key, &session::status()) {
                session::send(msg);
            }
        };
        let style = dashboard.proxy_switch_style;
        let toggle = proxy_switch(
            style, id, icon, label, detail, note, active, enabled, tip, press,
        );
        switches = switches.child(toggle);
    }
    let hero = view()
        .flex_1()
        .justify_center()
        .gap(px(18.))
        .child(hero_row)
        .child(switches);
    let show_proxy_warn = warning.is_some()
        || s.system_proxy.as_ref().is_some_and(|p| {
            matches!(
                p.owner,
                crate::network::ProxyOwner::External | crate::network::ProxyOwner::Unknown
            ) || (s.network.system() && p.owner == crate::network::ProxyOwner::None)
        });
    let status = view()
        .flex_1()
        .gap_3()
        .child(hero)
        .when_some(persistent_error.map(str::to_owned), |v, e| {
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
        })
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
