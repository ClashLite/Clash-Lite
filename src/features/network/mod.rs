//! Typed DNS and TUN advanced settings layered over `dns::Settings`.
mod mobile;
mod model;
mod validate;

pub use mobile::AdvancedDns;
pub use model::{
    FAKE_IP_FILTER_DEFAULT, FallbackFilter, NetworkConfig, SECURE_SERVERS, TunConfig,
    default_fallback_filter, default_filter, recommended,
};
pub use validate::{ValidationError, cidr_contains, parse_cidr, validate_config, validate_json};

use serde_json::Value;

/// Build the normalized `dns`/`tun`/`ipv6` YAML-ready JSON tree from a saved
/// `dns::Settings::advanced` document. Returns `None` if validation fails.
pub(crate) fn native_tree(settings: &Value) -> Option<Value> {
    if !validate::validate_json(settings).is_empty() {
        return None;
    }
    model::to_native_tree(settings)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dns::Settings;

    #[test]
    fn default_config_validates_and_round_trips_through_dns_settings() {
        let cfg = NetworkConfig::default();
        assert!(validate_config(&cfg).is_empty());
        let dns = cfg.into_dns(&Settings::default()).unwrap();
        assert!(dns.custom);
        assert!(dns.advanced.is_some());
        assert!(native_tree(dns.advanced.as_ref().unwrap()).is_some());
        let back = NetworkConfig::from_dns(&dns);
        assert_eq!(back.nameserver, cfg.nameserver);
        assert_eq!(back.tun, cfg.tun);
        assert_eq!(back.enhanced_mode, cfg.enhanced_mode);
    }

    #[test]
    fn pinned_tun_defaults_are_preserved_in_native_tree() {
        let mut cfg = NetworkConfig::default();
        cfg.tun.strict_route = false;
        cfg.tun.mtu = 1400;
        cfg.tun.route_exclude_address = vec!["192.168.0.0/16".into()];
        let doc = cfg.to_advanced_json();
        let tree = native_tree(&doc).unwrap();
        assert_eq!(tree["tun"]["strict-route"], false);
        assert_eq!(tree["tun"]["mtu"], 1400);
        assert_eq!(tree["tun"]["auto-route"], true);
        assert_eq!(tree["tun"]["auto-detect-interface"], true);
        assert_eq!(tree["tun"]["dns-hijack"], serde_json::json!(["any:53"]));
        assert_eq!(tree["tun"]["device"], "ClashLite");
        assert!(tree["tun"].get("stack").is_none());
        assert!(tree["tun"].get("interface").is_none());
        assert!(tree["tun"].get("ipv6-route").is_none());
    }

    #[test]
    fn validation_catches_invalid_tun_and_dns_conflicts() {
        let mut cfg = NetworkConfig::default();
        cfg.nameserver.clear();
        cfg.tun.mtu = 100;
        cfg.tun.route_exclude_address = vec!["999.0.0.0/24".into(), "10.0.0.0/0".into()];
        let errs = validate_config(&cfg);
        assert!(errs.iter().any(|e| e.code == "dns.nameserver_empty"));
        assert!(errs.iter().any(|e| e.code == "tun.mtu_range"));
        assert!(errs.iter().any(|e| e.code == "tun.cidr_invalid"));
        assert!(errs.iter().any(|e| e.code == "tun.excludes_all"));
    }
}
