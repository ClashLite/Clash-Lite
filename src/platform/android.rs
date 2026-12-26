//! Android platform bridge for Clash Lite.
//!
//! Pure configuration and data helpers compile on all targets so host unit tests
//! can verify them. JNI calls are gated to `target_os = "android"` and cache a
//! `GlobalRef` to `app.clashlite.android.AndroidBridge` via the application
//! `ClassLoader` so background Rust threads never hit `FindClass` failures.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Paths supplied by the Android `Application` context at startup.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AndroidPaths {
    pub data_dir: PathBuf,
    pub native_lib_dir: PathBuf,
    pub bundled_geo_dir: PathBuf,
}

/// Installed application entry returned for per-app VPN routing.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstalledApp {
    pub package: String,
    pub label: String,
    #[serde(default)]
    pub system: bool,
}

/// Parameters forwarded to `ClashLiteVpnService`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VpnConfig {
    pub mixed_port: u16,
    pub mtu: u16,
    pub per_app_enable: bool,
    pub per_app_whitelist: bool,
    pub per_app_packages: Vec<String>,
}

impl VpnConfig {
    /// Clamps MTU into Android VPN safe bounds (`1280..=9000`).
    pub fn clamped_mtu(&self) -> u16 {
        self.mtu.clamp(1280, 9000)
    }

    /// Generates `hev-socks5-tunnel` YAML pointing at Concord's local mixed port.
    pub fn tproxy_yaml(&self) -> String {
        let mtu = self.clamped_mtu();
        let port = self.mixed_port;
        format!(
            "tunnel:\n\
             \x20 mtu: {mtu}\n\
             \x20 ipv4: 172.19.0.1\n\
             \x20 ipv6: 'fdfe:dcba:9876::1'\n\
             socks5:\n\
             \x20 port: {port}\n\
             \x20 address: 127.0.0.1\n\
             \x20 udp: 'udp'\n\
             misc:\n\
             \x20 task-stack-size: 81920\n\
             \x20 connect-timeout: 5000\n\
             \x20 read-write-timeout: 60000\n\
             \x20 log-level: warn\n"
        )
    }
}

/// Parses the JSON array returned by `AndroidBridge.listInstalledApps`.
pub fn parse_installed_apps(json: &str) -> Vec<InstalledApp> {
    serde_json::from_str(json).unwrap_or_default()
}

/// Returns `true` only once per process, replacing desktop file-lock single
/// instance checks inside an Android application process.
pub fn primary_once() -> bool {
    use std::sync::atomic::{AtomicBool, Ordering};
    static CLAIMED: AtomicBool = AtomicBool::new(false);
    !CLAIMED.swap(true, Ordering::SeqCst)
}

#[cfg(target_os = "android")]
mod jni_bridge {
    use super::*;
    use jni::{
        JNIEnv, JavaVM,
        objects::{GlobalRef, JClass, JObject, JString, JValue},
    };
    use std::sync::OnceLock;

    struct BridgeState {
        vm: JavaVM,
        class: GlobalRef,
        app_ctx: GlobalRef,
    }

    static BRIDGE: OnceLock<Result<BridgeState, String>> = OnceLock::new();

    /// Initializes and caches `app.clashlite.android.AndroidBridge` using the
    /// application `ClassLoader`. Safe to call multiple times (idempotent).
    pub fn init() -> Result<(), String> {
        let res = BRIDGE.get_or_init(|| {
            let android = ndk_context::android_context();
            let vm_ptr: *mut jni::sys::JavaVM = android.vm().cast();
            let ctx_ptr: jni::sys::jobject = android.context().cast();
            if vm_ptr.is_null() || ctx_ptr.is_null() {
                return Err("ndk-context is not initialized".into());
            }
            // SAFETY: `ndk-context` is initialized by NSH before any app code runs,
            // and the VM and application `Context` global ref live for the process.
            let vm = unsafe { JavaVM::from_raw(vm_ptr) }.map_err(|e| e.to_string())?;
            let (class, app_ctx) = {
                let mut env = vm.attach_current_thread().map_err(|e| e.to_string())?;
                // SAFETY: `ctx_ptr` is the live application `Context` global reference owned by NSH.
                let ctx_borrow = unsafe { JObject::from_raw(ctx_ptr) };
                let app_ctx = env.new_global_ref(&ctx_borrow).map_err(|e| e.to_string())?;
                // Do not let `JObject::from_raw` delete the caller-owned global reference.
                let _ = ctx_borrow.into_raw();

                let loader = env
                    .call_method(
                        app_ctx.as_obj(),
                        "getClassLoader",
                        "()Ljava/lang/ClassLoader;",
                        &[],
                    )
                    .map_err(|e| clear_err(&mut env, e))?
                    .l()
                    .map_err(|e| e.to_string())?;
                let name = env
                    .new_string("app.clashlite.android.AndroidBridge")
                    .map_err(|e| e.to_string())?;
                let cls_obj = env
                    .call_method(
                        &loader,
                        "loadClass",
                        "(Ljava/lang/String;)Ljava/lang/Class;",
                        &[JValue::Object(&name)],
                    )
                    .map_err(|e| clear_err(&mut env, e))?
                    .l()
                    .map_err(|e| e.to_string())?;
                let class = env.new_global_ref(cls_obj).map_err(|e| e.to_string())?;
                (class, app_ctx)
            };
            Ok(BridgeState { vm, class, app_ctx })
        });
        res.as_ref().map(|_| ()).map_err(Clone::clone)
    }

    fn clear_err(env: &mut JNIEnv<'_>, err: jni::errors::Error) -> String {
        if env.exception_check().unwrap_or(false) {
            let _ = env.exception_clear();
        }
        err.to_string()
    }

    pub fn with_bridge<R>(
        f: impl FnOnce(&mut JNIEnv<'_>, &JClass<'_>, &JObject<'_>) -> Result<R, String>,
    ) -> Result<R, String> {
        init()?;
        let state = BRIDGE
            .get()
            .and_then(|r| r.as_ref().ok())
            .ok_or_else(|| "Android bridge unavailable".to_owned())?;
        let mut env = state
            .vm
            .attach_current_thread()
            .map_err(|e| e.to_string())?;
        let cls_obj = env
            .new_local_ref(state.class.as_obj())
            .map_err(|e| e.to_string())?;
        let cls = JClass::from(cls_obj);
        let ctx = env
            .new_local_ref(state.app_ctx.as_obj())
            .map_err(|e| e.to_string())?;
        f(&mut env, &cls, &ctx)
    }

    fn get_string_result(
        env: &mut JNIEnv<'_>,
        cls: &JClass<'_>,
        ctx: &JObject<'_>,
        method: &str,
    ) -> Result<String, String> {
        let obj = env
            .call_static_method(
                cls,
                method,
                "(Landroid/content/Context;)Ljava/lang/String;",
                &[JValue::Object(ctx)],
            )
            .map_err(|e| clear_err(env, e))?
            .l()
            .map_err(|e| e.to_string())?;
        if obj.is_null() {
            return Err(format!("{method} returned null"));
        }
        let s: String = env
            .get_string(&JString::from(obj))
            .map_err(|e| e.to_string())?
            .into();
        Ok(s)
    }

    pub fn paths() -> Result<AndroidPaths, String> {
        with_bridge(|env, cls, ctx| {
            let data = get_string_result(env, cls, ctx, "getDataDir")?;
            let native = get_string_result(env, cls, ctx, "getNativeLibDir")?;
            let data_dir = PathBuf::from(data);
            let bundled_geo_dir = data_dir.join("geo_bundled");
            Ok(AndroidPaths {
                data_dir,
                native_lib_dir: PathBuf::from(native),
                bundled_geo_dir,
            })
        })
    }

    pub fn extract_bundled_geo(dest_dir: &std::path::Path) -> Result<(), String> {
        std::fs::create_dir_all(dest_dir).map_err(|e| e.to_string())?;
        with_bridge(|env, cls, ctx| {
            for line in include_str!("../../scripts/geodata.lock").lines() {
                let mut fields = line.split_whitespace();
                let (Some(name), Some(expected)) = (fields.next(), fields.next()) else {
                    continue;
                };
                let asset = env
                    .new_string(format!("geo/{name}"))
                    .map_err(|e| e.to_string())?;
                let dest = env
                    .new_string(dest_dir.join(name).to_string_lossy().as_ref())
                    .map_err(|e| e.to_string())?;
                let sha = env.new_string(expected).map_err(|e| e.to_string())?;
                let ok = env
                    .call_static_method(
                        cls,
                        "extractAssetIfNeeded",
                        "(Landroid/content/Context;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)Z",
                        &[
                            JValue::Object(ctx),
                            JValue::Object(&asset),
                            JValue::Object(&dest),
                            JValue::Object(&sha),
                        ],
                    )
                    .map_err(|e| clear_err(env, e))?
                    .z()
                    .map_err(|e| e.to_string())?;
                if !ok {
                    return Err(format!("Failed to extract geo/{name}"));
                }
            }
            Ok(())
        })
    }

    pub fn vpn_prepared() -> bool {
        with_bridge(|env, cls, ctx| {
            env.call_static_method(
                cls,
                "isVpnPrepared",
                "(Landroid/content/Context;)Z",
                &[JValue::Object(ctx)],
            )
            .map_err(|e| clear_err(env, e))?
            .z()
            .map_err(|e| e.to_string())
        })
        .unwrap_or(false)
    }

    /// Returns a `GlobalRef` to the `VpnService.prepare` `Intent` when consent is
    /// still required, or `Ok(None)` when permission is already granted.
    pub fn prepare_vpn_intent() -> Result<Option<GlobalRef>, String> {
        with_bridge(|env, cls, ctx| {
            let intent = env
                .call_static_method(
                    cls,
                    "prepareVpnIntent",
                    "(Landroid/content/Context;)Landroid/content/Intent;",
                    &[JValue::Object(ctx)],
                )
                .map_err(|e| clear_err(env, e))?
                .l()
                .map_err(|e| e.to_string())?;
            if intent.is_null() {
                Ok(None)
            } else {
                env.new_global_ref(intent)
                    .map(Some)
                    .map_err(|e| e.to_string())
            }
        })
    }

    pub fn request_vpn_permission() -> Result<(), String> {
        with_bridge(|env, cls, ctx| {
            env.call_static_method(
                cls,
                "requestVpnPermission",
                "(Landroid/content/Context;)V",
                &[JValue::Object(ctx)],
            )
            .map_err(|e| clear_err(env, e))?;
            Ok(())
        })
    }

    pub fn start_vpn_service(cfg: &VpnConfig) -> Result<(), String> {
        with_bridge(|env, cls, ctx| {
            let arr = env
                .new_object_array(
                    cfg.per_app_packages.len() as i32,
                    "java/lang/String",
                    JObject::null(),
                )
                .map_err(|e| e.to_string())?;
            for (idx, pkg) in cfg.per_app_packages.iter().enumerate() {
                let s = env.new_string(pkg).map_err(|e| e.to_string())?;
                env.set_object_array_element(&arr, idx as i32, s)
                    .map_err(|e| e.to_string())?;
            }
            let arr_obj = JObject::from(arr);
            env.call_static_method(
                cls,
                "startVpnService",
                "(Landroid/content/Context;IIZZ[Ljava/lang/String;)V",
                &[
                    JValue::Object(ctx),
                    JValue::Int(i32::from(cfg.mixed_port)),
                    JValue::Int(i32::from(cfg.clamped_mtu())),
                    JValue::Bool(u8::from(cfg.per_app_enable)),
                    JValue::Bool(u8::from(cfg.per_app_whitelist)),
                    JValue::Object(&arr_obj),
                ],
            )
            .map_err(|e| clear_err(env, e))?;
            Ok(())
        })
    }

    pub fn stop_vpn_service() -> Result<(), String> {
        with_bridge(|env, cls, ctx| {
            env.call_static_method(
                cls,
                "stopVpnService",
                "(Landroid/content/Context;)V",
                &[JValue::Object(ctx)],
            )
            .map_err(|e| clear_err(env, e))?;
            Ok(())
        })
    }

    pub fn update_notification(title: &str, subtitle: &str) -> Result<(), String> {
        with_bridge(|env, cls, ctx| {
            let t = env.new_string(title).map_err(|e| e.to_string())?;
            let sub = env.new_string(subtitle).map_err(|e| e.to_string())?;
            env.call_static_method(
                cls,
                "updateNotification",
                "(Landroid/content/Context;Ljava/lang/String;Ljava/lang/String;)V",
                &[
                    JValue::Object(ctx),
                    JValue::Object(&t),
                    JValue::Object(&sub),
                ],
            )
            .map_err(|e| clear_err(env, e))?;
            Ok(())
        })
    }

    pub fn read_clipboard_text() -> Option<String> {
        with_bridge(|env, cls, ctx| get_string_result(env, cls, ctx, "readClipboardText")).ok()
    }

    pub fn open_url(url: &str) -> Result<(), String> {
        with_bridge(|env, cls, ctx| {
            let u = env.new_string(url).map_err(|e| e.to_string())?;
            env.call_static_method(
                cls,
                "openUrl",
                "(Landroid/content/Context;Ljava/lang/String;)V",
                &[JValue::Object(ctx), JValue::Object(&u)],
            )
            .map_err(|e| clear_err(env, e))?;
            Ok(())
        })
    }

    pub fn list_installed_apps() -> Vec<InstalledApp> {
        with_bridge(|env, cls, ctx| get_string_result(env, cls, ctx, "listInstalledApps"))
            .map(|json| parse_installed_apps(&json))
            .unwrap_or_default()
    }
}

#[cfg(target_os = "android")]
pub use jni_bridge::{
    extract_bundled_geo, init as init_bridge, list_installed_apps, open_url, paths,
    prepare_vpn_intent, read_clipboard_text, request_vpn_permission, start_vpn_service,
    stop_vpn_service, update_notification, vpn_prepared,
};

#[cfg(not(target_os = "android"))]
pub fn open_url(_url: &str) -> Result<(), String> {
    Ok(())
}

#[cfg(not(target_os = "android"))]
pub fn vpn_prepared() -> bool {
    false
}

#[cfg(not(target_os = "android"))]
pub fn start_vpn_service(_cfg: &VpnConfig) -> Result<(), String> {
    Err("Android VPN is unavailable on this platform".into())
}

#[cfg(not(target_os = "android"))]
pub fn stop_vpn_service() -> Result<(), String> {
    Ok(())
}

#[cfg(not(target_os = "android"))]
pub fn update_notification(_title: &str, _subtitle: &str) -> Result<(), String> {
    Ok(())
}

#[cfg(not(target_os = "android"))]
pub fn read_clipboard_text() -> Option<String> {
    None
}

#[cfg(not(target_os = "android"))]
pub fn list_installed_apps() -> Vec<InstalledApp> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vpn_config_clamps_mtu_and_formats_tproxy_yaml() {
        let low = VpnConfig {
            mixed_port: 7890,
            mtu: 500,
            per_app_enable: false,
            per_app_whitelist: false,
            per_app_packages: Vec::new(),
        };
        assert_eq!(low.clamped_mtu(), 1280);
        let yaml = low.tproxy_yaml();
        assert!(yaml.contains("mtu: 1280\n"));
        assert!(yaml.contains("port: 7890\n"));
        assert!(yaml.contains("address: 127.0.0.1\n"));
        assert!(yaml.contains("udp: 'udp'\n"));

        let high = VpnConfig { mtu: 12000, ..low };
        assert_eq!(high.clamped_mtu(), 9000);
    }

    #[test]
    fn parses_installed_apps_json_safely() {
        let apps = parse_installed_apps(
            r#"[{"package":"com.example.a","label":"App A","system":false},{"package":"com.android.sys","label":"Sys"}]"#,
        );
        assert_eq!(apps.len(), 2);
        assert_eq!(apps[0].package, "com.example.a");
        assert!(!apps[0].system);
        assert!(parse_installed_apps("not-json").is_empty());
    }
}
