use super::*;
use resvg::{
    tiny_skia::{Pixmap, Transform},
    usvg,
};

struct Site {
    hosts: &'static [&'static str],
    svg: &'static [u8],
    tint: Option<u32>,
}

macro_rules! site {
    ($name:literal, $tint:expr, $($host:literal),+) => {
        Site {
            hosts: &[$($host),+],
            svg: include_bytes!(concat!("../../assets/sites/", $name, ".svg")),
            tint: $tint,
        }
    };
}

const SITES: &[Site] = &[
    site!(
        "github",
        Some(0x18181b),
        "github.com",
        "githubusercontent.com",
        "githubassets.com",
        "ghcr.io"
    ),
    site!(
        "apple",
        Some(0x19191c),
        "apple.com",
        "icloud.com",
        "mzstatic.com"
    ),
    site!(
        "microsoft",
        None,
        "microsoft.com",
        "microsoftonline.com",
        "windows.net",
        "office.com",
        "live.com"
    ),
    site!(
        "google",
        None,
        "google.com",
        "googleapis.com",
        "googleusercontent.com",
        "gstatic.com"
    ),
    site!(
        "youtube",
        Some(0xff0033),
        "youtube.com",
        "youtu.be",
        "ytimg.com",
        "googlevideo.com"
    ),
    site!(
        "wikipedia",
        Some(0x15161a),
        "wikipedia.org",
        "wikimedia.org"
    ),
    site!(
        "openai",
        Some(0x101414),
        "openai.com",
        "chatgpt.com",
        "oaistatic.com",
        "oaiusercontent.com"
    ),
    site!("telegram", Some(0x299ed9), "telegram.org", "t.me"),
    site!(
        "cloudflare",
        Some(0xf48120),
        "cloudflare.com",
        "cloudflare.net"
    ),
    site!("netflix", Some(0xe50914), "netflix.com", "nflxvideo.net"),
    site!(
        "discord",
        Some(0x5865f2),
        "discord.com",
        "discord.gg",
        "discordapp.com"
    ),
    site!(
        "reddit",
        Some(0xff4500),
        "reddit.com",
        "redd.it",
        "redditstatic.com"
    ),
    site!("spotify", Some(0x159447), "spotify.com", "scdn.co"),
];

fn identify(value: &str) -> Option<usize> {
    let host = value
        .split_once(':')
        .map_or(value, |(h, _)| h)
        .trim_end_matches('.');
    SITES.iter().position(|site| {
        site.hosts.iter().any(|suffix| {
            let Some((prefix, end)) =
                host.split_at_checked(host.len().saturating_sub(suffix.len()))
            else {
                return false;
            };
            (prefix.is_empty() || prefix.ends_with('.')) && end.eq_ignore_ascii_case(suffix)
        })
    })
}

// One 48px texture per mark per open panel. No DNS, favicon requests or disk cache.
#[derive(Default)]
pub(super) struct SiteIcons(Vec<Option<Arc<RenderImage>>>);

impl SiteIcons {
    pub fn preload() -> Self {
        Self(SITES.iter().map(raster).collect())
    }

    pub fn get(&self, host: &str, size: f32) -> Option<gpui::Div> {
        let image = self.0.get(identify(host)?)?.clone()?;
        Some(
            div()
                .size(px(size))
                .flex_none()
                .flex()
                .justify_center()
                .items_center()
                .rounded(px(size * 0.28))
                .bg(rgb(0xffffff))
                .child(
                    canvas(
                        |_, _, _| (),
                        move |b, _, w, _| {
                            let _ = w.paint_image(b, b, Default::default(), image, 0, false);
                        },
                    )
                    .size(px((size * 0.72).round()))
                    .flex_none(),
                ),
        )
    }

    pub fn rule(&self, host: &str, t: Theme) -> gpui::AnyElement {
        let host = if host == crate::routing::GITHUB {
            "github.com"
        } else {
            host
        };
        self.get(host, 19.).map_or_else(
            || icon(Icon::Links, t.muted).into_any_element(),
            |el| el.into_any_element(),
        )
    }
}

fn raster(site: &Site) -> Option<Arc<RenderImage>> {
    const SIZE: u32 = 48;
    let tree = usvg::Tree::from_data(site.svg, &usvg::Options::default()).ok()?;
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
        let [r, g, b] = site
            .tint
            .map_or([color.red(), color.green(), color.blue()], |v| {
                [(v >> 16) as u8, (v >> 8) as u8, v as u8]
            });
        dst.0 = [b, g, r, color.alpha()];
    }
    Some(Arc::new(RenderImage::new([image::Frame::new(pixels)])))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn all_marks_load_offline() {
        let marks = SiteIcons::preload();
        assert!(marks.0.iter().all(Option::is_some));
        for (_, host) in diagnostics::SITES {
            assert!(marks.get(host, 32.).is_some(), "{host}");
        }
    }
    #[test]
    fn match_only_domain_boundaries() {
        let git = identify("github.com");
        assert!(git.is_some());
        assert_eq!(identify("Api.GitHub.COM.:443"), git);
        assert_eq!(identify("release-assets.githubusercontent.com:443"), git);
        for host in [
            "notgithub.com",
            "github.com.example.org",
            "[::1]:443",
            "127.0.0.1:443",
            "测试.org",
        ] {
            assert_eq!(identify(host), None);
        }
    }
}
