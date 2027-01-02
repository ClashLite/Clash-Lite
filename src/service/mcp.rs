//! Opt-in local read-only MCP (Model Context Protocol) server over loopback HTTP.
//!
//! Security boundaries:
//! - Disabled by default; caller must explicitly start the server.
//! - Hard-bound to `127.0.0.1` only (never exposed to LAN/0.0.0.0).
//! - Requires constant-time `Authorization: Bearer <token>` on every request.
//! - Exposes strictly read-only, redacted tools via [`ReadonlyProvider`].
//! - Zero external HTTP framework dependencies (minimal bounded HTTP/1.1 + JSON-RPC 2.0).

use crate::service::failover::FailoverEvent;
use crate::service::readonly_api::{
    ReadonlyProvider, RedactedDiagnoseCheck, RedactedGroup, RedactedLogEntry, RedactedStatus,
    redact_line,
};
use clashlite_common::helper_proto::constant_time_eq;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// Live read-only provider backed by `crate::session` snapshots and redacted config files.
#[derive(Default)]
pub struct ServiceReadonlyProvider;

impl ReadonlyProvider for ServiceReadonlyProvider {
    fn status(&self) -> RedactedStatus {
        let s = crate::session::status();
        let active_profile_name = s
            .library
            .cards
            .iter()
            .find(|c| c.active)
            .map(|c| c.name.clone())
            .or_else(|| (!s.yaml.is_empty()).then(|| s.yaml.clone()));
        RedactedStatus {
            running: s.phase == crate::service::Phase::Running,
            phase: format!("{:?}", s.phase).to_ascii_lowercase(),
            version: s.version.clone(),
            http_port: s.http_port,
            system_proxy: s.network.system(),
            tun: s.network.tun(),
            active_profile_name,
            has_error: s.error.is_some(),
            has_network_error: s.network_error.is_some(),
        }
    }

    fn diagnose(&self) -> Vec<RedactedDiagnoseCheck> {
        let st = self.status();
        let mut checks = vec![
            RedactedDiagnoseCheck {
                name: "core".into(),
                level: if st.running { "pass" } else { "warn" }.into(),
                detail: if st.running {
                    format!("running ({})", st.version)
                } else {
                    format!("phase={}", st.phase)
                },
            },
            RedactedDiagnoseCheck {
                name: "listener".into(),
                level: if st.http_port.is_some() {
                    "pass"
                } else {
                    "warn"
                }
                .into(),
                detail: st
                    .http_port
                    .map(|p| format!("127.0.0.1:{p}"))
                    .unwrap_or_else(|| "none".into()),
            },
            RedactedDiagnoseCheck {
                name: "network".into(),
                level: if st.has_network_error { "fail" } else { "pass" }.into(),
                detail: format!("system_proxy={} tun={}", st.system_proxy, st.tun),
            },
        ];
        if st.has_error {
            checks.push(RedactedDiagnoseCheck {
                name: "service_error".into(),
                level: "fail".into(),
                detail: "service reported an error (see redacted logs)".into(),
            });
        }
        checks
    }

    fn groups(&self) -> Vec<RedactedGroup> {
        let Some(snap) = crate::session::groups() else {
            return Vec::new();
        };
        snap.groups
            .iter()
            .map(|g| RedactedGroup {
                name: g.name.clone(),
                kind: g.kind.clone(),
                now: g.now.clone(),
                node_count: g.members.len(),
                cached_delay_ms: snap
                    .nodes
                    .get(&g.now)
                    .and_then(|n| n.delay)
                    .and_then(|ms| u16::try_from(ms).ok()),
            })
            .collect()
    }

    fn redacted_config(&self) -> Result<String, String> {
        let status = crate::session::status();
        let Some(path) = status
            .library
            .cards
            .iter()
            .find(|c| c.active)
            .and_then(|c| c.local.as_ref())
        else {
            return Err("no_active_profile".into());
        };
        let raw = std::fs::read_to_string(path).map_err(|_| "unreadable_profile".to_owned())?;
        let parsed = crate::features::compat::yaml::parse_with(
            &raw,
            crate::features::compat::yaml::Limits::default(),
        );
        if let Some(tree) = parsed.value {
            let safe = crate::features::compat::redact::redact_value("$", &tree);
            serde_json::to_string_pretty(&safe).map_err(|_| "serialize_failed".to_owned())
        } else {
            let safe_lines: Vec<String> = raw.lines().map(redact_line).collect();
            Ok(safe_lines.join("\n"))
        }
    }

    fn recent_logs(&self, limit: usize) -> Vec<RedactedLogEntry> {
        let cap = limit.clamp(1, 200);
        let mut combined: Vec<RedactedLogEntry> = Vec::new();
        for (time, level, text) in crate::session::events().iter() {
            combined.push(RedactedLogEntry {
                time: *time,
                level: level.clone(),
                message: redact_line(text),
            });
        }
        for entry in crate::session::core_logs().iter() {
            combined.push(RedactedLogEntry {
                time: entry.time,
                level: entry.level.badge().to_owned(),
                message: redact_line(&entry.text),
            });
        }
        combined.sort_by_key(|e| e.time);
        if combined.len() > cap {
            combined.split_off(combined.len() - cap)
        } else {
            combined
        }
    }

    fn failover_history(&self) -> Vec<FailoverEvent> {
        Vec::new()
    }
}

const MCP_PROTOCOL_VERSION: &str = "2024-11-05";
const MAX_BODY_BYTES: usize = 64 * 1024;
const MAX_HEADER_LINES: usize = 64;
const IO_TIMEOUT: Duration = Duration::from_secs(5);

/// Running handle for the local read-only MCP server.
pub struct McpServer {
    port: u16,
    token: String,
    stop: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl McpServer {
    /// Starts the loopback-only MCP server on `127.0.0.1:<port>` (`0` for ephemeral).
    pub fn start(port: u16, provider: Arc<dyn ReadonlyProvider>) -> std::io::Result<Self> {
        let mut raw = [0u8; 32];
        getrandom::fill(&mut raw).map_err(|_| std::io::Error::other("rng_failed"))?;
        let token = clashlite_common::hex_encode(&raw);
        Self::start_with_token(port, token, provider)
    }

    pub fn start_with_token(
        port: u16,
        token: String,
        provider: Arc<dyn ReadonlyProvider>,
    ) -> std::io::Result<Self> {
        if token.len() < 16 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "mcp_token_too_short",
            ));
        }
        let listener = TcpListener::bind(("127.0.0.1", port))?;
        listener.set_nonblocking(true)?;
        let bound_port = listener.local_addr()?.port();

        let stop = Arc::new(AtomicBool::new(false));
        let stop_flag = Arc::clone(&stop);
        let expected = token.clone();
        let handle = std::thread::Builder::new()
            .name("clashlite-mcp".into())
            .spawn(move || {
                while !stop_flag.load(Ordering::Relaxed) {
                    match listener.accept() {
                        Ok((stream, _)) => {
                            let prov = Arc::clone(&provider);
                            let tok = expected.clone();
                            let _ = std::thread::Builder::new()
                                .name("clashlite-mcp-conn".into())
                                .spawn(move || handle_http(stream, &tok, prov.as_ref()));
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                            std::thread::sleep(Duration::from_millis(15));
                        }
                        Err(_) => break,
                    }
                }
            })?;

        Ok(Self {
            port: bound_port,
            token,
            stop,
            handle: Some(handle),
        })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn endpoint_url(&self) -> String {
        format!("http://127.0.0.1:{}/mcp", self.port)
    }

    pub fn token(&self) -> &str {
        &self.token
    }

    pub fn shutdown(mut self) {
        self.stop_inner();
    }

    fn stop_inner(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for McpServer {
    fn drop(&mut self) {
        self.stop_inner();
    }
}

fn handle_http(mut stream: TcpStream, expected_token: &str, provider: &dyn ReadonlyProvider) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(IO_TIMEOUT));
    let _ = stream.set_write_timeout(Some(IO_TIMEOUT));
    let Ok(read_half) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(read_half);

    let mut request_line = String::new();
    if reader.read_line(&mut request_line).unwrap_or(0) == 0 {
        return;
    }
    let parts: Vec<&str> = request_line.split_whitespace().collect();
    if parts.len() < 2 {
        write_http(
            &mut stream,
            400,
            "Bad Request",
            &json!({"error": "bad_request"}),
        );
        return;
    }
    let method = parts[0];
    let path = parts[1];

    let mut auth_header: Option<String> = None;
    let mut content_length: usize = 0;
    for _ in 0..MAX_HEADER_LINES {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 {
            return;
        }
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            break;
        }
        if let Some((k, v)) = trimmed.split_once(':') {
            let k = k.trim();
            let v = v.trim();
            if k.eq_ignore_ascii_case("authorization") {
                auth_header = Some(v.to_owned());
            } else if k.eq_ignore_ascii_case("content-length") {
                content_length = v.parse::<usize>().unwrap_or(usize::MAX);
            }
        }
    }

    if !authorized(auth_header.as_deref(), expected_token) {
        write_http(
            &mut stream,
            401,
            "Unauthorized",
            &json!({"error": "unauthorized"}),
        );
        return;
    }
    if path != "/mcp" {
        write_http(
            &mut stream,
            404,
            "Not Found",
            &json!({"error": "not_found"}),
        );
        return;
    }
    if method != "POST" {
        write_http(
            &mut stream,
            405,
            "Method Not Allowed",
            &json!({"error": "method_not_allowed"}),
        );
        return;
    }
    if content_length > MAX_BODY_BYTES {
        write_http(
            &mut stream,
            413,
            "Payload Too Large",
            &json!({"error": "payload_too_large"}),
        );
        return;
    }

    let mut body = vec![0u8; content_length];
    if reader.read_exact(&mut body).is_err() {
        write_http(
            &mut stream,
            400,
            "Bad Request",
            &json!({"error": "incomplete_body"}),
        );
        return;
    }

    let Ok(rpc) = serde_json::from_slice::<Value>(&body) else {
        let err = json_rpc_error(Value::Null, -32700, "parse_error");
        write_http(&mut stream, 200, "OK", &err);
        return;
    };

    let response = dispatch_json_rpc(&rpc, provider);
    write_http(&mut stream, 200, "OK", &response);
}

fn authorized(header: Option<&str>, expected_token: &str) -> bool {
    let Some(value) = header else {
        return false;
    };
    let Some(presented) = value.strip_prefix("Bearer ") else {
        return false;
    };
    constant_time_eq(presented.trim().as_bytes(), expected_token.as_bytes())
}

fn write_http(stream: &mut TcpStream, status: u16, reason: &str, body: &Value) {
    let payload = serde_json::to_vec(body).unwrap_or_else(|_| b"{}".to_vec());
    let header = format!(
        "HTTP/1.1 {status} {reason}\r\n\
         Content-Type: application/json\r\n\
         Content-Length: {}\r\n\
         Connection: close\r\n\r\n",
        payload.len()
    );
    let _ = stream.write_all(header.as_bytes());
    let _ = stream.write_all(&payload);
    let _ = stream.flush();
}

fn json_rpc_ok(id: Value, result: Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": result,
    })
}

fn json_rpc_error(id: Value, code: i32, message: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {
            "code": code,
            "message": message,
        }
    })
}

fn dispatch_json_rpc(rpc: &Value, provider: &dyn ReadonlyProvider) -> Value {
    let id = rpc.get("id").cloned().unwrap_or(Value::Null);
    let Some(method) = rpc.get("method").and_then(Value::as_str) else {
        return json_rpc_error(id, -32600, "invalid_request");
    };
    match method {
        "initialize" => json_rpc_ok(
            id,
            json!({
                "protocolVersion": MCP_PROTOCOL_VERSION,
                "capabilities": { "tools": {} },
                "serverInfo": {
                    "name": "clash-lite",
                    "version": env!("CARGO_PKG_VERSION"),
                }
            }),
        ),
        "tools/list" => json_rpc_ok(id, json!({ "tools": tool_definitions() })),
        "tools/call" => handle_tool_call(id, rpc.get("params"), provider),
        _ => json_rpc_error(id, -32601, "method_not_found"),
    }
}

fn tool_definitions() -> Value {
    let ro = json!({ "readOnlyHint": true, "destructiveHint": false });
    json!([
        {
            "name": "clashlite_status",
            "description": "Return redacted proxy service status (phase, port, mode, active profile name).",
            "inputSchema": { "type": "object", "properties": {} },
            "annotations": ro
        },
        {
            "name": "clashlite_diagnose",
            "description": "Return redacted local proxy diagnostic checks.",
            "inputSchema": { "type": "object", "properties": {} },
            "annotations": ro
        },
        {
            "name": "clashlite_groups",
            "description": "List proxy group names, current selection and cached delay without server credentials.",
            "inputSchema": { "type": "object", "properties": {} },
            "annotations": ro
        },
        {
            "name": "clashlite_redacted_config",
            "description": "Return the active rendered YAML configuration with secrets redacted.",
            "inputSchema": { "type": "object", "properties": {} },
            "annotations": ro
        },
        {
            "name": "clashlite_logs",
            "description": "Return recent redacted log entries.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "limit": { "type": "integer", "minimum": 1, "maximum": 200 }
                }
            },
            "annotations": ro
        },
        {
            "name": "clashlite_failover_history",
            "description": "Return recent Smart Failover audit events.",
            "inputSchema": { "type": "object", "properties": {} },
            "annotations": ro
        }
    ])
}

fn handle_tool_call(id: Value, params: Option<&Value>, provider: &dyn ReadonlyProvider) -> Value {
    let Some(name) = params.and_then(|p| p.get("name")).and_then(Value::as_str) else {
        return json_rpc_error(id, -32602, "missing_tool_name");
    };
    let args = params.and_then(|p| p.get("arguments"));
    let data = match name {
        "clashlite_status" => serde_json::to_value(provider.status()).unwrap_or(Value::Null),
        "clashlite_diagnose" => serde_json::to_value(provider.diagnose()).unwrap_or(Value::Null),
        "clashlite_groups" => serde_json::to_value(provider.groups()).unwrap_or(Value::Null),
        "clashlite_redacted_config" => match provider.redacted_config() {
            Ok(yaml) => json!({ "config": yaml }),
            Err(err) => json!({ "error": redact_line(&err) }),
        },
        "clashlite_logs" => {
            let limit = args
                .and_then(|a| a.get("limit"))
                .and_then(Value::as_u64)
                .map(|n| (n as usize).clamp(1, 200))
                .unwrap_or(50);
            let logs: Vec<_> = provider
                .recent_logs(limit)
                .into_iter()
                .map(|mut e| {
                    e.message = redact_line(&e.message);
                    e
                })
                .collect();
            serde_json::to_value(logs).unwrap_or(Value::Null)
        }
        "clashlite_failover_history" => {
            serde_json::to_value(provider.failover_history()).unwrap_or(Value::Null)
        }
        _ => return json_rpc_error(id, -32601, "unknown_tool"),
    };

    let text = serde_json::to_string_pretty(&data).unwrap_or_else(|_| "{}".to_owned());
    json_rpc_ok(
        id,
        json!({
            "content": [{ "type": "text", "text": text }],
            "isError": false
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::service::failover::FailoverEvent;
    use crate::service::readonly_api::{
        RedactedDiagnoseCheck, RedactedGroup, RedactedLogEntry, RedactedStatus,
    };

    struct MockProvider;

    impl ReadonlyProvider for MockProvider {
        fn status(&self) -> RedactedStatus {
            RedactedStatus {
                running: true,
                phase: "running".into(),
                version: "0.7.0".into(),
                http_port: Some(7890),
                system_proxy: true,
                tun: false,
                active_profile_name: Some("Work".into()),
                has_error: false,
                has_network_error: false,
            }
        }

        fn diagnose(&self) -> Vec<RedactedDiagnoseCheck> {
            vec![RedactedDiagnoseCheck {
                name: "core".into(),
                level: "pass".into(),
                detail: "running".into(),
            }]
        }

        fn groups(&self) -> Vec<RedactedGroup> {
            vec![RedactedGroup {
                name: "Proxy".into(),
                kind: "Selector".into(),
                now: "SG-1".into(),
                node_count: 12,
                cached_delay_ms: Some(45),
            }]
        }

        fn redacted_config(&self) -> Result<String, String> {
            Ok("mixed-port: 7890\nmode: rule\n".into())
        }

        fn recent_logs(&self, limit: usize) -> Vec<RedactedLogEntry> {
            let mut list = vec![RedactedLogEntry {
                time: 1000,
                level: "info".into(),
                message:
                    "fetched https://secret.airport.example/sub?token=deadbeef password=hunter2"
                        .into(),
            }];
            list.truncate(limit);
            list
        }

        fn failover_history(&self) -> Vec<FailoverEvent> {
            vec![FailoverEvent {
                id: 1,
                at_ms: 2000,
                group: "Proxy".into(),
                from: "HK-1".into(),
                to: "SG-1".into(),
                reason: "dual_probe_failed".into(),
                rolled_back: false,
                reverted: false,
            }]
        }
    }

    fn http_post(port: u16, path: &str, token: Option<&str>, body: &str) -> (u16, Value) {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let auth = token
            .map(|t| format!("Authorization: Bearer {t}\r\n"))
            .unwrap_or_default();
        let req = format!(
            "POST {path} HTTP/1.1\r\nHost: 127.0.0.1\r\n{auth}Content-Length: {}\r\n\r\n{body}",
            body.len()
        );
        stream.write_all(req.as_bytes()).unwrap();
        stream.flush().unwrap();

        let mut resp = String::new();
        stream.read_to_string(&mut resp).unwrap();
        let (head, payload) = resp.split_once("\r\n\r\n").unwrap();
        let status: u16 = head
            .lines()
            .next()
            .unwrap()
            .split_whitespace()
            .nth(1)
            .unwrap()
            .parse()
            .unwrap();
        let json: Value = serde_json::from_str(payload).unwrap();
        (status, json)
    }

    #[test]
    fn rejects_missing_or_invalid_bearer_token() {
        let srv = McpServer::start(0, Arc::new(MockProvider)).unwrap();
        let body = r#"{"jsonrpc":"2.0","id":1,"method":"initialize"}"#;

        let (code, _) = http_post(srv.port(), "/mcp", None, body);
        assert_eq!(code, 401);

        let (code, _) = http_post(srv.port(), "/mcp", Some("wrong-token"), body);
        assert_eq!(code, 401);

        srv.shutdown();
    }

    #[test]
    fn full_mcp_readonly_flow_and_redaction() {
        let srv = McpServer::start(0, Arc::new(MockProvider)).unwrap();
        let tok = srv.token().to_owned();

        // 1. initialize
        let (code, init) = http_post(
            srv.port(),
            "/mcp",
            Some(&tok),
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize"}"#,
        );
        assert_eq!(code, 200);
        assert_eq!(init["result"]["serverInfo"]["name"], "clash-lite");

        // 2. tools/list
        let (code, list) = http_post(
            srv.port(),
            "/mcp",
            Some(&tok),
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#,
        );
        assert_eq!(code, 200);
        let tools = list["result"]["tools"].as_array().unwrap();
        assert_eq!(tools.len(), 6);
        assert!(
            tools
                .iter()
                .all(|t| t["annotations"]["readOnlyHint"] == true)
        );

        // 3. Call every read-only tool and verify no secret leaks
        for tool in [
            "clashlite_status",
            "clashlite_diagnose",
            "clashlite_groups",
            "clashlite_redacted_config",
            "clashlite_logs",
            "clashlite_failover_history",
        ] {
            let body = serde_json::to_string(&json!({
                "jsonrpc": "2.0",
                "id": tool,
                "method": "tools/call",
                "params": { "name": tool, "arguments": {} }
            }))
            .unwrap();
            let (code, resp) = http_post(srv.port(), "/mcp", Some(&tok), &body);
            assert_eq!(code, 200);
            let text = resp["result"]["content"][0]["text"].as_str().unwrap();
            assert!(!text.contains("secret.airport.example"));
            assert!(!text.contains("deadbeef"));
            assert!(!text.contains("hunter2"));
        }

        let port = srv.port();
        srv.shutdown();
        // Port must be released after shutdown.
        assert!(TcpStream::connect(("127.0.0.1", port)).is_err());
    }

    #[test]
    fn live_service_provider_serves_mcp_over_loopback() {
        let srv = McpServer::start(0, Arc::new(ServiceReadonlyProvider)).unwrap();
        let tok = srv.token().to_owned();
        assert!(srv.endpoint_url().starts_with("http://127.0.0.1:"));

        for tool in ["clashlite_status", "clashlite_diagnose", "clashlite_groups"] {
            let body = serde_json::to_string(&json!({
                "jsonrpc": "2.0",
                "id": tool,
                "method": "tools/call",
                "params": { "name": tool, "arguments": {} }
            }))
            .unwrap();
            let (code, resp) = http_post(srv.port(), "/mcp", Some(&tok), &body);
            assert_eq!(code, 200);
            assert!(resp["result"]["content"][0]["text"].is_string());
        }

        let (code, _) = http_post(
            srv.port(),
            "/mcp",
            None,
            r#"{"jsonrpc":"2.0","id":3,"method":"tools/list"}"#,
        );
        assert_eq!(code, 401);
        srv.shutdown();
    }
}
