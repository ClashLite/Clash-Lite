//! Android application crate mounting Clash Lite's shared NSH UI.
//!
//! Built as an `rlib` consumed by `nsh-cli`'s generated Android `cdylib`
//! runner (`nsh::ui_sets!` + `nsh::main!`). Never define `nsh::main!` here.
//! On non-Android targets only a lightweight `#[native_module]` stub of
//! `AndroidApp` is compiled so `nsh-cli`'s host `describe` binary and
//! workspace checks stay fast and isolated without Android dependencies.

// Shared `src/ui/` contains desktop-only helpers that are unused on Android.
#![cfg_attr(target_os = "android", allow(dead_code))]

use nsh_core::prelude::*;

#[cfg(target_os = "android")]
#[path = "../../../src/ui/mod.rs"]
pub mod ui;

/// UI set entry discovered by `nsh-cli`'s `describe` program and linked into
/// the generated Android `cdylib`.
#[native_module("clashlite/android")]
fn clashlite_android_module(registry: &mut Registry) {
    registry.register::<AndroidApp>();
}

/// Root component referenced by `nsh.json` (`"root": "AndroidApp"`).
#[cfg(target_os = "android")]
#[component]
pub fn AndroidApp() -> impl IntoElement {
    let _ = clashlite_android_ffi::ensure_service_started();
    ui::mobile_app()
}

/// Host stub so `nsh-cli`'s `describe` binary and workspace desktop checks
/// compile without Android dependencies.
#[cfg(not(target_os = "android"))]
#[component]
pub fn AndroidApp() -> impl IntoElement {
    view()
}
