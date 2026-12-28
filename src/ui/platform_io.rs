//! File picker helpers shared across desktop and Android shells.
//!
//! Desktop builds delegate directly to `nsh_core::file_dialog()`. Android
//! delegates document import/export to `FilePickerActivity` (Storage Access
//! Framework `ACTION_OPEN_DOCUMENT` / `ACTION_CREATE_DOCUMENT`).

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

/// Saves UTF-8 text to a user-selected file (desktop save dialog or Android SAF).
/// Returns `Ok(true)` when written, `Ok(false)` when cancelled.
#[cfg(not(target_os = "android"))]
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

#[cfg(target_os = "android")]
fn mime_for_exts(exts: &[&str]) -> &'static str {
    if exts.len() == 1 && exts[0].eq_ignore_ascii_case("json") {
        "application/json"
    } else if exts
        .iter()
        .all(|e| matches!(e.to_ascii_lowercase().as_str(), "txt" | "log"))
    {
        "text/plain"
    } else if exts.iter().all(|e| {
        matches!(
            e.to_ascii_lowercase().as_str(),
            "png" | "jpg" | "jpeg" | "webp" | "bmp" | "ico"
        )
    }) {
        "image/*"
    } else {
        "*/*"
    }
}

#[cfg(target_os = "android")]
async fn android_open_mime(mime: &'static str) -> Result<Option<PathBuf>, String> {
    let generation = clashlite::platform::android::begin_file_picker();
    if clashlite::platform::android::open_document(generation, mime).is_err() {
        clashlite::platform::android::on_file_picker_result(generation, false, String::new());
        return Err(clashlite::i18n::t().files.picker_io.into());
    }
    let (tx, rx) = async_channel::bounded(1);
    std::thread::spawn(move || {
        let res = clashlite::platform::android::wait_file_picker(
            generation,
            std::time::Duration::from_secs(120),
        );
        let _ = tx.send_blocking(res);
    });
    match rx.recv().await.map_err(|e| e.to_string())?? {
        Some(path) => Ok(Some(PathBuf::from(path))),
        None => Ok(None),
    }
}

#[cfg(target_os = "android")]
pub(super) async fn open_file(_title: Option<&str>) -> Result<Option<PathBuf>, String> {
    android_open_mime("*/*").await
}

#[cfg(target_os = "android")]
pub(super) async fn open_file_filtered(
    _title: &str,
    _filter_name: &str,
    exts: &'static [&'static str],
) -> Result<Option<PathBuf>, String> {
    android_open_mime(mime_for_exts(exts)).await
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
    Err("Use save_text_file or SAF export on Android".into())
}

#[cfg(target_os = "android")]
pub(super) async fn export_staged_file(
    default_name: &str,
    exts: &'static [&'static str],
    staging: PathBuf,
) -> Result<bool, String> {
    let generation = clashlite::platform::android::begin_file_picker();
    if clashlite::platform::android::create_document(
        generation,
        default_name,
        mime_for_exts(exts),
        &staging,
    )
    .is_err()
    {
        let _ = std::fs::remove_file(&staging);
        clashlite::platform::android::on_file_picker_result(generation, false, String::new());
        return Err(clashlite::i18n::t().files.picker_io.into());
    }
    let (tx, rx) = async_channel::bounded(1);
    std::thread::spawn(move || {
        let res = clashlite::platform::android::wait_file_picker(
            generation,
            std::time::Duration::from_secs(120),
        );
        let _ = std::fs::remove_file(&staging);
        let _ = tx.send_blocking(res);
    });
    match rx.recv().await.map_err(|e| e.to_string())?? {
        Some(_) => Ok(true),
        None => Ok(false),
    }
}

#[cfg(target_os = "android")]
pub(super) async fn save_text_file(
    _title: &str,
    default_name: &str,
    _filter_name: &str,
    exts: &'static [&'static str],
    _default_ext: &str,
    text: String,
) -> Result<bool, String> {
    let base_dir = clashlite::platform::android::data_dir()
        .map(|d| d.join("exports"))
        .ok_or_else(|| "Android data directory unavailable".to_owned())?;
    std::fs::create_dir_all(&base_dir).map_err(|e| e.to_string())?;
    let staging = base_dir.join(format!("{}-{default_name}", std::process::id()));
    std::fs::write(&staging, text).map_err(|e| e.to_string())?;
    export_staged_file(default_name, exts, staging).await
}
