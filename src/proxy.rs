use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    io::{Read, Write},
    net::{SocketAddr, TcpStream},
    path::Path,
    time::Duration,
};

#[derive(Clone, Serialize, Deserialize)]
pub enum Request {
    Refresh,
    Mode(String),
    Select(String, String),
    Delay(String),
    NodeDelay(String),
    Unpin(String),
    Providers,
    UpdateProvider(ProviderKind, String),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProviderKind {
    Proxy,
    Rule,
}
impl ProviderKind {
    fn path(self) -> &'static str {
        match self {
            ProviderKind::Proxy => "/providers/proxies",
            ProviderKind::Rule => "/providers/rules",
        }
    }
}
/// An external node source or rule set declared by the profile.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Provider {
    pub kind: ProviderKind,
    pub name: String,
    pub vehicle: String,
    pub count: usize,
    pub updated: String,
}
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Node {
    pub kind: String,
    pub udp: bool,
    pub delay: Option<u64>,
}
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Group {
    pub name: String,
    pub kind: String,
    pub now: String,
    #[serde(default)]
    pub fixed: bool,
    pub members: Vec<String>,
}
impl Group {
    pub fn selectable(&self) -> bool {
        matches!(self.kind.as_str(), "Selector" | "URLTest" | "Fallback")
    }
}
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Snapshot {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rules: Option<Vec<crate::routing::Rule>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub providers: Option<Vec<Provider>>,
    pub groups: Vec<Group>,
    pub nodes: BTreeMap<String, Node>,
    pub mode: String,
}
#[derive(Default, Clone, Serialize, Deserialize)]
pub struct Choices {
    pub mode: Option<String>,
    pinned: BTreeMap<String, String>,
}
impl Choices {
    pub fn record(&mut self, request: Request) -> bool {
        match request {
            Request::Mode(mode) => {
                self.mode = Some(mode);
            }
            Request::Select(group, node) => {
                self.pinned.insert(group, node);
            }
            Request::Unpin(group) => {
                self.pinned.remove(&group);
            }
            _ => return false,
        }
        true
    }
    pub fn restore(&self, controller: &Controller, mode: &str) -> Result<(), &'static str> {
        if self.pinned.is_empty() {
            return Ok(());
        }
        let value = controller
            .call("GET", "/proxies", None)
            .map_err(|_| fail())?;
        for group in snapshot(value, mode).map_err(|_| fail())?.groups {
            if let Some(node) = self.pinned.get(&group.name)
                && group.selectable()
                && group.members.contains(node)
                && (group.now != *node || group.kind != "Selector")
            {
                controller
                    .select(&group.name, node)
                    .map_err(|_| crate::i18n::t().proxy.restore_failed)?;
            }
        }
        Ok(())
    }
}
pub type Reply = Result<Snapshot, String>;
fn fail() -> &'static str {
    crate::i18n::t().proxy.read_failed
}

/// Well-known connectivity endpoints. Users pick one; arbitrary URLs are not accepted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProbeTarget {
    #[default]
    Google,
    Cloudflare,
    Apple,
    Microsoft,
}
impl ProbeTarget {
    pub const ALL: [ProbeTarget; 4] = [
        ProbeTarget::Google,
        ProbeTarget::Cloudflare,
        ProbeTarget::Apple,
        ProbeTarget::Microsoft,
    ];
    pub fn url(self) -> &'static str {
        match self {
            ProbeTarget::Google => "https://www.gstatic.com/generate_204",
            ProbeTarget::Cloudflare => "https://cp.cloudflare.com/generate_204",
            ProbeTarget::Apple => "https://captive.apple.com/hotspot-detect.html",
            ProbeTarget::Microsoft => "http://www.msftconnecttest.com/connecttest.txt",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            ProbeTarget::Google => "Google",
            ProbeTarget::Cloudflare => "Cloudflare",
            ProbeTarget::Apple => "Apple",
            ProbeTarget::Microsoft => "Microsoft",
        }
    }
}
pub const PROBE_TIMEOUTS: [u16; 4] = [2000, 3500, 5000, 8000];
#[derive(Clone, Copy, Debug)]
pub struct Probe {
    pub url: &'static str,
    pub ms: u64,
}
impl Default for Probe {
    fn default() -> Self {
        Self {
            url: ProbeTarget::default().url(),
            ms: 3500,
        }
    }
}
impl Probe {
    pub fn new(target: ProbeTarget, timeout_ms: u16) -> Self {
        Self {
            url: target.url(),
            ms: u64::from(timeout_ms).clamp(1000, 10000),
        }
    }
}

fn group_timeout(count: usize, probe_ms: u64) -> Duration {
    // Concord limits group delay probes to ten at once. Queued probes
    // get their full individual timeout once a slot becomes available.
    let batches = count.max(1).div_ceil(10) as u64;
    Duration::from_millis(batches * probe_ms + 2500)
}

pub fn preview(path: &Path) -> Reply {
    read_profile(path, false)
}
pub fn read_profile(path: &Path, rules: bool) -> Reply {
    if path.as_os_str().is_empty() {
        return Ok(Snapshot::default());
    }
    let mut buf = Vec::new();
    std::fs::File::open(path)
        .and_then(|f| f.take(8388609).read_to_end(&mut buf))
        .map_err(|_| crate::i18n::t().proxy.open_failed)?;
    if buf.len() > 8388608 {
        return Err(crate::i18n::t().proxy.too_large.into());
    }
    let value: Value =
        serde_yaml::from_slice(&buf).map_err(|_| crate::i18n::t().proxy.parse_failed)?;
    let mut data = Snapshot {
        rules: rules.then(|| crate::routing::imported(&value)),
        mode: value["mode"]
            .as_str()
            .unwrap_or("rule")
            .to_ascii_lowercase(),
        ..Default::default()
    };
    for key in ["proxies", "proxy-groups"] {
        for p in value[key].as_array().into_iter().flatten() {
            let Some(name) = p["name"].as_str() else {
                continue;
            };
            let kind = p["type"].as_str().unwrap_or("—").to_owned();
            data.nodes.insert(
                name.to_owned(),
                Node {
                    kind: kind.clone(),
                    udp: p["udp"].as_bool().unwrap_or_default(),
                    delay: None,
                },
            );
            if key == "proxy-groups" {
                data.groups.push(Group {
                    name: name.to_owned(),
                    kind,
                    now: String::new(),
                    fixed: false,
                    members: strings(&p["proxies"]),
                });
            }
        }
    }
    Ok(data)
}
fn parse_providers(kind: ProviderKind, value: &Value) -> Vec<Provider> {
    let mut list: Vec<Provider> = value["providers"]
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(name, p)| {
            // Concord lists every proxy group as a "Compatible" pseudo provider.
            let vehicle = p["vehicleType"].as_str()?;
            if vehicle == "Compatible" {
                return None;
            }
            let count = match kind {
                ProviderKind::Proxy => p["proxies"].as_array().map_or(0, Vec::len),
                ProviderKind::Rule => p["ruleCount"].as_u64().unwrap_or_default() as usize,
            };
            let updated = p["updatedAt"]
                .as_str()
                .filter(|t| !t.starts_with("0001-"))
                .map(|t| t.chars().take(16).collect::<String>().replace('T', " "))
                .unwrap_or_default();
            Some(Provider {
                kind,
                name: name.clone(),
                vehicle: vehicle.to_owned(),
                count,
                updated,
            })
        })
        .collect();
    list.sort_by(|a, b| a.name.cmp(&b.name));
    list
}
fn strings(v: &Value) -> Vec<String> {
    v.as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect()
}
fn snapshot(value: Value, mode: &str) -> Reply {
    let map = value["proxies"].as_object().ok_or(fail())?;
    let mut data = Snapshot {
        mode: mode.to_owned(),
        ..Default::default()
    };
    for (name, p) in map {
        let kind = p["type"].as_str().unwrap_or("—").to_owned();
        let delay = p["history"]
            .as_array()
            .and_then(|h| h.last())
            .and_then(|h| h["delay"].as_u64());
        data.nodes.insert(
            name.clone(),
            Node {
                kind: kind.clone(),
                udp: p["udp"].as_bool().unwrap_or_default(),
                delay,
            },
        );
        if p["all"].is_array() && !p["hidden"].as_bool().unwrap_or_default() {
            data.groups.push(Group {
                name: name.clone(),
                kind,
                fixed: p["fixed"].as_str().is_some_and(|n| !n.is_empty())
                    && matches!(p["type"].as_str(), Some("URLTest" | "Fallback")),
                now: p["now"].as_str().unwrap_or_default().into(),
                members: strings(&p["all"]),
            });
        }
    }
    let order = strings(&map.get("GLOBAL").unwrap_or(&Value::Null)["all"]);
    let ranks: BTreeMap<_, _> = order.iter().enumerate().map(|(i, n)| (n, i)).collect();
    data.groups.sort_by_key(|g| {
        if g.name == "GLOBAL" {
            if mode == "global" { 0 } else { usize::MAX }
        } else {
            ranks.get(&g.name).map_or(usize::MAX - 1, |i| i + 1)
        }
    });
    Ok(data)
}

#[derive(Clone)]
pub struct Controller {
    pub address: SocketAddr,
    pub secret: String,
}
impl Controller {
    // No system proxy, redirects, cookies or user-provided controller URLs.
    pub(crate) fn call(
        &self,
        method: &str,
        path: &str,
        body: Option<Value>,
    ) -> Result<Value, String> {
        let timeout = if path == "/configs" && body.as_ref().is_some_and(|v| v.get("tun").is_some())
        {
            15
        } else {
            2
        };
        self.call_with_timeout(method, path, body, Duration::from_secs(timeout))
    }
    fn call_with_timeout(
        &self,
        method: &str,
        path: &str,
        body: Option<Value>,
        timeout: Duration,
    ) -> Result<Value, String> {
        let body = body.map(|v| v.to_string()).unwrap_or_default();
        let mut socket = TcpStream::connect_timeout(&self.address, Duration::from_millis(400))
            .map_err(|_| fail())?;
        socket.set_read_timeout(Some(timeout)).map_err(|_| fail())?;
        socket
            .set_write_timeout(Some(Duration::from_secs(2)))
            .map_err(|_| fail())?;
        write!(socket,"{method} {path} HTTP/1.0\r\nHost: {}\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",self.address,self.secret,body.len()).map_err(|_|fail())?;
        let mut bytes = Vec::new();
        socket
            .take(16 * 1024 * 1024)
            .read_to_end(&mut bytes)
            .map_err(|_| fail())?;
        let response = std::str::from_utf8(&bytes).map_err(|_| fail())?;
        let (header, payload) = response.split_once("\r\n\r\n").ok_or(fail())?;
        match header.split_whitespace().nth(1) {
            Some("200") => serde_json::from_str(payload).map_err(|_| fail().into()),
            Some("204") => Ok(Value::Null),
            Some("504") => Err(crate::i18n::t().proxy.timeout.into()),
            _ => Err(crate::i18n::t().proxy.not_applied.into()),
        }
    }
    pub fn set_tun(&self, enable: bool) -> Result<(), &'static str> {
        let failure = if enable {
            crate::i18n::t().proxy.tun_start
        } else {
            crate::i18n::t().proxy.tun_stop
        };
        let patch = json!({"tun":{"enable":enable,"device":"ClashLite","auto-route":true}});
        let sent = self.call("PATCH", "/configs", Some(patch));
        let current = self.call("GET", "/configs", None).map_err(|_| failure)?;
        if sent.is_err()
            || current["tun"]["enable"].as_bool() != Some(enable)
            || (enable
                && (current["tun"]["auto-route"] != true
                    || current["tun"]["device"] != "ClashLite"))
        {
            return Err(failure);
        }
        Ok(())
    }
    fn measure(&self, group: &str, url: &str, ms: u64) -> Result<Value, String> {
        let count = self.call("GET", "/proxies", None)?["proxies"][group]["all"]
            .as_array()
            .ok_or(crate::i18n::t().proxy.group_changed)?
            .len();
        let path = format!(
            "/group/{}/delay?url={}&timeout={ms}",
            segment(group),
            segment(url)
        );
        self.call_with_timeout("GET", &path, None, group_timeout(count, ms))
    }
    pub fn test_node(&self, node: &str, probe: Probe) -> Result<(), String> {
        self.measure_node(node, probe.url, probe.ms)
    }
    fn measure_node(&self, node: &str, url: &str, ms: u64) -> Result<(), String> {
        let path = format!(
            "/proxies/{}/delay?url={}&timeout={ms}",
            segment(node),
            segment(url)
        );
        self.call_with_timeout("GET", &path, None, Duration::from_millis(ms + 2500))
            .map(|_| ())
    }
    pub fn test_delay(&self, group: &str, probe: Probe) -> Result<(), String> {
        self.measure(group, probe.url, probe.ms).map(|_| ())
    }
    pub fn providers(&self) -> Reply {
        let mut all = Vec::new();
        for kind in [ProviderKind::Proxy, ProviderKind::Rule] {
            let value = self
                .call("GET", kind.path(), None)
                .map_err(|_| crate::i18n::t().proxy.providers_failed)?;
            all.extend(parse_providers(kind, &value));
        }
        Ok(Snapshot {
            providers: Some(all),
            ..Default::default()
        })
    }
    /// Asks the core to download one provider again. The core verifies the content.
    pub fn update_provider(&self, kind: ProviderKind, name: &str) -> Reply {
        self.call_with_timeout(
            "PUT",
            &format!("{}/{}", kind.path(), segment(name)),
            None,
            Duration::from_secs(45),
        )
        .map_err(|_| crate::i18n::t().proxy.provider_update_failed(name))?;
        self.providers()
    }
    fn select(&self, group: &str, node: &str) -> Result<(), String> {
        self.call(
            "PUT",
            &format!("/proxies/{}", segment(group)),
            Some(json!({"name":node})),
        )?;
        Ok(())
    }
    pub fn apply(&self, request: Request, mode: &mut String) -> Reply {
        match request {
            Request::Refresh => {}
            Request::Mode(next) => {
                if !matches!(next.as_str(), "rule" | "global" | "direct") {
                    return Err(crate::i18n::t().proxy.invalid_mode.into());
                }
                self.call("PATCH", "/configs", Some(json!({"mode":next})))?;
                *mode = next;
            }
            Request::Select(group, node) => {
                self.select(&group, &node)?;
            }
            Request::Unpin(group) => {
                self.call("DELETE", &format!("/proxies/{}", segment(&group)), None)?;
            }
            Request::Providers => return self.providers(),
            Request::UpdateProvider(kind, name) => return self.update_provider(kind, &name),
            Request::NodeDelay(node) => self.test_node(&node, Probe::default())?,
            Request::Delay(group) => {
                self.test_delay(&group, Probe::default())?;
            }
        }
        snapshot(self.call("GET", "/proxies", None)?, mode)
    }
}
pub(crate) fn segment(name: &str) -> String {
    percent_encoding::utf8_percent_encode(name, percent_encoding::NON_ALPHANUMERIC).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn delay_budget_covers_every_batch() {
        for (nodes, ms) in [(1, 6000), (10, 6000), (11, 9500), (25, 13000), (99, 37500)] {
            assert_eq!(group_timeout(nodes, 3500), Duration::from_millis(ms));
        }
        assert_eq!(Probe::new(ProbeTarget::Apple, 50).ms, 1000);
        assert_eq!(Probe::new(ProbeTarget::Apple, 60000).ms, 10000);
        assert_eq!(Probe::default().url, "https://www.gstatic.com/generate_204");
    }

    #[test]
    #[ignore = "requires packaged Concord and three slow local probe batches"]
    fn live_slow_group() {
        use std::io::BufRead;
        use std::net::TcpListener;
        use std::thread;
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = server.local_addr().unwrap().port();
        let dir = tempfile::tempdir().unwrap();
        let files = crate::core::Files {
            exe: std::env::var_os("CLASHLITE_TEST_EXE").unwrap().into(),
            ..Default::default()
        };
        let names: Vec<_> = (0..25).map(|i| format!("n{i}")).collect();
        let nodes: Vec<_> = names
            .iter()
            .map(|name| {
                json!({
                    "name":name, "type":"http", "server":"127.0.0.1","port":port
                })
            })
            .collect();
        let local = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let raw = json!({
            "mixed-port":local, "proxies":nodes,
            "proxy-groups":[{"name":"G","type":"select","proxies":names}],
            "rules":["MATCH,REJECT"]
        });
        let mut c =
            crate::core::Core::start_raw(&files, dir.path(), None, &raw.to_string()).unwrap();
        server.set_nonblocking(true).unwrap();
        let done = std::sync::atomic::AtomicBool::new(false);
        thread::scope(|scope| {
            scope.spawn(|| {
                let start = std::time::Instant::now();
                while !done.load(std::sync::atomic::Ordering::Relaxed)
                    && start.elapsed().as_secs() < 16
                {
                    let Ok((socket, _)) = server.accept() else {
                        thread::sleep(Duration::from_millis(5));
                        continue;
                    };
                    scope.spawn(move || {
                        socket.set_nonblocking(false).unwrap();
                        socket
                            .set_read_timeout(Some(Duration::from_secs(3)))
                            .unwrap();
                        let mut reader = std::io::BufReader::new(socket);
                        for _ in 0..2 {
                            let mut line = String::new();
                            if reader.read_line(&mut line).unwrap() == 0 {
                                return;
                            }
                            let connect = line.starts_with("CONNECT ");
                            loop {
                                line.clear();
                                if reader.read_line(&mut line).unwrap() == 0 {
                                    return;
                                }
                                if line.trim().is_empty() {
                                    break;
                                }
                            }
                            if connect {
                                reader
                                    .get_mut()
                                    .write_all(b"HTTP/1.1 200 OK\r\n\r\n")
                                    .unwrap();
                            } else {
                                thread::sleep(Duration::from_millis(2250));
                                reader
                                    .get_mut()
                                    .write_all(
                                        b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n",
                                    )
                                    .unwrap();
                                return;
                            }
                        }
                    });
                }
            });
            let api = c.controller.clone();
            let worker =
                scope.spawn(move || api.measure("G", "http://127.0.0.1:80/generate_204", 3500));
            thread::sleep(Duration::from_millis(500));
            c.controller
                .apply(Request::Select("G".into(), "n7".into()), &mut c.mode)
                .unwrap();
            c.controller
                .apply(Request::Mode("global".into()), &mut c.mode)
                .unwrap();
            let scores = worker.join().unwrap();
            done.store(true, std::sync::atomic::Ordering::Relaxed);
            assert_eq!(scores.unwrap().as_object().unwrap().len(), 25);
            let fresh = c.controller.apply(Request::Refresh, &mut c.mode).unwrap();
            assert_eq!(fresh.mode, "global");
            assert_eq!(
                fresh.groups.iter().find(|g| g.name == "G").unwrap().now,
                "n7"
            );
        });
    }
    #[test]
    fn mock_tun_patch_and_readback() {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let controller = Controller {
            address: server.local_addr().unwrap(),
            secret: "test".into(),
        };
        let peer = std::thread::spawn(move || {
            for enabled in [true, false] {
                for patch in [true, false] {
                    let (mut socket, _) = server.accept().unwrap();
                    let mut request = String::new();
                    use std::io::BufRead;
                    let mut reader = std::io::BufReader::new(&mut socket);
                    let mut size = 0;
                    loop {
                        let mut line = String::new();
                        assert_ne!(reader.read_line(&mut line).unwrap(), 0);
                        if line == "\r\n" {
                            break;
                        }
                        if let Some(v) = line.strip_prefix("Content-Length: ") {
                            size = v.trim().parse::<usize>().unwrap();
                        }
                        request.push_str(&line);
                    }
                    let mut body = vec![0; size];
                    reader.read_exact(&mut body).unwrap();
                    assert!(request.contains("Authorization: Bearer test"));
                    let expected =
                        json!({"tun":{"device":"ClashLite","enable":enabled,"auto-route":true}});
                    if patch {
                        assert!(request.starts_with("PATCH /configs "));
                        assert_eq!(serde_json::from_slice::<Value>(&body).unwrap(), expected);
                        write!(socket, "HTTP/1.0 204 No Content\r\n\r\n").unwrap();
                    } else {
                        assert!(request.starts_with("GET /configs "));
                        write!(socket, "HTTP/1.0 200 OK\r\n\r\n{expected}").unwrap();
                    }
                }
            }
        });
        controller.set_tun(true).unwrap();
        controller.set_tun(false).unwrap();
        peer.join().unwrap();
    }
    #[test]
    fn rules_sent_only_for_rule_view() {
        let f = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(
            f.path(),
            "rules: ['PROCESS-NAME,app.exe,DIRECT','GEOSITE,github,DIRECT']\nsecret: private-token",
        )
        .unwrap();
        assert!(preview(f.path()).unwrap().rules.is_none());
        let data = read_profile(f.path(), true).unwrap();
        assert_eq!(data.rules.as_ref().unwrap().len(), 2);
        assert!(
            !serde_json::to_string(&data)
                .unwrap()
                .contains("private-token")
        );
    }
    #[test]
    fn preview_never_forwards_server_or_password() {
        let f = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(f.path(),"proxies: [{name: A, type: ss, server: private.example, password: private-token}]\nproxy-groups: [{name: G, type: select, proxies: [A]}]").unwrap();
        let data = preview(f.path()).unwrap();
        assert_eq!(data.groups[0].members, ["A"]);
        assert!(!serde_json::to_string(&data).unwrap().contains("private"));
        assert_eq!(segment("a /?#"), "a%20%2F%3F%23");
    }
    #[test]
    #[ignore = "requires packaged core"]
    fn live_proxy_controls() {
        use crate::core::{Core, Files};
        let dir = tempfile::tempdir().unwrap();
        let mut files = Files {
            exe: std::env::var_os("CLASHLITE_TEST_EXE").unwrap().into(),
            yaml: dir.path().join("test.yaml"),
            ..Default::default()
        };
        std::fs::write(&files.yaml,"mode: rule\nproxy-groups: [{name: '手动 A', type: select, proxies: [DIRECT, REJECT]}]\nrules: ['MATCH,DIRECT']").unwrap();
        files.prefs.secure_dns = true;
        files.prefs.mixed_port = std::num::NonZeroU16::new(
            std::net::TcpListener::bind(("127.0.0.1", 0))
                .unwrap()
                .local_addr()
                .unwrap()
                .port(),
        );
        let mut c = Core::start(&files, dir.path()).unwrap();
        let state = c.controller.call("GET", "/configs", None).unwrap();
        assert_eq!(state["tun"]["enable"], false);
        assert_eq!(state["tun"]["auto-detect-interface"], true);
        // The real core is never asked to enable the driver in tests.
        c.controller.set_tun(false).unwrap();
        let data = c.controller.apply(Request::Refresh, &mut c.mode).unwrap();
        assert_eq!(
            data.groups
                .iter()
                .find(|g| g.name == "手动 A")
                .unwrap()
                .members,
            ["DIRECT", "REJECT"]
        );
        let data = c
            .controller
            .apply(
                Request::Select("手动 A".into(), "REJECT".into()),
                &mut c.mode,
            )
            .unwrap();
        assert_eq!(
            data.groups.iter().find(|g| g.name == "手动 A").unwrap().now,
            "REJECT"
        );
        // Exercise latency using only a temporary loopback endpoint.
        let local = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let addr = local.local_addr().unwrap();
        local.set_nonblocking(true).unwrap();
        let server = std::thread::spawn(move || {
            let mut hits = 0;
            let start = std::time::Instant::now();
            while start.elapsed() < Duration::from_secs(5) {
                if let Ok((mut sock, _)) = local.accept() {
                    sock.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
                    let mut buf = [0; 2048];
                    if sock.read(&mut buf).unwrap_or(0) > 0 {
                        std::thread::sleep(Duration::from_millis(10));
                        let _ =
                            sock.write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n");
                        hits += 1;
                        if hits == 2 {
                            return;
                        }
                    }
                }
                std::thread::sleep(Duration::from_millis(10))
            }
            panic!("local delay probe not received")
        });
        let delays = c
            .controller
            .measure("手动 A", &format!("http://{addr}/test"), 3500)
            .unwrap();
        c.controller
            .measure_node("DIRECT", &format!("http://{addr}/node"), 3500)
            .unwrap();
        server.join().unwrap();
        assert!(delays["DIRECT"].as_u64().unwrap() > 0);
        let state = c.controller.call("GET", "/configs", None).unwrap();
        assert_eq!(state["tun"]["enable"], false);
        assert_eq!(state["tun"]["auto-detect-interface"], true);
        // The real core is never asked to enable the driver in tests.
        c.controller.set_tun(false).unwrap();
        let data = c.controller.apply(Request::Refresh, &mut c.mode).unwrap();
        assert!(data.nodes["DIRECT"].delay.unwrap() > 0);
        for m in ["global", "direct", "rule"] {
            c.controller
                .apply(Request::Mode(m.into()), &mut c.mode)
                .unwrap();
            assert_eq!(
                c.controller.call("GET", "/configs", None).unwrap()["mode"]
                    .as_str()
                    .unwrap()
                    .to_ascii_lowercase(),
                m
            );
        }
    }
}
