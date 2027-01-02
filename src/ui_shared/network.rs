//! Shared presentation helpers for the network editor.

use clashlite::i18n::{feature_locales, feature_tr};
use serde_json::{Value, json};

fn net_loc(key: &str) -> &'static str {
    feature_tr(feature_locales::NETWORK, key).unwrap_or("")
}

/// Human names for the structured field paths shown in provenance and
/// diagnostics. Raw paths remain available in the folded technical details.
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
        "dns.fallback_filter" => net_loc("field_dns_fallback_filter"),
        "dns.ipv6" | "ipv6" => net_loc("field_dns_ipv6"),
        "tun.stack" => net_loc("field_tun_stack"),
        "tun.auto_route" => net_loc("field_tun_auto_route"),
        "tun.auto_detect_interface" => net_loc("field_tun_auto_detect"),
        "tun.strict_route" => net_loc("field_tun_strict_route"),
        "tun.dns_hijack" => net_loc("field_tun_dns_hijack"),
        "tun.route_exclude_address" => net_loc("field_tun_route_exclude"),
        "tun.mtu" => net_loc("field_tun_mtu"),
        "tun.interface" => net_loc("field_tun_interface"),
        "tun.ipv6_route" => net_loc("field_tun_ipv6_route"),
        "tun.device" => net_loc("field_tun_device"),
        _ => net_loc("field_other"),
    }
}

/// Maps backend diagnostic codes to a user-facing, localized action hint.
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
        "dns.policy_pattern" => net_loc("diag_dns_policy_pattern"),
        "dns.policy_empty" => net_loc("diag_dns_policy_empty"),
        "dns.policy_duplicate" => net_loc("diag_dns_policy_duplicate"),
        "dns.enhanced_mode" => net_loc("diag_dns_mode"),
        "dns.fake_ip_range_invalid" => net_loc("diag_dns_fake_ip_range"),
        "dns.fake_ip_conflict_route" | "dns.fake_ip_conflict_resolver" => {
            net_loc("diag_dns_fake_ip_conflict")
        }
        "dns.fake_ip_filter_invalid" | "dns.duplicate_pattern" => {
            net_loc("diag_dns_fake_ip_filter")
        }
        "dns.fallback_filter_ipcidr"
        | "dns.fallback_filter_domain"
        | "dns.fallback_filter_geoip_code" => net_loc("diag_dns_fallback_filter"),
        "dns.respect_rules_needs_server" => net_loc("diag_dns_respect_rules"),
        "dns.ipv6_disabled_warning" => net_loc("diag_dns_ipv6_disabled"),
        "dns.inherit_empty" => net_loc("diag_dns_inherit_empty"),
        "tun.stack" => net_loc("diag_tun_stack"),
        "tun.cidr_invalid" => net_loc("diag_tun_cidr_invalid"),
        "tun.cidr_duplicate" => net_loc("diag_tun_cidr_duplicate"),
        "tun.cidr_overlap" => net_loc("diag_tun_cidr_overlap"),
        "tun.excludes_all" => net_loc("diag_tun_excludes_all"),
        "tun.mtu_invalid" => net_loc("diag_tun_mtu"),
        "tun.mtu_ipv6" => net_loc("diag_tun_mtu_ipv6"),
        "tun.dns_hijack" => net_loc("diag_tun_dns_hijack"),
        "tun.interface_conflict" => net_loc("diag_tun_interface_conflict"),
        "tun.interface_auto_requires_detection" => net_loc("diag_tun_interface_auto"),
        "tun.unknown_interface" => net_loc("diag_tun_unknown_interface"),
        "tun.device" => net_loc("diag_tun_device"),
        "tun.ipv6_route_disabled" => net_loc("diag_tun_ipv6_route_disabled"),
        "platform.tun_unavailable" => net_loc("diag_platform_tun"),
        "platform.fake_ip_unavailable" => net_loc("diag_platform_fake_ip"),
        "platform.ipv6_unavailable" => net_loc("diag_platform_ipv6"),
        "validation.failed" => net_loc("diag_validation_failed"),
        "revision.conflict" | "edit.conflict" | "candidate.stale" | "candidate.conflict" => {
            net_loc("diag_edit_conflict")
        }
        "preview.missing" => net_loc("diag_preview_missing"),
        "preview.expired" => net_loc("diag_preview_expired"),
        "preview.stale" | "preview.digest_mismatch" | "preview.digest_missing" => {
            net_loc("diag_preview_stale")
        }
        "compat.authorization_required"
        | "compat.authorization_expired"
        | "compat.authorization_invalid"
        | "compat.authorization_mismatch"
        | "compat.host_only" => net_loc("diag_authorization"),
        "compat.adoption_required" => net_loc("diag_adoption"),
        "host.permission_denied" => net_loc("diag_host_permission"),
        "host.interface_unavailable" => net_loc("diag_interface_unavailable"),
        "host.recovery_required" => net_loc("diag_host_recovery"),
        "host.external_conflict" | "host.external_preserved" => net_loc("diag_external_changed"),
        "host.partial_failure" | "host.interrupted" => net_loc("diag_partial_failure"),
        "draft.unsaved" => net_loc("diag_draft_unsaved"),
        "state.write_failed" => net_loc("diag_state_write_failed"),
        "profile.mismatch" => net_loc("diag_profile_mismatch"),
        "invalid_payload" => net_loc("diag_invalid_payload"),
        "plan.failed" => net_loc("diag_plan_failed"),
        "retry.nothing" => net_loc("diag_retry_nothing"),
        "request_id_conflict" => net_loc("diag_request_conflict"),
        "migration.invalid_yaml" | "migration.invalid_legacy" | "migration.unsupported_shape" => {
            net_loc("diag_migration")
        }
        _ => net_loc("diag_generic"),
    }
}

/// Extracts the DNS policy row index from a diagnostic path like `dns.policy[2].pattern`.
pub fn policy_index_from_path(path: &str) -> Option<usize> {
    path.strip_prefix("dns.policy[")
        .and_then(|rest| rest.split(']').next())
        .and_then(|n| n.parse::<usize>().ok())
}

/// Formats a JSON value for preview/diff cells, truncating long strings at 140 chars.
pub fn preview_value(v: &Value) -> String {
    let s = match v {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    };
    if s.chars().count() > 140 {
        format!("{}…", s.chars().take(140).collect::<String>())
    } else {
        s
    }
}

/// Send only leaves this render actually changed. The backend applies the
/// patch to its latest draft, so fast keystrokes from an older snapshot cannot
/// overwrite fields edited in another section.
pub fn diff_leaves(base: &Value, next: &Value, path: &mut Vec<String>, out: &mut Vec<Value>) {
    if let (Some(a), Some(b)) = (base.as_object(), next.as_object()) {
        for (key, old) in a {
            if let Some(new) = b.get(key) {
                path.push(key.clone());
                diff_leaves(old, new, path, out);
                path.pop();
            }
        }
        for (key, new) in b {
            if !a.contains_key(key) {
                path.push(key.clone());
                out.push(json!({"path": path, "value": new, "base": Value::Null}));
                path.pop();
            }
        }
    } else if base != next {
        // The backend compares this value with its latest draft, so a patch
        // rendered from an older snapshot cannot silently replace newer data.
        out.push(json!({"path": path, "value": next, "base": base}));
    }
}
