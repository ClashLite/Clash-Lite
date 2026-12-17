use serde::{Deserialize, Serialize};
use std::num::NonZeroU16;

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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum UserAgent {
    #[default]
    Concord,
    ClashVerge,
    Mihomo,
    FlClash,
    Clash,
}

impl UserAgent {
    pub const ALL: [Self; 5] = [
        Self::Concord,
        Self::ClashVerge,
        Self::Mihomo,
        Self::FlClash,
        Self::Clash,
    ];
    pub const fn label(self) -> &'static str {
        match self {
            Self::Concord => "Concord（默认）",
            Self::ClashVerge => "Clash Verge",
            Self::Mihomo => "Mihomo / Clash.Meta",
            Self::FlClash => "FlClash",
            Self::Clash => "Clash",
        }
    }
    pub const fn header(self) -> &'static str {
        match self {
            Self::Concord => "Clash-Lite/Concord",
            Self::ClashVerge => "clash-verge/v2.6.0",
            Self::Mihomo => "clash.meta",
            Self::FlClash => "FlClash/v0.9.6 clash-verge",
            Self::Clash => "Clash",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub dark: Option<bool>,
    pub page: Page,
    pub mixed_port: Option<NonZeroU16>,
    pub fallback: bool,
    pub startup_proxy: bool,
    pub auto_update_check: bool,
    pub allow_lan: bool,
    pub ipv6: Option<bool>,
    pub custom_dns: bool,
    pub providers: bool,
    pub listeners: bool,
    pub user_agent: UserAgent,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            dark: None,
            page: Page::Home,
            mixed_port: None,
            fallback: true,
            startup_proxy: cfg!(windows),
            auto_update_check: true,
            allow_lan: false,
            ipv6: None,
            custom_dns: true,
            providers: true,
            listeners: true,
            user_agent: UserAgent::Concord,
        }
    }
}

#[derive(Clone, Copy, Serialize, Deserialize)]
pub enum Change {
    Theme(Option<bool>),
    Open(Page),
    MixedPort(Option<NonZeroU16>),
    Fallback(bool),
    StartupProxy(bool),
    AutoUpdateCheck(bool),
    AllowLan(bool),
    Ipv6(Option<bool>),
    CustomDns(bool),
    Providers(bool),
    Listeners(bool),
    UserAgent(UserAgent),
}
impl Preferences {
    pub fn apply(&mut self, change: Change) {
        match change {
            Change::Theme(v) => self.dark = v,
            Change::Open(v) => self.page = v,
            Change::MixedPort(v) => self.mixed_port = v,
            Change::Fallback(v) => self.fallback = v,
            Change::StartupProxy(v) => self.startup_proxy = v,
            Change::AutoUpdateCheck(v) => self.auto_update_check = v,
            Change::AllowLan(v) => self.allow_lan = v,
            Change::Ipv6(v) => self.ipv6 = v,
            Change::CustomDns(v) => self.custom_dns = v,
            Change::Providers(v) => self.providers = v,
            Change::Listeners(v) => self.listeners = v,
            Change::UserAgent(v) => self.user_agent = v,
        }
    }
    pub fn core_changed(&self, other: &Self) -> bool {
        self.mixed_port != other.mixed_port
            || self.allow_lan != other.allow_lan
            || self.ipv6 != other.ipv6
            || self.custom_dns != other.custom_dns
            || self.providers != other.providers
            || self.listeners != other.listeners
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_agent_defaults_to_concord_and_applies() {
        let mut prefs: Preferences = serde_json::from_str("{}").unwrap();
        assert_eq!(prefs.user_agent, UserAgent::Concord);
        assert_eq!(prefs.user_agent.header(), "Clash-Lite/Concord");
        prefs.apply(Change::UserAgent(UserAgent::ClashVerge));
        assert_eq!(prefs.user_agent, UserAgent::ClashVerge);
        assert_eq!(prefs.user_agent.header(), "clash-verge/v2.6.0");
        assert!(!prefs.core_changed(&Preferences::default()));
    }
}
