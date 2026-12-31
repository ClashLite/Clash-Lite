//! File dialogs for the desktop NSH application.

use std::path::PathBuf;

use nsh_core::prelude::{FileFilter, file_dialog};

pub(super) async fn open_file(title: Option<&str>) -> Result<Option<PathBuf>, String> {
    let mut dialog = file_dialog();
    if let Some(title) = title {
        dialog = dialog.title(title);
    }
    dialog.open_file().await.map_err(|e| e.to_string())
}

pub(super) async fn open_file_filtered(
    title: &str,
    filter_name: &str,
    exts: &'static [&'static str],
) -> Result<Option<PathBuf>, String> {
    file_dialog()
        .title(title)
        .filter(FileFilter::new(filter_name, exts.iter().copied()))
        .open_file()
        .await
        .map_err(|e| e.to_string())
}

pub(super) async fn open_folder(title: Option<&str>) -> Result<Option<PathBuf>, String> {
    let mut dialog = file_dialog();
    if let Some(title) = title {
        dialog = dialog.title(title);
    }
    dialog.open_folder().await.map_err(|e| e.to_string())
}

pub(super) async fn save_file(
    title: &str,
    default_name: &str,
    filter_name: &str,
    exts: &'static [&'static str],
) -> Result<Option<PathBuf>, String> {
    file_dialog()
        .title(title)
        .file_name(default_name)
        .filter(FileFilter::new(filter_name, exts.iter().copied()))
        .save_file()
        .await
        .map_err(|e| e.to_string())
}

/// Saves UTF-8 text to a user-selected file.
/// Returns `Ok(true)` when written, `Ok(false)` when cancelled.
pub(super) async fn save_text_file(
    title: &str,
    default_name: &str,
    filter_name: &str,
    exts: &'static [&'static str],
    default_ext: &str,
    text: String,
) -> Result<bool, String> {
    let Some(mut path) = save_file(title, default_name, filter_name, exts).await? else {
        return Ok(false);
    };
    if path.extension().is_none() {
        path.set_extension(default_ext);
    }
    std::fs::write(&path, text)
        .map(|()| true)
        .map_err(|e| e.to_string())
}
