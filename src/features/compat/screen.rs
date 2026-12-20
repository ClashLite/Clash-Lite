//! Semantic screening and final client-side safety enforcement.
//! This is pure: no filesystem, process or network access happens here.

use super::redact::{Scrubber, is_sensitive_path};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};

pub const LAN_RANGES: [&str; 8] = [
    "127.0.0.0/8",
    "10.0.0.0/8",
    "172.16.0.0/12",
    "192.168.0.0/16",
    "169.254.0.0/16",
    "::1/128",
    "fc00::/7",
    "fe80::/10",
];

pub const WHITELIST: [&str; 17] = [
    "mode",
    "port",
    "socks-port",
    "mixed-port",
    "ipv6",
    "proxies",
    "proxy-providers",
    "rule-providers",
    "proxy-groups",
    "rules",
    "sub-rules",
    "hosts",
    "authentication",
    "unified-delay",
    "tcp-concurrent",
    "find-process-mode",
    "global-client-fingerprint",
];

pub const CLIENT_MANAGED: [&str; 17] = [
    "allow-lan",
    "bind-address",
    "lan-allowed-ips",
    "external-controller",
    "secret",
    "external-controller-tls",
    "external-controller-unix",
    "external-controller-pipe",
    "external-ui",
    "external-ui-name",
    "external-ui-url",
    "external-doh-server",
    "log-level",
    "geo-auto-update",
    "geox-url",
    "tproxy-port",
    "redir-port",
];

pub const DNS_KNOWN: [&str; 29] = [
    "enable",
    "ipv6",
    "listen",
    "enhanced-mode",
    "fake-ip-range",
    "fake-ip-filter",
    "fake-ip-filter-mode",
    "default-nameserver",
    "nameserver",
    "fallback",
    "fallback-filter",
    "proxy-server-nameserver",
    "direct-nameserver",
    "nameserver-policy",
    "respect-rules",
    "use-hosts",
    "use-system-hosts",
    "search",
    "cache-algorithm",
    "prefer-h3",
    "respect-rules",
    "cache-max-size",
    "cache-max-age",
    "serve-stale",
    "fallback-filter",
    "nameserver-policy",
    "edns-client-subnet",
    "tls",
    "https",
];
pub const TUN_KNOWN: [&str; 34] = [
    "enable",
    "stack",
    "device",
    "auto-route",
    "auto-detect-interface",
    "dns-hijack",
    "strict-route",
    "auto-redirect",
    "mtu",
    "gso",
    "uid",
    "include-uid",
    "exclude-uid",
    "include-uid-range",
    "exclude-uid-range",
    "include-android-user",
    "include-package",
    "exclude-package",
    "include-interface",
    "exclude-interface",
    "include-interface-ip",
    "exclude-interface-ip",
    "include-ip",
    "exclude-ip",
    "endpoint-independent-nat",
    "udp-timeout",
    "route-address",
    "route-address-set",
    "file-descriptor",
    "inet4-address",
    "inet6-address",
    "route-exclude-address",
    "ipv6-route",
    "interface",
];
pub const SNIFFER_KNOWN: [&str; 11] = [
    "enable",
    "sniff",
    "parse-pure-ip",
    "force-dns-mapping",
    "override-destination",
    "force-domain",
    "skip-domain",
    "sniffing",
    "port-whitelist",
    "override-destination",
    "force-dns-mapping",
];
pub const PROFILE_KNOWN: [&str; 5] = [
    "store-selected",
    "store-fake-ip",
    "store-dns",
    "cache-dir",
    "store-mode",
];
pub const BUILTIN_TARGETS: [&str; 6] = [
    "DIRECT",
    "REJECT",
    "REJECT-DROP",
    "PASS",
    "COMPATIBLE",
    "GLOBAL",
];
pub const PROXY_TYPES: [&str; 25] = [
    "ss",
    "ssr",
    "vmess",
    "vless",
    "trojan",
    "hysteria",
    "hysteria2",
    "tuic",
    "wireguard",
    "http",
    "socks5",
    "socks",
    "snell",
    "anytls",
    "ssh",
    "mieru",
    "direct",
    "dns",
    "dummy",
    "select",
    "url-test",
    "fallback",
    "load-balance",
    "relay",
    "smux",
];
pub const RULE_TYPES: [&str; 33] = [
    "DOMAIN",
    "DOMAIN-SUFFIX",
    "DOMAIN-KEYWORD",
    "DOMAIN-REGEX",
    "DOMAIN-WILDCARD",
    "GEOSITE",
    "GEOIP",
    "IP-CIDR",
    "IP-CIDR6",
    "IP-SUFFIX",
    "IP-ASN",
    "SRC-IP-CIDR",
    "SRC-GEOIP",
    "SRC-PORT",
    "DST-PORT",
    "IN-PORT",
    "PROCESS-NAME",
    "PROCESS-PATH",
    "PROCESS-NAME-REGEX",
    "PROCESS-PATH-REGEX",
    "PROCESS-NAME-WILDCARD",
    "UID",
    "AND",
    "OR",
    "NOT",
    "RULE-SET",
    "SUB-RULES",
    "MATCH",
    "FINAL",
    "NETWORK",
    "DSCP",
    "UDP",
    "IN-TYPE",
];

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Options {
    pub api_port: u16,
    #[serde(default)]
    pub control_secret: String,
    #[serde(default)]
    pub allow_lan: bool,
    #[serde(default)]
    pub ipv6: bool,
    #[serde(default)]
    pub tun_allowed: bool,
    #[serde(default)]
    pub reserved_ports: Vec<u16>,
    #[serde(default)]
    pub acknowledged: Vec<String>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            api_port: 7897,
            control_secret: String::new(),
            allow_lan: false,
            ipv6: false,
            tun_allowed: false,
            reserved_ports: Vec::new(),
            acknowledged: Vec::new(),
        }
    }
}

impl Options {
    pub fn parse(v: Option<&Value>) -> Result<Self, (String, String)> {
        let Some(v) = v else {
            return Ok(Self::default());
        };
        let Some(o) = v.as_object() else {
            return Err(("options_invalid".into(), "options must be an object".into()));
        };
        let Some(api_port) = o
            .get("api_port")
            .and_then(Value::as_u64)
            .filter(|p| (1..=65535).contains(p))
        else {
            return Err((
                "options_api_port".into(),
                "options.api_port must be an integer in 1..=65535".into(),
            ));
        };
        let get_bool = |k: &str| -> Result<bool, (String, String)> {
            match o.get(k) {
                None | Some(Value::Null) => Ok(false),
                Some(Value::Bool(b)) => Ok(*b),
                _ => Err((
                    format!("options_{k}_invalid"),
                    format!("options.{k} must be a boolean"),
                )),
            }
        };
        let allow_lan = get_bool("allow_lan")?;
        let ipv6 = get_bool("ipv6")?;
        let tun_allowed = get_bool("tun_allowed")?;
        let control_secret = match o.get("control_secret") {
            None | Some(Value::Null) => String::new(),
            Some(Value::String(s)) if s.len() <= 512 && !s.chars().any(|c| c.is_control()) => {
                s.clone()
            }
            _ => {
                return Err((
                    "options_secret_invalid".into(),
                    "options.control_secret must be a short control-free string".into(),
                ));
            }
        };
        let mut reserved_ports = Vec::new();
        if let Some(r) = o.get("reserved_ports") {
            let arr = r.as_array().ok_or((
                "options_reserved_invalid".into(),
                "options.reserved_ports must be an array of ports".into(),
            ))?;
            for (i, item) in arr.iter().enumerate() {
                let p = item.as_u64().filter(|p| (1..=65535).contains(p)).ok_or((
                    "options_reserved_invalid".into(),
                    format!("options.reserved_ports[{i}] is not a port"),
                ))?;
                reserved_ports.push(p as u16);
            }
        }
        let mut acknowledged = Vec::new();
        if let Some(a) = o.get("acknowledged") {
            let arr = a.as_array().ok_or((
                "options_ack_invalid".into(),
                "options.acknowledged must be an array of paths".into(),
            ))?;
            for item in arr {
                let s = item.as_str().filter(|s| s.len() <= 256).ok_or((
                    "options_ack_invalid".into(),
                    "acknowledged entries must be paths".into(),
                ))?;
                if !acknowledged.iter().any(|x| x == s) {
                    acknowledged.push(s.to_string());
                }
            }
        }
        Ok(Self {
            api_port: api_port as u16,
            control_secret,
            allow_lan,
            ipv6,
            tun_allowed,
            reserved_ports,
            acknowledged,
        })
    }
    pub fn sanitized_public(&self) -> Value {
        json!({ "api_port": self.api_port, "allow_lan": self.allow_lan, "ipv6": self.ipv6, "tun_allowed": self.tun_allowed, "reserved_ports": self.reserved_ports, "acknowledged": self.acknowledged, "has_custom_secret": !self.control_secret.is_empty() })
    }
    pub fn is_acknowledged(&self, path: &str) -> bool {
        self.acknowledged.iter().any(|p| p == path)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct FieldTrace {
    pub path: String,
    pub classification: String,
    pub decision: String,
    pub action: String,
    pub reason: String,
    pub verification: String,
    pub source: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Screen {
    pub tree: Value,
    pub traces: Vec<FieldTrace>,
    pub diagnostics: Vec<CompatDiag>,
    pub needs_confirmation: Vec<String>,
    pub accepted_unproven: Vec<String>,
    pub blocked: bool,
    #[serde(skip)]
    pub applied_fields: Vec<String>,
}

impl Screen {
    pub fn new(tree: Value) -> Self {
        Self {
            tree,
            ..Default::default()
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CompatDiag {
    pub code: String,
    pub path: String,
    pub severity: String,
    pub message: String,
    pub retryable: bool,
    pub needs_user: bool,
    pub redacted: bool,
}
impl CompatDiag {
    pub fn error(code: &str, path: &str, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            path: path.into(),
            severity: "error".into(),
            message: message.into(),
            retryable: false,
            needs_user: false,
            redacted: true,
        }
    }
    pub fn warning(code: &str, path: &str, needs_user: bool, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            path: path.into(),
            severity: if needs_user {
                "warning".into()
            } else {
                "info".into()
            },
            message: message.into(),
            retryable: false,
            needs_user,
            redacted: true,
        }
    }
}

pub fn path_join(base: &str, key: &str) -> String {
    if base.is_empty() {
        key.to_string()
    } else {
        format!("{base}.{key}")
    }
}

pub fn trace(
    path: &str,
    classification: &str,
    decision: &str,
    action: &str,
    reason: &str,
    verification: &str,
) -> FieldTrace {
    FieldTrace {
        path: path.into(),
        classification: classification.into(),
        decision: decision.into(),
        action: action.into(),
        reason: reason.into(),
        verification: verification.into(),
        source: "raw".into(),
    }
}

fn is_sensitive_unknown(key: &str, value: &Value) -> bool {
    if is_sensitive_path(key) {
        return true;
    }
    let scrub = Scrubber::new();
    let mut probe = scrub;
    probe.collect_from(value);
    // Unknown keys are also treated as sensitive when they look like URLs,
    // credentials, network addresses or filesystem locations.
    let lower = key.to_ascii_lowercase();
    if [
        "url", "uri", "host", "addr", "endpoint", "path", "file", "dir", "secret", "token", "key",
        "pass", "auth", "cred",
    ]
    .iter()
    .any(|w| lower.contains(w))
    {
        return true;
    }
    !probe.is_empty()
}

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

fn type_name(v: &Value) -> &'static str {
    match v {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

fn err(screen: &mut Screen, code: &str, path: &str, msg: impl Into<String>) {
    screen.blocked = true;
    screen.diagnostics.push(CompatDiag::error(code, path, msg));
}

fn need_bool(screen: &mut Screen, map: &Map<String, Value>, key: &str, path: &str) -> bool {
    match map.get(key) {
        None => true,
        Some(Value::Bool(_)) => true,
        Some(other) => {
            err(
                screen,
                "compat_type",
                path,
                format!("expected boolean, got {}", type_name(other)),
            );
            false
        }
    }
}

fn need_string(screen: &mut Screen, map: &Map<String, Value>, key: &str, path: &str) -> bool {
    match map.get(key) {
        None => true,
        Some(Value::String(_)) => true,
        Some(other) => {
            err(
                screen,
                "compat_type",
                path,
                format!("expected string, got {}", type_name(other)),
            );
            false
        }
    }
}

fn need_array(screen: &mut Screen, map: &Map<String, Value>, key: &str, path: &str) -> bool {
    match map.get(key) {
        None => true,
        Some(Value::Array(_)) => true,
        Some(other) => {
            err(
                screen,
                "compat_type",
                path,
                format!("expected array, got {}", type_name(other)),
            );
            false
        }
    }
}

fn need_map(screen: &mut Screen, map: &Map<String, Value>, key: &str, path: &str) -> bool {
    match map.get(key) {
        None => true,
        Some(Value::Object(_)) => true,
        Some(other) => {
            err(
                screen,
                "compat_type",
                path,
                format!("expected mapping, got {}", type_name(other)),
            );
            false
        }
    }
}

fn enum_str(
    screen: &mut Screen,
    map: &Map<String, Value>,
    key: &str,
    path: &str,
    allowed: &[&str],
) {
    match map.get(key) {
        None => {}
        Some(Value::String(s)) if allowed.contains(&s.as_str()) => {}
        Some(Value::String(_)) => err(
            screen,
            "compat_value",
            path,
            format!(
                "value is not one of the supported choices: {}",
                allowed.join("|")
            ),
        ),
        Some(other) => err(
            screen,
            "compat_type",
            path,
            format!("expected string, got {}", type_name(other)),
        ),
    }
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

fn screen_dns(screen: &mut Screen, opts: &Options, lan_enabled: bool) {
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

fn screen_tun(screen: &mut Screen, opts: &Options) {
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

fn screen_sniffer(screen: &mut Screen, opts: &Options) {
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

fn screen_profile(screen: &mut Screen, opts: &Options) {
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

fn valid_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && !s.chars().any(|c| c.is_control() || c.is_whitespace())
        && !s.contains(['/', '\\', ':', '*', '?', '"', '\'', '<', '>', '|'])
}

fn port_value(v: &Value) -> Option<u16> {
    v.as_u64()
        .filter(|p| (1..=65535).contains(p))
        .map(|p| p as u16)
}

fn validate_proxies(screen: &mut Screen) -> BTreeSet<String> {
    let mut names: BTreeSet<String> = BTreeSet::new();
    let Some(v) = screen.tree.get("proxies").cloned() else {
        return names;
    };
    let Some(arr) = v.as_array() else {
        err(
            screen,
            "compat_type",
            "proxies",
            "proxies must be an array of proxy mappings",
        );
        return names;
    };
    for (i, item) in arr.iter().enumerate() {
        let path = format!("proxies[{i}]");
        let Some(p) = item.as_object() else {
            err(
                screen,
                "compat_type",
                &path,
                format!("proxy entry must be a mapping, got {}", type_name(item)),
            );
            continue;
        };
        let name = p.get("name").and_then(Value::as_str).unwrap_or("");
        let npath = format!("{path}.name");
        if !valid_name(name) {
            err(
                screen,
                "compat_proxy_name",
                &npath,
                "proxy name must be a short non-empty string without path or control characters",
            );
        } else if BUILTIN_TARGETS.contains(&name)
            || ["GLOBAL", "PASS", "DIRECT", "REJECT"].contains(&name)
        {
            err(
                screen,
                "compat_name_conflict",
                &npath,
                "proxy name collides with a built-in target",
            );
        } else if !names.insert(name.to_string()) {
            err(
                screen,
                "compat_name_conflict",
                &npath,
                "duplicate proxy name",
            );
        }
        match p.get("type").and_then(Value::as_str) {
            Some(t) if PROXY_TYPES.contains(&t) => {}
            Some(_) => err(
                screen,
                "compat_proxy_type",
                &format!("{path}.type"),
                "unsupported proxy type",
            ),
            None => err(
                screen,
                "compat_missing_field",
                &format!("{path}.type"),
                "proxy entry requires a string type",
            ),
        }
        if let Some(server) = p.get("server") {
            match server.as_str() {
                Some(s)
                    if !s.is_empty()
                        && s.len() <= 512
                        && !s.chars().any(|c| c.is_control() || c.is_whitespace()) => {}
                _ => err(
                    screen,
                    "compat_type",
                    &format!("{path}.server"),
                    "proxy server must be a non-empty host string without whitespace",
                ),
            }
        }
        if let Some(port) = p.get("port")
            && port_value(port).is_none()
        {
            err(
                screen,
                "compat_port_range",
                &format!("{path}.port"),
                "proxy port must be an integer in 1..=65535",
            );
        }
        for k in ["udp", "tfo", "skip-cert-verify", "tls"] {
            if p.get(k).is_some_and(|v| !v.is_boolean()) {
                err(
                    screen,
                    "compat_type",
                    &format!("{path}.{k}"),
                    "expected boolean",
                );
            }
        }
        for k in [
            "sni",
            "password",
            "uuid",
            "cipher",
            "username",
            "dialer-proxy",
            "servername",
            "obfs",
            "obfs-password",
        ] {
            if p.get(k).is_some_and(|v| !v.is_string()) {
                err(
                    screen,
                    "compat_type",
                    &format!("{path}.{k}"),
                    "expected string",
                );
            }
        }
    }
    if !screen.tree.get("proxies").is_some_and(Value::is_array) {
        err(
            screen,
            "compat_type",
            "proxies",
            "proxies must be an array of proxy mappings",
        );
    }
    screen.traces.push(trace(
        "proxies",
        "keep",
        "preserve",
        "kept",
        "proxy_entries_validated",
        "pending_kernel_probe",
    ));
    names
}

fn provider_allowed_keys(category: &str) -> &'static [&'static str] {
    if category == "rule-providers" {
        &[
            "type",
            "behavior",
            "format",
            "url",
            "path",
            "interval",
            "proxy",
            "size-limit",
            "payload",
            "header",
            "filter",
            "exclude-filter",
            "filter-rules",
            "exclude-filter-rules",
        ]
    } else {
        &[
            "type",
            "url",
            "path",
            "interval",
            "proxy",
            "health-check",
            "override",
            "filter",
            "exclude-filter",
            "exclude-type",
            "payload",
            "header",
            "size-limit",
        ]
    }
}

fn validate_providers(
    screen: &mut Screen,
    category: &str,
    proxy_names: &BTreeSet<String>,
) -> BTreeSet<String> {
    let mut names: BTreeSet<String> = BTreeSet::new();
    let Some(v) = screen.tree.get(category).cloned() else {
        return names;
    };
    let Some(obj) = v.as_object() else {
        err(
            screen,
            "compat_type",
            category,
            "provider collection must be a mapping",
        );
        return names;
    };
    if obj.is_empty() {
        screen.traces.push(trace(
            category,
            "keep",
            "convert",
            "kept",
            "provider_collection_empty",
            "pending_kernel_probe",
        ));
        return names;
    }
    let allowed = provider_allowed_keys(category);
    let mut converted: Vec<(String, Value, Vec<String>)> = Vec::new();
    for (index, (name, entry)) in obj.iter().enumerate() {
        let base = format!("{category}.{name}");
        if !valid_name(name) || name.contains("..") || name.chars().all(|c| c == '.') {
            err(
                screen,
                "compat_provider_name",
                &base,
                "provider name must be a short non-empty string without path separators or dot segments",
            );
            continue;
        }
        if BUILTIN_TARGETS.contains(&name.as_str()) {
            err(
                screen,
                "compat_name_conflict",
                &base,
                "provider name collides with a built-in target",
            );
        }
        if !names.insert(name.clone()) {
            err(
                screen,
                "compat_name_conflict",
                &base,
                "duplicate provider name",
            );
        }
        let Some(m) = entry.as_object() else {
            err(
                screen,
                "compat_type",
                &base,
                format!("provider entry must be a mapping, got {}", type_name(entry)),
            );
            continue;
        };
        let mut out = m.clone();
        let mut notes: Vec<String> = Vec::new();
        for k in m.keys() {
            if !allowed.contains(&k.as_str()) {
                err(
                    screen,
                    "compat_unknown_subkey",
                    &format!("{base}.{k}"),
                    format!("unknown {category} option {k:?} is blocked"),
                );
            }
        }
        let kind = m.get("type").and_then(Value::as_str);
        let behavior_ok = category != "rule-providers"
            || match m.get("behavior") {
                None => true,
                Some(Value::String(b)) => {
                    ["classical", "domain", "ipcidr", "mrs"].contains(&b.as_str())
                }
                Some(_) => false,
            };
        if !behavior_ok {
            err(
                screen,
                "compat_value",
                &format!("{base}.behavior"),
                "rule provider behavior must be classical, domain, ipcidr or mrs",
            );
        }
        if let Some(fmt) = m.get("format")
            && !fmt
                .as_str()
                .is_some_and(|s| ["yaml", "text", "mrs"].contains(&s))
        {
            err(
                screen,
                "compat_value",
                &format!("{base}.format"),
                "provider format must be yaml, text or mrs",
            );
        }
        if let Some(iv) = m.get("interval")
            && iv.as_u64().is_none_or(|n| n == 0)
        {
            err(
                screen,
                "compat_type",
                &format!("{base}.interval"),
                "interval must be a positive integer",
            );
        }
        if let Some(p) = m.get("proxy") {
            match p.as_str() {
                Some(s)
                    if proxy_names.contains(s)
                        || BUILTIN_TARGETS.contains(&s)
                        || s == "DIRECT"
                        || s == "REJECT" => {}
                Some(_) => err(
                    screen,
                    "compat_unknown_ref",
                    &format!("{base}.proxy"),
                    "provider proxy must reference a declared proxy or DIRECT/REJECT",
                ),
                None => err(
                    screen,
                    "compat_type",
                    &format!("{base}.proxy"),
                    "provider proxy must be a string",
                ),
            }
        }
        if let Some(h) = m.get("header") {
            if !h.is_object() {
                err(
                    screen,
                    "compat_type",
                    &format!("{base}.header"),
                    "provider header must be a mapping of strings",
                );
            } else if let Some(hm) = h.as_object() {
                for (hk, hv) in hm {
                    if !hv.is_string() {
                        err(
                            screen,
                            "compat_type",
                            &format!("{base}.header.{hk}"),
                            "header values must be strings",
                        );
                    }
                }
            }
        }
        match kind {
            Some("http") => {
                let url_ok = m
                    .get("url")
                    .and_then(Value::as_str)
                    .and_then(|s| url::Url::parse(s).ok())
                    .is_some_and(|u| {
                        matches!(u.scheme(), "http" | "https")
                            && u.has_host()
                            && u.username().is_empty()
                            && u.password().is_none()
                    });
                if !url_ok {
                    err(
                        screen,
                        "compat_provider_url",
                        &format!("{base}.url"),
                        "http provider requires an http(s) URL with a host and without embedded credentials",
                    );
                }
                let _ = out.remove("path");
                out.insert(
                    "path".into(),
                    Value::String(format!("./providers/{category}-{index}.yaml")),
                );
                if m.contains_key("path") {
                    notes.push(format!("{base}.path"));
                    screen.traces.push(trace(
                        &format!("{base}.path"),
                        "convert",
                        "convert",
                        "rewritten",
                        "controlled_provider_path",
                        "pending_kernel_probe",
                    ));
                }
                let _ = out.remove("payload");
            }
            Some("inline") => {
                let _ = out.remove("url");
                let _ = out.remove("path");
                let _ = out.remove("header");
                if m.contains_key("url") || m.contains_key("path") || m.contains_key("header") {
                    notes.push(format!("{base}.url"));
                    screen.traces.push(trace(
                        &base,
                        "convert",
                        "convert",
                        "converted",
                        "inline_provider_stripped_remote_fields",
                        "pending_kernel_probe",
                    ));
                }
                let payload_ok = match m.get("payload") {
                    Some(Value::Array(items)) => items.iter().all(|it| {
                        if category == "proxy-providers" {
                            it.as_object().is_some_and(|o| {
                                o.get("name")
                                    .and_then(Value::as_str)
                                    .is_some_and(|s| !s.is_empty())
                                    && o.get("type")
                                        .and_then(Value::as_str)
                                        .is_some_and(|t| PROXY_TYPES.contains(&t))
                            })
                        } else {
                            it.is_string()
                        }
                    }),
                    _ => false,
                };
                if !payload_ok {
                    err(
                        screen,
                        "compat_provider_payload",
                        &format!("{base}.payload"),
                        "inline provider requires a payload array of the matching shape (rules as strings, proxies as named mappings)",
                    );
                }
            }
            Some("file") => {
                err(
                    screen,
                    "compat_provider_file_blocked",
                    &base,
                    "file providers read local paths and are blocked; migrate the content into an inline provider",
                );
            }
            Some(other) => {
                err(
                    screen,
                    "compat_provider_type",
                    &format!("{base}.type"),
                    format!("provider type {other:?} is not supported; use http or inline"),
                );
            }
            None => {
                err(
                    screen,
                    "compat_missing_field",
                    &format!("{base}.type"),
                    "provider entry requires a string type",
                );
            }
        }
        let _ = notes;
        converted.push((name.clone(), Value::Object(out), notes));
    }
    if screen.tree.get(category).is_some_and(Value::is_object)
        && let Some(map) = screen.tree.get_mut(category).and_then(Value::as_object_mut)
    {
        for (name, value, _) in converted {
            map.insert(name, value);
        }
    }
    screen.traces.push(trace(
        category,
        "keep",
        "convert",
        "converted",
        "provider_paths_and_inline_fields_sanitized",
        "pending_kernel_probe",
    ));
    names
}

fn group_allowed_keys() -> &'static [&'static str] {
    &[
        "name",
        "type",
        "proxies",
        "use",
        "url",
        "interval",
        "timeout",
        "tolerance",
        "lazy",
        "strategy",
        "disable-udp",
        "expected-status",
        "hidden",
        "icon",
        "filter",
        "exclude-filter",
        "exclude-type",
        "include-all",
        "include-all-proxies",
        "include-all-providers",
        "max-failed-times",
        "benchmark-url",
        "benchmark-timeout",
        "fallback",
        "retry",
        "test-url",
        "test-interval",
        "health-check",
        "interface-name",
        "routing-mark",
    ]
}

fn validate_groups(
    screen: &mut Screen,
    proxies: &BTreeSet<String>,
    proxy_providers: &BTreeSet<String>,
    platform: &str,
    opts: &Options,
) -> BTreeSet<String> {
    let mut names: BTreeSet<String> = BTreeSet::new();
    let Some(v) = screen.tree.get("proxy-groups").cloned() else {
        return names;
    };
    let Some(arr) = v.as_array() else {
        err(
            screen,
            "compat_type",
            "proxy-groups",
            "proxy-groups must be an array of group mappings",
        );
        return names;
    };
    let mut members: Vec<(usize, Vec<(String, String)>)> = Vec::new();
    let mut adjacency: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
    for (i, item) in arr.iter().enumerate() {
        let base = format!("proxy-groups[{i}]");
        let Some(m) = item.as_object() else {
            err(
                screen,
                "compat_type",
                &base,
                format!("group entry must be a mapping, got {}", type_name(item)),
            );
            continue;
        };
        let name = m.get("name").and_then(Value::as_str).unwrap_or("");
        if !valid_name(name) {
            err(
                screen,
                "compat_group_name",
                &format!("{base}.name"),
                "group name must be a short non-empty string without path or control characters",
            );
        } else if BUILTIN_TARGETS.contains(&name) || proxies.contains(name) {
            err(
                screen,
                "compat_name_conflict",
                &format!("{base}.name"),
                "group name collides with a proxy or built-in target",
            );
        } else if !names.insert(name.to_string()) {
            err(
                screen,
                "compat_name_conflict",
                &format!("{base}.name"),
                "duplicate proxy group name",
            );
        }
        let allowed = group_allowed_keys();
        for k in m.keys() {
            if !allowed.contains(&k.as_str()) {
                err(
                    screen,
                    "compat_unknown_subkey",
                    &format!("{base}.{k}"),
                    format!("unknown proxy-group option {k:?} can affect routing; blocked"),
                );
            }
        }
        let type_ok = matches!(
            m.get("type").and_then(Value::as_str),
            Some("select" | "url-test" | "fallback" | "load-balance" | "relay" | "smart")
        );
        if !type_ok {
            err(
                screen,
                "compat_group_type",
                &format!("{base}.type"),
                "proxy group type must be select, url-test, fallback, load-balance, relay or smart",
            );
        }
        for k in [
            "lazy",
            "disable-udp",
            "hidden",
            "include-all",
            "include-all-proxies",
            "include-all-providers",
        ] {
            if let Some(x) = m.get(k)
                && !x.is_boolean()
            {
                err(
                    screen,
                    "compat_type",
                    &format!("{base}.{k}"),
                    "expected boolean",
                );
            }
        }
        for k in [
            "url",
            "icon",
            "strategy",
            "expected-status",
            "filter",
            "exclude-filter",
            "exclude-type",
            "benchmark-url",
            "test-url",
            "interface-name",
        ] {
            if let Some(x) = m.get(k)
                && !x.is_string()
            {
                err(
                    screen,
                    "compat_type",
                    &format!("{base}.{k}"),
                    "expected string",
                );
            }
        }
        for k in [
            "timeout",
            "max-failed-times",
            "benchmark-timeout",
            "retry",
            "routing-mark",
        ] {
            if let Some(x) = m.get(k)
                && !x.is_u64()
            {
                err(
                    screen,
                    "compat_type",
                    &format!("{base}.{k}"),
                    "expected non-negative integer",
                );
            }
        }
        for k in ["interval", "test-interval"] {
            if let Some(x) = m.get(k)
                && x.as_u64().is_none_or(|n| n == 0)
            {
                err(
                    screen,
                    "compat_value",
                    &format!("{base}.{k}"),
                    "expected positive integer seconds",
                );
            }
        }
        if let Some(x) = m.get("interface-name").and_then(Value::as_str)
            && x != "auto"
            && !x.is_empty()
            && !opts.is_acknowledged(&format!("{base}.interface-name"))
        {
            need_confirm(
                screen,
                &format!("{base}.interface-name"),
                "interface_binding_requires_confirmation",
                "group interface-name binds egress and requires explicit confirmation",
            );
        }
        if m.contains_key("routing-mark") && !matches!(platform, "linux" | "macos") {
            if opts.is_acknowledged(&format!("{base}.routing-mark"))
                || opts.is_acknowledged("routing-mark")
            {
                if let Some(Value::Array(items)) = screen.tree.get_mut("proxy-groups")
                    && let Some(g) = items.get_mut(i).and_then(Value::as_object_mut)
                {
                    g.remove("routing-mark");
                }
                screen.applied_fields.push(format!("{base}.routing-mark"));
                screen.traces.push(trace(
                    &format!("{base}.routing-mark"),
                    "needs_confirmation",
                    "convert",
                    "dropped",
                    "unsupported_platform_mark_acknowledged_drop",
                    "pending_kernel_probe",
                ));
            } else {
                need_confirm(
                    screen,
                    &format!("{base}.routing-mark"),
                    "routing_mark_unsupported_platform",
                    "group routing-mark is unsupported on this platform; confirm to drop it",
                );
            }
        }
        let mut refs: Vec<(String, String)> = Vec::new();
        if let Some(p) = m.get("proxies") {
            match p.as_array() {
                None => err(
                    screen,
                    "compat_type",
                    &format!("{base}.proxies"),
                    "group proxies must be an array of target names",
                ),
                Some(list) => {
                    for (j, r) in list.iter().enumerate() {
                        let rp = format!("{base}.proxies[{j}]");
                        match r.as_str() {
                            Some(s) if !s.is_empty() => refs.push((s.to_string(), rp)),
                            _ => err(
                                screen,
                                "compat_type",
                                &rp,
                                "group member must be a non-empty target name string",
                            ),
                        }
                    }
                }
            }
        }
        if let Some(u) = m.get("use") {
            match u.as_array() {
                None => err(
                    screen,
                    "compat_type",
                    &format!("{base}.use"),
                    "group use must be an array of provider names",
                ),
                Some(list) => {
                    for (j, r) in list.iter().enumerate() {
                        let rp = format!("{base}.use[{j}]");
                        match r.as_str() {
                            Some(s) if proxy_providers.contains(s) => {}
                            Some(_) => err(
                                screen,
                                "compat_unknown_ref",
                                &rp,
                                "group use references an undeclared proxy provider",
                            ),
                            None => err(
                                screen,
                                "compat_type",
                                &rp,
                                "group use entry must be a provider name string",
                            ),
                        }
                    }
                }
            }
        }
        let include_any = [
            "include-all",
            "include-all-proxies",
            "include-all-providers",
        ]
        .iter()
        .any(|k| m.get(*k) == Some(&Value::Bool(true)));
        let has_use = m
            .get("use")
            .and_then(Value::as_array)
            .is_some_and(|a| !a.is_empty());
        let has_proxies = m
            .get("proxies")
            .and_then(Value::as_array)
            .is_some_and(|a| !a.is_empty());
        if !has_use && !has_proxies && !include_any {
            err(
                screen,
                "compat_group_empty",
                &base,
                "proxy group must list members, use a provider or include proxies",
            );
        }
        if !name.is_empty() && valid_name(name) {
            adjacency.insert(
                name.to_string(),
                refs.iter()
                    .filter(|(r, _)| !BUILTIN_TARGETS.contains(&r.as_str()) && !proxies.contains(r))
                    .map(|(r, p)| (r.clone(), p.clone()))
                    .collect(),
            );
        }
        members.push((i, refs));
        screen.traces.push(trace(
            &base,
            "keep",
            "preserve",
            "validated",
            "group_structure_validated",
            "pending_kernel_probe",
        ));
    }
    for (i, refs) in members {
        let group_name = screen
            .tree
            .get("proxy-groups")
            .and_then(Value::as_array)
            .and_then(|a| a.get(i))
            .and_then(|g| g.get("name"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        for (r, path) in refs {
            if proxies.contains(&r) || names.contains(&r) || BUILTIN_TARGETS.contains(&r.as_str()) {
                continue;
            }
            if proxy_providers.contains(&r) {
                err(
                    screen,
                    "compat_unknown_ref",
                    &path,
                    "proxy provider members must be included through the group 'use' list, not 'proxies'",
                );
            } else {
                err(
                    screen,
                    "compat_unknown_ref",
                    &path,
                    format!("group member {r:?} is not a declared proxy, group or built-in target"),
                );
            }
        }
        let _ = group_name;
    }
    let mut indegree: BTreeMap<String, usize> =
        adjacency.keys().map(|k| (k.clone(), 0usize)).collect();
    for edges in adjacency.values() {
        for (to, _) in edges {
            if let Some(n) = indegree.get_mut(to) {
                *n += 1;
            }
        }
    }
    let mut queue: Vec<String> = indegree
        .iter()
        .filter(|(_, n)| **n == 0)
        .map(|(k, _)| k.clone())
        .collect();
    let mut head = 0usize;
    while head < queue.len() {
        let node = queue[head].clone();
        head += 1;
        if let Some(edges) = adjacency.get(&node) {
            for (to, _) in edges {
                if let Some(n) = indegree.get_mut(to)
                    && *n > 0
                {
                    *n -= 1;
                    if *n == 0 {
                        queue.push(to.clone());
                    }
                }
            }
        }
    }
    let cyc: BTreeSet<String> = indegree
        .iter()
        .filter(|(_, n)| **n > 0)
        .map(|(k, _)| k.clone())
        .collect();
    let mut reported: BTreeSet<String> = BTreeSet::new();
    for node in &cyc {
        if let Some((_, path)) = adjacency
            .get(node)
            .and_then(|edges| edges.iter().find(|(to, _)| cyc.contains(to)))
            && reported.insert(path.clone())
        {
            err(
                screen,
                "compat_group_cycle",
                path,
                format!("proxy group cycle detected through {node:?}"),
            );
        }
    }
    screen.traces.push(trace(
        "proxy-groups",
        "keep",
        "preserve",
        "validated",
        "group_references_and_cycles_checked",
        "pending_kernel_probe",
    ));
    names
}

fn split_rule_top(s: &str) -> Result<Vec<String>, String> {
    let mut parts: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut depth: i32 = 0;
    for ch in s.chars() {
        match ch {
            '(' => {
                depth += 1;
                cur.push(ch);
            }
            ')' => {
                depth -= 1;
                if depth < 0 {
                    return Err("unbalanced closing parenthesis in rule".into());
                }
                cur.push(ch);
            }
            ',' if depth == 0 => {
                parts.push(cur.trim().to_string());
                cur.clear();
            }
            c if c.is_control() => return Err("control character in rule".into()),
            c => cur.push(c),
        }
    }
    if depth != 0 {
        return Err("unbalanced parentheses in rule".into());
    }
    parts.push(cur.trim().to_string());
    Ok(parts)
}

fn rule_target_ok(target: &str, targets: &BTreeSet<String>) -> bool {
    !target.is_empty() && (targets.contains(target) || BUILTIN_TARGETS.contains(&target))
}

fn validate_rule_expr(
    raw: &str,
    allow_match: bool,
    allow_subrules: bool,
    targets: &BTreeSet<String>,
    rule_providers: &BTreeSet<String>,
    sub_rules: &BTreeSet<String>,
) -> Result<bool, (&'static str, String)> {
    if raw.trim().is_empty() {
        return Err(("compat_rule_syntax", "rule must not be empty".into()));
    }
    if raw.len() > 65536 {
        return Err((
            "compat_rule_syntax",
            "rule exceeds maximum supported length".into(),
        ));
    }
    let parts = split_rule_top(raw).map_err(|e| ("compat_rule_syntax", e))?;
    if parts.len() < 2 || parts[0].is_empty() {
        return Err((
            "compat_rule_syntax",
            "rule requires TYPE,PAYLOAD,POLICY".into(),
        ));
    }
    let kind = parts[0].to_ascii_uppercase();
    if !RULE_TYPES.contains(&kind.as_str()) {
        return Err((
            "compat_rule_type",
            format!("unsupported rule type {:?}", parts[0]),
        ));
    }
    let is_match = kind == "MATCH" || kind == "FINAL";
    if is_match {
        if !allow_match {
            return Err((
                "compat_rule_match_not_allowed",
                "MATCH/FINAL is only allowed as the last top-level rule".into(),
            ));
        }
        if parts.len() != 2 {
            return Err((
                "compat_rule_syntax",
                "MATCH/FINAL takes exactly one policy".into(),
            ));
        }
        if !rule_target_ok(&parts[1], targets) {
            return Err((
                "compat_unknown_ref",
                format!(
                    "rule target {:?} is not a declared proxy, group or built-in",
                    parts[1]
                ),
            ));
        }
        return Ok(true);
    }
    if matches!(kind.as_str(), "AND" | "OR" | "NOT") {
        if parts.len() != 3 {
            return Err((
                "compat_rule_syntax",
                "logical rule requires TYPE,((SUB-RULES)),POLICY".into(),
            ));
        }
        let payload = &parts[1];
        if !payload.starts_with('(') || !payload.ends_with(')') || payload.len() < 3 {
            return Err((
                "compat_rule_syntax",
                "logical rule payload must be a parenthesized rule expression list".into(),
            ));
        }
        if !rule_target_ok(&parts[2], targets) {
            return Err((
                "compat_unknown_ref",
                format!(
                    "rule target {:?} is not a declared proxy, group or built-in",
                    parts[2]
                ),
            ));
        }
        return Ok(false);
    }
    if kind == "RULE-SET" {
        if parts.len() < 3 {
            return Err((
                "compat_rule_syntax",
                "RULE-SET requires RULE-SET,PROVIDER,POLICY".into(),
            ));
        }
        if parts[1].is_empty() || !rule_providers.contains(&parts[1]) {
            return Err((
                "compat_unknown_ref",
                "RULE-SET references an undeclared rule provider".into(),
            ));
        }
        if !rule_target_ok(&parts[2], targets) {
            return Err((
                "compat_unknown_ref",
                format!(
                    "rule target {:?} is not a declared proxy, group or built-in",
                    parts[2]
                ),
            ));
        }
        return Ok(false);
    }
    if kind == "SUB-RULES" {
        if !allow_subrules {
            return Err((
                "compat_subrule_nesting",
                "SUB-RULES cannot be referenced from inside sub-rules".into(),
            ));
        }
        if parts.len() < 3 {
            return Err((
                "compat_rule_syntax",
                "SUB-RULES requires SUB-RULES,NAME,POLICY".into(),
            ));
        }
        if parts[1].is_empty() || !sub_rules.contains(&parts[1]) {
            return Err((
                "compat_unknown_ref",
                "SUB-RULES references an undeclared sub-rule set".into(),
            ));
        }
        if !rule_target_ok(&parts[2], targets) {
            return Err((
                "compat_unknown_ref",
                format!(
                    "rule target {:?} is not a declared proxy, group or built-in",
                    parts[2]
                ),
            ));
        }
        return Ok(false);
    }
    if parts.len() < 3 {
        return Err((
            "compat_rule_syntax",
            "rule requires TYPE,PAYLOAD,POLICY".into(),
        ));
    }
    if parts[1].is_empty() {
        return Err((
            "compat_rule_syntax",
            "rule payload must not be empty".into(),
        ));
    }
    if parts[2].is_empty() {
        return Err((
            "compat_rule_syntax",
            "rule is missing its policy field".into(),
        ));
    }
    if !rule_target_ok(&parts[2], targets) {
        return Err((
            "compat_unknown_ref",
            format!(
                "rule target {:?} is not a declared proxy, group or built-in",
                parts[2]
            ),
        ));
    }
    for opt in &parts[3..] {
        let o = opt.to_ascii_lowercase();
        if !matches!(o.as_str(), "no-resolve" | "src" | "dst") {
            return Err((
                "compat_rule_option",
                "unsupported rule option; only no-resolve, src and dst are recognized".into(),
            ));
        }
    }
    Ok(false)
}

fn validate_sub_rules(
    screen: &mut Screen,
    targets: &BTreeSet<String>,
    rule_providers: &BTreeSet<String>,
    names: &BTreeSet<String>,
) {
    let Some(v) = screen.tree.get("sub-rules").cloned() else {
        return;
    };
    let Some(obj) = v.as_object() else {
        err(
            screen,
            "compat_type",
            "sub-rules",
            "sub-rules must be a mapping of name to rule string arrays",
        );
        return;
    };
    for (name, list) in obj {
        let base = format!("sub-rules.{name}");
        let Some(arr) = list.as_array() else {
            err(
                screen,
                "compat_type",
                &base,
                "sub-rule set must be an array of rule strings",
            );
            continue;
        };
        if arr.is_empty() {
            err(
                screen,
                "compat_subrule_empty",
                &base,
                "sub-rule set must contain at least one rule",
            );
        }
        for (j, item) in arr.iter().enumerate() {
            let path = format!("{base}[{j}]");
            let Some(raw) = item.as_str() else {
                err(
                    screen,
                    "compat_type",
                    &path,
                    "sub-rule entry must be a string",
                );
                continue;
            };
            if let Err((code, msg)) =
                validate_rule_expr(raw, false, false, targets, rule_providers, names)
            {
                err(screen, code, &path, msg);
            }
        }
    }
    screen.traces.push(trace(
        "sub-rules",
        "keep",
        "preserve",
        "validated",
        "sub_rules_validated",
        "pending_kernel_probe",
    ));
}

fn validate_rules(
    screen: &mut Screen,
    targets: &BTreeSet<String>,
    rule_providers: &BTreeSet<String>,
    sub_rules: &BTreeSet<String>,
) {
    let Some(v) = screen.tree.get("rules").cloned() else {
        return;
    };
    let Some(arr) = v.as_array() else {
        err(
            screen,
            "compat_type",
            "rules",
            "rules must be an array of rule strings",
        );
        return;
    };
    if arr.is_empty() {
        err(
            screen,
            "compat_rules_empty",
            "rules",
            "rules must not be empty",
        );
        return;
    }
    let mut seen_match = false;
    let mut last_match = false;
    for (i, item) in arr.iter().enumerate() {
        let path = format!("rules[{i}]");
        let Some(raw) = item.as_str() else {
            err(screen, "compat_type", &path, "rule entry must be a string");
            last_match = false;
            continue;
        };
        if seen_match {
            err(
                screen,
                "compat_rule_after_match",
                &path,
                "no rule may appear after MATCH/FINAL",
            );
        }
        match validate_rule_expr(raw, true, true, targets, rule_providers, sub_rules) {
            Ok(is_match) => {
                if is_match {
                    seen_match = true;
                    last_match = true;
                    if i + 1 != arr.len() {
                        err(
                            screen,
                            "compat_match_not_last",
                            &path,
                            "MATCH/FINAL must be the last rule",
                        );
                    }
                } else {
                    last_match = false;
                }
            }
            Err((code, msg)) => {
                err(screen, code, &path, msg);
                last_match = false;
            }
        }
    }
    if !seen_match && arr.iter().all(Value::is_string) {
        err(
            screen,
            "compat_match_missing",
            &format!("rules[{}]", arr.len().saturating_sub(1)),
            "rules array must end with a MATCH/FINAL rule",
        );
    }
    let _ = last_match;
    screen.traces.push(trace(
        "rules",
        "keep",
        "preserve",
        "validated",
        "rule_types_payloads_targets_checked",
        "pending_kernel_probe",
    ));
}

fn recognized_root(key: &str) -> bool {
    WHITELIST.contains(&key)
        || CLIENT_MANAGED.contains(&key)
        || matches!(
            key,
            "dns"
                | "tun"
                | "sniffer"
                | "profile"
                | "geodata-mode"
                | "keep-alive"
                | "interface-name"
                | "routing-mark"
                | "ebpf"
                | "tunnels"
        )
        || key.starts_with("external-controller-")
        || key.starts_with("external-ui")
        || key == "external-doh-server"
}

fn warn(screen: &mut Screen, code: &str, path: &str, needs_user: bool, msg: impl Into<String>) {
    screen
        .diagnostics
        .push(CompatDiag::warning(code, path, needs_user, msg));
}

fn need_confirm(screen: &mut Screen, path: &str, reason: &str, msg: &str) {
    if !screen.needs_confirmation.iter().any(|p| p == path) {
        screen.needs_confirmation.push(path.to_string());
    }
    screen.traces.push(trace(
        path,
        "needs_confirmation",
        "confirm",
        "pending_confirmation",
        reason,
        "pending_kernel_probe",
    ));
    warn(screen, "compat_needs_confirmation", path, true, msg);
}

pub fn screen(input: &Value, opts: &Options, platform: &str, secret: &str) -> Screen {
    let mut screen = Screen::new(input.clone());
    let Some(root) = input.as_object() else {
        err(
            &mut screen,
            "compat_root_type",
            "$",
            "configuration root must be a mapping".to_string(),
        );
        return screen;
    };
    let platform = platform.to_ascii_lowercase();

    // --- whitelist scalar and collection shape checks ---
    if !root.contains_key("port") {
        err(
            &mut screen,
            "compat_missing_required",
            "port",
            "config must define a local proxy port".to_string(),
        );
    } else if port_value(&root["port"]).is_none() {
        err(
            &mut screen,
            "compat_port_range",
            "port",
            "port must be an integer in 1..=65535".to_string(),
        );
    }
    for k in ["socks-port", "mixed-port"] {
        if let Some(v) = root.get(k)
            && v.as_u64().is_none_or(|p| p > 65535)
        {
            err(
                &mut screen,
                "compat_port_range",
                k,
                format!("{k} must be an integer in 0..=65535"),
            );
        }
    }
    enum_str(
        &mut screen,
        root,
        "mode",
        "mode",
        &["rule", "global", "direct"],
    );
    if root.get("ipv6").is_some_and(|v| !v.is_boolean()) {
        err(
            &mut screen,
            "compat_type",
            "ipv6",
            "expected boolean".to_string(),
        );
    }
    if let Some(v) = root.get("hosts") {
        match v.as_object() {
            Some(hosts) => {
                for (name, target) in hosts {
                    let valid = target.is_string()
                        || target
                            .as_array()
                            .is_some_and(|items| items.iter().all(Value::is_string));
                    if !valid {
                        err(
                            &mut screen,
                            "compat_type",
                            &format!("hosts.{name}"),
                            "hosts entries must be a string or an array of strings".to_string(),
                        );
                    }
                }
            }
            None => err(
                &mut screen,
                "compat_type",
                "hosts",
                "hosts must be a mapping of host names to addresses".to_string(),
            ),
        }
    }
    for k in ["unified-delay", "tcp-concurrent"] {
        if let Some(v) = root.get(k)
            && !v.is_boolean()
        {
            err(
                &mut screen,
                "compat_type",
                k,
                "expected boolean".to_string(),
            );
        }
    }
    if let Some(v) = root.get("authentication") {
        match v.as_array() {
            Some(a) => {
                for (j, item) in a.iter().enumerate() {
                    if !item.is_string() {
                        err(
                            &mut screen,
                            "compat_type",
                            &format!("authentication[{j}]"),
                            "authentication entries must be strings".to_string(),
                        );
                    }
                }
            }
            None => err(
                &mut screen,
                "compat_type",
                "authentication",
                "authentication must be an array of credential strings".to_string(),
            ),
        }
    }
    if let Some(v) = root.get("global-client-fingerprint")
        && !v.is_string()
    {
        err(
            &mut screen,
            "compat_type",
            "global-client-fingerprint",
            "expected string".to_string(),
        );
    }
    if let Some(v) = root.get("find-process-mode")
        && !v
            .as_str()
            .is_some_and(|s| ["off", "strict", "always"].contains(&s))
    {
        err(
            &mut screen,
            "compat_value",
            "find-process-mode",
            "find-process-mode must be off, strict or always".to_string(),
        );
    }

    // --- client-managed fields: validate raw shape, then force policy values ---
    let mut lan_requested = false;
    match root.get("allow-lan") {
        None => {}
        Some(Value::Bool(b)) => lan_requested = *b,
        Some(_) => err(
            &mut screen,
            "compat_type",
            "allow-lan",
            "expected boolean".to_string(),
        ),
    }
    let mut lan_enabled = false;
    if lan_requested {
        if platform == "macos" {
            err(
                &mut screen,
                "compat_platform_unsupported",
                "allow-lan",
                "LAN listening is not supported on macOS by this client".to_string(),
            );
        } else if !opts.allow_lan {
            err(
                &mut screen,
                "compat_lan_not_permitted",
                "allow-lan",
                "config requests LAN exposure but client LAN option is disabled".to_string(),
            );
        } else {
            lan_enabled = true;
        }
    }
    if root.get("bind-address").is_some_and(|v| !v.is_string()) {
        err(
            &mut screen,
            "compat_type",
            "bind-address",
            "expected string".to_string(),
        );
    }
    if let Some(v) = root.get("lan-allowed-ips") {
        match v.as_array() {
            Some(a) if a.iter().all(Value::is_string) => {}
            _ => err(
                &mut screen,
                "compat_type",
                "lan-allowed-ips",
                "lan-allowed-ips must be an array of CIDR strings".to_string(),
            ),
        }
    }
    for k in [
        "external-controller",
        "secret",
        "external-controller-tls",
        "external-controller-unix",
        "external-controller-pipe",
        "external-ui",
        "external-ui-name",
        "external-ui-url",
        "external-doh-server",
    ] {
        if root.get(k).is_some_and(|v| !v.is_string()) {
            err(&mut screen, "compat_type", k, "expected string".to_string());
        }
    }
    if root.get("log-level").is_some_and(|v| !v.is_string()) {
        err(
            &mut screen,
            "compat_type",
            "log-level",
            "expected string".to_string(),
        );
    }
    for k in ["geo-auto-update", "geodata-mode", "keep-alive"] {
        if root.get(k).is_some_and(|v| !v.is_boolean()) {
            err(
                &mut screen,
                "compat_type",
                k,
                "expected boolean".to_string(),
            );
        }
    }
    if let Some(v) = root.get("geox-url") {
        match v.as_object() {
            Some(m) if m.values().all(Value::is_string) => {}
            _ => err(
                &mut screen,
                "compat_type",
                "geox-url",
                "geox-url must be a mapping of URL strings".to_string(),
            ),
        }
    }
    if root.get("interface-name").is_some_and(|v| !v.is_string()) {
        err(
            &mut screen,
            "compat_type",
            "interface-name",
            "expected string".to_string(),
        );
    }
    if let Some(v) = root.get("routing-mark")
        && v.as_u64().is_none_or(|n| n > u32::MAX as u64)
    {
        err(
            &mut screen,
            "compat_type",
            "routing-mark",
            "routing-mark must be a 32-bit unsigned integer".to_string(),
        );
    }
    if let Some(v) = root.get("ebpf") {
        let _ = v;
        err(
            &mut screen,
            "compat_unsupported_feature",
            "ebpf",
            "eBPF redirection is not supported by this client".to_string(),
        );
    }
    if root.contains_key("tunnels") {
        err(
            &mut screen,
            "compat_unsupported_feature",
            "tunnels",
            "tunnels are not supported by this client".to_string(),
        );
    }
    for k in ["tproxy-port", "redir-port"] {
        if root.contains_key(k) {
            err(
                &mut screen,
                "compat_unsupported_feature",
                k,
                format!("{k} transparent redirection is not supported by this client"),
            );
        }
    }

    // --- reserved port and API collision policy ---
    let reserved: BTreeSet<u16> = opts.reserved_ports.iter().copied().collect();
    if reserved.contains(&opts.api_port) {
        err(
            &mut screen,
            "compat_port_reserved",
            "external-controller",
            "configured control API port is reserved by the client".to_string(),
        );
    }
    for k in ["port", "socks-port", "mixed-port"] {
        if let Some(p) = root.get(k).and_then(Value::as_u64).filter(|p| *p > 0) {
            let p = p as u16;
            if reserved.contains(&p) {
                err(
                    &mut screen,
                    "compat_port_reserved",
                    k,
                    "port is reserved by the client".to_string(),
                );
            }
            if p == opts.api_port {
                err(
                    &mut screen,
                    "compat_port_reserved",
                    k,
                    "port collides with the control API port".to_string(),
                );
            }
        }
    }

    // --- DNS, TUN, sniffer and profile subtrees are graded individually ---
    screen_dns(&mut screen, opts, lan_enabled);
    screen_tun(&mut screen, opts);
    screen_sniffer(&mut screen, opts);
    screen_profile(&mut screen, opts);

    // --- finalize forced client-managed values (never trust input) ---
    let final_secret = if secret.is_empty() {
        opts.control_secret.clone()
    } else {
        secret.to_string()
    };
    if final_secret.is_empty() {
        err(
            &mut screen,
            "compat_secret_required",
            "secret",
            "a non-empty control API secret is required".to_string(),
        );
    }
    let forced_reason = if lan_enabled {
        "lan_enabled_loopback_control"
    } else {
        "client_policy_enforced"
    };
    let mut forced: Vec<(&str, Value, String)> = Vec::new();
    forced.push((
        "external-controller",
        Value::String(format!("127.0.0.1:{}", opts.api_port)),
        forced_reason.to_string(),
    ));
    forced.push((
        "secret",
        Value::String(final_secret),
        "ephemeral_control_secret".to_string(),
    ));
    forced.push((
        "log-level",
        Value::String("silent".into()),
        "no_disk_log_policy".to_string(),
    ));
    forced.push((
        "geo-auto-update",
        Value::Bool(false),
        "no_external_downloads".to_string(),
    ));
    forced.push((
        "allow-lan",
        Value::Bool(lan_enabled),
        if lan_enabled {
            "lan_permitted"
        } else {
            "lan_disabled_default_loopback"
        }
        .into(),
    ));
    forced.push((
        "bind-address",
        Value::String(if lan_enabled {
            "*".into()
        } else {
            "127.0.0.1".into()
        }),
        if lan_enabled {
            "lan_bind_all_with_allowed_ips"
        } else {
            "lan_disabled_loopback_only"
        }
        .into(),
    ));
    if let Some(map) = screen.tree.as_object_mut() {
        for (k, value, reason) in forced {
            let changed = map.get(k) != Some(&value);
            map.insert(k.to_string(), value);
            if changed {
                screen.applied_fields.push(k.to_string());
                screen.traces.push(trace(
                    k,
                    "client_managed",
                    "force",
                    "forced",
                    &reason,
                    "static_schema",
                ));
            }
        }
        if lan_enabled {
            let ranges = Value::Array(
                LAN_RANGES
                    .iter()
                    .map(|s| Value::String((*s).into()))
                    .collect(),
            );
            let changed = map.get("lan-allowed-ips") != Some(&ranges);
            map.insert("lan-allowed-ips".into(), ranges);
            if changed {
                screen.applied_fields.push("lan-allowed-ips".into());
                screen.traces.push(trace(
                    "lan-allowed-ips",
                    "client_managed",
                    "force",
                    "forced",
                    "lan_allowed_ranges_scoped",
                    "static_schema",
                ));
            }
        } else {
            if map.remove("lan-allowed-ips").is_some() {
                screen.applied_fields.push("lan-allowed-ips".into());
                screen.traces.push(trace(
                    "lan-allowed-ips",
                    "client_managed",
                    "convert",
                    "removed",
                    "lan_disabled_removed_allowlist",
                    "static_schema",
                ));
            }
        }
        for k in [
            "geox-url",
            "external-ui",
            "external-ui-name",
            "external-ui-url",
            "external-doh-server",
            "external-controller-tls",
            "external-controller-unix",
            "external-controller-pipe",
        ] {
            if map.remove(k).is_some() {
                screen.applied_fields.push(k.to_string());
                screen.traces.push(trace(
                    k,
                    "client_managed",
                    "convert",
                    "removed",
                    "external_endpoint_or_download_removed",
                    "static_schema",
                ));
            }
        }
        let extra_external: Vec<String> = map
            .keys()
            .filter(|k| k.starts_with("external-controller-") || k.starts_with("external-ui"))
            .cloned()
            .collect();
        for k in extra_external {
            map.remove(&k);
            screen.applied_fields.push(k.clone());
            screen.traces.push(trace(
                &k,
                "client_managed",
                "convert",
                "removed",
                "external_control_prefix_removed",
                "static_schema",
            ));
        }
        if matches!(platform.as_str(), "windows" | "macos")
            && !map.contains_key("find-process-mode")
        {
            map.insert("find-process-mode".into(), Value::String("always".into()));
            screen.applied_fields.push("find-process-mode".into());
            screen.traces.push(trace(
                "find-process-mode",
                "keep",
                "convert",
                "defaulted",
                "platform_default_process_matching",
                "regression_equivalent",
            ));
        }
        if !opts.ipv6 {
            let was = map.get("ipv6").cloned();
            map.insert("ipv6".into(), Value::Bool(false));
            if was != Some(Value::Bool(false)) {
                screen.applied_fields.push("ipv6".into());
                screen.traces.push(trace(
                    "ipv6",
                    "keep",
                    "convert",
                    "forced",
                    "ipv6_policy_disabled",
                    "regression_equivalent",
                ));
            }
        }
    }

    // --- unproven / confirm-gated fields ---
    for k in ["geodata-mode", "keep-alive"] {
        if input.as_object().is_some_and(|r| r.contains_key(k)) {
            screen.accepted_unproven.push(k.to_string());
            screen.traces.push(trace(
                k,
                "keep",
                "preserve",
                "kept",
                "unproven_kernel_support",
                "pending_kernel_probe",
            ));
        }
    }
    if let Some(v) = input.get("interface-name").and_then(Value::as_str) {
        if v == "auto" || v.is_empty() {
            screen.traces.push(trace(
                "interface-name",
                "auto",
                "preserve",
                "kept",
                "automatic_interface_selection",
                "pending_kernel_probe",
            ));
        } else if opts.is_acknowledged("interface-name") {
            screen.traces.push(trace(
                "interface-name",
                "needs_confirmation",
                "confirm",
                "retained_acknowledged",
                "interface_binding_acknowledged",
                "pending_kernel_probe",
            ));
            warn(
                &mut screen,
                "compat_acknowledged",
                "interface-name",
                false,
                "interface-name retained with explicit acknowledgement",
            );
        } else {
            need_confirm(
                &mut screen,
                "interface-name",
                "interface_binding_requires_confirmation",
                "interface-name binds egress to a named interface and requires explicit confirmation",
            );
        }
    }
    if input.get("routing-mark").is_some() {
        if matches!(platform.as_str(), "linux" | "macos") {
            screen.accepted_unproven.push("routing-mark".into());
            screen.traces.push(trace(
                "routing-mark",
                "keep",
                "preserve",
                "kept",
                "platform_supports_routing_mark",
                "pending_kernel_probe",
            ));
        } else if opts.is_acknowledged("routing-mark") {
            if let Some(map) = screen.tree.as_object_mut() {
                map.remove("routing-mark");
            }
            screen.applied_fields.push("routing-mark".into());
            screen.traces.push(trace(
                "routing-mark",
                "needs_confirmation",
                "convert",
                "dropped",
                "unsupported_platform_mark_acknowledged_drop",
                "pending_kernel_probe",
            ));
        } else {
            need_confirm(
                &mut screen,
                "routing-mark",
                "routing_mark_unsupported_platform",
                "routing-mark is unsupported on this platform; confirm to drop it",
            );
        }
    }

    // --- proxies, providers, groups and rules ---
    let proxies = validate_proxies(&mut screen);
    let rule_providers = validate_providers(&mut screen, "rule-providers", &proxies);
    let proxy_providers = validate_providers(&mut screen, "proxy-providers", &proxies);
    let sub_rules: BTreeSet<String> = input
        .get("sub-rules")
        .and_then(Value::as_object)
        .map(|m| m.keys().cloned().collect())
        .unwrap_or_default();
    let groups = validate_groups(&mut screen, &proxies, &proxy_providers, &platform, opts);
    let mut targets: BTreeSet<String> = BTreeSet::new();
    targets.extend(proxies.iter().cloned());
    targets.extend(groups.iter().cloned());
    validate_sub_rules(&mut screen, &targets, &rule_providers, &sub_rules);
    validate_rules(&mut screen, &targets, &rule_providers, &sub_rules);

    // --- unknown top-level fields are never silently dropped ---
    for key in root.keys() {
        if recognized_root(key) {
            continue;
        }
        let path = key.to_string();
        if is_sensitive_unknown(key, &root[key]) {
            err(
                &mut screen,
                "compat_unknown_sensitive",
                &path,
                format!(
                    "unknown top-level field {key:?} is sensitive or routing related and is blocked"
                ),
            );
        } else if opts.is_acknowledged(&path) {
            screen.traces.push(trace(
                &path,
                "needs_confirmation",
                "confirm",
                "retained_acknowledged",
                "unknown_field_acknowledged",
                "pending_kernel_probe",
            ));
            warn(
                &mut screen,
                "compat_acknowledged",
                &path,
                false,
                format!("unknown field {key:?} retained with explicit acknowledgement"),
            );
        } else {
            need_confirm(
                &mut screen,
                &path,
                "unknown_field_requires_confirmation",
                &format!("unknown top-level field {key:?} requires explicit confirmation"),
            );
        }
    }
    screen.traces.push(trace(
        "$",
        "keep",
        "preserve",
        "screened",
        "final_screen_completed",
        "static_schema",
    ));
    screen
}
