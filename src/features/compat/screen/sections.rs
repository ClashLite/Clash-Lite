//! DNS、TUN、sniffer 与 profile 子树的兼容筛查。
//!
//! 本模块只处理这四个子树：校验字段类型与取值、按客户端策略
//! 强制回环监听或收紧 IPv6 路由字段，并记录每条字段的追踪。
//! 诊断码、路径和警告/错误级别与拆分前保持一致。

use super::{
    CompatDiag, DNS_KNOWN, Options, PROFILE_KNOWN, SNIFFER_KNOWN, Screen, TUN_KNOWN, enum_str, err,
    need_array, need_bool, need_confirm, need_map, need_string, path_join, trace, type_name, warn,
};
use serde_json::Value;

fn is_ipv6_host_port(s: &str) -> bool {
    let t = s.trim();
    if let Some(rest) = t.strip_prefix('[')
        && let Some(end) = rest.find(']')
    {
        return rest[..end].parse::<std::net::Ipv6Addr>().is_ok();
    }
    t.parse::<std::net::Ipv6Addr>().is_ok()
}

fn is_cidr(s: &str) -> bool {
    let Some((addr, prefix)) = s.split_once('/') else {
        return false;
    };
    if prefix.is_empty() || prefix.len() > 3 || !prefix.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    let Ok(bits) = prefix.parse::<u8>() else {
        return false;
    };
    if let Ok(v4) = addr.parse::<std::net::Ipv4Addr>() {
        let _ = v4;
        bits <= 32
    } else if addr.parse::<std::net::Ipv6Addr>().is_ok() {
        bits <= 128
    } else {
        false
    }
}

fn is_ipv6_cidr(s: &str) -> bool {
    let Some((addr, prefix)) = s.split_once('/') else {
        return false;
    };
    is_cidr(s)
        && addr.parse::<std::net::Ipv6Addr>().is_ok()
        && prefix.bytes().all(|b| b.is_ascii_digit())
}

fn is_ip_or_cidr(s: &str) -> bool {
    s.parse::<std::net::Ipv4Addr>().is_ok() || s.parse::<std::net::Ipv6Addr>().is_ok() || is_cidr(s)
}

fn is_ipv6_ip_or_cidr(s: &str) -> bool {
    s.parse::<std::net::Ipv6Addr>().is_ok() || is_ipv6_cidr(s)
}

// Recognise IPv6 literals in TUN routing fields, including bracketed host:port,
// bracketed CIDR and scheme-prefixed forms. Hostname:port remains IPv4/hostname
// routing and must not be mistaken for an IPv6 literal merely because of a colon.
fn is_ipv6_tun_value(s: &str) -> bool {
    let t = s.trim();
    if t.contains('/') {
        return is_ipv6_cidr(t);
    }
    if let Some(rest) = t.strip_prefix('[')
        && let Some(end) = rest.find(']')
    {
        return rest[..end].parse::<std::net::Ipv6Addr>().is_ok();
    }
    if t.parse::<std::net::Ipv6Addr>().is_ok() {
        return true;
    }
    for scheme in ["udp://", "tcp://", "tls://", "quic://"] {
        if let Some(rest) = t.strip_prefix(scheme) {
            return is_ipv6_tun_value(rest);
        }
    }
    false
}

fn valid_tun_interface(s: &str) -> bool {
    s.is_empty()
        || s == "auto"
        || (s.len() <= 128
            && s.trim() == s
            && !s.chars().any(|c| c.is_control() || matches!(c, '/' | '\\')))
}

fn ipv4_loopback_listen(listen: &str) -> String {
    let port = listen
        .trim()
        .rsplit_once(':')
        .and_then(|(_, p)| p.parse::<u16>().ok())
        .filter(|p| *p != 0)
        .unwrap_or(53);
    format!("127.0.0.1:{port}")
}

fn ipv6_loopback_replacement(listen: &str) -> String {
    if let Some(rest) = listen.trim().strip_prefix('[')
        && let Some(end) = rest.find(']')
    {
        let after = &rest[end + 1..];
        if let Some(port) = after
            .strip_prefix(':')
            .filter(|p| p.chars().all(|c| c.is_ascii_digit()) && !p.is_empty())
        {
            return format!("127.0.0.1:{port}");
        }
    }
    "127.0.0.1:53".to_string()
}

fn filter_ipv6_strings(arr: &mut Vec<Value>, path: &str, removed: &mut Vec<String>) {
    let before = arr.len();
    arr.retain(|v| match v {
        Value::String(s) => {
            !(is_ipv6_host_port(s)
                || s.starts_with('[')
                || s.contains("://[")
                || s.parse::<std::net::Ipv6Addr>().is_ok())
        }
        _ => true,
    });
    if arr.len() != before {
        removed.push(path.to_string());
    }
}

pub(super) fn screen_dns(screen: &mut Screen, opts: &Options, lan_enabled: bool) {
    let Some(tun_enabled) = screen.tree.get("dns").map(|d| d.is_object()) else {
        return;
    };
    if !tun_enabled {
        return;
    }
    if !lan_enabled {
        let current = screen
            .tree
            .get("dns")
            .and_then(|d| d.get("listen"))
            .and_then(Value::as_str)
            .map(str::to_string);
        if let Some(s) = current {
            let replacement = ipv4_loopback_listen(&s);
            if replacement != s {
                if let Some(m) = screen.tree.get_mut("dns").and_then(Value::as_object_mut) {
                    m.insert("listen".into(), Value::String(replacement));
                }
                screen.applied_fields.push("dns.listen".into());
                screen.traces.push(trace(
                    "dns.listen",
                    "client_managed",
                    "convert",
                    "converted",
                    "lan_disabled_dns_listener_to_loopback",
                    "regression_equivalent",
                ));
            }
        }
    }
    let removed: Vec<String> = Vec::new();
    {
        let m = screen
            .tree
            .get("dns")
            .and_then(Value::as_object)
            .unwrap()
            .clone();
        for k in m.keys() {
            let path = path_join("dns", k);
            if !DNS_KNOWN.contains(&k.as_str()) {
                err(
                    screen,
                    "compat_unknown_subkey",
                    &path,
                    format!(
                        "unknown dns option {k:?} can affect routing; it is blocked in the initial screen"
                    ),
                );
            }
        }
        for k in [
            "enable",
            "ipv6",
            "use-hosts",
            "use-system-hosts",
            "respect-rules",
            "prefer-h3",
            "serve-stale",
        ] {
            need_bool(screen, &m, k, &path_join("dns", k));
        }
        need_string(screen, &m, "listen", "dns.listen");
        need_string(screen, &m, "fake-ip-range", "dns.fake-ip-range");
        enum_str(
            screen,
            &m,
            "enhanced-mode",
            "dns.enhanced-mode",
            &["fake-ip", "redir-host"],
        );
        enum_str(
            screen,
            &m,
            "fake-ip-filter-mode",
            "dns.fake-ip-filter-mode",
            &["blacklist", "whitelist", "rule"],
        );
        enum_str(
            screen,
            &m,
            "cache-algorithm",
            "dns.cache-algorithm",
            &["lru", "arc"],
        );
        for k in [
            "default-nameserver",
            "nameserver",
            "fallback",
            "proxy-server-nameserver",
            "direct-nameserver",
            "search",
            "fake-ip-filter",
        ] {
            let p = path_join("dns", k);
            if need_array(screen, &m, k, &p)
                && let Some(Value::Array(a)) = m.get(k)
            {
                for (i, item) in a.iter().enumerate() {
                    if !item.is_string() {
                        err(
                            screen,
                            "compat_type",
                            &format!("{p}[{i}]"),
                            format!("expected string, got {}", type_name(item)),
                        );
                    }
                }
            }
        }
        if need_map(screen, &m, "nameserver-policy", "dns.nameserver-policy")
            && let Some(Value::Object(pol)) = m.get("nameserver-policy")
        {
            for (k, v) in pol {
                let p = format!("dns.nameserver-policy.{k}");
                match v {
                    Value::String(_) => {}
                    Value::Array(a) => {
                        for (i, item) in a.iter().enumerate() {
                            if !item.is_string() {
                                err(
                                    screen,
                                    "compat_type",
                                    &format!("{p}[{i}]"),
                                    "nameserver entries must be strings",
                                );
                            }
                        }
                    }
                    other => err(
                        screen,
                        "compat_type",
                        &p,
                        format!("expected string or array, got {}", type_name(other)),
                    ),
                }
            }
        }
        if need_map(screen, &m, "fallback-filter", "dns.fallback-filter")
            && let Some(Value::Object(ff)) = m.get("fallback-filter")
        {
            for k in ff.keys() {
                if !["geoip", "geoip-code", "ipcidr", "domain", "geosite"].contains(&k.as_str()) {
                    err(
                        screen,
                        "compat_unknown_subkey",
                        &format!("dns.fallback-filter.{k}"),
                        "unknown fallback-filter option",
                    );
                }
            }
            if ff.get("geoip").is_some_and(|v| !v.is_boolean()) {
                err(
                    screen,
                    "compat_type",
                    "dns.fallback-filter.geoip",
                    "expected boolean",
                );
            }
            for k in ["geoip-code", "geosite"] {
                if ff.get(k).is_some_and(|v| !v.is_string()) {
                    err(
                        screen,
                        "compat_type",
                        &format!("dns.fallback-filter.{k}"),
                        "expected string",
                    );
                }
            }
            for k in ["ipcidr", "domain"] {
                if ff.get(k).is_some_and(|v| !v.is_array()) {
                    err(
                        screen,
                        "compat_type",
                        &format!("dns.fallback-filter.{k}"),
                        "expected array",
                    );
                }
            }
            // fallback-filter.ipcidr feeds the DNS plan as CIDR strings. A
            // numeric entry or a malformed IPv6 CIDR must fail screening
            // regardless of options.ipv6 instead of reaching the plan body.
            if let Some(Value::Array(a)) = ff.get("ipcidr") {
                for (i, item) in a.iter().enumerate() {
                    let p = format!("dns.fallback-filter.ipcidr[{i}]");
                    match item.as_str() {
                        Some(s) if is_cidr(s) => {}
                        Some(s) => err(
                            screen,
                            "compat_value",
                            &p,
                            format!(
                                "fallback-filter ipcidr entry {s:?} is not a valid IPv4/IPv6 CIDR"
                            ),
                        ),
                        None => err(
                            screen,
                            "compat_type",
                            &p,
                            format!("expected CIDR string, got {}", type_name(item)),
                        ),
                    }
                }
            }
        }
    }
    let removed_len_marker = removed.len();
    let _ = removed_len_marker;
    if !opts.ipv6 {
        let removed_here: Vec<String> = {
            let Some(m) = screen.tree.get_mut("dns").and_then(Value::as_object_mut) else {
                return;
            };
            let mut removed = Vec::new();
            if let Some(Value::String(s)) = m.get("listen").cloned()
                && s.contains(':')
                && is_ipv6_host_port(&s)
            {
                let repl = ipv6_loopback_replacement(&s);
                m.insert("listen".into(), Value::String(repl));
                screen.applied_fields.push("dns.listen".into());
                screen.traces.push(trace(
                    "dns.listen",
                    "keep",
                    "convert",
                    "converted",
                    "ipv6_disabled_listener_to_loopback",
                    "regression_equivalent",
                ));
            }
            for k in [
                "default-nameserver",
                "nameserver",
                "fallback",
                "proxy-server-nameserver",
                "direct-nameserver",
            ] {
                if let Some(Value::Array(a)) = m.get_mut(k) {
                    filter_ipv6_strings(a, &format!("dns.{k}"), &mut removed);
                }
            }
            if let Some(Value::Object(pol)) = m.get_mut("nameserver-policy") {
                for (k, v) in pol.iter_mut() {
                    match v {
                        Value::String(s)
                            if is_ipv6_host_port(s) || s.starts_with('[') || s.contains("://[") =>
                        {
                            removed.push(format!("dns.nameserver-policy.{k}"));
                        }
                        Value::Array(a) => filter_ipv6_strings(
                            a,
                            &format!("dns.nameserver-policy.{k}"),
                            &mut removed,
                        ),
                        _ => {}
                    }
                }
            }
            if let Some(ff) = m.get_mut("fallback-filter").and_then(Value::as_object_mut)
                && let Some(Value::Array(a)) = ff.get_mut("ipcidr")
            {
                let before = a.len();
                a.retain(|x| !x.as_str().is_some_and(is_ipv6_cidr));
                if a.len() != before {
                    removed.push("dns.fallback-filter.ipcidr".into());
                }
            }
            let was = m.get("ipv6").and_then(Value::as_bool);
            m.insert("ipv6".into(), Value::Bool(false));
            if was != Some(false) {
                screen.traces.push(trace(
                    "dns.ipv6",
                    "keep",
                    "convert",
                    "forced",
                    "ipv6_policy_disabled",
                    "regression_equivalent",
                ));
                screen.applied_fields.push("dns.ipv6".into());
            }
            removed
        };
        for p in removed_here {
            screen.applied_fields.push(p.clone());
            screen.traces.push(trace(
                &p,
                "keep",
                "convert",
                "removed",
                "ipv6_disabled_removed",
                "regression_equivalent",
            ));
            screen.accepted_unproven.push(p);
        }
        let hosts_ipv6 = {
            let mut changed = Vec::new();
            if let Some(Value::Object(hosts)) = screen.tree.get_mut("hosts") {
                for (k, v) in hosts.iter_mut() {
                    let before = v.clone();
                    match v {
                        Value::String(s) if s.parse::<std::net::Ipv6Addr>().is_ok() => {
                            changed.push(format!("hosts.{k}"));
                            *v = Value::Array(vec![]);
                        }
                        Value::Array(a) => {
                            let n = a.len();
                            a.retain(|x| {
                                !x.as_str()
                                    .is_some_and(|s| s.parse::<std::net::Ipv6Addr>().is_ok())
                            });
                            if a.len() != n {
                                changed.push(format!("hosts.{k}"));
                            }
                        }
                        _ => {}
                    }
                    if before == *v {
                        changed.retain(|p| p != &format!("hosts.{k}"));
                    }
                }
            }
            changed
        };
        for p in hosts_ipv6 {
            screen.applied_fields.push(p.clone());
            screen.traces.push(trace(
                &p,
                "keep",
                "convert",
                "removed",
                "ipv6_disabled_removed",
                "regression_equivalent",
            ));
            screen.accepted_unproven.push(p);
        }
        if let Some(Value::Object(hosts)) = screen.tree.get_mut("hosts") {
            hosts.retain(|_, v| !matches!(v, Value::Array(a) if a.is_empty()));
        }
    }
    screen.traces.push(trace(
        "dns",
        "keep",
        "preserve",
        "forwarded",
        "raw_dns_subtree_preserved_for_05",
        "pending_kernel_probe",
    ));
}

pub(super) fn screen_tun(screen: &mut Screen, opts: &Options) {
    let Some(tun) = screen.tree.get("tun") else {
        return;
    };
    let Some(m) = tun.as_object().cloned() else {
        return;
    };
    for k in m.keys() {
        let path = path_join("tun", k);
        if !TUN_KNOWN.contains(&k.as_str()) {
            err(
                screen,
                "compat_unknown_subkey",
                &path,
                format!("unknown tun option {k:?} can affect routing; blocked"),
            );
        }
    }
    for k in [
        "enable",
        "auto-route",
        "auto-detect-interface",
        "strict-route",
        "auto-redirect",
        "gso",
        "endpoint-independent-nat",
    ] {
        need_bool(screen, &m, k, &path_join("tun", k));
    }
    enum_str(
        screen,
        &m,
        "stack",
        "tun.stack",
        &["system", "gvisor", "mixed"],
    );
    need_string(screen, &m, "device", "tun.device");
    need_string(screen, &m, "inet4-address", "tun.inet4-address");
    need_string(screen, &m, "inet6-address", "tun.inet6-address");
    need_string(screen, &m, "file-descriptor", "tun.file-descriptor");
    for k in ["mtu", "uid", "include-android-user"] {
        if let Some(v) = m.get(k)
            && !v.is_u64()
            && !v.is_i64()
        {
            err(
                screen,
                "compat_type",
                &path_join("tun", k),
                format!("expected integer, got {}", type_name(v)),
            );
        }
    }
    if m.get("mtu")
        .and_then(Value::as_u64)
        .is_some_and(|n| !(576..=65535).contains(&n))
    {
        err(
            screen,
            "compat_value",
            "tun.mtu",
            "mtu must be within 576..=65535",
        );
    }
    for k in [
        "dns-hijack",
        "route-address",
        "route-address-set",
        "include-uid",
        "exclude-uid",
        "include-uid-range",
        "exclude-uid-range",
        "include-package",
        "exclude-package",
        "include-interface",
        "exclude-interface",
    ] {
        let p = path_join("tun", k);
        if need_array(screen, &m, k, &p)
            && let Some(Value::Array(a)) = m.get(k)
        {
            for (i, item) in a.iter().enumerate() {
                if !item.is_string() && !item.is_u64() {
                    err(
                        screen,
                        "compat_type",
                        &format!("{p}[{i}]"),
                        "expected string or integer entry",
                    );
                }
            }
        }
    }
    let exclude_path = "tun.route-exclude-address";
    if need_array(screen, &m, "route-exclude-address", exclude_path)
        && let Some(Value::Array(a)) = m.get("route-exclude-address")
    {
        for (i, item) in a.iter().enumerate() {
            let p = format!("tun.route-exclude-address[{i}]");
            match item.as_str() {
                Some(s) if is_cidr(s) => {}
                Some(s) => err(
                    screen,
                    "compat_value",
                    &p,
                    format!("route-exclude-address entry {s:?} is not a valid IPv4/IPv6 CIDR"),
                ),
                None => err(
                    screen,
                    "compat_type",
                    &p,
                    format!("expected CIDR string, got {}", type_name(item)),
                ),
            }
        }
    }
    need_bool(screen, &m, "ipv6-route", "tun.ipv6-route");
    // The 05 plan writes these four routing filters as string arrays. Legacy
    // numeric or bare-string forms are not interoperable and are rejected,
    // never coerced or silently retained.
    for k in ["include-interface-ip", "exclude-interface-ip"] {
        let p = path_join("tun", k);
        if need_array(screen, &m, k, &p)
            && let Some(Value::Array(a)) = m.get(k)
        {
            for (i, item) in a.iter().enumerate() {
                let entry = format!("{p}[{i}]");
                match item.as_str() {
                    Some(s) if is_cidr(s) => {}
                    Some(s) => err(
                        screen,
                        "compat_value",
                        &entry,
                        format!("{k} entry {s:?} is not a valid IPv4/IPv6 CIDR"),
                    ),
                    None => err(
                        screen,
                        "compat_type",
                        &entry,
                        format!("expected CIDR string, got {}", type_name(item)),
                    ),
                }
            }
        }
    }
    for k in ["include-ip", "exclude-ip"] {
        let p = path_join("tun", k);
        if need_array(screen, &m, k, &p)
            && let Some(Value::Array(a)) = m.get(k)
        {
            for (i, item) in a.iter().enumerate() {
                let entry = format!("{p}[{i}]");
                match item.as_str() {
                    Some(s) if is_ip_or_cidr(s) => {}
                    Some(s) => err(
                        screen,
                        "compat_value",
                        &entry,
                        format!("{k} entry {s:?} is not a valid IP address or CIDR"),
                    ),
                    None => err(
                        screen,
                        "compat_type",
                        &entry,
                        format!("expected IP/CIDR string, got {}", type_name(item)),
                    ),
                }
            }
        }
    }
    if need_string(screen, &m, "interface", "tun.interface")
        && let Some(s) = m
            .get("interface")
            .and_then(Value::as_str)
            .filter(|s| !valid_tun_interface(s))
    {
        err(
            screen,
            "compat_value",
            "tun.interface",
            format!(
                "interface name {s:?} must be auto/empty or a bounded name without control or path characters"
            ),
        );
    }
    if let Some(name) = m
        .get("interface")
        .and_then(Value::as_str)
        .filter(|s| valid_tun_interface(s))
    {
        if name.is_empty() || name == "auto" {
            screen.traces.push(trace(
                "tun.interface",
                "auto",
                "preserve",
                "kept",
                "automatic_interface_selection",
                "pending_kernel_probe",
            ));
        } else if opts.is_acknowledged("tun.interface") {
            screen.traces.push(trace(
                "tun.interface",
                "needs_confirmation",
                "confirm",
                "retained_acknowledged",
                "interface_binding_acknowledged",
                "pending_kernel_probe",
            ));
            warn(
                screen,
                "compat_acknowledged",
                "tun.interface",
                false,
                "tun.interface retained with explicit acknowledgement",
            );
        } else {
            need_confirm(
                screen,
                "tun.interface",
                "tun_interface_binding_requires_confirmation",
                "tun.interface binds TUN egress to a named interface and requires explicit confirmation",
            );
        }
    }
    let mut tun_gate_blocked = false;
    if m.get("enable") == Some(&Value::Bool(true)) && !opts.tun_allowed {
        err(
            screen,
            "compat_tun_not_allowed",
            "tun.enable",
            "TUN takeover is disabled by client policy; enable requires an approved OS backend",
        );
        screen.traces.push(trace(
            "tun.enable",
            "client_managed",
            "block",
            "blocked",
            "tun_policy_disabled",
            "regression_equivalent",
        ));
        tun_gate_blocked = true;
    }
    if !opts.ipv6 {
        let (removed_here, route_forced) = {
            let Some(tun) = screen.tree.get_mut("tun").and_then(Value::as_object_mut) else {
                return;
            };
            let mut removed = Vec::new();
            if tun.remove("inet6-address").is_some() {
                removed.push("tun.inet6-address".to_string());
            }
            for k in [
                "route-exclude-address",
                "route-address",
                "dns-hijack",
                "include-ip",
                "exclude-ip",
            ] {
                if let Some(Value::Array(a)) = tun.get_mut(k) {
                    let n = a.len();
                    if k == "include-ip" || k == "exclude-ip" {
                        a.retain(|x| !x.as_str().is_some_and(is_ipv6_ip_or_cidr));
                    } else {
                        a.retain(|x| !x.as_str().is_some_and(is_ipv6_tun_value));
                    }
                    if a.len() != n {
                        removed.push(format!("tun.{k}"));
                    }
                }
            }
            for k in ["include-interface-ip", "exclude-interface-ip"] {
                if let Some(Value::Array(a)) = tun.get_mut(k) {
                    let before = a.len();
                    a.retain(|x| !x.as_str().is_some_and(is_ipv6_cidr));
                    if a.len() != before {
                        removed.push(format!("tun.{k}"));
                    }
                }
            }
            let was_ipv6_route = tun.get("ipv6-route").cloned();
            tun.insert("ipv6-route".into(), Value::Bool(false));
            let was_ipv6_route = was_ipv6_route != Some(Value::Bool(false));
            (removed, was_ipv6_route)
        };
        if route_forced {
            screen.applied_fields.push("tun.ipv6-route".into());
            screen.traces.push(trace(
                "tun.ipv6-route",
                "keep",
                "convert",
                "forced",
                "ipv6_policy_disabled",
                "regression_equivalent",
            ));
        }
        for p in removed_here {
            screen.traces.push(trace(
                &p,
                "keep",
                "convert",
                "removed",
                "ipv6_disabled_removed",
                "regression_equivalent",
            ));
            screen.applied_fields.push(p.clone());
            screen.accepted_unproven.push(p);
        }
    }
    if !tun_gate_blocked {
        screen.traces.push(trace(
            "tun",
            "keep",
            "preserve",
            "forwarded",
            "raw_tun_subtree_preserved_for_05",
            "pending_kernel_probe",
        ));
        screen.accepted_unproven.push("tun".into());
    }
}

fn screen_ack_subkey(screen: &mut Screen, opts: &Options, parent: &str, key: &str) {
    let path = format!("{parent}.{key}");
    if opts.is_acknowledged(&path) {
        screen.traces.push(trace(
            &path,
            "needs_confirmation",
            "confirm",
            "retained_acknowledged",
            "unknown_subkey_acknowledged",
            "pending_kernel_probe",
        ));
        screen.diagnostics.push(CompatDiag::warning(
            "compat_acknowledged",
            &path,
            false,
            format!("unknown {parent} option {key:?} retained with explicit acknowledgement"),
        ));
    } else {
        if !screen.needs_confirmation.contains(&path) {
            screen.needs_confirmation.push(path.clone());
        }
        screen.traces.push(trace(
            &path,
            "needs_confirmation",
            "confirm",
            "pending_confirmation",
            "unknown_subkey_requires_confirmation",
            "pending_kernel_probe",
        ));
        screen.diagnostics.push(CompatDiag::warning(
            "compat_needs_confirmation",
            &path,
            true,
            format!("unknown {parent} option {key:?} is retained only after explicit confirmation"),
        ));
    }
}

pub(super) fn screen_sniffer(screen: &mut Screen, opts: &Options) {
    let Some(sn) = screen.tree.get("sniffer").cloned() else {
        return;
    };
    let Some(m) = sn.as_object() else { return };
    for k in m.keys() {
        let path = format!("sniffer.{k}");
        if !SNIFFER_KNOWN.contains(&k.as_str()) {
            screen_ack_subkey(screen, opts, "sniffer", k);
            continue;
        }
        match k.as_str() {
            "enable" | "parse-pure-ip" | "force-dns-mapping" | "override-destination" => {
                if !m[k].is_boolean() {
                    err(
                        screen,
                        "compat_type",
                        &path,
                        format!("expected boolean, got {}", type_name(&m[k])),
                    );
                }
            }
            "sniff" => match &m[k] {
                Value::Object(proto) => {
                    for (pk, pv) in proto {
                        if !pv.is_object() {
                            err(
                                screen,
                                "compat_type",
                                &format!("sniffer.sniff.{pk}"),
                                "sniff protocol options must be a mapping",
                            );
                        } else if let Some(po) = pv.as_object() {
                            for ok in po.keys() {
                                if !["ports", "override-destination"].contains(&ok.as_str()) {
                                    err(
                                        screen,
                                        "compat_type",
                                        &format!("sniffer.sniff.{pk}.{ok}"),
                                        "unknown sniffer protocol option",
                                    );
                                }
                            }
                        }
                    }
                }
                other => err(
                    screen,
                    "compat_type",
                    "sniffer.sniff",
                    format!("expected mapping, got {}", type_name(other)),
                ),
            },
            _ => {
                if need_array(screen, m, k, &path)
                    && let Some(Value::Array(a)) = m.get(k)
                {
                    for (i, item) in a.iter().enumerate() {
                        if !item.is_string() {
                            err(
                                screen,
                                "compat_type",
                                &format!("{path}[{i}]"),
                                format!("expected string, got {}", type_name(item)),
                            );
                        }
                    }
                }
            }
        }
    }
    screen.traces.push(trace(
        "sniffer",
        "keep",
        "preserve",
        "kept",
        "sniffer_subtree_kept",
        "pending_kernel_probe",
    ));
    screen.accepted_unproven.push("sniffer".into());
}

pub(super) fn screen_profile(screen: &mut Screen, opts: &Options) {
    let Some(pf) = screen.tree.get("profile").cloned() else {
        return;
    };
    let Some(m) = pf.as_object() else { return };
    for k in m.keys() {
        let path = format!("profile.{k}");
        if !PROFILE_KNOWN.contains(&k.as_str()) {
            screen_ack_subkey(screen, opts, "profile", k);
            continue;
        }
        match k.as_str() {
            "store-selected" | "store-fake-ip" | "store-dns" if !m[k].is_boolean() => {
                err(
                    screen,
                    "compat_type",
                    &path,
                    format!("expected boolean, got {}", type_name(&m[k])),
                );
            }
            _ => {}
        }
    }
    screen.traces.push(trace(
        "profile",
        "keep",
        "preserve",
        "kept",
        "profile_subtree_kept",
        "pending_kernel_probe",
    ));
    screen.accepted_unproven.push("profile".into());
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn has(screen: &Screen, code: &str, path: &str) -> bool {
        screen
            .diagnostics
            .iter()
            .any(|d| d.code == code && d.path == path)
    }

    fn acked(paths: &[&str]) -> Options {
        Options {
            acknowledged: paths.iter().map(|p| p.to_string()).collect(),
            ..Options::default()
        }
    }

    #[test]
    fn cidr_boundaries() {
        for (input, expected) in [
            ("10.0.0.0/8", true),
            ("10.0.0.0/32", true),
            ("10.0.0.0/33", false),
            ("2001:db8::/128", true),
            ("2001:db8::/129", false),
            ("10.0.0.0/", false),
            ("10.0.0.0/1000", false),
            ("10.0.0.0", false),
            ("999.0.0.0/8", false),
            ("10.0.0.0/-1", false),
            ("/8", false),
        ] {
            assert_eq!(is_cidr(input), expected, "is_cidr({input:?})");
            assert_eq!(
                is_ip_or_cidr(input),
                expected || input.parse::<std::net::Ipv4Addr>().is_ok(),
                "is_ip_or_cidr({input:?})"
            );
        }
        assert!(is_ip_or_cidr("192.168.0.1"));
        assert!(is_ip_or_cidr("::1"));
        assert!(!is_ip_or_cidr("example.com"));
        assert!(is_ipv6_ip_or_cidr("2001:db8::1"));
        assert!(is_ipv6_ip_or_cidr("2001:db8::/32"));
        assert!(!is_ipv6_ip_or_cidr("10.0.0.0/8"));
        assert!(!is_ipv6_ip_or_cidr("10.0.0.1"));
    }

    #[test]
    fn ipv6_value_helpers() {
        for (input, expected) in [
            ("[::1]:53", true),
            ("::1", true),
            ("[10.0.0.1]:53", false),
            ("example.com:53", false),
            ("[::1", false),
            ("", false),
        ] {
            assert_eq!(
                is_ipv6_host_port(input),
                expected,
                "is_ipv6_host_port({input:?})"
            );
        }
        for (input, expected) in [
            ("2001:db8::/32", true),
            ("[::1]:53", true),
            ("::1", true),
            ("10.0.0.0/8", false),
            ("example.com:53", false),
            ("192.168.0.1", false),
        ] {
            assert_eq!(
                is_ipv6_tun_value(input),
                expected,
                "is_ipv6_tun_value({input:?})"
            );
        }
        assert!(is_ipv6_cidr("2001:db8::/32"));
        assert!(!is_ipv6_cidr("10.0.0.0/8"));
        assert!(!is_ipv6_cidr("2001:db8::/999"));
    }

    #[test]
    fn tun_interface_and_loopback_helpers() {
        assert!(valid_tun_interface(""));
        assert!(valid_tun_interface("auto"));
        assert!(valid_tun_interface("eth0"));
        assert!(valid_tun_interface(&"a".repeat(128)));
        assert!(!valid_tun_interface(&"a".repeat(129)));
        assert!(!valid_tun_interface("bad/name"));
        assert!(!valid_tun_interface("bad\\name"));
        assert!(!valid_tun_interface(" eth0"));
        assert!(!valid_tun_interface("et\tho"));

        assert_eq!(ipv4_loopback_listen("0.0.0.0:5353"), "127.0.0.1:5353");
        assert_eq!(ipv4_loopback_listen("0.0.0.0:0"), "127.0.0.1:53");
        assert_eq!(ipv4_loopback_listen("0.0.0.0"), "127.0.0.1:53");
        assert_eq!(ipv4_loopback_listen("[::]:99999"), "127.0.0.1:53");
        assert_eq!(ipv4_loopback_listen("garbage"), "127.0.0.1:53");

        assert_eq!(ipv6_loopback_replacement("[::1]:5353"), "127.0.0.1:5353");
        assert_eq!(ipv6_loopback_replacement("[::1]:"), "127.0.0.1:53");
        assert_eq!(ipv6_loopback_replacement("[::1]:abc"), "127.0.0.1:53");
        assert_eq!(ipv6_loopback_replacement("not-bracketed"), "127.0.0.1:53");
    }

    #[test]
    fn filter_ipv6_strings_removes_only_ipv6_literals() {
        let mut arr = vec![
            json!("::1"),
            json!("[2001:db8::1]:53"),
            json!("https://[::1]/dns"),
            json!("1.1.1.1"),
            json!("example.com"),
            json!(42),
        ];
        let mut removed = Vec::new();
        filter_ipv6_strings(&mut arr, "dns.nameserver", &mut removed);
        assert_eq!(arr, vec![json!("1.1.1.1"), json!("example.com"), json!(42)]);
        assert_eq!(removed, vec!["dns.nameserver".to_string()]);

        let mut untouched = vec![json!("1.1.1.1")];
        let mut removed = Vec::new();
        filter_ipv6_strings(&mut untouched, "dns.nameserver", &mut removed);
        assert!(removed.is_empty());
    }

    #[test]
    fn dns_rejects_unknown_and_corrupt_fields() {
        let mut screen = Screen::new(json!({"dns": {"bogus-key": true}}));
        screen_dns(&mut screen, &Options::default(), true);
        assert!(has(&screen, "compat_unknown_subkey", "dns.bogus-key"));
        assert!(screen.blocked);

        let mut screen = Screen::new(json!({"dns": {"enhanced-mode": "bogus"}}));
        screen_dns(&mut screen, &Options::default(), true);
        assert!(has(&screen, "compat_value", "dns.enhanced-mode"));

        let mut screen = Screen::new(json!({"dns": {"nameserver": [42]}}));
        screen_dns(&mut screen, &Options::default(), true);
        assert!(has(&screen, "compat_type", "dns.nameserver[0]"));

        let mut screen = Screen::new(json!({"dns": {"enable": "yes", "nameserver": "1.1.1.1"}}));
        screen_dns(&mut screen, &Options::default(), true);
        assert!(has(&screen, "compat_type", "dns.enable"));
        assert!(has(&screen, "compat_type", "dns.nameserver"));

        let mut screen = Screen::new(json!({
            "dns": {"fallback-filter": {"bogus-sub": 1, "geoip": "yes",
                "ipcidr": ["999.0.0.0/99", 42]}}
        }));
        screen_dns(&mut screen, &Options::default(), true);
        assert!(has(
            &screen,
            "compat_unknown_subkey",
            "dns.fallback-filter.bogus-sub"
        ));
        assert!(has(&screen, "compat_type", "dns.fallback-filter.geoip"));
        assert!(has(
            &screen,
            "compat_value",
            "dns.fallback-filter.ipcidr[0]"
        ));
        assert!(has(&screen, "compat_type", "dns.fallback-filter.ipcidr[1]"));

        let mut screen = Screen::new(json!({
            "dns": {"nameserver-policy": {"example.com": [42], "x.com": 7}}
        }));
        screen_dns(&mut screen, &Options::default(), true);
        assert!(has(
            &screen,
            "compat_type",
            "dns.nameserver-policy.example.com[0]"
        ));
        assert!(has(&screen, "compat_type", "dns.nameserver-policy.x.com"));
    }

    #[test]
    fn dns_forces_loopback_and_ipv6_policy() {
        let mut screen = Screen::new(json!({
            "dns": {"listen": "0.0.0.0:5353", "ipv6": true,
                    "nameserver": ["::1", "1.1.1.1"]}
        }));
        screen_dns(&mut screen, &Options::default(), false);
        assert_eq!(screen.tree["dns"]["listen"], json!("127.0.0.1:5353"));
        assert_eq!(screen.tree["dns"]["ipv6"], json!(false));
        assert_eq!(screen.tree["dns"]["nameserver"], json!(["1.1.1.1"]));
        assert!(screen.applied_fields.iter().any(|p| p == "dns.listen"));
        assert!(screen.applied_fields.iter().any(|p| p == "dns.nameserver"));

        // LAN enabled keeps the requested listener; IPv6 allowed keeps nameservers.
        let opts = Options {
            ipv6: true,
            ..Options::default()
        };
        let mut screen = Screen::new(json!({
            "dns": {"listen": "0.0.0.0:5353", "nameserver": ["::1"]}
        }));
        screen_dns(&mut screen, &opts, true);
        assert_eq!(screen.tree["dns"]["listen"], json!("0.0.0.0:5353"));
        assert_eq!(screen.tree["dns"]["nameserver"], json!(["::1"]));
    }

    #[test]
    fn dns_non_object_and_missing_are_noops() {
        for tree in [json!({"dns": "oops"}), json!({})] {
            let mut screen = Screen::new(tree);
            screen_dns(&mut screen, &Options::default(), false);
            assert!(screen.diagnostics.is_empty(), "{screen:?}");
            assert!(!screen.blocked);
        }
    }

    #[test]
    fn tun_rejects_bad_mtu_stack_and_route_entries() {
        let cases: Vec<(Value, &str, &str)> = vec![
            (json!({"tun": {"mtu": 100}}), "compat_value", "tun.mtu"),
            (json!({"tun": {"mtu": 65536}}), "compat_value", "tun.mtu"),
            (json!({"tun": {"mtu": "1500"}}), "compat_type", "tun.mtu"),
            (
                json!({"tun": {"stack": "bogus"}}),
                "compat_value",
                "tun.stack",
            ),
            (
                json!({"tun": {"route-exclude-address": ["not-cidr"]}}),
                "compat_value",
                "tun.route-exclude-address[0]",
            ),
            (
                json!({"tun": {"route-exclude-address": [42]}}),
                "compat_type",
                "tun.route-exclude-address[0]",
            ),
            (
                json!({"tun": {"include-ip": ["999.1.1.1"]}}),
                "compat_value",
                "tun.include-ip[0]",
            ),
            (
                json!({"tun": {"include-interface-ip": [42]}}),
                "compat_type",
                "tun.include-interface-ip[0]",
            ),
            (
                json!({"tun": {"enable": "yes"}}),
                "compat_type",
                "tun.enable",
            ),
            (
                json!({"tun": {"bogus": 1}}),
                "compat_unknown_subkey",
                "tun.bogus",
            ),
        ];
        for (tree, code, path) in cases {
            let mut screen = Screen::new(tree);
            screen_tun(&mut screen, &Options::default());
            assert!(has(&screen, code, path), "{code} {path}: {screen:?}");
        }

        for mtu in [576, 65535] {
            let mut screen = Screen::new(json!({"tun": {"mtu": mtu}}));
            screen_tun(&mut screen, &Options::default());
            assert!(!screen.blocked, "mtu {mtu}: {screen:?}");
        }
    }

    #[test]
    fn tun_gate_blocks_enable_and_ipv6_policy_cleans() {
        let mut screen = Screen::new(json!({"tun": {"enable": true}}));
        screen_tun(&mut screen, &Options::default());
        assert!(has(&screen, "compat_tun_not_allowed", "tun.enable"));
        assert!(screen.blocked);
        assert!(!screen.accepted_unproven.iter().any(|p| p == "tun"));

        let opts = Options {
            tun_allowed: true,
            ..Options::default()
        };
        let mut screen = Screen::new(json!({"tun": {"enable": true}}));
        screen_tun(&mut screen, &opts);
        assert!(!has(&screen, "compat_tun_not_allowed", "tun.enable"));
        assert!(screen.accepted_unproven.iter().any(|p| p == "tun"));

        let mut screen = Screen::new(json!({"tun": {
            "inet6-address": "fd00::1/64", "ipv6-route": true,
            "route-exclude-address": ["2001:db8::/32", "10.0.0.0/8"]
        }}));
        screen_tun(&mut screen, &Options::default());
        assert!(screen.tree["tun"].get("inet6-address").is_none());
        assert_eq!(screen.tree["tun"]["ipv6-route"], json!(false));
        assert_eq!(
            screen.tree["tun"]["route-exclude-address"],
            json!(["10.0.0.0/8"])
        );
    }

    #[test]
    fn tun_interface_confirmation_flow() {
        let mut screen = Screen::new(json!({"tun": {"interface": "bad/name"}}));
        screen_tun(&mut screen, &Options::default());
        assert!(has(&screen, "compat_value", "tun.interface"));

        let mut screen = Screen::new(json!({"tun": {"interface": "eth0"}}));
        screen_tun(&mut screen, &Options::default());
        assert!(
            screen
                .needs_confirmation
                .iter()
                .any(|p| p == "tun.interface")
        );
        let diag = screen
            .diagnostics
            .iter()
            .find(|d| d.path == "tun.interface")
            .expect("interface diagnostic");
        assert_eq!(diag.code, "compat_needs_confirmation");
        assert_eq!(diag.severity, "warning");
        assert!(diag.needs_user);

        let mut screen = Screen::new(json!({"tun": {"interface": "eth0"}}));
        screen_tun(&mut screen, &acked(&["tun.interface"]));
        assert!(screen.needs_confirmation.is_empty());
        assert!(has(&screen, "compat_acknowledged", "tun.interface"));

        for iface in ["", "auto"] {
            let mut screen = Screen::new(json!({"tun": {"interface": iface}}));
            screen_tun(&mut screen, &Options::default());
            assert!(screen.needs_confirmation.is_empty(), "{iface}");
            assert!(!screen.blocked, "{iface}");
        }
    }

    #[test]
    fn tun_non_object_is_noop() {
        let mut screen = Screen::new(json!({"tun": "oops"}));
        screen_tun(&mut screen, &Options::default());
        assert!(screen.diagnostics.is_empty());
        assert!(!screen.accepted_unproven.iter().any(|p| p == "tun"));
    }

    #[test]
    fn sniffer_rejects_corrupt_fields() {
        let cases: Vec<(Value, &str, &str)> = vec![
            (
                json!({"sniffer": {"enable": "yes"}}),
                "compat_type",
                "sniffer.enable",
            ),
            (
                json!({"sniffer": {"sniff": "oops"}}),
                "compat_type",
                "sniffer.sniff",
            ),
            (
                json!({"sniffer": {"sniff": {"HTTP": 42}}}),
                "compat_type",
                "sniffer.sniff.HTTP",
            ),
            (
                json!({"sniffer": {"sniff": {"HTTP": {"bogus": 1}}}}),
                "compat_type",
                "sniffer.sniff.HTTP.bogus",
            ),
            (
                json!({"sniffer": {"skip-domain": [42]}}),
                "compat_type",
                "sniffer.skip-domain[0]",
            ),
            (
                json!({"sniffer": {"skip-domain": "example.com"}}),
                "compat_type",
                "sniffer.skip-domain",
            ),
        ];
        for (tree, code, path) in cases {
            let mut screen = Screen::new(tree);
            screen_sniffer(&mut screen, &Options::default());
            assert!(has(&screen, code, path), "{code} {path}: {screen:?}");
        }

        let mut screen = Screen::new(json!({"sniffer": {
            "enable": true, "sniff": {"HTTP": {"ports": [80]}}, "skip-domain": ["a.com"]
        }}));
        screen_sniffer(&mut screen, &Options::default());
        assert!(!screen.blocked, "{screen:?}");
        assert!(screen.accepted_unproven.iter().any(|p| p == "sniffer"));
    }

    #[test]
    fn sniffer_and_profile_unknown_subkey_ack_flow() {
        let mut screen = Screen::new(json!({"sniffer": {"future-opt": 1}}));
        screen_sniffer(&mut screen, &Options::default());
        assert!(
            screen
                .needs_confirmation
                .iter()
                .any(|p| p == "sniffer.future-opt")
        );
        let diag = screen
            .diagnostics
            .iter()
            .find(|d| d.path == "sniffer.future-opt")
            .expect("sniffer unknown diagnostic");
        assert_eq!(diag.code, "compat_needs_confirmation");
        assert!(diag.needs_user);

        let mut screen = Screen::new(json!({"sniffer": {"future-opt": 1}}));
        screen_sniffer(&mut screen, &acked(&["sniffer.future-opt"]));
        assert!(screen.needs_confirmation.is_empty());
        assert!(has(&screen, "compat_acknowledged", "sniffer.future-opt"));

        let mut screen = Screen::new(json!({"profile": {"future-opt": 1}}));
        screen_profile(&mut screen, &Options::default());
        assert!(
            screen
                .needs_confirmation
                .iter()
                .any(|p| p == "profile.future-opt")
        );
    }

    #[test]
    fn profile_rejects_bad_types_and_non_object_is_noop() {
        let mut screen = Screen::new(json!({"profile": {"store-selected": "yes"}}));
        screen_profile(&mut screen, &Options::default());
        assert!(has(&screen, "compat_type", "profile.store-selected"));

        let mut screen = Screen::new(json!({"profile": {"store-fake-ip": true}}));
        screen_profile(&mut screen, &Options::default());
        assert!(!screen.blocked, "{screen:?}");

        let mut screen = Screen::new(json!({"profile": "oops"}));
        screen_profile(&mut screen, &Options::default());
        assert!(screen.diagnostics.is_empty());
    }
}
