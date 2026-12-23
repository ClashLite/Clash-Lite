//! Per-profile node latency cache, kept locally on disk so switching back to a
//! subscription restores latency badges, sorting, and timeout filtering right away.
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
    time::Instant,
};

pub const TTL_SECS: u64 = 30 * 60;
const MAX_PROFILES: usize = 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Entry {
    #[serde(rename = "d")]
    delay: u64,
    #[serde(rename = "t")]
    at: u64,
}

pub struct DelayCache {
    path: Option<PathBuf>,
    profiles: BTreeMap<u64, BTreeMap<String, Entry>>,
    saved: Instant,
    dirty: bool,
}

impl DelayCache {
    pub fn in_memory() -> Self {
        Self {
            path: None,
            profiles: BTreeMap::new(),
            saved: Instant::now(),
            dirty: false,
        }
    }

    pub fn load(dir: &Path, now: u64) -> Self {
        let path = dir.join("delay_cache.json");
        let mut profiles = std::fs::read(&path)
            .ok()
            .and_then(|bytes| {
                serde_json::from_slice::<BTreeMap<u64, BTreeMap<String, Entry>>>(&bytes).ok()
            })
            .unwrap_or_default();
        let cutoff = now.saturating_sub(TTL_SECS);
        profiles.retain(|_, nodes| {
            nodes.retain(|_, e| e.at >= cutoff);
            !nodes.is_empty()
        });
        Self {
            path: Some(path),
            profiles,
            saved: Instant::now(),
            dirty: false,
        }
    }

    /// Writes live delays from `snap` into cache for `profile_id`, and hydrates
    /// any `delay: None` nodes from unexpired cached entries.
    pub fn sync(&mut self, profile_id: u64, snap: &mut crate::proxy::Snapshot, now: u64) {
        if profile_id == 0 {
            return;
        }
        let cutoff = now.saturating_sub(TTL_SECS);
        let group_names: std::collections::HashSet<&str> =
            snap.groups.iter().map(|g| g.name.as_str()).collect();
        let map = self.profiles.entry(profile_id).or_default();
        map.retain(|_, e| e.at >= cutoff);

        let mut changed = false;
        for (name, node) in &mut snap.nodes {
            if group_names.contains(name.as_str()) {
                continue;
            }
            if let Some(live) = node.delay {
                let prev = map.get(name).copied();
                if prev.map(|e| e.delay) != Some(live)
                    || prev.is_none_or(|e| now.saturating_sub(e.at) >= 60)
                {
                    map.insert(
                        name.clone(),
                        Entry {
                            delay: live,
                            at: now,
                        },
                    );
                    changed = true;
                }
            } else if let Some(cached) = map.get(name) {
                node.delay = Some(cached.delay);
            }
        }
        if map.is_empty() {
            self.profiles.remove(&profile_id);
        }
        if changed {
            self.trim();
            self.dirty = true;
            self.save(false);
        }
    }

    pub fn save(&mut self, force: bool) {
        let Some(path) = self.path.as_ref() else {
            return;
        };
        if !self.dirty || (!force && self.saved.elapsed().as_secs() < 5) {
            return;
        }
        self.saved = Instant::now();
        let write = || -> std::io::Result<()> {
            let dir = path.parent().ok_or(std::io::ErrorKind::NotFound)?;
            std::fs::create_dir_all(dir)?;
            let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
            serde_json::to_writer(&mut tmp, &self.profiles)?;
            tmp.persist(path)?;
            Ok(())
        };
        if write().is_ok() {
            self.dirty = false;
        }
    }

    fn trim(&mut self) {
        if self.profiles.len() <= MAX_PROFILES {
            return;
        }
        let mut ranked: Vec<(u64, u64)> = self
            .profiles
            .iter()
            .map(|(id, nodes)| {
                let latest = nodes.values().map(|e| e.at).max().unwrap_or(0);
                (*id, latest)
            })
            .collect();
        ranked.sort_by_key(|(_, ts)| *ts);
        let remove_count = self.profiles.len() - MAX_PROFILES;
        for (id, _) in ranked.into_iter().take(remove_count) {
            self.profiles.remove(&id);
        }
    }
}

static GLOBAL: OnceLock<Mutex<DelayCache>> = OnceLock::new();

fn global() -> &'static Mutex<DelayCache> {
    GLOBAL.get_or_init(|| Mutex::new(DelayCache::in_memory()))
}

pub fn init(dir: &Path) {
    let loaded = DelayCache::load(dir, crate::subscriptions::now());
    if let Ok(mut guard) = global().lock() {
        *guard = loaded;
    }
}

pub fn sync(profile_id: u64, snap: &mut crate::proxy::Snapshot, now: u64) {
    if let Ok(mut guard) = global().lock() {
        guard.sync(profile_id, snap, now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proxy::{Node, Snapshot};

    fn make_snap(nodes: &[(&str, Option<u64>)]) -> Snapshot {
        let mut map = BTreeMap::new();
        for (name, delay) in nodes {
            map.insert(
                (*name).to_owned(),
                Node {
                    kind: "vmess".to_owned(),
                    udp: true,
                    delay: *delay,
                },
            );
        }
        Snapshot {
            nodes: map,
            ..Snapshot::default()
        }
    }

    #[test]
    fn isolates_profiles_and_restores_within_ttl() {
        let mut cache = DelayCache::in_memory();
        let t0 = 1_700_000_000;

        let mut a1 = make_snap(&[("HK 01", Some(42)), ("US 01", Some(0))]);
        cache.sync(1, &mut a1, t0);

        let mut b1 = make_snap(&[("HK 01", Some(180))]);
        cache.sync(2, &mut b1, t0 + 10);

        // Switching back to profile 1 with empty delays hydrates profile 1's own delays.
        let mut a2 = make_snap(&[("HK 01", None), ("US 01", None)]);
        cache.sync(1, &mut a2, t0 + 120);
        assert_eq!(a2.nodes["HK 01"].delay, Some(42));
        assert_eq!(a2.nodes["US 01"].delay, Some(0));

        // Past TTL, cached entries expire.
        let mut a3 = make_snap(&[("HK 01", None)]);
        cache.sync(1, &mut a3, t0 + TTL_SECS + 10);
        assert_eq!(a3.nodes["HK 01"].delay, None);
    }
}
