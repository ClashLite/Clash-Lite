//! Lightweight dotted regional map rendered via pure SVG circles for the Home hero card.
use super::*;

pub(super) const MAP_W: f32 = 240.;
pub(super) const MAP_H: f32 = 108.;

struct RegionGeo {
    code: &'static str,
    lon: f32,
    lat: f32,
    zh: &'static str,
    en: &'static str,
}

const REGIONS: &[RegionGeo] = &[
    RegionGeo {
        code: "SG",
        lon: 103.8,
        lat: 1.35,
        zh: "新加坡", // l10n: data
        en: "Singapore",
    },
    RegionGeo {
        code: "HK",
        lon: 114.2,
        lat: 22.3,
        zh: "中国香港", // l10n: data
        en: "Hong Kong",
    },
    RegionGeo {
        code: "TW",
        lon: 121.5,
        lat: 25.0,
        zh: "中国台湾", // l10n: data
        en: "Taiwan",
    },
    RegionGeo {
        code: "MO",
        lon: 113.5,
        lat: 22.2,
        zh: "中国澳门", // l10n: data
        en: "Macau",
    },
    RegionGeo {
        code: "CN",
        lon: 116.4,
        lat: 35.0,
        zh: "中国", // l10n: data
        en: "China",
    },
    RegionGeo {
        code: "JP",
        lon: 139.7,
        lat: 35.7,
        zh: "日本", // l10n: data
        en: "Japan",
    },
    RegionGeo {
        code: "KR",
        lon: 127.0,
        lat: 37.5,
        zh: "韩国", // l10n: data
        en: "South Korea",
    },
    RegionGeo {
        code: "US",
        lon: -118.2,
        lat: 36.0,
        zh: "美国", // l10n: data
        en: "United States",
    },
    RegionGeo {
        code: "CA",
        lon: -79.4,
        lat: 45.4,
        zh: "加拿大", // l10n: data
        en: "Canada",
    },
    RegionGeo {
        code: "GB",
        lon: -0.1,
        lat: 51.5,
        zh: "英国", // l10n: data
        en: "United Kingdom",
    },
    RegionGeo {
        code: "DE",
        lon: 8.7,
        lat: 50.1,
        zh: "德国", // l10n: data
        en: "Germany",
    },
    RegionGeo {
        code: "NL",
        lon: 4.9,
        lat: 52.4,
        zh: "荷兰", // l10n: data
        en: "Netherlands",
    },
    RegionGeo {
        code: "FR",
        lon: 2.35,
        lat: 48.85,
        zh: "法国", // l10n: data
        en: "France",
    },
    RegionGeo {
        code: "CH",
        lon: 8.5,
        lat: 47.4,
        zh: "瑞士", // l10n: data
        en: "Switzerland",
    },
    RegionGeo {
        code: "SE",
        lon: 18.1,
        lat: 59.3,
        zh: "瑞典", // l10n: data
        en: "Sweden",
    },
    RegionGeo {
        code: "FI",
        lon: 24.9,
        lat: 60.2,
        zh: "芬兰", // l10n: data
        en: "Finland",
    },
    RegionGeo {
        code: "NO",
        lon: 10.7,
        lat: 59.9,
        zh: "挪威", // l10n: data
        en: "Norway",
    },
    RegionGeo {
        code: "IT",
        lon: 12.5,
        lat: 41.9,
        zh: "意大利", // l10n: data
        en: "Italy",
    },
    RegionGeo {
        code: "ES",
        lon: -3.7,
        lat: 40.4,
        zh: "西班牙", // l10n: data
        en: "Spain",
    },
    RegionGeo {
        code: "PL",
        lon: 21.0,
        lat: 52.2,
        zh: "波兰", // l10n: data
        en: "Poland",
    },
    RegionGeo {
        code: "RU",
        lon: 37.6,
        lat: 55.7,
        zh: "俄罗斯", // l10n: data
        en: "Russia",
    },
    RegionGeo {
        code: "TR",
        lon: 29.0,
        lat: 41.0,
        zh: "土耳其", // l10n: data
        en: "Turkey",
    },
    RegionGeo {
        code: "AE",
        lon: 55.3,
        lat: 25.2,
        zh: "阿联酋", // l10n: data
        en: "UAE",
    },
    RegionGeo {
        code: "IN",
        lon: 72.9,
        lat: 19.1,
        zh: "印度", // l10n: data
        en: "India",
    },
    RegionGeo {
        code: "AU",
        lon: 151.2,
        lat: -33.9,
        zh: "澳大利亚", // l10n: data
        en: "Australia",
    },
    RegionGeo {
        code: "NZ",
        lon: 174.8,
        lat: -36.8,
        zh: "新西兰", // l10n: data
        en: "New Zealand",
    },
    RegionGeo {
        code: "MY",
        lon: 101.7,
        lat: 3.1,
        zh: "马来西亚", // l10n: data
        en: "Malaysia",
    },
    RegionGeo {
        code: "TH",
        lon: 100.5,
        lat: 13.7,
        zh: "泰国", // l10n: data
        en: "Thailand",
    },
    RegionGeo {
        code: "VN",
        lon: 106.7,
        lat: 10.8,
        zh: "越南", // l10n: data
        en: "Vietnam",
    },
    RegionGeo {
        code: "PH",
        lon: 121.0,
        lat: 14.6,
        zh: "菲律宾", // l10n: data
        en: "Philippines",
    },
    RegionGeo {
        code: "ID",
        lon: 106.8,
        lat: -6.2,
        zh: "印度尼西亚", // l10n: data
        en: "Indonesia",
    },
    RegionGeo {
        code: "BR",
        lon: -46.6,
        lat: -23.5,
        zh: "巴西", // l10n: data
        en: "Brazil",
    },
    RegionGeo {
        code: "AR",
        lon: -58.4,
        lat: -34.6,
        zh: "阿根廷", // l10n: data
        en: "Argentina",
    },
    RegionGeo {
        code: "MX",
        lon: -99.1,
        lat: 19.4,
        zh: "墨西哥", // l10n: data
        en: "Mexico",
    },
    RegionGeo {
        code: "ZA",
        lon: 28.0,
        lat: -26.2,
        zh: "南非", // l10n: data
        en: "South Africa",
    },
    RegionGeo {
        code: "IE",
        lon: -6.3,
        lat: 53.3,
        zh: "爱尔兰", // l10n: data
        en: "Ireland",
    },
];

// 96x48 equirectangular world land mask (lon -180..180, lat 80..-60).
// '#' marks land cells; sampled smoothly into a dotted regional crop.
const WORLD_W: usize = 96;
const WORLD_H: usize = 48;
const WORLD_LAT_MAX: f32 = 80.;
const WORLD_LAT_MIN: f32 = -60.;

const WORLD_MASK: [&str; WORLD_H] = [
    "................................................................................................",
    "..................................########......................................................",
    "....................####........###########.....................................................",
    "...............###########.....###########.........######.......########################........",
    "............###############....##########.......###########..###############################....",
    "..........##################....########......################################################..",
    ".........####################....######......#################################################..",
    "........######################....####......##################################################..",
    ".........#####################.............##################################################...",
    "...........###################............##################################################....",
    "...........###################...........###################################################....",
    "............#################...........###################################################.....",
    "............################...........###################################################......",
    ".............##############............##################################################.......",
    ".............#############............######.###########################################........",
    "..............###########.............#####..##########################################.........",
    "...............##########.............####...#########################################..##......",
    "...............#########.............#####...########################################...##......",
    "................########..............####..########################################...##.......",
    ".................#######..............#############################################...##........",
    "..................######.............#############################################...#..........",
    "...................#####............#############################################...............",
    "....................####...........#############################################................",
    ".....................###..........############################################..................",
    "......................##.........###########################################....................",
    ".......................#.........#########################################......................",
    "........................##.......#######################################..#.....................",
    ".........................####....########################.######..#####...##....................",
    "..........................######.######################...#####....###....##....................",
    "..........................############################....####.....##.....#.....................",
    "...........................##########################.....###......#............................",
    "...........................#########################.......#.......##....##.....................",
    "............................#######################................##...###.....................",
    "............................######################..................##.###...##.................",
    ".............................#####################.....................##...####................",
    "..............................###################...........................#####...............",
    "...............................#################...........................#######..............",
    "................................###############...........................########..............",
    ".................................#############............................#########.............",
    "..................................###########.............................#########.............",
    "...................................#########...............................#######..............",
    "....................................#######.................................#####.....#.........",
    ".....................................#####...........................................##.........",
    "......................................###...........................................##..........",
    ".......................................##.......................................................",
    "................................................................................................",
    "................................................................................................",
    "................................................................................................",
];

fn lookup(code: &str) -> Option<&'static RegionGeo> {
    REGIONS.iter().find(|r| r.code.eq_ignore_ascii_case(code))
}

fn is_land(lon: f32, lat: f32) -> bool {
    if !(WORLD_LAT_MIN..=WORLD_LAT_MAX).contains(&lat) {
        return false;
    }
    let wrapped = ((lon + 180.).rem_euclid(360.)) / 360.;
    let col = ((wrapped * WORLD_W as f32).floor() as usize).min(WORLD_W - 1);
    let row_f = (WORLD_LAT_MAX - lat) / (WORLD_LAT_MAX - WORLD_LAT_MIN) * WORLD_H as f32;
    let row = (row_f.floor().max(0.) as usize).min(WORLD_H - 1);
    WORLD_MASK[row].as_bytes().get(col) == Some(&b'#')
}

pub(super) struct RenderedMap {
    pub svg: String,
    pub pin_x: f32,
    pub pin_y: f32,
    pub label: String,
}

/// Builds a dotted regional map centered slightly left of the target so the pin
/// and its label sit cleanly on the right side of the hero card.
pub(super) fn render(
    code: &str,
    zh: bool,
    accent_rgb: u32,
    dot_rgb: u32,
    ring_rgb: u32,
) -> Option<RenderedMap> {
    let geo = lookup(code)?;
    // Viewport span in degrees (landscape ratio matching MAP_W : MAP_H).
    let span_lon = 86.0_f32;
    let span_lat = 42.0_f32;
    // Place the target pin at ~48% X and ~60% Y so the label fits comfortably on the right.
    let lon_min = geo.lon - span_lon * 0.48;
    let lat_max = (geo.lat + span_lat * 0.60).clamp(WORLD_LAT_MIN + span_lat, WORLD_LAT_MAX);

    let mut svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w} {h}">"##,
        w = MAP_W as u32,
        h = MAP_H as u32,
    );

    let step = 5.5_f32;
    let cols = (MAP_W / step).floor() as usize;
    let rows = (MAP_H / step).floor() as usize;

    for r in 0..rows {
        let y = (r as f32 + 0.5) * step;
        let v = y / MAP_H;
        // Soft vertical fade near top/bottom edges.
        let fade_y = (v / 0.14).min(1.).min(((1. - v) / 0.14).min(1.));
        let lat = lat_max - v * span_lat;

        for c in 0..cols {
            let x = (c as f32 + 0.5) * step;
            let u = x / MAP_W;
            // Smooth horizontal fade from the left so the map blends seamlessly into the card.
            let fade_x = ((u - 0.04) / 0.34).clamp(0., 1.) * (((1. - u) / 0.08).clamp(0., 1.));
            if fade_x <= 0.04 {
                continue;
            }
            let lon = lon_min + u * span_lon;
            if !is_land(lon, lat) {
                continue;
            }
            let alpha = (0.44 * fade_x * fade_y).clamp(0.04, 0.46);
            svg.push_str(&format!(
                r##"<circle cx="{x:.1}" cy="{y:.1}" r="1.4" fill="#{dot_rgb:06x}" opacity="{alpha:.2}"/>"##
            ));
        }
    }

    let pin_x = ((geo.lon - lon_min) / span_lon * MAP_W).clamp(24., MAP_W - 72.);
    let pin_y = ((lat_max - geo.lat) / span_lat * MAP_H).clamp(18., MAP_H - 18.);

    // Concentric accent beacon matching the design mock.
    svg.push_str(&format!(
        r##"<circle cx="{pin_x:.1}" cy="{pin_y:.1}" r="17" fill="#{accent_rgb:06x}" opacity="0.11"/>"##
    ));
    svg.push_str(&format!(
        r##"<circle cx="{pin_x:.1}" cy="{pin_y:.1}" r="9.5" fill="#{accent_rgb:06x}" opacity="0.22"/>"##
    ));
    svg.push_str(&format!(
        r##"<circle cx="{pin_x:.1}" cy="{pin_y:.1}" r="5.2" fill="#{ring_rgb:06x}"/>"##
    ));
    svg.push_str(&format!(
        r##"<circle cx="{pin_x:.1}" cy="{pin_y:.1}" r="3.6" fill="#{accent_rgb:06x}"/>"##
    ));
    svg.push_str("</svg>");

    let label = if zh { geo.zh } else { geo.en }.to_owned();
    Some(RenderedMap {
        svg,
        pin_x,
        pin_y,
        label,
    })
}

pub(super) fn region_map_view(code: &str) -> Option<AnyElement> {
    let zh = crate::i18n::current_tag() == "zh-CN";
    let accent_rgb = accent_hex();
    let ring_rgb = if dark() { 0x1d1f23 } else { 0xffffff };
    let rendered = render(code, zh, accent_rgb, accent_rgb, ring_rgb)?;
    let drawing = nsh_core::svg::drawing(&rendered.svg).unwrap_or_default();

    Some(
        view()
            .w(px(MAP_W))
            .h(px(MAP_H))
            .overflow_hidden()
            .child(canvas(drawing).w(px(MAP_W)).h(px(MAP_H)))
            .child(
                view()
                    .absolute()
                    .left(px(rendered.pin_x + 12.))
                    .top(px((rendered.pin_y - 9.).max(4.)))
                    .child(
                        text(rendered.label)
                            .number_of_lines(1)
                            .text_size(px(TEXT_SMALL))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(accent()),
                    ),
            )
            .into_element(),
    )
}

/// Compact label-free dotted map used as a subtle corner backdrop on the IP card.
pub(super) fn region_map_backdrop(code: &str, width: f32, height: f32) -> Option<AnyElement> {
    let accent_rgb = accent_hex();
    let ring_rgb = if dark() { 0x1d1f23 } else { 0xffffff };
    let rendered = render(code, false, accent_rgb, accent_rgb, ring_rgb)?;
    let drawing = nsh_core::svg::drawing(&rendered.svg).unwrap_or_default();
    Some(
        view()
            .w(px(width))
            .h(px(height))
            .overflow_hidden()
            .pointer_events(PointerEvents::None)
            .child(canvas(drawing).w(px(width)).h(px(height)))
            .into_element(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_visible_svg_for_common_regions() {
        for code in ["SG", "HK", "JP", "US", "GB", "DE", "AU"] {
            let map = render(code, true, 0x146cd6, 0x146cd6, 0xffffff)
                .unwrap_or_else(|| panic!("missing region {code}"));
            let drawing = nsh_core::svg::drawing(&map.svg).expect("valid SVG");
            assert!(
                drawing.ops.len() > 8,
                "{code} map should contain land dots and beacon"
            );
            let pixels = nsh_core::svg::rasterize(map.svg.as_bytes(), 128).unwrap();
            assert!(
                pixels.pixels.as_chunks::<4>().0.iter().any(|p| p[3] > 0),
                "{code} map rasterized empty"
            );
        }
    }
}
