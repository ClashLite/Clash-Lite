//! Tray and page actions. Names stay stable so the menu and the window send the same messages.
use crate::i18n::t;
use crate::network;
use crate::service::{Action, Message, Phase, RepairPlan, Status};
use crate::subscriptions;

/// The repair the confirmation describes. Reads only published status, so it is the
/// plan the service executes for the same state.
pub(crate) fn repair_plan(s: &Status) -> RepairPlan {
    RepairPlan::new(
        s.dns != crate::dns::Settings::default() || s.prefs.secure_dns,
        s.network.system() || s.recovery,
        s.phase == Phase::Running,
        !s.yaml.is_empty(),
        s.available,
    )
}

pub(crate) fn can_start(s: &Status) -> bool {
    s.phase == Phase::Idle && s.available && !s.yaml.is_empty() && !s.library.busy
}

pub(crate) fn can_toggle(s: &Status, key: &str, active: bool) -> bool {
    let platform = if key == "tun" {
        crate::network::tun_supported()
    } else {
        crate::network::supported()
    };
    !s.tun_authorizing
        && !s.proxy_authorizing
        && platform
        && (active || (!s.recovery && (s.phase == Phase::Running || can_start(s))))
}

pub(crate) fn command(id: &str, s: &Status) -> Option<Message> {
    use crate::proxy::Request;
    Some(match id {
        "start" => Message::Run(Action::Start),
        "stop" => Message::Run(Action::Stop),
        "restart" => Message::Run(Action::Restart),
        "quit" => Message::Quit,
        "system" if s.proxy_authorizing => return None,
        "system" => Message::Network(s.network.with_system(!s.network.system())),
        "tun" if s.tun_authorizing => return None,
        "tun" => Message::Network(s.network.with_tun(!s.network.tun())),
        _ if let Some(mode) = crate::proxy::ProxyMode::parse(id) => {
            Message::Proxy(Request::Mode(mode))
        }
        _ if id.starts_with("sub:") => {
            Message::Subscription(subscriptions::Operation::Select(id[4..].parse().ok()?))
        }
        _ => {
            let (group, node) = serde_json::from_str::<(String, String)>(id).ok()?;
            Message::Proxy(Request::Select(group, node))
        }
    })
}

/// System-wide keystrokes and what they do. Off unless the user turns them on,
/// since another app may already rely on the same keys.
pub(crate) const SHORTCUTS: [(&str, &str); 4] = [
    ("ctrl+alt+c", "show"),
    ("ctrl+alt+p", "system"),
    ("ctrl+alt+t", "tun"),
    ("ctrl+alt+m", "next_mode"),
];

/// The message a global shortcut sends, if the service can act on it now.
/// Opening the window stays in the UI, so "show" has none.
pub(crate) fn shortcut(id: &str, s: &Status) -> Option<Message> {
    match id {
        "system" if can_toggle(s, "system", s.network.system()) => command("system", s),
        "tun" if can_toggle(s, "tun", s.network.tun()) => command("tun", s),
        "next_mode" if s.phase == Phase::Running => {
            let all = crate::proxy::ProxyMode::ALL;
            let next = all[(all.iter().position(|m| *m == s.mode)? + 1) % all.len()];
            Some(Message::Proxy(crate::proxy::Request::Mode(next)))
        }
        _ => None,
    }
}

pub(crate) fn reveal_folder(folder: &std::path::Path) {
    if std::fs::create_dir_all(folder).is_ok() {
        let opener = if cfg!(windows) {
            "explorer.exe"
        } else if cfg!(target_os = "macos") {
            "open"
        } else {
            "xdg-open"
        };
        let _ = std::process::Command::new(opener).arg(folder).spawn();
    }
}

pub(crate) fn open_url(url: &str) {
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return;
    }
    #[cfg(windows)]
    let _ = std::process::Command::new("rundll32")
        .args(["url.dll,FileProtocolHandler", url])
        .spawn();
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("open").arg(url).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let _ = std::process::Command::new("xdg-open").arg(url).spawn();
}

// Native menus size themselves to their longest entry. Match the width
// of “系统代理” without shortening the more detailed dashboard text.
pub(crate) fn tray_label(s: &Status) -> String {
    if s.phase == Phase::Running && !cfg!(target_os = "macos") {
        // Keep transient status text within the native tray menu's width.
        let tr = &t().tray;
        return match s.network {
            _ if s.proxy_authorizing => tr.proxy_auth,
            _ if s.tun_authorizing => tr.tun_auth,
            _ if s.network_error.is_some() => tr.network_warning,
            network::Mode::Both => tr.both,
            network::Mode::Local => t().phase.running_local,
            network::Mode::System => t().phase.running_system,
            network::Mode::Tun => t().phase.running_tun,
        }
        .into();
    }
    phase_label(s)
}

// Keep the switch tied to the session so a lost takeover can still be released.
pub(crate) fn takeover_warning(s: &Status) -> Option<&'static str> {
    if !cfg!(target_os = "macos") || !s.network.system() {
        return None;
    }
    match s.system_proxy.as_ref().map(|p| p.owner) {
        None | Some(network::ProxyOwner::Unknown) => Some(t().phase.takeover_unknown),
        Some(network::ProxyOwner::Ours) => None,
        Some(network::ProxyOwner::None | network::ProxyOwner::External) => {
            Some(t().phase.takeover_inactive)
        }
    }
}

pub(crate) fn phase_label(s: &Status) -> String {
    match s.phase {
        Phase::Starting => t().phase.checking.into(),
        Phase::Idle if s.library.busy => t().phase.processing.into(),
        Phase::Idle if s.yaml.is_empty() => t().phase.no_profile.into(),
        Phase::Running if s.proxy_authorizing => t().phase.running_proxy_auth.into(),
        Phase::Running if s.tun_authorizing => t().phase.running_tun_auth.into(),
        Phase::Running if s.network_error.is_some() => t().phase.check_network.into(),
        Phase::Running if let Some(warning) = takeover_warning(s) => {
            t().phase.running_warning(warning)
        }
        Phase::Running if cfg!(target_os = "macos") && s.network == network::Mode::Local => {
            t().phase.running_local_service.into()
        }
        Phase::Running => match s.network {
            network::Mode::System => t().phase.running_system.into(),
            network::Mode::Tun => t().phase.running_tun.into(),
            network::Mode::Local => t().phase.running_neither.into(),
            network::Mode::Both => t().phase.running_both.into(),
        },
        _ if s.error.is_some() => t().phase.failed.into(),
        _ => t().phase.stopped.into(),
    }
}

#[cfg(test)]
mod tests {
    #[cfg(feature = "ui")]
    #[test]
    fn shortcuts_parse_and_only_act_when_ready() {
        use crate::proxy::{ProxyMode, Request};
        for (keys, _) in super::SHORTCUTS {
            assert!(
                nsh_core::desktop::Shortcut::parse(keys, false).is_ok(),
                "{keys}"
            );
        }
        let mut s = super::Status::default();
        assert!(super::shortcut("next_mode", &s).is_none());
        s.phase = super::Phase::Running;
        s.mode = ProxyMode::Direct;
        assert!(matches!(
            super::shortcut("next_mode", &s),
            Some(super::Message::Proxy(Request::Mode(ProxyMode::Rule)))
        ));
        assert!(super::shortcut("show", &s).is_none());
    }
    use super::*;

    #[cfg(target_os = "macos")]
    #[test]
    fn lost_takeover_stays_releasable_without_claiming_ownership() {
        let mut s = Status {
            phase: Phase::Running,
            network: network::Mode::System,
            ..Default::default()
        };
        assert_eq!(
            phase_label(&s),
            t().phase.running_warning(t().phase.takeover_unknown)
        );
        s.system_proxy = Some(network::SystemProxy {
            active: true,
            owner: network::ProxyOwner::Unknown,
            ..Default::default()
        });
        assert_eq!(
            phase_label(&s),
            t().phase.running_warning(t().phase.takeover_unknown)
        );
        for (active, owner) in [
            (false, network::ProxyOwner::None),
            (true, network::ProxyOwner::External),
        ] {
            s.system_proxy = Some(network::SystemProxy {
                active,
                owner,
                ..Default::default()
            });
            assert_eq!(
                phase_label(&s),
                t().phase.running_warning(t().phase.takeover_inactive)
            );
            assert!(matches!(
                command("system", &s),
                Some(Message::Network(network::Mode::Local))
            ));
        }
        s.system_proxy = Some(network::SystemProxy {
            active: true,
            managed_by_us: true,
            owner: network::ProxyOwner::Ours,
            ..Default::default()
        });
        assert_eq!(phase_label(&s), t().phase.running_system);
        s.network = network::Mode::Local;
        assert_eq!(phase_label(&s), t().phase.running_local_service);
    }

    #[test]
    fn local_and_system_tray_labels_keep_one_width() {
        let mut status = Status {
            phase: Phase::Running,
            ..Default::default()
        };
        let local = tray_label(&status);
        if cfg!(target_os = "macos") {
            assert_eq!(local, t().phase.running_local_service);
            status.system_proxy = Some(network::SystemProxy {
                active: true,
                managed_by_us: true,
                owner: network::ProxyOwner::Ours,
                ..Default::default()
            });
        } else {
            assert_eq!(local, t().phase.running_local);
            assert_eq!(phase_label(&status), t().phase.running_neither);
        }
        status.network = network::Mode::System;
        assert_eq!(tray_label(&status), t().phase.running_system);
        if !cfg!(target_os = "macos") {
            status.network = network::Mode::Both;
            assert_eq!(tray_label(&status), t().tray.both);
            status.tun_authorizing = true;
            assert_eq!(tray_label(&status), t().tray.tun_auth);
            status.proxy_authorizing = true;
            assert_eq!(tray_label(&status), t().tray.proxy_auth);
        }
        // Chinese menus are sized by their longest entry; keep both labels one width.
        let zh = crate::i18n::LOCALES
            .iter()
            .find(|(tag, _)| *tag == "zh-CN")
            .unwrap()
            .1;
        assert_eq!(
            zh.phase.running_local.chars().count(),
            zh.phase.running_system.chars().count()
        );
    }

    #[test]
    fn tray_commands_preserve_other_switch_and_names() {
        let s = Status {
            network: network::Mode::Tun,
            ..Default::default()
        };
        assert!(matches!(
            command("system", &s),
            Some(Message::Network(network::Mode::Both))
        ));
        assert!(matches!(
            command("tun", &s),
            Some(Message::Network(network::Mode::Local))
        ));
        assert!(matches!(
            command("sub:7", &s),
            Some(Message::Subscription(subscriptions::Operation::Select(7)))
        ));
        let id = serde_json::to_string(&("A:B", "香港 & 01")).unwrap();
        assert!(
            matches!(command(&id, &s), Some(Message::Proxy(crate::proxy::Request::Select(g, n))) if g == "A:B" && n == "香港 & 01")
        );
    }
}
