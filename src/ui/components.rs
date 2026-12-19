//! Shared NSH controls, layout components, and color tokens. No service or network calls here.
use crate::preferences::Page;
use nsh_base::button;
use nsh_core::prelude::*;

pub(super) const BTN_H: f32 = 32.;
pub(super) const CHIP_RADIUS: f32 = 6.;
pub(super) const CONTROL_RADIUS: f32 = 8.;
pub(super) const SUBCARD_RADIUS: f32 = 10.;
pub(super) const CARD_RADIUS: f32 = 12.;
pub(super) const PILL_RADIUS: f32 = 999.;
pub(super) const ICON_BADGE_SIZE: f32 = 38.;
pub(super) const DISABLED_OPACITY: f32 = 0.5;
pub(super) const PRESSED_OPACITY: f32 = 0.82;
/// Hover, press and toggle feedback; long enough to see, short enough not to wait on.
pub(super) const MOTION_FAST: f32 = 140.;
/// Content that appears after a page, tab or section change.
pub(super) const MOTION_ENTER: f32 = 180.;
const PRESSED_SCALE: f32 = 0.98;

// Type scale. Five steps, each a clear jump from the next, so hierarchy reads at a glance.
/// Tags, hints and secondary lines under a label.
pub(super) const TEXT_CAPTION: f32 = 12.;
/// Controls, metadata and table cells.
pub(super) const TEXT_SMALL: f32 = 13.;
pub(super) const TEXT_BODY: f32 = 14.;
/// Section and card headings.
pub(super) const TEXT_TITLE: f32 = 15.;
pub(super) const TEXT_PAGE: f32 = 20.;

pub(super) fn tone(night: u32, day: u32) -> u32 {
    if dark() { night } else { day }
}
pub(super) fn rail() -> u32 {
    tone(0x16171d, 0xf2f4f8)
}
pub(super) fn backdrop() -> u32 {
    tone(0x1c1e26, 0xf7f8fc)
}
pub(super) fn surface() -> u32 {
    tone(0x232631, 0xffffff)
}
pub(super) fn surface_alt() -> u32 {
    tone(0x2a2e3b, 0xf4f6fb)
}
pub(super) fn control() -> u32 {
    tone(0x181a21, 0xf8f9fc)
}
pub(super) fn edge() -> u32 {
    tone(0x323644, 0xe3e7f0)
}
pub(super) fn ink() -> u32 {
    tone(0xf3f5f9, 0x1a1d26)
}
pub(super) fn muted() -> u32 {
    tone(0xb4bacb, 0x4a5060)
}
pub(super) fn accent() -> u32 {
    tone(0x7aa6ff, 0x2f63d0)
}
fn primary_fill() -> u32 {
    tone(0x4b83f2, 0x2f63d0)
}
pub(super) fn upload_tint() -> u32 {
    tone(0x57c6ff, 0x06769c)
}
pub(super) fn mint() -> u32 {
    tone(0x3dd9ad, 0x0c8566)
}
pub(super) fn warn_color() -> u32 {
    tone(0xffc857, 0xb26b00)
}
pub(super) fn danger_color() -> u32 {
    tone(0xff7b7b, 0xc9353f)
}
/// Hover fill for anything sitting on a card or control surface.
pub(super) fn hover_fill() -> u32 {
    tone(0x303443, 0xeef3fd)
}
/// Hover fill for items on the darker sidebar rail.
pub(super) fn rail_hover() -> u32 {
    tone(0x252834, 0xe9edf5)
}
/// Fill and border of a selected or switched-on item.
pub(super) fn selected_fill() -> u32 {
    tone(0x263552, 0xe8efff)
}
pub(super) fn selected_edge() -> u32 {
    tone(0x3a5485, 0xc0d2fa)
}
pub(super) fn danger_fill() -> u32 {
    0xc73742
}
fn danger_hover() -> u32 {
    0xab2432
}
/// Faint red behind destructive icon buttons such as closing a connection.
pub(super) fn danger_soft() -> u32 {
    tone(0x3a2a30, 0xfde8ea)
}
pub(super) fn warn_soft() -> u32 {
    tone(0x342f25, 0xfff7e5)
}
pub(super) fn warn_edge() -> u32 {
    tone(0x6a5a2d, 0xf0d79c)
}

pub(super) fn interactive(b: nsh_base::ButtonElement) -> nsh_base::ButtonElement {
    let hover = hover_fill();
    b.cursor_pointer()
        .transition()
        .duration(MOTION_FAST)
        .hover(move |s| s.bg(rgb(hover)))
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
pub(super) const ARROW_DOWN: &str = include_str!("../../assets/ui/arrow-down.svg");
const LOADER: &str = include_str!("../../assets/ui/loader-circle.svg");
const PLUS: &str = include_str!("../../assets/ui/plus.svg");
const CHEVRON_DOWN: &str = include_str!("../../assets/ui/chevron-down.svg");
const CHEVRON_RIGHT: &str = include_str!("../../assets/ui/chevron-right.svg");
#[cfg(not(target_os = "macos"))]
pub(super) const WIN_MINIMIZE: &str = include_str!("../../assets/ui/window-minimize.svg");
#[cfg(not(target_os = "macos"))]
pub(super) const WIN_MAXIMIZE: &str = include_str!("../../assets/ui/window-maximize.svg");
#[cfg(not(target_os = "macos"))]
pub(super) const WIN_RESTORE: &str = include_str!("../../assets/ui/window-restore.svg");
pub(super) const WIN_CLOSE: &str = include_str!("../../assets/ui/window-close.svg");

pub(super) fn chevron(down: bool) -> impl IntoElement {
    let shape = if down { CHEVRON_DOWN } else { CHEVRON_RIGHT };
    svg(nsh_core::element::ImageSrc::svg_markup(shape))
        .w(px(16.))
        .h(px(16.))
        .text_color(rgb(muted()))
}

pub(super) fn add_button(enabled: bool, press: impl Fn() + 'static) -> nsh_base::ButtonElement {
    let hover = tone(0x354e7a, 0xd6e5ff);
    button()
        .w(px(28.))
        .h(px(28.))
        .rounded(px(CHIP_RADIUS))
        .items_center()
        .justify_center()
        .bg(rgb(selected_fill()))
        .text_color(rgb(accent()))
        .disabled(!enabled)
        .when(!enabled, |b| b.opacity(DISABLED_OPACITY))
        .when(enabled, |b| {
            b.cursor_pointer()
                .hover(move |s| s.bg(rgb(hover)))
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
        Page::Settings => include_str!("../../assets/ui/settings.svg"),
    }
}

pub(super) fn symbol(shape: &'static str, size: f32, color: u32) -> impl IntoElement {
    svg(nsh_core::element::ImageSrc::svg_markup(shape))
        .w(px(size))
        .h(px(size))
        .text_color(rgb(color))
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

pub(super) fn divider() -> impl IntoElement {
    view().h(px(1.)).w_full().bg(rgb(edge()))
}

/// The service is changing state, so its status dot breathes until it settles.
pub(super) fn busy_dot(s: &crate::service::Status) -> bool {
    s.phase == crate::ui::Phase::Starting
        || s.library.busy
        || s.proxy_authorizing
        || s.tun_authorizing
}

pub(super) fn status_dot(color: u32, size: f32) -> View {
    view()
        .w(px(size))
        .h(px(size))
        .rounded(px(size / 2.))
        .bg(rgb(color))
}

pub(super) fn status_badge(label: String, color: u32, with_dot: bool) -> impl IntoElement {
    view()
        .flex_row()
        .items_center()
        .gap(px(6.))
        .px(px(10.))
        .py(px(4.))
        .rounded(px(PILL_RADIUS))
        .bg(rgba((color << 8) | 28))
        .when(with_dot, |v| v.child(status_dot(color, 7.)))
        .child(
            text(label)
                .text_size(px(TEXT_CAPTION))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(color)),
        )
}

/// A small label for a kind or a value, quieter than a status badge.
pub(super) fn tag(label: impl Into<String>, color: u32) -> impl IntoElement {
    text(label.into())
        .number_of_lines(1)
        .px(px(6.))
        .py(px(1.))
        .rounded(px(CHIP_RADIUS))
        .bg(rgba((color << 8) | 0x24))
        .text_color(rgb(color))
        .text_size(px(TEXT_CAPTION))
        .font_weight(FontWeight::MEDIUM)
}

pub(super) fn icon_badge(id: Page, color: u32, size: f32) -> impl IntoElement {
    view()
        .w(px(size))
        .h(px(size))
        .rounded(px((size * 0.34).round()))
        .bg(rgba((color << 8) | 28))
        .items_center()
        .justify_center()
        .text_color(rgb(color))
        .child(glyph(id))
}

pub(super) fn toggle_track(active: bool) -> impl IntoElement {
    view()
        .w(px(38.))
        .p(px(3.))
        .flex_row()
        .rounded(px(PILL_RADIUS))
        .bg(rgb(if active {
            primary_fill()
        } else {
            tone(0x424758, 0xc9d0de)
        }))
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

pub(super) fn card(content: impl IntoElement) -> View {
    card_tinted(surface(), edge(), content)
}

/// Page-level controls directly under the page title. No frame of its own, so the
/// header, filters and content read as one column instead of stacked boxes.
pub(super) fn toolbar(content: impl IntoElement) -> View {
    view().gap_2().child(content)
}

pub(super) fn card_tinted(bg: u32, border: u32, content: impl IntoElement) -> View {
    view()
        .p_4()
        .rounded(px(CARD_RADIUS))
        .bg(rgb(bg))
        .border_1()
        .border_color(rgb(border))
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
    let caption = |m: String| text(m).text_size(px(TEXT_CAPTION)).text_color(rgb(muted()));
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

/// Buttons that belong together stay on one line when the toolbar wraps.
pub(super) fn button_group(children: Vec<AnyElement>) -> impl IntoElement {
    let mut row = view().flex_row().items_center().gap_2();
    for child in children {
        row = row.child(child);
    }
    row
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
        .border_color(rgb(if primary { fill } else { edge() }))
        .bg(rgb(fill))
        .text_size(px(TEXT_SMALL))
        .text_color(rgb(if primary { 0xffffff } else { accent() }))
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
        .border_color(rgb(edge()))
        .bg(rgb(control()))
        .text_color(rgb(ink()))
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
    let hover = tone(0x5c90f5, 0x2453b8);
    b.cursor_pointer()
        .bg(rgb(fill))
        .border_color(rgb(fill))
        .text_color(rgb(0xffffff))
        .hover(move |s| s.bg(rgb(hover)).border_color(rgb(hover)))
        .active(|s| s.opacity(PRESSED_OPACITY).scale(PRESSED_SCALE))
}

const POWER: &str = include_str!("../../assets/ui/power.svg");
pub(super) fn power_button(
    running: bool,
    ready: bool,
    busy: bool,
    press: impl Fn() + 'static,
) -> nsh_base::ButtonElement {
    let enabled = running || ready;
    let t = crate::i18n::t();
    let (label, color) = if running {
        (t.common.stop, danger_fill())
    } else {
        (t.common.start, 0x0078d4)
    };
    button()
        .accessibility_label(if busy { t.home.starting } else { label })
        .w(px(88.))
        .h(px(88.))
        .rounded(px(44.))
        .items_center()
        .justify_center()
        .disabled(!enabled)
        .when(enabled, |b| {
            b.cursor_pointer()
                .hover(|s| s.opacity(0.9))
                .active(|s| s.opacity(PRESSED_OPACITY))
        })
        .when(!enabled && !busy, |b| b.opacity(DISABLED_OPACITY))
        .on_press(press)
        .child(
            svg(nsh_core::element::ImageSrc::svg_markup(if busy {
                LOADER
            } else {
                POWER
            }))
            .text_color(rgb(color))
            .w(px(if busy { 30. } else { 88. }))
            .h(px(if busy { 30. } else { 88. }))
            .when(busy, |v| v.animate_spin()),
        )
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
        .bg(rgb(danger_fill()))
        .border_color(rgb(danger_fill()))
        .text_color(rgb(0xffffff))
        .hover(|s| s.bg(rgb(danger_hover())).border_color(rgb(danger_hover())))
        .active(|s| s.opacity(PRESSED_OPACITY).scale(PRESSED_SCALE))
}

pub(super) fn compact(
    label: &str,
    enabled: bool,
    press: impl Fn() + 'static,
) -> nsh_base::ButtonElement {
    action(label, enabled, press)
}

pub(super) fn segmented_bar(children: Vec<AnyElement>) -> impl IntoElement {
    let mut bar = view()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(2.))
        .p(px(2.))
        .rounded(px(CONTROL_RADIUS))
        .bg(rgb(control()))
        .border_1()
        .border_color(rgb(edge()));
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
    icon: Option<nsh_core::element::ImageSrc>,
    active: bool,
    enabled: bool,
    press: impl Fn() + 'static,
) -> nsh_base::ButtonElement {
    let b = button()
        .disabled(!enabled)
        .on_press(press)
        .px_3()
        .h(px(BTN_H - 6.))
        .items_center()
        .justify_center()
        .rounded(px(CONTROL_RADIUS - 2.))
        .text_size(px(TEXT_SMALL))
        .transition()
        .duration(MOTION_FAST)
        .flex_row()
        .gap_2()
        .when_some(icon, |b, src| b.child(image(src).w(px(16.)).h(px(16.))))
        .child(text(label.to_owned()).font_weight(if active {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::MEDIUM
        }));
    if !enabled {
        return b.opacity(DISABLED_OPACITY).text_color(rgb(if active {
            accent()
        } else {
            muted()
        }));
    }
    if active {
        b.cursor_pointer()
            .bg(rgb(selected_fill()))
            .text_color(rgb(accent()))
    } else {
        let hover = hover_fill();
        b.cursor_pointer()
            .text_color(rgb(muted()))
            .hover(move |s| s.bg(rgb(hover)).text_color(rgb(ink())))
            .active(|s| s.opacity(PRESSED_OPACITY))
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
        .disabled(!enabled)
        .accessibility_label(hint)
        .on_press(on_press)
        .w(px(28.))
        .h(px(28.))
        .items_center()
        .justify_center()
        .rounded(px(CONTROL_RADIUS))
        .text_color(rgb(muted()))
        .child(
            svg(nsh_core::element::ImageSrc::svg_markup(TOGGLE))
                .w(px(16.))
                .h(px(16.)),
        );
    if enabled {
        b.cursor_pointer()
            .transition()
            .duration(MOTION_FAST)
            .hover(move |s| s.bg(rgb(hover)).text_color(rgb(ink())))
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
        .on_press(press)
        .accessibility_label(label)
        .cursor_pointer()
        .flex_row()
        .items_center()
        .gap_3()
        .when(small, |v| v.justify_center())
        .when(!small, |v| v.px_3())
        .h(px(36.))
        .rounded(px(CONTROL_RADIUS))
        .bg(rgb(base))
        .transition()
        .duration(MOTION_FAST)
        .text_color(rgb(if selected { ink() } else { muted() }))
        .when(!selected, |b| {
            b.hover(move |s| s.bg(rgb(hover)).text_color(rgb(ink())))
                .active(|s| s.opacity(PRESSED_OPACITY))
        })
        .child(
            view()
                .text_color(rgb(if selected { accent() } else { muted() }))
                .child(glyph(id)),
        )
        .when(!small, |v| {
            v.child(text(label).flex_1().font_weight(if selected {
                FontWeight::SEMIBOLD
            } else {
                FontWeight::MEDIUM
            }))
            .when(selected, |v| {
                v.child(
                    // Pulled into the gap and padding so the mark costs the label no width.
                    view()
                        .ml(px(-9.))
                        .mr(px(-6.))
                        .w(px(3.))
                        .h(px(16.))
                        .rounded(px(2.))
                        .bg(rgb(accent())),
                )
            })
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
    button()
        .disabled(!enabled)
        .when(enabled, interactive)
        .when(!enabled, |b| b.opacity(DISABLED_OPACITY))
        .on_press(press)
        .flex_row()
        .flex_1()
        .min_w(px(210.))
        .px(px(14.))
        .py(px(10.))
        .gap_3()
        .items_center()
        .bg(rgb(if active {
            selected_fill()
        } else {
            surface_alt()
        }))
        .border_1()
        .border_color(rgb(if active { selected_edge() } else { edge() }))
        .rounded(px(SUBCARD_RADIUS))
        .child(
            view()
                .flex_1()
                .gap(px(2.))
                .child(text(label).font_weight(FontWeight::SEMIBOLD))
                .child(
                    text(detail)
                        .text_color(rgb(if active { accent() } else { muted() }))
                        .text_size(px(TEXT_CAPTION)),
                ),
        )
        .child(toggle_track(active))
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
                .hover(move |s| s.bg(rgb(hover)))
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

/// The label of a settings row with its explanation underneath, so a hint never takes a row of its own.
fn setting_label(label: &str, hint: Option<String>) -> View {
    view()
        .flex_1()
        .gap(px(2.))
        .child(text(label.to_owned()))
        .when_some(hint.filter(|h| !h.is_empty()), |v, h| {
            v.child(text(h).text_size(px(TEXT_CAPTION)).text_color(rgb(muted())))
        })
}

pub(super) fn setting_row(
    label: &str,
    hint: Option<String>,
    control: impl IntoElement,
) -> impl IntoElement {
    view()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap_3()
        .py(px(10.))
        .child(setting_label(label, hint).min_w(px(200.)))
        .child(control)
}

/// A whole-row switch: pressing the label toggles it too.
pub(super) fn setting_toggle(
    label: &'static str,
    hint: Option<String>,
    active: bool,
    enabled: bool,
    press: impl Fn() + 'static,
) -> impl IntoElement {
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
                .hover(move |s| s.bg(rgb(hover)))
                .active(|s| s.opacity(PRESSED_OPACITY))
        })
        .when(!enabled, |b| b.opacity(DISABLED_OPACITY))
        .on_press(press)
        .child(setting_label(label, hint))
        .child(toggle_track(active))
}

/// One card of related settings rows, split by hairlines.
/// A settings card: its heading above a divider that runs to both edges.
fn heading_card(heading: &str, body: View) -> View {
    view()
        .test_id("settings-section-card")
        .rounded(px(CARD_RADIUS))
        .bg(rgb(surface()))
        .border_1()
        .border_color(rgb(edge()))
        .child(
            view().px_4().pt_3().pb_2().child(
                text(heading.to_owned())
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(TEXT_TITLE)),
            ),
        )
        .child(view().test_id("settings-header-divider").child(divider()))
        .child(body.px_4())
}
pub(super) fn section_card(heading: &str, body: impl IntoElement) -> View {
    heading_card(heading, view().pt_3().pb_4().child(body))
}
pub(super) fn setting_group(heading: &str, rows: Vec<AnyElement>) -> View {
    let mut body = view().py_1();
    for (n, row) in rows.into_iter().enumerate() {
        if n > 0 {
            body = body.child(divider());
        }
        body = body.child(row);
    }
    heading_card(heading, body)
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
                    .text_color(rgb(muted())),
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
                .border_color(rgb(edge()))
                .bg(rgb(control()))
                .cursor_pointer()
                .hover(move |s| s.bg(rgb(hover)))
                .child(view().flex_1().overflow_hidden().child(dynamic(move || {
                    text(label()).number_of_lines(1).text_color(rgb(ink()))
                })))
                .child(chevron(true)),
        )
        .popup_style(|s| {
            s.bg(rgb(surface()))
                .border_1()
                .border_color(rgb(edge()))
                .rounded(px(CONTROL_RADIUS))
                .p_1()
                .max_h(px(290.))
        })
        .search_style(|s| {
            s.h(px(BTN_H))
                .px_2()
                .bg(rgb(control()))
                .text_color(rgb(ink()))
        })
        .render_group(|g: &nsh_base::SelectGroup| {
            text(g.title.clone())
                .text_size(px(TEXT_CAPTION))
                .text_color(rgb(muted()))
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
                .hover(move |s| s.bg(rgb(hover)))
                .child(
                    text(e.title.clone())
                        .text_color(rgb(ink()))
                        .number_of_lines(1),
                )
        })
        .empty(text(crate::i18n::t().common.no_match).text_color(rgb(muted())))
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
        .border_color(rgb(edge()))
        .bg(rgb(control()))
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
        .border_color(rgb(edge()))
        .bg(rgb(control()))
        .px_3()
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
        .min_w(px(150.))
        .flex_1()
        .h(px(BTN_H))
        .rounded(px(CONTROL_RADIUS))
        .border_1()
        .border_color(rgb(edge()))
        .bg(rgb(control()))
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
                        .bg(rgb(surface()))
                        .border_1()
                        .border_color(rgb(edge()))
                        .text_color(rgb(ink()))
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
        for samples in [vec![], vec![(0, 0)], vec![(45, 18); 61]] {
            check_svg(
                "plot",
                &traffic_plot(&samples.into(), 0x334455, 0x445566, 0x667788),
            );
        }
    }
}
