use super::*;
use crate::service::Status;
use nsh_core::element::ImageSrc;
/// The tray shows whether the core is running; takeover modes share the "on" icon.
#[cfg(not(target_os = "macos"))]
fn tray_pixels(on: bool) -> Vec<u8> {
    let mut pixels = image::load_from_memory(include_bytes!("../../icons/tray.png"))
        .expect("bundled tray icon")
        .into_rgba8()
        .into_raw();
    if on {
        return pixels;
    }
    // Off is the same sail in grey at reduced opacity, readable on light and dark bars.
    for pixel in pixels.as_chunks_mut::<4>().0 {
        let [r, g, b, a] = *pixel;
        let luma = ((54 * u32::from(r) + 183 * u32::from(g) + 19 * u32::from(b)) / 256) as u8;
        let grey = 96 + luma / 3;
        *pixel = [grey, grey, grey, (u32::from(a) * 3 / 4) as u8];
    }
    pixels
}
thread_local! {
    static TRAY: [std::cell::OnceCell<ImageSrc>; 2] = Default::default();
}
pub(super) fn tray_image(status: &Status) -> ImageSrc {
    let on = status.phase == Phase::Running;
    TRAY.with(|cache| {
        cache[usize::from(on)]
            .get_or_init(|| {
                #[cfg(target_os = "macos")]
                {
                    // AppKit treats SVGs as templates and replaces their colors.
                    let sail = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" width="24" height="24"><path d="M11 2 2 16l3 3 6-7zm2 0v10l6 7 3-3zM5 20h14v2H5z"/></svg>"#;
                    site_icons::raster(sail, Some(tray_color(on))).expect("bundled sail")
                }
                #[cfg(not(target_os = "macos"))]
                ImageSrc::rgba(64, 64, tray_pixels(on))
            })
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
                .text_color(rgb(muted()))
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
            container.text_color(rgb(muted())).child(glyph(Page::Links))
        }
    })
    .into_element()
}
#[cfg(target_os = "macos")]
fn tray_color(on: bool) -> u32 {
    if on { 0xffffff } else { 0x909090 }
}

#[cfg(target_os = "macos")]
#[test]
fn mac_tray_colors_follow_service_state() {
    assert_eq!(tray_color(true), 0xffffff);
    assert_eq!(tray_color(false), 0x909090);
}

#[cfg(not(target_os = "macos"))]
#[test]
fn tray_has_on_and_off_states() {
    let (on, off) = (tray_pixels(true), tray_pixels(false));
    assert_eq!(on.len(), off.len());
    // Off keeps the shape but drops colour and some opacity.
    for (a, b) in on.chunks(4).zip(off.chunks(4)) {
        assert_eq!(b[0], b[1]);
        assert_eq!(b[1], b[2]);
        assert_eq!(b[3], (u32::from(a[3]) * 3 / 4) as u8);
    }
    assert_ne!(on, off);
}
