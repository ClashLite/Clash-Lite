//! Unified SVG -> RGBA rasterization with a small LRU cache, shared by both
//! frontends. CPUI wraps the cached buffer as `cpui::Bitmap` zero-copy
//! (one `Arc` clone per distinct icon size/tint).

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, LazyLock, Mutex};

/// Decoded RGBA pixels, row-major, suitable for `Bitmap::from_rgba`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RgbaBuffer {
    pub width: u32,
    pub height: u32,
    pub bytes: Arc<[u8]>,
}

type CacheKey = (String, u32, u32, [u8; 4]);

const CACHE_CAP: usize = 128;

struct Cache {
    map: HashMap<CacheKey, Arc<RgbaBuffer>>,
    order: VecDeque<CacheKey>,
}

static CACHE: LazyLock<Mutex<Cache>> = LazyLock::new(|| {
    Mutex::new(Cache {
        map: HashMap::new(),
        order: VecDeque::new(),
    })
});

fn cache() -> &'static Mutex<Cache> {
    &CACHE
}

#[allow(dead_code)]
pub fn cached_len() -> usize {
    cache().lock().map_or(0, |c| c.map.len())
}

#[allow(dead_code)]
pub fn clear_cache() {
    if let Ok(mut c) = cache().lock() {
        c.map.clear();
        c.map.shrink_to_fit();
        c.order.clear();
        c.order.shrink_to_fit();
    }
}

#[cfg(test)]
pub fn clear_for_tests() {
    clear_cache();
}

/// Rasterizes `svg` fit into `width_px` x `height_px`. When `tint` is set,
/// every covered pixel takes the tint color and keeps its rendered alpha
/// (line-icon glyphs drawn in `currentColor`). Results are LRU-cached by
/// `(key, width, height, tint)`.
pub fn rasterize_svg(
    key: &str,
    svg: &str,
    width_px: u32,
    height_px: u32,
    tint: Option<[u8; 4]>,
) -> Option<Arc<RgbaBuffer>> {
    rasterize_svg_inner(key, svg, width_px, height_px, tint, false)
}

/// Rasterizes `svg` covering `width_px` x `height_px` aligned to the right
/// edge (equivalent to SVG `preserveAspectRatio="xMaxYMid slice"`).
pub fn rasterize_svg_cover_right(
    key: &str,
    svg: &str,
    width_px: u32,
    height_px: u32,
    tint: Option<[u8; 4]>,
) -> Option<Arc<RgbaBuffer>> {
    rasterize_svg_inner(
        &format!("cover-r:{key}"),
        svg,
        width_px,
        height_px,
        tint,
        true,
    )
}

fn rasterize_svg_inner(
    key: &str,
    svg: &str,
    width_px: u32,
    height_px: u32,
    tint: Option<[u8; 4]>,
    cover_right: bool,
) -> Option<Arc<RgbaBuffer>> {
    if width_px == 0 || height_px == 0 {
        return None;
    }
    let wants_tint = tint.is_some();
    let tint = tint.unwrap_or([0, 0, 0, 255]);
    let cache_key: CacheKey = (
        key.to_owned(),
        width_px,
        height_px,
        if wants_tint { tint } else { [0, 0, 0, 0] },
    );
    if let Ok(mut c) = cache().lock()
        && let Some(hit) = c.map.get(&cache_key)
    {
        let hit = Arc::clone(hit);
        // Refresh recency.
        if let Some(pos) = c.order.iter().position(|k| *k == cache_key) {
            let k = c.order.remove(pos).expect("present");
            c.order.push_back(k);
        }
        return Some(hit);
    }

    let buffer = render_svg(
        svg,
        width_px,
        height_px,
        wants_tint.then_some(tint),
        cover_right,
    )?;
    let arc = Arc::new(buffer);
    if let Ok(mut c) = cache().lock() {
        while c.map.len() >= CACHE_CAP {
            match c.order.pop_front() {
                Some(old) => {
                    c.map.remove(&old);
                }
                None => break,
            }
        }
        c.map.insert(cache_key.clone(), Arc::clone(&arc));
        c.order.push_back(cache_key);
    }
    Some(arc)
}

fn render_svg(
    svg: &str,
    width_px: u32,
    height_px: u32,
    tint: Option<[u8; 4]>,
    cover_right: bool,
) -> Option<RgbaBuffer> {
    let options = resvg::usvg::Options::default();
    let resolvers = resvg::usvg::Resolvers::default();
    let tree = resvg::usvg::Tree::from_str(svg, &options, &resolvers).ok()?;
    let size = tree.size();
    let (sw, sh) = (size.width(), size.height());
    if !(sw > 0.0 && sh > 0.0) {
        return None;
    }
    let (scale, dx, dy) = if cover_right {
        let scale = (width_px as f32 / sw).max(height_px as f32 / sh);
        let dx = width_px as f32 - sw * scale;
        let dy = (height_px as f32 - sh * scale) / 2.0;
        (scale, dx, dy)
    } else {
        let scale = (width_px as f32 / sw).min(height_px as f32 / sh);
        let dx = (width_px as f32 - sw * scale) / 2.0;
        let dy = (height_px as f32 - sh * scale) / 2.0;
        (scale, dx, dy)
    };
    let transform = resvg::tiny_skia::Transform::from_scale(scale, scale).post_translate(dx, dy);
    let mut pixmap = resvg::tiny_skia::Pixmap::new(width_px, height_px)?;
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    let mut bytes = pixmap.take();
    // Tint: replace rgb of covered pixels, keep coverage alpha. Fully
    // transparent pixels stay transparent black.
    if let Some(tint) = tint {
        for px in bytes.as_chunks_mut::<4>().0 {
            if px[3] > 0 {
                px[0] = tint[0];
                px[1] = tint[1];
                px[2] = tint[2];
                px[3] = (u16::from(px[3]) * u16::from(tint[3]) / 255) as u8;
            }
        }
    }
    Some(RgbaBuffer {
        width: width_px,
        height: height_px,
        bytes: bytes.into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SQUARE: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><rect x="2" y="2" width="6" height="6" fill="#ff0000"/></svg>"##;

    #[test]
    fn rasterizes_tints_and_caches() {
        clear_for_tests();
        let plain = rasterize_svg("test-square", SQUARE, 20, 20, None).expect("render");
        assert_eq!((plain.width, plain.height), (20, 20));
        assert_eq!(plain.bytes.len(), 20 * 20 * 4);
        assert!(
            plain
                .bytes
                .as_chunks::<4>()
                .0
                .iter()
                .any(|p| p[3] == 255 && p[0] == 255)
        );
        let tinted = rasterize_svg("test-square", SQUARE, 20, 20, Some([0, 0, 255, 255]))
            .expect("render tinted");
        assert!(
            tinted
                .bytes
                .as_chunks::<4>()
                .0
                .iter()
                .any(|p| p[3] == 255 && p[2] == 255 && p[0] == 0)
        );
        // Same key/size/tint hits the cache.
        let again = rasterize_svg("test-square", SQUARE, 20, 20, None).expect("cached");
        assert!(Arc::ptr_eq(&plain, &again));
        assert!(rasterize_svg("bad", "not svg", 10, 10, None).is_none());
        assert!(rasterize_svg("zero", SQUARE, 0, 10, None).is_none());
    }

    #[test]
    fn cache_evicts_past_cap_and_clears() {
        clear_for_tests();
        for i in 0..(CACHE_CAP + 8) {
            let key = format!("cap-test-{i}");
            assert!(rasterize_svg(&key, SQUARE, 4, 4, None).is_some());
        }
        assert_eq!(cached_len(), CACHE_CAP);
        clear_cache();
        assert_eq!(cached_len(), 0);
    }
}
