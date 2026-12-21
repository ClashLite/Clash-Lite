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
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use super::model::{MAX_BUNDLE_BYTES, MAX_WEBDAV_KEEP, atomic_write_json, now_secs, sanitize_name};
use super::source::{self, Loaded};
use super::{WebDavConfig, WebDavVersion, crypto, locale::tr, webdav};

const WEBDAV_FILE: &str = "migration-webdav.json";
const WEBDAV_KEY_FILE: &str = "migration-webdav.key";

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

struct NativeStore {
    root: PathBuf,
    revision: u64,
    source_path: Option<String>,
    loaded: Option<Loaded>,
    webdav: Option<WebDavConfig>,
    webdav_versions: Vec<WebDavVersion>,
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

#[cfg_attr(feature = "experimental-workbenches", allow(dead_code))]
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
        None => {
            let _ = std::fs::remove_file(path);
            Ok(())
        }
    }
}

#[cfg_attr(feature = "experimental-workbenches", allow(dead_code))]
pub(crate) fn init(dir: &Path) {
    let root = dir.join("migration");
    let webdav = load_webdav(&root);
    let mut guard = NATIVE.lock().unwrap_or_else(|e| e.into_inner());
    *guard = Some(NativeStore {
        root,
        revision: 1,
        source_path: None,
        loaded: None,
        webdav,
        webdav_versions: Vec::new(),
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
        "notice": s.notice,
        "error": s.error,
    })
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

/// Converts a scanned external source directly into Clash Lite's native `backup::Bundle`.
pub(crate) fn loaded_to_bundle(
    loaded: &Loaded,
    current: &Files,
    include_prefs: bool,
    include_dns: bool,
) -> Result<Bundle, String> {
    let mut profiles = Vec::new();
    let mut active_claimed = false;
    for c in &loaded.candidates {
        if c.invalid.is_some() || c.config.trim().is_empty() {
            continue;
        }
        let Some(name) = sanitize_name(&c.name) else {
            continue;
        };
        let active = c.active && !active_claimed;
        if active {
            active_claimed = true;
        }
        profiles.push(Exported {
            name,
            link: c.link.clone(),
            interval: c.interval,
            via: crate::subscriptions::FetchVia::Auto,
            routes: Default::default(),
            choices: Default::default(),
            active,
            config: c.config.clone(),
        });
    }
    let prefs = if include_prefs {
        loaded
            .prefs
            .as_ref()
            .map(filter_prefs)
            .filter(|m| !m.is_empty())
            .and_then(|m| from_json_value::<Preferences>(&Value::Object(m)).ok())
            .unwrap_or_else(|| current.prefs.chosen())
    } else {
        current.prefs.chosen()
    };
    let dns = if include_dns {
        loaded
            .dns
            .as_ref()
            .and_then(|d| from_json_value::<crate::dns::Settings>(d).ok())
            .filter(|d| d.validate().is_ok())
            .unwrap_or_else(|| current.dns.clone())
    } else {
        current.dns.clone()
    };
    if profiles.is_empty() && !include_prefs && !include_dns {
        return Err("nothing_selected".into());
    }
    Ok(Bundle::from_parts(prefs, dns, profiles))
}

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
            set_feedback(None, Some(tr(&format!("diag.{code}"))));
            return;
        }
    };
    {
        let mut guard = NATIVE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(s) = guard.as_mut() {
            if s.busy {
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
                set_feedback(None, Some(tr("diag.bundle_too_large")));
                return;
            }
            Err(_) => {
                set_feedback(None, Some(tr("diag.bundle_invalid")));
                return;
            }
        };
        let now = now_secs();
        let sha = sha256_hex(&bytes);
        let name = format!("clash-lite-{now}-{}.json", &sha[..16]);
        if let Err(code) = client.upload(&name, &bytes) {
            set_feedback(None, Some(tr(&format!("diag.{code}"))));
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
    let (client, _) = webdav_client_from_store()?;
    let bytes = client.download(name)?;
    crate::backup::from_slice(&bytes).map_err(|e| e.to_owned())
}

#[cfg_attr(any(test, feature = "experimental-workbenches"), allow(dead_code))]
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
        FeatureReply::error(e, "migration", code, &tr(&format!("diag.{code}")))
    };

    match command.action.as_str() {
        "status" => ok(snapshot()),
        "scan" => {
            let path = command
                .payload
                .get("path")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_owned();
            if path.is_empty() {
                return err("source_missing");
            }
            match source::load(Path::new(&path)) {
                Ok(loaded) => {
                    let mut guard = NATIVE.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(s) = guard.as_mut() {
                        s.source_path = Some(path);
                        s.loaded = Some(loaded);
                        s.notice = None;
                        s.error = None;
                        s.revision = s.revision.saturating_add(1);
                    }
                    drop(guard);
                    ok(snapshot())
                }
                Err(code) => {
                    set_feedback(None, Some(tr(&format!("diag.{code}"))));
                    err(&code)
                }
            }
        }
        "clear" => {
            let mut guard = NATIVE.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(s) = guard.as_mut() {
                s.source_path = None;
                s.loaded = None;
                s.notice = None;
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
                set_feedback(None, Some(tr(&format!("diag.{code}"))));
                return err(&code);
            }
            let remote = match webdav::normalize_remote(&remote) {
                Ok(r) => r,
                Err(code) => {
                    set_feedback(None, Some(tr(&format!("diag.{code}"))));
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
                            s.error = Some(tr("diag.webdav_password_unavailable"));
                            return err("webdav_password_unavailable");
                        }
                    }
                }
                _ => s.webdav.as_ref().and_then(|c| c.password.clone()),
            };
            let cfg = WebDavConfig {
                endpoint,
                username,
                password: sealed,
                remote,
                keep,
            };
            if let Err(code) = save_webdav(&s.root, &Some(cfg.clone())) {
                s.error = Some(tr(&format!("diag.{code}")));
                return err(&code);
            }
            s.webdav = Some(cfg);
            s.notice = Some(tr("notice.webdav_saved"));
            s.error = None;
            s.revision = s.revision.saturating_add(1);
            drop(guard);
            ok(snapshot())
        }
        "webdav_clear" => {
            let mut guard = NATIVE.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(s) = guard.as_mut() {
                let _ = save_webdav(&s.root, &None);
                s.webdav = None;
                s.webdav_versions.clear();
                s.notice = Some(tr("notice.webdav_cleared"));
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
                    set_feedback(None, Some(tr(&format!("diag.{code}"))));
                    return err(&code);
                }
            };
            {
                let mut guard = NATIVE.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(s) = guard.as_mut() {
                    if s.busy {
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
                        Err(code) => set_feedback(None, Some(tr(&format!("diag.{code}")))),
                    }
                } else {
                    match client.test() {
                        Ok(_) => set_feedback(Some(tr("notice.webdav_ok")), None),
                        Err(code) => set_feedback(None, Some(tr(&format!("diag.{code}")))),
                    }
                }
            });
            ok(snapshot())
        }
        _ => err("unknown_action"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(rel: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/migration")
            .join(rel)
    }

    #[test]
    fn converts_verge_rev_flclash_lite_bundle_and_zip_directly_to_native_bundle() {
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
}
