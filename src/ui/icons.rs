use super::*;
#[cfg(any(target_os = "macos", test))]
use clashlite::service::Status;
use nsh_core::element::ImageSrc;

pub(in crate::ui) const ICON_CHEVRON: &str = r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="m9 6 6 6-6 6"/></svg>"#;
pub(in crate::ui) const ICON_EXPORT: &str = r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M12 4v11"/><path d="M7.5 11.5 12 16l4.5-4.5"/><path d="M4 17v2a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-2"/></svg>"#;
pub(in crate::ui) const ICON_ARROW_UP_RIGHT: &str = r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><path d="M7 17 17 7M9 7h8v8"/></svg>"#;

#[cfg(any(target_os = "macos", test))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub(super) enum TrayIcon {
    Stopped,
    Default,
    System,
    Tun,
}

/// Monochrome cat silhouette derived from `icons/icon.svg` without the colored circle,
/// used as a template on non-Windows platforms.
#[cfg(all(not(windows), any(target_os = "macos", test)))]
const TRAY_GLYPH_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="48 64 304 282">
  <path fill="#ffffff" fill-rule="evenodd" d="
    M 82 184
    C 78 147 82 112 95 86 Q 100 74 111 82
    Q 136 99 166 124 Q 200 114 234 124
    Q 264 99 289 82 Q 300 74 305 86
    C 318 112 322 147 318 184
    C 332 204 340 219 340 238
    C 340 287 275 334 200 334
    C 125 334 60 287 60 238
    C 60 219 68 204 82 184 Z
    M 124 232 a 18 24 0 1 0 36 0 a 18 24 0 1 0 -36 0 Z
    M 230 239 C 237 208 284 208 291 239
    C 293 248 281 251 279 242
    C 274 224 247 224 242 242
    C 240 251 228 248 230 239 Z
    M 183 268 Q 179 261 188 260
    Q 200 258 212 260 Q 221 261 217 268
    L 205 280 Q 200 285 195 280 Z"/>
</svg>"##;

pub(super) fn app_icon() -> ImageSrc {
    thread_local! {
        static APP: std::cell::OnceCell<ImageSrc> = const { std::cell::OnceCell::new() };
    }
    APP.with(|cell| {
        cell.get_or_init(|| {
            let img = image::load_from_memory(include_bytes!("../../icons/tray-default.png"))
                .expect("bundled app icon")
                .into_rgba8();
            let (w, h) = img.dimensions();
            ImageSrc::rgba(w, h, img.into_raw())
        })
        .clone()
    })
}

#[cfg(any(target_os = "macos", test))]
impl TrayIcon {
    pub(super) fn for_status(status: &Status) -> Self {
        use clashlite::network::Mode;
        if status.phase != Phase::Running {
            return Self::Stopped;
        }
        match status.network {
            Mode::Local => Self::Default,
            Mode::System => Self::System,
            Mode::Tun | Mode::Both => Self::Tun,
        }
    }

    #[cfg(not(windows))]
    pub(super) fn is_lit(self) -> bool {
        matches!(self, Self::System | Self::Tun)
    }

    pub(super) fn pixels(self) -> &'static image::RgbaImage {
        // NSH and the macOS speed overlay share the same decoded RGBA buffer.
        static CACHE: [std::sync::OnceLock<image::RgbaImage>; 4] =
            [const { std::sync::OnceLock::new() }; 4];
        CACHE[self as usize].get_or_init(|| self.decode())
    }

    #[cfg(windows)]
    fn decode(self) -> image::RgbaImage {
        let png: &[u8] = match self {
            Self::Stopped => include_bytes!("../../icons/tray-stopped.png"),
            Self::Default => include_bytes!("../../icons/tray-default.png"),
            Self::System => include_bytes!("../../icons/tray-system.png"),
            Self::Tun => include_bytes!("../../icons/tray-tun.png"),
        };
        image::load_from_memory(png)
            .expect("bundled tray icon")
            .into_rgba8()
    }

    #[cfg(not(windows))]
    fn decode(self) -> image::RgbaImage {
        let raster =
            nsh_core::svg::rasterize(TRAY_GLYPH_SVG.as_bytes(), 64).expect("bundled tray glyph");
        let mut img = image::RgbaImage::from_raw(raster.width, raster.height, raster.pixels)
            .expect("tray glyph dimensions");
        let scale = if self.is_lit() { 1.0_f32 } else { 0.40_f32 };
        for px in img.pixels_mut() {
            if px[3] > 0 {
                px[0] = 255;
                px[1] = 255;
                px[2] = 255;
                px[3] = ((f32::from(px[3]) * scale).round()).clamp(0., 255.) as u8;
            }
        }
        img
    }

    pub(super) fn image(self) -> ImageSrc {
        thread_local! {
            static IMAGES: [std::cell::OnceCell<ImageSrc>; 4] = Default::default();
        }
        IMAGES.with(|cache| {
            cache[self as usize]
                .get_or_init(|| {
                    let pixels = self.pixels();
                    ImageSrc::rgba(pixels.width(), pixels.height(), pixels.as_raw())
                })
                .clone()
        })
    }
}

#[cfg(any(windows, target_os = "macos"))]
mod native {
    use super::*;
    #[cfg(windows)]
    use std::collections::HashSet;
    use std::{
        cell::RefCell,
        collections::HashMap,
        time::{Duration, Instant},
    };
    type Key = (String, String);
    #[cfg(windows)]
    type BatchResult = Vec<(Key, Option<(String, Option<(u32, u32, Vec<u8>)>)>)>;
    #[cfg(target_os = "macos")]
    type BatchResult = Vec<(Key, Option<(u32, u32, Vec<u8>)>)>;

    const MAX_CACHE: usize = 96;
    const MISS_RETRY: Duration = Duration::from_secs(60);
    const WORKER_IDLE_TIMEOUT: Duration = Duration::from_secs(15);

    static ACTIVE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

    pub(in crate::ui) fn set_active(active: bool) {
        ACTIVE.store(active, std::sync::atomic::Ordering::Relaxed);
        if !active {
            // Release any pending slots that were cancelled mid-batch so
            // re-entering Rules/Connections cleanly re-requests them.
            CACHE.with_borrow_mut(|cache| {
                cache.retain(|_, entry| !matches!(entry.slot, Slot::Pending));
            });
        }
    }

    fn worker_should_continue() -> bool {
        clashlite::session::VISIBLE.load(std::sync::atomic::Ordering::Relaxed)
            && ACTIVE.load(std::sync::atomic::Ordering::Relaxed)
    }

    enum Slot {
        Pending,
        Resolved(ImageSrc),
        Missing(Instant),
    }

    struct CacheEntry {
        last_used: Instant,
        slot: Slot,
    }

    struct WorkerJob {
        batch: Vec<Key>,
        #[cfg(windows)]
        known_resources: HashSet<String>,
        reply: async_channel::Sender<BatchResult>,
    }

    thread_local! {
        static CACHE: RefCell<HashMap<Key, CacheEntry>> = RefCell::default();
        /// Shared `ImageSrc` table keyed by canonical Windows icon resource
        /// (`"stock"` or lowercase `"path|index"`), so helper/child processes
        /// and aliases resolving to the same EXE/ICO/DLL share one GPU texture.
        #[cfg(windows)]
        static RESOURCES: RefCell<HashMap<String, (Instant, ImageSrc)>> = RefCell::default();
        static TX: RefCell<Option<async_channel::Sender<Key>>> = const { RefCell::new(None) };
        static WORKER: RefCell<Option<std::sync::mpsc::Sender<WorkerJob>>> = const { RefCell::new(None) };
    }

    fn dispatch_worker(job: WorkerJob) {
        let mut job = Some(job);
        WORKER.with_borrow_mut(|slot| {
            if let Some(tx) = slot.as_ref() {
                if let Err(err) = tx.send(job.take().expect("job")) {
                    job = Some(err.0);
                    *slot = None;
                } else {
                    return;
                }
            }
            let (tx, rx) = std::sync::mpsc::channel::<WorkerJob>();
            let _ = tx.send(job.take().expect("job"));
            *slot = Some(tx);
            let _ = std::thread::Builder::new()
                .name("icon-worker".into())
                .spawn(move || {
                    while let Ok(job) = rx.recv_timeout(WORKER_IDLE_TIMEOUT) {
                        if !worker_should_continue() {
                            let _ = job.reply.send_blocking(Vec::new());
                            continue;
                        }
                        #[cfg(windows)]
                        let result = {
                            let snapshot = apps::windows_apps::processes();
                            let mut ctx = exe_icon::DecodeContext::new(job.known_resources);
                            let mut out = Vec::with_capacity(job.batch.len());
                            for key in job.batch {
                                if !worker_should_continue() {
                                    break;
                                }
                                let raw = exe_icon::resolve_with_ctx(&key, &snapshot, &mut ctx);
                                out.push((key, raw));
                            }
                            out
                        };
                        #[cfg(target_os = "macos")]
                        let result = {
                            let snapshot = apps::macos_apps::processes();
                            let mut out = Vec::with_capacity(job.batch.len());
                            for key in job.batch {
                                if !worker_should_continue() {
                                    break;
                                }
                                let raw = macos_icon::resolve(&key, &snapshot);
                                out.push((key, raw));
                            }
                            out
                        };
                        let _ = job.reply.send_blocking(result);
                    }
                });
        });
    }

    pub(in crate::ui) fn init(owner: Owner, rev: Signal<u64>) {
        if TX.with_borrow(|slot| slot.as_ref().is_some_and(|tx| !tx.is_closed())) {
            return;
        }
        let (tx, rx) = async_channel::bounded::<Key>(256);
        TX.with_borrow_mut(|slot| *slot = Some(tx));
        // Bind the worker to the app's root owner so transient effect/dynamic
        // rebuilds (e.g. switching between Connections and Rules) never cancel it.
        run_task(owner, async move {
            while let Ok(first) = rx.recv().await {
                let mut batch = vec![first];
                while let Ok(next) = rx.try_recv() {
                    if !batch.contains(&next) {
                        batch.push(next);
                    }
                }
                if !worker_should_continue() {
                    CACHE.with_borrow_mut(|cache| {
                        for key in &batch {
                            if cache
                                .get(key)
                                .is_some_and(|e| matches!(e.slot, Slot::Pending))
                            {
                                cache.remove(key);
                            }
                        }
                    });
                    continue;
                }
                let batch_keys = batch.clone();
                #[cfg(windows)]
                let known_resources: HashSet<String> =
                    RESOURCES.with_borrow(|res| res.keys().cloned().collect());
                let (reply, done) = async_channel::bounded(1);
                dispatch_worker(WorkerJob {
                    batch,
                    #[cfg(windows)]
                    known_resources,
                    reply,
                });
                {
                    let results = done.recv().await.unwrap_or_default();
                    let completed = results.len();
                    let still_visible =
                        clashlite::session::VISIBLE.load(std::sync::atomic::Ordering::Relaxed);
                    let now = Instant::now();
                    let mut changed = false;
                    CACHE.with_borrow_mut(|cache| {
                        // Drop any uncompleted keys (e.g. cancelled when leaving the page)
                        // from `Pending` so revisiting the page retries them cleanly.
                        // Workers process in order and only cancel the remaining suffix.
                        for key in &batch_keys[completed..] {
                            if cache
                                .get(key)
                                .is_some_and(|e| matches!(e.slot, Slot::Pending))
                            {
                                cache.remove(key);
                            }
                        }
                        if !still_visible || results.is_empty() {
                            return;
                        }
                        #[cfg(windows)]
                        RESOURCES.with_borrow_mut(|resources| {
                            for (key, resolved) in results {
                                let src = resolved.and_then(|(res_key, pixels)| {
                                    if let Some((stamp, existing)) = resources.get_mut(&res_key) {
                                        *stamp = now;
                                        return Some(existing.clone());
                                    }
                                    let (w, h, p) = pixels?;
                                    let img = ImageSrc::rgba(w, h, p);
                                    resources.insert(res_key, (now, img.clone()));
                                    Some(img)
                                });
                                if let Some(entry) = cache.get_mut(&key) {
                                    entry.last_used = now;
                                    entry.slot = match src {
                                        Some(img) => Slot::Resolved(img),
                                        None => Slot::Missing(now),
                                    };
                                    changed = true;
                                }
                            }
                            // A later result can refer to an existing resource without
                            // sending pixels. Evict only after the entire batch has used it.
                            while resources.len() > MAX_CACHE {
                                let Some(old) = resources
                                    .iter()
                                    .min_by_key(|(_, (t, _))| *t)
                                    .map(|(key, _)| key.clone())
                                else {
                                    break;
                                };
                                resources.remove(&old);
                            }
                        });
                        #[cfg(target_os = "macos")]
                        for (key, raw) in results {
                            if let Some(entry) = cache.get_mut(&key) {
                                entry.last_used = now;
                                entry.slot = match raw {
                                    Some((w, h, p)) => Slot::Resolved(ImageSrc::rgba(w, h, p)),
                                    None => Slot::Missing(now),
                                };
                                changed = true;
                            }
                        }
                    });
                    if changed && ACTIVE.load(std::sync::atomic::Ordering::Relaxed) {
                        rev.set(rev.get_untracked().wrapping_add(1));
                    }
                }
            }
        });
    }

    /// Returns `Some(Some(src))` when resolved, `Some(None)` when known missing
    /// within the retry backoff, or `None` when uncached/pending.
    pub(super) fn peek(name: &str, path: &str) -> Option<Option<ImageSrc>> {
        let key = (name.to_lowercase(), path.to_owned());
        let now = Instant::now();
        CACHE.with_borrow_mut(|cache| {
            let entry = cache.get_mut(&key)?;
            match &entry.slot {
                Slot::Resolved(src) => {
                    entry.last_used = now;
                    Some(Some(src.clone()))
                }
                Slot::Missing(at) if at.elapsed() < MISS_RETRY => {
                    entry.last_used = now;
                    Some(None)
                }
                Slot::Pending | Slot::Missing(_) => None,
            }
        })
    }

    fn evict_one_non_pending(cache: &mut HashMap<Key, CacheEntry>) -> bool {
        let Some(old) = cache
            .iter()
            .filter(|(_, e)| !matches!(e.slot, Slot::Pending))
            .min_by_key(|(_, e)| e.last_used)
            .map(|(k, _)| k.clone())
        else {
            return false;
        };
        cache.remove(&old);
        true
    }

    pub(super) fn get(owner: Owner, rev: Signal<u64>, name: &str, path: &str) -> Option<ImageSrc> {
        init(owner, rev);
        let key = (name.to_lowercase(), path.to_owned());
        let now = Instant::now();
        CACHE.with_borrow_mut(|cache| {
            if let Some(entry) = cache.get_mut(&key) {
                entry.last_used = now;
                match &entry.slot {
                    Slot::Resolved(src) => return Some(src.clone()),
                    Slot::Pending => return None,
                    Slot::Missing(at) if at.elapsed() < MISS_RETRY => return None,
                    Slot::Missing(_) => {}
                }
            }
            if TX.with_borrow(|slot| {
                slot.as_ref()
                    .is_some_and(|q| q.try_send(key.clone()).is_ok())
            }) {
                if !cache.contains_key(&key) {
                    while cache.len() >= MAX_CACHE && evict_one_non_pending(cache) {}
                }
                cache.insert(
                    key,
                    CacheEntry {
                        last_used: now,
                        slot: Slot::Pending,
                    },
                );
            }
            None
        })
    }
    pub(in crate::ui) fn clear_cache() {
        CACHE.with_borrow_mut(|cache| {
            cache.clear();
            cache.shrink_to_fit();
        });
        #[cfg(windows)]
        {
            RESOURCES.with_borrow_mut(|res| {
                res.clear();
                res.shrink_to_fit();
            });
            super::windows_icons::clear_cache();
        }
        // Drop the worker channel so the idle worker thread exits promptly.
        WORKER.with_borrow_mut(|slot| *slot = None);
    }

    #[cfg(test)]
    #[test]
    fn cache_eviction_skips_pending_slots() {
        let base = Instant::now();
        let mut cache = HashMap::new();
        cache.insert(
            ("pending".to_owned(), "p".to_owned()),
            CacheEntry {
                last_used: base,
                slot: Slot::Pending,
            },
        );
        cache.insert(
            ("old-miss".to_owned(), "m1".to_owned()),
            CacheEntry {
                last_used: base + Duration::from_millis(10),
                slot: Slot::Missing(base),
            },
        );
        cache.insert(
            ("new-miss".to_owned(), "m2".to_owned()),
            CacheEntry {
                last_used: base + Duration::from_millis(20),
                slot: Slot::Missing(base),
            },
        );
        assert!(evict_one_non_pending(&mut cache));
        assert!(cache.contains_key(&("pending".to_owned(), "p".to_owned())));
        assert!(!cache.contains_key(&("old-miss".to_owned(), "m1".to_owned())));
        assert!(evict_one_non_pending(&mut cache));
        assert!(!evict_one_non_pending(&mut cache));
        assert!(cache.contains_key(&("pending".to_owned(), "p".to_owned())));
    }
}
#[cfg(any(windows, target_os = "macos"))]
pub(super) use native::{clear_cache as clear_native_cache, init, set_active as set_native_active};
fn mark_box(native: Option<ImageSrc>, site: Option<ImageSrc>, size: f32) -> View {
    let container = view()
        .w(px(size))
        .h(px(size))
        .items_center()
        .justify_center();
    if let Some(src) = native {
        container.child(image(src).w(px(size)).h(px(size)))
    } else if let Some(src) = site {
        container
            .bg(rgb(0xffffff))
            .rounded(px(size * 0.28))
            .child(image(src).w(px(size * 0.76)).h(px(size * 0.76)))
    } else {
        container.text_color(muted()).child(glyph(Page::Links))
    }
}
pub(super) fn mark(i: Inputs, name: &str, path: &str, host: &str, size: f32) -> AnyElement {
    // Several unrelated apps can share a WebView2 executable and path.
    // Without a PID, use a verified destination mark for known web services.
    #[cfg(windows)]
    if (name.eq_ignore_ascii_case("msedgewebview2.exe")
        || name.eq_ignore_ascii_case("msedgewebview2"))
        && let Some(site) = site_icons::webview_mark(host)
    {
        return mark_box(None, Some(site), size).into_element();
    }
    let site = site_icons::lookup(host);
    // Fixed offline site marks never change after startup; skipping `dynamic`
    // avoids recreating their image nodes during parent layout rebuilds.
    if name.is_empty() {
        return mark_box(None, site, size).into_element();
    }
    // Already-resolved native icons need no reactive `dynamic` subscription,
    // avoiding rebuild cascades whenever other icons finish decoding.
    #[cfg(any(windows, target_os = "macos"))]
    if let Some(resolved) = native::peek(name, path) {
        if let Some(src) = resolved {
            return mark_box(Some(src), site, size).into_element();
        }
        #[cfg(windows)]
        if site.is_none()
            && let Some(stock) = native::peek("", "")
        {
            return mark_box(stock, None, size).into_element();
        }
        #[cfg(not(windows))]
        return mark_box(None, site, size).into_element();
    }
    let name = name.to_owned();
    let path = path.to_owned();
    dynamic(move || {
        #[cfg(any(windows, target_os = "macos"))]
        let native = {
            if let Some(resolved) = native::peek(&name, &path) {
                #[cfg(windows)]
                {
                    resolved.or_else(|| {
                        // Share one Windows stock application icon across unresolved processes.
                        if site.is_none() {
                            if let Some(stock) = native::peek("", "") {
                                stock
                            } else {
                                let _ = i.icon_rev.get();
                                native::get(i.owner, i.icon_rev, "", "")
                            }
                        } else {
                            None
                        }
                    })
                }
                #[cfg(not(windows))]
                resolved
            } else {
                let _ = i.icon_rev.get();
                let icon = native::get(i.owner, i.icon_rev, &name, &path);
                #[cfg(windows)]
                let icon = icon.or_else(|| {
                    if site.is_none() {
                        native::get(i.owner, i.icon_rev, "", "")
                    } else {
                        None
                    }
                });
                icon
            }
        };
        #[cfg(not(any(windows, target_os = "macos")))]
        let native = {
            let _ = (&i, &name, &path);
            None::<ImageSrc>
        };
        mark_box(native, site.clone(), size)
    })
    .into_element()
}
/// Fixed vendor mark for a connectivity test target, using the same cached
/// offline asset and container as the Test page site tiles.
pub(super) fn probe_mark(
    i: Inputs,
    target: clashlite::proxy::ProbeTarget,
    size: f32,
) -> AnyElement {
    mark(i, "", "", site_icons::probe_host(target), size)
}

#[test]
fn tray_tracks_active_takeover_and_reuses_pixels() {
    use clashlite::network::Mode;
    let mut status = Status {
        network: Mode::Both,
        ..Default::default()
    };
    for phase in [Phase::Idle, Phase::Connecting, Phase::Starting] {
        status.phase = phase;
        assert_eq!(TrayIcon::for_status(&status), TrayIcon::Stopped);
    }
    status.phase = Phase::Running;
    for (mode, expected) in [
        (Mode::Local, TrayIcon::Default),
        (Mode::System, TrayIcon::System),
        (Mode::Tun, TrayIcon::Tun),
        (Mode::Both, TrayIcon::Tun),
    ] {
        status.network = mode;
        assert_eq!(TrayIcon::for_status(&status), expected);
    }
    for icon in [
        TrayIcon::Stopped,
        TrayIcon::Default,
        TrayIcon::System,
        TrayIcon::Tun,
    ] {
        let pixels = icon.pixels();
        let _ = icon.image();
        assert!(std::ptr::eq(pixels, icon.pixels()));
        assert_eq!(pixels.dimensions(), (64, 64));
        assert_eq!(pixels.get_pixel(0, 0)[3], 0);
        #[cfg(windows)]
        {
            let [r, g, b, a] = pixels.get_pixel(32, 8).0;
            assert_eq!(a, 255);
            assert!(match icon {
                TrayIcon::Stopped => b.abs_diff(r) < 50 && r < 210,
                TrayIcon::Default => b > g && g > r,
                TrayIcon::System => r > g && g > b,
                TrayIcon::Tun => b > r && r > g,
            });
        }
        // Monochrome template: every visible pixel is pure white with state-based alpha.
        #[cfg(not(windows))]
        for px in pixels.pixels() {
            if px[3] > 0 {
                assert_eq!((px[0], px[1], px[2]), (255, 255, 255));
            }
        }
    }
    #[cfg(not(windows))]
    {
        let lit = TrayIcon::System.pixels().get_pixel(32, 32)[3];
        let dim = TrayIcon::Default.pixels().get_pixel(32, 32)[3];
        assert_eq!(lit, 255);
        assert_eq!(TrayIcon::Tun.pixels().get_pixel(32, 32)[3], 255);
        assert!(dim > 60 && dim < 160, "dimmed alpha should be muted: {dim}");
        assert_eq!(TrayIcon::Stopped.pixels().get_pixel(32, 32)[3], dim);
    }
}

#[cfg(windows)]
#[test]
fn native_icon_worker_survives_child_owner_disposal() {
    let was_visible = clashlite::session::VISIBLE.swap(true, std::sync::atomic::Ordering::Relaxed);
    #[component]
    fn IconOwnerPreview() -> impl IntoElement {
        let root_owner = Owner::current();
        let rev = signal(0u64);
        let stage = signal(0u8);
        let path = std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap())
            .join("explorer.exe")
            .to_string_lossy()
            .into_owned();
        // Calling `icons::init` inside a reactive `effect` used to attach the worker
        // to the effect's transient owner; re-running the effect killed the worker.
        effect(move || {
            let _ = stage.get();
            native::init(root_owner, rev);
        });
        view()
            .child(
                button()
                    .on_press(move || stage.set(1))
                    .child(text("switch")),
            )
            .child(dynamic(move || {
                let _ = rev.get();
                if stage.get() == 0 {
                    return text("stage-0").into_element();
                }
                if native::get(root_owner, rev, "explorer.exe", &path).is_some() {
                    text("icon-loaded").into_element()
                } else {
                    text("icon-pending").into_element()
                }
            }))
    }
    native::clear_cache();
    let config = nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<IconOwnerPreview>());
    let mut app = nsh_testing::Headless::start(config).unwrap();
    app.wait_for("stage-0").unwrap();
    // Trigger the effect to re-run and dispose its first child Owner, then query an icon.
    app.press("switch").unwrap();
    app.wait_for("icon-loaded").unwrap();
    native::clear_cache();
    clashlite::session::VISIBLE.store(was_visible, std::sync::atomic::Ordering::Relaxed);
}
