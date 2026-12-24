//! Semantic screening and final client-side safety enforcement.
//! This is pure: no filesystem, process or network access happens here.

use super::redact::{Scrubber, is_sensitive_path};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeSet;

mod rules;
mod sections;

use rules::{
    port_value, validate_groups, validate_providers, validate_proxies, validate_rules,
    validate_sub_rules,
};
use sections::{screen_dns, screen_profile, screen_sniffer, screen_tun};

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
    #[cfg(test)]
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
