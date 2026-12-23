//! The workbench store of earlier experimental builds: `feature-profiles/` in the data
//! directory. It is left exactly as the last such build wrote it. Nothing reads it for the
//! library and nothing writes into it: its saved configurations and its global override
//! can only be exported, for moving by hand. A global override has no equivalent in the
//! library, where a YAML override belongs to one card each, so it is never folded into one.
use crate::i18n::t;
use std::path::{Path, PathBuf};

/// What the old store holds, for the offer to export it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LegacyStore {
    /// Configurations with a content file, and without one.
    pub configs: (usize, usize),
    /// A global override was written; it becomes a file of its own.
    pub global_override: bool,
}

/// The store under `data_dir`, if an earlier build left one.
pub(crate) fn find(data_dir: &Path) -> Option<LegacyStore> {
    let root = data_dir.join("feature-profiles");
    let state: serde_json::Value =
        serde_json::from_slice(&std::fs::read(root.join("state.json")).ok()?).ok()?;
    let records = state.get("records")?.as_array()?;
    let with_file = records
        .iter()
        .filter(|record| current_blob(&root, record).is_some())
        .count();
    Some(LegacyStore {
        configs: (with_file, records.len() - with_file),
        global_override: global_override(&state).is_some(),
    })
}

fn global_override(state: &serde_json::Value) -> Option<&str> {
    state
        .pointer("/settings/override_yaml")
        .and_then(serde_json::Value::as_str)
        .filter(|yaml| !yaml.trim().is_empty())
}

/// The content a record currently points at. A record from before content digests were
/// recorded keeps the newest file it has.
fn current_blob(root: &Path, record: &serde_json::Value) -> Option<PathBuf> {
    let dir = root
        .join("blobs")
        .join(record.get("id")?.as_str().filter(|id| !id.is_empty())?);
    let named = record
        .get("current_digest")
        .and_then(serde_json::Value::as_str)
        .map(|digest| dir.join(format!("{digest}.yaml")))
        .filter(|path| path.is_file());
    if named.is_some() {
        return named;
    }
    std::fs::read_dir(dir)
        .ok()?
        .filter_map(std::result::Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|e| e == "yaml"))
        .max_by_key(|path| std::fs::metadata(path).and_then(|m| m.modified()).ok())
}

/// Copies what the old store holds into `into`, without changing the store: every saved
/// configuration as its own YAML file, the global override as `global-override.yaml`,
/// and `records.json` with the metadata. Sealed links and headers are left out; they are
/// of no use outside the app that sealed them. Returns the number of files written.
pub(crate) fn export(data_dir: &Path, into: &Path) -> std::result::Result<usize, String> {
    let root = data_dir.join("feature-profiles");
    let state: serde_json::Value = serde_json::from_slice(
        &std::fs::read(root.join("state.json")).map_err(|_| t().legacy.unreadable.to_owned())?,
    )
    .map_err(|_| t().legacy.unreadable.to_owned())?;
    std::fs::create_dir_all(into).map_err(|_| t().legacy.unwritable.to_owned())?;
    let mut written = 0;
    let mut names = Vec::new();
    let mut records = Vec::new();
    for record in state
        .get("records")
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
    {
        let name = record
            .get("name")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("profile");
        if let Some(blob) = current_blob(&root, record) {
            let file = into.join(unique_name(&mut names, &format!("{}.yaml", safe(name))));
            std::fs::copy(&blob, &file).map_err(|_| t().legacy.unwritable.to_owned())?;
            written += 1;
        }
        let mut entry = record.clone();
        if let Some(object) = entry.as_object_mut() {
            object.remove("link");
        }
        if let Some(settings) = entry
            .get_mut("settings")
            .and_then(serde_json::Value::as_object_mut)
        {
            settings.remove("auth_header");
        }
        records.push(entry);
    }
    if let Some(yaml) = global_override(&state) {
        std::fs::write(into.join("global-override.yaml"), yaml)
            .map_err(|_| t().legacy.unwritable.to_owned())?;
        written += 1;
    }
    let metadata = serde_json::json!({ "active": state.get("active"), "records": records });
    std::fs::write(
        into.join("records.json"),
        serde_json::to_vec_pretty(&metadata).map_err(|e| e.to_string())?,
    )
    .map_err(|_| t().legacy.unwritable.to_owned())?;
    Ok(written + 1)
}

/// A card name as a file name: path separators and control characters become `_`.
fn safe(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_control() || matches!(c, '/' | '\\') {
                '_'
            } else {
                c
            }
        })
        .take(64)
        .collect()
}

/// The same name twice gets a number, so nothing in the folder is overwritten.
fn unique_name(names: &mut Vec<String>, wanted: &str) -> String {
    let (stem, extension) = wanted
        .rsplit_once('.')
        .map_or((wanted, ""), |(stem, extension)| (stem, extension));
    let mut name = wanted.to_owned();
    let mut n = 2;
    while names.iter().any(|used| used == &name) {
        name = if extension.is_empty() {
            format!("{stem} ({n})")
        } else {
            format!("{stem} ({n}).{extension}")
        };
        n += 1;
    }
    names.push(name.clone());
    name
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store(dir: &Path) -> PathBuf {
        let root = dir.join("feature-profiles");
        std::fs::create_dir_all(root.join("blobs/a")).unwrap();
        std::fs::create_dir_all(root.join("blobs/b")).unwrap();
        std::fs::create_dir_all(root.join("blobs/old")).unwrap();
        std::fs::create_dir_all(root.join("blobs/missing")).unwrap();
        std::fs::write(root.join("blobs/a/aaa.yaml"), "mode: rule\n").unwrap();
        std::fs::write(root.join("blobs/b/bbb.yaml"), "mode: global\n").unwrap();
        std::fs::write(root.join("blobs/missing/zzz.yaml"), "mode: direct\n").unwrap();
        std::fs::write(root.join("blobs/old/first.yaml"), "rules: []\n").unwrap();
        std::fs::write(
            root.join("blobs/old/second.yaml"),
            "rules: ['MATCH,DIRECT']\n",
        )
        .unwrap();
        // The newest of an older record's files is its current content.
        let file = std::fs::OpenOptions::new()
            .write(true)
            .open(root.join("blobs/old/second.yaml"))
            .unwrap();
        file.set_times(
            std::fs::FileTimes::new()
                .set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(60)),
        )
        .unwrap();
        let record = |id: &str, name: &str, digest: Option<&str>| {
            serde_json::json!({
                "id": id, "name": name, "origin": "remote",
                "link": "dpapi:v1:sealed", "current_digest": digest, "revision": 1,
                "settings": { "user_agent": null, "auth_header": "sealed-header" },
            })
        };
        std::fs::write(
            root.join("state.json"),
            serde_json::to_vec(&serde_json::json!({
                "version": 1, "next_id": 4, "active": "a",
                "records": [
                    record("a", "Airport", Some("aaa")),
                    record("missing", "../ev\u{1}l", Some("zzz")),
                    record("b", "Airport", Some("bbb")),
                    record("old", "Legacy", None),
                ],
                "settings": { "override_yaml": "rules:\n  - MATCH,DIRECT\n", "max_attempts": 3 },
            }))
            .unwrap(),
        )
        .unwrap();
        root
    }

    /// Every file below `dir` with its content, to prove a directory is left as it is.
    fn listing(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
        let mut out = Vec::new();
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                out.extend(listing(&path));
            } else {
                out.push((path.clone(), std::fs::read(&path).unwrap()));
            }
        }
        out.sort();
        out
    }

    #[test]
    fn the_old_store_is_found_and_counted_without_being_changed() {
        let dir = tempfile::tempdir().unwrap();
        assert!(find(dir.path()).is_none());
        let root = store(dir.path());
        let before = listing(&root);
        assert_eq!(
            find(dir.path()),
            Some(LegacyStore {
                configs: (4, 0),
                global_override: true,
            })
        );
        assert_eq!(listing(&root), before);
        std::fs::write(root.join("state.json"), "not json").unwrap();
        assert!(find(dir.path()).is_none());
    }

    #[test]
    fn export_copies_content_and_metadata_but_no_sealed_secrets() {
        let dir = tempfile::tempdir().unwrap();
        let root = store(dir.path());
        let before = listing(&root);
        let into = dir.path().join("export");
        assert_eq!(export(dir.path(), &into).unwrap(), 6);
        let mut files: Vec<String> = std::fs::read_dir(&into)
            .unwrap()
            .filter_map(std::result::Result::ok)
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect::<Vec<_>>();
        files.sort();
        assert_eq!(
            files,
            [
                ".._ev_l.yaml",
                "Airport (2).yaml",
                "Airport.yaml",
                "Legacy.yaml",
                "global-override.yaml",
                "records.json",
            ]
        );
        assert_eq!(
            std::fs::read_to_string(into.join("Airport.yaml")).unwrap(),
            "mode: rule\n"
        );
        // A name that would escape the folder is a plain file name instead.
        assert_eq!(
            std::fs::read_to_string(into.join(".._ev_l.yaml")).unwrap(),
            "mode: direct\n"
        );
        assert_eq!(
            std::fs::read_to_string(into.join("Airport (2).yaml")).unwrap(),
            "mode: global\n"
        );
        // The newest file of a record without a digest is what it currently shows.
        assert_eq!(
            std::fs::read_to_string(into.join("Legacy.yaml")).unwrap(),
            "rules: ['MATCH,DIRECT']\n"
        );
        assert_eq!(
            std::fs::read_to_string(into.join("global-override.yaml")).unwrap(),
            "rules:\n  - MATCH,DIRECT\n"
        );
        let metadata = std::fs::read_to_string(into.join("records.json")).unwrap();
        assert!(!metadata.contains("dpapi:v1:sealed") && !metadata.contains("sealed-header"));
        let metadata: serde_json::Value = serde_json::from_str(&metadata).unwrap();
        assert_eq!(metadata["active"], "a");
        assert_eq!(metadata["records"][3]["name"], "Legacy");
        assert!(metadata["records"][0].get("link").is_none());
        assert!(
            metadata["records"][0]["settings"]
                .get("auth_header")
                .is_none()
        );
        // The store itself is as it was.
        assert_eq!(listing(&root), before);
        assert!(export(&dir.path().join("elsewhere"), &into).is_err());
    }
}
