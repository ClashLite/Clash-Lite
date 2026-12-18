use super::*;
pub(super) fn save_state(path: &Path, files: &Files, view: &mut Status) {
    view.prefs = files.prefs;
    view.save_failed = persist(path, files).is_err();
}

pub(super) fn persist(path: &Path, files: &Files) -> std::io::Result<()> {
    let dir = path.parent().unwrap();
    std::fs::create_dir_all(dir)?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    #[cfg(unix)]
    let protected;
    #[cfg(unix)]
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
