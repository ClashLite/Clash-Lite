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
    chains: Vec<Value>,
    download: u64,
    upload: u64,
    metadata: RawMetadata,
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
    let port = match &m.destination_port {
        RawPort::Num(p) => p.to_string(),
        RawPort::Str(s) => s.clone(),
    };
    let host = match port.as_str() {
        "" => host.to_owned(),
        port if host.contains(':') && !host.starts_with('[') => format!("[{host}]:{port}"),
        port => format!("{host}:{port}"),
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
    let start: String = raw
        .start
        .chars()
        .take(19)
        .map(|c| if c == 'T' { ' ' } else { c })
        .collect();
    // Concord returns the final outbound first.
    let chain = raw
        .chains
        .iter()
        .rev()
        .filter_map(Value::as_str)
        .collect::<Vec<_>>()
        .join(" → ");
    let ip = [m.destination_ip.as_str(), m.remote_destination.as_str()]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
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
