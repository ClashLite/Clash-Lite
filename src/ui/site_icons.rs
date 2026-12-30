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
        Some(0x101114),
    ),
    (
        "gemini.google.com",
        include_bytes!("../../assets/marks/gemini.svg"),
        None,
    ),
];

thread_local! {
    static CACHE: [std::cell::OnceCell<Option<ImageSrc>>; MARKS.len()] = Default::default();
    static DARK_CACHE: [std::cell::OnceCell<Option<ImageSrc>>; MARKS.len()] = Default::default();
}

#[cfg(windows)]
pub(super) fn webview_mark(host: &str) -> Option<ImageSrc> {
    lookup(webview_target(host)?)
}

#[cfg(any(windows, test))]
fn webview_target(host: &str) -> Option<&'static str> {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    let belongs =
        |base: &str| host == base || host.strip_suffix(base).is_some_and(|s| s.ends_with('.'));
    if [
        "office.com",
        "office365.com",
        "microsoft.com",
        "skype.com",
        "live.com",
        "microsoftonline.com",
    ]
    .into_iter()
    .any(belongs)
    {
        return Some("www.microsoft.com");
    }
    MARKS
        .iter()
        .map(|(name, ..)| *name)
        .find(|name| belongs(name.trim_start_matches("www.")))
}

#[test]
fn webview_domains_respect_site_boundaries() {
    assert_eq!(
        webview_target("config.edge.skype.com"),
        Some("www.microsoft.com")
    );
    assert_eq!(
        webview_target("substrate.office.com"),
        Some("www.microsoft.com")
    );
    assert_eq!(webview_target("not-office.com"), None);
    assert_eq!(webview_target("office.com.example.org"), None);
}

pub(super) fn lookup(host: &str) -> Option<ImageSrc> {
    let id = MARKS.iter().position(|(target, ..)| *target == host)?;
    CACHE.with(|cache| {
        cache[id]
            .get_or_init(|| raster(MARKS[id].1, MARKS[id].2))
            .clone()
    })
}

/// Offline vendor mark adapted for dark surfaces: monochrome black marks render
/// crisp light ink in dark mode while multi-color and colored brand marks keep
/// their original brand palette.
pub(super) fn lookup_adaptive(host: &str, dark: bool) -> Option<ImageSrc> {
    if !dark {
        return lookup(host);
    }
    let id = MARKS.iter().position(|(target, ..)| *target == host)?;
    let tint = match MARKS[id].2 {
        Some(0x19191c | 0x18181b | 0x101114) => Some(0xf1f3f6),
        other => other,
    };
    DARK_CACHE.with(|cache| cache[id].get_or_init(|| raster(MARKS[id].1, tint)).clone())
}

pub(super) fn probe_host(target: clashlite::proxy::ProbeTarget) -> &'static str {
    use clashlite::proxy::ProbeTarget::*;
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
    let tree =
        usvg::Tree::from_data(data, &usvg::Options::default(), &usvg::Resolvers::default()).ok()?;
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
        use clashlite::proxy::ProbeTarget;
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

    #[test]
    fn chatgpt_and_gemini_marks_use_updated_brand_palettes() {
        let chatgpt = raster_pixels(
            include_bytes!("../../assets/marks/chatgpt.svg"),
            Some(0x101114),
        )
        .expect("chatgpt mark renders");
        let opaque_chatgpt: Vec<_> = chatgpt.pixels().filter(|p| p[3] > 200).collect();
        assert!(opaque_chatgpt.len() > 200);
        assert!(
            opaque_chatgpt
                .iter()
                .all(|p| p[0] == 0x10 && p[1] == 0x11 && p[2] == 0x14),
            "ChatGPT mark should render monochrome black"
        );

        let gemini = raster_pixels(include_bytes!("../../assets/marks/gemini.svg"), None)
            .expect("gemini mark renders");
        let top = gemini.get_pixel(24, 6);
        let left = gemini.get_pixel(6, 24);
        let bottom = gemini.get_pixel(24, 42);
        let right = gemini.get_pixel(42, 24);
        assert!(
            top[3] > 200 && top[0] > 200 && top[0] > top[2],
            "top red: {top:?}"
        );
        assert!(
            left[3] > 200 && left[0] > 200 && left[1] > 150,
            "left yellow: {left:?}"
        );
        assert!(
            bottom[3] > 200 && bottom[1] > 140 && bottom[1] > bottom[0],
            "bottom green: {bottom:?}"
        );
        assert!(
            right[3] > 200 && right[2] > 200 && right[2] > right[0],
            "right blue: {right:?}"
        );
    }
}
