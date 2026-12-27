use super::*;

// ---------------------------------------------------------------------------
// State 2: Management list
// ---------------------------------------------------------------------------

pub(super) fn list_view(
    i: Inputs,
    state: GroupModalState,
    lists: Lists,
    snapshot: &clashlite::proxy::Snapshot,
    ready: bool,
    on_close: impl Fn() + 'static,
) -> impl IntoElement {
    let ct = &t().custom;
    let total = lists.groups.len();
    let confirm_del = state.confirm_delete.get();
    let highlight = state.highlight_name.get();
    let chain_set: HashSet<&str> = lists.chains.iter().map(|ch| ch.name.as_str()).collect();
    let group_set: HashSet<&str> = snapshot
        .groups
        .iter()
        .map(|g| g.name.as_str())
        .chain(lists.groups.iter().map(|g| g.name.as_str()))
        .collect();

    let mut rows = view().w_full();
    for (k, g) in lists.groups.iter().enumerate() {
        if k > 0 {
            rows = rows.child(view().h(px(1.)).bg(group_rule()));
        }
        let is_highlighted = highlight.as_deref() == Some(g.name.as_str());
        if confirm_del == Some(k) {
            let refs = group_references(&g.name, &lists, Some(k));
            let del_name = g.name.clone();
            let confirm_msg = ct.group_delete_confirm(&g.name);
            let refs_msg = refs
                .any()
                .then(|| ct.group_delete_refs(refs.rules, refs.groups, refs.chains));
            rows = rows.child(
                view()
                    .test_id(&format!("group-delete-confirm-{k}"))
                    .py_3()
                    .px_3()
                    .my_1()
                    .rounded(px(CONTROL_RADIUS))
                    .bg(danger_soft())
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        view()
                            .flex_1()
                            .min_w(px(0.))
                            .gap(px(2.))
                            .child(
                                text(confirm_msg)
                                    .text_size(px(TEXT_SMALL))
                                    .font_weight(weight_medium())
                                    .text_color(ink())
                                    .number_of_lines(1),
                            )
                            .when_some(refs_msg, |v, m| {
                                v.child(
                                    text(m)
                                        .text_size(px(TEXT_CAPTION))
                                        .text_color(danger_color())
                                        .number_of_lines(2),
                                )
                            }),
                    )
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .flex_shrink(0.)
                            .child(action(t().common.cancel, true, move || {
                                state.confirm_delete.set(None);
                            }))
                            .child(
                                button()
                                    .test_id(&format!("group-delete-yes-{k}"))
                                    .disabled(!ready)
                                    .on_press(move || {
                                        if let Some(mut l) = Lists::active()
                                            && let Some(pos) =
                                                l.groups.iter().position(|gr| gr.name == del_name)
                                        {
                                            let removed = l.groups.remove(pos);
                                            l.rules.retain(|r| r.target != removed.name);
                                            for other in &mut l.groups {
                                                other.members.retain(|m| *m != removed.name);
                                            }
                                            l.groups.retain(|gr| !gr.members.is_empty());
                                            l.chains.retain(|ch| !ch.hops.contains(&removed.name));
                                            l.save();
                                            i.notify_success(t().common.remove);
                                        }
                                        state.confirm_delete.set(None);
                                    })
                                    .h(px(BTN_H))
                                    .px_3()
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(CONTROL_RADIUS))
                                    .bg(danger_color())
                                    .text_color(fixed(0xffffff))
                                    .cursor_pointer()
                                    .transition()
                                    .duration(MOTION_FAST)
                                    .hover(|s| s.opacity(0.9))
                                    .active(|s| s.opacity(PRESSED_OPACITY).scale(PRESSED_SCALE))
                                    .child(
                                        text(t().common.remove)
                                            .text_size(px(TEXT_SMALL))
                                            .font_weight(weight_medium()),
                                    ),
                            ),
                    ),
            );
            continue;
        }

        // Up to 3 compact member preview icons + optional "+N" indicator.
        let mut preview = view()
            .flex_row()
            .items_center()
            .gap(px(5.))
            .tooltip(icon_tooltip(g.members.join(" · ")));
        for m in g.members.iter().take(3) {
            let (kind, code) = classify_member(m, snapshot, &group_set, &chain_set);
            preview = preview.child(member_icon(m, kind, &code, 17., 12.));
        }
        if g.members.len() > 3 {
            preview = preview.child(
                text(ct.group_more_members(g.members.len() - 3))
                    .text_size(px(TEXT_CAPTION))
                    .text_color(muted()),
            );
        }

        let edit_clone = g.clone();
        let edit_clone_btn = g.clone();
        let hover = hover_fill();
        let hl_bg = selected_fill();
        let summary = format!(
            "{} · {}",
            strategy_label(&g.kind),
            ct.group_members_count(g.members.len())
        );

        rows = rows.child(
            view()
                .test_id(&format!("group-row-{k}"))
                .w_full()
                .min_h(px(68.))
                .px_2()
                .py_3()
                .rounded(px(CONTROL_RADIUS))
                .flex_row()
                .items_center()
                .gap_3()
                .bg(if is_highlighted {
                    hl_bg
                } else {
                    rgba(0).into()
                })
                .transition_colors()
                .duration(260.)
                .hover(move |s| s.bg(if is_highlighted { hl_bg } else { hover }))
                .child(symbol(LAYERS, 18., muted()))
                .child(
                    button()
                        .flex_1()
                        .min_w(px(0.))
                        .flex_col()
                        .items_start()
                        .gap(px(5.))
                        .disabled(!ready)
                        .cursor_pointer()
                        .on_press(move || state.open_edit(k, &edit_clone, false))
                        .child(
                            text(g.name.clone())
                                .text_size(px(14.))
                                .font_weight(weight_semibold())
                                .text_color(ink())
                                .number_of_lines(1),
                        )
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap(px(10.))
                                .flex_wrap()
                                .child(
                                    text(summary)
                                        .text_size(px(TEXT_CAPTION))
                                        .text_color(muted())
                                        .number_of_lines(1),
                                )
                                .child(preview),
                        ),
                )
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_1()
                        .flex_shrink(0.)
                        .child(
                            button()
                                .test_id(&format!("group-edit-{k}"))
                                .disabled(!ready)
                                .on_press(move || state.open_edit(k, &edit_clone_btn, false))
                                .h(px(28.))
                                .px_2()
                                .rounded(px(CHIP_RADIUS))
                                .items_center()
                                .justify_center()
                                .text_color(accent())
                                .cursor_pointer()
                                .transition()
                                .duration(MOTION_FAST)
                                .hover(|s| s.bg(hover_fill()))
                                .active(|s| s.opacity(PRESSED_OPACITY).scale(PRESSED_SCALE))
                                .child(
                                    text(t().common.edit)
                                        .text_size(px(TEXT_SMALL))
                                        .font_weight(weight_medium()),
                                ),
                        )
                        .child(
                            button()
                                .test_id(&format!("group-delete-{k}"))
                                .disabled(!ready)
                                .on_press(move || state.confirm_delete.set(Some(k)))
                                .h(px(28.))
                                .px_2()
                                .rounded(px(CHIP_RADIUS))
                                .items_center()
                                .justify_center()
                                .text_color(muted())
                                .cursor_pointer()
                                .transition()
                                .duration(MOTION_FAST)
                                .hover(|s| s.bg(danger_soft()).text_color(danger_color()))
                                .active(|s| s.opacity(PRESSED_OPACITY).scale(PRESSED_SCALE))
                                .child(
                                    text(t().common.remove)
                                        .text_size(px(TEXT_SMALL))
                                        .font_weight(weight_medium()),
                                ),
                        ),
                ),
        );
    }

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

    view()
        .test_id("groups-list-view")
        .key("groups-list")
        .p_6()
        .gap_3()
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
                .flex_row()
                .items_center()
                .justify_between()
                .gap_3()
                .pt_1()
                .child(
                    text(ct.group_count(total))
                        .text_size(px(TEXT_CAPTION))
                        .text_color(muted()),
                )
                .child(
                    button()
                        .test_id("groups-list-new")
                        .disabled(!ready)
                        .on_press(move || state.open_new(None, false))
                        .h(px(28.))
                        .px_2()
                        .rounded(px(CHIP_RADIUS))
                        .flex_row()
                        .items_center()
                        .gap(px(5.))
                        .text_color(accent())
                        .cursor_pointer()
                        .transition()
                        .duration(MOTION_FAST)
                        .hover(|s| s.bg(hover_fill()))
                        .active(|s| s.opacity(PRESSED_OPACITY).scale(PRESSED_SCALE))
                        .child(symbol(PLUS, 13., accent()))
                        .child(
                            text(ct.new_group)
                                .text_size(px(TEXT_SMALL))
                                .font_weight(weight_medium())
                                .number_of_lines(1),
                        ),
                ),
        )
        .child(
            scroll()
                .w_full()
                .max_h(px(380.))
                .scrollbar(true)
                .child(rows),
        )
        .child(view().h(px(1.)).bg(group_rule()))
        .child(
            text(ct.group_list_note)
                .text_size(px(TEXT_CAPTION))
                .text_color(muted())
                .pt(px(2.)),
        )
}

fn classify_member(
    name: &str,
    snapshot: &clashlite::proxy::Snapshot,
    group_set: &HashSet<&str>,
    chain_set: &HashSet<&str>,
) -> (MemberKind, String) {
    if name == "DIRECT" || name == "REJECT" {
        (MemberKind::Builtin, String::new())
    } else if chain_set.contains(name) {
        (MemberKind::Chain, String::new())
    } else if group_set.contains(name) {
        (MemberKind::Group, String::new())
    } else {
        let proto = snapshot.nodes.get(name).map(|n| n.kind.as_str());
        let code = node_region(name, proto).unwrap_or_default();
        (MemberKind::Node, code)
    }
}
