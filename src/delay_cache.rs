//! Per-profile node latency cache, kept locally on disk so switching back to a
//! subscription restores latency badges, sorting, and timeout filtering right away.
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{LazyLock, Mutex},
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
    ///
    /// Returns the serialized bytes pending a throttled disk write, if any.
    /// Serialization is the only work done here; the caller writes the bytes
    /// after releasing every lock, so filesystem I/O never blocks readers.
    pub fn sync(
        &mut self,
        profile_id: u64,
        snap: &mut crate::proxy::Snapshot,
        now: u64,
        hydrate: bool,
    ) -> Option<(PathBuf, Vec<u8>)> {
        if profile_id == 0 {
            return None;
        }
        let cutoff = now.saturating_sub(TTL_SECS);
        // Group names are few next to thousands of nodes: a sorted slice and
        // binary search beats rebuilding a hash set on every progress tick.
        let mut group_names: Vec<&str> = snap.groups.iter().map(|g| g.name.as_str()).collect();
        group_names.sort_unstable();
        let map = self.profiles.entry(profile_id).or_default();
        map.retain(|_, e| e.at >= cutoff);

        let mut changed = false;
        for (name, node) in &mut snap.nodes {
            if group_names.binary_search(&name.as_str()).is_ok() {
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
            } else if hydrate && let Some(cached) = map.get(name) {
                node.delay = Some(cached.delay);
            }
        }
        if map.is_empty() {
            self.profiles.remove(&profile_id);
        }
        if !changed {
            return None;
        }
        self.trim();
        self.dirty = true;
        self.take_pending_write(false)
    }

    /// Takes the serialized cache bytes for a throttled write, clearing the
    /// dirty flag optimistically; [`DelayCache::mark_dirty`] restores it when
    /// the unlocked write fails so the next sync retries.
    fn take_pending_write(&mut self, force: bool) -> Option<(PathBuf, Vec<u8>)> {
        let path = self.path.clone()?;
        if !self.dirty || (!force && self.saved.elapsed().as_secs() < 5) {
            return None;
        }
        let bytes = serde_json::to_vec(&self.profiles).ok()?;
        self.saved = Instant::now();
        self.dirty = false;
        Some((path, bytes))
    }

    fn mark_dirty(&mut self) {
        self.dirty = true;
    }

    pub fn save(&mut self, force: bool) {
        let Some((path, bytes)) = self.take_pending_write(force) else {
            return;
        };
        if write_atomic(&path, &bytes).is_err() {
            self.mark_dirty();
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

/// Writes `bytes` to `path` via a temp file in the same directory, so a
/// crash mid-write cannot truncate the previous cache. Runs outside locks.
fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let dir = path.parent().ok_or(std::io::ErrorKind::NotFound)?;
    std::fs::create_dir_all(dir)?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    tmp.write_all(bytes)?;
    tmp.persist(path).map_err(|e| e.error)?;
    Ok(())
}

static GLOBAL: LazyLock<Mutex<DelayCache>> = LazyLock::new(|| Mutex::new(DelayCache::in_memory()));

fn global() -> &'static Mutex<DelayCache> {
    &GLOBAL
}

pub fn init(dir: &Path) {
    let loaded = DelayCache::load(dir, crate::subscriptions::now());
    if let Ok(mut guard) = global().lock() {
        *guard = loaded;
    }
}

pub fn sync(profile_id: u64, snap: &mut crate::proxy::Snapshot, now: u64, hydrate: bool) {
    // Serialize under the cache lock, then drop it before touching disk so
    // neither the cache nor any caller-held session lock waits on I/O.
    let pending = match global().lock() {
        Ok(mut guard) => guard.sync(profile_id, snap, now, hydrate),
        Err(_) => None,
    };
    persist(pending);
}

/// The last snapshot can arrive well inside the progress write throttle.
/// Commit it before reporting completion, even if no more snapshots follow.
pub(crate) fn finish_probe() {
    let pending = global()
        .lock()
        .ok()
        .and_then(|mut cache| cache.take_pending_write(true));
    persist(pending);
}

fn persist(pending: Option<(PathBuf, Vec<u8>)>) {
    if let Some((path, bytes)) = pending
        && write_atomic(&path, &bytes).is_err()
        && let Ok(mut guard) = global().lock()
    {
        guard.mark_dirty();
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
        let _ = cache.sync(1, &mut a1, t0, true);

        let mut b1 = make_snap(&[("HK 01", Some(180))]);
        let _ = cache.sync(2, &mut b1, t0 + 10, true);

        // Switching back to profile 1 with empty delays hydrates profile 1's own delays.
        let mut a2 = make_snap(&[("HK 01", None), ("US 01", None)]);
        let _ = cache.sync(1, &mut a2, t0 + 120, true);
        assert_eq!(a2.nodes["HK 01"].delay, Some(42));
        assert_eq!(a2.nodes["US 01"].delay, Some(0));

        // Past TTL, cached entries expire.
        let mut a3 = make_snap(&[("HK 01", None)]);
        let _ = cache.sync(1, &mut a3, t0 + TTL_SECS + 10, true);
        assert_eq!(a3.nodes["HK 01"].delay, None);
    }

    #[test]
    fn skips_hydration_while_probing_is_active() {
        let mut cache = DelayCache::in_memory();
        let t0 = 1_700_000_000;
        let mut seed = make_snap(&[("HK 01", Some(42)), ("SG 01", Some(60))]);
        let _ = cache.sync(1, &mut seed, t0, true);

        // During an active probe, cleared `None` nodes must stay `None` so the
        // UI spinner stays visible until live results arrive.
        let mut probing = make_snap(&[("HK 01", None), ("SG 01", Some(18))]);
        let _ = cache.sync(1, &mut probing, t0 + 5, false);
        assert_eq!(probing.nodes["HK 01"].delay, None);
        assert_eq!(probing.nodes["SG 01"].delay, Some(18));

        // Live result recorded during probing is returned after probing ends.
        let mut after = make_snap(&[("HK 01", None), ("SG 01", None)]);
        let _ = cache.sync(1, &mut after, t0 + 6, true);
        assert_eq!(after.nodes["HK 01"].delay, Some(42));
        assert_eq!(after.nodes["SG 01"].delay, Some(18));
    }

    #[test]
    fn pending_write_bytes_round_trip_through_disk() {
        let dir = tempfile::tempdir().unwrap();
        let t0 = 1_700_000_000;
        let mut cache = DelayCache::load(dir.path(), t0);
        // Backdate the throttle so the first sync emits its pending write.
        cache.saved = Instant::now() - std::time::Duration::from_secs(10);
        let mut snap = make_snap(&[("HK 01", Some(42))]);
        let (path, bytes) = cache
            .sync(1, &mut snap, t0, true)
            .expect("changed delays produce a pending write");
        write_atomic(&path, &bytes).unwrap();

        // A throttled second sync emits nothing but keeps the values.
        let mut snap2 = make_snap(&[("HK 01", Some(43))]);
        assert!(cache.sync(1, &mut snap2, t0 + 1, true).is_none());

        let reloaded = DelayCache::load(dir.path(), t0 + 10);
        let mut snap3 = make_snap(&[("HK 01", None)]);
        let mut cache = reloaded;
        let _ = cache.sync(1, &mut snap3, t0 + 20, true);
        assert_eq!(snap3.nodes["HK 01"].delay, Some(42));
    }
}
