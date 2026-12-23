//! Turn the module's validated DNS/TUN settings into a new candidate object.
//! Only DNS/TUN tree fields and the IPv6 switch are owned here. Candidate
//! identity, raw YAML, unknown fields and enhancement flags are preserved.
use super::model::digest;
use serde_json::{Map, Value, json};

fn arr_strings(v: Option<&Value>) -> Value {
    Value::Array(v.and_then(Value::as_array).cloned().unwrap_or_default())
}
fn str_value(v: Option<&Value>, fallback: &str) -> String {
    v.and_then(Value::as_str).unwrap_or(fallback).to_owned()
}
fn bool_value(v: Option<&Value>, fallback: bool) -> bool {
    v.and_then(Value::as_bool).unwrap_or(fallback)
}

fn policy_object(rows: &[Value]) -> Value {
    let mut map = Map::new();
    for row in rows {
        let Some(pattern) = row.get("pattern").and_then(Value::as_str) else {
            continue;
        };
        let servers: Vec<Value> = row
            .get("servers")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        // Single-server rules keep the traditional string form; the core
        // accepts both, and this round-trips a legacy candidate unchanged.
        if servers.len() == 1 {
            map.insert(
                pattern.to_owned(),
                servers.into_iter().next().unwrap_or(Value::Null),
            );
        } else {
            map.insert(pattern.to_owned(), Value::Array(servers));
        }
    }
    Value::Object(map)
}

fn fallback_filter_object(v: &Value) -> Value {
    let mut m = Map::new();
    m.insert(
        "geoip".into(),
        Value::Bool(bool_value(v.get("geoip"), false)),
    );
    m.insert(
        "geoip-code".into(),
        Value::String(str_value(v.get("geoip_code"), "CN")),
    );
    m.insert("ipcidr".into(), arr_strings(v.get("ipcidr")));
    m.insert("domain".into(), arr_strings(v.get("domain")));
    Value::Object(m)
}

/// Settings must be concrete (enhanced_mode not inherit, ipv6 bool) and
/// already validated. Returns the new candidate and a digest of its tree.
pub fn plan_candidate(
    candidate: &Value,
    settings: &Value,
) -> Result<(Value, String), &'static str> {
    let Some(cand) = candidate.as_object() else {
        return Err("candidate.invalid");
    };
    let Some(tree_src) = cand.get("tree").and_then(Value::as_object) else {
        return Err("candidate.tree_invalid");
    };
    let Some(dns) = settings.get("dns").and_then(Value::as_object) else {
        return Err("settings.invalid_type");
    };
    let Some(tun) = settings.get("tun").and_then(Value::as_object) else {
        return Err("settings.invalid_type");
    };

    let mut tree = tree_src.clone();
    // Never import activation switches or extra listeners. Those belong to the
    // host takeover service (gated separately) and are deliberately stripped.
    tree.remove("listeners");
    tree.remove("listener");
    tree.remove("tun-enable");
    let mut dns_out = tree
        .get("dns")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    dns_out.remove("listeners");
    dns_out.insert("nameserver".into(), arr_strings(dns.get("nameserver")));
    dns_out.insert("fallback".into(), arr_strings(dns.get("fallback")));
    dns_out.insert(
        "nameserver-policy".into(),
        policy_object(
            dns.get("policy")
                .and_then(Value::as_array)
                .map(Vec::as_slice)
                .unwrap_or(&[]),
        ),
    );
    dns_out.insert(
        "enhanced-mode".into(),
        Value::String(str_value(dns.get("enhanced_mode"), "redir-host")),
    );
    dns_out.insert(
        "fake-ip-range".into(),
        Value::String(str_value(dns.get("fake_ip_range"), "198.18.0.1/16")),
    );
    dns_out.insert(
        "fake-ip-filter".into(),
        arr_strings(dns.get("fake_ip_filter")),
    );
    dns_out.insert(
        "default-nameserver".into(),
        arr_strings(dns.get("default_nameserver")),
    );
    dns_out.insert(
        "proxy-server-nameserver".into(),
        arr_strings(dns.get("proxy_server_nameserver")),
    );
    dns_out.insert(
        "direct-nameserver".into(),
        arr_strings(dns.get("direct_nameserver")),
    );
    dns_out.insert(
        "respect-rules".into(),
        Value::Bool(bool_value(dns.get("respect_rules"), false)),
    );
    dns_out.insert(
        "fallback-filter".into(),
        fallback_filter_object(dns.get("fallback_filter").unwrap_or(&Value::Null)),
    );
    tree.insert("dns".into(), Value::Object(dns_out));

    let mut tun_out = tree
        .get("tun")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    tun_out.remove("enable");
    tun_out.remove("listeners");
    tun_out.remove("listener");
    tun_out.insert(
        "stack".into(),
        Value::String(str_value(tun.get("stack"), "mixed")),
    );
    tun_out.insert(
        "auto-route".into(),
        Value::Bool(bool_value(tun.get("auto_route"), true)),
    );
    tun_out.insert(
        "auto-detect-interface".into(),
        Value::Bool(bool_value(tun.get("auto_detect_interface"), true)),
    );
    tun_out.insert(
        "strict-route".into(),
        Value::Bool(bool_value(tun.get("strict_route"), true)),
    );
    tun_out.insert("dns-hijack".into(), arr_strings(tun.get("dns_hijack")));
    tun_out.insert(
        "route-exclude-address".into(),
        arr_strings(tun.get("route_exclude_address")),
    );
    tun_out.insert("mtu".into(), tun.get("mtu").cloned().unwrap_or(json!(1500)));
    tun_out.insert(
        "ipv6-route".into(),
        Value::Bool(bool_value(tun.get("ipv6_route"), false)),
    );
    tun_out.insert(
        "device".into(),
        Value::String(str_value(tun.get("device"), "ClashLite")),
    );
    match tun.get("interface").and_then(Value::as_str) {
        Some(name) if name != "auto" && !name.is_empty() => {
            tun_out.insert("interface".into(), Value::String(name.to_owned()));
        }
        _ => {
            tun_out.remove("interface");
        }
    }
    tree.insert("tun".into(), Value::Object(tun_out));
    // The IPv6 switch is top-level. Clearing it is a real user choice; a
    // candidate that inherited IPv6 gets the resolved concrete bool.
    tree.insert(
        "ipv6".into(),
        Value::Bool(
            settings
                .get("ipv6")
                .and_then(Value::as_bool)
                .unwrap_or(true),
        ),
    );

    let mut out = cand.clone();
    out.insert("tree".into(), Value::Object(tree));
    let next_revision = cand
        .get("revision")
        .and_then(Value::as_u64)
        .unwrap_or(0)
        .saturating_add(1);
    out.insert("revision".into(), json!(next_revision));
    out.insert("network_planned".into(), json!(true));
    out.insert("stage".into(), json!("network_planned"));
    let plan_digest = digest(&out["tree"]);
    Ok((Value::Object(out), plan_digest))
}

/// Empty managed DNS/TUN defaults are enough for the built-in unnamed profile.
pub fn blank_candidate(profile_id: &str) -> Value {
    json!({
        "profile_id": profile_id,
        "revision": 0,
        "origin": "manual",
        "raw_yaml": "",
        "tree": {"dns": {}, "tun": {}},
        "enhanced": false,
        "network_planned": false,
        "stage": "network",
    })
}
