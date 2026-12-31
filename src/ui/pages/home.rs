use super::*;

fn sleeping_cat_svg(is_dark: bool) -> String {
    let (pen, wire, cat, shade, line) = if is_dark {
        ("#9bb0cb", "#738aa9", "#303f54", "#3c506b", "#393e46")
    } else {
        ("#6783a6", "#849cba", "#f7faff", "#dce6f3", "#e3e6eb")
    };
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 244 106" fill="none" stroke="{pen}" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
<ellipse cx="145" cy="87" rx="85" ry="4" fill="{shade}" stroke="none"/>
<path d="M232 85H101M86 85H20" stroke="{line}" stroke-width="1.2"/>
<path d="M136 77C139 35 173 26 197 43C213 54 217 78 198 82H135Z" fill="{cat}"/>
<path d="M194 68C218 74 222 52 215 43C209 35 219 28 225 36C241 57 228 85 195 85H151Q140 84 143 76C146 68 174 69 194 68Z" fill="{shade}"/>
<path d="M220 56l10-1m-14 9 10 4m-20 0 6 10" stroke="{wire}" stroke-width="3"/>
<path d="M105 57Q102 42 108 28Q110 24 114 27L130 39Q142 36 153 39L169 27Q173 25 174 30Q179 44 176 56C194 78 166 85 142 85C112 85 90 77 105 57Z" fill="{cat}"/>
<path d="M111 43l1-9 8 7m42 0 8-7 1 9" fill="{shade}" stroke="none"/>
<path d="M119 61q4 5 9 0m23 0q4 5 9 0" stroke-width="2.6"/>
<path d="M137 67h5l-2.5 2.4Z" fill="{pen}"/>
<path d="M110 66l-12-2m12 6-10 2m69-6 12-2m-12 6 10 2" stroke-width="1.3"/>
<path d="M126 85H97C89 85 91 75 100 75h15m41 10h-11c-11 0-9-10 1-10h9" fill="{cat}"/>
<path d="M100 81l-1 3m6-3-1 3m41-3-1 3m6-3-1 3" stroke-width="1.25"/>
<path d="M98 84H56C27 84 29 59 44 61C57 63 51 81 32 81H17" stroke="{wire}" stroke-width="2.5"/>
<g transform="translate(20 76) rotate(-12)"><rect x="-12" y="0" width="13" height="9" rx="2" fill="{pen}" stroke="none"/><path d="M-13 2h-4m4 5h-4" stroke="{wire}"/></g>
<path d="M81 45h6l-6 7h6m-17-23h8l-8 9h8" stroke="{wire}" stroke-width="1.6"/>
</svg>"##
    )
}

fn empty_subscription_jump_card(
    page: Signal<Page>,
    s: &clashlite::service::Status,
    show_proxy_warn: bool,
) -> AnyElement {
    let jump_bg = tone(0x242e3e, 0xedf2f9);
    let jump_hover = tone(0x2a364a, 0xe4edf8);
    let jump_card = button()
        .test_id("home-import-jump")
        .accessibility_label(t().common.import_subscription)
        .w_full()
        .h(px(112.))
        .px(px(24.))
        .rounded(px(CARD_RADIUS))
        .bg(jump_bg)
        .group()
        .cursor_pointer()
        .transition()
        .duration(MOTION_FAST)
        .hover(move |s| s.bg(jump_hover))
        .active(|s| s.opacity(PRESSED_OPACITY))
        .on_press(move || navigate(page, Page::Files))
        .flex_row()
        .items_center()
        .justify_between()
        .gap_4()
        .child(
            view()
                .flex_1()
                .min_w(px(0.))
                .gap(px(12.))
                .child(
                    text(t().groups.empty_title)
                        .text_size(px(TEXT_TITLE))
                        .font_weight(crate::ui::components::weight_semibold())
                        .text_color(ink()),
                )
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(6.))
                        .child(
                            text(t().common.import_subscription)
                                .text_size(px(TEXT_BODY))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(accent()),
                        )
                        .child(
                            view()
                                .transition_transform()
                                .duration(MOTION_FAST)
                                .group_hover(|s| s.translate_x(px(4.)))
                                .child(symbol(ARROW_RIGHT, 15., accent())),
                        ),
                ),
        )
        .child(dynamic(move || {
            let is_dark = dark();
            svg(nsh_core::element::ImageSrc::svg_markup(&sleeping_cat_svg(
                is_dark,
            )))
            .w(px(178.))
            .h(px(78.))
        }));
    let proxy_footer = show_proxy_warn.then(|| {
        use clashlite::network::ProxyOwner;
        let (label, endpoint) = match s.system_proxy.as_ref() {
            None => (t().system_proxy.unknown, String::new()),
            Some(proxy) => {
                let label = match proxy.owner {
                    ProxyOwner::External => t().system_proxy.external_app,
                    ProxyOwner::Unknown => t().system_proxy.owner_unknown,
                    ProxyOwner::None => t().system_proxy.inactive,
                    ProxyOwner::Ours => t().system_proxy.managed,
                };
                let endpoint = proxy.endpoints.join(t().common.list_separator);
                (label, endpoint)
            }
        };
        view()
            .flex_row()
            .items_center()
            .gap_2()
            .px(px(6.))
            .h(px(36.))
            .child(status_dot(warn_color(), 7.))
            .child(text(label).text_size(px(TEXT_CAPTION)).text_color(muted()))
            .child(view().flex_1())
            .when(!endpoint.is_empty(), |v| {
                v.child(
                    text(endpoint)
                        .text_size(px(TEXT_CAPTION))
                        .text_color(muted()),
                )
            })
    });
    view()
        .test_id("home-service")
        .gap_2()
        .child(jump_card)
        .when_some(proxy_footer, |v, footer| v.child(footer))
        .when(s.recovery, |v| {
            v.child(
                text(t().home.note.recovery)
                    .number_of_lines(2)
                    .text_color(warn_color())
                    .text_size(px(TEXT_CAPTION)),
            )
        })
        .into_element()
}

fn copy_port(inputs: Inputs, port: u16) {
    let text = port.to_string();
    let owner = inputs.owner;
    run_task(owner, async move {
        let result = nsh_core::element::set_clipboard_text(text).await;
        if matches!(result, nsh_core::element::ClipboardWrite::Failed) {
            inputs.notify_error(t().files.copy_failed);
        } else {
            inputs.feedback.mark_copied("home-port");
            inputs.notify_info(&t().home.port_copied(port));
        }
    });
}

fn delay_control(
    node_name: String,
    delay: Option<u64>,
    node_testing: bool,
    can_test: bool,
) -> AnyElement {
    let hover = hover_fill();
    let h = &t().home;
    let enabled = can_test && !node_testing;
    let (icon_el, label_text, label_color, show_retest) = if node_testing {
        (
            svg(nsh_core::element::ImageSrc::svg_markup(LOADER))
                .w(px(14.))
                .h(px(14.))
                .text_color(muted())
                .animate_spin()
                .into_element(),
            h.testing_delay.to_owned(),
            muted(),
            false,
        )
    } else if let Some(ms) = delay.filter(|&ms| ms > 0) {
        let color = pages::latency(ms);
        (
            symbol(ZAP, 14., color).into_element(),
            format!("{ms} ms"),
            color,
            true,
        )
    } else if delay == Some(0) {
        (
            symbol(ZAP, 14., warn_color()).into_element(),
            h.delay_failed.to_owned(),
            warn_color(),
            true,
        )
    } else {
        (
            symbol(ZAP, 14., muted()).into_element(),
            h.click_test_delay.to_owned(),
            muted(),
            false,
        )
    };
    let tip = if node_testing {
        h.testing_delay
    } else if delay.is_some() {
        h.retest_delay
    } else {
        h.click_test_delay
    };
    button()
        .test_id("home-delay-test")
        .accessibility_label(tip)
        .tooltip(icon_tooltip(tip))
        .disabled(!enabled)
        .h(px(28.))
        .px(px(6.))
        .ml(px(-6.))
        .rounded(px(CONTROL_RADIUS))
        .flex_row()
        .items_center()
        .gap(px(6.))
        .when(enabled, move |b| {
            b.cursor_pointer()
                .transition()
                .duration(MOTION_FAST)
                .hover(move |s| s.bg(hover))
                .active(|s| s.opacity(PRESSED_OPACITY))
        })
        .when(!enabled && !node_testing, |b| b.opacity(DISABLED_OPACITY))
        .on_press(move || {
            session::send(Message::Proxy(clashlite::proxy::Request::NodeDelay(
                node_name.clone(),
            )))
        })
        .child(icon_el)
        .child(
            text(label_text)
                .number_of_lines(1)
                .text_size(px(TEXT_SMALL))
                .font_weight(FontWeight::MEDIUM)
                .text_color(label_color),
        )
        .when(show_retest, |b| b.child(symbol(REFRESH, 13., muted())))
        .into_element()
}

fn port_control(inputs: Inputs, port: Option<u16>) -> AnyElement {
    let h = &t().home;
    match port {
        Some(p) => {
            let hover = hover_fill();
            button()
                .test_id("home-port-copy")
                .accessibility_label(h.copy_port)
                .tooltip(icon_tooltip(h.copy_port))
                .h(px(28.))
                .px(px(6.))
                .rounded(px(CONTROL_RADIUS))
                .flex_row()
                .items_center()
                .gap(px(6.))
                .cursor_pointer()
                .transition()
                .duration(MOTION_FAST)
                .hover(move |s| s.bg(hover))
                .active(|s| s.opacity(PRESSED_OPACITY))
                .on_press(move || copy_port(inputs, p))
                .child(
                    text(format!("{} {p}", h.proxy_port))
                        .number_of_lines(1)
                        .text_size(px(TEXT_SMALL))
                        .text_color(muted()),
                )
                .child(dynamic(move || {
                    feedback::copy_glyph(COPY, 14., muted(), inputs.feedback.is_copied("home-port"))
                }))
                .into_element()
        }
        None => view()
            .test_id("home-port-empty")
            .h(px(28.))
            .flex_row()
            .items_center()
            .child(
                text(format!("{} —", h.proxy_port))
                    .number_of_lines(1)
                    .text_size(px(TEXT_SMALL))
                    .text_color(muted()),
            )
            .into_element(),
    }
}

pub(in crate::ui) fn home(page: Signal<Page>, inputs: Inputs) -> impl IntoElement {
    let s = session::status();
    let dashboard = inputs.dashboard.get().unwrap_or(s.prefs.dashboard);
    let running = s.phase == Phase::Running;
    let proxy_active = running && s.network.active();
    let warning = commands::takeover_warning(&s);
    let empty = s.yaml.is_empty();
    let show_proxy_warn = warning.is_some()
        || s.system_proxy.as_ref().is_some_and(|p| {
            matches!(
                p.owner,
                clashlite::network::ProxyOwner::External | clashlite::network::ProxyOwner::Unknown
            ) || (s.network.system() && p.owner == clashlite::network::ProxyOwner::None)
        });
    if empty && s.phase == Phase::Idle && !s.library.busy {
        let status = empty_subscription_jump_card(page, &s, show_proxy_warn);
        return dashboard::layout(page, inputs, &s, dashboard, status);
    }
    let phase = match s.phase {
        Phase::Running if proxy_active => t().home.service,
        Phase::Running => t().home.ready,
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
    } else if proxy_active {
        mint()
    } else {
        muted()
    };
    let active_node = running.then(session::groups).flatten().and_then(|snap| {
        dashboard::exit_node(&snap, s.mode).map(|(_, name)| {
            let node = snap.nodes.get(&name);
            let kind = node.map(|n| n.kind.as_str());
            let flag = regions::node_flag(&name, kind);
            let delay = node.and_then(|n| n.delay);
            (name, flag, delay)
        })
    });
    let map_widget = if proxy_active || active_node.is_some() {
        dashboard::exit_map(inputs, &s)
    } else {
        region_map::world_view()
    };
    let state = view()
        .flex_1()
        .min_w(px(180.))
        .gap(px(6.))
        .child(
            view()
                .flex_row()
                .gap_2()
                .items_center()
                .child(
                    status_dot(hero_color, 8.)
                        .when(busy_dot(&s) && !reduce_motion(), |d| d.animate_pulse()),
                )
                .child(
                    text(phase)
                        .text_size(px(TEXT_SMALL))
                        .font_weight(crate::ui::components::weight_semibold())
                        .text_color(ink()),
                )
                .when(proxy_active && s.proxy_started_at != 0, |v| {
                    let started_at = s.proxy_started_at;
                    v.child(
                        text(move || {
                            let _ = inputs.home_tick.get();
                            let time = clashlite::subscriptions::now().saturating_sub(started_at);
                            format!("{:02}:{:02}:{:02}", time / 3600, time / 60 % 60, time % 60)
                        })
                        .text_size(px(TEXT_SMALL))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(muted()),
                    )
                }),
        )
        .when(active_node.is_none(), |v| {
            let hint_text = if running && (s.http_port.is_some() || s.endpoint.is_empty()) {
                s.mode.label().to_owned()
            } else {
                hint
            };
            v.child(subtle(hint_text))
                .when(running, |v| v.child(port_control(inputs, s.http_port)))
        })
        .when_some(active_node, |v, (node_name, flag, delay)| {
            let display = regions::without_flag(&node_name).to_owned();
            let node_testing = s.delay_node.as_deref() == Some(node_name.as_str());
            let can_test = running && !s.testing();
            let show_sep = inputs.home_two_col.get();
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
                            .text_size(px(TEXT_PAGE))
                            .font_weight(crate::ui::components::weight_bold())
                            .text_color(ink()),
                    )
                    .child(chevron(true)),
            )
            .child(
                view()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.))
                    .child(delay_control(node_name, delay, node_testing, can_test))
                    .when(show_sep, |v| {
                        v.child(view().w(px(1.)).h(px(12.)).bg(edge()))
                    })
                    .child(port_control(inputs, s.http_port)),
            )
        });
    let hero_row = view()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_3()
        .child(state)
        .child(map_widget)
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
        if key == "system" && cfg!(target_os = "android") {
            continue;
        }
        if key == "tun" && !clashlite::network::tun_supported() {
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
        switches = switches.child(
            view()
                .relative()
                .child(dynamic(move || {
                    let err = inputs.feedback.is_switch_error(key);
                    view().when(err, |v| {
                        v.absolute()
                            .top(px(-2.))
                            .bottom(px(-2.))
                            .left(px(-2.))
                            .right(px(-2.))
                            .rounded(px(CONTROL_RADIUS + 2.))
                            .bg(feedback::error_ring_halo())
                            .pointer_events(PointerEvents::None)
                    })
                }))
                .child(proxy_switch(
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
                        #[cfg(target_os = "android")]
                        if key == "tun" {
                            toggle_android_vpn(inputs);
                            return;
                        }
                        if let Some(msg) = commands::command(key, &session::status()) {
                            session::send(msg);
                        }
                    },
                )),
        );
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
    let status = view()
        .gap_3()
        .child(hero)
        .when(s.restart_exhausted, |v| {
            v.child(
                view()
                    .relative()
                    .flex_row()
                    .child(dynamic(move || {
                        let ring = feedback::control_ring_color(
                            false,
                            inputs.feedback.is_emphasized("home-retry"),
                        );
                        view().when(inputs.feedback.is_emphasized("home-retry"), |r| {
                            r.absolute()
                                .top(px(-2.))
                                .bottom(px(-2.))
                                .left(px(-2.))
                                .right(px(-2.))
                                .rounded(px(CONTROL_RADIUS + 2.))
                                .bg(ring)
                                .pointer_events(PointerEvents::None)
                        })
                    }))
                    .child(action(t().home.retry_now, can_start(&s), || {
                        session::send(Message::Run(Action::Start))
                    })),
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

#[cfg(target_os = "android")]
pub(in crate::ui) fn toggle_android_vpn(inputs: Inputs) {
    let status = session::status();
    if status.network.tun() {
        if let Some(msg) = commands::command("tun", &status) {
            session::send(msg);
        }
        return;
    }
    run_task(inputs.owner, async move {
        if let Err(err) = ensure_android_vpn_consent().await {
            inputs.notify_error(&err);
            return;
        }
        let status = session::status();
        if !status.network.tun()
            && let Some(msg) = commands::command("tun", &status)
        {
            session::send(msg);
        }
    });
}

#[cfg(target_os = "android")]
async fn ensure_android_vpn_consent() -> Result<(), String> {
    // Request notification permission on Android 13+ on a best-effort basis so
    // the foreground VPN notification can display speed and the Disconnect button.
    let _ = nsh::permissions::request(&["android.permission.POST_NOTIFICATIONS"]).await;
    if clashlite::platform::android::vpn_prepared() {
        return Ok(());
    }
    let generation = clashlite::network::android::begin_vpn_permission();
    if clashlite::platform::android::request_vpn_permission(generation).is_err() {
        clashlite::network::android::on_vpn_permission_result(generation, false);
        return Err(t().home.vpn_prompt_failed.to_owned());
    }
    let (tx, rx) = async_channel::bounded(1);
    std::thread::spawn(move || {
        let res = clashlite::network::android::wait_vpn_permission(
            generation,
            std::time::Duration::from_secs(60),
        );
        let _ = tx.send_blocking(res);
    });
    rx.recv()
        .await
        .map_err(|e| e.to_string())?
        .map_err(|reason| {
            let h = &t().home;
            match reason.as_str() {
                "VPN permission denied" => h.vpn_denied,
                "VPN service start timed out" => h.vpn_permission_timeout,
                _ => h.vpn_prompt_failed,
            }
            .to_owned()
        })
}
fn system_proxy_detail(proxy: &clashlite::network::SystemProxy) -> String {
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
    proxy: Option<&clashlite::network::SystemProxy>,
    takeover_on: bool,
) -> impl IntoElement {
    use clashlite::network::ProxyOwner;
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
                        .font_weight(FontWeight::MEDIUM)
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

#[cfg(test)]
mod tests {
    use super::sleeping_cat_svg;

    #[test]
    fn sleeping_cat_illustration_renders_in_light_and_dark() {
        for is_dark in [false, true] {
            let markup = sleeping_cat_svg(is_dark);
            let drawing = nsh_core::svg::drawing(&markup).expect("NSH must support SVG");
            assert!(!drawing.ops.is_empty());
            let pixels = nsh_core::svg::rasterize(markup.as_bytes(), 128).unwrap();
            assert!(
                pixels
                    .pixels
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .any(|pixel| pixel[3] > 0)
            );
        }
    }
}
