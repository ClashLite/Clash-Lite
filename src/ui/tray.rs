use super::*;

fn folder_label() -> String {
    let label = t().tray.open_folder;
    if cfg!(windows) {
        // Win32 sizes the popup to its longest row. Reserve the running mode
        // submenu's width on a static submenu with the same arrow gutter.
        let reserve = if crate::i18n::current_tag() == "zh-CN" {
            4
        } else {
            7
        };
        return format!("{label}{}", "\u{3000}".repeat(reserve));
    }
    label.into()
}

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
    let item = tray().icon(icons::TrayIcon::for_status(&status).image());
    let service = if running {
        MenuItem::new(t().common.stop).on_select(|| session::send(Message::Run(Action::Stop)))
    } else if needs_profile {
        MenuItem::new(t().common.import_subscription).on_select(move || show(Page::Files))
    } else {
        MenuItem::new(t().common.start)
            .disabled(!can_start(&status))
            .on_select(|| session::send(Message::Run(Action::Start)))
    };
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
        folder_label(),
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
            service,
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
        service,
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
    #[cfg(target_os = "macos")]
    sync_speed(&status, true);
    items.extend([
        MenuItem::submenu(tr.more, [profiles, lite, folders].into_iter().chain(extra)),
        MenuItem::separator(),
        MenuItem::new(tr.quit_app).on_select(|| session::send(Message::Quit)),
    ]);
    item.menu(items)
}

#[cfg(target_os = "macos")]
pub(super) fn agent_menu() -> nsh_core::element::desktop::Tray {
    use std::sync::atomic::Ordering;

    let status = session::status();
    let label = commands::tray_label(&status);
    let running = status.phase == Phase::Running;
    let show = move |id: Page| crate::mac_lite::show_helper(Some(id), false);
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
    let item = tray().icon(icons::TrayIcon::for_status(&status).image());
    let service = if running {
        MenuItem::new(t().common.stop).on_select(|| session::send(Message::Run(Action::Stop)))
    } else if needs_profile {
        MenuItem::new(t().common.import_subscription)
            .on_select(move || crate::mac_lite::show_helper(Some(Page::Files), false))
    } else {
        MenuItem::new(t().common.start)
            .disabled(!can_start(&status))
            .on_select(|| session::send(Message::Run(Action::Start)))
    };
    let routing = MenuItem::submenu(
        if running {
            t().tray.routing(status.mode.label())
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
        } else {
            t().tray.system_takeover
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
        .checked(!crate::mac_lite::helper_connected())
        .on_select(crate::mac_lite::toggle_helper);
    let folders = MenuItem::submenu(
        folder_label(),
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
    let tr = &t().tray;
    let speed = session::TRAY_SPEED.load(Ordering::Relaxed);
    let mut items = vec![
        MenuItem::new(tr.open_app).on_select(|| crate::mac_lite::show_helper(None, false)),
        MenuItem::new(label).disabled(true),
        service,
        MenuItem::separator(),
        system,
        tun,
        MenuItem::separator(),
        routing,
        nodes,
        MenuItem::new(tr.connectivity)
            .disabled(!running || status.http_port.is_none())
            .on_select(|| crate::mac_lite::show_helper(Some(Page::Test), true)),
        MenuItem::separator(),
        MenuItem::new(tr.show_speed).checked(speed).on_select(|| {
            session::TRAY_SPEED.fetch_xor(true, Ordering::Relaxed);
            session::poke();
        }),
        MenuItem::submenu(tr.more, [profiles, lite, folders].into_iter().chain(extra)),
        MenuItem::separator(),
        MenuItem::new(tr.quit_app).on_select(|| session::send(Message::Quit)),
    ];
    item.menu(items.drain(..))
}

#[cfg(target_os = "macos")]
pub(super) fn sync_speed(status: &crate::service::Status, force: bool) {
    thread_local! {
        static LAST: std::cell::RefCell<Option<(icons::TrayIcon, bool, String, String)>> = const { std::cell::RefCell::new(None) };
    }
    let icon = icons::TrayIcon::for_status(status);
    let enabled = session::TRAY_SPEED.load(std::sync::atomic::Ordering::Relaxed);
    let (up_line, down_line) = if enabled {
        let (down, up) = if status.phase == Phase::Running {
            status.rate.map_or((0, 0), |r| (r.down, r.up))
        } else {
            (0, 0)
        };
        (compact_speed(up, '↑'), compact_speed(down, '↓'))
    } else {
        (String::new(), String::new())
    };
    let unchanged = LAST.with_borrow_mut(|last| {
        let same = !force
            && last.as_ref().is_some_and(|(previous, p_en, p_up, p_down)| {
                *previous == icon && *p_en == enabled && *p_up == up_line && *p_down == down_line
            });
        if !same {
            *last = Some((icon, enabled, up_line.clone(), down_line.clone()));
        }
        same
    });
    if unchanged {
        return;
    }
    macos_icon::set_tray_speed(icon, enabled.then_some((&up_line, &down_line)));
}

#[cfg(target_os = "macos")]
fn compact_speed(bytes_per_sec: u64, arrow: char) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = 1024.0 * 1024.0;
    const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
    let value = bytes_per_sec as f64;
    if value < MIB {
        let kb = value / KIB;
        if kb < 100.0 {
            format!("{kb:.1}K/s{arrow}")
        } else {
            format!("{kb:.0}K/s{arrow}")
        }
    } else if value < GIB {
        let mb = value / MIB;
        if mb < 100.0 {
            format!("{mb:.1}M/s{arrow}")
        } else {
            format!("{mb:.0}M/s{arrow}")
        }
    } else {
        let gb = value / GIB;
        format!("{gb:.1}G/s{arrow}")
    }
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

#[cfg(target_os = "macos")]
#[test]
fn compact_speed_matches_shadowrocket_format() {
    assert_eq!(compact_speed(0, '↑'), "0.0K/s↑");
    assert_eq!(compact_speed(614, '↓'), "0.6K/s↓");
    assert_eq!(compact_speed(15 * 1024, '↑'), "15.0K/s↑");
    assert_eq!(compact_speed(256 * 1024, '↓'), "256K/s↓");
    assert_eq!(compact_speed(1536 * 1024, '↓'), "1.5M/s↓");
    assert_eq!(compact_speed(128 * 1024 * 1024, '↓'), "128M/s↓");
    assert_eq!(compact_speed(2 * 1024 * 1024 * 1024, '↓'), "2.0G/s↓");
}
