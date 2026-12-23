//! Shared NSH controls, layout components, and color tokens. No service or network calls here.
use crate::preferences::Page;
use nsh_base::button;
use nsh_core::prelude::*;
use std::sync::atomic::{AtomicU32, Ordering};

mod eye_toggle;
mod power_button;

pub(super) use eye_toggle::eye_toggle_button;
pub(super) use power_button::power_toggle_action;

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

pub(super) const BTN_H: f32 = 34.;
pub(super) const CHIP_RADIUS: f32 = 7.;
pub(super) const CONTROL_RADIUS: f32 = 10.;
pub(super) const SUBCARD_RADIUS: f32 = 13.;
pub(super) const CARD_RADIUS: f32 = 22.;
pub(super) const PILL_RADIUS: f32 = 999.;
pub(super) const DISABLED_OPACITY: f32 = 0.5;
pub(super) const PRESSED_OPACITY: f32 = 0.82;
/// Hover, press and toggle feedback; long enough to see, short enough not to wait on.
pub(super) const MOTION_FAST: f32 = 140.;
/// Content that appears after a page, tab or section change.
pub(super) const MOTION_ENTER: f32 = 180.;
const PRESSED_SCALE: f32 = 0.98;

// Type scale. Five steps tuned for compact desktop hierarchy.
/// Tags, hints and secondary lines under a label.
pub(super) const TEXT_CAPTION: f32 = 11.5;
/// Controls, metadata and table cells.
pub(super) const TEXT_SMALL: f32 = 12.5;
pub(super) const TEXT_BODY: f32 = 13.5;
/// Section and card headings.
pub(super) const TEXT_TITLE: f32 = 15.;
pub(super) const TEXT_PAGE: f32 = 20.;

/// Adaptive palette: NSH switches light and dark values without rebuilding views.
pub(super) fn tone(night: u32, day: u32) -> AdaptiveColor {
    AdaptiveColor::rgb(day, night)
}
fn fixed(hex: u32) -> AdaptiveColor {
    AdaptiveColor::rgb(hex, hex)
}
/// An appearance-aware color with `alpha` applied in both palettes.
pub(super) fn with_alpha(color: AdaptiveColor, alpha: u8) -> AdaptiveColor {
    color.opacity(f32::from(alpha) / 255.)
}
pub(super) fn rail() -> AdaptiveColor {
    backdrop()
}
pub(super) fn backdrop() -> AdaptiveColor {
    tone(0x0b1119, 0xf5f6f9)
}
pub(super) fn surface() -> AdaptiveColor {
    tone(0x162032, 0xffffff)
}
pub(super) fn surface_alt() -> AdaptiveColor {
    tone(0x1e2b42, 0xeef3fa)
}
pub(super) fn control() -> AdaptiveColor {
    tone(0x111928, 0xf5f8fd)
}
pub(super) fn edge() -> AdaptiveColor {
    tone(0x26354d, 0xd4e0ef)
}
pub(super) fn ink() -> AdaptiveColor {
    tone(0xf0f5fc, 0x0f172a)
}
pub(super) fn muted() -> AdaptiveColor {
    tone(0xa9b8cb, 0x526072)
}
pub(super) fn accent() -> AdaptiveColor {
    match custom_accent() {
        Some(rgb) => tone(blend_rgb(rgb, 0xffffff, 0.22), rgb),
        None => tone(0x80b7ff, 0x2563eb),
    }
}
pub(super) fn primary_fill() -> AdaptiveColor {
    match custom_accent() {
        Some(rgb) => tone(blend_rgb(rgb, 0xffffff, 0.08), rgb),
        None => tone(0x498bff, 0x2563eb),
    }
}
pub(super) fn upload_tint() -> AdaptiveColor {
    tone(0x5cc9f5, 0x0b7fa3)
}
pub(super) fn mint() -> AdaptiveColor {
    tone(0x80b7ff, 0x2563eb)
}
pub(super) fn warn_color() -> AdaptiveColor {
    tone(0xeab348, 0xb06a00)
}
pub(super) fn danger_color() -> AdaptiveColor {
    tone(0xf26b72, 0xcf323d)
}
/// Hex values for SVG plots, which redraw on appearance changes themselves.
pub(super) fn edge_hex() -> u32 {
    if dark() { 0x26354d } else { 0xd4e0ef }
}
pub(super) fn accent_hex() -> u32 {
    match custom_accent() {
        Some(rgb) => {
            if dark() {
                blend_rgb(rgb, 0xffffff, 0.22)
            } else {
                rgb
            }
        }
        None => {
            if dark() {
                0x80b7ff
            } else {
                0x2563eb
            }
        }
    }
}
/// Hover fill for anything sitting on a card or control surface.
pub(super) fn hover_fill() -> AdaptiveColor {
    tone(0x263a58, 0xe0ebfd)
}
/// Hover fill for items on the darker sidebar rail.
pub(super) fn rail_hover() -> AdaptiveColor {
    hover_fill()
}
/// Fill and border of a selected or switched-on item.
pub(super) fn selected_fill() -> AdaptiveColor {
    match custom_accent() {
        Some(rgb) => tone(
            blend_rgb(0x162032, rgb, 0.20),
            blend_rgb(0xffffff, rgb, 0.12),
        ),
        None => tone(0x1c3152, 0xe2edff),
    }
}
pub(super) fn selected_edge() -> AdaptiveColor {
    match custom_accent() {
        Some(rgb) => tone(
            blend_rgb(0x162032, rgb, 0.44),
            blend_rgb(0xffffff, rgb, 0.34),
        ),
        None => tone(0x365f98, 0xa3c6fa),
    }
}
pub(super) fn danger_fill() -> AdaptiveColor {
    tone(0xe04855, 0xd93848)
}
fn danger_hover() -> AdaptiveColor {
    tone(0xc73643, 0xba2937)
}
/// Calm gray fill for the Start / inactive power button.
pub(super) fn neutral_fill() -> AdaptiveColor {
    tone(0x3d4b63, 0x64748b)
}
fn neutral_hover() -> AdaptiveColor {
    tone(0x4c5d7a, 0x4f5f75)
}
/// Faint red behind destructive icon buttons such as closing a connection.
pub(super) fn danger_soft() -> AdaptiveColor {
    tone(0x3a2a30, 0xfde8ea)
}
pub(super) fn warn_soft() -> AdaptiveColor {
    tone(0x342f25, 0xfff7e5)
}

pub(super) fn interactive(b: nsh_base::ButtonElement) -> nsh_base::ButtonElement {
    let hover = hover_fill();
    b.cursor_pointer()
        .transition()
        .duration(MOTION_FAST)
        .hover(move |s| s.bg(hover))
        .active(|s| s.opacity(PRESSED_OPACITY).scale(PRESSED_SCALE))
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

pub(super) const LOGO: &str = include_str!("../../icons/icon.svg");
pub(super) const ARROW_UP: &str = include_str!("../../assets/ui/arrow-up.svg");
pub(super) const ARROW_DOWN: &str = CHEVRON_DOWN;
pub(super) const LOADER: &str = include_str!("../../assets/ui/loader-circle.svg");
pub(super) const ZAP: &str = include_str!("../../assets/ui/zap.svg");
pub(super) const SORT: &str = include_str!("../../assets/ui/arrow-up-down.svg");
pub(super) const PIN: &str = include_str!("../../assets/ui/pin.svg");
pub(super) const CHECK: &str = include_str!("../../assets/ui/check.svg");
pub(super) const ARROW_RIGHT: &str = include_str!("../../assets/ui/arrow-right.svg");
pub(super) const COPY: &str = include_str!("../../assets/ui/copy.svg");
pub(super) const EYE: &str = include_str!("../../assets/ui/eye.svg");
pub(super) const EYE_OFF: &str = include_str!("../../assets/ui/eye-off.svg");
pub(super) const MESH_DARK: &str = include_str!("../../assets/ui/mesh-dark.svg");
pub(super) const SUN: &str = include_str!("../../assets/ui/sun.svg");
pub(super) const MOON: &str = include_str!("../../assets/ui/moon.svg");
pub(super) const ORB: &str = include_str!("../../assets/ui/orb.svg");
pub(super) const POWER: &str = include_str!("../../assets/ui/power.svg");
pub(super) const SEARCH: &str = include_str!("../../assets/ui/search.svg");
const PLUS: &str = include_str!("../../assets/ui/plus.svg");
const CHEVRON_DOWN: &str = include_str!("../../assets/ui/chevron-down.svg");
const CHEVRON_RIGHT: &str = include_str!("../../assets/ui/chevron-right.svg");
#[cfg(not(target_os = "macos"))]
pub(super) const WIN_MINIMIZE: &str = include_str!("../../assets/ui/window-minimize.svg");
#[cfg(not(target_os = "macos"))]
pub(super) const WIN_MAXIMIZE: &str = include_str!("../../assets/ui/window-maximize.svg");
#[cfg(not(target_os = "macos"))]
pub(super) const WIN_RESTORE: &str = COPY;
pub(super) const WIN_CLOSE: &str = include_str!("../../assets/ui/window-close.svg");

pub(super) fn chevron(down: bool) -> impl IntoElement {
    let shape = if down { CHEVRON_DOWN } else { CHEVRON_RIGHT };
    svg(nsh_core::element::ImageSrc::svg_markup(shape))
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
        .child(
            svg(nsh_core::element::ImageSrc::svg_markup(PLUS))
                .w(px(16.))
                .h(px(16.)),
        )
}
// rain-ui AppIcon (Hugeicons). Keep only the glyphs used by this client.
const TOGGLE: &str = include_str!("../../assets/ui/panel-left.svg");

fn glyph_markup(id: Page) -> &'static str {
    match id {
        Page::Home => include_str!("../../assets/ui/home.svg"),
        Page::Proxy => include_str!("../../assets/ui/wifi.svg"),
        Page::Files => include_str!("../../assets/ui/rss.svg"),
        Page::Links => include_str!("../../assets/ui/link.svg"),
        Page::Rules => include_str!("../../assets/ui/route.svg"),
        Page::Logs => include_str!("../../assets/ui/scroll-text.svg"),
        Page::Test => include_str!("../../assets/ui/activity.svg"),
        Page::Welcome => include_str!("../../assets/ui/route.svg"),
        Page::Settings => include_str!("../../assets/ui/settings.svg"),
    }
}

pub(super) fn symbol(shape: &'static str, size: f32, color: AdaptiveColor) -> impl IntoElement {
    svg(nsh_core::element::ImageSrc::svg_markup(shape))
        .w(px(size))
        .h(px(size))
        .text_color(color)
}

pub(super) fn glyph(id: Page) -> impl IntoElement {
    svg(nsh_core::element::ImageSrc::svg_markup(glyph_markup(id)))
        .w(px(18.))
        .h(px(18.))
}

const EMOJI_FONT: &str = "Clash Lite Emoji";

/// Registers the bundled emoji font once. Text naming it before then is laid out again when it lands.
pub(super) fn register_emoji_font() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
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
    view().h(px(1.)).w_full().bg(with_alpha(ink(), 32))
}

/// The service is changing state, so its status dot breathes until it settles.
pub(super) fn busy_dot(s: &crate::service::Status) -> bool {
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
                .font_weight(FontWeight::MEDIUM)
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

pub(super) fn toggle_track(active: bool) -> impl IntoElement {
    view()
        .w(px(38.))
        .p(px(3.))
        .flex_row()
        .rounded(px(PILL_RADIUS))
        .bg(if active {
            primary_fill()
        } else {
            with_alpha(fixed(0x94a3b8), 107)
        })
        .transition_colors()
        .duration(MOTION_FAST)
        .child(
            view()
                .h(px(16.))
                .w(px(16.))
                .rounded(px(PILL_RADIUS))
                .bg(rgb(0xffffff))
                .transition_transform()
                .duration(MOTION_FAST)
                .ease_out()
                .translate_x(px(if active { 16. } else { 0. })),
        )
}

// Light surfaces are opaque. Dark surfaces let the background mesh show through.
fn panel_tone(day: u32, night_alpha: u8) -> AdaptiveColor {
    AdaptiveColor {
        light: fixed(day).light,
        dark: with_alpha(fixed(0xffffff), night_alpha).dark,
    }
}

pub(super) fn panel_fill() -> AdaptiveColor {
    panel_tone(0xffffff, 15)
}
pub(super) fn panel_edge() -> AdaptiveColor {
    panel_tone(0xdfe4ec, 31)
}
pub(super) fn tile() -> AdaptiveColor {
    panel_tone(0xf5f7fa, 12)
}
pub(super) fn hairline() -> AdaptiveColor {
    panel_tone(0xe1e6ee, 20)
}

pub(super) fn panel_frame() -> View {
    view()
        .rounded(px(CARD_RADIUS))
        .bg(panel_fill())
        .border_1()
        .border_color(panel_edge())
        .dark(|v| v.shadow_sm())
}

pub(super) fn card(content: impl IntoElement) -> View {
    panel_frame().p_5().child(content)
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
        .p_5()
        .rounded(px(CARD_RADIUS))
        .bg(bg)
        .border_1()
        .border_color(border)
        .child(content)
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
                        .font_weight(FontWeight::SEMIBOLD)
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
        .accessibility_label(crate::i18n::t().common.busy(label))
        .test_id("task-spinner")
        .px_3()
        .h(px(BTN_H))
        .rounded(px(CONTROL_RADIUS))
        .border_1()
        .border_color(if primary { fill } else { edge() })
        .bg(fill)
        .text_size(px(TEXT_SMALL))
        .text_color(if primary { fixed(0xffffff) } else { accent() })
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
                .child(
                    svg(nsh_core::element::ImageSrc::svg_markup(LOADER))
                        .w(px(17.))
                        .h(px(17.))
                        .animate_spin(),
                ),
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
        .rounded(px(PILL_RADIUS))
        .border_1()
        .border_color(with_alpha(accent(), 50))
        .bg(with_alpha(accent(), 18))
        .text_color(accent())
        .text_size(px(TEXT_SMALL))
        .transition()
        .duration(MOTION_FAST)
        .child(text(label.to_owned()).font_weight(FontWeight::MEDIUM));
    if !enabled {
        return b.opacity(DISABLED_OPACITY);
    }
    if label == crate::i18n::t().common.stop {
        danger_style(b)
    } else if label == crate::i18n::t().common.start {
        neutral_style(b)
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
    let hover = tone(0x4592ff, 0x185bc9);
    b.cursor_pointer()
        .bg(fill)
        .border_color(fill)
        .text_color(rgb(0xffffff))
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
    let fill = danger_fill();
    let hover = danger_hover();
    b.cursor_pointer()
        .bg(fill)
        .border_color(fill)
        .text_color(rgb(0xffffff))
        .hover(move |s| s.bg(hover).border_color(hover))
        .active(|s| s.opacity(PRESSED_OPACITY).scale(PRESSED_SCALE))
}

fn neutral_style(b: nsh_base::ButtonElement) -> nsh_base::ButtonElement {
    let fill = neutral_fill();
    let hover = neutral_hover();
    b.cursor_pointer()
        .bg(fill)
        .border_color(fill)
        .text_color(rgb(0xffffff))
        .hover(move |s| s.bg(hover).border_color(hover))
        .active(|s| s.opacity(PRESSED_OPACITY).scale(PRESSED_SCALE))
}

pub(super) fn compact(
    label: &str,
    enabled: bool,
    press: impl Fn() + 'static,
) -> nsh_base::ButtonElement {
    action(label, enabled, press)
}

pub(super) fn card_action(
    label: impl Into<String>,
    enabled: bool,
    with_chevron: bool,
    press: impl Fn() + 'static,
) -> nsh_base::ButtonElement {
    let label = label.into();
    button()
        .disabled(!enabled)
        .on_press(press)
        .flex_row()
        .items_center()
        .gap(px(3.))
        .h(px(26.))
        .px(px(10.))
        .rounded(px(PILL_RADIUS))
        .border_1()
        .border_color(with_alpha(accent(), 32))
        .bg(with_alpha(accent(), if dark() { 26 } else { 15 }))
        .text_size(px(TEXT_CAPTION))
        .text_color(if enabled { accent() } else { muted() })
        .when(enabled, |b| {
            b.cursor_pointer()
                .transition()
                .duration(MOTION_FAST)
                .hover(|s| s.bg(with_alpha(accent(), 44)))
                .active(|s| s.opacity(PRESSED_OPACITY))
        })
        .when(!enabled, |b| b.opacity(DISABLED_OPACITY))
        .child(
            text(label)
                .number_of_lines(1)
                .font_weight(FontWeight::MEDIUM),
        )
        .when(with_chevron, |b| {
            b.child(symbol(ARROW_RIGHT, 12., accent()))
        })
}

pub(super) fn toolbar_action(
    label: &str,
    enabled: bool,
    press: impl Fn() + 'static,
) -> nsh_base::ButtonElement {
    card_action(label, enabled, false, press)
        .h(px(BTN_H))
        .px(px(12.))
        .text_size(px(TEXT_SMALL))
}

pub(super) fn segmented_bar(children: Vec<AnyElement>) -> View {
    let mut bar = view()
        .flex_row()
        .flex_wrap()
        .max_w_full()
        .min_w(px(0.))
        .items_center()
        .gap(px(2.))
        .p(px(4.))
        .rounded(px(PILL_RADIUS))
        .bg(panel_fill())
        .border_1()
        .border_color(panel_edge())
        .dark(|v| v.shadow_sm());
    for child in children {
        bar = bar.child(child);
    }
    bar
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
    segment_control(active, enabled, press)
        .when_some(icon, |b, icon| b.child(icon))
        .child(
            text(label.to_owned())
                .number_of_lines(1)
                .font_weight(if active {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::MEDIUM
                }),
        )
}

pub(super) fn segment_control(
    active: bool,
    enabled: bool,
    press: impl Fn() + 'static,
) -> nsh_base::ButtonElement {
    let hover = hover_fill();
    button()
        .disabled(!enabled)
        .on_press(press)
        .flex_row()
        .gap(px(5.))
        .items_center()
        .justify_center()
        .min_w(px(54.))
        .px(px(15.))
        .h(px(28.))
        .rounded(px(PILL_RADIUS))
        .text_size(px(12.5))
        .text_color(if active { ink() } else { muted() })
        .transition()
        .duration(MOTION_FAST)
        .when(active, |b| {
            b.bg(panel_tone(0xe6efff, 26)).dark(|b| b.shadow_sm())
        })
        .when(!enabled, |b| b.opacity(DISABLED_OPACITY))
        .when(enabled, |b| b.cursor_pointer())
        .when(enabled && !active, |b| {
            b.hover(move |s| s.bg(hover).text_color(ink()))
                .active(|s| s.opacity(PRESSED_OPACITY))
        })
}

pub(super) fn top_sidebar_toggle(
    small: bool,
    enabled: bool,
    on_press: impl Fn() + 'static,
) -> impl IntoElement {
    let hint = if small {
        crate::i18n::t().nav.expand
    } else {
        crate::i18n::t().nav.collapse
    };
    let hover = rail_hover();
    let b = button()
        .test_id("sidebar-toggle")
        .disabled(!enabled)
        .accessibility_label(hint)
        .on_press(on_press)
        .w(px(28.))
        .h(px(28.))
        .items_center()
        .justify_center()
        .rounded(px(CONTROL_RADIUS))
        .text_color(muted())
        .child(
            svg(nsh_core::element::ImageSrc::svg_markup(TOGGLE))
                .w(px(16.))
                .h(px(16.)),
        );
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

pub(super) fn nav_button(
    id: Page,
    label: &'static str,
    selected: bool,
    small: bool,
    press: impl Fn() + 'static,
) -> impl IntoElement {
    nav_action(glyph_markup(id), label, selected, small, press)
        .when(id == Page::Settings, |b| b.test_id("nav-settings"))
}

pub(super) fn nav_action(
    icon: &'static str,
    label: &'static str,
    selected: bool,
    small: bool,
    press: impl Fn() + 'static,
) -> nsh_base::ButtonElement {
    let base = if selected {
        panel_tone(0xe8f0ff, 15)
    } else {
        surface().opacity(0.)
    };
    let hover = rail_hover();
    button()
        .on_press(press)
        .accessibility_label(label)
        .cursor_pointer()
        .when(small, |b| {
            b.w(px(50.))
                .h(px(50.))
                .gap(px(3.))
                .self_center()
                .rounded(px(15.))
        })
        .when(!small, |b| {
            b.flex_row()
                .gap_3()
                .px_3()
                .h(px(40.))
                .rounded(px(SUBCARD_RADIUS))
        })
        .items_center()
        .justify_center()
        .border_1()
        .border_color(if selected {
            panel_edge()
        } else {
            surface().opacity(0.)
        })
        .bg(base)
        .when(selected, |b| b.dark(|s| s.shadow_sm()))
        .transition()
        .duration(MOTION_FAST)
        .text_color(if selected { accent() } else { muted() })
        .when(!selected, |b| {
            b.hover(move |s| s.bg(hover).text_color(ink()))
                .active(|s| s.opacity(PRESSED_OPACITY))
        })
        .child(
            view()
                .text_color(if selected { accent() } else { muted() })
                .child(
                    svg(nsh_core::element::ImageSrc::svg_markup(icon))
                        .w(px(18.))
                        .h(px(18.)),
                ),
        )
        .when(small, |v| {
            v.child(
                text(label)
                    .max_w(px(48.))
                    .number_of_lines(1)
                    .text_size(px(10.5))
                    .font_weight(if selected {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::MEDIUM
                    })
                    .text_color(if selected { accent() } else { muted() }),
            )
        })
        .when(!small, |v| {
            v.child(
                text(label)
                    .w(px(76.))
                    .number_of_lines(1)
                    .text_color(if selected { ink() } else { muted() })
                    .font_weight(if selected {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::MEDIUM
                    }),
            )
        })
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
            crate::i18n::t().common.on
        } else {
            crate::i18n::t().common.off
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
        .min_w(px(190.))
        .min_h(px(63.))
        .px(px(15.))
        .py(px(13.))
        .gap_3()
        .items_center()
        .bg(if active {
            if dark() {
                with_alpha(accent(), 33)
            } else {
                fixed(0xeaf3ff)
            }
        } else {
            tile()
        })
        .border_1()
        .border_color(if active {
            with_alpha(accent(), 72)
        } else {
            hairline()
        })
        .rounded(px(15.))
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
                        .font_weight(FontWeight::SEMIBOLD),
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
    style: crate::preferences::ProxySwitchStyle,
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
    use crate::preferences::ProxySwitchStyle;
    let b = button()
        .test_id(id)
        .accessibility_label(label)
        .disabled(!enabled)
        .when(!enabled, |b| b.opacity(DISABLED_OPACITY))
        .when_some(tip, |b, help| b.tooltip(setting_tip(help)))
        .transition()
        .duration(MOTION_FAST);
    let icon_color = if active { accent() } else { muted() };
    let named = |label: &'static str| {
        text(label)
            .number_of_lines(1)
            .text_size(px(TEXT_BODY))
            .font_weight(FontWeight::SEMIBOLD)
    };
    let caption = |value: &'static str, color: AdaptiveColor| {
        text(value)
            .number_of_lines(1)
            .text_size(px(TEXT_CAPTION))
            .text_color(color)
    };
    match style {
        ProxySwitchStyle::Standard => b
            .flex_row()
            .flex_1()
            .min_w(px(160.))
            .justify_between()
            .border_1()
            .border_color(if active {
                with_alpha(accent(), 64)
            } else {
                hairline()
            })
            .bg(if active {
                with_alpha(accent(), 30)
            } else {
                tile()
            })
            .items_center()
            .gap_3()
            .px(px(10.))
            .py(px(6.))
            .min_h(px(54.))
            .rounded(px(15.))
            .when(enabled, interactive)
            .child(
                view()
                    .gap(px(1.))
                    .child(named(label))
                    .when_some(note, |v, note| v.child(caption(note, muted()))),
            )
            .child(toggle_track(active)),
        ProxySwitchStyle::Compact => {
            return switch_tile(
                None,
                label,
                note.unwrap_or(detail),
                active,
                enabled,
                tip,
                press,
            )
            .test_id(id)
            .accessibility_label(label);
        }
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
    }
    .on_press(press)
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

pub(super) fn setting_nav(label: &'static str, press: impl Fn() + 'static) -> impl IntoElement {
    row_button(true)
        .on_press(press)
        .child(text(label))
        .child(view().flex_1())
        .child(chevron(false))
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

pub(super) fn dropdown(label: impl Fn() -> String + 'static) -> nsh_base::SelectElement {
    let hover = hover_fill();
    nsh_base::select()
        .trigger(
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .px_3()
                .h(px(BTN_H))
                .rounded(px(PILL_RADIUS))
                .border_1()
                .border_color(hairline())
                .bg(tile())
                .cursor_pointer()
                .hover(move |s| s.bg(hover))
                .child(view().flex_1().overflow_hidden().child(dynamic(move || {
                    text(label()).number_of_lines(1).text_color(ink())
                })))
                .child(chevron(true)),
        )
        .popup_style(|s| {
            s.bg(surface())
                .border_1()
                .border_color(edge())
                .rounded(px(CONTROL_RADIUS))
                .p_1()
                .max_h(px(290.))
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
                .h(px(34.))
                .justify_center()
                .px_2()
                .cursor_pointer()
                .rounded(px(CHIP_RADIUS))
                .hover(move |s| s.bg(hover))
                .child(text(e.title.clone()).text_color(ink()).number_of_lines(1))
        })
        .empty(text(crate::i18n::t().common.no_match).text_color(muted()))
}

pub(super) fn field(value: Signal<String>, hint: &'static str) -> impl IntoElement {
    nsh_base::input()
        .value(move || value.get())
        .on_change(move |v: &str| value.set(v.to_owned()))
        .placeholder(hint)
        .flex_1()
        .h(px(BTN_H))
        .rounded(px(PILL_RADIUS))
        .border_1()
        .border_color(hairline())
        .bg(tile())
        .px_3()
}

pub(super) fn field_submit(
    value: Signal<String>,
    hint: &'static str,
    on_submit: impl Fn() + 'static,
) -> impl IntoElement {
    nsh_base::input()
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
        .rounded(px(PILL_RADIUS))
        .border_1()
        .border_color(hairline())
        .bg(tile())
        .px_3()
}

pub(super) fn masked_field(value: Signal<String>, hint: &'static str) -> impl IntoElement {
    nsh_base::input()
        .masked(true)
        .value(move || value.get())
        .on_change(move |v: &str| value.set(v.to_owned()))
        .placeholder(hint)
        .flex_1()
        .min_w(px(180.))
        .h(px(BTN_H))
        .rounded(px(PILL_RADIUS))
        .border_1()
        .border_color(hairline())
        .bg(tile())
        .px_3()
}

pub(super) fn masked_field_submit(
    value: Signal<String>,
    hint: &'static str,
    on_submit: impl Fn() + 'static,
) -> impl IntoElement {
    nsh_base::input()
        .masked(true)
        .value(move || value.get())
        .on_change(move |v: &str| value.set(v.to_owned()))
        .on_key_press(move |k: &str| {
            if k == "Enter" {
                on_submit();
            }
        })
        .placeholder(hint)
        .flex_1()
        .min_w(px(180.))
        .h(px(BTN_H))
        .rounded(px(PILL_RADIUS))
        .border_1()
        .border_color(hairline())
        .bg(tile())
        .px_3()
}

pub(super) fn menu_item(
    label: &'static str,
    enabled: bool,
    on_select: impl Fn() + 'static,
) -> impl IntoElement {
    let hover = hover_fill();
    nsh_base::menu_item()
        .disabled(!enabled)
        .on_select(on_select)
        .h(px(30.))
        .px_2()
        .rounded(px(CHIP_RADIUS))
        .flex_row()
        .items_center()
        .text_size(px(TEXT_SMALL))
        .text_color(if enabled { ink() } else { muted() })
        .when(!enabled, |m| m.opacity(DISABLED_OPACITY))
        .when(enabled, move |m| {
            m.cursor_pointer().hover(move |s| s.bg(hover))
        })
        .child(text(label).number_of_lines(1))
}

pub(super) fn menu_separator() -> impl IntoElement {
    nsh_base::menu_separator().h(px(1.)).my_1().bg(edge())
}

pub(super) fn search_field(
    value: Signal<String>,
    page: Signal<usize>,
    hint: &'static str,
) -> impl IntoElement {
    nsh_base::input()
        .value(move || value.get())
        .on_change(move |q: &str| {
            value.set(q.to_owned());
            page.set(0);
        })
        .placeholder(hint)
        .min_w(px(110.))
        .flex_1()
        .h(px(BTN_H))
        .rounded(px(PILL_RADIUS))
        .border_1()
        .border_color(hairline())
        .bg(tile())
        .px_3()
}

pub(super) fn modal_shell(
    max_width: f32,
    height: Option<f32>,
    escape_close: bool,
    on_close: impl Fn() + Copy + 'static,
    panel_content: impl IntoElement,
) -> impl IntoElement {
    nsh_core::element::modal()
        .animation(if reduce_motion() {
            nsh_core::ModalAnimation::None
        } else {
            nsh_core::ModalAnimation::Fade
        })
        .on_close(on_close)
        .close_on_escape(escape_close)
        .child(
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
                        .when(escape_close, |v| v.on_press(on_close)),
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
                        .rounded(px(CARD_RADIUS))
                        .p_5()
                        .gap_3()
                        .child(panel_content),
                ),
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
        check_svg("mesh-dark", MESH_DARK);
        check_svg("sun", SUN);
        check_svg("moon", MOON);
        check_svg("orb", ORB);
        check_svg("sort", SORT);
        check_svg("eye", EYE);
        check_svg("eye-off", EYE_OFF);
        check_svg("power", POWER);
        check_svg("search", SEARCH);
        check_svg("pin", PIN);
        check_svg("check", CHECK);
        check_svg("arrow-right", ARROW_RIGHT);
        check_svg("copy", COPY);
        check_svg("down", CHEVRON_DOWN);
        check_svg("right", CHEVRON_RIGHT);
        check_svg("logo", LOGO);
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
