//! Shared NSH controls and color tokens. No service or network calls here.
use crate::preferences::Page;
use nsh_base::button;
use nsh_core::prelude::*;
pub(super) fn tone(night: u32, day: u32) -> u32 {
    if dark() { night } else { day }
}
pub(super) fn muted() -> u32 {
    tone(0xa3a6b2, 0x585f71)
}
pub(super) fn accent() -> u32 {
    tone(0x98baff, 0x325fc0)
}
pub(super) fn surface() -> u32 {
    tone(0x212228, 0xffffff)
}
pub(super) fn edge() -> u32 {
    tone(0x38393f, 0xdfe2ea)
}
pub(super) fn ink() -> u32 {
    tone(0xf4f4f6, 0x20212b)
}
pub(super) fn control() -> u32 {
    tone(0x18181b, 0xffffff)
}
pub(super) fn rail() -> u32 {
    tone(0x222226, 0xf5f6fa)
}

pub(super) fn interactive(b: nsh_base::ButtonElement) -> nsh_base::ButtonElement {
    let hover = tone(0x303037, 0xeff4ff);
    b.cursor_pointer()
        .hover(move |s| s.bg(rgb(hover)))
        .active(|s| s.opacity(0.8))
}

pub(super) fn selected_button(b: nsh_base::ButtonElement) -> nsh_base::ButtonElement {
    b.bg(rgb(tone(0x25334d, 0xe8efff)))
        .border_color(rgb(tone(0x25334d, 0xe8efff)))
        .text_color(rgb(accent()))
}

pub(super) const LOGO: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 36 36"><rect width="36" height="36" rx="10" fill="#101c38"/><path fill="#72ddff" d="M6 23L16.7 6V21L10 27Z"/><path fill="#5995ff" d="M30 23L19.3 6V21L26 27Z"/><rect x="9" y="27" width="18" height="2.5" rx="1" fill="white"/></svg>"##;
pub(super) const HORIZON: &str = include_str!("../../assets/horizon.svg");
const TOGGLE: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" stroke="currentColor" fill="none" stroke-width="1.8"><rect x="3" y="4" width="18" height="16" rx="3"/><path d="M9 4V20"/></svg>"#;

fn glyph_markup(id: Page) -> String {
    let path = match id {
        Page::Home => "M3 10L12 3L21 10V21H15V14H9V21H3Z",
        Page::Proxy => "M2 8Q12 -1 22 8M5 12Q12 5 19 12M8 16Q12 12 16 16M12 20h.1",
        Page::Files => "M3 5H10L13 8H21V20H3ZM3 11H21",
        Page::Links => "M9 15L15 9M8 10L5 13A4 4 0 0 0 11 19L14 16M10 8L13 5A4 4 0 0 1 19 11L16 14",
        Page::Rules => "M6 21V5M3 8L6 5L9 8M6 18Q6 12 13 12H20M17 9L20 12L17 15",
        Page::Logs => "M5 3H19V21H5ZM9 8H15M9 12H15M9 16H12",
        Page::Test => "M2 12H7L10 4L14 20L17 12H22",
        Page::Settings => {
            "M19.48 8.90L19.88 10.11L22.26 10.28L22.26 13.72L19.88 13.89L19.48 15.10L18.91 16.23L20.47 18.04L18.04 20.47L16.23 18.91L15.10 19.48L13.89 19.88L13.72 22.26L10.28 22.26L10.11 19.88L8.90 19.48L7.77 18.91L5.96 20.47L3.53 18.04L5.09 16.23L4.52 15.10L4.12 13.89L1.74 13.72L1.74 10.28L4.12 10.11L4.52 8.90L5.09 7.77L3.53 5.96L5.96 3.53L7.77 5.09L8.90 4.52L10.11 4.12L10.28 1.74L13.72 1.74L13.89 4.12L15.10 4.52L16.23 5.09L18.04 3.53L20.47 5.96L18.91 7.77ZM15.4 12A3.4 3.4 0 1 1 8.6 12A3.4 3.4 0 1 1 15.4 12Z"
        }
    };
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="{path}" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/></svg>"#
    )
}
pub(super) fn glyph(id: Page) -> impl IntoElement {
    svg(nsh_core::element::ImageSrc::svg_markup(&glyph_markup(id)))
        .w(px(18.))
        .h(px(18.))
}
pub(super) fn action(
    label: &str,
    enabled: bool,
    press: impl Fn() + 'static,
) -> nsh_base::ButtonElement {
    let b = button()
        .disabled(!enabled)
        .on_press(press)
        .px_4()
        .h(px(40.))
        .items_center()
        .justify_center()
        .rounded(px(16.))
        .border_1()
        .border_color(rgb(edge()))
        .bg(rgb(control()))
        .text_color(rgb(ink()))
        .child(text(label.to_owned()).font_weight(FontWeight::MEDIUM));
    if !enabled {
        return b.opacity(0.5);
    }
    if label == "停止" {
        b.cursor_pointer()
            .bg(rgb(0xc73742))
            .border_color(rgb(0xc73742))
            .text_color(rgb(0xffffff))
            .hover(|s| s.bg(rgb(0xab2432)).border_color(rgb(0xab2432)))
            .active(|s| s.opacity(0.8))
    } else {
        interactive(b)
    }
}

pub(super) fn card(content: impl IntoElement) -> impl IntoElement {
    view()
        .p_5()
        .rounded(px(24.))
        .bg(rgb(surface()))
        .border_1()
        .border_color(rgb(edge()))
        .child(content)
}
pub(super) fn sidebar_toggle(collapsed: Signal<bool>) -> impl IntoElement {
    let hint = if collapsed.get() {
        "展开导航"
    } else {
        "收起导航"
    };
    interactive(button())
        .accessibility_label(hint)
        .on_press(move || collapsed.set(!collapsed.get_untracked()))
        .rounded(px(10.))
        .p_2()
        .bg(rgb(rail()))
        .text_color(rgb(muted()))
        .child(
            svg(nsh_core::element::ImageSrc::svg_markup(TOGGLE))
                .w(px(18.))
                .h(px(18.)),
        )
}
pub(super) fn switch(
    label: &'static str,
    active: bool,
    enabled: bool,
    press: impl Fn() + 'static,
) -> nsh_base::ButtonElement {
    button()
        .disabled(!enabled)
        .when(enabled, interactive)
        .when(!enabled, |b| b.opacity(0.6))
        .on_press(press)
        .flex_row()
        .flex_1()
        .min_w(px(210.))
        .p_4()
        .gap_3()
        .items_center()
        .bg(rgb(surface()))
        .border_1()
        .border_color(rgb(edge()))
        .rounded(px(14.))
        .child(text(label).font_weight(FontWeight::SEMIBOLD))
        .child(view().flex_1())
        .child(
            text(if active { "已开启" } else { "已关闭" })
                .text_color(rgb(muted()))
                .text_size(px(12.)),
        )
        .child(
            view()
                .w(px(36.))
                .p(px(3.))
                .flex_row()
                .rounded(px(12.))
                .bg(rgb(if active {
                    0x507ed8
                } else {
                    tone(0x475367, 0xc4cedd)
                }))
                .style_when(active, |v| v.justify_end())
                .child(
                    view()
                        .h(px(15.))
                        .w(px(15.))
                        .rounded(px(8.))
                        .bg(rgb(0xffffff)),
                ),
        )
}
pub(super) fn field(value: Signal<String>, hint: &'static str) -> impl IntoElement {
    nsh_base::input()
        .value(move || value.get())
        .on_change(move |v: &str| value.set(v.to_owned()))
        .placeholder(hint)
        .flex_1()
        .rounded(px(8.))
        .border_1()
        .border_color(rgb(edge()))
        .bg(rgb(tone(0x18181b, 0xf6f8fc)))
        .px_3()
        .py_2()
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::{PAGES, traffic_plot};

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
        for (id, label) in PAGES {
            check_svg(label, &glyph_markup(id));
        }
        check_svg("toggle", TOGGLE);
        check_svg("logo", LOGO);
    }
    #[test]
    fn home_art_and_traffic_grid_are_visible() {
        check_svg("horizon", HORIZON);
        for samples in [vec![], vec![(0, 0)], vec![(45, 18); 61]] {
            check_svg(
                "plot",
                &traffic_plot(&samples.into(), 0x334455, 0x445566, 0x667788),
            );
        }
    }
}
