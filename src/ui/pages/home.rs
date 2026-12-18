use super::*;
pub(in crate::ui) fn home(page: Signal<Page>, inputs: Inputs) -> impl IntoElement {
    let width = inputs.layout.get();
    let s = session::status();
    let running = s.phase == Phase::Running;
    let warning = commands::takeover_warning(&s);
    let empty = s.yaml.is_empty();
    let phase = match s.phase {
        Phase::Running => t().home.running,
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
    let hero = view()
        .flex_row()
        .gap_3()
        .items_center()
        .child(
            view()
                .flex_1()
                .gap_1()
                .child(
                    view()
                        .flex_row()
                        .gap_2()
                        .items_center()
                        .child(status_dot(hero_color, 8.).when(busy_dot(&s), |d| d.animate_pulse()))
                        .child(subtle(t().home.service))
                        .when(running && s.started_at != 0, |v| {
                            let t = crate::subscriptions::now().saturating_sub(s.started_at);
                            v.child(subtle(format!(
                                "·  {:02}:{:02}:{:02}",
                                t / 3600,
                                t / 60 % 60,
                                t % 60
                            )))
                        }),
                )
                .child(
                    text(phase)
                        .text_size(px(TEXT_DISPLAY))
                        .font_weight(FontWeight::BOLD),
                )
                .child(
                    view()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(subtle(hint))
                        .when_some(running.then_some(s.http_port).flatten(), |v, port| {
                            v.child(compact(t().home.copy_env, true, move || {
                                let line = commands::proxy_env(port, cfg!(windows));
                                run_task(inputs.owner, async move {
                                    let result = nsh_core::element::set_clipboard_text(line).await;
                                    inputs.notify(
                                        if matches!(
                                            result,
                                            nsh_core::element::ClipboardWrite::Failed
                                        ) {
                                            t().files.copy_failed
                                        } else {
                                            t().home.env_copied
                                        },
                                    );
                                });
                            }))
                        }),
                ),
        )
        .when(width >= 690, |v| {
            v.child(
                svg(nsh_core::element::ImageSrc::svg_markup(HORIZON))
                    .w(px(156.))
                    .h(px(84.)),
            )
        })
        .child(
            (if running {
                danger_action(t().common.stop, true, || {
                    session::send(Message::Run(Action::Stop))
                })
            } else if empty && s.phase == Phase::Idle {
                task_action(
                    t().common.import_subscription,
                    true,
                    s.library.busy,
                    true,
                    move || navigate(page, Page::Files),
                )
            } else {
                task_action(
                    t().common.start,
                    can_start(&s),
                    s.phase == Phase::Starting,
                    true,
                    || session::send(Message::Run(Action::Start)),
                )
            })
            .min_w(px(80.)),
        );
    // Mode and takeover switches share one row so the service controls read as a single strip.
    // The switches wrap together, so a narrow window never strands one beside the mode bar.
    let mut switches = view()
        .flex_row()
        .flex_wrap()
        .gap_3()
        .flex_1()
        .min_w(px(400.));
    let controls = view().flex_row().flex_wrap().items_center().gap_3().child(
        view()
            .flex_row()
            .items_center()
            .gap_3()
            .child(subtle(t().mode.title))
            .child(mode_bar(s.mode, running)),
    );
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
                t().home.waiting_auth
            } else if key == "system" && cfg!(target_os = "macos") {
                if active {
                    warning.unwrap_or(t().home.takeover_active)
                } else {
                    t().home.takeover_off
                }
            } else if active {
                t().common.on
            } else {
                t().common.off
            };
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
    let status = view()
        .gap_4()
        .child(hero)
        .when_some(
            s.error.clone().or_else(|| s.network_error.clone()),
            |v, e| {
                v.child(
                    view()
                        .px_3()
                        .py_2()
                        .rounded(px(CONTROL_RADIUS))
                        .bg(rgba((danger_color() << 8) | 22))
                        .child(
                            text(e)
                                .text_size(px(TEXT_SMALL))
                                .text_color(rgb(danger_color())),
                        ),
                )
            },
        )
        .child(divider())
        .child(controls.child(switches))
        .when(
            s.system_proxy.is_some() || (cfg!(target_os = "macos") && s.network.system()),
            |v| {
                v.child(system_proxy_status(
                    s.system_proxy.as_ref(),
                    s.network.system(),
                ))
            },
        )
        .child(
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
            .text_color(rgb(muted()))
            .text_size(px(TEXT_CAPTION)),
        );
    dashboard::layout(page, inputs, &s, status.into_element())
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
        .bg(rgb(if warn { warn_soft() } else { control() }))
        .border_1()
        .border_color(rgb(if warn { warn_edge() } else { edge() }))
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
                        .text_color(rgb(if warn { warn_color() } else { ink() })),
                )
                .child(
                    text(detail)
                        .text_size(px(TEXT_CAPTION))
                        .text_color(rgb(muted()))
                        .number_of_lines(2),
                ),
        )
}
