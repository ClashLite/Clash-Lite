use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};

use super::fetch::{looks_like_html, sanitize_timeout, sanitize_user_agent};
use super::{Catalog, Exported, MAX, Profile, Result, Source, io, now};
use crate::core::Files;
use crate::i18n::t;

/// A card the service can put back after a removal. It is part of the catalog so the
/// files survive a restart inside the undo window and are discarded on the next load.
#[derive(Clone, Serialize, Deserialize)]
pub struct RemovedCard {
    /// A specific undo window, independent of the visible name and of profile
    /// IDs that survive an undo and a second deletion. Never restored from disk.
    #[serde(skip)]
    pub(crate) ticket: u64,
    pub(super) index: usize,
    pub(super) profile: Profile,
    pub(super) was_active: bool,
    /// The configuration the removal fell back to, when the card was the enabled one.
    pub(super) fallback: Option<u64>,
}

impl RemovedCard {
    pub(super) fn next_ticket() -> u64 {
        use std::sync::{
            LazyLock,
            atomic::{AtomicU64, Ordering},
        };
        static NEXT: LazyLock<AtomicU64> = LazyLock::new(|| {
            let start = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_micros() as u64;
            AtomicU64::new(start.max(1))
        });
        NEXT.fetch_add(1, Ordering::Relaxed)
    }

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
pub(super) struct HistoryIndex(pub(super) Vec<Version>);

pub(super) fn history_dir(dir: &Path, id: u64) -> PathBuf {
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

/// Writes a profile the app owns, such as a restored backup or converted share links.
/// A name the user chose for a card: trimmed, 1 to 64 characters, none a control one.
pub fn user_name(name: String) -> Result<String> {
    let name = name.trim().to_owned();
    if name.is_empty() || name.chars().count() > 64 || name.chars().any(char::is_control) {
        return Err(t().subscription.name_length);
    }
    Ok(name)
}

pub(super) fn keep(folder: &Path, prefix: &str, text: &str) -> Result<PathBuf> {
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

pub(super) fn read(input: impl Read) -> Result<String> {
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

#[derive(PartialEq)]
enum RestoreLinks {
    Unique,
    #[cfg(any(target_os = "android", test))]
    ExistingCards,
}

impl Catalog {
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
    pub(super) fn archive(&self, dir: &Path, id: u64, replacing: &str, kind: &str) {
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
    pub(super) fn close_removal(&mut self) {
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

    /// Only for a candidate snapshot. Remove references without deleting
    /// files in the live catalog until persistence succeeds.
    pub(crate) fn omit_removals(&mut self) {
        self.removed = None;
        self.superseded.clear();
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

    /// Profiles whose snapshot cannot be read are left out and counted.
    pub fn export(&self, links: bool) -> (Vec<Exported>, usize) {
        self.export_bounded(links, usize::MAX)
            .expect("address space exceeds retained snapshots")
    }
    pub(crate) fn export_bounded(
        &self,
        links: bool,
        mut remaining: usize,
    ) -> Result<(Vec<Exported>, usize)> {
        let mut out = Vec::new();
        let mut skipped = 0;
        for p in &self.items {
            let Ok(config) = read_snapshot(&p.path) else {
                skipped += 1;
                continue;
            };
            remaining = remaining
                .checked_sub(config.len())
                .ok_or(t().backup.too_large)?;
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
        Ok((out, skipped))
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
        self,
        saved: Vec<Exported>,
        dir: &Path,
        exe: &Path,
        verify: bool,
    ) -> Result<Self> {
        self.restore_items(saved, dir, exe, verify, RestoreLinks::Unique)
    }

    /// The old app identifies a card by its id, not its URL. Only an in-place
    /// upgrade into an empty catalog may carry over such independent cards.
    #[cfg(any(target_os = "android", test))]
    pub(super) fn from_legacy(
        saved: Vec<Exported>,
        dir: &Path,
        exe: &Path,
        verify: bool,
    ) -> Result<Self> {
        Self::default().restore_items(saved, dir, exe, verify, RestoreLinks::ExistingCards)
    }

    fn restore_items(
        mut self,
        saved: Vec<Exported>,
        dir: &Path,
        exe: &Path,
        verify: bool,
        links: RestoreLinks,
    ) -> Result<Self> {
        fs::create_dir_all(dir).map_err(|_| io())?;
        if verify {
            crate::service::verify_core(exe)?;
        }
        let mut accepted: Vec<(Exported, Option<Source>, Option<usize>)> = Vec::new();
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
            let duplicate = links == RestoreLinks::Unique
                && link.as_ref().is_some_and(|s| {
                    self.items.iter().any(|p| p.source.same_endpoint(s))
                        || accepted.iter().any(|(_, source, _)| {
                            source.as_ref().is_some_and(|prior| prior.same_endpoint(s))
                        })
                });
            if duplicate || e.config.len() as u64 > MAX || looks_like_html(&e.config) {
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
            #[cfg(target_os = "android")]
            if links == RestoreLinks::ExistingCards {
                crate::platform::android::progress::Migration::advance();
            }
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
                provider: Default::default(),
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
    use super::super::{Catalog, Exported, FetchVia, Operation, Profile, Source};
    use super::*;
    use crate::routing::Routes;
    use std::path::PathBuf;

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
                        provider: Default::default(),
                    }
                })
                .collect(),
            active,
            ..Default::default()
        }
    }

    fn exported(name: &str, link: Option<&str>, config: &str) -> Exported {
        Exported {
            name: name.into(),
            link: link.map(str::to_owned),
            interval: None,
            via: FetchVia::Auto,
            user_agent: None,
            timeout_secs: None,
            routes: Routes::default(),
            choices: Default::default(),
            active: false,
            config: config.into(),
        }
    }

    fn tree(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
        fn walk(root: &Path, dir: &Path, out: &mut Vec<(PathBuf, Vec<u8>)>) {
            for entry in fs::read_dir(dir).unwrap() {
                let entry = entry.unwrap();
                let path = entry.path();
                if path.is_dir() {
                    walk(root, &path, out);
                } else {
                    out.push((
                        path.strip_prefix(root).unwrap().to_path_buf(),
                        fs::read(&path).unwrap(),
                    ));
                }
            }
        }
        let mut out = Vec::new();
        if dir.exists() {
            walk(dir, dir, &mut out);
        }
        out.sort();
        out
    }

    #[test]
    fn atomic_json_replaces_an_existing_index_without_temp_leftovers() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let path = root.join("index.json");
        let first = HistoryIndex(vec![Version {
            id: "a".repeat(64),
            at: 1,
            saved: 2,
            kind: "edit".into(),
            nodes: None,
        }]);
        atomic_json(&path, &first).unwrap();
        let second = HistoryIndex(Vec::new());
        atomic_json(&path, &second).unwrap();
        let loaded: HistoryIndex = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert!(loaded.0.is_empty());
        assert_eq!(fs::read_dir(root).unwrap().count(), 1);
        // A destination that cannot be replaced keeps its shape and fails loudly.
        let dest = root.join("index.json.d");
        fs::create_dir(&dest).unwrap();
        assert!(atomic_json(&dest, &first).is_err());
        assert!(dest.is_dir());
        assert_eq!(fs::read_dir(root.join("index.json.d")).unwrap().count(), 0);
    }

    #[test]
    fn corrupt_history_index_is_discarded_and_the_next_archive_recovers() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let cache = root.join("profiles/profile-1.yaml");
        let catalog = managed_catalog(&[1], root, Some(1));
        let first = fs::read_to_string(&cache).unwrap();
        catalog.archive(root, 1, &"0".repeat(64), "update");
        assert_eq!(catalog.history(root, 1).len(), 1);
        fs::write(root.join("history/1/index.json"), "{not json").unwrap();
        assert!(catalog.load_history(root, 1).is_none());
        assert!(catalog.history(root, 1).is_empty());
        // Archiving again starts a fresh index instead of propagating the damage.
        let second = "mode: rule\nrules: ['MATCH,PROXY']\n";
        fs::write(&cache, second).unwrap();
        catalog.archive(root, 1, &"0".repeat(64), "update");
        let history = catalog.history(root, 1);
        assert_eq!(history.len(), 1);
        assert_eq!(
            Catalog::version_text(root, 1, &history[0].id).unwrap(),
            second
        );
        assert_ne!(first, second);
    }

    #[test]
    fn failed_restore_with_leaves_the_directory_and_original_card_unchanged() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let exe = PathBuf::from("/nonexistent");
        let catalog = managed_catalog(&[1], root, Some(1));
        let before_tree = tree(root);
        let before_cards = catalog.cards();
        let result = catalog.clone().restore_with(
            vec![exported("restored", None, "rules: ['MATCH,DIRECT']\n")],
            root,
            &exe,
            true,
        );
        assert!(result.is_err());
        assert_eq!(tree(root), before_tree);
        assert_eq!(
            serde_json::to_vec(&catalog.cards()).unwrap(),
            serde_json::to_vec(&before_cards).unwrap()
        );
    }

    #[test]
    fn restore_compares_endpoints_without_remarks_but_keeps_different_queries() {
        let dir = tempfile::tempdir().unwrap();
        let exe = PathBuf::from("/nonexistent");
        let a = "https://example.invalid/feed?k=1#Lab A";
        let b = "https://example.invalid/feed?k=1#Lab%20B";
        let c = "https://example.invalid/feed?k=2#Lab A";
        let entry = |link| exported("feed", Some(link), "rules: ['MATCH,DIRECT']\n");
        let catalog = Catalog::default()
            .restore_with(vec![entry(a), entry(b), entry(c)], dir.path(), &exe, false)
            .unwrap();
        let catalog = catalog
            .restore_with(vec![entry(b)], dir.path(), &exe, false)
            .unwrap();
        assert_eq!(catalog.cards().len(), 2);
        assert_eq!(catalog.link(catalog.cards()[0].id).as_deref(), Some(a));
        assert_eq!(catalog.link(catalog.cards()[1].id).as_deref(), Some(c));
    }

    #[test]
    fn restore_with_skips_a_link_that_already_exists_on_a_repeat_call() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let exe = PathBuf::from("/nonexistent");
        let link = "https://example.com/sub.yaml";
        let catalog = Catalog::default()
            .restore_with(
                vec![exported("first", Some(link), "rules: ['MATCH,DIRECT']\n")],
                root,
                &exe,
                false,
            )
            .unwrap();
        assert_eq!(catalog.cards().len(), 1);
        let profiles_before = fs::read_dir(root.join("profiles")).unwrap().count();
        // The same link under another name/config is still the same subscription.
        let catalog = catalog
            .restore_with(
                vec![exported("again", Some(link), "rules: ['MATCH,PROXY']\n")],
                root,
                &exe,
                false,
            )
            .unwrap();
        assert_eq!(catalog.cards().len(), 1);
        assert_eq!(catalog.cards()[0].name, "first");
        assert_eq!(
            fs::read_dir(root.join("profiles")).unwrap().count(),
            profiles_before
        );
    }

    #[test]
    fn undo_remove_fails_once_the_window_is_consumed() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let exe = PathBuf::from("/nonexistent");
        let catalog = managed_catalog(&[1, 2], root, Some(1))
            .apply(Operation::Remove(1), root, &exe)
            .unwrap();
        let catalog = catalog.undo_remove(true).unwrap();
        assert_eq!(
            catalog.cards().iter().map(|c| c.id).collect::<Vec<_>>(),
            vec![1, 2]
        );
        assert!(catalog.undo_remove(true).is_err());
        assert!(root.join("profiles/profile-1.yaml").is_file());
    }

    #[test]
    fn discard_removed_and_cleanup_are_safe_to_repeat() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let exe = PathBuf::from("/nonexistent");
        let mut catalog = managed_catalog(&[1, 2], root, Some(1))
            .apply(Operation::Remove(1), root, &exe)
            .unwrap();
        catalog.discard_removed(root);
        catalog.discard_removed(root);
        assert!(catalog.removed_card().is_none());
        assert!(!root.join("profiles/profile-1.yaml").exists());
        assert!(root.join("profiles/profile-2.yaml").is_file());
        let orphan_catalog = managed_catalog(&[2, 3], root, Some(2));
        let kept = Files {
            profiles: catalog.clone(),
            ..Default::default()
        };
        orphan_catalog.cleanup(&kept, root);
        orphan_catalog.cleanup(&kept, root);
        assert!(!root.join("profiles/profile-3.yaml").exists());
        assert!(root.join("profiles/profile-2.yaml").is_file());
        assert_eq!(catalog.cards().len(), 1);
    }
}
