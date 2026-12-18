use super::*;
use crate::{network, service::Status};
use nsh_core::element::ImageSrc;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TrayColor {
    Neutral,
    System,
    Tun,
}

impl TrayColor {
    fn from_status(s: &Status) -> Self {
        if s.phase != Phase::Running {
            return Self::Neutral;
        }
        match s.network {
            network::Mode::Local => Self::Neutral,
            network::Mode::System => Self::System,
            network::Mode::Tun | network::Mode::Both => Self::Tun,
        }
    }

    fn pixels(self) -> Vec<u8> {
        let mut pixels = image::load_from_memory(include_bytes!("../../icons/tray.png"))
            .expect("bundled tray icon")
            .into_rgba8()
            .into_raw();
        // tray.png is the sail mark on a transparent square. The app icon's
        // plate is omitted so a 16px status icon stays a glyph. Tint only
        // active modes; system mode uses a dark sail on yellow.
        let (base, sail): ([u8; 3], [u8; 3]) = match self {
            Self::Neutral => return pixels,
            Self::System => ([255, 205, 14], [26, 31, 44]),
            Self::Tun => ([0, 135, 80], [255; 3]),
        };
        for pixel in pixels.as_chunks_mut::<4>().0 {
            let [r, g, b, _] = *pixel;
            let luma = (54 * u32::from(r) + 183 * u32::from(g) + 19 * u32::from(b)) / 256;
            let light = if self == Self::System {
                (luma.saturating_sub(35) * 2).min(255)
            } else {
                (luma * 3 / 2).min(255)
            };
            for ((channel, tint), ink) in pixel.iter_mut().zip(base).zip(sail) {
                *channel = ((u32::from(tint) * (255 - light) + u32::from(ink) * light) / 255) as u8;
            }
        }
        pixels
    }
}
thread_local! {
    static TRAY: [std::cell::OnceCell<ImageSrc>;3]=Default::default();
}
pub(super) fn tray_image(status: &Status) -> ImageSrc {
    let color = TrayColor::from_status(status);
    TRAY.with(|cache| {
        cache[color as usize]
            .get_or_init(|| ImageSrc::rgba(64, 64, color.pixels()))
            .clone()
    })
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
                if let Ok(results) = done.recv().await {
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
}
#[cfg(any(windows, target_os = "macos"))]
pub(super) use native::init;
pub(super) fn mark(i: Inputs, name: &str, path: &str, host: &str, size: f32) -> impl IntoElement {
    let brand = site_icons::process_brand(name, path).and_then(site_icons::lookup);
    let site = site_icons::lookup(host);
    let name = name.to_owned();
    let path = path.to_owned();
    dynamic(move || {
        #[cfg(any(windows, target_os = "macos"))]
        let native = if !name.is_empty() {
            let _ = i.icon_rev.get();
            native::get(&name, &path)
        } else {
            None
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
        } else if let Some(src) = brand.clone().or_else(|| site.clone()) {
            container
                .bg(rgb(0xffffff))
                .rounded(px(size * 0.28))
                .child(image(src).w(px(size * 0.76)).h(px(size * 0.76)))
        } else {
            container.text_color(rgb(muted())).child(glyph(Page::Links))
        }
    })
}
#[test]
fn tray_tracks_active_network() {
    let mut s = Status {
        phase: Phase::Running,
        ..Default::default()
    };
    for (mode, expected) in [
        (network::Mode::Local, TrayColor::Neutral),
        (network::Mode::System, TrayColor::System),
        (network::Mode::Tun, TrayColor::Tun),
        (network::Mode::Both, TrayColor::Tun),
    ] {
        s.network = mode;
        assert_eq!(TrayColor::from_status(&s), expected);
    }
    s.phase = Phase::Idle;
    assert_eq!(TrayColor::from_status(&s), TrayColor::Neutral);
    assert_ne!(TrayColor::System.pixels(), TrayColor::Tun.pixels());
}
