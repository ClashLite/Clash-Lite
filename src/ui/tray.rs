use super::*;
pub(super) fn menu(
    open: Signal<bool>,
    page: Signal<Page>,
    show_panel: impl Fn() + Copy + 'static,
    inputs: Inputs,
) -> nsh_core::element::desktop::Tray {
    let status = session::status();
    let label = commands::tray_label(&status);
    let running = status.phase == Phase::Running;
    let show = move |id: Page| {
        page.set(id);
        show_panel();
    };
    let needs_profile = status.phase == Phase::Idle && status.yaml.is_empty();
    let toggle = move |key: &str| {
        let s = session::status();
        if s.phase == Phase::Idle && s.yaml.is_empty() {
            show(Page::Files);
            return;
        }
        if s.phase == Phase::Idle {
            show(Page::Home);
        }
        if let Some(msg) = commands::command(key, &s) {
            session::send(msg);
        }
    };
    let item = tray().icon(icons::tray_image(&status));
    let start = MenuItem::new(if needs_profile {
        t().common.import_subscription
    } else {
        t().common.start
    })
    .disabled(!needs_profile && !can_start(&status))
    .on_select(move || {
        if needs_profile {
            show(Page::Files)
        } else {
            session::send(Message::Run(Action::Start))
        }
    });
    let stop = MenuItem::new(t().common.stop)
        .disabled(!running)
        .on_select(|| session::send(Message::Run(Action::Stop)));
    let routing = MenuItem::submenu(
        if running && cfg!(target_os = "macos") {
            t().tray.routing(status.mode.label())
        } else if running {
            t().tray.mode(status.mode.label())
        } else {
            t().mode.title.into()
        },
        crate::proxy::ProxyMode::ALL.map(|mode| {
            MenuItem::new(mode.label())
                .checked(running && status.mode == mode)
                .disabled(!running)
                .on_select(move || session::send(Message::Proxy(crate::proxy::Request::Mode(mode))))
        }),
    );
    let [system, tun] = [
        MenuItem::new(if needs_profile {
            t().tray.system_needs_profile
        } else if cfg!(target_os = "macos") {
            t().tray.system_takeover
        } else {
            t().common.system_proxy
        })
        .checked(status.network.system())
        .disabled(
            !needs_profile && !commands::can_toggle(&status, "system", status.network.system()),
        )
        .on_select(move || toggle("system")),
        MenuItem::new(if needs_profile {
            t().tray.tun_needs_profile
        } else {
            t().common.tun_mode
        })
        .checked(status.network.tun())
        .disabled(!needs_profile && !commands::can_toggle(&status, "tun", status.network.tun()))
        .on_select(move || toggle("tun")),
    ];
    let lite = MenuItem::new(t().tray.lite)
        .checked(!open.get_untracked())
        .on_select(move || {
            if open.get_untracked() {
                open.set(false);
            } else {
                show_panel();
            }
        });
    let folders = MenuItem::submenu(
        t().tray.open_folder,
        [
            MenuItem::new(t().tray.data_folder).on_select(|| reveal("data")),
            MenuItem::new(t().tray.profiles_folder).on_select(|| reveal("profiles")),
            MenuItem::new(t().tray.app_folder).on_select(|| reveal("bin")),
        ],
    );
    let extra = [
        MenuItem::new(t().pages.links).on_select(move || show(Page::Links)),
        MenuItem::new(t().pages.logs).on_select(move || show(Page::Logs)),
        MenuItem::new(t().pages.settings).on_select(move || show(Page::Settings)),
    ];
    let profiles = profile_menu(&status, move || show(Page::Files));
    let nodes = node_menu(&status, move || show(Page::Proxy));
    if !cfg!(target_os = "macos") {
        return item.on_click(move |_| show_panel()).menu([
            MenuItem::new(t().tray.dashboard).on_select(move || show(Page::Home)),
            MenuItem::separator(),
            MenuItem::new(label).disabled(true),
            start,
            stop,
            MenuItem::separator(),
            routing,
            profiles,
            nodes,
            MenuItem::separator(),
            system,
            tun,
            MenuItem::separator(),
            lite,
            folders,
            MenuItem::submenu(t().tray.more, extra),
            MenuItem::separator(),
            MenuItem::new(t().tray.quit).on_select(|| session::send(Message::Quit)),
        ]);
    }
    // With no primary click handler AppKit opens the native menu on either click.
    let tr = &t().tray;
    let speed = session::TRAY_SPEED.load(std::sync::atomic::Ordering::Relaxed);
    let mut items = vec![
        MenuItem::new(tr.open_app).on_select(show_panel),
        MenuItem::new(label).disabled(true),
        if running { stop } else { start },
        MenuItem::separator(),
        system,
        tun,
        MenuItem::separator(),
        routing,
        nodes,
        MenuItem::new(tr.connectivity)
            .disabled(!running || status.http_port.is_none())
            .on_select(move || {
                inputs.test_view.set(0);
                show(Page::Test);
                inputs.checks.run_all();
            }),
        MenuItem::separator(),
        MenuItem::new(tr.show_speed).checked(speed).on_select(|| {
            session::TRAY_SPEED.fetch_xor(true, std::sync::atomic::Ordering::Relaxed);
            session::poke();
        }),
    ];
    let mut item = item;
    if speed && running {
        let (down, up) = status.rate.map_or((0, 0), |r| (r.down, r.up));
        let down = format!("↓ {}", dashboard::rate(down));
        let up = format!("↑ {}", dashboard::rate(up));
        item = item.title([nsh_core::desktop::TrayTitleRun::new(format!(
            "{down}  {up}"
        ))]);
        items.extend([
            MenuItem::new(down).disabled(true),
            MenuItem::new(up).disabled(true),
        ]);
    }
    items.extend([
        MenuItem::submenu(tr.more, [profiles, lite, folders].into_iter().chain(extra)),
        MenuItem::separator(),
        MenuItem::new(tr.quit_app).on_select(|| session::send(Message::Quit)),
    ]);
    item.menu(items)
}

fn profile_menu(status: &crate::service::Status, manage: impl Fn() + 'static) -> MenuItem {
    let mut items = vec![MenuItem::new(t().tray.manage_subscriptions).on_select(manage)];
    for card in status.library.cards.iter().take(40) {
        let id = format!("sub:{}", card.id);
        items.push(
            MenuItem::new(card.name.clone())
                .checked(card.active)
                .disabled(status.library.busy || card.active)
                .on_select(move || {
                    if let Some(msg) = commands::command(&id, &session::status()) {
                        session::send(msg);
                    }
                }),
        );
    }
    MenuItem::submenu(t().pages.files, items)
}

fn node_menu(status: &crate::service::Status, manage: impl Fn() + 'static) -> MenuItem {
    let mut label = t().pages.proxy.to_owned();
    let mut items = vec![MenuItem::new(t().tray.manage_proxies).on_select(manage)];
    if status.phase == Phase::Running
        && let Some(snapshot) = session::groups()
    {
        if cfg!(target_os = "macos")
            && status.mode != crate::proxy::ProxyMode::Direct
            && let Some((_, name)) = dashboard::exit_node(&snapshot, status.mode)
        {
            let mut short: String = name.chars().take(28).collect();
            if short.len() < name.len() {
                short.push('…');
            }
            label = t().tray.server(short);
        }
        for group in snapshot
            .groups
            .iter()
            .filter(|g| g.selectable() && g.shown(snapshot.mode))
            .take(12)
        {
            let mut nodes = Vec::new();
            for node in group.members.iter().take(32) {
                let id = serde_json::to_string(&(&group.name, node)).unwrap_or_default();
                let title = if node == &group.now {
                    format!("✓ {node}")
                } else {
                    node.clone()
                };
                nodes.push(MenuItem::new(title).on_select(move || {
                    if let Some(msg) = commands::command(&id, &session::status()) {
                        session::send(msg);
                    }
                }));
            }
            items.push(MenuItem::submenu(group.name.clone(), nodes));
        }
    }
    MenuItem::submenu(label, items)
}

#[cfg(target_os = "macos")]
#[test]
fn tray_toggles_preserve_the_other_takeover() {
    use crate::network::Mode::*;
    let mut status = crate::service::Status {
        phase: Phase::Running,
        ..Default::default()
    };
    for (from, key, to) in [
        (Local, "system", System),
        (System, "tun", Both),
        (Both, "system", Tun),
        (Tun, "system", Both),
        (Both, "tun", System),
        (System, "system", Local),
    ] {
        status.network = from;
        let Some(Message::Network(next)) = commands::command(key, &status) else {
            panic!("missing toggle")
        };
        assert_eq!(next, to);
    }
}
