//! Framework-independent tray specification shared by the NSH (`ui`) and
//! CPUI (`ui_cpui`) frontends. Both build the same [`TraySpec`] from a
//! [`Status`], render it through the platform transport (the standalone
//! Win32 [`NativeTray`] on Windows and the `zbus` StatusNotifierItem in
//! `tray_linux` on Linux), and dispatch picks through [`handle_action`],
//! so icon, menu, tooltip and actions match exactly.
//!
//! On macOS the `clashlite-agent` process owns the tray; [`NativeTray`] is a
//! no-op stub there and neither frontend routes through this module.
//! This module must stay free of `nsh_core`/`cpui` imports so it compiles
//! under every feature combination (`ui`, `ui-cpui`, both).

use clashlite::commands;
use clashlite::i18n::t;
use clashlite::network::Mode as NetworkMode;
use clashlite::preferences::Page;
use clashlite::proxy::ProxyMode;
use clashlite::service::{Message, Phase, Status};
use std::hash::{Hash, Hasher};
use std::sync::LazyLock;

/// Pure helpers compile on every platform (unit-tested on macOS); the
/// `zbus` backend inside is Linux-only, so hosts see dead code elsewhere.
#[allow(dead_code)]
#[path = "tray_linux.rs"]
mod tray_linux;
#[cfg(windows)]
#[path = "tray_windows.rs"]
mod tray_windows;

/// Which bundled tray PNG a status maps to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum TrayIconKind {
    Stopped,
    Default,
    System,
    Tun,
}

impl TrayIconKind {
    pub fn for_status(status: &Status) -> Self {
        if status.phase != Phase::Running {
            return Self::Stopped;
        }
        match status.network {
            NetworkMode::Local => Self::Default,
            NetworkMode::System => Self::System,
            NetworkMode::Tun | NetworkMode::Both => Self::Tun,
        }
    }

    pub fn png_bytes(self) -> &'static [u8] {
        match self {
            Self::Stopped => include_bytes!("../../icons/tray-stopped.png"),
            Self::Default => include_bytes!("../../icons/tray-default.png"),
            Self::System => include_bytes!("../../icons/tray-system.png"),
            Self::Tun => include_bytes!("../../icons/tray-tun.png"),
        }
    }

    /// Decoded straight RGBA, cached per kind.
    pub fn rgba(self) -> &'static (u32, u32, Vec<u8>) {
        fn decode(png: &'static [u8]) -> (u32, u32, Vec<u8>) {
            let img = image::load_from_memory(png)
                .expect("bundled tray icon")
                .into_rgba8();
            let (w, h) = img.dimensions();
            (w, h, img.into_raw())
        }
        static STOPPED: LazyLock<(u32, u32, Vec<u8>)> =
            LazyLock::new(|| decode(TrayIconKind::Stopped.png_bytes()));
        static DEFAULT: LazyLock<(u32, u32, Vec<u8>)> =
            LazyLock::new(|| decode(TrayIconKind::Default.png_bytes()));
        static SYSTEM: LazyLock<(u32, u32, Vec<u8>)> =
            LazyLock::new(|| decode(TrayIconKind::System.png_bytes()));
        static TUN: LazyLock<(u32, u32, Vec<u8>)> =
            LazyLock::new(|| decode(TrayIconKind::Tun.png_bytes()));
        match self {
            Self::Stopped => &STOPPED,
            Self::Default => &DEFAULT,
            Self::System => &SYSTEM,
            Self::Tun => &TUN,
        }
    }
}

/// A pickable tray action, stable across frontends.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TrayActionId {
    OpenDashboard,
    ShowPage(Page),
    ToggleLite,
    Mode(ProxyMode),
    /// Subscription card id (`Card::id` rendered decimal).
    SelectProfile(String),
    SelectNode {
        group: String,
        node: String,
    },
    ToggleSystem,
    ToggleTun,
    CopyEnv,
    /// `"data"`, `"profiles"` or `"bin"` (the app folder).
    RevealFolder(&'static str),
    Quit,
}

impl TrayActionId {
    fn hash_into(&self, h: &mut impl Hasher) {
        // `Page`/`ProxyMode` hash via their debug form; labels are covered by
        // the enclosing item hash, this only needs to be change-sensitive.
        format!("{self:?}").hash(h);
    }
}

/// One menu row. `checked` is only meaningful when true (renderers may show
/// an explicit unchecked mark when false, which reads the same).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TrayItemSpec {
    Action {
        id: TrayActionId,
        label: String,
        checked: bool,
        disabled: bool,
    },
    Submenu {
        label: String,
        items: Vec<TrayItemSpec>,
    },
    Separator,
}

impl TrayItemSpec {
    fn action(id: TrayActionId, label: impl Into<String>) -> Self {
        Self::Action {
            id,
            label: label.into(),
            checked: false,
            disabled: false,
        }
    }
    fn hash_into(&self, h: &mut impl Hasher) {
        match self {
            Self::Action {
                id,
                label,
                checked,
                disabled,
            } => {
                0u8.hash(h);
                id.hash_into(h);
                label.hash(h);
                checked.hash(h);
                disabled.hash(h);
            }
            Self::Submenu { label, items } => {
                1u8.hash(h);
                label.hash(h);
                items.len().hash(h);
                for item in items {
                    item.hash_into(h);
                }
            }
            Self::Separator => 2u8.hash(h),
        }
    }
}

/// Everything a tray transport needs for one refresh.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TraySpec {
    pub icon: TrayIconKind,
    pub tooltip: String,
    pub items: Vec<TrayItemSpec>,
    /// Covers icon, tooltip, every item, plus the status fields the items
    /// derive from (phase, network, mode, http port, env type, language,
    /// window visibility) so any meaningful change redraws even when the
    /// visible labels happen to coincide.
    pub hash: u64,
}

/// What the hosting frontend still has to do after [`handle_action`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TrayHostEvent {
    PrimaryClick,
    ShowPage(Page),
    ToggleLite,
    Quit,
    Notify { is_error: bool, message: String },
}

/// What the transport reports back: a click on the icon itself, or a menu pick.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TrayEvent {
    PrimaryClick,
    Action(TrayActionId),
}

fn folder_label() -> String {
    let label = t().tray.open_folder;
    if cfg!(windows) {
        // Win32 sizes the popup to its longest row. Reserve the running mode
        // submenu's width on a static submenu with the same arrow gutter
        // (mirrors `src/ui/tray.rs`).
        let reserve = if clashlite::i18n::current_tag() == "zh-CN" {
            4
        } else {
            7
        };
        return format!("{label}{}", "\u{3000}".repeat(reserve));
    }
    label.into()
}

fn profile_items(status: &Status) -> TrayItemSpec {
    let mut items = vec![TrayItemSpec::action(
        TrayActionId::ShowPage(Page::Files),
        t().tray.manage_subscriptions,
    )];
    for card in status.library.cards.iter().take(40) {
        items.push(TrayItemSpec::Action {
            id: TrayActionId::SelectProfile(card.id.to_string()),
            label: card.name.clone(),
            checked: card.active,
            disabled: status.library.busy || card.active,
        });
    }
    TrayItemSpec::Submenu {
        label: t().pages.files.to_owned(),
        items,
    }
}

fn node_items(status: &Status) -> TrayItemSpec {
    let mut items = vec![TrayItemSpec::action(
        TrayActionId::ShowPage(Page::Proxy),
        t().tray.manage_proxies,
    )];
    if status.phase == Phase::Running
        && let Some(snapshot) = clashlite::session::groups()
    {
        for group in snapshot
            .groups
            .iter()
            .filter(|g| g.selectable() && g.shown(snapshot.mode))
            .take(12)
        {
            let nodes = group
                .members
                .iter()
                .take(32)
                .map(|node| TrayItemSpec::Action {
                    id: TrayActionId::SelectNode {
                        group: group.name.clone(),
                        node: node.clone(),
                    },
                    label: if node == &group.now {
                        format!("✓ {node}")
                    } else {
                        node.clone()
                    },
                    checked: false,
                    disabled: false,
                })
                .collect();
            items.push(TrayItemSpec::Submenu {
                label: group.name.clone(),
                items: nodes,
            });
        }
    }
    TrayItemSpec::Submenu {
        label: t().pages.proxy.to_owned(),
        items,
    }
}

/// Builds the exact non-macOS menu of `src/ui/tray.rs` from `status`.
pub fn build_spec(status: &Status, window_open: bool) -> TraySpec {
    let running = status.phase == Phase::Running;
    let needs_profile = status.phase == Phase::Idle && status.yaml.is_empty();
    let tr = &t().tray;
    let toggle = |needs_title: &'static str,
                  normal: &str,
                  key: &'static str,
                  active: bool,
                  id: TrayActionId| {
        TrayItemSpec::Action {
            id,
            label: if needs_profile {
                needs_title.to_owned()
            } else {
                normal.to_owned()
            },
            checked: active,
            disabled: !needs_profile && !commands::can_toggle(status, key, active),
        }
    };
    let mode_items = ProxyMode::ALL
        .iter()
        .map(|mode| TrayItemSpec::Action {
            id: TrayActionId::Mode(*mode),
            label: mode.label().to_owned(),
            checked: running && status.mode == *mode,
            disabled: !running,
        })
        .collect();
    let items = vec![
        TrayItemSpec::action(TrayActionId::OpenDashboard, tr.dashboard),
        TrayItemSpec::Separator,
        TrayItemSpec::Submenu {
            label: if running {
                tr.mode(status.mode.label())
            } else {
                t().mode.title.to_owned()
            },
            items: mode_items,
        },
        profile_items(status),
        node_items(status),
        TrayItemSpec::Separator,
        toggle(
            tr.system_needs_profile,
            t().common.system_proxy,
            "system",
            status.network.system(),
            TrayActionId::ToggleSystem,
        ),
        toggle(
            tr.tun_needs_profile,
            t().common.tun_mode,
            "tun",
            status.network.tun(),
            TrayActionId::ToggleTun,
        ),
        TrayItemSpec::Separator,
        TrayItemSpec::Action {
            id: TrayActionId::CopyEnv,
            label: tr.copy_env.to_owned(),
            checked: false,
            disabled: !running || status.http_port.is_none(),
        },
        TrayItemSpec::Action {
            id: TrayActionId::ToggleLite,
            label: tr.lite.to_owned(),
            checked: !window_open,
            disabled: false,
        },
        TrayItemSpec::Submenu {
            label: folder_label(),
            items: vec![
                TrayItemSpec::action(TrayActionId::RevealFolder("data"), tr.data_folder),
                TrayItemSpec::action(TrayActionId::RevealFolder("profiles"), tr.profiles_folder),
                TrayItemSpec::action(TrayActionId::RevealFolder("bin"), tr.app_folder),
            ],
        },
        TrayItemSpec::Separator,
        TrayItemSpec::action(TrayActionId::Quit, tr.quit),
    ];
    let spec = TraySpec {
        icon: TrayIconKind::for_status(status),
        tooltip: commands::tray_label(status),
        items,
        hash: 0,
    };
    let hash = spec_hash(&spec, status, window_open);
    TraySpec { hash, ..spec }
}

fn spec_hash(spec: &TraySpec, status: &Status, window_open: bool) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    spec.icon.hash(&mut h);
    spec.tooltip.hash(&mut h);
    clashlite::i18n::current_tag().hash(&mut h);
    format!("{:?}", status.phase).hash(&mut h);
    format!("{:?}", status.network).hash(&mut h);
    format!("{:?}", status.mode).hash(&mut h);
    status.http_port.hash(&mut h);
    format!("{:?}", status.prefs.env_type).hash(&mut h);
    window_open.hash(&mut h);
    status.yaml.is_empty().hash(&mut h);
    status.recovery.hash(&mut h);
    status.proxy_authorizing.hash(&mut h);
    status.tun_authorizing.hash(&mut h);
    status.library.busy.hash(&mut h);
    for item in &spec.items {
        item.hash_into(&mut h);
    }
    h.finish()
}

fn reveal_folder(id: &'static str) {
    let dir = clashlite::session::data_dir();
    let folder = match id {
        "bin" => std::env::current_exe()
            .ok()
            .and_then(|path| path.parent().map(|p| p.to_owned()))
            .unwrap_or(dir),
        "profiles" => dir.join("profiles"),
        _ => dir,
    };
    commands::reveal_folder(&folder);
}

fn send_command(id: &str, status: &Status) {
    if let Some(msg) = commands::command(id, status) {
        clashlite::session::send(msg);
    }
}

/// Runs a picked action that does not need the hosting window. UI-side picks
/// come back as a [`TrayHostEvent`]; service/clipboard/folder picks return
/// `None` (a copy-env pick returns a `Notify` toast event so each frontend
/// shows it through its own notification path, exactly once).
pub fn handle_action(action: TrayActionId, status: &Status) -> Option<TrayHostEvent> {
    match action {
        TrayActionId::OpenDashboard => Some(TrayHostEvent::ShowPage(Page::Home)),
        TrayActionId::ShowPage(page) => Some(TrayHostEvent::ShowPage(page)),
        TrayActionId::ToggleLite => Some(TrayHostEvent::ToggleLite),
        TrayActionId::Quit => Some(TrayHostEvent::Quit),
        TrayActionId::Mode(mode) => {
            if status.phase == Phase::Running {
                clashlite::session::send(Message::Proxy(clashlite::proxy::Request::Mode(mode)));
            }
            None
        }
        TrayActionId::SelectProfile(id) => {
            send_command(&format!("sub:{id}"), status);
            None
        }
        TrayActionId::SelectNode { group, node } => {
            send_command(
                &serde_json::to_string(&(&group, &node)).unwrap_or_default(),
                status,
            );
            None
        }
        TrayActionId::ToggleSystem | TrayActionId::ToggleTun => {
            let key = if action == TrayActionId::ToggleSystem {
                "system"
            } else {
                "tun"
            };
            if status.phase == Phase::Idle && status.yaml.is_empty() {
                return Some(TrayHostEvent::ShowPage(Page::Files));
            }
            let idle = status.phase == Phase::Idle;
            send_command(key, status);
            idle.then_some(TrayHostEvent::ShowPage(Page::Home))
        }
        TrayActionId::CopyEnv => {
            let port = (status.phase == Phase::Running)
                .then_some(status.http_port)
                .flatten()?;
            let text = commands::proxy_env_command(port, status.prefs.env_type);
            match arboard::Clipboard::new().and_then(|mut c| c.set_text(text)) {
                Ok(()) => Some(TrayHostEvent::Notify {
                    is_error: false,
                    message: t().tray.env_copied.to_owned(),
                }),
                Err(_) => Some(TrayHostEvent::Notify {
                    is_error: true,
                    message: t().files.copy_failed.to_owned(),
                }),
            }
        }
        TrayActionId::RevealFolder(folder) => {
            reveal_folder(folder);
            None
        }
    }
}

/// Cross-platform tray handle. On Windows this is the standalone Win32 tray
/// in `tray_windows` and on Linux the `zbus` StatusNotifierItem in
/// `tray_linux` (shared by both frontends, never the NSH or CPUI tray, so
/// there is exactly one icon). Elsewhere it is an inert stub: macOS uses
/// `clashlite-agent`.
pub struct NativeTray {
    #[cfg(windows)]
    inner: tray_windows::Inner,
    #[cfg(target_os = "linux")]
    inner: tray_linux::Inner,
    #[cfg(not(any(windows, target_os = "linux")))]
    last_hash: u64,
}

impl NativeTray {
    pub fn new() -> Result<Self, String> {
        #[cfg(windows)]
        {
            Ok(Self {
                inner: tray_windows::Inner::new()?,
            })
        }
        #[cfg(target_os = "linux")]
        {
            Ok(Self {
                inner: tray_linux::Inner::new()?,
            })
        }
        #[cfg(not(any(windows, target_os = "linux")))]
        {
            Ok(Self { last_hash: 0 })
        }
    }

    pub fn sync(&mut self, spec: &TraySpec) {
        #[cfg(any(windows, target_os = "linux"))]
        self.inner.sync(spec);
        #[cfg(not(any(windows, target_os = "linux")))]
        {
            let _ = spec;
            self.last_hash = spec.hash;
        }
    }

    pub fn poll_events(&mut self) -> Vec<TrayEvent> {
        #[cfg(any(windows, target_os = "linux"))]
        {
            self.inner.poll_events()
        }
        #[cfg(not(any(windows, target_os = "linux")))]
        {
            Vec::new()
        }
    }

    pub fn set_waker(&mut self, waker: std::task::Waker) {
        #[cfg(any(windows, target_os = "linux"))]
        self.inner.set_waker(waker);
        #[cfg(not(any(windows, target_os = "linux")))]
        {
            let _ = waker;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn running() -> Status {
        Status {
            phase: Phase::Running,
            http_port: Some(7890),
            yaml: "mixed-port: 7890".into(),
            ..Default::default()
        }
    }

    fn find_action<'a>(items: &'a [TrayItemSpec], id: &TrayActionId) -> Option<&'a TrayItemSpec> {
        items.iter().find_map(|item| match item {
            TrayItemSpec::Action { id: found, .. } if found == id => Some(item),
            TrayItemSpec::Submenu { items, .. } => find_action(items, id),
            _ => None,
        })
    }

    fn disabled_of(item: &TrayItemSpec) -> bool {
        match item {
            TrayItemSpec::Action { disabled, .. } => *disabled,
            _ => false,
        }
    }

    #[test]
    fn icon_kind_tracks_takeover() {
        assert_eq!(
            TrayIconKind::for_status(&Status::default()),
            TrayIconKind::Stopped
        );
        let mut s = running();
        assert_eq!(TrayIconKind::for_status(&s), TrayIconKind::Default);
        s.network = NetworkMode::System;
        assert_eq!(TrayIconKind::for_status(&s), TrayIconKind::System);
        s.network = NetworkMode::Tun;
        assert_eq!(TrayIconKind::for_status(&s), TrayIconKind::Tun);
        s.network = NetworkMode::Both;
        assert_eq!(TrayIconKind::for_status(&s), TrayIconKind::Tun);
    }

    #[test]
    fn every_icon_decodes_to_nonuniform_rgba() {
        for kind in [
            TrayIconKind::Stopped,
            TrayIconKind::Default,
            TrayIconKind::System,
            TrayIconKind::Tun,
        ] {
            let (w, h, px) = kind.rgba();
            assert!(*w > 0 && *h > 0, "{kind:?} has size");
            assert_eq!(px.len(), (*w * (*h) * 4) as usize, "{kind:?} rgba length");
            // Never a solid square: more than one distinct pixel.
            let first = &px[0..4];
            assert!(
                px.as_chunks::<4>().0.iter().any(|p| p != first),
                "{kind:?} is not uniform"
            );
            assert!(!kind.png_bytes().is_empty());
        }
    }

    #[test]
    fn spec_layout_and_copy_env_gating() {
        let idle = build_spec(&Status::default(), true);
        // Top level: dashboard, sep, mode, profiles, nodes, sep, system,
        // tun, sep, copy env, lite, folders, sep, quit.
        assert_eq!(idle.items.len(), 14);
        assert!(matches!(idle.items[0], TrayItemSpec::Action { .. }));
        assert!(matches!(idle.items[1], TrayItemSpec::Separator));
        assert!(disabled_of(
            find_action(&idle.items, &TrayActionId::CopyEnv).expect("copy env")
        ));

        let mut no_port = running();
        no_port.http_port = None;
        let spec = build_spec(&no_port, false);
        assert!(disabled_of(
            find_action(&spec.items, &TrayActionId::CopyEnv).expect("copy env")
        ));

        let spec = build_spec(&running(), false);
        assert!(!disabled_of(
            find_action(&spec.items, &TrayActionId::CopyEnv).expect("copy env")
        ));
        // Lite is checked while the window is hidden.
        match find_action(&spec.items, &TrayActionId::ToggleLite).expect("lite") {
            TrayItemSpec::Action { checked, .. } => assert!(*checked),
            _ => unreachable!(),
        }
        // Folder picks are present with their static ids.
        for id in ["data", "profiles", "bin"] {
            assert!(
                find_action(&spec.items, &TrayActionId::RevealFolder(id)).is_some(),
                "folder {id} present"
            );
        }
    }

    #[test]
    fn toggle_lite_routes_to_host_event() {
        // handle_action maps the menu pick to ToggleLite; the hosting
        // process decides what it means (exit UI in agent-client mode,
        // hide/show window in single-process fallback).
        assert_eq!(
            handle_action(TrayActionId::ToggleLite, &running()),
            Some(TrayHostEvent::ToggleLite)
        );
        let checked = |spec: &TraySpec| match find_action(&spec.items, &TrayActionId::ToggleLite) {
            Some(TrayItemSpec::Action { checked, .. }) => Some(*checked),
            _ => None,
        };
        assert_eq!(checked(&build_spec(&running(), true)), Some(false));
        assert_eq!(checked(&build_spec(&running(), false)), Some(true));
        assert_eq!(
            handle_action(TrayActionId::Quit, &running()),
            Some(TrayHostEvent::Quit)
        );
        assert_eq!(
            handle_action(TrayActionId::OpenDashboard, &running()),
            Some(TrayHostEvent::ShowPage(Page::Home))
        );
    }

    #[test]
    fn spec_hash_tracks_status_and_visibility() {
        let base = build_spec(&running(), true);
        let mut s = running();
        s.network = NetworkMode::Tun;
        assert_ne!(build_spec(&s, true).hash, base.hash, "network");
        let mut s = running();
        s.mode = ProxyMode::Global;
        assert_ne!(build_spec(&s, true).hash, base.hash, "mode");
        let mut s = running();
        s.http_port = Some(1080);
        assert_ne!(build_spec(&s, true).hash, base.hash, "http_port");
        let mut s = running();
        s.prefs.env_type = clashlite::preferences::EnvType::Cmd;
        if s.prefs.env_type != running().prefs.env_type {
            assert_ne!(build_spec(&s, true).hash, base.hash, "env_type");
        }
        assert_ne!(build_spec(&running(), false).hash, base.hash, "window_open");
        assert_ne!(
            build_spec(&Status::default(), true).hash,
            base.hash,
            "phase"
        );
    }

    #[test]
    fn handle_action_routes_ui_picks() {
        let s = running();
        assert_eq!(
            handle_action(TrayActionId::OpenDashboard, &s),
            Some(TrayHostEvent::ShowPage(Page::Home))
        );
        assert_eq!(
            handle_action(TrayActionId::ShowPage(Page::Files), &s),
            Some(TrayHostEvent::ShowPage(Page::Files))
        );
        assert_eq!(
            handle_action(TrayActionId::ToggleLite, &s),
            Some(TrayHostEvent::ToggleLite)
        );
        assert_eq!(
            handle_action(TrayActionId::Quit, &s),
            Some(TrayHostEvent::Quit)
        );
        // Idle without a profile: toggle redirects to Files, sends nothing.
        let idle = Status {
            phase: Phase::Idle,
            ..Default::default()
        };
        assert_eq!(
            handle_action(TrayActionId::ToggleSystem, &idle),
            Some(TrayHostEvent::ShowPage(Page::Files))
        );
        let mut idle_yaml = Status {
            phase: Phase::Idle,
            ..Default::default()
        };
        idle_yaml.yaml = "x".into();
        // Idle with a profile: starts toward Home (command side effect sends
        // through the session; only the routing is asserted here).
        assert_eq!(
            handle_action(TrayActionId::ToggleTun, &idle_yaml),
            Some(TrayHostEvent::ShowPage(Page::Home))
        );
    }
}
