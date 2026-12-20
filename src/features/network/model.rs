//! Data shapes for the network feature. All user-visible text goes through
//! locales/features/network; diagnostics carry stable codes, never raw input.
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

pub const SECURE_SERVERS: [&str; 2] = ["https://1.1.1.1/dns-query", "tls://1.0.0.1:853"];
pub const FAKE_IP_FILTER_DEFAULT: [&str; 6] = [
    "*.lan",
    "+.local",
    "+.home.arpa",
    "+.msftconnecttest.com",
    "+.msftncsi.com",
    "time.*.com",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Recommended,
    Inherit,
    Custom,
}

impl Source {
    pub fn as_str(self) -> &'static str {
        match self {
            Source::Recommended => "recommended",
            Source::Inherit => "inherit",
            Source::Custom => "custom",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "recommended" => Some(Source::Recommended),
            "inherit" => Some(Source::Inherit),
            "custom" => Some(Source::Custom),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub struct Capabilities {
    pub platform: String,
    pub tun: bool,
    pub fake_ip: bool,
    pub ipv6: bool,
    pub requires_elevation: bool,
    /// Interface IDs are machine-local. Only confirmed IDs are shown; none are logged.
    pub known_interfaces: Vec<String>,
}

impl Capabilities {
    pub fn probe(known_interfaces: Vec<String>) -> Self {
        let platform = if cfg!(target_os = "windows") {
            "windows"
        } else if cfg!(target_os = "macos") {
            "macos"
        } else if cfg!(target_os = "linux") {
            "linux"
        } else {
            "other"
        };
        // These describe what the *simulated* backend can model on this build.
        // Host takeover still needs the lead integration; it is never claimed here.
        // Both TUN and Fake-IP are core Mihomo features on every supported desktop
        // OS, so capability parity must not depend on the host build target.
        let desktop = cfg!(any(
            target_os = "windows",
            target_os = "linux",
            target_os = "macos"
        ));
        Self {
            platform: platform.into(),
            tun: desktop,
            fake_ip: desktop,
            ipv6: true,
            requires_elevation: true,
            known_interfaces,
        }
    }
}

pub fn default_filter() -> Vec<Value> {
    FAKE_IP_FILTER_DEFAULT
        .iter()
        .map(|s| Value::String((*s).into()))
        .collect()
}

pub fn default_fallback_filter() -> Value {
    json!({"geoip": false, "geoip_code": "CN", "ipcidr": [], "domain": []})
}

/// A complete settings document. Unknown user keys are preserved so validation
/// can name them instead of silently dropping them.
pub fn recommended(_caps: &Capabilities) -> Value {
    json!({
        "dns": {
            "nameserver": ["system"],
            "fallback": [],
            "policy": [],
            "enhanced_mode": "inherit",
            "fake_ip_range": "198.18.0.1/16",
            "fake_ip_filter": default_filter(),
            "default_nameserver": [],
            "proxy_server_nameserver": [],
            "direct_nameserver": [],
            "respect_rules": false,
            "fallback_filter": default_fallback_filter(),
        },
        "tun": {
            "stack": "mixed",
            "auto_route": true,
            "auto_detect_interface": true,
            "strict_route": true,
            "dns_hijack": ["any:53"],
            "route_exclude_address": [],
            "mtu": 1500,
            "interface": "auto",
            "ipv6_route": false,
            "device": "ClashLite",
        },
        "ipv6": Value::Null,
    })
}

/// Fields where provenance is shown.
pub fn field_paths() -> Vec<(&'static str, &'static str)> {
    let dns = [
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
        "ipv6",
    ];
    let tun = [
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
    ];
    dns.iter()
        .map(|k| (*k, "dns"))
        .chain(tun.iter().map(|k| (*k, "tun")))
        .collect()
}

/// Partial layer confirmed from an upstream candidate. Only DNS values plus
/// the top-level IPv6 switch can be inherited; TUN and listening settings never
/// become inherited authority.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Inherited {
    #[serde(default)]
    pub dns: Map<String, Value>,
    #[serde(default)]
    pub ipv6: Option<bool>,
}

/// Extract the inheritable layer from a standard candidate JSON object.
pub fn inherited_from_candidate(candidate: &Value) -> Result<Inherited, &'static str> {
    let tree = candidate
        .get("tree")
        .and_then(Value::as_object)
        .ok_or("candidate.tree_invalid")?;
    let dns = tree
        .get("dns")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let mut out = Map::new();
    let lists = [
        "nameserver",
        "fallback",
        "fake-ip-filter",
        "default-nameserver",
        "proxy-server-nameserver",
        "direct-nameserver",
    ];
    for key in lists {
        if let Some(v) = dns.get(key) {
            let name = key.replace('-', "_");
            match v {
                Value::Array(items) if items.iter().all(Value::is_string) => {
                    out.insert(name, v.clone());
                }
                _ => return Err("candidate.dns_field_invalid"),
            }
        }
    }
    if let Some(v) = dns.get("enhanced-mode") {
        if !v.is_string() {
            return Err("candidate.dns_field_invalid");
        }
        out.insert("enhanced_mode".into(), v.clone());
    }
    if let Some(v) = dns.get("fake-ip-range") {
        if !v.is_string() {
            return Err("candidate.dns_field_invalid");
        }
        out.insert("fake_ip_range".into(), v.clone());
    }
    if let Some(v) = dns.get("nameserver-policy") {
        let rows = policy_from_tree(v).ok_or("candidate.dns_field_invalid")?;
        out.insert("policy".into(), rows);
    }
    if let Some(v) = dns.get("respect-rules") {
        if !v.is_boolean() {
            return Err("candidate.dns_field_invalid");
        }
        out.insert("respect_rules".into(), v.clone());
    }
    if let Some(v) = dns.get("fallback-filter") {
        out.insert(
            "fallback_filter".into(),
            fallback_filter_from_tree(v).ok_or("candidate.dns_field_invalid")?,
        );
    }
    let ipv6 = tree
        .get("ipv6")
        .and_then(Value::as_bool)
        .or_else(|| dns.get("ipv6").and_then(Value::as_bool));
    Ok(Inherited { dns: out, ipv6 })
}

/// Convert the core's nameserver-policy object into ordered editable rows.
/// Accepts both string and array values as mihomo does.
pub fn policy_from_tree(v: &Value) -> Option<Value> {
    let obj = v.as_object()?;
    let mut rows = Vec::new();
    for (pattern, servers) in obj {
        let arr: Vec<String> = match servers {
            Value::String(s) => vec![s.clone()],
            Value::Array(a) => a
                .iter()
                .map(|x| x.as_str().map(str::to_owned))
                .collect::<Option<Vec<_>>>()?,
            _ => return None,
        };
        rows.push(json!({"pattern": pattern, "servers": arr}));
    }
    Some(Value::Array(rows))
}

pub fn fallback_filter_from_tree(v: &Value) -> Option<Value> {
    let obj = v.as_object()?;
    let geoip = obj.get("geoip").and_then(Value::as_bool).unwrap_or(false);
    let geoip_code = obj
        .get("geoip-code")
        .or_else(|| obj.get("geoip_code"))
        .cloned()
        .unwrap_or_else(|| json!("CN"));
    let ipcidr = obj.get("ipcidr").cloned().unwrap_or_else(|| json!([]));
    let domain = obj.get("domain").cloned().unwrap_or_else(|| json!([]));
    Some(json!({"geoip": geoip, "geoip_code": geoip_code, "ipcidr": ipcidr, "domain": domain}))
}

pub fn diff_values(path: &str, before: &Value, after: &Value, out: &mut Vec<Value>) {
    if before == after {
        return;
    }
    match (before, after) {
        (Value::Object(a), Value::Object(b)) => {
            let mut keys: Vec<&String> = a.keys().chain(b.keys()).collect();
            keys.sort_unstable();
            keys.dedup();
            for key in keys {
                let p = if path.is_empty() {
                    key.clone()
                } else {
                    format!("{path}.{key}")
                };
                let av = a.get(key).unwrap_or(&Value::Null);
                let bv = b.get(key).unwrap_or(&Value::Null);
                diff_values(&p, av, bv, out);
            }
        }
        _ => out.push(json!({"path": path, "before": before, "after": after})),
    }
}

pub fn diff(before: &Value, after: &Value) -> Vec<Value> {
    let mut out = Vec::new();
    diff_values("", before, after, &mut out);
    out
}

pub fn digest(value: &Value) -> String {
    use sha2::{Digest, Sha256};
    let bytes = serde_json::to_vec(value).unwrap_or_default();
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
