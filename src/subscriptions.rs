use crate::core::Files;
use crate::i18n::t;
use crate::routing::Routes;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{SystemTime, UNIX_EPOCH},
};
use url::Url;

pub(crate) mod links;
#[cfg(windows)]
pub(crate) mod protected;
#[cfg(unix)]
pub(crate) mod vault;

type Result<T> = std::result::Result<T, &'static str>;
fn io() -> &'static str {
    crate::i18n::t().subscription.io
}
fn fetch() -> &'static str {
    crate::i18n::t().subscription.fetch
}
const MAX: u64 = 8 * 1024 * 1024;

/// Traffic reported by the provider's `subscription-userinfo` header.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Usage {
    pub upload: u64,
    pub download: u64,
    pub total: u64,
    #[serde(default)]
    pub expire: Option<u64>,
}
impl Usage {
    pub(crate) fn parse(header: &str) -> Option<Self> {
        let mut usage = Usage::default();
        let mut seen = false;
        for part in header.split(';') {
            let Some((key, value)) = part.split_once('=') else {
                continue;
            };
            // Some providers send floats or scientific notation.
            let Some(n) = value
                .trim()
                .parse::<f64>()
                .ok()
                .filter(|n| n.is_finite() && *n >= 0.)
                .map(|n| n as u64)
            else {
                continue;
            };
            match key.trim().to_ascii_lowercase().as_str() {
                "upload" => usage.upload = n,
                "download" => usage.download = n,
                "total" => usage.total = n,
                "expire" => usage.expire = (n > 0).then_some(n),
                _ => continue,
            }
            seen = true;
        }
        seen.then_some(usage)
    }
    pub fn used(&self) -> u64 {
        self.upload.saturating_add(self.download)
    }
}

struct Fetched {
    body: String,
    usage: Option<Usage>,
    title: Option<String>,
}

pub(crate) fn decode_base64(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let (mut acc, mut bits) = (0u32, 0);
    for c in text.trim().bytes().filter(|c| *c != b'=') {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        };
        acc = (acc << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}

pub(crate) fn profile_title(header: &str) -> Option<String> {
    let header = header.trim();
    let title = match header.strip_prefix("base64:") {
        Some(encoded) => String::from_utf8(decode_base64(encoded)?).ok()?,
        None => header.to_owned(),
    };
    let title = title.trim();
    (!title.is_empty() && title.chars().count() <= 64 && !title.chars().any(char::is_control))
        .then(|| title.to_owned())
}

// Keep only the final response's headers, after any redirects.
fn response_headers(dump: &str) -> (Option<Usage>, Option<String>) {
    let last = dump
        .split("\r\n\r\n")
        .filter(|block| block.trim_start().starts_with("HTTP/"))
        .last()
        .unwrap_or_default();
    let mut usage = None;
    let mut title = None;
    for line in last.lines().skip(1) {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        match name.trim().to_ascii_lowercase().as_str() {
            "subscription-userinfo" => usage = Usage::parse(value),
            "profile-title" => title = profile_title(value),
            _ => {}
        }
    }
    (usage, title)
}

pub(crate) fn looks_like_html(body: &str) -> bool {
    let head: String = body
        .trim_start_matches('\u{feff}')
        .trim_start()
        .chars()
        .take(64)
        .collect::<String>()
        .to_ascii_lowercase();
    head.starts_with("<!doctype html") || head.starts_with("<html") || head.starts_with("<head")
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FetchVia {
    #[default]
    Auto,
    Direct,
    Proxy,
}

#[derive(Clone, Serialize, Deserialize, PartialEq)]
pub enum Source {
    Local(PathBuf),
    Remote(String),
}
#[derive(Serialize, Deserialize)]
pub enum Operation {
    Import(Source),
    /// Share links pasted into the import field.
    Paste(String),
    /// Merges nodes from two or more profiles into a new local profile.
    Merge {
        name: String,
        ids: Vec<u64>,
    },
    /// Replaces the user's own rules, rule sets, proxy groups and proxy chains for a profile.
    Custom {
        id: u64,
        rules: Vec<crate::routing::Custom>,
        rule_sets: Vec<crate::routing::RuleSet>,
        groups: Vec<crate::routing::Group>,
        #[serde(default)]
        chains: Vec<crate::routing::Chain>,
    },
    Smart {
        id: u64,
        settings: Option<crate::smart::Settings>,
    },
    RefreshSmart(u64),
    Retarget {
        id: u64,
        rule: crate::routing::Rule,
        target: Option<String>,
    },
    Site {
        id: u64,
        host: String,
        target: Option<String>,
    },
    Route {
        id: u64,
        process: String,
        target: Option<String>,
    },
    SaveLocal {
        id: u64,
        original: String,
        text: String,
    },
    Update(u64),
    UpdateAll,
    Select(u64),
    Remove(u64),
    Reorder {
        id: u64,
        to: usize,
    },
    Patch {
        id: u64,
        patch: Option<String>,
    },
    Edit {
        #[serde(default)]
        interval: Option<u32>,
        #[serde(default)]
        via: FetchVia,
        #[serde(default)]
        transform: Option<crate::routing::NodeTransform>,
        id: u64,
        name: String,
        source: Option<Source>,
    },
}
#[derive(Default, Clone, Serialize, Deserialize)]
pub struct Catalog {
    items: Vec<Profile>,
    active: Option<u64>,
}
#[derive(Clone, Serialize, Deserialize)]
struct Profile {
    #[serde(default)]
    draft: Option<(String, String)>,
    #[serde(default)]
    choices: crate::proxy::Choices,
    #[serde(default)]
    interval: Option<u32>,
    #[serde(default)]
    via: FetchVia,
    #[serde(skip)]
    attempted: u64,
    #[serde(default)]
    routes: Routes,
    id: u64,
    name: String,
    #[cfg_attr(windows, serde(with = "protected"))]
    source: Source,
    path: PathBuf,
    updated: u64,
    nodes: Option<usize>,
    #[serde(default)]
    usage: Option<Usage>,
}
/// One profile in a backup. `link` is present only when the user asked for it.
#[derive(Serialize, Deserialize)]
pub struct Exported {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
    #[serde(default)]
    pub interval: Option<u32>,
    #[serde(default)]
    pub via: FetchVia,
    #[serde(default)]
    pub routes: Routes,
    #[serde(default)]
    pub choices: crate::proxy::Choices,
    #[serde(default)]
    pub active: bool,
    pub config: String,
}
#[derive(Clone, Serialize, Deserialize, PartialEq)]
pub struct Card {
    #[serde(default)]
    pub draft: Option<(String, String)>,
    #[serde(default)]
    pub interval: Option<u32>,
    #[serde(default)]
    pub via: FetchVia,
    #[serde(default)]
    pub routes: Routes,
    pub id: u64,
    pub name: String,
    pub origin: String,
    #[serde(default)]
    pub local: Option<PathBuf>,
    pub remote: bool,
    pub active: bool,
    pub updated: u64,
    pub nodes: Option<usize>,
    #[serde(default)]
    pub usage: Option<Usage>,
}
fn locked(url: &str) -> bool {
    url.starts_with("dpapi:") || url.starts_with("vault:")
}
impl Source {
    fn normalize(self) -> Result<Self> {
        match self {
            Self::Local(p) => {
                if !p.is_absolute()
                    || !p.is_file()
                    || !p.extension().is_some_and(|s| {
                        s.eq_ignore_ascii_case("json")
                            || s.eq_ignore_ascii_case("yaml")
                            || s.eq_ignore_ascii_case("yml")
                    })
                {
                    return Err(t().subscription.pick_file);
                }
                Ok(Self::Local(p.canonicalize().map_err(|_| io())?))
            }
            Self::Remote(s) => {
                let invalid = t().subscription.invalid_link;
                let mut u = Url::parse(s.trim()).map_err(|_| invalid)?;
                if s.len() > 16384
                    || s.trim().chars().any(char::is_whitespace)
                    || !matches!(u.scheme(), "http" | "https")
                    || !u.has_host()
                    || !u.username().is_empty()
                    || u.password().is_some()
                {
                    return Err(invalid);
                }
                u.set_fragment(None);
                Ok(Self::Remote(u.into()))
            }
        }
    }
    fn label(&self) -> String {
        match self {
            Self::Local(p) => p
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            Self::Remote(s) => Url::parse(s)
                .ok()
                .and_then(|u| u.host_str().map(str::to_owned))
                .unwrap_or_else(|| t().subscription.remote.into()),
        }
    }
    fn load(&self, via: FetchVia, port: Option<u16>) -> Result<Fetched> {
        let fetched = match self {
            Self::Local(p) => Fetched {
                body: read_snapshot(p)?,
                usage: None,
                title: None,
            },
            Self::Remote(url) if locked(url) => {
                return Err(t().subscription.locked);
            }
            Self::Remote(url) => download(url, via, port)?,
        };
        if looks_like_html(&fetched.body) {
            return Err(t().subscription.html);
        }
        Ok(match links::convert(&fetched.body) {
            Some(body) => Fetched { body, ..fetched },
            None => fetched,
        })
    }
}
fn merge_profiles(sources: &[(&str, &str)]) -> Result<String> {
    use serde_yaml::{Mapping, Value};
    use std::collections::HashSet;

    let mut proxies = Vec::new();
    let mut names = Vec::new();
    let mut seen = HashSet::new();
    for (label, raw) in sources {
        let Ok(doc) = serde_yaml::from_str::<Value>(raw) else {
            continue;
        };
        let Some(items) = doc.get("proxies").and_then(Value::as_sequence) else {
            continue;
        };
        for item in items {
            let mut proxy = item.clone();
            let Some(orig) = proxy
                .get("name")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
            else {
                continue;
            };
            let mut unique = orig.clone();
            if !seen.insert(unique.clone()) {
                let base = format!("{orig} [{label}]");
                unique = base.clone();
                let mut n = 2usize;
                while !seen.insert(unique.clone()) {
                    unique = format!("{base} #{n}");
                    n += 1;
                }
                if let Some(map) = proxy.as_mapping_mut() {
                    map.insert(Value::String("name".into()), Value::String(unique.clone()));
                }
            }
            names.push(unique);
            proxies.push(proxy);
        }
    }
    if proxies.is_empty() {
        return Err(t().subscription.merge_empty);
    }

    let select_name = t().subscription.links_select.to_owned();
    let auto_name = t().subscription.links_auto.to_owned();

    let mut select_members = Vec::with_capacity(names.len() + 1);
    select_members.push(Value::String(auto_name.clone()));
    select_members.extend(names.iter().cloned().map(Value::String));

    let mut select_group = Mapping::new();
    select_group.insert(
        Value::String("name".into()),
        Value::String(select_name.clone()),
    );
    select_group.insert(Value::String("type".into()), Value::String("select".into()));
    select_group.insert(
        Value::String("proxies".into()),
        Value::Sequence(select_members),
    );

    let mut auto_group = Mapping::new();
    auto_group.insert(Value::String("name".into()), Value::String(auto_name));
    auto_group.insert(
        Value::String("type".into()),
        Value::String("url-test".into()),
    );
    auto_group.insert(
        Value::String("url".into()),
        Value::String(crate::routing::TEST_URL.into()),
    );
    auto_group.insert(
        Value::String("interval".into()),
        Value::Number(300u64.into()),
    );
    auto_group.insert(
        Value::String("proxies".into()),
        Value::Sequence(names.into_iter().map(Value::String).collect()),
    );

    let mut root = Mapping::new();
    root.insert(Value::String("mode".into()), Value::String("rule".into()));
    root.insert(Value::String("proxies".into()), Value::Sequence(proxies));
    root.insert(
        Value::String("proxy-groups".into()),
        Value::Sequence(vec![
            Value::Mapping(select_group),
            Value::Mapping(auto_group),
        ]),
    );
    root.insert(
        Value::String("rules".into()),
        Value::Sequence(vec![Value::String(format!("MATCH,{select_name}"))]),
    );
    serde_yaml::to_string(&Value::Mapping(root)).map_err(|_| io())
}

/// Writes a profile the app owns, such as a restored backup or converted share links.
fn keep(folder: &Path, prefix: &str, text: &str) -> Result<PathBuf> {
    fs::create_dir_all(folder).map_err(|_| io())?;
    let mut tmp = tempfile::Builder::new()
        .prefix(prefix)
        .suffix(".yaml")
        .tempfile_in(folder)
        .map_err(|_| io())?;
    tmp.write_all(text.as_bytes()).map_err(|_| io())?;
    tmp.as_file().sync_all().map_err(|_| io())?;
    Ok(tmp.keep().map_err(|_| io())?.1)
}
pub fn file_hash(text: &str) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(text.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
pub fn read_snapshot(path: &Path) -> Result<String> {
    read(fs::File::open(path).map_err(|_| io())?)
}
fn read(input: impl Read) -> Result<String> {
    let mut data = Vec::new();
    input
        .take(MAX + 1)
        .read_to_end(&mut data)
        .map_err(|_| io())?;
    if data.len() as u64 > MAX {
        return Err(t().subscription.too_large);
    }
    String::from_utf8(data).map_err(|_| t().subscription.utf8)
}
pub(crate) fn curl() -> Result<Command> {
    #[cfg(windows)]
    let mut cmd = Command::new(
        PathBuf::from(std::env::var_os("SystemRoot").ok_or(io())?).join("System32/curl.exe"),
    );
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x08000000);
    #[cfg(not(windows))]
    #[cfg(not(target_os = "linux"))]
    let cmd = Command::new("/usr/bin/curl");
    #[cfg(target_os = "linux")]
    let cmd = Command::new("curl");
    Ok(cmd)
}
fn download(url: &str, via: FetchVia, port: Option<u16>) -> Result<Fetched> {
    let proxy_arg = match via {
        FetchVia::Auto | FetchVia::Direct => None,
        FetchVia::Proxy => {
            let Some(port) = port else {
                return Err(t().subscription.proxy_required);
            };
            Some(format!("http://127.0.0.1:{port}"))
        }
    };
    // Headers go to a private file and only two of them are kept. Cookies are discarded.
    let headers = tempfile::NamedTempFile::new().map_err(|_| io())?;
    let quote = |s: &str| s.replace('\\', "\\\\").replace('"', "\\\"");
    let mut cmd = curl()?;
    if via == FetchVia::Direct {
        cmd.args(["--noproxy", "*"]);
    } else if let Some(proxy) = &proxy_arg {
        cmd.args(["--noproxy", "", "--proxy", proxy]);
    }
    // Keep private URLs out of process listings, shell expansion and diagnostic logs.
    let mut child = cmd
        .args([
            "-q",
            "--globoff",
            "--fail",
            "--silent",
            "--compressed",
            "--location",
            "--max-redirs",
            "4",
            "--proto",
            "=http,https",
            "--proto-redir",
            if url.starts_with("https:") {
                "=https"
            } else {
                "=http,https"
            },
            "--connect-timeout",
            "8",
            "--max-time",
            "25",
            "--user-agent",
            // Request the extended Clash.Meta format without claiming a third-party version.
            concat!(
                "mihomo (Clash.Meta compatible) Clash-Lite/",
                env!("CARGO_PKG_VERSION"),
                " Concord"
            ),
            "--config",
            "-",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| t().subscription.no_curl)?;
    let written = writeln!(
        child.stdin.take().unwrap(),
        "url = \"{}\"\ndump-header = \"{}\"",
        quote(url),
        quote(&headers.path().to_string_lossy())
    )
    .map_err(|_| fetch());
    // Close the config pipe before waiting for curl to produce output.
    let result = written.and_then(|_| read(child.stdout.take().unwrap()));
    if result.is_err() {
        let _ = child.kill();
    }
    let status = child.wait().map_err(|_| fetch())?;
    let body = result?;
    if !status.success() {
        return Err(fetch());
    }
    let mut dump = String::new();
    let _ =
        fs::File::open(headers.path()).and_then(|f| f.take(256 * 1024).read_to_string(&mut dump));
    let (usage, title) = response_headers(&dump);
    Ok(Fetched { body, usage, title })
}
pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

impl Catalog {
    // Mark the attempt before dispatch. Even a failed restart or settings write
    // leaves the original catalog on cooldown, with its last success intact.
    pub fn claim_due(&mut self, time: u64) -> Option<u64> {
        for p in &mut self.items {
            if let (Source::Remote(url), Some(minutes @ 1..=10080)) = (&p.source, p.interval)
                && !locked(url)
                && time.saturating_sub(p.updated.max(p.attempted)) >= u64::from(minutes) * 60
            {
                p.attempted = time;
                return Some(p.id);
            }
        }
        None
    }
    pub fn smart_checked(&self) -> Option<u64> {
        self.routes()?.smart.as_ref().map(|s| s.checked)
    }
    pub fn smart_due(&self) -> Option<(u64, u64)> {
        Some((self.active?, self.routes()?.smart.as_ref()?.due()?))
    }
    pub fn refresh_wait(&self, time: u64) -> Option<std::time::Duration> {
        self.items
            .iter()
            .filter_map(|p| {
                let (Source::Remote(url), Some(minutes @ 1..=10080)) = (&p.source, p.interval)
                else {
                    return None;
                };
                if locked(url) {
                    return None;
                }
                let due = p
                    .updated
                    .max(p.attempted)
                    .saturating_add(u64::from(minutes) * 60);
                Some(std::time::Duration::from_secs(
                    due.saturating_sub(time).clamp(1, 3600),
                ))
            })
            .min()
    }
    pub fn migrate(&mut self, path: &Path) {
        if self.items.is_empty() && !path.as_os_str().is_empty() {
            let source = Source::Local(path.canonicalize().unwrap_or_else(|_| path.into()));
            self.items.push(Profile {
                draft: None,
                choices: Default::default(),
                interval: None,
                via: FetchVia::Auto,
                attempted: 0,
                routes: Routes::default(),
                id: 1,
                name: source.label(),
                source,
                path: path.into(),
                updated: 0,
                nodes: None,
                usage: None,
            });
            self.active = Some(1);
        }
    }
    pub(crate) fn snapshot_for_copy(&self, id: u64) -> Option<(String, String)> {
        let item = self.items.iter().find(|p| p.id == id)?;
        Some((item.name.clone(), read_snapshot(&item.path).ok()?))
    }

    pub fn link(&self, id: u64) -> Option<String> {
        match &self.items.iter().find(|p| p.id == id)?.source {
            Source::Remote(url) if !locked(url) => Some(url.clone()),
            _ => None,
        }
    }
    pub fn cards(&self) -> Vec<Card> {
        self.items
            .iter()
            .map(|p| Card {
                draft: p.draft.clone(),
                interval: p.interval,
                via: p.via,
                routes: p.routes.clone(),
                id: p.id,
                name: p.name.clone(),
                origin: p.source.label(),
                local: match &p.source {
                    Source::Local(path) => Some(path.clone()),
                    _ => None,
                },
                remote: matches!(p.source, Source::Remote(_)),
                active: self.active == Some(p.id),
                updated: p.updated,
                nodes: p.nodes,
                usage: p.usage,
            })
            .collect()
    }
    pub fn choices(&self) -> Option<&crate::proxy::Choices> {
        self.items
            .iter()
            .find(|p| Some(p.id) == self.active)
            .map(|p| &p.choices)
    }
    pub fn remember(&mut self, request: crate::proxy::Request) -> bool {
        self.items
            .iter_mut()
            .find(|p| Some(p.id) == self.active)
            .is_some_and(|p| p.choices.record(request))
    }
    // A background update may have started before the latest manual selection.
    pub fn merge_choices(&mut self, current: &Self) {
        let latest: std::collections::HashMap<_, _> =
            current.items.iter().map(|p| (p.id, &p.choices)).collect();
        for p in &mut self.items {
            if let Some(choices) = latest.get(&p.id) {
                p.choices.clone_from(choices);
            }
        }
    }
    pub fn routes(&self) -> Option<&Routes> {
        self.items
            .iter()
            .find(|p| Some(p.id) == self.active)
            .map(|p| &p.routes)
    }

    // A published draft is an immutable local snapshot. Never overwrite an
    // external source file or let a background draft refresh change live traffic.
    pub(crate) fn publish_draft(
        mut self,
        draft: crate::features::Draft,
        dir: &Path,
        exe: &Path,
    ) -> Result<Self> {
        let crate::features::Draft {
            key,
            name,
            yaml,
            digest,
        } = draft;
        if name.trim().is_empty() || name.chars().any(char::is_control) {
            return Err(t().studio.stale);
        }
        let name = name.chars().take(64).collect::<String>();
        if yaml.len() as u64 > MAX || looks_like_html(&yaml) {
            return Err(t().subscription.too_large);
        }
        let existing = self
            .items
            .iter()
            .position(|p| p.draft.as_ref().is_some_and(|d| d.0 == key));
        crate::service::verify_core(exe)?;
        let mut routes = existing
            .map(|i| self.items[i].routes.clone())
            .unwrap_or_default();
        routes.retain_matching(&yaml);
        let nodes = crate::core::inspect(exe, dir, &yaml, &routes)?;
        if let Some(i) = existing
            && self.items[i].draft.as_ref().is_some_and(|d| d.1 == digest)
            && read_snapshot(&self.items[i].path).is_ok_and(|s| s == yaml)
        {
            self.active = Some(self.items[i].id);
            return Ok(self);
        }
        let id = existing.map(|i| self.items[i].id).unwrap_or_else(|| {
            self.items
                .iter()
                .map(|p| p.id)
                .max()
                .unwrap_or(0)
                .saturating_add(1)
        });
        let path = keep(&dir.join("profiles"), "profile-", &yaml)?;
        let profile = Profile {
            draft: Some((key, digest)),
            choices: existing
                .map(|i| self.items[i].choices.clone())
                .unwrap_or_default(),
            interval: None,
            via: FetchVia::Auto,
            attempted: 0,
            routes,
            id,
            name,
            source: Source::Local(path.clone()),
            path,
            updated: now(),
            nodes: Some(nodes),
            usage: None,
        };
        if let Some(i) = existing {
            self.items[i] = profile;
        } else {
            self.items.push(profile);
        }
        self.active = Some(id);
        Ok(self)
    }

    /// Drop the local profile drafts when the profiles workbench deactivates
    /// one, or deletes the active one without a replacement. Other library
    /// items (subscriptions and the nodes/enhance drafts) are left untouched,
    /// and deactivating a profile that is not active is a no-op.
    #[cfg(any(test, feature = "experimental-workbenches"))]
    pub(crate) fn clear_profile_drafts(self, id: &str) -> Self {
        let key = format!("profile:{id}");
        let active_is_target = self.items.iter().any(|p| {
            Some(p.id) == self.active
                && p.draft
                    .as_ref()
                    .is_some_and(|(candidate, _)| candidate == &key)
        });
        if !active_is_target {
            return self;
        }
        self.clear_active_profile_drafts()
    }

    /// Remove only the `profile:{id}` draft card. The onboarding undo journal
    /// owns this exact card; other profile drafts and non-profile workbench
    /// entries must survive, and active clears only when this card held it.
    #[cfg(any(test, feature = "experimental-workbenches"))]
    pub(crate) fn discard_profile_draft(mut self, id: &str) -> Self {
        let key = format!("profile:{id}");
        let active_is_target = self.items.iter().any(|p| {
            Some(p.id) == self.active
                && p.draft
                    .as_ref()
                    .is_some_and(|(candidate, _)| candidate == &key)
        });
        self.items.retain(|p| {
            !p.draft
                .as_ref()
                .is_some_and(|(candidate, _)| candidate == &key)
        });
        if active_is_target {
            self.active = None;
        }
        self
    }

    /// Clear the active local profile draft regardless of its id. Used when
    /// the profiles workbench deactivates the active profile.
    #[cfg(any(test, feature = "experimental-workbenches"))]
    pub(crate) fn clear_active_profile_drafts(mut self) -> Self {
        let active_is_profile = self.items.iter().any(|p| {
            Some(p.id) == self.active
                && p.draft
                    .as_ref()
                    .is_some_and(|(key, _)| key.starts_with("profile:"))
        });
        if !active_is_profile {
            return self;
        }
        self.items.retain(|p| {
            !p.draft
                .as_ref()
                .is_some_and(|(k, _)| k.starts_with("profile:"))
        });
        self.active = None;
        self
    }

    pub fn current(&self) -> PathBuf {
        self.items
            .iter()
            .find(|p| Some(p.id) == self.active)
            .map(|p| p.path.clone())
            .unwrap_or_default()
    }
    fn index(&self, id: u64) -> Result<usize> {
        self.items
            .iter()
            .position(|p| p.id == id)
            .ok_or(t().subscription.missing)
    }
    #[cfg(test)]
    pub fn apply(self, op: Operation, dir: &Path, exe: &Path) -> Result<Self> {
        self.apply_via(op, dir, exe, None)
    }

    pub fn apply_via(
        mut self,
        op: Operation,
        dir: &Path,
        exe: &Path,
        port: Option<u16>,
    ) -> Result<Self> {
        use Operation::*;
        let mut draft = None;
        let mut managed_edit = false;
        let mut fetch_via = FetchVia::Auto;
        let (id, source, name) = match op {
            SaveLocal { id, original, text } => {
                let p = &self.items[self.index(id)?];
                let Source::Local(path) = &p.source else {
                    return Err(t().subscription.local_only);
                };
                if text.len() as u64 > MAX {
                    return Err(t().subscription.too_large);
                }
                if path
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("json"))
                    && serde_json::from_str::<serde_json::Value>(&text).is_err()
                {
                    return Err(t().subscription.invalid_json);
                }
                // A published draft uses its cache as the source. Editing it
                // in place would make the unchanged-content check skip restart
                // and destroy the rollback copy before the new core starts.
                managed_edit =
                    path == &p.path && p.path.parent() == Some(dir.join("profiles").as_path());
                draft = Some((original, text));
                (
                    Some(id),
                    p.source.clone().normalize()?,
                    Some(p.name.clone()),
                )
            }
            Smart { id, .. } | RefreshSmart(id) => {
                if Some(id) != self.active {
                    return Err(t().subscription.changed);
                }
                let idx = self.index(id)?;
                let p = &mut self.items[idx];
                let previous = p.routes.smart.clone();
                match op {
                    Smart { settings, .. } => {
                        p.routes.smart = settings.map(|settings| {
                            if let Some(mut current) = previous.clone()
                                && current.settings.preset == settings.preset
                            {
                                if settings.apps && !current.settings.apps {
                                    current.checked = 0;
                                }
                                current.settings = settings;
                                return current;
                            }
                            crate::smart::Active::new(settings)
                        });
                    }
                    RefreshSmart(_) => p
                        .routes
                        .smart
                        .as_mut()
                        .ok_or(t().subscription.changed)?
                        .refresh(dir, port)?,
                    _ => unreachable!(),
                }
                if !crate::smart::same_runtime(previous.as_ref(), p.routes.smart.as_ref()) {
                    let raw = read_snapshot(&p.path)?;
                    crate::service::verify_core(exe)?;
                    crate::core::inspect(exe, dir, &raw, &p.routes)?;
                }
                return Ok(self);
            }
            Retarget { id, rule, target } => {
                if Some(id) != self.active {
                    return Err(t().subscription.changed);
                }
                let i = self.index(id)?;
                let p = &mut self.items[i];
                let raw = read_snapshot(&p.path)?;
                p.routes.overrides.retain(|(old, _)| old != &rule);
                if let Some(target) = target {
                    p.routes.overrides.push((rule, target))
                }
                crate::service::verify_core(exe)?;
                crate::core::inspect(exe, dir, &raw, &p.routes)?;
                return Ok(self);
            }
            Site { id, host, target } => {
                if Some(id) != self.active {
                    return Err(t().subscription.changed);
                }
                let i = self.index(id)?;
                let p = &mut self.items[i];
                if let Some(target) = target {
                    p.routes.sites.insert(host, target);
                } else {
                    p.routes.sites.remove(&host);
                }
                let raw = read_snapshot(&p.path)?;
                crate::service::verify_core(exe)?;
                crate::core::inspect(exe, dir, &raw, &p.routes)?;
                return Ok(self);
            }
            Custom {
                id,
                rules,
                rule_sets,
                groups,
                chains,
            } => {
                if Some(id) != self.active {
                    return Err(t().subscription.changed);
                }
                let i = self.index(id)?;
                let p = &mut self.items[i];
                let mut routes = p.routes.clone();
                routes.custom = rules;
                routes.rule_sets = rule_sets;
                routes.groups = groups;
                routes.chains = chains;
                let raw = read_snapshot(&p.path)?;
                crate::service::verify_core(exe)?;
                crate::core::inspect(exe, dir, &raw, &routes)?;
                p.routes = routes;
                return Ok(self);
            }
            Route {
                id,
                process,
                target,
            } => {
                if Some(id) != self.active {
                    return Err(t().subscription.changed);
                }
                crate::routing::validate_process(&process)?;
                let i = self.index(id)?;
                let p = &mut self.items[i];
                p.routes
                    .apps
                    .retain(|name, _| name.to_lowercase() != process.to_lowercase());
                if let Some(target) = target {
                    p.routes.apps.insert(process, target);
                }
                let raw = read_snapshot(&p.path)?;
                crate::service::verify_core(exe)?;
                crate::core::inspect(exe, dir, &raw, &p.routes)?;
                return Ok(self);
            }
            Remove(id) => {
                let i = self.index(id)?;
                self.items.remove(i);
                if Some(id) == self.active {
                    self.active = self.items.first().map(|p| p.id)
                }
                return Ok(self);
            }
            Reorder { id, to } => {
                let from = self.index(id)?;
                let to = to.min(self.items.len().saturating_sub(1));
                if from != to {
                    let item = self.items.remove(from);
                    self.items.insert(to, item);
                }
                return Ok(self);
            }
            Patch { id, patch } => {
                let i = self.index(id)?;
                let patch = patch.and_then(|s| (!s.trim().is_empty()).then_some(s));
                let mut routes = self.items[i].routes.clone();
                routes.patch = patch;
                let raw = read_snapshot(&self.items[i].path)?;
                crate::service::verify_core(exe)?;
                crate::core::inspect(exe, dir, &raw, &routes)?;
                self.items[i].routes = routes;
                return Ok(self);
            }
            Merge { name, ids } => {
                let mut unique_ids = Vec::new();
                for id in ids {
                    if !unique_ids.contains(&id) {
                        unique_ids.push(id);
                    }
                }
                if unique_ids.len() < 2 {
                    return Err(t().subscription.merge_need_two);
                }
                let trimmed = name.trim();
                let final_name = if trimmed.is_empty() {
                    t().subscription.merged_name.to_owned()
                } else {
                    if trimmed.chars().count() > 64 || trimmed.chars().any(char::is_control) {
                        return Err(t().subscription.name_length);
                    }
                    trimmed.to_owned()
                };
                let mut loaded = Vec::with_capacity(unique_ids.len());
                for id in unique_ids {
                    let p = &self.items[self.index(id)?];
                    let raw = read_snapshot(&p.path)?;
                    loaded.push((p.name.clone(), raw));
                }
                let refs: Vec<(&str, &str)> = loaded
                    .iter()
                    .map(|(n, raw)| (n.as_str(), raw.as_str()))
                    .collect();
                let yaml = merge_profiles(&refs)?;
                let path = keep(&dir.join("merged"), "merged-", &yaml)?;
                (None, Source::Local(path).normalize()?, Some(final_name))
            }
            Select(id) => {
                let p = &self.items[self.index(id)?];
                let raw = read(fs::File::open(&p.path).map_err(|_| t().subscription.no_cache)?)?;
                crate::service::verify_core(exe)?;
                crate::core::inspect(exe, dir, &raw, &p.routes)?;
                self.active = Some(id);
                return Ok(self);
            }
            Import(s) => (None, s.normalize()?, None),
            Paste(text) => {
                let yaml = links::convert(&text).ok_or(t().subscription.invalid_link)?;
                let path = keep(&dir.join("pasted"), "links-", &yaml)?;
                (
                    None,
                    Source::Local(path).normalize()?,
                    Some(t().subscription.links_name.to_owned()),
                )
            }
            Update(id) => {
                let p = &self.items[self.index(id)?];
                fetch_via = p.via;
                (
                    Some(id),
                    p.source.clone().normalize()?,
                    Some(p.name.clone()),
                )
            }
            UpdateAll => {
                let ids: Vec<u64> = self
                    .items
                    .iter()
                    .filter(|p| matches!(p.source, Source::Remote(_)))
                    .map(|p| p.id)
                    .collect();
                if ids.is_empty() {
                    return Err(t().subscription.remote_only);
                }
                let mut current = self;
                let mut ok_count = 0usize;
                let mut last_err = None;
                for id in ids {
                    match current.clone().apply_via(Update(id), dir, exe, port) {
                        Ok(next) => {
                            current = next;
                            ok_count += 1;
                        }
                        Err(e) => last_err = Some(e),
                    }
                }
                if ok_count == 0 {
                    return Err(last_err.unwrap_or_else(fetch));
                }
                return Ok(current);
            }
            Edit {
                id,
                name,
                source,
                interval,
                via,
                transform,
            } => {
                let name = name.trim().to_owned();
                if name.is_empty()
                    || name.chars().count() > 64
                    || name.chars().any(char::is_control)
                {
                    return Err(t().subscription.name_length);
                }
                let i = self.index(id)?;
                if let Some(m) = interval {
                    if !(1..=10080).contains(&m) {
                        return Err(t().subscription.interval_range);
                    }
                    if !matches!(
                        source.as_ref().unwrap_or(&self.items[i].source),
                        Source::Remote(_)
                    ) {
                        return Err(t().subscription.remote_only);
                    }
                }
                self.items[i].interval = interval;
                self.items[i].via = via;
                fetch_via = via;
                let transform_changed = transform
                    .as_ref()
                    .is_some_and(|next| *next != self.items[i].routes.transform);
                if let Some(next) = transform {
                    self.items[i].routes.transform = next;
                }
                let Some(s) = source else {
                    self.items[i].name = name;
                    if transform_changed {
                        let raw = read_snapshot(&self.items[i].path)?;
                        crate::service::verify_core(exe)?;
                        let nodes = crate::core::inspect(exe, dir, &raw, &self.items[i].routes)?;
                        self.items[i].nodes = Some(nodes);
                    }
                    return Ok(self);
                };
                (Some(id), s.normalize()?, Some(name))
            }
        };
        if self
            .items
            .iter()
            .any(|p| Some(p.id) != id && p.source == source)
        {
            return Err(t().subscription.duplicate);
        }
        let (original, raw, usage, title) = match draft {
            Some((before, text)) => (Some(before), text, None, None),
            None => {
                let fetched = source.load(fetch_via, port)?;
                (None, fetched.body, fetched.usage, fetched.title)
            }
        };
        // The provider's title only names a new import; user-chosen names are kept.
        let name = name.or(title.filter(|_| id.is_none()));
        fs::create_dir_all(dir).map_err(|_| io())?;
        crate::service::verify_core(exe)?;
        let mut routes = if let Some(id) = id {
            self.items[self.index(id)?].routes.clone()
        } else {
            Routes::default()
        };
        routes.retain_matching(&raw);
        let nodes = crate::core::inspect(exe, dir, &raw, &routes)?;
        if let (Some(before), Source::Local(path)) = (original, &source) {
            let mut tmp =
                tempfile::NamedTempFile::new_in(path.parent().ok_or(io())?).map_err(|_| io())?;
            tmp.write_all(raw.as_bytes()).map_err(|_| io())?;
            tmp.as_file().sync_all().map_err(|_| io())?;
            if file_hash(&read_snapshot(path)?) != before {
                return Err(t().subscription.file_changed);
            }
            if !managed_edit {
                tmp.persist(path).map_err(|_| io())?;
            }
        }
        // A refresh returning the same bytes must not interrupt live connections.
        if let Some(id) = id {
            let i = self.index(id)?;
            let old = &mut self.items[i];
            if old.updated != 0 && read_snapshot(&old.path).is_ok_and(|v| v == raw) {
                if !managed_edit {
                    old.source = source;
                }
                old.updated = now();
                old.nodes = Some(nodes);
                old.usage = usage;
                if let Some(name) = name {
                    old.name = name
                }
                return Ok(self);
            }
        }
        let cache = dir.join("profiles");
        fs::create_dir_all(&cache).map_err(|_| io())?;
        let mut tmp = tempfile::Builder::new()
            .prefix("profile-")
            .suffix(".yaml")
            .tempfile_in(cache)
            .map_err(|_| io())?;
        tmp.write_all(raw.as_bytes()).map_err(|_| io())?;
        let key = id.unwrap_or_else(|| self.items.iter().map(|p| p.id).max().unwrap_or(0) + 1);
        let (_, path) = tmp.keep().map_err(|_| io())?;
        let source = if managed_edit {
            Source::Local(path.clone())
        } else {
            source
        };
        let p = Profile {
            draft: None,
            choices: Default::default(),
            interval: self
                .items
                .iter()
                .find(|p| Some(p.id) == id)
                .and_then(|p| p.interval),
            via: self
                .items
                .iter()
                .find(|p| Some(p.id) == id)
                .map_or(fetch_via, |p| p.via),
            attempted: 0,
            routes,
            id: key,
            name: name.unwrap_or_else(|| source.label()),
            source,
            path,
            updated: now(),
            nodes: Some(nodes),
            usage,
        };
        if let Some(id) = id {
            let i = self.index(id)?;
            self.items[i] = p
        } else {
            self.items.push(p);
            self.active.get_or_insert(key);
        }
        Ok(self)
    }
    /// Profiles whose snapshot cannot be read are left out and counted.
    pub fn export(&self, links: bool) -> (Vec<Exported>, usize) {
        let mut out = Vec::new();
        let mut skipped = 0;
        for p in &self.items {
            let Ok(config) = read_snapshot(&p.path) else {
                skipped += 1;
                continue;
            };
            out.push(Exported {
                name: p.name.clone(),
                link: links.then(|| self.link(p.id)).flatten(),
                interval: p.interval,
                via: p.via,
                routes: p.routes.clone(),
                choices: p.choices.clone(),
                active: self.active == Some(p.id),
                config,
            });
        }
        (out, skipped)
    }
    /// Adds backed-up profiles next to the existing ones. Every file written here
    /// is created by the app inside `dir`; nothing in the backup names a path.
    /// Profiles that fail validation or repeat an existing link are skipped.
    pub fn restore(mut self, saved: Vec<Exported>, dir: &Path, exe: &Path) -> Result<Self> {
        fs::create_dir_all(dir).map_err(|_| io())?;
        crate::service::verify_core(exe)?;
        let mut accepted = Vec::new();
        for mut e in saved {
            e.name = e.name.trim().to_owned();
            if e.name.is_empty()
                || e.name.chars().count() > 64
                || e.name.chars().any(char::is_control)
            {
                continue;
            }
            let link = match e.link.take().map(|l| Source::Remote(l).normalize()) {
                Some(Ok(source)) => Some(source),
                Some(Err(_)) => continue,
                None => None,
            };
            if link
                .as_ref()
                .is_some_and(|s| self.items.iter().any(|p| &p.source == s))
                || e.config.len() as u64 > MAX
                || looks_like_html(&e.config)
            {
                continue;
            }
            e.routes.retain_matching(&e.config);
            let Ok(nodes) = crate::core::inspect(exe, dir, &e.config, &e.routes) else {
                continue;
            };
            e.interval = e
                .interval
                .filter(|m| link.is_some() && (1..=10080).contains(m));
            accepted.push((e, link, nodes));
        }
        let mut first = None;
        for (e, link, nodes) in accepted {
            let source = match link {
                Some(source) => source,
                None => Source::Local(keep(&dir.join("restored"), "restored-", &e.config)?),
            };
            let id = self.items.iter().map(|p| p.id).max().unwrap_or(0) + 1;
            let path = keep(&dir.join("profiles"), "profile-", &e.config)?;
            if e.active {
                first = Some(id);
            } else {
                first.get_or_insert(id);
            }
            self.items.push(Profile {
                draft: None,
                choices: e.choices,
                interval: e.interval,
                via: e.via,
                attempted: 0,
                routes: e.routes,
                id,
                name: e.name,
                source,
                path,
                updated: now(),
                nodes: Some(nodes),
                usage: None,
            });
        }
        if self.active.is_none() {
            self.active = first;
        }
        Ok(self)
    }
    // Only discard superseded managed snapshots, never the user's original file.
    pub fn cleanup(&self, kept: &Files, dir: &Path) {
        for p in &self.items {
            if p.updated != 0
                && p.path.parent() == Some(dir.join("profiles").as_path())
                && p.path
                    .file_name()
                    .is_some_and(|x| x.to_string_lossy().starts_with("profile-"))
                && !kept.profiles.items.iter().any(|k| k.path == p.path)
            {
                let _ = fs::remove_file(&p.path);
            }
        }
        crate::smart::prune_unused(
            dir,
            kept.profiles
                .items
                .iter()
                .filter_map(|p| p.routes.smart.as_ref()),
        );
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn provider_headers_from_the_final_response() {
        use super::*;
        let dump = "HTTP/1.1 302 Found\r\nLocation: /b\r\nprofile-title: Old\r\n\r\n\
            HTTP/2 200\r\nSet-Cookie: session=private\r\n\
            Subscription-Userinfo: upload=1024; download=2.5e3; total=1073741824; expire=0\r\n\
            profile-title: base64:5py65Zy6IEE=\r\n\r\n";
        let (usage, title) = response_headers(dump);
        assert_eq!(
            usage,
            Some(Usage {
                upload: 1024,
                download: 2500,
                total: 1073741824,
                expire: None,
            })
        );
        assert_eq!(usage.unwrap().used(), 3524);
        assert_eq!(title.as_deref(), Some("机场 A"));
        assert_eq!(
            Usage::parse("expire=1767225600; total=x").unwrap().expire,
            Some(1767225600)
        );
        assert!(Usage::parse("nothing here").is_none());
        assert!(profile_title("bad\u{7}name").is_none());
        assert!(profile_title(&"x".repeat(65)).is_none());
        assert!(looks_like_html("\u{feff}  <!DOCTYPE html><html>"));
        assert!(looks_like_html("<html lang=en>"));
        assert!(!looks_like_html("proxies: []\n# <html>"));
    }

    #[test]
    fn choices_survive_inflight_update_and_unpin() {
        use crate::proxy::Request;
        let mut current = Catalog::default();
        current.migrate(Path::new("sample.yaml"));
        let mut pending = current.clone();
        current.remember(Request::Select("Pick".into(), "A".into()));
        pending.merge_choices(&current);
        let pinned = |c: &Catalog| {
            serde_json::to_value(c.choices().unwrap()).unwrap()["pinned"]["Pick"].clone()
        };
        assert_eq!(pinned(&pending), "A");
        current.remember(Request::Unpin("Pick".into()));
        pending.merge_choices(&current);
        assert!(pinned(&pending).is_null());
    }

    use super::*;
    use crate::service::{self, Action, Message, Phase, Status};
    use std::{net::TcpListener, sync::mpsc, time::Duration};
    #[test]
    fn refresh_schedule_is_per_remote_and_cools_down_on_failure() {
        let mut c = Catalog::default();
        c.migrate(Path::new("local.yaml"));
        let edit = |id, interval| Operation::Edit {
            id,
            interval,
            via: FetchVia::Auto,
            transform: None,
            name: "test".into(),
            source: None,
        };
        let apply = |c: Catalog, op| c.apply(op, Path::new("."), Path::new("unused"));
        assert!(apply(c.clone(), edit(1, Some(60))).is_err());
        for id in [2, 3] {
            let mut p = c.items[0].clone();
            p.id = id;
            p.source = Source::Remote(format!("https://example.org/{id}"));
            p.updated = 10;
            c.items.push(p);
        }
        assert_eq!(c.refresh_wait(10), None);
        assert!(apply(c.clone(), edit(2, Some(0))).is_err());
        for id in [2, 3] {
            c = apply(c, edit(id, Some(60))).unwrap();
        }
        let mut c: Catalog = serde_json::from_slice(&serde_json::to_vec(&c).unwrap()).unwrap();
        assert_eq!(c.refresh_wait(10), Some(Duration::from_secs(3600)));
        assert_eq!(c.claim_due(3609), None);
        assert_eq!(c.claim_due(3610), Some(2));
        assert_eq!(c.claim_due(3610), Some(3));
        assert_eq!(c.claim_due(7209), None);
        assert_eq!(c.items[1].updated, 10);
        c = apply(c, edit(2, None)).unwrap();
        assert_eq!(c.claim_due(7210), Some(3));
        assert_eq!(c.claim_due(7210), None);
    }
    #[test]
    fn migration_keeps_original_file() {
        let path = Path::new("legacy.yaml");
        let mut catalog = Catalog::default();
        catalog.migrate(path);
        catalog.migrate(path);
        assert_eq!(catalog.cards().len(), 1);
        assert_eq!(catalog.current(), path);
        assert!(catalog.cards()[0].active);
    }
    #[test]
    fn source_identity_and_privacy() {
        let src = Source::Remote("HTTPS://EXAMPLE.org:443/feed?token=secret#abc".into())
            .normalize()
            .unwrap();
        assert!(src == Source::Remote("https://example.org/feed?token=secret".into()));
        assert_eq!(src.label(), "example.org");
        for url in [
            "file:///x",
            "http://user:pass@example.org",
            "https://example.org\nurl=x",
            "junk",
        ] {
            assert!(Source::Remote(url.into()).normalize().is_err())
        }
        assert!(read(std::io::repeat(0)).is_err());
    }
    #[test]
    #[ignore = "requires packaged Concord and system curl"]
    fn live_meta_subscription() {
        use std::io::{BufRead, BufReader};
        let root = tempfile::tempdir().unwrap();
        let exe = PathBuf::from(std::env::var_os("CLASHLITE_TEST_EXE").unwrap());
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/sub", listener.local_addr().unwrap());
        let peer = std::thread::spawn(move || {
            for _ in 0..3 {
                let (mut stream, _) = listener.accept().unwrap();
                let mut ua = String::new();
                for line in BufReader::new(&stream).lines() {
                    let line = line.unwrap();
                    if line.is_empty() {
                        break;
                    }
                    if let Some((name, value)) = line.split_once(':')
                        && name.eq_ignore_ascii_case("User-Agent")
                    {
                        ua = value.trim().to_ascii_lowercase();
                    }
                }
                let mut body = String::from("proxies:\n");
                for i in 0..83 {
                    body.push_str(&format!("  - {{name: T{i}, type: trojan, server: 127.0.0.1, port: 443, password: demo}}\n"));
                }
                if ua.contains("clash.meta") || ua.starts_with("mihomo") {
                    for i in 0..16 {
                        body.push_str(&format!("  - {{name: M{i}, type: mieru, server: 127.0.0.1, port: 443, username: test, password: sample, transport: TCP}}\n"));
                    }
                }
                body.push_str("rules: ['MATCH,DIRECT']\n");
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
            }
        });
        let old = curl()
            .unwrap()
            .args(["-q", "--user-agent", "Clash-Lite/Concord", &url])
            .output()
            .unwrap();
        assert_eq!(
            crate::core::inspect(
                &exe,
                root.path(),
                &String::from_utf8(old.stdout).unwrap(),
                &Default::default()
            )
            .unwrap(),
            83
        );
        let catalog = Catalog::default()
            .apply(Operation::Import(Source::Remote(url)), root.path(), &exe)
            .unwrap();
        assert_eq!(catalog.cards()[0].nodes, Some(99));
        let updated = catalog
            .apply(Operation::Update(1), root.path(), &exe)
            .unwrap();
        assert_eq!(updated.cards()[0].nodes, Some(99));
        peer.join().unwrap();
    }

    #[test]
    #[ignore = "requires packaged Concord and system curl"]
    fn live_provider_headers_and_html_rejection() {
        use std::io::{BufRead, BufReader};
        let root = tempfile::tempdir().unwrap();
        let exe = PathBuf::from(std::env::var_os("CLASHLITE_TEST_EXE").unwrap());
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/sub", listener.local_addr().unwrap());
        let peer = std::thread::spawn(move || {
            let body = "proxies: [{name: A, type: http, server: 127.0.0.1, port: 9}]\nrules: ['MATCH,DIRECT']\n";
            let replies = [
                "HTTP/1.1 302 Found\r\nLocation: /final\r\nprofile-title: Redirect\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_owned(),
                format!("HTTP/1.1 200 OK\r\nSet-Cookie: private=1\r\nsubscription-userinfo: upload=10; download=20; total=1000; expire=1798761600\r\nprofile-title: base64:5py65Zy6IEE=\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()),
                "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: 34\r\nConnection: close\r\n\r\n<!DOCTYPE html><html>login</html>\n".to_owned(),
            ];
            for reply in replies {
                let (mut stream, _) = listener.accept().unwrap();
                for line in BufReader::new(&stream).lines() {
                    if line.unwrap().is_empty() {
                        break;
                    }
                }
                stream.write_all(reply.as_bytes()).unwrap();
            }
        });
        let catalog = Catalog::default()
            .apply(Operation::Import(Source::Remote(url)), root.path(), &exe)
            .unwrap();
        let card = &catalog.cards()[0];
        assert_eq!(card.name, "机场 A");
        assert_eq!(
            card.usage,
            Some(Usage {
                upload: 10,
                download: 20,
                total: 1000,
                expire: Some(1798761600),
            })
        );
        assert!(
            !serde_json::to_string(&catalog)
                .unwrap()
                .contains("private=1")
        );
        let error = catalog
            .clone()
            .apply(Operation::Update(1), root.path(), &exe)
            .err()
            .unwrap();
        assert_eq!(error, t().subscription.html);
        peer.join().unwrap();
    }

    #[test]
    #[ignore = "requires packaged Concord"]
    fn live_scheduled_remote() {
        let root = tempfile::tempdir().unwrap();
        let exe = PathBuf::from(std::env::var_os("CLASHLITE_TEST_EXE").unwrap());
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/sub", server.local_addr().unwrap());
        let mut files = Files::default();
        files.prefs.auto_update_check = false;
        let old = root.path().join("old.yaml");
        fs::write(&old, "mode: direct\n").unwrap();
        files.profiles.migrate(&old);
        let p = &mut files.profiles.items[0];
        p.source = Source::Remote(url);
        p.interval = Some(60);
        p.updated = now() - 3601;
        files.yaml = old;
        let path = root.path().join("files.json");
        fs::write(&path, serde_json::to_vec(&files).unwrap()).unwrap();
        std::thread::spawn(move || {
            let (mut stream, _) = server.accept().unwrap();
            let mut buf = [0; 4096];
            stream.read_exact(&mut buf[..4]).unwrap();
            assert_eq!(&buf[..4], b"GET ");
            let body = "mode: rule\nrules: ['MATCH,DIRECT']\n";
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
        });
        let (tx, rx) = mpsc::channel();
        let (done, wait) = mpsc::channel();
        let svc = service::serve(
            root.path().into(),
            exe,
            move |s| tx.send(s).unwrap(),
            |_| {},
            |_| {},
            |_| {},
            move || done.send(()).unwrap(),
        );
        let recv = || rx.recv_timeout(Duration::from_secs(15)).unwrap();
        assert!(!recv().library.busy);
        let next = recv();
        assert!(next.library.busy && next.library.automatic);
        let result = recv();
        assert!(
            matches!(result.library.result, Some(Ok(_))),
            "{:?}",
            result.library.result
        );
        svc.send(Message::Quit).unwrap();
        wait.recv_timeout(Duration::from_secs(5)).unwrap();
        let saved: Files = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
        assert_eq!(saved.profiles.items[0].interval, Some(60));
        assert!(
            fs::read_to_string(saved.yaml)
                .unwrap()
                .contains("MATCH,DIRECT")
        );
    }
    #[test]
    #[ignore = "requires packaged Concord"]
    fn live_backup_round_trip() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let exe = PathBuf::from(std::env::var_os("CLASHLITE_TEST_EXE").unwrap());
        let yaml = "mode: rule\nproxies: [{name: a, type: socks5, server: 127.0.0.1, port: 9}]\nrules: ['MATCH,DIRECT']\n";
        let profile = |id, name: &str, source, path: PathBuf| Profile {
            draft: None,
            choices: Default::default(),
            interval: Some(30),
            via: FetchVia::Auto,
            attempted: 0,
            routes: Routes::default(),
            id,
            name: name.into(),
            source,
            path,
            updated: 1,
            nodes: Some(1),
            usage: None,
        };
        let cached = root.join("cached.yaml");
        fs::write(&cached, yaml).unwrap();
        let link = "https://example.invalid/sub?private_token".to_owned();
        let original = Catalog {
            items: vec![
                profile(1, "remote", Source::Remote(link.clone()), cached.clone()),
                profile(2, "local", Source::Local(cached.clone()), cached.clone()),
                profile(
                    3,
                    "gone",
                    Source::Local(cached.clone()),
                    root.join("missing"),
                ),
            ],
            active: Some(2),
        };
        let (plain, skipped) = original.export(false);
        assert_eq!((plain.len(), skipped), (2, 1));
        assert!(plain.iter().all(|e| e.link.is_none()));
        let (mut linked, _) = original.export(true);
        assert_eq!(linked[0].link.as_deref(), Some(link.as_str()));
        linked.push(Exported {
            name: "broken".into(),
            link: None,
            interval: None,
            via: FetchVia::Auto,
            routes: Routes::default(),
            choices: Default::default(),
            active: false,
            config: "proxies: 1".into(),
        });

        let data = root.join("data");
        let fresh = Catalog::default().restore(plain, &data, &exe).unwrap();
        assert_eq!(fresh.items.len(), 2);
        assert_eq!(fresh.active, Some(2));
        for p in &fresh.items {
            let Source::Local(file) = &p.source else {
                panic!("a backup without links restores local files")
            };
            assert!(file.starts_with(data.join("restored")));
            assert!(p.path.starts_with(data.join("profiles")));
            assert_eq!(p.interval, None);
            assert_eq!(fs::read_to_string(&p.path).unwrap(), yaml);
        }

        let merged = original.clone().restore(linked, &data, &exe).unwrap();
        // The remote link already exists and the broken config fails validation.
        assert_eq!(merged.items.len(), 4);
        assert_eq!(merged.items[3].name, "local");
        assert_eq!(merged.active, Some(2));
    }
    #[test]
    #[ignore = "requires packaged Concord"]
    fn live_library() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let exe = PathBuf::from(std::env::var_os("CLASHLITE_TEST_EXE").unwrap());
        let file = root.join("local.yaml");
        let free = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = free.local_addr().unwrap().port();
        let yaml = format!("mixed-port: {port}\nmode: direct\nrules: ['MATCH,DIRECT']\n");
        fs::write(&file, &yaml).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!(
            "http://{}/sub?private_token",
            listener.local_addr().unwrap()
        );
        let remote = yaml.replace("direct", "rule");
        let changed = remote.replace("rule\n", "global\n");
        std::thread::spawn(move || {
            for body in [&remote, &changed, "<html>invalid</html>"] {
                let (mut stream, _) = listener.accept().unwrap();
                let mut buf = [0u8; 4096];
                let _ = stream.read(&mut buf).unwrap();
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
            }
        });
        let (tx, rx) = mpsc::channel();
        let (done, wait) = mpsc::channel();
        let svc = service::serve(
            root.into(),
            exe,
            move |s| tx.send(s).unwrap(),
            |_| {},
            |_| {},
            |_| {},
            move || done.send(()).unwrap(),
        );
        let recv = || rx.recv_timeout(Duration::from_secs(40)).unwrap();
        let op = |op, ok| {
            svc.send(Message::Subscription(op)).unwrap();
            let mut busy = false;
            loop {
                let s: Status = recv();
                if s.library.busy {
                    busy = true;
                }
                if busy
                    && !s.library.busy
                    && let Some(r) = &s.library.result
                {
                    assert_eq!(r.is_ok(), ok, "{r:?}");
                    return s;
                }
            }
        };
        assert!(recv().library.cards.is_empty());
        let local = Source::Local(file.clone());
        let s = op(Operation::Import(local.clone()), true);
        assert_eq!(s.yaml, "local.yaml");
        op(Operation::Import(local), false);
        let s = op(Operation::Import(Source::Remote(url)), true);
        assert!(!serde_json::to_string(&s).unwrap().contains("private_token"));
        assert_eq!(s.library.cards.len(), 2);
        assert_eq!(s.yaml, "local.yaml");
        drop(free);
        svc.send(Message::Run(Action::Start)).unwrap();
        assert_eq!(recv().phase, Phase::Starting);
        assert_eq!(recv().phase, Phase::Running);
        let rule = crate::routing::imported(&serde_yaml::from_str(&yaml).unwrap())[0].clone();
        let change = |target: Option<&str>| Operation::Retarget {
            id: 1,
            rule: rule.clone(),
            target: target.map(String::from),
        };
        let changed = op(change(Some("DIRECT")), true);
        assert_eq!(
            changed.library.cards[0].routes.target(&rule),
            Some("DIRECT")
        );
        let restored: Files =
            serde_json::from_slice(&fs::read(root.join("files.json")).unwrap()).unwrap();
        assert_eq!(
            restored.profiles.routes().unwrap().target(&rule),
            Some("DIRECT")
        );
        assert_eq!(fs::read_to_string(&file).unwrap(), yaml);
        assert!(
            op(change(None), true).library.cards[0]
                .routes
                .overrides
                .is_empty()
        );
        let route = |target: Option<&str>| Operation::Route {
            id: 1,
            process: "demo.exe".into(),
            target: target.map(String::from),
        };
        let s = op(route(Some("DIRECT")), true);
        assert_eq!(s.library.cards[0].routes.apps["demo.exe"], "DIRECT");
        assert_eq!(s.phase, Phase::Running);
        fs::write(&file, "invalid").unwrap();
        assert_eq!(op(Operation::Update(1), false).phase, Phase::Running);
        fs::write(&file, yaml.replace("direct", "rule")).unwrap();
        let save = |text: String| Operation::SaveLocal {
            id: 1,
            original: file_hash(&yaml),
            text,
        };
        op(save("bad".into()), false);
        op(save(yaml.clone()), false);
        assert_eq!(
            fs::read_to_string(&file).unwrap(),
            yaml.replace("direct", "rule")
        );
        fs::write(&file, &yaml).unwrap();
        let edited = op(save(yaml.replace("direct", "rule")), true);
        assert_eq!(
            fs::read_to_string(&file).unwrap(),
            yaml.replace("direct", "rule")
        );
        assert_eq!(edited.mode.as_str(), "rule");
        assert_eq!(edited.library.cards[0].routes.apps["demo.exe"], "DIRECT");
        assert!(
            op(route(None), true).library.cards[0]
                .routes
                .apps
                .is_empty()
        );
        fs::write(&file, &yaml).unwrap();
        let s = op(Operation::Select(2), true);
        assert!(s.library.cards[1].routes.apps.is_empty());
        assert_eq!(s.mode.as_str(), "rule");
        let s = op(Operation::Update(2), true);
        assert_eq!(s.phase, Phase::Running);
        assert_eq!(s.mode.as_str(), "global");
        let before = fs::read(root.join("files.json")).unwrap();
        let s = op(Operation::Update(2), false);
        assert_eq!(s.phase, Phase::Running);
        assert_eq!(before, fs::read(root.join("files.json")).unwrap());
        let s = op(
            Operation::Edit {
                interval: None,
                via: FetchVia::Auto,
                transform: None,
                id: 2,
                name: "工作".into(),
                source: None,
            },
            true,
        );
        assert_eq!(s.yaml, "工作");
        op(Operation::Update(1), true);
        let s = op(Operation::Remove(2), true);
        assert_eq!(s.mode.as_str(), "direct");
        op(Operation::Remove(1), false);
        assert_eq!(fs::read_to_string(&file).unwrap(), yaml);
        assert_eq!(fs::read_dir(root.join("profiles")).unwrap().count(), 1);
        svc.send(Message::Quit).unwrap();
        wait.recv_timeout(Duration::from_secs(5)).unwrap();
    }

    #[test]
    fn reorder_moves_and_pins_profiles() {
        let mut catalog = Catalog {
            items: [1u64, 2, 3]
                .into_iter()
                .map(|id| Profile {
                    draft: None,
                    via: FetchVia::Auto,
                    choices: Default::default(),
                    interval: None,
                    attempted: 0,
                    routes: Routes::default(),
                    id,
                    name: format!("p{id}"),
                    source: Source::Remote(format!("https://example.com/{id}.yaml")),
                    path: PathBuf::from(format!("/tmp/p{id}.yaml")),
                    updated: 1,
                    nodes: Some(1),
                    usage: None,
                })
                .collect(),
            active: Some(2),
        };
        let dir = tempfile::tempdir().unwrap();
        let exe = PathBuf::from("/nonexistent");
        catalog = catalog
            .apply(Operation::Reorder { id: 3, to: 0 }, dir.path(), &exe)
            .unwrap();
        let ids: Vec<u64> = catalog.items.iter().map(|p| p.id).collect();
        assert_eq!(ids, vec![3, 1, 2]);
        assert_eq!(catalog.active, Some(2));

        catalog = catalog
            .apply(Operation::Reorder { id: 3, to: 99 }, dir.path(), &exe)
            .unwrap();
        let ids: Vec<u64> = catalog.items.iter().map(|p| p.id).collect();
        assert_eq!(ids, vec![1, 2, 3]);
    }

    #[test]
    fn merge_profiles_deduplicates_proxy_names() {
        let a = "proxies:\n  - {name: HK-1, type: ss, server: 1.1.1.1, port: 443, cipher: aes-128-gcm, password: a}\n  - {name: JP-1, type: ss, server: 1.1.1.2, port: 443, cipher: aes-128-gcm, password: a}\n";
        let b = "proxies:\n  - {name: HK-1, type: ss, server: 2.2.2.2, port: 443, cipher: aes-128-gcm, password: b}\n";
        let merged = merge_profiles(&[("Alpha", a), ("Beta", b)]).unwrap();
        let doc: serde_yaml::Value = serde_yaml::from_str(&merged).unwrap();
        let names: Vec<&str> = doc["proxies"]
            .as_sequence()
            .unwrap()
            .iter()
            .map(|p| p["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, vec!["HK-1", "JP-1", "HK-1 [Beta]"]);
        assert_eq!(doc["proxy-groups"].as_sequence().unwrap().len(), 2);
        assert_eq!(doc["rules"].as_sequence().unwrap().len(), 1);
    }
}
