//! Stable semantic ids and accessibility labels shared by both frontends.
//! NSH tests (`ui::tests`) and CPUI tests (`ui_cpui::tests`) query widgets by
//! these ids/labels, so a rename here breaks both suites at once instead of
//! letting the two frontends drift apart.

use clashlite::preferences::Page;

/// The eight top-level pages in sidebar order, with their stable ids.
pub const PAGES: [(Page, &str); 8] = [
    (Page::Home, PAGE_HOME),
    (Page::Proxy, PAGE_PROXY),
    (Page::Files, PAGE_FILES),
    (Page::Links, PAGE_LINKS),
    (Page::Rules, PAGE_RULES),
    (Page::Logs, PAGE_LOGS),
    (Page::Test, PAGE_TEST),
    (Page::Settings, PAGE_SETTINGS),
];

pub const PAGE_HOME: &str = "page-home";
pub const PAGE_PROXY: &str = "page-proxy";
pub const PAGE_FILES: &str = "page-files";
pub const PAGE_LINKS: &str = "page-links";
pub const PAGE_RULES: &str = "page-rules";
pub const PAGE_LOGS: &str = "page-logs";
pub const PAGE_TEST: &str = "page-test";
pub const PAGE_SETTINGS: &str = "page-settings";

pub const fn page_id(page: Page) -> &'static str {
    match page {
        Page::Home => PAGE_HOME,
        Page::Proxy => PAGE_PROXY,
        Page::Files => PAGE_FILES,
        Page::Links => PAGE_LINKS,
        Page::Rules => PAGE_RULES,
        Page::Logs => PAGE_LOGS,
        Page::Test => PAGE_TEST,
        Page::Settings => PAGE_SETTINGS,
    }
}

pub fn page_from_id(id: &str) -> Option<Page> {
    PAGES
        .iter()
        .find(|(_, page_id)| *page_id == id)
        .map(|(page, _)| *page)
}

/// Settings tabs (all six) in display order.
pub const SETTINGS_TABS: [&str; 6] = [
    SETTINGS_TAB_GENERAL,
    SETTINGS_TAB_NETWORK,
    SETTINGS_TAB_SECURITY,
    SETTINGS_TAB_DATA,
    SETTINGS_TAB_ADVANCED,
    SETTINGS_TAB_ABOUT,
];

pub const SETTINGS_TAB_GENERAL: &str = "settings-tab-general";
pub const SETTINGS_TAB_NETWORK: &str = "settings-tab-network";
pub const SETTINGS_TAB_SECURITY: &str = "settings-tab-security";
pub const SETTINGS_TAB_DATA: &str = "settings-tab-data";
pub const SETTINGS_TAB_ADVANCED: &str = "settings-tab-advanced";
pub const SETTINGS_TAB_ABOUT: &str = "settings-tab-about";

// Engine switching (Settings -> General).
pub const UI_ENGINE_SEGMENTED: &str = "ui-engine";
pub const UI_ENGINE_NSH: &str = "ui-engine-nsh";
pub const UI_ENGINE_CPUI: &str = "ui-engine-cpui";
pub const UI_ENGINE_SWITCH_NOW: &str = "ui-engine-switch-now";
pub const UI_ENGINE_NSH_LABEL: &str = "NSH";
pub const UI_ENGINE_CPUI_LABEL: &str = "CPUI";

// Shell controls.
pub const SIDEBAR_TOGGLE: &str = "sidebar-toggle";
pub const TOAST_LAYER: &str = "toast-layer";

// Key network/DNS controls whose ids both frontends must keep stable.
pub const SYSTEM_PROXY_SWITCH: &str = "system-proxy-switch";
pub const TUN_SWITCH: &str = "tun-switch";
pub const DNS_MODE: &str = "dns-mode";
pub const DNS_NAMESERVER_FIELD: &str = "dns-nameserver-field";
pub const DNS_FALLBACK_FIELD: &str = "dns-fallback-field";
pub const DNS_POLICY_FIELD: &str = "dns-policy-field";
pub const DNS_FAKE_IP_FILTER_FIELD: &str = "dns-fake-ip-filter-field";
pub const BYPASS_FIELD: &str = "bypass-field";
pub const MIXED_PORT_FIELD: &str = "mixed-port-field";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_ids_round_trip_and_are_unique() {
        for (page, id) in PAGES {
            assert_eq!(page_id(page), id);
            assert_eq!(page_from_id(id), Some(page));
        }
        let mut seen: Vec<&str> = PAGES.iter().map(|(_, id)| *id).collect();
        seen.sort_unstable();
        seen.dedup();
        assert_eq!(seen.len(), PAGES.len());
    }

    #[test]
    fn settings_tabs_match_page_count() {
        assert_eq!(SETTINGS_TABS.len(), 6);
        assert_eq!(SETTINGS_TABS[0], SETTINGS_TAB_GENERAL);
        assert_eq!(SETTINGS_TABS[5], SETTINGS_TAB_ABOUT);
    }
}
