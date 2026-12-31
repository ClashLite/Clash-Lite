//! Lazy on-demand loader and rasterizer for offline 4:3 ISO 3166-1 SVG flags.
//!
//! Each SVG is stored individually zlib-compressed in `OUT_DIR/flags.bin` by
//! `build/flags.rs`. Nothing is inflated or parsed at startup; only flags that
//! are actually rendered are decompressed into a temporary buffer, rasterized
//! via `resvg` to `48×36` RGBA (3× HiDPI for `16×12pt`), and cached locally.

use super::components::{EARTH, ink, muted, symbol, with_alpha};
use flate2::read::ZlibDecoder;
use nsh_core::element::{ImageSrc, IntoElement, ParentElement, Styled, image, px, view};
use resvg::{
    tiny_skia::{Pixmap, Transform},
    usvg,
};
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::io::Read as _;

#[cfg(not(target_os = "android"))]
include!(concat!(env!("OUT_DIR"), "/flags.rs"));
#[cfg(target_os = "android")]
const FLAG_INDEX: &[([u8; 2], u32, u32)] = &[];
#[cfg(target_os = "android")]
const FLAGS_BLOB: &[u8] = &[];

/// Logical display dimensions for inline 4:3 region flags.
pub(super) const FLAG_W: f32 = 16.;
pub(super) const FLAG_H: f32 = 12.;
const RASTER_W: u32 = 48;
const RASTER_H: u32 = 36;

const FLAG_CACHE_CAP: usize = 64;

struct FlagCache {
    map: HashMap<[u8; 2], Option<ImageSrc>>,
    order: VecDeque<[u8; 2]>,
}

impl FlagCache {
    fn new() -> Self {
        Self {
            map: HashMap::new(),
            order: VecDeque::new(),
        }
    }

    fn touch(&mut self, key: &[u8; 2]) {
        if let Some(pos) = self.order.iter().position(|k| k == key)
            && let Some(k) = self.order.remove(pos)
        {
            self.order.push_back(k);
        }
    }

    fn get(&mut self, key: &[u8; 2]) -> Option<Option<ImageSrc>> {
        let hit = self.map.get(key).cloned()?;
        self.touch(key);
        Some(hit)
    }

    fn insert(&mut self, key: [u8; 2], value: Option<ImageSrc>) {
        if let std::collections::hash_map::Entry::Occupied(mut entry) = self.map.entry(key) {
            entry.insert(value);
            self.touch(&key);
            return;
        }
        while self.map.len() >= FLAG_CACHE_CAP {
            match self.order.pop_front() {
                Some(old) => {
                    self.map.remove(&old);
                }
                None => break,
            }
        }
        self.map.insert(key, value);
        self.order.push_back(key);
    }

    fn clear(&mut self) {
        self.map.clear();
        self.map.shrink_to_fit();
        self.order.clear();
        self.order.shrink_to_fit();
    }
}

thread_local! {
    static FLAG_CACHE: RefCell<FlagCache> = RefCell::new(FlagCache::new());
}

#[allow(dead_code)]
pub(super) fn clear_cache() {
    FLAG_CACHE.with(|cache| cache.borrow_mut().clear());
}

fn key_bytes(code: &str) -> Option<[u8; 2]> {
    let b = code.as_bytes();
    if b.len() == 2 && b[0].is_ascii_alphabetic() && b[1].is_ascii_alphabetic() {
        Some([b[0].to_ascii_lowercase(), b[1].to_ascii_lowercase()])
    } else {
        None
    }
}

/// Inflates the raw SVG bytes for a two-letter ISO region code, if bundled.
pub(super) fn raw_svg(code: &str) -> Option<Vec<u8>> {
    let key = key_bytes(code)?;
    // Skip upstream "unknown" placeholder flag so unrecognized codes use EARTH.
    if key == *b"xx" {
        return None;
    }
    let idx = FLAG_INDEX
        .binary_search_by_key(&key, |entry| entry.0)
        .ok()?;
    let (_, offset, len) = FLAG_INDEX[idx];
    let slice = FLAGS_BLOB.get(offset as usize..(offset as usize).checked_add(len as usize)?)?;
    let mut decoder = ZlibDecoder::new(slice);
    let mut svg = Vec::with_capacity(slice.len().saturating_mul(3).min(64 * 1024));
    decoder.read_to_end(&mut svg).ok()?;
    Some(svg)
}

/// Returns the cached `48×36` RGBA image for a two-letter ISO code, rasterizing
/// lazily on first request. Returns `None` for empty/unknown codes.
pub(super) fn lookup(code: &str) -> Option<ImageSrc> {
    let key = key_bytes(code)?;
    FLAG_CACHE.with(|cache| {
        if let Some(cached) = cache.borrow_mut().get(&key) {
            return cached;
        }
        let img = raw_svg(code).and_then(|svg| raster(&svg));
        cache.borrow_mut().insert(key, img.clone());
        img
    })
}

fn raster(svg: &[u8]) -> Option<ImageSrc> {
    let tree =
        usvg::Tree::from_data(svg, &usvg::Options::default(), &usvg::Resolvers::default()).ok()?;
    let mut pixmap = Pixmap::new(RASTER_W, RASTER_H)?;
    let sx = RASTER_W as f32 / tree.size().width();
    let sy = RASTER_H as f32 / tree.size().height();
    resvg::render(&tree, Transform::from_scale(sx, sy), &mut pixmap.as_mut());
    let mut pixels = image::RgbaImage::new(RASTER_W, RASTER_H);
    for (dst, src) in pixels.pixels_mut().zip(pixmap.pixels()) {
        let color = src.demultiply();
        dst.0 = [color.red(), color.green(), color.blue(), color.alpha()];
    }
    Some(ImageSrc::rgba(
        pixels.width(),
        pixels.height(),
        pixels.into_raw(),
    ))
}

/// Renders a rounded 4:3 flag with a subtle inner edge so white flags
/// (JP, KR, PL, etc.) remain distinct on light surfaces. Falls back to the
/// linear `EARTH` icon for unknown/empty codes or missing assets.
pub(super) fn flag_badge_sized(code: &str, w: f32, h: f32, radius: f32) -> impl IntoElement {
    match lookup(code) {
        Some(src) => view()
            .w(px(w))
            .h(px(h))
            .flex_shrink(0.)
            .rounded(px(radius))
            .overflow_hidden()
            .child(image(src).w(px(w)).h(px(h)))
            .child(
                view()
                    .absolute()
                    .inset_0()
                    .rounded(px(radius))
                    .border_1()
                    .border_color(with_alpha(ink(), 20)),
            )
            .into_element(),
        None => view()
            .w(px(w))
            .h(px(h))
            .flex_shrink(0.)
            .items_center()
            .justify_center()
            .child(symbol(EARTH, (h * 1.08).round(), muted()))
            .into_element(),
    }
}

/// Renders a `16×12pt` rounded 4:3 flag with a subtle inner edge so white
/// flags (JP, KR, PL, etc.) remain distinct on light surfaces. Falls back to
/// the linear `EARTH` icon for unknown/empty codes or missing assets.
pub(super) fn flag_badge(code: &str) -> impl IntoElement {
    flag_badge_sized(code, FLAG_W, FLAG_H, 2.)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_flags_cover_all_known_regions_and_rasterize_cleanly() {
        assert!(FLAG_INDEX.len() >= 250);
        for code in clashlite::regions::region_codes() {
            assert!(
                raw_svg(code).is_some(),
                "missing bundled flag SVG for region {code}"
            );
        }
        for code in ["HK", "sg", "JP", "us", "tw", "KR", "GB", "DE", "FR", "CA"] {
            let img = lookup(code);
            assert!(img.is_some(), "failed to rasterize flag {code}");
        }
        assert_ne!(raw_svg("TW"), raw_svg("CN"));
        assert_ne!(raw_svg("tw"), raw_svg("cn"));
        assert!(lookup("").is_none());
        assert!(lookup("ZZZ").is_none());
        assert!(lookup("ZZ").is_none());
        assert!(lookup("XX").is_none());
    }

    #[test]
    fn flag_cache_evicts_lru_and_clears() {
        let mut cache = FlagCache::new();
        for i in 0..(FLAG_CACHE_CAP + 5) {
            let key = [b'a' + (i / 26) as u8, b'a' + (i % 26) as u8];
            if i == FLAG_CACHE_CAP {
                // Touch the earliest key right before eviction so [b'a', b'b'] becomes LRU.
                let _ = cache.get(&[b'a', b'a']);
            }
            cache.insert(key, None);
        }
        assert_eq!(cache.map.len(), FLAG_CACHE_CAP);
        assert_eq!(cache.order.len(), FLAG_CACHE_CAP);
        // [b'a', b'a'] was refreshed and survives; [b'a', b'b'] was evicted.
        assert!(cache.map.contains_key(&[b'a', b'a']));
        assert!(!cache.map.contains_key(&[b'a', b'b']));
        // Clear releases both map and order buffers.
        FLAG_CACHE.with(|c| c.borrow_mut().insert([b'u', b's'], None));
        clear_cache();
        FLAG_CACHE.with(|c| {
            let c = c.borrow();
            assert!(c.map.is_empty());
            assert!(c.order.is_empty());
        });
    }
}
