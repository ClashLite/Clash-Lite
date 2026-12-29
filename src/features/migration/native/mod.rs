//! Direct native migration & WebDAV backup engine backed by `crate::backup::Bundle` and live `Files`.
//!
//! Replaces the legacy standalone `TargetDoc` store and transaction journal: scanned third-party
//! configs (Verge Rev, FlClash, Clash Lite backup, YAML, ZIP) convert directly into a validated
//! `crate::backup::Bundle` and apply through `service.rs`'s atomic `Catalog::restore` pipeline.
use crate::core::Files;
use crate::features::common::{FeatureCommand, FeaturePhase, FeatureReply, sha256_hex};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use super::model::{MAX_WEBDAV_KEEP, atomic_write_json};
use super::source::{self, Loaded};
use super::{WebDavConfig, WebDavVersion, crypto, locale::tr, webdav};

mod convert;
#[cfg(any(target_os = "android", test))]
mod mobile;
#[cfg(target_os = "android")]
pub use mobile::scan_picked;
mod transaction;
mod webdav_ops;

#[cfg(test)]
mod tests;

#[cfg(test)]
pub(crate) use convert::{build_native_bundle, loaded_to_bundle};
#[allow(unused_imports)]
pub(crate) use transaction::undo_native;
pub(crate) use transaction::{
    abort_native_apply, apply_command, commit_native_apply, commit_undo, discard_undo, undo_command,
};
#[cfg(test)]
pub(crate) use transaction::{prepare_native_apply, preview_native};
pub use webdav_ops::mobile_download;
pub(crate) use webdav_ops::{download_webdav_bundle, spawn_webdav_upload};

use transaction::{native_include_flags, native_selection, preview_native_with_selection};
use webdav_ops::webdav_client_from_store;

#[cfg(test)]
use convert::convert_loaded;

const WEBDAV_FILE: &str = "migration-webdav.json";
const WEBDAV_KEY_FILE: &str = "migration-webdav.key";
const PENDING_FILE: &str = "migration-pending.json";
const UNDO_FILE: &str = "migration-undo.json";

#[derive(Clone, Default, PartialEq, Eq)]
struct NativeSelection {
    /// `None` includes all valid candidates; `Some(ids)` restricts to those `stable` IDs.
    included: Option<Vec<String>>,
    /// `None` uses source active flags; `Some("")` activates none; `Some(id)` activates only `id`.
    active_choice: Option<String>,
}

#[derive(Clone)]
struct NativePlan {
    token: u64,
    include_prefs: bool,
    include_dns: bool,
    selection: NativeSelection,
    fingerprint: String,
    summary: Value,
}

#[derive(Clone, Serialize, Deserialize)]
struct PendingRecovery {
    id: u64,
    created: u64,
    before: Files,
    summary: Value,
}

#[derive(Clone, Serialize, Deserialize)]
struct UndoRecord {
    id: u64,
    created: u64,
    before: Files,
    /// `None` marks a recovery point promoted after an interrupted apply.
    after_fingerprint: Option<String>,
    summary: Value,
}

struct NativeStore {
    root: PathBuf,
    revision: u64,
    source_path: Option<String>,
    loaded: Option<Loaded>,
    webdav: Option<WebDavConfig>,
    webdav_versions: Vec<WebDavVersion>,
    webdav_saved_rev: u64,
    next_token: u64,
    plan: Option<NativePlan>,
    pending: Option<PendingRecovery>,
    undo: Option<UndoRecord>,
    busy: bool,
    notice: Option<String>,
    error: Option<String>,
}

static NATIVE: Mutex<Option<NativeStore>> = Mutex::new(None);

#[cfg(any(target_os = "android", test))]
fn load_picked(path: &Path, files: Option<&Path>) -> Result<Loaded, String> {
    let label =
        crate::platform::android::picked_document_name(path, files).ok_or("source_read_failed")?;
    let result = source::load_with_name(path, Some(label));
    let _ = std::fs::remove_file(path);
    result
}

fn key_path(root: &Path) -> PathBuf {
    root.join(WEBDAV_KEY_FILE)
}

fn webdav_path(root: &Path) -> PathBuf {
    root.join(WEBDAV_FILE)
}

fn webdav_rev_path(root: &Path) -> PathBuf {
    root.join("webdav-rev.json")
}

fn load_webdav_rev(root: &Path) -> u64 {
    std::fs::read(webdav_rev_path(root))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or(0)
}

fn persist_webdav_rev(root: &Path, revision: u64) {
    // The counter only tells the panel that the saved connection changed. Losing it
    // must not fail a configuration save, so persistence is best-effort.
    let _ = atomic_write_json(&webdav_rev_path(root), &revision);
}

fn pending_path(root: &Path) -> PathBuf {
    root.join(PENDING_FILE)
}

fn undo_path(root: &Path) -> PathBuf {
    root.join(UNDO_FILE)
}

fn load_webdav(root: &Path) -> Option<WebDavConfig> {
    let bytes = std::fs::read(webdav_path(root)).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn save_webdav(root: &Path, cfg: &Option<WebDavConfig>) -> Result<(), String> {
    let path = webdav_path(root);
    match cfg {
        Some(c) => {
            std::fs::create_dir_all(root).map_err(|_| "state_write_failed".to_string())?;
            atomic_write_json(&path, c).map_err(|_| "state_write_failed".to_string())
        }
        None => match std::fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(_) => Err("state_remove_failed".to_string()),
        },
    }
}

/// Resolves a machine diagnostic code without ever exposing the raw key.
pub fn diag_text(code: &str) -> String {
    let diag = tr(&format!("diag.{code}"));
    if diag != format!("diag.{code}") {
        return diag;
    }
    let err = tr(&format!("err.{code}"));
    if err != format!("err.{code}") {
        return err;
    }
    tr("diag.unknown_error")
}

fn sanitize_before(files: &Files) -> Files {
    let mut before = files.clone();
    before.prefs.vault = None;
    #[cfg(unix)]
    {
        before.prefs.previous_vault = None;
    }
    before
}

/// Hash of the migration-relevant target state. Pure view state (current page and
/// collapsed settings cards) is excluded so browsing does not invalidate undo.
fn files_fingerprint(files: &Files) -> String {
    let mut prefs = serde_json::to_value(files.prefs.chosen()).unwrap_or(Value::Null);
    if let Some(obj) = prefs.as_object_mut() {
        for key in ["page", "settings_open", "settings_cards", "vault"] {
            obj.remove(key);
        }
    }
    let canonical = json!({
        "prefs": prefs,
        "dns": files.dns,
        "bypass": files.bypass,
        "yaml": files.yaml,
        "profiles": files.profiles,
    });
    sha256_hex(&serde_json::to_vec(&canonical).unwrap_or_default())
}

fn load_json<T: for<'de> Deserialize<'de>>(path: &Path) -> Option<T> {
    let bytes = std::fs::read(path).ok()?;
    #[cfg(target_os = "android")]
    return mobile::read_recovery(path, &bytes);
    #[cfg(not(target_os = "android"))]
    serde_json::from_slice(&bytes).ok()
}

fn save_recovery<T: Serialize>(root: &Path, name: &str, value: &T) -> Result<(), String> {
    std::fs::create_dir_all(root).map_err(|_| "recovery_write_failed".to_string())?;
    let path = root.join(name);
    #[cfg(target_os = "android")]
    let value = &mobile::sealed_recovery(&path, value)?;
    atomic_write_json(&path, value).map_err(|_| "recovery_write_failed".to_string())
}

fn remove_recovery(path: &Path) -> Result<(), String> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(_) => Err("state_remove_failed".to_string()),
    }
}

pub(crate) fn init(dir: &Path) {
    let root = dir.join("migration");
    let webdav = load_webdav(&root);
    let mut undo = load_json::<UndoRecord>(&undo_path(&root));
    // A pending point left by a crash before commit is still the pre-apply
    // snapshot. Promote it with an explicit, non-automatic undo entry.
    if let Some(pending) = load_json::<PendingRecovery>(&pending_path(&root))
        && undo.as_ref().is_none_or(|current| pending.id > current.id)
    {
        let promoted = UndoRecord {
            id: pending.id,
            created: pending.created,
            before: pending.before,
            after_fingerprint: None,
            summary: pending.summary,
        };
        // The newest pending point supersedes an older undo entry. Keep the
        // pending file until the replacement is safely on disk.
        if save_recovery(&root, UNDO_FILE, &promoted).is_ok() {
            undo = Some(promoted);
            let _ = remove_recovery(&pending_path(&root));
        }
    }
    let mut guard = NATIVE.lock().unwrap_or_else(|e| e.into_inner());
    let next_token = undo.as_ref().map(|entry| entry.id).unwrap_or(0);
    let webdav_saved_rev = load_webdav_rev(&root);
    *guard = Some(NativeStore {
        root,
        revision: 1,
        source_path: None,
        loaded: None,
        webdav,
        webdav_versions: Vec::new(),
        webdav_saved_rev,
        next_token,
        plan: None,
        pending: None,
        undo,
        busy: false,
        notice: None,
        error: None,
    });
}

pub(crate) fn set_feedback(notice: Option<String>, error: Option<String>) {
    let mut guard = NATIVE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(s) = guard.as_mut() {
        s.busy = false;
        s.notice = notice;
        s.error = error;
        s.revision = s.revision.saturating_add(1);
    }
    crate::session::poke();
}

pub(crate) fn snapshot() -> Value {
    let guard = NATIVE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(s) = guard.as_ref() else {
        return json!({"initialized": false});
    };
    let (source_head, profiles, valid_count, invalid_count, has_prefs, has_dns) = match &s.loaded {
        Some(loaded) => {
            let mut valid = 0usize;
            let mut invalid = 0usize;
            let list: Vec<Value> = loaded
                .candidates
                .iter()
                .map(|c| {
                    let ok = c.invalid.is_none() && !c.config.trim().is_empty();
                    if ok {
                        valid += 1;
                    } else {
                        invalid += 1;
                    }
                    json!({
                        "stable": c.stable,
                        "name": c.name,
                        "origin": c.origin,
                        "valid": ok,
                        "reason": c.invalid,
                        "has_link": c.link.is_some(),
                        "active": c.active,
                    })
                })
                .collect();
            (
                Some(&loaded.head),
                list,
                valid,
                invalid,
                loaded.prefs.is_some(),
                loaded.dns.is_some(),
            )
        }
        None => (None, Vec::new(), 0, 0, false, false),
    };
    let dav = s.webdav.as_ref().map(|c| {
        json!({
            "endpoint": c.endpoint,
            "username": c.username,
            "remote": c.remote,
            "keep": c.keep,
            "has_password": c.password.is_some(),
        })
    });
    let plan = s.plan.as_ref().map(|p| {
        json!({
            "token": p.token,
            "include_prefs": p.include_prefs,
            "include_dns": p.include_dns,
            "selected_candidates": p.selection.included,
            "active_candidate": p.selection.active_choice,
            "summary": p.summary,
        })
    });
    let undo = s.undo.as_ref().map(|u| {
        json!({
            "id": u.id,
            "created": u.created,
            "interrupted": u.after_fingerprint.is_none(),
            "summary": u.summary,
        })
    });
    json!({
        "initialized": true,
        "native": true,
        "revision": s.revision,
        "busy": s.busy,
        "applying": s.pending.is_some(),
        "source_path": s.source_path,
        "source": source_head,
        "profiles": profiles,
        "valid_count": valid_count,
        "invalid_count": invalid_count,
        "has_prefs": has_prefs,
        "has_dns": has_dns,
        "webdav": dav,
        "webdav_versions": s.webdav_versions,
        "webdav_saved_rev": s.webdav_saved_rev,
        "plan": plan,
        "undo": undo,
        "notice": s.notice,
        "error": s.error,
    })
}

/// Live-file entry for the UI's migration commands. `handle` has no access to the
/// service's `Files`, so the service loop routes `preview_native`, `apply_native`
/// and `undo_native` here (or to the command helpers above). The UI renders from
/// `snapshot()`; replies only mirror the snapshot at the time of the request.
pub(crate) fn handle_with_files(command: FeatureCommand, current: &Files) -> FeatureReply {
    let env = command.envelope.clone();
    let ok = |data: Value| {
        let mut e = env.clone();
        e.phase = FeaturePhase::Done;
        FeatureReply::ok(e, "migration", data)
    };
    let err = |code: &str| {
        let mut e = env.clone();
        e.phase = FeaturePhase::Failed;
        FeatureReply::error(e, "migration", code, &diag_text(code))
    };

    match command.action.as_str() {
        "preview_native" => {
            let (include_prefs, include_dns) = native_include_flags(&command.payload);
            let selection = native_selection(&command.payload);
            let expected = command
                .payload
                .get("mobile_revision")
                .and_then(Value::as_u64);
            match preview_native_with_selection(
                current,
                include_prefs,
                include_dns,
                selection,
                expected,
            ) {
                Ok(snap) => ok(snap),
                Err(code) => err(&code),
            }
        }
        "apply_native" => match apply_command(current, &command) {
            Ok(_) => ok(snapshot()),
            Err(code) => err(&code),
        },
        "undo_native" => match undo_command(current, &command) {
            Ok(_) => ok(snapshot()),
            Err(code) => err(&code),
        },
        _ => handle(command),
    }
}

pub(crate) fn handle(command: FeatureCommand) -> FeatureReply {
    let env = command.envelope.clone();
    let ok = |data: Value| {
        let mut e = env.clone();
        e.phase = FeaturePhase::Done;
        FeatureReply::ok(e, "migration", data)
    };
    let err = |code: &str| {
        let mut e = env.clone();
        e.phase = FeaturePhase::Failed;
        FeatureReply::error(e, "migration", code, &diag_text(code))
    };

    if command.action.starts_with("webdav_") {
        let guard = NATIVE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(s) = guard.as_ref()
            && (s.busy
                || command
                    .payload
                    .get("mobile_revision")
                    .and_then(Value::as_u64)
                    .is_some_and(|r| r != s.revision))
        {
            return err("busy");
        }
    }
    match command.action.as_str() {
        "status" => ok(snapshot()),
        "preview_native" => err("file_context_required"),
        "scan" => {
            let path = command
                .payload
                .get("path")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_owned();
            if path.is_empty() {
                let mut guard = NATIVE.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(s) = guard.as_mut() {
                    s.source_path = None;
                    s.loaded = None;
                    s.plan = None;
                    s.notice = None;
                    s.error = Some(diag_text("source_missing"));
                    s.revision = s.revision.saturating_add(1);
                }
                drop(guard);
                crate::session::poke();
                return err("source_missing");
            }
            #[cfg(target_os = "android")]
            let result = load_picked(Path::new(&path), crate::platform::android::data_dir());
            #[cfg(not(target_os = "android"))]
            let result = source::load(Path::new(&path));
            match result {
                Ok(loaded) => {
                    let mut guard = NATIVE.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(s) = guard.as_mut() {
                        s.source_path = Some(path);
                        s.loaded = Some(loaded);
                        s.plan = None;
                        s.notice = None;
                        s.error = None;
                        s.revision = s.revision.saturating_add(1);
                    }
                    drop(guard);
                    ok(snapshot())
                }
                Err(code) => {
                    let mut guard = NATIVE.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(s) = guard.as_mut() {
                        s.source_path = None;
                        s.loaded = None;
                        s.plan = None;
                        s.notice = None;
                        s.error = Some(diag_text(&code));
                        s.revision = s.revision.saturating_add(1);
                    }
                    drop(guard);
                    crate::session::poke();
                    err(&code)
                }
            }
        }
        "clear" => {
            let mut guard = NATIVE.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(s) = guard.as_mut() {
                if command
                    .payload
                    .get("mobile_revision")
                    .and_then(Value::as_u64)
                    .is_some_and(|r| r != s.revision || s.busy || s.pending.is_some())
                {
                    return err("preview_stale");
                }
                s.source_path = None;
                s.loaded = None;
                s.plan = None;
                s.notice = Some(tr("notice.plan_cleared"));
                s.error = None;
                s.revision = s.revision.saturating_add(1);
            }
            drop(guard);
            ok(snapshot())
        }
        "webdav_save" => {
            let endpoint = command
                .payload
                .get("endpoint")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_owned();
            let username = command
                .payload
                .get("username")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_owned();
            let password = command
                .payload
                .get("password")
                .and_then(Value::as_str)
                .map(str::to_owned);
            let remote = command
                .payload
                .get("remote")
                .and_then(Value::as_str)
                .unwrap_or("clash-lite")
                .trim()
                .to_owned();
            let keep = command
                .payload
                .get("keep")
                .and_then(Value::as_u64)
                .unwrap_or(10)
                .clamp(1, MAX_WEBDAV_KEEP as u64) as u32;
            if let Err(code) = webdav::validate_endpoint(&endpoint) {
                set_feedback(None, Some(diag_text(&code)));
                return err(&code);
            }
            let remote = match webdav::normalize_remote(&remote) {
                Ok(r) => r,
                Err(code) => {
                    set_feedback(None, Some(diag_text(&code)));
                    return err(&code);
                }
            };
            let mut guard = NATIVE.lock().unwrap_or_else(|e| e.into_inner());
            let Some(s) = guard.as_mut() else {
                return err("not_initialized");
            };
            let sealed = match password {
                Some(p) if !p.is_empty() => {
                    match crypto::protect(p.as_bytes(), &key_path(&s.root)) {
                        Ok(token) => Some(token),
                        Err(()) => {
                            s.error = Some(diag_text("webdav_password_unavailable"));
                            s.revision = s.revision.saturating_add(1);
                            return err("webdav_password_unavailable");
                        }
                    }
                }
                // Never send an existing password to a newly entered server or account.
                _ => match s
                    .webdav
                    .as_ref()
                    .filter(|c| {
                        c.endpoint.trim_end_matches('/') == endpoint.trim_end_matches('/')
                            && c.username == username
                    })
                    .and_then(|c| c.password.clone())
                {
                    Some(saved) => Some(saved),
                    None => {
                        s.error = Some(diag_text("webdav_password_required"));
                        s.revision = s.revision.saturating_add(1);
                        return err("webdav_password_required");
                    }
                },
            };
            let cfg = WebDavConfig {
                endpoint,
                username,
                password: sealed,
                remote,
                keep,
            };
            if let Err(code) = save_webdav(&s.root, &Some(cfg.clone())) {
                s.error = Some(diag_text(&code));
                s.revision = s.revision.saturating_add(1);
                return err(&code);
            }
            s.webdav = Some(cfg);
            s.webdav_versions.clear();
            s.webdav_saved_rev = s.webdav_saved_rev.saturating_add(1);
            persist_webdav_rev(&s.root, s.webdav_saved_rev);
            s.notice = Some(tr("notice.webdav_saved"));
            s.error = None;
            s.revision = s.revision.saturating_add(1);
            drop(guard);
            ok(snapshot())
        }
        "webdav_forget_password" => {
            let mut guard = NATIVE.lock().unwrap_or_else(|e| e.into_inner());
            let Some(s) = guard.as_mut() else {
                return err("not_initialized");
            };
            let Some(mut cfg) = s.webdav.clone() else {
                s.error = Some(diag_text("webdav_not_configured"));
                s.revision = s.revision.saturating_add(1);
                return err("webdav_not_configured");
            };
            cfg.password = None;
            if let Err(code) = save_webdav(&s.root, &Some(cfg.clone())) {
                s.error = Some(diag_text(&code));
                s.revision = s.revision.saturating_add(1);
                return err(&code);
            }
            s.webdav = Some(cfg);
            s.webdav_versions.clear();
            s.webdav_saved_rev = s.webdav_saved_rev.saturating_add(1);
            persist_webdav_rev(&s.root, s.webdav_saved_rev);
            s.notice = Some(tr("notice.webdav_password_forgotten"));
            s.error = None;
            s.revision = s.revision.saturating_add(1);
            drop(guard);
            ok(snapshot())
        }
        "webdav_clear" => {
            let mut guard = NATIVE.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(s) = guard.as_mut() {
                if let Err(code) = save_webdav(&s.root, &None) {
                    s.error = Some(diag_text(&code));
                    s.revision = s.revision.saturating_add(1);
                    return err(&code);
                }
                s.webdav = None;
                s.webdav_versions.clear();
                s.webdav_saved_rev = s.webdav_saved_rev.saturating_add(1);
                persist_webdav_rev(&s.root, s.webdav_saved_rev);
                s.notice = Some(tr("notice.webdav_removed"));
                s.error = None;
                s.revision = s.revision.saturating_add(1);
            }
            drop(guard);
            ok(snapshot())
        }
        "webdav_test" | "webdav_list" => {
            let list_mode = command.action == "webdav_list";
            let (client, _) = match webdav_client_from_store() {
                Ok(v) => v,
                Err(code) => {
                    set_feedback(None, Some(diag_text(&code)));
                    return err(&code);
                }
            };
            {
                let mut guard = NATIVE.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(s) = guard.as_mut() {
                    if s.busy {
                        s.error = Some(diag_text("busy"));
                        s.revision = s.revision.saturating_add(1);
                        drop(guard);
                        crate::session::poke();
                        return ok(snapshot());
                    }
                    s.busy = true;
                    s.notice = None;
                    s.error = None;
                    s.revision = s.revision.saturating_add(1);
                }
            }
            std::thread::spawn(move || {
                if list_mode {
                    match client.list() {
                        Ok(versions) => {
                            let mut guard = NATIVE.lock().unwrap_or_else(|e| e.into_inner());
                            if let Some(s) = guard.as_mut() {
                                s.webdav_versions = versions;
                                s.busy = false;
                                s.notice = Some(tr("notice.webdav_listed"));
                                s.error = None;
                                s.revision = s.revision.saturating_add(1);
                            }
                            crate::session::poke();
                        }
                        Err(code) => set_feedback(None, Some(diag_text(&code))),
                    }
                } else {
                    match client.test() {
                        Ok(_) => set_feedback(Some(tr("notice.webdav_ok")), None),
                        Err(code) => set_feedback(None, Some(diag_text(&code))),
                    }
                }
            });
            ok(snapshot())
        }
        "discard_undo" => {
            let id = command
                .payload
                .get("id")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            match discard_undo(id) {
                Ok(snap) => ok(snap),
                Err(code) => err(&code),
            }
        }
        _ => err("unknown_action"),
    }
}
