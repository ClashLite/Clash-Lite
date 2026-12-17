use super::*;
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};
type Key = (String, String);
type Image = Option<Arc<RenderImage>>;

#[derive(Default)]
pub(super) struct Cache {
    images: HashMap<Key, (Image, Instant)>,
    pending: Vec<Key>,
    busy: bool,
    generation: u64,
}
impl Cache {
    pub fn clear(&mut self) {
        *self = Self {
            generation: self.generation.wrapping_add(1),
            ..Default::default()
        };
    }
    pub fn element(
        &self,
        name: &str,
        path: &str,
        fallback: Icon,
        t: Theme,
        cx: &Context<Dashboard>,
    ) -> gpui::AnyElement {
        let name = if name.is_empty() {
            basename(path)
        } else {
            name
        };
        let key = (name.to_lowercase(), path.to_owned());
        if !key.0.ends_with(".exe") {
            return icon(fallback, t.muted).into_any_element();
        }
        if let Some((image, stamp)) = self.images.get(&key)
            && stamp.elapsed() < Duration::from_secs(60)
        {
            if let Some(image) = image.clone() {
                return canvas(
                    |_, _, _| (),
                    move |b, _, w, _| {
                        let _ = w.paint_image(b, b, Default::default(), image, 0, false);
                    },
                )
                .size(px(19.))
                .flex_none()
                .into_any_element();
            }
            return icon(fallback, t.muted).into_any_element();
        }
        // Rules can contain thousands of off-screen entries. Queue only painted rows.
        let view = cx.weak_entity();
        let generation = self.generation;
        div()
            .relative()
            .size(px(19.))
            .flex_none()
            .child(icon(fallback, t.muted))
            .child(
                canvas(
                    |_, _, _| (),
                    move |b, _, window, cx| {
                        if window.content_mask().bounds.intersects(&b) {
                            cx.defer(move |cx| {
                                let _ = view.update(cx, |this, cx| {
                                    if this.app_icons.generation == generation {
                                        this.app_icons.enqueue(key, cx);
                                    }
                                });
                            });
                        }
                    },
                )
                .absolute()
                .inset_0()
                .size_full(),
            )
            .into_any_element()
    }
    fn enqueue(&mut self, key: Key, cx: &mut Context<Dashboard>) {
        if self
            .images
            .get(&key)
            .is_some_and(|(_, stamp)| stamp.elapsed() < Duration::from_secs(60))
        {
            return;
        }
        if self.images.len() >= 128
            && let Some(old) = self
                .images
                .iter()
                .min_by_key(|(_, (_, stamp))| *stamp)
                .map(|(key, _)| key.clone())
        {
            self.images.remove(&old);
        }
        self.images.insert(key.clone(), (None, Instant::now()));
        self.pending.push(key);
        if self.busy {
            return;
        }
        self.busy = true;
        let generation = self.generation;
        cx.spawn(async move |this, cx| {
            loop {
                let Ok(batch) = this.update(cx, |this, _| {
                    let cache = &mut this.app_icons;
                    if cache.generation != generation {
                        return vec![];
                    }
                    let pending = &mut cache.pending;
                    let count = pending.len().min(16);
                    if count == 0 {
                        cache.busy = false;
                    }
                    pending.drain(..count).collect::<Vec<_>>()
                }) else {
                    break;
                };
                if batch.is_empty() {
                    break;
                }
                let results = cx
                    .background_executor()
                    .spawn(async move {
                        let snapshot = apps::windows_apps::processes();
                        batch
                            .into_iter()
                            .map(|key| {
                                let image = resolve(&key, &snapshot);
                                (key, image)
                            })
                            .collect::<Vec<_>>()
                    })
                    .await;
                if this
                    .update(cx, |this, cx| {
                        if this.app_icons.generation == generation {
                            for (key, image) in results {
                                if let Some(entry) = this.app_icons.images.get_mut(&key) {
                                    *entry = (image, Instant::now());
                                }
                            }
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
    }
}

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
    matches!(
        name,
        "msedgewebview2.exe"
            | "concord.exe"
            | "node.exe"
            | "python.exe"
            | "pythonw.exe"
            | "javaw.exe"
            | "java.exe"
            | "electron.exe"
            | "cefsubprocess.exe"
    ) || [
        "helper",
        "renderer",
        "crashpad",
        "subprocess",
        "webviewhost",
    ]
    .iter()
    .any(|part| name.contains(part))
}
fn owner(
    pid: u32,
    mut born: u64,
    snapshot: &[(u32, u32, String)],
    info: &impl Fn(u32) -> Option<(String, u64)>,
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
        if !helper(&name) {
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
    info: impl Fn(u32) -> Option<(String, u64)>,
) -> Vec<String> {
    let (name, hint) = key;
    let mut own = None;
    let mut parent = None;
    // Concord reports no PID. Never guess between unrelated owners of
    // the same helper binary.
    for (pid, _, exe) in snapshot {
        if exe.to_lowercase() != *name {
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
        let app = owner(*pid, time, snapshot, &info);
        if own.is_some() && (own.as_ref() != Some(&path) || parent != app) {
            if own.as_ref() != Some(&path) {
                return vec![];
            }
            parent = None;
            break;
        }
        own = Some(path);
        parent = app;
    }
    let own = own.or_else(|| (!hint.is_empty()).then(|| hint.clone()));
    if helper(name) {
        parent.into_iter().chain(own).collect()
    } else {
        own.into_iter().chain(parent).collect()
    }
}
fn resolve(key: &Key, snapshot: &[(u32, u32, String)]) -> Image {
    if !helper(&key.0)
        && !key.1.is_empty()
        && let Some(img) = load(&key.1)
    {
        return Some(img);
    }
    candidates(key, snapshot, image_info)
        .into_iter()
        .find_map(|path| load(&path))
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

pub(super) fn load(path: &str) -> Option<Arc<RenderImage>> {
    let bytes = path.as_bytes();
    if !bytes.first()?.is_ascii_alphabetic()
        || bytes.get(1..3) != Some(b":\\")
        || !path.get(3..)?.to_ascii_lowercase().ends_with(".exe")
        || path[3..].contains([':', '\0'])
    {
        return None;
    }
    // Read icon resources only from local drives. Never resolve UNC paths or launch an EXE.
    unsafe {
        if GetDriveTypeW(&HSTRING::from(&path[..3])) != 3 {
            return None;
        }
        CoInitializeEx(None, COINIT_MULTITHREADED).ok().ok()?;
        let image = bitmap(path);
        CoUninitialize();
        image
    }
}
fn bitmap(path: &str) -> Option<Arc<RenderImage>> {
    // WIC copies the icon. Release the HICON immediately, including on conversion failure.
    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let mut icon = HICON::default();
        if ExtractIconExW(&HSTRING::from(path), 0, Some(&mut icon), None, 1) != 1
            || icon.is_invalid()
        {
            return None;
        }
        let bitmap = factory.CreateBitmapFromHICON(icon);
        let _ = DestroyIcon(icon);
        let source = WICConvertBitmapSource(&GUID_WICPixelFormat32bppBGRA, &bitmap.ok()?).ok()?;
        let (mut width, mut height) = (0, 0);
        source.GetSize(&mut width, &mut height).ok()?;
        if !(1..=256).contains(&width) || !(1..=256).contains(&height) {
            return None;
        }
        let mut pixels = image::RgbaImage::new(width, height);
        source
            .CopyPixels(std::ptr::null(), width * 4, pixels.as_mut())
            .ok()?;
        Some(Arc::new(RenderImage::new([image::Frame::new(pixels)])))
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
