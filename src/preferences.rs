use serde::{Deserialize, Serialize};
use std::num::NonZeroU16;

/// Stable ignores pre-releases. Beta takes a newer pre-release when one exists.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UpdateChannel {
    #[default]
    Stable,
    Beta,
}

/// Download acceleration channel for GitHub Release update packages.
/// Downloaded installers are still verified against the official SHA-256 digest.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum UpdateMirror {
    Direct,
    #[default]
    GhProxyOrg,
    HkGhProxyOrg,
    CdnGhProxyOrg,
    EdgeOneGhProxyOrg,
    V6GhProxyOrg,
    GhProxyCom,
    WgetLa,
    GhProxyNet,
}

impl UpdateMirror {
    pub const ALL: [Self; 9] = [
        Self::GhProxyOrg,
        Self::HkGhProxyOrg,
        Self::CdnGhProxyOrg,
        Self::EdgeOneGhProxyOrg,
        Self::V6GhProxyOrg,
        Self::GhProxyCom,
        Self::WgetLa,
        Self::GhProxyNet,
        Self::Direct,
    ];

    pub const fn id(self) -> &'static str {
        match self {
            Self::Direct => "direct",
            Self::GhProxyOrg => "gh-proxy-org",
            Self::HkGhProxyOrg => "hk-gh-proxy-org",
            Self::CdnGhProxyOrg => "cdn-gh-proxy-org",
            Self::EdgeOneGhProxyOrg => "edgeone-gh-proxy-org",
            Self::V6GhProxyOrg => "v6-gh-proxy-org",
            Self::GhProxyCom => "gh-proxy-com",
            Self::WgetLa => "wget-la",
            Self::GhProxyNet => "ghproxy-net",
        }
    }

    pub fn from_id(id: &str) -> Self {
        match id {
            "direct" => Self::Direct,
            "gh-proxy-org" => Self::GhProxyOrg,
            "hk-gh-proxy-org" => Self::HkGhProxyOrg,
            "cdn-gh-proxy-org" => Self::CdnGhProxyOrg,
            "edgeone-gh-proxy-org" => Self::EdgeOneGhProxyOrg,
            "v6-gh-proxy-org" => Self::V6GhProxyOrg,
            "gh-proxy-com" => Self::GhProxyCom,
            "wget-la" => Self::WgetLa,
            "ghproxy-net" => Self::GhProxyNet,
            _ => Self::default(),
        }
    }

    pub const fn host(self) -> Option<&'static str> {
        match self {
            Self::Direct => None,
            Self::GhProxyOrg => Some("gh-proxy.org"),
            Self::HkGhProxyOrg => Some("hk.gh-proxy.org"),
            Self::CdnGhProxyOrg => Some("cdn.gh-proxy.org"),
            Self::EdgeOneGhProxyOrg => Some("edgeone.gh-proxy.org"),
            Self::V6GhProxyOrg => Some("v6.gh-proxy.org"),
            Self::GhProxyCom => Some("gh-proxy.com"),
            Self::WgetLa => Some("wget.la"),
            Self::GhProxyNet => Some("ghproxy.net"),
        }
    }

    pub const fn prefix(self) -> Option<&'static str> {
        match self {
            Self::Direct => None,
            Self::GhProxyOrg => Some("https://gh-proxy.org/"),
            Self::HkGhProxyOrg => Some("https://hk.gh-proxy.org/"),
            Self::CdnGhProxyOrg => Some("https://cdn.gh-proxy.org/"),
            Self::EdgeOneGhProxyOrg => Some("https://edgeone.gh-proxy.org/"),
            Self::V6GhProxyOrg => Some("https://v6.gh-proxy.org/"),
            Self::GhProxyCom => Some("https://gh-proxy.com/"),
            Self::WgetLa => Some("https://wget.la/"),
            Self::GhProxyNet => Some("https://ghproxy.net/"),
        }
    }

    /// Rewrites an official GitHub HTTPS URL through the selected mirror.
    /// Non-GitHub URLs (such as loopback test servers) are left untouched.
    pub fn rewrite(self, url: &str) -> String {
        match self.prefix() {
            Some(prefix) if url.starts_with("https://github.com/") => format!("{prefix}{url}"),
            _ => url.to_owned(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Page {
    #[default]
    #[serde(alias = "Studio")]
    Home,
    Proxy,
    Files,
    Links,
    Rules,
    Logs,
    Test,
    Settings,
}

/// Renderer frontend. `#[serde(default)]` on the field keeps older
/// `files.json` files (without the key) loading as NSH.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UiBackend {
    #[default]
    Nsh,
    Cpui,
}

impl UiBackend {
    pub fn from_id(id: &str) -> Option<Self> {
        match id {
            "nsh" => Some(Self::Nsh),
            "cpui" => Some(Self::Cpui),
            _ => None,
        }
    }
    pub const fn id(self) -> &'static str {
        match self {
            Self::Nsh => "nsh",
            Self::Cpui => "cpui",
        }
    }
}

pub const ACCENT_PRESETS: [u32; 8] = [
    0x2f63d0, // Default Royal Blue
    0x00bcdf, // Cyan Blue
    0x6366f1, // Indigo
    0x8b5cf6, // Violet
    0xec4899, // Rose Pink
    0xf97316, // Coral Orange
    0x10b981, // Emerald
    0x64748b, // Slate
];

pub fn parse_accent_hex(raw: &str) -> Option<u32> {
    let s = raw.trim();
    let s = s.strip_prefix('#').unwrap_or(s);
    let s = s
        .strip_prefix("0x")
        .or_else(|| s.strip_prefix("0X"))
        .unwrap_or(s);
    if s.len() == 3 {
        let b = s.as_bytes();
        let expanded = format!(
            "{0}{0}{1}{1}{2}{2}",
            b[0] as char, b[1] as char, b[2] as char
        );
        return u32::from_str_radix(&expanded, 16)
            .ok()
            .map(|v| v & 0x00ff_ffff);
    }
    if s.len() == 6 {
        return u32::from_str_radix(s, 16).ok().map(|v| v & 0x00ff_ffff);
    }
    None
}

pub fn format_accent_hex(rgb: u32) -> String {
    format!("#{:06X}", rgb & 0x00ff_ffff)
}

pub const SHORTCUT_MAX_LEN: usize = 36;

/// System-wide shortcut actions whose keystrokes users can customize.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShortcutAction {
    Show,
    System,
    Tun,
    NextMode,
}

impl ShortcutAction {
    pub const ALL: [Self; 4] = [Self::Show, Self::System, Self::Tun, Self::NextMode];

    pub const fn id(self) -> &'static str {
        match self {
            Self::Show => "show",
            Self::System => "system",
            Self::Tun => "tun",
            Self::NextMode => "next_mode",
        }
    }

    pub const fn index(self) -> usize {
        match self {
            Self::Show => 0,
            Self::System => 1,
            Self::Tun => 2,
            Self::NextMode => 3,
        }
    }

    pub const fn default_key(self) -> &'static str {
        match self {
            Self::Show => "ctrl+alt+c",
            Self::System => "ctrl+alt+p",
            Self::Tun => "ctrl+alt+t",
            Self::NextMode => "ctrl+alt+m",
        }
    }
}

/// Fixed-capacity ASCII keystroke text (e.g. `"ctrl+alt+c"`, or `""` when unbound).
/// Keeps `Preferences` and `Change` `Copy`.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct ShortcutKey {
    buf: [u8; SHORTCUT_MAX_LEN],
    len: u8,
}

impl ShortcutKey {
    pub const EMPTY: Self = Self {
        buf: [0; SHORTCUT_MAX_LEN],
        len: 0,
    };

    pub const fn from_static(s: &'static str) -> Self {
        let bytes = s.as_bytes();
        assert!(bytes.len() <= SHORTCUT_MAX_LEN);
        let mut buf = [0u8; SHORTCUT_MAX_LEN];
        let mut i = 0;
        while i < bytes.len() {
            buf[i] = bytes[i];
            i += 1;
        }
        Self {
            buf,
            len: bytes.len() as u8,
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Some(Self::EMPTY);
        }
        if !trimmed.is_ascii() || trimmed.len() > SHORTCUT_MAX_LEN {
            return None;
        }
        let mut buf = [0u8; SHORTCUT_MAX_LEN];
        for (i, b) in trimmed.bytes().enumerate() {
            buf[i] = b.to_ascii_lowercase();
        }
        Some(Self {
            buf,
            len: trimmed.len() as u8,
        })
    }

    pub fn as_str(&self) -> &str {
        std::str::from_utf8(&self.buf[..usize::from(self.len)]).unwrap_or("")
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
}

impl Default for ShortcutKey {
    fn default() -> Self {
        Self::EMPTY
    }
}

impl std::fmt::Debug for ShortcutKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("ShortcutKey").field(&self.as_str()).finish()
    }
}

impl Serialize for ShortcutKey {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for ShortcutKey {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        // Treat invalid or oversized strings in old/edited files as unbound rather than failing load.
        Ok(Self::parse(&raw).unwrap_or(Self::EMPTY))
    }
}

/// Custom global keystroke assigned to each app-level action.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ShortcutBindings {
    pub show: ShortcutKey,
    pub system: ShortcutKey,
    pub tun: ShortcutKey,
    pub next_mode: ShortcutKey,
}

impl Default for ShortcutBindings {
    fn default() -> Self {
        Self {
            show: ShortcutKey::from_static(ShortcutAction::Show.default_key()),
            system: ShortcutKey::from_static(ShortcutAction::System.default_key()),
            tun: ShortcutKey::from_static(ShortcutAction::Tun.default_key()),
            next_mode: ShortcutKey::from_static(ShortcutAction::NextMode.default_key()),
        }
    }
}

impl ShortcutBindings {
    pub fn get(self, action: ShortcutAction) -> ShortcutKey {
        match action {
            ShortcutAction::Show => self.show,
            ShortcutAction::System => self.system,
            ShortcutAction::Tun => self.tun,
            ShortcutAction::NextMode => self.next_mode,
        }
    }

    pub fn set(&mut self, action: ShortcutAction, key: ShortcutKey) {
        match action {
            ShortcutAction::Show => self.show = key,
            ShortcutAction::System => self.system = key,
            ShortcutAction::Tun => self.tun = key,
            ShortcutAction::NextMode => self.next_mode = key,
        }
    }

    pub fn is_default(self) -> bool {
        self == Self::default()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub dashboard: Dashboard,
    pub dark: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub accent: Option<u32>,
    pub page: Page,
    pub mixed_port: Option<NonZeroU16>,
    pub fallback: bool,
    pub fail_closed: bool,
    pub secure_dns: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vault: Option<[u8; 16]>,
    #[cfg(any(unix, all(test, windows)))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub previous_vault: Option<[u8; 16]>,
    pub startup_proxy: bool,
    pub startup_tun: bool,
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    pub tun_authorized: bool,
    pub startup_running: bool,
    pub auto_update_check: bool,
    pub update_channel: UpdateChannel,
    pub update_mirror: UpdateMirror,
    pub core_log: crate::logs::Level,
    pub probe_target: crate::proxy::ProbeTarget,
    pub probe_timeout_ms: u16,
    pub allow_lan: bool,
    pub language: crate::i18n::Language,
    pub global_shortcuts: bool,
    pub shortcuts: ShortcutBindings,
    /// Restart a core that exits on its own.
    pub auto_restart: bool,
    pub geo_days: u8,
    /// Start with only the tray icon; opening the app again shows the window.
    pub silent_start: bool,
    /// macOS: keep the Dock icon visible after the window is closed to the menu bar.
    pub keep_in_dock: bool,
    /// `false` blocks IPv6 connections and AAAA lookups whatever the subscription says.
    pub ipv6: bool,
    /// Enables HTTP/TLS/QUIC domain sniffing for all profiles even without site-specific rules.
    pub sniffer: bool,
    /// Settings page renders every group as an open card instead of collapsible cards.
    pub settings_cards: bool,
    /// Bitmask of expanded groups in the Settings page fold view.
    pub settings_open: u16,
    /// Renderer frontend chosen in Settings; changes take effect on the
    /// next frontend relaunch and never restart the core or networking.
    #[serde(default)]
    pub ui_backend: UiBackend,
    /// Proxy page renders nodes as full-width list rows instead of multi-column cards.
    pub node_list_view: bool,
    /// Shell syntax used when copying proxy environment variables from the tray.
    pub env_type: EnvType,
    /// Local read-only MCP HTTP server (`127.0.0.1`) for AI tools.
    #[serde(default)]
    pub mcp_enabled: bool,
    /// Port for the local read-only MCP server (`0` = automatic).
    #[serde(default)]
    pub mcp_port: u16,
}

impl Preferences {
    pub fn probe(&self) -> crate::proxy::Probe {
        crate::proxy::Probe::new(self.probe_target, self.probe_timeout_ms)
    }
    /// Drops the state the service records on its own after start, stop and takeover
    /// switches, so only choices the user made remain comparable.
    pub fn chosen(mut self) -> Self {
        self.startup_proxy = false;
        self.startup_tun = false;
        self.startup_running = false;
        #[cfg(any(unix, all(test, windows)))]
        {
            self.previous_vault = None;
        }
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        {
            self.tun_authorized = false;
        }
        self
    }
    /// Network-only reset on mobile. Keep scheduled jobs, storage, appearance,
    /// update settings, startup intent and the encrypted subscription vault.
    pub(crate) fn reset_mobile_network(&mut self) {
        let defaults = Self::default();
        self.mixed_port = defaults.mixed_port;
        self.fallback = defaults.fallback;
        self.secure_dns = defaults.secure_dns;
        self.ipv6 = defaults.ipv6;
        self.sniffer = defaults.sniffer;
        self.auto_restart = defaults.auto_restart;
        self.probe_target = defaults.probe_target;
        self.probe_timeout_ms = defaults.probe_timeout_ms;
    }
    /// Defaults for the user's choices. Keeps what the service recorded on its
    /// own and the vault key, which still seals the saved subscription links.
    fn reset(self) -> Self {
        Self {
            vault: self.vault,
            #[cfg(any(unix, all(test, windows)))]
            previous_vault: self.previous_vault,
            startup_proxy: self.startup_proxy,
            startup_tun: self.startup_tun,
            #[cfg(any(target_os = "macos", target_os = "linux"))]
            tun_authorized: self.tun_authorized,
            startup_running: self.startup_running,
            ..Self::default()
        }
    }
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            dashboard: Dashboard::default(),
            dark: None,
            accent: None,
            page: Page::Home,
            mixed_port: None,
            fallback: true,
            fail_closed: false,
            secure_dns: false,
            vault: None,
            #[cfg(any(unix, all(test, windows)))]
            previous_vault: None,
            startup_proxy: cfg!(windows),
            startup_tun: false,
            #[cfg(any(target_os = "macos", target_os = "linux"))]
            tun_authorized: false,
            startup_running: true,
            auto_update_check: true,
            update_channel: UpdateChannel::Stable,
            update_mirror: UpdateMirror::default(),
            core_log: crate::logs::Level::default(),
            probe_target: crate::proxy::ProbeTarget::default(),
            probe_timeout_ms: 3500,
            allow_lan: false,
            language: crate::i18n::Language::SYSTEM,
            global_shortcuts: false,
            shortcuts: ShortcutBindings::default(),
            auto_restart: true,
            geo_days: 7,
            silent_start: false,
            keep_in_dock: false,
            ipv6: false,
            sniffer: false,
            settings_cards: false,
            settings_open: DEFAULT_SETTINGS_OPEN,
            ui_backend: UiBackend::Nsh,
            node_list_view: false,
            env_type: EnvType::default(),
            mcp_enabled: false,
            mcp_port: 0,
        }
    }
}

/// General (0) and About (9) are expanded on a fresh profile.
pub const DEFAULT_SETTINGS_OPEN: u16 = (1 << 0) | (1 << 9);
const SETTINGS_SECTIONS: u32 = 10;

#[derive(Clone, Copy, Serialize, Deserialize)]
pub enum Change {
    Dashboard(Dashboard),
    Theme(Option<bool>),
    Accent(Option<u32>),
    Open(Page),
    MixedPort(Option<NonZeroU16>),
    Fallback(bool),
    FailClosed(bool),
    SecureDns(bool),
    #[cfg(any(unix, all(test, windows)))]
    Vault(Option<[u8; 16]>),
    StartupProxy(bool),
    AutoUpdateCheck(bool),
    UpdateChannel(UpdateChannel),
    UpdateMirror(UpdateMirror),
    CoreLog(crate::logs::Level),
    Probe(crate::proxy::ProbeTarget, u16),
    AllowLan(bool),
    Language(crate::i18n::Language),
    GlobalShortcuts(bool),
    Shortcut(ShortcutAction, ShortcutKey),
    ResetShortcuts,
    AutoRestart(bool),
    GeoDays(u8),
    SilentStart(bool),
    KeepInDock(bool),
    Ipv6(bool),
    Sniffer(bool),
    SettingsCards(bool),
    SettingsOpen(u16),
    UiBackend(UiBackend),
    NodeListView(bool),
    EnvType(EnvType),
    McpEnabled(bool),
    McpPort(u16),
    /// Every choice on the settings page back to its default.
    Reset,
}
impl Preferences {
    pub fn apply(&mut self, change: Change) {
        match change {
            Change::Dashboard(v) => self.dashboard = v,
            Change::Theme(v) => self.dark = v,
            Change::Accent(v) => self.accent = v.map(|rgb| rgb & 0x00ff_ffff),
            Change::Open(v) => self.page = v,
            Change::MixedPort(v) => self.mixed_port = v,
            Change::Fallback(v) => self.fallback = v,
            Change::FailClosed(v) => self.fail_closed = v,
            Change::SecureDns(v) => self.secure_dns = v,
            #[cfg(any(unix, all(test, windows)))]
            Change::Vault(id) => {
                self.previous_vault = if id.is_none() { self.vault } else { None };
                self.vault = id;
            }
            Change::StartupProxy(v) => self.startup_proxy = v,
            Change::AutoUpdateCheck(v) => self.auto_update_check = v,
            Change::UpdateChannel(v) => self.update_channel = v,
            Change::UpdateMirror(v) => self.update_mirror = v,
            Change::CoreLog(v) => self.core_log = v,
            Change::AllowLan(v) => self.allow_lan = v,
            Change::Language(v) => self.language = v,
            Change::GlobalShortcuts(v) => self.global_shortcuts = v,
            Change::Shortcut(action, key) => self.shortcuts.set(action, key),
            Change::ResetShortcuts => self.shortcuts = ShortcutBindings::default(),
            Change::AutoRestart(v) => self.auto_restart = v,
            Change::GeoDays(days) => self.geo_days = days,
            Change::SilentStart(v) => self.silent_start = v,
            Change::KeepInDock(v) => self.keep_in_dock = v,
            Change::Ipv6(v) => self.ipv6 = v,
            Change::Sniffer(v) => self.sniffer = v,
            Change::SettingsCards(v) => self.settings_cards = v,
            // Backups may carry extra bits; only known sections are expanded.
            Change::SettingsOpen(v) => self.settings_open = v & ((1 << SETTINGS_SECTIONS) - 1),
            Change::UiBackend(v) => self.ui_backend = v,
            Change::NodeListView(v) => self.node_list_view = v,
            Change::EnvType(v) => self.env_type = v,
            Change::McpEnabled(v) => self.mcp_enabled = v,
            Change::McpPort(v) => self.mcp_port = v,
            Change::Reset => *self = self.reset(),
            Change::Probe(target, ms) => {
                self.probe_target = target;
                // Backups may carry any value; the picker only offers the presets.
                self.probe_timeout_ms = crate::proxy::PROBE_TIMEOUTS
                    .into_iter()
                    .min_by_key(|t| t.abs_diff(ms))
                    .unwrap_or(ms);
            }
        }
    }
}

/// Shell format used by the tray "Copy env command" action.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EnvType {
    PowerShell,
    Cmd,
    Bash,
}

impl EnvType {
    pub const ALL: [Self; 3] = [Self::PowerShell, Self::Cmd, Self::Bash];

    pub const fn label(self) -> &'static str {
        match self {
            Self::PowerShell => "PowerShell",
            Self::Cmd => "CMD",
            Self::Bash => "Bash",
        }
    }
}

impl Default for EnvType {
    fn default() -> Self {
        if cfg!(windows) {
            Self::PowerShell
        } else {
            Self::Bash
        }
    }
}

/// Home system-proxy/TUN switch presentation, chosen in the card editor.
/// Files saved before this field existed deserialize to `Compact`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProxySwitchStyle {
    /// A: borderless label with the standard toggle track.
    Standard,
    /// B: small rounded icon button; lit with a check while on.
    #[default]
    Compact,
    /// C: borderless icon, name and status line; the whole block is the target.
    Detailed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Dashboard {
    pub traffic: bool,
    pub subscription: bool,
    pub groups: bool,
    pub sites: bool,
    pub ip: bool,
    pub proxy_switch_style: ProxySwitchStyle,
}
impl Default for Dashboard {
    fn default() -> Self {
        Self {
            traffic: true,
            subscription: true,
            groups: true,
            sites: true,
            ip: true,
            proxy_switch_style: ProxySwitchStyle::Compact,
        }
    }
}

#[cfg(test)]
#[test]
fn dashboard_defaults_and_roundtrip() {
    let mut prefs: Preferences = serde_json::from_str("{}").unwrap();
    assert_eq!(prefs.dashboard, Dashboard::default());
    // Files predating the style field keep the compact buttons.
    let legacy: Dashboard = serde_json::from_str(r#"{"traffic":true,"ip":false}"#).unwrap();
    assert_eq!(legacy.proxy_switch_style, ProxySwitchStyle::Compact);
    assert!(!legacy.ip);
    // Legacy files with `protection` set to true, false, or absent all load cleanly
    // while preserving the remaining preferences.
    for raw in [
        r#"{"traffic":false,"subscription":true,"groups":false,"sites":true,"ip":false,"protection":true,"proxy_switch_style":"detailed"}"#,
        r#"{"traffic":false,"subscription":true,"groups":false,"sites":true,"ip":false,"protection":false,"proxy_switch_style":"detailed"}"#,
        r#"{"traffic":false,"subscription":true,"groups":false,"sites":true,"ip":false,"proxy_switch_style":"detailed"}"#,
    ] {
        let loaded: Dashboard = serde_json::from_str(raw).unwrap();
        assert!(!loaded.traffic);
        assert!(loaded.subscription);
        assert!(!loaded.groups);
        assert!(loaded.sites);
        assert!(!loaded.ip);
        assert_eq!(loaded.proxy_switch_style, ProxySwitchStyle::Detailed);
    }
    for style in [
        ProxySwitchStyle::Standard,
        ProxySwitchStyle::Compact,
        ProxySwitchStyle::Detailed,
    ] {
        let layout = Dashboard {
            proxy_switch_style: style,
            ..Default::default()
        };
        let loaded: Dashboard =
            serde_json::from_slice(&serde_json::to_vec(&layout).unwrap()).unwrap();
        assert_eq!(loaded, layout, "{style:?} must roundtrip");
    }
    let layout = Dashboard {
        ip: false,
        traffic: false,
        ..Default::default()
    };
    prefs.apply(Change::Dashboard(layout));
    let loaded: Preferences = serde_json::from_slice(&serde_json::to_vec(&prefs).unwrap()).unwrap();
    assert_eq!(loaded.dashboard, layout);
}

#[cfg(test)]
#[test]
fn shortcuts_default_off_roundtrip_and_reset() {
    let mut prefs: Preferences = serde_json::from_str("{}").unwrap();
    assert!(!prefs.global_shortcuts);
    assert_eq!(prefs.shortcuts, ShortcutBindings::default());
    assert_eq!(
        prefs.shortcuts.get(ShortcutAction::Show).as_str(),
        "ctrl+alt+c"
    );
    assert!(prefs.shortcuts.is_default());

    let custom = ShortcutKey::parse("Ctrl+Shift+O").unwrap();
    assert_eq!(custom.as_str(), "ctrl+shift+o");
    prefs.apply(Change::GlobalShortcuts(true));
    prefs.apply(Change::Shortcut(ShortcutAction::Show, custom));
    prefs.apply(Change::Shortcut(ShortcutAction::Tun, ShortcutKey::EMPTY));
    assert!(!prefs.shortcuts.is_default());

    let loaded: Preferences = serde_json::from_slice(&serde_json::to_vec(&prefs).unwrap()).unwrap();
    assert!(loaded.global_shortcuts);
    assert_eq!(
        loaded.shortcuts.get(ShortcutAction::Show).as_str(),
        "ctrl+shift+o"
    );
    assert!(loaded.shortcuts.get(ShortcutAction::Tun).is_empty());

    // Corrupted / oversized shortcut values fall back to empty without breaking load.
    let bad: Preferences = serde_json::from_str(
        r#"{"shortcuts":{"show":"ctrl+alt+shift+cmd+super+definitely_too_long_to_fit_here"}}"#,
    )
    .unwrap();
    assert!(bad.shortcuts.show.is_empty());
    assert_eq!(bad.shortcuts.system.as_str(), "ctrl+alt+p");

    prefs.apply(Change::ResetShortcuts);
    assert_eq!(prefs.shortcuts, ShortcutBindings::default());
    prefs.apply(Change::Shortcut(ShortcutAction::Show, custom));
    prefs.apply(Change::Reset);
    assert!(!prefs.global_shortcuts);
    assert_eq!(prefs.shortcuts, ShortcutBindings::default());
}

#[cfg(test)]
#[test]
fn mobile_network_reset_preserves_update_jobs_and_vault() {
    let mut p = Preferences {
        mixed_port: std::num::NonZeroU16::new(10025),
        fallback: false,
        secure_dns: true,
        sniffer: true,
        ipv6: true,
        probe_timeout_ms: 8000,
        auto_restart: false,
        geo_days: 0,
        auto_update_check: false,
        startup_running: false,
        startup_tun: true,
        vault: Some([42; 16]),
        ..Default::default()
    };
    p.reset_mobile_network();
    let expected = Preferences {
        geo_days: 0,
        auto_update_check: false,
        startup_running: false,
        startup_tun: true,
        vault: Some([42; 16]),
        ..Default::default()
    };
    assert!(p == expected);
}

#[test]
fn reset_keeps_recorded_state_and_vault() {
    let mut prefs = Preferences {
        dark: Some(true),
        mixed_port: NonZeroU16::new(8001),
        allow_lan: true,
        silent_start: true,
        keep_in_dock: true,
        ipv6: false,
        vault: Some([7; 16]),
        startup_proxy: true,
        startup_tun: true,
        startup_running: false,
        ..Default::default()
    };
    prefs.apply(Change::Reset);
    assert_eq!(
        prefs,
        Preferences {
            vault: Some([7; 16]),
            startup_proxy: true,
            startup_tun: true,
            startup_running: false,
            ..Default::default()
        }
    );
    let old: Preferences = serde_json::from_str(r#"{"auto_restart":false}"#).unwrap();
    assert_eq!(old.geo_days, 7);
    assert!(!old.ipv6 && !old.silent_start && !old.keep_in_dock);
    assert!(!old.settings_cards && old.settings_open == DEFAULT_SETTINGS_OPEN);
}

#[cfg(test)]
#[test]
fn settings_view_roundtrips_and_masks_unknown_sections() {
    let mut prefs = Preferences::default();
    prefs.apply(Change::SettingsCards(true));
    prefs.apply(Change::SettingsOpen(u16::MAX));
    assert!(prefs.settings_cards);
    assert_eq!(prefs.settings_open, (1 << 10) - 1);
    let loaded: Preferences = serde_json::from_slice(&serde_json::to_vec(&prefs).unwrap()).unwrap();
    assert_eq!(loaded.settings_cards, prefs.settings_cards);
    assert_eq!(loaded.settings_open, prefs.settings_open);
    prefs.apply(Change::Reset);
    assert!(!prefs.settings_cards);
    assert_eq!(prefs.settings_open, DEFAULT_SETTINGS_OPEN);
}

#[cfg(test)]
#[test]
fn accent_hex_parse_and_roundtrip() {
    assert_eq!(parse_accent_hex("#38bdf8"), Some(0x38BDF8));
    assert_eq!(parse_accent_hex("38BDF8"), Some(0x38BDF8));
    assert_eq!(parse_accent_hex("#abc"), Some(0xAABBCC));
    assert_eq!(parse_accent_hex("#ab"), None);
    assert_eq!(parse_accent_hex("#zzzzzz"), None);
    assert_eq!(format_accent_hex(0x00A854), "#00A854");

    let mut prefs = Preferences::default();
    prefs.apply(Change::Accent(Some(0x138AE6)));
    let loaded: Preferences = serde_json::from_slice(&serde_json::to_vec(&prefs).unwrap()).unwrap();
    assert_eq!(loaded.accent, Some(0x138AE6));
    prefs.apply(Change::Reset);
    assert_eq!(prefs.accent, None);
}

#[cfg(test)]
#[test]
fn update_mirror_defaults_roundtrips_and_rewrites_github_only() {
    assert_eq!(UpdateMirror::default(), UpdateMirror::GhProxyOrg);
    let release = "https://github.com/ClashLite/Clash-Lite/releases/download/v0.6.0/pkg.zip";
    let loopback = "http://127.0.0.1:8080/releases/download/v0.6.0/pkg.zip";
    for mirror in UpdateMirror::ALL {
        assert_eq!(UpdateMirror::from_id(mirror.id()), mirror);
        assert_eq!(mirror.rewrite(loopback), loopback);
        if let Some(prefix) = mirror.prefix() {
            assert_eq!(mirror.rewrite(release), format!("{prefix}{release}"));
            assert!(mirror.host().is_some());
        } else {
            assert_eq!(mirror.rewrite(release), release);
            assert_eq!(mirror.host(), None);
        }
    }
    assert_eq!(UpdateMirror::from_id("unknown"), UpdateMirror::GhProxyOrg);

    let legacy: Preferences = serde_json::from_str("{}").unwrap();
    assert_eq!(legacy.update_mirror, UpdateMirror::GhProxyOrg);

    let mut prefs = Preferences::default();
    prefs.apply(Change::UpdateMirror(UpdateMirror::WgetLa));
    let loaded: Preferences = serde_json::from_slice(&serde_json::to_vec(&prefs).unwrap()).unwrap();
    assert_eq!(loaded.update_mirror, UpdateMirror::WgetLa);
    prefs.apply(Change::Reset);
    assert_eq!(prefs.update_mirror, UpdateMirror::GhProxyOrg);
}

#[cfg(test)]
#[test]
fn older_ui_font_preferences_still_load() {
    for stored in [
        r#"{"ui_font":"misans"}"#,
        r#"{"ui_font":"macos"}"#,
        r#"{"ui_font":"inter"}"#,
        r#"{"ui_font":"unknown"}"#,
    ] {
        let mut prefs: Preferences = serde_json::from_str(stored).unwrap();
        assert!(!serde_json::to_string(&prefs).unwrap().contains("ui_font"));
        prefs.apply(Change::Reset);
        assert!(!serde_json::to_string(&prefs).unwrap().contains("ui_font"));
    }
}
