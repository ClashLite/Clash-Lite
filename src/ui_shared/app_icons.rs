//! Shared native application bundle icon helpers for desktop frontends.
//!
//! Currently extracts macOS `.app` bundle icons via `lite_app_icon` linked
//! from `src/ui/macos.m` (always compiled into `libclashlite_macos.a`).

#[cfg(target_os = "macos")]
use std::{
    ffi::{CString, c_char, c_void},
    path::Path,
};

#[cfg(target_os = "macos")]
unsafe extern "C" {
    fn lite_app_icon(
        path: *const c_char,
        size: u32,
        out_rgba: *mut *mut u8,
        out_w: *mut u32,
        out_h: *mut u32,
    ) -> i32;
    fn lite_ui_free(ptr: *mut c_void);
}

/// Collapse nested helper executables (e.g. Chrome/Electron Helpers inside
/// `Contents/Frameworks/.../*.app`) to the outermost enclosing `.app` bundle.
pub fn outermost_app_bundle(path: &str) -> Option<&str> {
    if !path.starts_with('/') || path.contains('\0') {
        return None;
    }
    let mut current = 0;
    for part in path.split('/') {
        let end = current + part.len();
        if part.len() > 4 && part[part.len() - 4..].eq_ignore_ascii_case(".app") {
            return Some(&path[..end]);
        }
        current = end + 1;
    }
    None
}

/// Load a macOS `.app` bundle icon as RGBA pixels at `size × size`.
/// Returns `None` for bare CLI binaries or non-macOS targets.
#[cfg(target_os = "macos")]
pub fn load_app_icon_rgba(path: &str, size: u32) -> Option<(u32, u32, Vec<u8>)> {
    let bundle = outermost_app_bundle(path)?;
    if !Path::new(bundle).is_dir() {
        return None;
    }
    let c_path = CString::new(bundle).ok()?;
    let mut ptr: *mut u8 = std::ptr::null_mut();
    let mut width = 0u32;
    let mut height = 0u32;
    // SAFETY: outputs are valid stack pointers; returned buffer is owned and freed below.
    let ok = unsafe { lite_app_icon(c_path.as_ptr(), size, &mut ptr, &mut width, &mut height) };
    if ok != 1 || ptr.is_null() || width == 0 || height == 0 {
        return None;
    }
    let len = (width as usize)
        .checked_mul(height as usize)?
        .checked_mul(4)?;
    // SAFETY: `lite_app_icon` allocated `width * height * 4` bytes.
    let pixels = unsafe { std::slice::from_raw_parts(ptr, len) }.to_vec();
    // SAFETY: matches allocation freed by `lite_ui_free`.
    unsafe { lite_ui_free(ptr.cast()) };
    Some((width, height, pixels))
}

#[cfg(not(target_os = "macos"))]
pub fn load_app_icon_rgba(_path: &str, _size: u32) -> Option<(u32, u32, Vec<u8>)> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outermost_bundle_collapses_helpers_and_skips_cli() {
        assert_eq!(
            outermost_app_bundle(
                "/Applications/Google Chrome.app/Contents/Frameworks/Google Chrome Framework.framework/Versions/120/Helpers/Google Chrome Helper.app/Contents/MacOS/Google Chrome Helper"
            ),
            Some("/Applications/Google Chrome.app")
        );
        assert_eq!(outermost_app_bundle("/usr/bin/curl"), None);
        assert_eq!(outermost_app_bundle("relative/path.app/bin"), None);
    }
}
