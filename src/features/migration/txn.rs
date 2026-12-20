//! Restore points and crash-safe two-phase replacement of the migration target file.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};

use super::State;
use super::model::*;
use super::plan::{TargetDoc, doc_hash, load_target};
use crate::features::common::Severity;

#[derive(Clone, Serialize, Deserialize, Debug, Default)]
pub(crate) struct RestorePointMeta {
    pub id: String,
    pub created: u64,
    pub target_hash: String,
    pub kind: String,
    pub bytes: u64,
    pub profiles: usize,
    #[serde(default)]
    pub corrupt: bool,
}

#[derive(Serialize, Deserialize)]
struct RestoreFile {
    id: String,
    created: u64,
    #[serde(default)]
    kind: String,
    target_hash: String,
    doc: TargetDoc,
}

fn restore_dir(root: &Path) -> PathBuf {
    root.join("restore_points")
}

pub(crate) fn restore_path(root: &Path, id: &str) -> Option<PathBuf> {
    let name = format!("{id}.json");
    if !safe_relative_name(&name) {
        return None;
    }
    Some(restore_dir(root).join(name))
}

pub(crate) fn save_restore_point(
    root: &Path,
    doc: &TargetDoc,
    kind: &str,
    now: u64,
) -> Result<RestorePointMeta, String> {
    let dir = restore_dir(root);
    std::fs::create_dir_all(&dir).map_err(|_| "restore_point_write_failed".to_string())?;
    let id = short_id("rp");
    let file = RestoreFile {
        id: id.clone(),
        created: now,
        kind: kind.to_string(),
        target_hash: doc_hash(doc),
        doc: doc.clone(),
    };
    let bytes = serde_json::to_vec(&file).map_err(|_| "restore_point_write_failed".to_string())?;
    let path = dir.join(format!("{id}.json"));
    atomic_write(&path, &bytes).map_err(|_| "restore_point_write_failed".to_string())?;
    prune_restore_points(root);
    Ok(RestorePointMeta {
        id,
        created: now,
        target_hash: file.target_hash,
        kind: kind.to_string(),
        bytes: bytes.len() as u64,
        profiles: doc.profiles.len(),
        corrupt: false,
    })
}

pub(crate) fn list_restore_points(root: &Path) -> Vec<RestorePointMeta> {
    let dir = restore_dir(root);
    let mut out: Vec<RestorePointMeta> = Vec::new();
    let Ok(rd) = std::fs::read_dir(&dir) else {
        return out;
    };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        let Some(id) = name.strip_suffix(".json") else {
            continue;
        };
        let Ok(bytes) = std::fs::read(e.path()) else {
            continue;
        };
        match serde_json::from_slice::<RestoreFile>(&bytes) {
            Ok(f) if f.id == id && doc_hash(&f.doc) == f.target_hash => {
                out.push(RestorePointMeta {
                    id: f.id,
                    created: f.created,
                    target_hash: f.target_hash,
                    kind: f.kind,
                    bytes: bytes.len() as u64,
                    profiles: f.doc.profiles.len(),
                    corrupt: false,
                })
            }
            Ok(f) => out.push(RestorePointMeta {
                id: if f.id.is_empty() {
                    id.to_string()
                } else {
                    f.id
                },
                created: f.created,
                target_hash: f.target_hash,
                kind: f.kind,
                bytes: bytes.len() as u64,
                profiles: f.doc.profiles.len(),
                corrupt: true,
            }),
            Err(_) => out.push(RestorePointMeta {
                id: id.to_string(),
                created: 0,
                target_hash: String::new(),
                kind: String::new(),
                bytes: bytes.len() as u64,
                profiles: 0,
                corrupt: true,
            }),
        }
    }
    out.sort_unstable_by(|a, b| b.created.cmp(&a.created).then_with(|| b.id.cmp(&a.id)));
    out
}

pub(crate) fn load_restore_point(
    root: &Path,
    id: &str,
) -> Result<(TargetDoc, RestorePointMeta), String> {
    let path = restore_path(root, id).ok_or("restore_point_not_found")?;
    let bytes = std::fs::read(&path).map_err(|_| "restore_point_not_found".to_string())?;
    let f: RestoreFile =
        serde_json::from_slice(&bytes).map_err(|_| "restore_point_corrupt".to_string())?;
    if f.id != id {
        return Err("restore_point_corrupt".into());
    }
    let hash = doc_hash(&f.doc);
    if hash != f.target_hash {
        return Err("restore_point_corrupt".into());
    }
    let profiles = f.doc.profiles.len();
    Ok((
        f.doc,
        RestorePointMeta {
            id: f.id,
            created: f.created,
            target_hash: f.target_hash,
            kind: f.kind,
            bytes: bytes.len() as u64,
            profiles,
            corrupt: false,
        },
    ))
}

pub(crate) fn prune_restore_points(root: &Path) {
    let mut items: Vec<(u64, String, PathBuf)> = Vec::new();
    let dir = restore_dir(root);
    let Ok(rd) = std::fs::read_dir(&dir) else {
        return;
    };
    for e in rd.flatten() {
        let path = e.path();
        let name = e.file_name().to_string_lossy().to_string();
        let created = std::fs::read(&path)
            .ok()
            .and_then(|b| serde_json::from_slice::<RestoreFile>(&b).ok())
            .map(|f| f.created)
            .unwrap_or(0);
        items.push((created, name, path));
    }
    if items.len() <= MAX_RESTORE_POINTS {
        return;
    }
    items.sort_unstable_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));
    for (_, _, path) in items.into_iter().skip(MAX_RESTORE_POINTS) {
        let _ = std::fs::remove_file(path);
    }
}

#[derive(Clone, Serialize, Deserialize, Debug, Default)]
pub(crate) struct Journal {
    pub tx: String,
    pub target_path: String,
    pub stage_path: String,
    pub backup_path: String,
    pub before_hash: String,
    pub after_hash: String,
    pub phase: String,
    pub after_state: Option<Value>,
    pub created: u64,
    pub target_existed: bool,
}

#[cfg(test)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum CommitFault {
    None,
    AtStaged,
    AtReplaced,
    AtVerified,
}

fn journal_path(root: &Path) -> PathBuf {
    root.join("journal.json")
}
fn read_journal(root: &Path) -> Result<Option<Journal>, String> {
    let path = journal_path(root);
    let bytes = match std::fs::read(&path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err("txn_journal_corrupt".into()),
    };
    serde_json::from_slice::<Journal>(&bytes)
        .map(Some)
        .map_err(|_| "txn_journal_corrupt".to_string())
}
fn write_journal(root: &Path, j: &Journal) -> Result<(), String> {
    atomic_write_json(&journal_path(root), j).map_err(|_| "txn_journal_write_failed".to_string())
}
fn cleanup(root: &Path, j: &Journal) {
    let _ = std::fs::remove_file(&j.stage_path);
    let _ = std::fs::remove_file(&j.backup_path);
    let _ = std::fs::remove_file(journal_path(root));
}

#[cfg(test)]
pub(crate) static FAIL_STAGE_WRITE: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
#[cfg(test)]
pub(crate) static FAIL_BACKUP_WRITE: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
#[cfg(test)]
pub(crate) static FAIL_JOURNAL_WRITE: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

fn stage_write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let parent = path.parent().ok_or("target_dir_missing")?;
    let mut tmp =
        tempfile::NamedTempFile::new_in(parent).map_err(|_| "txn_stage_failed".to_string())?;
    use std::io::Write;
    tmp.write_all(bytes).map_err(|_| "disk_full".to_string())?;
    tmp.as_file()
        .sync_all()
        .map_err(|_| "disk_full".to_string())?;
    // Controlled disk-full simulation: fail before the rename/replace boundary.
    #[cfg(test)]
    if FAIL_STAGE_WRITE.swap(false, std::sync::atomic::Ordering::SeqCst) {
        return Err("disk_full".into());
    }
    tmp.persist(path)
        .map_err(|_| "txn_stage_failed".to_string())?;
    Ok(())
}

fn serialize_doc(doc: &TargetDoc) -> Result<Vec<u8>, String> {
    let bytes = serde_json::to_vec_pretty(doc).map_err(|_| "target_invalid".to_string())?;
    Ok(bytes)
}

/// Stage, journal, replace and verify. On a simulated fault the journal is left behind
/// exactly as a crash would leave it; `recover` decides the consistent outcome.
fn discard_prejournal(stage_path: &Path, backup_path: &Path) {
    let _ = std::fs::remove_file(stage_path);
    let _ = std::fs::remove_file(backup_path);
}

pub(crate) fn commit(
    root: &Path,
    target_path: &Path,
    before_hash: &str,
    new_doc: &TargetDoc,
    after_state: &Value,
    #[cfg(test)] fault: CommitFault,
    now: u64,
) -> Result<(), String> {
    let parent = target_path.parent().ok_or("target_dir_missing")?;
    if !parent.is_dir() {
        return Err("target_dir_missing".into());
    }
    let bytes = serialize_doc(new_doc)?;
    let after_hash = doc_hash(new_doc);
    // Conditional validation belongs to the transaction itself. Callers may have read the target
    // much earlier (undo/restore point/WebDAV restore); all artifact creation happens only after
    // this check, while the caller holds the feature write lock.
    let current = load_target(target_path)?;
    if current.hash != before_hash {
        return Err("target_changed".into());
    }
    let existed = current.exists;
    let tx = short_id("tx");
    let stage_path = parent.join(format!(".clashlite-migration-{tx}.tmp"));
    let backup_path = root.join("txn").join(format!("{tx}.old"));
    std::fs::create_dir_all(root.join("txn"))
        .map_err(|_| "txn_journal_write_failed".to_string())?;
    if existed {
        let old = current.bytes.as_deref().ok_or("target_read_failed")?;
        atomic_write(&backup_path, old).map_err(|_| "txn_backup_failed".to_string())?;
        #[cfg(test)]
        if FAIL_BACKUP_WRITE.swap(false, std::sync::atomic::Ordering::SeqCst) {
            discard_prejournal(&stage_path, &backup_path);
            return Err("txn_backup_failed".into());
        }
    }
    if let Err(e) = stage_write(&stage_path, &bytes) {
        // No journal exists yet: the old target is authoritative and the backup/stage copy has
        // no recovery role. Leaving either behind would retain subscription material needlessly.
        discard_prejournal(&stage_path, &backup_path);
        return Err(e);
    }
    let mut j = Journal {
        tx,
        target_path: target_path.to_string_lossy().to_string(),
        stage_path: stage_path.to_string_lossy().to_string(),
        backup_path: backup_path.to_string_lossy().to_string(),
        before_hash: before_hash.to_string(),
        after_hash,
        phase: "staged".into(),
        after_state: Some(after_state.clone()),
        created: now,
        target_existed: existed,
    };
    if write_journal(root, &j).is_err() {
        discard_prejournal(&stage_path, &backup_path);
        return Err("txn_journal_write_failed".into());
    }
    #[cfg(test)]
    if FAIL_JOURNAL_WRITE.swap(false, std::sync::atomic::Ordering::SeqCst) {
        cleanup(root, &j);
        return Err("txn_journal_write_failed".into());
    }
    #[cfg(test)]
    if fault == CommitFault::AtStaged {
        return Err("simulated_crash".into());
    }

    // Re-run the conditional check immediately before replacing the target. A mismatch here is
    // an ordinary pre-commit abort, so every artifact created above is removed and no journal is
    // left to recover.
    match load_target(target_path) {
        Ok(t) if t.hash == before_hash => {}
        Ok(_) => {
            cleanup(root, &j);
            return Err("target_changed".into());
        }
        Err(e) => {
            cleanup(root, &j);
            return Err(e);
        }
    }
    if let Err(e) = std::fs::rename(&stage_path, target_path) {
        let code = if e.kind() == std::io::ErrorKind::PermissionDenied
            || e.raw_os_error()
                .map(|c| c == 32 || c == 33)
                .unwrap_or(false)
        {
            "target_busy"
        } else {
            "txn_replace_failed"
        };
        cleanup(root, &j);
        return Err(code.into());
    }
    j.phase = "replaced".into();
    if write_journal(root, &j).is_err() { /* recovery reconciles by hash */ }
    #[cfg(test)]
    if fault == CommitFault::AtReplaced {
        return Err("simulated_crash".into());
    }

    let ok = load_target(target_path)
        .map(|t| t.hash == j.after_hash)
        .unwrap_or(false);
    if !ok {
        // Never roll back by hash guess here: the target may already contain newer user edits.
        // Keep journal/backup for init recovery, which either resolves by exact hashes or enters
        // the persistent blocked state. The live dispatcher also blocks while journal.json exists.
        return Err("txn_verify_failed".into());
    }
    j.phase = "verified".into();
    let _ = write_journal(root, &j);
    #[cfg(test)]
    if fault == CommitFault::AtVerified {
        return Err("simulated_crash".into());
    }
    Ok(())
}

fn block_recovery(state: &mut State, code: &str) {
    state.recovery_block = Some(code.to_string());
    state.last_error = Some(ErrorView::from_diag(&error_from(
        code,
        "journal",
        Severity::Error,
    )));
    state.last_notice = Some(code.to_string());
}

pub(crate) fn finish(root: &Path) {
    if let Ok(Some(j)) = read_journal(root) {
        cleanup(root, &j);
    }
    let _ = std::fs::remove_file(journal_path(root));
    let _ = std::fs::remove_dir_all(root.join("txn"));
}

/// Called once during init. A journal is only adopted or discarded when the target hash
/// matches exactly. Anything ambiguous keeps the target, journal and backup untouched and
/// persists a recovery block so later mutations cannot overwrite newer user data.
pub(crate) fn recover(root: &Path, state: &mut State) -> Option<String> {
    let journal = match read_journal(root) {
        Ok(j) => j,
        Err(_) => {
            block_recovery(state, "txn_journal_corrupt");
            return Some("journal_corrupt".into());
        }
    };
    let j = journal?;
    let target = PathBuf::from(&j.target_path);
    let loaded = match load_target(&target) {
        Ok(t) => t,
        Err(_) => {
            block_recovery(state, "txn_recovery_failed");
            return Some("recovery_failed".into());
        }
    };
    if loaded.hash == j.after_hash {
        let next = j
            .after_state
            .as_ref()
            .and_then(|v| crate::features::common::from_json_value::<State>(v).ok());
        if let Some(mut next) = next {
            next.recovery_block = None;
            *state = next;
            state.last_error = None;
            state.last_notice = Some("txn_recovered_new".into());
            cleanup(root, &j);
            return Some("committed_new".into());
        }
        block_recovery(state, "txn_journal_corrupt");
        return Some("journal_corrupt".into());
    }
    if loaded.hash == j.before_hash {
        state.recovery_block = None;
        state.last_error = None;
        state.last_notice = Some("txn_rolled_back".into());
        cleanup(root, &j);
        return Some("rolled_back".into());
    }
    // Neither known document hash: never restore the old backup over possible newer edits.
    block_recovery(state, "txn_recovery_conflict");
    Some("conflict".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::migration::plan::doc_hash;

    fn doc(name: &str, rev: u64) -> TargetDoc {
        TargetDoc {
            revision: rev,
            preferences: serde_json::json!({}),
            dns: serde_json::json!({}),
            profiles: vec![
                serde_json::json!({"name": name, "config": "x", "active": true, "routes": {}, "choices": {}}),
            ],
            extra: Default::default(),
        }
    }

    #[test]
    fn restore_point_roundtrip_and_tamper_detection() {
        let dir = tempfile::tempdir().unwrap();
        let d = doc("a", 1);
        let meta = save_restore_point(dir.path(), &d, "pre_apply", 100).unwrap();
        let (got, m) = load_restore_point(dir.path(), &meta.id).unwrap();
        assert_eq!(doc_hash(&got), doc_hash(&d));
        assert_eq!(m.id, meta.id);
        let p = restore_path(dir.path(), &meta.id).unwrap();
        let mut s = std::fs::read_to_string(&p).unwrap();
        s = s.replace("\"a\"", "\"b\"");
        std::fs::write(&p, s).unwrap();
        assert_eq!(
            load_restore_point(dir.path(), &meta.id).err().as_deref(),
            Some("restore_point_corrupt")
        );
        let list = list_restore_points(dir.path());
        assert_eq!(list.len(), 1);
        assert!(list[0].corrupt);
    }

    #[test]
    fn commit_fault_points_leave_recoverable_state() {
        let _g = super::super::tests::guard();
        for fault in [
            CommitFault::AtStaged,
            CommitFault::AtReplaced,
            CommitFault::AtVerified,
            CommitFault::None,
        ] {
            let dir = tempfile::tempdir().unwrap();
            let target = dir.path().join("target.json");
            let old = doc("old", 1);
            std::fs::write(&target, serialize_doc(&old).unwrap()).unwrap();
            let before = doc_hash(&old);
            let new = doc("new", 2);
            let after = doc_hash(&new);
            let mut st = State::default();
            let after_state = serde_json::json!({"revision": 5});
            let r = commit(dir.path(), &target, &before, &new, &after_state, fault, 10);
            match fault {
                CommitFault::None => {
                    assert!(r.is_ok());
                    assert_eq!(load_target(&target).unwrap().hash, after);
                    finish(dir.path());
                }
                CommitFault::AtStaged => {
                    assert!(r.is_err());
                    let out = recover(dir.path(), &mut st);
                    assert_eq!(out.as_deref(), Some("rolled_back"));
                    assert_eq!(load_target(&target).unwrap().hash, before);
                    assert_eq!(st.revision, 0);
                    assert!(!journal_path(dir.path()).exists());
                }
                CommitFault::AtReplaced | CommitFault::AtVerified => {
                    // Once the new file is in place the commit wins; recovery must not roll it back.
                    assert!(r.is_err());
                    let out = recover(dir.path(), &mut st);
                    assert_eq!(out.as_deref(), Some("committed_new"));
                    assert_eq!(load_target(&target).unwrap().hash, after);
                    assert_eq!(st.revision, 5);
                    assert_eq!(st.last_notice.as_deref(), Some("txn_recovered_new"));
                }
            }
        }
    }

    #[test]
    fn missing_target_rolls_back_to_absent() {
        let _g = super::super::tests::guard();
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("target.json");
        let before = load_target(&target).unwrap().hash;
        let new = doc("new", 1);
        let r = commit(
            dir.path(),
            &target,
            &before,
            &new,
            &serde_json::json!({}),
            CommitFault::AtStaged,
            10,
        );
        assert!(r.is_err());
        let mut st = State::default();
        let out = recover(dir.path(), &mut st);
        assert_eq!(out.as_deref(), Some("rolled_back"));
        assert!(!target.exists());
        // A crash after replacing a previously absent target keeps the new file.
        let r = commit(
            dir.path(),
            &target,
            &before,
            &new,
            &serde_json::json!({}),
            CommitFault::AtReplaced,
            11,
        );
        assert!(r.is_err());
        let out = recover(dir.path(), &mut st);
        assert_eq!(out.as_deref(), Some("committed_new"));
        assert_eq!(load_target(&target).unwrap().hash, doc_hash(&new));
    }
    #[test]
    fn corrupt_journal_blocks_and_is_preserved() {
        let _g = super::super::tests::guard();
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(journal_path(dir.path()), b"{broken").unwrap();
        let mut st = State::default();
        assert_eq!(
            recover(dir.path(), &mut st).as_deref(),
            Some("journal_corrupt")
        );
        assert_eq!(st.last_notice.as_deref(), Some("txn_journal_corrupt"));
        assert_eq!(st.recovery_block.as_deref(), Some("txn_journal_corrupt"));
        assert_eq!(st.last_error.as_ref().unwrap().code, "txn_journal_corrupt");
        assert_eq!(std::fs::read(journal_path(dir.path())).unwrap(), b"{broken");
    }

    #[test]
    fn foreign_edit_is_never_overwritten_and_blocks_recovery() {
        let _g = super::super::tests::guard();
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("target.json");
        let old = doc("old", 1);
        std::fs::write(&target, serialize_doc(&old).unwrap()).unwrap();
        let new = doc("new", 2);
        assert!(
            commit(
                dir.path(),
                &target,
                &doc_hash(&old),
                &new,
                &serde_json::json!({}),
                CommitFault::AtReplaced,
                12
            )
            .is_err()
        );
        std::fs::write(
            &target,
            "{\"revision\":77,\"preferences\":{},\"dns\":{},\"profiles\":[]}",
        )
        .unwrap();
        let foreign = std::fs::read(&target).unwrap();
        let mut st = State::default();
        assert_eq!(recover(dir.path(), &mut st).as_deref(), Some("conflict"));
        assert_eq!(st.recovery_block.as_deref(), Some("txn_recovery_conflict"));
        assert_eq!(
            st.last_error.as_ref().unwrap().code,
            "txn_recovery_conflict"
        );
        assert_eq!(
            std::fs::read(&target).unwrap(),
            foreign,
            "newer user edits must be preserved"
        );
        let j: Journal =
            serde_json::from_slice(&std::fs::read(journal_path(dir.path())).unwrap()).unwrap();
        assert!(journal_path(dir.path()).exists());
        assert!(std::path::Path::new(&j.backup_path).exists());
        assert_eq!(recover(dir.path(), &mut st).as_deref(), Some("conflict"));
        assert_eq!(std::fs::read(&target).unwrap(), foreign);
    }

    #[test]
    fn invalid_after_state_blocks_commit_without_touching_new_target() {
        let _g = super::super::tests::guard();
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("target.json");
        let old = doc("old", 1);
        std::fs::write(&target, serialize_doc(&old).unwrap()).unwrap();
        let new = doc("new", 2);
        let bad_state = serde_json::json!({"revision": "not-a-number"});
        assert!(
            commit(
                dir.path(),
                &target,
                &doc_hash(&old),
                &new,
                &bad_state,
                CommitFault::AtReplaced,
                12
            )
            .is_err()
        );
        let new_bytes = std::fs::read(&target).unwrap();
        let mut st = State::default();
        assert_eq!(
            recover(dir.path(), &mut st).as_deref(),
            Some("journal_corrupt")
        );
        assert_eq!(st.recovery_block.as_deref(), Some("txn_journal_corrupt"));
        assert_eq!(std::fs::read(&target).unwrap(), new_bytes);
        assert!(journal_path(dir.path()).exists());
        assert!(st.last_error.is_some());
    }

    #[test]
    fn wrong_before_hash_creates_no_artifacts() {
        let _g = super::super::tests::guard();
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("root");
        std::fs::create_dir(&root).unwrap();
        let target = dir.path().join("target.json");
        let old = doc("old", 1);
        std::fs::write(&target, serialize_doc(&old).unwrap()).unwrap();
        let old_bytes = std::fs::read(&target).unwrap();
        let new = doc("new", 2);
        let r = commit(
            &root,
            &target,
            "not-the-current-hash",
            &new,
            &serde_json::json!({}),
            CommitFault::None,
            12,
        );
        assert_eq!(r.err().as_deref(), Some("target_changed"));
        assert_eq!(std::fs::read(&target).unwrap(), old_bytes);
        assert!(!journal_path(&root).exists());
        let junk: Vec<String> = std::fs::read_dir(dir.path())
            .unwrap()
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().to_string())
            .filter(|n| n.contains(".clashlite-migration-"))
            .collect();
        assert!(junk.is_empty(), "{:?}", junk);
        assert!(!root.join("txn").exists());
    }

    #[test]
    fn failures_before_journal_leave_no_credential_residue() {
        let _g = super::super::tests::guard();
        for which in 0..3 {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path().join("root");
            std::fs::create_dir(&root).unwrap();
            let target = dir.path().join("target.json");
            let old = doc("old", 1);
            let old_bytes = serialize_doc(&old).unwrap();
            std::fs::write(&target, &old_bytes).unwrap();
            let new = doc("new", 2);
            match which {
                0 => FAIL_BACKUP_WRITE.store(true, std::sync::atomic::Ordering::SeqCst),
                1 => FAIL_STAGE_WRITE.store(true, std::sync::atomic::Ordering::SeqCst),
                _ => FAIL_JOURNAL_WRITE.store(true, std::sync::atomic::Ordering::SeqCst),
            }
            let r = commit(
                &root,
                &target,
                &doc_hash(&old),
                &new,
                &serde_json::json!({}),
                CommitFault::None,
                12,
            );
            assert!(r.is_err(), "fault {which} must fail");
            assert_eq!(std::fs::read(&target).unwrap(), old_bytes);
            assert!(!journal_path(&root).exists());
            let junk: Vec<String> = std::fs::read_dir(dir.path())
                .unwrap()
                .filter_map(|e| e.ok())
                .map(|e| e.file_name().to_string_lossy().to_string())
                .filter(|n| n.contains(".clashlite-migration-"))
                .collect();
            assert!(junk.is_empty(), "stage residue for {which}: {:?}", junk);
            if let Ok(mut rd) = std::fs::read_dir(root.join("txn")) {
                assert!(rd.next().is_none(), "backup residue for {which}");
            }
        }
    }

    #[test]
    fn recover_committed_new_uses_journal_state() {
        let _g = super::super::tests::guard();
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("target.json");
        let old = doc("old", 1);
        std::fs::write(&target, serialize_doc(&old).unwrap()).unwrap();
        let before = doc_hash(&old);
        let new = doc("new", 2);
        let after_state = serde_json::json!({"revision": 9});
        let r = commit(
            dir.path(),
            &target,
            &before,
            &new,
            &after_state,
            CommitFault::AtVerified,
            10,
        );
        assert!(r.is_err());
        let mut st = State::default();
        let out = recover(dir.path(), &mut st);
        assert_eq!(out.as_deref(), Some("committed_new"));
        assert_eq!(st.revision, 9);
        assert_eq!(load_target(&target).unwrap().hash, doc_hash(&new));
        assert!(!journal_path(dir.path()).exists());
    }
}
