//! Shared normalization and bounded helpers for the migration module.
use serde::Serialize;
use std::io::Write;
use std::path::Path;

pub(crate) const MAX_BUNDLE_BYTES: u64 = 256 * 1024 * 1024;
pub(crate) const MAX_SOURCE_FILE: u64 = 32 * 1024 * 1024;
pub(crate) const MAX_SOURCE_FILES: usize = 512;
pub(crate) const MAX_SOURCE_TOTAL: u64 = 128 * 1024 * 1024;
pub(crate) const MAX_SOURCE_DEPTH: usize = 4;
pub(crate) const MAX_ARCHIVE_BYTES: u64 = 32 * 1024 * 1024;
pub(crate) const MAX_ARCHIVE_ENTRIES: usize = 512;
pub(crate) const MAX_ARCHIVE_TOTAL: u64 = 128 * 1024 * 1024;
pub(crate) const MAX_ARCHIVE_ENTRY: u64 = 32 * 1024 * 1024;
pub(crate) const MAX_ARCHIVE_RATIO: u64 = 100;
pub(crate) const MAX_TARGET_PROFILES: usize = 200;
pub(crate) const MAX_NAME_CHARS: usize = 64;
pub(crate) const MIN_INTERVAL: u32 = 1;
pub(crate) const MAX_INTERVAL: u32 = 10080;
pub(crate) const MAX_WEBDAV_KEEP: u32 = 50;
pub(crate) const BUNDLE_FORMAT: &str = "clash-lite-backup";
pub(crate) const BUNDLE_VERSION: u32 = 1;

pub(crate) fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub(crate) use crate::features::common::{hex_decode, hex_encode, sha256_hex};

pub(crate) fn sanitize_name(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(|c| c.is_control()) {
        return None;
    }
    Some(trimmed.chars().take(MAX_NAME_CHARS).collect())
}

/// Clamp a source update interval (minutes) into the range the app accepts.
/// Returns the normalized value and whether conversion changed it.
pub(crate) fn normalize_interval(raw: Option<f64>) -> (Option<u32>, bool) {
    let Some(v) = raw else {
        return (None, false);
    };
    if !v.is_finite() || v <= 0.0 {
        return (None, true);
    }
    let rounded = v.round();
    let clamped = rounded.clamp(MIN_INTERVAL as f64, MAX_INTERVAL as f64) as u32;
    (
        Some(clamped),
        (rounded - v).abs() > f64::EPSILON || clamped as f64 != rounded,
    )
}

pub(crate) fn atomic_write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| std::io::Error::other("no parent"))?;
    std::fs::create_dir_all(parent)?;
    let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
    tmp.write_all(bytes)?;
    tmp.as_file().sync_all()?;
    tmp.persist(path).map_err(|e| e.error)?;
    Ok(())
}

pub(crate) fn atomic_write_json<T: Serialize>(path: &Path, value: &T) -> std::io::Result<()> {
    let bytes = serde_json::to_vec(value).map_err(std::io::Error::other)?;
    atomic_write(path, &bytes)
}

/// Recursively ensure no path component escapes or addresses another volume.
pub(crate) fn safe_relative_name(name: &str) -> bool {
    if name.is_empty() || name.len() > 240 {
        return false;
    }
    if name.contains('\\') || name.contains(':') || name.chars().any(|c| c.is_control()) {
        return false;
    }
    if name.starts_with('/') {
        return false;
    }
    for part in name.split('/') {
        if part.is_empty() || part == "." || part == ".." {
            return false;
        }
    }
    true
}

pub(crate) fn safe_name_depth(name: &str) -> usize {
    name.split('/').count()
}
