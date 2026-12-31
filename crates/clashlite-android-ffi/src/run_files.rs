//! Android may kill :vpn without running TempDir::drop. Only reclaim
//! known Concord working copies, before this process starts its first core.
use std::{fs, path::Path};

pub(super) fn cleanup(files: &Path) {
    let Ok(entries) = fs::read_dir(files) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(id) = name.to_str().and_then(|s| s.strip_prefix("run-")) else {
            continue;
        };
        if id.len() != 6
            || !id.bytes().all(|b| b.is_ascii_alphanumeric())
            || !entry.file_type().is_ok_and(|t| t.is_dir())
        {
            continue;
        }
        let path = entry.path();
        if known_run(&path) {
            // This is the private directory used by core.rs. No service
            // thread can be using it at the once-per-process startup point.
            let _ = fs::remove_dir_all(path);
        }
    }
}

fn known_run(path: &Path) -> bool {
    let Ok(entries) = fs::read_dir(path) else {
        return false;
    };
    let (mut site, mut country) = (false, false);
    for entry in entries {
        let Ok(entry) = entry else { return false };
        let Ok(kind) = entry.file_type() else {
            return false;
        };
        match entry.file_name().to_str() {
            Some("GeoSite.dat") if kind.is_file() => site = true,
            Some("Country.mmdb") if kind.is_file() => country = true,
            Some("accepted.json") if kind.is_file() => {}
            Some("accepted") if kind.is_dir() && only_profiles(&entry.path()) => {}
            _ => return false,
        }
    }
    site && country
}

fn only_profiles(path: &Path) -> bool {
    let Ok(mut files) = fs::read_dir(path) else {
        return false;
    };
    files.all(|item| {
        item.is_ok_and(|file| {
            file.file_type().is_ok_and(|kind| kind.is_file())
                && file
                    .file_name()
                    .to_str()
                    .and_then(|s| s.strip_suffix(".body"))
                    .is_some_and(|id| id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit()))
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair(dir: &Path, name: &str) -> std::path::PathBuf {
        let path = dir.join(name);
        fs::create_dir(&path).unwrap();
        for name in ["GeoSite.dat", "Country.mmdb"] {
            fs::write(path.join(name), b"fixture").unwrap();
        }
        path
    }

    #[test]
    fn removes_interrupted_runs_with_or_without_accepted_config() {
        let dir = tempfile::tempdir().unwrap();
        let early = pair(dir.path(), "run-bnAu42");
        let full = pair(dir.path(), "run-03TRaa");
        fs::write(full.join("accepted.json"), b"{}").unwrap();
        fs::create_dir(full.join("accepted")).unwrap();
        fs::write(
            full.join("accepted/0123456789abcdef0123456789abcdef.body"),
            b"test",
        )
        .unwrap();
        cleanup(dir.path());
        cleanup(dir.path());
        assert!(!early.exists() && !full.exists());
    }

    #[test]
    fn keeps_persistent_files_unrelated_names_and_unrecognized_layouts() {
        let dir = tempfile::tempdir().unwrap();
        for name in [
            "files.json",
            "android_vpn.json",
            "Country.mmdb",
            "GeoSite.dat",
        ] {
            fs::write(dir.path().join(name), b"original").unwrap();
        }
        for name in [
            "geo",
            "geo_bundled",
            "run-123",
            "run-configs",
            "run-123_56",
            "run-abc123",
        ] {
            pair(dir.path(), name);
        }
        fs::write(dir.path().join("run-abc123/profile.yaml"), b"original").unwrap();
        let incomplete = pair(dir.path(), "run-aaaaaa");
        fs::remove_file(incomplete.join("Country.mmdb")).unwrap();
        let foreign = pair(dir.path(), "run-bbbbbb");
        fs::create_dir(foreign.join("accepted")).unwrap();
        fs::write(foreign.join("accepted/other.body"), b"original").unwrap();
        cleanup(dir.path());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 12);
        assert!(incomplete.join("GeoSite.dat").exists());
        assert!(foreign.join("GeoSite.dat").exists());
        assert!(foreign.join("accepted/other.body").exists());
        assert!(dir.path().join("run-abc123/GeoSite.dat").exists());
    }

    #[cfg(unix)]
    #[test]
    fn never_follows_symlinks() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        let keep = pair(dir.path(), "keep");
        let link = dir.path().join("run-AAAAAA");
        symlink(&keep, &link).unwrap();
        let run = pair(dir.path(), "run-BBBBBB");
        symlink(&keep, run.join("accepted")).unwrap();
        cleanup(dir.path());
        assert!(link.is_symlink());
        assert!(keep.join("Country.mmdb").exists());
        assert!(run.join("GeoSite.dat").exists());
    }
}
