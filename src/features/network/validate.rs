//! Compact validation for DNS and TUN advanced settings.
use super::model::NetworkConfig;
use serde_json::Value;
use std::collections::BTreeSet;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

const MAX_SERVERS: usize = 8;
const MAX_POLICY: usize = 64;
const MAX_FILTER: usize = 64;
const MIN_MTU: u64 = 576;
const MAX_MTU: u64 = 65535;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValidationError {
    pub code: &'static str,
    pub path: String,
}

impl ValidationError {
    pub fn new(code: &'static str, path: impl Into<String>) -> Self {
        Self {
            code,
            path: path.into(),
        }
    }
}

/// Parse an IPv4/IPv6 CIDR. Host bits are permitted (e.g. `198.18.0.1/16`).
pub fn parse_cidr(s: &str) -> Option<(IpAddr, u8)> {
    let (addr, prefix) = s.split_once('/')?;
    if addr.contains(' ') || addr.contains('@') {
        return None;
    }
    let ip: IpAddr = addr.parse().ok()?;
    let prefix: u8 = prefix.parse().ok()?;
    let max = if ip.is_ipv4() { 32 } else { 128 };
    (prefix <= max).then_some((ip, prefix))
}

fn normalized(ip: IpAddr, prefix: u8) -> IpAddr {
    match ip {
        IpAddr::V4(v) => {
            let mask = if prefix == 0 {
                0
            } else {
                u32::MAX << (32 - prefix)
            };
            IpAddr::V4(Ipv4Addr::from(u32::from(v) & mask))
        }
        IpAddr::V6(v) => {
            let mask = if prefix == 0 {
                0
            } else {
                u128::MAX << (128 - prefix)
            };
            IpAddr::V6(Ipv6Addr::from(u128::from(v) & mask))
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
            shift == 32 || (u32::from(a) >> shift) == (u32::from(b) >> shift)
        }
        (IpAddr::V6(a), IpAddr::V6(b)) => {
            let shift = 128 - outer.1;
            shift == 128 || (u128::from(a) >> shift) == (u128::from(b) >> shift)
        }
        _ => false,
    }
}

fn valid_nonempty(s: &str, max: usize) -> bool {
    !s.is_empty() && s.len() <= max && !s.chars().any(|c| c.is_whitespace() || c.is_control())
}

fn valid_pattern(s: &str) -> bool {
    valid_nonempty(s, 253)
        && !s.contains('?')
        && !s.contains('<')
        && !s.contains('>')
        && !s.contains("..")
}

#[derive(Clone, Debug)]
struct ParsedServer {
    needs_bootstrap: bool,
    ip: Option<IpAddr>,
}

fn parse_server(s: &str) -> Result<ParsedServer, &'static str> {
    if s == "system" {
        return Ok(ParsedServer {
            needs_bootstrap: false,
            ip: None,
        });
    }
    if !valid_nonempty(s, 256) {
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
        let host = url
            .host_str()
            .ok_or("dns.server_scheme")?
            .trim_matches(['[', ']']);
        if host.is_empty() {
            return Err("dns.server_scheme");
        }
        if url.port() == Some(0)
            || (url.port().is_none()
                && s.rsplit_once(':')
                    .is_some_and(|(_, after)| after == "0" || after == "0/"))
        {
            return Err("dns.server_port");
        }
        let ip = host.parse::<IpAddr>().ok();
        return Ok(ParsedServer {
            needs_bootstrap: ip.is_none(),
            ip,
        });
    }
    if let Ok(ip) = s.parse::<IpAddr>() {
        return Ok(ParsedServer {
            needs_bootstrap: false,
            ip: Some(ip),
        });
    }
    if let Ok(sa) = s.parse::<SocketAddr>() {
        if sa.port() == 0 {
            return Err("dns.server_port");
        }
        return Ok(ParsedServer {
            needs_bootstrap: false,
            ip: Some(sa.ip()),
        });
    }
    Err("dns.server_syntax")
}

fn is_ip_bootstrap(s: &str) -> bool {
    s == "system"
        || s.parse::<IpAddr>().is_ok()
        || s.parse::<SocketAddr>().is_ok_and(|a| a.port() != 0)
}

fn check_server_list(
    out: &mut Vec<ValidationError>,
    path: &str,
    list: &[Value],
    bootstrap_only: bool,
) -> Vec<(String, ParsedServer)> {
    let mut parsed = Vec::new();
    let mut seen = BTreeSet::new();
    if list.len() > MAX_SERVERS {
        out.push(ValidationError::new("dns.too_many", path));
    }
    for (i, item) in list.iter().enumerate() {
        let p = format!("{path}[{i}]");
        let Some(s) = item.as_str() else {
            out.push(ValidationError::new("dns.server_syntax", &p));
            continue;
        };
        if bootstrap_only {
            if !is_ip_bootstrap(s) {
                out.push(ValidationError::new("dns.default_server_not_ip", &p));
            }
            continue;
        }
        if s.is_empty() {
            out.push(ValidationError::new("dns.server_empty", &p));
            continue;
        }
        match parse_server(s) {
            Ok(ps) => {
                if !seen.insert(s.to_ascii_lowercase()) {
                    out.push(ValidationError::new("dns.duplicate_server", &p));
                }
                parsed.push((p, ps));
            }
            Err(code) => out.push(ValidationError::new(code, &p)),
        }
    }
    parsed
}

/// Validate a typed `NetworkConfig`.
pub fn validate_config(cfg: &NetworkConfig) -> Vec<ValidationError> {
    validate_json(&cfg.to_advanced_json())
}

/// Validate an `advanced` JSON settings document.
pub fn validate_json(settings: &Value) -> Vec<ValidationError> {
    let mut out = Vec::new();
    let Some(dns) = settings.get("dns").and_then(Value::as_object) else {
        out.push(ValidationError::new("settings.invalid_type", "dns"));
        return out;
    };
    let Some(tun) = settings.get("tun").and_then(Value::as_object) else {
        out.push(ValidationError::new("settings.invalid_type", "tun"));
        return out;
    };

    let mut all_parsed = Vec::new();
    let nameserver = dns
        .get("nameserver")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    if nameserver.is_empty() {
        out.push(ValidationError::new(
            "dns.nameserver_empty",
            "dns.nameserver",
        ));
    }
    all_parsed.extend(check_server_list(
        &mut out,
        "dns.nameserver",
        nameserver,
        false,
    ));

    for key in ["fallback", "proxy_server_nameserver", "direct_nameserver"] {
        if let Some(list) = dns.get(key).and_then(Value::as_array) {
            all_parsed.extend(check_server_list(
                &mut out,
                &format!("dns.{key}"),
                list,
                false,
            ));
        }
    }

    let bootstrap = dns
        .get("default_nameserver")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    check_server_list(&mut out, "dns.default_nameserver", bootstrap, true);

    if let Some(rows) = dns.get("policy").and_then(Value::as_array) {
        if rows.len() > MAX_POLICY {
            out.push(ValidationError::new("dns.too_many", "dns.policy"));
        }
        let mut seen_pat = BTreeSet::new();
        for (i, row) in rows.iter().enumerate() {
            let p = format!("dns.policy[{i}]");
            let pat = row.get("pattern").and_then(Value::as_str).unwrap_or("");
            if !valid_pattern(pat) {
                out.push(ValidationError::new("dns.policy_pattern_invalid", &p));
            } else if !seen_pat.insert(pat.to_ascii_lowercase()) {
                out.push(ValidationError::new("dns.duplicate_pattern", &p));
            }
            let servers = row
                .get("servers")
                .and_then(Value::as_array)
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            if servers.is_empty() {
                out.push(ValidationError::new("dns.policy_servers_empty", &p));
            }
            all_parsed.extend(check_server_list(
                &mut out,
                &format!("{p}.servers"),
                servers,
                false,
            ));
        }
    }

    if all_parsed.iter().any(|(_, ps)| ps.needs_bootstrap) && bootstrap.is_empty() {
        out.push(ValidationError::new(
            "dns.bootstrap_cycle",
            "dns.default_nameserver",
        ));
    }

    let respect_rules = dns
        .get("respect_rules")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let proxy_empty = dns
        .get("proxy_server_nameserver")
        .and_then(Value::as_array)
        .is_none_or(Vec::is_empty);
    if respect_rules && proxy_empty {
        out.push(ValidationError::new(
            "dns.respect_rules_needs_server",
            "dns.proxy_server_nameserver",
        ));
    }

    let mode = dns
        .get("enhanced_mode")
        .and_then(Value::as_str)
        .unwrap_or("inherit");
    if !matches!(mode, "inherit" | "redir-host" | "fake-ip") {
        out.push(ValidationError::new(
            "dns.enhanced_mode",
            "dns.enhanced_mode",
        ));
    }

    // TUN validation
    let mut excludes: Vec<(IpAddr, u8)> = Vec::new();
    if let Some(list) = tun.get("route_exclude_address").and_then(Value::as_array) {
        if list.len() > MAX_FILTER {
            out.push(ValidationError::new(
                "dns.too_many",
                "tun.route_exclude_address",
            ));
        }
        let mut seen = BTreeSet::new();
        for (i, item) in list.iter().enumerate() {
            let p = format!("tun.route_exclude_address[{i}]");
            let Some(cidr) = item.as_str().and_then(parse_cidr) else {
                out.push(ValidationError::new("tun.cidr_invalid", &p));
                continue;
            };
            if cidr.1 == 0 {
                out.push(ValidationError::new("tun.excludes_all", &p));
            }
            let key = (normalized(cidr.0, cidr.1), cidr.1);
            if !seen.insert(key) {
                out.push(ValidationError::new("tun.cidr_duplicate", &p));
                continue;
            }
            if excludes
                .iter()
                .any(|o| cidr_contains(*o, cidr) || cidr_contains(cidr, *o))
            {
                out.push(ValidationError::new("tun.cidr_overlap", &p));
            }
            excludes.push(cidr);
        }
    }

    match tun.get("mtu").and_then(Value::as_u64) {
        Some(mtu) if (MIN_MTU..=MAX_MTU).contains(&mtu) => {}
        _ => out.push(ValidationError::new("tun.mtu_range", "tun.mtu")),
    }

    // Fake-IP range validation
    let range_str = dns
        .get("fake_ip_range")
        .and_then(Value::as_str)
        .unwrap_or("");
    if mode == "fake-ip" {
        match parse_cidr(range_str) {
            Some((ip, prefix)) if ip.is_ipv4() && (8..=30).contains(&prefix) => {
                let loopback = (IpAddr::V4(Ipv4Addr::new(127, 0, 0, 0)), 8);
                let unspec = (IpAddr::V4(Ipv4Addr::new(0, 0, 0, 0)), 8);
                if cidr_contains(loopback, (ip, prefix))
                    || cidr_contains((ip, prefix), loopback)
                    || cidr_contains(unspec, (ip, prefix))
                    || cidr_contains((ip, prefix), unspec)
                {
                    out.push(ValidationError::new(
                        "dns.fake_ip_conflict_reserved",
                        "dns.fake_ip_range",
                    ));
                }
                for (p, ps) in &all_parsed {
                    if let Some(sip) = ps.ip
                        && sip.is_ipv4()
                        && cidr_contains((ip, prefix), (sip, 32))
                    {
                        out.push(ValidationError::new("dns.fake_ip_conflict_resolver", p));
                    }
                }
                for (i, item) in bootstrap.iter().enumerate() {
                    if let Some(sip) = item.as_str().and_then(|s| s.parse::<IpAddr>().ok())
                        && sip.is_ipv4()
                        && cidr_contains((ip, prefix), (sip, 32))
                    {
                        out.push(ValidationError::new(
                            "dns.fake_ip_conflict_resolver",
                            format!("dns.default_nameserver[{i}]"),
                        ));
                    }
                }
                for (i, ex) in excludes.iter().enumerate() {
                    if cidr_contains(*ex, (ip, prefix)) || cidr_contains((ip, prefix), *ex) {
                        out.push(ValidationError::new(
                            "dns.fake_ip_conflict_route",
                            format!("tun.route_exclude_address[{i}]"),
                        ));
                    }
                }
            }
            _ => out.push(ValidationError::new(
                "dns.fake_ip_range_invalid",
                "dns.fake_ip_range",
            )),
        }
    } else if !range_str.is_empty() && parse_cidr(range_str).is_none_or(|(ip, _)| !ip.is_ipv4()) {
        out.push(ValidationError::new(
            "dns.fake_ip_range_invalid",
            "dns.fake_ip_range",
        ));
    }

    if let Some(list) = dns.get("fake_ip_filter").and_then(Value::as_array) {
        if list.len() > MAX_FILTER {
            out.push(ValidationError::new("dns.too_many", "dns.fake_ip_filter"));
        }
        let mut seen = BTreeSet::new();
        for (i, item) in list.iter().enumerate() {
            let p = format!("dns.fake_ip_filter[{i}]");
            match item.as_str() {
                Some(s) if valid_pattern(s) => {
                    if !seen.insert(s.to_ascii_lowercase()) {
                        out.push(ValidationError::new("dns.duplicate_pattern", &p));
                    }
                }
                _ => out.push(ValidationError::new("dns.fake_ip_filter_invalid", &p)),
            }
        }
    }

    if let Some(ff) = dns.get("fallback_filter").and_then(Value::as_object) {
        if let Some(code) = ff.get("geoip_code").and_then(Value::as_str)
            && (code.len() != 2 || !code.bytes().all(|b| b.is_ascii_alphabetic()))
        {
            out.push(ValidationError::new(
                "dns.fallback_filter_code",
                "dns.fallback_filter.geoip_code",
            ));
        }
        if let Some(list) = ff.get("ipcidr").and_then(Value::as_array) {
            for (i, item) in list.iter().enumerate() {
                if item.as_str().and_then(parse_cidr).is_none() {
                    out.push(ValidationError::new(
                        "dns.fallback_filter_cidr",
                        format!("dns.fallback_filter.ipcidr[{i}]"),
                    ));
                }
            }
        }
        if let Some(list) = ff.get("domain").and_then(Value::as_array) {
            for (i, item) in list.iter().enumerate() {
                if !item.as_str().is_some_and(valid_pattern) {
                    out.push(ValidationError::new(
                        "dns.fallback_filter_domain",
                        format!("dns.fallback_filter.domain[{i}]"),
                    ));
                }
            }
        }
    }

    out
}
