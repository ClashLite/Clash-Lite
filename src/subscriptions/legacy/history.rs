//! Adopt the old app's five newest snapshots, using the same content hashes
//! and index as normal subscription updates. Never import URLs or file paths.
use super::super::{
    MAX, Profile, Version, file_hash, links,
    storage::{HistoryIndex, history_dir},
};
use super::Result;
use serde::Deserialize;
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

#[derive(Deserialize)]
struct Previous {
    config: String,
    updated: u64,
    nodes: usize,
}

/// Only paths created by this attempt are rolled back. If the process stopped
/// after writing a version, verify it byte-for-byte before resuming.
#[derive(Default)]
pub(super) struct Pending(pub Vec<PathBuf>);

impl Drop for Pending {
    fn drop(&mut self) {
        for path in self.0.iter().rev() {
            let _ = fs::remove_file(path);
        }
    }
}

impl Pending {
    fn write(&mut self, path: PathBuf, bytes: &[u8]) -> Result<()> {
        if path.try_exists().map_err(|_| ())? {
            if !path.symlink_metadata().map_err(|_| ())?.is_file()
                || fs::metadata(&path).map_err(|_| ())?.len() != bytes.len() as u64
                || fs::read(&path).map_err(|_| ())? != bytes
            {
                return Err(());
            }
            return Ok(());
        }
        let dir = path.parent().ok_or(())?;
        fs::create_dir_all(dir).map_err(|_| ())?;
        let mut file = tempfile::NamedTempFile::new_in(dir).map_err(|_| ())?;
        file.write_all(bytes)
            .and_then(|()| file.as_file().sync_all())
            .map_err(|_| ())?;
        file.persist_noclobber(&path).map_err(|_| ())?;
        self.0.push(path);
        Ok(())
    }

    pub(super) fn history(
        &mut self,
        dir: &Path,
        profile: &Profile,
        current: &str,
        mut saved: u64,
        mut read: impl FnMut(i32) -> Result<String>,
    ) -> Result<()> {
        let folder = history_dir(dir, profile.id);
        let mut versions = HistoryIndex::default();
        let mut hashes = std::collections::HashSet::new();
        for pos in 0..5 {
            let raw = read(pos)?;
            if raw.is_empty() {
                break;
            }
            if pos == 0 {
                hashes.insert(file_hash(current));
            }
            let prior: Previous = serde_json::from_str(&raw).map_err(|_| ())?;
            drop(raw);
            let at = prior.updated / 1000;
            let text = links::convert(&prior.config)
                .map_err(|_| ())?
                .unwrap_or(prior.config);
            let text = profile.routes.refresh_selector(text).map_err(|_| ())?;
            if text.trim().is_empty() || text.len() as u64 > MAX || prior.nodes == 0 {
                return Err(());
            }
            let id = file_hash(&text);
            if hashes.insert(id.clone()) {
                self.write(folder.join(format!("{id}.yaml")), text.as_bytes())?;
                versions.0.push(Version {
                    id,
                    at,
                    saved: if saved == 0 { at } else { saved },
                    nodes: Some(prior.nodes),
                    kind: "update".into(),
                });
            }
            saved = at;
        }
        if !versions.0.is_empty() {
            self.write(
                folder.join("index.json"),
                &serde_json::to_vec(&versions).map_err(|_| ())?,
            )?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        core::Files,
        subscriptions::{
            Catalog, Operation, Source,
            legacy::{ImportError, migrate_with_history},
        },
    };
    use std::cell::Cell;

    fn sample() -> String {
        let mut data: serde_json::Value = serde_json::from_str(include_str!(
            "../../../android/tests/fixtures/legacy-profiles.json"
        ))
        .unwrap();
        let p = &mut data["profiles"][0];
        p["preset"] = 0.into();
        p["routes"] = serde_json::json!({});
        p["ruleSets"] = serde_json::json!([]);
        p["dns"] = "".into();
        data["profiles"].as_array_mut().unwrap().truncate(1);
        data.to_string()
    }

    fn previous(id: i32, position: i32) -> Result<String> {
        assert_eq!(id, 3);
        let body: serde_json::Value = serde_json::from_str(include_str!(
            "../../../android/tests/fixtures/legacy-history.json"
        ))
        .unwrap();
        Ok(match position {
            0 | 1 => body[0].to_string(),
            2 => body[1].to_string(),
            3 => String::new(),
            _ => panic!("unexpected extra request"),
        })
    }

    #[test]
    fn history_failure_and_commit_failure_rollback_before_retry() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let exe = Path::new("unused");
        let folder = history_dir(root, 1);
        let result = migrate_with_history(
            root,
            exe,
            || Ok(sample()),
            |id, pos| if pos == 1 { Err(()) } else { previous(id, pos) },
            false,
            |_| panic!(),
        );
        assert_eq!(result, Err(ImportError::History));
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 0);
        let calls = Cell::new(0);
        let check = |f: &Files| {
            let versions = f.profiles.history(root, 1);
            assert_eq!(versions.len(), 2);
            assert!(versions[0].at > versions[1].at);
            assert_eq!(versions[0].at, 1_764_393_345);
            assert_eq!(versions[0].saved, 1_765_393_345);
            assert_eq!(versions[0].nodes, Some(1));
            assert!(f.profiles.history(root, 3).is_empty());
            let first = Catalog::version_text(root, 1, &versions[0].id).unwrap();
            assert!(first.contains("19183") && first.contains("MATCH,ClashLite"));
            assert!(!first.contains("https://"));
            assert!(Catalog::version_text(root, 2, &versions[0].id).is_err());
            calls.set(calls.get() + 1);
        };
        let result = migrate_with_history(
            root,
            exe,
            || Ok(sample()),
            previous,
            false,
            |f| {
                check(f);
                Err(())
            },
        );
        assert_eq!(result, Err(ImportError::Current));
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 0);
        assert!(!root.join("files.json").exists());
        migrate_with_history(
            root,
            exe,
            || Ok(sample()),
            previous,
            false,
            |f| {
                check(f);
                fs::write(root.join("files.json"), serde_json::to_vec(f).unwrap()).unwrap();
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(calls.get(), 2);
        migrate_with_history(root, exe, || panic!(), |_, _| panic!(), false, |_| panic!()).unwrap();
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 3);
    }

    #[test]
    fn interrupted_upgrade_resumes_without_overwriting_unrelated_bytes() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("preserved");
        fs::write(&path, "existing").unwrap();
        {
            let mut pending = Pending::default();
            pending.write(path.clone(), b"existing").unwrap();
            assert!(pending.write(path.clone(), b"new").is_err());
            pending.write(tmp.path().join("created"), b"new").unwrap();
        }
        assert_eq!(fs::read_to_string(&path).unwrap(), "existing");
        assert!(!tmp.path().join("created").exists());
    }

    #[test]
    #[ignore = "requires trusted local Concord"]
    fn live_archived_profiles_restore_or_copy_without_the_legacy_link() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let exe = PathBuf::from(std::env::var_os("CLASHLITE_TEST_EXE").unwrap());
        let mut saved = Files::default();
        migrate_with_history(
            root,
            &exe,
            || Ok(sample()),
            previous,
            true,
            |f| {
                saved = serde_json::from_slice(&serde_json::to_vec(f).unwrap()).unwrap();
                Ok(())
            },
        )
        .unwrap();
        let versions = saved.profiles.history(root, 1);
        let first = saved.profiles.current();
        let copied = saved
            .profiles
            .apply(
                Operation::SaveVersionAs {
                    id: 1,
                    version: versions[0].id.clone(),
                    name: "snapshot".to_string(),
                },
                root,
                &exe,
            )
            .unwrap();
        assert_eq!(copied.current(), first);
        assert!(matches!(copied.items[1].source, Source::Local(_)));
        assert!(
            fs::read_to_string(&copied.items[1].path)
                .unwrap()
                .contains("19183")
        );
        let restored = copied
            .apply(
                Operation::RestoreVersion {
                    id: 1,
                    version: versions[1].id.clone(),
                },
                root,
                &exe,
            )
            .unwrap();
        assert_eq!(restored.items[0].nodes, Some(1));
        assert!(
            fs::read_to_string(restored.current())
                .unwrap()
                .contains("19184")
        );
        assert!(matches!(restored.items[0].source, Source::Remote(_)));
    }
}
