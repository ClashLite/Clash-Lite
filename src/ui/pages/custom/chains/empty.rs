use super::*;

// ---------------------------------------------------------------------------
// State 1: Empty state with animated flight route illustration
// ---------------------------------------------------------------------------

pub(super) fn empty_view(
    state: ChainModalState,
    ready: bool,
    on_close: impl Fn() + 'static,
) -> impl IntoElement {
    let ct = &t().custom;
    let route_progress = state.route_progress;

    let illustration = canvas(move || {
        let _ = dark();
        let bg_rgb = if dark() { 0x1d1f23 } else { 0xffffff };
        route_drawing(route_progress.get(), accent_hex(), mint_hex(), bg_rgb)
    })
    .w(px(ROUTE_W))
    .h(px(ROUTE_H));

    let enter = motion();
    if state.consume_view_enter() {
        enter.entering(if reduce_motion() {
            MotionSpec::new(KeyframeTiming::new(120.).easing(Easing::EaseOut))
                .values(MotionChannel::Opacity, [0., 1.])
        } else {
            MotionSpec::new(KeyframeTiming::new(220.).easing(EASE_OUT_EXPO))
                .values(MotionChannel::Opacity, [0., 1.])
                .values(MotionChannel::TranslateX, [-8., 0.])
        });
    }
    view()
        .test_id("chains-empty-view")
        .key("chains-empty")
        .p_6()
        .gap_4()
        .bind_motion(&enter)
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_3()
                .child(
                    text(ct.chains_title)
                        .font_weight(weight_semibold())
                        .text_size(px(17.))
                        .text_color(ink()),
                )
                .child(close_btn(on_close)),
        )
        .child(
            view()
                .items_center()
                .justify_center()
                .pt_2()
                .pb_2()
                .gap_4()
                .child(illustration)
                .child(
                    text(ct.chain_empty_desc)
                        .text_size(px(TEXT_SMALL))
                        .text_color(muted())
                        .text_center()
                        .max_w(px(340.)),
                )
                .child(
                    button()
                        .test_id("chains-empty-new-btn")
                        .accessibility_label(ct.chain_new_short)
                        .disabled(!ready)
                        .on_press(move || state.open_new())
                        .h(px(BTN_H))
                        .px(px(18.))
                        .rounded(px(CONTROL_RADIUS))
                        .flex_row()
                        .items_center()
                        .justify_center()
                        .gap(px(6.))
                        .bg(primary_fill())
                        .text_color(fixed(0xffffff))
                        .when(!ready, |b| b.opacity(DISABLED_OPACITY))
                        .when(ready, |b| {
                            b.cursor_pointer()
                                .transition()
                                .duration(MOTION_FAST)
                                .hover(|s| s.opacity(0.92))
                                .active(|s| s.opacity(PRESSED_OPACITY).scale(PRESSED_SCALE))
                        })
                        .child(symbol(PLUS, 14., fixed(0xffffff)))
                        .child(
                            text(ct.chain_new_short)
                                .text_size(px(TEXT_SMALL))
                                .font_weight(weight_medium())
                                .number_of_lines(1),
                        ),
                ),
        )
}
