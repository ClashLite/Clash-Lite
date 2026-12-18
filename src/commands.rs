//! Tray and page actions. Names stay stable so the menu and the window send the same messages.
use crate::network;
use crate::service::{Action, Message, Status};
use crate::subscriptions;

pub(crate) fn can_start(s: &Status) -> bool {
    s.phase == "idle" && s.available && !s.yaml.is_empty() && !s.library.busy
}

pub(crate) fn can_toggle(s: &Status, active: bool) -> bool {
    !s.tun_authorizing
        && !s.proxy_authorizing
        && crate::network::supported()
        && (active || (!s.recovery && (s.phase == "running" || can_start(s))))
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
        "rule" | "global" | "direct" => Message::Proxy(Request::Mode(id.into())),
        _ if id.starts_with("sub:") => {
            Message::Subscription(subscriptions::Operation::Select(id[4..].parse().ok()?))
        }
        _ => {
            let (group, node) = serde_json::from_str::<(String, String)>(id).ok()?;
            Message::Proxy(Request::Select(group, node))
        }
    })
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
    if !cfg!(target_os = "macos")
        && s.phase == "running"
        && s.network_error.is_none()
        && s.network == network::Mode::Local
    {
        return "运行中 · 本地代理".into();
    }
    phase_label(s)
}

// Keep the switch tied to the session so a lost takeover can still be released.
pub(crate) fn takeover_warning(s: &Status) -> Option<&'static str> {
    if !cfg!(target_os = "macos") || !s.network.system() {
        return None;
    }
    match s.system_proxy.as_ref().map(|p| p.owner) {
        None | Some(network::ProxyOwner::Unknown) => Some("接管状态未知"),
        Some(network::ProxyOwner::Ours) => None,
        Some(network::ProxyOwner::None | network::ProxyOwner::External) => Some("接管未生效"),
    }
}

pub(crate) fn phase_label(s: &Status) -> String {
    match s.phase.as_str() {
        "starting" => "校验中".into(),
        "idle" if s.library.busy => "正在处理订阅".into(),
        "idle" if s.yaml.is_empty() => "尚未导入订阅".into(),
        "running" if s.proxy_authorizing => "运行中 · 等待系统代理授权".into(),
        "running" if s.tun_authorizing => "运行中 · 等待 TUN 授权".into(),
        "running" if s.network_error.is_some() => "运行中 · 请检查网络接入".into(),
        "running" if let Some(warning) = takeover_warning(s) => format!("运行中 · {warning}"),
        "running" if cfg!(target_os = "macos") && s.network == network::Mode::Local => {
            "运行中 · 本地服务".into()
        }
        "running" => match s.network {
            network::Mode::System => "运行中 · 系统代理".into(),
            network::Mode::Tun => "运行中 · TUN".into(),
            network::Mode::Local => "运行中 · 系统代理和 TUN 均未开启".into(),
            network::Mode::Both => "运行中 · 系统代理 + TUN".into(),
        },
        _ if s.error.is_some() => "启动异常".into(),
        _ => "已停止".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "macos")]
    #[test]
    fn lost_takeover_stays_releasable_without_claiming_ownership() {
        let mut s = Status {
            phase: "running".into(),
            network: network::Mode::System,
            ..Default::default()
        };
        assert_eq!(phase_label(&s), "运行中 · 接管状态未知");
        s.system_proxy = Some(network::SystemProxy {
            active: true,
            owner: network::ProxyOwner::Unknown,
            ..Default::default()
        });
        assert_eq!(phase_label(&s), "运行中 · 接管状态未知");
        for (active, owner) in [
            (false, network::ProxyOwner::None),
            (true, network::ProxyOwner::External),
        ] {
            s.system_proxy = Some(network::SystemProxy {
                active,
                owner,
                ..Default::default()
            });
            assert_eq!(phase_label(&s), "运行中 · 接管未生效");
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
        assert_eq!(phase_label(&s), "运行中 · 系统代理");
        s.network = network::Mode::Local;
        assert_eq!(phase_label(&s), "运行中 · 本地服务");
    }

    #[test]
    fn local_and_system_tray_labels_use_equal_width_cjk_text() {
        let mut status = Status {
            phase: "running".into(),
            ..Default::default()
        };
        let local = tray_label(&status);
        if cfg!(target_os = "macos") {
            assert_eq!(local, "运行中 · 本地服务");
            status.system_proxy = Some(network::SystemProxy {
                active: true,
                managed_by_us: true,
                owner: network::ProxyOwner::Ours,
                ..Default::default()
            });
        } else {
            assert_eq!(local, "运行中 · 本地代理");
            assert!(phase_label(&status).contains("均未开启"));
        }
        status.network = network::Mode::System;
        assert_eq!(local.chars().count(), tray_label(&status).chars().count());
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
