//! Portable data directory detection across Windows, macOS, and Linux.
//!
//! Whenever a `data` directory exists next to the executable (`<exe_dir>/data`),
//! Clash Lite automatically uses it instead of the per-user local data folder.
//! Deleting or omitting `data` falls back to the default user directory.

use std::path::{Path, PathBuf};

pub const PORTABLE_DIR_NAME: &str = "data";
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

/// Returns true when `<exe_dir>/data` exists as a directory.
pub fn is_portable_active(exe_dir: &Path) -> bool {
    portable_data_dir(exe_dir).is_dir()
}

/// Resolves the active data directory according to precedence:
/// `CLASH_LITE_DATA_DIR` > `--data-dir` > `--dev-host` > `<exe_dir>/data` > default.
pub fn resolve_data_dir(
    env_override: Option<PathBuf>,
    cli_override: Option<PathBuf>,
    dev_host: bool,
    exe_dir: Option<&Path>,
    local_data_dir: &Path,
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
    if let Some(exe_dir) = exe_dir
        && is_portable_active(exe_dir)
    {
        return portable_data_dir(exe_dir);
    }
    default_data_dir(local_data_dir, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_data_dir_prefers_portable_data_folder_when_present() {
        let tmp = tempfile::tempdir().unwrap();
        let exe_dir = tmp.path().join("app");
        let local_data = tmp.path().join("local");
        std::fs::create_dir_all(&exe_dir).unwrap();
        std::fs::create_dir_all(&local_data).unwrap();

        // No `data` folder yet -> falls back to default user directory.
        assert_eq!(
            resolve_data_dir(None, None, false, Some(&exe_dir), &local_data),
            default_data_dir(&local_data, false)
        );

        // A regular file named `data` does not activate portable mode.
        let portable = portable_data_dir(&exe_dir);
        std::fs::write(&portable, b"not a dir").unwrap();
        assert!(!is_portable_active(&exe_dir));
        assert_eq!(
            resolve_data_dir(None, None, false, Some(&exe_dir), &local_data),
            default_data_dir(&local_data, false)
        );
        std::fs::remove_file(&portable).unwrap();

        // An empty `<exe_dir>/data` directory immediately activates portable mode.
        std::fs::create_dir_all(&portable).unwrap();
        assert!(is_portable_active(&exe_dir));
        assert_eq!(
            resolve_data_dir(None, None, false, Some(&exe_dir), &local_data),
            portable
        );

        // CLI, env, and --dev-host take precedence over `<exe_dir>/data`.
        let env_dir = tmp.path().join("env");
        let cli_dir = tmp.path().join("cli");
        assert_eq!(
            resolve_data_dir(
                Some(env_dir.clone()),
                Some(cli_dir.clone()),
                false,
                Some(&exe_dir),
                &local_data,
            ),
            env_dir
        );
        assert_eq!(
            resolve_data_dir(
                None,
                Some(cli_dir.clone()),
                false,
                Some(&exe_dir),
                &local_data
            ),
            cli_dir
        );
        assert_eq!(
            resolve_data_dir(None, None, true, Some(&exe_dir), &local_data),
            default_data_dir(&local_data, true)
        );
    }
}
