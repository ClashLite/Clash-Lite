//! Read-only queries answered from the live `Files` without touching the core,
//! the session or the saved state. The service loop delegates these variants
//! here in one match and keeps publishing every other message itself.
use super::{Files, Message};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::SystemTime,
};

type RulesCacheEntry = (
    PathBuf,
    u64,
    Option<SystemTime>,
    Arc<crate::proxy::Snapshot>,
    Option<[u8; 32]>,
);

#[derive(Default)]
struct RulesCache {
    generation: u64,
    entry: Option<RulesCacheEntry>,
}

static RULES_CACHE: Mutex<RulesCache> = Mutex::new(RulesCache {
    generation: 0,
    entry: None,
});

#[cfg(test)]
pub(crate) static RULES_CACHE_TEST_LOCK: Mutex<()> = Mutex::new(());

/// Drops the cached parsed rule snapshot when the UI closes or hides to tray.
pub(crate) fn clear_rules_cache() {
    invalidate_rules_cache();
}

pub(crate) fn invalidate_rules_cache() {
    let old = {
        let mut cache = RULES_CACHE.lock().unwrap_or_else(|e| e.into_inner());
        cache.generation = cache.generation.wrapping_add(1);
        cache.entry.take()
    };
    drop(old);
}

/// Handles one read-only query, returning `None` when it was answered. Any
/// other message comes back unchanged so the loop routes it exactly once.
pub(super) fn handle(
    msg: Message,
    files: &Files,
    dir: &Path,
    groups: &impl Fn(crate::proxy::Reply),
) -> Option<Message> {
    match msg {
        #[cfg(any(target_os = "android", test))]
        Message::StageBackup { links, tx } => {
            let copy = files.clone();
            let dir = dir.to_owned();
            std::thread::spawn(move || {
                // If the caller went away the temporary file is dropped here.
                let _ = tx.try_send(crate::backup::mobile::stage(&copy, &dir, links));
            });
            None
        }
        Message::ReadLink(id, tx) => {
            let _ = tx.try_send(files.profiles.link(id));
            None
        }
        Message::ReadHistory(id, tx) => {
            let _ = tx.try_send(files.profiles.history(dir, id));
            None
        }
        Message::ReadVersion { id, version, tx } => {
            // A kept version is as large as the configuration it came from.
            let version_dir = dir.to_path_buf();
            std::thread::spawn(move || {
                let _ = tx.send_blocking(
                    crate::subscriptions::Catalog::version_text(&version_dir, id, &version)
                        .map_err(String::from),
                );
            });
            None
        }
        Message::RenderConfig(tx) => {
            // Rendering may parse the full profile and its route set. Keep VPN
            // control and traffic samples responsive while the preview is open.
            let files = files.clone();
            let dir = dir.to_path_buf();
            std::thread::spawn(move || {
                let rendered =
                    crate::core::render_redacted_config(&files, &dir).map_err(str::to_owned);
                let _ = tx.try_send(rendered);
            });
            None
        }
        Message::ReadRules => {
            // A queued UI request can outlive the Android Binder client.
            if crate::session::rules_surface_visible() {
                groups(read_rules(files));
            }
            None
        }
        other => Some(other),
    }
}

fn read_rules(files: &Files) -> crate::proxy::Reply {
    let meta = std::fs::metadata(&files.yaml).ok();
    let key_len = meta.as_ref().map_or(0, |m| m.len());
    let key_mtime = meta.as_ref().and_then(|m| m.modified().ok());
    let key_digest = file_digest(&files.yaml);
    let (generation, cached) = {
        let cache = RULES_CACHE.lock().unwrap_or_else(|e| e.into_inner());
        let hit = cache
            .entry
            .as_ref()
            .filter(|(path, len, mtime, _, digest)| {
                *path == files.yaml
                    && *len == key_len
                    && *mtime == key_mtime
                    && *digest == key_digest
            })
            .map(|(_, _, _, snap, _)| Arc::clone(snap));
        (cache.generation, hit)
    };
    if let Some(snap) = cached {
        return Ok((*snap).clone());
    }
    let parsed = crate::proxy::read_profile(&files.yaml, true)?;
    let entry = (
        files.yaml.clone(),
        key_len,
        key_mtime,
        Arc::new(parsed.clone()),
        key_digest,
    );
    let mut cache = RULES_CACHE.lock().unwrap_or_else(|e| e.into_inner());
    // Never repopulate the cache if the window closed during parsing.
    if cache.generation == generation && !crate::session::mobile_suspended() {
        let old = cache.entry.replace(entry);
        drop(cache);
        drop(old);
    }
    Ok(parsed)
}

/// Length and mtime are not content identities: an in-place write of the same
/// size can preserve both on filesystems with coarse timestamps. Hashing a
/// capped read makes an unchanged-profile cache hit depend on what was parsed.
fn file_digest(path: &Path) -> Option<[u8; 32]> {
    use sha2::{Digest, Sha256};
    use std::io::Read;

    let mut file = std::fs::File::open(path).ok()?;
    let mut reader = file.by_ref().take(8 * 1024 * 1024 + 1);
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 8192];
    loop {
        let n = reader.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Some(hasher.finalize().into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::Files;
    use std::time::Duration;

    fn recv<T>(rx: &async_channel::Receiver<T>) -> T {
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        loop {
            match rx.try_recv() {
                Ok(value) => return value,
                Err(async_channel::TryRecvError::Empty) => {
                    assert!(std::time::Instant::now() < deadline, "no reply");
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(async_channel::TryRecvError::Closed) => panic!("reply dropped"),
            }
        }
    }

    #[test]
    fn read_link_and_history_answer_from_the_catalog() {
        let dir = tempfile::tempdir().unwrap();
        let profiles: crate::subscriptions::Catalog = serde_json::from_value(serde_json::json!({
            "items": [{
                "id": 7,
                "name": "synthetic",
                "source": {"Remote": "https://example.invalid/sub"},
                "path": "/synthetic/profile.yaml",
                "updated": 0,
                "nodes": null,
            }],
            "active": 7,
        }))
        .unwrap();
        let files = Files {
            profiles,
            ..Default::default()
        };
        let noop = |_reply: crate::proxy::Reply| {};

        let (tx, rx) = async_channel::bounded(1);
        assert!(handle(Message::ReadLink(7, tx), &files, dir.path(), &noop).is_none());
        assert_eq!(recv(&rx).as_deref(), Some("https://example.invalid/sub"));

        let (tx, rx) = async_channel::bounded(1);
        assert!(handle(Message::ReadLink(99, tx), &files, dir.path(), &noop).is_none());
        assert_eq!(recv(&rx), None);

        let (tx, rx) = async_channel::bounded(1);
        assert!(handle(Message::ReadHistory(7, tx), &files, dir.path(), &noop).is_none());
        assert!(recv(&rx).is_empty());
    }

    #[test]
    fn read_version_of_a_missing_version_is_an_error_reply() {
        let dir = tempfile::tempdir().unwrap();
        let files = Files::default();
        let noop = |_reply: crate::proxy::Reply| {};
        let (tx, rx) = async_channel::bounded(1);
        assert!(
            handle(
                Message::ReadVersion {
                    id: 7,
                    version: "0".repeat(64),
                    tx,
                },
                &files,
                dir.path(),
                &noop,
            )
            .is_none()
        );
        assert!(recv(&rx).is_err());
    }

    #[test]
    fn render_config_answers_with_the_redacted_text_or_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let yaml = dir.path().join("profile.yaml");
        std::fs::write(&yaml, "mode: rule\nrules:\n  - MATCH,DIRECT\n").unwrap();
        let files = Files {
            yaml,
            ..Default::default()
        };
        let noop = |_reply: crate::proxy::Reply| {};

        let (tx, rx) = async_channel::bounded(1);
        assert!(handle(Message::RenderConfig(tx), &files, dir.path(), &noop).is_none());
        let rendered = recv(&rx).unwrap();
        assert!(rendered.contains("rule"), "{rendered}");

        let missing = Files::default();
        let (tx, rx) = async_channel::bounded(1);
        assert!(handle(Message::RenderConfig(tx), &missing, dir.path(), &noop).is_none());
        assert!(recv(&rx).is_err());
    }

    #[cfg(any(target_os = "macos", windows, target_os = "linux"))]
    #[test]
    fn closing_the_desktop_window_releases_cached_profile() {
        let _guard = crate::session::RULES_TEST
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let _cache_guard = RULES_CACHE_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let files = Files {
            yaml: dir.path().join("profile.yaml"),
            ..Default::default()
        };
        std::fs::write(&files.yaml, "rules: ['MATCH,DIRECT']").unwrap();
        read_rules(&files).unwrap();
        let cached = {
            let cache = RULES_CACHE.lock().unwrap();
            Arc::downgrade(&cache.entry.as_ref().unwrap().3)
        };
        crate::session::set_remote_visibility(false, None);
        assert!(cached.upgrade().is_none());
    }

    #[test]
    fn mobile_detach_releases_rules_and_ignores_queued_reads() {
        if !crate::session::isolated_mobile_test(
            "service::queries::tests::mobile_detach_releases_rules_and_ignores_queued_reads",
        ) {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        crate::session::install(dir.path().to_owned(), false, true);
        let files = Files {
            yaml: dir.path().join("profile.yaml"),
            ..Default::default()
        };
        let mut yaml = String::from("rules:\n");
        for n in 0..1200 {
            yaml.push_str(&format!("  - DOMAIN,qa-{n}.test,DIRECT\n"));
        }
        std::fs::write(&files.yaml, yaml).unwrap();
        let rules = read_rules(&files).unwrap().rules.unwrap();
        assert_eq!(rules.len(), 1200);
        let cached = Arc::downgrade(&rules);
        drop(rules);
        assert!(cached.upgrade().is_some());

        crate::session::set_mobile_visibility(false);
        assert!(cached.upgrade().is_none());
        let unexpected = |_| panic!("queued UI read ran while detached");
        assert!(handle(Message::ReadRules, &files, dir.path(), &unexpected).is_none());
        assert!(RULES_CACHE.lock().unwrap().entry.is_none());

        crate::session::set_mobile_visibility(true);
        std::fs::write(&files.yaml, "rules: ['MATCH,DIRECT']").unwrap();
        let reply = |result: crate::proxy::Reply| {
            assert_eq!(result.unwrap().rules.unwrap().len(), 1);
        };
        assert!(handle(Message::ReadRules, &files, dir.path(), &reply).is_none());
        assert!(RULES_CACHE.lock().unwrap().entry.is_some());
    }

    #[test]
    fn read_rules_publishes_the_parsed_profile_and_other_messages_pass_through() {
        let _guard = crate::session::RULES_TEST
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        crate::session::VISIBLE.store(true, std::sync::atomic::Ordering::Release);
        let _cache_guard = RULES_CACHE_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let yaml = dir.path().join("profile.yaml");
        std::fs::write(&yaml, "mode: rule\nrules:\n  - MATCH,DIRECT\n").unwrap();
        let files = Files {
            yaml,
            ..Default::default()
        };
        let (tx, rx) = std::sync::mpsc::channel();
        let groups = |reply: crate::proxy::Reply| {
            let _ = tx.send(reply);
        };
        assert!(handle(Message::ReadRules, &files, dir.path(), &groups).is_none());
        let snap = rx.recv_timeout(Duration::from_secs(5)).unwrap().unwrap();
        assert_eq!(snap.rules.as_ref().map_or(0, |rules| rules.len()), 1);

        // A second read of the unchanged file is answered from the cache.
        assert!(handle(Message::ReadRules, &files, dir.path(), &groups).is_none());
        let cached = rx.recv_timeout(Duration::from_secs(5)).unwrap().unwrap();
        assert_eq!(cached.rules.as_ref().map_or(0, |rules| rules.len()), 1);
        // A cache hit shares the parsed allocation instead of cloning it.
        assert!(std::sync::Arc::ptr_eq(
            snap.rules.as_ref().unwrap(),
            cached.rules.as_ref().unwrap()
        ));

        assert!(matches!(
            handle(Message::DismissRemoval(1), &files, dir.path(), &groups),
            Some(Message::DismissRemoval(1))
        ));
    }

    #[test]
    fn rules_cache_misses_when_same_size_and_mtime_content_changes() {
        let _guard = crate::session::RULES_TEST
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let _cache_guard = RULES_CACHE_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let yaml = dir.path().join("profile.yaml");
        let files = Files {
            yaml: yaml.clone(),
            ..Default::default()
        };

        std::fs::write(&yaml, "rules:\n  - DOMAIN,one.example,DIRECT\n").unwrap();
        let len = std::fs::metadata(&yaml).unwrap().len();
        let first = read_rules(&files).unwrap();
        let mtime = std::fs::metadata(&yaml).unwrap().modified().unwrap();

        std::fs::write(&yaml, "rules:\n  - DOMAIN,two.example,DIRECT\n").unwrap();
        std::fs::File::options()
            .write(true)
            .open(&yaml)
            .unwrap()
            .set_modified(mtime)
            .unwrap();
        let second = read_rules(&files).unwrap();

        assert_eq!(std::fs::metadata(&yaml).unwrap().len(), len);
        assert_ne!(
            first.rules.unwrap()[0].line,
            second.rules.unwrap()[0].line,
            "cache must use content, not only size and mtime"
        );
    }
}
