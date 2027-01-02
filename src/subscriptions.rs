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

    /// Only the catalog can choose a source path for a native editor.
    pub(crate) fn editor_source(&self, id: u64) -> Option<(String, PathBuf, u64)> {
        let p = self.items.iter().find(|p| p.id == id)?;
        Some((p.name.clone(), p.path.clone(), p.updated))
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
mod tests {
    #[test]
    fn provider_headers_from_the_final_response() {
        use super::*;
        let dump = "HTTP/1.1 302 Found\r\nLocation: /b\r\nprofile-title: Old\r\n\r\n\
            HTTP/2 200\r\nSet-Cookie: session=private\r\n\
            Subscription-Userinfo: upload=1024; download=2.5e3; total=1073741824; expire=0\r\n\
            profile-title: base64:5py65Zy6IEE=\r\n\r\n";
        let meta = response_headers(dump);
        let (usage, title) = (meta.usage, meta.title);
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
        assert_eq!(
            content_disposition_title("attachment;filename*=UTF-8''HENET").as_deref(),
            Some("HENET")
        );
        assert_eq!(
            content_disposition_title(
                "attachment; filename*=utf-8'zh-CN'%E6%9C%BA%E5%9C%BA%20A.yaml"
            )
            .as_deref(),
            Some("机场 A")
        );
        assert_eq!(
            content_disposition_title("attachment; filename=\"my-sub.yml\"").as_deref(),
            Some("my-sub")
        );
        assert_eq!(
            content_disposition_title(
                "attachment; filename=\"fallback.yaml\"; filename*=UTF-8''preferred.json"
            )
            .as_deref(),
            Some("preferred")
        );
        assert_eq!(
            content_disposition_title("attachment; filename=\"a/b/node-sub.yaml\"").as_deref(),
            Some("node-sub")
        );
        assert!(content_disposition_title("attachment; filename=\"\"").is_none());
        assert!(content_disposition_title("attachment; filename*=UTF-8''%ZZ").is_none());
        assert!(content_disposition_title("attachment; filename=\"bad\\u0007\"").is_some());
        assert!(content_disposition_title("attachment; filename=\"bad\u{7}\"").is_none());
        let cd_only =
            "HTTP/2 200\r\ncontent-disposition: attachment;filename*=UTF-8''HENET\r\n\r\n";
        assert_eq!(response_headers(cd_only).title.as_deref(), Some("HENET"));
        let both = "HTTP/2 200\r\ncontent-disposition: attachment;filename*=UTF-8''HENET\r\nprofile-title: Priority\r\n\r\n";
        assert_eq!(response_headers(both).title.as_deref(), Some("Priority"));
        let invalid_pt = "HTTP/2 200\r\nprofile-title: bad\u{7}\r\ncontent-disposition: attachment;filename*=UTF-8''HENET\r\n\r\n";
        assert_eq!(response_headers(invalid_pt).title.as_deref(), Some("HENET"));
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
    #[ignore = "requires packaged Concord"]
    fn live_boundary_subscription() {
        let exe = PathBuf::from(std::env::var_os("CLASHLITE_TEST_EXE").unwrap());
        let dir = tempfile::tempdir().unwrap();
        let template =
            "proxies: [{name: A, type: socks5, server: 127.0.0.1, port: 9}]\nrules: ['MATCH,A']\n#";
        for limit in [512 * 1024, 1024 * 1024, 8 * 1024 * 1024] {
            for size in limit - 1..=limit + 1 {
                let body = format!("{template}{}", "x".repeat(size - template.len()));
                let raw = read(body.as_bytes());
                if size > 8 * 1024 * 1024 {
                    assert_eq!(raw.unwrap_err(), t().subscription.too_large);
                } else {
                    assert_eq!(
                        crate::core::inspect(&exe, dir.path(), &raw.unwrap(), &Routes::default())
                            .unwrap(),
                        1
                    );
                }
            }
        }
    }

    // This exact file also goes through the document picker and the QA URL on Android.
    #[test]
    #[ignore = "requires packaged Concord and loopback curl"]
    fn live_combined_profile_imports() {
        use std::io::{BufRead, BufReader};
        let exe = PathBuf::from(std::env::var_os("CLASHLITE_TEST_EXE").unwrap());
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let raw = include_str!("../android/tests/combined.yaml.in")
            .replace("@PORT@", &port.to_string())
            .replace("\r\n", "\n")
            .replace('\n', "\r\n");
        listener.set_nonblocking(true).unwrap();
        let (done, exit) = mpsc::channel::<()>();
        let body = raw.clone();
        let peer = std::thread::spawn(move || {
            let mut visits = [0u32; 3];
            while matches!(exit.try_recv(), Err(mpsc::TryRecvError::Empty)) {
                let Ok((mut stream, _)) = listener.accept() else {
                    std::thread::sleep(Duration::from_millis(10));
                    continue;
                };
                stream.set_nonblocking(false).unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(3)))
                    .unwrap();
                let mut lines = BufReader::new(&stream).lines();
                let head = lines.next().unwrap().unwrap();
                for line in lines {
                    if line.unwrap().is_empty() {
                        break;
                    }
                }
                let (index, data) = match head.split_whitespace().nth(1).unwrap() {
                    "/combined.yaml" => (0, body.as_str()),
                    "/combined-nodes.yaml" => {
                        (1, include_str!("../android/tests/combined-nodes.yaml"))
                    }
                    "/combined-sites.yaml" => {
                        (2, include_str!("../android/tests/combined-sites.yaml"))
                    }
                    _ => panic!("unexpected loopback request"),
                };
                visits[index] += 1;
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{data}",
                    data.len()
                )
                .unwrap();
            }
            visits
        });
        let mut results = Vec::new();
        for remote in [false, true] {
            let tmp = tempfile::tempdir().unwrap();
            let dir = tmp.path();
            let path = dir.join("合成配置.yaml");
            fs::write(&path, &raw).unwrap();
            let source = if remote {
                Source::Remote(format!("http://127.0.0.1:{port}/combined.yaml"))
            } else {
                Source::Local(path)
            };
            let catalog = Catalog::default()
                .apply(Operation::Import(source), dir, &exe)
                .unwrap();
            assert_eq!(catalog.items[0].nodes, Some(2));
            let files = crate::core::Files {
                exe: exe.clone(),
                yaml: catalog.current(),
                profiles: catalog,
                ..Default::default()
            };
            let core = crate::core::Core::start(&files, dir).unwrap();
            let started = std::time::Instant::now();
            let nodes = loop {
                let nodes = core.controller.call("GET", "/proxies", None).unwrap();
                if nodes["proxies"]["FromSet"]["all"] != serde_json::json!(["COMPATIBLE"])
                    || started.elapsed() >= Duration::from_secs(5)
                {
                    break nodes;
                }
                std::thread::sleep(Duration::from_millis(50));
            };
            let groups = &nodes["proxies"];
            let members = &groups["FromSet"]["all"];
            assert_eq!(members, &serde_json::json!(["WebExit"]));
            assert_eq!(
                groups["Proxy"]["all"],
                serde_json::json!(["AppExit", "FromSet", "备用 · 香港"])
            );
            let rules = core
                .controller
                .call("GET", "/providers/rules", None)
                .unwrap();
            assert_eq!(rules["providers"]["Sites"]["ruleCount"], 1);
            results.push((fs::read(&files.yaml).unwrap(), members.clone()));
        }
        // The same feed without an explicit download route is blocked by MATCH,REJECT.
        // Preserve that user policy and distinguish the empty-group fallback from a real node.
        let tmp = tempfile::tempdir().unwrap();
        let blocked = crate::core::Files {
            exe,
            yaml: tmp.path().join("blocked.yaml"),
            ..Default::default()
        };
        fs::write(&blocked.yaml, raw.replace(", proxy: DIRECT", "")).unwrap();
        let blocked_core = crate::core::Core::start(&blocked, tmp.path()).unwrap();
        let data = blocked_core
            .controller
            .call("GET", "/proxies", None)
            .unwrap();
        assert_eq!(
            data["proxies"]["FromSet"]["all"],
            serde_json::json!(["COMPATIBLE"])
        );
        assert_eq!(data["proxies"]["COMPATIBLE"]["type"], "Compatible");
        let sources = blocked_core
            .controller
            .providers()
            .unwrap()
            .providers
            .unwrap();
        assert_eq!(sources.len(), 2);
        assert!(sources.iter().all(|provider| provider.count == 0));
        drop(blocked_core);
        done.send(()).unwrap();
        let visits = peer.join().unwrap();
        assert_eq!(visits[0], 1);
        assert!(visits[1] >= 2 && visits[2] >= 2);
        assert_eq!(results[0], results[1]);
    }

    #[test]
    #[ignore = "requires packaged Concord and loopback curl"]
    fn live_yaml_import_parity_and_rollback() {
        use std::io::{BufRead, BufReader};
        let exe = PathBuf::from(std::env::var_os("CLASHLITE_TEST_EXE").unwrap());
        let valid = r#"defaults: &base {type: socks5, server: 127.0.0.1, port: 9}
proxies:
  - {<<: *base, name: HK-01}
  - {<<: *base, name: JP-01}
proxy-groups:
  - {name: Asia, type: select, proxies: [HK-01, JP-01], filter: '^(HK|JP)-'}
  - {name: Pick, type: select, proxies: [Asia, DIRECT]}
rules: ['DOMAIN-SUFFIX,fixture.invalid,Asia', 'MATCH,Pick']
"#;
        let duplicate = valid.replace("JP-01", "HK-01");
        let broken = valid.replace("*base", "*unknown");
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/sub", listener.local_addr().unwrap());
        let payloads = [valid.to_owned(), duplicate.clone(), broken.clone()];
        let peer = std::thread::spawn(move || {
            for body in payloads {
                let (mut stream, _) = listener.accept().unwrap();
                for line in BufReader::new(&stream).lines() {
                    if line.unwrap().is_empty() {
                        break;
                    }
                }
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
            }
        });
        for remote in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path();
            let path = root.join("input.yaml");
            fs::write(&path, valid).unwrap();
            let source = if remote {
                Source::Remote(url.clone())
            } else {
                Source::Local(path.clone())
            };
            let catalog = Catalog::default()
                .apply(Operation::Import(source), root, &exe)
                .unwrap();
            assert_eq!(catalog.items[0].nodes, Some(2));
            let file = catalog.current();
            assert_eq!(fs::read_to_string(&file).unwrap(), valid);
            for (body, expected) in [
                (&duplicate, t().core.duplicate_target),
                (&broken, t().core.invalid_yaml),
            ] {
                fs::write(&path, body).unwrap();
                let error = catalog
                    .clone()
                    .apply_via(Operation::Update(1), root, &exe, None)
                    .err()
                    .unwrap();
                assert_eq!(error.message, expected);
                assert_eq!(fs::read_to_string(&file).unwrap(), valid);
                assert_eq!(
                    crate::core::inspect(&exe, root, valid, &Routes::default()).unwrap(),
                    2
                );
            }
        }
        peer.join().unwrap();
    }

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
    fn global_default_user_agent_validates_persists_and_merges() {
        let mut catalog = Catalog::default();
        assert_eq!(catalog.default_user_agent(), None);

        catalog
            .set_default_user_agent(Some("  Custom-UA/2.0  ".into()))
            .unwrap();
        assert_eq!(catalog.default_user_agent(), Some("Custom-UA/2.0"));

        let raw = serde_json::to_string(&catalog).unwrap();
        let restored: Catalog = serde_json::from_str(&raw).unwrap();
        assert_eq!(restored.default_user_agent(), Some("Custom-UA/2.0"));

        let mut stale = Catalog::default();
        stale.merge_choices(&catalog);
        assert_eq!(stale.default_user_agent(), Some("Custom-UA/2.0"));

        assert!(
            catalog
                .set_default_user_agent(Some("Bad\nUA".into()))
                .is_err()
        );
        assert_eq!(catalog.default_user_agent(), Some("Custom-UA/2.0"));

        catalog.set_default_user_agent(Some("   ".into())).unwrap();
        assert_eq!(catalog.default_user_agent(), None);
    }
    #[test]
    fn source_identity_and_privacy() {
        let src = Source::Remote("HTTPS://EXAMPLE.org:443/feed?token=secret#abc".into())
            .normalize()
            .unwrap();
        assert!(src.same_endpoint(&Source::Remote(
            "https://example.org/feed?token=secret".into()
        )));
        assert!(
            matches!(&src,Source::Remote(link) if link=="https://example.org/feed?token=secret#abc" &&
            input::endpoint(link)=="https://example.org/feed?token=secret")
        );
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
    #[ignore = "requires trusted local Concord and loopback HTTP"]
    fn live_batch_cancel_retry_merge_and_correct_legacy_site() {
        use std::{
            io::{BufRead, BufReader},
            sync::Arc,
        };
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        let exe = PathBuf::from(std::env::var_os("CLASHLITE_TEST_EXE").unwrap());
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", server.local_addr().unwrap());
        let stop = Arc::new(AtomicBool::new(false));
        let trigger = stop.clone();
        let yaml = |name: &str| {
            format!(
                "proxies: [{{name: {name}, type: http, server: 127.0.0.1, port: 9}}]\nrules: ['MATCH,DIRECT']\n"
            )
        };
        let worker = std::thread::spawn(move || {
            let mut seen = Vec::new();
            for name in ["A", "B", "A2", "A3", "bad", "B2"] {
                let (mut stream, _) = server.accept().unwrap();
                let mut input = BufReader::new(&stream).lines();
                let first = input.next().unwrap().unwrap();
                seen.push(first.split_whitespace().nth(1).unwrap().to_owned());
                for line in input {
                    if line.unwrap().is_empty() {
                        break;
                    }
                }
                if name == "A2" {
                    trigger.store(true, Ordering::Relaxed);
                }
                let body = if name == "bad" {
                    "<!doctype html><html>login</html>".into()
                } else {
                    yaml(name)
                };
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
            }
            seen
        });
        let path = dir.join("control.yaml");
        fs::write(&path, yaml("Local")).unwrap();
        let mut catalog = Catalog::default();
        for source in [
            Source::Remote(format!("{base}/a")),
            Source::Remote(format!("{base}/b")),
            Source::Local(path),
        ] {
            catalog = catalog.apply(Operation::Import(source), dir, &exe).unwrap();
        }
        let local = catalog.items[2].path.clone();
        let original_b = catalog.items[1].path.clone();
        catalog = catalog
            .apply_via_cancellable(Operation::UpdateAll, dir, &exe, None, Some(&stop))
            .unwrap();
        let batch = catalog.take_batch().unwrap();
        assert_eq!(batch.updated, [1]);
        assert_eq!(batch.cancelled, [2]);
        assert_eq!(catalog.items[1].path, original_b);
        assert_eq!(
            fs::read_to_string(&catalog.items[0].path).unwrap(),
            yaml("A2")
        );
        catalog = catalog.apply(Operation::UpdateAll, dir, &exe).unwrap();
        let batch = catalog.take_batch().unwrap();
        assert_eq!(batch.updated, [1]);
        assert_eq!(batch.failed.len(), 1);
        assert_eq!(batch.failed[0].0, 2);
        assert_eq!(catalog.items[1].path, original_b);
        catalog = catalog
            .apply(Operation::UpdateMany(vec![2]), dir, &exe)
            .unwrap();
        assert_eq!(catalog.take_batch().unwrap().updated, [2]);
        assert_eq!(worker.join().unwrap(), ["/a", "/b", "/a", "/a", "/b", "/b"]);
        assert_eq!(catalog.items[2].path, local);
        let old = catalog
            .items
            .iter()
            .map(|p| p.path.clone())
            .collect::<Vec<_>>();
        let merged = catalog
            .clone()
            .apply(
                Operation::Merge {
                    name: "QA".into(),
                    ids: vec![1, 2],
                },
                dir,
                &exe,
            )
            .unwrap();
        assert_eq!(merged.items.len(), 4);
        let data = fs::read_to_string(&merged.items[3].path).unwrap();
        let doc: serde_yaml::Value = serde_yaml::from_str(&data).unwrap();
        assert_eq!(doc["proxies"].as_sequence().unwrap().len(), 2);
        assert!(!doc["proxy-groups"].as_sequence().unwrap().is_empty());
        assert!(data.contains("A3") && data.contains("B2"));
        for (i, path) in old.iter().enumerate() {
            assert_eq!(&merged.items[i].path, path);
        }
        let host = "com.xingin.xhs";
        let with_site = catalog
            .apply(Operation::Select(1), dir, &exe)
            .unwrap()
            .apply(
                Operation::Site {
                    id: 1,
                    host: host.into(),
                    target: Some("A3".into()),
                },
                dir,
                &exe,
            )
            .unwrap();
        let corrected = with_site
            .clone()
            .apply(
                Operation::ConvertSiteToApp {
                    id: 1,
                    host: host.into(),
                    package: host.into(),
                    expected_target: "A3".into(),
                },
                dir,
                &exe,
            )
            .unwrap();
        assert_eq!(with_site.items[0].routes.sites[host], "A3");
        let persisted: Catalog =
            serde_json::from_slice(&serde_json::to_vec(&corrected).unwrap()).unwrap();
        assert_eq!(persisted.items[0].routes.apps[host], "A3");
        assert!(!persisted.items[0].routes.sites.contains_key(host));
    }

    #[test]
    #[ignore = "requires trusted local Concord and loopback HTTP"]
    fn live_refresh_recovers_after_outage_without_losing_cached_profile() {
        use std::io::{BufRead, BufReader};
        let root = tempfile::tempdir().unwrap();
        let exe = PathBuf::from(std::env::var_os("CLASHLITE_TEST_EXE").unwrap());
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let serve = |listener: TcpListener, name: &'static str, used| {
            std::thread::spawn(move || {
                let (mut socket, _) = listener.accept().unwrap();
                for line in BufReader::new(&socket).lines() {
                    if line.unwrap().is_empty() {
                        break;
                    }
                }
                let body = format!(
                    "proxies: [{{name: {name}, type: http, server: 127.0.0.1, port: 9}}]\nrules: ['MATCH,{name}']\n"
                );
                write!(socket, "HTTP/1.1 200 OK\r\nsubscription-userinfo: upload=10; download={used}; total=1000; expire=1798761600\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
            })
        };
        let first = serve(listener, "First", 20);
        let source = Source::Remote(format!("http://{addr}/sub"));
        let mut catalog = Catalog::default()
            .apply(Operation::Import(source), root.path(), &exe)
            .unwrap();
        first.join().unwrap();
        let path = catalog.current();
        let bytes = fs::read(&path).unwrap();
        let updated = catalog.items[0].updated;
        catalog.items[0].interval = Some(1);
        let due = updated + 60;
        assert_eq!(catalog.claim_due(due), Some(1));
        let mut retained = catalog
            .apply(Operation::UpdateMany(vec![1]), root.path(), &exe)
            .unwrap();
        assert_eq!(retained.take_batch().unwrap().failed.len(), 1);
        assert_eq!(retained.items[0].updated, updated);
        assert_eq!(retained.current(), path);
        assert_eq!(fs::read(&path).unwrap(), bytes);
        assert_eq!(retained.cards()[0].usage.as_ref().unwrap().download, 20);
        assert_eq!(retained.claim_due(due + 59), None);
        let second = serve(TcpListener::bind(addr).unwrap(), "Second", 70);
        let recovered = retained
            .apply(Operation::Update(1), root.path(), &exe)
            .unwrap();
        second.join().unwrap();
        assert_ne!(recovered.current(), path);
        assert!(
            fs::read_to_string(recovered.current())
                .unwrap()
                .contains("Second")
        );
        assert_eq!(recovered.cards()[0].usage.as_ref().unwrap().download, 70);
    }

    #[test]
    #[ignore = "requires CLASHLITE_TEST_EXE pointing to a trusted local Concord"]
    fn live_android_import_survives_picked_cache_removal() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        let exe = PathBuf::from(std::env::var_os("CLASHLITE_TEST_EXE").unwrap());
        let picked = dir.join("cache/picked");
        fs::create_dir_all(&picked).unwrap();
        let path = picked.join("1798437756066-test.yaml");
        let yaml = "mode: rule\nrules: ['MATCH,REJECT']\n";
        fs::write(&path, yaml).unwrap();
        let catalog = Catalog::default()
            .apply(Operation::Import(Source::Local(path.clone())), dir, &exe)
            .unwrap();
        fs::remove_file(&path).unwrap();
        let mut catalog: Catalog =
            serde_json::from_slice(&serde_json::to_vec(&catalog).unwrap()).unwrap();
        catalog.adopt_picked_sources(dir);
        catalog.adopt_picked_sources(dir);
        let card = &catalog.cards()[0];
        assert_eq!(card.name, "test.yaml");
        assert_eq!(read_snapshot(card.local.as_ref().unwrap()).unwrap(), yaml);
        let id = card.id;
        let edited = "mode: rule\nrules: ['MATCH,DIRECT']\n";
        let catalog = catalog
            .apply(
                Operation::SaveLocal {
                    id,
                    original: file_hash(yaml),
                    text: edited.into(),
                },
                dir,
                &exe,
            )
            .unwrap();
        let catalog = catalog.apply(Operation::Update(id), dir, &exe).unwrap();
        assert_eq!(
            read_snapshot(catalog.cards()[0].local.as_ref().unwrap()).unwrap(),
            edited
        );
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
            provider: ProviderLinks::default(),
        };
        let cached = root.join("cached.yaml");
        fs::write(&cached, yaml).unwrap();
        let link = "https://example.invalid/sub?private_token".to_owned();
        let original = Catalog {
            default_user_agent: None,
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
            copy_warning: false,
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
        // The desktop defaults may offer network takeover. Keep this catalog
        // regression entirely in a disposable, local-listener-only instance.
        let mut initial = Files::default();
        initial.prefs.startup_proxy = false;
        initial.prefs.startup_tun = false;
        initial.prefs.startup_running = false;
        initial.prefs.auto_update_check = false;
        initial.prefs.auto_restart = false;
        initial.prefs.allow_lan = false;
        initial.prefs.geo_days = 0;
        fs::write(
            root.join("files.json"),
            serde_json::to_vec(&initial).unwrap(),
        )
        .unwrap();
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
        let empty_global = remote.replace("rule\n", "global\n");
        let changed = format!(
            "{empty_global}proxies:\n  - {{name: LocalQA, type: http, server: 127.0.0.1, port: 1}}\n"
        );
        std::thread::spawn(move || {
            for body in [&remote, &empty_global, &changed, "<html>invalid</html>"] {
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
            let refreshing = match &op {
                Operation::Update(id) => Some(*id),
                _ => None,
            };
            svc.send(Message::Subscription(op)).unwrap();
            let mut busy = false;
            loop {
                let s: Status = recv();
                assert_eq!(s.library.refreshing, refreshing.filter(|_| s.library.busy));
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
        // A refresh can require global mode without supplying a selectable proxy.
        // Preserve the existing rule mode and saved configuration, then allow a valid retry.
        let saved = fs::read(root.join("files.json")).unwrap();
        let blocked = op(Operation::Update(2), false);
        assert_eq!(blocked.phase, Phase::Running);
        assert_eq!(blocked.mode.as_str(), "rule");
        assert_eq!(saved, fs::read(root.join("files.json")).unwrap());
        let error = blocked.library.result.unwrap().unwrap_err();
        assert!(error.contains(t().proxy.global_unavailable), "{error}");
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
        assert_eq!(
            s.library.result.as_ref().unwrap().as_deref().unwrap(),
            t().service.subscription_removed
        );
        assert_eq!(s.mode.as_str(), "direct");
        assert_eq!(fs::read_to_string(&file).unwrap(), yaml);
        // The card removed before it is kept, with its cache, until it can no longer be
        // undone; coming back it is the enabled configuration again.
        assert_eq!(fs::read_dir(root.join("profiles")).unwrap().count(), 2);
        let s = op(
            Operation::UndoRemove(s.library.removal_ticket.unwrap()),
            true,
        );
        assert_eq!(
            s.library.result.as_ref().unwrap().as_deref().unwrap(),
            t().service.subscription_undone
        );
        assert_eq!(s.library.cards.len(), 2);
        assert_eq!(s.yaml, "工作");
        let s = op(Operation::Remove(2), true);
        assert_eq!(
            s.library.result.as_ref().unwrap().as_deref().unwrap(),
            t().service.subscription_removed
        );
        assert_eq!(s.mode.as_str(), "direct");
        assert_eq!(s.library.removed.as_deref(), Some("工作"));
        // The next change to a card's content ends the undo and takes the file.
        let s = op(save(yaml.replace("direct", "rule")), true);
        assert_eq!(
            s.library.result.as_ref().unwrap().as_deref().unwrap(),
            t().service.subscription_saved
        );
        assert!(s.library.removed.is_none());
        assert_eq!(fs::read_dir(root.join("profiles")).unwrap().count(), 1);
        // Local-only service stops when the final card is removed.
        assert_eq!(s.network, crate::network::Mode::Local);
        let removed = op(Operation::Remove(1), true);
        assert_eq!(
            removed.library.result.as_ref().unwrap().as_deref().unwrap(),
            t().service.subscription_removed
        );
        assert_eq!(removed.phase, Phase::Idle);
        assert!(removed.library.cards.is_empty());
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
            default_user_agent: None,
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
                    provider: ProviderLinks::default(),
                })
                .collect(),
            active: Some(2),
            superseded: Vec::new(),
            removed: None,
            batch: None,
            copy_warning: false,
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
                        provider: ProviderLinks::default(),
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

    /// Exercise the same catalog commands used by both editors with a real
    /// validator. Only generated content may change, never the selected file.
    #[test]
    #[ignore = "requires CLASHLITE_TEST_EXE pointing to a trusted local Concord"]
    fn live_editor_transform_patch_reset_and_reorder_keep_the_source() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let exe = PathBuf::from(std::env::var_os("CLASHLITE_TEST_EXE").unwrap());
        crate::service::verify_core(&exe).unwrap();
        let raw = r#"proxies:
  - {name: HK 1, type: socks5, server: 127.0.0.1, port: 10100}
  - {name: HK expired, type: socks5, server: 127.0.0.1, port: 10101}
  - {name: US 1, type: socks5, server: 127.0.0.1, port: 10102}
proxy-groups:
  - {name: Pick, type: select, proxies: [HK 1, HK expired, US 1]}
rules: ["MATCH,Pick"]
"#;
        let file = root.join("qa.yaml");
        fs::write(&file, raw).unwrap();
        let catalog = Catalog::default()
            .apply(Operation::Import(Source::Local(file.clone())), root, &exe)
            .unwrap();
        let id = catalog.items[0].id;
        assert_eq!(catalog.items[0].nodes, Some(3));
        let edit = Operation::Edit {
            id,
            name: "filtered".into(),
            via: FetchVia::Auto,
            interval: None,
            source: None,
            timeout_secs: None,
            user_agent: None,
            transform: Some(crate::routing::NodeTransform {
                include: vec!["HK".into(), "US".into()],
                exclude: vec!["expired".into()],
                rename: vec![("HK".into(), "Hong Kong".into())],
            }),
        };
        let catalog = catalog.apply(edit, root, &exe).unwrap();
        assert_eq!(catalog.items[0].nodes, Some(2));
        let patch = |s: &str| Operation::Patch {
            id,
            patch: Some(s.into()),
        };
        let override_one = r#"proxies:
  - {name: local, type: socks5, server: 127.0.0.1, port: 10103}
proxy-groups: []
rules: ["MATCH,DIRECT"]
"#;
        let changed = catalog.apply(patch(override_one), root, &exe).unwrap();
        assert_eq!(changed.items[0].nodes, Some(1));
        assert!(
            changed
                .clone()
                .apply(patch("rules: ["), root, &exe)
                .is_err()
        );
        assert_eq!(changed.items[0].routes.patch.as_deref(), Some(override_one));
        let reset = changed
            .apply(Operation::Patch { id, patch: None }, root, &exe)
            .unwrap();
        assert_eq!(reset.items[0].nodes, Some(2));
        let ordered = reset
            .apply(
                Operation::SaveLocalCopy {
                    id,
                    name: "copy".into(),
                },
                root,
                &exe,
            )
            .unwrap();
        let copy = ordered.items[1].id;
        let active = ordered.active_id();
        let reordered = ordered
            .apply(Operation::Reorder { id: copy, to: 0 }, root, &exe)
            .unwrap();
        assert_eq!(reordered.items[0].id, copy);
        assert_eq!(reordered.active_id(), active);
        assert_eq!(fs::read_to_string(&file).unwrap(), raw);
        assert_eq!(read_snapshot(&reordered.items[1].path).unwrap(), raw);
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
    fn merge_refuses_missing_sources_and_reserves_group_names() {
        let label = t().subscription.links_auto;
        let a = format!("proxies:\n  - name: '{label}'\n    type: direct\n");
        for bad in [
            "not: [",
            "proxies: []",
            "proxy-providers: {}",
            "proxies: [{}]",
        ] {
            assert!(merge_profiles(&[("A", &a), ("B", bad)]).is_err());
        }
        let b = "base: &node {name: ' Node ', type: direct}\nproxies: [{<<: *node}]";
        let merged = merge_profiles(&[("A", &a), ("B", b)]).unwrap();
        let doc: serde_yaml::Value = serde_yaml::from_str(&merged).unwrap();
        assert_eq!(
            doc["proxies"][0]["name"].as_str().unwrap(),
            format!("{label} [A]")
        );
        assert_eq!(doc["proxies"][1]["name"], "Node");
        assert_eq!(doc["proxy-groups"][0]["proxies"][2], "Node");
    }

    #[test]
    fn merge_preserves_explicit_suffixes_and_numbers_collisions() {
        let first = "proxies: [{name: X}, {name: 'X [B] #2'}]";
        let next = "proxies: [{name: X}]";
        let result =
            merge_profiles(&[("A", first), ("B", next), ("B", next), ("B", next)]).unwrap();
        let doc: serde_yaml::Value = serde_yaml::from_str(&result).unwrap();
        let names: Vec<_> = doc["proxies"]
            .as_sequence()
            .unwrap()
            .iter()
            .map(|p| p["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, ["X", "X [B] #2", "X [B]", "X [B] #3", "X [B] #4"]);
        for group in doc["proxy-groups"].as_sequence().unwrap() {
            let members = group["proxies"].as_sequence().unwrap();
            assert!(
                names
                    .iter()
                    .all(|name| members.iter().any(|m| m.as_str() == Some(*name)))
            );
        }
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
            provider: ProviderLinks::default(),
        }
    }

    #[test]
    fn check_target_keeps_drafts_and_routing_on_their_own_card() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("stored.yaml");
        let missing = dir.path().join("gone.yaml");
        fs::write(&path, "mode: rule").unwrap();
        let mut primary = batch_profile(1, Source::Local(path.clone()), &path);
        let mut other = batch_profile(2, Source::Local(missing.clone()), &missing);
        primary
            .routes
            .sites
            .insert("qa.test".into(), "DIRECT".into());
        other.routes.sites.insert("qa.test".into(), "REJECT".into());
        let library = Catalog {
            items: vec![primary, other],
            active: Some(1),
            ..Default::default()
        };
        let (stored, routes) = library.check_target(Some(1), None).unwrap();
        assert_eq!(stored, "mode: rule");
        assert_eq!(routes.sites["qa.test"], "DIRECT");
        assert!(library.check_target(Some(2), None).is_none());
        let (draft, routes) = library
            .check_target(Some(2), Some("mode: global".into()))
            .unwrap();
        assert_eq!(draft, "mode: global");
        assert_eq!(routes.sites["qa.test"], "REJECT");
        assert!(
            library
                .check_target(Some(3), Some("mode: rule".into()))
                .is_none()
        );
        assert!(library.check_target(None, None).is_none());
        assert_eq!(
            library
                .check_target(None, Some("mode: rule".into()))
                .unwrap()
                .1
                .sites["qa.test"],
            "DIRECT"
        );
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
            default_user_agent: None,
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
            copy_warning: false,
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
            default_user_agent: None,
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
            copy_warning: false,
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
            default_user_agent: None,
            items: vec![batch_profile(3, Source::Local(cached.clone()), &cached)],
            active: Some(3),
            superseded: Vec::new(),
            removed: None,
            batch: None,
            copy_warning: false,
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

    #[test]
    fn offload_filter_targets_heavy_operations_only() {
        assert!(should_offload_operation(&Operation::Update(1)));
        assert!(should_offload_operation(&Operation::RefreshSmart(1)));
        assert!(should_offload_operation(&Operation::Paste(String::new())));
        assert!(!should_offload_operation(&Operation::Select(1)));
        assert!(!should_offload_operation(&Operation::UpdateAll));
    }

    #[test]
    fn worker_io_round_trips_catalog_and_errors() {
        let dir = tempfile::tempdir().unwrap();
        let exe = PathBuf::from("/nonexistent");
        let req = WorkerRequest {
            catalog: Catalog::default(),
            op: Operation::Update(999),
            folder: dir.path().to_path_buf(),
            exe,
            port: None,
        };
        let input = serde_json::to_vec(&req).unwrap();
        let mut output = Vec::new();
        run_worker_io(input.as_slice(), &mut output).unwrap();
        let resp: WorkerResponse = serde_json::from_slice(&output).unwrap();
        assert!(matches!(resp, WorkerResponse::Err(_)));
    }
}
