//! Onboarding-owned persistence and read-only app-data inspection.
use super::types::{Persisted, SCHEMA};
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};

pub(crate) const STATE_FILE: &str = "onboarding.json";

/// Relative marker files of other Clash/Mihomo desktop clients under standard
/// user config/data/home roots. Detection checks path existence only and never
/// reads file contents.
const OTHER_CLIENT_MARKERS: &[&str] = &[
    "io.github.clash-verge-rev.clash-verge-rev/profiles.yaml",
    "io.github.clash-verge-rev.clash-verge-rev/verge.yaml",
    "clash-verge/profiles.yaml",
    "clash-verge/verge.yaml",
    "com.follow.clash/database.sqlite",
    "com.follow.clash/profiles.json",
    "com.follow.clash/config.json",
    "FlClash/database.sqlite",
    "FlClash/profiles.json",
    "FlClash/config.json",
    "clash-nyanpasu/profiles.yaml",
    "nyanpasu/profiles.yaml",
    "mihomo-party/profile.yaml",
    "mihomo-party/config.yaml",
    "clashmi/profiles.json",
    "clashmi/config.json",
    "clash/config.yaml",
    "clash/profiles/list.yml",
    "mihomo/config.yaml",
    ".config/clash/config.yaml",
    ".config/clash/profiles/list.yml",
    ".config/mihomo/config.yaml",
];

fn other_client_search_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    for dir in [
        dirs::config_dir(),
        dirs::data_local_dir(),
        dirs::data_dir(),
        dirs::home_dir(),
    ]
    .into_iter()
    .flatten()
    {
        if !roots.contains(&dir) {
            roots.push(dir);
        }
    }
    roots
}

pub(crate) fn has_other_client_files_in(roots: &[PathBuf]) -> bool {
    for root in roots {
        for marker in OTHER_CLIENT_MARKERS {
            let mut path = root.clone();
            for part in marker.split('/') {
                path.push(part);
            }
            if path.is_file() {
                return true;
            }
        }
    }
    false
}

/// Read-only presence check for other Clash/Mihomo clients on this machine.
pub(crate) fn has_other_client_files() -> bool {
    has_other_client_files_in(&other_client_search_roots())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AppData {
    Empty,
    Existing,
    CorruptPrefs,
    Unreadable,
}

pub(crate) fn state_path(dir: &Path) -> std::path::PathBuf {
    dir.join(STATE_FILE)
}

/// Never modifies the app data or repairs preferences; the shared loader owns that policy.
pub(crate) fn inspect_app_data(dir: &Path) -> AppData {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return AppData::Empty,
        Err(_) => return AppData::Unreadable,
    };
    let mut files = false;
    let mut broken = false;
    for entry in entries {
        let Ok(entry) = entry else {
            return AppData::Unreadable;
        };
        let name = entry.file_name().to_string_lossy().into_owned();
        if name == "files.json" {
            let path = entry.path();
            match fs::read(&path) {
                Ok(bytes) => match serde_json::from_slice::<serde_json::Value>(&bytes) {
                    Ok(v) if v.is_object() => files = true,
                    _ => broken = true,
                },
                Err(_) => broken = true,
            }
        } else if name.starts_with("files.broken-") && name.ends_with(".json") {
            broken = true;
        }
    }
    if broken {
        AppData::CorruptPrefs
    } else if files {
        AppData::Existing
    } else {
        AppData::Empty
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LoadState {
    Missing,
    Invalid,
    Unreadable,
}

pub(crate) fn load_state(dir: &Path) -> Result<Persisted, LoadState> {
    let path = state_path(dir);
    let bytes = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(LoadState::Missing),
        Err(_) => return Err(LoadState::Unreadable),
    };
    match serde_json::from_slice::<Persisted>(&bytes) {
        Ok(state) if state.schema == SCHEMA && valid_stage(&state) => Ok(state),
        _ => Err(LoadState::Invalid),
    }
}

fn valid_stage(p: &Persisted) -> bool {
    // Commit/Validate need their transaction or in-memory candidate. Unknown future stages
    // are rejected by serde already; this only rejects impossible persisted combinations.
    !(matches!(p.stage, super::types::Stage::Commit) && p.tx.is_none())
}

#[cfg(test)]
pub(crate) static FAIL_NEXT_SAVE: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

pub(crate) fn save_state(dir: &Path, state: &Persisted) -> std::io::Result<()> {
    #[cfg(test)]
    if FAIL_NEXT_SAVE.swap(false, std::sync::atomic::Ordering::SeqCst) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "synthetic marker write failure",
        ));
    }
    fs::create_dir_all(dir)?;
    let tmp = dir.join(".onboarding.tmp");
    let path = state_path(dir);
    let bytes = serde_json::to_vec(state).map_err(std::io::Error::other)?;
    {
        let mut file = File::create(&tmp)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
    }
    // Rename replaces the old marker atomically on the supported desktop targets.
    if let Err(e) = fs::rename(&tmp, &path) {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    Ok(())
}

#[cfg(test)]
mod detect_tests {
    use super::*;

    #[test]
    fn detects_other_clients_only_when_marker_files_exist() {
        let dir = tempfile::tempdir().unwrap();
        let roots = vec![dir.path().to_path_buf()];
        assert!(!has_other_client_files_in(&roots));

        // Empty directory alone does not trigger onboarding.
        fs::create_dir_all(dir.path().join("com.follow.clash")).unwrap();
        assert!(!has_other_client_files_in(&roots));

        // A real FlClash marker triggers detection.
        fs::write(
            dir.path().join("com.follow.clash").join("database.sqlite"),
            b"",
        )
        .unwrap();
        assert!(has_other_client_files_in(&roots));

        // Verge Rev marker also triggers detection in an isolated root.
        let verge_dir = tempfile::tempdir().unwrap();
        let verge_root = verge_dir
            .path()
            .join("io.github.clash-verge-rev.clash-verge-rev");
        fs::create_dir_all(&verge_root).unwrap();
        fs::write(verge_root.join("profiles.yaml"), b"").unwrap();
        assert!(has_other_client_files_in(&[verge_dir.path().to_path_buf()]));
    }
}
