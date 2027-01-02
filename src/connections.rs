use crate::proxy::Controller;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

pub type Response = (u64, Result<Vec<Flow>, String>);

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Flow {
    pub id: String,
    pub host: String,
    #[serde(default)]
    pub ip: String,
    pub network: String,
    pub process: String,
    pub path: String,
    pub chain: String,
    pub rule: String,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub inbound: String,
    #[serde(default)]
    pub start: String,
    pub down: u64,
    pub up: u64,
    #[serde(skip)]
    pub download_rate: Option<u64>,
    #[serde(skip)]
    pub upload_rate: Option<u64>,
}

#[derive(Deserialize)]
struct RawConnections {
    connections: Option<Vec<RawFlow>>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RawFlow {
    id: String,
    start: String,
    rule: String,
    #[serde(rename = "rulePayload")]
    rule_payload: String,
    chains: Vec<RawChainHop>,
    download: u64,
    upload: u64,
    metadata: RawMetadata,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum RawChainHop {
    Str(String),
    Other(serde::de::IgnoredAny),
}

impl RawChainHop {
    fn as_str(&self) -> Option<&str> {
        match self {
            Self::Str(s) => Some(s.as_str()),
            Self::Other(_) => None,
        }
    }
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RawMetadata {
    host: String,
    #[serde(rename = "sniffHost")]
    sniff_host: String,
    #[serde(rename = "destinationIP")]
    destination_ip: String,
    #[serde(rename = "remoteDestination")]
    remote_destination: String,
    #[serde(rename = "destinationPort")]
    destination_port: RawPort,
    #[serde(rename = "processPath")]
    process_path: String,
    process: String,
    #[serde(rename = "sourceIP")]
    source_ip: String,
    #[serde(rename = "sourcePort")]
    source_port: String,
    #[serde(rename = "type")]
    typ: String,
    network: String,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum RawPort {
    Num(u64),
    Str(String),
}

impl Default for RawPort {
    fn default() -> Self {
        Self::Str(String::new())
    }
}

pub fn metric(flow: &Flow, index: usize) -> u64 {
    match index {
        1 => flow.down,
        2 => flow.up,
        3 => flow.download_rate.unwrap_or_default(),
        4 => flow.upload_rate.unwrap_or_default(),
        _ => 0,
    }
}

/// The desktop table and mobile pages sort the complete filtered snapshot.
/// Keep the original order and allocation when no transformation is needed.
pub fn select_flows(
    snapshot: Arc<Vec<Arc<Flow>>>,
    query: &str,
    route: usize,
    order: usize,
    descending: bool,
) -> Arc<Vec<Arc<Flow>>> {
    if query.is_empty() && route == 0 && order == 0 {
        return snapshot;
    }
    let mut rows: Vec<_> = snapshot
        .iter()
        .filter(|flow| {
            matches_route(flow, route) && (query.is_empty() || matches_flow(flow, query))
        })
        .cloned()
        .collect();
    if order != 0 {
        rows.sort_by_key(|v| metric(v, order));
        if descending {
            rows.reverse();
        }
    }
    Arc::new(rows)
}

/// Search the same five fields on desktop and mobile. The caller normalizes the query.
pub fn matches_flow(flow: &Flow, q: &str) -> bool {
    [&flow.process, &flow.host, &flow.ip, &flow.chain, &flow.rule]
        .iter()
        .any(|v| clashlite_common::contains_lowered(v, q))
}
/// The chain's last hop is the exit the core actually used (`PROXY → Group → Node`).
pub fn exit_node(chain: &str) -> &str {
    chain
        .rsplit(" → ")
        .next()
        .map_or(chain, str::trim)
        .trim_matches(|c| c == ' ' || c == '\t')
}
pub fn is_direct(chain: &str) -> bool {
    exit_node(chain).eq_ignore_ascii_case("DIRECT")
}
pub fn matches_route(flow: &Flow, route: usize) -> bool {
    match route {
        1 => !is_direct(&flow.chain),
        2 => is_direct(&flow.chain),
        _ => true,
    }
}
/// Strips a trailing `:80`/`:443` for display; the detail popup keeps the full host.
pub fn display_host(host: &str) -> String {
    strip_port(host, true).to_owned()
}
/// Host without any port, for site-icon lookup.
pub fn host_only(host: &str) -> &str {
    strip_port(host, false)
}
fn strip_port(host: &str, only_default: bool) -> &str {
    if let Some(rest) = host.strip_prefix('[') {
        if let Some(end) = rest.find(']') {
            let suffix = &rest[end + 1..];
            if let Some(port) = suffix.strip_prefix(':')
                && port.bytes().all(|b| b.is_ascii_digit())
                && (!only_default || port == "80" || port == "443")
            {
                return &host[..host.len() - suffix.len()];
            }
        }
        return host;
    }
    // One colon: host:port. Anything with more colons is a bare IPv6 literal.
    if host.matches(':').count() == 1
        && let Some((name, port)) = host.split_once(':')
        && !name.is_empty()
        && !port.is_empty()
        && port.bytes().all(|b| b.is_ascii_digit())
        && (!only_default || port == "80" || port == "443")
    {
        return name;
    }
    host
}

// Some Android builds restrict bulk package enumeration. Only offer an
// exact, user-entered package after PackageManager confirms it is installed.
pub fn package_candidate(name: &str) -> bool {
    name.len() <= 255
        && name.contains('.')
        && name.split('.').all(|part| {
            part.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
                && part.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
        })
}

pub fn flow_package(process: &str, unique_owner: impl FnOnce(&str) -> bool) -> Option<String> {
    let package = process.split(':').next()?;
    (package_candidate(package) && unique_owner(package)).then(|| package.to_owned())
}

#[test]
fn flow_rules_need_a_unique_installed_package() {
    let unique = |id: &str| id == "org.demo.app";
    assert_eq!(
        flow_package("org.demo.app:worker", unique).as_deref(),
        Some("org.demo.app")
    );
    for invalid in [
        "",
        "unknown",
        ":worker",
        "org.missing",
        "org.demo.app/invalid",
    ] {
        assert!(flow_package(invalid, unique).is_none());
    }
    assert!(flow_package("org.demo.app", |_| false).is_none());
}

#[test]
fn exact_package_requires_complete_segments() {
    assert!(package_candidate("app.clashlite.qa.alpha"));
    for invalid in [
        "",
        "com",
        "com.",
        ".app",
        "com..app",
        "com.0",
        "app/foo.bar",
    ] {
        assert!(!package_candidate(invalid));
    }
}

#[test]
fn mobile_route_candidates_use_the_same_display_fields() {
    let flow = Flow {
        host: "example.test:8443".into(),
        process: "app.clashlite.qa.alpha:worker".into(),
        chain: "Proxy → DIRECT".into(),
        ip: "192.0.2.2".into(),
        ..Default::default()
    };
    assert!(matches_route(&flow, 2));
    assert!(matches_flow(&flow, "192.0.2"));
    assert_eq!(
        crate::routing::domain(host_only(&flow.host)).as_deref(),
        Some("example.test")
    );
    assert_eq!(
        flow_package(&flow.process, |p| p == "app.clashlite.qa.alpha").as_deref(),
        Some("app.clashlite.qa.alpha")
    );
    assert!(flow_package(&flow.process, |_| false).is_none());
    for host in ["[2001:db8::1]:443", "192.0.2.123:80"] {
        assert!(crate::routing::domain(host_only(host)).is_none());
    }
}

pub fn fetch(api: &Controller) -> Result<Vec<Flow>, String> {
    let payload = api
        .call_raw("GET", "/connections")
        .map_err(|_| crate::i18n::t().connections.read_failed)?;
    let Some(payload) = payload else {
        return Err(crate::i18n::t().connections.invalid_data.into());
    };
    parse_response(&payload)
}

fn parse_response(payload: &str) -> Result<Vec<Flow>, String> {
    let parsed: RawConnections = serde_json::from_str(payload)
        .map_err(|_| crate::i18n::t().connections.invalid_data.to_owned())?;
    match parsed.connections {
        None => Ok(Vec::new()),
        Some(items) => Ok(items.into_iter().map(convert).collect()),
    }
}

/// Closes one connection by id, or every connection when `id` is `None`.
pub fn close(api: &Controller, id: Option<&str>) -> Result<(), String> {
    let path = match id {
        Some("") => return Err(crate::i18n::t().connections.missing_id.into()),
        Some(id) => format!("/connections/{}", crate::proxy::segment(id)),
        None => "/connections".into(),
    };
    api.call("DELETE", &path, None)
        .map(|_| ())
        .map_err(|_| crate::i18n::t().connections.close_failed.into())
}

fn convert(raw: RawFlow) -> Flow {
    let m = raw.metadata;
    let host = [
        m.host.as_str(),
        m.sniff_host.as_str(),
        m.destination_ip.as_str(),
        m.remote_destination.as_str(),
    ]
    .into_iter()
    .find(|s| !s.is_empty())
    .unwrap_or("—");
    let host = match &m.destination_port {
        RawPort::Num(p) => {
            if host.contains(':') && !host.starts_with('[') {
                format!("[{host}]:{p}")
            } else {
                format!("{host}:{p}")
            }
        }
        RawPort::Str(s) if s.is_empty() => host.to_owned(),
        RawPort::Str(port) if host.contains(':') && !host.starts_with('[') => {
            format!("[{host}]:{port}")
        }
        RawPort::Str(port) => format!("{host}:{port}"),
    };
    let path = m.process_path;
    let process = if m.process.is_empty() {
        path.rsplit(['\\', '/'])
            .next()
            .unwrap_or_default()
            .to_owned()
    } else {
        m.process
    };
    let source = match (m.source_ip.as_str(), m.source_port.as_str()) {
        ("", _) => String::new(),
        (ip, "") => ip.to_owned(),
        (ip, port) if ip.contains(':') => format!("[{ip}]:{port}"),
        (ip, port) => format!("{ip}:{port}"),
    };
    // RFC 3339 in the core's local time; the seconds are precise enough to tell connections apart.
    let start: String = if raw.start.is_ascii() {
        let len = raw.start.len().min(19);
        let mut s = raw.start[..len].to_owned();
        // SAFETY: replacing ASCII 'T' with ASCII ' ' preserves UTF-8 validity.
        for b in unsafe { s.as_bytes_mut() } {
            if *b == b'T' {
                *b = b' ';
            }
        }
        s
    } else {
        raw.start
            .chars()
            .take(19)
            .map(|c| if c == 'T' { ' ' } else { c })
            .collect()
    };
    // Concord returns the final outbound first.
    let mut chain = String::new();
    let mut first_hop = true;
    for hop in raw.chains.iter().rev().filter_map(RawChainHop::as_str) {
        if !first_hop {
            chain.push_str(" → ");
        }
        first_hop = false;
        chain.push_str(hop);
    }
    let ip = match (m.destination_ip.is_empty(), m.remote_destination.is_empty()) {
        (true, true) => String::new(),
        (false, true) => m.destination_ip,
        (true, false) => m.remote_destination,
        (false, false) => {
            let mut s = String::with_capacity(
                m.destination_ip.len() + 1 + m.remote_destination.len(),
            );
            s.push_str(&m.destination_ip);
            s.push(' ');
            s.push_str(&m.remote_destination);
            s
        }
    };
    Flow {
        id: raw.id,
        host,
        ip,
        network: m.network.to_ascii_uppercase(),
        process,
        path,
        chain,
        rule: if raw.rule_payload.is_empty() {
            raw.rule
        } else {
            format!("{}({})", raw.rule, raw.rule_payload)
        },
        source,
        inbound: m.typ,
        start,
        down: raw.download,
        up: raw.upload,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_flow() {
        let payload = serde_json::json!({
            "connections": [{
                "metadata": {
                    "destinationIP": "::1",
                    "destinationPort": 443,
                    "processPath": r"C:\Example\app.exe",
                    "sourceIP": "127.0.0.1",
                    "sourcePort": "50123",
                    "type": "HTTP"
                },
                "chains": ["Node", "Group", "PROXY"],
                "rule": "ProcessName",
                "rulePayload": "app.exe",
                "start": "2026-12-18T21:10:05.123+08:00"
            }]
        })
        .to_string();
        let flows = parse_response(&payload).unwrap();
        let f = &flows[0];
        assert_eq!(f.source, "127.0.0.1:50123");
        assert_eq!(f.inbound, "HTTP");
        assert_eq!(f.start, "2026-12-18 21:10:05");
        assert_eq!(f.host, "[::1]:443");
        assert_eq!(f.process, "app.exe");
        assert_eq!(f.rule, "ProcessName(app.exe)");
        assert_eq!(f.chain, "PROXY → Group → Node");
    }

    #[test]
    fn typed_parser_handles_null_empty_missing_and_string_port() {
        assert!(
            parse_response(r#"{"connections":null}"#)
                .unwrap()
                .is_empty()
        );
        assert!(parse_response(r#"{"connections":[]}"#).unwrap().is_empty());
        let flows = parse_response(
            r#"{"connections":[{"id":"c1","metadata":{"sniffHost":"sniff.test","destinationPort":"8443","sourceIP":"::1","sourcePort":"9000","network":"udp","process":"curl"}}]}"#,
        )
        .unwrap();
        assert_eq!(flows.len(), 1);
        assert_eq!(flows[0].host, "sniff.test:8443");
        assert_eq!(flows[0].source, "[::1]:9000");
        assert_eq!(flows[0].network, "UDP");
        assert_eq!(flows[0].process, "curl");
        assert_eq!(flows[0].down, 0);
        assert_eq!(flows[0].up, 0);
        assert_eq!(flows[0].download_rate, None);
        assert!(parse_response("not-json").is_err());
    }
}
