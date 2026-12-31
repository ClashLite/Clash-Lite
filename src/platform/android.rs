//! Android platform bridge for Clash Lite.
//!
//! Pure configuration and data helpers compile on all targets so host unit tests
//! can verify them. JNI calls are gated to `target_os = "android"` and cache a
//! `GlobalRef` to `app.clashlite.android.AndroidBridge` via the application
//! `ClassLoader` so background Rust threads never hit `FindClass` failures.

mod apps;
pub mod progress;

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Service-owned, independent of UI frame scheduling. Failed sends may be retried.
#[derive(Default)]
pub struct VpnNotification {
    sent: Option<(Instant, String, String)>,
}

impl VpnNotification {
    pub fn publish(
        &mut self,
        now: Instant,
        node: Option<&str>,
        down: u64,
        up: u64,
        send: impl FnOnce(&str, &str) -> bool,
    ) {
        if self
            .sent
            .as_ref()
            .is_some_and(|(at, _, _)| now.duration_since(*at) < Duration::from_millis(950))
        {
            return;
        }
        let mut title = String::from("Clash Lite");
        if let Some(name) = node {
            let name: String = name.chars().filter(|c| !c.is_control()).take(60).collect();
            if !name.trim().is_empty() {
                title.push_str(" · ");
                title.push_str(name.trim());
            }
        }
        let speed = |n: u64| {
            if n < 1024 {
                format!("{n} B/s")
            } else {
                crate::bandwidth::speed(n)
            }
        };
        let subtitle = format!("↓ {}  ↑ {}", speed(down), speed(up));
        if self.sent.as_ref().is_some_and(|(at, t, s)| {
            t == &title && s == &subtitle && now.duration_since(*at) < Duration::from_secs(15)
        }) {
            return;
        }
        if send(&title, &subtitle) {
            self.sent = Some((now, title, subtitle));
        }
    }
}

#[cfg(target_os = "android")]
pub(crate) struct HttpResponse {
    pub status: i32,
    pub body: tempfile::NamedTempFile,
    pub headers: tempfile::NamedTempFile,
}

/// Use a fresh pair of app-private files for every request, including retries.
#[cfg(target_os = "android")]
pub(crate) fn request(
    url: &str,
    proxy_port: Option<u16>,
    direct: bool,
    user_agent: &str,
    timeout: u32,
    limit: usize,
    transfer: Option<progress::Kind>,
) -> Result<HttpResponse, &'static str> {
    let dir = data_dir().ok_or(crate::i18n::t().subscription.io)?;
    let temp =
        || tempfile::NamedTempFile::new_in(dir).map_err(|_| crate::i18n::t().subscription.io);
    let body = temp()?;
    let headers = temp()?;
    let _watch = transfer.map(|kind| progress::watch(kind, body.path(), headers.path(), limit));
    let status = http_get(
        url,
        proxy_port,
        direct,
        user_agent,
        timeout,
        limit,
        body.path(),
        headers.path(),
    )
    .map_err(|_| crate::i18n::t().subscription.network)?;
    Ok(HttpResponse {
        status,
        body,
        headers,
    })
}

const VPN_SETTINGS_FILE: &str = "android_vpn.json";

/// Persisted Android VPN parameters (MTU and per-app routing).
/// Stored separately in `android_vpn.json` so desktop `Preferences` stays `Copy`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AndroidVpnSettings {
    pub mtu: u16,
    pub per_app_enable: bool,
    pub per_app_whitelist: bool,
    pub per_app_packages: Vec<String>,
    pub auto_connect_boot: bool,
}

impl Default for AndroidVpnSettings {
    fn default() -> Self {
        Self {
            mtu: 1500,
            per_app_enable: false,
            per_app_whitelist: false,
            per_app_packages: Vec::new(),
            auto_connect_boot: false,
        }
    }
}

impl AndroidVpnSettings {
    /// 仅应用新的接管范围。旧版界面同时提交 MTU，新版只在网络设置中修改它。
    pub fn apply_app_scope(
        &mut self,
        enabled: bool,
        include: bool,
        packages: Vec<String>,
        legacy_mtu: Option<u16>,
    ) -> Result<(), &'static str> {
        if enabled && include && packages.is_empty() {
            return Err("empty_allowlist");
        }
        if legacy_mtu.is_some_and(|n| !(1280..=9000).contains(&n))
            || packages.len() > 1024
            || packages.iter().any(|name| {
                name.is_empty()
                    || name.len() > 255
                    || !name
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'_')
            })
        {
            return Err("invalid");
        }
        self.per_app_enable = enabled;
        self.per_app_whitelist = include;
        self.per_app_packages = packages;
        if let Some(mtu) = legacy_mtu {
            self.mtu = mtu;
        }
        Ok(())
    }

    /// Legacy selector shares the same lookup and placeholder handling.
    pub fn matching_apps(
        &self,
        list: Vec<InstalledApp>,
        search: &str,
        include_system: bool,
        exact: impl FnOnce(&str) -> Option<InstalledApp>,
    ) -> Vec<InstalledApp> {
        self.app_rows(&list, search, include_system, exact)
            .into_iter()
            .map(|(row, _)| row.into_owned())
            .collect()
    }

    /// Clamps MTU into Android VPN safe bounds (`1280..=9000`).
    pub fn clamped_mtu(&self) -> u16 {
        self.mtu.clamp(1280, 9000)
    }

    /// Returns a canonical copy with clamped MTU and sorted, deduplicated non-empty package names.
    pub fn normalized(&self) -> Self {
        let mut pkgs: Vec<String> = self
            .per_app_packages
            .iter()
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
            .collect();
        pkgs.sort();
        pkgs.dedup();
        Self {
            mtu: self.clamped_mtu(),
            per_app_enable: self.per_app_enable,
            per_app_whitelist: self.per_app_whitelist,
            per_app_packages: pkgs,
            auto_connect_boot: self.auto_connect_boot,
        }
    }
}

static ANDROID_DATA_DIR: OnceLock<PathBuf> = OnceLock::new();

pub fn bundled_geo_dir(files: &Path) -> PathBuf {
    files.join("geo_bundled")
}

/// Records the Android application private `filesDir` once per process.
pub fn set_data_dir(dir: &Path) {
    let _ = ANDROID_DATA_DIR.set(dir.to_path_buf());
}

/// Returns the recorded Android application private `filesDir`, if initialized.
pub fn data_dir() -> Option<&'static Path> {
    ANDROID_DATA_DIR.get().map(PathBuf::as_path)
}

/// Keep the existing Android-only preference separate from the shared card layout.
pub fn minimal_home(dir: &Path) -> bool {
    dir.join("minimal-home").is_file()
}

pub fn set_minimal_home(dir: &Path, enabled: bool) -> std::io::Result<()> {
    let path = dir.join("minimal-home");
    if enabled {
        std::fs::write(path, b"1")
    } else {
        match std::fs::remove_file(path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            result => result,
        }
    }
}

/// Only a genuinely new install may use the all-app default. A truncated
/// allowlist or missing mode must never turn into an all-app tunnel.
pub fn read_vpn_settings(dir: &Path) -> Result<AndroidVpnSettings, &'static str> {
    let path = dir.join(VPN_SETTINGS_FILE);
    let bytes = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Default::default()),
        Err(_) => return Err("storage"),
    };
    let invalid = "scope_invalid";
    // The original NSH serializer also wrote all three scope fields. Do
    // not let serde defaults silently change a missing allow/deny bit.
    let object: serde_json::Value = serde_json::from_slice(&bytes).map_err(|_| invalid)?;
    if ["per_app_enable", "per_app_whitelist", "per_app_packages"]
        .iter()
        .any(|name| object.get(name).is_none())
    {
        return Err(invalid);
    }
    let raw: AndroidVpnSettings = serde_json::from_slice(&bytes).map_err(|_| invalid)?;
    let mut normalized = raw.normalized();
    let names = std::mem::take(&mut normalized.per_app_packages);
    if names.is_empty() && raw.per_app_enable && raw.per_app_whitelist {
        // Valid NSH drafts may have an empty include list. Keep the guard
        // and its dedicated error when a connection is requested.
        return Ok(normalized);
    }
    normalized
        .apply_app_scope(raw.per_app_enable, raw.per_app_whitelist, names, None)
        .map_err(|_| invalid)?;
    Ok(normalized)
}

pub fn blocked_vpn_settings() -> AndroidVpnSettings {
    AndroidVpnSettings {
        per_app_enable: true,
        per_app_whitelist: true,
        ..Default::default()
    }
}

/// A legacy read-only caller cannot report an error. An empty include
/// list blocks establishment until the owner explicitly saves a scope.
pub fn load_vpn_settings(dir: &Path) -> AndroidVpnSettings {
    read_vpn_settings(dir).unwrap_or_else(|_| blocked_vpn_settings())
}

/// Atomically persists normalized Android VPN settings to `dir/android_vpn.json`.
pub fn save_vpn_settings(dir: &Path, settings: &AndroidVpnSettings) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let normalized = settings.normalized();
    let bytes = serde_json::to_vec_pretty(&normalized).map_err(|e| e.to_string())?;
    let dest = dir.join(VPN_SETTINGS_FILE);
    let tmp = dir.join(format!("{VPN_SETTINGS_FILE}.tmp"));
    std::fs::write(&tmp, bytes).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &dest).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        e.to_string()
    })
}

/// Only files copied into this app's picker cache belong to us.
pub fn picked_document_name<'a>(path: &'a Path, files: Option<&Path>) -> Option<&'a str> {
    let dir = files?.parent()?.join("cache/picked");
    let file = path.file_name()?.to_str()?;
    let label = crate::subscriptions::picked_label(path, file);
    (path.parent() == Some(dir.as_path()) && label != file).then_some(label)
}

pub fn discard_picked_document(path: &Path) {
    if picked_document_name(path, data_dir()).is_some() {
        let _ = std::fs::remove_file(path);
    }
}

#[derive(Default)]
struct PickerState {
    expired: bool,
    generation: u64,
    result: Option<Result<Option<String>, String>>,
}

struct FilePickerWaiter {
    state: Mutex<PickerState>,
    changed: Condvar,
}

impl FilePickerWaiter {
    fn new() -> Self {
        Self {
            state: Mutex::new(PickerState::default()),
            changed: Condvar::new(),
        }
    }

    fn begin(&self) -> u64 {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.generation = st.generation.wrapping_add(1);
        st.expired = false;
        let previous = st.result.take();
        self.changed.notify_all();
        let generation = st.generation;
        drop(st);
        if let Some(Ok(Some(path))) = previous {
            discard_picked_document(Path::new(&path));
        }
        generation
    }

    fn complete(&self, generation: u64, result: Result<Option<String>, String>) {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if st.generation != generation || st.expired {
            drop(st);
            if let Ok(Some(path)) = result {
                discard_picked_document(Path::new(&path));
            }
            return;
        }
        if st.result.is_some() {
            return;
        }
        st.result = Some(result);
        self.changed.notify_all();
    }

    fn wait(&self, generation: u64, timeout: Duration) -> Result<Option<String>, String> {
        let deadline = Instant::now() + timeout;
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if st.generation != generation {
                return Ok(None);
            }
            if let Some(res) = st.result.take() {
                return res;
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if st.expired || remaining.is_zero() {
                st.expired = true;
                return Err(crate::i18n::t().files.picker_timeout.into());
            }
            st = self
                .changed
                .wait_timeout(st, remaining)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
    }
}

static PICKER_WAITER: OnceLock<FilePickerWaiter> = OnceLock::new();

fn picker_waiter() -> &'static FilePickerWaiter {
    PICKER_WAITER.get_or_init(FilePickerWaiter::new)
}

/// Begins waiting for the Android SAF `FilePickerActivity` callback.
pub fn begin_file_picker() -> u64 {
    picker_waiter().begin()
}

/// Waits up to `timeout` for `FilePickerActivity` to finish.
pub fn wait_file_picker(generation: u64, timeout: Duration) -> Result<Option<String>, String> {
    picker_waiter().wait(generation, timeout)
}

/// Invoked from JNI when `FilePickerActivity` returns a picked path or completes a save.
pub fn on_file_picker_result(generation: u64, ok: bool, path: String) {
    picker_waiter().complete(generation, picker_result(ok, path));
}

fn picker_result(ok: bool, path: String) -> Result<Option<String>, String> {
    let files = &crate::i18n::t().files;
    match (ok, path.as_str()) {
        (true, s) if !s.trim().is_empty() => Ok(Some(path)),
        (false, "") => Ok(None),
        (false, "large") => Err(files.picker_large.into()),
        _ => Err(files.picker_io.into()),
    }
}

#[test]
fn picker_distinguishes_cancel_from_malformed_success_and_io() {
    let files = &crate::i18n::t().files;
    assert_eq!(picker_result(false, String::new()), Ok(None));
    for (ok, value, reason) in [
        (true, "", files.picker_io),
        (false, "large", files.picker_large),
        (false, "io", files.picker_io),
    ] {
        assert_eq!(picker_result(ok, value.to_owned()).unwrap_err(), reason);
    }
}

/// Paths supplied by the Android `Application` context at startup.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AndroidPaths {
    pub data_dir: PathBuf,
    pub native_lib_dir: PathBuf,
    pub bundled_geo_dir: PathBuf,
}

#[derive(Debug, PartialEq, Eq)]
pub enum PackageIdentity {
    Unique,
    Shared,
    Unknown,
}

impl PackageIdentity {
    fn from_status(status: i32) -> Option<Self> {
        match status {
            1 => Some(Self::Unique),
            2 => Some(Self::Shared),
            3 => Some(Self::Unknown),
            _ => None,
        }
    }
}

/// Installed application entry returned for per-app VPN routing.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstalledApp {
    pub package: String,
    pub label: String,
    #[serde(default)]
    pub system: bool,
    #[serde(default)]
    pub shared_uid: bool,
}

/// A configured package can be on a different page, a system app or absent from
/// the current Android user. Keep unavailable assignments removable without
/// ever using their display names to infer identity.
pub fn selected_apps(
    catalog: &[InstalledApp],
    packages: &[String],
    text: &str,
    mut exact: impl FnMut(&str) -> Option<InstalledApp>,
) -> Vec<(InstalledApp, bool)> {
    let needle = text.trim().to_lowercase();
    packages
        .iter()
        .filter_map(|package| {
            let app = catalog
                .iter()
                .find(|p| p.package == *package)
                .cloned()
                .or_else(|| exact(package).filter(|p| p.package == *package));
            let missing = app.is_none();
            let row = app.unwrap_or_else(|| InstalledApp::unavailable(package));
            (needle.is_empty()
                || package.to_lowercase().contains(&needle)
                || row.label.to_lowercase().contains(&needle))
            .then_some((row, missing))
        })
        .collect()
}

#[test]
fn selected_packages_resolve_names_outside_first_page_and_survive_uninstall() {
    let row = |n| InstalledApp {
        package: format!("app.qa.package{n}"),
        label: "合成测试".into(),
        system: n == 71,
        shared_uid: n == 72,
    };
    let mut apps = (0..73).map(row).collect::<Vec<_>>();
    let keys = vec![row(71).package, row(72).package, row(73).package];
    let results = selected_apps(&apps, &keys, "合成", |_| None);
    assert_eq!(results, [(row(71), false), (row(72), false)]);
    let exact = selected_apps(&apps, &keys, "PACKAGE73", |_| Some(row(74)));
    assert_eq!(exact.len(), 1);
    assert!(exact[0].1);
    assert_eq!(exact[0].0.package, keys[2]);
    apps.pop();
    let removed = selected_apps(&apps, &keys, "", |_| None);
    assert!(removed[1].1);
    let restored = selected_apps(&apps, &keys, "package72", |_| Some(row(72)));
    assert_eq!(restored, [(row(72), false)]);
}

#[cfg(any(target_os = "android", test))]
fn parse_exact_app(package: &str, json: &str) -> Option<(InstalledApp, PackageIdentity)> {
    #[derive(Deserialize)]
    struct Entry {
        identity: i32,
        #[serde(flatten)]
        app: InstalledApp,
    }
    let Entry { identity, mut app } = serde_json::from_str(json).ok()?;
    let owner = PackageIdentity::from_status(identity)?;
    if app.package != package || package.is_empty() {
        return None;
    }
    app.shared_uid = owner == PackageIdentity::Shared;
    Some((app.clean_label(), owner))
}

#[test]
fn exact_vpn_result_survives_prefix_matches_and_removal() {
    let alpha = "app.qa.alpha";
    let entry = |name: &str| InstalledApp {
        package: name.into(),
        label: "测试应用".into(),
        system: false,
        shared_uid: false,
    };
    let mut prefs = AndroidVpnSettings::default();
    let list = prefs.matching_apps(vec![entry("app.qa.alpha2")], alpha, false, |name| {
        Some(entry(name))
    });
    assert_eq!(list.len(), 2);
    assert_eq!(list[0].package, alpha);
    let list = prefs.matching_apps(list, "测试", false, |_| None);
    assert_eq!(list.len(), 2);
    let list = prefs.matching_apps(list, alpha, false, |_| panic!("already present"));
    assert_eq!(list.len(), 2);
    prefs.per_app_packages.push(alpha.into());
    let removed = prefs.matching_apps(vec![], "", false, |_| panic!("empty search"));
    assert_eq!(removed[0].package, alpha);
    assert_eq!(removed[0].label, alpha);
    prefs.per_app_packages.clear();
    assert!(
        prefs
            .matching_apps(vec![], alpha, false, |_| None)
            .is_empty()
    );
}

#[test]
fn exact_label_and_uid_require_the_requested_package() {
    let name = "org.fixture.app";
    for (status, owner) in [
        (1, PackageIdentity::Unique),
        (2, PackageIdentity::Shared),
        (3, PackageIdentity::Unknown),
    ] {
        let json =
            serde_json::json!({"identity":status,"package":name,"label":"测试应用","system":true})
                .to_string();
        let (app, found) = parse_exact_app(name, &json).unwrap();
        assert_eq!(found, owner);
        assert_eq!(app.label, "测试应用");
        assert!(app.system);
        assert_eq!(app.shared_uid, status == 2);
        assert!(parse_exact_app("org.fixture.other", &json).is_none());
    }
    for value in [
        "",
        "{}",
        r#"{"package":"org.fixture.app","identity":0,"label":"Removed"}"#,
    ] {
        assert!(parse_exact_app(name, value).is_none());
    }
}

/// Parameters forwarded to `ClashLiteVpnService`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VpnConfig {
    pub mixed_port: u16,
    pub ipv6: bool,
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
        let ipv6 = if self.ipv6 {
            "  ipv6: 'fdfe:dcba:9876::1'\n"
        } else {
            ""
        };
        format!(
            "tunnel:\n\
             \x20 mtu: {mtu}\n\
             \x20 ipv4: 172.19.0.1\n\
             {ipv6}socks5:\n\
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
    serde_json::from_str::<Vec<InstalledApp>>(json)
        .unwrap_or_default()
        .into_iter()
        .map(InstalledApp::clean_label)
        .collect()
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

    /// A bound service supplies its application context from a Java thread.
    /// Retain only global references and get the class from that thread's loader.
    pub fn init_from_service(env: &mut JNIEnv<'_>, app: &JObject<'_>) -> Result<(), String> {
        let result = BRIDGE.get_or_init(|| {
            let vm = env.get_java_vm().map_err(|e| clear_err(env, e))?;
            let app_ctx = env.new_global_ref(app).map_err(|e| clear_err(env, e))?;
            let bridge = env
                .find_class("app/clashlite/android/AndroidBridge")
                .map_err(|e| clear_err(env, e))?;
            let class = env.new_global_ref(bridge).map_err(|e| clear_err(env, e))?;
            Ok(BridgeState { vm, class, app_ctx })
        });
        result.as_ref().map(|_| ()).map_err(Clone::clone)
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

    pub fn probe_http(
        url: &str,
        port: Option<u16>,
        follow: bool,
        bytes: i32,
        cancelled: &std::sync::atomic::AtomicBool,
    ) -> Result<String, String> {
        let errors = &crate::i18n::t().probes;
        if port == Some(0) {
            return Err(errors.connect_failed.into());
        }
        let result = with_bridge(|env, cls, _ctx| {
            let url = env.new_string(url).map_err(|e| e.to_string())?;
            let job = env
                .call_static_method(
                    cls,
                    "newProbe",
                    "(Ljava/lang/String;IZI)Lapp/clashlite/android/NetworkProbe;",
                    &[
                        JValue::Object(&url),
                        JValue::Int(i32::from(port.unwrap_or(0))),
                        JValue::Bool(follow.into()),
                        JValue::Int(bytes),
                    ],
                )
                .and_then(|v| v.l())
                .map_err(|e| clear_err(env, e))?;
            loop {
                let stop = cancelled.load(std::sync::atomic::Ordering::Relaxed);
                let value = env
                    .call_method(
                        &job,
                        "poll",
                        "(Z)Ljava/lang/String;",
                        &[JValue::Bool(stop.into())],
                    )
                    .and_then(|v| v.l())
                    .map_err(|e| clear_err(env, e))?;
                if !value.is_null() {
                    let text: String = env
                        .get_string(&JString::from(value))
                        .map_err(|e| e.to_string())?
                        .into();
                    return Ok(text);
                }
            }
        });
        match result.as_deref() {
            Ok("timeout") => Err(errors.timeout.into()),
            Ok("failed" | "cancelled") | Err(_) => Err(errors.connect_failed.into()),
            _ => result,
        }
    }

    pub fn paths() -> Result<AndroidPaths, String> {
        with_bridge(|env, cls, ctx| {
            let data = get_string_result(env, cls, ctx, "getDataDir")?;
            let native = get_string_result(env, cls, ctx, "getNativeLibDir")?;
            let data_dir = PathBuf::from(data);
            let bundled_geo_dir = super::bundled_geo_dir(&data_dir);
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

    pub fn request_vpn_permission(generation: u64) -> Result<(), String> {
        with_bridge(|env, cls, ctx| {
            env.call_static_method(
                cls,
                "requestVpnPermission",
                "(Landroid/content/Context;J)V",
                &[JValue::Object(ctx), JValue::Long(generation as i64)],
            )
            .map_err(|e| clear_err(env, e))?;
            Ok(())
        })
    }

    pub fn legacy_snapshot() -> Result<String, String> {
        with_bridge(|env, cls, ctx| get_string_result(env, cls, ctx, "legacySnapshot"))
    }

    pub fn legacy_history(id: i32, index: i32) -> Result<String, String> {
        with_bridge(|env, cls, ctx| {
            let obj = env
                .call_static_method(
                    cls,
                    "legacyHistory",
                    "(Landroid/content/Context;II)Ljava/lang/String;",
                    &[JValue::Object(ctx), JValue::Int(id), JValue::Int(index)],
                )
                .and_then(|value| value.l())
                .map_err(|e| clear_err(env, e))?;
            if obj.is_null() {
                return Err("legacyHistory returned null".to_owned());
            }
            let value = env.auto_local(JString::from(obj));
            let body: String = env
                .get_string(&value)
                .map_err(|e| clear_err(env, e))?
                .into();
            Ok(body)
        })
    }

    pub struct EmbeddedCore(i64);

    // One embedded engine per process. Reading the close signal needs no timer
    // and does not attach the service thread to the JVM for each traffic poll.
    static CLOSED_ENGINE: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);

    impl EmbeddedCore {
        pub fn note_stopped(generation: i64) {
            CLOSED_ENGINE.fetch_max(generation, std::sync::atomic::Ordering::Release);
        }

        pub(crate) fn exited(&self) -> bool {
            CLOSED_ENGINE.load(std::sync::atomic::Ordering::Acquire) >= self.0
        }

        /// Installed relay and connection-owner lookup are independent capabilities.
        pub fn tunnel_capabilities() -> Result<(bool, bool), String> {
            with_bridge(|env, cls, _| {
                let flags = env
                    .call_static_method(cls, "tunnelCapabilities", "()I", &[])
                    .and_then(|value| value.i())
                    .map_err(|e| clear_err(env, e))?;
                Ok((flags & 1 != 0, flags & 2 != 0))
            })
        }

        pub fn start(
            home: &str,
            profile: &str,
            address: &str,
            secret: &str,
        ) -> Result<Self, String> {
            with_bridge(|env, cls, _| {
                let strings = [home, profile, address, secret]
                    .into_iter()
                    .map(|s| {
                        env.new_string(s)
                            .map(JObject::from)
                            .map_err(|e| e.to_string())
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                let args = strings.iter().map(JValue::Object).collect::<Vec<_>>();
                env.call_static_method(
                    cls,
                    "startEmbedded",
                    "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)J",
                    &args,
                )
                .and_then(|value| value.j())
                .map(Self)
                .map_err(|e| clear_err(env, e))
            })
        }
    }

    impl Drop for EmbeddedCore {
        fn drop(&mut self) {
            let _ = with_bridge(|env, cls, _| {
                env.call_static_method(cls, "stopEmbedded", "(J)V", &[JValue::Long(self.0)])
                    .map_err(|e| clear_err(env, e))?;
                Ok(())
            });
        }
    }

    pub fn start_vpn_service(cfg: &VpnConfig, generation: u64) -> Result<(), String> {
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
                "(Landroid/content/Context;JIIZZZ[Ljava/lang/String;)V",
                &[
                    JValue::Object(ctx),
                    JValue::Long(generation as i64),
                    JValue::Int(i32::from(cfg.mixed_port)),
                    JValue::Int(i32::from(cfg.clamped_mtu())),
                    JValue::Bool(u8::from(cfg.ipv6)),
                    JValue::Bool(u8::from(cfg.per_app_enable)),
                    JValue::Bool(u8::from(cfg.per_app_whitelist)),
                    JValue::Object(&arr_obj),
                ],
            )
            .map_err(|e| clear_err(env, e))?;
            Ok(())
        })
    }

    pub fn vpn_diagnostic() -> Option<i32> {
        with_bridge(|env, cls, _| {
            env.call_static_method(cls, "vpnDiagnostic", "()I", &[])
                .and_then(|v| v.i())
                .map_err(|e| clear_err(env, e))
        })
        .ok()
    }

    pub fn stop_failed_vpn(generation: u64) -> Result<(), String> {
        with_bridge(|env, cls, _| {
            env.call_static_method(
                cls,
                "stopFailedVpn",
                "(J)V",
                &[JValue::Long(generation as i64)],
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

    pub fn app_update_status(enabled: bool, preview: bool, version: &str) -> Result<(), String> {
        with_bridge(|env, cls, ctx| {
            let version = env.new_string(version).map_err(|e| clear_err(env, e))?;
            env.call_static_method(
                cls,
                "appUpdateStatus",
                "(Landroid/content/Context;ZZLjava/lang/String;)V",
                &[
                    JValue::Object(ctx),
                    JValue::Bool(enabled.into()),
                    JValue::Bool(preview.into()),
                    JValue::Object(&version),
                ],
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

    pub fn verify_update(name: &str, version: &str, open: bool) -> bool {
        with_bridge(|env, cls, ctx| {
            let file = env.new_string(name).map_err(|e| clear_err(env, e))?;
            let expected = env.new_string(version).map_err(|e| clear_err(env, e))?;
            env.call_static_method(
                cls,
                "verifyUpdate",
                "(Landroid/content/Context;Ljava/lang/String;Ljava/lang/String;Z)Z",
                &[
                    JValue::Object(ctx),
                    JValue::Object(&file),
                    JValue::Object(&expected),
                    JValue::Bool(open as u8),
                ],
            )
            .and_then(|r| r.z())
            .map_err(|e| clear_err(env, e))
        })
        .unwrap_or(false)
    }

    pub fn clipboard_image() -> Option<PathBuf> {
        with_bridge(|env, cls, ctx| get_string_result(env, cls, ctx, "readClipboardImage"))
            .ok()
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
    }

    pub fn take_share() -> Option<String> {
        with_bridge(|env, cls, ctx| get_string_result(env, cls, ctx, "takeShare"))
            .ok()
            .filter(|s| !s.is_empty())
    }

    pub fn read_clipboard_text() -> Option<String> {
        with_bridge(|env, cls, ctx| get_string_result(env, cls, ctx, "readClipboardText")).ok()
    }

    pub fn open_url(url: &str) -> Result<(), String> {
        with_bridge(|env, cls, ctx| {
            let u = env.new_string(url).map_err(|e| e.to_string())?;
            let opened = env
                .call_static_method(
                    cls,
                    "openUrl",
                    "(Landroid/content/Context;Ljava/lang/String;)Z",
                    &[JValue::Object(ctx), JValue::Object(&u)],
                )
                .and_then(|v| v.z())
                .map_err(|e| clear_err(env, e))?;
            opened
                .then_some(())
                .ok_or_else(|| "openUrl failed".to_owned())
        })
    }

    pub fn installed_package(package: &str) -> bool {
        package_identity(package).is_some()
    }

    pub fn package_identity(package: &str) -> Option<PackageIdentity> {
        let status = with_bridge(|env, cls, ctx| {
            let name = env.new_string(package).map_err(|e| clear_err(env, e))?;
            env.call_static_method(
                cls,
                "packageStatus",
                "(Landroid/content/Context;Ljava/lang/String;)I",
                &[JValue::Object(ctx), JValue::Object(&name)],
            )
            .and_then(|v| v.i())
            .map_err(|e| clear_err(env, e))
        })
        .ok()?;
        PackageIdentity::from_status(status)
    }

    pub fn lookup_installed_app(package: &str) -> Option<(InstalledApp, PackageIdentity)> {
        let json = with_bridge(|env, cls, ctx| {
            let name = env.new_string(package).map_err(|e| clear_err(env, e))?;
            let value = env
                .call_static_method(
                    cls,
                    "lookupInstalledApp",
                    "(Landroid/content/Context;Ljava/lang/String;)Ljava/lang/String;",
                    &[JValue::Object(ctx), JValue::Object(&name)],
                )
                .and_then(|v| v.l())
                .map_err(|e| clear_err(env, e))?;
            let json: String = env
                .get_string(&JString::from(value))
                .map_err(|e| clear_err(env, e))?
                .into();
            Ok(json)
        })
        .ok()?;
        parse_exact_app(package, &json)
    }

    pub fn list_installed_apps() -> Vec<InstalledApp> {
        with_bridge(|env, cls, ctx| get_string_result(env, cls, ctx, "listInstalledApps"))
            .map(|json| parse_installed_apps(&json))
            .unwrap_or_default()
    }

    pub fn open_document(generation: u64, mime_type: &str) -> Result<(), String> {
        with_bridge(|env, cls, ctx| {
            let mime = env.new_string(mime_type).map_err(|e| e.to_string())?;
            env.call_static_method(
                cls,
                "openDocument",
                "(Landroid/content/Context;JLjava/lang/String;)V",
                &[
                    JValue::Object(ctx),
                    JValue::Long(generation as i64),
                    JValue::Object(&mime),
                ],
            )
            .map_err(|e| clear_err(env, e))?;
            Ok(())
        })
    }

    /// None reads the cache, an empty value erases it. The caller never gets key material.
    pub fn exit_cache(scope: &str, value: Option<&str>) -> Option<String> {
        with_bridge(|env, cls, ctx| {
            let key = env.new_string(scope).map_err(|e| clear_err(env, e))?;
            let value = match value {
                Some(text) => JObject::from(env.new_string(text).map_err(|e| clear_err(env, e))?),
                None => JObject::null(),
            };
            let obj = env
                .call_static_method(
                    cls,
                    "exitCache",
                    "(Landroid/content/Context;Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;",
                    &[JValue::Object(ctx), JValue::Object(&key), JValue::Object(&value)],
                )
                .and_then(|v| v.l())
                .map_err(|e| clear_err(env, e))?;
            if obj.is_null() {
                return Ok(None);
            }
            let text = env.get_string(&JString::from(obj)).map_err(|e| clear_err(env, e))?.into();
            Ok(Some(text))
        })
        .ok()
        .flatten()
    }

    pub fn is_ignoring_battery_optimizations() -> bool {
        with_bridge(|env, cls, ctx| {
            let v = env
                .call_static_method(
                    cls,
                    "isIgnoringBatteryOptimizations",
                    "(Landroid/content/Context;)Z",
                    &[JValue::Object(ctx)],
                )
                .map_err(|e| clear_err(env, e))?
                .z()
                .map_err(|e| e.to_string())?;
            Ok(v)
        })
        .unwrap_or(false)
    }

    pub fn request_ignore_battery_optimizations() -> Result<(), String> {
        with_bridge(|env, cls, ctx| {
            env.call_static_method(
                cls,
                "requestIgnoreBatteryOptimizations",
                "(Landroid/content/Context;)V",
                &[JValue::Object(ctx)],
            )
            .map_err(|e| clear_err(env, e))?;
            Ok(())
        })
    }

    pub fn can_post_boot_reminder() -> bool {
        with_bridge(|env, cls, ctx| {
            env.call_static_method(
                cls,
                "canPostBootReminder",
                "(Landroid/content/Context;)Z",
                &[JValue::Object(ctx)],
            )
            .and_then(|v| v.z())
            .map_err(|e| clear_err(env, e))
        })
        .unwrap_or(false)
    }

    pub fn set_auto_connect_on_boot(enabled: bool) -> Result<(), String> {
        with_bridge(|env, cls, ctx| {
            env.call_static_method(
                cls,
                "setAutoConnectOnBoot",
                "(Landroid/content/Context;Z)V",
                &[JValue::Object(ctx), JValue::Bool(enabled as u8)],
            )
            .map_err(|e| clear_err(env, e))?;
            Ok(())
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn http_get(
        url: &str,
        proxy_port: Option<u16>,
        direct_only: bool,
        user_agent: &str,
        timeout_secs: u32,
        max_bytes: usize,
        out_body: &Path,
        out_headers: &Path,
    ) -> Result<i32, String> {
        with_bridge(|env, cls, _ctx| {
            let j_url = env.new_string(url).map_err(|e| e.to_string())?;
            let j_ua = env.new_string(user_agent).map_err(|e| e.to_string())?;
            let j_body = env
                .new_string(out_body.to_string_lossy().as_ref())
                .map_err(|e| e.to_string())?;
            let j_headers = env
                .new_string(out_headers.to_string_lossy().as_ref())
                .map_err(|e| e.to_string())?;
            let code = env
                .call_static_method(
                    cls,
                    "httpGet",
                    "(Ljava/lang/String;IZLjava/lang/String;IILjava/lang/String;Ljava/lang/String;)I",
                    &[
                        JValue::Object(&j_url),
                        JValue::Int(i32::from(proxy_port.unwrap_or(0))),
                        JValue::Bool(direct_only as u8),
                        JValue::Object(&j_ua),
                        JValue::Int(timeout_secs as i32),
                        JValue::Int(max_bytes.min(i32::MAX as usize) as i32),
                        JValue::Object(&j_body),
                        JValue::Object(&j_headers),
                    ],
                )
                .map_err(|e| clear_err(env, e))?
                .i()
                .map_err(|e| e.to_string())?;
            Ok(code)
        })
    }

    pub fn create_document(
        generation: u64,
        default_name: &str,
        mime_type: &str,
        src_path: &Path,
    ) -> Result<(), String> {
        with_bridge(|env, cls, ctx| {
            let name = env.new_string(default_name).map_err(|e| e.to_string())?;
            let mime = env.new_string(mime_type).map_err(|e| e.to_string())?;
            let src = env
                .new_string(src_path.to_string_lossy().as_ref())
                .map_err(|e| e.to_string())?;
            env.call_static_method(
                cls,
                "createDocument",
                "(Landroid/content/Context;JLjava/lang/String;Ljava/lang/String;Ljava/lang/String;)V",
                &[
                    JValue::Object(ctx), JValue::Long(generation as i64),
                    JValue::Object(&name),
                    JValue::Object(&mime),
                    JValue::Object(&src),
                ],
            )
            .map_err(|e| clear_err(env, e))?;
            Ok(())
        })
    }
}

#[cfg(target_os = "android")]
pub use jni_bridge::{
    EmbeddedCore, app_update_status, can_post_boot_reminder, clipboard_image, create_document,
    exit_cache, extract_bundled_geo, http_get, init as init_bridge, init_from_service,
    installed_package, is_ignoring_battery_optimizations, legacy_history, legacy_snapshot,
    list_installed_apps, lookup_installed_app, open_document, open_url, package_identity, paths,
    prepare_vpn_intent, probe_http, read_clipboard_text, request_ignore_battery_optimizations,
    request_vpn_permission, set_auto_connect_on_boot, start_vpn_service, stop_failed_vpn,
    stop_vpn_service, take_share, update_notification, verify_update, vpn_diagnostic, vpn_prepared,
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
pub fn start_vpn_service(_cfg: &VpnConfig, _generation: u64) -> Result<(), String> {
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

#[cfg(not(target_os = "android"))]
pub fn open_document(_generation: u64, _mime_type: &str) -> Result<(), String> {
    Err("File picker is unavailable on this platform".into())
}

#[cfg(not(target_os = "android"))]
pub fn is_ignoring_battery_optimizations() -> bool {
    true
}

#[cfg(not(target_os = "android"))]
pub fn request_ignore_battery_optimizations() -> Result<(), String> {
    Ok(())
}

#[cfg(not(target_os = "android"))]
pub fn set_auto_connect_on_boot(_enabled: bool) -> Result<(), String> {
    Ok(())
}

#[cfg(not(target_os = "android"))]
#[allow(clippy::too_many_arguments)]
pub fn http_get(
    _url: &str,
    _proxy_port: Option<u16>,
    _direct_only: bool,
    _user_agent: &str,
    _timeout_secs: u32,
    _max_bytes: usize,
    _out_body: &Path,
    _out_headers: &Path,
) -> Result<i32, String> {
    Err("Android HTTP client is unavailable on this platform".into())
}

#[cfg(not(target_os = "android"))]
pub fn create_document(
    _generation: u64,
    _default_name: &str,
    _mime_type: &str,
    _src_path: &Path,
) -> Result<(), String> {
    Err("Save dialog is unavailable on this platform".into())
}

#[cfg(test)]
mod tests {
    #[test]
    fn vpn_notification_tracks_node_and_rates_without_a_window() {
        let mut n = VpnNotification::default();
        let now = Instant::now();
        n.publish(now, None, 0, 0, |_, _| false);
        n.publish(now, Some("JP\n"), 0, 512, |t, s| {
            assert_eq!(t, "Clash Lite · JP");
            assert_eq!(s, "↓ 0 B/s  ↑ 512 B/s");
            true
        });
        assert!(n.sent.is_some());
        n.publish(now, Some("US"), 0, 512, |_, _| panic!("too soon"));
        let later = now + Duration::from_secs(1);
        n.publish(later, Some("JP"), 0, 512, |_, _| panic!("duplicate"));
        n.publish(later, Some("US"), 0, 512, |_, _| true);
        assert_eq!(n.sent.as_ref().unwrap().1, "Clash Lite · US");
        n.publish(
            later + Duration::from_secs(1),
            None,
            1048576,
            1024,
            |_, _| true,
        );
        assert_eq!(n.sent.unwrap().2, "↓ 1.00 MiB/s  ↑ 1 KiB/s");
    }

    use super::*;

    #[test]
    fn bundled_geo_is_separate_from_downloaded_rules() {
        let files = Path::new("files");
        assert_eq!(bundled_geo_dir(files), files.join("geo_bundled"));
        assert_ne!(bundled_geo_dir(files), files.join("providers"));
    }

    #[test]
    fn app_scope_roundtrip_preserves_network_and_boot_preferences() {
        let dir = tempfile::tempdir().unwrap();
        let mut config = AndroidVpnSettings {
            mtu: 1360,
            auto_connect_boot: true,
            ..Default::default()
        };
        config
            .apply_app_scope(true, true, vec!["qa.alpha".into()], None)
            .unwrap();
        save_vpn_settings(dir.path(), &config).unwrap();
        let mut loaded = load_vpn_settings(dir.path());
        assert!(loaded.per_app_enable && loaded.per_app_whitelist && loaded.auto_connect_boot);
        assert_eq!(loaded.per_app_packages, ["qa.alpha"]);
        assert_eq!(loaded.mtu, 1360);
        loaded
            .apply_app_scope(true, false, vec!["qa.beta".into()], Some(1420))
            .unwrap();
        assert!(loaded.per_app_enable && !loaded.per_app_whitelist && loaded.auto_connect_boot);
        assert_eq!(loaded.mtu, 1420);
        loaded.apply_app_scope(false, false, vec![], None).unwrap();
        assert!(!loaded.per_app_enable && loaded.auto_connect_boot);
        assert_eq!(loaded.mtu, 1420);
    }

    #[test]
    fn unreadable_scope_never_silently_enables_all_apps() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(VPN_SETTINGS_FILE);
        let first = load_vpn_settings(dir.path());
        assert!(!first.per_app_enable);
        let samples = [
            r#"{"per_app_enable": true,"#,
            r#"{}"#,
            r#"{"per_app_enable":true,"per_app_packages":["qa.alpha"]}"#,
            r#"{"per_app_enable":true,"per_app_whitelist":false}"#,
            r#"{"per_app_packages":["qa.alpha"]}"#,
            r#"{"per_app_enable":true,"per_app_whitelist":false,"per_app_packages":["bad name"]}"#,
        ];
        for broken in samples {
            std::fs::write(&path, broken).unwrap();
            let safe = load_vpn_settings(dir.path());
            assert!(
                safe.per_app_enable && safe.per_app_whitelist && safe.per_app_packages.is_empty()
            );
            assert_eq!(std::fs::read_to_string(&path).unwrap(), broken);
        }
        let mut saved = first;
        saved
            .apply_app_scope(true, true, vec!["qa.kept".into()], None)
            .unwrap();
        save_vpn_settings(dir.path(), &saved).unwrap();
        assert_eq!(load_vpn_settings(dir.path()), saved);
        std::fs::remove_file(&path).unwrap();
        std::fs::create_dir(&path).unwrap();
        let blocked = load_vpn_settings(dir.path());
        assert!(
            blocked.per_app_enable
                && blocked.per_app_whitelist
                && blocked.per_app_packages.is_empty()
        );
    }

    #[test]
    fn invalid_app_scope_never_changes_the_existing_configuration() {
        let mut config = AndroidVpnSettings {
            per_app_enable: true,
            per_app_packages: vec!["qa.original".into()],
            ..Default::default()
        };
        let before = config.clone();
        assert_eq!(
            config.apply_app_scope(true, true, vec![], None),
            Err("empty_allowlist")
        );
        assert_eq!(config, before);
        for (names, mtu) in [
            (vec!["qa.bad name".into()], None),
            (vec!["qa.test".into(); 1025], None),
            (vec!["qa.valid".into()], Some(1279)),
            (vec!["qa.valid".into()], Some(9001)),
        ] {
            assert_eq!(
                config.apply_app_scope(true, true, names, mtu),
                Err("invalid")
            );
            assert_eq!(config, before);
        }
    }

    #[test]
    fn vpn_settings_normalize_and_roundtrip_json() {
        let dir = tempfile::tempdir().unwrap();
        let raw = AndroidVpnSettings {
            mtu: 500,
            per_app_enable: true,
            per_app_whitelist: true,
            per_app_packages: vec![
                " com.b.app ".into(),
                "".into(),
                "com.a.app".into(),
                "com.b.app".into(),
            ],
            auto_connect_boot: true,
        };
        save_vpn_settings(dir.path(), &raw).unwrap();
        let loaded = load_vpn_settings(dir.path());
        assert_eq!(loaded.mtu, 1280);
        assert!(loaded.per_app_enable);
        assert!(loaded.per_app_whitelist);
        assert!(loaded.auto_connect_boot);
        assert_eq!(loaded.per_app_packages, vec!["com.a.app", "com.b.app"]);
    }

    #[test]
    fn file_picker_waiter_handles_ok_and_cancel() {
        let w = FilePickerWaiter::new();
        let g1 = w.begin();
        w.complete(g1, Ok(Some("/data/cache/picked/a.yaml".into())));
        assert_eq!(
            w.wait(g1, Duration::from_secs(1)).unwrap(),
            Some("/data/cache/picked/a.yaml".into())
        );
        let g2 = w.begin();
        w.complete(g1, Ok(Some("stale".into())));
        w.complete(g2, Ok(None));
        assert_eq!(w.wait(g2, Duration::from_secs(1)).unwrap(), None);
        let old = w.begin();
        assert_eq!(
            w.wait(old, Duration::ZERO).unwrap_err(),
            crate::i18n::t().files.picker_timeout
        );
        w.complete(old, Ok(Some("late before next request".into())));
        assert_eq!(
            w.wait(old, Duration::ZERO).unwrap_err(),
            crate::i18n::t().files.picker_timeout
        );
        let current = w.begin();
        w.complete(old, Ok(Some("late".into())));
        w.complete(current, Err("io".into()));
        assert_eq!(w.wait(current, Duration::ZERO).unwrap_err(), "io");
    }

    #[test]
    fn vpn_config_clamps_mtu_and_formats_tproxy_yaml() {
        let low = VpnConfig {
            mixed_port: 7890,
            ipv6: false,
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

        assert!(!yaml.contains("ipv6:"));
        let high = VpnConfig {
            mtu: 12000,
            ipv6: true,
            ..low
        };
        assert!(
            high.tproxy_yaml()
                .contains("  ipv6: 'fdfe:dcba:9876::1'\nsocks5:")
        );
        assert_eq!(high.clamped_mtu(), 9000);
    }

    #[test]
    fn parses_installed_apps_json_safely() {
        assert_eq!(PackageIdentity::from_status(0), None);
        assert_eq!(
            PackageIdentity::from_status(1),
            Some(PackageIdentity::Unique)
        );
        assert_eq!(
            PackageIdentity::from_status(2),
            Some(PackageIdentity::Shared)
        );
        assert_eq!(
            PackageIdentity::from_status(3),
            Some(PackageIdentity::Unknown)
        );
        assert_eq!(PackageIdentity::from_status(4), None);
        let apps = parse_installed_apps(
            r#"[{"package":"com.example.a","label":"App A","system":false},{"package":"com.android.sys","label":"Sys","shared_uid":true}]"#,
        );
        assert_eq!(apps.len(), 2);
        assert_eq!(apps[0].package, "com.example.a");
        assert!(!apps[0].system);
        assert!(!apps[0].shared_uid);
        assert!(apps[1].shared_uid);
        assert!(parse_installed_apps("not-json").is_empty());
    }
}
