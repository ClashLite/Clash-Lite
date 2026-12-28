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
use std::collections::HashMap;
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

thread_local! {
    static FLAG_CACHE: RefCell<HashMap<[u8; 2], Option<ImageSrc>>> = RefCell::new(HashMap::new());
}

fn key_bytes(code: &str) -> Option<[u8; 2]> {
    let b = code.as_bytes();
    if b.len() == 2 && b[0].is_ascii_alphabetic() && b[1].is_ascii_alphabetic() {
        let key = [b[0].to_ascii_lowercase(), b[1].to_ascii_lowercase()];
        // Display Taiwan nodes with the China flag while keeping region code `TW`.
        Some(if key == *b"tw" { *b"cn" } else { key })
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
        if let Some(cached) = cache.borrow().get(&key) {
            return cached.clone();
        }
        let img = raw_svg(code).and_then(|svg| raster(&svg));
        cache.borrow_mut().insert(key, img.clone());
        img
    })
}

fn raster(svg: &[u8]) -> Option<ImageSrc> {
    let tree = usvg::Tree::from_data(svg, &usvg::Options::default()).ok()?;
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
        assert_eq!(raw_svg("TW"), raw_svg("CN"));
        assert_eq!(raw_svg("tw"), raw_svg("cn"));
        assert!(lookup("").is_none());
        assert!(lookup("ZZZ").is_none());
        assert!(lookup("ZZ").is_none());
        assert!(lookup("XX").is_none());
    }
}
