//! Semantic validation. Diagnostics never include the offending value: DNS/IP
//! literals and device names must not enter logs or persisted evidence.
use super::model::Capabilities;
use crate::features::common::{Diagnostic, Severity};
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashMap};
use std::net::IpAddr;

pub const MAX_SERVERS: usize = 8;
pub const MAX_POLICIES: usize = 2048;
pub const MAX_FILTER: usize = 4096;
pub const MTU_MIN: u64 = 576;
pub const MTU_MAX: u64 = 65535;

fn msg(code: &str) -> &'static str {
    match code {
        "settings.invalid_type" => "Expected an object.",
        "settings.unknown_field" => "Unknown field; it will not be silently replaced by a default.",
        "dns.nameserver_empty" => "At least one name server is required.",
        "dns.too_many" => "Too many entries in this list.",
        "dns.server_empty" => "A server entry is empty.",
        "dns.server_scheme" => "Unsupported DNS scheme or malformed URL.",
        "dns.server_port" => "The port must be between 1 and 65535.",
        "dns.server_userinfo" => "Credentials in DNS URLs are not supported.",
        "dns.server_syntax" => {
            "Expected an IP address, IP:port, system, or a udp/tcp/tls/https/quic URL."
        }
        "dns.duplicate_server" => "This server already appears in the list.",
        "dns.default_server_not_ip" => {
            "Bootstrap servers must be IP addresses (optionally with a port)."
        }
        "dns.bootstrap_cycle" => {
            "A hostname resolver needs an IP bootstrap server; otherwise resolution depends on itself."
        }
        "dns.policy_pattern" => "Invalid domain or rule pattern.",
        "dns.policy_empty" => "A policy needs at least one server.",
        "dns.policy_duplicate" => "The same policy pattern appears more than once.",
        "dns.enhanced_mode" => "Unsupported enhanced mode.",
        "dns.fake_ip_range_invalid" => "Enter an IPv4 CIDR for the fake-IP pool.",
        "dns.fake_ip_conflict_route" => "The fake-IP pool overlaps a route exclusion.",
        "dns.fake_ip_conflict_resolver" => {
            "A configured resolver address is inside the fake-IP pool."
        }
        "dns.fake_ip_filter_invalid" => "Invalid fake-IP filter pattern.",
        "dns.duplicate_pattern" => "This pattern is repeated.",
        "dns.fallback_filter_ipcidr" => "Invalid CIDR in the fallback filter.",
        "dns.fallback_filter_domain" => "Invalid domain pattern in the fallback filter.",
        "dns.fallback_filter_geoip_code" => "GeoIP code must contain ASCII letters only.",
        "dns.respect_rules_needs_server" => "respect-rules needs a proxy-server nameserver.",
        "dns.ipv6_disabled_warning" => {
            "IPv6 transport is disabled; IPv6 DNS endpoints may be unreachable."
        }
        "tun.stack" => "Unsupported TUN stack.",
        "tun.cidr_invalid" => "Enter a valid IPv4 or IPv6 CIDR.",
        "tun.cidr_duplicate" => "This CIDR is repeated.",
        "tun.cidr_overlap" => "This CIDR overlaps an earlier exclusion.",
        "tun.excludes_all" => "Excluding the whole address space would defeat TUN routing.",
        "tun.mtu_invalid" => "MTU must be between 576 and 65535.",
        "tun.mtu_ipv6" => "IPv6 routing requires an MTU of at least 1280.",
        "tun.dns_hijack" => "Expected any:53 or an IP:port target (optionally udp or tcp).",
        "tun.interface_conflict" => {
            "An explicit interface conflicts with automatic interface selection."
        }
        "tun.interface_auto_requires_detection" => {
            "With automatic interface selection, enable device detection or choose an interface."
        }
        "tun.unknown_interface" => {
            "The saved interface is not available on this machine; choose it again."
        }
        "tun.device" => "Device name must be 1-32 ASCII letters, digits, underscore or hyphen.",
        "tun.ipv6_route_disabled" => "IPv6 routing cannot be enabled while IPv6 is disabled.",
        "platform.tun_unavailable" => "TUN is not available on this platform.",
        "platform.fake_ip_unavailable" => "Fake-IP is not verified on this platform.",
        "platform.ipv6_unavailable" => "IPv6 is not available on this platform.",
        _ => "Invalid value.",
    }
}
fn d(out: &mut Vec<Diagnostic>, code: &str, path: &str, sev: Severity, needs_user: bool) {
    let mut x = Diagnostic::new(code, path, sev, msg(code));
    x.needs_user = needs_user;
    out.push(x);
}
fn err(out: &mut Vec<Diagnostic>, code: &str, path: &str) {
    d(out, code, path, Severity::Error, true);
}
fn blocking(out: &mut Vec<Diagnostic>, code: &str, path: &str) {
    d(out, code, path, Severity::Blocking, true);
}
fn warn(out: &mut Vec<Diagnostic>, code: &str, path: &str) {
    d(out, code, path, Severity::Warning, false);
}

pub fn is_valid(diags: &[Diagnostic]) -> bool {
    !diags
        .iter()
        .any(|d| matches!(d.severity, Severity::Error | Severity::Blocking))
}

pub fn effective_ipv6(settings: &Value, base: Option<bool>) -> bool {
    settings
        .get("ipv6")
        .and_then(Value::as_bool)
        .or(base)
        .unwrap_or(true)
}
pub fn effective_enhanced_mode(settings: &Value, base_mode: Option<&str>) -> String {
    match settings
        .pointer("/dns/enhanced_mode")
        .and_then(Value::as_str)
    {
        Some("fake-ip") => "fake-ip".into(),
        Some("redir-host") => "redir-host".into(),
        _ => base_mode.unwrap_or("redir-host").to_owned(),
    }
}

/// Parse an IPv4/IPv6 CIDR. Host bits are allowed (198.18.0.1/16 is the legacy
/// spelling) but the network is normalised for overlap comparisons.
pub fn parse_cidr(s: &str) -> Option<(IpAddr, u8)> {
    let (addr, prefix) = s.split_once('/')?;
    if addr.contains(' ') || addr.contains('@') {
        return None;
    }
    let ip: IpAddr = addr.parse().ok()?;
    let prefix: u8 = prefix.parse().ok()?;
    let max = if ip.is_ipv4() { 32 } else { 128 };
    if prefix > max {
        return None;
    }
    Some((ip, prefix))
}

fn normalized(ip: IpAddr, prefix: u8) -> IpAddr {
    match ip {
        IpAddr::V4(v) => {
            let n = u32::from(v);
            let mask = if prefix == 0 {
                0
            } else {
                u32::MAX << (32 - prefix)
            };
            IpAddr::V4(std::net::Ipv4Addr::from(n & mask))
        }
        IpAddr::V6(v) => {
            let n = u128::from(v);
            let mask = if prefix == 0 {
                0
            } else {
                u128::MAX << (128 - prefix)
            };
            IpAddr::V6(std::net::Ipv6Addr::from(n & mask))
        }
    }
}

pub fn cidr_contains(outer: (IpAddr, u8), inner: (IpAddr, u8)) -> bool {
    if outer.0.is_ipv4() != inner.0.is_ipv4() || outer.1 > inner.1 {
        return false;
    }
    match (normalized(outer.0, outer.1), normalized(inner.0, inner.1)) {
        (IpAddr::V4(a), IpAddr::V4(b)) => {
            let shift = 32 - outer.1;
            if shift == 32 {
                true
            } else {
                (u32::from(a) >> shift) == (u32::from(b) >> shift)
            }
        }
        (IpAddr::V6(a), IpAddr::V6(b)) => {
            let shift = 128 - outer.1;
            if shift == 128 {
                true
            } else {
                (u128::from(a) >> shift) == (u128::from(b) >> shift)
            }
        }
        _ => false,
    }
}

pub fn parse_valid_nonempty(s: &str, max: usize) -> bool {
    !s.is_empty() && s.len() <= max && !s.chars().any(|c| c.is_whitespace() || c.is_control())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServerKind {
    System,
    PlainIp,
    Url,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedServer {
    pub kind: ServerKind,
    pub needs_bootstrap: bool,
    pub ip: Option<IpAddr>,
}

/// Parse a resolver the way the kernel does: system, bare IP/IP:port, or a
/// URL with a supported scheme. Hostname URLs are allowed only for URL schemes.
pub fn parse_server(s: &str) -> Result<ParsedServer, &'static str> {
    if s == "system" {
        return Ok(ParsedServer {
            kind: ServerKind::System,
            needs_bootstrap: false,
            ip: None,
        });
    }
    if !parse_valid_nonempty(s, 256) {
        return Err("dns.server_syntax");
    }
    if let Some((scheme, rest)) = s.split_once("://") {
        if !matches!(scheme, "udp" | "tcp" | "tls" | "https" | "quic") {
            return Err("dns.server_scheme");
        }
        if rest.contains('@') {
            return Err("dns.server_userinfo");
        }
        let url = url::Url::parse(s).map_err(|_| "dns.server_scheme")?;
        let host = url.host_str().ok_or("dns.server_scheme")?;
        let host = host.trim_matches(['[', ']']);
        if host.is_empty() {
            return Err("dns.server_scheme");
        }
        if let Some(port) = url.port()
            && port == 0
        {
            return Err("dns.server_port");
        }
        if url.port().is_none() {
            // An explicit :0 is rejected; Url reports it as Some(0), so only
            // port ranges that Url parsed are relevant here.
            if let Some((_, after)) = s.rsplit_once(':')
                && (after == "0" || after == "0/")
            {
                return Err("dns.server_port");
            }
        }
        let ip = host.parse::<IpAddr>().ok();
        return Ok(ParsedServer {
            kind: ServerKind::Url,
            needs_bootstrap: ip.is_none(),
            ip,
        });
    }
    if let Ok(ip) = s.parse::<IpAddr>() {
        return Ok(ParsedServer {
            kind: ServerKind::PlainIp,
            needs_bootstrap: false,
            ip: Some(ip),
        });
    }
    if let Ok(sa) = s.parse::<std::net::SocketAddr>() {
        if sa.port() == 0 {
            return Err("dns.server_port");
        }
        return Ok(ParsedServer {
            kind: ServerKind::PlainIp,
            needs_bootstrap: false,
            ip: Some(sa.ip()),
        });
    }
    Err("dns.server_syntax")
}

fn parse_ip_bootstrap(s: &str) -> bool {
    s == "system"
        || s.parse::<IpAddr>().is_ok()
        || s.parse::<std::net::SocketAddr>()
            .is_ok_and(|a| a.port() != 0)
}

fn check_server_list(
    out: &mut Vec<Diagnostic>,
    path: &str,
    list: &[Value],
    kind: &str,
) -> Vec<ParsedServer> {
    let mut parsed = Vec::new();
    let mut seen = BTreeSet::new();
    if list.len() > MAX_SERVERS {
        err(out, "dns.too_many", path);
    }
    for (i, item) in list.iter().enumerate() {
        let p = format!("{path}[{i}]");
        let Some(s) = item.as_str() else {
            err(out, "dns.server_syntax", &p);
            parsed.push(ParsedServer {
                kind: ServerKind::System,
                needs_bootstrap: false,
                ip: None,
            });
            continue;
        };
        if kind == "bootstrap" {
            if !parse_ip_bootstrap(s) {
                err(out, "dns.default_server_not_ip", &p);
            }
            continue;
        }
        if s.is_empty() {
            err(out, "dns.server_empty", &p);
            continue;
        }
        match parse_server(s) {
            Ok(ps) => {
                if !seen.insert(s.to_ascii_lowercase()) {
                    err(out, "dns.duplicate_server", &p);
                }
                parsed.push(ps);
            }
            Err(code) => err(out, code, &p),
        }
    }
    parsed
}

fn string_list<'a>(out: &mut Vec<Diagnostic>, v: &'a Value, path: &str) -> Option<&'a Vec<Value>> {
    let Some(a) = v.as_array() else {
        err(out, "settings.invalid_type", path);
        return None;
    };
    Some(a)
}

fn bool_field(out: &mut Vec<Diagnostic>, obj: &Value, key: &str, path: &str) -> Option<bool> {
    let v = obj.get(key)?;
    if v.is_boolean() {
        v.as_bool()
    } else {
        err(out, "settings.invalid_type", &format!("{path}.{key}"));
        None
    }
}

fn check_unknown(
    out: &mut Vec<Diagnostic>,
    obj: &Value,
    path: &str,
    allowed: &[&str],
    sev_is_error: bool,
) {
    if let Some(map) = obj.as_object() {
        for k in map.keys() {
            if !allowed.contains(&k.as_str()) {
                let code = "settings.unknown_field";
                let p = if path.is_empty() {
                    k.clone()
                } else {
                    format!("{path}.{k}")
                };
                if sev_is_error {
                    err(out, code, &p);
                } else {
                    warn(out, code, &p);
                }
            }
        }
    }
}

pub fn validate(settings: &Value, caps: &Capabilities) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    if !settings.is_object() {
        err(&mut out, "settings.invalid_type", "");
        return out;
    }
    check_unknown(&mut out, settings, "", &["dns", "tun", "ipv6"], true);
    if let Some(v) = settings.get("ipv6") {
        if !v.is_null() && !v.is_boolean() {
            err(&mut out, "settings.invalid_type", "ipv6");
        }
    } else {
        err(&mut out, "settings.invalid_type", "ipv6");
    }
    let ipv6 = effective_ipv6(settings, None);
    if !caps.ipv6 && ipv6 {
        blocking(&mut out, "platform.ipv6_unavailable", "ipv6");
    }

    let Some(dns) = settings.get("dns") else {
        err(&mut out, "settings.invalid_type", "dns");
        return out;
    };
    if !dns.is_object() {
        err(&mut out, "settings.invalid_type", "dns");
        return out;
    }
    check_unknown(
        &mut out,
        dns,
        "dns",
        &[
            "nameserver",
            "fallback",
            "policy",
            "enhanced_mode",
            "fake_ip_range",
            "fake_ip_filter",
            "default_nameserver",
            "proxy_server_nameserver",
            "direct_nameserver",
            "respect_rules",
            "fallback_filter",
        ],
        true,
    );

    let mut all_servers: Vec<(String, ParsedServer)> = Vec::new();
    let names = dns.get("nameserver");
    let ns_parsed;
    match names {
        None => err(&mut out, "dns.nameserver_empty", "dns.nameserver"),
        Some(v) => {
            if let Some(list) = string_list(&mut out, v, "dns.nameserver") {
                if list.is_empty() {
                    err(&mut out, "dns.nameserver_empty", "dns.nameserver");
                }
                ns_parsed = check_server_list(&mut out, "dns.nameserver", list, "normal");
                for (i, p) in ns_parsed.iter().enumerate() {
                    if let Some(s) = list.get(i).and_then(Value::as_str) {
                        all_servers.push((format!("dns.nameserver[{i}]"), p.clone()));
                        let _ = s;
                    }
                }
            }
        }
    }
    for key in ["fallback", "proxy_server_nameserver", "direct_nameserver"] {
        if let Some(v) = dns.get(key) {
            if let Some(list) = string_list(&mut out, v, &format!("dns.{key}")) {
                let parsed = check_server_list(&mut out, &format!("dns.{key}"), list, "normal");
                for (i, p) in parsed.into_iter().enumerate() {
                    all_servers.push((format!("dns.{key}[{i}]"), p));
                }
            }
        } else {
            err(&mut out, "settings.invalid_type", &format!("dns.{key}"));
        }
    }
    let mut bootstrap: Vec<Value> = Vec::new();
    if let Some(v) = dns.get("default_nameserver") {
        if let Some(list) = string_list(&mut out, v, "dns.default_nameserver") {
            check_server_list(&mut out, "dns.default_nameserver", list, "bootstrap");
            bootstrap = list.clone();
        }
    } else {
        err(&mut out, "settings.invalid_type", "dns.default_nameserver");
    }
    // Hostname resolvers need a bootstrap IP; "system" in nameserver also
    // breaks the cycle because the OS resolver does not depend on this config.
    let system_present = dns
        .get("nameserver")
        .and_then(Value::as_array)
        .is_some_and(|a| a.iter().any(|v| v.as_str() == Some("system")));
    let needs_bootstrap = all_servers.iter().any(|(_, p)| p.needs_bootstrap);
    if needs_bootstrap && bootstrap.is_empty() && !system_present {
        let mut x = Diagnostic::new(
            "dns.bootstrap_cycle",
            "dns.default_nameserver",
            Severity::Error,
            msg("dns.bootstrap_cycle"),
        );
        x.needs_user = true;
        out.push(x);
    }

    // Policy rows.
    let mut patterns: HashMap<String, usize> = HashMap::new();
    let mut policy_servers: Vec<(String, ParsedServer)> = Vec::new();
    if let Some(v) = dns.get("policy") {
        if let Some(rows) = v.as_array() {
            if rows.len() > MAX_POLICIES {
                err(&mut out, "dns.too_many", "dns.policy");
            }
            for (i, row) in rows.iter().enumerate() {
                let p = format!("dns.policy[{i}]");
                if !row.is_object() {
                    err(&mut out, "settings.invalid_type", &p);
                    continue;
                }
                check_unknown(&mut out, row, &p, &["pattern", "servers"], true);
                let pat = row.get("pattern").and_then(Value::as_str);
                match pat {
                    Some(s) if valid_pattern(s) => {
                        let key = s.to_ascii_lowercase();
                        if let Some(first) = patterns.insert(key, i) {
                            let mut x = Diagnostic::new(
                                "dns.policy_duplicate",
                                &p,
                                Severity::Error,
                                format!(
                                    "{} (first entry: {})",
                                    msg("dns.policy_duplicate"),
                                    first + 1
                                ),
                            );
                            x.needs_user = true;
                            x.redacted = false;
                            out.push(x);
                        }
                    }
                    _ => err(&mut out, "dns.policy_pattern", &format!("{p}.pattern")),
                }
                match row.get("servers").and_then(Value::as_array) {
                    Some(servers) => {
                        if servers.is_empty() {
                            err(&mut out, "dns.policy_empty", &format!("{p}.servers"));
                        }
                        let parsed =
                            check_server_list(&mut out, &format!("{p}.servers"), servers, "normal");
                        for (j, ps) in parsed.into_iter().enumerate() {
                            policy_servers.push((format!("dns.policy[{i}].servers[{j}]"), ps));
                        }
                    }
                    None => err(&mut out, "settings.invalid_type", &format!("{p}.servers")),
                }
            }
        } else {
            err(&mut out, "settings.invalid_type", "dns.policy");
        }
    } else {
        err(&mut out, "settings.invalid_type", "dns.policy");
    }
    let all_parsed: Vec<(String, ParsedServer)> = all_servers
        .iter()
        .cloned()
        .chain(policy_servers.iter().cloned())
        .collect();
    if all_parsed.iter().any(|(_, p)| p.needs_bootstrap)
        && bootstrap.is_empty()
        && !system_present
        && !out.iter().any(|x| x.code == "dns.bootstrap_cycle")
    {
        let mut x = Diagnostic::new(
            "dns.bootstrap_cycle",
            "dns.default_nameserver",
            Severity::Error,
            msg("dns.bootstrap_cycle"),
        );
        x.needs_user = true;
        out.push(x);
    }

    let mode = effective_enhanced_mode(settings, None);
    if let Some(v) = dns.get("enhanced_mode") {
        if !matches!(v.as_str(), Some("inherit" | "redir-host" | "fake-ip")) {
            err(&mut out, "dns.enhanced_mode", "dns.enhanced_mode");
        }
    } else {
        err(&mut out, "settings.invalid_type", "dns.enhanced_mode");
    }

    // Exclusions are validated before fake-IP range so conflicts are located.
    let mut excludes: Vec<((IpAddr, u8), usize)> = Vec::new();
    let Some(tun) = settings.get("tun") else {
        err(&mut out, "settings.invalid_type", "tun");
        return out;
    };
    if !tun.is_object() {
        err(&mut out, "settings.invalid_type", "tun");
        return out;
    }
    check_unknown(
        &mut out,
        tun,
        "tun",
        &[
            "stack",
            "auto_route",
            "auto_detect_interface",
            "strict_route",
            "dns_hijack",
            "route_exclude_address",
            "mtu",
            "interface",
            "ipv6_route",
            "device",
        ],
        true,
    );
    if let Some(v) = tun.get("route_exclude_address") {
        if let Some(list) = string_list(&mut out, v, "tun.route_exclude_address") {
            if list.len() > MAX_FILTER {
                err(&mut out, "dns.too_many", "tun.route_exclude_address");
            }
            let mut seen = BTreeSet::new();
            for (i, item) in list.iter().enumerate() {
                let p = format!("tun.route_exclude_address[{i}]");
                let Some(s) = item.as_str() else {
                    err(&mut out, "tun.cidr_invalid", &p);
                    continue;
                };
                let Some(cidr) = parse_cidr(s) else {
                    err(&mut out, "tun.cidr_invalid", &p);
                    continue;
                };
                if cidr.1 == 0 {
                    d(&mut out, "tun.excludes_all", &p, Severity::Blocking, true);
                }
                let key = (normalized(cidr.0, cidr.1), cidr.1);
                if !seen.insert(key) {
                    err(&mut out, "tun.cidr_duplicate", &p);
                    continue;
                }
                if let Some((_, j)) = excludes.iter().find(|((oip, op), _)| {
                    cidr_contains((*oip, *op), cidr) || cidr_contains(cidr, (*oip, *op))
                }) {
                    let mut x = Diagnostic::new(
                        "tun.cidr_overlap",
                        &p,
                        Severity::Error,
                        format!("{} (entry {})", msg("tun.cidr_overlap"), j + 1),
                    );
                    x.needs_user = true;
                    x.redacted = false;
                    out.push(x);
                }
                excludes.push((cidr, i));
            }
        }
    } else {
        err(
            &mut out,
            "settings.invalid_type",
            "tun.route_exclude_address",
        );
    }

    if mode == "fake-ip" {
        if !caps.fake_ip {
            blocking(
                &mut out,
                "platform.fake_ip_unavailable",
                "dns.enhanced_mode",
            );
        }
        match dns
            .get("fake_ip_range")
            .and_then(Value::as_str)
            .and_then(parse_cidr)
        {
            Some((ip, prefix)) if ip.is_ipv4() && (8..=30).contains(&prefix) => {
                for (k, (p, _)) in all_parsed.iter().enumerate() {
                    if let Some(sip) = all_parsed[k].1.ip
                        && sip.is_ipv4()
                        && cidr_contains((ip, prefix), (sip, 32))
                    {
                        err(&mut out, "dns.fake_ip_conflict_resolver", p);
                    }
                }
                for (idx, _) in bootstrap.iter().enumerate() {
                    if let Some(s) = bootstrap[idx].as_str()
                        && let Ok(sip) = s.parse::<IpAddr>()
                        && sip.is_ipv4()
                        && cidr_contains((ip, prefix), (sip, 32))
                    {
                        err(
                            &mut out,
                            "dns.fake_ip_conflict_resolver",
                            &format!("dns.default_nameserver[{idx}]"),
                        );
                    }
                }
                for ((oip, op), i) in &excludes {
                    if cidr_contains((*oip, *op), (ip, prefix))
                        || cidr_contains((ip, prefix), (*oip, *op))
                    {
                        err(
                            &mut out,
                            "dns.fake_ip_conflict_route",
                            &format!("tun.route_exclude_address[{i}]"),
                        );
                    }
                }
            }
            _ => err(&mut out, "dns.fake_ip_range_invalid", "dns.fake_ip_range"),
        }
    } else if let Some(s) = dns.get("fake_ip_range").and_then(Value::as_str) {
        if parse_cidr(s).map(|(ip, _)| !ip.is_ipv4()).unwrap_or(true) {
            err(&mut out, "dns.fake_ip_range_invalid", "dns.fake_ip_range");
        }
    } else {
        err(&mut out, "dns.fake_ip_range_invalid", "dns.fake_ip_range");
    }

    // Fake-IP filter: ordered, duplicates are errors rather than silent dedupe.
    if let Some(v) = dns.get("fake_ip_filter") {
        if let Some(list) = string_list(&mut out, v, "dns.fake_ip_filter") {
            if list.len() > MAX_FILTER {
                err(&mut out, "dns.too_many", "dns.fake_ip_filter");
            }
            let mut seen = BTreeSet::new();
            for (i, item) in list.iter().enumerate() {
                let p = format!("dns.fake_ip_filter[{i}]");
                match item.as_str() {
                    Some(s) if valid_pattern(s) => {
                        if !seen.insert(s.to_ascii_lowercase()) {
                            err(&mut out, "dns.duplicate_pattern", &p);
                        }
                    }
                    _ => err(&mut out, "dns.fake_ip_filter_invalid", &p),
                }
            }
        }
    } else {
        err(&mut out, "settings.invalid_type", "dns.fake_ip_filter");
    }

    if let Some(v) = dns.get("fallback_filter") {
        if !v.is_object() {
            err(&mut out, "settings.invalid_type", "dns.fallback_filter");
        } else {
            check_unknown(
                &mut out,
                v,
                "dns.fallback_filter",
                &["geoip", "geoip_code", "ipcidr", "domain"],
                true,
            );
            bool_field(&mut out, v, "geoip", "dns.fallback_filter");
            match v.get("geoip_code").and_then(Value::as_str) {
                Some(s)
                    if !s.is_empty()
                        && s.len() <= 8
                        && s.chars().all(|c| c.is_ascii_alphabetic()) => {}
                _ => err(
                    &mut out,
                    "dns.fallback_filter_geoip_code",
                    "dns.fallback_filter.geoip_code",
                ),
            }
            for key in ["ipcidr", "domain"] {
                if let Some(list) = v.get(key).and_then(Value::as_array) {
                    if list.len() > MAX_FILTER {
                        err(
                            &mut out,
                            "dns.too_many",
                            &format!("dns.fallback_filter.{key}"),
                        );
                    }
                    for (i, item) in list.iter().enumerate() {
                        let p = format!("dns.fallback_filter.{key}[{i}]");
                        match item.as_str() {
                            Some(s) if key == "ipcidr" && parse_cidr(s).is_some() => {}
                            Some(s) if key == "domain" && valid_pattern(s) => {}
                            _ => err(
                                &mut out,
                                if key == "ipcidr" {
                                    "dns.fallback_filter_ipcidr"
                                } else {
                                    "dns.fallback_filter_domain"
                                },
                                &p,
                            ),
                        }
                    }
                } else {
                    err(
                        &mut out,
                        "settings.invalid_type",
                        &format!("dns.fallback_filter.{key}"),
                    );
                }
            }
        }
    } else {
        err(&mut out, "settings.invalid_type", "dns.fallback_filter");
    }

    let respect = bool_field(&mut out, dns, "respect_rules", "dns");
    if respect == Some(true) {
        let proxy_empty = dns
            .get("proxy_server_nameserver")
            .and_then(Value::as_array)
            .is_some_and(Vec::is_empty);
        if proxy_empty {
            err(
                &mut out,
                "dns.respect_rules_needs_server",
                "dns.proxy_server_nameserver",
            );
        }
    }

    // TUN validation.
    match tun.get("stack").and_then(Value::as_str) {
        Some("system" | "gvisor" | "mixed") => {}
        _ => err(&mut out, "tun.stack", "tun.stack"),
    }
    for key in [
        "auto_route",
        "auto_detect_interface",
        "strict_route",
        "ipv6_route",
    ] {
        bool_field(&mut out, tun, key, "tun");
    }
    if let Some(v) = tun.get("dns_hijack") {
        if let Some(list) = string_list(&mut out, v, "tun.dns_hijack") {
            if list.len() > 64 {
                err(&mut out, "dns.too_many", "tun.dns_hijack");
            }
            for (i, item) in list.iter().enumerate() {
                let p = format!("tun.dns_hijack[{i}]");
                if item.as_str().is_none_or(|s| !valid_hijack(s)) {
                    err(&mut out, "tun.dns_hijack", &p);
                }
            }
        }
    } else {
        err(&mut out, "settings.invalid_type", "tun.dns_hijack");
    }
    let mtu_ok = match tun.get("mtu") {
        Some(v) => v.as_u64(),
        _ => None,
    };
    match mtu_ok {
        Some(v) if (MTU_MIN..=MTU_MAX).contains(&v) => {
            if v < 1280 && tun.get("ipv6_route").and_then(Value::as_bool) == Some(true) {
                err(&mut out, "tun.mtu_ipv6", "tun.mtu");
            }
        }
        _ => err(&mut out, "tun.mtu_invalid", "tun.mtu"),
    }
    let auto_detect = tun
        .get("auto_detect_interface")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    match tun.get("interface").and_then(Value::as_str) {
        Some("auto") => {
            if !auto_detect {
                err(
                    &mut out,
                    "tun.interface_auto_requires_detection",
                    "tun.interface",
                );
            }
        }
        Some(s) if !s.is_empty() && s.len() <= 64 => {
            if auto_detect {
                err(&mut out, "tun.interface_conflict", "tun.interface");
            }
            if !caps.known_interfaces.iter().any(|k| k == s) {
                err(&mut out, "tun.unknown_interface", "tun.interface");
            }
        }
        _ => err(&mut out, "tun.interface_conflict", "tun.interface"),
    }
    match tun.get("device").and_then(Value::as_str) {
        Some(s)
            if (1..=32).contains(&s.len())
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
                && s != "auto" => {}
        _ => err(&mut out, "tun.device", "tun.device"),
    }
    if tun.get("ipv6_route").and_then(Value::as_bool) == Some(true) && !ipv6 {
        err(&mut out, "tun.ipv6_route_disabled", "tun.ipv6_route");
    }
    // Android owns the tunnel via VpnService. Keep validating the profile,
    // but the lack of a desktop TUN must not block DNS-only application.
    if !caps.tun && caps.platform != "android" {
        blocking(&mut out, "platform.tun_unavailable", "tun");
    }
    if !ipv6
        && all_parsed
            .iter()
            .any(|(_, p)| matches!(p.ip, Some(ip) if ip.is_ipv6()))
    {
        warn(&mut out, "dns.ipv6_disabled_warning", "dns.nameserver");
    }
    out
}

fn valid_hijack(s: &str) -> bool {
    let rest = s
        .strip_prefix("udp://")
        .or_else(|| s.strip_prefix("tcp://"))
        .unwrap_or(s);
    if let Some(port) = rest.strip_prefix("any:") {
        return port.parse::<u16>().is_ok_and(|p| p != 0);
    }
    rest.parse::<std::net::SocketAddr>()
        .is_ok_and(|a| a.port() != 0)
}

pub fn valid_pattern(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 253
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '*' | '+' | ':'))
}

/// A compact redacted summary for diagnostics data and evidence.
pub fn classify(diags: &[Diagnostic]) -> Value {
    let mut by_severity = serde_json::Map::new();
    for sev in ["blocking", "error", "warning", "info"] {
        by_severity.insert(
            sev.into(),
            json!(diags.iter().filter(|d| severity_key(d) == sev).count()),
        );
    }
    json!({"valid": is_valid(diags), "counts": by_severity, "codes": diags.iter().map(|d| d.code.clone()).collect::<Vec<_>>()})
}
pub fn severity_key(d: &Diagnostic) -> &'static str {
    match d.severity {
        Severity::Blocking => "blocking",
        Severity::Error => "error",
        Severity::Warning => "warning",
        Severity::Info => "info",
    }
}
