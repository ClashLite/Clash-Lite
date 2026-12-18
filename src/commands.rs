//! Tray and page actions. Names stay stable so the menu and the window send the same messages.
use crate::network;
use crate::service::{Action, Message, Status};
use crate::subscriptions;

pub(crate) fn can_start(s: &Status) -> bool {
    s.phase == "idle" && s.available && !s.yaml.is_empty() && !s.library.busy
}

pub(crate) fn can_toggle(s: &Status, active: bool) -> bool {
    cfg!(any(windows, target_os = "macos"))
        && (active || (!s.recovery && (s.phase == "running" || can_start(s))))
}

pub(crate) fn command(id: &str, s: &Status) -> Option<Message> {
    use crate::proxy::Request;
    Some(match id {
        "start" => Message::Run(Action::Start),
        "stop" => Message::Run(Action::Stop),
        "restart" => Message::Run(Action::Restart),
        "quit" => Message::Quit,
        "system" => Message::Network(s.network.with_system(!s.network.system())),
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
    if s.phase == "running" && s.network_error.is_none() && s.network == network::Mode::Local {
        return "运行中 · 本地代理".into();
    }
    phase_label(s)
}

pub(crate) fn phase_label(s: &Status) -> String {
    match s.phase.as_str() {
        "starting" => "校验中".into(),
        "idle" if s.library.busy => "正在处理订阅".into(),
        "idle" if s.yaml.is_empty() => "尚未导入订阅".into(),
        "running" if s.network_error.is_some() => "运行中 · 请检查网络接入".into(),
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

    #[test]
    fn local_and_system_tray_labels_use_equal_width_cjk_text() {
        let mut status = Status {
            phase: "running".into(),
            ..Default::default()
        };
        let local = tray_label(&status);
        assert_eq!(local, "运行中 · 本地代理");
        assert!(phase_label(&status).contains("均未开启"));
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
