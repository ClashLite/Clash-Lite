//! Bounded source loading and format adapters (Lite bundle v1, Verge Rev profiles,
//! FlClash profiles, generic YAML, directory and ZIP inputs).
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::path::Path;

use super::model::*;
use super::zip::read_zip;

#[derive(Clone, Serialize, Deserialize, Debug, Default)]
pub struct Candidate {
    pub stable: String,
    pub origin: String,
    pub name: String,
    pub config: String,
    pub link: Option<String>,
    pub interval: Option<u32>,
    pub interval_changed: bool,
    pub active: bool,
    pub source_ref: String,
    #[serde(default)]
    pub invalid: Option<String>,
    #[serde(default)]
    pub notes: Vec<String>,
    #[serde(default)]
    pub converted: bool,
    #[serde(default)]
    pub input_kind: String,
}

#[derive(Clone, Serialize, Deserialize, Debug, Default)]
pub struct Enhancement {
    pub stable: String,
    pub name: String,
    pub kind: String,
    pub source_ref: String,
    pub size: u64,
}

#[derive(Clone, Serialize, Deserialize, Debug, Default)]
pub struct SourceHead {
    pub format: String,
    pub version: String,
    pub label: String,
    pub files: usize,
    pub fingerprint: String,
    #[serde(default)]
    pub paths: Vec<String>,
    #[serde(default)]
    pub notes: Vec<String>,
    #[serde(default)]
    pub has_prefs: bool,
    #[serde(default)]
    pub has_dns: bool,
    #[serde(default)]
    pub tun_detected: bool,
    #[serde(default)]
    pub bundle_created: Option<u64>,
}

#[derive(Clone, Debug, Default)]
pub struct Loaded {
    pub head: SourceHead,
    pub candidates: Vec<Candidate>,
    pub prefs: Option<Value>,
    pub dns: Option<Value>,
    pub enhancements: Vec<Enhancement>,
}

struct Blob {
    rel: String,
    bytes: Vec<u8>,
}

#[cfg(windows)]
fn is_reparse(meta: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    meta.file_attributes() & 0x400 != 0
}
#[cfg(not(windows))]
fn is_reparse(_meta: &std::fs::Metadata) -> bool {
    false
}

fn is_link_or_reparse(meta: &std::fs::Metadata) -> bool {
    meta.file_type().is_symlink() || is_reparse(meta)
}

fn walk(
    root: &Path,
    dir: &Path,
    depth: usize,
    out: &mut Vec<Blob>,
    total: &mut u64,
    count: &mut usize,
) -> Result<(), String> {
    let rd = std::fs::read_dir(dir).map_err(|_| "source_read_failed")?;
    let mut entries = Vec::new();
    for e in rd {
        entries.push(e.map_err(|_| "source_read_failed")?);
    }
    entries.sort_unstable_by_key(|e| e.file_name());
    for e in entries {
        let p = e.path();
        let meta = std::fs::symlink_metadata(&p).map_err(|_| "source_read_failed")?;
        let ft = meta.file_type();
        // Junctions and other reparse points are not `is_symlink` on Windows, so check the
        // attribute bit explicitly before deciding whether this entry is a directory or file.
        if ft.is_symlink() || is_reparse(&meta) {
            return Err("source_symlink".into());
        }
        if ft.is_dir() {
            if depth + 1 > MAX_SOURCE_DEPTH {
                return Err("source_too_deep".into());
            }
            walk(root, &p, depth + 1, out, total, count)?;
        } else if ft.is_file() {
            *count += 1;
            if *count > MAX_SOURCE_FILES {
                return Err("source_too_many_files".into());
            }
            if meta.len() > MAX_SOURCE_FILE {
                return Err("source_too_large".into());
            }
            *total += meta.len();
            if *total > MAX_SOURCE_TOTAL {
                return Err("source_too_large".into());
            }
            let bytes = std::fs::read(&p).map_err(|_| "source_read_failed")?;
            if bytes.len() as u64 > MAX_SOURCE_FILE {
                return Err("source_too_large".into());
            }
            let rel = p
                .strip_prefix(root)
                .map_err(|_| "source_read_failed")?
                .to_string_lossy()
                .replace('\\', "/");
            out.push(Blob { rel, bytes });
        } else {
            return Err("source_not_file".into());
        }
    }
    Ok(())
}

fn read_blobs(path: &Path, display_name: Option<&str>) -> Result<(Vec<Blob>, String), String> {
    let meta = std::fs::symlink_metadata(path).map_err(|_| "source_read_failed")?;
    if is_link_or_reparse(&meta) {
        return Err("source_symlink".into());
    }
    let label = display_name.map(str::to_owned).unwrap_or_else(|| {
        path.file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "source".into())
    });
    if meta.is_dir() {
        let mut out = Vec::new();
        let mut total = 0u64;
        let mut count = 0usize;
        walk(path, path, 0, &mut out, &mut total, &mut count)?;
        if out.is_empty() {
            return Err("source_empty".into());
        }
        Ok((out, label))
    } else if meta.is_file() {
        if meta.len() > MAX_BUNDLE_BYTES {
            return Err("source_too_large".into());
        }
        let bytes = std::fs::read(path).map_err(|_| "source_read_failed")?;
        if bytes.starts_with(b"PK\x03\x04") {
            if bytes.len() as u64 > MAX_ARCHIVE_BYTES {
                return Err("source_too_large".into());
            }
            let entries = read_zip(&bytes).map_err(|e| e.code().to_string())?;
            if entries.is_empty() {
                return Err("source_empty".into());
            }
            return Ok((
                entries
                    .into_iter()
                    .map(|e| Blob {
                        rel: e.name,
                        bytes: e.data,
                    })
                    .collect(),
                label,
            ));
        }
        Ok((
            vec![Blob {
                rel: label.clone(),
                bytes,
            }],
            label,
        ))
    } else {
        Err("source_not_file".into())
    }
}

fn fingerprint(blobs: &[Blob]) -> String {
    let mut lines: Vec<String> = blobs
        .iter()
        .map(|b| format!("{}\t{}", b.rel, sha256_hex(&b.bytes)))
        .collect();
    lines.sort_unstable();
    sha256_hex(lines.join("\n").as_bytes())
}

fn extension(name: &str) -> String {
    Path::new(name)
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default()
}

fn stem(name: &str) -> String {
    Path::new(name)
        .file_stem()
        .map(|e| e.to_string_lossy().to_string())
        .unwrap_or_else(|| name.to_string())
}

pub fn load(path: &Path) -> Result<Loaded, String> {
    load_with_name(path, None)
}

/// A staged document keeps its original basename for format detection and fingerprinting.
pub fn load_with_name(path: &Path, display_name: Option<&str>) -> Result<Loaded, String> {
    if let Some(name) = display_name
        && (name.contains(['/', '\\']) || name.is_empty() || matches!(name, "." | ".."))
    {
        return Err("source_read_failed".into());
    }
    let (mut blobs, label) = read_blobs(path, display_name)?;
    blobs.sort_unstable_by(|a, b| a.rel.cmp(&b.rel));
    let mut loaded = classify(blobs, label)?;
    Ok(std::mem::take(&mut loaded))
}

fn classify(blobs: Vec<Blob>, label: String) -> Result<Loaded, String> {
    let files = blobs.len();
    let fp = fingerprint(&blobs);
    let paths: Vec<String> = blobs.iter().map(|b| b.rel.clone()).collect();
    let mut base = SourceHead {
        format: String::new(),
        version: String::new(),
        label,
        files,
        fingerprint: fp,
        paths,
        ..Default::default()
    };

    // 1. Lite bundle JSON.
    let mut bundles: Vec<&Blob> = Vec::new();
    for b in &blobs {
        if extension(&b.rel) == "json" {
            match serde_json::from_slice::<Value>(&b.bytes) {
                Ok(v) if v.get("format").and_then(Value::as_str) == Some(BUNDLE_FORMAT) => {
                    bundles.push(b)
                }
                Ok(_) => {}
                // A truncated Lite backup is still a backup attempt; do not silently fall through to "empty".
                Err(_) if String::from_utf8_lossy(&b.bytes).contains(BUNDLE_FORMAT) => {
                    return Err("bundle_invalid".into());
                }
                Err(_) => {}
            }
        }
    }
    if bundles.len() > 1 {
        return Err("source_ambiguous".into());
    }
    if let Some(b) = bundles.first() {
        let v: Value =
            serde_json::from_slice(&b.bytes).map_err(|_| "bundle_invalid".to_string())?;
        let version = v.get("version").and_then(Value::as_u64).unwrap_or(0);
        if version > BUNDLE_VERSION as u64 {
            return Err("bundle_newer_version".into());
        }
        if version < 1 {
            return Err("bundle_version_unsupported".into());
        }
        base.format = "clash-lite-backup".into();
        base.version = version.to_string();
        base.bundle_created = v.get("created").and_then(Value::as_u64);
        let profiles = v
            .get("profiles")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        if profiles.len() > MAX_TARGET_PROFILES {
            return Err("bundle_too_many_profiles".into());
        }
        let mut loaded = Loaded {
            head: base,
            ..Default::default()
        };
        loaded.prefs = v.get("prefs").filter(|p| p.is_object()).cloned();
        loaded.dns = v.get("dns").filter(|p| p.is_object()).cloned();
        loaded.head.has_prefs = loaded.prefs.is_some();
        loaded.head.has_dns = loaded.dns.is_some();
        let mut seen_names: std::collections::BTreeMap<String, usize> =
            std::collections::BTreeMap::new();
        for (i, p) in profiles.iter().enumerate() {
            let raw_name = p.get("name").and_then(Value::as_str).unwrap_or("");
            let name = sanitize_name(raw_name).unwrap_or_else(|| format!("profile-{}", i + 1));
            let config = p.get("config").and_then(Value::as_str).map(str::to_string);
            let link = p.get("link").and_then(Value::as_str).map(str::to_string);
            let active = p.get("active").and_then(Value::as_bool).unwrap_or(false);
            let raw_interval = p.get("interval").and_then(Value::as_f64);
            let count = seen_names.entry(name.clone()).or_insert(0);
            *count += 1;
            let stable = if *count == 1 {
                format!("bundle:{name}")
            } else {
                format!("bundle:{name}#{count}")
            };
            let origin = if link.is_some() {
                "subscription"
            } else {
                "snapshot"
            };
            let mut c = Candidate {
                stable,
                origin: origin.into(),
                name,
                config: config.clone().unwrap_or_default(),
                link,
                interval: None,
                interval_changed: false,
                active,
                source_ref: b.rel.clone(),
                invalid: None,
                notes: Vec::new(),
                converted: origin == "snapshot",
                input_kind: "bundle".into(),
            };
            if config.is_none() {
                c.invalid = Some("config_invalid".into());
            }
            if origin == "snapshot" {
                // Snapshots keep the expanded result; auto-update must stay off.
                if raw_interval.is_some() {
                    c.interval_changed = true;
                    c.notes.push("snapshot_updates_disabled".into());
                }
                c.interval = None;
            } else {
                let (iv, changed) = normalize_interval(raw_interval);
                c.interval = iv;
                c.interval_changed = changed;
                if changed {
                    c.notes.push("interval_clamped".into());
                }
            }
            loaded.candidates.push(c);
        }
        return Ok(loaded);
    }

    // 2. Verge Rev: profiles.yaml + profiles/<file>.yaml (+ optional verge.yaml).
    if let Some(pb) = blobs
        .iter()
        .find(|b| b.rel.rsplit('/').next() == Some("profiles.yaml"))
        && let Ok(pv) = serde_yaml::from_slice::<Value>(&pb.bytes)
        && let Some(items) = pv.get("items").and_then(Value::as_array)
    {
        let dir_prefix = pb
            .rel
            .rsplit_once('/')
            .map(|(d, _)| format!("{d}/"))
            .unwrap_or_default();
        let mut loaded = Loaded {
            head: SourceHead {
                format: "verge-rev".into(),
                version: "profiles.yaml/v1".into(),
                ..base
            },
            ..Default::default()
        };
        let current = pv.get("current").and_then(Value::as_str).unwrap_or("");
        for (i, it) in items.iter().enumerate() {
            let uid = it
                .get("uid")
                .and_then(Value::as_str)
                .map(str::to_string)
                .unwrap_or_else(|| format!("item-{i}"));
            let kind = it.get("type").and_then(Value::as_str).unwrap_or("local");
            let raw_name = it.get("name").and_then(Value::as_str).unwrap_or("");
            let name = sanitize_name(raw_name).unwrap_or_else(|| format!("profile-{}", i + 1));
            let file = it.get("file").and_then(Value::as_str).unwrap_or("");
            let safe_file = if safe_relative_name(file) { file } else { "" };
            let source_ref = format!("{dir_prefix}profiles/{safe_file}");
            if kind == "merge" || kind == "script" {
                let found = blobs
                    .iter()
                    .find(|b| b.rel == source_ref || b.rel == format!("{dir_prefix}{safe_file}"));
                loaded.enhancements.push(Enhancement {
                    stable: format!("verge:{uid}"),
                    name,
                    kind: kind.into(),
                    source_ref,
                    size: found.map(|b| b.bytes.len() as u64).unwrap_or(0),
                });
                continue;
            }
            let found = blobs.iter().find(|b| b.rel == source_ref).or_else(|| {
                blobs
                    .iter()
                    .find(|b| b.rel == format!("{dir_prefix}{safe_file}"))
            });
            let (config, invalid) = match found {
                Some(b) => match String::from_utf8(b.bytes.clone()) {
                    Ok(t) => (t, None),
                    Err(_) => (String::new(), Some("config_invalid".to_string())),
                },
                None => (String::new(), Some("missing_source_file".to_string())),
            };
            let link = if kind == "remote" {
                it.get("url").and_then(Value::as_str).map(str::to_string)
            } else {
                None
            };
            let interval_raw = it
                .get("option")
                .and_then(|o| o.get("interval"))
                .or_else(|| it.get("interval"))
                .and_then(Value::as_f64);
            // Verge Rev profile metadata treats the optional interval as seconds.
            let (iv, changed) = normalize_interval(interval_raw.map(|s| s / 60.0));
            let mut notes = Vec::new();
            if changed && interval_raw.is_some() {
                notes.push("interval_clamped".into());
            }
            if it
                .get("selected")
                .and_then(Value::as_array)
                .map(|a| !a.is_empty())
                .unwrap_or(false)
            {
                notes.push("group_selection_dropped".into());
            }
            loaded.candidates.push(Candidate {
                stable: format!("verge:{uid}"),
                origin: if link.is_some() {
                    "subscription".into()
                } else {
                    "local".into()
                },
                name,
                config,
                link,
                interval: iv,
                interval_changed: changed,
                active: !current.is_empty() && current == uid,
                source_ref,
                invalid,
                notes,
                converted: true,
                input_kind: "verge".into(),
            });
        }
        if let Some(vb) = blobs
            .iter()
            .find(|b| b.rel == format!("{dir_prefix}verge.yaml"))
            && let Ok(vv) = serde_yaml::from_slice::<Value>(&vb.bytes)
        {
            let mapped = map_prefs(&vv);
            loaded.head.tun_detected = has_tun_keys(&vv);
            if let Some(obj) = mapped {
                loaded.prefs = Some(Value::Object(obj));
                loaded.head.has_prefs = true;
            }
        }
        if loaded.candidates.is_empty() && loaded.enhancements.is_empty() {
            return Err("source_empty".into());
        }
        return Ok(loaded);
    }

    // 3. FlClash: profiles.json (array or {items/current}) + profiles/<path> + config.json.
    if let Some(pb) = blobs
        .iter()
        .find(|b| b.rel.rsplit('/').next() == Some("profiles.json"))
    {
        let pv: Option<Value> = serde_json::from_slice(&pb.bytes).ok();
        let items_opt: Option<&Vec<Value>> = pv.as_ref().and_then(|v| {
            v.as_array()
                .or_else(|| v.get("items").and_then(Value::as_array))
        });
        if let Some(items) = items_opt {
            let dir_prefix = pb
                .rel
                .rsplit_once('/')
                .map(|(d, _)| format!("{d}/"))
                .unwrap_or_default();
            let current = pv
                .as_ref()
                .and_then(|v| v.get("current"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let mut loaded = Loaded {
                head: SourceHead {
                    format: "flclash".into(),
                    version: "profiles.json/v1".into(),
                    ..base
                },
                ..Default::default()
            };
            let mut all: Vec<&Value> = items.iter().collect();
            for (i, it) in all.drain(..).enumerate() {
                let id = it
                    .get("id")
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .or_else(|| it.get("uid").and_then(Value::as_str).map(str::to_string))
                    .unwrap_or_else(|| format!("item-{i}"));
                let raw_name = it
                    .get("label")
                    .and_then(Value::as_str)
                    .or_else(|| it.get("name").and_then(Value::as_str))
                    .unwrap_or("");
                let name = sanitize_name(raw_name).unwrap_or_else(|| format!("profile-{}", i + 1));
                let file = it
                    .get("path")
                    .and_then(Value::as_str)
                    .or_else(|| it.get("file").and_then(Value::as_str))
                    .unwrap_or("");
                let safe_file = if safe_relative_name(file) { file } else { "" };
                let source_ref = format!("{dir_prefix}profiles/{safe_file}");
                let found = blobs
                    .iter()
                    .find(|b| b.rel == source_ref)
                    .or_else(|| {
                        blobs
                            .iter()
                            .find(|b| b.rel == format!("{dir_prefix}{safe_file}"))
                    })
                    .or_else(|| {
                        blobs.iter().find(|b| {
                            b.rel.rsplit('/').next() == Some(safe_file) && !safe_file.is_empty()
                        })
                    });
                let (config, invalid) = match found {
                    Some(b) => match String::from_utf8(b.bytes.clone()) {
                        Ok(t) => (t, None),
                        Err(_) => (String::new(), Some("config_invalid".to_string())),
                    },
                    None => (String::new(), Some("missing_source_file".to_string())),
                };
                let link = it
                    .get("url")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string);
                let interval_raw = it
                    .get("updateInterval")
                    .or_else(|| it.get("interval"))
                    .and_then(Value::as_f64);
                // FlClash stores update interval in minutes already.
                let (iv, changed) = normalize_interval(interval_raw);
                let active = it.get("active").and_then(Value::as_bool).unwrap_or(false)
                    || (!current.is_empty() && current == id);
                loaded.candidates.push(Candidate {
                    stable: format!("flclash:{id}"),
                    origin: if link.is_some() {
                        "subscription".into()
                    } else {
                        "local".into()
                    },
                    name,
                    config,
                    link,
                    interval: iv,
                    interval_changed: changed,
                    active,
                    source_ref,
                    invalid,
                    notes: if changed && interval_raw.is_some() {
                        vec!["interval_clamped".into()]
                    } else {
                        Vec::new()
                    },
                    converted: true,
                    input_kind: "flclash".into(),
                });
            }
            if let Some(cb) = blobs
                .iter()
                .find(|b| b.rel == format!("{dir_prefix}config.json"))
                && let Ok(cv) = serde_json::from_slice::<Value>(&cb.bytes)
            {
                if let Some(obj) = map_prefs(&cv) {
                    loaded.prefs = Some(Value::Object(obj));
                    loaded.head.has_prefs = true;
                }
                loaded.head.tun_detected = has_tun_keys(&cv);
            }
            if loaded.candidates.is_empty() {
                return Err("source_empty".into());
            }
            return Ok(loaded);
        }
    }

    // 3b. Newer FlClash releases store profiles in `database.sqlite` alongside
    // `config.json`, `profiles/<id>.yaml` and optional `scripts/<id>.js`.
    if let Some(db_blob) = blobs
        .iter()
        .find(|b| b.rel.rsplit('/').next() == Some("database.sqlite"))
    {
        let db = super::sqlite::SqliteDb::open(&db_blob.bytes)?;
        if !db.has_table("profiles") {
            return Err("flclash_db_invalid".into());
        }
        let dir_prefix = db_blob
            .rel
            .rsplit_once('/')
            .map(|(d, _)| format!("{d}/"))
            .unwrap_or_default();
        let config_val: Option<Value> = blobs
            .iter()
            .find(|b| b.rel == format!("{dir_prefix}config.json"))
            .or_else(|| {
                blobs
                    .iter()
                    .find(|b| b.rel.rsplit('/').next() == Some("config.json"))
            })
            .and_then(|cb| serde_json::from_slice::<Value>(&cb.bytes).ok());
        let current_id = config_val
            .as_ref()
            .and_then(|cv| cv.get("currentProfileId"))
            .and_then(|v| {
                v.as_i64()
                    .or_else(|| v.as_str().and_then(|s| s.trim().parse::<i64>().ok()))
            });
        let mut loaded = Loaded {
            head: SourceHead {
                format: "flclash".into(),
                version: "database.sqlite/v1".into(),
                ..base
            },
            ..Default::default()
        };
        let mut rows = db.read_table("profiles")?;
        rows.sort_by_key(|row| {
            let order = row.get("order").and_then(super::sqlite::SqlValue::as_i64);
            let id = row
                .get("id")
                .and_then(super::sqlite::SqlValue::as_i64)
                .unwrap_or(i64::MAX);
            (order.is_none(), order.unwrap_or(i64::MAX), id)
        });
        for (i, row) in rows.iter().enumerate() {
            let id = row
                .get("id")
                .and_then(super::sqlite::SqlValue::as_i64)
                .unwrap_or((i + 1) as i64);
            let raw_name = row
                .get("label")
                .and_then(super::sqlite::SqlValue::as_str)
                .or_else(|| row.get("name").and_then(super::sqlite::SqlValue::as_str))
                .unwrap_or("");
            let name = sanitize_name(raw_name).unwrap_or_else(|| format!("profile-{}", i + 1));
            let file_name = format!("{id}.yaml");
            let source_ref = format!("{dir_prefix}profiles/{file_name}");
            let found = blobs
                .iter()
                .find(|b| b.rel == source_ref)
                .or_else(|| {
                    blobs
                        .iter()
                        .find(|b| b.rel == format!("{dir_prefix}{file_name}"))
                })
                .or_else(|| {
                    blobs
                        .iter()
                        .find(|b| b.rel.rsplit('/').next() == Some(file_name.as_str()))
                });
            let (config, invalid) = match found {
                Some(b) => match String::from_utf8(b.bytes.clone()) {
                    Ok(t) => (t, None),
                    Err(_) => (String::new(), Some("config_invalid".to_string())),
                },
                None => (String::new(), Some("missing_source_file".to_string())),
            };
            let link = row
                .get("url")
                .and_then(super::sqlite::SqlValue::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            let auto_update = row
                .get("auto_update")
                .and_then(super::sqlite::SqlValue::as_i64)
                .map(|v| v != 0)
                .unwrap_or(true);
            let interval_raw = if auto_update {
                row.get("auto_update_duration_millis")
                    .and_then(super::sqlite::SqlValue::as_i64)
                    .filter(|&ms| ms > 0)
                    .map(|ms| (ms as f64) / 60_000.0)
            } else {
                None
            };
            let (iv, changed) = normalize_interval(interval_raw);
            let active = current_id.is_some_and(|cid| cid == id);
            loaded.candidates.push(Candidate {
                stable: format!("flclash:{id}"),
                origin: if link.is_some() {
                    "subscription".into()
                } else {
                    "local".into()
                },
                name,
                config,
                link,
                interval: iv,
                interval_changed: changed,
                active,
                source_ref,
                invalid,
                notes: if changed && interval_raw.is_some() {
                    vec!["interval_clamped".into()]
                } else {
                    Vec::new()
                },
                converted: true,
                input_kind: "flclash".into(),
            });
        }
        if db.has_table("scripts")
            && let Ok(mut scripts) = db.read_table("scripts")
        {
            scripts.sort_by_key(|row| {
                let order = row.get("order").and_then(super::sqlite::SqlValue::as_i64);
                let id = row
                    .get("id")
                    .and_then(super::sqlite::SqlValue::as_i64)
                    .unwrap_or(i64::MAX);
                (order.is_none(), order.unwrap_or(i64::MAX), id)
            });
            for (i, row) in scripts.iter().enumerate() {
                let id = row
                    .get("id")
                    .and_then(super::sqlite::SqlValue::as_i64)
                    .unwrap_or((i + 1) as i64);
                let raw_name = row
                    .get("label")
                    .and_then(super::sqlite::SqlValue::as_str)
                    .unwrap_or("");
                let name = sanitize_name(raw_name).unwrap_or_else(|| format!("script-{id}"));
                let file_name = format!("{id}.js");
                let source_ref = format!("{dir_prefix}scripts/{file_name}");
                let size = blobs
                    .iter()
                    .find(|b| b.rel == source_ref)
                    .or_else(|| {
                        blobs
                            .iter()
                            .find(|b| b.rel.rsplit('/').next() == Some(file_name.as_str()))
                    })
                    .map(|b| b.bytes.len() as u64)
                    .unwrap_or(0);
                loaded.enhancements.push(Enhancement {
                    stable: format!("flclash:script:{id}"),
                    name,
                    kind: "script".into(),
                    source_ref,
                    size,
                });
            }
        }
        if let Some(cv) = config_val.as_ref() {
            if let Some(obj) = map_prefs(cv) {
                loaded.prefs = Some(Value::Object(obj));
                loaded.head.has_prefs = true;
            }
            loaded.head.tun_detected = has_tun_keys(cv);
        }
        if loaded.candidates.is_empty() && loaded.enhancements.is_empty() {
            return Err("source_empty".into());
        }
        return Ok(loaded);
    }

    // 4. Generic YAML files (single file or directory).
    let mut loaded = Loaded {
        head: SourceHead {
            format: "yaml".into(),
            version: "1".into(),
            ..base
        },
        ..Default::default()
    };
    for b in &blobs {
        let ext = extension(&b.rel);
        if ext != "yaml" && ext != "yml" {
            continue;
        }
        let rel = b.rel.clone();
        let name = sanitize_name(&stem(&rel))
            .unwrap_or_else(|| format!("profile-{}", loaded.candidates.len() + 1));
        let stable = format!("yaml:{}", &sha256_hex(rel.as_bytes())[..16]);
        match String::from_utf8(b.bytes.clone()) {
            Ok(config) => {
                let (invalid, notes) = match serde_yaml::from_str::<Value>(&config) {
                    Ok(v) if v.is_object() => (None, Vec::new()),
                    Ok(_) => (Some("config_invalid".to_string()), Vec::new()),
                    Err(_) => (Some("config_invalid".to_string()), Vec::new()),
                };
                loaded.candidates.push(Candidate {
                    stable,
                    origin: "local".into(),
                    name,
                    config,
                    link: None,
                    interval: None,
                    interval_changed: false,
                    active: false,
                    source_ref: rel,
                    invalid,
                    notes,
                    converted: false,
                    input_kind: "yaml".into(),
                });
            }
            Err(_) => loaded.candidates.push(Candidate {
                stable,
                origin: "local".into(),
                name,
                config: String::new(),
                link: None,
                interval: None,
                interval_changed: false,
                active: false,
                source_ref: rel,
                invalid: Some("config_invalid".into()),
                notes: Vec::new(),
                converted: false,
                input_kind: "yaml".into(),
            }),
        }
    }
    if loaded.candidates.is_empty() {
        return Err("source_empty".into());
    }
    Ok(loaded)
}

fn has_tun_keys(v: &Value) -> bool {
    v.as_object()
        .map(|o| {
            o.keys().any(|k| {
                let l = k.to_ascii_lowercase();
                l.contains("tun")
                    || l.contains("tproxy")
                    || l == "system_proxy"
                    || l == "systemproxy"
            })
        })
        .unwrap_or(false)
}

/// Map only whitelisted preference fields from Verge/FlClash settings. Everything else
/// (proxy takeover, TUN, launch state, secrets) is deliberately dropped.
pub fn map_prefs(v: &Value) -> Option<Map<String, Value>> {
    let obj = v.as_object()?;
    let mut out = Map::new();
    for (k, val) in obj {
        let target = match k.as_str() {
            "mixed_port" | "mixedPort" => Some("mixed_port"),
            "silent_start" | "silentStart" => Some("silent_start"),
            "auto_update_check" | "autoUpdateCheck" => Some("auto_update_check"),
            "update_channel" | "updateChannel" => Some("update_channel"),
            "core_log" | "coreLog" => Some("core_log"),
            "probe_target" | "probeTarget" => Some("probe_target"),
            "language" | "locale" => Some("language"),
            "auto_restart" | "autoRestart" => Some("auto_restart"),
            "keep_in_dock" | "keepInDock" | "keepInDockOnMacos" => Some("keep_in_dock"),
            "ipv6" => Some("ipv6"),
            "dark" => Some("dark"),
            "fallback" => Some("fallback"),
            "fail_closed" | "failClosed" => Some("fail_closed"),
            "secure_dns" | "secureDns" => Some("secure_dns"),
            "global_shortcuts" | "globalShortcuts" => Some("global_shortcuts"),
            "dashboard" => Some("dashboard"),
            "page" => Some("page"),
            _ => None,
        };
        if let Some(t) = target {
            out.insert(t.to_string(), val.clone());
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fingerprint_is_stable_and_order_independent() {
        let a = Blob {
            rel: "a.yaml".into(),
            bytes: b"x".to_vec(),
        };
        let b = Blob {
            rel: "b.yaml".into(),
            bytes: b"y".to_vec(),
        };
        let f1 = fingerprint(&[a, b]);
        let a = Blob {
            rel: "a.yaml".into(),
            bytes: b"x".to_vec(),
        };
        let b = Blob {
            rel: "b.yaml".into(),
            bytes: b"y".to_vec(),
        };
        let f2 = fingerprint(&[b, a]);
        assert_eq!(f1, f2);
        assert_ne!(
            f1,
            fingerprint(&[Blob {
                rel: "a.yaml".into(),
                bytes: b"z".to_vec()
            }])
        );
    }
    #[test]
    fn unknown_source_type_is_not_success() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("readme.txt"), "x").unwrap();
        assert_eq!(load(dir.path()).err().as_deref(), Some("source_empty"));
    }
    #[cfg(windows)]
    #[test]
    fn junctions_are_rejected_directly_and_nested() {
        let base = tempfile::tempdir().unwrap();
        let target = base.path().join("targetdir");
        std::fs::create_dir(&target).unwrap();
        std::fs::write(target.join("profiles.yaml"), "proxies: []").unwrap();
        let link = base.path().join("junction");
        let ok = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&link)
            .arg(&target)
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        assert!(ok, "mklink /J should succeed in the test environment");
        assert_eq!(load(&link).err().as_deref(), Some("source_symlink"));
        let pkg = base.path().join("pkg");
        std::fs::create_dir(&pkg).unwrap();
        let nested = pkg.join("nested-junction");
        let ok = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&nested)
            .arg(&target)
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        assert!(ok, "nested mklink /J should succeed");
        assert_eq!(load(&pkg).err().as_deref(), Some("source_symlink"));
        let _ = std::fs::remove_dir(&nested);
        let _ = std::fs::remove_dir(&link);
    }
    #[cfg(unix)]
    #[test]
    fn symlinks_are_rejected_directly_and_nested() {
        use std::os::unix::fs::symlink;
        let base = tempfile::tempdir().unwrap();
        let target = base.path().join("target.yaml");
        std::fs::write(&target, "proxies: []").unwrap();
        let link = base.path().join("link.yaml");
        symlink(&target, &link).unwrap();
        assert_eq!(load(&link).err().as_deref(), Some("source_symlink"));
        let pkg = base.path().join("pkg");
        std::fs::create_dir(&pkg).unwrap();
        symlink(&target, pkg.join("nested.yaml")).unwrap();
        assert_eq!(load(&pkg).err().as_deref(), Some("source_symlink"));
    }

    fn fixture(rel: &str) -> std::path::PathBuf {
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/migration")
            .join(rel)
    }

    #[test]
    fn adapters_cover_verge_rev_flclash_and_generic_yaml() {
        let verge = load(&fixture("verge-rev")).unwrap();
        assert_eq!(verge.candidates.len(), 2, "two Verge Rev profiles");
        // Verge Rev stores the update interval in seconds; the app counts minutes.
        let remote = verge
            .candidates
            .iter()
            .find(|c| c.name == "Verge Remote")
            .expect("the linked Verge profile");
        assert_eq!(remote.interval, Some(4));
        assert!(remote.link.is_some());
        // The enhancement script is listed, never imported as a profile.
        assert!(!verge.enhancements.is_empty());
        assert!(verge.candidates.iter().all(|c| c.name != "helper"));

        let flclash = load(&fixture("flclash")).unwrap();
        assert_eq!(flclash.candidates.len(), 2, "two FlClash profiles");
        let first = flclash
            .candidates
            .iter()
            .find(|c| c.name == "Fl One")
            .expect("the first FlClash profile");
        assert_eq!(first.interval, Some(15), "FlClash minutes stay minutes");

        let generic = load(&fixture("generic/sample.yaml")).unwrap();
        assert_eq!(generic.candidates.len(), 1);
        assert!(generic.candidates[0].link.is_none());
    }

    #[test]
    fn archive_guards_and_bundle_errors_are_reported() {
        for (file, code) in [
            ("archives/traversal.zip", "archive_traversal"),
            ("archives/duplicate-entry.zip", "archive_duplicate"),
            ("archives/bad-depth.zip", "archive_depth"),
            ("archives/truncated.zip", "archive_corrupt"),
        ] {
            assert_eq!(load(&fixture(file)).unwrap_err(), code, "{file}");
        }
        assert_eq!(
            load(&fixture("archives/bundle-in-zip.zip"))
                .unwrap()
                .candidates
                .len(),
            1,
            "a backup inside an archive is still a backup"
        );
        assert_eq!(
            load(&fixture("future-bundle.json")).unwrap_err(),
            "bundle_newer_version"
        );
        assert_eq!(
            load(&fixture("corrupt-bundle.json")).unwrap_err(),
            "bundle_invalid"
        );
        // A backup without profiles is a valid, empty source: the panel says so.
        assert!(
            load(&fixture("empty-bundle-v1.json"))
                .unwrap()
                .candidates
                .is_empty()
        );
    }
}
