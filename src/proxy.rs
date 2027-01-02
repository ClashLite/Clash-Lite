use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    io::{ErrorKind, Read, Write},
    net::{SocketAddr, TcpStream},
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};

pub mod members;

/// Outbound mode understood by Concord.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProxyMode {
    #[default]
    Rule,
    Global,
    Direct,
}
impl ProxyMode {
    pub const ALL: [Self; 3] = [Self::Rule, Self::Global, Self::Direct];
    /// Profiles may spell the mode in any case.
    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|m| m.as_str().eq_ignore_ascii_case(text))
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Rule => "rule",
            Self::Global => "global",
            Self::Direct => "direct",
        }
    }
    pub fn label(self) -> &'static str {
        let m = &crate::i18n::t().mode;
        match self {
            Self::Rule => m.rule,
            Self::Global => m.global,
            Self::Direct => m.direct,
        }
    }
}
/// Concord's built-in group, meaningful only in global mode.
pub const GLOBAL: &str = "GLOBAL";

#[derive(Clone, Serialize, Deserialize)]
pub enum Request {
    Refresh,
    Mode(ProxyMode),
    Select(String, String),
    Delay(String),
    NodeDelay(String),
    CancelDelay,
    ToggleFavorite(String),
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
    fn label(self) -> &'static str {
        let groups = &crate::i18n::t().groups;
        match self {
            Self::Proxy => groups.proxy_provider,
            Self::Rule => groups.rule_provider,
        }
    }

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
impl Provider {
    pub fn empty_remote(&self) -> bool {
        self.vehicle == "HTTP" && self.count == 0
    }

    pub fn warning(list: &[Provider]) -> Option<&'static str> {
        list.iter()
            .any(|source| source.kind == ProviderKind::Rule && source.empty_remote())
            .then(|| crate::i18n::t().groups.empty_rule_notice)
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Node {
    pub kind: String,
    pub udp: bool,
    pub delay: Option<u64>,
}

impl Node {
    /// Concord advertises these alongside proxies. Names alone are ambiguous:
    /// a subscription can contain a real server called COMPATIBLE.
    pub fn is_internal_policy(&self) -> bool {
        matches!(self.kind.as_str(), "Compatible" | "PassRule")
    }

    /// A concrete proxy, excluding controller policies and group aliases.
    pub fn is_endpoint(&self) -> bool {
        !self.is_internal_policy()
            && !matches!(
                self.kind.as_str(),
                "Direct"
                    | "Reject"
                    | "RejectDrop"
                    | "Reject-Drop"
                    | "—"
                    | "Pass"
                    | "Selector"
                    | "Fallback"
                    | "URLTest"
                    | "LoadBalance"
                    | "Relay"
                    | "direct"
                    | "reject"
                    | "reject-drop"
                    | "pass"
                    | "select"
                    | "fallback"
                    | "url-test"
                    | "load-balance"
                    | "relay"
                    | ""
            )
    }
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
    /// A profile preference only. Concord revalidates membership on restore.
    pub fn can_preselect(&self) -> bool {
        matches!(self.kind.as_str(), "select" | "url-test" | "fallback")
    }
    pub fn can_pin(&self) -> bool {
        matches!(
            self.kind.as_str(),
            "URLTest" | "Fallback" | "url-test" | "fallback"
        )
    }
    /// Whether the group applies under `mode`; GLOBAL is hidden outside global mode.
    pub fn shown(&self, mode: ProxyMode) -> bool {
        self.name != GLOBAL || mode == ProxyMode::Global
    }
}
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Snapshot {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rules: Option<Arc<Vec<crate::routing::Rule>>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub providers: Option<Vec<Provider>>,
    // Service-only metadata. A failed provider operation must never be
    // mistaken for a failed proxy-group read (or cleared by a successful one).
    #[serde(skip)]
    pub provider_error: Option<String>,
    #[serde(skip)]
    pub provider_update: bool,
    pub groups: Vec<Group>,
    /// Offline-only expansions. Never serialized or applied as a manual configuration.
    #[serde(skip)]
    pub local_groups: BTreeMap<String, members::LocalGroup>,
    /// The controller may keep a manual pin while routing through a healthy
    /// fallback. Keep the preference distinct from Group::now (live traffic).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub fixed_targets: BTreeMap<String, String>,
    pub nodes: BTreeMap<String, Node>,
    pub mode: ProxyMode,
}

impl Snapshot {
    pub(crate) fn is_provider_reply(&self) -> bool {
        self.providers.is_some() || self.provider_error.is_some()
    }

    /// Trims deserialization over-allocation before a snapshot is stored long-term.
    pub fn shrink_to_fit(&mut self) {
        self.groups.shrink_to_fit();
        for g in &mut self.groups {
            g.name.shrink_to_fit();
            g.kind.shrink_to_fit();
            g.now.shrink_to_fit();
            g.members.shrink_to_fit();
            for m in &mut g.members {
                m.shrink_to_fit();
            }
        }
        for node in self.nodes.values_mut() {
            node.kind.shrink_to_fit();
        }
    }
}

/// Display path for the current mode. Keep a bounded partial path even if a
/// malformed profile contains a circular group reference.
pub fn exit_node(snapshot: &Snapshot, mode: ProxyMode) -> Option<(Vec<String>, String)> {
    let first = match mode {
        ProxyMode::Direct => return None,
        ProxyMode::Rule => snapshot.groups.iter().find(|g| g.shown(mode)),
        ProxyMode::Global => snapshot.groups.iter().find(|g| g.name == GLOBAL),
    }?;
    selection_path(snapshot, first)
}

/// Only resolved leaves can be used for routing and the active VPN notification.
pub fn resolve_exit(snapshot: &Snapshot, first: &Group) -> Option<(Vec<String>, String)> {
    selection_path(snapshot, first)
        .filter(|(_, leaf)| !snapshot.groups.iter().any(|g| g.name == *leaf))
}

fn selection_path(snapshot: &Snapshot, first: &Group) -> Option<(Vec<String>, String)> {
    let mut path = vec![first.name.clone()];
    let mut now = first.now.clone();
    while let Some(next) = snapshot.groups.iter().find(|g| g.name == now) {
        if path.len() > 8 || path.contains(&next.name) {
            break;
        }
        path.push(next.name.clone());
        now = next.now.clone();
    }
    (!now.is_empty()).then_some((path, now))
}

#[derive(Default, Clone, Serialize, Deserialize)]
pub struct Choices {
    pub mode: Option<String>,
    pinned: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub favorites: std::collections::BTreeSet<String>,
}
impl Choices {
    pub fn record(&mut self, request: Request) -> bool {
        match request {
            Request::Mode(mode) => {
                self.mode = Some(mode.as_str().into());
            }
            Request::Select(group, node) => {
                self.pinned.insert(group, node);
            }
            Request::Unpin(group) => {
                self.pinned.remove(&group);
            }
            Request::ToggleFavorite(node) => {
                if !self.favorites.remove(&node) {
                    self.favorites.insert(node);
                }
            }
            _ => return false,
        }
        true
    }
    /// The saved mode, ignoring values this version does not know.
    pub fn saved_mode(&self) -> Option<ProxyMode> {
        self.mode.as_deref().and_then(ProxyMode::parse)
    }
    // Populate only saved, still-listed choices. An untested automatic group
    // must never look as though Concord has already selected a healthy exit.
    pub(crate) fn restore_preview(&self, snapshot: &mut Snapshot) {
        if let Some(mode) = self.saved_mode() {
            snapshot.mode = mode;
        }
        snapshot.fixed_targets.clear();
        for i in 0..snapshot.groups.len() {
            let group = &snapshot.groups[i];
            if !group.can_preselect() {
                continue;
            }
            let chosen = self
                .pinned
                .get(&group.name)
                .filter(|node| snapshot.listed_members(group).any(|member| member == *node));
            let group = &mut snapshot.groups[i];
            group.now = chosen.cloned().unwrap_or_default();
            group.fixed = group.can_pin() && chosen.is_some();
            if group.fixed {
                snapshot
                    .fixed_targets
                    .insert(group.name.clone(), group.now.clone());
            }
        }
    }

    pub fn restore(&self, controller: &Controller, mode: ProxyMode) -> Result<(), &'static str> {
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
/// Concord exposes a hidden GLOBAL selector whose initial choice is DIRECT.
/// Link it to the subscription group so future changes in that group follow
/// through. An explicit GLOBAL choice, including DIRECT, takes precedence.
fn global_binding<'a>(
    snapshot: &'a Snapshot,
    choices: Option<&Choices>,
) -> Option<(&'a Group, &'a str)> {
    let global = snapshot
        .groups
        .iter()
        .find(|g| g.name == GLOBAL && g.selectable())?;
    let member = |name: &str| {
        global
            .members
            .iter()
            .find(|n| n.as_str() == name && n.as_str() != GLOBAL)
    };
    if let Some(saved) = choices.and_then(|c| c.pinned.get(GLOBAL)) {
        // A missing explicit choice must never silently turn into DIRECT.
        return member(saved).map(|n| (global, n.as_str()));
    }
    let available = |name: &str| snapshot.nodes.get(name).is_some_and(Node::is_endpoint);
    let usable = |g: &&Group| {
        g.name != GLOBAL
            && member(&g.name).is_some()
            && resolve_exit(snapshot, g).is_some_and(|(_, leaf)| {
                // A user-selected blocking policy must not be replaced by a
                // reachable server when switching modes or restoring a session.
                available(&leaf)
                    || (choices.and_then(|c| c.pinned.get(&g.name)) == Some(&g.now)
                        && snapshot.nodes.get(&leaf).is_some_and(|n| {
                            matches!(n.kind.as_str(), "Reject" | "RejectDrop" | "Reject-Drop")
                        }))
            })
    };
    // Respect an already active selection when reconnecting to a running core.
    if let Some(current) = member(&global.now)
        && (available(current)
            || snapshot
                .groups
                .iter()
                .find(|g| g.name == *current)
                .as_ref()
                .is_some_and(usable))
    {
        return Some((global, current));
    }
    let target = snapshot
        .groups
        .iter()
        .find(|g| g.selectable() && usable(g))
        .or_else(|| snapshot.groups.iter().find(usable))
        .map(|g| g.name.as_str())
        .or_else(|| {
            global
                .members
                .iter()
                .find(|n| available(n) && !matches!(n.as_str(), "REJECT" | "REJECT-DROP" | "PASS"))
                .map(String::as_str)
        })?;
    Some((global, target))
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

// Keep failure diagnostics strictly free of secrets, subscription URLs/paths,
// group/node names, and response bodies.
fn format_diag(
    summary: &str,
    op: &str,
    stage: &str,
    elapsed: Duration,
    status: Option<u16>,
    count: Option<usize>,
) -> String {
    let mut meta = format!("op={op} stage={stage} elapsed={}ms", elapsed.as_millis());
    if let Some(code) = status {
        meta.push_str(&format!(" status={code}"));
    }
    if let Some(n) = count {
        meta.push_str(&format!(" count={n}"));
    }
    crate::i18n::t().proxy.diag(summary, meta)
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
    // Resolve inherited fields exactly like the core. Preserve the single-pass
    // JSON projection for ordinary files with no YAML merge keys.
    let parse_error = || crate::i18n::t().proxy.parse_failed;
    let mut value: Value = if buf.windows(2).any(|key| key == b"<<") {
        let text = std::str::from_utf8(&buf).map_err(|_| parse_error())?;
        let merged = crate::core::merged_profile(text).map_err(|_| parse_error())?;
        serde_json::to_value(merged).map_err(|_| parse_error())?
    } else {
        serde_yaml::from_slice(&buf).map_err(|_| parse_error())?
    };
    drop(buf);
    let mut local_names = None;
    let mut data = Snapshot {
        rules: rules.then(|| Arc::new(crate::routing::imported_owned(&mut value))),
        mode: value["mode"]
            .as_str()
            .and_then(ProxyMode::parse)
            .unwrap_or_default(),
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
                if !rules && (p["include-all"] == true || p["include-all-proxies"] == true) {
                    let names = local_names.get_or_insert_with(|| {
                        value["proxies"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(|proxy| proxy["name"].as_str())
                            .filter(|name| data.nodes.get(*name).is_some_and(Node::is_endpoint))
                            .map(str::to_owned)
                            .collect::<std::sync::Arc<[String]>>()
                    });
                    if !names.is_empty() {
                        data.local_groups
                            .insert(name.to_owned(), members::LocalGroup::new(p, names));
                    }
                }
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
fn snapshot(value: Value, mode: ProxyMode) -> Reply {
    let map = value["proxies"].as_object().ok_or_else(|| {
        format_diag(
            crate::i18n::t().proxy.diag_parse,
            "refresh",
            "parse",
            Duration::ZERO,
            Some(200),
            None,
        )
    })?;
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
        if p["all"].is_array()
            && ((name == GLOBAL && mode == ProxyMode::Global)
                || !p["hidden"].as_bool().unwrap_or_default())
        {
            let pinned = p["fixed"]
                .as_str()
                .filter(|n| !n.is_empty() && matches!(kind.as_str(), "URLTest" | "Fallback"));
            if let Some(target) = pinned {
                data.fixed_targets.insert(name.clone(), target.to_owned());
            }
            data.groups.push(Group {
                name: name.clone(),
                kind,
                fixed: pinned.is_some(),
                now: p["now"].as_str().unwrap_or_default().into(),
                members: strings(&p["all"]),
            });
        }
    }
    let order = strings(&map.get(GLOBAL).unwrap_or(&Value::Null)["all"]);
    let ranks: BTreeMap<_, _> = order.iter().enumerate().map(|(i, n)| (n, i)).collect();
    data.groups.sort_by_key(|g| {
        if g.name == GLOBAL {
            if mode == ProxyMode::Global {
                0
            } else {
                usize::MAX
            }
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
        let op = match (method, path) {
            ("GET", "/proxies") => "refresh",
            ("PUT", p) if p.starts_with("/proxies/") => "select",
            ("DELETE", p) if p.starts_with("/proxies/") => "unpin",
            ("PATCH", "/configs") => "mode",
            _ => "controller",
        };
        self.call_with_timeout(op, method, path, body, Duration::from_secs(timeout), None)
    }
    pub(crate) fn call_raw(&self, method: &str, path: &str) -> Result<Option<String>, String> {
        self.call_raw_with_timeout(
            "controller",
            method,
            path,
            None,
            Duration::from_secs(2),
            None,
        )
    }
    fn call_with_timeout(
        &self,
        op: &str,
        method: &str,
        path: &str,
        body: Option<Value>,
        timeout: Duration,
        count: Option<usize>,
    ) -> Result<Value, String> {
        let started = Instant::now();
        match self.call_raw_with_timeout(op, method, path, body, timeout, count)? {
            Some(payload) => serde_json::from_str(&payload).map_err(|_| {
                format_diag(
                    crate::i18n::t().proxy.diag_parse,
                    op,
                    "parse",
                    started.elapsed(),
                    Some(200),
                    count,
                )
            }),
            None => Ok(Value::Null),
        }
    }
    fn call_raw_with_timeout(
        &self,
        op: &str,
        method: &str,
        path: &str,
        body: Option<Value>,
        timeout: Duration,
        count: Option<usize>,
    ) -> Result<Option<String>, String> {
        let started = Instant::now();
        let body = body.map(|v| v.to_string()).unwrap_or_default();
        let mut socket = TcpStream::connect_timeout(&self.address, Duration::from_millis(400))
            .map_err(|_| {
                format_diag(
                    crate::i18n::t().proxy.diag_connect,
                    op,
                    "connect",
                    started.elapsed(),
                    None,
                    count,
                )
            })?;
        let _ = socket.set_nodelay(true);
        socket.set_read_timeout(Some(timeout)).map_err(|_| {
            format_diag(
                crate::i18n::t().proxy.diag_write,
                op,
                "write",
                started.elapsed(),
                None,
                count,
            )
        })?;
        socket
            .set_write_timeout(Some(Duration::from_secs(2)))
            .map_err(|_| {
                format_diag(
                    crate::i18n::t().proxy.diag_write,
                    op,
                    "write",
                    started.elapsed(),
                    None,
                    count,
                )
            })?;
        use std::fmt::Write as _;
        let mut req = String::with_capacity(192 + path.len() + self.secret.len() + body.len());
        let _ = write!(
            req,
            "{method} {path} HTTP/1.0\r\nHost: {}\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            self.address,
            self.secret,
            body.len()
        );
        socket.write_all(req.as_bytes()).map_err(|_| {
            format_diag(
                crate::i18n::t().proxy.diag_write,
                op,
                "write",
                started.elapsed(),
                None,
                count,
            )
        })?;
        let mut bytes = Vec::with_capacity(8192);
        socket
            .take(16 * 1024 * 1024)
            .read_to_end(&mut bytes)
            .map_err(|e| {
                if matches!(e.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock) {
                    let msg = if op == "delay" {
                        crate::i18n::t().proxy.diag_delay_timeout
                    } else {
                        crate::i18n::t().proxy.diag_timeout
                    };
                    format_diag(msg, op, "read_timeout", started.elapsed(), None, count)
                } else {
                    format_diag(
                        crate::i18n::t().proxy.diag_read,
                        op,
                        "read",
                        started.elapsed(),
                        None,
                        count,
                    )
                }
            })?;
        let response = std::str::from_utf8(&bytes).map_err(|_| {
            format_diag(
                crate::i18n::t().proxy.diag_parse,
                op,
                "parse",
                started.elapsed(),
                None,
                count,
            )
        })?;
        let (header, payload) = response.split_once("\r\n\r\n").ok_or_else(|| {
            format_diag(
                crate::i18n::t().proxy.diag_parse,
                op,
                "parse",
                started.elapsed(),
                None,
                count,
            )
        })?;
        let status = header
            .split_whitespace()
            .nth(1)
            .and_then(|s| s.parse::<u16>().ok());
        // Never propagate provider URLs, arbitrary names or raw Concord diagnostics.
        if op == "provider_update" && !matches!(status, Some(200 | 204)) {
            let message = serde_json::from_str::<Value>(payload).unwrap_or_default();
            let msg = message["message"].as_str().unwrap_or_default();
            return Err(match (status, msg) {
                (Some(504), _) | (_, "context deadline exceeded") => "timeout",
                (_, "file doesn't have any proxy") => "empty",
                (_, text) if text.starts_with("length limit exceeded (limit ") => "limit",
                _ => "failed",
            }
            .to_owned());
        }
        match status {
            Some(200) => Ok(Some(payload.to_owned())),
            Some(204) => Ok(None),
            Some(401 | 403) => Err(format_diag(
                crate::i18n::t().proxy.diag_auth,
                op,
                "http_status",
                started.elapsed(),
                status,
                count,
            )),
            Some(504) => Err(format_diag(
                if op == "node_delay" {
                    crate::i18n::t().proxy.diag_node_timeout
                } else {
                    crate::i18n::t().proxy.diag_group_timeout
                },
                op,
                "http_status",
                started.elapsed(),
                Some(504),
                count,
            )),
            Some(code) => Err(format_diag(
                match op {
                    "node_delay" => crate::i18n::t().proxy.diag_node_failed,
                    "delay" => crate::i18n::t().proxy.diag_group_failed,
                    _ => crate::i18n::t().proxy.not_applied,
                },
                op,
                "http_status",
                started.elapsed(),
                Some(code),
                count,
            )),
            None => Err(format_diag(
                crate::i18n::t().proxy.diag_parse,
                op,
                "parse",
                started.elapsed(),
                None,
                count,
            )),
        }
    }
    #[cfg(any(not(target_os = "macos"), test))]
    pub fn set_tun(&self, enable: bool) -> Result<(), &'static str> {
        let failure = if enable {
            crate::i18n::t().proxy.tun_start
        } else {
            crate::i18n::t().proxy.tun_stop
        };
        // Concord rejects runtime changes to auto-detect-interface, strict-route
        // and dns-hijack. The generated startup configuration already sets them.
        let patch = json!({
            "tun": {
                "enable": enable,
                "device": "ClashLite",
                "auto-route": true,
                "stack": "mixed"
            }
        });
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
        let started = Instant::now();
        let count = self.call_with_timeout(
            "delay",
            "GET",
            "/proxies",
            None,
            Duration::from_secs(2),
            None,
        )?["proxies"][group]["all"]
            .as_array()
            .ok_or_else(|| {
                format_diag(
                    crate::i18n::t().proxy.group_changed,
                    "delay",
                    "group_lookup",
                    started.elapsed(),
                    Some(200),
                    None,
                )
            })?
            .len();
        let path = format!(
            "/group/{}/delay?url={}&timeout={ms}",
            segment(group),
            segment(url)
        );
        self.call_with_timeout(
            "delay",
            "GET",
            &path,
            None,
            group_timeout(count, ms),
            Some(count),
        )
    }
    pub fn test_node(&self, node: &str, probe: Probe) -> Result<(), String> {
        self.measure_node(node, probe.url, probe.ms)
    }
    pub fn measure_node_delay(&self, node: &str, probe: Probe) -> Result<u64, String> {
        let path = format!(
            "/proxies/{}/delay?url={}&timeout={}",
            segment(node),
            segment(probe.url),
            probe.ms
        );
        let value = self.call_with_timeout(
            "node_delay",
            "GET",
            &path,
            None,
            Duration::from_millis(probe.ms + 2500),
            None,
        )?;
        Ok(value["delay"].as_u64().unwrap_or(0))
    }
    fn measure_node(&self, node: &str, url: &str, ms: u64) -> Result<(), String> {
        let path = format!(
            "/proxies/{}/delay?url={}&timeout={ms}",
            segment(node),
            segment(url)
        );
        self.call_with_timeout(
            "node_delay",
            "GET",
            &path,
            None,
            Duration::from_millis(ms + 2500),
            None,
        )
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
        let mut reply = self.refresh_provider(kind, name)?;
        match reply.provider_error.take() {
            Some(error) => Err(error),
            None => Ok(reply),
        }
    }

    /// The controller can accept a response yet install an empty rule set.
    /// Report the issue and actual counts together instead of presenting stale rules.
    pub(crate) fn refresh_provider(&self, kind: ProviderKind, name: &str) -> Reply {
        self.call_with_timeout(
            "provider_update",
            "PUT",
            &format!("{}/{}", kind.path(), segment(name)),
            None,
            Duration::from_secs(45),
            None,
        )
        .map_err(|reason| {
            let text = &crate::i18n::t().proxy;
            match reason.as_str() {
                "timeout" => text.provider_timeout(kind.label()),
                "limit" => text.provider_limit(kind.label()),
                "empty" => text.provider_empty(kind.label()),
                _ => text.provider_update_failed(kind.label()),
            }
        })?;
        let mut snapshot = self.providers()?;
        let provider = snapshot
            .providers
            .as_ref()
            .and_then(|items| items.iter().find(|p| p.kind == kind && p.name == name));
        if provider.is_none_or(|p| p.count == 0) {
            snapshot.provider_error = Some(crate::i18n::t().proxy.provider_empty(kind.label()));
        }
        Ok(snapshot)
    }
    fn select(&self, group: &str, node: &str) -> Result<(), String> {
        self.call(
            "PUT",
            &format!("/proxies/{}", segment(group)),
            Some(json!({"name":node})),
        )?;
        Ok(())
    }
    pub(crate) fn bind_global(&self, choices: Option<&Choices>) -> Result<(), &'static str> {
        let strings = &crate::i18n::t().proxy;
        let value = self.call("GET", "/proxies", None).map_err(|_| fail())?;
        let before = snapshot(value, ProxyMode::Global).map_err(|_| fail())?;
        let (group, target) = global_binding(&before, choices).ok_or_else(|| {
            if choices.is_some_and(|c| c.pinned.contains_key(GLOBAL)) {
                strings.restore_failed
            } else {
                strings.global_unavailable
            }
        })?;
        if group.now != target {
            self.select(GLOBAL, target)
                .map_err(|_| strings.restore_failed)?;
            // A successful PUT alone does not prove that the active selector changed.
            let current = self
                .call("GET", "/proxies/GLOBAL", None)
                .map_err(|_| fail())?;
            if current["now"].as_str() != Some(target) {
                return Err(strings.restore_failed);
            }
        }
        Ok(())
    }

    pub(crate) fn apply_for_profile(
        &self,
        request: Request,
        mode: &mut ProxyMode,
        choices: Option<&Choices>,
    ) -> Reply {
        if matches!(request, Request::Mode(ProxyMode::Global)) {
            self.bind_global(choices)?;
        }
        self.apply(request, mode)
    }

    pub fn apply(&self, request: Request, mode: &mut ProxyMode) -> Reply {
        match request {
            Request::Refresh => {}
            Request::Mode(next) => {
                self.call("PATCH", "/configs", Some(json!({"mode":next.as_str()})))?;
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
            Request::CancelDelay | Request::ToggleFavorite(_) => {}
        }
        snapshot(self.call("GET", "/proxies", None)?, *mode)
    }
}
pub(crate) fn segment(name: &str) -> String {
    percent_encoding::utf8_percent_encode(name, percent_encoding::NON_ALPHANUMERIC).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn global_binding_skips_control_targets_and_recursive_groups() {
        let input = json!({"proxies":{
            "GLOBAL":{"type":"Selector","hidden":true,"all":["Block","Loop","Zero","Route","A"],"now":"DIRECT"},
            "Block":{"type":"Selector","all":["Zero"],"now":"Zero"},
            "Zero":{"type":"Reject"},
            "Loop":{"type":"Selector","all":["Loop"],"now":"Loop"},
            "Route":{"type":"Selector","all":["A"],"now":"A"},
            "A":{"type":"Http"}
        }});
        let s = snapshot(input, ProxyMode::Global).unwrap();
        assert_eq!(global_binding(&s, None).unwrap().1, "Route");
        let cycle = s.groups.iter().find(|g| g.name == "Loop").unwrap();
        assert!(resolve_exit(&s, cycle).is_none());
        let mut choices = Choices::default();
        choices.record(Request::Select("Block".into(), "Zero".into()));
        assert_eq!(global_binding(&s, Some(&choices)).unwrap().1, "Block");
        choices.record(Request::Select(GLOBAL.into(), "Zero".into()));
        assert_eq!(global_binding(&s, Some(&choices)).unwrap().1, "Zero");
    }

    #[test]
    fn global_binding_respects_choices_and_skips_direct_defaults() {
        let snapshot = snapshot(json!({"proxies":{
            "GLOBAL":{"type":"Selector","hidden":true,"all":["DIRECT","REJECT","Route","A","B"],"now":"DIRECT"},
            "DIRECT":{"type":"Direct"},
            "REJECT":{"type":"Reject"},
            "Route":{"type":"Selector","all":["A","B"],"now":"A"},
            "A":{"type":"Http"},
            "B":{"type":"Http"}
        }}), ProxyMode::Global).unwrap();
        let mut choices = Choices::default();
        assert_eq!(global_binding(&snapshot, None).unwrap().1, "Route");
        for node in ["DIRECT", "B"] {
            choices.record(Request::Select(GLOBAL.into(), node.into()));
            assert_eq!(global_binding(&snapshot, Some(&choices)).unwrap().1, node);
        }
        choices.record(Request::Select(GLOBAL.into(), "gone".into()));
        assert!(global_binding(&snapshot, Some(&choices)).is_none());
        let mut no_group = snapshot.clone();
        no_group.groups.retain(|g| g.name == GLOBAL);
        assert_eq!(global_binding(&no_group, None).unwrap().1, "A");
        no_group
            .nodes
            .retain(|key, _| key == "DIRECT" || key == "REJECT");
        assert!(global_binding(&no_group, None).is_none());
    }

    #[test]
    #[ignore = "requires packaged Concord"]
    fn live_global_selects_the_displayed_exit() {
        use crate::core::{Core, Files};
        let dir = tempfile::tempdir().unwrap();
        let files = Files {
            exe: std::env::var_os("CLASHLITE_TEST_EXE").unwrap().into(),
            yaml: dir.path().join("global.yaml"),
            ..Default::default()
        };
        std::fs::write(
            &files.yaml,
            r#"mode: rule
proxies:
  - {name: A, type: http, server: 127.0.0.1, port: 1}
  - {name: B, type: http, server: 127.0.0.1, port: 2}
proxy-groups:
  - {name: Route, type: select, proxies: [A, B]}
rules:
  - MATCH,Route
"#,
        )
        .unwrap();
        let mut c = Core::start(&files, dir.path()).unwrap();
        let mut choices = Choices::default();
        let core = &c.controller;
        let mode = &mut c.mode;
        let apply = |req, mode: &mut ProxyMode, choices: &Choices| {
            core.apply_for_profile(req, mode, Some(choices)).unwrap()
        };
        let start = apply(Request::Mode(ProxyMode::Global), mode, &choices);
        assert_eq!(start.groups[0].name, GLOBAL);
        assert_eq!(start.groups[0].now, "Route");
        assert_eq!(exit_node(&start, *mode).unwrap().1, "A");
        let changed = apply(Request::Select("Route".into(), "B".into()), mode, &choices);
        assert_eq!(exit_node(&changed, *mode).unwrap().1, "B");
        apply(Request::Mode(ProxyMode::Rule), mode, &choices);
        choices.record(Request::Select(GLOBAL.into(), "missing".into()));
        assert!(
            core.apply_for_profile(Request::Mode(ProxyMode::Global), mode, Some(&choices))
                .is_err()
        );
        assert_eq!(*mode, ProxyMode::Rule);
        assert_eq!(core.call("GET", "/configs", None).unwrap()["mode"], "rule");
        choices.record(Request::Select(GLOBAL.into(), "DIRECT".into()));
        let explicit = apply(Request::Mode(ProxyMode::Global), mode, &choices);
        assert_eq!(exit_node(&explicit, *mode).unwrap().1, "DIRECT");
        drop(c);
        let x = std::fs::read_to_string(&files.yaml)
            .unwrap()
            .replace("mode: rule", "mode: global");
        std::fs::write(&files.yaml, x).unwrap();
        let mut c = Core::start(&files, dir.path()).unwrap();
        let fresh = c.controller.apply(Request::Refresh, &mut c.mode).unwrap();
        assert_eq!(exit_node(&fresh, c.mode).unwrap().1, "A");
    }

    #[test]
    fn global_snapshot_keeps_only_the_reserved_hidden_group() {
        let value = json!({"proxies":{
            "GLOBAL":{"type":"Selector","hidden":true,"all":["DIRECT","REJECT","One","Proxy"],"now":"DIRECT"},
            "DIRECT":{"type":"Direct"},
            "One":{"type":"Http"},
            "Proxy":{"type":"Selector","all":["One"],"now":"One"},
            "Invisible":{"type":"Selector","hidden":true,"all":["One"],"now":"One"}
        }});
        let rule = snapshot(value.clone(), ProxyMode::Rule).unwrap();
        assert_eq!(
            rule.groups
                .iter()
                .filter(|g| g.shown(ProxyMode::Rule))
                .count(),
            1
        );
        let global = snapshot(value, ProxyMode::Global).unwrap();
        assert_eq!(
            global
                .groups
                .iter()
                .map(|g| g.name.as_str())
                .collect::<Vec<_>>(),
            [GLOBAL, "Proxy"]
        );
        assert_eq!(exit_node(&global, ProxyMode::Global).unwrap().1, "DIRECT");
        assert!(exit_node(&rule, ProxyMode::Global).is_none());
        assert!(exit_node(&rule, ProxyMode::Direct).is_none());
    }

    #[test]
    fn proxy_mode_parses_profile_spelling_and_hides_global_group() {
        assert_eq!(ProxyMode::parse("Global"), Some(ProxyMode::Global));
        assert_eq!(ProxyMode::parse("script"), None);
        let mut choices = Choices {
            mode: Some("script".into()),
            pinned: Default::default(),
            favorites: Default::default(),
        };
        assert_eq!(choices.saved_mode(), None);
        assert!(choices.record(Request::ToggleFavorite("HK-1".into())));
        assert!(choices.favorites.contains("HK-1"));
        assert!(choices.record(Request::ToggleFavorite("HK-1".into())));
        assert!(!choices.favorites.contains("HK-1"));
        let group = Group {
            name: GLOBAL.into(),
            ..Default::default()
        };
        assert!(group.shown(ProxyMode::Global));
        assert!(!group.shown(ProxyMode::Rule));
    }
    #[test]
    fn delay_budget_covers_every_batch() {
        for (nodes, ms) in [
            (1, 6000),
            (10, 6000),
            (11, 9500),
            (25, 13000),
            (99, 37500),
            (100, 37500),
        ] {
            assert_eq!(group_timeout(nodes, 3500), Duration::from_millis(ms));
        }
        assert_eq!(Probe::new(ProbeTarget::Apple, 50).ms, 1000);
        assert_eq!(Probe::new(ProbeTarget::Apple, 60000).ms, 10000);
        assert_eq!(Probe::default().url, "https://www.gstatic.com/generate_204");
    }

    #[test]
    fn mock_controller_classifies_errors_and_handles_small_and_hundred_node_groups() {
        use std::io::BufRead;
        use std::net::TcpListener;

        let secret = "super-secret-controller-token-do-not-log";
        let group_name = "PrivateSubGroup-SecretLabel";

        // Build synthetic /proxies payloads for a small group and a 100-node group
        // with partial node timeouts (delay: 0) alongside healthy nodes.
        let make_proxies = |n: usize| {
            let mut map = serde_json::Map::new();
            let mut members = Vec::with_capacity(n);
            for i in 0..n {
                let name = format!("SecretNode-{i:03}");
                let delay = if i % 5 == 0 { 0 } else { 42 + i as u64 };
                map.insert(
                    name.clone(),
                    json!({"type":"vmess","udp":true,"history":[{"delay":delay}]}),
                );
                members.push(name);
            }
            map.insert(
                group_name.to_owned(),
                json!({"type":"Selector","now":"SecretNode-001","all":members}),
            );
            json!({"proxies": map}).to_string()
        };

        let spawn_mock = |responses: Vec<(Duration, String)>| {
            let server = TcpListener::bind("127.0.0.1:0").unwrap();
            let addr = server.local_addr().unwrap();
            let handle = std::thread::spawn(move || {
                for (delay, resp) in responses {
                    let (mut socket, _) = server.accept().unwrap();
                    let mut reader = std::io::BufReader::new(&mut socket);
                    loop {
                        let mut line = String::new();
                        if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                            break;
                        }
                    }
                    if !delay.is_zero() {
                        std::thread::sleep(delay);
                    }
                    let _ = socket.write_all(resp.as_bytes());
                }
            });
            (addr, handle)
        };

        let assert_sanitized = |err: &str| {
            assert!(!err.contains(secret), "secret leaked: {err}");
            assert!(!err.contains(group_name), "group leaked: {err}");
            assert!(!err.contains("SecretNode"), "node leaked: {err}");
            assert!(!err.contains("LEAKED_BODY"), "body leaked: {err}");
        };

        // 1. Small group (5 nodes) + 100-node group with partial node timeouts and slow response.
        for size in [5usize, 100usize] {
            let proxies_json = make_proxies(size);
            let (addr, handle) = spawn_mock(vec![
                (
                    Duration::ZERO,
                    format!("HTTP/1.0 200 OK\r\n\r\n{proxies_json}"),
                ),
                (
                    Duration::from_millis(80),
                    "HTTP/1.0 200 OK\r\n\r\n{\"SecretNode-001\":43}".into(),
                ),
                (
                    Duration::ZERO,
                    format!("HTTP/1.0 200 OK\r\n\r\n{proxies_json}"),
                ),
            ]);
            let controller = Controller {
                address: addr,
                secret: secret.into(),
            };
            let mut mode = ProxyMode::Rule;
            let snap = controller
                .apply(Request::Delay(group_name.into()), &mut mode)
                .unwrap();
            handle.join().unwrap();
            assert_eq!(snap.groups[0].members.len(), size);
            assert_eq!(snap.nodes["SecretNode-000"].delay, Some(0));
            assert_eq!(snap.nodes["SecretNode-001"].delay, Some(43));
        }

        // 2. HTTP 401 auth failure.
        let (addr, handle) = spawn_mock(vec![(
            Duration::ZERO,
            "HTTP/1.0 401 Unauthorized\r\n\r\n{\"message\":\"LEAKED_BODY\"}".into(),
        )]);
        let controller = Controller {
            address: addr,
            secret: secret.into(),
        };
        let err = controller.call("GET", "/proxies", None).unwrap_err();
        handle.join().unwrap();
        assert!(
            err.contains(crate::i18n::t().proxy.diag_auth) && err.contains("status=401"),
            "{err}"
        );
        assert_sanitized(&err);

        // 3. HTTP 504 gateway timeout on group delay.
        let small = make_proxies(5);
        let (addr, handle) = spawn_mock(vec![
            (Duration::ZERO, format!("HTTP/1.0 200 OK\r\n\r\n{small}")),
            (
                Duration::ZERO,
                "HTTP/1.0 504 Gateway Timeout\r\n\r\n{\"message\":\"LEAKED_BODY\"}".into(),
            ),
        ]);
        let controller = Controller {
            address: addr,
            secret: secret.into(),
        };
        let err = controller
            .test_delay(group_name, Probe::default())
            .unwrap_err();
        handle.join().unwrap();
        assert!(
            err.contains("status=504") && err.contains("count=5") && err.contains("op=delay"),
            "{err}"
        );
        assert_sanitized(&err);

        // 4. Invalid JSON response.
        let (addr, handle) = spawn_mock(vec![(
            Duration::ZERO,
            "HTTP/1.0 200 OK\r\n\r\n{not-json LEAKED_BODY".into(),
        )]);
        let controller = Controller {
            address: addr,
            secret: secret.into(),
        };
        let err = controller.call("GET", "/proxies", None).unwrap_err();
        handle.join().unwrap();
        assert!(
            err.contains("stage=parse") && err.contains("status=200"),
            "{err}"
        );
        assert_sanitized(&err);

        // 5. Read timeout on slow controller response.
        let (addr, handle) = spawn_mock(vec![(
            Duration::from_millis(250),
            "HTTP/1.0 200 OK\r\n\r\n{}".into(),
        )]);
        let controller = Controller {
            address: addr,
            secret: secret.into(),
        };
        let err = controller
            .call_with_timeout(
                "delay",
                "GET",
                "/group/test/delay",
                None,
                Duration::from_millis(50),
                Some(100),
            )
            .unwrap_err();
        handle.join().unwrap();
        assert!(
            err.contains("stage=read_timeout")
                && err.contains("op=delay")
                && err.contains("count=100"),
            "{err}"
        );
        assert_sanitized(&err);

        // 6. Connect failure on closed local port.
        let closed = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap();
        let controller = Controller {
            address: closed,
            secret: secret.into(),
        };
        let err = controller.call("GET", "/proxies", None).unwrap_err();
        assert!(err.contains("stage=connect"), "{err}");
        assert_sanitized(&err);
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
                .apply(Request::Mode(ProxyMode::Global), &mut c.mode)
                .unwrap();
            let scores = worker.join().unwrap();
            done.store(true, std::sync::atomic::Ordering::Relaxed);
            assert_eq!(scores.unwrap().as_object().unwrap().len(), 25);
            let fresh = c.controller.apply(Request::Refresh, &mut c.mode).unwrap();
            assert_eq!(fresh.mode, ProxyMode::Global);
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
                    let expected = json!({
                        "tun": {
                            "device": "ClashLite",
                            "enable": enabled,
                            "auto-route": true,
                            "stack": "mixed"
                        }
                    });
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
    fn snapshot_rules_serde_keeps_the_array_wire_shape() {
        // The pre-Arc wire format was a JSON array; with serde's `rc`
        // feature Arc<T> is transparent, so old payloads still decode
        // and new ones encode in the same shape.
        let old = r#"{"rules":[{"scope":"","index":1,"line":"MATCH,DIRECT","category":0}],"groups":[],"nodes":{},"mode":"rule"}"#;
        let snap: Snapshot = serde_json::from_str(old).unwrap();
        let rules = snap.rules.as_ref().unwrap();
        assert_eq!(rules.len(), 1);
        assert_eq!(rules[0].line, "MATCH,DIRECT");
        let encoded = serde_json::to_string(&snap).unwrap();
        assert!(encoded.contains("\"rules\":[{\"scope\":\"\""), "{encoded}");
    }
    #[test]
    fn owned_rules_keep_mode_nodes_and_groups() {
        let f = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(
            f.path(),
            "mode: global\nproxies: [{name: A, type: ss, udp: true}, {name: B, type: vmess}]\nproxy-groups: [{name: G, type: select, proxies: [A, 7, B]}]\nrules: ['  DOMAIN,example.org,DIRECT  ', 7, 'MATCH,G']\nsub-rules: {S: [' PROCESS-NAME, app.exe,DIRECT ']}\nsecret: private-token",
        )
        .unwrap();
        let data = read_profile(f.path(), true).unwrap();
        assert_eq!(data.mode, ProxyMode::Global);
        assert_eq!(data.nodes["A"].kind, "ss");
        assert!(data.nodes["A"].udp);
        assert_eq!(data.nodes["B"].kind, "vmess");
        assert_eq!(data.groups.len(), 1);
        assert_eq!(data.groups[0].name, "G");
        assert_eq!(data.groups[0].members, ["A", "B"]);
        let rules = data.rules.as_ref().unwrap();
        assert_eq!(rules.len(), 3);
        assert_eq!(rules[0].line, "DOMAIN,example.org,DIRECT");
        assert_eq!(rules[0].index, 1);
        // The non-string entry still occupies index 2.
        assert_eq!(rules[1].line, "MATCH,G");
        assert_eq!(rules[1].index, 3);
        assert_eq!(rules[2].scope, "S");
        assert_eq!(rules[2].index, 1);
        assert_eq!(rules[2].line, "PROCESS-NAME, app.exe,DIRECT");
        assert_eq!(rules[2].process(), Some("app.exe"));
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
    fn manual_pin_and_healthy_fallback_are_different_fields() {
        let value = json!({"proxies":{
            "Auto":{"type":"URLTest","now":"A","fixed":"B","all":["A","B"]},
            "Backup":{"type":"Fallback","now":"A","fixed":"","all":["A","B"]},
            "Selector":{"type":"Selector","now":"A","fixed":"B","all":["A","B"]},
            "Hidden":{"type":"Fallback","hidden":true,"fixed":"A","all":["A","B"]},
        }});
        let data = snapshot(value, ProxyMode::Rule).unwrap();
        assert_eq!(
            data.fixed_targets,
            BTreeMap::from([("Auto".into(), "B".into())])
        );
        let auto = data.groups.iter().find(|g| g.name == "Auto").unwrap();
        assert!(auto.fixed);
        assert_eq!(resolve_exit(&data, auto).unwrap().1, "A");
        assert_eq!(data.groups.iter().filter(|g| g.fixed).count(), 1);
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
        // Embedded macOS cores reject REST TUN patches and switch via RPC.
        #[cfg(target_os = "macos")]
        c.set_tun(false).unwrap();
        #[cfg(not(target_os = "macos"))]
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
        // Embedded macOS cores reject REST TUN patches and switch via RPC.
        #[cfg(target_os = "macos")]
        c.set_tun(false).unwrap();
        #[cfg(not(target_os = "macos"))]
        c.controller.set_tun(false).unwrap();
        let data = c.controller.apply(Request::Refresh, &mut c.mode).unwrap();
        assert!(data.nodes["DIRECT"].delay.unwrap() > 0);
        for m in [ProxyMode::Global, ProxyMode::Direct, ProxyMode::Rule] {
            c.controller.apply(Request::Mode(m), &mut c.mode).unwrap();
            assert_eq!(
                c.controller.call("GET", "/configs", None).unwrap()["mode"]
                    .as_str()
                    .unwrap()
                    .to_ascii_lowercase(),
                m.as_str()
            );
        }
    }
}
