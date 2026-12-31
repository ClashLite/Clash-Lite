//! Shared NSH controls, layout components, and color tokens. No service or network calls here.
use clashlite::preferences::Page;
use nsh_base::button;
use nsh_core::prelude::*;
use std::sync::atomic::{AtomicU32, Ordering};

/// Custom accent RGB stored with bit 24 set (`0` means default built-in blue).
static ACCENT_RGB: AtomicU32 = AtomicU32::new(0);

pub(in crate::ui) fn set_accent(accent: Option<u32>) {
    let encoded = match accent {
        Some(rgb) => 0x0100_0000 | (rgb & 0x00ff_ffff),
        None => 0,
    };
    ACCENT_RGB.store(encoded, Ordering::Relaxed);
}

fn custom_accent() -> Option<u32> {
    let raw = ACCENT_RGB.load(Ordering::Relaxed);
    if raw & 0x0100_0000 != 0 {
        Some(raw & 0x00ff_ffff)
    } else {
        None
    }
}

fn blend_rgb(base: u32, target: u32, weight: f32) -> u32 {
    let w = weight.clamp(0.0, 1.0);
    let mix = |a: u32, b: u32| -> u32 { ((a as f32) * (1.0 - w) + (b as f32) * w).round() as u32 };
    let r = mix((base >> 16) & 0xff, (target >> 16) & 0xff);
    let g = mix((base >> 8) & 0xff, (target >> 8) & 0xff);
    let b = mix(base & 0xff, target & 0xff);
    (r << 16) | (g << 8) | b
}

pub(super) const BTN_H: f32 = if cfg!(target_os = "android") {
    42.
} else {
    32.
};
pub(super) const TAP_H: f32 = if cfg!(target_os = "android") {
    42.
} else {
    36.
};
pub(super) const CHIP_RADIUS: f32 = 6.;
pub(super) const CONTROL_RADIUS: f32 = if cfg!(target_os = "android") { 10. } else { 8. };
pub(super) const SUBCARD_RADIUS: f32 = if cfg!(target_os = "android") {
    12.
} else {
    10.
};
pub(super) const CARD_RADIUS: f32 = if cfg!(target_os = "android") {
    14.
} else {
    12.
};
pub(super) const PILL_RADIUS: f32 = 999.;
pub(super) const DISABLED_OPACITY: f32 = 0.5;
pub(super) const PRESSED_OPACITY: f32 = 0.82;
pub(super) use super::motion::{
    MOTION_CONTROL, MOTION_MENU_IN, MOTION_MENU_OUT, MOTION_PAGE, MOTION_TAP, PRESSED_SCALE,
    expand_enter_spec, pill_spring,
};
#[cfg(not(target_os = "android"))]
pub(super) use super::motion::{MOTION_PANEL, SIDEBAR_EASING};
/// Hover, press and toggle feedback; long enough to see, short enough not to wait on.
pub(super) const MOTION_FAST: f32 = MOTION_TAP;
/// Content that appears after a page, tab or section change.
pub(super) const MOTION_ENTER: f32 = MOTION_PAGE;

// Type scale. Five steps tuned for compact desktop hierarchy and mobile legibility.
/// Tags, hints and secondary lines under a label.
pub(super) const TEXT_CAPTION: f32 = if cfg!(target_os = "android") {
    12.
} else {
    11.5
};
/// Controls, metadata and table cells.
pub(super) const TEXT_SMALL: f32 = if cfg!(target_os = "android") {
    13.5
} else {
    12.5
};
pub(super) const TEXT_BODY: f32 = if cfg!(target_os = "android") {
    14.5
} else {
    13.5
};
/// Section and card headings.
pub(super) const TEXT_TITLE: f32 = if cfg!(target_os = "android") {
    16.5
} else {
    15.
};
pub(super) const TEXT_CARD_TITLE: f32 = 16.5;
pub(super) const TEXT_PAGE: f32 = if cfg!(target_os = "android") {
    21.
} else {
    20.
};
pub(super) const TEXT_METRIC: f32 = 22.;

/// Font weights tuned per platform UI font: macOS and Windows use the original
/// weights; Linux steps down one notch for MiSans VF.
#[inline]
pub(super) const fn weight_bold() -> FontWeight {
    if cfg!(any(target_os = "macos", windows)) {
        FontWeight::BOLD
    } else {
        FontWeight::SEMIBOLD
    }
}

#[inline]
pub(super) const fn weight_semibold() -> FontWeight {
    if cfg!(any(target_os = "macos", windows)) {
        FontWeight::SEMIBOLD
    } else {
        FontWeight::MEDIUM
    }
}

#[inline]
pub(super) const fn weight_medium() -> FontWeight {
    if cfg!(any(target_os = "macos", windows)) {
        FontWeight::MEDIUM
    } else {
        FontWeight::NORMAL
    }
}

/// Adaptive palette: NSH switches light and dark values without rebuilding views.
pub(super) fn tone(night: u32, day: u32) -> AdaptiveColor {
    AdaptiveColor::rgb(day, night)
}
pub(super) fn fixed(hex: u32) -> AdaptiveColor {
    AdaptiveColor::rgb(hex, hex)
}
/// An appearance-aware color with `alpha` applied in both palettes.
pub(super) fn with_alpha(color: AdaptiveColor, alpha: u8) -> AdaptiveColor {
    color.opacity(f32::from(alpha) / 255.)
}
pub(super) fn rail() -> AdaptiveColor {
    tone(0x111214, 0xf3f4f6)
}
pub(super) fn backdrop() -> AdaptiveColor {
    tone(0x16171a, 0xf7f8fa)
}
pub(super) fn surface() -> AdaptiveColor {
    tone(0x1d1f23, 0xffffff)
}
pub(super) fn surface_alt() -> AdaptiveColor {
    tone(0x25272c, 0xf1f2f5)
}
pub(super) fn control() -> AdaptiveColor {
    tone(0x141518, 0xf6f7f9)
}
pub(super) fn edge() -> AdaptiveColor {
    tone(0x2c2f36, 0xe4e6eb)
}
pub(super) fn ink() -> AdaptiveColor {
    tone(0xf2f3f5, 0x16181d)
}
pub(super) fn muted() -> AdaptiveColor {
    tone(0x989da8, 0x5c6270)
}
#[cfg(any(target_os = "android", test))]
pub(super) fn idle_power_fill() -> AdaptiveColor {
    match custom_accent() {
        Some(rgb) => tone(
            blend_rgb(0x202735, rgb, 0.24),
            blend_rgb(0xe9eff6, rgb, 0.15),
        ),
        None => tone(0x2a3c54, 0xd9e6f6),
    }
}
#[cfg(any(target_os = "android", test))]
pub(super) fn home_tint() -> AdaptiveColor {
    match custom_accent() {
        Some(rgb) => tone(
            blend_rgb(0x10151d, rgb, 0.16),
            blend_rgb(0xffffff, rgb, 0.14),
        ),
        None => tone(0x11253d, 0xe1efff),
    }
}
pub(super) fn accent() -> AdaptiveColor {
    match custom_accent() {
        Some(rgb) if cfg!(target_os = "android") => fixed(rgb),
        Some(rgb) => tone(blend_rgb(rgb, 0xffffff, 0.22), rgb),
        None => tone(0x53a6ff, 0x146cd6),
    }
}
pub(super) fn primary_fill() -> AdaptiveColor {
    match custom_accent() {
        Some(rgb) if cfg!(target_os = "android") => fixed(rgb),
        Some(rgb) => tone(blend_rgb(rgb, 0xffffff, 0.08), rgb),
        None => tone(0x1f87f5, 0x1677e6),
    }
}
#[cfg(not(target_os = "android"))]
pub(super) fn primary_hover() -> AdaptiveColor {
    match custom_accent() {
        Some(rgb) => tone(
            blend_rgb(rgb, 0xffffff, 0.18),
            blend_rgb(rgb, 0x000000, 0.12),
        ),
        None => tone(0x3695f8, 0x1266c7),
    }
}
#[cfg(target_os = "android")]
pub(super) fn primary_hover() -> AdaptiveColor {
    if let Some(rgb) = custom_accent() {
        return fixed(blend_rgb(rgb, 0, 0.12));
    }
    tone(0x3695f8, 0x1266c7)
}
pub(super) fn active_card_edge() -> AdaptiveColor {
    match custom_accent() {
        Some(rgb) => tone(
            blend_rgb(0x1d1f23, rgb, 0.45),
            blend_rgb(0xffffff, rgb, 0.48),
        ),
        None => tone(0x426da0, 0x80b6fc),
    }
}
pub(super) fn progress_track() -> AdaptiveColor {
    tone(0x353943, 0xe9ecf1)
}
pub(super) fn progress_muted_fill() -> AdaptiveColor {
    tone(0x8092aa, 0x96a8be)
}
/// Subtle neutral fill for secondary action buttons placed inside a card surface.
pub(super) fn card_action_fill() -> AdaptiveColor {
    tone(0x24262b, 0xf7f8fa)
}
pub(super) fn upload_tint() -> AdaptiveColor {
    tone(0x66c2e8, 0x0a789c)
}
pub(super) fn mint() -> AdaptiveColor {
    tone(0x38c99b, 0x0e8363)
}
pub(super) fn warn_color() -> AdaptiveColor {
    tone(0xeab348, 0xb06a00)
}
pub(super) fn danger_color() -> AdaptiveColor {
    tone(0xf06e6e, 0xc83741)
}
/// Hex values for SVG plots, which redraw on appearance changes themselves.
pub(super) fn edge_hex() -> u32 {
    if dark() { 0x2c2f36 } else { 0xe4e6eb }
}
pub(super) fn accent_hex() -> u32 {
    resolved_accent_hex(custom_accent(), dark(), cfg!(target_os = "android"))
}

#[test]
fn android_plot_and_palette_keep_the_same_rgb_in_both_themes() {
    for night in [false, true] {
        for color in [0x000000, 0xff69b4, 0xffffff] {
            assert_eq!(resolved_accent_hex(Some(color), night, true), color);
        }
    }
}

fn resolved_accent_hex(custom: Option<u32>, night: bool, android: bool) -> u32 {
    match custom {
        Some(rgb) if android => rgb,
        Some(rgb) => {
            if night {
                blend_rgb(rgb, 0xffffff, 0.22)
            } else {
                rgb
            }
        }
        None => {
            if night {
                0x53a6ff
            } else {
                0x146cd6
            }
        }
    }
}
pub(super) fn mint_hex() -> u32 {
    if dark() { 0x38c99b } else { 0x0e8363 }
}
/// Hover fill for anything sitting on a card or control surface.
pub(super) fn hover_fill() -> AdaptiveColor {
    tone(0x2a2d33, 0xeceef2)
}
/// Hover fill for items on the darker sidebar rail.
pub(super) fn rail_hover() -> AdaptiveColor {
    tone(0x1f2126, 0xe8eaef)
}
/// Fill and border of a selected or switched-on item.
pub(super) fn selected_fill() -> AdaptiveColor {
    match custom_accent() {
        Some(rgb) => tone(
            blend_rgb(0x1d1f23, rgb, 0.16),
            blend_rgb(0xffffff, rgb, 0.10),
        ),
        None => tone(0x1d2b3d, 0xeaf3ff),
    }
}
pub(super) fn selected_edge() -> AdaptiveColor {
    match custom_accent() {
        Some(rgb) => tone(
            blend_rgb(0x1d1f23, rgb, 0.36),
            blend_rgb(0xffffff, rgb, 0.30),
        ),
        None => tone(0x2d4b73, 0xbad7fc),
    }
}
pub(super) fn danger_fill() -> AdaptiveColor {
    fixed(0xc73742)
}
fn danger_hover() -> AdaptiveColor {
    fixed(0xab2432)
}
/// Foreground on the primary (brand-blue) fill, identical in both palettes.
pub(super) fn on_primary() -> AdaptiveColor {
    fixed(0xffffff)
}
/// Faint red behind destructive icon buttons such as closing a connection.
pub(super) fn danger_soft() -> AdaptiveColor {
    tone(0x3a2a30, 0xfde8ea)
}
/// Inverted prominent-action palette (dark button on light theme, light on
/// dark): the probes "run all" action and similar high-contrast inversions.
pub(super) fn inverse_fill() -> AdaptiveColor {
    if cfg!(target_os = "android") {
        return primary_fill();
    }
    tone(0xf1f3f6, 0x2b3037)
}
pub(super) fn inverse_fill_hover() -> AdaptiveColor {
    if cfg!(target_os = "android") {
        return primary_hover();
    }
    tone(0xe2e6ec, 0x414855)
}
pub(super) fn inverse_edge() -> AdaptiveColor {
    if cfg!(target_os = "android") {
        return primary_fill();
    }
    tone(0xdfe3e9, 0x242932)
}
pub(super) fn inverse_fg() -> AdaptiveColor {
    if cfg!(target_os = "android") {
        return on_primary();
    }
    tone(0x181a20, 0xffffff)
}
pub(super) fn warn_soft() -> AdaptiveColor {
    tone(0x342f25, 0xfff7e5)
}

/// Shared press feedback (pointer cursor, fast transition, opacity + subtle scale).
pub(super) fn pressable(b: nsh_base::ButtonElement) -> nsh_base::ButtonElement {
    b.cursor_pointer()
        .transition()
        .duration(MOTION_FAST)
        .active(|s| s.opacity(PRESSED_OPACITY).scale(PRESSED_SCALE))
}

pub(super) fn interactive(b: nsh_base::ButtonElement) -> nsh_base::ButtonElement {
    let hover = hover_fill();
    pressable(b).hover(move |s| s.bg(hover))
}

/// The next commit fades in what it inserts and, with `moves`, eases frames to their new
/// places. Skipped when the system asks for less motion; style transitions check that themselves.
pub(super) fn animate_next(moves: bool) {
    if reduce_motion() {
        return;
    }
    use nsh_core::element::{LayoutAnimation, LayoutCurve, LayoutTransition};
    let ease = LayoutTransition::new(LayoutCurve::EaseOut, MOTION_ENTER);
    animate_layout(LayoutAnimation {
        create: Some(ease),
        update: moves.then_some(ease),
        delete: None,
    });
}

pub(super) const UPDATE_WAVE: &str = include_str!("../../assets/ui/update-wave.svg");
pub(super) const LOGO: &str = include_str!("../../icons/icon.svg");
pub(super) const ARROW_UP: &str = include_str!("../../assets/ui/arrow-up.svg");
pub(super) const ARROW_DOWN: &str = CHEVRON_DOWN;
pub(super) const LOADER: &str = include_str!("../../assets/ui/loader-circle.svg");
pub(super) const REFRESH: &str = include_str!("../../assets/ui/refresh.svg");
pub(super) const CALENDAR: &str = include_str!("../../assets/ui/calendar.svg");
pub(super) const ZAP: &str = include_str!("../../assets/ui/zap.svg");
pub(super) const SORT: &str = include_str!("../../assets/ui/arrow-up-down.svg");
pub(super) const PIN: &str = include_str!("../../assets/ui/pin.svg");
pub(super) const CHECK: &str = include_str!("../../assets/ui/check.svg");
pub(super) const TOAST_WARN: &str = include_str!("../../assets/ui/alert-triangle-filled.svg");
pub(super) const TOAST_SUCCESS: &str = include_str!("../../assets/ui/check-circle-filled.svg");
pub(super) const TOAST_ERROR: &str = include_str!("../../assets/ui/octagon-x-filled.svg");
pub(super) const TOAST_INFO: &str = include_str!("../../assets/ui/info-circle-filled.svg");
pub(super) const ARROW_RIGHT: &str = include_str!("../../assets/ui/arrow-right.svg");
pub(super) const COPY: &str = include_str!("../../assets/ui/copy.svg");
pub(super) const CLIPBOARD: &str = include_str!("../../assets/ui/clipboard.svg");
pub(super) const DOWNLOAD: &str = include_str!("../../assets/ui/download.svg");
pub(super) const SLIDERS: &str = include_str!("../../assets/ui/sliders-horizontal.svg");
pub(super) const EMPTY_SUBSCRIPTIONS: &str =
    include_str!("../../assets/ui/empty-subscriptions.svg");
pub(super) const LINK: &str = include_str!("../../assets/ui/link.svg");
pub(super) const UNLINK: &str = include_str!("../../assets/ui/unlink.svg");
pub(super) const LAPTOP: &str = include_str!("../../assets/ui/laptop.svg");
pub(super) const CLOCK: &str = include_str!("../../assets/ui/clock.svg");
pub(super) const APP_WINDOW: &str = include_str!("../../assets/ui/app-window.svg");
pub(super) const ARROW_DOWN_LINE: &str = include_str!("../../assets/ui/arrow-down-line.svg");
pub(super) const ARROW_UP_LINE: &str = include_str!("../../assets/ui/arrow-up-line.svg");
pub(super) const TAG: &str = include_str!("../../assets/ui/tag.svg");
pub(super) const MESSAGE_CIRCLE: &str = include_str!("../../assets/ui/message-circle.svg");

/// Returns the GitHub brand mark tinted via `currentColor`, reusing
/// `assets/marks/github.svg` without duplicating the asset file.
pub(super) fn github_svg() -> nsh_core::element::ImageSrc {
    static SRC: std::sync::OnceLock<nsh_core::element::ImageSrc> = std::sync::OnceLock::new();
    SRC.get_or_init(|| {
        let raw = include_str!("../../assets/marks/github.svg");
        let tinted = raw.replacen("<svg ", "<svg fill=\"currentColor\" ", 1);
        nsh_core::element::ImageSrc::svg_markup(&tinted)
    })
    .clone()
}
pub(super) const LOCK: &str = include_str!("../../assets/ui/lock.svg");
pub(super) const MAP_PIN: &str = include_str!("../../assets/ui/map-pin.svg");
pub(super) const GRIP_VERTICAL: &str = include_str!("../../assets/ui/grip-vertical.svg");
pub(super) const MORE_HORIZONTAL: &str = include_str!("../../assets/ui/more-horizontal.svg");
pub(super) const MINUS: &str = include_str!("../../assets/ui/minus.svg");
pub(super) const ROUTE: &str = include_str!("../../assets/ui/route.svg");
pub(super) const EARTH: &str = include_str!("../../assets/ui/earth.svg");
pub(super) const LAYERS: &str = include_str!("../../assets/ui/layers.svg");
pub(super) const STAR: &str = include_str!("../../assets/ui/star.svg");
pub(super) const STAR_FILLED: &str = include_str!("../../assets/ui/star-filled.svg");
pub(super) const SELECT_CURSOR: &str = include_str!("../../assets/ui/select-cursor.svg");
pub(super) const AUTO_GAUGE: &str = include_str!("../../assets/ui/auto-gauge.svg");
pub(super) const GIT_BRANCH: &str = include_str!("../../assets/ui/git-branch.svg");
pub(super) const SPLIT: &str = include_str!("../../assets/ui/split.svg");
pub(super) const CHEVRON_LEFT: &str = include_str!("../../assets/ui/chevron-left.svg");
pub(super) const CODE: &str = include_str!("../../assets/ui/code.svg");
pub(super) const SHIELD_CHECK: &str = include_str!("../../assets/ui/shield-check.svg");
pub(super) const UNDO: &str = include_str!("../../assets/ui/undo.svg");
pub(super) const PENCIL: &str = include_str!("../../assets/ui/pencil.svg");
pub(super) const ALIGN_LEFT: &str = include_str!("../../assets/ui/align-left.svg");
pub(super) const ARROW_LEFT_RIGHT: &str = include_str!("../../assets/ui/arrow-left-right.svg");
pub(super) const MEDIA_PLAY: &str = include_str!("../../assets/ui/media-play.svg");
pub(super) const EYE: &str = include_str!("../../assets/ui/eye.svg");
pub(super) const EYE_OFF: &str = include_str!("../../assets/ui/eye-off.svg");
pub(super) const SEARCH: &str = include_str!("../../assets/ui/search.svg");
pub(super) const PLUS: &str = include_str!("../../assets/ui/plus.svg");
const CHEVRON_DOWN: &str = include_str!("../../assets/ui/chevron-down.svg");
pub(super) const CHEVRON_RIGHT: &str = include_str!("../../assets/ui/chevron-right.svg");
#[cfg(not(target_os = "macos"))]
pub(super) const WIN_MINIMIZE: &str = include_str!("../../assets/ui/window-minimize.svg");
#[cfg(not(target_os = "macos"))]
pub(super) const WIN_MAXIMIZE: &str = include_str!("../../assets/ui/window-maximize.svg");
#[cfg(not(target_os = "macos"))]
pub(super) const WIN_RESTORE: &str = COPY;
pub(super) const WIN_CLOSE: &str = include_str!("../../assets/ui/window-close.svg");

pub(super) fn chevron(down: bool) -> impl IntoElement {
    let shape = if down { CHEVRON_DOWN } else { CHEVRON_RIGHT };
    svg(cached_svg(shape))
        .w(px(16.))
        .h(px(16.))
        .text_color(muted())
}

pub(super) fn add_button(enabled: bool, press: impl Fn() + 'static) -> nsh_base::ButtonElement {
    let hover = tone(0x263a54, 0xd8eaff);
    button()
        .w(px(28.))
        .h(px(28.))
        .rounded(px(CHIP_RADIUS))
        .items_center()
        .justify_center()
        .bg(selected_fill())
        .text_color(accent())
        .disabled(!enabled)
        .when(!enabled, |b| b.opacity(DISABLED_OPACITY))
        .when(enabled, |b| {
            b.cursor_pointer()
                .hover(move |s| s.bg(hover))
                .active(|s| s.opacity(PRESSED_OPACITY))
        })
        .on_press(press)
        .child(svg(cached_svg(PLUS)).w(px(16.)).h(px(16.)))
}
// rain-ui AppIcon (Hugeicons). Keep only the glyphs used by this client.
const TOGGLE: &str = include_str!("../../assets/ui/panel-left.svg");

fn glyph_markup(id: Page) -> &'static str {
    match id {
        Page::Home => include_str!("../../assets/ui/home.svg"),
        Page::Proxy => include_str!("../../assets/ui/wifi.svg"),
        Page::Files => include_str!("../../assets/ui/rss.svg"),
        Page::Links => LINK,
        Page::Rules => include_str!("../../assets/ui/route.svg"),
        Page::Logs => include_str!("../../assets/ui/scroll-text.svg"),
        Page::Test => include_str!("../../assets/ui/activity.svg"),
        Page::Settings => include_str!("../../assets/ui/settings.svg"),
    }
}

/// Percent-encoded `data:` URI for a static SVG shape, encoded once per
/// distinct `&'static str` and reused afterwards. Node cards render hundreds
/// of icons per rebuild, so re-encoding the markup byte-by-byte on every
/// render dominated that cost; the cached clone is a shared-string bump.
/// Dynamically built markup must keep using `ImageSrc::svg_markup` directly.
pub(super) fn cached_svg(shape: &'static str) -> nsh_core::element::ImageSrc {
    use std::sync::{LazyLock, Mutex};
    static CACHE: LazyLock<Mutex<std::collections::HashMap<usize, nsh_core::element::ImageSrc>>> =
        LazyLock::new(|| Mutex::new(std::collections::HashMap::new()));
    let mut guard = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    guard
        .entry(shape.as_ptr() as usize)
        .or_insert_with(|| nsh_core::element::ImageSrc::svg_markup(shape))
        .clone()
}

pub(super) fn symbol(shape: &'static str, size: f32, color: AdaptiveColor) -> impl IntoElement {
    svg(cached_svg(shape))
        .w(px(size))
        .h(px(size))
        .text_color(color)
}

pub(super) fn glyph(id: Page) -> impl IntoElement {
    svg(cached_svg(glyph_markup(id))).w(px(18.)).h(px(18.))
}

const EMOJI_FONT: &str = "Clash Lite Emoji";

// Windows maps this file directly. Other platforms only read it on first use.
// macOS uses the native system font stack and does not need to register MiSans.
#[cfg(all(not(windows), not(target_os = "macos")))]
pub(super) fn register_misans() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let Ok(exe) = std::env::current_exe() else {
            return;
        };
        let Some(dir) = exe.parent() else { return };
        #[cfg(target_os = "macos")]
        let path = dir.join("../Resources/MiSansVF.ttf");
        #[cfg(not(target_os = "macos"))]
        let path = dir.join("assets/fonts/MiSansVF.ttf");
        let bytes = std::fs::read(path);
        #[cfg(debug_assertions)]
        let bytes = bytes.or_else(|_| {
            std::fs::read(
                std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/fonts/MiSansVF.ttf"),
            )
        });
        if let Ok(data) = bytes {
            drop(register_font(data));
        }
    });
}

/// Register the bundled MiSans and emoji fonts once.
/// The Windows CJK variable font is registered from disk via NSH asset files instead of `include_bytes!`.
pub(super) fn register_bundled_fonts() {
    use std::sync::Once;
    static EMOJI: Once = Once::new();
    #[cfg(all(not(windows), not(target_os = "macos"), not(target_os = "android")))]
    register_misans();
    EMOJI.call_once(|| {
        drop(register_font(
            include_bytes!("../../assets/emoji/ClashLiteEmoji.ttf").to_vec(),
        ));
    });
}

/// Emoji get their own text run in the bundled font: Windows' emoji font has no flags,
/// and DirectWrite uses only the first family of a list, so emoji can't share a run with words.
pub(super) fn emoji(value: impl Into<String>, size: f32) -> impl IntoElement {
    text(value.into())
        .font_family(EMOJI_FONT)
        .text_size(px(size))
}

pub(super) fn divider() -> View {
    view().h(px(1.)).w_full().bg(edge())
}

/// The hairline between two setting groups: the muted ink at 14%, so it
/// separates neighbours without reading as the border of a surface.
pub(super) fn group_rule() -> AdaptiveColor {
    with_alpha(muted(), 36)
}

/// The service is changing state, so its status dot breathes until it settles.
pub(super) fn busy_dot(s: &clashlite::service::Status) -> bool {
    s.phase == crate::ui::Phase::Starting
        || s.library.busy
        || s.proxy_authorizing
        || s.tun_authorizing
}

pub(super) fn status_dot(color: AdaptiveColor, size: f32) -> View {
    view()
        .w(px(size))
        .h(px(size))
        .rounded(px(size / 2.))
        .bg(color)
}

pub(super) fn status_badge(
    label: String,
    color: AdaptiveColor,
    with_dot: bool,
) -> impl IntoElement {
    view()
        .flex_row()
        .items_center()
        .gap(px(5.))
        .px(px(7.))
        .py(px(2.))
        .rounded(px(CHIP_RADIUS))
        .bg(with_alpha(color, 18))
        .when(with_dot, |v| v.child(status_dot(color, 6.)))
        .child(
            text(label)
                .text_size(px(TEXT_CAPTION))
                .font_weight(weight_semibold())
                .text_color(color),
        )
}

/// A small label for a kind or a value, quieter than a status badge.
pub(super) fn tag(label: impl Into<String>, color: AdaptiveColor) -> impl IntoElement {
    text(label.into())
        .number_of_lines(1)
        .px(px(6.))
        .py(px(1.))
        .rounded(px(CHIP_RADIUS))
        .bg(with_alpha(color, 0x18))
        .text_color(color)
        .text_size(px(TEXT_CAPTION))
        .font_weight(FontWeight::MEDIUM)
}

/// Tactile slide switch matching the settings page: 40x22 rounded-rectangle
/// track with `|` / `○` state marks and a 19x18 white thumb with 3 subtle grip bars.
pub(super) fn toggle_track(active: bool) -> impl IntoElement {
    let track_bg = if active {
        primary_fill()
    } else {
        tone(0x3a3e44, 0xd4d9e0)
    };
    let track_edge = if active {
        primary_fill()
    } else {
        tone(0x4a4f57, 0xc3c9d1)
    };
    let grip = tone(0xadb4be, 0xbbc1c9);
    let ring = tone(0x8b94a1, 0x8b94a1);
    view()
        .w(px(40.))
        .h(px(22.))
        .rounded(px(CONTROL_RADIUS))
        .bg(track_bg)
        .border_1()
        .border_color(track_edge)
        .flex_shrink(0.)
        .transition_colors()
        .duration(160.)
        // Left vertical bar when ON.
        .when(active, |v| {
            v.child(
                view()
                    .absolute()
                    .left(px(8.))
                    .top(px(6.5))
                    .w(px(1.6))
                    .h(px(7.))
                    .rounded(px(1.))
                    .bg(on_primary()),
            )
        })
        // Right hollow circle when OFF.
        .when(!active, |v| {
            v.child(
                view()
                    .absolute()
                    .right(px(6.))
                    .top(px(6.5))
                    .w(px(7.))
                    .h(px(7.))
                    .rounded(px(3.5))
                    .border(px(1.4))
                    .border_color(ring),
            )
        })
        // Sliding thumb with 3 tiny grip lines.
        .child(
            view()
                .absolute()
                .left(px(1.5))
                .top(px(1.))
                .w(px(19.))
                .h(px(18.))
                .rounded(px(CHIP_RADIUS))
                .bg(on_primary())
                .shadow_sm()
                .flex_row()
                .items_center()
                .justify_center()
                .gap(px(2.))
                .transition_transform()
                .duration(180.)
                .ease_out()
                .translate_x(px(if active { 17. } else { 0. }))
                .child(view().w(px(1.)).h(px(6.)).rounded(px(1.)).bg(grip))
                .child(view().w(px(1.)).h(px(6.)).rounded(px(1.)).bg(grip))
                .child(view().w(px(1.)).h(px(6.)).rounded(px(1.)).bg(grip)),
        )
}

pub(super) fn card(content: impl IntoElement) -> View {
    card_tinted(surface(), edge(), content)
}

/// Page-level controls directly under the page title. No frame of its own, so the
/// header, filters and content read as one column instead of stacked boxes.
pub(super) fn toolbar(content: impl IntoElement) -> View {
    view().gap_2().child(content)
}

pub(super) fn card_tinted(
    bg: AdaptiveColor,
    border: AdaptiveColor,
    content: impl IntoElement,
) -> View {
    view()
        .p(px(if cfg!(target_os = "android") {
            14.
        } else {
            16.
        }))
        .rounded(px(CARD_RADIUS))
        .bg(bg)
        .border_1()
        .border_color(border)
        .child(content)
}

/// Card heading with an inline trailing chevron; heading and chevron share one click target.
pub(super) fn title_link(
    label: impl Into<String>,
    press: impl Fn() + 'static,
) -> nsh_base::ButtonElement {
    let hover = hover_fill();
    let label = label.into();
    button()
        .self_start()
        .h(px(28.))
        .px(px(4.))
        .ml(px(-4.))
        .rounded(px(CONTROL_RADIUS))
        .flex_row()
        .items_center()
        .gap(px(4.))
        .cursor_pointer()
        .accessibility_label(label.clone())
        .transition()
        .duration(MOTION_FAST)
        .hover(move |s| s.bg(hover))
        .active(|s| s.opacity(PRESSED_OPACITY))
        .on_press(press)
        .child(
            text(label)
                .font_weight(weight_semibold())
                .text_size(px(TEXT_TITLE))
                .text_color(ink()),
        )
        .child(symbol(CHEVRON_RIGHT, 13., muted()))
}

pub(super) fn section_header(
    heading: impl Into<String>,
    meta: Option<String>,
    trailing: Option<AnyElement>,
) -> impl IntoElement {
    // A short note reads as a label beside the heading; a sentence gets its own wrapping line.
    let (inline, below) = match meta {
        Some(m) if m.chars().count() > 32 => (None, Some(m)),
        m => (m, None),
    };
    let caption = |m: String| text(m).text_size(px(TEXT_CAPTION)).text_color(muted());
    view()
        .gap_1()
        .child(
            view()
                .flex_row()
                .items_center()
                .gap_3()
                .flex_wrap()
                .child(
                    text(heading.into())
                        .font_weight(weight_semibold())
                        .text_size(px(TEXT_TITLE)),
                )
                .when_some(inline, |v, m| v.child(caption(m).number_of_lines(1)))
                .child(view().flex_1())
                .when_some(trailing, |v, right| v.child(right)),
        )
        .when_some(below, |v, m| v.child(caption(m)))
}

/// Dialog actions sit at the bottom right with the confirming action last.
pub(super) fn dialog_footer(children: Vec<AnyElement>) -> impl IntoElement {
    let mut row = view()
        .flex_row()
        .flex_wrap()
        .items_center()
        .justify_end()
        .gap_2()
        .pt_2();
    for child in children {
        row = row.child(child);
    }
    row
}

/// Read-only dialog header with a borderless, accessible close icon on the right.
pub(super) fn modal_header_close(
    heading: impl Into<String>,
    close: impl Fn() + 'static,
) -> impl IntoElement {
    view()
        .flex_row()
        .when(cfg!(target_os = "android"), |v| v.items_center())
        .when(!cfg!(target_os = "android"), |v| v.items_start())
        .justify_between()
        .gap_3()
        .child(
            text(heading.into())
                .flex_1()
                .min_w(px(0.))
                .font_weight(FontWeight::MEDIUM)
                .text_size(px(TEXT_TITLE))
                .text_color(ink())
                .number_of_lines(2),
        )
        .child(modal_close(close))
}

pub(super) fn modal_close(close: impl Fn() + 'static) -> nsh_base::ButtonElement {
    let mobile = cfg!(target_os = "android");
    let side = if mobile { 44. } else { 28. };
    let label = clashlite::i18n::t().common.close;
    button()
        .test_id("modal-close")
        .flex_shrink(0.)
        .w(px(side))
        .h(px(side))
        .items_center()
        .justify_center()
        .rounded(px(if mobile { 22. } else { CONTROL_RADIUS }))
        .text_color(muted())
        .cursor_pointer()
        .accessibility_label(label)
        .when(mobile, |b| {
            b.bg(control()).transition_colors().duration(MOTION_FAST)
        })
        .when(!mobile, |b| b.tooltip(setting_tip(label)))
        .hover(move |s| {
            s.bg(if mobile {
                selected_fill()
            } else {
                hover_fill()
            })
            .text_color(if mobile { accent() } else { ink() })
        })
        .active(move |s| {
            s.bg(if mobile {
                selected_edge()
            } else {
                hover_fill()
            })
            .text_color(accent())
            .scale(PRESSED_SCALE)
        })
        .on_press(close)
        .child(svg(cached_svg(WIN_CLOSE)).w(px(16.)).h(px(16.)))
}

pub(super) fn task_action(
    label: &str,
    enabled: bool,
    busy: bool,
    primary: bool,
    press: impl Fn() + 'static,
) -> nsh_base::ButtonElement {
    if !busy {
        return if primary {
            primary_action(label, enabled, press)
        } else {
            action(label, enabled, press)
        };
    }
    // Keep the label in layout so the button never shifts while busy.
    let fill = if primary { primary_fill() } else { control() };
    button()
        .disabled(true)
        .accessibility_label(clashlite::i18n::t().common.busy(label))
        .test_id("task-spinner")
        .px_3()
        .h(px(BTN_H))
        .rounded(px(CONTROL_RADIUS))
        .border_1()
        .border_color(if primary { fill } else { edge() })
        .bg(fill)
        .text_size(px(TEXT_SMALL))
        .text_color(if primary { on_primary() } else { accent() })
        .child(
            text(label.to_owned())
                .font_weight(FontWeight::MEDIUM)
                .opacity(0.),
        )
        .child(
            view()
                .absolute()
                .inset_0()
                .items_center()
                .justify_center()
                .child(svg(cached_svg(LOADER)).w(px(17.)).h(px(17.)).animate_spin()),
        )
}
pub(super) fn action(
    label: &str,
    enabled: bool,
    press: impl Fn() + 'static,
) -> nsh_base::ButtonElement {
    let b = button()
        .disabled(!enabled)
        .on_press(press)
        .px_3()
        .h(px(BTN_H))
        .items_center()
        .justify_center()
        .rounded(px(CONTROL_RADIUS))
        .border_1()
        .border_color(edge())
        .bg(control())
        .text_color(ink())
        .text_size(px(TEXT_SMALL))
        .transition()
        .duration(MOTION_FAST)
        .child(text(label.to_owned()).font_weight(FontWeight::MEDIUM));
    if !enabled {
        return b.opacity(DISABLED_OPACITY);
    }
    if label == clashlite::i18n::t().common.stop {
        danger_style(b)
    } else {
        interactive(b)
    }
}

pub(super) fn action_icon(
    icon: &'static str,
    label: &str,
    enabled: bool,
    press: impl Fn() + 'static,
) -> nsh_base::ButtonElement {
    let b = button()
        .disabled(!enabled)
        .on_press(press)
        .px_3()
        .h(px(BTN_H))
        .flex_row()
        .items_center()
        .justify_center()
        .gap(px(7.))
        .rounded(px(CONTROL_RADIUS))
        .border_1()
        .border_color(edge())
        .bg(control())
        .text_color(ink())
        .text_size(px(TEXT_SMALL))
        .transition()
        .duration(MOTION_FAST)
        .child(symbol(icon, 15., ink()))
        .child(text(label.to_owned()).font_weight(FontWeight::MEDIUM));
    if !enabled {
        b.opacity(DISABLED_OPACITY)
    } else {
        interactive(b)
    }
}

pub(super) fn primary_action(
    label: &str,
    enabled: bool,
    press: impl Fn() + 'static,
) -> nsh_base::ButtonElement {
    let b = action(label, enabled, press);
    if !enabled {
        return b;
    }
    let fill = primary_fill();
    let hover = primary_hover();
    b.cursor_pointer()
        .bg(fill)
        .border_color(fill)
        .text_color(on_primary())
        .hover(move |s| s.bg(hover).border_color(hover))
        .active(|s| s.opacity(PRESSED_OPACITY).scale(PRESSED_SCALE))
}

/// High-contrast neutral primary button used for edit dialog submissions.
pub(super) fn dark_primary_action(
    label: &str,
    enabled: bool,
    press: impl Fn() + 'static,
) -> nsh_base::ButtonElement {
    let b = action(label, enabled, press);
    let fill = inverse_fill();
    let hover = inverse_fill_hover();
    let edge = inverse_edge();
    let fg = inverse_fg();
    if !enabled {
        return b.bg(fill).border_color(edge).text_color(fg);
    }
    b.cursor_pointer()
        .bg(fill)
        .border_color(edge)
        .text_color(fg)
        .hover(move |s| s.bg(hover).border_color(hover))
        .active(|s| s.opacity(PRESSED_OPACITY).scale(PRESSED_SCALE))
}

pub(super) fn danger_action(
    label: &str,
    enabled: bool,
    press: impl Fn() + 'static,
) -> nsh_base::ButtonElement {
    let b = action(label, enabled, press);
    if !enabled {
        return b;
    }
    danger_style(b)
}

fn danger_style(b: nsh_base::ButtonElement) -> nsh_base::ButtonElement {
    b.cursor_pointer()
        .bg(danger_fill())
        .border_color(danger_fill())
        .text_color(on_primary())
        .hover(|s| s.bg(danger_hover()).border_color(danger_hover()))
        .active(|s| s.opacity(PRESSED_OPACITY).scale(PRESSED_SCALE))
}

pub(super) fn compact(
    label: &str,
    enabled: bool,
    press: impl Fn() + 'static,
) -> nsh_base::ButtonElement {
    action(label, enabled, press)
}

/// Borderless secondary toolbar action; shows a subtle fill only on hover.
pub(super) fn ghost_action(
    label: &str,
    enabled: bool,
    press: impl Fn() + 'static,
) -> nsh_base::ButtonElement {
    let hover = hover_fill();
    let b = button()
        .disabled(!enabled)
        .on_press(press)
        .px(px(10.))
        .h(px(BTN_H))
        .items_center()
        .justify_center()
        .rounded(px(CONTROL_RADIUS))
        .text_color(muted())
        .text_size(px(TEXT_SMALL))
        .transition()
        .duration(MOTION_FAST)
        .child(text(label.to_owned()).font_weight(FontWeight::MEDIUM));
    if !enabled {
        return b.opacity(DISABLED_OPACITY);
    }
    b.cursor_pointer()
        .hover(move |s| s.bg(hover).text_color(ink()))
        .active(|s| s.opacity(PRESSED_OPACITY).scale(PRESSED_SCALE))
}

/// Low-emphasis icon + text toolbar button with transparent resting background.
pub(super) fn ghost_icon_action(
    label: &str,
    icon: &'static str,
    enabled: bool,
    press: impl Fn() + 'static,
) -> nsh_base::ButtonElement {
    let hover = hover_fill();
    let b = button()
        .disabled(!enabled)
        .on_press(press)
        .flex_row()
        .items_center()
        .justify_center()
        .gap(px(6.))
        .px(px(8.))
        .h(px(BTN_H))
        .rounded(px(CONTROL_RADIUS))
        .text_color(muted())
        .text_size(px(TEXT_SMALL))
        .transition()
        .duration(MOTION_FAST)
        .child(svg(cached_svg(icon)).w(px(15.)).h(px(15.)))
        .child(text(label.to_owned()).font_weight(FontWeight::MEDIUM));
    if !enabled {
        return b.opacity(DISABLED_OPACITY);
    }
    b.cursor_pointer()
        .hover(move |s| s.bg(hover).text_color(ink()))
        .active(|s| s.opacity(PRESSED_OPACITY).scale(PRESSED_SCALE))
}

/// Surface-backed secondary toolbar button with a leading icon.
pub(super) fn surface_icon_action(
    label: impl Into<String>,
    icon: &'static str,
    enabled: bool,
    press: impl Fn() + 'static,
) -> nsh_base::ButtonElement {
    let hover = hover_fill();
    let b = button()
        .disabled(!enabled)
        .on_press(press)
        .flex_row()
        .items_center()
        .justify_center()
        .gap(px(6.))
        .px(px(12.))
        .h(px(BTN_H))
        .rounded(px(CONTROL_RADIUS))
        .border_1()
        .border_color(edge())
        .bg(surface())
        .text_color(ink())
        .text_size(px(TEXT_SMALL))
        .transition()
        .duration(MOTION_FAST)
        .child(svg(cached_svg(icon)).w(px(15.)).h(px(15.)))
        .child(text(label.into()).font_weight(FontWeight::MEDIUM));
    if !enabled {
        return b.opacity(DISABLED_OPACITY);
    }
    b.cursor_pointer()
        .hover(move |s| s.bg(hover))
        .active(|s| s.opacity(PRESSED_OPACITY).scale(PRESSED_SCALE))
}

/// Pure-icon button at a caller-chosen box size. Selected uses the shared
/// selected fill/edge; busy shows the shared spinner and blocks presses.
/// Callers chain `.test_id(..)` / `.tooltip(..)` as needed.
#[allow(clippy::too_many_arguments)]
pub(super) fn icon_button(
    shape: &'static str,
    box_size: f32,
    icon_size: f32,
    enabled: bool,
    selected: bool,
    busy: bool,
    label: impl Into<String>,
    press: impl Fn() + 'static,
) -> nsh_base::ButtonElement {
    let hover = hover_fill();
    let tint = if selected { accent() } else { muted() };
    let radius = if box_size <= 24. {
        CHIP_RADIUS
    } else {
        CONTROL_RADIUS
    };
    let mut b = button()
        .disabled(!enabled || busy)
        .accessibility_label(label.into())
        .w(px(box_size))
        .h(px(box_size))
        .rounded(px(radius))
        .items_center()
        .justify_center()
        .text_color(tint)
        .on_press(press)
        .when(selected, |b| {
            b.bg(selected_fill())
                .border_1()
                .border_color(selected_edge())
        })
        .when(!enabled || busy, |b| b.opacity(DISABLED_OPACITY));
    if busy {
        b = b.child(
            svg(cached_svg(LOADER))
                .w(px(icon_size))
                .h(px(icon_size))
                .animate_spin(),
        );
    } else {
        b = b.child(symbol(shape, icon_size, tint));
    }
    if enabled && !busy {
        b = pressable(b).hover(move |s| s.bg(hover).text_color(ink()));
        if selected {
            b = b.hover(move |s| s.bg(selected_fill()));
        }
    }
    b
}

/// Content-width clickable filter capsule: never stretches to the parent,
/// so rows of chips keep their natural widths. Selected uses the shared
/// selected fill/edge/accent text.
pub(super) fn filter_chip(
    label: impl Into<String>,
    selected: bool,
    enabled: bool,
    press: impl Fn() + 'static,
) -> nsh_base::ButtonElement {
    chip_action(label, None, selected, enabled, press)
}

/// Filter capsule variant with a leading icon (same states/width rules).
pub(super) fn chip_action(
    label: impl Into<String>,
    icon: Option<&'static str>,
    selected: bool,
    enabled: bool,
    press: impl Fn() + 'static,
) -> nsh_base::ButtonElement {
    let tint = if selected { accent() } else { muted() };
    let b = button()
        .disabled(!enabled)
        .on_press(press)
        .flex_row()
        .h(px(28.))
        .px_3()
        .items_center()
        .justify_center()
        .rounded(px(PILL_RADIUS))
        .border_1()
        .border_color(if selected { selected_edge() } else { edge() })
        .bg(if selected { selected_fill() } else { control() })
        .text_size(px(TEXT_SMALL))
        .text_color(if selected { accent() } else { muted() })
        .transition()
        .duration(MOTION_FAST)
        .when_some(icon, |b, shape| {
            b.child(symbol(shape, 14., tint)).gap(px(4.))
        })
        .child(text(label.into()).font_weight(if selected {
            FontWeight::MEDIUM
        } else {
            weight_medium()
        }));
    if !enabled {
        return b.opacity(DISABLED_OPACITY);
    }
    if selected {
        // interactive() would repaint the hover over the selected fill.
        pressable(b).hover(move |s| s.opacity(PRESSED_OPACITY))
    } else {
        interactive(b).hover(move |s| s.text_color(ink()))
    }
}

/// Visual size preset for [`sliding_segmented_sized`].
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum SegmentSize {
    /// Standard 32px-tall pill bar used across Rules, Logs, Test, Settings,
    /// Connections, and the Proxy header.
    Default,
    /// Prominent 44px-tall equal-width pill bar used for the Home outbound mode.
    Large,
}

/// One-line sliding pill segmented bar: animates a single shared accent pill
/// underneath using GPU compositor `translate_x` + restrained spring overshoot.
pub(super) struct SegmentSpec {
    pub label: String,
    pub icon: Option<AnyElement>,
    pub active: bool,
    pub enabled: bool,
    pub test_id: Option<&'static str>,
    pub press: Box<dyn Fn()>,
}

impl SegmentSpec {
    pub(super) fn new(
        label: impl Into<String>,
        active: bool,
        enabled: bool,
        press: impl Fn() + 'static,
    ) -> Self {
        Self {
            label: label.into(),
            icon: None,
            active,
            enabled,
            test_id: None,
            press: Box::new(press),
        }
    }

    pub(super) fn icon(mut self, icon: Option<AnyElement>) -> Self {
        self.icon = icon;
        self
    }

    pub(super) fn test_id(mut self, id: &'static str) -> Self {
        self.test_id = Some(id);
        self
    }
}

pub(super) fn segment_width(label: &str, has_icon: bool, size: SegmentSize) -> f32 {
    if cfg!(target_os = "android") {
        let width: f32 = label
            .chars()
            .map(|c| match c {
                'i' | 'l' | ' ' | '.' => 4.5,
                'A'..='Z' | 'm' | 'w' => 10.,
                _ if c.is_ascii() => 8.,
                _ => 13.,
            })
            .sum();
        return (width + if has_icon { 40. } else { 14. }).ceil().max(44.);
    }
    if size == SegmentSize::Large {
        return 88.;
    }
    let text_w: f32 = label
        .chars()
        .map(|c| if c.is_ascii() { 6.7 } else { 12.6 })
        .sum();
    let pad = if has_icon { 36. } else { 20. };
    (text_w + pad).ceil()
}

/// A non-interactive edge hint follows the actual scroll bounds, including
/// font and viewport changes. The final option is never covered at the end.
pub(super) fn horizontal_choices(
    content: impl IntoElement,
    content_width: f32,
    fill: AdaptiveColor,
) -> View {
    let viewport = signal(0f32);
    let measured = signal(content_width);
    let offset = signal(0f32);
    let hint = move |left: bool| {
        view()
            .absolute()
            .top(px(0.))
            .bottom(px(0.))
            .w(px(23.))
            .when(left, |v| {
                v.left(px(0.)).rotate(nsh_core::geometry::deg(180.))
            })
            .when(!left, |v| v.right(px(0.)))
            .pointer_events(PointerEvents::None)
            .justify_center()
            .items_end()
            .bg_linear_to_r()
            .gradient_from(with_alpha(fill, 0))
            .gradient_to(fill)
            .opacity(move || {
                if if left {
                    offset.get() > 1.
                } else {
                    viewport.get() > 0. && measured.get() - viewport.get() - offset.get() > 1.
                } {
                    1_f32
                } else {
                    0_f32
                }
            })
            .child(
                view()
                    .w(px(16.))
                    .h(px(20.))
                    .rounded_full()
                    .bg(fill)
                    .items_center()
                    .justify_center()
                    .child(symbol(CHEVRON_RIGHT, 16., accent())),
            )
    };
    view()
        .relative()
        .w_full()
        .min_w(px(0.))
        .overflow_hidden()
        .on_layout(move |b: &nsh_core::Bounds<nsh_core::Points>| viewport.set(b.size.width.0))
        .child(
            scroll()
                .horizontal()
                .scrollbar(false)
                .w_full()
                .event_throttle(16.)
                .on_scroll(move |e: &nsh_core::element::ScrollEvent| {
                    offset.set(e.offset.x.0);
                    if content_width == 0. {
                        measured.set(e.content_size.width.0);
                    }
                })
                .child(
                    view()
                        .flex_row()
                        .flex_shrink(0.)
                        .on_layout(move |b: &nsh_core::Bounds<nsh_core::Points>| {
                            if content_width == 0. {
                                measured.set(b.size.width.0);
                            }
                        })
                        .child(content),
                ),
        )
        .child(hint(true))
        .child(hint(false))
}

pub(super) fn page_tabs(
    _inputs: super::Inputs,
    key: &'static str,
    items: Vec<SegmentSpec>,
) -> View {
    #[cfg(not(target_os = "android"))]
    {
        sliding_segmented(key, items)
    }
    #[cfg(target_os = "android")]
    {
        let reserve = if key == "settings-tabs" { 52. } else { 0. };
        let width = ((_inputs.mobile_width.get() - 40.).clamp(0., 710.) - reserve).max(0.);
        sliding_segmented_sized(
            key,
            SegmentSize::Default,
            items,
            weight_semibold(),
            weight_medium(),
            Some(width),
        )
    }
}

pub(super) fn sliding_segmented(key: &'static str, items: Vec<SegmentSpec>) -> View {
    sliding_segmented_sized(
        key,
        SegmentSize::Default,
        items,
        weight_semibold(),
        weight_medium(),
        None,
    )
}

pub(super) fn home_segmented(
    key: &'static str,
    size: SegmentSize,
    items: Vec<SegmentSpec>,
) -> View {
    sliding_segmented_sized(
        key,
        size,
        items,
        weight_semibold(),
        FontWeight::NORMAL,
        None,
    )
}

fn sliding_segmented_sized(
    key: &'static str,
    size: SegmentSize,
    items: Vec<SegmentSpec>,
    active_weight: FontWeight,
    inactive_weight: FontWeight,
    track: Option<f32>,
) -> View {
    let seg_h = match size {
        SegmentSize::Default => BTN_H - 6.,
        SegmentSize::Large => 38.,
    };
    let seg_h = if track.is_some() { 32. } else { seg_h };
    let inset = if track.is_some() { 3. } else { 2. };
    let active_idx = items.iter().position(|it| it.active);
    let active_enabled = active_idx.is_some_and(|idx| items[idx].enabled);
    let mut widths: Vec<f32> = items
        .iter()
        .map(|it| segment_width(&it.label, it.icon.is_some(), size))
        .collect();
    let outer = 2. * (inset + 1.);
    if let Some(available) = track.filter(|_| !widths.is_empty()) {
        // Leave a glimpse of the next label as well as the edge chevron.
        let required = widths.iter().sum::<f32>() + 2. * (widths.len() - 1) as f32 + outer;
        let extra = if required <= available {
            (available - required) / widths.len() as f32
        } else {
            let mut used = outer;
            let mut fit = 0;
            for w in &widths {
                if used + w + 30. > available {
                    break;
                }
                used += w + 2.;
                fit += 1;
            }
            if fit == 0 {
                0.
            } else {
                ((available - used - 30.) / fit as f32).clamp(0., 16.)
            }
        };
        for width in &mut widths {
            *width += extra;
        }
    }
    let (pill_left, pill_w, pill_visible) = match active_idx {
        Some(idx) => {
            let left: f32 = inset + widths[..idx].iter().sum::<f32>() + (idx as f32) * 2.;
            (left, widths[idx], 1_f32)
        }
        None => (2., 0., 0_f32),
    };
    let row_w: f32 = widths.iter().sum::<f32>() + (widths.len().saturating_sub(1) as f32) * 2.;
    let bar_w = row_w + outer;

    let mut row = view().flex_row().items_center().gap(px(2.));
    for (idx, item) in items.into_iter().enumerate() {
        let has_icon = item.icon.is_some();
        let active = item.active;
        let enabled = item.enabled;
        let w = widths[idx];
        let b = button()
            .when_some(item.test_id, |b, id| b.test_id(id))
            .disabled(!enabled)
            .on_press(item.press)
            .w(px(w))
            .h(px(seg_h))
            .items_center()
            .justify_center()
            .rounded(px(PILL_RADIUS))
            .text_size(px(if size == SegmentSize::Large {
                TEXT_BODY
            } else {
                TEXT_SMALL
            }))
            .transition_colors()
            .duration(MOTION_CONTROL)
            .flex_row()
            .gap(px(if has_icon { 6. } else { 8. }))
            .when_some(item.icon, |b, icon| b.child(icon))
            .child(
                text(item.label)
                    .when(cfg!(target_os = "android"), |v| {
                        v.max_w_full().min_w(px(0.))
                    })
                    .number_of_lines(1)
                    .font_weight(if active {
                        active_weight
                    } else {
                        inactive_weight
                    }),
            );
        let b = if !enabled {
            b.opacity(DISABLED_OPACITY)
                .text_color(if active { accent() } else { muted() })
        } else if active {
            b.cursor_pointer()
                .text_color(on_primary())
                .active(|s| s.scale(PRESSED_SCALE))
        } else {
            let hover = hover_fill();
            b.cursor_pointer()
                .text_color(muted())
                .hover(move |s| s.bg(hover).text_color(ink()))
                .active(|s| s.opacity(PRESSED_OPACITY).scale(PRESSED_SCALE))
        };
        row = row.child(b);
    }

    // Zero on_layout / Signal feedback loops: button widths and pill geometry
    // share the exact deterministic formula, driven solely by GPU spring transform.
    let pill = view()
        .key("pill")
        .absolute()
        .top(px(inset))
        .left(px(0.))
        .h(px(seg_h))
        .w(px(pill_w))
        .rounded(px(PILL_RADIUS))
        .bg(if active_enabled {
            primary_fill()
        } else {
            selected_fill()
        })
        .pointer_events(PointerEvents::None)
        .opacity(pill_visible)
        .transition()
        .ease_spring(pill_spring())
        .translate_x(px(pill_left));

    let bar = view()
        .key(key)
        .flex_row()
        .flex_shrink(0.)
        .when(!widths.is_empty(), |v| v.w(px(track.unwrap_or(bar_w))))
        .max_w_full()
        .min_w(px(0.))
        .items_center()
        .p(px(inset))
        .rounded(px(PILL_RADIUS))
        .bg(control())
        .border_1()
        .border_color(edge());
    if cfg!(target_os = "android") {
        // The frame stays fixed. Only its contents and selection move together.
        bar.flex_shrink(1.).overflow_hidden().child(
            view()
                .w_full()
                .overflow_hidden()
                .rounded(px(PILL_RADIUS))
                .child(horizontal_choices(
                    view()
                        .flex_row()
                        .flex_shrink(0.)
                        .w(px(row_w))
                        .child(pill.top(px(0.)).left(px(-inset)))
                        .child(row),
                    row_w,
                    control(),
                )),
        )
    } else {
        bar.child(pill).child(row)
    }
}

pub(super) fn segment_button(
    label: &str,
    active: bool,
    enabled: bool,
    press: impl Fn() + 'static,
) -> nsh_base::ButtonElement {
    segment_button_with_icon(label, None, active, enabled, press)
}

pub(super) fn segment_button_with_icon(
    label: &str,
    icon: Option<AnyElement>,
    active: bool,
    enabled: bool,
    press: impl Fn() + 'static,
) -> nsh_base::ButtonElement {
    let has_icon = icon.is_some();
    let b = button()
        .disabled(!enabled)
        .on_press(press)
        .px(px(if has_icon { 10. } else { 12. }))
        .h(px(BTN_H - 6.))
        .items_center()
        .justify_center()
        .rounded(px(PILL_RADIUS))
        .text_size(px(TEXT_SMALL))
        .transition()
        .duration(MOTION_CONTROL)
        .flex_row()
        .gap(px(if has_icon { 6. } else { 8. }))
        .when_some(icon, |b, icon| b.child(icon))
        .child(text(label.to_owned()).font_weight(if active {
            FontWeight::MEDIUM
        } else {
            FontWeight::NORMAL
        }));
    if !enabled {
        return b
            .opacity(DISABLED_OPACITY)
            .text_color(if active { accent() } else { muted() });
    }
    if active {
        b.cursor_pointer()
            .bg(primary_fill())
            .text_color(on_primary())
            .active(|s| s.scale(PRESSED_SCALE))
    } else {
        let hover = hover_fill();
        b.cursor_pointer()
            .text_color(muted())
            .hover(move |s| s.bg(hover).text_color(ink()))
            .active(|s| s.opacity(PRESSED_OPACITY).scale(PRESSED_SCALE))
    }
}

pub(super) fn top_sidebar_toggle(
    small: impl Fn() -> bool + 'static,
    locale_rev: Signal<u64>,
    enabled: bool,
    on_press: impl Fn() + 'static,
) -> impl IntoElement {
    let hover = rail_hover();
    let b = button()
        .test_id("sidebar-toggle")
        .disabled(!enabled)
        .accessibility_label(move || {
            let _ = locale_rev.get();
            Some(SharedString::from(if small() {
                clashlite::i18n::t().nav.expand
            } else {
                clashlite::i18n::t().nav.collapse
            }))
        })
        .on_press(on_press)
        .w(px(28.))
        .h(px(28.))
        .items_center()
        .justify_center()
        .rounded(px(CONTROL_RADIUS))
        .text_color(muted())
        .child(svg(cached_svg(TOGGLE)).w(px(16.)).h(px(16.)));
    if enabled {
        b.cursor_pointer()
            .transition()
            .duration(MOTION_FAST)
            .hover(move |s| s.bg(hover).text_color(ink()))
            .active(|s| s.opacity(PRESSED_OPACITY))
    } else {
        b.opacity(DISABLED_OPACITY)
    }
}

pub(super) fn nav_button_bare(
    id: Page,
    label: &'static str,
    selected: bool,
    small: Signal<bool>,
    label_opacity: Signal<f32>,
    press: impl Fn() + 'static,
) -> impl IntoElement {
    let hover = rail_hover();
    button()
        .when(id == Page::Settings, |b| b.test_id("nav-settings"))
        .on_press(press)
        .accessibility_label(label)
        .cursor_pointer()
        .flex_row()
        .items_center()
        // Keep the 18px glyph centered on the same 42px rail in both states.
        .gap(px(12.))
        .px(px(12.))
        .h(px(38.))
        .rounded(px(SUBCARD_RADIUS))
        .transition_colors()
        .duration(MOTION_CONTROL)
        .text_color(if selected { ink() } else { muted() })
        .when(!selected, |b| {
            b.hover(move |s| s.bg(hover).text_color(ink()))
                .active(|s| s.opacity(PRESSED_OPACITY).scale(PRESSED_SCALE))
        })
        .child(
            view()
                .text_color(if selected { accent() } else { muted() })
                .child(glyph(id)),
        )
        .child(when(
            move || !small.get(),
            move || {
                view()
                    .flex_1()
                    .overflow_hidden()
                    .opacity(move || label_opacity.get())
                    .child(
                        text(label)
                            .flex_1()
                            .number_of_lines(1)
                            .font_weight(if selected {
                                FontWeight::MEDIUM
                            } else {
                                weight_medium()
                            }),
                    )
            },
        ))
}

pub(super) fn switch(
    label: &'static str,
    active: bool,
    enabled: bool,
    press: impl Fn() + 'static,
) -> nsh_base::ButtonElement {
    switch_with_detail(
        label,
        if active {
            clashlite::i18n::t().common.on
        } else {
            clashlite::i18n::t().common.off
        },
        active,
        enabled,
        press,
    )
}
pub(super) fn switch_with_detail(
    label: &'static str,
    detail: &'static str,
    active: bool,
    enabled: bool,
    press: impl Fn() + 'static,
) -> nsh_base::ButtonElement {
    switch_tile(None, label, detail, active, enabled, None, press)
}

pub(super) fn switch_tile(
    icon: Option<Page>,
    label: &'static str,
    detail: &'static str,
    active: bool,
    enabled: bool,
    tip: Option<&'static str>,
    press: impl Fn() + 'static,
) -> nsh_base::ButtonElement {
    button()
        .disabled(!enabled)
        .when(enabled, interactive)
        .when(!enabled, |b| b.opacity(DISABLED_OPACITY))
        .when_some(tip, |b, help| b.tooltip(setting_tip(help)))
        .on_press(press)
        .flex_row()
        .flex_1()
        .min_w(px(196.))
        .px(px(12.))
        .py(px(10.))
        .gap_3()
        .items_center()
        .bg(if active { selected_fill() } else { surface() })
        .border_1()
        .border_color(if active {
            with_alpha(selected_edge(), 180)
        } else {
            edge()
        })
        .rounded(px(SUBCARD_RADIUS))
        .when_some(icon, |b, id| {
            b.child(
                view()
                    .w(px(32.))
                    .h(px(32.))
                    .rounded(px(CONTROL_RADIUS))
                    .items_center()
                    .justify_center()
                    .bg(if active {
                        with_alpha(accent(), 28)
                    } else {
                        surface_alt()
                    })
                    .text_color(if active { accent() } else { muted() })
                    .child(glyph(id)),
            )
        })
        .child(
            view()
                .flex_1()
                .min_w(px(0.))
                .gap(px(2.))
                .child(
                    text(label)
                        .number_of_lines(1)
                        .font_weight(weight_semibold()),
                )
                .child(
                    text(detail)
                        .number_of_lines(1)
                        .text_color(if active { accent() } else { muted() })
                        .text_size(px(TEXT_CAPTION)),
                ),
        )
        .child(toggle_track(active))
}

/// One home proxy/TUN switch in the style chosen in the card editor.
/// `note` carries the exceptional line (authorization wait or a real
/// takeover warning) for the styles that otherwise show no status text;
/// the detailed style always shows `detail` instead.
#[allow(clippy::too_many_arguments)]
pub(super) fn proxy_switch(
    style: clashlite::preferences::ProxySwitchStyle,
    id: &'static str,
    icon: Page,
    label: &'static str,
    detail: &'static str,
    note: Option<&'static str>,
    active: bool,
    enabled: bool,
    tip: Option<&'static str>,
    press: impl Fn() + 'static,
) -> nsh_base::ButtonElement {
    use clashlite::preferences::ProxySwitchStyle;
    let mut b = button()
        .test_id(id)
        .accessibility_label(label)
        .disabled(!enabled)
        .when(!enabled, |b| b.opacity(DISABLED_OPACITY))
        .when_some(tip, |b, help| b.tooltip(setting_tip(help)))
        .on_press(press)
        .transition()
        .duration(MOTION_FAST);
    let icon_color = if active { accent() } else { muted() };
    let named = |label: &'static str| {
        text(label)
            .number_of_lines(1)
            .text_size(px(TEXT_BODY))
            .font_weight(weight_semibold())
    };
    let caption = |value: &'static str, color: AdaptiveColor| {
        text(value)
            .number_of_lines(1)
            .text_size(px(TEXT_CAPTION))
            .text_color(color)
    };
    b = match style {
        ProxySwitchStyle::Standard => b
            .flex_row()
            .items_center()
            .gap_3()
            .px(px(10.))
            .py(px(6.))
            .min_h(px(36.))
            .rounded(px(CONTROL_RADIUS))
            .when(enabled, interactive)
            .child(
                view()
                    .gap(px(1.))
                    .child(named(label))
                    .when_some(note, |v, note| v.child(caption(note, muted()))),
            )
            .child(toggle_track(active)),
        ProxySwitchStyle::Compact => b
            .items_center()
            .justify_center()
            .gap(px(2.))
            .px_3()
            .h(px(46.))
            .rounded(px(CONTROL_RADIUS))
            .border_1()
            .border_color(if active { selected_edge() } else { edge() })
            .bg(if active {
                selected_fill()
            } else {
                surface_alt()
            })
            .text_color(if active { accent() } else { ink() })
            .when(enabled, |b| {
                if active {
                    b.cursor_pointer()
                        .hover(|s| s.opacity(0.92))
                        .active(|s| s.opacity(PRESSED_OPACITY).scale(PRESSED_SCALE))
                } else {
                    let hover = hover_fill();
                    b.cursor_pointer()
                        .hover(move |s| s.bg(hover).text_color(ink()))
                        .active(|s| s.opacity(PRESSED_OPACITY).scale(PRESSED_SCALE))
                }
            })
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(
                        view()
                            .text_color(if active { accent() } else { muted() })
                            .child(glyph(icon)),
                    )
                    .child(named(label))
                    // The check keeps its own slot beside the label instead
                    // of overlaying the corner, so it never covers text or
                    // the note line below, and toggling does not recenter.
                    .child(
                        view()
                            .w(px(14.))
                            .h(px(14.))
                            .items_center()
                            .justify_center()
                            .when(active, |v| v.child(symbol(CHECK, 11., accent()))),
                    ),
            )
            .when_some(note, |b, note| {
                b.child(caption(note, if active { accent() } else { muted() }))
            }),
        ProxySwitchStyle::Detailed => b
            .flex_row()
            .items_center()
            .gap_3()
            .px(px(10.))
            .py(px(6.))
            .min_h(px(44.))
            .rounded(px(CONTROL_RADIUS))
            .when(enabled, interactive)
            .child(view().text_color(icon_color).child(glyph(icon)))
            .child(
                view()
                    .gap(px(1.))
                    .child(named(label))
                    .child(caption(detail, icon_color)),
            ),
    };
    b
}

fn row_button(enabled: bool) -> nsh_base::ButtonElement {
    let hover = hover_fill();
    button()
        .flex_row()
        .items_center()
        .h(px(40.))
        .mx(px(-10.))
        .px(px(10.))
        .rounded(px(CONTROL_RADIUS))
        .disabled(!enabled)
        .transition()
        .duration(MOTION_FAST)
        .when(enabled, |b| {
            b.cursor_pointer()
                .hover(move |s| s.bg(hover))
                .active(|s| s.opacity(PRESSED_OPACITY))
        })
        .when(!enabled, |b| b.opacity(DISABLED_OPACITY))
}

pub(super) fn setting_switch(
    label: &'static str,
    active: bool,
    enabled: bool,
    press: impl Fn() + 'static,
) -> impl IntoElement {
    row_button(enabled)
        .on_press(press)
        .child(text(label))
        .child(view().flex_1())
        .child(toggle_track(active))
}

/// Live state and action consequences remain visible even without a pointer.
pub(super) struct SettingHint {
    pub status: Option<String>,
    pub help: Option<&'static str>,
}

impl From<Option<String>> for SettingHint {
    fn from(status: Option<String>) -> Self {
        Self { status, help: None }
    }
}

pub(super) fn icon_tooltip(label: impl Into<String>) -> View {
    view()
        .px_2()
        .py_1()
        .rounded(px(CHIP_RADIUS))
        .bg(surface_alt())
        .border_1()
        .border_color(edge())
        .child(
            text(label.into())
                .text_size(px(TEXT_CAPTION))
                .text_color(ink()),
        )
}

pub(super) fn setting_tip(help: &'static str) -> nsh_base::TooltipElement {
    nsh_base::tooltip().child(
        view()
            .max_w(px(300.))
            .px_3()
            .py_2()
            .rounded(px(CONTROL_RADIUS))
            .bg(surface_alt())
            .border_1()
            .border_color(edge())
            .child(text(help).text_size(px(TEXT_CAPTION)).text_color(ink())),
    )
}

fn setting_label(label: &str, hint: Option<String>) -> View {
    view()
        .flex_1()
        .gap(px(2.))
        .child(text(label.to_owned()))
        .when_some(hint.filter(|h| !h.is_empty()), |v, h| {
            v.child(text(h).text_size(px(TEXT_CAPTION)).text_color(muted()))
        })
}

pub(super) fn setting_row(
    label: &str,
    hint: impl Into<SettingHint>,
    control: impl IntoElement,
) -> impl IntoElement {
    let hint = hint.into();
    view()
        .flex_row()
        .flex_wrap()
        .min_w(px(0.))
        .items_center()
        .gap_3()
        .py(px(10.))
        .when_some(hint.help, |row, help| row.tooltip(setting_tip(help)))
        .child(setting_label(label, hint.status).min_w(px(88.)))
        .child(control)
}

/// A whole-row switch: pressing the label toggles it too.
pub(super) fn setting_toggle(
    label: &'static str,
    hint: impl Into<SettingHint>,
    active: bool,
    enabled: bool,
    press: impl Fn() + 'static,
) -> impl IntoElement {
    let hint = hint.into();
    let hover = hover_fill();
    button()
        .flex_row()
        .items_center()
        .gap_4()
        .py(px(10.))
        .mx(px(-10.))
        .px(px(10.))
        .rounded(px(CONTROL_RADIUS))
        .disabled(!enabled)
        .transition()
        .duration(MOTION_FAST)
        .when(enabled, |b| {
            b.cursor_pointer()
                .hover(move |s| s.bg(hover))
                .active(|s| s.opacity(PRESSED_OPACITY))
        })
        .when(!enabled, |b| b.opacity(DISABLED_OPACITY))
        .on_press(press)
        .when_some(hint.help, |row, help| row.tooltip(setting_tip(help)))
        .child(setting_label(label, hint.status))
        .child(toggle_track(active))
}

pub(super) fn info_row(
    label: impl Into<String>,
    value: impl Into<String>,
    divided: bool,
) -> impl IntoElement {
    view().gap_2().when(divided, |v| v.child(divider())).child(
        view()
            .flex_row()
            .items_center()
            .justify_between()
            .gap_3()
            .child(text(label.into()))
            .child(
                text(value.into())
                    .text_size(px(TEXT_SMALL))
                    .text_color(muted()),
            ),
    )
}

/// Shared popup look + native entrance transition for menus and context menus.
/// Right-edge triggers pass `align_end = true` so the popup scales from top-right.
#[cfg(target_os = "android")]
fn mobile_sheet(s: nsh_core::element::StyleRefinement) -> nsh_core::element::StyleRefinement {
    s.px(px(12.))
        .pt(px(12.))
        .pb(px(safe_area().bottom.0.max(12.) + 10.))
        .rounded(px(0.))
        .rounded_tl(px(22.))
        .rounded_tr(px(22.))
}

pub(super) fn menu_popup_style(
    s: nsh_core::element::StyleRefinement,
    min_width: f32,
    radius: f32,
    padding: f32,
    align_end: bool,
) -> nsh_core::element::StyleRefinement {
    let s = s
        .bg(surface())
        .border_1()
        .border_color(edge())
        .rounded(px(radius))
        .p(px(padding))
        .min_w(px(min_width))
        .shadow_lg()
        .transition_all()
        .duration(MOTION_MENU_IN)
        .ease_out();
    #[cfg(target_os = "android")]
    let s = mobile_sheet(s);
    if align_end {
        s.origin_top_right()
    } else {
        s.origin_top_left()
    }
}

pub(super) fn menu_starting_style(
    s: nsh_core::element::StyleRefinement,
    align_end: bool,
) -> nsh_core::element::StyleRefinement {
    let s = s.opacity(0.).scale(0.95).translate_y(px(-4.));
    if align_end {
        s.origin_top_right()
    } else {
        s.origin_top_left()
    }
}

pub(super) fn menu_ending_style(
    s: nsh_core::element::StyleRefinement,
    align_end: bool,
) -> nsh_core::element::StyleRefinement {
    let s = s
        .opacity(0.)
        .scale(0.97)
        .translate_y(px(-2.))
        .transition_all()
        .duration(MOTION_MENU_OUT)
        .ease_in();
    if align_end {
        s.origin_top_right()
    } else {
        s.origin_top_left()
    }
}

pub(super) fn dropdown(label: impl Fn() -> String + 'static) -> nsh_base::SelectElement {
    dropdown_state(label, true)
}

pub(super) fn dropdown_state(
    label: impl Fn() -> String + 'static,
    enabled: bool,
) -> nsh_base::SelectElement {
    let hover = hover_fill();
    let trigger = view()
        .flex_row()
        .items_center()
        .gap_2()
        .px_3()
        .h(px(BTN_H))
        .rounded(px(CONTROL_RADIUS))
        .border_1()
        .border_color(edge())
        .bg(control())
        .when(enabled, |v| v.cursor_pointer().hover(move |s| s.bg(hover)))
        .when(!enabled, |v| v.opacity(DISABLED_OPACITY))
        .child(view().flex_1().overflow_hidden().child(dynamic(move || {
            text(label())
                .number_of_lines(1)
                .text_color(if enabled { ink() } else { muted() })
        })))
        .child(chevron(true));
    nsh_base::select()
        .disabled(!enabled)
        .offset(px(4.))
        .margin(px(8.))
        .trigger(trigger)
        .popup_style(|s| {
            let s = s
                .bg(surface())
                .border_1()
                .border_color(edge())
                .rounded(px(CONTROL_RADIUS))
                .p_1()
                .max_h(px(290.))
                .shadow_lg()
                .transition_all()
                .duration(MOTION_MENU_IN)
                .ease_out();
            #[cfg(target_os = "android")]
            let s = mobile_sheet(s);
            if cfg!(target_os = "macos") {
                s.origin_center()
            } else {
                s.origin_top()
            }
        })
        .popup_starting_style(|s| {
            let s = s.opacity(0.).scale(0.96);
            if cfg!(target_os = "macos") {
                s.origin_center()
            } else {
                s.origin_top().translate_y(px(-4.))
            }
        })
        .popup_ending_style(|s| {
            let s = s
                .opacity(0.)
                .scale(0.97)
                .transition_all()
                .duration(MOTION_MENU_OUT)
                .ease_in();
            if cfg!(target_os = "macos") {
                s.origin_center()
            } else {
                s.origin_top().translate_y(px(-2.))
            }
        })
        .search_style(|s| s.h(px(BTN_H)).px_2().bg(control()).text_color(ink()))
        .render_group(|g: &nsh_base::SelectGroup| {
            text(g.title.clone())
                .text_size(px(TEXT_CAPTION))
                .text_color(muted())
                .px_2()
                .py_1()
        })
        .render_item(move |e: &nsh_base::SelectEntry| {
            view()
                .h(px(if cfg!(target_os = "android") {
                    48.
                } else {
                    34.
                }))
                .justify_center()
                .px_2()
                .cursor_pointer()
                .rounded(px(CHIP_RADIUS))
                .hover(move |s| s.bg(hover))
                .child(text(e.title.clone()).text_color(ink()).number_of_lines(1))
        })
        .empty(text(clashlite::i18n::t().common.no_match).text_color(muted()))
}

pub(super) fn themed_input() -> nsh_base::Input {
    let input = nsh_base::input();
    // Native Android hints otherwise use black even on dark surfaces.
    #[cfg(target_os = "android")]
    let input = input.placeholder_color(rgb(0x858b96));
    input
}

pub(super) fn field(value: Signal<String>, hint: &'static str) -> impl IntoElement {
    themed_input()
        .value(move || value.get())
        .on_change(move |v: &str| value.set(v.to_owned()))
        .placeholder(hint)
        .flex_1()
        .h(px(BTN_H))
        .rounded(px(CONTROL_RADIUS))
        .border_1()
        .border_color(edge())
        .bg(control())
        .px_3()
}

/// Full-width multi-line text field for list editors (bypass hosts, DNS servers).
/// Grows from `min_h` and scrolls internally once content exceeds it.
pub(super) fn multiline_field(
    value: Signal<String>,
    hint: &'static str,
    min_h: f32,
) -> impl IntoElement {
    nsh_base::input()
        .multiline(true)
        .font_family("monospace")
        .value(move || value.get())
        .on_change(move |v: &str| value.set(v.to_owned()))
        .placeholder(hint)
        .flex_1()
        .min_w(px(0.))
        .min_h(px(min_h))
        .max_h(px(min_h * 3.))
        .rounded(px(CONTROL_RADIUS))
        .border_1()
        .border_color(edge())
        .bg(control())
        .px_3()
        .py_2()
}

pub(super) fn field_submit(
    value: Signal<String>,
    hint: &'static str,
    on_submit: impl Fn() + 'static,
) -> impl IntoElement {
    themed_input()
        .value(move || value.get())
        .on_change(move |v: &str| value.set(v.to_owned()))
        .on_key_press(move |k: &str| {
            if k == "Enter" {
                on_submit();
            }
        })
        .placeholder(hint)
        .flex_1()
        .h(px(BTN_H))
        .rounded(px(CONTROL_RADIUS))
        .border_1()
        .border_color(edge())
        .bg(control())
        .px_3()
}

pub(super) fn masked_field(value: Signal<String>, hint: &'static str) -> impl IntoElement {
    themed_input()
        .masked(true)
        .value(move || value.get())
        .on_change(move |v: &str| value.set(v.to_owned()))
        .placeholder(hint)
        .flex_1()
        .min_w(px(180.))
        .h(px(BTN_H))
        .rounded(px(CONTROL_RADIUS))
        .border_1()
        .border_color(edge())
        .bg(control())
        .px_3()
}

pub(super) fn menu_item(
    label: &'static str,
    enabled: bool,
    on_select: impl Fn() + 'static,
) -> impl IntoElement {
    menu_item_icon(None, label, enabled, on_select)
}

pub(super) fn menu_item_icon(
    icon: Option<&'static str>,
    label: &'static str,
    enabled: bool,
    on_select: impl Fn() + 'static,
) -> impl IntoElement {
    let destructive = cfg!(target_os = "android") && label == clashlite::i18n::t().common.remove;
    let color = if !enabled {
        muted()
    } else if destructive {
        danger_color()
    } else {
        ink()
    };
    let hover = hover_fill();
    nsh_base::menu_item()
        .disabled(!enabled)
        .on_select(on_select)
        .h(px(if cfg!(target_os = "android") {
            48.
        } else {
            30.
        }))
        .px_2()
        .rounded(px(CHIP_RADIUS))
        .flex_row()
        .items_center()
        .text_size(px(TEXT_SMALL))
        .text_color(color)
        .when_some(icon.filter(|_| cfg!(target_os = "android")), |v, icon| {
            v.gap_3()
                .child(symbol(icon, 18., if destructive { color } else { muted() }))
        })
        .when(!enabled, |m| m.opacity(DISABLED_OPACITY))
        .when(enabled, move |m| {
            m.cursor_pointer().hover(move |s| s.bg(hover))
        })
        .child(
            text(label)
                .number_of_lines(1)
                .when(cfg!(target_os = "android"), |v| v.text_size(px(15.))),
        )
}

pub(super) fn menu_separator() -> impl IntoElement {
    nsh_base::menu_separator().h(px(1.)).my_1().bg(edge())
}

pub(super) fn search_field(
    value: Signal<String>,
    page: Signal<usize>,
    hint: &'static str,
) -> impl IntoElement {
    themed_input()
        .value(move || value.get())
        .on_change(move |q: &str| {
            value.set(q.to_owned());
            page.set(0);
        })
        .placeholder(hint)
        .min_w(px(110.))
        .flex_1()
        .h(px(BTN_H))
        .rounded(px(CONTROL_RADIUS))
        .border_1()
        .border_color(edge())
        .bg(control())
        .px_3()
}

pub(super) fn modal_shell(
    max_width: f32,
    height: Option<f32>,
    escape_close: bool,
    on_close: impl Fn() + Copy + 'static,
    panel_content: impl IntoElement,
) -> impl IntoElement {
    modal_frame(
        max_width,
        height,
        escape_close,
        on_close,
        true,
        panel_content,
    )
}

/// Edge-to-edge headers and footers own their insets and clip to the panel corners.
pub(super) fn modal_frame(
    max_width: f32,
    height: Option<f32>,
    escape_close: bool,
    on_close: impl Fn() + Copy + 'static,
    padded: bool,
    panel_content: impl IntoElement,
) -> impl IntoElement {
    nsh_core::element::modal()
        .animation(nsh_core::ModalAnimation::None)
        .on_close(on_close)
        .close_on_escape(escape_close)
        .child(modal_panel(
            max_width,
            height,
            escape_close,
            on_close,
            padded,
            panel_content,
        ))
}

pub(super) fn modal_panel(
    max_width: f32,
    height: Option<f32>,
    backdrop_close: bool,
    on_close: impl Fn() + Copy + 'static,
    padded: bool,
    panel_content: impl IntoElement,
) -> impl IntoElement {
    view()
        .flex_1()
        .p_5()
        .items_center()
        .justify_center()
        .child(
            view()
                .absolute()
                .inset_0()
                .bg(rgba(0x00000078))
                .test_id("modal-backdrop")
                .when(backdrop_close, |v| v.on_press(on_close)),
        )
        .child(
            view()
                .w_full()
                .max_w(px(max_width))
                .when_some(height, |v, h| v.h(relative(h)))
                .when(height.is_none(), |v| v.max_h(relative(0.92)))
                .bg(surface())
                .border_1()
                .border_color(edge())
                .text_color(ink())
                .rounded(px(if cfg!(target_os = "android") {
                    22.
                } else {
                    CARD_RADIUS
                }))
                .when(padded, |v| v.p_5().gap_3())
                .when(!padded, |v| v.overflow_hidden())
                .child(panel_content),
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::{pages, traffic_plot};

    fn check_svg(label: &str, markup: &str) {
        let drawing = nsh_core::svg::drawing(markup).expect("NSH must support SVG");
        assert!(
            !drawing.ops.is_empty(),
            "{label} produced no drawing commands"
        );
        let pixels = nsh_core::svg::rasterize(markup.as_bytes(), 128).unwrap();
        assert!(
            pixels
                .pixels
                .as_chunks::<4>()
                .0
                .iter()
                .any(|pixel| pixel[3] > 0),
            "{label} is invisible"
        );
    }
    #[test]
    fn collapsed_navigation_is_visible() {
        for (id, label) in pages() {
            check_svg(label, glyph_markup(id));
        }
        check_svg("toggle", TOGGLE);
        check_svg("plus", PLUS);
        check_svg("loader", LOADER);
        check_svg("zap", ZAP);
        check_svg("refresh", REFRESH);
        check_svg("calendar", CALENDAR);
        check_svg("sort", SORT);
        check_svg("eye", EYE);
        check_svg("eye-off", EYE_OFF);
        check_svg("search", SEARCH);
        check_svg("pin", PIN);
        check_svg("check", CHECK);
        check_svg("toast-warn", TOAST_WARN);
        check_svg("toast-success", TOAST_SUCCESS);
        check_svg("toast-error", TOAST_ERROR);
        check_svg("toast-info", TOAST_INFO);
        check_svg("arrow-right", ARROW_RIGHT);
        check_svg("copy", COPY);
        check_svg("clipboard", CLIPBOARD);
        check_svg("download", DOWNLOAD);
        check_svg("sliders", SLIDERS);
        check_svg("empty-subscriptions", EMPTY_SUBSCRIPTIONS);
        check_svg("link", LINK);
        check_svg("unlink", UNLINK);
        check_svg("laptop", LAPTOP);
        check_svg("clock", CLOCK);
        check_svg("app-window", APP_WINDOW);
        check_svg("arrow-down-line", ARROW_DOWN_LINE);
        check_svg("arrow-up-line", ARROW_UP_LINE);
        check_svg("tag", TAG);
        check_svg("message-circle", MESSAGE_CIRCLE);
        check_svg(
            "github",
            &include_str!("../../assets/marks/github.svg").replacen(
                "<svg ",
                "<svg fill=\"currentColor\" ",
                1,
            ),
        );
        check_svg("route", ROUTE);
        check_svg("earth", EARTH);
        check_svg("layers", LAYERS);
        check_svg("star", STAR);
        check_svg("star-filled", STAR_FILLED);
        check_svg("select-cursor", SELECT_CURSOR);
        check_svg("auto-gauge", AUTO_GAUGE);
        check_svg("git-branch", GIT_BRANCH);
        check_svg("split", SPLIT);
        check_svg("chevron-left", CHEVRON_LEFT);
        check_svg("code", CODE);
        check_svg("shield-check", SHIELD_CHECK);
        check_svg("undo", UNDO);
        check_svg("pencil", PENCIL);
        check_svg("align-left", ALIGN_LEFT);
        check_svg("arrow-left-right", ARROW_LEFT_RIGHT);
        check_svg("media-play", MEDIA_PLAY);
        check_svg("lock", LOCK);
        check_svg("map-pin", MAP_PIN);
        check_svg("grip-vertical", GRIP_VERTICAL);
        check_svg("more-horizontal", MORE_HORIZONTAL);
        check_svg("minus", MINUS);
        check_svg("down", CHEVRON_DOWN);
        check_svg("right", CHEVRON_RIGHT);
        check_svg("logo", LOGO);
        check_svg("update-wave", UPDATE_WAVE);
        let logo = nsh_core::svg::rasterize(LOGO.as_bytes(), 128).unwrap();
        assert_eq!(logo.pixels[3], 0, "logo corner must be transparent");
        check_svg("upload", ARROW_UP);
        check_svg("download", ARROW_DOWN);
        #[cfg(not(target_os = "macos"))]
        for (name, icon) in [
            ("minimize", WIN_MINIMIZE),
            ("maximize", WIN_MAXIMIZE),
            ("restore", WIN_RESTORE),
            ("close", WIN_CLOSE),
        ] {
            check_svg(name, icon);
        }
    }
    #[test]
    fn traffic_grid_is_visible() {
        for (samples, window) in [
            (vec![], 60),
            (vec![(0, 0)], 60),
            (vec![(45, 18); 61], 60),
            (vec![(45, 18); 301], 300),
        ] {
            check_svg(
                "plot",
                &traffic_plot(&samples.into(), window, 0x334455, 0x445566, 0x667788),
            );
        }
    }
}
