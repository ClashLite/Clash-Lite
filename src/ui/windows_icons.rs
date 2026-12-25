//! Local Windows installation resources shared by the app picker and icon worker.
use super::exe_icon;
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use std::{path::Path, ptr::null_mut};
use windows::{
    Win32::{
        System::Com::*,
        UI::Shell::{IShellLinkW, SLGP_RAWPATH, ShellLink},
    },
    core::{HSTRING, Interface},
};
#[cfg(test)]
type Image = Option<(u32, u32, Vec<u8>)>;
struct Resource {
    path: String,
    index: i32,
}
impl Resource {
    fn new(raw: &str, index: i32) -> Option<Self> {
        let path = exe_icon::local_path(raw)?;
        Some(Self { path, index })
    }
    fn parse(raw: &str) -> Option<Self> {
        if let Some((path, index)) = raw.rsplit_once(',')
            && let Ok(n) = index.trim().parse()
        {
            return Self::new(path, n);
        }
        Self::new(raw, 0)
    }
    fn read_with_ctx(&self, ctx: &mut exe_icon::DecodeContext) -> exe_icon::ResolvedIcon {
        ctx.resource(&self.path, self.index)
    }
}
pub(super) struct App {
    pub name: String,
    pub title: String,
    pub path: String,
    icon: Option<Resource>,
}
#[derive(Default)]
pub(super) struct Index {
    pub apps: Vec<App>,
    resources: BTreeMap<String, Vec<Resource>>,
}
fn local(path: &str) -> bool {
    // SAFETY: local_path checks the ASCII drive prefix. The NUL-terminated HSTRING lives through the call.
    exe_icon::local_path(path).is_some_and(|p| unsafe {
        windows::Win32::Storage::FileSystem::GetDriveTypeW(&HSTRING::from(&p[..3])) == 3
    })
}
impl Index {
    fn add(&mut self, name: String, title: String, path: String, icon: Option<Resource>) {
        if local(&path) && Path::new(&path).is_file() {
            self.apps.push(App {
                name,
                title,
                path,
                icon,
            });
        }
    }
    // Only probe exact names derived from registration, never search an entire drive.
    fn install(&mut self, title: &str, dir: &str, raw: &str) {
        let name = title.trim().to_lowercase();
        let valid = !name.is_empty() && !name.contains(['\\', '/', ':', '"', '*', '?']);
        if let Some(icon) = Resource::parse(raw)
            && let Some(stem) = Path::new(&icon.path).file_stem().and_then(|s| s.to_str())
        {
            let key = format!("{}.exe", stem.to_lowercase());
            if valid && key != format!("{name}.exe") {
                self.resources
                    .entry(format!("{name}.exe"))
                    .or_default()
                    .push(Resource {
                        path: icon.path.clone(),
                        index: icon.index,
                    });
            }
            self.resources.entry(key).or_default().push(icon);
        }
        if valid && let Some(dir) = exe_icon::local_path(dir) {
            let key = format!("{name}.exe");
            let path = Path::new(&dir).join(&key);
            self.resources.entry(key).or_default().push(Resource {
                path: path.to_string_lossy().into_owned(),
                index: 0,
            });
        }
    }
    fn lookup_with_ctx(
        &self,
        name: &str,
        hint: &str,
        ctx: &mut exe_icon::DecodeContext,
    ) -> exe_icon::ResolvedIcon {
        for app in &self.apps {
            if app.name.eq_ignore_ascii_case(name)
                && (hint.is_empty() || hint.eq_ignore_ascii_case(&app.path))
                && let Some(image) = app
                    .icon
                    .as_ref()
                    .and_then(|r| r.read_with_ctx(ctx))
                    .or_else(|| ctx.load(&app.path))
                    .or_else(|| nearby_with_ctx(&app.path, ctx))
            {
                return Some(image);
            }
        }
        if !hint.is_empty() {
            return None;
        }
        self.resources
            .get(name)?
            .iter()
            .find_map(|r| r.read_with_ctx(ctx))
    }
    #[cfg(test)]
    fn lookup(&self, name: &str, hint: &str) -> Image {
        let mut ctx = exe_icon::DecodeContext::new(std::collections::HashSet::new());
        self.lookup_with_ctx(name, hint, &mut ctx)
            .and_then(|(_, img)| img)
    }
}
static INSTALLED_CACHE: Mutex<Option<(Instant, Arc<Index>)>> = Mutex::new(None);
pub(super) fn installed() -> Arc<Index> {
    let mut cache = INSTALLED_CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((time, index)) = cache.as_ref()
        && time.elapsed() < Duration::from_secs(60)
    {
        return index.clone();
    }
    let index = Arc::new(build());
    *cache = Some((Instant::now(), index.clone()));
    index
}
/// Drops the cached Start Menu / Registry installation index when hiding to tray.
pub(super) fn clear_cache() {
    // A background scan may be reading shortcuts. Never block the UI on
    // filesystem access when hiding the window. Its index expires after 60s.
    if let Ok(mut cache) = INSTALLED_CACHE.try_lock() {
        *cache = None;
    }
}
pub(super) fn nearby_with_ctx(
    raw: &str,
    ctx: &mut exe_icon::DecodeContext,
) -> exe_icon::ResolvedIcon {
    let path = exe_icon::normalize_local_exe(raw)?;
    if !ctx.is_fixed_drive(&path[..3]) {
        return None;
    }
    let exe = Path::new(&path);
    if !exe.is_file() {
        return None;
    }
    let dir = exe.parent()?;
    [
        exe.with_extension("ico"),
        dir.join("app.ico"),
        dir.join("icon.ico"),
        dir.join("resources/icon.ico"),
    ]
    .iter()
    .find_map(|p| ctx.resource(p.to_str()?, 0))
    .or_else(|| {
        // Match Product\[version]\[component]\service.exe only to a
        // catalogued Product.exe in that installation, never an arbitrary sibling.
        let index = installed();
        for base in dir.ancestors().take(3) {
            let stem = base.file_name()?.to_str()?;
            let folder = if stem.chars().all(|c| c.is_ascii_digit() || c == '.') {
                base.parent()?.file_name()?.to_str()?
            } else {
                stem
            };
            let main = base.join(format!("{folder}.exe"));
            let path = main.to_str()?;
            if !path.eq_ignore_ascii_case(raw)
                && index
                    .apps
                    .iter()
                    .any(|app| app.path.eq_ignore_ascii_case(path))
                && let Some(img) = ctx.load(path)
            {
                return Some(img);
            }
        }
        None
    })
}
pub(super) fn resolve_with_ctx(
    name: &str,
    hint: &str,
    ctx: &mut exe_icon::DecodeContext,
) -> exe_icon::ResolvedIcon {
    let name = name.to_lowercase();
    let key = if name.ends_with(".exe") {
        name
    } else {
        format!("{name}.exe")
    };
    let index = installed();
    index.lookup_with_ctx(&key, hint, ctx).or_else(|| {
        // Rule names can refer to an installation family or a service without an icon.
        let main = match key.as_str() {
            "qqnt.exe" => "qq.exe",
            "sangforserviceclient.exe" => "sangforcsclient.exe",
            _ => return None,
        };
        index.lookup_with_ctx(main, "", ctx)
    })
}
fn decode(buf: &[u16]) -> String {
    String::from_utf16_lossy(&buf[..buf.iter().position(|v| *v == 0).unwrap_or(buf.len())])
}
fn target(
    link: &IShellLinkW,
    file: &IPersistFile,
    path: &Path,
) -> windows::core::Result<(String, Option<Resource>)> {
    // Read the shortcut's raw path without resolving it or launching the application.
    // Reusing one `IShellLinkW`/`IPersistFile` across the scan avoids hundreds of COM activations.
    // SAFETY: Both interfaces belong to this apartment. The path and writable output slices live through each call.
    unsafe {
        file.Load(&HSTRING::from(path.as_os_str()), STGM_READ)?;
        let mut buffer = [0u16; 1024];
        link.GetPath(&mut buffer, null_mut(), SLGP_RAWPATH.0 as u32)?;
        let mut icon = [0u16; 1024];
        let mut index = 0;
        let resource = link
            .GetIconLocation(&mut icon, &mut index)
            .ok()
            .and_then(|_| Resource::new(&decode(&icon), index));
        Ok((decode(&buffer), resource))
    }
}
fn shortcuts(map: &mut Index, link: &IShellLinkW, file: &IPersistFile, dir: &Path, depth: usize) {
    use std::os::windows::fs::MetadataExt;
    if !local(dir.to_str().unwrap_or_default())
        || !dir
            .symlink_metadata()
            .is_ok_and(|m| m.file_attributes() & 0x400 == 0)
    {
        return;
    }
    let Ok(entries) = dir.read_dir() else { return };
    for entry in entries.flatten() {
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        let path = entry.path();
        if kind.is_dir() && depth > 0 {
            shortcuts(map, link, file, &path, depth - 1)
        } else if kind.is_file()
            && path
                .extension()
                .is_some_and(|x| x.eq_ignore_ascii_case("lnk"))
            && let Ok((dest, icon)) = target(link, file, &path)
            && let Some(dest) = exe_icon::normalize_local_exe(&dest)
            && let Some(name) = Path::new(&dest).file_name()
        {
            map.add(
                name.to_string_lossy().into_owned(),
                path.file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
                dest,
                icon,
            );
        }
    }
}
fn registry(map: &mut Index, branch: &str, view: u32) {
    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, REG_EXPAND_SZ, REG_SZ, RegCloseKey,
        RegEnumKeyExW, RegOpenKeyExW, RegQueryValueExW,
    };
    let subkey: Vec<u16> = format!("SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\{branch}\0")
        .encode_utf16()
        .collect();
    for root in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
        let mut key: HKEY = null_mut();
        // SAFETY: The predefined root is valid, subkey is NUL-terminated and key is writable.
        if unsafe { RegOpenKeyExW(root, subkey.as_ptr(), 0, KEY_READ | view, &mut key) } != 0 {
            continue;
        }
        let mut index = 0u32;
        loop {
            let mut name_buf = [0u16; 260];
            let mut name_len = name_buf.len() as u32;
            // SAFETY: key remains open and name_len specifies the writable UTF-16 capacity of name_buf.
            let rc = unsafe {
                RegEnumKeyExW(
                    key,
                    index,
                    name_buf.as_mut_ptr(),
                    &mut name_len,
                    null_mut(),
                    null_mut(),
                    null_mut(),
                    null_mut(),
                )
            };
            if rc != 0 {
                break;
            }
            index += 1;
            let entry_name = String::from_utf16_lossy(&name_buf[..name_len as usize]);
            if branch == "App Paths" && !entry_name.to_ascii_lowercase().ends_with(".exe") {
                continue;
            }
            let entry_w: Vec<u16> = entry_name.encode_utf16().chain([0]).collect();
            let mut entry_key: HKEY = null_mut();
            // SAFETY: key remains open, entry_w is NUL-terminated and entry_key is writable.
            if unsafe { RegOpenKeyExW(key, entry_w.as_ptr(), 0, KEY_READ | view, &mut entry_key) }
                != 0
            {
                continue;
            }
            use windows::core::w;
            let read = |field: windows::core::PCWSTR| {
                let mut value_type = 0u32;
                let mut data = [0u16; 1024];
                let mut bytes = (data.len() * size_of::<u16>()) as u32;
                // SAFETY: The name is a static wide literal. bytes bounds the writable data buffer on the open entry.
                let ok = unsafe {
                    RegQueryValueExW(
                        entry_key,
                        field.as_ptr(),
                        null_mut(),
                        &mut value_type,
                        data.as_mut_ptr().cast(),
                        &mut bytes,
                    )
                } == 0
                    && matches!(value_type, REG_SZ | REG_EXPAND_SZ);

                if ok { decode(&data) } else { String::new() }
            };
            if branch == "App Paths" {
                if let Some(dest) = exe_icon::normalize_local_exe(&read(w!(""))) {
                    let title = entry_name[..entry_name.len() - 4].to_owned();
                    map.add(entry_name, title, dest, None);
                }
            } else {
                map.install(
                    &read(w!("DisplayName")),
                    &read(w!("InstallLocation")),
                    &read(w!("DisplayIcon")),
                );
            }
            // SAFETY: This iteration owns the opened subkey. No reads follow the close.
            unsafe { RegCloseKey(entry_key) };
        }
        // SAFETY: The parent key was opened successfully and all enumeration has finished.
        unsafe { RegCloseKey(key) };
    }
}
fn build() -> Index {
    let mut map = Index::default();
    // SAFETY: All Shell interfaces stay on this thread and are released before balancing a successful COM initialization.
    unsafe {
        if CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok() {
            if let Ok(link) =
                CoCreateInstance::<_, IShellLinkW>(&ShellLink, None, CLSCTX_INPROC_SERVER)
                && let Ok(file) = link.cast::<IPersistFile>()
            {
                for base in [
                    dirs::data_dir(),
                    std::env::var_os("ProgramData").map(Into::into),
                ]
                .into_iter()
                .flatten()
                {
                    shortcuts(
                        &mut map,
                        &link,
                        &file,
                        &base.join("Microsoft/Windows/Start Menu/Programs"),
                        5,
                    );
                }
                for desktop in [
                    dirs::desktop_dir(),
                    std::env::var_os("PUBLIC").map(|p| std::path::PathBuf::from(p).join("Desktop")),
                ]
                .into_iter()
                .flatten()
                {
                    shortcuts(&mut map, &link, &file, &desktop, 1);
                }
                // Release COM objects explicitly BEFORE `CoUninitialize`.
                drop(file);
                drop(link);
            }
            CoUninitialize();
        }
    }

    use windows_sys::Win32::System::Registry::{KEY_WOW64_32KEY, KEY_WOW64_64KEY};
    for view in [KEY_WOW64_64KEY, KEY_WOW64_32KEY] {
        registry(&mut map, "App Paths", view);
        registry(&mut map, "Uninstall", view);
    }
    map.apps.shrink_to_fit();
    map
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses_resource_ids_without_accepting_network_or_streams() {
        let r = Resource::parse(r#""C:\Example, Inc\icons.dll",-42"#).unwrap();
        assert_eq!(r.index, -42);
        assert_eq!(r.path, r"C:\Example, Inc\icons.dll");
        for invalid in [
            r"\\host\share\a.ico",
            r"C:\a.exe:x.ico",
            r"C:\..\a.exe",
            r"relative.ico",
        ] {
            assert!(Resource::parse(invalid).is_none());
        }
    }
    #[test]
    fn shortcut_icon_can_be_an_independent_ico() {
        let mut index = Index::default();
        let path = exe_icon::normalize_local_exe(r"%SystemRoot%\explorer.exe").unwrap();
        let ico = concat!(env!("CARGO_MANIFEST_DIR"), r"\icons\icon.ico");
        let expected = exe_icon::resource(ico, 0).unwrap();
        index.add(
            "explorer.exe".into(),
            "Explorer".into(),
            path.clone(),
            Resource::new(ico, 0),
        );
        assert_eq!(index.lookup("explorer.exe", &path).unwrap(), expected);
    }
    #[test]
    fn registered_resources_and_install_dir() {
        let mut index = Index::default();
        index.install("Example", "", r"%SystemRoot%\System32\shell32.dll,2");
        assert!(index.lookup("example.exe", "").is_some());
        assert!(
            index
                .lookup("example.exe", r"D:\Other\example.exe")
                .is_none()
        );
        index.install("Explorer", "%SystemRoot%", "");
        assert!(index.lookup("explorer.exe", "").is_some());
    }
}
