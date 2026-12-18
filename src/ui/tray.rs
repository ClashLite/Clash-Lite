use super::*;
pub(super) fn menu(
    open: Signal<bool>,
    page: Signal<Page>,
    show_panel: impl Fn() + Copy + 'static,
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
    // NSH keeps the menu on secondary click (also Control-click on macOS).
    let item = if cfg!(target_os = "macos") {
        tray().icon(nsh_core::element::ImageSrc::svg_markup(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" width="24" height="24"><path d="M11 2 2 16l3 3 6-7zm2 0v10l6 7 3-3zM5 20h14v2H5z"/></svg>"#
        ))
    } else {
        tray().icon(icons::tray_image(&status))
    };
    item.on_click(move |_| show_panel()).menu([
        MenuItem::new(t().tray.dashboard).on_select(move || show(Page::Home)),
        MenuItem::separator(),
        MenuItem::new(label).disabled(true),
        MenuItem::new(if needs_profile {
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
        }),
        MenuItem::new(t().common.stop)
            .disabled(!running)
            .on_select(|| session::send(Message::Run(Action::Stop))),
        MenuItem::separator(),
        MenuItem::submenu(
            if running {
                t().tray.mode(status.mode.label())
            } else {
                t().mode.title.into()
            },
            crate::proxy::ProxyMode::ALL.map(|mode| {
                MenuItem::new(mode.label())
                    .checked(running && status.mode == mode)
                    .disabled(!running)
                    .on_select(move || {
                        session::send(Message::Proxy(crate::proxy::Request::Mode(mode)))
                    })
            }),
        ),
        profile_menu(&status, move || show(Page::Files)),
        node_menu(&status, move || show(Page::Proxy)),
        MenuItem::separator(),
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
        MenuItem::separator(),
        MenuItem::new(t().tray.lite)
            .checked(!open.get_untracked())
            .on_select(move || {
                if open.get_untracked() {
                    open.set(false);
                } else {
                    show_panel();
                }
            }),
        MenuItem::submenu(
            t().tray.open_folder,
            [
                MenuItem::new(t().tray.data_folder).on_select(|| reveal("data")),
                MenuItem::new(t().tray.profiles_folder).on_select(|| reveal("profiles")),
                MenuItem::new(t().tray.app_folder).on_select(|| reveal("bin")),
            ],
        ),
        MenuItem::submenu(
            t().tray.more,
            [
                MenuItem::new(t().pages.links).on_select(move || show(Page::Links)),
                MenuItem::new(t().pages.logs).on_select(move || show(Page::Logs)),
                MenuItem::new(t().pages.settings).on_select(move || show(Page::Settings)),
            ],
        ),
        MenuItem::separator(),
        MenuItem::new(t().tray.quit).on_select(|| session::send(Message::Quit)),
    ])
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
    let mut items = vec![MenuItem::new(t().tray.manage_proxies).on_select(manage)];
    if status.phase == Phase::Running
        && let Some(snapshot) = session::groups()
    {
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
    MenuItem::submenu(t().pages.proxy, items)
}
