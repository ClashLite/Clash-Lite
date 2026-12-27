use super::*;

// ---------------------------------------------------------------------------
// State 3: Flat chain management list
// ---------------------------------------------------------------------------

pub(super) fn list_view(
    i: Inputs,
    state: ChainModalState,
    lists: Lists,
    snapshot: &clashlite::proxy::Snapshot,
    ready: bool,
    running: bool,
    on_close: impl Fn() + 'static,
) -> impl IntoElement {
    let ct = &t().custom;
    let s = session::status();
    let count = lists.chains.len();
    let group_set: HashSet<&str> = snapshot
        .groups
        .iter()
        .map(|g| g.name.as_str())
        .chain(lists.groups.iter().map(|g| g.name.as_str()))
        .collect();
    let existing_names: HashSet<String> = lists
        .chains
        .iter()
        .map(|ch| ch.name.clone())
        .chain(lists.groups.iter().map(|g| g.name.clone()))
        .chain(snapshot.groups.iter().map(|g| g.name.clone()))
        .chain(snapshot.nodes.keys().cloned())
        .collect();

    let header = view()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_3()
        .px_6()
        .pt_5()
        .pb_3()
        .child(
            view()
                .flex_row()
                .items_baseline()
                .gap_2()
                .child(
                    text(ct.chains_title)
                        .font_weight(weight_semibold())
                        .text_size(px(17.))
                        .text_color(ink()),
                )
                .child(
                    text(count.to_string())
                        .text_size(px(TEXT_SMALL))
                        .text_color(muted())
                        .tabular_nums(),
                ),
        )
        .child(
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .child(
                    button()
                        .test_id("chains-list-new-btn")
                        .accessibility_label(ct.chain_new_short)
                        .disabled(!ready)
                        .on_press(move || state.open_new())
                        .h(px(28.))
                        .px(px(10.))
                        .rounded(px(CONTROL_RADIUS))
                        .flex_row()
                        .items_center()
                        .justify_center()
                        .gap(px(5.))
                        .text_color(accent())
                        .when(!ready, |b| b.opacity(DISABLED_OPACITY))
                        .when(ready, |b| {
                            b.cursor_pointer()
                                .transition()
                                .duration(MOTION_FAST)
                                .hover(|s| s.bg(hover_fill()))
                                .active(|s| s.opacity(PRESSED_OPACITY).scale(PRESSED_SCALE))
                        })
                        .child(symbol(PLUS, 13., accent()))
                        .child(
                            text(ct.chain_new_short)
                                .text_size(px(TEXT_SMALL))
                                .font_weight(weight_medium())
                                .number_of_lines(1),
                        ),
                )
                .child(close_btn(on_close)),
        );

    let mut rows = view().px_6().pb_4();
    let confirm_del = state.confirm_delete.get();
    let highlight = state.highlight_name.get();

    for (k, ch) in lists.chains.iter().enumerate() {
        if k > 0 {
            rows = rows.child(view().h(px(1.)).w_full().bg(group_rule()));
        }

        let edit_clone = ch.clone();
        let copy_clone = ch.clone();
        let existing_for_copy = existing_names.clone();
        let probe_name = ch.name.clone();
        let chain_meta = snapshot.nodes.get(&ch.name);
        let chain_ms = chain_meta.and_then(|v| v.delay);
        let testing_this = s.delay_node.as_deref() == Some(ch.name.as_str());
        let can_test = running && !s.testing() && chain_meta.is_some();

        let mut missing_hops = Vec::new();
        let mut failed_hops = Vec::new();
        let mut no_udp = chain_meta.is_some_and(|v| !v.udp);
        for (idx, hop) in ch.hops.iter().enumerate() {
            let known_in_profile = snapshot.nodes.contains_key(hop)
                || group_set.contains(hop.as_str())
                || lists.chains[..k].iter().any(|prev| prev.name == *hop);
            if !snapshot.nodes.is_empty() && !known_in_profile {
                missing_hops.push(hop.clone());
            }
            if let Some(meta) = snapshot.nodes.get(hop) {
                if !group_set.contains(hop.as_str()) && !meta.udp && meta.kind != "—" {
                    no_udp = true;
                }
                if running && meta.delay == Some(0) {
                    failed_hops.push((idx + 1, hop.clone()));
                }
            }
        }

        let is_highlighted = highlight.as_deref() == Some(ch.name.as_str());
        let is_confirming_del = confirm_del == Some(k);

        // Build path line (full for 2..=4 hops, compact entry -> ... N hops -> exit for 5..=8).
        let full_path_tip = ch.hops.join(" → ");
        let mut path_row = view()
            .flex_row()
            .items_center()
            .gap(px(6.))
            .min_w(px(0.))
            .overflow_hidden();
        if is_compact_path(&ch.hops) {
            let first = &ch.hops[0];
            let last = &ch.hops[ch.hops.len() - 1];
            let middle = ch.hops.len() - 2;
            path_row = path_row
                .child(hop_badge_icon(first, snapshot, &group_set))
                .child(
                    text(first.clone())
                        .text_size(px(TEXT_SMALL))
                        .text_color(muted())
                        .number_of_lines(1),
                )
                .child(
                    text("→")
                        .text_size(px(TEXT_CAPTION))
                        .text_color(with_alpha(muted(), 160)),
                )
                .child(
                    text(format!("··· {}", ct.chain_middle_hops(middle)))
                        .text_size(px(TEXT_CAPTION))
                        .text_color(muted())
                        .flex_shrink(0.),
                )
                .child(
                    text("→")
                        .text_size(px(TEXT_CAPTION))
                        .text_color(with_alpha(muted(), 160)),
                )
                .child(hop_badge_icon(last, snapshot, &group_set))
                .child(
                    text(last.clone())
                        .text_size(px(TEXT_SMALL))
                        .text_color(muted())
                        .number_of_lines(1),
                );
        } else {
            for (idx, hop) in ch.hops.iter().enumerate() {
                if idx > 0 {
                    path_row = path_row.child(
                        text("→")
                            .text_size(px(TEXT_CAPTION))
                            .text_color(with_alpha(muted(), 160))
                            .flex_shrink(0.),
                    );
                }
                path_row = path_row
                    .child(hop_badge_icon(hop, snapshot, &group_set))
                    .child(
                        text(hop.clone())
                            .text_size(px(TEXT_SMALL))
                            .text_color(muted())
                            .number_of_lines(1),
                    );
            }
        }

        // Compact status hint on the title row (only shown when abnormal or measured).
        let mut status_bits = view().flex_row().items_center().gap(px(8.)).flex_shrink(0.);
        if !missing_hops.is_empty() {
            let tip = missing_hops
                .iter()
                .map(|h| ct.chain_missing_hop(h))
                .collect::<Vec<_>>()
                .join("\n");
            status_bits = status_bits.child(
                view().tooltip(icon_tooltip(tip)).child(
                    text(ct.chain_missing_short)
                        .text_size(px(TEXT_CAPTION))
                        .text_color(danger_color()),
                ),
            );
        } else if !failed_hops.is_empty() {
            let tip = failed_hops
                .iter()
                .map(|(idx, h)| ct.chain_failed_hop(*idx, h))
                .collect::<Vec<_>>()
                .join("\n");
            status_bits = status_bits.child(
                view().tooltip(icon_tooltip(tip)).child(
                    text(ct.chain_timeout_short)
                        .text_size(px(TEXT_CAPTION))
                        .text_color(warn_color()),
                ),
            );
        } else if running && let Some(ms) = chain_ms {
            status_bits = status_bits.child(if ms > 0 {
                text(format!("{ms} ms"))
                    .text_size(px(TEXT_CAPTION))
                    .text_color(latency(ms))
                    .tabular_nums()
            } else {
                text(ct.chain_timeout_short)
                    .text_size(px(TEXT_CAPTION))
                    .text_color(warn_color())
            });
        }
        if no_udp {
            status_bits = status_bits.child(
                text(ct.chain_udp_off_short)
                    .text_size(px(TEXT_CAPTION))
                    .text_color(muted()),
            );
        }

        if is_confirming_del {
            let refs = chain_references(&ch.name, &lists, Some(k));
            let confirm_msg = ct.chain_delete_confirm(&ch.name);
            let refs_msg = refs
                .any()
                .then(|| ct.chain_delete_refs(refs.rules, refs.groups, refs.chains));
            let del_name = ch.name.clone();
            rows = rows.child(
                view()
                    .test_id(&format!("chain-delete-confirm-{k}"))
                    .py_3()
                    .px_2()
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
                                    .test_id(&format!("chain-delete-yes-{k}"))
                                    .disabled(!ready)
                                    .on_press(move || {
                                        if let Some(mut l) = Lists::active()
                                            && let Some(pos) =
                                                l.chains.iter().position(|c| c.name == del_name)
                                        {
                                            let removed = l.chains.remove(pos);
                                            l.rules.retain(|r| r.target != removed.name);
                                            for g in &mut l.groups {
                                                g.members.retain(|m| *m != removed.name);
                                            }
                                            l.groups.retain(|g| !g.members.is_empty());
                                            l.chains.retain(|other| {
                                                !other.hops.contains(&removed.name)
                                            });
                                            l.save();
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

        let edit_for_menu = edit_clone.clone();
        let more_menu = nsh_base::menu()
            .align(nsh_core::overlay::Align::End)
            .offset(px(4.))
            .margin(px(8.))
            .trigger(
                view()
                    .test_id(&format!("chain-row-menu-{k}"))
                    .tooltip(setting_tip(ct.chain_more_actions))
                    .w(px(28.))
                    .h(px(28.))
                    .rounded(px(CONTROL_RADIUS))
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .transition()
                    .duration(MOTION_FAST)
                    .hover(|s| s.bg(hover_fill()))
                    .child(symbol(MORE_HORIZONTAL, 16., muted())),
            )
            .popup_style(|s| menu_popup_style(s, 152., CONTROL_RADIUS, 4., true))
            .popup_starting_style(|s| menu_starting_style(s, true))
            .popup_ending_style(|s| menu_ending_style(s, true))
            .children(vec![
                menu_item(ct.chain_edit_action, ready, move || {
                    state.open_edit(k, &edit_for_menu);
                })
                .into_element(),
                menu_item(
                    if testing_this {
                        t().home.testing_delay
                    } else {
                        ct.chain_test_delay
                    },
                    can_test,
                    move || {
                        session::send(Message::Proxy(clashlite::proxy::Request::NodeDelay(
                            probe_name.clone(),
                        )))
                    },
                )
                .into_element(),
                menu_item(ct.chain_copy_action, ready, move || {
                    state.open_duplicate(&copy_clone, &existing_for_copy);
                })
                .into_element(),
                menu_separator().into_element(),
                menu_item(ct.chain_delete_action, ready, move || {
                    state.confirm_delete.set(Some(k));
                })
                .into_element(),
            ]);

        let row_body = button()
            .test_id(&format!("chain-row-{k}"))
            .flex_1()
            .min_w(px(0.))
            .py_3()
            .px_2()
            .rounded(px(CONTROL_RADIUS))
            .flex_col()
            .items_start()
            .gap(px(5.))
            .disabled(!ready)
            .cursor_pointer()
            .tooltip(icon_tooltip(full_path_tip))
            .on_press(move || state.open_edit(k, &edit_clone))
            .child(
                view()
                    .w_full()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        text(ch.name.clone())
                            .font_weight(weight_medium())
                            .text_size(px(14.))
                            .text_color(ink())
                            .number_of_lines(1)
                            .min_w(px(0.))
                            .flex_1(),
                    )
                    .child(status_bits),
            )
            .child(path_row);

        let hover = hover_fill();
        let hl_bg = selected_fill();
        rows = rows.child(
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .mx(px(-8.))
                .px_1()
                .my(px(2.))
                .rounded(px(CONTROL_RADIUS))
                .bg(if is_highlighted {
                    hl_bg
                } else {
                    nsh_core::prelude::rgba(0).into()
                })
                .transition_colors()
                .duration(220.)
                .hover(move |s| s.bg(if is_highlighted { hl_bg } else { hover }))
                .child(row_body)
                .child(more_menu),
        );
    }

    // Keep unused `i` lint clean if not directly used here.
    let _ = i;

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
        .test_id("chains-list-view")
        .key("chains-list")
        .bind_motion(&enter)
        .child(header)
        .child(
            scroll()
                .w_full()
                .max_h(px(420.))
                .scrollbar(true)
                .child(rows),
        )
}
