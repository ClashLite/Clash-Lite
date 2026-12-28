use super::*;

// ---------------------------------------------------------------------------
// State 1: Empty state
// ---------------------------------------------------------------------------

pub(super) fn empty_view(
    state: GroupModalState,
    ready: bool,
    on_close: impl Fn() + 'static,
) -> impl IntoElement {
    let ct = &t().custom;
    let art_progress = state.art_progress;
    let illustration = canvas(move || {
        let is_dark = dark();
        layers_art_drawing(art_progress.get(), accent_hex(), mint_hex(), is_dark)
    })
    .w(px(ART_W))
    .h(px(ART_H));

    let enter = motion();
    if state.consume_view_enter() {
        enter.entering(if reduce_motion() {
            MotionSpec::new(KeyframeTiming::new(120.).easing(Easing::EaseOut))
                .values(MotionChannel::Opacity, [0., 1.])
        } else {
            MotionSpec::new(KeyframeTiming::new(200.).easing(EASE_OUT_EXPO))
                .values(MotionChannel::Opacity, [0., 1.])
                .values(MotionChannel::TranslateX, [-6., 0.])
        });
    }

    let copy_motion = motion();
    if !reduce_motion() {
        copy_motion.entering(
            MotionSpec::new(KeyframeTiming::new(240.).delay(140.).easing(EASE_OUT_EXPO))
                .values(MotionChannel::Opacity, [0., 1.])
                .values(MotionChannel::TranslateY, [5., 0.]),
        );
    }

    view()
        .test_id("groups-empty-view")
        .key("groups-empty")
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
                    text(ct.groups_title)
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
                .pt_3()
                .pb_5()
                .gap_3()
                .child(illustration)
                .child(
                    view()
                        .items_center()
                        .gap(px(6.))
                        .mt_1()
                        .bind_motion(&copy_motion)
                        .child(
                            text(ct.group_empty_title)
                                .text_size(px(17.))
                                .font_weight(weight_semibold())
                                .text_color(ink())
                                .text_center(),
                        )
                        .child(
                            text(ct.group_empty_desc)
                                .text_size(px(TEXT_SMALL))
                                .text_color(muted())
                                .text_center()
                                .max_w(px(360.)),
                        )
                        .child(
                            button()
                                .test_id("groups-empty-new")
                                .accessibility_label(ct.new_group)
                                .disabled(!ready)
                                .on_press(move || state.open_new(None, false))
                                .mt_3()
                                .h(px(34.))
                                .px_4()
                                .rounded(px(CONTROL_RADIUS))
                                .bg(primary_fill())
                                .text_color(on_primary())
                                .flex_row()
                                .items_center()
                                .gap(px(6.))
                                .when(!ready, |b| b.opacity(DISABLED_OPACITY))
                                .when(ready, |b| {
                                    b.cursor_pointer()
                                        .transition()
                                        .duration(MOTION_FAST)
                                        .hover(|s| s.opacity(0.92))
                                        .active(|s| s.opacity(PRESSED_OPACITY).scale(PRESSED_SCALE))
                                })
                                .child(symbol(PLUS, 14., on_primary()))
                                .child(
                                    text(ct.new_group)
                                        .text_size(px(13.))
                                        .font_weight(weight_semibold())
                                        .number_of_lines(1),
                                ),
                        ),
                ),
        )
}
