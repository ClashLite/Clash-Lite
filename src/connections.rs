use crate::proxy::Controller;
use serde::{Deserialize, Serialize};
use serde_json::Value;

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
