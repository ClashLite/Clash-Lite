//! Reusable visibility (eye / eye-off) icon button for masking sensitive values such as exit IP.
use super::*;

pub(in crate::ui) fn eye_toggle_button(
    test_id: &'static str,
    masked: bool,
    on_toggle: impl Fn() + 'static,
) -> nsh_base::ButtonElement {
    let label = if masked { "Show" } else { "Hide" };
    button()
        .test_id(test_id)
        .accessibility_label(label)
        .w(px(26.))
        .h(px(26.))
        .rounded(px(CHIP_RADIUS))
        .items_center()
        .justify_center()
        .cursor_pointer()
        .transition()
        .duration(MOTION_FAST)
        .hover(|s| s.bg(hover_fill()))
        .active(|s| s.opacity(PRESSED_OPACITY))
        .on_press(on_toggle)
        .child(symbol(
            if masked { EYE_OFF } else { EYE },
            15.,
            if masked { accent() } else { muted() },
        ))
}
