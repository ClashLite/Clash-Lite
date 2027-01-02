//! Shared presentation helpers for the network editor.

use clashlite::i18n::{feature_locales, feature_tr};

fn net_loc(key: &str) -> &'static str {
    feature_tr(feature_locales::NETWORK, key).unwrap_or("")
}

/// Human names for structured field paths shown in inline diagnostics.
pub fn field_label(path: &str) -> &'static str {
    let base = path.split('[').next().unwrap_or(path);
    match base {
        "dns.nameserver" => net_loc("field_dns_nameserver"),
        "dns.fallback" => net_loc("field_dns_fallback"),
        "dns.policy" => net_loc("field_dns_policy"),
        "dns.enhanced_mode" => net_loc("field_dns_enhanced_mode"),
        "dns.fake_ip_range" => net_loc("field_dns_fake_ip_range"),
        "dns.fake_ip_filter" => net_loc("field_dns_fake_ip_filter"),
        "dns.default_nameserver" => net_loc("field_dns_default_nameserver"),
        "dns.proxy_server_nameserver" => net_loc("field_dns_proxy_nameserver"),
        "dns.direct_nameserver" => net_loc("field_dns_direct_nameserver"),
        "dns.respect_rules" => net_loc("field_dns_respect_rules"),
        p if p.starts_with("dns.fallback_filter") => net_loc("field_dns_fallback_filter"),
        "dns.ipv6" | "ipv6" => net_loc("field_dns_ipv6"),
        "tun.strict_route" => net_loc("field_tun_strict_route"),
        "tun.route_exclude_address" => net_loc("field_tun_route_exclude"),
        "tun.mtu" => net_loc("field_tun_mtu"),
        _ => net_loc("field_other"),
    }
}

/// Maps validation error codes to a user-facing, localized action hint.
pub fn diagnostic_hint(code: &str) -> &'static str {
    match code {
        "settings.invalid_type" | "settings.unknown_field" => net_loc("diag_settings"),
        "dns.nameserver_empty" => net_loc("diag_dns_required"),
        "dns.too_many" => net_loc("diag_dns_too_many"),
        "dns.server_empty"
        | "dns.server_scheme"
        | "dns.server_port"
        | "dns.server_userinfo"
        | "dns.server_syntax"
        | "dns.duplicate_server"
        | "dns.default_server_not_ip" => net_loc("diag_dns_server"),
        "dns.bootstrap_cycle" => net_loc("diag_dns_bootstrap"),
        "dns.policy_pattern" | "dns.policy_pattern_invalid" => net_loc("diag_dns_policy_pattern"),
        "dns.policy_empty" | "dns.policy_servers_empty" => net_loc("diag_dns_policy_empty"),
        "dns.policy_duplicate" => net_loc("diag_dns_policy_duplicate"),
        "dns.enhanced_mode" => net_loc("diag_dns_mode"),
        "dns.fake_ip_range_invalid" => net_loc("diag_dns_fake_ip_range"),
        "dns.fake_ip_conflict_route"
        | "dns.fake_ip_conflict_resolver"
        | "dns.fake_ip_conflict_reserved" => net_loc("diag_dns_fake_ip_conflict"),
        "dns.fake_ip_filter_invalid" | "dns.duplicate_pattern" => {
            net_loc("diag_dns_fake_ip_filter")
        }
        "dns.fallback_filter_ipcidr"
        | "dns.fallback_filter_cidr"
        | "dns.fallback_filter_domain"
        | "dns.fallback_filter_geoip_code"
        | "dns.fallback_filter_code" => net_loc("diag_dns_fallback_filter"),
        "dns.respect_rules_needs_server" => net_loc("diag_dns_respect_rules"),
        "tun.cidr_invalid" => net_loc("diag_tun_cidr_invalid"),
        "tun.cidr_duplicate" => net_loc("diag_tun_cidr_duplicate"),
        "tun.cidr_overlap" => net_loc("diag_tun_cidr_overlap"),
        "tun.excludes_all" => net_loc("diag_tun_excludes_all"),
        "tun.mtu_invalid" | "tun.mtu_range" => net_loc("diag_tun_mtu"),
        _ => net_loc("diag_generic"),
    }
}
