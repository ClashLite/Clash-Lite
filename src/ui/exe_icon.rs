#[cfg(test)]
use super::apps;
use std::collections::{HashMap, HashSet};
type Key = (String, String);
type Image = Option<(u32, u32, Vec<u8>)>;
/// Canonical resource identifier paired with newly decoded RGBA pixels (`None`
/// when the resource key was already present in `known_resources` and can reuse
/// the existing shared `ImageSrc`).
pub(super) type ResolvedIcon = Option<(String, Image)>;
fn basename(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or_default()
}

// Query only the executable path and creation time. A parent PID may have
// already been recycled by the time we read the snapshot.
fn image_info(pid: u32) -> Option<(String, u64)> {
    use windows_sys::Win32::{
        Foundation::{CloseHandle, FILETIME},
        System::Threading::*,
    };
    let mut buf = [0u16; 4096];
    let mut len = buf.len() as u32;
    let [mut born, mut exit, mut kernel, mut user] = [FILETIME::default(); 4];
    // SAFETY: The query uses the capacity of buf in wide characters and live FILETIME outputs before closing the process handle.
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return None;
        }
        let ok = QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut len) != 0
            && GetProcessTimes(h, &mut born, &mut exit, &mut kernel, &mut user) != 0;
        CloseHandle(h);
        ok.then(|| {
            (
                String::from_utf16_lossy(&buf[..len as usize]),
                (u64::from(born.dwHighDateTime) << 32) | u64::from(born.dwLowDateTime),
            )
        })
    }
}
fn helper(name: &str) -> bool {
    let base = name.strip_suffix(".exe").unwrap_or(name);
    matches!(
        base,
        "msedgewebview2"
            | "concord"
            | "node"
            | "node_repl"
            | "python"
            | "pythonw"
            | "javaw"
            | "java"
            | "electron"
            | "cefsubprocess"
            | "wechatappex"
            | "wechatocr"
            | "wechatplayer"
            | "qtwebengineprocess"
            | "qqexternal"
    ) || [
        "helper",
        "renderer",
        "crashpad",
        "subprocess",
        "webviewhost",
    ]
    .iter()
    .any(|part| base.contains(part))
}
fn owner(
    pid: u32,
    mut born: u64,
    self_name: &str,
    snapshot: &[(u32, u32, String)],
    info: &mut impl FnMut(u32) -> Option<(String, u64)>,
) -> Option<String> {
    let mut current = pid;
    for _ in 0..6 {
        let (_, parent, _) = snapshot.iter().find(|(p, _, _)| *p == current)?;
        if *parent == 0 || *parent == current {
            return None;
        }
        let (path, time) = info(*parent)?;
        let name = basename(&path).to_lowercase();
        if time > born
            || matches!(
                name.as_str(),
                "explorer.exe"
                    | "services.exe"
                    | "svchost.exe"
                    | "cmd.exe"
                    | "powershell.exe"
                    | "pwsh.exe"
                    | "wininit.exe"
                    | "sihost.exe"
            )
        {
            return None;
        }
        if !helper(&name) && !name.eq_ignore_ascii_case(self_name) {
            return Some(path);
        }
        current = *parent;
        born = time;
    }
    None
}
fn candidates(
    key: &Key,
    snapshot: &[(u32, u32, String)],
    mut info: impl FnMut(u32) -> Option<(String, u64)>,
) -> Vec<String> {
    let (name, hint) = key;
    let target = if name.ends_with(".exe") {
        name.clone()
    } else {
        format!("{name}.exe")
    };
    let mut own: Option<String> = None;
    let mut parent: Option<String> = None;
    // Concord reports no PID. Never guess between unrelated owners of
    // the same helper binary.
    for (pid, _, exe) in snapshot {
        if !exe.eq_ignore_ascii_case(&target) {
            continue;
        }
        let Some((path, time)) = info(*pid) else {
            continue;
        };
        if !basename(&path).eq_ignore_ascii_case(exe)
            || (!hint.is_empty() && !hint.eq_ignore_ascii_case(&path))
        {
            continue;
        }
        let app = owner(*pid, time, exe, snapshot, &mut info);
        if let Some(existing) = own.as_deref() {
            if !existing.eq_ignore_ascii_case(&path) {
                return vec![];
            }
            if parent != app {
                parent = None;
            }
            continue;
        }
        own = Some(path);
        parent = app;
    }
    let own = own.or_else(|| (!hint.is_empty()).then(|| hint.clone()));
    if helper(&target) {
        parent.into_iter().chain(own).collect()
    } else {
        own.into_iter().chain(parent).collect()
    }
}
/// Trims quotes and expands a fixed allowlist of local Windows directory
/// variables (`SLGP_RAWPATH` shortcuts and `App Paths` registry entries often
/// store unexpanded `%ProgramFiles%` or `%LOCALAPPDATA%` prefixes).
pub(super) fn local_path(raw: &str) -> Option<String> {
    let mut path = raw.trim().trim_matches('"').trim().to_owned();
    if let Some(rest) = path.strip_prefix('%')
        && let Some((var, tail)) = rest.split_once('%')
    {
        const ALLOWED: &[&str] = &[
            "SystemRoot",
            "WINDIR",
            "ProgramFiles",
            "ProgramFiles(x86)",
            "ProgramW6432",
            "LOCALAPPDATA",
            "APPDATA",
            "USERPROFILE",
            "ProgramData",
        ];
        let key = ALLOWED.iter().find(|k| k.eq_ignore_ascii_case(var))?;
        let base = std::env::var(key).ok()?;
        path = format!("{}{}", base.trim_end_matches(['\\', '/']), tail);
    }
    let bytes = path.as_bytes();
    if !bytes.first()?.is_ascii_alphabetic()
        || bytes.get(1..3) != Some(b":\\")
        || path.split(['/', '\\']).any(|part| part == "..")
        || path[3..].contains([':', '\0'])
    {
        return None;
    }
    Some(path)
}
pub(super) fn normalize_local_exe(raw: &str) -> Option<String> {
    local_path(raw).filter(|p| p.to_ascii_lowercase().ends_with(".exe"))
}
fn app_icon_with_ctx(path: &str, ctx: &mut DecodeContext) -> ResolvedIcon {
    if path.to_ascii_lowercase().ends_with(r"\resources\codex.exe")
        && let Some(base) = std::path::Path::new(path).parent().and_then(|p| p.parent())
        && let Some(img) = ["Codex.exe", "ChatGPT.exe"]
            .iter()
            .find_map(|name| base.join(name).to_str().and_then(|p| ctx.load(p)))
    {
        return Some(img);
    }
    ctx.load(path)
        .or_else(|| super::windows_icons::nearby_with_ctx(path, ctx))
}

pub(super) fn resolve_with_ctx(
    key: &Key,
    snapshot: &[(u32, u32, String)],
    ctx: &mut DecodeContext,
) -> ResolvedIcon {
    if key.0.is_empty() {
        return ctx.decode(None);
    }
    // The application list groups runtimes by basename. Prefer the local
    // toolchain's own icon over any of the unrelated hosts embedding it.
    if key.1.is_empty()
        && matches!(
            key.0.as_str(),
            "node" | "node.exe" | "python.exe" | "java.exe" | "javaw.exe" | "pythonw.exe"
        )
        && let Some(path) = std::env::var_os("PATH")
    {
        let file = if key.0 == "node" { "node.exe" } else { &key.0 };
        for dir in std::env::split_paths(&path) {
            let exe = dir.join(file);
            if let Some(icon) = exe.to_str().and_then(|p| ctx.load(p)) {
                return Some(icon);
            }
        }
    }
    if !helper(&key.0)
        && !key.1.is_empty()
        && let Some(img) = app_icon_with_ctx(&key.1, ctx)
    {
        return Some(img);
    }
    candidates(key, snapshot, |pid| ctx.image_info(pid))
        .into_iter()
        .find_map(|path| app_icon_with_ctx(&path, ctx))
        .or_else(|| super::windows_icons::resolve_with_ctx(&key.0, &key.1, ctx))
}

#[cfg(test)]
pub(super) fn resolve(key: &Key, snapshot: &[(u32, u32, String)]) -> Image {
    let mut ctx = DecodeContext::new(HashSet::new());
    resolve_with_ctx(key, snapshot, &mut ctx).and_then(|(_, img)| img)
}

use windows::{
    Win32::{
        Graphics::Imaging::*,
        Storage::FileSystem::GetDriveTypeW,
        System::Com::*,
        UI::{
            Shell::ExtractIconExW,
            WindowsAndMessaging::{DestroyIcon, HICON},
        },
    },
    core::HSTRING,
};

/// Batch-scoped Windows COM/WIC/process/drive cache so an icon batch initializes
/// COM and `IWICImagingFactory` once, queries each PID at most once, and skips
/// re-decoding resources that already have a shared `ImageSrc`.
pub(super) struct DecodeContext {
    com_init: bool,
    factory: Option<IWICImagingFactory>,
    drive_fixed: HashMap<String, bool>,
    pid_info: HashMap<u32, Option<(String, u64)>>,
    known_resources: HashSet<String>,
    batch_misses: HashSet<String>,
}

impl DecodeContext {
    pub(super) fn new(known_resources: HashSet<String>) -> Self {
        // SAFETY: balanced by `CoUninitialize` in `Drop` only when initialization succeeds.
        let com_init = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok().is_ok() };
        // SAFETY: COM is initialized on this thread when `com_init` is true.
        let factory = com_init
            .then(|| {
                unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }
                    .ok()
            })
            .flatten();
        Self {
            com_init,
            factory,
            drive_fixed: HashMap::new(),
            pid_info: HashMap::new(),
            known_resources,
            batch_misses: HashSet::new(),
        }
    }

    pub(super) fn is_fixed_drive(&mut self, drive_prefix: &str) -> bool {
        let key = drive_prefix.to_ascii_uppercase();
        *self.drive_fixed.entry(key).or_insert_with(|| {
            // SAFETY: querying drive type for a 3-char local drive root like `"C:\\"`.
            unsafe { GetDriveTypeW(&HSTRING::from(drive_prefix)) == 3 }
        })
    }

    fn image_info(&mut self, pid: u32) -> Option<(String, u64)> {
        self.pid_info
            .entry(pid)
            .or_insert_with(|| image_info(pid))
            .clone()
    }

    pub(super) fn load(&mut self, path: &str) -> ResolvedIcon {
        self.resource(&normalize_local_exe(path)?, 0)
    }

    pub(super) fn resource(&mut self, path: &str, index: i32) -> ResolvedIcon {
        let path = local_path(path)?;
        if ![".exe", ".ico", ".dll"]
            .iter()
            .any(|ext| path.to_ascii_lowercase().ends_with(ext))
        {
            return None;
        }
        // Read icon resources only from local drives. Never resolve UNC paths or launch an EXE.
        if !self.is_fixed_drive(&path[..3]) {
            return None;
        }
        self.decode(Some((&path, index)))
    }

    fn decode(&mut self, resource: Option<(&str, i32)>) -> ResolvedIcon {
        let res_key = match resource {
            Some((path, index)) => format!("{}|{index}", path.to_ascii_lowercase()),
            None => "stock".to_owned(),
        };
        if self.known_resources.contains(&res_key) {
            return Some((res_key, None));
        }
        if self.batch_misses.contains(&res_key) {
            return None;
        }
        let factory = self.factory.as_ref()?;
        match bitmap_with_factory(factory, resource) {
            Some(img) => {
                self.known_resources.insert(res_key.clone());
                Some((res_key, Some(img)))
            }
            None => {
                self.batch_misses.insert(res_key);
                None
            }
        }
    }
}

impl Drop for DecodeContext {
    fn drop(&mut self) {
        // Release the COM factory BEFORE calling `CoUninitialize`.
        self.factory = None;
        if self.com_init {
            // SAFETY: balances the successful `CoInitializeEx` in `DecodeContext::new`.
            unsafe {
                CoUninitialize();
            }
        }
    }
}

#[cfg(test)]
pub(super) fn load(path: &str) -> Image {
    let mut ctx = DecodeContext::new(HashSet::new());
    ctx.load(path).and_then(|(_, img)| img)
}
#[cfg(test)]
pub(super) fn resource(path: &str, index: i32) -> Image {
    let mut ctx = DecodeContext::new(HashSet::new());
    ctx.resource(path, index).and_then(|(_, img)| img)
}
#[cfg(test)]
fn decode(resource: Option<(&str, i32)>) -> Image {
    let mut ctx = DecodeContext::new(HashSet::new());
    ctx.decode(resource).and_then(|(_, img)| img)
}
fn bitmap_with_factory(factory: &IWICImagingFactory, resource: Option<(&str, i32)>) -> Image {
    use windows::Win32::UI::Shell::{
        SHGSI_ICON, SHGetStockIconInfo, SHSTOCKICONINFO, SIID_APPLICATION,
    };
    // SAFETY: The factory belongs to this apartment. We own and destroy the acquired icon once WIC has copied it. CopyPixels uses the bounded bitmap dimensions below.
    unsafe {
        let icon = if let Some((path, index)) = resource {
            let mut icon = HICON::default();
            let count = ExtractIconExW(&HSTRING::from(path), index, Some(&mut icon), None, 1);
            if count == 0 || count == u32::MAX {
                return None;
            }
            icon
        } else {
            let mut stock = SHSTOCKICONINFO {
                cbSize: size_of::<SHSTOCKICONINFO>() as u32,
                ..Default::default()
            };
            SHGetStockIconInfo(SIID_APPLICATION, SHGSI_ICON, &mut stock).ok()?;
            stock.hIcon
        };
        if icon.is_invalid() {
            return None;
        }
        let bitmap = factory.CreateBitmapFromHICON(icon);
        let _ = DestroyIcon(icon);
        let source = WICConvertBitmapSource(&GUID_WICPixelFormat32bppRGBA, &bitmap.ok()?).ok()?;
        let (mut width, mut height) = (0, 0);
        source.GetSize(&mut width, &mut height).ok()?;
        if !(1..=256).contains(&width) || !(1..=256).contains(&height) {
            return None;
        }
        let mut pixels = image::RgbaImage::new(width, height);
        source
            .CopyPixels(std::ptr::null(), width * 4, pixels.as_mut())
            .ok()?;
        Some((width, height, pixels.into_raw()))
    }
}
#[test]
fn reads_local_exe_only() {
    assert!(load(r"\\server\folder\sample.exe").is_none());
    let path =
        std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("explorer.exe");
    assert!(load(path.to_str().unwrap()).is_some());
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn follows_helper_chain_but_rejects_reused_pid_and_ambiguous_owner() {
        let mut tree = vec![
            (1, 2, "helper.exe".into()),
            (2, 3, "renderer.exe".into()),
            (3, 0, "Browser.exe".into()),
        ];
        let key = ("helper.exe".into(), String::new());
        let info = |pid| {
            Some(match pid {
                1 | 4 => (r"C:\helper.exe".into(), 30),
                2 => (r"C:\renderer.exe".into(), 20),
                3 => (r"C:\Browser.exe".into(), 10),
                _ => (r"C:\Other.exe".into(), 15),
            })
        };
        assert_eq!(
            candidates(&key, &tree, info),
            [r"C:\Browser.exe", r"C:\helper.exe"]
        );
        assert_eq!(
            candidates(&key, &tree, |id| if id == 3 {
                Some((r"C:\new.exe".into(), 31))
            } else {
                info(id)
            }),
            [r"C:\helper.exe"]
        );
        tree.push((4, 5, "helper.exe".into()));
        assert_eq!(candidates(&key, &tree, info), [r"C:\helper.exe"]);
        assert!(candidates(&("fake.exe".into(), String::new()), &tree, info).is_empty());
    }
    #[test]
    fn climbs_past_same_name_parent_and_normalizes_local_env_paths() {
        let tree = vec![
            (10, 11, "subweb.exe".into()),
            (11, 12, "subweb.exe".into()),
            (12, 0, "MainApp.exe".into()),
        ];
        let info = |pid| {
            Some(match pid {
                10 => (r"C:\App\subweb.exe".into(), 30),
                11 => (r"C:\App\subweb.exe".into(), 20),
                12 => (r"C:\App\MainApp.exe".into(), 10),
                _ => return None,
            })
        };
        assert_eq!(
            candidates(&("subweb.exe".into(), String::new()), &tree, info),
            [r"C:\App\subweb.exe", r"C:\App\MainApp.exe"]
        );
        let expanded = normalize_local_exe(r#""%SystemRoot%\explorer.exe""#).unwrap();
        assert!(expanded.to_ascii_lowercase().ends_with(r"\explorer.exe"));
        assert!(load(&expanded).is_some());
        assert!(normalize_local_exe(r"\\server\share\app.exe").is_none());
        assert!(normalize_local_exe(r"%UNKNOWN_VAR%\app.exe").is_none());
    }
    #[test]
    fn shared_runtime_requires_a_matching_path() {
        let tree = vec![
            (1, 2, "WeChatAppEx.exe".into()),
            (3, 4, "WeChatAppEx.exe".into()),
        ];
        let info = |id| {
            Some(match id {
                1 => (r"C:\A\WeChatAppEx.exe".into(), 20),
                2 => (r"C:\A\WXWork.exe".into(), 10),
                3 => (r"C:\B\WeChatAppEx.exe".into(), 22),
                _ => (r"C:\B\Weixin.exe".into(), 12),
            })
        };
        let mut key = ("wechatappex.exe".into(), String::new());
        assert!(candidates(&key, &tree, info).is_empty());
        key.1 = r"C:\B\WeChatAppEx.exe".into();
        assert_eq!(candidates(&key, &tree, info)[0], r"C:\B\Weixin.exe");
        assert!(decode(None).is_some());
    }
    #[test]
    fn live_process_path_and_icon() {
        let (path, time) = image_info(std::process::id()).unwrap();
        assert!(time > 0);
        assert!(
            basename(&path).eq_ignore_ascii_case(
                std::env::current_exe()
                    .unwrap()
                    .file_name()
                    .unwrap()
                    .to_str()
                    .unwrap()
            )
        );
        let snapshot = apps::windows_apps::processes();
        assert!(
            snapshot
                .iter()
                .any(|(pid, _, _)| *pid == std::process::id())
        );
    }
    #[test]
    #[ignore = "requires a running Clash Lite instance"]
    fn running_core_uses_parent_icon() {
        let snapshot = apps::windows_apps::processes();
        let mut count = 0;
        for (pid, _, name) in &snapshot {
            if !name.eq_ignore_ascii_case("concord.exe") {
                continue;
            }
            let Some((path, _)) = image_info(*pid) else {
                continue;
            };
            let key = (name.to_lowercase(), path);
            let options = candidates(&key, &snapshot, image_info);
            assert!(options.len() >= 2);
            assert!(load(&options[0]).is_some());
            assert!(resolve(&key, &snapshot).is_some());
            println!("{} -> {} icon extracted", name, basename(&options[0]));
            count += 1;
        }
        assert!(count > 0);
    }
}
