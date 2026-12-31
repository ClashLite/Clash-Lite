//! The Android picker produces a bounded, private copy. Never accept arbitrary
//! filesystem paths from the UI, or send the decrypted migration bundle to it.
use super::{NATIVE, crypto, diag_text, load_picked, snapshot};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::Path;

/// Called off the UI and service threads, on a Binder request. Both scan paths
/// use the same named-document parser. Only the service can commit a migration.
#[cfg(target_os = "android")]
pub fn scan_picked(path: &Path, revision: u64) -> Result<Value, &'static str> {
    scan(path, crate::platform::android::data_dir(), revision)
}

fn scan(path: &Path, files: Option<&Path>, revision: u64) -> Result<Value, &'static str> {
    let result = load_picked(path, files);
    let mut guard = NATIVE.lock().unwrap_or_else(|e| e.into_inner());
    let store = guard.as_mut().ok_or("busy")?;
    if store.revision != revision || store.busy || store.pending.is_some() {
        return Err("archive_expired");
    }
    store.source_path = None;
    store.plan = None;
    store.notice = None;
    store.error = None;
    match result {
        Ok(loaded) => store.loaded = Some(loaded),
        Err(code) => {
            store.loaded = None;
            store.error = Some(diag_text(&code));
        }
    }
    store.revision = store.revision.saturating_add(1);
    drop(guard);
    Ok(snapshot())
}

// Before-images may contain subscription URLs even if the normal catalog
// itself is sealed. Protect recovery data independently of the WebDAV key.
pub(super) fn sealed_recovery<T: Serialize>(path: &Path, value: &T) -> Result<String, String> {
    let fail = || "recovery_write_failed".to_string();
    let root = path.parent().ok_or_else(fail)?;
    let name = path.file_name().and_then(|p| p.to_str()).ok_or_else(fail)?;
    let bytes = serde_json::to_vec(&(name, value)).map_err(|_| fail())?;
    crypto::protect(&bytes, &root.join("migration-recovery.key")).map_err(|_| fail())
}

pub(super) fn read_recovery<T: for<'de> Deserialize<'de>>(path: &Path, bytes: &[u8]) -> Option<T> {
    // Old NSH builds wrote a JSON object to the same app-private location.
    // An unreadable encrypted record must not fall back to a legacy object.
    if bytes.iter().find(|b| !b.is_ascii_whitespace()) == Some(&b'{') {
        return serde_json::from_slice(bytes).ok();
    }
    let data: String = serde_json::from_slice(bytes).ok()?;
    let plain = crypto::unprotect(&data, &path.parent()?.join("migration-recovery.key")).ok()?;
    let (kind, value): (String, T) = serde_json::from_slice(&plain).ok()?;
    (path.file_name()?.to_str()? == kind).then_some(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn mobile_recovery_does_not_leave_plain_links_and_reads_legacy_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("migration-undo.json");
        let sample = json!({"before":"https://qa.invalid/subscription-only","id":2});
        let sealed = serde_json::to_vec(&sealed_recovery(&path, &sample).unwrap()).unwrap();
        assert!(!String::from_utf8_lossy(&sealed).contains("qa.invalid"));
        assert_eq!(read_recovery::<Value>(&path, &sealed), Some(sample.clone()));
        assert!(
            read_recovery::<Value>(&path.with_file_name("migration-pending.json"), &sealed)
                .is_none()
        );
        assert_eq!(
            read_recovery::<Value>(&path, &serde_json::to_vec(&sample).unwrap()),
            Some(sample)
        );
        assert!(read_recovery::<Value>(&path, b"\"incomplete\"").is_none());
    }
    #[test]
    fn picked_file_refreshes_only_its_own_preview_and_consumes_invalid_archives() {
        let _lock = crate::features::migration::test_lock::guard();
        let dir = tempfile::tempdir().unwrap();
        let files = dir.path().join("files");
        let picked = dir.path().join("cache/picked");
        std::fs::create_dir_all(&picked).unwrap();
        std::fs::create_dir_all(&files).unwrap();
        super::super::init(&files);
        let initial = snapshot()["revision"].as_u64().unwrap();
        let path = picked.join("1798437756066-local.yaml");
        std::fs::write(&path, "proxies: []\nrules: ['MATCH,DIRECT']\n").unwrap();
        let ok = scan(&path, Some(&files), initial).unwrap();
        assert!(!path.exists());
        assert_eq!(ok["valid_count"], 1);
        assert!(ok["source_path"].is_null());
        // A delayed preview for the previous picker must never become a plan
        // for a newer file, even when both have the same candidate indices.
        assert_eq!(
            super::super::transaction::preview_native_with_selection(
                &crate::core::Files::default(),
                false,
                false,
                Default::default(),
                Some(initial)
            ),
            Err("preview_stale".into())
        );
        assert_eq!(snapshot()["revision"], ok["revision"]);
        assert!(snapshot()["plan"].is_null());
        let wrong = picked.join("1798437756067-broken.zip");
        std::fs::write(&wrong, b"broken").unwrap();
        assert_eq!(scan(&wrong, Some(&files), initial), Err("archive_expired"));
        assert!(!wrong.exists());
        assert_eq!(snapshot()["valid_count"], 1);
        std::fs::write(&wrong, b"broken").unwrap();
        let bad = scan(&wrong, Some(&files), ok["revision"].as_u64().unwrap()).unwrap();
        assert!(!wrong.exists());
        assert_eq!(bad["valid_count"], 0);
        assert!(bad["plan"].is_null() && bad["error"].is_string());
    }
}
