use super::*;
use crate::service::Status;
use nsh_core::element::ImageSrc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub(super) enum TrayIcon {
    Stopped,
    Default,
    System,
    Tun,
}

impl TrayIcon {
    pub(super) fn for_status(status: &Status) -> Self {
        use crate::network::Mode;
        if status.phase != Phase::Running {
            return Self::Stopped;
        }
        match status.network {
            Mode::Local => Self::Default,
            Mode::System => Self::System,
            Mode::Tun | Mode::Both => Self::Tun,
        }
    }

    pub(super) fn pixels(self) -> &'static image::RgbaImage {
        // NSH and the macOS speed overlay share the same decoded RGBA buffer.
        static CACHE: [std::sync::OnceLock<image::RgbaImage>; 4] =
            [const { std::sync::OnceLock::new() }; 4];
        CACHE[self as usize].get_or_init(|| {
            let png: &[u8] = match self {
                Self::Stopped => include_bytes!("../../icons/tray-stopped.png"),
                Self::Default => include_bytes!("../../icons/tray-default.png"),
                Self::System => include_bytes!("../../icons/tray-system.png"),
                Self::Tun => include_bytes!("../../icons/tray-tun.png"),
            };
            image::load_from_memory(png)
                .expect("bundled tray icon")
                .into_rgba8()
        })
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
                    && crate::session::VISIBLE.load(std::sync::atomic::Ordering::Relaxed)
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
pub(super) fn probe_mark(i: Inputs, target: crate::proxy::ProbeTarget, size: f32) -> AnyElement {
    mark(i, "", "", site_icons::probe_host(target), size)
}

#[test]
fn tray_tracks_active_takeover_and_reuses_pixels() {
    use crate::network::Mode;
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
    let mut colors = std::collections::HashSet::new();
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
        assert_eq!(pixels.get_pixel(32, 32).0, [255; 4]);
        assert!(colors.insert(pixels.get_pixel(32, 7).0));
    }
}
