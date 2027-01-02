#[cfg(any(unix, test))]
use crate::core::Files;
use crate::i18n::t;
use crate::routing::Routes;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};
use url::Url;

pub mod document;
mod enhanced;
mod fetch;
mod input;
pub use input::import_text;
#[cfg(any(target_os = "android", test))]
pub(crate) mod legacy;
pub(crate) mod links;
#[cfg(windows)]
pub(crate) mod protected;
mod quota;
mod storage;
#[cfg(any(unix, all(test, windows)))]
pub mod vault;

pub use fetch::{DEFAULT_USER_AGENT, FetchVia, ProviderLinks, Usage};
pub use quota::Quota;
pub use storage::{HISTORY_KEPT, RemovedCard, Version, file_hash, read_snapshot, user_name};

use fetch::{Fetched, download};
#[allow(unused_imports)]
pub(crate) use fetch::{content_disposition_title, profile_title};
pub use fetch::{curl, sanitize_timeout, sanitize_user_agent};
#[cfg(test)]
use fetch::{curl_failure, response_headers};
pub(crate) use fetch::{decode_base64, looks_like_html};
#[cfg(test)]
use std::io::Read;
use storage::{keep, read};

type Result<T> = std::result::Result<T, &'static str>;
fn io() -> &'static str {
    crate::i18n::t().subscription.io
}
#[cfg(not(target_os = "android"))]
fn fetch() -> &'static str {
    crate::i18n::t().subscription.fetch
}
const MAX: u64 = 8 * 1024 * 1024;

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
    ConvertSiteToApp {
        id: u64,
        host: String,
        package: String,
        expected_target: String,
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
    UndoRemove(u64),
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

#[derive(Debug, Serialize, Deserialize)]
pub struct PrepareError {
    pub message: std::borrow::Cow<'static, str>,
    missing: Vec<(u64, Vec<String>)>,
}

impl From<&'static str> for PrepareError {
    fn from(message: &'static str) -> Self {
        Self {
            message: std::borrow::Cow::Borrowed(message),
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
    /// Global default User-Agent for new imports and subscriptions without a per-card override.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    default_user_agent: Option<String>,
    /// What the last `UpdateAll` / `UpdateMany` did to each profile. It rides with
    /// the catalog the batch produced so the service can report every item.
    #[serde(skip)]
    batch: Option<Batch>,
    /// Report a failed derived copy once. Its last validated bytes stay intact.
    #[serde(skip)]
    copy_warning: bool,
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
    #[serde(default, skip_serializing_if = "ProviderLinks::is_empty")]
    provider: ProviderLinks,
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
    #[serde(default, skip_serializing_if = "ProviderLinks::is_empty")]
    pub provider: ProviderLinks,
}
fn locked(url: &str) -> bool {
    url.starts_with("dpapi:") || url.starts_with("vault:")
}
// FilePickerActivity stages documents as cache/picked/<millis>-<displayName>.
// Never strip numbers from ordinary files or names the user has edited.
#[cfg(any(target_os = "android", test))]
pub(crate) fn picked_label<'a>(path: &Path, label: &'a str) -> &'a str {
    if path
        .parent()
        .is_some_and(|dir| dir.ends_with("cache/picked"))
        && path.file_name().and_then(|v| v.to_str()) == Some(label)
        && let Some((stamp, name)) = label.split_once('-')
        && stamp.len() == 13
        && stamp.bytes().all(|b| b.is_ascii_digit())
        && !name.trim().is_empty()
    {
        name
    } else {
        label
    }
}

#[test]
fn android_picked_label_only_removes_the_staging_prefix() {
    let file = "1798437756066-配置-1.yaml";
    let dir = Path::new("/data/user/0/app/cache/picked");
    let path = dir.join(file);
    assert_eq!(picked_label(&path, file), "配置-1.yaml");
    assert_eq!(
        picked_label(&path, "1798437756066-custom.yaml"),
        "1798437756066-custom.yaml"
    );
    assert_eq!(picked_label(&Path::new("/Download").join(file), file), file);
    for name in [
        "123-file.yml",
        "1798437756066-",
        "invalidprefix-x.yaml",
        "1798437756066.json",
    ] {
        assert_eq!(picked_label(&dir.join(name), name), name);
    }
}

/// Only the Android bridge constructs these tags. Shared text cannot supply a path.
#[cfg(feature = "qr")]
pub fn shared_operation(input: &str, dir: &Path) -> Result<Operation> {
    use crate::qr;
    let payload = if let Some(file) = input.strip_prefix("image:") {
        qr::decode_staged(Path::new(file))?
    } else if let Some(file) = input.strip_prefix("file:") {
        let path = PathBuf::from(file);
        if path
            .extension()
            .and_then(|v| v.to_str())
            .is_some_and(|v| v.eq_ignore_ascii_case("txt") || v.eq_ignore_ascii_case("conf"))
        {
            let text = read_snapshot(&path);
            if path.parent().is_some_and(|d| d.ends_with("cache/picked")) {
                let _ = fs::remove_file(&path);
            }
            return shared_operation(&format!("text:{}", text?), dir);
        }
        return Ok(Operation::Import(Source::Local(path).validate()?));
    } else if let Some(text) = input.strip_prefix("text:") {
        let text = text.trim();
        if text.len() as u64 > MAX {
            return Err(t().subscription.too_large);
        }
        if text
            .lines()
            .any(|line| line.starts_with("proxies:") || line.starts_with("proxy-providers:"))
            || text.starts_with('{') && text.contains("\"proxies\"")
        {
            // Android imports a private snapshot. Stage it beside SAF documents so the
            // catalog adopts its own validated copy and the picker guard drops the input.
            #[cfg(target_os = "android")]
            let path = {
                let folder = dir.parent().ok_or_else(io)?.join("cache/picked");
                let stamp = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_err(|_| io())?
                    .as_millis();
                keep(&folder, &format!("{stamp}-shared-"), text)?
            };
            #[cfg(not(target_os = "android"))]
            let path = keep(&dir.join("pasted"), "shared-", text)?;
            return Ok(Operation::Import(Source::Local(path)));
        }
        qr::classify(text).map_err(|error| {
            if error == t().subscription.invalid_share_list {
                error
            } else {
                t().subscription.invalid_link
            }
        })?
    } else {
        return Err(t().subscription.invalid_link);
    };
    payload.into_operation()
}

#[cfg(all(feature = "qr", test))]
#[test]
fn shared_text_never_supplies_a_file_path_or_invalid_url() {
    let root = tempfile::tempdir().unwrap();
    let parse = |input: &str| shared_operation(input, root.path());
    assert!(matches!(
        parse("text:https://example.invalid/feed"),
        Ok(Operation::Import(Source::Remote(_)))
    ));
    assert!(matches!(
        parse("text:trojan://pw@localhost:1234#Demo"),
        Ok(Operation::Paste(_))
    ));
    for invalid in [
        "text:file:/data/test.yaml",
        "text:https://user:pass@example.invalid/",
        "text:",
        "text:file:private",
        "file:relative.yml",
    ] {
        assert!(parse(invalid).is_err());
    }
    let yaml = "proxies: [{name: demo, type: http, server: 127.0.0.1, port: 9}]";
    let Ok(Operation::Import(Source::Local(path))) = parse(&format!("text:{yaml}")) else {
        panic!("missing local YAML")
    };
    assert_eq!(read_snapshot(&path).unwrap(), yaml);
    let path = root.path().join("example.yml");
    fs::write(&path, yaml).unwrap();
    assert!(matches!(
        parse(&format!("file:{}", path.display())),
        Ok(Operation::Import(Source::Local(_)))
    ));
}

impl Source {
    /// A link as the catalog stores it, or why it cannot be one.
    pub fn validate(self) -> Result<Self> {
        self.normalize()
    }

    fn normalize(self) -> Result<Self> {
        match self {
            Self::Local(p) => {
                if !p.is_absolute()
                    || !p.is_file()
                    || !p.extension().is_some_and(|s| {
                        (cfg!(target_os = "android")
                            && (s.eq_ignore_ascii_case("txt") || s.eq_ignore_ascii_case("conf")))
                            || s.eq_ignore_ascii_case("json")
                            || s.eq_ignore_ascii_case("yaml")
                            || s.eq_ignore_ascii_case("yml")
                    })
                {
                    return Err(t().subscription.pick_file);
                }
                Ok(Self::Local(p.canonicalize().map_err(|_| io())?))
            }
            Self::Remote(s) => input::normalize_remote(&s).map(Self::Remote),
        }
    }

    fn same_endpoint(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Remote(left), Self::Remote(right)) => {
                input::endpoint(left) == input::endpoint(right)
            }
            _ => self == other,
        }
    }

    fn label(&self) -> String {
        match self {
            Self::Local(p) => {
                let name = p.file_name().unwrap_or_default().to_string_lossy();
                #[cfg(target_os = "android")]
                let name = picked_label(p, &name);
                name.into()
            }
            Self::Remote(s) => Url::parse(input::endpoint(s))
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
                update_interval_mins: None,
                provider: ProviderLinks::default(),
            },
            Self::Remote(url) if locked(url) => {
                return Err(t().subscription.locked);
            }
            Self::Remote(url) => {
                download(input::endpoint(url), via, port, user_agent, timeout_secs)?
            }
        };
        if looks_like_html(&fetched.body) {
            return Err(t().subscription.html);
        }
        Ok(match links::convert(&fetched.body)? {
            Some(body) => Fetched { body, ..fetched },
            None => fetched,
        })
    }
}

fn merge_profiles(sources: &[(&str, &str)]) -> Result<String> {
    use serde_yaml::{Mapping, Value};
    use std::collections::{HashMap, HashSet};

    let mut proxies = Vec::new();
    let mut names = Vec::new();
    let select_name = t().subscription.links_select.to_owned();
    let auto_name = t().subscription.links_auto.to_owned();
    let mut seen = HashSet::from([select_name.clone(), auto_name.clone()]);
    // Avoid scanning every earlier suffix again for large sets of duplicate names.
    let mut suffixes = HashMap::new();
    for (label, raw) in sources {
        // A partial result would pretend a provider-only or malformed source
        // had been included. Leave the originals intact and explain the limit.
        let mut doc =
            serde_yaml::from_str::<Value>(raw).map_err(|_| t().subscription.merge_empty)?;
        doc.apply_merge()
            .map_err(|_| t().subscription.merge_empty)?;
        let items = doc
            .get("proxies")
            .and_then(Value::as_sequence)
            .filter(|items| !items.is_empty())
            .ok_or(t().subscription.merge_empty)?;
        for item in items {
            let mut proxy = item.clone();
            let Some(orig) = proxy
                .get("name")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
            else {
                return Err(t().subscription.merge_empty);
            };
            let mut unique = orig.clone();
            if !seen.insert(unique.clone()) {
                let base = format!("{orig} [{label}]");
                unique = base.clone();
                let n = suffixes.entry(base.clone()).or_insert(2usize);
                while !seen.insert(unique.clone()) {
                    unique = format!("{base} #{n}");
                    *n += 1;
                }
                if let Some(map) = proxy.as_mapping_mut() {
                    map.insert(Value::String("name".into()), Value::String(unique.clone()));
                }
            } else if item.get("name").and_then(Value::as_str) != Some(&unique) {
                proxy["name"] = Value::String(unique.clone());
            }
            names.push(unique);
            proxies.push(proxy);
        }
    }
    if proxies.is_empty() {
        return Err(t().subscription.merge_empty);
    }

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
    #[cfg(any(target_os = "android", test))]
    pub(crate) fn adopt_picked_sources(&mut self, dir: &Path) {
        let profiles = dir.join("profiles");
        for p in &mut self.items {
            if let Source::Local(path) = &p.source
                && path.parent().is_some_and(|d| d.ends_with("cache/picked"))
                && p.path.parent() == Some(profiles.as_path())
                && p.path.is_file()
            {
                p.name = picked_label(path, &p.name).to_owned();
                p.source = Source::Local(p.path.clone());
            }
        }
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
                provider: ProviderLinks::default(),
            });
            self.active = Some(1);
        }
    }
    /// Resolve a checker target without rereading an entire saved document
    /// when the editor already provided the draft. Keep routing tied to its card.
    pub(crate) fn check_target(
        &self,
        id: Option<u64>,
        draft: Option<String>,
    ) -> Option<(String, Routes)> {
        let Some(id) = id else {
            return Some((draft?, self.routes().cloned().unwrap_or_default()));
        };
        let item = self.items.iter().find(|p| p.id == id)?;
        let yaml = match draft {
            Some(text) => text,
            None => read_snapshot(&item.path).ok()?,
        };
        Some((yaml, item.routes.clone()))
    }
    pub(crate) fn precheck_sources(&self) -> Vec<crate::features::enhance::review::Source> {
        self.items
            .iter()
            .filter(|p| {
                !p.draft
                    .as_ref()
                    .is_some_and(|(key, _)| key.starts_with("enhanced:"))
            })
            .map(|p| crate::features::enhance::review::Source {
                id: p.id,
                revision: p.updated,
                name: p.name.clone(),
                path: p.path.clone(),
            })
            .collect()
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
                name: {
                    #[cfg(target_os = "android")]
                    if let Source::Local(path) = &p.source {
                        picked_label(path, &p.name).to_owned()
                    } else {
                        p.name.clone()
                    }
                    #[cfg(not(target_os = "android"))]
                    {
                        p.name.clone()
                    }
                },
                origin: if cfg!(target_os = "android")
                    && matches!(&p.source,Source::Local(path) if path==&p.path)
                {
                    t().files.local_file.to_owned()
                } else {
                    p.source.label()
                },
                local: match &p.source {
                    Source::Local(path) => Some(path.clone()),
                    _ => None,
                },
                remote: matches!(p.source, Source::Remote(_)),
                active: self.active == Some(p.id),
                updated: p.updated,
                nodes: p.nodes,
                usage: p.usage,
                provider: p.provider.clone(),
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
    /// Global default User-Agent used when a subscription has no override of its own.
    pub fn default_user_agent(&self) -> Option<&str> {
        self.default_user_agent.as_deref()
    }

    /// Updates the global default User-Agent. Blank input clears it back to `DEFAULT_USER_AGENT`.
    pub fn set_default_user_agent(&mut self, ua: Option<String>) -> Result<()> {
        self.default_user_agent = sanitize_user_agent(ua)?;
        Ok(())
    }

    // A background update may have started before the latest manual selection.
    pub fn merge_choices(&mut self, current: &Self) {
        self.default_user_agent
            .clone_from(&current.default_user_agent);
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
        self.store_draft(draft, dir, exe, None)?;
        Ok(self)
    }

    fn store_draft(
        &mut self,
        draft: crate::features::Draft,
        dir: &Path,
        exe: &Path,
        refresh: Option<u64>,
    ) -> Result<()> {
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
        if refresh.is_some() && existing.is_none() {
            return Err(t().studio.stale);
        }
        crate::service::verify_core(exe)?;
        let mut routes = existing
            .map(|i| self.items[i].routes.clone())
            .unwrap_or_default();
        routes.retain_matching(&yaml);
        let nodes = crate::core::inspect(exe, dir, &yaml, &routes)?;
        if refresh.is_some_and(|v| v != crate::features::enhance::runtime::panel_revision()) {
            return Err(t().studio.stale);
        }
        if let Some(i) = existing
            && self.items[i].draft.as_ref().is_some_and(|d| d.1 == digest)
            && read_snapshot(&self.items[i].path).is_ok_and(|s| s == yaml)
        {
            if refresh.is_none() {
                self.active = Some(self.items[i].id);
            }
            return Ok(());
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
            provider: ProviderLinks::default(),
        };
        if let Some(i) = existing {
            self.items[i] = profile;
        } else {
            self.items.push(profile);
        }
        if refresh.is_none() {
            self.active = Some(id);
            // Content was added or replaced, so an earlier removal is final.
            self.close_removal();
        }
        #[cfg(target_os = "android")]
        self.adopt_picked_sources(dir);
        Ok(())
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
            .map_err(|e| match e.message {
                std::borrow::Cow::Borrowed(msg) => msg,
                std::borrow::Cow::Owned(_) => t().subscription.io,
            })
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
            ConvertSiteToApp {
                id,
                host,
                package,
                expected_target,
            } => {
                if Some(id) != self.active {
                    return Err(t().subscription.changed.into());
                }
                let i = self.index(id)?;
                let profile = &mut self.items[i];
                let mut routes = profile.routes.clone();
                #[cfg(target_os = "android")]
                if !matches!(
                    crate::platform::android::package_identity(&package),
                    Some(crate::platform::android::PackageIdentity::Unique)
                ) {
                    return Err(t().subscription.changed.into());
                }
                routes.convert_site_to_app(&host, &package, &expected_target)?;
                let raw = read_snapshot(&profile.path)?;
                crate::service::verify_core(exe)?;
                crate::core::inspect(exe, dir, &raw, &routes)?;
                profile.routes = routes;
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
                    ticket: RemovedCard::next_ticket(),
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
                // A patch may replace the entire proxy list. Commit the validated
                // count and the override together, including when clearing it.
                let nodes = crate::core::inspect(exe, dir, &raw, &routes)?;
                self.items[i].nodes = Some(nodes);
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
            UndoRemove(_) => return Err(t().subscription.nothing_to_undo.into()),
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
                let yaml = links::convert(&text)?.ok_or(t().subscription.invalid_share_list)?;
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
        // A refresh or edit of a migrated card may keep its original shared
        // endpoint. Imports and moves to another card's URL remain forbidden.
        let same_source = id.is_some_and(|id| {
            self.items
                .iter()
                .any(|p| p.id == id && p.source.same_endpoint(&source))
        });
        if !same_source && self.items.iter().any(|p| p.source.same_endpoint(&source)) {
            return Err(t().subscription.duplicate.into());
        }
        let (original, raw, usage, title, suggested_interval, mut provider) = match &draft {
            Some((before, text)) => (
                before.as_deref(),
                text.clone(),
                None,
                None,
                None,
                ProviderLinks::default(),
            ),
            None => {
                // Keep per-profile `fetch_ua` separate so newly imported cards stay `None`
                // and continue inheriting changes to the global default User-Agent.
                let effective_ua = fetch_ua.as_deref().or(self.default_user_agent.as_deref());
                let fetched = source.load(fetch_via, port, effective_ua, fetch_timeout)?;
                (
                    None,
                    fetched.body,
                    fetched.usage,
                    fetched.title,
                    fetched.update_interval_mins,
                    fetched.provider,
                )
            }
        };
        if let Source::Remote(current_url) = &source {
            if provider
                .moved_to
                .as_deref()
                .is_some_and(|next| next == input::endpoint(current_url))
            {
                provider.moved_to = None;
            }
        } else {
            provider = ProviderLinks::default();
        }
        let suggested_interval = matches!(source, Source::Remote(_))
            .then_some(suggested_interval)
            .flatten();
        // The provider's title names a new import, or replaces the default host fallback
        // on refresh. Any user-chosen name is kept.
        let upgrade_fallback = id
            .and_then(|key| self.items.iter().find(|p| p.id == key))
            .is_some_and(|p| p.name == source.label());
        let name = name.or(title.filter(|_| id.is_none() || upgrade_fallback));
        fs::create_dir_all(dir).map_err(|_| io())?;
        crate::service::verify_core(exe)?;
        let mut routes = if let Some(id) = id {
            self.items[self.index(id)?].routes.clone()
        } else {
            Routes::default()
        };
        let raw = if !same_source {
            // A replacement URL may describe a completely different group layout.
            routes.imported_selector = None;
            raw
        } else if draft.is_none() {
            routes.refresh_selector(raw)?
        } else {
            raw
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
                        message: std::borrow::Cow::Borrowed(t().subscription.missing_targets),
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
                old.provider = provider;
                if old.interval.is_none() {
                    old.interval = suggested_interval;
                }
                if let Some(name) = name {
                    old.name = name
                }
                #[cfg(target_os = "android")]
                self.adopt_picked_sources(dir);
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
                .and_then(|p| p.interval)
                .or(suggested_interval),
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
            provider,
        };
        if let Some(id) = id {
            let i = self.index(id)?;
            self.items[i] = p
        } else {
            self.items.push(p);
            self.active.get_or_insert(key);
        }
        #[cfg(target_os = "android")]
        self.adopt_picked_sources(dir);
        // Content was added or replaced, so an earlier removal is final.
        self.close_removal();
        Ok(self)
    }
    /// Hands the outcome of the batch this catalog came from to its caller, once.
    pub(crate) fn take_copy_warning(&mut self) -> bool {
        std::mem::take(&mut self.copy_warning)
    }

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
                    batch.failed.push((*id, e.message.into_owned()));
                }
            }
        }
        if !missing.is_empty() {
            current.record_failure(PrepareError {
                message: std::borrow::Cow::Borrowed(t().subscription.missing_targets),
                missing,
            });
        }
        current.batch = Some(batch);
        Ok(current)
    }

    /// Runs heavy subscription fetch/parse operations inside a short-lived worker
    /// subprocess so peak YAML/HTTP allocations are reclaimed by the OS on exit
    /// instead of raising the long-lived tray agent's heap high-water mark.
    /// Falls back transparently to in-process execution if spawning fails.
    pub fn apply_via_isolated(
        self,
        op: Operation,
        folder: &Path,
        exe: &Path,
        port: Option<u16>,
    ) -> Prepared {
        // On Android current_exe is the system app launcher. The service
        // already owns a dedicated VPN process and must keep the import there.
        #[cfg(not(any(test, target_os = "android")))]
        if should_offload_operation(&op)
            && let Ok(res) = run_in_worker(&self, &op, folder, exe, port)
        {
            return res;
        }
        self.apply_via(op, folder, exe, port)
    }
}

const WORKER_ENV: &str = "CLASH_LITE_SUBSCRIPTION_WORKER";

#[derive(Serialize, Deserialize)]
struct WorkerRequest {
    catalog: Catalog,
    op: Operation,
    folder: PathBuf,
    exe: PathBuf,
    port: Option<u16>,
}

#[derive(Serialize, Deserialize)]
enum WorkerResponse {
    Ok {
        catalog: Box<Catalog>,
        batch: Option<Batch>,
    },
    Err(PrepareError),
}

#[cfg(any(test, not(target_os = "android")))]
pub(crate) fn should_offload_operation(op: &Operation) -> bool {
    matches!(
        op,
        Operation::Update(_)
            | Operation::RefreshSmart(_)
            | Operation::Import(_)
            | Operation::Paste(_)
    )
}

/// Entry point for the short-lived subscription worker subprocess. Must run
/// before single-instance locking or UI/tray initialization.
pub fn worker_boot() {
    if std::env::var_os(WORKER_ENV).is_none() {
        return;
    }
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    let code = match run_worker_io(stdin.lock(), stdout.lock()) {
        Ok(()) => 0,
        Err(_) => 1,
    };
    std::process::exit(code);
}

fn run_worker_io(
    input: impl std::io::Read,
    mut output: impl std::io::Write,
) -> std::io::Result<()> {
    let req: WorkerRequest = serde_json::from_reader(input).map_err(std::io::Error::other)?;
    let response = match req
        .catalog
        .apply_via(req.op, &req.folder, &req.exe, req.port)
    {
        Ok(mut catalog) => {
            let batch = catalog.take_batch();
            WorkerResponse::Ok {
                catalog: Box::new(catalog),
                batch,
            }
        }
        Err(err) => WorkerResponse::Err(err),
    };
    serde_json::to_writer(&mut output, &response).map_err(std::io::Error::other)?;
    output.flush()
}

#[cfg(not(any(test, target_os = "android")))]
#[derive(Serialize)]
struct WorkerRequestOut<'a> {
    catalog: &'a Catalog,
    op: &'a Operation,
    folder: &'a Path,
    exe: &'a Path,
    port: Option<u16>,
}

#[cfg(not(any(test, target_os = "android")))]
fn run_in_worker(
    catalog: &Catalog,
    op: &Operation,
    folder: &Path,
    exe: &Path,
    port: Option<u16>,
) -> std::io::Result<Prepared> {
    use std::process::{Command, Stdio};
    let current = std::env::current_exe()?;
    let payload = serde_json::to_vec(&WorkerRequestOut {
        catalog,
        op,
        folder,
        exe,
        port,
    })
    .map_err(std::io::Error::other)?;
    let mut cmd = Command::new(current);
    cmd.env(WORKER_ENV, "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let mut child = cmd.spawn()?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(&payload)?;
    }
    let output = child.wait_with_output()?;
    if !output.status.success() {
        return Err(std::io::Error::other(
            "subscription worker exited with error",
        ));
    }
    let response: WorkerResponse =
        serde_json::from_slice(&output.stdout).map_err(std::io::Error::other)?;
    Ok(match response {
        WorkerResponse::Ok { mut catalog, batch } => {
            catalog.batch = batch;
            Ok(*catalog)
        }
        WorkerResponse::Err(err) => Err(err),
    })
}

#[cfg(test)]
mod tests;
