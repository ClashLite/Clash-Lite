//! DNS/TUN advanced settings. The backend owns validation, persistence and
//! the host adapter; the UI only reads its snapshot and sends intent messages.
mod actions;
mod mobile;
pub use mobile::AdvancedDns;
mod model;
mod plan;
#[cfg(test)]
mod resolution;
#[cfg(test)]
mod runtime;
mod state;
#[cfg(test)]
mod tests;
mod validate;

#[cfg(test)]
use super::common::RequestEnvelope;
use super::common::{FeatureCommand, FeatureReply};
use state::Backend;
use std::sync::{Mutex, OnceLock};

static BACKEND: OnceLock<Mutex<Option<Backend>>> = OnceLock::new();

fn backend() -> &'static Mutex<Option<Backend>> {
    BACKEND.get_or_init(|| Mutex::new(None))
}

/// Called once at service startup. Re-initialising replaces the backend so
/// tests and profile switches never share in-memory state.
pub(crate) fn init(dir: &std::path::Path) {
    let loaded = Backend::load(dir);
    *backend().lock().unwrap_or_else(|e| e.into_inner()) = Some(loaded);
}

/// Runs on the service thread. Every mutation is persisted before this
/// returns; the in-memory state is rolled back when the write fails.
pub(crate) fn handle(command: FeatureCommand) -> FeatureReply {
    let mut guard = backend().lock().unwrap_or_else(|e| e.into_inner());
    let Some(backend) = guard.as_mut() else {
        return FeatureReply::error(
            command.envelope,
            "network",
            "not_initialized",
            "Network settings are not initialised.",
        );
    };
    backend.dispatch(command)
}

/// Test-only seam for the host adapter contract. It is compiled out of the
/// service binary: JSON evidence is not an unforgeable capability, and there
/// is no wired production caller yet. Production messages therefore cannot
/// authorize or adopt a preview.
#[cfg(test)]
pub(crate) fn host_authorize_apply(
    profile_id: &str,
    preview_digest: &str,
    finalize_data: &serde_json::Value,
) -> FeatureReply {
    let mut guard = backend().lock().unwrap_or_else(|e| e.into_inner());
    let Some(backend) = guard.as_mut() else {
        return FeatureReply::error(
            RequestEnvelope::new("host-network-not-initialized", None, 0),
            "network",
            "not_initialized",
            "Network settings are not initialised.",
        );
    };
    backend.host_authorize(profile_id, preview_digest, finalize_data)
}

/// Test-only seam for validation of finalize/confirm evidence. The real host
/// must receive those replies itself and call an unforgeable capability;
/// these JSON-taking functions are never present in a production build.
#[cfg(test)]
pub(crate) fn host_adopt_final(
    profile_id: &str,
    preview_digest: &str,
    finalize_data: &serde_json::Value,
    confirm_data: &serde_json::Value,
) -> FeatureReply {
    let mut guard = backend().lock().unwrap_or_else(|e| e.into_inner());
    let Some(backend) = guard.as_mut() else {
        return FeatureReply::error(
            RequestEnvelope::new("host-network-not-initialized", None, 0),
            "network",
            "not_initialized",
            "Network settings are not initialised.",
        );
    };
    backend.host_adopt(profile_id, preview_digest, finalize_data, confirm_data)
}

/// Pure read. With no backend yet it returns a navigable empty description
/// so the workbench can render before the first context request.
pub fn snapshot() -> serde_json::Value {
    #[cfg(any(target_os = "macos", windows, target_os = "linux"))]
    if let Some(snapshot) = super::remote_snapshot("network") {
        return snapshot;
    }
    match backend().lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        Some(backend) => backend.snapshot_json(),
        None => state::uninitialized_snapshot(),
    }
}

#[cfg(test)]
pub(super) fn with_backend<R>(f: impl FnOnce() -> R) -> R {
    static LOCK: Mutex<()> = Mutex::new(());
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    f()
}

/// Rebuild from typed settings only. Never trust preview trees, simulated
/// authorization, listener fields or takeover flags supplied by an editor.
pub(crate) fn native_tree(settings: &serde_json::Value) -> Option<serde_json::Value> {
    let mut caps = model::Capabilities::probe_os();
    caps.fake_ip = crate::dns::FAKE_IP_SUPPORTED;
    if !validate::is_valid(&validate::validate(settings, &caps)) {
        return None;
    }
    let (plan, _) = plan::plan_candidate(&plan::blank_candidate("native"), settings).ok()?;
    Some(plan["tree"].clone())
}

pub(crate) fn native_settings(cmd: &FeatureCommand) -> Option<crate::dns::Settings> {
    let guard = backend().lock().ok()?;
    let backend = guard.as_ref()?;
    let profile = backend.active();
    let preview = profile.preview.as_ref()?;
    let concrete = state::concretize(profile, &profile.draft);
    if cmd.envelope.cancelled
        || cmd.envelope.profile_id.as_ref() != Some(&backend.state.active)
        || cmd.envelope.base_revision != profile.revision
        || preview.base_revision != profile.revision
        || preview.candidate_revision != profile.candidate_revision()
        || preview.expires_ms <= backend.now_ms()
        || preview.settings_digest != model::digest(&concrete)
        || cmd.payload["digest"].as_str() != Some(preview.digest.as_str())
        || profile.draft != profile.saved_or_default(&backend.caps())
    {
        return None;
    }
    let (_, plan_digest) = plan::plan_candidate(&profile.candidate, &concrete).ok()?;
    if plan_digest != preview.plan_digest {
        return None;
    }
    // Unchanged baseline must round-trip exactly, including a custom DNS
    // document without any advanced TUN fields.
    let unchanged = (profile.saved.is_none() && profile.host_baseline.is_none())
        || (profile.saved.is_some() && profile.saved == profile.host_baseline);
    if unchanged
        && let Some(raw) = profile.host_settings.as_ref()
        && let Ok(settings) = clashlite_common::from_json_value(raw)
    {
        return Some(settings);
    }
    crate::dns::Settings::from_advanced(concrete)
}

/// Integration hook: pass the currently saved `Files.dns` after startup, after
/// every saved DNS update, and when switching profiles. The module keeps the
/// doc as its baseline; no file or network write happens here.
pub(crate) fn sync_host_dns(settings: &crate::dns::Settings) {
    let Ok(raw) = serde_json::to_value(settings) else {
        return;
    };
    if let Ok(mut guard) = backend().lock()
        && let Some(backend) = guard.as_mut()
    {
        backend.sync_host_baseline(raw, settings);
    }
}

#[allow(
    unused_imports,
    reason = "consumed by the ui module, unused in headless builds"
)]
pub use model::digest as model_digest;
