//! Android service runtime used by the Compose host.
//! No UI toolkit is linked when this crate is built with the default features.

pub mod api;
mod exit;
#[cfg(any(target_os = "android", test))]
mod geo_asset;
mod profiles;
#[cfg(any(target_os = "android", test))]
mod run_files;

#[cfg(target_os = "android")]
use clashlite::{delay_cache, network, platform, service, session};
#[cfg(target_os = "android")]
use jni::{
    JNIEnv,
    objects::{JByteArray, JClass, JObject, JString},
    sys::jboolean,
};
#[cfg(target_os = "android")]
use std::sync::OnceLock;

/// Bootstraps the background service thread once per Android process.
/// Idempotent across Activity recreation and orientation changes.
#[cfg(target_os = "android")]
pub fn ensure_service_started() -> Result<(), String> {
    start_for_locale(None)
}

#[cfg(target_os = "android")]
static STARTED: OnceLock<Result<(), String>> = OnceLock::new();

#[cfg(target_os = "android")]
fn start_for_locale(language: Option<clashlite::i18n::Language>) -> Result<(), String> {
    STARTED
        .get_or_init(|| {
            platform::android::init_bridge()?;
            let paths = platform::android::paths()?;
            std::fs::create_dir_all(&paths.data_dir).map_err(|_| "storage".to_owned())?;
            platform::android::set_data_dir(&paths.data_dir);
            run_files::cleanup(&paths.data_dir);
            clashlite::backup::mobile::cleanup(&paths.data_dir);
            clashlite::features::enhance::install_android_worker(&paths.native_lib_dir);
            let vpn_cfg = platform::android::load_vpn_settings(&paths.data_dir);
            let _ = platform::android::set_auto_connect_on_boot(vpn_cfg.auto_connect_boot);
            platform::android::extract_bundled_geo(&paths.bundled_geo_dir)?;
            let exe = paths.native_lib_dir.join("libconcord.so");
            delay_cache::init(&paths.data_dir);
            session::install(paths.data_dir.clone(), false, true);
            // Traffic samples continue even while the UI is detached.
            let notification =
                std::cell::RefCell::new(platform::android::VpnNotification::default());
            let last_update = std::cell::RefCell::new(None::<(bool, bool, String)>);
            let exit_probe = std::cell::RefCell::new(api::exit_probe::ExitProbe::default());
            let tx = service::start_with_paths(
                paths.data_dir,
                exe,
                paths.bundled_geo_dir,
                language,
                move |status| {
                    let connected = status.phase == service::Phase::Running && status.network.tun();
                    let rate = status.rate;
                    if clashlite::IS_RELEASE {
                        use clashlite::{preferences::UpdateChannel, updater::State};
                        let enabled = status.prefs.auto_update_check;
                        let preview = status.prefs.update_channel == UpdateChannel::Beta;
                        let version = match status.update.as_ref() {
                            State::Available(p) | State::Ready(p)
                                if enabled && (status.update_prompt || status.update_confirm) =>
                                    p.version.as_str(),
                            _ => "",
                        };
                        // Do not cross JNI or allocate per traffic sample.
                        let mut last = last_update.borrow_mut();
                        if !matches!(&*last, Some((a, b, v)) if (*a, *b, v.as_str()) == (enabled, preview, version))
                            && platform::android::app_update_status(enabled, preview, version).is_ok()
                        {
                            *last = Some((enabled, preview, version.to_owned()));
                        }
                    }
                    session::note_status(status);
                    let mut notification = notification.borrow_mut();
                    if !connected {
                        *notification = Default::default();
                        *exit_probe.borrow_mut() = Default::default();
                        return;
                    }
                    let Some(rate) = rate else {
                        return;
                    };
                    let groups = session::groups();
                    let node = groups
                        .as_ref()
                        .and_then(|snapshot| api::selected_exit(snapshot, snapshot.mode));
                    // Reuse the notification's exit and the service's sample clock.
                    // No Activity, timer or second controller is needed after a tile start.
                    if let (Some(snapshot), Some(name)) = (groups.as_ref(), node.as_deref()) {
                        let status = session::status();
                        if let Some(active) = status.library.cards.iter().find(|c| c.active)
                            && let Some(probe) = exit_probe.borrow_mut().next(&status, active.id, snapshot, name)
                        {
                            session::send(probe);
                        }
                    }
                    let node = node.as_deref().map(str::trim).filter(|s| !s.is_empty());
                    notification.publish(
                        std::time::Instant::now(),
                        node,
                        rate.down,
                        rate.up,
                        |title, subtitle| {
                            platform::android::update_notification(title, subtitle).is_ok()
                        },
                    );
                },
                session::note_groups,
                session::note_flows,
                session::note_core_logs,
                session::note_quit,
            );
            session::bind_commands(tx);
            Ok(())
        })
        .clone()
}

/// Only a cold :vpn process needs a separate query. A live manager owns its own timer.
#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_clashlite_android_NativeBridge_nativeBackgroundUpdate(
    mut env: JNIEnv<'_>,
    _cls: JClass<'_>,
    cache: JString<'_>,
    preview: jboolean,
) -> jni::sys::jstring {
    if !clashlite::IS_RELEASE || STARTED.get().is_some() {
        return std::ptr::null_mut();
    }
    let Ok(dir) = env.get_string(&cache).map(String::from) else {
        return std::ptr::null_mut();
    };
    clashlite::updater::background_version(std::path::Path::new(&dir), preview != 0)
        .filter(|_| STARTED.get().is_none())
        .and_then(|version| env.new_string(version).ok())
        .map_or(std::ptr::null_mut(), JString::into_raw)
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_clashlite_android_RustRuntime_start(
    mut env: JNIEnv<'_>,
    _cls: JClass<'_>,
    app: JObject<'_>,
    chinese: jboolean,
) -> jboolean {
    if app.is_null() {
        return 0;
    }
    let language = clashlite::i18n::Language::fixed(if chinese != 0 { "zh-CN" } else { "en" });
    // A language change may reattach to an already running VPN.
    clashlite::i18n::apply(language, []);
    platform::android::init_from_service(&mut env, &app)
        .and_then(|()| start_for_locale(Some(language)))
        .is_ok() as jboolean
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_clashlite_android_RustRuntime_exchange(
    mut env: JNIEnv<'_>,
    _cls: JClass<'_>,
    input: JString<'_>,
) -> jni::sys::jstring {
    let value = match env.get_string(&input) {
        Ok(s) => String::from(s),
        Err(_) => return std::ptr::null_mut(),
    };
    env.new_string(api::exchange(&value))
        .map(|s| s.into_raw())
        .unwrap_or(std::ptr::null_mut())
}

// 仅接受 UI 裁剪后的灰度正方形，单帧不超过 196 KiB。空串表示继续扫描。
#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_clashlite_android_RustRuntime_scanQr(
    env: JNIEnv<'_>,
    _cls: JClass<'_>,
    input: JByteArray<'_>,
    side: jni::sys::jint,
) -> jni::sys::jstring {
    if !(96..=448).contains(&side) || env.get_array_length(&input).ok() != Some(side * side) {
        return std::ptr::null_mut();
    }
    let Ok(pixels) = env.convert_byte_array(&input) else {
        return std::ptr::null_mut();
    };
    let text = clashlite::qr::decode_luma(side as usize, side as usize, &pixels)
        .and_then(api::qr_draft)
        .unwrap_or_default();
    env.new_string(text)
        .map(|s| s.into_raw())
        .unwrap_or(std::ptr::null_mut())
}

/// Only the Android asset extractor calls this, before validating the raw digest.
#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_clashlite_android_NativeBridge_nativeExpandGeo(
    mut env: JNIEnv<'_>,
    _cls: JClass<'_>,
    path: JString<'_>,
) -> jboolean {
    let Ok(value) = env.get_string(&path) else {
        return 0;
    };
    let path = std::path::PathBuf::from(String::from(value));
    let Some(dir) = platform::android::data_dir() else {
        return 0;
    };
    if path.parent() != Some(platform::android::bundled_geo_dir(dir).as_path())
        || !matches!(
            path.file_name().and_then(|v| v.to_str()),
            Some("GeoSite.dat.tmp" | "Country.mmdb.tmp")
        )
    {
        return 0;
    }
    geo_asset::expand_temp(&path).is_ok() as jboolean
}

/// The standalone launcher loads this entry without starting the JVM, UI or VPN.
#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "C" fn clashlite_android_enhance_worker() {
    clashlite::features::enhance::worker_boot();
}

/// Called only from the already loaded Concord owner in the VPN process.
#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_clashlite_android_NativeBridge_nativeOnEmbeddedStopped(
    _env: JNIEnv<'_>,
    _cls: JClass<'_>,
    generation: i64,
) {
    platform::android::EmbeddedCore::note_stopped(generation);
}

/// Called from `app.clashlite.android.NativeBridge.nativeOnVpnStarted`.
#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_clashlite_android_NativeBridge_nativeOnVpnStarted(
    mut env: JNIEnv<'_>,
    _cls: JClass<'_>,
    generation: i64,
    ok: jboolean,
    error: JString<'_>,
) {
    let msg = env.get_string(&error).map(String::from).unwrap_or_default();
    network::android::on_vpn_started(generation as u64, ok != 0, msg);
}

/// Called from `app.clashlite.android.NativeBridge.nativeOnVpnStopped`.
#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_clashlite_android_NativeBridge_nativeOnVpnStopped(
    mut env: JNIEnv<'_>,
    _cls: JClass<'_>,
    generation: i64,
    reason: JString<'_>,
) {
    let msg = env
        .get_string(&reason)
        .map(String::from)
        .unwrap_or_default();
    network::android::on_vpn_stopped(generation as u64, &msg);
}

/// Called from `app.clashlite.android.NativeBridge.nativeOnVpnPermissionResult`.
#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_clashlite_android_NativeBridge_nativeOnVpnPermissionResult(
    _env: JNIEnv<'_>,
    _cls: JClass<'_>,
    generation: i64,
    granted: jboolean,
) {
    network::android::on_vpn_permission_result(generation as u64, granted != 0);
}

/// Route automation through the same service queue as the power button.
#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_clashlite_android_NativeBridge_nativeConnectVpn(
    _env: JNIEnv<'_>,
    _cls: JClass<'_>,
    reconnect: jboolean,
) -> jboolean {
    // The library can be mapped before the session and command queue exist.
    if !matches!(STARTED.get(), Some(Ok(()))) {
        return 0;
    }
    let status = session::status();
    let active = status.network.tun();
    if !clashlite::commands::can_toggle(&status, "tun", active) {
        return 0;
    }
    if let Some(msg) = network::android::connect_command(active, reconnect != 0) {
        session::send(msg);
    }
    1
}

/// Called from `app.clashlite.android.NativeBridge.nativeToggleVpnFromTile`.
#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_clashlite_android_NativeBridge_nativeToggleVpnFromTile(
    _env: JNIEnv<'_>,
    _cls: JClass<'_>,
) {
    if !matches!(STARTED.get(), Some(Ok(()))) {
        return;
    }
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
    generation: i64,
    ok: jboolean,
    path: JString<'_>,
) {
    let resolved = env.get_string(&path).map(String::from).unwrap_or_default();
    platform::android::on_file_picker_result(generation as u64, ok != 0, resolved);
}

/// The private notification activity requests navigation, never a proxy change.
#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_clashlite_android_NativeBridge_nativeUiState(
    _env: JNIEnv<'_>,
    _cls: JClass<'_>,
    visible: jboolean,
    nodes: jboolean,
) {
    if visible == 0 {
        api::catalog::clear();
    }
    session::set_mobile_visibility(visible != 0);
    if visible == 0 {
        api::timeline::release();
        api::links::release();
        api::archives::release();
        api::config_check::release();
        api::node_editor::release();
        api::enhance::release();
        api::document::release();
        api::scope::release();
        api::checks::release();
        api::diagnosis::release();
        if session::status().bandwidth.running {
            session::send(clashlite::service::Message::Bandwidth(None));
        }
    }
    if nodes != 0 {
        session::show_page(clashlite::preferences::Page::Proxy);
    } else if visible != 0 {
        session::ask_show();
    }
}

#[cfg(target_os = "android")]
#[used]
static JNI_KEEP_UI_STATE: extern "system" fn(JNIEnv<'_>, JClass<'_>, jboolean, jboolean) =
    Java_app_clashlite_android_NativeBridge_nativeUiState;

// Keep Android callbacks reachable when the FFI cdylib is linked with LTO.
#[cfg(target_os = "android")]
#[used]
static JNI_KEEP_STARTED: extern "system" fn(JNIEnv<'_>, JClass<'_>, i64, jboolean, JString<'_>) =
    Java_app_clashlite_android_NativeBridge_nativeOnVpnStarted;
#[cfg(target_os = "android")]
#[used]
static JNI_KEEP_STOPPED: extern "system" fn(JNIEnv<'_>, JClass<'_>, i64, JString<'_>) =
    Java_app_clashlite_android_NativeBridge_nativeOnVpnStopped;
#[cfg(target_os = "android")]
#[used]
static JNI_KEEP_PERM: extern "system" fn(JNIEnv<'_>, JClass<'_>, i64, jboolean) =
    Java_app_clashlite_android_NativeBridge_nativeOnVpnPermissionResult;
#[cfg(target_os = "android")]
#[used]
static JNI_KEEP_CONNECT: extern "system" fn(JNIEnv<'_>, JClass<'_>, jboolean) -> jboolean =
    Java_app_clashlite_android_NativeBridge_nativeConnectVpn;
#[cfg(target_os = "android")]
#[used]
static JNI_KEEP_TILE: extern "system" fn(JNIEnv<'_>, JClass<'_>) =
    Java_app_clashlite_android_NativeBridge_nativeToggleVpnFromTile;
#[cfg(target_os = "android")]
#[used]
static JNI_KEEP_PICKER: extern "system" fn(JNIEnv<'_>, JClass<'_>, i64, jboolean, JString<'_>) =
    Java_app_clashlite_android_NativeBridge_nativeOnFilePickerResult;
