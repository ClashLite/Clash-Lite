//! Tray and page actions. Names stay stable so the menu and the window send the same messages.
use crate::i18n::t;
use crate::network;
use crate::service::{Action, Message, Phase, RepairPlan, Status};
use crate::subscriptions;

/// The repair the confirmation describes. Reads only published status, so it is the
/// plan the service executes for the same state.
pub fn repair_plan(s: &Status) -> RepairPlan {
    RepairPlan::new(
        s.dns != crate::dns::Settings::default() || s.prefs.secure_dns,
        s.network.system() || s.recovery,
        s.phase == Phase::Running,
        !s.yaml.is_empty(),
        s.available,
    )
}

pub fn can_start(s: &Status) -> bool {
    s.phase == Phase::Idle && s.available && !s.yaml.is_empty() && !s.library.busy
}

/// An automatic refresh prepares a separate candidate. The committed profile
/// remains usable until the service serially accepts that candidate.
pub(crate) fn cached_vpn_start(s: &Status, automatic: bool) -> bool {
    automatic && s.phase == Phase::Idle && s.available && !s.yaml.is_empty()
}

pub fn can_toggle(s: &Status, key: &str, active: bool) -> bool {
    let platform = if key == "tun" {
        crate::network::tun_supported()
    } else {
        crate::network::supported()
    };
    !s.tun_authorizing
        && !s.proxy_authorizing
        && platform
        && (active
            || (!s.recovery
                && (s.phase == Phase::Running
                    || can_start(s)
                    || (cfg!(target_os = "android")
                        && key == "tun"
                        && cached_vpn_start(s, s.library.automatic)))))
}

pub fn command(id: &str, s: &Status) -> Option<Message> {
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
pub const SHORTCUTS: [(&str, &str); 4] = [
    ("ctrl+alt+c", "show"),
    ("ctrl+alt+p", "system"),
    ("ctrl+alt+t", "tun"),
    ("ctrl+alt+m", "next_mode"),
];

#[cfg(feature = "ui")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShortcutValidationError {
    Invalid,
    NeedModifier,
    Conflict(crate::preferences::ShortcutAction),
}

/// Validates a user-recorded global shortcut for `action` against existing
/// bindings. Empty text clears the slot. Global shortcuts require Ctrl, Alt,
/// or Cmd/Win/Super — or a function key (`F1..=F24`) — so normal typing is
/// never hijacked system-wide.
#[cfg(feature = "ui")]
pub fn validate_shortcut_for(
    action: crate::preferences::ShortcutAction,
    raw: &str,
    bindings: crate::preferences::ShortcutBindings,
    mod_is_meta: bool,
) -> Result<crate::preferences::ShortcutKey, ShortcutValidationError> {
    use crate::preferences::{ShortcutAction, ShortcutKey};
    use nsh_core::desktop::{Key, Shortcut};

    let Some(key) = ShortcutKey::parse(raw) else {
        return Err(ShortcutValidationError::Invalid);
    };
    if key.is_empty() {
        return Ok(ShortcutKey::EMPTY);
    }
    let parsed =
        Shortcut::parse(key.as_str(), mod_is_meta).map_err(|_| ShortcutValidationError::Invalid)?;
    let has_safe_modifier = parsed.ctrl || parsed.alt || parsed.meta;
    let is_fn_key = matches!(parsed.key, Key::F(_));
    if !has_safe_modifier && !is_fn_key {
        return Err(ShortcutValidationError::NeedModifier);
    }
    for other in ShortcutAction::ALL {
        if other == action {
            continue;
        }
        let existing = bindings.get(other);
        if existing.is_empty() {
            continue;
        }
        if let Ok(other_parsed) = Shortcut::parse(existing.as_str(), mod_is_meta)
            && other_parsed == parsed
        {
            return Err(ShortcutValidationError::Conflict(other));
        }
    }
    Ok(key)
}

/// The message a global shortcut sends, if the service can act on it now.
/// Opening the window stays in the UI, so "show" has none.
pub fn shortcut(id: &str, s: &Status) -> Option<Message> {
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

/// Builds a single-line shell command that exports the active local proxy port
/// for terminal tools (`curl`, `git`, `npm`, etc.).
pub fn proxy_env_command(port: u16, env_type: crate::preferences::EnvType) -> String {
    match env_type {
        crate::preferences::EnvType::Bash => format!(
            "export https_proxy=http://127.0.0.1:{port} http_proxy=http://127.0.0.1:{port} all_proxy=socks5://127.0.0.1:{port}"
        ),
        crate::preferences::EnvType::PowerShell => format!(
            "$env:HTTP_PROXY=\"http://127.0.0.1:{port}\"; $env:HTTPS_PROXY=\"http://127.0.0.1:{port}\"; $env:ALL_PROXY=\"socks5://127.0.0.1:{port}\""
        ),
        crate::preferences::EnvType::Cmd => format!(
            "set http_proxy=http://127.0.0.1:{port} && set https_proxy=http://127.0.0.1:{port} && set all_proxy=socks5://127.0.0.1:{port}"
        ),
    }
}

pub fn reveal_folder(folder: &std::path::Path) {
    if cfg!(target_os = "android") {
        return;
    }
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

pub fn open_url(url: &str) {
    let _ = try_open_url(url);
}

pub fn try_open_url(url: &str) -> bool {
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return false;
    }
    #[cfg(windows)]
    let opened = std::process::Command::new("rundll32")
        .args(["url.dll,FileProtocolHandler", url])
        .spawn()
        .is_ok();
    #[cfg(target_os = "macos")]
    let opened = std::process::Command::new("open").arg(url).spawn().is_ok();
    #[cfg(all(unix, not(any(target_os = "macos", target_os = "android"))))]
    let opened = std::process::Command::new("xdg-open")
        .arg(url)
        .spawn()
        .is_ok();
    #[cfg(target_os = "android")]
    let opened = crate::platform::android::open_url(url).is_ok();
    opened
}

// Native menus size themselves to their longest entry. Match the width
// of “系统代理” without shortening the more detailed dashboard text.
pub fn tray_label(s: &Status) -> String {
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
pub fn takeover_warning(s: &Status) -> Option<&'static str> {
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

pub fn phase_label(s: &Status) -> String {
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
    #[test]
    fn vpn_can_use_a_committed_profile_only_during_automatic_refresh() {
        let mut state = super::Status {
            phase: super::Phase::Idle,
            available: true,
            yaml: "cached.yaml".into(),
            ..Default::default()
        };
        state.library.busy = true;
        assert!(super::cached_vpn_start(&state, true));
        assert!(!super::cached_vpn_start(&state, false));
        assert!(!super::can_start(&state));
        state.phase = super::Phase::Starting;
        assert!(!super::cached_vpn_start(&state, true));
        state.phase = super::Phase::Idle;
        state.yaml.clear();
        assert!(!super::cached_vpn_start(&state, true));
    }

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

    #[cfg(feature = "ui")]
    #[test]
    fn custom_shortcut_validation_checks_modifiers_and_conflicts() {
        use crate::preferences::{ShortcutAction, ShortcutBindings};
        let bindings = ShortcutBindings::default();
        // Bare keys and Shift-only keys are rejected so typing is not hijacked.
        assert_eq!(
            super::validate_shortcut_for(ShortcutAction::Show, "c", bindings, false),
            Err(super::ShortcutValidationError::NeedModifier)
        );
        assert_eq!(
            super::validate_shortcut_for(ShortcutAction::Show, "shift+k", bindings, false),
            Err(super::ShortcutValidationError::NeedModifier)
        );
        // Function keys and modifier combos are accepted.
        assert_eq!(
            super::validate_shortcut_for(ShortcutAction::Show, "f8", bindings, false)
                .unwrap()
                .as_str(),
            "f8"
        );
        assert_eq!(
            super::validate_shortcut_for(ShortcutAction::Show, "ctrl+shift+o", bindings, false)
                .unwrap()
                .as_str(),
            "ctrl+shift+o"
        );
        // Empty clears the action.
        assert!(
            super::validate_shortcut_for(ShortcutAction::Show, "", bindings, false)
                .unwrap()
                .is_empty()
        );
        // Equivalent modifier order is detected as a conflict with the other action.
        assert_eq!(
            super::validate_shortcut_for(ShortcutAction::Show, "alt+ctrl+p", bindings, false),
            Err(super::ShortcutValidationError::Conflict(
                ShortcutAction::System
            ))
        );
        // Re-assigning the action's own current shortcut is allowed.
        assert!(
            super::validate_shortcut_for(ShortcutAction::Show, "ctrl+alt+c", bindings, false)
                .is_ok()
        );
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

    #[test]
    fn proxy_env_command_formats_each_shell_style() {
        use crate::preferences::EnvType;
        assert_eq!(
            proxy_env_command(7890, EnvType::Bash),
            "export https_proxy=http://127.0.0.1:7890 http_proxy=http://127.0.0.1:7890 all_proxy=socks5://127.0.0.1:7890"
        );
        assert_eq!(
            proxy_env_command(7890, EnvType::PowerShell),
            "$env:HTTP_PROXY=\"http://127.0.0.1:7890\"; $env:HTTPS_PROXY=\"http://127.0.0.1:7890\"; $env:ALL_PROXY=\"socks5://127.0.0.1:7890\""
        );
        assert_eq!(
            proxy_env_command(7890, EnvType::Cmd),
            "set http_proxy=http://127.0.0.1:7890 && set https_proxy=http://127.0.0.1:7890 && set all_proxy=socks5://127.0.0.1:7890"
        );
    }
}
