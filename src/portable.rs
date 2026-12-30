//! Portable data directory detection and safe migration (Windows portable builds).
//!
//! Portable mode stores application data in `<exe_dir>/data` instead of the
//! per-user local data folder. Detection is automatic when `<exe_dir>/data`
//! contains the portable marker (`.portable`) or an existing `files.json`,
//! provided the folder is not an Inno Setup installation (`unins???.exe`).

use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const PORTABLE_DIR_NAME: &str = "data";
pub const PORTABLE_MARKER: &str = ".portable";
pub const DEFAULT_DATA_SUBDIR: &str = "app.clashlite.desktop/core";

/// Returns the default per-user data directory for normal or `--dev-host` launches.
pub fn default_data_dir(local_data_dir: &Path, dev_host: bool) -> PathBuf {
    local_data_dir.join(if dev_host {
        crate::DEV_DIR
    } else {
        DEFAULT_DATA_SUBDIR
    })
}

/// Returns the portable data directory path beside the executable (`<exe_dir>/data`).
pub fn portable_data_dir(exe_dir: &Path) -> PathBuf {
    exe_dir.join(PORTABLE_DIR_NAME)
}

/// Returns true when `exe_dir` looks like a Windows Inno Setup installation
/// (contains `unins000.exe`..`unins999.exe`), matching `scripts/windows.iss`.
pub fn is_installed_dir(exe_dir: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(exe_dir) else {
        return false;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        let lower = name.to_ascii_lowercase();
        if lower.len() == 12
            && lower.starts_with("unins")
            && lower.ends_with(".exe")
            && lower.as_bytes()[5..8].iter().all(u8::is_ascii_digit)
        {
            return true;
        }
    }
    false
}

/// Returns true when `<exe_dir>/data` is marked as an active portable data directory.
pub fn is_portable_active(exe_dir: &Path) -> bool {
    let data = portable_data_dir(exe_dir);
    data.is_dir() && (data.join(PORTABLE_MARKER).is_file() || data.join("files.json").is_file())
}

/// Resolves the active data directory according to precedence:
/// `CLASH_LITE_DATA_DIR` > `--data-dir` > `--dev-host` > portable `<exe_dir>/data` > default.
pub fn resolve_data_dir(
    env_override: Option<PathBuf>,
    cli_override: Option<PathBuf>,
    dev_host: bool,
    exe_dir: Option<&Path>,
    local_data_dir: &Path,
    enable_portable: bool,
) -> PathBuf {
    if let Some(dir) = env_override {
        return dir;
    }
    if let Some(dir) = cli_override {
        return dir;
    }
    if dev_host {
        return default_data_dir(local_data_dir, true);
    }
    if enable_portable
        && let Some(exe_dir) = exe_dir
        && !is_installed_dir(exe_dir)
        && is_portable_active(exe_dir)
    {
        return portable_data_dir(exe_dir);
    }
    default_data_dir(local_data_dir, false)
}

/// Probes whether `dir` allows creating and removing files.
pub fn dir_is_writable(dir: &Path) -> bool {
    tempfile::NamedTempFile::new_in(dir).is_ok()
}

/// Runtime lock/socket/temp entries that should not be copied during data migration.
fn should_skip_entry(name: &str) -> bool {
    matches!(
        name,
        "lock" | ".lock" | "dev-visible" | "agent" | "helper" | "runtime" | PORTABLE_MARKER
    ) || name.ends_with(".lock")
        || name.ends_with(".sock")
        || name.ends_with(".pid")
        || name.ends_with(".tmp")
}

fn copy_dir_filtered(src: &Path, dst: &Path) -> io::Result<()> {
    std::fs::create_dir_all(dst)?;
    if !src.is_dir() {
        return Ok(());
    }
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let file_name = entry.file_name();
        if file_name.to_str().is_some_and(should_skip_entry) {
            continue;
        }
        let src_path = entry.path();
        let dst_path = dst.join(&file_name);
        let file_type = entry.file_type()?;
        if file_type.is_dir() {
            copy_dir_filtered(&src_path, &dst_path)?;
        } else if file_type.is_file() {
            std::fs::copy(&src_path, &dst_path)?;
        }
    }
    Ok(())
}

fn unix_stamp() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn unique_backup_path(base: &Path, suffix: &str) -> PathBuf {
    let stamp = unix_stamp();
    for attempt in 0..100u32 {
        let candidate = if attempt == 0 {
            base.with_file_name(format!(
                "{}.{suffix}-{stamp}",
                base.file_name().and_then(|n| n.to_str()).unwrap_or("data")
            ))
        } else {
            base.with_file_name(format!(
                "{}.{suffix}-{stamp}-{attempt}",
                base.file_name().and_then(|n| n.to_str()).unwrap_or("data")
            ))
        };
        if !candidate.exists() {
            return candidate;
        }
    }
    base.with_file_name(format!("{PORTABLE_DIR_NAME}.{suffix}-{stamp}-overflow"))
}

fn same_path(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(ca), Ok(cb)) => ca == cb,
        _ => a == b,
    }
}

/// Copies persistent data from `current_dir` into `<exe_dir>/data` and creates
/// the `.portable` marker so future launches automatically use portable storage.
pub fn migrate_to_portable(current_dir: &Path, exe_dir: &Path) -> Result<PathBuf, String> {
    if is_installed_dir(exe_dir) {
        return Err("Installed builds cannot enable portable storage.".into());
    }
    if !dir_is_writable(exe_dir) {
        return Err("Application directory is not writable.".into());
    }
    let target = portable_data_dir(exe_dir);
    if same_path(current_dir, &target) {
        std::fs::create_dir_all(&target).map_err(|e| e.to_string())?;
        std::fs::write(target.join(PORTABLE_MARKER), b"portable\n").map_err(|e| e.to_string())?;
        return Ok(target);
    }

    let staging = unique_backup_path(&target, "staging");
    let copy_result = copy_dir_filtered(current_dir, &staging)
        .and_then(|()| std::fs::write(staging.join(PORTABLE_MARKER), b"portable\n"));
    if let Err(err) = copy_result {
        let _ = std::fs::remove_dir_all(&staging);
        return Err(err.to_string());
    }

    let previous = if target.exists() {
        let backup = unique_backup_path(&target, "previous");
        if let Err(err) = std::fs::rename(&target, &backup) {
            let _ = std::fs::remove_dir_all(&staging);
            return Err(err.to_string());
        }
        Some(backup)
    } else {
        None
    };

    if let Err(err) = std::fs::rename(&staging, &target) {
        let _ = std::fs::remove_dir_all(&staging);
        if let Some(backup) = previous {
            let _ = std::fs::rename(backup, &target);
        }
        return Err(err.to_string());
    }
    Ok(target)
}

/// Copies persistent data from `<exe_dir>/data` back to `default_dir` and moves
/// `<exe_dir>/data` aside as a timestamped backup so future launches use `default_dir`.
pub fn migrate_to_default(
    current_dir: &Path,
    exe_dir: &Path,
    default_dir: &Path,
) -> Result<PathBuf, String> {
    let portable_dir = portable_data_dir(exe_dir);
    if !same_path(current_dir, default_dir) {
        if let Some(parent) = default_dir.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let staging = unique_backup_path(default_dir, "staging");
        if let Err(err) = copy_dir_filtered(current_dir, &staging) {
            let _ = std::fs::remove_dir_all(&staging);
            return Err(err.to_string());
        }
        let previous = if default_dir.exists() {
            let backup = unique_backup_path(default_dir, "previous");
            if let Err(err) = std::fs::rename(default_dir, &backup) {
                let _ = std::fs::remove_dir_all(&staging);
                return Err(err.to_string());
            }
            Some(backup)
        } else {
            None
        };
        if let Err(err) = std::fs::rename(&staging, default_dir) {
            let _ = std::fs::remove_dir_all(&staging);
            if let Some(backup) = previous {
                let _ = std::fs::rename(backup, default_dir);
            }
            return Err(err.to_string());
        }
        if let Some(backup) = previous {
            let _ = std::fs::remove_dir_all(backup);
        }
    }

    if portable_dir.exists() {
        let _ = std::fs::remove_file(portable_dir.join(PORTABLE_MARKER));
        let backup = unique_backup_path(&portable_dir, "backup");
        std::fs::rename(&portable_dir, &backup).map_err(|e| e.to_string())?;
    }
    Ok(default_dir.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_data_dir_respects_precedence_and_installed_guard() {
        let root = tempfile::tempdir().unwrap();
        let exe_dir = root.path().join("app");
        let local_dir = root.path().join("local");
        std::fs::create_dir_all(&exe_dir).unwrap();
        std::fs::create_dir_all(&local_dir).unwrap();

        let default = default_data_dir(&local_dir, false);
        assert_eq!(
            resolve_data_dir(None, None, false, Some(&exe_dir), &local_dir, true),
            default
        );

        // Creating the portable marker activates `<exe_dir>/data` when enabled.
        let portable = portable_data_dir(&exe_dir);
        std::fs::create_dir_all(&portable).unwrap();
        std::fs::write(portable.join(PORTABLE_MARKER), b"portable\n").unwrap();
        assert_eq!(
            resolve_data_dir(None, None, false, Some(&exe_dir), &local_dir, true),
            portable
        );
        // Non-portable platforms ignore `<exe_dir>/data`.
        assert_eq!(
            resolve_data_dir(None, None, false, Some(&exe_dir), &local_dir, false),
            default
        );

        // CLI, env, and --dev-host take precedence over portable mode.
        let env_dir = root.path().join("env-data");
        let cli_dir = root.path().join("cli-data");
        assert_eq!(
            resolve_data_dir(
                Some(env_dir.clone()),
                Some(cli_dir.clone()),
                true,
                Some(&exe_dir),
                &local_dir,
                true
            ),
            env_dir
        );
        assert_eq!(
            resolve_data_dir(
                None,
                Some(cli_dir.clone()),
                true,
                Some(&exe_dir),
                &local_dir,
                true
            ),
            cli_dir
        );
        assert_eq!(
            resolve_data_dir(None, None, true, Some(&exe_dir), &local_dir, true),
            default_data_dir(&local_dir, true)
        );

        // An Inno Setup uninstaller marks the directory as installed, disabling portable mode.
        std::fs::write(exe_dir.join("unins000.exe"), b"MZ").unwrap();
        assert!(is_installed_dir(&exe_dir));
        assert_eq!(
            resolve_data_dir(None, None, false, Some(&exe_dir), &local_dir, true),
            default
        );
    }

    #[test]
    fn migrate_round_trip_copies_persistent_files_and_skips_runtime_locks() {
        let root = tempfile::tempdir().unwrap();
        let exe_dir = root.path().join("portable-app");
        let default_dir = root.path().join("local/app.clashlite.desktop/core");
        std::fs::create_dir_all(&exe_dir).unwrap();
        std::fs::create_dir_all(default_dir.join("profiles")).unwrap();
        std::fs::write(default_dir.join("files.json"), br#"{"prefs":{}}"#).unwrap();
        std::fs::write(default_dir.join("profiles/sub.yaml"), b"proxies: []\n").unwrap();
        std::fs::write(default_dir.join("lock"), b"busy").unwrap();
        std::fs::write(default_dir.join("cache.tmp"), b"temp").unwrap();

        let portable = migrate_to_portable(&default_dir, &exe_dir).unwrap();
        assert_eq!(portable, portable_data_dir(&exe_dir));
        assert!(is_portable_active(&exe_dir));
        assert_eq!(
            std::fs::read_to_string(portable.join("files.json")).unwrap(),
            r#"{"prefs":{}}"#
        );
        assert_eq!(
            std::fs::read_to_string(portable.join("profiles/sub.yaml")).unwrap(),
            "proxies: []\n"
        );
        assert!(!portable.join("lock").exists());
        assert!(!portable.join("cache.tmp").exists());

        // Modify a file in portable mode, then migrate back to default.
        std::fs::write(portable.join("profiles/sub.yaml"), b"proxies: [a]\n").unwrap();
        let restored = migrate_to_default(&portable, &exe_dir, &default_dir).unwrap();
        assert_eq!(restored, default_dir);
        assert!(!is_portable_active(&exe_dir));
        assert!(!portable.exists());
        assert_eq!(
            std::fs::read_to_string(default_dir.join("profiles/sub.yaml")).unwrap(),
            "proxies: [a]\n"
        );
        // Old portable folder is preserved as a backup rather than deleted.
        let has_backup = std::fs::read_dir(&exe_dir)
            .unwrap()
            .flatten()
            .any(|e| e.file_name().to_string_lossy().starts_with("data.backup-"));
        assert!(has_backup);
    }

    #[test]
    fn installed_directory_refuses_portable_migration() {
        let root = tempfile::tempdir().unwrap();
        let exe_dir = root.path().join("installed-app");
        let default_dir = root.path().join("local/core");
        std::fs::create_dir_all(&exe_dir).unwrap();
        std::fs::create_dir_all(&default_dir).unwrap();
        std::fs::write(exe_dir.join("unins001.exe"), b"MZ").unwrap();

        assert!(migrate_to_portable(&default_dir, &exe_dir).is_err());
        assert!(!is_portable_active(&exe_dir));
    }
}
