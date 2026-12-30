use crate::proxy::Controller;
use serde::{Deserialize, Serialize};
use serde_json::Value;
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
        .any(|v| v.to_lowercase().contains(q))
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
    let v = api
        .call("GET", "/connections", None)
        .map_err(|_| crate::i18n::t().connections.read_failed)?;
    match v.get("connections") {
        Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(items)) => Ok(items.iter().map(parse).collect()),
        _ => Err(crate::i18n::t().connections.invalid_data.into()),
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

fn parse(v: &Value) -> Flow {
    let m = &v["metadata"];
    let field = |key: &str| m[key].as_str().unwrap_or_default();
    let host = ["host", "sniffHost", "destinationIP", "remoteDestination"]
        .into_iter()
        .map(field)
        .find(|s| !s.is_empty())
        .unwrap_or("—");
    let host = match m["destinationPort"]
        .as_u64()
        .map(|p| p.to_string())
        .unwrap_or_else(|| field("destinationPort").into())
    {
        port if port.is_empty() => host.to_owned(),
        port if host.contains(':') && !host.starts_with('[') => format!("[{host}]:{port}"),
        port => format!("{host}:{port}"),
    };
    let path = field("processPath");
    let process = if field("process").is_empty() {
        path.rsplit(['\\', '/']).next().unwrap_or_default()
    } else {
        field("process")
    };
    let source = match (field("sourceIP"), field("sourcePort")) {
        ("", _) => String::new(),
        (ip, "") => ip.to_owned(),
        (ip, port) if ip.contains(':') => format!("[{ip}]:{port}"),
        (ip, port) => format!("{ip}:{port}"),
    };
    // RFC 3339 in the core's local time; the seconds are precise enough to tell connections apart.
    let start: String = v["start"]
        .as_str()
        .unwrap_or_default()
        .chars()
        .take(19)
        .map(|c| if c == 'T' { ' ' } else { c })
        .collect();
    let rule = v["rule"].as_str().unwrap_or_default();
    let payload = v["rulePayload"].as_str().unwrap_or_default();
    Flow {
        id: v["id"].as_str().unwrap_or_default().into(),
        host,
        ip: [field("destinationIP"), field("remoteDestination")]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" "),
        network: field("network").to_ascii_uppercase(),
        process: process.into(),
        path: path.into(),
        // Concord returns the final outbound first.
        chain: v["chains"]
            .as_array()
            .into_iter()
            .flatten()
            .rev()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join(" → "),
        rule: if payload.is_empty() {
            rule.into()
        } else {
            format!("{rule}({payload})")
        },
        source,
        inbound: field("type").into(),
        start,
        down: v["download"].as_u64().unwrap_or_default(),
        up: v["upload"].as_u64().unwrap_or_default(),
        ..Default::default()
    }
}

#[test]
fn format_flow() {
    let f = parse(
        &serde_json::json!({"metadata":{"destinationIP":"::1","destinationPort":443,"processPath":r"C:\Example\app.exe","sourceIP":"127.0.0.1","sourcePort":"50123","type":"HTTP"},"chains":["Node","Group","PROXY"],"rule":"ProcessName","rulePayload":"app.exe","start":"2026-12-18T21:10:05.123+08:00"}),
    );
    assert_eq!(f.source, "127.0.0.1:50123");
    assert_eq!(f.inbound, "HTTP");
    assert_eq!(f.start, "2026-12-18 21:10:05");
    assert_eq!(f.host, "[::1]:443");
    assert_eq!(f.process, "app.exe");
    assert_eq!(f.rule, "ProcessName(app.exe)");
    assert_eq!(f.chain, "PROXY → Group → Node");
}
