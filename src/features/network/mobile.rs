//! Scope the desktop network document to the settings consumed by the
//! Android resolver. Interface names, listeners, routes and host actions
//! are never accepted from a mobile DNS form.
use super::{model, validate};
use crate::dns::{self, Settings};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::net::{IpAddr, Ipv4Addr};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct AdvancedDns {
    pub bootstrap: String,
    pub proxy: String,
    pub direct: String,
    pub respect_rules: bool,
    pub fake_range: String,
    pub geoip: bool,
    pub country: String,
    pub cidr: String,
    pub domains: String,
}

fn defaults() -> Value {
    model::recommended(&model::Capabilities::probe(Vec::new()))
}

impl AdvancedDns {
    pub fn read(settings: &Settings) -> Self {
        let defaults = defaults();
        let doc = settings.advanced.as_ref().unwrap_or(&defaults);
        let dns = &doc["dns"];
        let filter = &dns["fallback_filter"];
        let strings = |v: &Value| {
            v.as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(", ")
        };
        Self {
            bootstrap: strings(&dns["default_nameserver"]),
            proxy: strings(&dns["proxy_server_nameserver"]),
            direct: strings(&dns["direct_nameserver"]),
            respect_rules: dns["respect_rules"].as_bool().unwrap_or(false),
            fake_range: dns["fake_ip_range"]
                .as_str()
                .unwrap_or("198.18.0.1/16")
                .to_owned(),
            geoip: filter["geoip"].as_bool().unwrap_or(false),
            country: filter["geoip_code"].as_str().unwrap_or("CN").to_owned(),
            cidr: strings(&filter["ipcidr"]),
            domains: strings(&filter["domain"]),
        }
    }

    /// Validate the entire current document, including changes to ordinary
    /// upstreams. Basic edits alone can invalidate a previously valid range.
    pub fn apply(self, mut settings: Settings) -> Result<Settings, &'static str> {
        // Returning to the mobile defaults restores the ordinary writer,
        // including its automatic system bootstrap for hostname resolvers.
        // Preserve external settings that cannot be edited on this screen.
        if self == Self::read(&Settings::default())
            && settings
                .advanced
                .as_ref()
                .is_none_or(|doc| doc["ipv6"].is_null() && doc["tun"] == defaults()["tun"])
        {
            settings.advanced = None;
            return Ok(settings);
        }
        let mut doc = settings.advanced.take().unwrap_or_else(defaults);
        let d = doc
            .get_mut("dns")
            .filter(|v| v.is_object())
            .ok_or("dns_invalid")?;
        d["default_nameserver"] =
            json!(dns::parse_servers(&self.bootstrap).map_err(|_| "dns_bootstrap")?);
        d["proxy_server_nameserver"] =
            json!(dns::parse_servers(&self.proxy).map_err(|_| "dns_invalid")?);
        d["direct_nameserver"] =
            json!(dns::parse_servers(&self.direct).map_err(|_| "dns_invalid")?);
        d["respect_rules"] = self.respect_rules.into();
        d["fake_ip_range"] = self.fake_range.trim().into();
        let cidr: Vec<_> = self
            .cidr
            .split(|c: char| c.is_whitespace() || c == ',' || c == ';')
            .filter(|s| !s.is_empty())
            .collect();
        d["fallback_filter"] = json!({
            "geoip":self.geoip,"geoip_code":self.country.trim().to_ascii_uppercase(),"ipcidr":cidr,
            "domain":dns::parse_filter(&self.domains).map_err(|_|"dns_filter")?,
        });
        settings.advanced = Some(doc);
        settings.sync_advanced();
        let document = settings.advanced.as_ref().ok_or("dns_invalid")?;
        let caps = model::Capabilities::probe_os();
        for item in validate::validate(document, &caps) {
            if matches!(validate::severity_key(&item), "error" | "blocking") {
                return Err(match item.code.as_str() {
                    "dns.respect_rules_needs_server" => "dns_respect",
                    "dns.default_server_not_ip" | "dns.bootstrap_cycle" => "dns_bootstrap",
                    reason
                        if reason.starts_with("dns.fake_ip_conflict")
                            || reason == "dns.fake_ip_range_invalid" =>
                    {
                        "dns_range"
                    }
                    reason if reason.starts_with("dns.fallback_filter") => "dns_filter",
                    _ => "dns_invalid",
                });
            }
        }
        // VpnService assigns this subnet to the TUN address and its resolver.
        if settings.fake_ip
            && let Some(net) = validate::parse_cidr(self.fake_range.trim())
        {
            let tun = (IpAddr::V4(Ipv4Addr::new(172, 19, 0, 0)), 30);
            if validate::cidr_contains(net, tun) || validate::cidr_contains(tun, net) {
                return Err("dns_range");
            }
        }
        settings.validate().map_err(|_| "dns_invalid")?;
        Ok(settings)
    }
}
