use crate::core::Files;
use crate::i18n::t;
use crate::routing::Routes;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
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
    /// Refreshes exactly these profiles; used to retry the failures of an `UpdateAll`.
    UpdateMany(Vec<u64>),
    Select(u64),
    Remove(u64),
    /// Puts back the card removed last, at its old position and without taking over
    /// a configuration the user enabled in the meantime.
    UndoRemove,
    /// Makes a kept earlier version of a card its current content, as a new version.
    RestoreVersion {
        id: u64,
        version: String,
    },
    /// Copies a kept earlier version into a new local card; the source card is untouched.
    SaveVersionAs {
        id: u64,
        version: String,
        name: String,
    },
    /// Copies a card's current content into a new local card without its link or
    /// schedule: the way to keep what a remote card has without its URL.
    SaveLocalCopy {
        id: u64,
        name: String,
    },
    /// Keeps the text of an open document as a new local card, for a source that
    /// changed since it was opened or a change that must not replace the card.
    SaveDraftAs {
        id: u64,
        text: String,
        name: String,
    },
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
        #[serde(default, skip_serializing_if = "Option::is_none")]
        user_agent: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        timeout_secs: Option<u32>,
        #[serde(default)]
        transform: Option<crate::routing::NodeTransform>,
        id: u64,
        name: String,
        source: Option<Source>,
    },
}
/// A card the service can put back after a removal. It is part of the catalog so the
/// files survive a restart inside the undo window and are discarded on the next load.
#[derive(Clone, Serialize, Deserialize)]
pub struct RemovedCard {
    index: usize,
    profile: Profile,
    was_active: bool,
    /// The configuration the removal fell back to, when the card was the enabled one.
    fallback: Option<u64>,
}

impl RemovedCard {
    /// Whether the card was the enabled configuration when it was removed.
    pub(crate) fn was_active(&self) -> bool {
        self.was_active
    }

    pub(crate) fn fallback(&self) -> Option<u64> {
        self.fallback
    }

    pub(crate) fn name(&self) -> &str {
        &self.profile.name
    }

    /// The removal can no longer be undone, so the card's own files go with it: the
    /// managed cache copy and the kept versions. A file the user imported in place is
    /// never touched.
    pub(crate) fn discard(&self, dir: &Path) {
        let managed = self.profile.path.parent() == Some(dir.join("profiles").as_path())
            && self
                .profile
                .path
                .file_name()
                .is_some_and(|x| x.to_string_lossy().starts_with("profile-"));
        if managed {
            let _ = fs::remove_file(&self.profile.path);
        }
        let _ = fs::remove_dir_all(history_dir(dir, self.profile.id));
    }
}

/// How many earlier versions of one card's configuration are kept.
pub const HISTORY_KEPT: usize = 10;

/// An earlier version of a card's configuration, kept next to the card's cache with
/// the same protection as the cache itself.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Version {
    /// Content hash; names the stored file.
    pub id: String,
    /// When this content was adopted. `0` for content that predates the record.
    pub at: u64,
    /// When it was replaced and therefore recorded.
    pub saved: u64,
    /// `update`, `edit` or `restore`, by what replaced it.
    pub kind: String,
    pub nodes: Option<usize>,
}

#[derive(Default, Serialize, Deserialize)]
struct HistoryIndex(Vec<Version>);

fn history_dir(dir: &Path, id: u64) -> PathBuf {
    dir.join("history").join(id.to_string())
}

/// Writes JSON through a temporary file so an interrupted write leaves the old index.
fn atomic_json<T: serde::Serialize>(path: &Path, value: &T) -> Result<()> {
    let mut tmp =
        tempfile::NamedTempFile::new_in(path.parent().ok_or_else(io)?).map_err(|_| io())?;
    tmp.write_all(&serde_json::to_vec(value).map_err(|_| io())?)
        .map_err(|_| io())?;
    tmp.as_file().sync_all().map_err(|_| io())?;
    tmp.persist(path).map_err(|_| io())?;
    Ok(())
}

#[derive(Debug)]
pub struct PrepareError {
    pub message: &'static str,
    missing: Vec<(u64, Vec<String>)>,
}

impl From<&'static str> for PrepareError {
    fn from(message: &'static str) -> Self {
        Self {
            message,
            missing: Vec::new(),
        }
    }
}

pub type Prepared = std::result::Result<Catalog, PrepareError>;

#[derive(Default, Clone, Serialize, Deserialize)]
pub struct Catalog {
    items: Vec<Profile>,
    active: Option<u64>,
    /// The card removed last while its removal can still be undone. Boxed so every
    /// catalog stays small; one card is most of what the catalog itself weighs.
    #[serde(default)]
    removed: Option<Box<RemovedCard>>,
    /// Cards whose undo ended with a change that is not saved yet. Their files go
    /// once it is (`purge_removed`), so a refused change leaves the card undoable.
    #[serde(default)]
    superseded: Vec<RemovedCard>,
    /// What the last `UpdateAll` / `UpdateMany` did to each profile. It rides with
    /// the catalog the batch produced so the service can report every item.
    #[serde(skip)]
    batch: Option<Batch>,
}

/// Per-profile outcome of one batch refresh.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Batch {
    /// Content changed and a new snapshot was kept.
    pub updated: Vec<u64>,
    /// The source returned the same bytes, so nothing was replaced.
    pub unchanged: Vec<u64>,
    pub failed: Vec<(u64, String)>,
    /// Never started because the run was cancelled, or not remote so nothing to fetch.
    pub cancelled: Vec<u64>,
}

impl Batch {
    /// Localized count summary joined in a fixed order; empty parts are left out.
    pub fn summary(&self) -> String {
        let s = &t().subscription;
        let count = |n: usize| n.to_string();
        let parts: Vec<String> = [
            (!self.updated.is_empty()).then(|| s.batch_updated(count(self.updated.len()))),
            (!self.unchanged.is_empty()).then(|| s.batch_unchanged(count(self.unchanged.len()))),
            (!self.failed.is_empty()).then(|| s.batch_failed(count(self.failed.len()))),
            (!self.cancelled.is_empty()).then(|| s.batch_cancelled(count(self.cancelled.len()))),
        ]
        .into_iter()
        .flatten()
        .collect();
        if parts.is_empty() {
            return s.batch_nothing.into();
        }
        parts.join(s.batch_separator)
    }
    /// True when no profile ended up refreshed or confirmed current.
    pub fn nothing_done(&self) -> bool {
        self.updated.is_empty() && self.unchanged.is_empty()
    }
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    user_agent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    timeout_secs: Option<u32>,
    #[serde(skip)]
    attempted: u64,
    #[serde(skip)]
    missing_targets: Vec<String>,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_agent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_secs: Option<u32>,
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
    pub missing_targets: Vec<String>,
    #[serde(default)]
    pub interval: Option<u32>,
    #[serde(default)]
    pub via: FetchVia,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_agent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_secs: Option<u32>,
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
    /// A link as the catalog stores it, or why it cannot be one.
    pub(crate) fn validate(self) -> Result<Self> {
        self.normalize()
    }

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
    fn load(
        &self,
        via: FetchVia,
        port: Option<u16>,
        user_agent: Option<&str>,
        timeout_secs: Option<u32>,
    ) -> Result<Fetched> {
        let fetched = match self {
            Self::Local(p) => Fetched {
                body: read_snapshot(p)?,
                usage: None,
                title: None,
            },
            Self::Remote(url) if locked(url) => {
                return Err(t().subscription.locked);
            }
            Self::Remote(url) => download(url, via, port, user_agent, timeout_secs)?,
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

/// Read-only fetch of a subscription link that has not been imported yet, for the
/// onboarding preview. The link is validated the same way an import validates it.
/// Returns the converted body, the title from the response headers and the normalized
/// link to store when the user goes ahead.
pub(crate) fn fetch_remote(
    url: &str,
) -> std::result::Result<(String, Option<String>, String), &'static str> {
    let source = Source::Remote(url.to_owned()).normalize()?;
    let fetched = source.load(FetchVia::Auto, None, None, None)?;
    let link = match source {
        Source::Remote(link) => link,
        Source::Local(_) => return Err(t().subscription.invalid_link),
    };
    Ok((fetched.body, fetched.title, link))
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
/// A name the user chose for a card: trimmed, 1 to 64 characters, none a control one.
fn user_name(name: String) -> Result<String> {
    let name = name.trim().to_owned();
    if name.is_empty() || name.chars().count() > 64 || name.chars().any(char::is_control) {
        return Err(t().subscription.name_length);
    }
    Ok(name)
}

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
pub(crate) fn sanitize_user_agent(ua: Option<String>) -> Result<Option<String>> {
    let Some(raw) = ua else {
        return Ok(None);
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.len() > 256 || trimmed.chars().any(char::is_control) {
        return Err(t().subscription.invalid_user_agent);
    }
    Ok(Some(trimmed.to_owned()))
}

pub(crate) fn sanitize_timeout(secs: Option<u32>) -> Result<Option<u32>> {
    match secs {
        None => Ok(None),
        Some(n) if (5..=120).contains(&n) => Ok(Some(n)),
        Some(_) => Err(t().subscription.invalid_timeout),
    }
}

// A retry gets fresh pipes and files. Never append to a partial subscription.
fn download(
    url: &str,
    via: FetchVia,
    port: Option<u16>,
    user_agent: Option<&str>,
    timeout_secs: Option<u32>,
) -> Result<Fetched> {
    let mut retry = false;
    match download_once(url, via, port, user_agent, timeout_secs, &mut retry) {
        Err(_) if retry => {
            std::thread::sleep(std::time::Duration::from_secs(2));
            download_once(url, via, port, user_agent, timeout_secs, &mut retry)
        }
        result => result,
    }
}

fn curl_failure(code: Option<i32>, headers: &str) -> (&'static str, bool) {
    let s = &t().subscription;
    match code {
        Some(51 | 58 | 60 | 77 | 83 | 90 | 91) => (s.certificate, false),
        Some(5 | 6 | 7 | 18 | 28 | 52 | 55 | 56 | 92) => (s.network, true),
        Some(22) => {
            let status = headers
                .lines()
                .rev()
                .find(|line| line.starts_with("HTTP/"))
                .and_then(|line| line.split_whitespace().nth(1))
                .and_then(|s| s.parse::<u16>().ok());
            match status {
                Some(408 | 500 | 502 | 503 | 504) => (s.unavailable, true),
                Some(429) => (s.rate_limited, false),
                _ => (s.fetch, false),
            }
        }
        _ => (s.fetch, false),
    }
}

fn download_once(
    url: &str,
    via: FetchVia,
    port: Option<u16>,
    user_agent: Option<&str>,
    timeout_secs: Option<u32>,
    retry: &mut bool,
) -> Result<Fetched> {
    let proxy_arg = match via {
        FetchVia::Auto | FetchVia::Direct => None,
        FetchVia::Proxy => {
            let Some(port) = port else {
                return Err(t().subscription.proxy_required);
            };
            Some(format!("http://127.0.0.1:{port}"))
        }
    };
    let max_time = timeout_secs.unwrap_or(25).clamp(5, 120).to_string();
    let connect_timeout = timeout_secs.unwrap_or(25).clamp(5, 8).to_string();
    let default_ua = concat!(
        "mihomo (Clash.Meta compatible) Clash-Lite/",
        env!("CARGO_PKG_VERSION"),
        " Concord"
    );
    let ua = user_agent
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(default_ua);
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
            &connect_timeout,
            "--max-time",
            &max_time,
            "--user-agent",
            // Request the extended Clash.Meta format without claiming a third-party version.
            ua,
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
    let mut dump = String::new();
    let _ =
        fs::File::open(headers.path()).and_then(|f| f.take(256 * 1024).read_to_string(&mut dump));
    if !status.success() {
        let (message, transient) = curl_failure(status.code(), &dump);
        *retry = transient;
        return Err(message);
    }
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
                user_agent: None,
                timeout_secs: None,
                attempted: 0,
                missing_targets: Vec::new(),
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

    /// The earlier versions of one card, newest first.
    pub fn history(&self, dir: &Path, id: u64) -> Vec<Version> {
        let Some(index) = self.load_history(dir, id) else {
            return Vec::new();
        };
        index
            .0
            .into_iter()
            .filter(|v| {
                history_dir(dir, id)
                    .join(format!("{}.yaml", v.id))
                    .is_file()
            })
            .collect()
    }

    fn load_history(&self, dir: &Path, id: u64) -> Option<HistoryIndex> {
        serde_json::from_slice(&fs::read(history_dir(dir, id).join("index.json")).ok()?).ok()
    }

    /// The text of one kept version.
    pub fn version_text(dir: &Path, id: u64, version: &str) -> Result<String> {
        if version.len() != 64 || !version.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(t().subscription.missing);
        }
        let text = read_snapshot(&history_dir(dir, id).join(format!("{version}.yaml")))?;
        if file_hash(&text) != version {
            return Err(t().subscription.missing);
        }
        Ok(text)
    }

    /// Records the content a card is about to lose as its newest earlier version.
    /// Best effort: a history that cannot be written never blocks the change itself.
    fn archive(&self, dir: &Path, id: u64, replacing: &str, kind: &str) {
        let Some(old) = self.items.iter().find(|p| p.id == id) else {
            return;
        };
        let Ok(text) = read_snapshot(&old.path) else {
            return;
        };
        let hash = file_hash(&text);
        if hash == replacing {
            return;
        }
        let folder = history_dir(dir, id);
        if fs::create_dir_all(&folder).is_err() {
            return;
        }
        let file = folder.join(format!("{hash}.yaml"));
        if !file.exists() {
            // The same protection as the cache: a private file, written once.
            let Ok(mut tmp) = tempfile::Builder::new()
                .prefix(".version-")
                .suffix(".tmp")
                .tempfile_in(&folder)
            else {
                return;
            };
            if tmp.write_all(text.as_bytes()).is_err()
                || tmp.as_file().sync_all().is_err()
                || tmp.persist(&file).is_err()
            {
                return;
            }
        }
        let mut index = self.load_history(dir, id).unwrap_or_default();
        // The same content recorded again is the same version, only newer.
        let (at, mut nodes) = (old.updated, old.nodes);
        if let Some(position) = index.0.iter().position(|v| v.id == hash) {
            let previous = index.0.remove(position);
            nodes = nodes.or(previous.nodes);
        }
        index.0.insert(
            0,
            Version {
                id: hash,
                at,
                saved: now(),
                kind: kind.to_owned(),
                nodes,
            },
        );
        for dropped in index.0.drain(HISTORY_KEPT.min(index.0.len())..) {
            let _ = fs::remove_file(folder.join(format!("{}.yaml", dropped.id)));
        }
        let _ = atomic_json(&folder.join("index.json"), &index);
    }

    /// The card a removal is still able to put back.
    pub(crate) fn removed_card(&self) -> Option<&RemovedCard> {
        self.removed.as_deref()
    }

    /// Ends the undo window. The kept card is deleted by `purge_removed` once the
    /// change that ended it is saved; a refused change never replaces the catalog,
    /// so the window stays open and the card stays undoable.
    fn close_removal(&mut self) {
        if let Some(kept) = self.removed.take() {
            self.superseded.push(*kept);
        }
    }

    /// Deletes the files of the cards whose undo ended.
    pub(crate) fn purge_removed(&mut self, dir: &Path) {
        for kept in self.superseded.drain(..) {
            kept.discard(dir);
        }
    }

    /// Ends the undo window recorded by an earlier run, which has no strip to show it.
    pub(crate) fn discard_removed(&mut self, dir: &Path) {
        self.close_removal();
        self.purge_removed(dir);
    }

    /// Puts a removed card back where it was. The enabled configuration is only
    /// reclaimed when `reclaim` says the user has not chosen another one since.
    pub(crate) fn undo_remove(mut self, reclaim: bool) -> Result<Self> {
        let removed = self
            .removed
            .take()
            .ok_or(t().subscription.nothing_to_undo)?;
        let profile = &removed.profile;
        if self.items.iter().any(|p| p.id == profile.id) {
            return Ok(self);
        }
        // The cache outlives the removal only while it can be undone.
        read_snapshot(&profile.path)?;
        let index = removed.index.min(self.items.len());
        self.items.insert(index, profile.clone());
        if reclaim {
            self.active = Some(self.items[index].id);
        }
        Ok(self)
    }
    pub(crate) fn active_id(&self) -> Option<u64> {
        self.active
    }
    pub fn cards(&self) -> Vec<Card> {
        self.items
            .iter()
            .map(|p| Card {
                draft: p.draft.clone(),
                missing_targets: p.missing_targets.clone(),
                interval: p.interval,
                via: p.via,
                user_agent: p.user_agent.clone(),
                timeout_secs: p.timeout_secs,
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
            p.routes.retain_missing(&mut p.missing_targets);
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

    /// Routing overrides of one profile by id, active or not.
    pub fn routes_for(&self, id: u64) -> Routes {
        self.items
            .iter()
            .find(|p| p.id == id)
            .map(|p| p.routes.clone())
            .unwrap_or_default()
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
            missing_targets: Vec::new(),
            choices: existing
                .map(|i| self.items[i].choices.clone())
                .unwrap_or_default(),
            interval: None,
            via: FetchVia::Auto,
            user_agent: None,
            timeout_secs: None,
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
        // Content was added or replaced, so an earlier removal is final.
        self.close_removal();
        Ok(self)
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
        self.apply_via(op, dir, exe, None).map_err(|e| e.message)
    }

    pub fn record_failure(&mut self, error: PrepareError) {
        for (id, names) in error.missing {
            if let Some(profile) = self.items.iter_mut().find(|p| p.id == id) {
                profile.missing_targets = names;
            }
        }
    }

    pub fn apply_via(self, op: Operation, dir: &Path, exe: &Path, port: Option<u16>) -> Prepared {
        self.apply_via_cancellable(op, dir, exe, port, None)
    }

    /// `cancel` only stops a batch refresh before its next download; the download
    /// already in flight is bounded by its own timeout and is kept when it succeeds.
    pub fn apply_via_cancellable(
        mut self,
        op: Operation,
        dir: &Path,
        exe: &Path,
        port: Option<u16>,
        cancel: Option<&AtomicBool>,
    ) -> Prepared {
        use Operation::*;
        let refresh = matches!(op, Update(_));
        // `(expected hash of the file being replaced, new text)`; no hash for a restore.
        let mut draft: Option<(Option<String>, String)> = None;
        let mut managed_edit = false;
        let mut fetch_via = FetchVia::Auto;
        let mut fetch_ua: Option<String> = None;
        let mut fetch_timeout: Option<u32> = None;
        // What replaces a card's content, for the history record.
        let mut kind = "update";
        let (id, source, name) = match op {
            SaveLocal { id, original, text } => {
                let p = &self.items[self.index(id)?];
                let Source::Local(path) = &p.source else {
                    return Err(t().subscription.local_only.into());
                };
                if text.len() as u64 > MAX {
                    return Err(t().subscription.too_large.into());
                }
                if path
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("json"))
                    && serde_json::from_str::<serde_json::Value>(&text).is_err()
                {
                    return Err(t().subscription.invalid_json.into());
                }
                // A published draft uses its cache as the source. Editing it
                // in place would make the unchanged-content check skip restart
                // and destroy the rollback copy before the new core starts.
                managed_edit =
                    path == &p.path && p.path.parent() == Some(dir.join("profiles").as_path());
                kind = "edit";
                draft = Some((Some(original), text));
                (
                    Some(id),
                    p.source.clone().normalize()?,
                    Some(p.name.clone()),
                )
            }
            Smart { id, .. } | RefreshSmart(id) => {
                if Some(id) != self.active {
                    return Err(t().subscription.changed.into());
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
                    return Err(t().subscription.changed.into());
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
                    return Err(t().subscription.changed.into());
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
                    return Err(t().subscription.changed.into());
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
                    return Err(t().subscription.changed.into());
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
                let was_active = self.active == Some(id);
                let profile = self.items.remove(i);
                if was_active {
                    self.active = self.items.first().map(|p| p.id);
                }
                // Only the latest removal can be undone.
                self.close_removal();
                self.removed = Some(Box::new(RemovedCard {
                    index: i,
                    profile,
                    was_active,
                    fallback: was_active.then_some(self.active).flatten(),
                }));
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
                    return Err(t().subscription.merge_need_two.into());
                }
                let trimmed = name.trim();
                let final_name = if trimmed.is_empty() {
                    t().subscription.merged_name.to_owned()
                } else {
                    if trimmed.chars().count() > 64 || trimmed.chars().any(char::is_control) {
                        return Err(t().subscription.name_length.into());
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
            // Undo goes through `undo_remove`, which alone knows the kept card.
            UndoRemove => return Err(t().subscription.nothing_to_undo.into()),
            Import(s) => (None, s.normalize()?, None),
            RestoreVersion { id, version } => {
                let i = self.index(id)?;
                let text = Self::version_text(dir, id, &version)?;
                // The stored content is checked like a save; a broken version never
                // replaces the current one.
                kind = "restore";
                draft = Some((None, text));
                (
                    Some(id),
                    self.items[i].source.clone().normalize()?,
                    Some(self.items[i].name.clone()),
                )
            }
            SaveVersionAs { id, version, name } => {
                let name = user_name(name)?;
                let text = Self::version_text(dir, id, &version)?;
                let path = keep(&dir.join("profiles"), "version-", &text)?;
                draft = Some((None, text));
                (None, Source::Local(path).normalize()?, Some(name))
            }
            SaveLocalCopy { id, name } => {
                let name = user_name(name)?;
                let text = read_snapshot(&self.items[self.index(id)?].path)?;
                let path = keep(&dir.join("profiles"), "version-", &text)?;
                draft = Some((None, text));
                (None, Source::Local(path).normalize()?, Some(name))
            }
            SaveDraftAs { id, text, name } => {
                let name = user_name(name)?;
                // Checked like a save of the card it came from.
                let p = &self.items[self.index(id)?];
                if text.len() as u64 > MAX {
                    return Err(t().subscription.too_large.into());
                }
                if p.path
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("json"))
                    && serde_json::from_str::<serde_json::Value>(&text).is_err()
                {
                    return Err(t().subscription.invalid_json.into());
                }
                let path = keep(&dir.join("profiles"), "version-", &text)?;
                draft = Some((None, text));
                (None, Source::Local(path).normalize()?, Some(name))
            }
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
                fetch_ua = p.user_agent.clone();
                fetch_timeout = p.timeout_secs;
                (
                    Some(id),
                    p.source.clone().normalize()?,
                    Some(p.name.clone()),
                )
            }
            UpdateAll | UpdateMany(_) => {
                let ids: Vec<u64> = match op {
                    UpdateMany(ids) => ids,
                    _ => self
                        .items
                        .iter()
                        .filter(|p| matches!(p.source, Source::Remote(_)))
                        .map(|p| p.id)
                        .collect(),
                };
                if ids.is_empty() {
                    return Err(t().subscription.remote_only.into());
                }
                return self.update_batch(&ids, dir, exe, port, cancel);
            }
            Edit {
                id,
                name,
                source,
                interval,
                via,
                user_agent,
                timeout_secs,
                transform,
            } => {
                let name = user_name(name)?;
                let user_agent = sanitize_user_agent(user_agent)?;
                let timeout_secs = sanitize_timeout(timeout_secs)?;
                let i = self.index(id)?;
                if let Some(m) = interval {
                    if !(1..=10080).contains(&m) {
                        return Err(t().subscription.interval_range.into());
                    }
                    if !matches!(
                        source.as_ref().unwrap_or(&self.items[i].source),
                        Source::Remote(_)
                    ) {
                        return Err(t().subscription.remote_only.into());
                    }
                }
                self.items[i].interval = interval;
                self.items[i].via = via;
                self.items[i].user_agent = user_agent.clone();
                self.items[i].timeout_secs = timeout_secs;
                fetch_via = via;
                fetch_ua = user_agent;
                fetch_timeout = timeout_secs;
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
            return Err(t().subscription.duplicate.into());
        }
        let (original, raw, usage, title) = match &draft {
            Some((before, text)) => (before.as_deref(), text.clone(), None, None),
            None => {
                let fetched = source.load(fetch_via, port, fetch_ua.as_deref(), fetch_timeout)?;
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
        let nodes = crate::core::inspect(exe, dir, &raw, &routes).map_err(|message| {
            if refresh
                && let Some(id) = id
                && (message == t().routing.missing_target || message == t().routing.group_members)
            {
                let names = routes.missing_targets(&raw);
                if !names.is_empty() {
                    return PrepareError {
                        message: t().subscription.missing_targets,
                        missing: vec![(id, names)],
                    };
                }
            }
            PrepareError::from(message)
        })?;
        // A user's file is only written when it is still what the editor opened.
        if let (Some(before), Source::Local(path)) = (original, &source) {
            let mut tmp =
                tempfile::NamedTempFile::new_in(path.parent().ok_or(io())?).map_err(|_| io())?;
            tmp.write_all(raw.as_bytes()).map_err(|_| io())?;
            tmp.as_file().sync_all().map_err(|_| io())?;
            if file_hash(&read_snapshot(path)?) != before {
                return Err(t().subscription.file_changed.into());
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
                old.missing_targets.clear();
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
            // The content about to be replaced becomes the card's newest earlier version.
            self.archive(dir, id, &file_hash(&raw), kind);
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
            user_agent: self
                .items
                .iter()
                .find(|p| Some(p.id) == id)
                .map_or(fetch_ua, |p| p.user_agent.clone()),
            timeout_secs: self
                .items
                .iter()
                .find(|p| Some(p.id) == id)
                .map_or(fetch_timeout, |p| p.timeout_secs),
            attempted: 0,
            missing_targets: Vec::new(),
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
        // Content was added or replaced, so an earlier removal is final.
        self.close_removal();
        Ok(self)
    }
    /// Hands the outcome of the batch this catalog came from to its caller, once.
    pub(crate) fn take_batch(&mut self) -> Option<Batch> {
        self.batch.take()
    }
    /// Refreshes each profile in turn and keeps every success. A cancelled run
    /// stops before the next download; the one already in flight finishes and counts.
    fn update_batch(
        self,
        ids: &[u64],
        dir: &Path,
        exe: &Path,
        port: Option<u16>,
        cancel: Option<&AtomicBool>,
    ) -> Prepared {
        let mut current = self;
        let mut batch = Batch::default();
        let mut missing = Vec::new();
        for id in ids {
            // Local profiles have nothing to download, so they are reported, not fetched.
            let remote = current
                .items
                .get(current.index(*id)?)
                .is_some_and(|p| matches!(p.source, Source::Remote(_)));
            if !remote || cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
                batch.cancelled.push(*id);
                continue;
            }
            // A changed snapshot is always written to a new cache file.
            let before = current.items[current.index(*id)?].path.clone();
            match current
                .clone()
                .apply_via(Operation::Update(*id), dir, exe, port)
            {
                Ok(next) => {
                    if next.items[next.index(*id)?].path == before {
                        batch.unchanged.push(*id);
                    } else {
                        batch.updated.push(*id);
                    }
                    current = next;
                }
                Err(e) => {
                    missing.extend(e.missing);
                    batch.failed.push((*id, e.message.to_owned()));
                }
            }
        }
        if !missing.is_empty() {
            current.record_failure(PrepareError {
                message: t().subscription.missing_targets,
                missing,
            });
        }
        current.batch = Some(batch);
        Ok(current)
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
                user_agent: p.user_agent.clone(),
                timeout_secs: p.timeout_secs,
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
    pub fn restore(self, saved: Vec<Exported>, dir: &Path, exe: &Path) -> Result<Self> {
        self.restore_with(saved, dir, exe, true)
    }
    /// `verify = false` stores profiles without consulting the kernel. Only onboarding
    /// uses it when no usable kernel exists: every profile is then stored unenabled with
    /// an unknown node count, and enabling or updating one later validates it again.
    pub(crate) fn restore_with(
        mut self,
        saved: Vec<Exported>,
        dir: &Path,
        exe: &Path,
        verify: bool,
    ) -> Result<Self> {
        fs::create_dir_all(dir).map_err(|_| io())?;
        if verify {
            crate::service::verify_core(exe)?;
        }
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
            let nodes = if verify {
                let Ok(nodes) = crate::core::inspect(exe, dir, &e.config, &e.routes) else {
                    continue;
                };
                Some(nodes)
            } else {
                None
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
                user_agent: sanitize_user_agent(e.user_agent).ok().flatten(),
                timeout_secs: sanitize_timeout(e.timeout_secs).ok().flatten(),
                attempted: 0,
                missing_targets: Vec::new(),
                routes: e.routes,
                id,
                name: e.name,
                source,
                path,
                updated: now(),
                nodes,
                usage: None,
            });
        }
        // An unverified profile must not become the enabled configuration by default.
        if verify && self.active.is_none() {
            self.active = first;
        }
        self.close_removal();
        Ok(self)
    }
    // Only discard superseded managed snapshots, never the user's original file.
    pub fn cleanup(&self, kept: &Files, dir: &Path) {
        let kept_paths = kept
            .profiles
            .items
            .iter()
            .map(|p| &p.path)
            .chain(kept.profiles.removed.iter().map(|r| &r.profile.path));
        for p in &self.items {
            if p.updated != 0
                && p.path.parent() == Some(dir.join("profiles").as_path())
                && p.path
                    .file_name()
                    .is_some_and(|x| x.to_string_lossy().starts_with("profile-"))
                && !kept_paths.clone().any(|k| k == &p.path)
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
    #[ignore = "requires packaged Concord and loopback curl"]
    fn live_missing_targets_keep_last_good_profile_and_clear_after_refresh() {
        use std::io::{BufRead, BufReader};
        let dir = tempfile::tempdir().unwrap();
        let exe = PathBuf::from(std::env::var_os("CLASHLITE_TEST_EXE").unwrap());
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/sub", listener.local_addr().unwrap());
        let valid = "proxies: [{name: Node, type: socks5, server: 127.0.0.1, port: 9}]\nproxy-groups: [{name: Pick, type: select, proxies: [Node]}]\nrules: ['MATCH,DIRECT']\n";
        let peer = std::thread::spawn(move || {
            for (status, body) in [
                ("503 Unavailable", ""),
                ("200 OK", valid),
                // Single refresh fails, then only the first of two batch refreshes fails.
                ("200 OK", "rules: ['MATCH,DIRECT']\n"),
                ("200 OK", "rules: ['MATCH,DIRECT']\n"),
                ("200 OK", valid),
                ("200 OK", valid),
            ] {
                let (mut stream, _) = listener.accept().unwrap();
                for line in BufReader::new(&stream).lines() {
                    if line.unwrap().is_empty() {
                        break;
                    }
                }
                write!(
                    stream,
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
            }
        });
        let mut c = Catalog::default()
            .apply(
                Operation::Import(Source::Remote(url.clone())),
                dir.path(),
                &exe,
            )
            .unwrap();
        c.items[0]
            .routes
            .apps
            .insert("demo.exe".into(), "Pick".into());
        c.items[0]
            .routes
            .sites
            .insert("example.org".into(), "Node".into());
        let file = c.current();
        let failure = c
            .clone()
            .apply_via(Operation::Update(1), dir.path(), &exe, None)
            .err()
            .unwrap();
        assert_eq!(failure.message, t().subscription.missing_targets);
        c.record_failure(failure);
        assert_eq!(c.cards()[0].missing_targets, ["Node", "Pick"]);
        assert_eq!(fs::read_to_string(&file).unwrap(), valid);
        // A successful sibling refresh must not mask a failed profile's missing targets.
        let mut other = c.items[0].clone();
        other.id = 2;
        other.routes = Routes::default();
        other.source = Source::Remote(format!("{url}/other"));
        c.items.push(other);
        c.items[0].missing_targets.clear();
        let c = c.apply(Operation::UpdateAll, dir.path(), &exe).unwrap();
        assert_eq!(c.cards()[0].missing_targets, ["Node", "Pick"]);
        assert!(c.cards()[1].missing_targets.is_empty());
        let restored = c.apply(Operation::Update(1), dir.path(), &exe).unwrap();
        assert!(restored.cards()[0].missing_targets.is_empty());
        assert_eq!(restored.current(), file);
        peer.join().unwrap();
    }

    #[test]
    fn download_retries_only_transient_failures() {
        let s = &t().subscription;
        assert_eq!(curl_failure(Some(60), ""), (s.certificate, false));
        assert_eq!(curl_failure(Some(28), ""), (s.network, true));
        assert_eq!(
            curl_failure(Some(22), "HTTP/1.1 301 Moved\nHTTP/2 503"),
            (s.unavailable, true)
        );
        assert_eq!(
            curl_failure(Some(22), "HTTP/2 429"),
            (s.rate_limited, false)
        );
        assert_eq!(curl_failure(Some(22), "HTTP/2 403"), (s.fetch, false));
    }

    #[test]
    fn refresh_schedule_is_per_remote_and_cools_down_on_failure() {
        let mut c = Catalog::default();
        c.migrate(Path::new("local.yaml"));
        let edit = |id, interval| Operation::Edit {
            id,
            interval,
            via: FetchVia::Auto,
            user_agent: None,
            timeout_secs: None,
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
            // Closing a socket with unread request headers may reset it on Windows.
            use std::io::{BufRead, BufReader};
            let mut lines = BufReader::new(&stream).lines();
            assert!(lines.next().unwrap().unwrap().starts_with("GET /sub "));
            assert!(lines.any(|line| line.unwrap().is_empty()));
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
            user_agent: None,
            timeout_secs: None,
            attempted: 0,
            missing_targets: Vec::new(),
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
            superseded: Vec::new(),
            removed: None,
            batch: None,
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
            user_agent: None,
            timeout_secs: None,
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
                user_agent: None,
                timeout_secs: None,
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
        // The last card stays while the service runs.
        op(Operation::Remove(1), false);
        assert_eq!(fs::read_to_string(&file).unwrap(), yaml);
        // The card removed before it is kept, with its cache, until it can no longer be
        // undone; coming back it is the enabled configuration again.
        assert_eq!(fs::read_dir(root.join("profiles")).unwrap().count(), 2);
        let s = op(Operation::UndoRemove, true);
        assert_eq!(s.library.cards.len(), 2);
        assert_eq!(s.yaml, "工作");
        let s = op(Operation::Remove(2), true);
        assert_eq!(s.mode.as_str(), "direct");
        assert_eq!(s.library.removed.as_deref(), Some("工作"));
        // The next change to a card's content ends the undo and takes the file.
        let s = op(save(yaml.replace("direct", "rule")), true);
        assert!(s.library.removed.is_none());
        assert_eq!(fs::read_dir(root.join("profiles")).unwrap().count(), 1);
        assert_eq!(
            fs::read_to_string(&file).unwrap(),
            yaml.replace("direct", "rule")
        );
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
                    missing_targets: Vec::new(),
                    via: FetchVia::Auto,
                    user_agent: None,
                    timeout_secs: None,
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
            superseded: Vec::new(),
            removed: None,
            batch: None,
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

    /// Cards whose cache copies live where the app writes them, as after an import.
    fn managed_catalog(ids: &[u64], dir: &Path, active: Option<u64>) -> Catalog {
        let cache = dir.join("profiles");
        fs::create_dir_all(&cache).unwrap();
        Catalog {
            items: ids
                .iter()
                .map(|id| {
                    let path = cache.join(format!("profile-{id}.yaml"));
                    fs::write(&path, format!("rules: ['MATCH,DIRECT'] # {id}\n")).unwrap();
                    Profile {
                        draft: None,
                        missing_targets: Vec::new(),
                        via: FetchVia::Auto,
                        user_agent: None,
                        timeout_secs: None,
                        choices: Default::default(),
                        interval: None,
                        attempted: 0,
                        routes: Routes::default(),
                        id: *id,
                        name: format!("p{id}"),
                        source: Source::Local(path.clone()),
                        path,
                        updated: 1,
                        nodes: Some(1),
                        usage: None,
                    }
                })
                .collect(),
            active,
            ..Default::default()
        }
    }

    #[test]
    fn a_removal_is_undoable_until_other_content_replaces_it() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let exe = PathBuf::from("/nonexistent");
        let cache = |id: u64| root.join("profiles").join(format!("profile-{id}.yaml"));
        let apply = |catalog: Catalog, op| catalog.apply(op, root, &exe).unwrap();
        let catalog = managed_catalog(&[1, 2], root, Some(1));
        let catalog = apply(catalog, Operation::Remove(1));
        // The enabled configuration fell back to the first card left; the cache stays.
        assert_eq!(catalog.active, Some(2));
        assert_eq!(catalog.cards().len(), 1);
        let kept = catalog.removed_card().unwrap();
        assert!(kept.was_active());
        assert_eq!(kept.fallback(), Some(2));
        assert_eq!(kept.name(), "p1");
        assert!(cache(1).is_file());
        // The kept card is part of the saved catalog, so the undo outlives a restart.
        let catalog =
            serde_json::from_slice::<Catalog>(&serde_json::to_vec(&catalog).unwrap()).unwrap();
        assert_eq!(catalog.removed_card().map(|k| k.name()), Some("p1"));
        // Cleanup of the catalog that removed the card must keep the kept copy.
        let files = Files {
            profiles: catalog.clone(),
            ..Default::default()
        };
        managed_catalog(&[1, 2], root, Some(1)).cleanup(&files, root);
        assert!(cache(1).is_file());
        let catalog = catalog.undo_remove(true).unwrap();
        let ids: Vec<u64> = catalog.items.iter().map(|p| p.id).collect();
        assert_eq!(ids, vec![1, 2]);
        assert_eq!(catalog.active, Some(1));
        assert!(catalog.removed_card().is_none());
        // With another card enabled in the meantime the card returns unused.
        let mut catalog = managed_catalog(&[1, 2, 3], root, Some(1));
        catalog = apply(catalog, Operation::Remove(1));
        assert_eq!(catalog.removed_card().unwrap().fallback(), Some(2));
        catalog.active = Some(3);
        let reclaim = catalog.active_id() == catalog.removed_card().unwrap().fallback();
        let catalog = catalog.undo_remove(reclaim).unwrap();
        assert_eq!(catalog.active, Some(3));
        assert!(catalog.items.iter().any(|p| p.id == 1));
        assert!(catalog.undo_remove(true).err().is_some());
    }

    #[test]
    fn only_content_ends_an_undo_window_and_the_files_go_once_it_is_saved() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let exe = PathBuf::from("/nonexistent");
        let cache = |id: u64| root.join("profiles").join(format!("profile-{id}.yaml"));
        let catalog = managed_catalog(&[1, 2], root, Some(2));
        let catalog = catalog.apply(Operation::Remove(1), root, &exe).unwrap();
        // A card that was not enabled comes back unused.
        assert!(!catalog.removed_card().unwrap().was_active());
        // Changes that touch no content leave the window open.
        let catalog = catalog
            .apply(Operation::Reorder { id: 2, to: 0 }, root, &exe)
            .unwrap();
        assert!(catalog.removed_card().is_some());
        assert!(cache(1).is_file());
        // A second replacement of the kept card keeps the first one's files until the
        // change is saved; a refused change must leave it undoable.
        fs::create_dir_all(root.join("history/1")).unwrap();
        fs::write(root.join("history/1/index.json"), "{}").unwrap();
        let mut catalog = catalog.apply(Operation::Remove(2), root, &exe).unwrap();
        assert_eq!(catalog.removed_card().map(|k| k.name()), Some("p2"));
        assert!(cache(1).is_file());
        catalog.purge_removed(root);
        assert!(!cache(1).exists());
        assert!(!root.join("history/1").exists());
        assert!(cache(2).is_file());
        // Content added by a restore ends the window the same way.
        let restored = || Exported {
            name: "restored".into(),
            link: None,
            interval: None,
            via: FetchVia::Auto,
            user_agent: None,
            timeout_secs: None,
            routes: Routes::default(),
            choices: Default::default(),
            active: false,
            config: "rules: ['MATCH,DIRECT']".into(),
        };
        let mut catalog = catalog
            .restore_with(vec![restored()], root, &exe, false)
            .unwrap();
        assert!(catalog.removed_card().is_none());
        assert!(cache(2).is_file());
        catalog.purge_removed(root);
        assert!(!cache(2).exists());
        assert_eq!(catalog.cards().len(), 1);
        // The list of the last run's window is what startup clears.
        let catalog = managed_catalog(&[3], root, Some(3));
        let catalog = catalog.apply(Operation::Remove(3), root, &exe).unwrap();
        let mut catalog =
            serde_json::from_slice::<Catalog>(&serde_json::to_vec(&catalog).unwrap()).unwrap();
        assert!(cache(3).is_file());
        catalog.discard_removed(root);
        assert!(catalog.removed_card().is_none());
        assert!(!cache(3).exists());
    }

    #[test]
    fn a_user_file_removed_with_its_card_is_never_deleted() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let exe = PathBuf::from("/nonexistent");
        let mine = root.join("mine.yaml");
        fs::write(&mine, "rules: ['MATCH,DIRECT']\n").unwrap();
        let mut catalog = managed_catalog(&[1], root, Some(1));
        catalog.items[0].path = mine.clone();
        let catalog = catalog.apply(Operation::Remove(1), root, &exe).unwrap();
        let mut catalog = catalog;
        catalog.discard_removed(root);
        assert!(catalog.removed_card().is_none());
        assert!(mine.is_file());
    }

    #[test]
    fn replaced_versions_are_kept_beside_the_card_and_read_back_by_hash() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let cache = root.join("profiles/profile-1.yaml");
        let catalog = managed_catalog(&[1], root, Some(1));
        let first = read_snapshot(&cache).unwrap();
        // The content a change is about to replace is recorded once it differs.
        catalog.archive(root, 1, &file_hash(&first), "edit");
        assert!(catalog.history(root, 1).is_empty());
        assert!(catalog.history(root, 9).is_empty());
        // The record is written before the replacement, so it holds the earlier content.
        catalog.archive(root, 1, &"0".repeat(64), "update");
        fs::write(&cache, "mode: rule\nrules: ['MATCH,PROXY']\n").unwrap();
        let history = catalog.history(root, 1);
        assert_eq!(history.len(), 1);
        assert_eq!(history[0].kind, "update");
        assert_eq!(history[0].nodes, Some(1));
        assert!(history[0].saved > 0);
        assert_eq!(
            Catalog::version_text(root, 1, &history[0].id).unwrap(),
            first
        );
        // Unknown and tampered versions are refused rather than restored.
        assert!(Catalog::version_text(root, 1, &"0".repeat(64)).is_err());
        assert!(Catalog::version_text(root, 1, "not-a-hash").is_err());
        // Only the newest versions stay; the files of the older ones go with them.
        // The newest is what the last step was about to replace.
        for i in 0..(HISTORY_KEPT + 3) {
            catalog.archive(root, 1, "x", "edit");
            fs::write(&cache, format!("rules: ['MATCH,DIRECT'] # {i}\n")).unwrap();
        }
        let history = catalog.history(root, 1);
        assert_eq!(history.len(), HISTORY_KEPT);
        assert!(history.iter().all(|v| v.kind == "edit"));
        assert_eq!(
            fs::read_dir(root.join("history/1")).unwrap().count(),
            HISTORY_KEPT + 1
        );
        assert_eq!(
            Catalog::version_text(root, 1, &history[0].id).unwrap(),
            format!("rules: ['MATCH,DIRECT'] # {}\n", HISTORY_KEPT + 1)
        );
        assert_eq!(
            Catalog::version_text(root, 1, &history[HISTORY_KEPT - 1].id).unwrap(),
            "rules: ['MATCH,DIRECT'] # 2\n"
        );
    }

    /// Restoring and copying versions, with the kernel that validates each one.
    #[test]
    #[ignore = "requires packaged Concord"]
    fn live_history_restore_and_local_copies() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let exe = PathBuf::from(std::env::var_os("CLASHLITE_TEST_EXE").unwrap());
        crate::service::verify_core(&exe).unwrap();
        let first = "mode: rule\nrules: ['MATCH,DIRECT']\n";
        let second = "mode: rule\nrules: ['MATCH,REJECT']\n";
        let file = root.join("mine.yaml");
        fs::write(&file, first).unwrap();
        let catalog = Catalog::default()
            .apply(Operation::Import(Source::Local(file.clone())), root, &exe)
            .unwrap();
        let id = catalog.items[0].id;
        assert!(catalog.history(root, id).is_empty());
        // The content an update replaces is kept as a version.
        fs::write(&file, second).unwrap();
        let catalog = catalog.apply(Operation::Update(id), root, &exe).unwrap();
        let history = catalog.history(root, id);
        assert_eq!(history.len(), 1);
        assert_eq!(history[0].kind, "update");
        let version = history[0].id.clone();
        // Restoring makes the version the card's content and records what it replaced.
        let catalog = catalog
            .apply(
                Operation::RestoreVersion {
                    id,
                    version: version.clone(),
                },
                root,
                &exe,
            )
            .unwrap();
        assert_eq!(read_snapshot(&catalog.items[0].path).unwrap(), first);
        let history = catalog.history(root, id);
        assert_eq!(history.len(), 2);
        assert_eq!(history[0].kind, "restore");
        assert_eq!(
            Catalog::version_text(root, id, &history[0].id).unwrap(),
            second
        );
        assert_eq!(Catalog::version_text(root, id, &version).unwrap(), first);
        // A kept version becomes a card of its own, not the enabled one.
        let catalog = catalog
            .apply(
                Operation::SaveVersionAs {
                    id,
                    version: history[0].id.clone(),
                    name: "copy".into(),
                },
                root,
                &exe,
            )
            .unwrap();
        let copy = catalog.items.iter().find(|p| p.name == "copy").unwrap();
        assert_eq!(read_snapshot(&copy.path).unwrap(), second);
        assert!(!copy.interval.is_some() && catalog.active == Some(id));
        // The same for the current content and for text that is not saved anywhere.
        let catalog = catalog
            .apply(
                Operation::SaveLocalCopy {
                    id,
                    name: "local".into(),
                },
                root,
                &exe,
            )
            .unwrap();
        let local = catalog.items.iter().find(|p| p.name == "local").unwrap();
        assert!(matches!(local.source, Source::Local(_)) && local.interval.is_none());
        assert_eq!(read_snapshot(&local.path).unwrap(), first);
        let catalog = catalog
            .apply(
                Operation::SaveDraftAs {
                    id,
                    text: "mode: global\n".into(),
                    name: "draft".into(),
                },
                root,
                &exe,
            )
            .unwrap();
        assert!(catalog.items.iter().any(|p| p.name == "draft"));
        assert_eq!(catalog.cards().len(), 4);
        assert_eq!(catalog.active, Some(id));
        // A version that cannot be read never replaces the current content.
        for name in ["not-a-hash".to_owned(), "0".repeat(64)] {
            assert!(
                catalog
                    .clone()
                    .apply(Operation::RestoreVersion { id, version: name }, root, &exe)
                    .is_err()
            );
        }
        assert_eq!(read_snapshot(&catalog.items[0].path).unwrap(), first);
        // A copy with no usable name is refused before anything is written.
        assert!(
            catalog
                .clone()
                .apply(
                    Operation::SaveLocalCopy {
                        id,
                        name: "  ".into()
                    },
                    root,
                    &exe
                )
                .is_err()
        );
        assert_eq!(catalog.cards().len(), 4);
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

    fn batch_profile(id: u64, source: Source, cached: &Path) -> Profile {
        Profile {
            draft: None,
            missing_targets: Vec::new(),
            choices: Default::default(),
            interval: Some(30),
            via: FetchVia::Auto,
            user_agent: None,
            timeout_secs: None,
            attempted: 0,
            routes: Routes::default(),
            id,
            name: format!("p{id}"),
            source,
            path: cached.to_path_buf(),
            updated: 1,
            nodes: Some(1),
            usage: None,
        }
    }

    #[test]
    fn batch_summary_lists_each_outcome_and_leaves_out_empty_parts() {
        let s = &t().subscription;
        let full = Batch {
            updated: vec![1, 2],
            unchanged: vec![3],
            failed: vec![(4, "x".into())],
            cancelled: vec![5],
        };
        let parts = [
            s.batch_updated("2"),
            s.batch_unchanged("1"),
            s.batch_failed("1"),
            s.batch_cancelled("1"),
        ];
        assert_eq!(full.summary(), parts.join(s.batch_separator));
        assert!(!full.nothing_done());
        // Only failures: nothing claims a save.
        let failed = Batch {
            failed: vec![(4, "x".into())],
            ..Default::default()
        };
        assert!(failed.nothing_done());
        assert_eq!(failed.summary(), s.batch_failed("1"));
        assert_eq!(Batch::default().summary(), s.batch_nothing);
    }

    #[test]
    fn batch_stopped_before_start_downloads_nothing_and_keeps_every_profile() {
        let dir = tempfile::tempdir().unwrap();
        let exe = PathBuf::from("/nonexistent");
        let cached = dir.path().join("cached.yaml");
        fs::write(&cached, "mode: rule\nrules: ['MATCH,DIRECT']\n").unwrap();
        let catalog = Catalog {
            items: vec![
                batch_profile(
                    1,
                    Source::Remote("https://example.invalid/a.yaml".to_owned()),
                    &cached,
                ),
                batch_profile(2, Source::Local(cached.clone()), &cached),
            ],
            active: Some(1),
            superseded: Vec::new(),
            removed: None,
            batch: None,
        };
        let stop = AtomicBool::new(true);
        // Update all covers remote profiles only.
        let mut next = catalog
            .clone()
            .apply_via_cancellable(Operation::UpdateAll, dir.path(), &exe, None, Some(&stop))
            .unwrap();
        assert_eq!(next.take_batch().unwrap().cancelled, vec![1]);
        // An explicit list also reports the local profile it has nothing to fetch.
        let mut next = catalog
            .apply_via_cancellable(
                Operation::UpdateMany(vec![1, 2]),
                dir.path(),
                &exe,
                None,
                Some(&stop),
            )
            .unwrap();
        let batch = next.take_batch().unwrap();
        assert_eq!(batch.cancelled, vec![1, 2]);
        assert!(batch.updated.is_empty() && batch.failed.is_empty());
        assert_eq!(next.items.len(), 2);
        assert_eq!(next.active, Some(1));
        // Nothing was fetched, so the data directory still holds only the fixture.
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn batch_keeps_a_failed_profile_and_its_reason_without_losing_the_catalog() {
        let dir = tempfile::tempdir().unwrap();
        let exe = PathBuf::from("/nonexistent");
        let cached = dir.path().join("cached.yaml");
        fs::write(&cached, "mode: rule\nrules: ['MATCH,DIRECT']\n").unwrap();
        let catalog = Catalog {
            items: vec![
                // Loopback port 1 refuses the connection at once; no network is used.
                batch_profile(
                    7,
                    Source::Remote("http://127.0.0.1:1/sub".to_owned()),
                    &cached,
                ),
                batch_profile(
                    8,
                    Source::Remote("https://example.invalid/b.yaml".to_owned()),
                    &cached,
                ),
            ],
            active: Some(7),
            superseded: Vec::new(),
            removed: None,
            batch: None,
        };
        let stop = AtomicBool::new(false);
        let mut next = catalog
            .clone()
            .apply_via_cancellable(
                Operation::UpdateMany(vec![7]),
                dir.path(),
                &exe,
                None,
                Some(&stop),
            )
            .unwrap();
        let batch = next.take_batch().unwrap();
        assert_eq!(batch.failed.len(), 1);
        assert_eq!(batch.failed[0].0, 7);
        assert!(!batch.failed[0].1.is_empty());
        assert!(batch.nothing_done());
        let ids: Vec<u64> = next.items.iter().map(|p| p.id).collect();
        assert_eq!(ids, vec![7, 8]);
        assert_eq!(next.active, Some(7));
    }

    #[test]
    fn update_many_without_remote_profiles_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let exe = PathBuf::from("/nonexistent");
        let cached = dir.path().join("cached.yaml");
        fs::write(&cached, "mode: rule\nrules: ['MATCH,DIRECT']\n").unwrap();
        let local_only = Catalog {
            items: vec![batch_profile(3, Source::Local(cached.clone()), &cached)],
            active: Some(3),
            superseded: Vec::new(),
            removed: None,
            batch: None,
        };
        assert!(
            local_only
                .apply(Operation::UpdateAll, dir.path(), &exe)
                .is_err()
        );
        assert!(
            Catalog::default()
                .apply(Operation::UpdateMany(vec![42]), dir.path(), &exe)
                .is_err()
        );
    }
}
