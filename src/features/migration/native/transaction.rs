//! Preview / prepare / commit / abort / undo transaction pipeline.
use crate::backup::Bundle;
use crate::core::Files;
use crate::features::common::FeatureCommand;
use serde_json::Value;

use super::super::locale::tr;
use super::super::model::now_secs;
use super::convert::convert_loaded;
use super::{
    NATIVE, NativePlan, NativeSelection, NativeStore, PENDING_FILE, PendingRecovery, UNDO_FILE,
    UndoRecord, diag_text, files_fingerprint, pending_path, remove_recovery, sanitize_before,
    save_recovery, snapshot, undo_path,
};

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
        None,
    )
}

pub(super) fn preview_native_with_selection(
    current: &Files,
    include_prefs: bool,
    include_dns: bool,
    selection: NativeSelection,
    expected: Option<u64>,
) -> Result<Value, String> {
    let mut guard = NATIVE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(s) = guard.as_mut() else {
        return Err("not_initialized".into());
    };
    if expected.is_some_and(|r| r != s.revision || s.busy || s.pending.is_some()) {
        return Err("preview_stale".into());
    }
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

pub(super) fn native_include_flags(payload: &Value) -> (bool, bool) {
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

pub(super) fn native_selection(payload: &Value) -> NativeSelection {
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
