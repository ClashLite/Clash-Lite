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
