//! User DNS settings layered over the profile's DNS section.
use crate::i18n::t;
use serde::{Deserialize, Serialize};
use serde_yaml::Value;

type Result<T> = std::result::Result<T, &'static str>;

pub const MAX_SERVERS: usize = 8;
pub const MAX_POLICIES: usize = 64;
pub const SECURE_UPSTREAMS: [&str; 2] = ["https://1.1.1.1/dns-query", "tls://1.0.0.1:853"];
pub const FAKE_IP_FILTER: [&str; 22] = [
    "*.lan",
    "*.local",
    "+.local",
    "+.home.arpa",
    "+.msftconnecttest.com",
    "+.msftncsi.com",
    "captive.apple.com",
    "connectivitycheck.gstatic.com",
    "+.push.apple.com",
    "time.*.com",
    "time.*.gov",
    "time.*.edu.cn",
    "time.apple.com",
    "ntp.*.com",
    "+.pool.ntp.org",
    "localhost.ptlogin2.qq.com",
    "+.weixin.qq.com",
    "stun.*.*",
    "stun.*.*.*",
    "+.tailscale.com",
    "+.tailscale.io",
    "+.ts.net",
];
pub const TAILSCALE_ROUTE_EXCLUDES: [&str; 2] = ["100.64.0.0/10", "fd7a:115c:a1e0::/48"];

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub custom: bool,
    pub nameserver: Vec<String>,
    pub fallback: Vec<String>,
    pub policy: Vec<(String, Vec<String>)>,
    pub fake_ip: bool,
    /// A saved choice takes priority over platform defaults for otherwise
    /// unspecified DNS mappings. Old documents omitted this field.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub explicit_mode: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fake_ip_filter: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub advanced: Option<serde_json::Value>,
}

/// Fake-IP is supported alongside TUN across Windows, macOS, and Linux.
pub const FAKE_IP_SUPPORTED: bool = true;

impl Settings {
    /// A dialog may outlive a backup restore or another queued edit. Include
    /// the separate encrypted preset, even if custom settings currently win.
    pub fn revision(&self, secure: bool) -> u64 {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut hash = DefaultHasher::new();
        secure.hash(&mut hash);
        serde_json::to_vec(self).unwrap_or_default().hash(&mut hash);
        hash.finish() & i64::MAX as u64
    }

    /// Common text editor used by the desktop form and Android IPC. An absent
    /// optional field belongs to an older client and must not erase stored rules.
    pub fn edited(
        &self,
        nameserver: &str,
        fallback: &str,
        policy: Option<&str>,
        filter: Option<&str>,
    ) -> Result<Self> {
        let mut next = self.clone();
        next.nameserver = parse_servers(nameserver)?;
        next.fallback = parse_servers(fallback)?;
        if let Some(value) = policy {
            next.policy = parse_policy(value)?;
        }
        if let Some(value) = filter {
            next.fake_ip_filter = parse_filter(value)?;
        }
        next.validate()?;
        Ok(next)
    }

    /// TUN supplies Fake-IP automatically for historical mobile profiles. An
    /// explicit redir-host selection, including an advanced one, opts out.
    pub fn android_fake_ip(&self) -> bool {
        self.fake_ip || (!self.explicit_mode && !self.advanced_redir_host())
    }

    fn advanced_redir_host(&self) -> bool {
        self.advanced
            .as_ref()
            .and_then(|s| s["dns"]["enhanced_mode"].as_str())
            == Some("redir-host")
    }

    /// The part of the settings that reaches the core configuration.
    pub fn effective(&self) -> Option<Self> {
        self.custom.then(|| Self {
            fake_ip: self.fake_ip && FAKE_IP_SUPPORTED,
            ..self.clone()
        })
    }
}

fn valid_server(s: &str) -> bool {
    if s == "system" {
        return true;
    }
    if s.len() > 256 || s.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return false;
    }
    if let Some((scheme, rest)) = s.split_once("://") {
        return matches!(scheme, "udp" | "tcp" | "tls" | "https" | "quic")
            && url::Url::parse(s).is_ok_and(|u| u.host_str().is_some_and(|h| !h.is_empty()))
            && !rest.contains('@');
    }
    // A bare address, optionally with a port.
    s.parse::<std::net::IpAddr>().is_ok() || s.parse::<std::net::SocketAddr>().is_ok()
}

fn needs_bootstrap(s: &str) -> bool {
    url::Url::parse(s).is_ok_and(|u| {
        u.host_str().is_some_and(|h| {
            h.trim_matches(['[', ']'])
                .parse::<std::net::IpAddr>()
                .is_err()
        })
    })
}

fn valid_pattern(s: &str) -> bool {
    if s.is_empty()
        || s.len() > 253
        || s.contains("..")
        || !s
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '*' | '+' | ':'))
    {
        return false;
    }
    // A leading dot, a root suffix and Clash wildcards are valid. Reject
    // empty labels without interpreting geosite/rule-set keys as hostnames.
    if let Some((kind, key)) = s.split_once(':') {
        return s.parse::<std::net::Ipv6Addr>().is_ok()
            || (!kind.is_empty() && !key.trim_matches('.').is_empty() && !key.contains(':'));
    }
    let name = s.trim_matches('.');
    !name.is_empty() && name.split('.').all(|label| label.len() <= 63)
}

/// Splits on commas, semicolons and whitespace.
pub fn parse_servers(text: &str) -> Result<Vec<String>> {
    let servers: Vec<String> = text
        .split(|c: char| c == ',' || c == ';' || c.is_whitespace())
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect();
    if servers.len() > MAX_SERVERS {
        return Err(t().dns.too_many_servers);
    }
    if !servers.iter().all(|s| valid_server(s)) {
        return Err(t().dns.invalid_server_hint);
    }
    Ok(servers)
}

/// Entries look like `+.corp.example=192.0.2.1,192.0.2.2` and are separated by `;` or new lines.
pub fn parse_policy(text: &str) -> Result<Vec<(String, Vec<String>)>> {
    let mut out = Vec::new();
    for entry in text
        .split([';', '\n'])
        .map(str::trim)
        .filter(|e| !e.is_empty())
    {
        let (pattern, servers) = entry.split_once('=').ok_or(t().dns.policy_format)?;
        let pattern = pattern.trim();
        if !valid_pattern(pattern) {
            return Err(t().dns.policy_domain);
        }
        let servers = parse_servers(servers)?;
        if servers.is_empty() {
            return Err(t().dns.policy_needs_server);
        }
        out.push((pattern.to_owned(), servers));
    }
    if out.len() > MAX_POLICIES {
        return Err(t().dns.policy_too_many);
    }
    Ok(out)
}

pub fn format_servers(servers: &[String]) -> String {
    servers.join(", ")
}

pub fn format_policy(policy: &[(String, Vec<String>)]) -> String {
    policy
        .iter()
        .map(|(pattern, servers)| format!("{pattern}={}", servers.join(",")))
        .collect::<Vec<_>>()
        .join("; ")
}

/// Splits Fake-IP filter patterns on commas, semicolons and whitespace.
pub fn parse_filter(text: &str) -> Result<Vec<String>> {
    let items: Vec<String> = text
        .split(|c: char| c == ',' || c == ';' || c.is_whitespace())
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect();
    if items.len() > MAX_POLICIES || !items.iter().all(|s| valid_pattern(s)) {
        return Err(t().dns.invalid_filter);
    }
    Ok(items)
}

pub fn format_filter(items: &[String]) -> String {
    items.join(", ")
}

fn json_string_list(value: &serde_json::Value) -> Option<Vec<String>> {
    value
        .as_array()?
        .iter()
        .map(|item| item.as_str().map(str::to_owned))
        .collect()
}

/// Converts a JSON subtree into the equivalent YAML value without going
/// through serde's serializer/deserializer machinery or cloning the source.
fn json_to_yaml(value: &serde_json::Value) -> Value {
    match value {
        serde_json::Value::Null => Value::Null,
        serde_json::Value::Bool(b) => Value::Bool(*b),
        // Stored representation decides the YAML number kind, mirroring what
        // serializing the JSON number into a YAML value would produce.
        serde_json::Value::Number(n) => {
            if n.is_f64() {
                Value::from(n.as_f64().unwrap_or(0.0))
            } else if n.is_u64() {
                Value::from(n.as_u64().unwrap_or(0))
            } else {
                Value::from(n.as_i64().unwrap_or(0))
            }
        }
        serde_json::Value::String(s) => Value::String(s.clone()),
        serde_json::Value::Array(items) => {
            Value::Sequence(items.iter().map(json_to_yaml).collect())
        }
        serde_json::Value::Object(map) => {
            let mut out = serde_yaml::Mapping::new();
            for (key, field) in map {
                out.insert(key.clone().into(), json_to_yaml(field));
            }
            Value::Mapping(out)
        }
    }
}

impl Settings {
    // Ordinary DNS edits must invalidate the corresponding advanced preview
    // while retaining unrelated routing settings.
    pub(crate) fn sync_advanced(&mut self) {
        let Some(settings) = self.advanced.as_mut() else {
            return;
        };
        let strings = |items: &[String]| {
            serde_json::Value::Array(
                items
                    .iter()
                    .map(|s| serde_json::Value::String(s.clone()))
                    .collect(),
            )
        };
        let dns = &mut settings["dns"];
        dns["nameserver"] = strings(&self.nameserver);
        dns["fallback"] = strings(&self.fallback);
        dns["policy"] = serde_json::Value::Array(
            self.policy
                .iter()
                .map(|(pattern, servers)| {
                    let mut row = serde_json::Map::new();
                    row.insert(
                        "pattern".to_owned(),
                        serde_json::Value::String(pattern.clone()),
                    );
                    row.insert("servers".to_owned(), strings(servers));
                    serde_json::Value::Object(row)
                })
                .collect(),
        );
        dns["enhanced_mode"] = if self.fake_ip {
            "fake-ip"
        } else {
            "redir-host"
        }
        .into();
        dns["fake_ip_filter"] = if self.fake_ip_filter.is_empty() {
            serde_json::Value::Array(
                FAKE_IP_FILTER
                    .iter()
                    .map(|s| serde_json::Value::String((*s).to_owned()))
                    .collect(),
            )
        } else {
            strings(&self.fake_ip_filter)
        };
    }

    pub(crate) fn from_advanced(settings: serde_json::Value) -> Option<Self> {
        crate::features::network::native_tree(&settings)?;
        let dns = &settings["dns"];
        let policy = dns["policy"]
            .as_array()?
            .iter()
            .map(|row| {
                Some((
                    row["pattern"].as_str()?.to_owned(),
                    json_string_list(&row["servers"])?,
                ))
            })
            .collect::<Option<Vec<_>>>()?;
        let fake_ip_filter: Vec<String> =
            json_string_list(&dns["fake_ip_filter"]).unwrap_or_default();
        let value = Self {
            custom: true,
            nameserver: json_string_list(&dns["nameserver"])?,
            fallback: json_string_list(&dns["fallback"])?,
            policy,
            fake_ip: dns["enhanced_mode"] == "fake-ip",
            fake_ip_filter,
            advanced: Some(settings),
            explicit_mode: false,
        };
        value.validate().ok()?;
        Some(value)
    }

    pub fn validate(&self) -> Result<()> {
        if !self.custom {
            return Ok(());
        }
        if self
            .advanced
            .as_ref()
            .is_some_and(|s| crate::features::network::native_tree(s).is_none())
        {
            return Err(t().dns.invalid_server);
        }
        if self.nameserver.is_empty() {
            return Err(t().dns.needs_nameserver);
        }
        for list in [&self.nameserver, &self.fallback] {
            if list.len() > MAX_SERVERS || !list.iter().all(|s| valid_server(s)) {
                return Err(t().dns.invalid_server);
            }
        }
        if self.policy.len() > MAX_POLICIES
            || !self.policy.iter().all(|(pattern, servers)| {
                valid_pattern(pattern)
                    && !servers.is_empty()
                    && servers.len() <= MAX_SERVERS
                    && servers.iter().all(|s| valid_server(s))
            })
        {
            return Err(t().dns.invalid_policy);
        }
        if self.fake_ip_filter.len() > MAX_POLICIES
            || !self.fake_ip_filter.iter().all(|p| valid_pattern(p))
        {
            return Err(t().dns.invalid_filter);
        }
        Ok(())
    }

    /// Replaces the resolvers while keeping the profile's split-DNS entries
    /// that the user did not override. No DNS listener is published.
    pub fn apply(&self, v: &mut Value) {
        if !self.custom {
            return;
        }
        // Moved out of the profile DNS section, which is replaced wholesale
        // by the built mapping at the end of this function.
        let mut policy = v
            .get_mut("dns")
            .and_then(Value::as_mapping_mut)
            .and_then(|m| m.remove("nameserver-policy"))
            .and_then(|p| match p {
                Value::Mapping(m) => Some(m),
                _ => None,
            })
            .unwrap_or_default();
        for (pattern, servers) in &self.policy {
            policy.insert(
                pattern.as_str().into(),
                Value::Sequence(servers.iter().map(|s| s.as_str().into()).collect()),
            );
        }
        let list =
            |items: &[String]| Value::Sequence(items.iter().map(|s| s.as_str().into()).collect());
        let mut dns = Value::Mapping(Default::default());
        dns["enable"] = true.into();
        dns["nameserver"] = list(&self.nameserver);
        if !self.fallback.is_empty() {
            dns["fallback"] = list(&self.fallback);
        }
        let all = || {
            self.nameserver
                .iter()
                .chain(&self.fallback)
                .chain(self.policy.iter().flat_map(|(_, s)| s))
        };
        if all().any(|s| needs_bootstrap(s)) {
            dns["default-nameserver"] = Value::Sequence(vec!["system".into()]);
        }
        if !policy.is_empty() {
            dns["nameserver-policy"] = Value::Mapping(policy);
        }
        if self.fake_ip && FAKE_IP_SUPPORTED {
            dns["enhanced-mode"] = "fake-ip".into();
            dns["fake-ip-range"] = "198.18.0.1/16".into();
            dns["fake-ip-filter"] = if self.fake_ip_filter.is_empty() {
                Value::Sequence(FAKE_IP_FILTER.map(Into::into).into())
            } else {
                list(&self.fake_ip_filter)
            };
        } else if !self.fake_ip && (self.explicit_mode || self.advanced_redir_host()) {
            dns["enhanced-mode"] = "redir-host".into();
        }
        #[cfg(not(target_os = "android"))]
        {
            v["tun"]["dns-hijack"] = Value::Sequence(vec!["any:53".into()]);
        }
        if let Some(tree) = self
            .advanced
            .as_ref()
            .and_then(crate::features::network::native_tree)
        {
            for key in [
                "default-nameserver",
                "proxy-server-nameserver",
                "direct-nameserver",
                "respect-rules",
                "fallback-filter",
                "fake-ip-filter",
                "fake-ip-range",
            ] {
                if !(self.fake_ip && FAKE_IP_SUPPORTED) && key.starts_with("fake-ip") {
                    continue;
                }
                let field = &tree["dns"][key];
                if !field.is_null() && !field.as_array().is_some_and(Vec::is_empty) {
                    dns[key] = json_to_yaml(field);
                }
            }
            #[cfg(not(target_os = "android"))]
            {
                v["tun"] = json_to_yaml(&tree["tun"]);
                v["tun"]["enable"] = false.into();
            }
            // Planning resolves an inherited null to true. A DNS-only edit
            // must not overwrite the profile or the separate IPv6 preference.
            if let Some(ipv6) = self.advanced.as_ref().and_then(|doc| doc["ipv6"].as_bool()) {
                v["ipv6"] = ipv6.into();
                dns["ipv6"] = ipv6.into();
            }
        }
        v["dns"] = dns;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn servers_and_policy_round_trip() {
        let servers =
            parse_servers("223.5.5.5, https://dns.example/dns-query\ntls://1.1.1.1:853 system")
                .unwrap();
        assert_eq!(servers.len(), 4);
        assert_eq!(parse_servers(&format_servers(&servers)).unwrap(), servers);
        for bad in [
            "8.8.8",
            "ftp://x",
            "https://user@dns.example/q",
            "https://",
            "1.1.1.1 ; rm -rf",
        ] {
            assert!(parse_servers(bad).is_err(), "{bad}");
        }
        assert!(parse_servers(&"1.1.1.1 ".repeat(9)).is_err());
        let policy =
            parse_policy("+.corp.test=192.0.2.1,192.0.2.2; geosite:cn = 223.5.5.5").unwrap();
        assert_eq!(policy[1], ("geosite:cn".into(), vec!["223.5.5.5".into()]));
        assert_eq!(parse_policy(&format_policy(&policy)).unwrap(), policy);
        assert!(parse_policy("corp.test").is_err());
        assert!(parse_policy("corp test=1.1.1.1").is_err());
        assert!(parse_policy("corp.test=").is_err());
        assert!(!needs_bootstrap("tls://1.1.1.1:853"));
        assert!(!needs_bootstrap("https://[2606:4700::1111]/dns-query"));
        assert!(needs_bootstrap("quic://dns.example:853"));
        assert!(!needs_bootstrap("223.5.5.5"));
    }

    #[test]
    fn custom_domains_reject_empty_labels_and_keep_filter_patterns() {
        for name in [
            "invalid..team.test",
            "*.bad..test",
            "+..lan",
            ".",
            "..",
            "geosite:",
            "rule-set:",
        ] {
            assert!(parse_policy(&format!("{name}=system")).is_err(), "{name}");
            assert!(parse_filter(name).is_err(), "{name}");
        }
        for name in [
            "+.team.test",
            "*.lan",
            "stun.*.*",
            "_demo._tcp.local",
            "geosite:cn",
            "rule-set:local",
            ".example.test",
            "service.test.",
            "2001:db8::1",
        ] {
            assert!(parse_policy(&format!("{name}=system")).is_ok(), "{name}");
            assert!(parse_filter(name).is_ok(), "{name}");
        }
        for (length, valid) in [(63, true), (64, false)] {
            let domain = format!("{}.test", "a".repeat(length));
            assert_eq!(parse_filter(&domain).is_ok(), valid);
            assert_eq!(parse_policy(&format!("{domain}=system")).is_ok(), valid);
        }
        assert_eq!(
            parse_filter(&FAKE_IP_FILTER.join("\n")).unwrap().len(),
            FAKE_IP_FILTER.len()
        );
    }

    #[test]
    fn custom_dns_keeps_profile_policy_and_never_listens() {
        let mut v: Value = serde_yaml::from_str(
            "dns: {enable: true, nameserver: [system], nameserver-policy: {'+.corp.test': [192.0.2.1], '+.keep.test': [192.0.2.9]}}",
        )
        .unwrap();
        let s = Settings {
            custom: true,
            nameserver: vec!["https://dns.example/dns-query".into()],
            fallback: vec!["1.0.0.1".into()],
            policy: vec![("+.corp.test".into(), vec!["192.0.2.5".into()])],
            fake_ip: true,
            fake_ip_filter: Vec::new(),
            ..Default::default()
        };
        s.validate().unwrap();
        s.apply(&mut v);
        let dns = &v["dns"];
        assert_eq!(dns["nameserver"][0], "https://dns.example/dns-query");
        assert_eq!(dns["fallback"][0], "1.0.0.1");
        assert_eq!(dns["default-nameserver"][0], "system");
        assert_eq!(dns["nameserver-policy"]["+.corp.test"][0], "192.0.2.5");
        assert_eq!(dns["nameserver-policy"]["+.keep.test"][0], "192.0.2.9");
        assert_eq!(dns["enhanced-mode"] == "fake-ip", FAKE_IP_SUPPORTED);
        assert!(dns.get("listen").is_none());
        let mut untouched: Value = serde_yaml::from_str("mode: rule").unwrap();
        Settings::default().apply(&mut untouched);
        assert!(untouched.get("dns").is_none());
        assert!(
            Settings {
                custom: true,
                ..Default::default()
            }
            .validate()
            .is_err()
        );
    }

    #[test]
    fn advanced_dns_writes_redir_host_and_explicit_ipv6_true() {
        let mut v: Value = serde_yaml::from_str(
            "ipv6: false\ndns: {enable: true, enhanced-mode: fake-ip, ipv6: false, nameserver: [system]}",
        )
        .unwrap();
        let advanced = serde_json::json!({
            "ipv6": true,
            "dns": {
                "enhanced_mode": "redir-host",
                "nameserver": ["223.5.5.5"],
                "fallback": ["1.1.1.1"],
                "default_nameserver": ["223.5.5.5"],
                "proxy_server_nameserver": [],
                "direct_nameserver": [],
                "respect_rules": false,
                "policy": [],
                "fallback_filter": {
                    "geoip": true,
                    "geoip_code": "CN",
                    "ipcidr": [],
                    "domain": []
                },
                "fake_ip_range": "198.18.0.1/16",
                "fake_ip_filter": ["*.lan"]
            },
            "tun": {
                "stack": "mixed",
                "mtu": 1500,
                "auto_route": true,
                "auto_detect_interface": true,
                "interface": "auto",
                "strict_route": true,
                "dns_hijack": ["any:53"],
                "route_exclude_address": [],
                "ipv6_route": false,
                "device": "ClashLite"
            }
        });
        let s = Settings::from_advanced(advanced).expect("valid advanced settings");
        assert!(!s.fake_ip);
        s.apply(&mut v);
        #[cfg(target_os = "android")]
        assert!(v.get("tun").is_none(), "VpnService owns Android routing");
        assert_eq!(v["dns"]["enhanced-mode"], "redir-host");
        assert_eq!(v["ipv6"], true);
        assert_eq!(v["dns"]["ipv6"], true);
        assert!(v["dns"].get("fake-ip-range").is_none());
        assert!(v["dns"].get("fake-ip-filter").is_none());
    }
}
