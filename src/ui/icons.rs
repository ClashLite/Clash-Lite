use super::*;
use clashlite::service::Status;
use nsh_core::element::ImageSrc;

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
#[cfg(not(windows))]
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
    use std::{
        cell::RefCell,
        collections::HashMap,
        time::{Duration, Instant},
    };
    type Key = (String, String);
    type Cache = HashMap<Key, (Instant, Option<ImageSrc>)>;
    thread_local! {
        static CACHE: RefCell<Cache>=RefCell::default();
        static TX: std::cell::OnceCell<async_channel::Sender<Key>>=const{std::cell::OnceCell::new()};
    }
    pub(in crate::ui) fn init(rev: Signal<u64>) {
        if TX.with(|cell| cell.get().is_some()) {
            return;
        }
        let (tx, rx) = async_channel::bounded::<Key>(64);
        if TX.with(|cell| cell.set(tx)).is_err() {
            return;
        }
        spawn(async move {
            while let Ok(first) = rx.recv().await {
                let mut batch = vec![first];
                while let Ok(next) = rx.try_recv() {
                    batch.push(next);
                }
                let (tx, done) = async_channel::bounded(1);
                std::thread::spawn(move || {
                    #[cfg(windows)]
                    let snapshot = apps::windows_apps::processes();
                    #[cfg(target_os = "macos")]
                    let snapshot = apps::macos_apps::processes();
                    let result = batch
                        .into_iter()
                        .map(|key| {
                            #[cfg(windows)]
                            let raw = exe_icon::resolve(&key, &snapshot);
                            #[cfg(target_os = "macos")]
                            let raw = macos_icon::resolve(&key, &snapshot);
                            (key, raw)
                        })
                        .collect::<Vec<_>>();
                    let _ = tx.send_blocking(result);
                });
                if let Ok(results) = done.recv().await
                    && clashlite::session::VISIBLE.load(std::sync::atomic::Ordering::Relaxed)
                {
                    CACHE.with_borrow_mut(|cache| {
                        for (key, raw) in results {
                            if let Some(entry) = cache.get_mut(&key) {
                                entry.1 = raw.map(|(w, h, p)| ImageSrc::rgba(w, h, p));
                            }
                        }
                    });
                    rev.set(rev.get_untracked().wrapping_add(1));
                }
            }
        });
    }
    pub(super) fn get(name: &str, path: &str) -> Option<ImageSrc> {
        let key = (name.to_lowercase(), path.to_owned());
        CACHE.with_borrow_mut(|cache| {
            if let Some((stamp, src)) = cache.get(&key)
                && stamp.elapsed() < Duration::from_secs(60)
            {
                return src.clone();
            }
            if TX.with(|tx| tx.get().is_some_and(|q| q.try_send(key.clone()).is_ok())) {
                if cache.len() >= 128
                    && let Some(old) = cache
                        .iter()
                        .min_by_key(|(_, v)| v.0)
                        .map(|(k, _)| k.clone())
                {
                    cache.remove(&old);
                }
                cache.insert(key, (Instant::now(), None));
            }
            None
        })
    }
    pub(in crate::ui) fn clear_cache() {
        CACHE.with_borrow_mut(|cache| {
            cache.clear();
            cache.shrink_to_fit();
        });
    }
}
#[cfg(any(windows, target_os = "macos"))]
pub(super) use native::{clear_cache as clear_native_cache, init};
pub(super) fn mark(i: Inputs, name: &str, path: &str, host: &str, size: f32) -> AnyElement {
    let site = site_icons::lookup(host);
    // Fixed offline site marks never change after startup; skipping `dynamic`
    // avoids recreating their image nodes during parent layout rebuilds.
    if name.is_empty() {
        let container = view()
            .w(px(size))
            .h(px(size))
            .items_center()
            .justify_center();
        return if let Some(src) = site {
            container
                .bg(rgb(0xffffff))
                .rounded(px(size * 0.28))
                .child(image(src).w(px(size * 0.76)).h(px(size * 0.76)))
                .into_element()
        } else {
            container
                .text_color(muted())
                .child(glyph(Page::Links))
                .into_element()
        };
    }
    let name = name.to_owned();
    let path = path.to_owned();
    dynamic(move || {
        #[cfg(any(windows, target_os = "macos"))]
        let native = {
            let _ = i.icon_rev.get();
            native::get(&name, &path)
        };
        #[cfg(not(any(windows, target_os = "macos")))]
        let native = {
            let _ = (&i, &name, &path);
            None::<ImageSrc>
        };
        let container = view()
            .w(px(size))
            .h(px(size))
            .items_center()
            .justify_center();
        if let Some(src) = native {
            container.child(image(src).w(px(size)).h(px(size)))
        } else if let Some(src) = site.clone() {
            container
                .bg(rgb(0xffffff))
                .rounded(px(size * 0.28))
                .child(image(src).w(px(size * 0.76)).h(px(size * 0.76)))
        } else {
            container.text_color(muted()).child(glyph(Page::Links))
        }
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
