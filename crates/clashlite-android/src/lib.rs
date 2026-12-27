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
use clashlite::{delay_cache, network, platform, service, session};
#[cfg(target_os = "android")]
use nsh::jni::{
    JNIEnv,
    objects::{JClass, JString},
    sys::jboolean,
};
#[cfg(target_os = "android")]
use std::sync::OnceLock;

#[cfg(target_os = "android")]
#[path = "../../../src/ui/mod.rs"]
pub mod ui;

/// UI set entry discovered by `nsh-cli`'s `describe` program and linked into
/// the generated Android `cdylib`.
#[native_module("clashlite/android")]
fn clashlite_android_module(registry: &mut Registry) {
    registry.register::<AndroidApp>();
}

/// Bootstraps the background service thread once per Android process.
/// Idempotent across Activity recreation and orientation changes.
#[cfg(target_os = "android")]
fn ensure_service_started() {
    static STARTED: OnceLock<()> = OnceLock::new();
    STARTED.get_or_init(|| {
        if !platform::android::primary_once() {
            return;
        }
        let _ = platform::android::init_bridge();
        let Ok(paths) = platform::android::paths() else {
            return;
        };
        let _ = std::fs::create_dir_all(&paths.data_dir);
        platform::android::set_data_dir(&paths.data_dir);
        let vpn_cfg = platform::android::load_vpn_settings(&paths.data_dir);
        let _ = platform::android::set_auto_connect_on_boot(vpn_cfg.auto_connect_boot);
        let _ = platform::android::extract_bundled_geo(&paths.bundled_geo_dir);
        let exe = paths.native_lib_dir.join("libconcord.so");
        delay_cache::init(&paths.data_dir);
        session::install(paths.data_dir.clone(), false, true);
        network::android::register_stop_callback(|_reason| {
            session::send(service::Message::Network(network::Mode::Local));
        });
        let tx = service::start_with_paths(
            paths.data_dir,
            exe,
            paths.bundled_geo_dir,
            session::note_status,
            session::note_groups,
            session::note_flows,
            session::note_core_logs,
            session::note_quit,
        );
        session::bind_commands(tx);
    });
}

/// Root component referenced by `nsh.json` (`"root": "AndroidApp"`).
#[cfg(target_os = "android")]
#[component]
pub fn AndroidApp() -> impl IntoElement {
    ensure_service_started();
    ui::mobile_app()
}

/// Host stub so `nsh-cli`'s `describe` binary and workspace desktop checks
/// compile without Android dependencies.
#[cfg(not(target_os = "android"))]
#[component]
pub fn AndroidApp() -> impl IntoElement {
    view()
}

/// Called from `app.clashlite.android.NativeBridge.nativeOnVpnStarted`.
#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_clashlite_android_NativeBridge_nativeOnVpnStarted(
    mut env: JNIEnv<'_>,
    _cls: JClass<'_>,
    ok: jboolean,
    error: JString<'_>,
) {
    let msg = env.get_string(&error).map(String::from).unwrap_or_default();
    network::android::on_vpn_started(ok != 0, msg);
}

/// Called from `app.clashlite.android.NativeBridge.nativeOnVpnStopped`.
#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_clashlite_android_NativeBridge_nativeOnVpnStopped(
    mut env: JNIEnv<'_>,
    _cls: JClass<'_>,
    reason: JString<'_>,
) {
    let msg = env
        .get_string(&reason)
        .map(String::from)
        .unwrap_or_default();
    network::android::on_vpn_stopped(&msg);
}

/// Called from `app.clashlite.android.NativeBridge.nativeOnVpnPermissionResult`.
#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_clashlite_android_NativeBridge_nativeOnVpnPermissionResult(
    _env: JNIEnv<'_>,
    _cls: JClass<'_>,
    granted: jboolean,
) {
    network::android::on_vpn_permission_result(granted != 0);
}

/// Called from `app.clashlite.android.NativeBridge.nativeToggleVpnFromTile`.
#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_clashlite_android_NativeBridge_nativeToggleVpnFromTile(
    _env: JNIEnv<'_>,
    _cls: JClass<'_>,
) {
    let status = session::status();
    if let Some(msg) = clashlite::commands::command("tun", &status) {
        session::send(msg);
    }
}

/// Called from `app.clashlite.android.NativeBridge.nativeOnFilePickerResult`.
#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_clashlite_android_NativeBridge_nativeOnFilePickerResult(
    mut env: JNIEnv<'_>,
    _cls: JClass<'_>,
    ok: jboolean,
    path: JString<'_>,
) {
    let resolved = env.get_string(&path).map(String::from).unwrap_or_default();
    platform::android::on_file_picker_result(ok != 0, resolved);
}

// Keep JNI symbols rooted against dead-code stripping when linked into
// `nsh-cli`'s generated cdylib wrapper.
#[cfg(target_os = "android")]
#[used]
static JNI_KEEP_STARTED: extern "system" fn(JNIEnv<'_>, JClass<'_>, jboolean, JString<'_>) =
    Java_app_clashlite_android_NativeBridge_nativeOnVpnStarted;
#[cfg(target_os = "android")]
#[used]
static JNI_KEEP_STOPPED: extern "system" fn(JNIEnv<'_>, JClass<'_>, JString<'_>) =
    Java_app_clashlite_android_NativeBridge_nativeOnVpnStopped;
#[cfg(target_os = "android")]
#[used]
static JNI_KEEP_PERM: extern "system" fn(JNIEnv<'_>, JClass<'_>, jboolean) =
    Java_app_clashlite_android_NativeBridge_nativeOnVpnPermissionResult;
#[cfg(target_os = "android")]
#[used]
static JNI_KEEP_TILE: extern "system" fn(JNIEnv<'_>, JClass<'_>) =
    Java_app_clashlite_android_NativeBridge_nativeToggleVpnFromTile;
#[cfg(target_os = "android")]
#[used]
static JNI_KEEP_PICKER: extern "system" fn(JNIEnv<'_>, JClass<'_>, jboolean, JString<'_>) =
    Java_app_clashlite_android_NativeBridge_nativeOnFilePickerResult;
