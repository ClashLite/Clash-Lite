//! File picker helpers shared across desktop and Android shells.
//!
//! Desktop builds delegate directly to `nsh_core::file_dialog()`. Android
//! does not expose desktop file dialogs, so callers receive `Err("unsupported")`
//! cleanly until SAF document picking is wired in.

use std::path::PathBuf;

#[cfg(not(target_os = "android"))]
use nsh_core::prelude::{FileFilter, file_dialog};

#[cfg(not(target_os = "android"))]
pub(super) async fn open_file(title: Option<&str>) -> Result<Option<PathBuf>, String> {
    let mut dialog = file_dialog();
    if let Some(title) = title {
        dialog = dialog.title(title);
    }
    dialog.open_file().await.map_err(|e| e.to_string())
}

#[cfg(not(target_os = "android"))]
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

#[cfg(not(target_os = "android"))]
pub(super) async fn open_folder(title: Option<&str>) -> Result<Option<PathBuf>, String> {
    let mut dialog = file_dialog();
    if let Some(title) = title {
        dialog = dialog.title(title);
    }
    dialog.open_folder().await.map_err(|e| e.to_string())
}

#[cfg(not(target_os = "android"))]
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

#[cfg(target_os = "android")]
pub(super) async fn open_file(_title: Option<&str>) -> Result<Option<PathBuf>, String> {
    Err("File picker is not yet supported on Android".into())
}

#[cfg(target_os = "android")]
pub(super) async fn open_file_filtered(
    _title: &str,
    _filter_name: &str,
    _exts: &'static [&'static str],
) -> Result<Option<PathBuf>, String> {
    Err("File picker is not yet supported on Android".into())
}

#[cfg(target_os = "android")]
pub(super) async fn open_folder(_title: Option<&str>) -> Result<Option<PathBuf>, String> {
    Err("Folder picker is not yet supported on Android".into())
}

#[cfg(target_os = "android")]
pub(super) async fn save_file(
    _title: &str,
    _default_name: &str,
    _filter_name: &str,
    _exts: &'static [&'static str],
) -> Result<Option<PathBuf>, String> {
    Err("Save dialog is not yet supported on Android".into())
}
