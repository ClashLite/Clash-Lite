//! Reusable circular Power Orb button component for the home service card.
//! Match the rail emblem while connected, with a neutral idle state.
use super::*;

pub(in crate::ui) fn power_toggle_action(
    running: bool,
    busy: bool,
    enabled: bool,
    press: impl Fn() + 'static,
) -> nsh_base::ButtonElement {
    let label = if running {
        crate::i18n::t().common.stop
    } else {
        crate::i18n::t().common.start
    };
    let fill = if running { accent() } else { neutral_fill() };
    let active = enabled && !busy;
    button()
        .test_id("home-power-btn")
        .accessibility_label(label)
        .disabled(!active)
        .on_press(press)
        .w(px(72.))
        .h(px(72.))
        .rounded(px(36.))
        .bg(fill)
        .shadow_md()
        .items_center()
        .justify_center()
        .flex_shrink(0.)
        .transition()
        .duration(MOTION_FAST)
        .when(!active, |b| b.opacity(DISABLED_OPACITY))
        .when(active, |b| {
            b.cursor_pointer()
                .hover(move |s| s.scale(1.04))
                .active(|s| s.opacity(PRESSED_OPACITY).scale(0.96))
        })
        .when(running, |b| {
            b.child(
                svg(nsh_core::element::ImageSrc::svg_markup(ORB))
                    .absolute()
                    .inset_0()
                    .w(px(72.))
                    .h(px(72.)),
            )
        })
        .child(
            svg(nsh_core::element::ImageSrc::svg_markup(if busy {
                LOADER
            } else {
                POWER
            }))
            .w(px(26.))
            .h(px(26.))
            .text_color(rgb(0xffffff))
            .when(busy, |s| s.animate_spin()),
        )
}
