//! Shared settings search catalog and DNS/bypass counting helpers used by both
//! desktop frontends (`src/ui/` and `src/ui_cpui/`).

pub(crate) struct SearchEntry {
    pub(crate) tab: usize,
    pub(crate) section: &'static str,
    pub(crate) label: &'static str,
    pub(crate) keywords: &'static str,
}

/// Settings search index shared across NSH and CPUI. Frontend-specific entries
/// (`ui_engine` on CPUI, `sub_ua` on NSH) are gated by the boolean flags so
/// each frontend's search results remain unchanged.
pub(crate) fn search_entries(include_ui_engine: bool, include_sub_ua: bool) -> Vec<SearchEntry> {
    let t = clashlite::i18n::t();
    let st = &t.settings;
    let entry = |tab, section, label, keywords| SearchEntry {
        tab,
        section,
        label,
        keywords,
    };
    let mut v = vec![
        entry(0, st.section_appearance, st.basic.theme, st.basic.keywords),
        entry(
            0,
            st.section_appearance,
            st.basic.accent,
            st.basic.accent_keywords,
        ),
        entry(
            0,
            st.section_appearance,
            t.language.title,
            t.language.follow_system,
        ),
        entry(
            0,
            st.startup.title,
            st.startup.window_display,
            st.startup.keywords,
        ),
        entry(0, st.startup.title, st.system.login, st.startup.keywords),
        entry(
            0,
            st.startup.title,
            st.system.startup_proxy,
            st.startup.keywords,
        ),
        entry(
            0,
            st.startup.title,
            st.system.auto_restart,
            st.system.auto_restart_hint,
        ),
        #[cfg(target_os = "macos")]
        entry(
            0,
            st.startup.title,
            st.basic.dock_icon,
            st.basic.dock_icon_hint,
        ),
        entry(
            0,
            st.section_shortcuts,
            st.basic.shortcuts,
            st.basic.shortcuts_hint,
        ),
        entry(
            0,
            st.section_shortcuts,
            st.shortcuts.show,
            st.basic.shortcuts,
        ),
        entry(
            0,
            st.section_shortcuts,
            st.shortcuts.system,
            st.basic.shortcuts,
        ),
        entry(
            0,
            st.section_shortcuts,
            st.shortcuts.tun,
            st.basic.shortcuts,
        ),
        entry(
            0,
            st.section_shortcuts,
            st.shortcuts.next_mode,
            st.basic.shortcuts,
        ),
        entry(
            1,
            st.network.takeover,
            st.network.bypass,
            st.network.keywords,
        ),
        entry(1, st.network.takeover, t.studio.network, "dns tun"),
        entry(1, st.network.ports, st.network.port, st.network.keywords),
        entry(
            1,
            st.network.ports,
            st.network.fallback,
            st.network.fallback_hint,
        ),
        entry(
            1,
            st.network.ports,
            st.network.allow_lan,
            st.network.allow_lan_keywords,
        ),
        entry(1, st.network.ports, st.network.ipv6, "ipv6"),
        entry(
            1,
            st.network.ports,
            st.network.sniffer,
            st.network.sniffer_keywords,
        ),
        entry(
            2,
            st.security.title,
            st.system.fail_closed,
            st.security.keywords,
        ),
        entry(2, st.security.title, st.system.vault, st.system.keywords),
        entry(2, st.dns.title, st.system.secure_dns, "doh dot dns"),
        entry(2, st.dns.title, st.dns.custom, st.dns.keywords),
        entry(
            3,
            t.files.backup.title,
            t.studio.migration,
            t.studio.migration_keywords,
        ),
        entry(3, st.folders.title, t.tray.data_folder, "data profiles bin"),
        entry(3, t.geo.title, t.geo.title, "geoip geosite mmdb"),
        entry(
            4,
            t.groups.probe_settings,
            t.groups.probe_target,
            st.advanced.keywords,
        ),
        entry(
            4,
            st.advanced.view_config,
            st.advanced.view_config,
            "yaml config",
        ),
        entry(
            4,
            st.section_reset,
            st.advanced.reset,
            st.advanced.reset_keywords,
        ),
        entry(5, t.update.title, t.update.auto_check, t.update.keywords),
        entry(5, st.about.title, st.about.license, st.about.keywords),
    ];
    if include_ui_engine {
        v.insert(
            3,
            entry(
                0,
                st.section_appearance,
                st.basic.ui_engine,
                st.basic.ui_engine_keywords,
            ),
        );
    }
    if include_sub_ua {
        v.push(entry(
            1,
            st.network.traffic,
            st.network.sub_ua,
            st.network.sub_ua_keywords,
        ));
    }
    v
}

/// Effective resolution mode: 0 follow profile, 1 encrypted, 2 custom.
/// Custom wins when both legacy flags are on, matching `core::prepare`.
pub(crate) fn dns_mode_of(custom: bool, secure: bool) -> u8 {
    if custom {
        2
    } else if secure {
        1
    } else {
        0
    }
}

pub(crate) fn server_count(text: &str) -> usize {
    if let Ok(list) = clashlite::dns::parse_servers(text) {
        return list.len();
    }
    text.split(|c: char| matches!(c, ',' | ';') || c.is_whitespace())
        .filter(|s| !s.is_empty())
        .count()
}

pub(crate) fn policy_entry_count(text: &str) -> usize {
    if let Ok(list) = clashlite::dns::parse_policy(text) {
        return list.len();
    }
    text.split([';', '\n'])
        .filter(|e| !e.trim().is_empty())
        .count()
}

pub(crate) fn bypass_entry_count(text: &str) -> usize {
    if let Ok(list) = clashlite::network::parse_bypass(text) {
        return list.len();
    }
    let mut seen: Vec<String> = Vec::new();
    for host in text.split(|c: char| matches!(c, ',' | ';') || c.is_whitespace()) {
        if !host.is_empty() && !seen.iter().any(|h| h.eq_ignore_ascii_case(host)) {
            seen.push(host.to_owned());
        }
    }
    seen.len()
}
