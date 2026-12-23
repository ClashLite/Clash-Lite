//! Shared NSH controls, layout components, and color tokens. No service or network calls here.
use crate::preferences::Page;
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

pub(super) const BTN_H: f32 = 32.;
pub(super) const CHIP_RADIUS: f32 = 6.;
pub(super) const CONTROL_RADIUS: f32 = 8.;
pub(super) const SUBCARD_RADIUS: f32 = 10.;
pub(super) const CARD_RADIUS: f32 = 12.;
pub(super) const PILL_RADIUS: f32 = 999.;
pub(super) const DISABLED_OPACITY: f32 = 0.5;
pub(super) const PRESSED_OPACITY: f32 = 0.82;
pub(super) use super::motion::{
    MOTION_CONTROL, MOTION_PAGE, MOTION_PANEL, MOTION_SHEET, MOTION_TAP, MOTION_TOAST,
    MotionTrack, PRESSED_SCALE, STAGGER_STEP, ease_out_expo, follow_progress, spring_once,
    stagger_progress,
};
/// Hover, press and toggle feedback; long enough to see, short enough not to wait on.
pub(super) const MOTION_FAST: f32 = MOTION_TAP;
/// Content that appears after a page, tab or section change.
pub(super) const MOTION_ENTER: f32 = MOTION_PAGE;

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
pub(super) fn accent() -> AdaptiveColor {
    match custom_accent() {
        Some(rgb) => tone(blend_rgb(rgb, 0xffffff, 0.22), rgb),
        None => tone(0x53a6ff, 0x146cd6),
    }
}
pub(super) fn primary_fill() -> AdaptiveColor {
    match custom_accent() {
        Some(rgb) => tone(blend_rgb(rgb, 0xffffff, 0.08), rgb),
        None => tone(0x1f87f5, 0x1677e6),
    }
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
pub(super) const SEARCH: &str = include_str!("../../assets/ui/search.svg");
const PLUS: &str = include_str!("../../assets/ui/plus.svg");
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
    view().h(px(1.)).w_full().bg(edge())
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
            tone(0x383b42, 0xcad0da)
        })
        .transition_colors()
        .duration(MOTION_CONTROL)
        .child(
            view()
                .h(px(16.))
                .w(px(16.))
                .rounded(px(PILL_RADIUS))
                .bg(rgb(0xffffff))
                .transition_transform()
                .duration(MOTION_CONTROL)
                .ease_out()
                .translate_x(px(if active { 16. } else { 0. })),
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
        .p_4()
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
    if label == crate::i18n::t().common.stop {
        danger_style(b)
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
    let hover = tone(0x3695f8, 0x1266c7);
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
    b.cursor_pointer()
        .bg(danger_fill())
        .border_color(danger_fill())
        .text_color(rgb(0xffffff))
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

pub(super) fn segmented_bar(children: Vec<AnyElement>) -> impl IntoElement {
    let mut bar = view()
        .flex_row()
        .flex_wrap()
        .max_w_full()
        .min_w(px(0.))
        .items_center()
        .gap(px(2.))
        .p(px(2.))
        .rounded(px(CONTROL_RADIUS))
        .bg(control())
        .border_1()
        .border_color(edge());
    for child in children {
        bar = bar.child(child);
    }
    bar
}

/// Shared sliding pill geometry tracker keyed by control ID so the indicator
/// glides and springs from the previous selection even when a dynamic closure
/// rebuilds the segmented bar.
pub(super) fn recall_pill_slot(key: &str) -> Option<(f32, f32)> {
    use std::cell::RefCell;
    use std::collections::HashMap;
    thread_local! {
        static SLOTS: RefCell<HashMap<String, (f32, f32)>> = RefCell::new(HashMap::new());
    }
    SLOTS.with_borrow(|m| m.get(key).copied())
}

pub(super) fn store_pill_slot(key: &str, left: f32, width: f32) {
    use std::cell::RefCell;
    use std::collections::HashMap;
    thread_local! {
        static SLOTS: RefCell<HashMap<String, (f32, f32)>> = RefCell::new(HashMap::new());
    }
    SLOTS.with_borrow_mut(|m| {
        m.insert(key.to_owned(), (left, width));
    });
}

/// One-line sliding segmented bar: measures each button's own width via
/// `on_layout` and animates a single shared accent pill underneath with a
/// restrained spring overshoot. Zero extra timers when settled.
pub(super) struct SegmentSpec {
    pub label: String,
    pub icon: Option<AnyElement>,
    pub active: bool,
    pub enabled: bool,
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
            press: Box::new(press),
        }
    }

    pub(super) fn icon(mut self, icon: Option<AnyElement>) -> Self {
        self.icon = icon;
        self
    }
}

pub(super) fn sliding_segmented(
    key: &'static str,
    items: Vec<SegmentSpec>,
) -> impl IntoElement {
    let count = items.len();
    let active_idx = items.iter().position(|it| it.active);
    let widths = signal(vec![0.0_f32; count]);
    let prev = recall_pill_slot(key);
    let track = MotionTrack::new(MOTION_CONTROL);
    let from_slot = signal(prev);
    let target_slot = signal(prev);
    let pill_started = signal(false);

    let mut row = view().flex_row().items_center().gap(px(2.));
    for (idx, item) in items.into_iter().enumerate() {
        let has_icon = item.icon.is_some();
        let active = item.active;
        let enabled = item.enabled;
        let b = button()
            .disabled(!enabled)
            .on_press(item.press)
            .on_layout(move |frame: &nsh_core::Bounds<nsh_core::Points>| {
                let w = frame.size.width.0;
                if w <= 0. {
                    return;
                }
                let mut cur = widths.get_untracked();
                if idx < cur.len() && (cur[idx] - w).abs() > 0.5 {
                    cur[idx] = w;
                    widths.set(cur.clone());
                }
                if active && cur.iter().all(|&x| x > 0.) {
                    let left: f32 = 2. + cur[..idx].iter().sum::<f32>() + (idx as f32) * 2.;
                    let next = (left, w);
                    let last = target_slot.get_untracked();
                    if last.is_none_or(|(lx, lw)| (lx - left).abs() > 0.5 || (lw - w).abs() > 0.5) {
                        if let Some(old) = recall_pill_slot(key) {
                            if (old.0 - left).abs() > 0.5 || (old.1 - w).abs() > 0.5 {
                                from_slot.set(Some(old));
                                target_slot.set(Some(next));
                                if !pill_started.get_untracked() {
                                    pill_started.set(true);
                                    track.trigger(MOTION_CONTROL);
                                }
                            } else {
                                from_slot.set(Some(next));
                                target_slot.set(Some(next));
                            }
                        } else {
                            from_slot.set(Some(next));
                            target_slot.set(Some(next));
                        }
                        store_pill_slot(key, left, w);
                    }
                }
            })
            .px(px(if has_icon { 10. } else { 12. }))
            .h(px(BTN_H - 6.))
            .items_center()
            .justify_center()
            .rounded(px(CONTROL_RADIUS - 2.))
            .text_size(px(TEXT_SMALL))
            .transition_colors()
            .duration(MOTION_CONTROL)
            .flex_row()
            .gap(px(if has_icon { 6. } else { 8. }))
            .when_some(item.icon, |b, icon| b.child(icon))
            .child(text(item.label).font_weight(if active {
                FontWeight::SEMIBOLD
            } else {
                FontWeight::MEDIUM
            }));
        let b = if !enabled {
            b.opacity(DISABLED_OPACITY)
                .text_color(if active { accent() } else { muted() })
        } else if active {
            b.cursor_pointer()
                .text_color(accent())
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

    let pill = view()
        .absolute()
        .top(px(2.))
        .h(px(BTN_H - 6.))
        .rounded(px(CONTROL_RADIUS - 2.))
        .bg(selected_fill())
        .pointer_events(PointerEvents::None)
        .opacity(move || {
            if active_idx.is_some() && target_slot.get().is_some() {
                1.
            } else {
                0.
            }
        })
        .left(move || {
            let Some((tx, _)) = target_slot.get() else {
                return px(2.);
            };
            let (fx, _) = from_slot.get().unwrap_or((tx, 0.));
            let p = (track.elapsed() / MOTION_CONTROL).clamp(0., 1.);
            px(fx + (tx - fx) * spring_once(p))
        })
        .w(move || {
            let Some((_, tw)) = target_slot.get() else {
                return px(0.);
            };
            let (_, fw) = from_slot.get().unwrap_or((0., tw));
            let p = (track.elapsed() / MOTION_CONTROL).clamp(0., 1.);
            px((fw + (tw - fw) * ease_out_expo(p)).max(0.))
        });

    view()
        .flex_row()
        .max_w_full()
        .min_w(px(0.))
        .items_center()
        .p(px(2.))
        .rounded(px(CONTROL_RADIUS))
        .bg(control())
        .border_1()
        .border_color(edge())
        .child(pill)
        .child(row)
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
        .rounded(px(CONTROL_RADIUS - 2.))
        .text_size(px(TEXT_SMALL))
        .transition()
        .duration(MOTION_CONTROL)
        .flex_row()
        .gap(px(if has_icon { 6. } else { 8. }))
        .when_some(icon, |b, icon| b.child(icon))
        .child(text(label.to_owned()).font_weight(if active {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::MEDIUM
        }));
    if !enabled {
        return b
            .opacity(DISABLED_OPACITY)
            .text_color(if active { accent() } else { muted() });
    }
    if active {
        b.cursor_pointer()
            .bg(selected_fill())
            .text_color(accent())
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
    let base = if selected { selected_fill() } else { rail() };
    let hover = rail_hover();
    button()
        .when(id == Page::Settings, |b| b.test_id("nav-settings"))
        .on_press(press)
        .accessibility_label(label)
        .cursor_pointer()
        .flex_row()
        .items_center()
        .justify_center()
        .gap_3()
        .when(!small, |v| v.px_3())
        .h(px(38.))
        .rounded(px(SUBCARD_RADIUS))
        .bg(base)
        .transition()
        .duration(MOTION_FAST)
        .text_color(if selected { ink() } else { muted() })
        .when(!selected, |b| {
            b.hover(move |s| s.bg(hover).text_color(ink()))
                .active(|s| s.opacity(PRESSED_OPACITY))
        })
        .child(
            view()
                .text_color(if selected { accent() } else { muted() })
                .child(glyph(id)),
        )
        .when(!small, |v| {
            v.child(
                text(label)
                    .w(px(82.))
                    .number_of_lines(1)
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
            .font_weight(FontWeight::SEMIBOLD)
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
            .bg(if active { selected_fill() } else { surface() })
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
                .rounded(px(CONTROL_RADIUS))
                .border_1()
                .border_color(edge())
                .bg(control())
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
        .rounded(px(CONTROL_RADIUS))
        .border_1()
        .border_color(edge())
        .bg(control())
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
        .rounded(px(CONTROL_RADIUS))
        .border_1()
        .border_color(edge())
        .bg(control())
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
        .rounded(px(CONTROL_RADIUS))
        .border_1()
        .border_color(edge())
        .bg(control())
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
    let total_ms = if max_width >= 600. || height.is_some() {
        MOTION_SHEET
    } else {
        MOTION_PANEL
    };
    let track = MotionTrack::new(0.);
    track.trigger(total_ms);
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
                        .opacity(move || {
                            let p = (track.elapsed() / (total_ms * 0.45).max(1.)).clamp(0., 1.);
                            p.powf(0.75)
                        })
                        .scale(move || {
                            let p = (track.elapsed() / total_ms.max(1.)).clamp(0., 1.);
                            0.94 + 0.06 * spring_once(p)
                        })
                        .translate_y(move || {
                            let p = (track.elapsed() / total_ms.max(1.)).clamp(0., 1.);
                            px(14. * (1. - ease_out_expo(p)))
                        })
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
        check_svg("sort", SORT);
        check_svg("eye", EYE);
        check_svg("eye-off", EYE_OFF);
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
