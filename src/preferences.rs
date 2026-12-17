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
    pub startup_tun: bool,
    pub startup_running: bool,
    pub auto_update_check: bool,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            dark: None,
            page: Page::Home,
            mixed_port: None,
            fallback: true,
            startup_proxy: cfg!(windows),
            startup_tun: false,
            startup_running: true,
            auto_update_check: true,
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
        }
    }
}
