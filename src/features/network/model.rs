//! Typed model for advanced DNS and TUN settings, with lossless conversion
//! to and from `dns::Settings::advanced`.
use crate::dns::Settings;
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

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FallbackFilter {
    pub geoip: bool,
    pub geoip_code: String,
    pub ipcidr: Vec<String>,
    pub domain: Vec<String>,
}

impl Default for FallbackFilter {
    fn default() -> Self {
        Self {
            geoip: false,
            geoip_code: "CN".into(),
            ipcidr: Vec::new(),
            domain: Vec::new(),
        }
    }
}

/// User-editable TUN options. `stack`, `auto_route`, `auto_detect_interface`,
/// `dns_hijack`, and `device` are pinned by the Concord runtime.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TunConfig {
    pub strict_route: bool,
    pub mtu: u16,
    pub route_exclude_address: Vec<String>,
}

impl Default for TunConfig {
    fn default() -> Self {
        Self {
            strict_route: true,
            mtu: 1500,
            route_exclude_address: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NetworkConfig {
    pub nameserver: Vec<String>,
    pub fallback: Vec<String>,
    pub policy: Vec<(String, Vec<String>)>,
    /// `"fake-ip"`, `"redir-host"`, or `"inherit"`.
    pub enhanced_mode: String,
    pub fake_ip_range: String,
    pub fake_ip_filter: Vec<String>,
    pub default_nameserver: Vec<String>,
    pub proxy_server_nameserver: Vec<String>,
    pub direct_nameserver: Vec<String>,
    pub respect_rules: bool,
    pub fallback_filter: FallbackFilter,
    pub tun: TunConfig,
    pub ipv6: Option<bool>,
}

impl Default for NetworkConfig {
    fn default() -> Self {
        Self {
            nameserver: vec!["system".into()],
            fallback: Vec::new(),
            policy: Vec::new(),
            enhanced_mode: "inherit".into(),
            fake_ip_range: "198.18.0.1/16".into(),
            fake_ip_filter: FAKE_IP_FILTER_DEFAULT.map(str::to_owned).into(),
            default_nameserver: Vec::new(),
            proxy_server_nameserver: Vec::new(),
            direct_nameserver: Vec::new(),
            respect_rules: false,
            fallback_filter: FallbackFilter::default(),
            tun: TunConfig::default(),
            ipv6: None,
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

/// Complete default document matching the persisted `dns::Settings::advanced` JSON shape.
pub fn recommended() -> Value {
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

fn str_vec(v: Option<&Value>) -> Vec<String> {
    v.and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect()
}

impl NetworkConfig {
    /// Load a typed editor model from the live `dns::Settings`.
    pub fn from_dns(saved: &Settings) -> Self {
        let mut cfg = Self::default();
        if let Some(doc) = saved.advanced.as_ref() {
            let dns = &doc["dns"];
            let ns = str_vec(dns.get("nameserver"));
            if !ns.is_empty() {
                cfg.nameserver = ns;
            }
            cfg.fallback = str_vec(dns.get("fallback"));
            if let Some(rows) = dns.get("policy").and_then(Value::as_array) {
                cfg.policy = rows
                    .iter()
                    .filter_map(|row| {
                        let pattern = row.get("pattern")?.as_str()?.to_owned();
                        let servers = str_vec(row.get("servers"));
                        Some((pattern, servers))
                    })
                    .collect();
            }
            if let Some(mode) = dns.get("enhanced_mode").and_then(Value::as_str) {
                cfg.enhanced_mode = mode.to_owned();
            }
            if let Some(range) = dns.get("fake_ip_range").and_then(Value::as_str) {
                cfg.fake_ip_range = range.to_owned();
            }
            if dns.get("fake_ip_filter").is_some() {
                cfg.fake_ip_filter = str_vec(dns.get("fake_ip_filter"));
            }
            cfg.default_nameserver = str_vec(dns.get("default_nameserver"));
            cfg.proxy_server_nameserver = str_vec(dns.get("proxy_server_nameserver"));
            cfg.direct_nameserver = str_vec(dns.get("direct_nameserver"));
            cfg.respect_rules = dns
                .get("respect_rules")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            if let Some(ff) = dns.get("fallback_filter").and_then(Value::as_object) {
                cfg.fallback_filter = FallbackFilter {
                    geoip: ff.get("geoip").and_then(Value::as_bool).unwrap_or(false),
                    geoip_code: ff
                        .get("geoip_code")
                        .and_then(Value::as_str)
                        .unwrap_or("CN")
                        .to_owned(),
                    ipcidr: str_vec(ff.get("ipcidr")),
                    domain: str_vec(ff.get("domain")),
                };
            }
            let tun = &doc["tun"];
            cfg.tun = TunConfig {
                strict_route: tun
                    .get("strict_route")
                    .and_then(Value::as_bool)
                    .unwrap_or(true),
                mtu: tun
                    .get("mtu")
                    .and_then(Value::as_u64)
                    .and_then(|v| u16::try_from(v).ok())
                    .unwrap_or(1500),
                route_exclude_address: str_vec(tun.get("route_exclude_address")),
            };
            cfg.ipv6 = doc.get("ipv6").and_then(Value::as_bool);
        } else if saved.custom {
            if !saved.nameserver.is_empty() {
                cfg.nameserver = saved.nameserver.clone();
            }
            cfg.fallback = saved.fallback.clone();
            cfg.policy = saved.policy.clone();
            cfg.enhanced_mode = if saved.fake_ip {
                "fake-ip".into()
            } else if saved.explicit_mode {
                "redir-host".into()
            } else {
                "inherit".into()
            };
            if !saved.fake_ip_filter.is_empty() {
                cfg.fake_ip_filter = saved.fake_ip_filter.clone();
            }
        }
        cfg
    }

    /// Serialize to the canonical `dns::Settings::advanced` JSON shape.
    pub fn to_advanced_json(&self) -> Value {
        let policy: Vec<Value> = self
            .policy
            .iter()
            .map(|(pattern, servers)| json!({"pattern": pattern, "servers": servers}))
            .collect();
        json!({
            "dns": {
                "nameserver": self.nameserver,
                "fallback": self.fallback,
                "policy": policy,
                "enhanced_mode": self.enhanced_mode,
                "fake_ip_range": self.fake_ip_range,
                "fake_ip_filter": self.fake_ip_filter,
                "default_nameserver": self.default_nameserver,
                "proxy_server_nameserver": self.proxy_server_nameserver,
                "direct_nameserver": self.direct_nameserver,
                "respect_rules": self.respect_rules,
                "fallback_filter": {
                    "geoip": self.fallback_filter.geoip,
                    "geoip_code": self.fallback_filter.geoip_code,
                    "ipcidr": self.fallback_filter.ipcidr,
                    "domain": self.fallback_filter.domain,
                },
            },
            "tun": {
                "stack": "mixed",
                "auto_route": true,
                "auto_detect_interface": true,
                "strict_route": self.tun.strict_route,
                "dns_hijack": ["any:53"],
                "route_exclude_address": self.tun.route_exclude_address,
                "mtu": self.tun.mtu,
                "interface": "auto",
                "ipv6_route": false,
                "device": "ClashLite",
            },
            "ipv6": self.ipv6,
        })
    }

    /// Validate and convert into a `dns::Settings` ready for `Message::Dns`.
    pub fn into_dns(
        &self,
        _base: &Settings,
    ) -> Result<Settings, Vec<super::validate::ValidationError>> {
        let doc = self.to_advanced_json();
        let errs = super::validate::validate_json(&doc);
        if !errs.is_empty() {
            return Err(errs);
        }
        let settings = Settings {
            custom: true,
            nameserver: self.nameserver.clone(),
            fallback: self.fallback.clone(),
            policy: self.policy.clone(),
            fake_ip: self.enhanced_mode == "fake-ip",
            explicit_mode: self.enhanced_mode == "redir-host",
            fake_ip_filter: self.fake_ip_filter.clone(),
            advanced: Some(doc),
        };
        if settings.validate().is_err() {
            return Err(vec![super::validate::ValidationError::new(
                "dns.server_syntax",
                "dns.nameserver",
            )]);
        }
        Ok(settings)
    }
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

/// Convert a validated `dns::Settings::advanced` JSON document into the YAML-keyed
/// `dns`/`tun`/`ipv6` tree consumed by `dns::Settings::apply`.
pub(crate) fn to_native_tree(settings: &Value) -> Option<Value> {
    let dns = settings.get("dns")?.as_object()?;
    let tun = settings.get("tun")?.as_object()?;
    let arr = |m: &Map<String, Value>, k: &str| {
        Value::Array(
            m.get(k)
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default(),
        )
    };
    let str_or = |m: &Map<String, Value>, k: &str, fb: &str| {
        Value::String(m.get(k).and_then(Value::as_str).unwrap_or(fb).to_owned())
    };
    let bool_or = |m: &Map<String, Value>, k: &str, fb: bool| {
        Value::Bool(m.get(k).and_then(Value::as_bool).unwrap_or(fb))
    };

    let ff = dns.get("fallback_filter").and_then(Value::as_object);
    let fallback_filter = json!({
        "geoip": ff.and_then(|m| m.get("geoip")).and_then(Value::as_bool).unwrap_or(false),
        "geoip-code": ff.and_then(|m| m.get("geoip_code")).and_then(Value::as_str).unwrap_or("CN"),
        "ipcidr": ff.and_then(|m| m.get("ipcidr")).and_then(Value::as_array).cloned().unwrap_or_default(),
        "domain": ff.and_then(|m| m.get("domain")).and_then(Value::as_array).cloned().unwrap_or_default(),
    });

    let enhanced_mode = match dns.get("enhanced_mode").and_then(Value::as_str) {
        Some("fake-ip") => "fake-ip",
        Some("redir-host") => "redir-host",
        _ => "redir-host",
    };

    let mut dns_out = Map::new();
    dns_out.insert("nameserver".into(), arr(dns, "nameserver"));
    dns_out.insert("fallback".into(), arr(dns, "fallback"));
    dns_out.insert(
        "nameserver-policy".into(),
        policy_object(
            dns.get("policy")
                .and_then(Value::as_array)
                .map(Vec::as_slice)
                .unwrap_or(&[]),
        ),
    );
    dns_out.insert("enhanced-mode".into(), Value::String(enhanced_mode.into()));
    dns_out.insert(
        "fake-ip-range".into(),
        str_or(dns, "fake_ip_range", "198.18.0.1/16"),
    );
    dns_out.insert("fake-ip-filter".into(), arr(dns, "fake_ip_filter"));
    dns_out.insert("default-nameserver".into(), arr(dns, "default_nameserver"));
    dns_out.insert(
        "proxy-server-nameserver".into(),
        arr(dns, "proxy_server_nameserver"),
    );
    dns_out.insert("direct-nameserver".into(), arr(dns, "direct_nameserver"));
    dns_out.insert("respect-rules".into(), bool_or(dns, "respect_rules", false));
    dns_out.insert("fallback-filter".into(), fallback_filter);

    // Runtime-pinned TUN fields; stack / interface / ipv6-route are omitted.
    let mut tun_out = Map::new();
    tun_out.insert("auto-route".into(), Value::Bool(true));
    tun_out.insert("auto-detect-interface".into(), Value::Bool(true));
    tun_out.insert("strict-route".into(), bool_or(tun, "strict_route", true));
    tun_out.insert("dns-hijack".into(), json!(["any:53"]));
    tun_out.insert(
        "route-exclude-address".into(),
        arr(tun, "route_exclude_address"),
    );
    tun_out.insert("mtu".into(), tun.get("mtu").cloned().unwrap_or(json!(1500)));
    tun_out.insert("device".into(), Value::String("ClashLite".into()));

    Some(json!({
        "dns": Value::Object(dns_out),
        "tun": Value::Object(tun_out),
        "ipv6": settings.get("ipv6").and_then(Value::as_bool).unwrap_or(true),
    }))
}
