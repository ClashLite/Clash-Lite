use super::*;
pub(super) fn save_state(path: &Path, files: &Files, view: &mut Status) {
    view.prefs = files.prefs;
    view.save_failed = persist(path, files).is_err();
}

pub(super) fn persist(path: &Path, files: &Files) -> std::io::Result<()> {
    let dir = path.parent().unwrap();
    std::fs::create_dir_all(dir)?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    #[cfg(any(unix, all(test, windows)))]
    let protected;
    #[cfg(any(unix, all(test, windows)))]
    let files = if let Some(id) = files.prefs.vault {
        protected =
            crate::subscriptions::vault::sealed(files, id).map_err(std::io::Error::other)?;
        &protected
    } else {
        files
    };
    serde_json::to_writer(&mut tmp, files)?;
    tmp.as_file().sync_all()?;
    tmp.persist(path)?;
    Ok(())
}

// A file that cannot be read or parsed is moved aside, never overwritten by defaults.
pub(super) fn load_files(path: &Path) -> (Files, Option<String>) {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return (Files::default(), None),
        Err(_) => return (Files::default(), Some(quarantine(path))),
    };
    match serde_json::from_slice(&bytes) {
        Ok(files) => (files, None),
        Err(_) => (Files::default(), Some(quarantine(path))),
    }
}

fn quarantine(path: &Path) -> String {
    let aside = path.with_file_name(format!("files.broken-{}.json", crate::subscriptions::now()));
    match std::fs::rename(path, &aside) {
        Ok(()) => t()
            .service
            .settings_moved(aside.file_name().unwrap_or_default().to_string_lossy()),
        Err(_) => t().service.settings_stuck.into(),
    }
}

#[test]
#[ignore = "requires packaged Concord"]
fn live_migration_preserves_existing_subscription_through_restart_and_undo() {
    use crate::features::common::{FeatureCommand, RequestEnvelope};
    use crate::features::migration::{native as migration, test_lock};
    let _guard = test_lock::guard();
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();
    let path = dir.join("files.json");
    let exe = std::path::PathBuf::from(std::env::var_os("CLASHLITE_TEST_EXE").unwrap());
    let mut current = Files {
        exe: exe.clone(),
        ..Default::default()
    };
    let count = |files: &Files| {
        let (profiles, skipped) = files.profiles.export(true);
        assert_eq!(skipped, 0);
        profiles.len()
    };
    let reload = || {
        let (mut files, error) = load_files(&path);
        assert!(error.is_none());
        files.exe = exe.clone();
        migration::init(dir);
        files
    };
    migration::init(dir);
    for (index, name) in ["generic/sample.yaml", "archives/bundle-in-zip.zip"]
        .into_iter()
        .enumerate()
    {
        let input = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/migration")
            .join(name);
        let scan = migration::handle(FeatureCommand::new(
            "migration",
            "scan",
            RequestEnvelope::new(format!("migration-{index}"), None, 1),
            serde_json::json!({"path":input}),
        ));
        assert!(scan.ok, "{:?}", scan.diagnostics);
        let preview = migration::preview_native(&current, false, false).unwrap();
        let id = preview["plan"]["token"].as_u64().unwrap();
        let bundle = migration::prepare_native_apply(&current, id, false, false).unwrap();
        let mut after = current.clone();
        after.profiles = after.profiles.restore(bundle.profiles, dir, &exe).unwrap();
        assert!(count(&after) > count(&current));
        persist(&path, &after).unwrap();
        migration::commit_native_apply(&after).unwrap();
        let loaded = reload();
        assert_eq!(count(&loaded), count(&after));
        if index == 0 {
            current = loaded;
            continue;
        }
        let previous = migration::undo_native(&loaded, id).unwrap();
        persist(&path, &previous).unwrap();
        migration::commit_undo().unwrap();
        let restored = reload();
        assert_eq!(count(&restored), 1);
        let before = current.profiles.export(true).0;
        let saved = restored.profiles.export(true).0;
        assert_eq!(saved[0].name, before[0].name);
        assert_eq!(saved[0].active, before[0].active);
        assert_eq!(saved[0].config, before[0].config);
        assert!(migration::snapshot()["undo"].is_null());
    }
}

#[test]
#[ignore = "requires packaged Concord"]
fn live_saved_port_is_used_at_next_start() {
    use std::net::{TcpListener, TcpStream};
    let dir = tempfile::tempdir().unwrap();
    let port = TcpListener::bind(("127.0.0.1", 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let path = dir.path().join("files.json");
    let mut files = Files {
        yaml: dir.path().join("profile.yaml"),
        ..Default::default()
    };
    std::fs::write(
        &files.yaml,
        "allow-lan: true\nbind-address: '*'\nmixed-port: 8888\nrules: ['MATCH,REJECT']\n",
    )
    .unwrap();
    files
        .prefs
        .apply(Change::MixedPort(std::num::NonZeroU16::new(port)));
    files.prefs.fallback = false;
    persist(&path, &files).unwrap();
    let (mut loaded, problem) = load_files(&path);
    assert!(problem.is_none());
    loaded.exe = std::env::var_os("CLASHLITE_TEST_EXE").unwrap().into();
    let core = crate::core::Core::start(&loaded, dir.path()).unwrap();
    assert_eq!(core.http_port, Some(port));
    TcpStream::connect(("127.0.0.1", port)).unwrap();
}
