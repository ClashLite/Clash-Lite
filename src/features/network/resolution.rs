//! Deterministic, test-only resolution model for the .test fixture.
//! It simulates transport ordering and TLS trust results; it is NOT a DNS or
//! TLS stack and never opens a socket. Public and system resolvers are never
//! contacted. Production code never enables this fixture.
use super::validate::parse_server;
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QType {
    A,
    Aaaa,
}
impl QType {
    fn key(self) -> &'static str {
        match self {
            QType::A => "A",
            QType::Aaaa => "AAAA",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Resolution {
    Answers(Vec<String>),
    Nxdomain,
    Timeout,
    CertificateError,
    Ipv6Disabled,
    NoUsableServer,
}

#[derive(Clone, Debug, Deserialize)]
struct Fixture {
    simulation_only: bool,
    certificates: BTreeMap<String, Value>,
    servers: BTreeMap<String, Value>,
}

pub struct Resolver {
    fixture: Fixture,
}

impl Resolver {
    pub fn load_fixture(fixture: &str) -> Self {
        let fixture: Fixture =
            serde_json::from_str(fixture).expect("synthetic resolution fixture must parse");
        assert!(
            fixture.simulation_only,
            "fixture must be marked simulation-only"
        );
        Self { fixture }
    }
    pub fn fixture() -> Self {
        Self::load_fixture(include_str!(
            "../../../tests/fixtures/network/dns_resolution.json"
        ))
    }

    fn server_outcome(&self, endpoint: &str, domain: &str, qtype: QType) -> Resolution {
        let Some(server) = self.fixture.servers.get(endpoint) else {
            return Resolution::NoUsableServer;
        };
        let secure = endpoint.starts_with("tls://")
            || endpoint.starts_with("https://")
            || endpoint.starts_with("quic://");
        if secure {
            let Some(cert_id) = server.get("certificate").and_then(Value::as_str) else {
                return Resolution::CertificateError;
            };
            let valid = self
                .fixture
                .certificates
                .get(cert_id)
                .and_then(|c| c.get("synthetic_valid"))
                .and_then(Value::as_bool)
                .unwrap_or(false);
            if !valid {
                return Resolution::CertificateError;
            }
        }
        let Some(domain_entry) = server.get("responses").and_then(|r| r.get(domain)) else {
            return Resolution::Nxdomain;
        };
        let Some(reply) = domain_entry
            .get(qtype.key())
            .or_else(|| domain_entry.get("*"))
        else {
            return Resolution::Nxdomain;
        };
        if reply.get("timeout").and_then(Value::as_bool) == Some(true) {
            return Resolution::Timeout;
        }
        if reply.get("nxdomain").and_then(Value::as_bool) == Some(true) {
            return Resolution::Nxdomain;
        }
        let answers = reply
            .get("answers")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let answers: Vec<String> = answers
            .into_iter()
            .filter_map(|a| a.as_str().map(str::to_owned))
            .collect();
        if answers.is_empty() {
            Resolution::Nxdomain
        } else {
            Resolution::Answers(answers)
        }
    }

    /// settings is a concrete settings document (no inherit sentinels).
    /// Order is: matching policy servers, otherwise nameserver entries then
    /// fallback entries. NXDOMAIN is authoritative and never fails over.
    /// A certificate failure fails closed and never downgrades to another
    /// server or plaintext; only timeout/unavailable transport moves on.
    pub fn resolve(&self, settings: &Value, domain: &str, qtype: QType) -> Resolution {
        let ipv6 = settings
            .get("ipv6")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        if qtype == QType::Aaaa && !ipv6 {
            return Resolution::Ipv6Disabled;
        }
        let dns = &settings["dns"];
        let mut servers: Vec<String> = Vec::new();
        let mut policy_hit = false;
        if let Some(rows) = dns.get("policy").and_then(Value::as_array) {
            for row in rows {
                let pattern = row.get("pattern").and_then(Value::as_str).unwrap_or("");
                let matches = domain.eq_ignore_ascii_case(pattern)
                    || pattern.strip_prefix("+.").is_some_and(|base| {
                        domain.eq_ignore_ascii_case(base)
                            || domain
                                .to_ascii_lowercase()
                                .ends_with(&format!(".{}", base.to_ascii_lowercase()))
                    })
                    || pattern.strip_prefix("*.").is_some_and(|base| {
                        let lower = domain.to_ascii_lowercase();
                        let base = base.to_ascii_lowercase();
                        lower.ends_with(&format!(".{}", base))
                            && lower[..lower.len() - base.len() - 1].find('.').is_none()
                    });
                if matches {
                    policy_hit = true;
                    servers = row
                        .get("servers")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect();
                    break;
                }
            }
        }
        if !policy_hit {
            for key in ["nameserver", "fallback"] {
                servers.extend(
                    dns.get(key)
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str)
                        .map(str::to_owned),
                );
            }
        }
        let mut saw_timeout = false;
        for server in servers {
            // A disabled IPv6 stack cannot be asked to reach a literal IPv6
            // resolver; this is transport unavailability, not a downgrade of
            // a failed certificate.
            if !ipv6
                && parse_server(&server)
                    .ok()
                    .and_then(|p| p.ip)
                    .is_some_and(|ip| ip.is_ipv6())
            {
                saw_timeout = true;
                continue;
            }
            match self.server_outcome(&server, domain, qtype) {
                Resolution::CertificateError => return Resolution::CertificateError,
                Resolution::Timeout | Resolution::NoUsableServer => {
                    saw_timeout = true;
                }
                Resolution::Nxdomain => return Resolution::Nxdomain,
                Resolution::Answers(a) => return Resolution::Answers(a),
                Resolution::Ipv6Disabled => return Resolution::Ipv6Disabled,
            }
        }
        if saw_timeout {
            Resolution::Timeout
        } else {
            Resolution::NoUsableServer
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn settings(nameserver: &[&str], fallback: &[&str], ipv6: bool) -> Value {
        json!({"ipv6": ipv6, "dns": {"nameserver": nameserver, "fallback": fallback, "policy": []}})
    }
    #[test]
    fn fixture_returns_a_and_aaaa_and_nxdomain() {
        let r = Resolver::fixture();
        let s = settings(&["udp://127.0.0.1:5301"], &[], true);
        assert_eq!(
            r.resolve(&s, "a.test", QType::A),
            Resolution::Answers(vec!["192.0.2.10".into()])
        );
        assert_eq!(
            r.resolve(&s, "a.test", QType::Aaaa),
            Resolution::Answers(vec!["2001:db8::10".into()])
        );
        assert_eq!(r.resolve(&s, "nx.test", QType::A), Resolution::Nxdomain);
        assert_eq!(r.resolve(&s, "nx.test", QType::Aaaa), Resolution::Nxdomain);
    }
    #[test]
    fn primary_timeout_fails_over_in_order_and_never_on_cert_error() {
        let r = Resolver::fixture();
        // First primary answers: later servers are not consulted.
        let first = settings(&["tcp://127.0.0.1:5302", "udp://127.0.0.1:5301"], &[], true);
        assert_eq!(
            r.resolve(&first, "a.test", QType::A),
            Resolution::Answers(vec!["192.0.2.20".into()])
        );
        // A primary timeout moves to the next nameserver, then to fallback.
        let next_primary = settings(&["tcp://127.0.0.1:5302", "udp://127.0.0.1:5301"], &[], true);
        assert_eq!(
            r.resolve(&next_primary, "slow.test", QType::A),
            Resolution::Answers(vec!["192.0.2.10".into()])
        );
        let fallback = settings(&["tcp://127.0.0.1:5302"], &["udp://127.0.0.1:5301"], true);
        assert_eq!(
            r.resolve(&fallback, "slow.test", QType::A),
            Resolution::Answers(vec!["192.0.2.10".into()])
        );
        // With no reachable backup the timeout is exposed, not invented data.
        let alone = settings(&["tcp://127.0.0.1:5302"], &[], true);
        assert_eq!(
            r.resolve(&alone, "slow.test", QType::A),
            Resolution::Timeout
        );
    }

    #[test]
    fn policy_override_wins_over_nameserver_and_fallback() {
        let r = Resolver::fixture();
        let s = json!({"ipv6": true, "dns": {
            "nameserver": ["udp://127.0.0.1:5301"], "fallback": ["udp://127.0.0.1:5301"],
            "policy": [{"pattern": "api.test", "servers": ["udp://127.0.0.1:5303"]}] }});
        assert_eq!(
            r.resolve(&s, "api.test", QType::A),
            Resolution::Answers(vec!["192.0.2.33".into()])
        );
    }
    #[test]
    fn certificate_failure_never_downgrades() {
        let r = Resolver::fixture();
        let s = settings(
            &["tls://127.0.0.1:8853", "udp://127.0.0.1:5301"],
            &["udp://127.0.0.1:5301"],
            true,
        );
        assert_eq!(
            r.resolve(&s, "a.test", QType::A),
            Resolution::CertificateError
        );
    }
    #[test]
    fn disabled_ipv6_refuses_aaaa_and_v6_transport_uses_backup() {
        let r = Resolver::fixture();
        let s = settings(&["udp://127.0.0.1:5301"], &[], false);
        assert_eq!(
            r.resolve(&s, "a.test", QType::Aaaa),
            Resolution::Ipv6Disabled
        );
        assert_eq!(
            r.resolve(&s, "a.test", QType::A),
            Resolution::Answers(vec!["192.0.2.10".into()])
        );
        let s2 = settings(&["udp://[::1]:5353", "udp://127.0.0.1:5301"], &[], false);
        assert_eq!(
            r.resolve(&s2, "a.test", QType::A),
            Resolution::Answers(vec!["192.0.2.10".into()])
        );
        let s3 = settings(&["udp://[::1]:5353", "udp://127.0.0.1:5301"], &[], true);
        assert_eq!(
            r.resolve(&s3, "a.test", QType::A),
            Resolution::Answers(vec!["192.0.2.44".into()])
        );
    }
    #[test]
    fn nxdomain_is_authoritative_not_fallback() {
        let r = Resolver::fixture();
        let s = settings(
            &["udp://127.0.0.1:5301", "udp://127.0.0.1:5301"],
            &["udp://127.0.0.1:5301"],
            true,
        );
        assert_eq!(r.resolve(&s, "nx.test", QType::A), Resolution::Nxdomain);
    }
}
