//! Direct native migration & WebDAV backup engine backed by `crate::backup::Bundle` and live `Files`.
//!
//! Replaces the legacy standalone `TargetDoc` store and transaction journal: scanned third-party
//! configs (Verge Rev, FlClash, Clash Lite backup, YAML, ZIP) convert directly into a validated
//! `crate::backup::Bundle` and apply through `service.rs`'s atomic `Catalog::restore` pipeline.
use crate::backup::Bundle;
use crate::core::Files;
use crate::features::common::{
    FeatureCommand, FeaturePhase, FeatureReply, from_json_value, sha256_hex,
};
use crate::preferences::Preferences;
use crate::subscriptions::Exported;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use super::model::{MAX_BUNDLE_BYTES, MAX_WEBDAV_KEEP, atomic_write_json, now_secs, sanitize_name};
use super::source::{self, Loaded};
use super::{WebDavConfig, WebDavVersion, crypto, locale::tr, webdav};

const WEBDAV_FILE: &str = "migration-webdav.json";
const WEBDAV_KEY_FILE: &str = "migration-webdav.key";
const PENDING_FILE: &str = "migration-pending.json";
const UNDO_FILE: &str = "migration-undo.json";

const PREF_KEYS: &[&str] = &[
    "dashboard",
    "dark",
    "page",
    "mixed_port",
    "fallback",
    "fail_closed",
    "secure_dns",
    "auto_update_check",
    "update_channel",
    "core_log",
    "probe_target",
    "language",
    "global_shortcuts",
    "auto_restart",
    "silent_start",
    "keep_in_dock",
    "ipv6",
];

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
pub(crate) fn diag_text(code: &str) -> String {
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
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

fn save_recovery<T: Serialize>(root: &Path, name: &str, value: &T) -> Result<(), String> {
    std::fs::create_dir_all(root).map_err(|_| "recovery_write_failed".to_string())?;
    let path = root.join(name);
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

/// Loads a source the caller already parsed into the same preview and apply
/// pipeline as a scanned path. Onboarding uses it for a fetched subscription link;
/// `label` is display text only and must never be the link itself.
pub(crate) fn adopt(mut loaded: Loaded, label: &str) {
    loaded.head.label = label.to_owned();
    let mut guard = NATIVE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(s) = guard.as_mut() {
        s.source_path = None;
        s.loaded = Some(loaded);
        s.plan = None;
        s.notice = None;
        s.error = None;
        s.revision = s.revision.saturating_add(1);
    }
    drop(guard);
    crate::session::poke();
}

/// The recovery point the last applied plan left, if any.
pub(crate) fn undo_id() -> Option<u64> {
    let guard = NATIVE.lock().unwrap_or_else(|e| e.into_inner());
    guard.as_ref()?.undo.as_ref().map(|u| u.id)
}

/// Whether the store currently holds an applied-but-uncommitted plan.
pub(crate) fn apply_in_progress() -> bool {
    let guard = NATIVE.lock().unwrap_or_else(|e| e.into_inner());
    guard.as_ref().is_some_and(|s| s.pending.is_some())
}

/// The usable profiles of the loaded source as `(stable id, name, configuration)`,
/// for read-only checks before a preview is confirmed.
pub(crate) fn loaded_profiles() -> Vec<(String, String, String)> {
    let guard = NATIVE.lock().unwrap_or_else(|e| e.into_inner());
    guard
        .as_ref()
        .and_then(|s| s.loaded.as_ref())
        .map(|loaded| {
            loaded
                .candidates
                .iter()
                .filter(|c| c.invalid.is_none() && !c.config.trim().is_empty())
                .map(|c| (c.stable.clone(), c.name.clone(), c.config.clone()))
                .collect()
        })
        .unwrap_or_default()
}

fn filter_prefs(v: &Value) -> Map<String, Value> {
    let mut out = Map::new();
    if let Some(obj) = v.as_object() {
        for &k in PREF_KEYS {
            if let Some(val) = obj.get(k) {
                out.insert(k.to_owned(), val.clone());
            }
        }
    }
    out
}

struct Converted {
    bundle: Bundle,
    summary: Value,
}

fn prefs_from_source(loaded: &Loaded, current: &Files) -> Result<Option<Preferences>, String> {
    let Some(raw) = loaded.prefs.as_ref() else {
        return Ok(None);
    };
    if raw.is_null() {
        return Ok(None);
    }
    let Some(obj) = raw.as_object() else {
        return Err("prefs_invalid".into());
    };
    if obj.is_empty() {
        return Ok(None);
    }
    let filtered = filter_prefs(raw);
    if filtered.is_empty() {
        // Valid source with only machine-specific or non-importable keys.
        return Ok(None);
    }
    // Start from the target's choices so preferences outside the safe import
    // subset are preserved instead of being reset by serde defaults.
    let mut merged =
        serde_json::to_value(current.prefs.chosen()).map_err(|_| "prefs_invalid".to_string())?;
    let Some(base) = merged.as_object_mut() else {
        return Err("prefs_invalid".into());
    };
    for (key, value) in filtered {
        base.insert(key, value);
    }
    from_json_value::<Preferences>(&merged)
        .map(Some)
        .map_err(|_| "prefs_invalid".into())
}

fn dns_from_source(loaded: &Loaded) -> Result<Option<crate::dns::Settings>, String> {
    let Some(raw) = loaded.dns.as_ref() else {
        return Ok(None);
    };
    if raw.is_null() {
        return Ok(None);
    }
    let Some(obj) = raw.as_object() else {
        return Err("dns_invalid".into());
    };
    if obj.is_empty() {
        return Ok(None);
    }
    const KEYS: [&str; 6] = [
        "custom",
        "nameserver",
        "fallback",
        "policy",
        "fake_ip",
        "advanced",
    ];
    if obj.keys().any(|key| !KEYS.contains(&key.as_str())) {
        return Err("dns_invalid".into());
    }
    let settings =
        from_json_value::<crate::dns::Settings>(raw).map_err(|_| "dns_invalid".to_string())?;
    // `Settings::validate` skips value checks while custom DNS is off, but an imported
    // bundle must still reject malformed server addresses instead of failing later when
    // the user enables custom DNS and reuses the stored section.
    let has_values = !settings.nameserver.is_empty()
        || !settings.fallback.is_empty()
        || !settings.policy.is_empty()
        || settings.advanced.is_some();
    if settings.custom || has_values {
        let mut check = settings.clone();
        check.custom = true;
        if check.nameserver.is_empty() {
            check.nameserver.push("223.5.5.5".to_owned());
        }
        check.validate().map_err(|_| "dns_invalid".to_string())?;
    }
    Ok(Some(settings))
}

fn preference_diff(source: &Preferences, current: &Preferences) -> Vec<String> {
    let source = serde_json::to_value(source.chosen()).unwrap_or(Value::Null);
    let current = serde_json::to_value(current.chosen()).unwrap_or(Value::Null);
    PREF_KEYS
        .iter()
        .filter(|key| source.get(**key) != current.get(**key))
        .map(|key| (*key).to_owned())
        .collect()
}

fn convert_loaded(
    loaded: &Loaded,
    current: &Files,
    include_prefs: bool,
    include_dns: bool,
    selection: &NativeSelection,
) -> Result<Converted, String> {
    let included_set: Option<HashSet<&str>> = selection
        .included
        .as_ref()
        .map(|list| list.iter().map(String::as_str).collect());
    let mut valid_selected: Vec<(&source::Candidate, String)> = Vec::new();
    let mut skipped_by_user = 0usize;
    for c in &loaded.candidates {
        if c.invalid.is_some() || c.config.trim().is_empty() {
            continue;
        }
        let Some(name) = sanitize_name(&c.name) else {
            continue;
        };
        if let Some(set) = included_set.as_ref()
            && !set.contains(c.stable.as_str())
        {
            skipped_by_user += 1;
            continue;
        }
        valid_selected.push((c, name));
    }

    // One target can only have one active profile. When the caller did not pass
    // an explicit `active_candidate`, refuse to silently pick the first enabled
    // source profile; otherwise honor the user's explicit choice (`""` = none).
    let chosen_active: Option<&str> = match selection.active_choice.as_deref() {
        Some("") => Some(""),
        Some(choice) => {
            if valid_selected.iter().any(|(c, _)| c.stable == choice) {
                Some(choice)
            } else {
                return Err("invalid_active_choice".into());
            }
        }
        None => {
            let enabled = valid_selected.iter().filter(|(c, _)| c.active).count();
            if enabled > 1 {
                return Err("multiple_active".into());
            }
            None
        }
    };

    let mut profiles = Vec::new();
    let mut active_claimed = false;
    for (c, name) in valid_selected {
        let active = match chosen_active {
            Some("") => false,
            Some(choice) => c.stable == choice,
            None => {
                let take = c.active && !active_claimed;
                if take {
                    active_claimed = true;
                }
                take
            }
        };
        profiles.push(Exported {
            name,
            link: c.link.clone(),
            interval: c.interval,
            via: crate::subscriptions::FetchVia::Auto,
            user_agent: None,
            timeout_secs: None,
            routes: Default::default(),
            choices: Default::default(),
            active,
            config: c.config.clone(),
        });
    }
    let source_prefs = if include_prefs {
        prefs_from_source(loaded, current)?
    } else {
        None
    };
    let source_dns = if include_dns {
        dns_from_source(loaded)?
    } else {
        None
    };
    let prefs_changed = source_prefs
        .as_ref()
        .map(|p| preference_diff(p, &current.prefs))
        .unwrap_or_default();
    let dns_changed = source_dns.as_ref().is_some_and(|d| d != &current.dns);
    let prefs = source_prefs.unwrap_or_else(|| current.prefs.chosen());
    let dns = source_dns.unwrap_or_else(|| current.dns.clone());
    let skipped_invalid = loaded
        .candidates
        .iter()
        .filter(|c| c.invalid.is_some() || c.config.trim().is_empty())
        .count();
    if profiles.is_empty() && prefs_changed.is_empty() && !dns_changed {
        if skipped_invalid > 0 && skipped_by_user == 0 {
            return Err("config_invalid".into());
        }
        let supplied = include_prefs
            && loaded
                .prefs
                .as_ref()
                .is_some_and(|v| !filter_prefs(v).is_empty())
            || include_dns
                && loaded
                    .dns
                    .as_ref()
                    .is_some_and(|v| v.as_object().is_some_and(|o| !o.is_empty()));
        return Err(if supplied {
            "no_changes"
        } else {
            "nothing_selected"
        }
        .into());
    }
    let current_cards = current.profiles.cards();
    let current_names: HashSet<&str> = current_cards.iter().map(|c| c.name.as_str()).collect();
    let current_active = current_cards.iter().any(|c| c.active);
    let mut seen = HashSet::new();
    let mut duplicate_names = 0usize;
    let mut same_name = 0usize;
    let mut active_profiles = 0usize;
    for profile in &profiles {
        if !seen.insert(profile.name.as_str()) {
            duplicate_names += 1;
        }
        if current_names.contains(profile.name.as_str()) {
            same_name += 1;
        }
        if profile.active {
            active_profiles += 1;
        }
    }
    let summary = json!({
        "profiles": profiles.len(),
        "active_profiles": active_profiles,
        "skipped_invalid": skipped_invalid,
        "skipped_by_user": skipped_by_user,
        "names": profiles.iter().take(20).map(|p| p.name.clone()).collect::<Vec<_>>(),
        "same_name": same_name,
        "duplicate_names": duplicate_names,
        "active_conflict": current_active && active_profiles > 0,
        "prefs_changed_keys": prefs_changed,
        "dns_changed": dns_changed,
    });
    Ok(Converted {
        bundle: Bundle::from_parts(prefs, dns, profiles),
        summary,
    })
}

/// Converts a scanned external source directly into Clash Lite's native `backup::Bundle`.
#[cfg(test)]
pub(crate) fn loaded_to_bundle(
    loaded: &Loaded,
    current: &Files,
    include_prefs: bool,
    include_dns: bool,
) -> Result<Bundle, String> {
    convert_loaded(
        loaded,
        current,
        include_prefs,
        include_dns,
        &NativeSelection::default(),
    )
    .map(|c| c.bundle)
}

#[cfg(test)]
pub(crate) fn build_native_bundle(
    current: &Files,
    include_prefs: bool,
    include_dns: bool,
) -> Result<Bundle, String> {
    let guard = NATIVE.lock().unwrap_or_else(|e| e.into_inner());
    let s = guard
        .as_ref()
        .ok_or_else(|| "not_initialized".to_string())?;
    let loaded = s.loaded.as_ref().ok_or_else(|| "no_source".to_string())?;
    loaded_to_bundle(loaded, current, include_prefs, include_dns)
}

/// Validates the loaded source and target, then issues a single-use preview token.
/// Applying requires this token, so callers cannot skip preview and confirmation.
#[cfg(test)]
pub(crate) fn preview_native(
    current: &Files,
    include_prefs: bool,
    include_dns: bool,
) -> Result<Value, String> {
    preview_native_with_selection(
        current,
        include_prefs,
        include_dns,
        NativeSelection::default(),
    )
}

fn preview_native_with_selection(
    current: &Files,
    include_prefs: bool,
    include_dns: bool,
    selection: NativeSelection,
) -> Result<Value, String> {
    let mut guard = NATIVE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(s) = guard.as_mut() else {
        return Err("not_initialized".into());
    };
    let result = match s.loaded.as_ref() {
        Some(loaded) => convert_loaded(loaded, current, include_prefs, include_dns, &selection),
        None => Err("no_source".into()),
    };
    match result {
        Ok(converted) => {
            let token = s.next_token.wrapping_add(1).max(1);
            s.next_token = token;
            s.plan = Some(NativePlan {
                token,
                include_prefs,
                include_dns,
                selection,
                fingerprint: files_fingerprint(current),
                summary: converted.summary,
            });
            s.notice = Some(tr("notice.plan_ready"));
            s.error = None;
            s.revision = s.revision.saturating_add(1);
            drop(guard);
            crate::session::poke();
            Ok(snapshot())
        }
        Err(code) => {
            s.plan = None;
            s.notice = None;
            s.error = Some(diag_text(&code));
            s.revision = s.revision.saturating_add(1);
            drop(guard);
            crate::session::poke();
            Err(code)
        }
    }
}

/// Re-validates the preview against live state and persists a recovery point
/// before the caller commits any restored configuration.
#[cfg(test)]
pub(crate) fn prepare_native_apply(
    current: &Files,
    token: u64,
    include_prefs: bool,
    include_dns: bool,
) -> Result<Bundle, String> {
    prepare_native_apply_with_selection(
        current,
        token,
        include_prefs,
        include_dns,
        &NativeSelection::default(),
    )
}

fn prepare_native_apply_with_selection(
    current: &Files,
    token: u64,
    include_prefs: bool,
    include_dns: bool,
    selection: &NativeSelection,
) -> Result<Bundle, String> {
    let mut guard = NATIVE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(s) = guard.as_mut() else {
        return Err("not_initialized".into());
    };
    let fail = |s: &mut NativeStore, code: &str, clear_plan: bool| {
        if clear_plan {
            s.plan = None;
        }
        s.notice = None;
        s.error = Some(diag_text(code));
        s.revision = s.revision.saturating_add(1);
    };
    if s.pending.is_some() {
        fail(s, "apply_in_progress", false);
        drop(guard);
        crate::session::poke();
        return Err("apply_in_progress".into());
    }
    let Some(plan) = s.plan.as_ref() else {
        fail(s, "preview_required", true);
        drop(guard);
        crate::session::poke();
        return Err("preview_required".into());
    };
    let fingerprint = files_fingerprint(current);
    if token == 0
        || plan.token != token
        || plan.include_prefs != include_prefs
        || plan.include_dns != include_dns
        || &plan.selection != selection
        || plan.fingerprint != fingerprint
    {
        fail(s, "preview_stale", true);
        drop(guard);
        crate::session::poke();
        return Err("preview_stale".into());
    }
    let plan = s.plan.clone().expect("checked plan");
    let converted = match s.loaded.as_ref() {
        Some(loaded) => convert_loaded(loaded, current, include_prefs, include_dns, selection),
        None => Err("no_source".into()),
    };
    let converted = match converted {
        Ok(value) => value,
        Err(code) => {
            fail(s, &code, true);
            drop(guard);
            crate::session::poke();
            return Err(code);
        }
    };
    if converted
        .summary
        .get("duplicate_names")
        .and_then(Value::as_u64)
        .is_some_and(|n| n > 0)
    {
        fail(s, "bundle_duplicate_name", true);
        drop(guard);
        crate::session::poke();
        return Err("bundle_duplicate_name".into());
    }
    let pending = PendingRecovery {
        id: plan.token,
        created: now_secs(),
        before: sanitize_before(current),
        summary: plan.summary,
    };
    if let Err(code) = save_recovery(&s.root, PENDING_FILE, &pending) {
        fail(s, &code, false);
        drop(guard);
        crate::session::poke();
        return Err(code);
    }
    s.pending = Some(pending);
    s.notice = None;
    s.error = None;
    s.revision = s.revision.saturating_add(1);
    drop(guard);
    crate::session::poke();
    Ok(converted.bundle)
}

/// Turns the persisted pre-apply point into the undo entry after live state was saved.
pub(crate) fn commit_native_apply(current_after: &Files) -> Result<(), String> {
    let mut guard = NATIVE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(s) = guard.as_mut() else {
        return Err("not_initialized".into());
    };
    let Some(pending) = s.pending.clone() else {
        s.error = Some(diag_text("no_pending_apply"));
        s.revision = s.revision.saturating_add(1);
        drop(guard);
        crate::session::poke();
        return Err("no_pending_apply".into());
    };
    let undo = UndoRecord {
        id: pending.id,
        created: pending.created,
        before: pending.before,
        after_fingerprint: Some(files_fingerprint(current_after)),
        summary: pending.summary,
    };
    if let Err(code) = save_recovery(&s.root, UNDO_FILE, &undo) {
        s.error = Some(diag_text(&code));
        s.notice = None;
        s.revision = s.revision.saturating_add(1);
        drop(guard);
        crate::session::poke();
        return Err(code);
    }
    let _ = remove_recovery(&pending_path(&s.root));
    s.pending = None;
    s.plan = None;
    s.loaded = None;
    s.source_path = None;
    s.undo = Some(undo);
    s.notice = Some(tr("notice.apply_done"));
    s.error = None;
    s.revision = s.revision.saturating_add(1);
    drop(guard);
    crate::session::poke();
    Ok(())
}

/// Drops the pre-apply point when the service reports that nothing was saved.
pub(crate) fn abort_native_apply() -> Result<(), String> {
    let mut guard = NATIVE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(s) = guard.as_mut() else {
        return Err("not_initialized".into());
    };
    if let Some(pending) = s.pending.take() {
        if let Err(code) = remove_recovery(&pending_path(&s.root)) {
            s.pending = Some(pending);
            s.error = Some(diag_text(&code));
            s.notice = None;
            s.revision = s.revision.saturating_add(1);
            drop(guard);
            crate::session::poke();
            return Err(code);
        }
        s.revision = s.revision.saturating_add(1);
        drop(guard);
        crate::session::poke();
    }
    Ok(())
}

/// Checks undo freshness and returns the restored in-memory state. The caller
/// persists it and only then commits removal of the undo entry.
pub(crate) fn undo_native(current: &Files, id: u64) -> Result<Files, String> {
    let mut guard = NATIVE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(s) = guard.as_mut() else {
        return Err("not_initialized".into());
    };
    let Some(undo) = s.undo.as_ref() else {
        s.error = Some(diag_text("undo_unavailable"));
        s.revision = s.revision.saturating_add(1);
        drop(guard);
        crate::session::poke();
        return Err("undo_unavailable".into());
    };
    if undo.id != id {
        s.error = Some(diag_text("stale_action"));
        s.revision = s.revision.saturating_add(1);
        drop(guard);
        crate::session::poke();
        return Err("stale_action".into());
    }
    if undo
        .after_fingerprint
        .as_ref()
        .is_some_and(|expected| expected != &files_fingerprint(current))
    {
        s.error = Some(diag_text("undo_stale"));
        s.revision = s.revision.saturating_add(1);
        drop(guard);
        crate::session::poke();
        return Err("undo_stale".into());
    }
    let mut restored = undo.before.clone();
    restored.prefs.vault = current.prefs.vault;
    #[cfg(unix)]
    {
        restored.prefs.previous_vault = current.prefs.previous_vault;
    }
    restored.exe = current.exe.clone();
    Ok(restored)
}

/// Removes the undo entry after restored state has been persisted successfully.
pub(crate) fn commit_undo() -> Result<(), String> {
    let mut guard = NATIVE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(s) = guard.as_mut() else {
        return Err("not_initialized".into());
    };
    if s.undo.is_none() {
        return Err("undo_unavailable".into());
    }
    if let Err(code) = remove_recovery(&undo_path(&s.root)) {
        s.error = Some(diag_text(&code));
        s.notice = None;
        s.revision = s.revision.saturating_add(1);
        drop(guard);
        crate::session::poke();
        return Err(code);
    }
    s.undo = None;
    s.plan = None;
    s.notice = Some(tr("notice.undo_done"));
    s.error = None;
    s.revision = s.revision.saturating_add(1);
    drop(guard);
    crate::session::poke();
    Ok(())
}

pub(crate) fn discard_undo(id: u64) -> Result<Value, String> {
    let mut guard = NATIVE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(s) = guard.as_mut() else {
        return Err("not_initialized".into());
    };
    if s.undo.is_none() {
        s.error = Some(diag_text("undo_unavailable"));
        s.revision = s.revision.saturating_add(1);
        drop(guard);
        crate::session::poke();
        return Err("undo_unavailable".into());
    }
    if s.undo.as_ref().is_some_and(|undo| undo.id != id) {
        s.error = Some(diag_text("stale_action"));
        s.revision = s.revision.saturating_add(1);
        drop(guard);
        crate::session::poke();
        return Err("stale_action".into());
    }
    if let Err(code) = remove_recovery(&undo_path(&s.root)) {
        s.error = Some(diag_text(&code));
        s.notice = None;
        s.revision = s.revision.saturating_add(1);
        drop(guard);
        crate::session::poke();
        return Err(code);
    }
    s.undo = None;
    s.notice = Some(tr("notice.undo_discarded"));
    s.error = None;
    s.revision = s.revision.saturating_add(1);
    drop(guard);
    crate::session::poke();
    Ok(snapshot())
}

fn webdav_client_from_store() -> Result<(webdav::Client, u32), String> {
    let guard = NATIVE.lock().unwrap_or_else(|e| e.into_inner());
    let s = guard
        .as_ref()
        .ok_or_else(|| "not_initialized".to_string())?;
    let cfg = s
        .webdav
        .as_ref()
        .ok_or_else(|| "webdav_not_configured".to_string())?;
    let client = webdav::Client::from_config(cfg, &key_path(&s.root))?;
    Ok((client, cfg.keep.clamp(1, MAX_WEBDAV_KEEP)))
}

pub(crate) fn spawn_webdav_upload(files: Files, include_links: bool) {
    let (client, keep) = match webdav_client_from_store() {
        Ok(v) => v,
        Err(code) => {
            set_feedback(None, Some(diag_text(&code)));
            return;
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
                return;
            }
            s.busy = true;
            s.notice = None;
            s.error = None;
            s.revision = s.revision.saturating_add(1);
        }
    }
    crate::session::poke();
    std::thread::spawn(move || {
        let (bundle, _skipped) = Bundle::new(&files, include_links);
        let bytes = match serde_json::to_vec(&bundle) {
            Ok(b) if (b.len() as u64) <= MAX_BUNDLE_BYTES => b,
            Ok(_) => {
                set_feedback(None, Some(diag_text("bundle_too_large")));
                return;
            }
            Err(_) => {
                set_feedback(None, Some(diag_text("bundle_invalid")));
                return;
            }
        };
        let now = now_secs();
        let sha = sha256_hex(&bytes);
        let name = format!("clash-lite-{now}-{}.json", &sha[..16]);
        if let Err(code) = client.upload(&name, &bytes) {
            set_feedback(None, Some(diag_text(&code)));
            return;
        }
        let mut versions = client.list().unwrap_or_default();
        if !versions.iter().any(|v| v.name == name) {
            versions.push(WebDavVersion {
                name: name.clone(),
                sha256: sha[..16].to_owned(),
                bytes: bytes.len() as u64,
                at: now,
            });
            versions.sort_unstable_by(|a, b| b.at.cmp(&a.at).then_with(|| b.name.cmp(&a.name)));
        }
        for stale in versions.iter().skip(keep as usize) {
            if stale.name != name {
                let _ = client.delete(&stale.name);
            }
        }
        let versions = client.list().unwrap_or(versions);
        {
            let mut guard = NATIVE.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(s) = guard.as_mut() {
                s.webdav_versions = versions;
                s.busy = false;
                s.notice = Some(tr("notice.webdav_uploaded"));
                s.error = None;
                s.revision = s.revision.saturating_add(1);
            }
        }
        crate::session::poke();
    });
}

pub(crate) fn download_webdav_bundle(name: &str) -> Result<Bundle, String> {
    if name.trim().is_empty() {
        return Err(diag_text("webdav_invalid_name"));
    }
    let (client, _) = webdav_client_from_store()?;
    let bytes = client.download(name).map_err(|code| diag_text(&code))?;
    crate::backup::from_slice(&bytes).map_err(|e| e.to_owned())
}

fn native_include_flags(payload: &Value) -> (bool, bool) {
    (
        payload
            .get("include_prefs")
            .and_then(Value::as_bool)
            .unwrap_or(true),
        payload
            .get("include_dns")
            .and_then(Value::as_bool)
            .unwrap_or(true),
    )
}

fn native_selection(payload: &Value) -> NativeSelection {
    let included = payload
        .get("selected_candidates")
        .and_then(Value::as_array)
        .map(|arr| {
            let mut list: Vec<String> = arr
                .iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect();
            list.sort();
            list.dedup();
            list
        });
    let active_choice = payload
        .get("active_candidate")
        .and_then(Value::as_str)
        .map(|s| s.trim().to_owned());
    NativeSelection {
        included,
        active_choice,
    }
}

/// Validates the UI's `apply_native` request against the live target and writes the
/// pending recovery point. Returns the bundle the service must restore; after the
/// host persisted the result call `commit_native_apply`, or `abort_native_apply`
/// when nothing was saved.
pub(crate) fn apply_command(current: &Files, command: &FeatureCommand) -> Result<Bundle, String> {
    let (include_prefs, include_dns) = native_include_flags(&command.payload);
    let selection = native_selection(&command.payload);
    let token = command
        .payload
        .get("token")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    prepare_native_apply_with_selection(current, token, include_prefs, include_dns, &selection)
}

/// Exact undo request for the live target. Returns the restored `Files`; the caller
/// persists them and then calls `commit_undo()`. `RestoreBundle` must not be used
/// here: it merges profiles and never removes the profiles the migration added.
pub(crate) fn undo_command(current: &Files, command: &FeatureCommand) -> Result<Files, String> {
    let id = command
        .payload
        .get("id")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    undo_native(current, id)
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
            match preview_native_with_selection(current, include_prefs, include_dns, selection) {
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
            match source::load(Path::new(&path)) {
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
                _ => match s.webdav.as_ref().and_then(|c| c.password.clone()) {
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

#[cfg(test)]
mod tests {
    use super::source::Candidate;
    use super::*;

    fn serial() -> std::sync::MutexGuard<'static, ()> {
        crate::features::migration::test_lock::guard()
    }

    fn error_of<T>(result: Result<T, String>) -> String {
        match result {
            Ok(_) => panic!("expected an error"),
            Err(code) => code,
        }
    }

    fn fixture(rel: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/migration")
            .join(rel)
    }

    #[test]
    fn converts_verge_rev_flclash_lite_bundle_and_zip_directly_to_native_bundle() {
        let _serial = serial();
        let base = Files::default();
        for (rel, min_profiles) in [
            ("verge-rev", 2usize),
            ("flclash", 2),
            ("lite-bundle-v1.json", 1),
            ("generic/sample.yaml", 1),
            ("archives/bundle-in-zip.zip", 1),
        ] {
            let loaded =
                source::load(&fixture(rel)).unwrap_or_else(|e| panic!("load {rel} failed: {e}"));
            let bundle = loaded_to_bundle(&loaded, &base, true, true)
                .unwrap_or_else(|e| panic!("convert {rel} failed: {e}"));
            assert!(
                bundle.profiles.len() >= min_profiles,
                "{rel}: expected >= {min_profiles} profiles, got {}",
                bundle.profiles.len()
            );
            assert!(
                bundle.profiles.iter().filter(|p| p.active).count() <= 1,
                "{rel}: at most one active profile"
            );
            // Round-trip through native backup::from_slice validation.
            let encoded = serde_json::to_vec(&bundle).unwrap();
            let parsed = crate::backup::from_slice(&encoded).unwrap();
            assert_eq!(parsed.profiles.len(), bundle.profiles.len());
        }
    }

    #[test]
    fn sanitizes_preferences_and_preserves_machine_vault_on_native_restore() {
        let _serial = serial();
        let mut current = Files::default();
        current.prefs.vault = Some([42; 16]);
        current.prefs.startup_proxy = true;
        let loaded = source::load(&fixture("lite-bundle-v1.json")).unwrap();
        let bundle = loaded_to_bundle(&loaded, &current, true, true).unwrap();
        let (prefs, dns) = bundle.settings(current.prefs);
        assert_eq!(prefs.vault, Some([42; 16]));
        assert!(prefs.startup_proxy);
        assert!(dns.validate().is_ok());
    }

    #[test]
    fn rejects_traversal_and_corrupt_archives_before_bundle_creation() {
        let _serial = serial();
        for bad in [
            "archives/traversal.zip",
            "archives/bad-depth.zip",
            "archives/duplicate-entry.zip",
            "archives/truncated.zip",
            "corrupt-bundle.json",
        ] {
            assert!(
                source::load(&fixture(bad)).is_err(),
                "expected error for {bad}"
            );
        }
    }

    #[test]
    fn native_init_scan_and_webdav_config_persist_roundtrip() {
        let _serial = serial();
        let dir = tempfile::tempdir().unwrap();
        init(dir.path());
        let env = crate::features::common::RequestEnvelope::new("t-scan", None, 1);
        let reply = handle(FeatureCommand::new(
            "migration",
            "scan",
            env,
            json!({"path": fixture("verge-rev").to_string_lossy()}),
        ));
        assert!(reply.ok);
        let bundle = build_native_bundle(&Files::default(), true, true).unwrap();
        assert!(bundle.profiles.len() >= 2);
        let env2 = crate::features::common::RequestEnvelope::new("t-dav", None, 2);
        let save = handle(FeatureCommand::new(
            "migration",
            "webdav_save",
            env2,
            json!({
                "endpoint": "https://example.invalid/dav",
                "username": "alice",
                "password": "secret-pass",
                "remote": "clash-lite",
                "keep": 5
            }),
        ));
        assert!(save.ok);
        // Re-initializing reloads encrypted WebDAV config without exposing password.
        init(dir.path());
        let snap = snapshot();
        assert_eq!(snap["webdav"]["endpoint"], "https://example.invalid/dav");
        assert_eq!(snap["webdav"]["has_password"], true);
        assert!(snap["webdav"].get("password").is_none());
    }

    #[test]
    fn native_webdav_failed_save_keeps_state_and_forget_is_separate_from_remove() {
        let _serial = serial();
        let dir = tempfile::tempdir().unwrap();
        init(dir.path());
        let send = |seq: u64, action: &str, payload: Value| {
            handle(FeatureCommand::new(
                "migration",
                action,
                crate::features::common::RequestEnvelope::new("t-dav-flow", None, seq),
                payload,
            ))
        };
        // Validation failures neither persist credentials nor advance the saved
        // revision that clears the UI's password draft.
        let bad = send(
            1,
            "webdav_save",
            json!({
                "endpoint": "http://example.com/dav",
                "username": "alice",
                "password": "draft-secret",
                "remote": "clash-lite",
                "keep": 5
            }),
        );
        assert!(!bad.ok);
        let snap = snapshot();
        assert_eq!(snap["webdav_saved_rev"], 0);
        assert!(snap["webdav"].is_null());
        let shown = snap["error"].as_str().unwrap();
        assert!(!shown.starts_with("err.") && !shown.starts_with("diag."));

        let saved = send(
            2,
            "webdav_save",
            json!({
                "endpoint": "https://example.invalid/dav",
                "username": "alice",
                "password": "first-secret",
                "remote": "clash-lite",
                "keep": 5
            }),
        );
        assert!(saved.ok);
        let snap = snapshot();
        assert_eq!(snap["webdav_saved_rev"], 1);
        assert_eq!(snap["webdav"]["has_password"], true);
        assert_eq!(snap["webdav"]["username"], "alice");

        // Forgetting the password keeps the address, username and remote folder.
        assert!(send(3, "webdav_forget_password", json!({})).ok);
        let snap = snapshot();
        assert_eq!(snap["webdav_saved_rev"], 2);
        assert_eq!(snap["webdav"]["has_password"], false);
        assert_eq!(snap["webdav"]["endpoint"], "https://example.invalid/dav");
        assert_eq!(snap["webdav"]["username"], "alice");
        assert_eq!(snap["webdav"]["remote"], "clash-lite");
        assert!(snap["notice"].as_str().is_some_and(|s| !s.is_empty()));
        init(dir.path());
        assert_eq!(snapshot()["webdav"]["has_password"], false);

        // A blank password cannot be saved over an already-forgotten one.
        let blank = send(
            4,
            "webdav_save",
            json!({
                "endpoint": "https://example.invalid/dav",
                "username": "alice",
                "password": "",
                "remote": "clash-lite",
                "keep": 5
            }),
        );
        assert!(!blank.ok);
        assert_eq!(snapshot()["webdav_saved_rev"], 2);
        assert_eq!(snapshot()["webdav"]["has_password"], false);

        let replaced = send(
            5,
            "webdav_save",
            json!({
                "endpoint": "https://example.invalid/new",
                "username": "bob",
                "password": "second-secret",
                "remote": "backups",
                "keep": 7
            }),
        );
        assert!(replaced.ok);
        let snap = snapshot();
        assert_eq!(snap["webdav_saved_rev"], 3);
        assert_eq!(snap["webdav"]["has_password"], true);
        assert_eq!(snap["webdav"]["endpoint"], "https://example.invalid/new");

        // Removal must propagate a filesystem error and keep the live connection.
        let saved_path = dir.path().join("migration").join(WEBDAV_FILE);
        std::fs::remove_file(&saved_path).unwrap();
        std::fs::create_dir(&saved_path).unwrap();
        let failed_remove = send(6, "webdav_clear", json!({}));
        assert!(!failed_remove.ok);
        let snap = snapshot();
        assert_eq!(snap["webdav_saved_rev"], 3);
        assert_eq!(snap["webdav"]["endpoint"], "https://example.invalid/new");
        assert_eq!(snap["webdav"]["has_password"], true);
        assert!(!snap["error"].as_str().unwrap().starts_with("err."));

        std::fs::remove_dir(&saved_path).unwrap();
        assert!(send(7, "webdav_clear", json!({})).ok);
        let snap = snapshot();
        assert_eq!(snap["webdav_saved_rev"], 4);
        assert!(snap["webdav"].is_null());
        assert!(!saved_path.exists());
        init(dir.path());
        assert!(snapshot()["webdav"].is_null());
    }

    fn candidate(name: &str) -> Candidate {
        Candidate {
            stable: format!("synthetic-{name}"),
            origin: "synthetic".into(),
            name: name.into(),
            config: "mixed-port: 7890\nproxies: []\nrules: []\n".into(),
            active: true,
            ..Candidate::default()
        }
    }

    fn loaded_with(prefs: Option<Value>, dns: Option<Value>, candidates: Vec<Candidate>) -> Loaded {
        Loaded {
            candidates,
            prefs,
            dns,
            ..Loaded::default()
        }
    }

    #[test]
    fn invalid_or_empty_bundle_fails_explicitly_without_silent_defaults() {
        let base = Files::default();
        let err = |loaded: &Loaded, prefs: bool, dns: bool| {
            convert_loaded(loaded, &base, prefs, dns, &NativeSelection::default())
                .err()
                .unwrap()
        };
        assert_eq!(err(&Loaded::default(), true, true), "nothing_selected");
        assert_eq!(
            err(&loaded_with(Some(json!({})), None, Vec::new()), true, true),
            "nothing_selected"
        );
        assert_eq!(
            err(
                &loaded_with(Some(json!("not-an-object")), None, Vec::new()),
                true,
                true
            ),
            "prefs_invalid"
        );
        assert_eq!(
            err(
                &loaded_with(Some(json!({"dark": "not-a-bool"})), None, Vec::new()),
                true,
                true
            ),
            "prefs_invalid"
        );
        // Included malformed sections must block even when other sections are valid.
        assert_eq!(
            err(
                &loaded_with(Some(json!("not-an-object")), None, vec![candidate("One")]),
                true,
                false
            ),
            "prefs_invalid"
        );
        let invalid_dns = json!({"nameserver": ["not an address !"]});
        assert_eq!(
            err(
                &loaded_with(None, Some(invalid_dns.clone()), vec![candidate("One")]),
                false,
                true
            ),
            "dns_invalid"
        );
        assert_eq!(
            err(
                &loaded_with(None, Some(json!({"garbage": 1})), vec![candidate("One")]),
                false,
                true
            ),
            "dns_invalid"
        );
        let mut invalid_candidate = candidate("Broken");
        invalid_candidate.invalid = Some("synthetic invalid config".into());
        assert_eq!(
            err(
                &loaded_with(None, None, vec![invalid_candidate]),
                false,
                false
            ),
            "config_invalid"
        );
        // A section the user did not select must not block or be applied.
        let untouched = convert_loaded(
            &loaded_with(
                Some(json!("not-an-object")),
                Some(invalid_dns),
                vec![candidate("One")],
            ),
            &base,
            false,
            false,
            &NativeSelection::default(),
        )
        .unwrap();
        assert_eq!(untouched.bundle.profiles.len(), 1);
        let same_prefs = serde_json::to_value(base.prefs.chosen()).unwrap();
        let same_dns = serde_json::to_value(base.dns.clone()).unwrap();
        assert_eq!(
            err(
                &loaded_with(Some(same_prefs), Some(same_dns), Vec::new()),
                true,
                true
            ),
            "no_changes"
        );
    }

    #[test]
    fn native_preview_apply_restart_and_undo_require_fresh_explicit_actions() {
        let _serial = serial();
        let dir = tempfile::tempdir().unwrap();
        init(dir.path());
        let env = crate::features::common::RequestEnvelope::new("t-native-flow", None, 1);
        let scanned = handle(FeatureCommand::new(
            "migration",
            "scan",
            env,
            json!({"path": fixture("lite-bundle-v1.json").to_string_lossy()}),
        ));
        assert!(scanned.ok);
        let mut current = Files::default();
        current.prefs.dark = None;
        current.prefs.vault = Some([1; 16]);
        current.exe = PathBuf::from("/synthetic/clash-lite-core");

        // Applying without a preview token can never mutate or create a recovery point.
        assert_eq!(
            error_of(prepare_native_apply(&current, 0, true, true)),
            "preview_required"
        );
        assert!(snapshot()["undo"].is_null());
        let preview = preview_native(&current, true, true).unwrap();
        let token = preview["plan"]["token"].as_u64().unwrap();
        assert!(
            preview["plan"]["summary"]["profiles"]
                .as_u64()
                .is_some_and(|n| n >= 1)
        );
        assert_eq!(
            error_of(prepare_native_apply(&current, token + 99, true, true)),
            "preview_stale"
        );
        assert!(snapshot()["plan"].is_null());
        let preview = preview_native(&current, true, true).unwrap();
        let token = preview["plan"]["token"].as_u64().unwrap();
        assert_eq!(
            error_of(prepare_native_apply(&current, token, false, true)),
            "preview_stale"
        );
        let preview = preview_native(&current, true, true).unwrap();
        let token = preview["plan"]["token"].as_u64().unwrap();
        // A target change after preview invalidates the old token.
        let mut changed_before_apply = current.clone();
        changed_before_apply.prefs.dark = Some(true);
        assert_eq!(
            error_of(prepare_native_apply(
                &changed_before_apply,
                token,
                true,
                true
            )),
            "preview_stale"
        );
        let preview = preview_native(&current, true, true).unwrap();
        let token = preview["plan"]["token"].as_u64().unwrap();
        let bundle = prepare_native_apply(&current, token, true, true).unwrap();
        assert!(!bundle.profiles.is_empty());
        assert!(dir.path().join("migration").join(PENDING_FILE).is_file());
        assert_eq!(
            error_of(prepare_native_apply(&current, token, true, true)),
            "apply_in_progress"
        );

        // Simulate the service persisting the restored bundle, then commit.
        let mut after = current.clone();
        after.prefs.dark = Some(true);
        after.prefs.vault = Some([2; 16]);
        commit_native_apply(&after).unwrap();
        assert!(!dir.path().join("migration").join(PENDING_FILE).exists());
        assert!(dir.path().join("migration").join(UNDO_FILE).is_file());
        let committed = snapshot();
        assert_eq!(committed["undo"]["id"], token);
        assert_eq!(committed["undo"]["interrupted"], false);
        assert!(committed["source_path"].is_null());
        assert!(committed["plan"].is_null());

        // Restart preserves the undo point and undo still refuses a changed target.
        init(dir.path());
        let restarted = snapshot();
        assert_eq!(restarted["undo"]["id"], token);
        assert!(restarted["source_path"].is_null());
        assert_eq!(error_of(undo_native(&after, token + 1)), "stale_action");
        let mut edited = after.clone();
        edited.prefs.dark = Some(false);
        assert_eq!(error_of(undo_native(&edited, token)), "undo_stale");
        assert!(snapshot()["undo"].is_object());
        let restored = undo_native(&after, token).unwrap();
        assert_eq!(restored.prefs.dark, None);
        assert_eq!(restored.prefs.vault, Some([2; 16]));
        assert_eq!(restored.exe, current.exe);
        commit_undo().unwrap();
        assert!(snapshot()["undo"].is_null());
        assert!(!dir.path().join("migration").join(UNDO_FILE).exists());
        init(dir.path());
        assert!(snapshot()["undo"].is_null());
    }

    #[test]
    fn native_scan_failure_clears_stale_source_and_pending_promotion_survives_restart() {
        let _serial = serial();
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("migration");
        let base = Files::default();
        // Even with an older undo checkpoint, a promoted pending point is newer
        // and must replace it instead of being ignored.
        save_recovery(
            &root,
            UNDO_FILE,
            &UndoRecord {
                id: 1,
                created: 1,
                before: base.clone(),
                after_fingerprint: Some("old".into()),
                summary: json!({}),
            },
        )
        .unwrap();
        save_recovery(
            &root,
            PENDING_FILE,
            &PendingRecovery {
                id: 7,
                created: 7,
                before: base.clone(),
                summary: json!({"profiles": 1}),
            },
        )
        .unwrap();
        init(dir.path());
        let snap = snapshot();
        assert_eq!(snap["undo"]["id"], 7);
        assert_eq!(snap["undo"]["interrupted"], true);
        assert!(!root.join(PENDING_FILE).exists());
        // An interrupted point has no known after-state; it is explicitly undoable.
        let restored = undo_native(&base, 7).unwrap();
        assert_eq!(restored.prefs.dark, base.prefs.dark);
        commit_undo().unwrap();

        let env = crate::features::common::RequestEnvelope::new("t-scan-fail", None, 1);
        let scan = |path: String, env: crate::features::common::RequestEnvelope| {
            handle(FeatureCommand::new(
                "migration",
                "scan",
                env,
                json!({"path": path}),
            ))
        };
        assert!(
            scan(
                fixture("lite-bundle-v1.json").to_string_lossy().into(),
                env.clone()
            )
            .ok
        );
        preview_native(&base, true, true).unwrap();
        assert!(snapshot()["plan"].is_object());
        let env2 = crate::features::common::RequestEnvelope::new("t-scan-fail", None, 2);
        let failed = scan(
            fixture("missing-source.json").to_string_lossy().into(),
            env2,
        );
        assert!(!failed.ok);
        let snap = snapshot();
        assert!(snap["source_path"].is_null());
        assert_eq!(snap["valid_count"], 0);
        assert!(snap["plan"].is_null());
        assert_eq!(preview_native(&base, true, true).unwrap_err(), "no_source");
        assert_eq!(
            error_of(build_native_bundle(&base, true, true)),
            "no_source"
        );
        assert!(!scan(String::new(), env).ok);
        assert!(snapshot()["source_path"].is_null());
    }

    #[test]
    fn native_abort_removes_point_and_keeps_it_when_removal_fails() {
        let _serial = serial();
        let dir = tempfile::tempdir().unwrap();
        init(dir.path());
        let env = crate::features::common::RequestEnvelope::new("t-abort", None, 1);
        assert!(
            handle(FeatureCommand::new(
                "migration",
                "scan",
                env,
                json!({"path": fixture("lite-bundle-v1.json").to_string_lossy()}),
            ))
            .ok
        );
        let current = Files::default();
        let preview = preview_native(&current, true, true).unwrap();
        let token = preview["plan"]["token"].as_u64().unwrap();
        prepare_native_apply(&current, token, true, true).unwrap();
        let pending = dir.path().join("migration").join(PENDING_FILE);
        std::fs::remove_file(&pending).unwrap();
        std::fs::create_dir(&pending).unwrap();
        assert_eq!(abort_native_apply().unwrap_err(), "state_remove_failed");
        assert_eq!(
            error_of(prepare_native_apply(&current, token, true, true)),
            "apply_in_progress"
        );
        let shown = snapshot()["error"].as_str().unwrap().to_owned();
        assert!(!shown.starts_with("err.") && !shown.starts_with("diag."));
        std::fs::remove_dir(&pending).unwrap();
        abort_native_apply().unwrap();
        assert!(!pending.exists());
        // Aborting leaves the valid preview usable for an explicit retry.
        prepare_native_apply(&current, token, true, true).unwrap();
        abort_native_apply().unwrap();
    }

    #[test]
    fn native_stale_pending_from_committed_apply_never_replaces_newer_undo() {
        let _serial = serial();
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("migration");
        let current = Files::default();
        let mut stale_before = current.clone();
        stale_before.prefs.dark = Some(true);
        save_recovery(
            &root,
            UNDO_FILE,
            &UndoRecord {
                id: 1,
                created: 10,
                before: current.clone(),
                after_fingerprint: Some(files_fingerprint(&current)),
                summary: json!({}),
            },
        )
        .unwrap();
        // Simulates a crash after the undo record was saved but before the
        // matching pending file could be removed.
        save_recovery(
            &root,
            PENDING_FILE,
            &PendingRecovery {
                id: 1,
                created: 10,
                before: stale_before,
                summary: json!({"profiles": 9}),
            },
        )
        .unwrap();
        init(dir.path());
        let snap = snapshot();
        assert_eq!(snap["undo"]["id"], 1);
        assert_eq!(snap["undo"]["interrupted"], false);
        assert_eq!(snap["undo"]["summary"], json!({}));
        let restored = undo_native(&current, 1).unwrap();
        assert_eq!(restored.prefs.dark, None);
        commit_undo().unwrap();

        let env = crate::features::common::RequestEnvelope::new("t-token", None, 1);
        assert!(
            handle(FeatureCommand::new(
                "migration",
                "scan",
                env,
                json!({"path": fixture("lite-bundle-v1.json").to_string_lossy()}),
            ))
            .ok
        );
        // Token identities must not repeat after loading persisted checkpoints.
        let next = preview_native(&current, true, true).unwrap();
        assert_eq!(next["plan"]["token"], 2);
    }

    #[test]
    fn every_native_and_webdav_with_errors_and_notices_is_localized() {
        for raw in [
            include_str!("../../../locales/features/migration/zh-CN.json"),
            include_str!("../../../locales/features/migration/en.json"),
        ] {
            let catalog: Value = serde_json::from_str(raw).unwrap();
            let obj = catalog.as_object().unwrap();
            for (key, value) in obj {
                assert!(
                    value.as_str().is_some_and(|s| !s.trim().is_empty()),
                    "{key}"
                );
                if let Some(code) = key.strip_prefix("err.") {
                    let translated = obj
                        .get(&format!("diag.{code}"))
                        .or_else(|| obj.get(key))
                        .and_then(Value::as_str);
                    assert!(
                        translated.is_some_and(|s| !s.is_empty()),
                        "missing diag.{code}"
                    );
                }
            }
            for code in [
                "busy",
                "not_initialized",
                "no_source",
                "nothing_selected",
                "no_changes",
                "prefs_invalid",
                "dns_invalid",
                "preview_required",
                "preview_stale",
                "apply_in_progress",
                "no_pending_apply",
                "bundle_duplicate_name",
                "disk_full",
                "recovery_write_failed",
                "state_remove_failed",
                "state_write_failed",
                "undo_unavailable",
                "undo_stale",
                "stale_action",
                "webdav_not_configured",
                "webdav_password_required",
                "webdav_invalid_name",
                "flclash_unsupported",
                "multiple_active",
            ] {
                assert!(obj.contains_key(&format!("diag.{code}")), "diag.{code}");
            }
            for notice in [
                "plan_ready",
                "plan_cleared",
                "apply_done",
                "undo_done",
                "undo_discarded",
                "webdav_uploaded",
                "webdav_saved",
                "webdav_password_forgotten",
                "webdav_removed",
                "webdav_listed",
            ] {
                assert!(
                    obj.contains_key(&format!("notice.{notice}")),
                    "notice.{notice}"
                );
            }
        }
    }

    fn ui_request(seq: u64, action: &str, payload: Value) -> FeatureCommand {
        FeatureCommand::new(
            "migration",
            action,
            crate::features::common::RequestEnvelope::new(format!("t-ui-{seq}"), None, seq),
            payload,
        )
    }

    #[test]
    fn ui_native_requests_use_the_live_file_handle_and_undo_commits_after_restore() {
        let _serial = serial();
        let dir = tempfile::tempdir().unwrap();
        init(dir.path());
        let scan = handle(ui_request(
            1,
            "scan",
            json!({"path": fixture("flclash").to_string_lossy()}),
        ));
        assert!(scan.ok, "scan failed: {:?}", scan.diagnostics);
        assert_eq!(snapshot()["valid_count"], 2);

        // The plain handle has no Files: the UI's preview must be served by the
        // live-file entry instead of an internal function call.
        let no_ctx = handle(ui_request(
            2,
            "preview_native",
            json!({"include_prefs": true, "include_dns": true}),
        ));
        assert!(!no_ctx.ok);
        assert_eq!(no_ctx.diagnostics[0].code, "file_context_required");

        let mut current = Files::default();
        current.prefs.dark = None;
        current.prefs.vault = Some([1; 16]);
        current.exe = PathBuf::from("/synthetic/clash-lite-core");

        let preview = handle_with_files(
            ui_request(
                3,
                "preview_native",
                json!({"include_prefs": true, "include_dns": true}),
            ),
            &current,
        );
        assert!(preview.ok, "preview failed: {:?}", preview.diagnostics);
        assert_eq!(preview.envelope.request_id, "t-ui-3");
        assert_eq!(preview.data["plan"]["summary"]["profiles"], 2);
        let token = preview.data["plan"]["token"].as_u64().unwrap();
        assert_eq!(snapshot()["plan"]["token"], token);

        // Applying without the preview token, or with flags that differ from the
        // preview, is rejected and clears the plan so the UI must preview again.
        let no_token = handle_with_files(
            ui_request(
                4,
                "apply_native",
                json!({
                    "token": 0,
                    "confirm": true,
                    "include_prefs": true,
                    "include_dns": true
                }),
            ),
            &current,
        );
        assert!(!no_token.ok);
        assert_eq!(no_token.diagnostics[0].code, "preview_stale");
        assert!(snapshot()["plan"].is_null());
        assert!(snapshot()["undo"].is_null());

        let preview = handle_with_files(
            ui_request(
                5,
                "preview_native",
                json!({"include_prefs": true, "include_dns": true}),
            ),
            &current,
        );
        let token = preview.data["plan"]["token"].as_u64().unwrap();
        let mismatch = handle_with_files(
            ui_request(
                6,
                "apply_native",
                json!({
                    "token": token,
                    "confirm": true,
                    "include_prefs": false,
                    "include_dns": true
                }),
            ),
            &current,
        );
        assert!(!mismatch.ok);
        assert_eq!(mismatch.diagnostics[0].code, "preview_stale");

        let preview = handle_with_files(
            ui_request(
                7,
                "preview_native",
                json!({"include_prefs": true, "include_dns": true}),
            ),
            &current,
        );
        let token = preview.data["plan"]["token"].as_u64().unwrap();
        let apply = handle_with_files(
            ui_request(
                8,
                "apply_native",
                json!({
                    "token": token,
                    "confirm": true,
                    "include_prefs": true,
                    "include_dns": true
                }),
            ),
            &current,
        );
        assert!(apply.ok, "apply failed: {:?}", apply.diagnostics);
        assert!(dir.path().join("migration").join(PENDING_FILE).is_file());

        // The service restores the bundle, persists the resulting Files, then
        // commits. The recovery point survives a restart.
        let mut after = current.clone();
        after.prefs.dark = Some(true);
        after.prefs.vault = Some([2; 16]);
        commit_native_apply(&after).unwrap();
        init(dir.path());
        assert_eq!(snapshot()["undo"]["id"], token);

        let wrong = handle_with_files(
            ui_request(9, "undo_native", json!({"id": token + 1})),
            &after,
        );
        assert!(!wrong.ok);
        assert_eq!(wrong.diagnostics[0].code, "stale_action");
        assert!(snapshot()["undo"].is_object());

        // The exact undo snapshot is what the service persists; the reply only
        // mirrors the view. Committing clears the recovery point.
        let undo = ui_request(10, "undo_native", json!({"id": token}));
        let restored = undo_command(&after, &undo).unwrap();
        assert_eq!(restored.prefs.dark, None);
        assert_eq!(restored.prefs.vault, Some([2; 16]));
        assert_eq!(restored.exe, current.exe);
        let undo_reply =
            handle_with_files(ui_request(11, "undo_native", json!({"id": token})), &after);
        assert!(undo_reply.ok, "undo failed: {:?}", undo_reply.diagnostics);
        commit_undo().unwrap();
        assert!(snapshot()["undo"].is_null());
        init(dir.path());
        assert!(snapshot()["undo"].is_null());
    }

    #[test]
    fn multiple_enabled_source_profiles_are_refused_before_preview() {
        let _serial = serial();
        let dir = tempfile::tempdir().unwrap();
        init(dir.path());
        let mut bundle: Value =
            serde_json::from_slice(&std::fs::read(fixture("lite-bundle-v1.json")).unwrap())
                .unwrap();
        bundle["profiles"][0]["active"] = json!(true);
        bundle["profiles"][1]["active"] = json!(true);
        let src = dir.path().join("two-active.json");
        std::fs::write(&src, serde_json::to_vec(&bundle).unwrap()).unwrap();
        let scan = handle(ui_request(
            1,
            "scan",
            json!({"path": src.to_string_lossy()}),
        ));
        assert!(scan.ok, "scan failed: {:?}", scan.diagnostics);
        assert_eq!(snapshot()["valid_count"], 2);
        let preview = handle_with_files(
            ui_request(
                2,
                "preview_native",
                json!({"include_prefs": true, "include_dns": true}),
            ),
            &Files::default(),
        );
        assert!(!preview.ok);
        assert_eq!(preview.diagnostics[0].code, "multiple_active");
        let snap = snapshot();
        assert!(snap["plan"].is_null());
        let err = snap["error"].as_str().unwrap();
        assert_eq!(err, diag_text("multiple_active"));
        assert_ne!(err, "diag.multiple_active");
    }

    #[test]
    fn multiple_active_source_can_be_resolved_by_choosing_active_or_skipping() {
        let _serial = serial();
        let dir = tempfile::tempdir().unwrap();
        init(dir.path());
        let mut bundle: Value =
            serde_json::from_slice(&std::fs::read(fixture("lite-bundle-v1.json")).unwrap())
                .unwrap();
        bundle["profiles"][0]["active"] = json!(true);
        bundle["profiles"][1]["active"] = json!(true);
        let src = dir.path().join("two-active.json");
        std::fs::write(&src, serde_json::to_vec(&bundle).unwrap()).unwrap();
        let scan = handle(ui_request(
            1,
            "scan",
            json!({"path": src.to_string_lossy()}),
        ));
        assert!(scan.ok, "scan failed: {:?}", scan.diagnostics);
        let profiles = snapshot()["profiles"].as_array().unwrap().clone();
        assert_eq!(profiles.len(), 2);
        let first_stable = profiles[0]["stable"].as_str().unwrap().to_owned();
        let second_stable = profiles[1]["stable"].as_str().unwrap().to_owned();

        // Explicit choice of active candidate resolves the conflict.
        let preview = handle_with_files(
            ui_request(
                2,
                "preview_native",
                json!({
                    "include_prefs": true,
                    "include_dns": true,
                    "selected_candidates": [first_stable.clone(), second_stable.clone()],
                    "active_candidate": second_stable.clone(),
                }),
            ),
            &Files::default(),
        );
        assert!(
            preview.ok,
            "resolved preview failed: {:?}",
            preview.diagnostics
        );
        let token = snapshot()["plan"]["token"].as_u64().unwrap();
        let restored = apply_command(
            &Files::default(),
            &ui_request(
                3,
                "apply_native",
                json!({
                    "token": token,
                    "confirm": true,
                    "include_prefs": true,
                    "include_dns": true,
                    "selected_candidates": [first_stable.clone(), second_stable.clone()],
                    "active_candidate": second_stable.clone(),
                }),
            ),
        )
        .expect("resolved apply succeeds");
        assert_eq!(restored.profiles.len(), 2);
        assert_eq!(restored.profiles.iter().filter(|p| p.active).count(), 1);
        assert!(restored.profiles[1].active);
        abort_native_apply().unwrap();

        // Skipping one candidate leaves only the chosen profile.
        let preview_skip = handle_with_files(
            ui_request(
                4,
                "preview_native",
                json!({
                    "include_prefs": false,
                    "include_dns": false,
                    "selected_candidates": [first_stable.clone()],
                }),
            ),
            &Files::default(),
        );
        assert!(
            preview_skip.ok,
            "skip preview failed: {:?}",
            preview_skip.diagnostics
        );
        assert_eq!(snapshot()["plan"]["summary"]["profiles"], 1);
        assert_eq!(snapshot()["plan"]["summary"]["skipped_by_user"], 1);
    }

    #[test]
    fn newer_flclash_sqlite_source_imports_profiles_metadata_and_prefs() {
        use super::super::sqlite::{SqlValue, test_builder::build_db};

        let _serial = serial();
        let dir = tempfile::tempdir().unwrap();
        init(dir.path());
        let src = dir.path().join("flclash-sqlite-real");
        std::fs::create_dir_all(src.join("profiles")).unwrap();
        std::fs::create_dir_all(src.join("scripts")).unwrap();
        std::fs::write(
            src.join("config.json"),
            br#"{"version":1,"currentProfileId":20,"theme":"dark"}"#,
        )
        .unwrap();
        let db = build_db(&[
            (
                "profiles",
                r#"CREATE TABLE "profiles" ("id" INTEGER NOT NULL, "type" TEXT NOT NULL, "label" TEXT NOT NULL, "url" TEXT NOT NULL, "auto_update_duration_millis" INTEGER NOT NULL, "auto_update" INTEGER NOT NULL, "order" INTEGER NULL, PRIMARY KEY ("id"))"#,
                vec![
                    (
                        10,
                        vec![
                            SqlValue::Null,
                            SqlValue::Text("url".into()),
                            SqlValue::Text("Backup Sub".into()),
                            SqlValue::Text("https://example.test/sub.yaml".into()),
                            SqlValue::Int(3_600_000),
                            SqlValue::Int(1),
                            SqlValue::Int(2),
                        ],
                    ),
                    (
                        20,
                        vec![
                            SqlValue::Null,
                            SqlValue::Text("file".into()),
                            SqlValue::Text("Primary Local".into()),
                            SqlValue::Text("".into()),
                            SqlValue::Int(1_800_000),
                            SqlValue::Int(0),
                            SqlValue::Int(1),
                        ],
                    ),
                ],
            ),
            (
                "scripts",
                r#"CREATE TABLE "scripts" ("id" INTEGER NOT NULL, "label" TEXT NOT NULL, "url" TEXT NULL, "order" INTEGER NULL, PRIMARY KEY ("id"))"#,
                vec![(
                    7,
                    vec![
                        SqlValue::Null,
                        SqlValue::Text("Custom JS".into()),
                        SqlValue::Null,
                        SqlValue::Int(0),
                    ],
                )],
            ),
        ]);
        std::fs::write(src.join("database.sqlite"), &db).unwrap();
        std::fs::write(
            src.join("profiles").join("10.yaml"),
            b"proxies: []\nrules:\n  - MATCH,DIRECT\n",
        )
        .unwrap();
        std::fs::write(
            src.join("profiles").join("20.yaml"),
            b"proxies: []\nrules:\n  - MATCH,REJECT\n",
        )
        .unwrap();
        std::fs::write(
            src.join("scripts").join("7.js"),
            b"function main(c) { return c; }\n",
        )
        .unwrap();

        let loaded = source::load(&src).expect("valid FlClash sqlite loads");
        assert_eq!(loaded.head.format, "flclash");
        assert_eq!(loaded.head.version, "database.sqlite/v1");
        assert_eq!(loaded.candidates.len(), 2);
        // Ordered by `order` ASC (1 before 2).
        assert_eq!(loaded.candidates[0].name, "Primary Local");
        assert!(loaded.candidates[0].active);
        assert_eq!(loaded.candidates[0].interval, None);
        assert_eq!(loaded.candidates[1].name, "Backup Sub");
        assert!(!loaded.candidates[1].active);
        assert_eq!(
            loaded.candidates[1].link.as_deref(),
            Some("https://example.test/sub.yaml")
        );
        assert_eq!(loaded.candidates[1].interval, Some(60));
        assert_eq!(loaded.enhancements.len(), 1);
        assert_eq!(loaded.enhancements[0].name, "Custom JS");

        let scan = handle(ui_request(
            1,
            "scan",
            json!({"path": src.to_string_lossy()}),
        ));
        assert!(scan.ok, "scan failed: {:?}", scan.diagnostics);
        assert_eq!(snapshot()["valid_count"], 2);
        let preview = handle_with_files(
            ui_request(
                2,
                "preview_native",
                json!({"include_prefs": true, "include_dns": true}),
            ),
            &Files::default(),
        );
        assert!(preview.ok, "preview failed: {:?}", preview.diagnostics);
        assert_eq!(snapshot()["plan"]["summary"]["profiles"], 2);
        assert_eq!(snapshot()["plan"]["summary"]["active_profiles"], 1);
    }

    #[test]
    fn corrupted_flclash_sqlite_source_is_refused_with_a_localized_error() {
        let _serial = serial();
        let dir = tempfile::tempdir().unwrap();
        init(dir.path());
        let src = dir.path().join("flclash-sqlite");
        std::fs::create_dir_all(src.join("profiles")).unwrap();
        std::fs::write(src.join("config.json"), b"{\"theme\":\"dark\"}").unwrap();
        std::fs::write(src.join("database.sqlite"), b"SQLite format 3\0synthetic").unwrap();
        std::fs::write(
            src.join("profiles").join("42.yaml"),
            b"proxies: []\nrules:\n  - MATCH,DIRECT\n",
        )
        .unwrap();
        assert_eq!(source::load(&src).err().unwrap(), "flclash_db_invalid");
        let scan = handle(ui_request(
            1,
            "scan",
            json!({"path": src.to_string_lossy()}),
        ));
        assert!(!scan.ok);
        assert_eq!(scan.diagnostics[0].code, "flclash_db_invalid");
        let snap = snapshot();
        let err = snap["error"].as_str().unwrap();
        assert_eq!(err, diag_text("flclash_db_invalid"));
        assert_ne!(err, "diag.flclash_db_invalid");
        assert!(err.contains("FlClash"), "error should name FlClash: {err}");
        assert!(snap["source"].is_null());
    }
}
