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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Page {
    #[default]
    Home,
    Proxy,
    Files,
    Links,
    Rules,
    Logs,
    Test,
    Settings,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub dashboard: Dashboard,
    pub dark: Option<bool>,
    pub page: Page,
    pub mixed_port: Option<NonZeroU16>,
    pub fallback: bool,
    pub fail_closed: bool,
    pub secure_dns: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vault: Option<[u8; 16]>,
    #[cfg(unix)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub previous_vault: Option<[u8; 16]>,
    pub startup_proxy: bool,
    pub startup_tun: bool,
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    pub tun_authorized: bool,
    pub startup_running: bool,
    pub auto_update_check: bool,
    pub update_channel: UpdateChannel,
    pub core_log: crate::logs::Level,
    pub probe_target: crate::proxy::ProbeTarget,
    pub probe_timeout_ms: u16,
    pub allow_lan: bool,
    pub language: crate::i18n::Language,
    pub global_shortcuts: bool,
    /// Restart a core that exits on its own.
    pub auto_restart: bool,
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
        #[cfg(unix)]
        {
            self.previous_vault = None;
        }
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        {
            self.tun_authorized = false;
        }
        self
    }
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            dashboard: Dashboard::default(),
            dark: None,
            page: Page::Home,
            mixed_port: None,
            fallback: true,
            fail_closed: false,
            secure_dns: false,
            vault: None,
            #[cfg(unix)]
            previous_vault: None,
            startup_proxy: cfg!(windows),
            startup_tun: false,
            #[cfg(any(target_os = "macos", target_os = "linux"))]
            tun_authorized: false,
            startup_running: true,
            auto_update_check: true,
            update_channel: UpdateChannel::Stable,
            core_log: crate::logs::Level::default(),
            probe_target: crate::proxy::ProbeTarget::default(),
            probe_timeout_ms: 3500,
            allow_lan: false,
            language: crate::i18n::Language::SYSTEM,
            global_shortcuts: false,
            auto_restart: true,
        }
    }
}

#[derive(Clone, Copy, Serialize, Deserialize)]
pub enum Change {
    Dashboard(Dashboard),
    Theme(Option<bool>),
    Open(Page),
    MixedPort(Option<NonZeroU16>),
    Fallback(bool),
    FailClosed(bool),
    SecureDns(bool),
    #[cfg(unix)]
    Vault(Option<[u8; 16]>),
    StartupProxy(bool),
    AutoUpdateCheck(bool),
    UpdateChannel(UpdateChannel),
    CoreLog(crate::logs::Level),
    Probe(crate::proxy::ProbeTarget, u16),
    AllowLan(bool),
    Language(crate::i18n::Language),
    GlobalShortcuts(bool),
    AutoRestart(bool),
}
impl Preferences {
    pub fn apply(&mut self, change: Change) {
        match change {
            Change::Dashboard(v) => self.dashboard = v,
            Change::Theme(v) => self.dark = v,
            Change::Open(v) => self.page = v,
            Change::MixedPort(v) => self.mixed_port = v,
            Change::Fallback(v) => self.fallback = v,
            Change::FailClosed(v) => self.fail_closed = v,
            Change::SecureDns(v) => self.secure_dns = v,
            #[cfg(unix)]
            Change::Vault(id) => {
                self.previous_vault = if id.is_none() { self.vault } else { None };
                self.vault = id;
            }
            Change::StartupProxy(v) => self.startup_proxy = v,
            Change::AutoUpdateCheck(v) => self.auto_update_check = v,
            Change::UpdateChannel(v) => self.update_channel = v,
            Change::CoreLog(v) => self.core_log = v,
            // macOS confirms proxy ownership through a loopback-only listener.
            Change::AllowLan(v) => self.allow_lan = v && cfg!(not(target_os = "macos")),
            Change::Language(v) => self.language = v,
            Change::GlobalShortcuts(v) => self.global_shortcuts = v,
            Change::AutoRestart(v) => self.auto_restart = v,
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Dashboard {
    pub traffic: bool,
    pub subscription: bool,
    pub groups: bool,
    pub sites: bool,
    pub protection: bool,
    pub ip: bool,
    pub actions: bool,
}
impl Default for Dashboard {
    fn default() -> Self {
        Self {
            traffic: true,
            subscription: true,
            groups: true,
            sites: true,
            protection: true,
            ip: true,
            actions: true,
        }
    }
}

#[cfg(test)]
#[test]
fn dashboard_defaults_and_roundtrip() {
    let mut prefs: Preferences = serde_json::from_str("{}").unwrap();
    assert_eq!(prefs.dashboard, Dashboard::default());
    let layout = Dashboard {
        sites: false,
        traffic: false,
        ..Default::default()
    };
    prefs.apply(Change::Dashboard(layout));
    let loaded: Preferences = serde_json::from_slice(&serde_json::to_vec(&prefs).unwrap()).unwrap();
    assert_eq!(loaded.dashboard, layout);
}
