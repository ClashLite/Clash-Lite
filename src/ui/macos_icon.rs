use std::{
    ffi::{CString, c_char, c_void},
    path::Path,
};

type Key = (String, String);
type Image = Option<(u32, u32, Vec<u8>)>;

unsafe extern "C" {
    fn lite_app_icon(
        path: *const c_char,
        size: u32,
        out_rgba: *mut *mut u8,
        out_w: *mut u32,
        out_h: *mut u32,
    ) -> i32;
    fn lite_ui_free(ptr: *mut c_void);
    fn lite_set_dock_visible(visible: i32, activate: i32);
    fn lite_set_tray_speed(
        icon_state: i32,
        icon_rgba: *const u8,
        icon_w: u32,
        icon_h: u32,
        up_line: *const c_char,
        down_line: *const c_char,
    );
}

pub(super) fn set_dock_visible(visible: bool, activate: bool) {
    if cfg!(test) {
        return;
    }
    // SAFETY: scalar flags only; Objective-C side dispatches onto the main queue.
    unsafe { lite_set_dock_visible(i32::from(visible), i32::from(activate)) };
}

pub(super) fn set_tray_speed(icon: super::icons::TrayIcon, lines: Option<(&str, &str)>) {
    if cfg!(test) {
        return;
    }
    let state = icon as i32;
    let pixels = icon.pixels();
    let (icon_w, icon_h) = pixels.dimensions();
    let ptr = pixels.as_ptr();
    match lines {
        Some((up, down)) => {
            let Ok(up) = CString::new(up) else { return };
            let Ok(down) = CString::new(down) else { return };
            // SAFETY: pointers and lengths are valid for the synchronous FFI copy.
            unsafe {
                lite_set_tray_speed(state, ptr, icon_w, icon_h, up.as_ptr(), down.as_ptr());
            }
        }
        None => {
            // SAFETY: NULL strings restore the plain status bar icon.
            unsafe {
                lite_set_tray_speed(
                    state,
                    ptr,
                    icon_w,
                    icon_h,
                    std::ptr::null(),
                    std::ptr::null(),
                );
            }
        }
    }
}

// Collapse nested helper executables (e.g. Chrome/Electron Helpers inside
// Contents/Frameworks/.../*.app) to the outermost enclosing .app bundle.
pub(super) fn outermost_app_bundle(path: &str) -> Option<&str> {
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

pub(super) fn load(path: &str) -> Image {
    // Only extract icons for .app bundles so bare CLI binaries keep falling back
    // to site/brand icons instead of generic Unix executable icons.
    let bundle = outermost_app_bundle(path)?;
    if !Path::new(bundle).is_dir() {
        return None;
    }
    let c_path = CString::new(bundle).ok()?;
    let mut ptr: *mut u8 = std::ptr::null_mut();
    let mut width = 0u32;
    let mut height = 0u32;
    // SAFETY: outputs are valid stack pointers; returned buffer is owned and freed below.
    let ok = unsafe { lite_app_icon(c_path.as_ptr(), 48, &mut ptr, &mut width, &mut height) };
    if ok != 1 || ptr.is_null() || width == 0 || height == 0 {
        return None;
    }
    let len = (width as usize)
        .checked_mul(height as usize)?
        .checked_mul(4)?;
    // SAFETY: lite_app_icon allocated width * height * 4 bytes.
    let pixels = unsafe { std::slice::from_raw_parts(ptr, len) }.to_vec();
    // SAFETY: matches calloc inside lite_app_icon.
    unsafe { lite_ui_free(ptr.cast()) };
    Some((width, height, pixels))
}

pub(super) fn resolve(key: &Key, snapshot: &[(u32, u32, String, String)]) -> Image {
    let (name, hint) = key;
    if !hint.is_empty()
        && let Some(img) = load(hint)
    {
        return Some(img);
    }
    let mut matched: Option<&str> = None;
    for (_, _, exe, full) in snapshot {
        if exe.to_lowercase() != *name {
            continue;
        }
        let Some(bundle) = outermost_app_bundle(full) else {
            continue;
        };
        if let Some(prev) = matched
            && prev != bundle
        {
            return None;
        }
        matched = Some(bundle);
    }
    matched.and_then(load)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_outermost_bundle_and_rejects_bare_binaries() {
        assert_eq!(
            outermost_app_bundle(
                "/Applications/Google Chrome.app/Contents/Frameworks/Google Chrome Framework.framework/Helpers/Google Chrome Helper.app/Contents/MacOS/Google Chrome Helper"
            ),
            Some("/Applications/Google Chrome.app")
        );
        assert_eq!(
            outermost_app_bundle("/Applications/Safari.app"),
            Some("/Applications/Safari.app")
        );
        assert_eq!(outermost_app_bundle("/usr/bin/curl"), None);
        assert_eq!(outermost_app_bundle("relative/App.app"), None);
    }

    #[test]
    fn loads_system_finder_icon() {
        let finder = "/System/Library/CoreServices/Finder.app";
        if Path::new(finder).is_dir() {
            let (w, h, pixels) = load(finder).expect("Finder icon");
            assert_eq!((w, h), (48, 48));
            assert_eq!(pixels.len(), 48 * 48 * 4);
            assert!(pixels.iter().any(|&b| b != 0));
        }
    }
}
