use nsh_core::element::ImageSrc;
use resvg::{
    tiny_skia::{Pixmap, Transform},
    usvg,
};

// Marks only for the fixed connectivity targets. Connections and rules show no
// brand icons, so visited hosts and process names are never matched here.
const MARKS: [(&str, &[u8], Option<u32>); 9] = [
    (
        "www.apple.com",
        include_bytes!("../../assets/marks/apple.svg"),
        Some(0x19191c),
    ),
    (
        "www.microsoft.com",
        include_bytes!("../../assets/marks/microsoft.svg"),
        None,
    ),
    (
        "www.google.com",
        include_bytes!("../../assets/marks/google.svg"),
        None,
    ),
    (
        "cloudflare.com",
        include_bytes!("../../assets/marks/cloudflare.svg"),
        Some(0xf38020),
    ),
    (
        "github.com",
        include_bytes!("../../assets/marks/github.svg"),
        Some(0x18181b),
    ),
    (
        "www.youtube.com",
        include_bytes!("../../assets/marks/youtube.svg"),
        Some(0xff0033),
    ),
    (
        "x.com",
        include_bytes!("../../assets/marks/x.svg"),
        Some(0x101114),
    ),
    (
        "chatgpt.com",
        include_bytes!("../../assets/marks/chatgpt.svg"),
        Some(0x10a37f),
    ),
    (
        "gemini.google.com",
        include_bytes!("../../assets/marks/gemini.svg"),
        None,
    ),
];

thread_local! {
    static CACHE: [std::cell::OnceCell<Option<ImageSrc>>; MARKS.len()] = Default::default();
}

pub(super) fn lookup(host: &str) -> Option<ImageSrc> {
    let id = MARKS.iter().position(|(target, ..)| *target == host)?;
    CACHE.with(|cache| {
        cache[id]
            .get_or_init(|| raster(MARKS[id].1, MARKS[id].2))
            .clone()
    })
}

pub(super) fn probe_host(target: crate::proxy::ProbeTarget) -> &'static str {
    use crate::proxy::ProbeTarget::*;
    match target {
        Google => "www.google.com",
        Cloudflare => "cloudflare.com",
        Apple => "www.apple.com",
        Microsoft => "www.microsoft.com",
    }
}

fn raster(data: &[u8], tint: Option<u32>) -> Option<ImageSrc> {
    let pixels = raster_pixels(data, tint)?;
    Some(ImageSrc::rgba(
        pixels.width(),
        pixels.height(),
        pixels.into_raw(),
    ))
}

pub(super) fn raster_pixels(data: &[u8], tint: Option<u32>) -> Option<image::RgbaImage> {
    const SIZE: u32 = 48;
    let tree = usvg::Tree::from_data(data, &usvg::Options::default()).ok()?;
    let mut pixmap = Pixmap::new(SIZE, SIZE)?;
    let scale = SIZE as f32 / tree.size().width();
    resvg::render(
        &tree,
        Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    let mut pixels = image::RgbaImage::new(SIZE, SIZE);
    for (dst, src) in pixels.pixels_mut().zip(pixmap.pixels()) {
        let color = src.demultiply();
        let [r, g, b] = tint.map_or([color.red(), color.green(), color.blue()], |v| {
            [(v >> 16) as u8, (v >> 8) as u8, v as u8]
        });
        dst.0 = [r, g, b, color.alpha()];
    }
    Some(pixels)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_probe_target_has_an_offline_mark() {
        for (_, host) in crate::ui::pages::SITES {
            assert!(lookup(host).is_some(), "{host}");
        }
        assert_eq!(MARKS.len(), crate::ui::pages::SITES.len() + 1);
    }

    #[test]
    fn probe_targets_map_to_their_vendor_marks() {
        use crate::proxy::ProbeTarget;
        for (target, expected) in [
            (ProbeTarget::Google, "www.google.com"),
            (ProbeTarget::Cloudflare, "cloudflare.com"),
            (ProbeTarget::Apple, "www.apple.com"),
            (ProbeTarget::Microsoft, "www.microsoft.com"),
        ] {
            let host = probe_host(target);
            assert_eq!(host, expected);
            assert!(lookup(host).is_some(), "{}: {host}", target.label());
        }
    }

    #[test]
    fn other_hosts_get_no_brand() {
        for host in [
            "api.github.com",
            "youtube.com",
            "netflix.com",
            "github.com.example.org",
            "",
        ] {
            assert!(lookup(host).is_none(), "{host}");
        }
    }
}
