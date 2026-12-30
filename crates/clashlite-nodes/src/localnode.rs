//! Local node overlays: protocol field capabilities, strict validation,
//! secret masking, add/edit/delete/disable/restore transactions, bulk filter
//! operations and local routing rule validation.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;
use serde_json::{Map, Value};

use super::diag::{error, warning};
use super::identity::{fingerprint, node_kind, node_name};
use super::model::*;
use super::regexlite::Regex;
use super::regions::{is_known_region_code, node_region};
use clashlite_common::Diagnostic;

pub const MAX_NODE_NAME_CHARS: usize = 128;
pub const MAX_NODE_TEXT_CHARS: usize = 512;
pub const MAX_RULES: usize = 512;
pub const MASK: &str = "••••••••";

pub const NODE_KINDS: [&str; 15] = [
    "ss",
    "ssr",
    "vmess",
    "vless",
    "trojan",
    "hysteria",
    "hysteria2",
    "tuic",
    "wireguard",
    "http",
    "socks5",
    "snell",
    "anytls",
    "ssh",
    "direct",
];

#[derive(Clone, Debug, Serialize)]
pub struct FieldSpec {
    pub key: &'static str,
    pub label_key: &'static str,
    /// UI input kind: text, password, port, number, bool, select.
    pub input: &'static str,
    pub secret: bool,
    pub required: bool,
    pub options: Vec<&'static str>,
    pub min: Option<u64>,
    pub max: Option<u64>,
}

#[derive(Clone, Debug, Serialize)]
pub struct KindSpec {
    pub kind: &'static str,
    pub label_key: &'static str,
    pub fields: Vec<FieldSpec>,
}

fn f(
    key: &'static str,
    label_key: &'static str,
    input: &'static str,
    secret: bool,
    required: bool,
) -> FieldSpec {
    FieldSpec {
        key,
        label_key,
        input,
        secret,
        required,
        options: Vec::new(),
        min: None,
        max: None,
    }
}

fn f_select(key: &'static str, label_key: &'static str, options: &[&'static str]) -> FieldSpec {
    FieldSpec {
        key,
        label_key,
        input: "select",
        secret: false,
        required: true,
        options: options.to_vec(),
        min: None,
        max: None,
    }
}

fn f_opt_select(key: &'static str, label_key: &'static str, options: &[&'static str]) -> FieldSpec {
    let mut spec = f_select(key, label_key, options);
    spec.required = false;
    spec
}

fn f_number(
    key: &'static str,
    label_key: &'static str,
    required: bool,
    min: u64,
    max: u64,
) -> FieldSpec {
    let mut spec = f(key, label_key, "number", false, required);
    spec.min = Some(min);
    spec.max = Some(max);
    spec
}

fn server_port() -> Vec<FieldSpec> {
    vec![
        f("server", "local.server", "text", false, true),
        FieldSpec {
            key: "port",
            label_key: "local.port",
            input: "port",
            secret: false,
            required: true,
            options: Vec::new(),
            min: Some(1),
            max: Some(65535),
        },
    ]
}

const SS_CIPHERS: [&str; 12] = [
    "aes-128-gcm",
    "aes-192-gcm",
    "aes-256-gcm",
    "aes-128-cfb",
    "aes-192-cfb",
    "aes-256-cfb",
    "chacha20-ietf-poly1305",
    "2022-blake3-aes-128-gcm",
    "2022-blake3-aes-256-gcm",
    "2022-blake3-chacha20-poly1305",
    "rc4-md5",
    "none",
];
const SSR_PROTOCOLS: [&str; 4] = [
    "origin",
    "auth_sha1_v4",
    "auth_aes128_md5",
    "auth_aes128_sha1",
];
const SSR_OBFS: [&str; 4] = ["plain", "http_simple", "http_post", "tls1.2_ticket_auth"];
const NETWORKS: [&str; 5] = ["tcp", "ws", "http", "h2", "grpc"];
const VMESS_CIPHERS: [&str; 4] = ["auto", "aes-128-gcm", "chacha20-poly1305", "none"];
const VLESS_FLOWS: [&str; 2] = ["none", "xtls-rprx-vision"];
const CONGESTION: [&str; 3] = ["cubic", "bbr", "new_reno"];
const FINGERPRINTS: [&str; 5] = ["chrome", "firefox", "safari", "ios", "random"];

pub fn label_key(kind: &str) -> &'static str {
    match kind {
        "ss" => "local.kind_ss",
        "ssr" => "local.kind_ssr",
        "vmess" => "local.kind_vmess",
        "vless" => "local.kind_vless",
        "trojan" => "local.kind_trojan",
        "hysteria" => "local.kind_hysteria",
        "hysteria2" => "local.kind_hysteria2",
        "tuic" => "local.kind_tuic",
        "wireguard" => "local.kind_wireguard",
        "http" => "local.kind_http",
        "socks5" => "local.kind_socks5",
        "snell" => "local.kind_snell",
        "anytls" => "local.kind_anytls",
        "ssh" => "local.kind_ssh",
        "direct" => "local.kind_direct",
        _ => "local.kind_unknown",
    }
}

pub fn fields_for(kind: &str) -> Option<Vec<FieldSpec>> {
    let mut out = match kind {
        "ss" => {
            let mut v = server_port();
            v.push(f_select("cipher", "local.cipher", &SS_CIPHERS));
            v.push(f("password", "local.secret", "password", true, true));
            v.push(f("udp", "local.udp", "bool", false, false));
            v
        }
        "ssr" => {
            let mut v = server_port();
            v.push(f_select("cipher", "local.cipher", &SS_CIPHERS));
            v.push(f("password", "local.secret", "password", true, true));
            v.push(f_select("protocol", "local.protocol", &SSR_PROTOCOLS));
            v.push(f_select("obfs", "local.obfs", &SSR_OBFS));
            v.push(f(
                "protocol-param",
                "local.protocol_param",
                "text",
                false,
                false,
            ));
            v.push(f("obfs-param", "local.obfs_param", "text", false, false));
            v
        }
        "vmess" => {
            let mut v = server_port();
            v.push(f("uuid", "local.uuid", "text", true, true));
            v.push(f_number("alterId", "local.alter_id", false, 0, 65535));
            v.push(f_opt_select("cipher", "local.cipher", &VMESS_CIPHERS));
            v.push(f_opt_select("network", "local.network", &NETWORKS));
            v.push(f("tls", "local.tls", "bool", false, false));
            v.push(f("servername", "local.sni", "text", false, false));
            v
        }
        "vless" => {
            let mut v = server_port();
            v.push(f("uuid", "local.uuid", "text", true, true));
            v.push(f_opt_select("flow", "local.flow", &VLESS_FLOWS));
            v.push(f_opt_select("network", "local.network", &NETWORKS));
            v.push(f("tls", "local.tls", "bool", false, false));
            v.push(f("servername", "local.sni", "text", false, false));
            v.push(f_opt_select(
                "client-fingerprint",
                "local.fingerprint",
                &FINGERPRINTS,
            ));
            v
        }
        "trojan" => {
            let mut v = server_port();
            v.push(f("password", "local.secret", "password", true, true));
            v.push(f("sni", "local.sni", "text", false, false));
            v.push(f(
                "skip-cert-verify",
                "local.skip_cert_verify",
                "bool",
                false,
                false,
            ));
            v.push(f_opt_select(
                "network",
                "local.network",
                &["tcp", "ws", "grpc"],
            ));
            v
        }
        "hysteria" => {
            let mut v = server_port();
            v.push(f("auth-str", "local.auth", "password", true, false));
            v.push(f("up", "local.up", "text", false, false));
            v.push(f("down", "local.down", "text", false, false));
            v.push(f_opt_select("obfs", "local.obfs", &["none", "salamander"]));
            v.push(f_opt_select(
                "protocol",
                "local.protocol",
                &["udp", "wechat-video", "faketcp"],
            ));
            v.push(f("sni", "local.sni", "text", false, false));
            v.push(f(
                "skip-cert-verify",
                "local.skip_cert_verify",
                "bool",
                false,
                false,
            ));
            v
        }
        "hysteria2" => {
            let mut v = server_port();
            v.push(f("password", "local.secret", "password", true, true));
            v.push(f("sni", "local.sni", "text", false, false));
            v.push(f(
                "skip-cert-verify",
                "local.skip_cert_verify",
                "bool",
                false,
                false,
            ));
            v.push(f_opt_select("obfs", "local.obfs", &["none", "salamander"]));
            v.push(f(
                "obfs-password",
                "local.obfs_password",
                "password",
                true,
                false,
            ));
            v
        }
        "tuic" => {
            let mut v = server_port();
            v.push(f("uuid", "local.uuid", "text", true, true));
            v.push(f("password", "local.secret", "password", true, false));
            v.push(f("sni", "local.sni", "text", false, false));
            v.push(f_opt_select(
                "congestion-controller",
                "local.congestion",
                &CONGESTION,
            ));
            v.push(f_opt_select(
                "udp-relay-mode",
                "local.udp_relay_mode",
                &["native", "quic"],
            ));
            v.push(f(
                "skip-cert-verify",
                "local.skip_cert_verify",
                "bool",
                false,
                false,
            ));
            v
        }
        "wireguard" => {
            let mut v = server_port();
            v.push(f(
                "private-key",
                "local.private_key",
                "password",
                true,
                true,
            ));
            v.push(f(
                "public-key",
                "local.peer_public_key",
                "text",
                false,
                false,
            ));
            v.push(f("pre-shared-key", "local.psk", "password", true, false));
            v.push(f("ip", "local.ip", "text", false, false));
            v.push(f_number("mtu", "local.mtu", false, 576, 9000));
            v.push(f("udp", "local.udp", "bool", false, false));
            v
        }
        "http" => {
            let mut v = server_port();
            v.push(f("username", "local.username", "text", false, false));
            v.push(f("password", "local.password", "password", true, false));
            v.push(f("tls", "local.tls", "bool", false, false));
            v.push(f("sni", "local.sni", "text", false, false));
            v.push(f(
                "skip-cert-verify",
                "local.skip_cert_verify",
                "bool",
                false,
                false,
            ));
            v
        }
        "socks5" => {
            let mut v = server_port();
            v.push(f("username", "local.username", "text", false, false));
            v.push(f("password", "local.password", "password", true, false));
            v.push(f("tls", "local.tls", "bool", false, false));
            v.push(f("sni", "local.sni", "text", false, false));
            v.push(f(
                "skip-cert-verify",
                "local.skip_cert_verify",
                "bool",
                false,
                false,
            ));
            v
        }
        "snell" => {
            let mut v = server_port();
            v.push(f("psk", "local.psk", "password", true, true));
            v.push(f_number("version", "local.version", false, 1, 4));
            v.push(f_opt_select("obfs", "local.obfs", &["none", "http", "tls"]));
            v
        }
        "anytls" => {
            let mut v = server_port();
            v.push(f("password", "local.secret", "password", true, true));
            v.push(f("sni", "local.sni", "text", false, false));
            v.push(f(
                "skip-cert-verify",
                "local.skip_cert_verify",
                "bool",
                false,
                false,
            ));
            v.push(f_opt_select(
                "client-fingerprint",
                "local.fingerprint",
                &FINGERPRINTS,
            ));
            v
        }
        "ssh" => {
            let mut v = server_port();
            v.push(f("username", "local.username", "text", false, true));
            v.push(f("password", "local.password", "password", true, false));
            v.push(f(
                "private-key",
                "local.private_key",
                "password",
                true,
                false,
            ));
            v
        }
        "direct" => Vec::new(),
        _ => return None,
    };
    out.shrink_to_fit();
    Some(out)
}

pub fn kinds() -> Vec<KindSpec> {
    NODE_KINDS
        .iter()
        .map(|kind| KindSpec {
            kind,
            label_key: label_key(kind),
            fields: fields_for(kind).unwrap_or_default(),
        })
        .collect()
}

fn valid_uuid(text: &str) -> bool {
    let b = text.as_bytes();
    if b.len() != 36 {
        return false;
    }
    for (i, c) in b.iter().enumerate() {
        if matches!(i, 8 | 13 | 18 | 23) {
            if *c != b'-' {
                return false;
            }
        } else if !c.is_ascii_hexdigit() {
            return false;
        }
    }
    true
}

fn valid_server(text: &str) -> bool {
    !text.is_empty()
        && text.chars().count() <= 255
        && !text.starts_with('[')
        && !text.starts_with('.')
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ':'))
        && !text.chars().all(|c| c == '.')
}

/// Validate a display name for nodes. Returns a localized error code/message.
pub fn check_node_name(name: &str, path: &str) -> Result<(), Diagnostic> {
    if name.is_empty() || name.trim() != name || name.chars().count() > MAX_NODE_NAME_CHARS {
        return Err(error(
            "node_name_invalid",
            path,
            "err.node_name_invalid",
            &[("max", MAX_NODE_NAME_CHARS.to_string())],
        ));
    }
    if name.chars().any(|c| c.is_control() || c == ',') {
        return Err(error("node_name_invalid", path, "err.node_name_chars", &[]));
    }
    if BUILTIN_MEMBERS.contains(&name) || name.eq_ignore_ascii_case("GLOBAL") {
        return Err(error(
            "node_name_reserved",
            path,
            "err.node_name_reserved",
            &[("name", name.to_owned())],
        ));
    }
    Ok(())
}

/// Whether a node name is already used by another available node, a group,
/// or a reserved built-in. `except_id` excludes the node being renamed.
pub fn name_conflict(profile: &Profile, name: &str, except_id: Option<&str>) -> Option<Diagnostic> {
    if let Err(mut diag) = check_node_name(name, "node.name") {
        diag.path = "node.name".into();
        return Some(diag);
    }
    if profile.groups.contains_key(name) {
        return Some(error(
            "name_conflict",
            "node.name",
            "err.node_name_group_conflict",
            &[("name", name.to_owned())],
        ));
    }
    for record in profile.nodes.values() {
        if Some(record.node_id.as_str()) == except_id {
            continue;
        }
        if record.name == name && record.present && !record.deleted {
            return Some(error(
                "node_name_duplicate",
                "node.name",
                "err.node_name_duplicate",
                &[("name", name.to_owned())],
            ));
        }
    }
    None
}

fn value_to_u64(value: &Value) -> Option<u64> {
    match value {
        Value::Number(n) => n.as_u64(),
        Value::String(s) => s.trim().parse::<u64>().ok(),
        _ => None,
    }
}

fn field_value(
    spec: &FieldSpec,
    raw: Option<&Value>,
    current: Option<&Value>,
    editing: bool,
    path: &str,
    diags: &mut Vec<Diagnostic>,
) -> Option<Value> {
    let missing = raw.is_none()
        || matches!(raw, Some(Value::String(s)) if s.is_empty() || (spec.secret && s.trim().is_empty()));
    if missing {
        if let Some(old) = current
            && editing
        {
            if spec.secret {
                return Some(old.clone());
            }
            if spec.required {
                diags.push(error(
                    "node_field_required",
                    path,
                    "err.node_field_required",
                    &[("field", spec.key.to_owned())],
                ));
            }
            return Some(old.clone());
        }
        if spec.required {
            diags.push(error(
                "node_field_required",
                path,
                "err.node_field_required",
                &[("field", spec.key.to_owned())],
            ));
        }
        return None;
    }
    let value = raw.unwrap();
    if spec.secret && matches!(value, Value::String(s) if s.trim() == MASK) {
        diags.push(error(
            "node_field_masked",
            path,
            "err.node_field_masked",
            &[("field", spec.key.to_owned())],
        ));
        return None;
    }
    match spec.input {
        "bool" => match value {
            Value::Bool(b) => Some(Value::Bool(*b)),
            _ => {
                diags.push(error(
                    "node_field_invalid",
                    path,
                    "err.node_field_bool",
                    &[("field", spec.key.to_owned())],
                ));
                None
            }
        },
        "port" | "number" => match value_to_u64(value) {
            Some(number) => {
                let min = spec.min.unwrap_or(0);
                let max = spec.max.unwrap_or(u64::MAX);
                if number < min || number > max {
                    let (code, key) = if spec.input == "port" {
                        ("node_port_invalid", "err.node_port_invalid")
                    } else {
                        ("node_field_invalid", "err.node_field_range")
                    };
                    diags.push(error(
                        code,
                        path,
                        key,
                        &[
                            ("field", spec.key.to_owned()),
                            ("min", min.to_string()),
                            ("max", max.to_string()),
                        ],
                    ));
                    None
                } else {
                    Some(Value::Number(number.into()))
                }
            }
            None => {
                diags.push(error(
                    "node_field_invalid",
                    path,
                    "err.node_field_number",
                    &[("field", spec.key.to_owned())],
                ));
                None
            }
        },
        "select" => match value.as_str() {
            Some(text) if spec.options.contains(&text) => Some(Value::String(text.to_owned())),
            _ => {
                diags.push(error(
                    "node_field_invalid",
                    path,
                    "err.node_field_option",
                    &[("field", spec.key.to_owned())],
                ));
                None
            }
        },
        _ => match value.as_str() {
            Some(text) => {
                let trimmed = if spec.secret {
                    text.to_owned()
                } else {
                    text.trim().to_owned()
                };
                if trimmed.is_empty() {
                    diags.push(error(
                        "node_field_required",
                        path,
                        "err.node_field_required",
                        &[("field", spec.key.to_owned())],
                    ));
                    return None;
                }
                if trimmed.chars().count() > MAX_NODE_TEXT_CHARS
                    || trimmed.chars().any(|c| c.is_control())
                {
                    diags.push(error(
                        "node_field_invalid",
                        path,
                        "err.node_field_text",
                        &[("field", spec.key.to_owned())],
                    ));
                    return None;
                }
                if spec.key == "server" && !valid_server(&trimmed) {
                    diags.push(error(
                        "node_server_invalid",
                        path,
                        "err.node_server_invalid",
                        &[],
                    ));
                    return None;
                }
                if spec.key == "uuid" && !valid_uuid(&trimmed) {
                    diags.push(error(
                        "node_field_invalid",
                        path,
                        "err.node_uuid_invalid",
                        &[],
                    ));
                    return None;
                }
                if spec.key == "ip" {
                    let ok = trimmed.parse::<std::net::IpAddr>().is_ok()
                        || trimmed.contains('/')
                            && trimmed
                                .split('/')
                                .next()
                                .is_some_and(|a| a.parse::<std::net::IpAddr>().is_ok());
                    if !ok {
                        diags.push(error(
                            "node_field_invalid",
                            path,
                            "err.node_field_invalid",
                            &[("field", spec.key.to_owned())],
                        ));
                        return None;
                    }
                }
                Some(Value::String(trimmed))
            }
            None => {
                diags.push(error(
                    "node_field_invalid",
                    path,
                    "err.node_field_string",
                    &[("field", spec.key.to_owned())],
                ));
                None
            }
        },
    }
}

fn cross_field_checks(kind: &str, wire: &Map<String, Value>, diags: &mut Vec<Diagnostic>) {
    if kind == "ssh" && !wire.contains_key("password") && !wire.contains_key("private-key") {
        diags.push(error(
            "node_field_required",
            "node.password",
            "err.node_ssh_auth",
            &[],
        ));
    }
}

fn dedupe(diags: &mut Vec<Diagnostic>) {
    let mut seen = BTreeSet::new();
    diags.retain(|d| seen.insert((d.code.clone(), d.path.clone(), d.message.clone())));
}

fn build_wire_from(
    kind: &str,
    raw: &Map<String, Value>,
    current: Option<&Map<String, Value>>,
    editing: bool,
    path: &str,
) -> Result<Map<String, Value>, Vec<Diagnostic>> {
    let Some(specs) = fields_for(kind) else {
        return Err(vec![error(
            "node_type_invalid",
            format!("{path}.type"),
            "err.node_type_invalid",
            &[],
        )]);
    };
    let mut diags = Vec::new();
    let mut wire = Map::new();
    for spec in &specs {
        let raw_value = raw.get(spec.key);
        let current_value = current.and_then(|c| c.get(spec.key));
        if let Some(value) = field_value(
            spec,
            raw_value,
            current_value,
            editing,
            &format!("{path}.{}", spec.key),
            &mut diags,
        ) {
            wire.insert(spec.key.to_owned(), value);
        }
    }
    cross_field_checks(kind, &wire, &mut diags);
    dedupe(&mut diags);
    if diags.is_empty() {
        Ok(wire)
    } else {
        Err(diags)
    }
}

fn node_name_and_kind<'a>(
    obj: &'a Map<String, Value>,
    diags: &mut Vec<Diagnostic>,
) -> Option<(&'a str, String)> {
    let kind = match obj.get("type").and_then(Value::as_str) {
        Some(kind) if NODE_KINDS.contains(&kind) => kind.to_owned(),
        _ => {
            diags.push(error(
                "node_type_invalid",
                "node.type",
                "err.node_type_invalid",
                &[],
            ));
            return None;
        }
    };
    let name = match obj.get("name").and_then(Value::as_str) {
        Some(name) => name,
        None => {
            diags.push(error(
                "node_name_invalid",
                "node.name",
                "err.node_name_invalid",
                &[("max", MAX_NODE_NAME_CHARS.to_string())],
            ));
            return None;
        }
    };
    Some((name, kind))
}

/// Validate a complete node object for adding as a local node. Unknown wire
/// fields are preserved verbatim and reported as non-blocking diagnostics.
pub fn validate_new_node_detailed(
    node: &Value,
    _profile: &Profile,
) -> Result<(String, String, Value, Vec<Diagnostic>), Vec<Diagnostic>> {
    let mut diags = Vec::new();
    let Some(obj) = node.as_object() else {
        return Err(vec![error(
            "payload_invalid",
            "node",
            "err.expected_object",
            &[],
        )]);
    };
    let Some((name, kind)) = node_name_and_kind(obj, &mut diags) else {
        return Err(diags);
    };
    let name = name.to_owned();
    if let Err(d) = check_node_name(&name, "node.name") {
        diags.push(d);
    }
    let allowed: BTreeSet<&str> = fields_for(&kind)
        .map(|f| f.into_iter().map(|s| s.key).collect())
        .unwrap_or_default();
    let mut warnings = Vec::new();
    let mut wire_fields = match build_wire_from(&kind, obj, None, false, "node") {
        Ok(w) => w,
        Err(mut e) => {
            diags.append(&mut e);
            Map::new()
        }
    };
    for (key, value) in obj {
        if key == "name" || key == "type" || allowed.contains(key.as_str()) {
            continue;
        }
        warnings.push(warning(
            "node_field_unknown",
            format!("node.{key}"),
            "err.node_field_unknown",
            &[("field", key.clone())],
        ));
        wire_fields.insert(key.clone(), value.clone());
    }
    dedupe(&mut diags);
    if !diags.is_empty() {
        return Err(diags);
    }
    let mut wire = Map::new();
    wire.insert("name".into(), Value::String(name.clone()));
    wire.insert("type".into(), Value::String(kind.clone()));
    for (k, v) in wire_fields {
        wire.insert(k, v);
    }
    Ok((name, kind, Value::Object(wire), warnings))
}

/// Merge a patch over an existing wire object and validate the result. Secret
/// fields left blank keep their current value. Protocol switches carry over
/// fields valid in the new protocol and report incompatible fields explicitly.
pub fn validate_patch_detailed(
    current: &Value,
    patch: &Value,
) -> Result<(Value, Vec<Diagnostic>), Vec<Diagnostic>> {
    let Some(cur) = current.as_object() else {
        return Err(vec![error("internal", "node", "err.internal", &[])]);
    };
    let Some(patch_obj) = patch.as_object() else {
        return Err(vec![error(
            "payload_invalid",
            "patch",
            "err.expected_object",
            &[],
        )]);
    };
    let old_kind = node_kind(current);
    let Some(old_specs) = fields_for(&old_kind) else {
        return Err(vec![error(
            "node_type_invalid",
            "node.type",
            "err.node_type_invalid",
            &[],
        )]);
    };
    let mut diags = Vec::new();
    let new_kind = match patch_obj.get("type") {
        Some(Value::String(t)) if NODE_KINDS.contains(&t.as_str()) => t.clone(),
        Some(Value::String(_)) => {
            return Err(vec![error(
                "node_type_invalid",
                "patch.type",
                "err.node_type_invalid",
                &[],
            )]);
        }
        Some(_) => {
            return Err(vec![error(
                "payload_invalid",
                "patch.type",
                "err.node_type_invalid",
                &[],
            )]);
        }
        None => old_kind.clone(),
    };
    let Some(specs) = fields_for(&new_kind) else {
        return Err(vec![error(
            "node_type_invalid",
            "node.type",
            "err.node_type_invalid",
            &[],
        )]);
    };
    let name = match patch_obj.get("name") {
        Some(Value::String(n)) => {
            if let Err(d) = check_node_name(n, "patch.name") {
                diags.push(d);
            }
            n.clone()
        }
        Some(_) => {
            diags.push(error(
                "node_name_invalid",
                "patch.name",
                "err.node_name_invalid",
                &[("max", MAX_NODE_NAME_CHARS.to_string())],
            ));
            cur.get("name")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned()
        }
        None => cur
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
    };
    let allowed: BTreeSet<&str> = specs.iter().map(|s| s.key).collect();
    let old_allowed: BTreeSet<&str> = old_specs.iter().map(|s| s.key).collect();
    let switching = new_kind != old_kind;
    let mut warnings: Vec<Diagnostic> = Vec::new();
    let mut unknown_patch: Vec<(String, Value)> = Vec::new();
    let mut incompatible_patch: Vec<(String, Value)> = Vec::new();
    for (key, value) in patch_obj {
        if key == "name" || key == "type" || allowed.contains(key.as_str()) {
            continue;
        }
        if switching {
            incompatible_patch.push((key.clone(), value.clone()));
        } else {
            unknown_patch.push((key.clone(), value.clone()));
        }
    }
    for (key, _) in &incompatible_patch {
        diags.push(error(
            "node_field_incompatible",
            format!("patch.{key}"),
            "err.node_field_incompatible",
            &[
                ("field", key.clone()),
                ("from", old_kind.clone()),
                ("to", new_kind.clone()),
            ],
        ));
    }
    for (key, _) in &unknown_patch {
        warnings.push(warning(
            "node_field_unknown",
            format!("patch.{key}"),
            "err.node_field_unknown",
            &[("field", key.clone())],
        ));
    }
    let mut merged_raw = Map::new();
    if switching {
        for (key, value) in cur {
            if key == "name" || key == "type" {
                continue;
            }
            if old_allowed.contains(key.as_str()) && allowed.contains(key.as_str()) {
                merged_raw.insert(key.clone(), value.clone());
            } else {
                warnings.push(warning(
                    "node_field_incompatible",
                    format!("node.{key}"),
                    "err.node_field_dropped",
                    &[("field", key.clone()), ("to", new_kind.clone())],
                ));
            }
        }
    } else {
        for (key, value) in cur {
            if key != "name" && key != "type" {
                merged_raw.insert(key.clone(), value.clone());
            }
        }
    }
    for (key, value) in patch_obj {
        if key != "name" && key != "type" && allowed.contains(key.as_str()) {
            merged_raw.insert(key.clone(), value.clone());
        }
    }
    let wire_fields = match build_wire_from(
        &new_kind,
        &merged_raw,
        if switching { None } else { Some(cur) },
        true,
        "patch",
    ) {
        Ok(w) => w,
        Err(mut e) => {
            diags.append(&mut e);
            Map::new()
        }
    };
    dedupe(&mut diags);
    if !diags.is_empty() {
        return Err(diags);
    }
    let mut wire = Map::new();
    wire.insert("name".into(), Value::String(name));
    wire.insert("type".into(), Value::String(new_kind));
    for (k, v) in wire_fields {
        wire.insert(k, v);
    }
    if !switching {
        for (key, value) in cur {
            if key != "name"
                && key != "type"
                && !allowed.contains(key.as_str())
                && !wire.contains_key(key)
            {
                wire.insert(key.clone(), value.clone());
            }
        }
        for (key, value) in unknown_patch {
            wire.insert(key, value);
        }
    }
    Ok((Value::Object(wire), warnings))
}

#[cfg(test)]
fn sensitive_key(key: &str) -> bool {
    let lower = key.to_ascii_lowercase();
    let short = lower.as_str();
    short == "key"
        || short == "auth"
        || short == "psk"
        || short == "uuid"
        || short == "authorization"
        || lower.contains("password")
        || lower.contains("passwd")
        || lower.contains("secret")
        || lower.contains("token")
        || lower.contains("private")
        || lower.contains("psk")
        || lower.contains("auth-str")
        || lower.contains("auth_str")
        || lower.contains("short-id")
        || lower == "uuid"
}

/// Recursively mask secret-bearing fields before data is placed in snapshots
/// or previews.
#[cfg(test)]
pub fn mask_value(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut out = Map::new();
            for (k, v) in map {
                if sensitive_key(k) && !v.is_null() {
                    out.insert(k.clone(), Value::String(MASK.to_owned()));
                } else {
                    out.insert(k.clone(), mask_value(v));
                }
            }
            Value::Object(out)
        }
        Value::Array(items) => Value::Array(items.iter().map(mask_value).collect()),
        Value::String(_) | Value::Number(_) | Value::Bool(_) | Value::Null => value.clone(),
    }
}

/// Masked, UI-safe view of a wire object.
#[cfg(test)]
pub fn masked_object(value: &Value) -> Value {
    mask_value(value)
}

fn new_local_id(name: &str, existing: &BTreeMap<String, NodeRecord>) -> String {
    for counter in 0u32.. {
        let digest = sha256_hex(format!("local\u{0}{name}\u{0}{counter}").as_bytes());
        let id = format!("local:{}", &digest[..16]);
        if !existing.contains_key(&id) {
            return id;
        }
    }
    unreachable!()
}

fn payload_string(
    payload: &Value,
    key: &str,
    path: &str,
    diags: &mut Vec<Diagnostic>,
) -> Option<String> {
    match payload.get(key).and_then(Value::as_str) {
        Some(s) if !s.trim().is_empty() => Some(s.to_owned()),
        _ => {
            diags.push(error(
                "payload_invalid",
                path,
                "err.candidate_field_missing",
                &[("field", key.to_owned())],
            ));
            None
        }
    }
}

/// Add a local node while returning non-blocking diagnostics such as preserved
/// unknown protocol fields.
pub fn add_local_with_warnings(
    profile: &mut Profile,
    payload: &Value,
) -> Result<(String, Vec<Diagnostic>), Vec<Diagnostic>> {
    if profile.local.added.len() >= MAX_LOCAL_NODES {
        return Err(vec![error(
            "local_limit",
            "local",
            "err.local_limit",
            &[("max", MAX_LOCAL_NODES.to_string())],
        )]);
    }
    let Some(node) = payload.get("node") else {
        return Err(vec![error(
            "payload_invalid",
            "payload.node",
            "err.candidate_field_missing",
            &[("field", "node".into())],
        )]);
    };
    let (name, kind, wire, warnings) = validate_new_node_detailed(node, profile)?;
    if let Some(diag) = name_conflict(profile, &name, None) {
        return Err(vec![diag]);
    }
    let id = new_local_id(&name, &profile.nodes);
    let region = node_region(&name, Some(kind.as_str())).unwrap_or_default();
    let record = NodeRecord {
        node_id: id.clone(),
        name: name.clone(),
        kind,
        provider: None,
        source_id: None,
        fp: fingerprint(&None, &wire),
        origin: NodeOrigin::Local,
        region,
        object: wire.clone(),
        baseline: None,
        present: true,
        deleted: false,
        disabled: false,
    };
    profile.local.added.insert(id.clone(), wire);
    profile.local.added_order.push(id.clone());
    profile.nodes.insert(id.clone(), record);
    profile.node_order.push(id.clone());
    Ok((id, warnings))
}

/// Duplicate a node (local or subscription) as a fresh local node under a new
/// name and id. When the caller omits `name`, a free "(copy)" suffix is chosen;
/// an explicit name that already exists is rejected instead of silently renamed.
pub fn duplicate_local_node(
    profile: &mut Profile,
    payload: &Value,
) -> Result<(String, Vec<Diagnostic>), Vec<Diagnostic>> {
    if profile.local.added.len() >= MAX_LOCAL_NODES {
        return Err(vec![error(
            "local_limit",
            "local",
            "err.local_limit",
            &[("max", MAX_LOCAL_NODES.to_string())],
        )]);
    }
    let Some(node_id) = payload
        .get("node_id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return Err(vec![error(
            "payload_invalid",
            "node_id",
            "err.candidate_field_missing",
            &[("field", "node_id".into())],
        )]);
    };
    let Some(record) = profile.nodes.get(node_id) else {
        return Err(node_not_found(node_id));
    };
    if record.deleted {
        return Err(vec![error(
            "node_deleted",
            "node_id",
            "err.node_deleted",
            &[("name", record.name.clone())],
        )]);
    }
    let mut node = profile
        .local
        .added
        .get(node_id)
        .cloned()
        .unwrap_or_else(|| record.object.clone());
    let explicit = payload
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let name = explicit.unwrap_or_else(|| next_copy_name(profile, &record.name));
    if let Some(obj) = node.as_object_mut() {
        obj.insert("name".into(), Value::String(name));
    }
    let (name, kind, wire, warnings) = validate_new_node_detailed(&node, profile)?;
    if let Some(diag) = name_conflict(profile, &name, None) {
        return Err(vec![diag]);
    }
    let id = new_local_id(&name, &profile.nodes);
    let region = node_region(&name, Some(kind.as_str())).unwrap_or_default();
    let record = NodeRecord {
        node_id: id.clone(),
        name,
        kind,
        provider: None,
        source_id: None,
        fp: fingerprint(&None, &wire),
        origin: NodeOrigin::Local,
        region,
        object: wire.clone(),
        baseline: None,
        present: true,
        deleted: false,
        disabled: false,
    };
    profile.local.added.insert(id.clone(), wire);
    profile.local.added_order.push(id.clone());
    profile.nodes.insert(id.clone(), record);
    profile.node_order.push(id.clone());
    Ok((id, warnings))
}

fn next_copy_name(profile: &Profile, base: &str) -> String {
    for n in 1u32.. {
        let suffix = if n == 1 {
            " (copy)".to_owned()
        } else {
            format!(" (copy {n})")
        };
        let budget = MAX_NODE_NAME_CHARS.saturating_sub(suffix.chars().count());
        let stem: String = base.chars().take(budget).collect();
        let candidate = format!("{}{}", stem.trim_end(), suffix);
        if name_conflict(profile, &candidate, None).is_none() {
            return candidate;
        }
    }
    unreachable!()
}

fn node_not_found(node_id: &str) -> Vec<Diagnostic> {
    vec![error(
        "node_not_found",
        "node_id",
        "err.node_not_found",
        &[("name", node_id.to_owned())],
    )]
}

/// Apply an edit patch and return non-blocking diagnostics (for example a
/// field dropped because the node switched protocols).
pub fn edit_node_with_warnings(
    profile: &mut Profile,
    payload: &Value,
) -> Result<Vec<Diagnostic>, Vec<Diagnostic>> {
    let mut diags = Vec::new();
    let Some(node_id) = payload_string(payload, "node_id", "payload.node_id", &mut diags) else {
        return Err(diags);
    };
    let Some(patch) = payload.get("patch") else {
        return Err(vec![error(
            "payload_invalid",
            "payload.patch",
            "err.candidate_field_missing",
            &[("field", "patch".into())],
        )]);
    };
    let Some(record) = profile.nodes.get(&node_id).cloned() else {
        return Err(node_not_found(&node_id));
    };
    if record.deleted {
        return Err(vec![error(
            "node_deleted",
            "node_id",
            "err.node_deleted",
            &[("name", record.name.clone())],
        )]);
    }
    let (new_wire, warnings) = validate_patch_detailed(&record.object, patch)?;
    let new_name = node_name(&new_wire);
    if let Some(diag) = name_conflict(profile, &new_name, Some(&node_id)) {
        return Err(vec![diag]);
    }
    if new_wire == record.object && warnings.is_empty() {
        return Err(vec![error(
            "node_edit_noop",
            "patch",
            "err.node_edit_noop",
            &[],
        )]);
    }
    let new_kind = node_kind(&new_wire);
    let region = if new_name != record.name {
        node_region(&new_name, Some(new_kind.as_str())).unwrap_or_default()
    } else {
        record.region.clone()
    };
    let fp = record
        .baseline
        .as_ref()
        .map(|b| fingerprint(&record.provider, b))
        .unwrap_or_else(|| fingerprint(&None, &new_wire));
    let Some(rec_mut) = profile.nodes.get_mut(&node_id) else {
        return Err(node_not_found(&node_id));
    };
    rec_mut.name = new_name;
    rec_mut.kind = new_kind;
    rec_mut.region = region;
    rec_mut.object = new_wire.clone();
    rec_mut.fp = fp;
    match rec_mut.origin {
        NodeOrigin::Local => {
            profile.local.added.insert(node_id, new_wire);
        }
        NodeOrigin::Subscription => {
            profile.local.edits.insert(node_id, new_wire);
        }
    }
    Ok(warnings)
}

/// Groups whose hand-picked sources explicitly list this node.
pub fn groups_referencing_node(profile: &Profile, node_id: &str) -> Vec<String> {
    let needle = format!("n:{node_id}");
    let mut out = Vec::new();
    for name in &profile.group_order {
        if let Some(def) = profile.groups.get(name) {
            let hit = def.sources.iter().any(|s| match s {
                MemberSource::Hand { members } => members.iter().any(|m| m.trim() == needle),
                _ => false,
            });
            if hit {
                out.push(name.clone());
            }
        }
    }
    out
}

/// Includes the original subscription rules as well as editor-owned rules.
pub fn rules_referencing_node(profile: &Profile, node_id: &str) -> usize {
    super::source_refs::counts(profile)
        .get(node_id)
        .copied()
        .unwrap_or_default()
}

pub fn rules_referencing_group(profile: &Profile, name: &str) -> usize {
    let needle = format!("g:{name}");
    profile
        .local_rules
        .iter()
        .filter(|rule| rule.target == needle)
        .count()
}

/// Rewrite canonical rule targets as part of an atomic node/group rename or
/// deletion. Returns the number of rewritten targets.
pub fn rewrite_rule_target(profile: &mut Profile, from: &str, to: &str) -> usize {
    let mut rewritten = 0usize;
    for rule in &mut profile.local_rules {
        if rule.target == from {
            rule.target = to.to_owned();
            rewritten += 1;
        }
    }
    rewritten
}

fn reference_summary(groups: &[String], rules: usize) -> String {
    let mut out = groups.join(", ");
    if rules > 0 {
        if !out.is_empty() {
            out.push_str(", ");
        }
        out.push_str(&format!("rules:{rules}"));
    }
    out
}

fn payload_optional_string(
    payload: &Value,
    key: &str,
    path: &str,
) -> Result<Option<String>, Vec<Diagnostic>> {
    match payload.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) if s.trim().is_empty() => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.trim().to_owned())),
        Some(_) => Err(vec![error(
            "payload_invalid",
            path,
            "err.expected_string",
            &[],
        )]),
    }
}

fn validate_replacement(
    profile: &Profile,
    old_id: &str,
    replacement: &str,
) -> Result<(), Vec<Diagnostic>> {
    if replacement == old_id {
        return Err(vec![error(
            "node_replacement_invalid",
            "payload.replacement_node_id",
            "err.node_replacement_invalid",
            &[],
        )]);
    }
    match profile.nodes.get(replacement) {
        Some(r) if r.active() => Ok(()),
        _ => Err(vec![error(
            "node_replacement_invalid",
            "payload.replacement_node_id",
            "err.node_replacement_invalid",
            &[],
        )]),
    }
}

/// Rewrite every explicit hand-picked group reference from one node to another.
fn rewrite_group_references(profile: &mut Profile, old_id: &str, new_id: &str) -> usize {
    let from = format!("n:{old_id}");
    let to = format!("n:{new_id}");
    let mut rewritten = 0usize;
    for name in &profile.group_order {
        if let Some(def) = profile.groups.get_mut(name) {
            for source in &mut def.sources {
                if let MemberSource::Hand { members } = source {
                    for member in members.iter_mut() {
                        if member.trim() == from {
                            *member = to.clone();
                            rewritten += 1;
                        }
                    }
                }
            }
        }
    }
    rewritten
}

/// Delete a node. If hand-picked groups still list it, the caller must pass an
/// active replacement node; every such reference is rewritten atomically first
/// so groups never point at a deleted id.
///
/// Returns the number of rewritten explicit group references.
pub fn delete_node_with_replacement(
    profile: &mut Profile,
    node_id: &str,
    replacement: Option<&str>,
) -> Result<usize, Vec<Diagnostic>> {
    let Some(record) = profile.nodes.get(node_id).cloned() else {
        return Err(node_not_found(node_id));
    };
    if record.deleted {
        return Err(vec![error(
            "node_already_deleted",
            "node_id",
            "err.node_already_deleted",
            &[("name", record.name.clone())],
        )]);
    }
    let refs = groups_referencing_node(profile, node_id);
    let rule_refs = rules_referencing_node(profile, node_id);
    let mut rewritten = 0usize;
    if !refs.is_empty() || rule_refs > 0 {
        let Some(rep) = replacement else {
            return Err(vec![error(
                "node_reference_exists",
                "groups",
                "err.node_reference_exists",
                &[
                    ("name", record.name.clone()),
                    ("groups", reference_summary(&refs, rule_refs)),
                ],
            )]);
        };
        validate_replacement(profile, node_id, rep)?;
        rewritten = rewrite_group_references(profile, node_id, rep);
        rewrite_rule_target(profile, &format!("n:{node_id}"), &format!("n:{rep}"));
        rewritten += rule_refs;
    } else if let Some(rep) = replacement {
        validate_replacement(profile, node_id, rep)?;
    }
    if let Some(rep) = replacement {
        super::source_refs::redirect(profile, std::iter::once(node_id), rep);
    }
    match record.origin {
        NodeOrigin::Local => {
            profile.local.added.remove(node_id);
            profile.local.added_order.retain(|id| id != node_id);
            profile.local.edits.remove(node_id);
            profile.local.disabled.remove(node_id);
            profile.local.deleted.remove(node_id);
            profile.local.source_replacements.remove(node_id);
            profile.nodes.remove(node_id);
            profile.node_order.retain(|id| id != node_id);
        }
        NodeOrigin::Subscription => {
            profile.local.deleted.insert(node_id.to_owned());
            if let Some(rec) = profile.nodes.get_mut(node_id) {
                rec.deleted = true;
            }
        }
    }
    Ok(rewritten)
}

fn restore_node(
    profile: &mut Profile,
    node_id: &str,
    record: &NodeRecord,
) -> Result<(), Vec<Diagnostic>> {
    if !record.deleted {
        return Err(vec![error(
            "node_not_deleted",
            "node_id",
            "err.node_not_deleted",
            &[("name", record.name.clone())],
        )]);
    }
    if record.origin != NodeOrigin::Subscription || !record.present {
        return Err(vec![error(
            "node_state_invalid",
            "node_id",
            "err.node_deleted",
            &[("name", record.name.clone())],
        )]);
    }
    let refs = groups_referencing_node(profile, node_id);
    let rule_refs = rules_referencing_node(profile, node_id);
    if !refs.is_empty() || rule_refs > 0 {
        return Err(vec![error(
            "node_reference_exists",
            "groups",
            "err.node_reference_exists",
            &[
                ("name", record.name.clone()),
                ("groups", reference_summary(&refs, rule_refs)),
            ],
        )]);
    }
    profile.local.deleted.remove(node_id);
    profile.local.source_replacements.remove(node_id);
    if let Some(rec) = profile.nodes.get_mut(node_id) {
        rec.deleted = false;
    }
    Ok(())
}

pub fn transition_node(profile: &mut Profile, payload: &Value) -> Result<(), Vec<Diagnostic>> {
    let mut diags = Vec::new();
    let Some(node_id) = payload_string(payload, "node_id", "payload.node_id", &mut diags) else {
        return Err(diags);
    };
    let Some(action) = payload.get("transition").and_then(Value::as_str) else {
        return Err(vec![error(
            "payload_invalid",
            "payload.transition",
            "err.candidate_field_missing",
            &[("field", "transition".into())],
        )]);
    };
    let Some(record) = profile.nodes.get(&node_id).cloned() else {
        return Err(node_not_found(&node_id));
    };
    match action {
        "disable" => {
            if record.deleted {
                return Err(vec![error(
                    "node_deleted",
                    "node_id",
                    "err.node_deleted",
                    &[("name", record.name.clone())],
                )]);
            }
            if record.disabled {
                return Err(vec![error(
                    "node_state_invalid",
                    "node_id",
                    "err.node_state_invalid",
                    &[],
                )]);
            }
            profile.local.disabled.insert(node_id.clone());
            if let Some(rec) = profile.nodes.get_mut(&node_id) {
                rec.disabled = true;
            }
        }
        "enable" => {
            if record.deleted {
                return Err(vec![error(
                    "node_deleted",
                    "node_id",
                    "err.node_deleted",
                    &[("name", record.name.clone())],
                )]);
            }
            if !record.disabled {
                return Err(vec![error(
                    "node_state_invalid",
                    "node_id",
                    "err.node_state_invalid",
                    &[],
                )]);
            }
            profile.local.disabled.remove(&node_id);
            if let Some(rec) = profile.nodes.get_mut(&node_id) {
                rec.disabled = false;
            }
        }
        "restore" => restore_node(profile, &node_id, &record)?,
        "delete" => {
            let replacement = payload_optional_string(
                payload,
                "replacement_node_id",
                "payload.replacement_node_id",
            )?;
            delete_node_with_replacement(profile, &node_id, replacement.as_deref())?;
        }
        "reset" => {
            if record.origin != NodeOrigin::Subscription {
                return Err(vec![error(
                    "node_not_local",
                    "node_id",
                    "err.node_not_subscription",
                    &[("name", record.name.clone())],
                )]);
            }
            let baseline = record
                .baseline
                .clone()
                .unwrap_or_else(|| record.object.clone());
            profile.local.edits.remove(&node_id);
            profile.local.disabled.remove(&node_id);
            profile.local.deleted.remove(&node_id);
            profile.local.source_replacements.remove(&node_id);
            let name = node_name(&baseline);
            let kind = node_kind(&baseline);
            let fp = fingerprint(&record.provider, &baseline);
            let region = node_region(&name, Some(kind.as_str())).unwrap_or_default();
            if let Some(diag) = name_conflict(profile, &name, Some(&node_id)) {
                return Err(vec![diag]);
            }
            if let Some(rec) = profile.nodes.get_mut(&node_id) {
                rec.object = baseline;
                rec.name = name;
                rec.kind = kind;
                rec.fp = fp;
                rec.region = region;
                rec.disabled = false;
                rec.deleted = false;
            }
        }
        _ => {
            return Err(vec![error(
                "payload_invalid",
                "payload.transition",
                "err.node_transition_unknown",
                &[],
            )]);
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Local routing rules
// ---------------------------------------------------------------------------

pub const RULE_KINDS: [&str; 12] = [
    "DOMAIN",
    "DOMAIN-SUFFIX",
    "DOMAIN-KEYWORD",
    "IP-CIDR",
    "IP-CIDR6",
    "GEOIP",
    "RULE-SET",
    "PROCESS-NAME",
    "DST-PORT",
    "SRC-PORT",
    "MATCH",
    "AND",
];

fn target_token(profile: &Profile, raw: &str) -> Option<String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    if let Some((kind, key)) = super::group::split_ref(raw) {
        return match kind {
            "node" => profile
                .nodes
                .get(key)
                .filter(|r| r.active())
                .map(|r| format!("n:{}", r.node_id)),
            "group" => {
                let exists = profile.groups.contains_key(key)
                    || super::group::unmanaged_groups(profile)
                        .iter()
                        .any(|(n, _)| n == key)
                    || key == "GLOBAL";
                exists.then(|| format!("g:{key}"))
            }
            "builtin" => {
                (BUILTIN_MEMBERS.contains(&key) || key == "GLOBAL").then(|| format!("b:{key}"))
            }
            _ => None,
        };
    }
    if BUILTIN_MEMBERS.contains(&raw) || raw == "GLOBAL" {
        return Some(format!("b:{raw}"));
    }
    if profile.groups.contains_key(raw)
        || raw == "GLOBAL"
        || super::group::unmanaged_groups(profile)
            .iter()
            .any(|(n, _)| n == raw)
    {
        return Some(format!("g:{raw}"));
    }
    let matches: Vec<&NodeRecord> = profile.nodes.values().filter(|r| r.name == raw).collect();
    if matches.len() == 1 && matches[0].active() {
        return Some(format!("n:{}", matches[0].node_id));
    }
    None
}

/// Resolve a canonical rule target to the wire display name.
pub fn rule_target_name(profile: &Profile, target: &str) -> Option<String> {
    let (kind, key) = super::group::split_ref(target)?;
    match kind {
        "node" => profile
            .nodes
            .get(key)
            .filter(|r| r.active())
            .map(|r| r.name.clone()),
        "group" => {
            let exists = profile.groups.contains_key(key)
                || super::group::unmanaged_groups(profile)
                    .iter()
                    .any(|(n, _)| n == key)
                || key == "GLOBAL";
            exists.then(|| key.to_owned())
        }
        "builtin" => (BUILTIN_MEMBERS.contains(&key) || key == "GLOBAL").then(|| key.to_owned()),
        _ => None,
    }
}

/// Wire rule line for the composed config. Returns localized diagnostics when
/// a previously saved target disappeared.
pub fn compose_rule(profile: &Profile, rule: &LocalRule) -> Result<String, Vec<Diagnostic>> {
    let target = rule_target_name(profile, &rule.target).ok_or_else(|| {
        vec![error(
            "rule_invalid_target",
            "local_rules.target",
            "err.rule_invalid_target",
            &[("target", rule.target.clone())],
        )]
    })?;
    if rule.kind == "MATCH" {
        Ok(format!("MATCH,{target}"))
    } else {
        Ok(format!("{},{},{}", rule.kind, rule.value, target))
    }
}

fn validate_rule_value(kind: &str, value: &str) -> Option<Diagnostic> {
    if kind == "MATCH" {
        return if value.is_empty() {
            None
        } else {
            Some(error(
                "rule_invalid_value",
                "local_rules.value",
                "err.rule_value_match_empty",
                &[],
            ))
        };
    }
    if value.is_empty() {
        return Some(error(
            "rule_invalid_value",
            "local_rules.value",
            "err.rule_invalid_value",
            &[],
        ));
    }
    if value.chars().count() > MAX_RULE_VALUE_CHARS {
        return Some(error(
            "rule_invalid_value",
            "local_rules.value",
            "err.rule_value_too_long",
            &[("max", MAX_RULE_VALUE_CHARS.to_string())],
        ));
    }
    if value
        .chars()
        .any(|c| c.is_control() || c == ',' || c.is_whitespace())
        && !matches!(kind, "AND")
    {
        return Some(error(
            "rule_invalid_value",
            "local_rules.value",
            "err.rule_invalid_value",
            &[],
        ));
    }
    match kind {
        "IP-CIDR" => {
            let ok = value.split_once('/').is_some_and(|(ip, bits)| {
                ip.parse::<std::net::Ipv4Addr>().is_ok()
                    && bits.parse::<u8>().is_ok_and(|b| b <= 32)
            });
            if !ok {
                Some(error(
                    "rule_invalid_value",
                    "local_rules.value",
                    "err.rule_invalid_value",
                    &[],
                ))
            } else {
                None
            }
        }
        "IP-CIDR6" => {
            let ok = value.split_once('/').is_some_and(|(ip, bits)| {
                ip.parse::<std::net::Ipv6Addr>().is_ok()
                    && bits.parse::<u8>().is_ok_and(|b| b <= 128)
            });
            if !ok {
                Some(error(
                    "rule_invalid_value",
                    "local_rules.value",
                    "err.rule_invalid_value",
                    &[],
                ))
            } else {
                None
            }
        }
        "GEOIP" => {
            let ok = !value.is_empty()
                && value
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
            if !ok {
                Some(error(
                    "rule_invalid_value",
                    "local_rules.value",
                    "err.rule_invalid_value",
                    &[],
                ))
            } else {
                None
            }
        }
        "RULE-SET" => {
            let ok = !value.is_empty()
                && value
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
            if !ok {
                Some(error(
                    "rule_invalid_value",
                    "local_rules.value",
                    "err.rule_invalid_value",
                    &[],
                ))
            } else {
                None
            }
        }
        "DST-PORT" | "SRC-PORT" => {
            let ok = value.split('/').all(|p| p.parse::<u16>().is_ok());
            if !ok {
                Some(error(
                    "rule_invalid_value",
                    "local_rules.value",
                    "err.rule_invalid_value",
                    &[],
                ))
            } else {
                None
            }
        }
        _ => None,
    }
}

/// Validate and canonicalize rules for save; returns the new persisted list.
pub fn normalize_rules(profile: &Profile, raw: &Value) -> Result<Vec<LocalRule>, Vec<Diagnostic>> {
    let Some(items) = raw.as_array() else {
        return Err(vec![error(
            "payload_invalid",
            "rules",
            "err.expected_list",
            &[],
        )]);
    };
    if items.len() > MAX_RULES {
        return Err(vec![error(
            "rule_limit",
            "rules",
            "err.rule_limit",
            &[("max", MAX_RULES.to_string())],
        )]);
    }
    let mut out = Vec::new();
    let mut diags = Vec::new();
    for (i, item) in items.iter().enumerate() {
        let path = format!("rules[{i}]");
        let Some(obj) = item.as_object() else {
            diags.push(error(
                "rule_invalid_type",
                &path,
                "err.rule_invalid_type",
                &[],
            ));
            continue;
        };
        let kind = match obj.get("kind").and_then(Value::as_str) {
            Some(k) => k.trim().to_ascii_uppercase(),
            None => String::new(),
        };
        if !RULE_KINDS.contains(&kind.as_str()) || (kind == "MATCH" && i + 1 != items.len()) {
            diags.push(error(
                "rule_invalid_type",
                format!("{path}.kind"),
                "err.rule_invalid_type",
                &[],
            ));
            continue;
        }
        let value = match obj.get("value") {
            Some(Value::String(s)) => s.trim().to_owned(),
            Some(Value::Null) | None => String::new(),
            Some(_) => {
                diags.push(error(
                    "rule_invalid_value",
                    format!("{path}.value"),
                    "err.rule_invalid_value",
                    &[],
                ));
                continue;
            }
        };
        if let Some(d) = validate_rule_value(&kind, &value) {
            diags.push(Diagnostic {
                path: format!("{path}.value"),
                message: d.message,
                ..d
            });
            continue;
        }
        let raw_target = obj
            .get("target")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        if raw_target.is_empty() {
            diags.push(error(
                "rule_invalid_target",
                format!("{path}.target"),
                "err.rule_invalid_target",
                &[("target", String::new())],
            ));
            continue;
        }
        match target_token(profile, raw_target) {
            Some(target) => out.push(LocalRule {
                kind,
                value,
                target,
            }),
            None => diags.push(error(
                "rule_invalid_target",
                format!("{path}.target"),
                "err.rule_invalid_target",
                &[("target", raw_target.to_owned())],
            )),
        }
    }
    if diags.is_empty() {
        Ok(out)
    } else {
        Err(diags)
    }
}

pub fn save_rules(profile: &mut Profile, payload: &Value) -> Result<(), Vec<Diagnostic>> {
    let raw = payload.get("rules").unwrap_or(&Value::Null);
    // Validate against the profile before mutating so errors leave it untouched.
    let rules = normalize_rules(profile, raw)?;
    profile.local_rules = rules;
    Ok(())
}

// ---------------------------------------------------------------------------
// Bulk operations
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Default, Serialize)]
pub struct BulkReport {
    pub matched: usize,
    pub changed: usize,
    pub node_ids: Vec<String>,
    #[serde(default)]
    pub references_rewritten: usize,
}

fn filter_match(
    profile: &Profile,
    filter: &Value,
    record: &NodeRecord,
) -> Result<bool, Vec<Diagnostic>> {
    let Some(obj) = filter.as_object() else {
        return Err(vec![error(
            "bulk_filter_invalid",
            "filter",
            "err.expected_object",
            &[],
        )]);
    };
    let kind = obj.get("kind").and_then(Value::as_str).unwrap_or("all");
    match kind {
        "all" => Ok(true),
        "region" => {
            let code = obj
                .get("value")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            if !is_known_region_code(code) {
                return Err(vec![error(
                    "bulk_filter_invalid",
                    "filter.value",
                    "err.region_unknown",
                    &[("code", code.to_owned())],
                )]);
            }
            Ok(record.region == code)
        }
        "keyword" => {
            let kw = obj
                .get("value")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_lowercase();
            if kw.is_empty() || kw.chars().count() > MAX_FILTER_CHARS {
                return Err(vec![error(
                    "bulk_filter_invalid",
                    "filter.value",
                    "err.keyword_invalid",
                    &[],
                )]);
            }
            Ok(record.name.to_lowercase().contains(&kw))
        }
        "regex" => {
            let pattern = obj.get("value").and_then(Value::as_str).unwrap_or("");
            let re = Regex::compile(pattern).map_err(|e| {
                vec![error(
                    e.code,
                    "filter.value",
                    &format!("err.{}", e.code),
                    &[
                        ("pos", e.position.to_string()),
                        ("max", super::regexlite::MAX_PATTERN_CHARS.to_string()),
                    ],
                )]
            })?;
            Ok(re.is_match(&record.name))
        }
        "provider" => {
            let name = obj
                .get("value")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            if name.is_empty() {
                return Err(vec![error(
                    "bulk_filter_invalid",
                    "filter.value",
                    "err.candidate_field_missing",
                    &[("field", "value".into())],
                )]);
            }
            let _ = profile;
            Ok(record.provider.as_deref() == Some(name))
        }
        "node_ids" => {
            let ids: Vec<&str> = obj
                .get("value")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(Value::as_str).collect())
                .unwrap_or_default();
            Ok(ids.contains(&record.node_id.as_str()))
        }
        _ => Err(vec![error(
            "bulk_filter_invalid",
            "filter.kind",
            "err.bulk_filter_kind",
            &[],
        )]),
    }
}

fn new_name_for(op_kind: &str, op: &Value, old: &str) -> Result<Option<String>, Vec<Diagnostic>> {
    match op_kind {
        "rename_literal" => {
            let find = op.get("find").and_then(Value::as_str).unwrap_or("");
            let replace = op.get("replace").and_then(Value::as_str).unwrap_or("");
            if find.is_empty() || find.chars().count() > MAX_NODE_NAME_CHARS {
                return Err(vec![error(
                    "bulk_filter_invalid",
                    "op.find",
                    "err.bulk_find_invalid",
                    &[],
                )]);
            }
            if replace.chars().count() > MAX_NODE_NAME_CHARS {
                return Err(vec![error(
                    "bulk_filter_invalid",
                    "op.replace",
                    "err.bulk_replace_too_long",
                    &[("max", MAX_NODE_NAME_CHARS.to_string())],
                )]);
            }
            let next = old.replace(find, replace);
            Ok((next != old).then_some(next))
        }
        "prefix" | "suffix" => {
            let value = op.get("value").and_then(Value::as_str).unwrap_or("");
            if value.is_empty() || value.chars().count() > MAX_NODE_NAME_CHARS {
                return Err(vec![error(
                    "bulk_filter_invalid",
                    "op.value",
                    "err.bulk_affix_invalid",
                    &[],
                )]);
            }
            let next = if op_kind == "prefix" {
                format!("{value}{old}")
            } else {
                format!("{old}{value}")
            };
            Ok(Some(next))
        }
        _ => Ok(None),
    }
}

/// Apply a bulk filter operation to the candidate profile. Errors carry
/// localized diagnostics; callers discard the candidate on error.
pub fn bulk_apply(profile: &mut Profile, payload: &Value) -> Result<BulkReport, Vec<Diagnostic>> {
    let Some(filter) = payload.get("filter") else {
        return Err(vec![error(
            "payload_invalid",
            "payload.filter",
            "err.candidate_field_missing",
            &[("field", "filter".into())],
        )]);
    };
    let Some(op) = payload.get("op").and_then(Value::as_object) else {
        return Err(vec![error(
            "payload_invalid",
            "payload.op",
            "err.candidate_field_missing",
            &[("field", "op".into())],
        )]);
    };
    let op_kind = op.get("kind").and_then(Value::as_str).unwrap_or("");
    let op_value = Value::Object(op.clone());
    let restore_mode = op_kind == "restore";
    let mut matched: Vec<NodeRecord> = Vec::new();
    for record in profile.nodes.values() {
        if restore_mode {
            if !record.deleted {
                continue;
            }
        } else if !record.present || record.deleted {
            continue;
        }
        if filter_match(profile, filter, record)? {
            matched.push(record.clone());
        }
    }
    if matched.is_empty() {
        return Err(vec![error("bulk_empty", "filter", "err.bulk_empty", &[])]);
    }
    let matched_count = matched.len();
    let mut report = BulkReport {
        matched: matched_count,
        changed: 0,
        node_ids: Vec::new(),
        references_rewritten: 0,
    };
    match op_kind {
        "rename_literal" | "prefix" | "suffix" => {
            let mut planned: Vec<(String, String)> = Vec::new();
            for record in &matched {
                if let Some(next) = new_name_for(op_kind, &op_value, &record.name)? {
                    if let Err(mut d) = check_node_name(&next, "op") {
                        d.path = "op.value".into();
                        return Err(vec![d]);
                    }
                    planned.push((record.node_id.clone(), next));
                }
            }
            if planned.is_empty() {
                return Err(vec![error(
                    "bulk_unchanged",
                    "op",
                    "err.bulk_unchanged",
                    &[],
                )]);
            }
            // Simulate final names across all live nodes.
            let changed: BTreeSet<&str> = planned.iter().map(|(id, _)| id.as_str()).collect();
            let planned_map: BTreeMap<&str, &str> = planned
                .iter()
                .map(|(id, name)| (id.as_str(), name.as_str()))
                .collect();
            let mut seen: BTreeSet<String> = BTreeSet::new();
            for name in profile.groups.keys() {
                seen.insert(name.clone());
            }
            for record in profile.nodes.values() {
                if !record.present || record.deleted {
                    continue;
                }
                let effective = if changed.contains(record.node_id.as_str()) {
                    planned_map
                        .get(record.node_id.as_str())
                        .copied()
                        .unwrap_or(record.name.as_str())
                        .to_owned()
                } else {
                    record.name.clone()
                };
                if !seen.insert(effective.clone()) {
                    return Err(vec![error(
                        "node_name_duplicate",
                        "op",
                        "err.node_name_duplicate",
                        &[("name", effective)],
                    )]);
                }
            }
            for (node_id, next) in &planned {
                let Some(record) = profile.nodes.get_mut(node_id) else {
                    continue;
                };
                let mut wire = record.object.clone();
                if let Some(map) = wire.as_object_mut() {
                    map.insert("name".into(), Value::String(next.clone()));
                }
                record.name = next.clone();
                record.kind = node_kind(&wire);
                record.region = node_region(next, Some(record.kind.as_str())).unwrap_or_default();
                record.object = wire.clone();
                match record.origin {
                    NodeOrigin::Local => {
                        profile.local.added.insert(node_id.clone(), wire);
                    }
                    NodeOrigin::Subscription => {
                        profile.local.edits.insert(node_id.clone(), wire);
                    }
                }
                report.changed += 1;
                report.node_ids.push(node_id.clone());
            }
        }
        "disable" => {
            let targets: Vec<NodeRecord> =
                matched.iter().filter(|r| !r.disabled).cloned().collect();
            if targets.is_empty() {
                return Err(vec![error(
                    "bulk_unchanged",
                    "op",
                    "err.bulk_unchanged",
                    &[],
                )]);
            }
            for record in targets {
                profile.local.disabled.insert(record.node_id.clone());
                if let Some(rec) = profile.nodes.get_mut(&record.node_id) {
                    rec.disabled = true;
                }
                report.changed += 1;
                report.node_ids.push(record.node_id);
            }
        }
        "enable" => {
            let targets: Vec<NodeRecord> = matched.iter().filter(|r| r.disabled).cloned().collect();
            if targets.is_empty() {
                return Err(vec![error(
                    "bulk_unchanged",
                    "op",
                    "err.bulk_unchanged",
                    &[],
                )]);
            }
            for record in targets {
                profile.local.disabled.remove(&record.node_id);
                if let Some(rec) = profile.nodes.get_mut(&record.node_id) {
                    rec.disabled = false;
                }
                report.changed += 1;
                report.node_ids.push(record.node_id);
            }
        }
        "restore" => {
            let targets: Vec<NodeRecord> = matched
                .iter()
                .filter(|r| r.origin == NodeOrigin::Subscription && r.deleted && r.present)
                .cloned()
                .collect();
            if targets.is_empty() {
                return Err(vec![error(
                    "bulk_unchanged",
                    "op",
                    "err.bulk_unchanged",
                    &[],
                )]);
            }
            // Validate every target before restoring any of them so one
            // referenced node cannot leave the batch half-applied.
            let rule_counts = super::source_refs::counts(profile);
            for record in &targets {
                let refs = groups_referencing_node(profile, &record.node_id);
                let rule_refs = rule_counts
                    .get(&record.node_id)
                    .copied()
                    .unwrap_or_default();
                if !refs.is_empty() || rule_refs > 0 {
                    return Err(vec![error(
                        "node_reference_exists",
                        "groups",
                        "err.node_reference_exists",
                        &[
                            ("name", record.name.clone()),
                            ("groups", reference_summary(&refs, rule_refs)),
                        ],
                    )]);
                }
            }
            for record in targets {
                profile.local.deleted.remove(&record.node_id);
                profile.local.source_replacements.remove(&record.node_id);
                if let Some(rec) = profile.nodes.get_mut(&record.node_id) {
                    rec.deleted = false;
                }
                report.changed += 1;
                report.node_ids.push(record.node_id);
            }
        }
        "delete" => {
            let ids: Vec<String> = matched.iter().map(|r| r.node_id.clone()).collect();
            let replacement = payload_optional_string(
                payload,
                "replacement_node_id",
                "payload.replacement_node_id",
            )?;
            let rule_counts = super::source_refs::counts(profile);
            if let Some(rep) = replacement.as_deref() {
                // Even a group-only replacement cannot be part of the deletion.
                if ids.iter().any(|id| id == rep) {
                    return Err(vec![error(
                        "node_replacement_invalid",
                        "payload.replacement_node_id",
                        "err.node_replacement_invalid",
                        &[],
                    )]);
                }
                validate_replacement(profile, &ids[0], rep)?;
            } else {
                for record in &matched {
                    let refs = groups_referencing_node(profile, &record.node_id);
                    let rule_refs = rule_counts
                        .get(&record.node_id)
                        .copied()
                        .unwrap_or_default();
                    if !refs.is_empty() || rule_refs > 0 {
                        return Err(vec![error(
                            "node_reference_exists",
                            "groups",
                            "err.node_reference_exists",
                            &[
                                ("name", record.name.clone()),
                                ("groups", reference_summary(&refs, rule_refs)),
                            ],
                        )]);
                    }
                }
            }
            // All references were validated before this point; rewrites and
            // deletions now run together without a failing intermediate state.
            if let Some(rep) = replacement.as_deref() {
                super::source_refs::redirect(profile, ids.iter().map(String::as_str), rep);
                for node_id in &ids {
                    report.references_rewritten += rewrite_group_references(profile, node_id, rep);
                    if let Some(count) = rule_counts.get(node_id) {
                        rewrite_rule_target(profile, &format!("n:{node_id}"), &format!("n:{rep}"));
                        report.references_rewritten += count;
                    }
                }
            }
            for node_id in ids {
                let Some(record) = profile.nodes.get(&node_id).cloned() else {
                    continue;
                };
                match record.origin {
                    NodeOrigin::Local => {
                        profile.local.added.remove(&node_id);
                        profile.local.added_order.retain(|id| id != &node_id);
                        profile.local.edits.remove(&node_id);
                        profile.local.disabled.remove(&node_id);
                        profile.local.deleted.remove(&node_id);
                        profile.local.source_replacements.remove(&node_id);
                        profile.nodes.remove(&node_id);
                        profile.node_order.retain(|id| id != &node_id);
                    }
                    NodeOrigin::Subscription => {
                        profile.local.deleted.insert(node_id.clone());
                        if let Some(rec) = profile.nodes.get_mut(&node_id) {
                            rec.deleted = true;
                        }
                    }
                }
                report.changed += 1;
                report.node_ids.push(node_id);
            }
        }
        _ => {
            return Err(vec![error(
                "payload_invalid",
                "op.kind",
                "err.bulk_op_kind",
                &[],
            )]);
        }
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn mask_hides_password_and_keeps_shape() {
        let wire = json!({"name": "n", "password": "super-secret-value", "ws-opts": {"headers": {"Authorization": "Bearer abc"}}});
        let masked = masked_object(&wire);
        let text = masked.to_string();
        assert!(!text.contains("super-secret-value"));
        assert!(!text.contains("Bearer abc"));
        assert!(text.contains("••••••••"));
        assert_eq!(masked["name"], "n");
    }

    #[test]
    fn new_node_requires_required_fields_and_valid_ranges() {
        let bad = json!({"name": "n", "type": "ss", "server": "example.test", "port": 70000, "cipher": "aes-128-gcm", "password": ""});
        let err = validate_new_node_detailed(&bad, &Profile::new("p", "P")).unwrap_err();
        assert!(err.iter().any(|d| d.code == "node_port_invalid"));
        assert!(err.iter().any(|d| d.code == "node_field_required"));
        let good = json!({"name": "n", "type": "ss", "server": "example.test", "port": "8388", "cipher": "aes-128-gcm", "password": "secret"});
        let (name, kind, wire, _warnings) =
            validate_new_node_detailed(&good, &Profile::new("p", "P")).unwrap();
        assert_eq!(name, "n");
        assert_eq!(kind, "ss");
        assert_eq!(wire["port"], 8388);
    }

    #[test]
    fn uuid_and_reserved_names_are_rejected() {
        let bad = json!({"name": "DIRECT", "type": "vmess", "server": "example.test", "port": 1, "uuid": "not-a-uuid"});
        let err = validate_new_node_detailed(&bad, &Profile::new("p", "P")).unwrap_err();
        assert!(err.iter().any(|d| d.code == "node_name_reserved"));
        assert!(err.iter().any(|d| d.code == "node_field_invalid"));
        let good = json!({"name": "v", "type": "vmess", "server": "example.test", "port": 1, "uuid": "12345678-1234-1234-1234-123456789abc"});
        assert!(validate_new_node_detailed(&good, &Profile::new("p", "P")).is_ok());
    }

    #[test]
    fn secret_blank_keeps_old_value_on_patch() {
        let current = json!({"name": "n", "type": "ss", "server": "a.test", "port": 1, "cipher": "aes-128-gcm", "password": "old-secret"});
        let next = validate_patch_detailed(&current, &json!({"name": "n2", "password": ""}))
            .unwrap()
            .0;
        assert_eq!(next["password"], "old-secret");
        assert_eq!(next["name"], "n2");
        let changed = validate_patch_detailed(&current, &json!({"password": "new-secret"}))
            .unwrap()
            .0;
        assert_eq!(changed["password"], "new-secret");
    }

    #[test]
    fn rules_canonicalize_targets_and_reject_bad_ip() {
        let mut profile = Profile::new("p", "P");
        let node = json!({"name": "n", "type": "direct"});
        let (_, _, wire, _warnings) = validate_new_node_detailed(&node, &profile).unwrap();
        profile.nodes.insert(
            "local:1".into(),
            NodeRecord {
                node_id: "local:1".into(),
                name: "n".into(),
                kind: "direct".into(),
                provider: None,
                source_id: None,
                fp: "f".into(),
                origin: NodeOrigin::Local,
                region: String::new(),
                object: wire,
                baseline: None,
                present: true,
                deleted: false,
                disabled: false,
            },
        );
        let rules = json!([
            {"kind": "domain", "value": "example.test", "target": "n"},
            {"kind": "MATCH", "value": "", "target": "DIRECT"}
        ]);
        let parsed = normalize_rules(&profile, &rules).unwrap();
        assert_eq!(parsed[0].target, "n:local:1");
        assert_eq!(parsed[1].target, "b:DIRECT");
        let bad = json!([{"kind": "IP-CIDR", "value": "999.1.1.1/24", "target": "DIRECT"}]);
        assert!(normalize_rules(&profile, &bad).is_err());
    }
}
