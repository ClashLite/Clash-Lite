//! WebDAV synchronization actions.
use crate::backup::Bundle;
use crate::core::Files;
use crate::features::common::sha256_hex;

use super::super::locale::tr;
use super::super::model::{MAX_BUNDLE_BYTES, MAX_WEBDAV_KEEP, now_secs};
use super::super::{WebDavVersion, webdav};
use super::{NATIVE, diag_text, key_path, set_feedback};

pub(super) fn webdav_client_from_store() -> Result<(webdav::Client, u32), String> {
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

/// Capture a validated immutable remote selection. Network IO happens off
/// the service loop. The caller still has to preview and confirm this bundle.
pub fn mobile_download(
    revision: u64,
    name: String,
) -> Result<impl FnOnce() -> Result<Bundle, String> + Send + 'static, String> {
    let guard = NATIVE.lock().unwrap_or_else(|e| e.into_inner());
    let state = guard.as_ref().ok_or_else(|| diag_text("not_initialized"))?;
    if state.busy || state.revision != revision {
        return Err(diag_text("busy"));
    }
    let selected = state
        .webdav_versions
        .iter()
        .find(|v| v.name == name)
        .ok_or_else(|| diag_text("webdav_invalid_name"))?;
    let limit = crate::backup::mobile::LIMIT as u64;
    if selected.bytes > limit {
        return Err(diag_text("bundle_too_large"));
    }
    let config = state
        .webdav
        .as_ref()
        .ok_or_else(|| diag_text("webdav_not_configured"))?;
    let client = webdav::Client::from_config(config, &key_path(&state.root))
        .map_err(|code| diag_text(&code))?;
    Ok(move || {
        let data = client
            .download_bounded(&name, limit)
            .map_err(|code| diag_text(&code))?;
        crate::backup::mobile::preview_bytes(&data).map_err(str::to_owned)
    })
}

pub(crate) fn spawn_webdav_upload(files: Files, include_links: bool, mobile_revision: Option<u64>) {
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
            if s.busy || mobile_revision.is_some_and(|r| r != s.revision) {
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
        let encoded = if mobile_revision.is_some() {
            crate::backup::mobile::remote_bytes(&files, include_links).map_err(str::to_owned)
        } else {
            let (bundle, _skipped) = Bundle::new(&files, include_links);
            match serde_json::to_vec(&bundle) {
                Ok(b) if (b.len() as u64) <= MAX_BUNDLE_BYTES => Ok(b),
                Ok(_) => Err(diag_text("bundle_too_large")),
                Err(_) => Err(diag_text("bundle_invalid")),
            }
        };
        let bytes = match encoded {
            Ok(bytes) => bytes,
            Err(issue) => {
                set_feedback(None, Some(issue));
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
