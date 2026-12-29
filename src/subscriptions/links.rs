//! Turns share-link lists (`ss://`, `vmess://`, `vless://`, `trojan://`, `hysteria2://`, `tuic://`),
//! plain or Base64 encoded, into a minimal Clash profile. Unknown or malformed lines are skipped;
//! the core still validates the result like any other profile.
use super::decode_base64;
use crate::i18n::t;
use serde_yaml::{Mapping, Value};
use std::collections::HashSet;
use url::Url;

const SCHEMES: [&str; 7] = [
    "ss://",
    "vmess://",
    "vless://",
    "trojan://",
    "hysteria2://",
    "hy2://",
    "tuic://",
];

/// Returns a Clash profile when `body` is a link list rather than a configuration.
pub fn convert(body: &str) -> Option<String> {
    let body = body.trim_start_matches('\u{feff}').trim();
    if body.is_empty() || is_profile(body) {
        return None;
    }
    let decoded;
    let text = if has_link(body) {
        body
    } else {
        let compact: String = body.split_whitespace().collect();
        decoded = String::from_utf8(decode_base64(&compact)?).ok()?;
        &decoded
    };
    let mut names = HashSet::new();
    let proxies: Vec<Value> = text
        .split_whitespace()
        .filter_map(parse)
        .map(|mut node| {
            let base = node["name"].as_str().unwrap_or_default().to_owned();
            let mut name = base.clone();
            let mut n = 2;
            while !names.insert(name.clone()) {
                name = format!("{base} {n}");
                n += 1;
            }
            node["name"] = name.into();
            node
        })
        .collect();
    if proxies.is_empty() {
        return None;
    }
    let names: Vec<Value> = proxies.iter().map(|p| p["name"].clone()).collect();
    let text = &t().subscription;
    let (select, auto) = (text.links_select, text.links_auto);
    let mut chosen = vec![Value::from(auto)];
    chosen.extend(names.iter().cloned());
    chosen.push("DIRECT".into());
    let profile = map([
        ("mode", "rule".into()),
        ("proxies", proxies.into()),
        (
            "proxy-groups",
            vec![
                map([
                    ("name", select.into()),
                    ("type", "select".into()),
                    ("proxies", chosen.into()),
                ]),
                map([
                    ("name", auto.into()),
                    ("type", "url-test".into()),
                    ("url", crate::routing::TEST_URL.into()),
                    ("interval", 300.into()),
                    ("proxies", names.into()),
                ]),
            ]
            .into(),
        ),
        ("rules", vec![Value::from(format!("MATCH,{select}"))].into()),
    ]);
    serde_yaml::to_string(&profile).ok()
}

fn is_profile(body: &str) -> bool {
    serde_yaml::from_str::<Value>(body).is_ok_and(|v| {
        v.as_mapping().is_some_and(|m| {
            ["proxies", "proxy-providers", "proxy-groups", "rules"]
                .iter()
                .any(|k| m.contains_key(*k))
        })
    })
}

fn has_link(text: &str) -> bool {
    text.split_whitespace().any(|l| {
        let l = l.to_ascii_lowercase();
        SCHEMES.iter().any(|s| l.starts_with(s))
    })
}

fn map<const N: usize>(pairs: [(&str, Value); N]) -> Value {
    Value::Mapping(
        pairs
            .into_iter()
            .map(|(k, v)| (Value::from(k), v))
            .collect::<Mapping>(),
    )
}

fn decode(s: &str) -> String {
    percent_encoding::percent_decode_str(s)
        .decode_utf8_lossy()
        .into_owned()
}

fn text64(s: &str) -> Option<String> {
    String::from_utf8(decode_base64(s)?).ok()
}

fn parse(line: &str) -> Option<Value> {
    let (scheme, _) = line.split_once("://")?;
    match scheme.to_ascii_lowercase().as_str() {
        "ss" => shadowsocks(line),
        "vmess" => vmess(line),
        "vless" | "trojan" | "hysteria2" | "hy2" | "tuic" => standard(line),
        _ => None,
    }
}

/// Node name from the fragment, falling back to `server:port`.
fn named(fragment: Option<&str>, server: &str, port: u16) -> Value {
    fragment
        .map(decode)
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| format!("{server}:{port}"))
        .into()
}

fn host(u: &Url) -> Option<String> {
    let h = u.host_str()?;
    Some(h.trim_start_matches('[').trim_end_matches(']').to_owned())
}

fn shadowsocks(line: &str) -> Option<Value> {
    let (body, fragment) = match line[5..].split_once('#') {
        Some((b, f)) => (b, Some(f)),
        None => (&line[5..], None),
    };
    // Legacy form: the whole `method:password@host:port` is Base64.
    let body = match body.split_once('@') {
        Some(_) => body.to_owned(),
        None => {
            let (encoded, rest) = body.split_once(['/', '?']).unwrap_or((body, ""));
            let mut plain = text64(encoded)?;
            if !rest.is_empty() {
                plain.push('?');
                plain.push_str(rest.trim_start_matches(['/', '?']));
            }
            plain
        }
    };
    let u = Url::parse(&format!("ss://{body}")).ok()?;
    let server = host(&u)?;
    let port = u.port()?;
    let (cipher, password) = if u.password().is_some() {
        (decode(u.username()), decode(u.password()?))
    } else {
        let user = decode(u.username());
        let plain = text64(&user)?;
        let (c, p) = plain.split_once(':')?;
        (c.to_owned(), p.to_owned())
    };
    let mut node = map([
        ("name", named(fragment, &server, port)),
        ("type", "ss".into()),
        ("server", server.into()),
        ("port", port.into()),
        ("cipher", cipher.into()),
        ("password", password.into()),
        ("udp", true.into()),
    ]);
    if let Some((_, plugin)) = u.query_pairs().find(|(k, _)| k == "plugin") {
        let mut parts = plugin.split(';');
        let kind = parts.next().unwrap_or_default();
        let opts: Vec<(&str, &str)> = parts
            .map(|p| p.split_once('=').unwrap_or((p, "")))
            .collect();
        let get = |k: &str| opts.iter().find(|(o, _)| *o == k).map(|(_, v)| *v);
        match kind {
            "obfs-local" | "simple-obfs" => {
                node["plugin"] = "obfs".into();
                node["plugin-opts"] = map([
                    ("mode", get("obfs").unwrap_or("http").into()),
                    ("host", get("obfs-host").unwrap_or_default().into()),
                ]);
            }
            "v2ray-plugin" => {
                node["plugin"] = "v2ray-plugin".into();
                node["plugin-opts"] = map([
                    ("mode", get("mode").unwrap_or("websocket").into()),
                    ("tls", get("tls").is_some().into()),
                    ("host", get("host").unwrap_or_default().into()),
                    ("path", get("path").unwrap_or("/").into()),
                ]);
            }
            _ => return None,
        }
    }
    Some(node)
}

fn vmess(line: &str) -> Option<Value> {
    let json: serde_json::Value = serde_json::from_str(&text64(line[8..].trim())?).ok()?;
    let field = |k: &str| match &json[k] {
        serde_json::Value::String(s) => s.trim().to_owned(),
        serde_json::Value::Number(n) => n.to_string(),
        _ => String::new(),
    };
    let server = field("add");
    let port: u16 = field("port").parse().ok()?;
    let uuid = field("id");
    if server.is_empty() || uuid.is_empty() {
        return None;
    }
    let name = field("ps");
    let cipher = Some(field("scy")).filter(|s| !s.is_empty());
    let mut node = map([
        (
            "name",
            named(
                Some(&name).filter(|s| !s.is_empty()).map(|s| s.as_str()),
                &server,
                port,
            ),
        ),
        ("type", "vmess".into()),
        ("server", server.into()),
        ("port", port.into()),
        ("uuid", uuid.into()),
        ("alterId", field("aid").parse::<u32>().unwrap_or(0).into()),
        ("cipher", cipher.unwrap_or_else(|| "auto".into()).into()),
        ("udp", true.into()),
    ]);
    if field("tls") == "tls" {
        node["tls"] = true.into();
        if let Some(sni) = Some(field("sni")).filter(|s| !s.is_empty()) {
            node["servername"] = sni.into();
        }
        if let Some(fp) = Some(field("fp")).filter(|s| !s.is_empty()) {
            node["client-fingerprint"] = fp.into();
        }
        if let Some(alpn) = Some(field("alpn")).filter(|s| !s.is_empty()) {
            node["alpn"] = list(&alpn);
        }
    }
    transport(
        &mut node,
        &field("net"),
        &field("host"),
        &field("path"),
        &field("path"),
    );
    Some(node)
}

fn list(csv: &str) -> Value {
    csv.split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(Value::from)
        .collect::<Vec<_>>()
        .into()
}

fn transport(node: &mut Value, network: &str, host: &str, path: &str, service: &str) {
    match network {
        "ws" | "httpupgrade" => {
            node["network"] = "ws".into();
            let mut opts = map([("path", if path.is_empty() { "/" } else { path }.into())]);
            if !host.is_empty() {
                opts["headers"] = map([("Host", host.into())]);
            }
            if network == "httpupgrade" {
                opts["v2ray-http-upgrade"] = true.into();
            }
            node["ws-opts"] = opts;
        }
        "grpc" => {
            node["network"] = "grpc".into();
            node["grpc-opts"] = map([("grpc-service-name", service.into())]);
        }
        "h2" | "http" => {
            node["network"] = "h2".into();
            let mut opts = map([("path", if path.is_empty() { "/" } else { path }.into())]);
            if !host.is_empty() {
                opts["host"] = list(host);
            }
            node["h2-opts"] = opts;
        }
        _ => {}
    }
}

fn standard(line: &str) -> Option<Value> {
    let u = Url::parse(line).ok()?;
    let server = host(&u)?;
    let port = u.port().unwrap_or(443);
    let user = decode(u.username());
    if user.is_empty() {
        return None;
    }
    let query: Vec<(String, String)> = u.query_pairs().into_owned().collect();
    let get = |k: &str| {
        query
            .iter()
            .find(|(q, _)| q.eq_ignore_ascii_case(k))
            .map(|(_, v)| v.as_str())
            .filter(|v| !v.is_empty())
    };
    let insecure = [
        "insecure",
        "allowInsecure",
        "allow_insecure",
        "skip-cert-verify",
    ]
    .iter()
    .any(|k| matches!(get(k), Some("1" | "true")));
    let scheme = match u.scheme() {
        "hy2" => "hysteria2",
        s => s,
    };
    let mut node = map([
        ("name", named(u.fragment(), &server, port)),
        ("type", scheme.into()),
        ("server", server.into()),
        ("port", port.into()),
        ("udp", true.into()),
    ]);
    if insecure {
        node["skip-cert-verify"] = true.into();
    }
    if let Some(alpn) = get("alpn") {
        node["alpn"] = list(alpn);
    }
    let sni = get("sni").or_else(|| get("peer"));
    match scheme {
        "vless" => {
            node["uuid"] = user.into();
            let security = get("security").unwrap_or("none");
            if matches!(security, "tls" | "reality" | "xtls") {
                node["tls"] = true.into();
            }
            if let Some(sni) = sni {
                node["servername"] = sni.into();
            }
            if let Some(fp) = get("fp") {
                node["client-fingerprint"] = fp.into();
            }
            if let Some(flow) = get("flow") {
                node["flow"] = flow.into();
            }
            if security == "reality" {
                let mut opts = map([("public-key", get("pbk").unwrap_or_default().into())]);
                if let Some(sid) = get("sid") {
                    opts["short-id"] = sid.into();
                }
                node["reality-opts"] = opts;
            }
            vless_transport(&mut node, &get);
        }
        "trojan" => {
            node["password"] = user.into();
            if let Some(sni) = sni {
                node["sni"] = sni.into();
            }
            if let Some(fp) = get("fp") {
                node["client-fingerprint"] = fp.into();
            }
            vless_transport(&mut node, &get);
        }
        "hysteria2" => {
            // `user:pass` is accepted by some servers as a single password.
            node["password"] = match u.password() {
                Some(p) => format!("{user}:{}", decode(p)),
                None => user,
            }
            .into();
            if let Some(sni) = sni {
                node["sni"] = sni.into();
            }
            if let Some(obfs) = get("obfs") {
                node["obfs"] = obfs.into();
                node["obfs-password"] = get("obfs-password").unwrap_or_default().into();
            }
        }
        "tuic" => {
            node["uuid"] = user.into();
            node["password"] = decode(u.password()?).into();
            if let Some(sni) = sni {
                node["sni"] = sni.into();
            }
            if let Some(cc) = get("congestion_control").or_else(|| get("congestion-controller")) {
                node["congestion-controller"] = cc.into();
            }
            if let Some(mode) = get("udp_relay_mode").or_else(|| get("udp-relay-mode")) {
                node["udp-relay-mode"] = mode.into();
            }
        }
        _ => return None,
    }
    Some(node)
}

fn vless_transport<'a>(node: &mut Value, get: &impl Fn(&str) -> Option<&'a str>) {
    let network = get("type").unwrap_or("tcp");
    transport(
        node,
        network,
        get("host").unwrap_or_default(),
        get("path").unwrap_or_default(),
        get("serviceName").unwrap_or_default(),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encode(data: &[u8]) -> String {
        const ABC: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = String::new();
        for chunk in data.chunks(3) {
            let n =
                chunk.iter().fold(0u32, |a, b| a << 8 | u32::from(*b)) << (8 * (3 - chunk.len()));
            for i in 0..=chunk.len() {
                out.push(ABC[(n >> (18 - 6 * i) & 63) as usize] as char);
            }
        }
        out
    }

    fn one(link: &str) -> Value {
        let yaml = convert(link).expect("converted");
        let v: Value = serde_yaml::from_str(&yaml).unwrap();
        v["proxies"][0].clone()
    }

    #[test]
    fn profiles_are_left_alone() {
        assert!(convert("proxies: []\nrules: []\n").is_none());
        assert!(convert("mixed-port: 7890\nproxy-groups: []").is_none());
        assert!(convert("").is_none());
        assert!(convert("hello world").is_none());
    }

    #[test]
    fn shadowsocks_forms() {
        // SIP002 with Base64 user info.
        let n = one("ss://YWVzLTI1Ni1nY206c2VjcmV0@198.51.100.1:8388#Tokyo%201");
        assert_eq!(n["type"], "ss");
        assert_eq!(n["cipher"], "aes-256-gcm");
        assert_eq!(n["password"], "secret");
        assert_eq!(n["server"], "198.51.100.1");
        assert_eq!(n["port"], 8388);
        assert_eq!(n["name"], "Tokyo 1");
        // Plain 2022 user info and the obfs plugin.
        let n = one(
            "ss://2022-blake3-aes-128-gcm:a%2Bb@example.org:443/?plugin=obfs-local%3Bobfs%3Dtls%3Bobfs-host%3Dcdn.example#x",
        );
        assert_eq!(n["cipher"], "2022-blake3-aes-128-gcm");
        assert_eq!(n["password"], "a+b");
        assert_eq!(n["plugin"], "obfs");
        assert_eq!(n["plugin-opts"]["mode"], "tls");
        // Legacy: everything is Base64.
        let n = one("ss://YWVzLTEyOC1nY206cGFzc0AyMDMuMC4xMTMuNTo4Mzg4#legacy");
        assert_eq!(n["server"], "203.0.113.5");
        assert_eq!(n["password"], "pass");
    }

    #[test]
    fn vmess_json() {
        let json = r#"{"v":"2","ps":"HK","add":"vm.example","port":"443","id":"11111111-2222-3333-4444-555555555555","aid":"0","scy":"auto","net":"ws","host":"cdn.example","path":"/ws","tls":"tls","sni":"vm.example"}"#;
        let b64 = encode(json.as_bytes());
        let n = one(&format!("vmess://{b64}"));
        assert_eq!(n["type"], "vmess");
        assert_eq!(n["name"], "HK");
        assert_eq!(n["port"], 443);
        assert_eq!(n["tls"], true);
        assert_eq!(n["servername"], "vm.example");
        assert_eq!(n["network"], "ws");
        assert_eq!(n["ws-opts"]["path"], "/ws");
        assert_eq!(n["ws-opts"]["headers"]["Host"], "cdn.example");
    }

    #[test]
    fn vless_reality_and_grpc() {
        let n = one(
            "vless://11111111-2222-3333-4444-555555555555@[2001:db8::1]:8443?security=reality&sni=www.example.com&fp=chrome&pbk=KEY&sid=ab&type=grpc&serviceName=svc&flow=xtls-rprx-vision#R",
        );
        assert_eq!(n["type"], "vless");
        assert_eq!(n["server"], "2001:db8::1");
        assert_eq!(n["tls"], true);
        assert_eq!(n["reality-opts"]["public-key"], "KEY");
        assert_eq!(n["reality-opts"]["short-id"], "ab");
        assert_eq!(n["network"], "grpc");
        assert_eq!(n["grpc-opts"]["grpc-service-name"], "svc");
        assert_eq!(n["flow"], "xtls-rprx-vision");
    }

    #[test]
    fn trojan_hysteria2_and_tuic() {
        let n = one("trojan://pa%40ss@tj.example:443?sni=s.example&allowInsecure=1#T");
        assert_eq!(
            (n["type"].as_str(), n["password"].as_str()),
            (Some("trojan"), Some("pa@ss"))
        );
        assert_eq!(n["sni"], "s.example");
        assert_eq!(n["skip-cert-verify"], true);
        let n = one("hy2://pw@hy.example:8443?obfs=salamander&obfs-password=o&insecure=1#H");
        assert_eq!(n["type"], "hysteria2");
        assert_eq!(n["obfs"], "salamander");
        assert_eq!(n["obfs-password"], "o");
        let n = one(
            "tuic://11111111-2222-3333-4444-555555555555:pw@tu.example:443?congestion_control=bbr&alpn=h3&udp_relay_mode=native#U",
        );
        assert_eq!(n["type"], "tuic");
        assert_eq!(n["password"], "pw");
        assert_eq!(n["congestion-controller"], "bbr");
        assert_eq!(n["alpn"][0], "h3");
    }

    #[test]
    #[ignore = "requires CLASHLITE_TEST_EXE pointing to a trusted local Concord"]
    fn live_core_accepts_every_protocol() {
        let vmess = encode(
            br#"{"ps":"V","add":"vm.example","port":443,"id":"11111111-2222-3333-4444-555555555555","aid":0,"net":"ws","path":"/","tls":"tls"}"#,
        );
        let list = format!(
            "ss://YWVzLTI1Ni1nY206c2VjcmV0@198.51.100.1:8388#S\nvmess://{vmess}\n\
             vless://11111111-2222-3333-4444-555555555555@vl.example:443?security=reality&sni=a.example&fp=chrome&pbk=0Zx6VZCX2r09ftaQ2bQMa2O5cDeugXIMvtCVZf0Ky2U&sid=ab&type=tcp&flow=xtls-rprx-vision#L\n\
             trojan://pw@tj.example:443?sni=tj.example&type=ws&path=%2Fws#T\n\
             hysteria2://pw@hy.example:443?obfs=salamander&obfs-password=o#H\n\
             tuic://11111111-2222-3333-4444-555555555555:pw@tu.example:443?alpn=h3&congestion_control=bbr#U"
        );
        let yaml = convert(&list).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let exe = std::path::PathBuf::from(std::env::var_os("CLASHLITE_TEST_EXE").unwrap());
        let nodes = crate::core::inspect(&exe, dir.path(), &yaml, &Default::default()).unwrap();
        assert_eq!(nodes, 6);
    }

    #[test]
    #[ignore = "run scripts/android_protocols.py with a trusted local Concord"]
    fn live_protocol_matrix() {
        use crate::{
            core::{Core, Files, inspect},
            subscriptions::links,
        };
        use base64::Engine;
        use std::{
            fs,
            io::{Read, Write},
            net::{TcpListener, TcpStream},
            time::Duration,
        };
        const LOCAL: &str = "127.0.0.1";
        let fixture: serde_json::Value = serde_json::from_slice(
            &fs::read(std::env::var_os("CLASHLITE_TEST_MATRIX").unwrap()).unwrap(),
        )
        .unwrap();
        let files = Files {
            exe: std::env::var_os("CLASHLITE_TEST_EXE").unwrap().into(),
            ..Default::default()
        };
        let mut failed = Vec::new();
        for case in fixture["cases"].as_array().unwrap() {
            let name = case["name"].as_str().unwrap();
            // These two destinations live only in Concord's in-memory test stacks.
            let (host, port) = match name {
                "wireguard" => ("10.7.0.1", 8080),
                "masque-h2" | "masque-h3" => ("10.8.0.1", 8080),
                _ => (LOCAL, fixture["port"].as_u64().unwrap()),
            };
            let probe = crate::proxy::Probe {
                url: Box::leak(format!("http://{host}:{port}/delay").into_boxed_str()),
                ms: 4000,
            };
            let link = case["link"].as_str().unwrap();
            let mut inputs = vec![(
                "yaml",
                format!("proxies: [{}]", case["node"].as_str().unwrap()),
            )];
            if !link.is_empty() {
                inputs.push(("link", link.to_owned()));
                inputs.push((
                    "base64",
                    base64::engine::general_purpose::STANDARD.encode(link),
                ));
            }
            for (kind, text) in inputs {
                let dir = tempfile::tempdir().unwrap();
                let yaml = links::convert(&text).unwrap_or_else(|| text.clone());
                // Exercise both Android entrances. Any parsing difference here must fail
                // the case before we pin its probe and HTTP destination to loopback.
                #[cfg(feature = "qr")]
                {
                    use crate::subscriptions::{
                        Operation, Source, read_snapshot, shared_operation,
                    };
                    let file = dir.path().join(if kind == "yaml" {
                        "profile.yaml"
                    } else {
                        "shared.txt"
                    });
                    fs::write(&file, &text).unwrap();
                    for input in [format!("text:{text}"), format!("file:{}", file.display())] {
                        let op =
                            shared_operation(&input, dir.path()).expect("shared input rejected");
                        let normalized = match op {
                            Operation::Import(Source::Local(path)) => read_snapshot(&path).unwrap(),
                            Operation::Paste(body) => links::convert(&body).unwrap(),
                            _ => panic!("expected a local operation for {name}:{kind}"),
                        };
                        assert!(
                            normalized.trim() == yaml.trim(),
                            "{name}:{kind} differs in Android import"
                        );
                    }
                    println!("shared input {name} {kind} text=ok file=ok");
                }
                let parsed: Value = serde_yaml::from_str(&yaml).unwrap();
                let node = &parsed["proxies"][0];
                assert_eq!(node["name"].as_str(), Some(name));
                if name == "easytier" {
                    assert!(
                        node["peers"][0]
                            .as_str()
                            .unwrap()
                            .starts_with("tcp://127.0.0.1:")
                    );
                } else {
                    assert_eq!(node["server"].as_str(), Some("127.0.0.1"));
                }
                // Pin MATCH and the delay probe locally. Do not run the default
                // URL-test group, which would use a public connectivity check.
                let mixed = TcpListener::bind((LOCAL, 0))
                    .unwrap()
                    .local_addr()
                    .unwrap()
                    .port();
                let config = serde_yaml::to_string(&serde_json::json!({
                    "mixed-port": mixed, "mode": "rule", "proxies": [node],
                    "rules": [format!("MATCH,{name}")]
                }))
                .unwrap();
                let mut row = format!("matrix {name} {kind} import=ok");
                if inspect(&files.exe, dir.path(), &config, &Default::default()) != Ok(1) {
                    eprintln!("{row} check=failed");
                    failed.push(row);
                    continue;
                }
                let Ok(core) = Core::start_raw(&files, dir.path(), None, &config) else {
                    eprintln!("{row} start=failed");
                    failed.push(row);
                    continue;
                };
                row.push_str(" start=ok");
                let delay = core.controller.measure_node_delay(name, probe);
                let transfer = (|| -> std::io::Result<bool> {
                    let mut c = TcpStream::connect((LOCAL, core.http_port.unwrap()))?;
                    c.set_read_timeout(Some(Duration::from_secs(6)))?;
                    write!(
                        c,
                        concat!(
                            "GET http://{1}:{0}/data HTTP/1.1\r\n",
                            "Host: {1}:{0}\r\nConnection: close\r\n\r\n"
                        ),
                        port, host
                    )?;
                    let since = std::time::Instant::now();
                    let mut routed = false;
                    while since.elapsed() < Duration::from_millis(350) {
                        if crate::connections::fetch(&core.controller).is_ok_and(|flows| {
                            flows
                                .iter()
                                .any(|f| f.chain == name && f.host.ends_with(&format!(":{port}")))
                        }) {
                            routed = true;
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    let mut data = Vec::new();
                    c.read_to_end(&mut data)?;
                    Ok(routed && data.ends_with(b"loopback-ok"))
                })()
                .unwrap_or(false);
                if matches!(name, "openvpn" | "easytier") {
                    eprintln!(
                        "offline {row} delay_failed={} transfer={transfer}",
                        delay.is_err()
                    );
                    if delay.is_ok() || transfer {
                        failed.push(row);
                    }
                    continue;
                }
                eprintln!("{row} delay={delay:?} transfer={transfer}");
                if delay.is_err() || !transfer {
                    failed.push(row);
                }
            }
        }
        assert!(failed.is_empty(), "{failed:?}");
    }

    #[test]
    fn base64_lists_build_groups_and_unique_names() {
        let list = "trojan://a@one.example:443#Same\ntrojan://b@two.example:443#Same\nnot a link\n";
        let b64 = encode(list.as_bytes());
        let yaml = convert(&b64).expect("converted");
        let v: Value = serde_yaml::from_str(&yaml).unwrap();
        assert_eq!(v["proxies"].as_sequence().unwrap().len(), 2);
        assert_eq!(v["proxies"][1]["name"], "Same 2");
        let select = t().subscription.links_select;
        assert_eq!(v["proxy-groups"][0]["name"], select);
        assert_eq!(v["proxy-groups"][1]["type"], "url-test");
        assert_eq!(v["rules"][0], format!("MATCH,{select}").as_str());
    }
}
