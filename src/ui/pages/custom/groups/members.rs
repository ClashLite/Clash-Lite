use super::*;

pub(super) fn available_pane(
    state: GroupModalState,
    candidates: Arc<Vec<CandidateMember>>,
    ready: bool,
) -> impl IntoElement {
    let ct = &t().custom;
    let pool_ref = element_ref();
    let cand_for_filter = candidates.clone();
    let filtered = computed(move || {
        let tab = state.tab.get();
        let q = state.search.get();
        Arc::new(filter_candidates(&cand_for_filter, tab, &q))
    });
    let cand_for_all = candidates.clone();
    let all_label_and_enabled = computed(move || {
        let ids = filtered.get();
        let selected = state.members.get();
        let set: HashSet<&str> = selected.iter().map(String::as_str).collect();
        let all_on = !ids.is_empty()
            && ids
                .iter()
                .all(|&idx| set.contains(cand_for_all[idx].name.as_str()));
        (ids.len(), all_on)
    });

    let cand_toggle_all = candidates.clone();
    let select_all_btn = button()
        .test_id("group-select-all-btn")
        .disabled(move || !ready || all_label_and_enabled.get().0 == 0)
        .on_press(move || {
            let ids = filtered.get_untracked();
            let names: Vec<&str> = ids
                .iter()
                .map(|&idx| cand_toggle_all[idx].name.as_str())
                .collect();
            let next = toggle_all_filtered(&state.members.get_untracked(), &names);
            state.members.set(next);
            state.bump_count();
            if state.error_field.get_untracked() == Some(ErrorField::Members) {
                state.error.set(String::new());
                state.error_field.set(None);
            }
        })
        .px_1()
        .py(px(2.))
        .rounded(px(CHIP_RADIUS))
        .text_color(accent())
        .opacity(move || {
            if all_label_and_enabled.get().0 == 0 {
                0.42_f32
            } else {
                1_f32
            }
        })
        .cursor_pointer()
        .transition()
        .duration(MOTION_FAST)
        .hover(|s| s.bg(hover_fill()))
        .child(
            text(move || {
                let (count, all_on) = all_label_and_enabled.get();
                if all_on {
                    t().custom.group_deselect_all.to_owned()
                } else {
                    t().custom.group_select_all(count)
                }
            })
            .text_size(px(TEXT_CAPTION))
            .font_weight(weight_medium()),
        );

    let search_box = view()
        .w_full()
        .h(px(34.))
        .px_3()
        .rounded(px(9.))
        .border_1()
        .border_color(edge())
        .bg(control())
        .flex_row()
        .items_center()
        .gap(px(7.))
        .child(symbol(SEARCH, 14., muted()))
        .child(
            nsh_base::input()
                .test_id("group-member-search")
                .value(move || state.search.get())
                .placeholder(ct.group_search_placeholder)
                .on_change(move |v: &str| {
                    state.search.set(v.to_owned());
                    pool_ref.scroll_to_index(0, Percentage(0.), px(0.), false);
                })
                .flex_1()
                .min_w(px(0.))
                .h(px(30.))
                .text_size(px(TEXT_SMALL))
                .text_color(ink()),
        )
        .child(when(
            move || !state.search.get().is_empty(),
            move || {
                button()
                    .test_id("group-member-search-clear")
                    .on_press(move || state.search.set(String::new()))
                    .w(px(20.))
                    .h(px(20.))
                    .rounded(px(CHIP_RADIUS))
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(|s| s.bg(hover_fill()))
                    .child(symbol(WIN_CLOSE, 12., muted()))
            },
        ));

    // Underline category tabs with smooth sliding indicator.
    let tab_labels = [
        ct.group_tab_all,
        ct.group_tab_node,
        ct.group_tab_group,
        ct.group_tab_chain,
        ct.group_tab_builtin,
    ];
    let mut tab_buttons = view().flex_row().items_center().gap(px(16.));
    for (idx, label) in tab_labels.into_iter().enumerate() {
        let active = move || state.tab.get() == idx;
        tab_buttons = tab_buttons.child(
            button()
                .test_id(&format!("group-tab-{idx}"))
                .on_press(move || {
                    state.tab.set(idx);
                    let rects = state.tab_rects.get_untracked();
                    let (x, w) = rects[idx];
                    if w > 0. {
                        state.tab_x.set(x);
                        state.tab_w.set(w);
                    }
                    pool_ref.scroll_to_index(0, Percentage(0.), px(0.), false);
                })
                .on_layout(move |bounds: &nsh_core::Bounds<nsh_core::Points>| {
                    let mut rects = state.tab_rects.get_untracked();
                    let entry = (bounds.origin.x.0, bounds.size.width.0);
                    if (rects[idx].0 - entry.0).abs() > 0.5 || (rects[idx].1 - entry.1).abs() > 0.5
                    {
                        rects[idx] = entry;
                        state.tab_rects.set(rects);
                        if state.tab.get_untracked() == idx {
                            state.tab_x.set(entry.0);
                            state.tab_w.set(entry.1);
                        }
                    }
                })
                .pt_2()
                .pb(px(9.))
                .cursor_pointer()
                .text_color(move || if active() { accent() } else { muted() })
                .transition_colors()
                .duration(140.)
                .hover(move |s| s.text_color(if active() { accent() } else { ink() }))
                .child(
                    text(label)
                        .text_size(px(TEXT_CAPTION))
                        .font_weight(weight_medium())
                        .number_of_lines(1),
                ),
        );
    }

    let tabs_bar = view()
        .w_full()
        .relative()
        .border_b_1()
        .border_color(group_rule())
        .child(tab_buttons)
        .child(
            view()
                .absolute()
                .bottom_0()
                .left_0()
                .h(px(2.))
                .w(move || px(state.tab_w.get().max(18.)))
                .translate_x(move || px(state.tab_x.get()))
                .rounded(px(1.))
                .bg(accent())
                .transition()
                .duration(190.)
                .ease_out(),
        );

    let selected_set =
        computed(move || Arc::new(state.members.get().into_iter().collect::<HashSet<String>>()));
    let count_fn = move || filtered.get().len();
    let cand_row = candidates.clone();
    let cand_key = candidates.clone();
    let pool_list = nsh_core::element::list(count_fn, move |at| {
        let cand_row = cand_row.clone();
        dynamic(move || {
            let ids = filtered.get();
            let Some(&cand_idx) = ids.get(at.index()) else {
                return view().into_element();
            };
            let item = &cand_row[cand_idx];
            let name = item.name.clone();
            let name_toggle = name.clone();
            let on = selected_set.with(|s| s.contains(&name));
            let show_region = state.panel_width.get() >= 680. && !item.region_label.is_empty();
            let sel_bg = selected_fill();
            let hover = hover_fill();

            button()
                .test_id(&format!("group-pool-row-{cand_idx}"))
                .disabled(!ready)
                .tooltip(icon_tooltip(item.name.clone()))
                .on_press(move || {
                    let mut m = state.members.get_untracked();
                    if let Some(pos) = m.iter().position(|v| v == &name_toggle) {
                        m.remove(pos);
                    } else {
                        m.push(name_toggle.clone());
                        state.flash_added(name_toggle.clone());
                    }
                    state.members.set(m);
                    state.bump_count();
                    if state.error_field.get_untracked() == Some(ErrorField::Members) {
                        state.error.set(String::new());
                        state.error_field.set(None);
                    }
                })
                .w_full()
                .h(px(POOL_ROW_H))
                .px(px(9.))
                .my(px(1.))
                .rounded(px(7.))
                .flex_row()
                .items_center()
                .gap(px(9.))
                .bg(if on { sel_bg } else { rgba(0).into() })
                .cursor_pointer()
                .transition_colors()
                .duration(130.)
                .hover(move |s| s.bg(if on { sel_bg } else { hover }))
                .child(
                    view()
                        .w(px(16.))
                        .h(px(16.))
                        .flex_shrink(0.)
                        .rounded(px(5.))
                        .border_1()
                        .border_color(if on { primary_fill() } else { edge() })
                        .bg(if on { primary_fill() } else { rgba(0).into() })
                        .items_center()
                        .justify_center()
                        .transition_colors()
                        .duration(140.)
                        .child(
                            view()
                                .opacity(if on { 1_f32 } else { 0_f32 })
                                .scale(if on { 1_f32 } else { 0.72_f32 })
                                .transition()
                                .duration(150.)
                                .ease_out()
                                .child(symbol(CHECK, 11., fixed(0xffffff))),
                        ),
                )
                .child(member_icon(
                    &item.name,
                    item.kind,
                    &item.region_code,
                    FLAG_W,
                    FLAG_H,
                ))
                .child(
                    text(item.display_name.clone())
                        .flex_1()
                        .min_w(px(0.))
                        .text_size(px(13.))
                        .font_weight(weight_medium())
                        .text_color(if on { accent() } else { ink() })
                        .number_of_lines(1),
                )
                .when(show_region, |b| {
                    b.child(
                        text(item.region_label.clone())
                            .flex_shrink(0.)
                            .text_size(px(TEXT_CAPTION))
                            .text_color(muted())
                            .number_of_lines(1),
                    )
                })
                .into_element()
        })
    })
    .element_ref(&pool_ref)
    .key_at(move |idx| {
        filtered
            .get_untracked()
            .get(idx)
            .map(|&ci| cand_key[ci].name.clone())
            .unwrap_or_default()
    })
    .estimated_item_size(px(POOL_ROW_H))
    .empty(
        view()
            .py_10()
            .items_center()
            .justify_center()
            .gap_2()
            .child(symbol(SEARCH, 24., muted()))
            .child(
                text(ct.group_no_match)
                    .text_size(px(TEXT_SMALL))
                    .text_color(muted()),
            )
            .when_some(
                (!state.search.get_untracked().is_empty()).then_some(()),
                |v, _| {
                    v.child(
                        button()
                            .on_press(move || state.search.set(String::new()))
                            .px_2()
                            .py_1()
                            .rounded(px(CHIP_RADIUS))
                            .text_color(accent())
                            .cursor_pointer()
                            .hover(|s| s.bg(hover_fill()))
                            .child(text(ct.group_clear_search).text_size(px(TEXT_CAPTION))),
                    )
                },
            ),
    )
    .flex_1()
    .min_h(px(0.))
    .w_full();

    view()
        .w_full()
        .h_full()
        .min_h(px(0.))
        .pt_4()
        .pb_2()
        .pl(move || {
            if state.panel_width.get() < 580. {
                px(16.)
            } else {
                px(24.)
            }
        })
        .pr(move || {
            if state.panel_width.get() < 580. {
                px(16.)
            } else {
                px(18.)
            }
        })
        .gap(px(10.))
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    text(ct.group_available)
                        .text_size(px(14.))
                        .font_weight(weight_bold())
                        .text_color(ink()),
                )
                .child(select_all_btn),
        )
        .child(search_box)
        .child(tabs_bar)
        .child(pool_list)
}

pub(super) fn selected_pane(
    state: GroupModalState,
    candidates: Arc<Vec<CandidateMember>>,
    candidate_map: Arc<HashMap<String, usize>>,
    ready: bool,
) -> impl IntoElement {
    let ct = &t().custom;
    let right_scroll_ref = element_ref();

    let count_badge = dynamic(move || {
        let bump = state.count_bump.get();
        let count = state.members.get().len();
        let m = motion();
        if !reduce_motion() && bump > 0 {
            m.entering(
                MotionSpec::new(KeyframeTiming::new(150.).easing(EASE_OUT_EXPO))
                    .values(MotionChannel::Scale, [0.9, 1.])
                    .values(MotionChannel::Opacity, [0.65, 1.]),
            );
        }
        view()
            .key(format!("cnt-{bump}"))
            .min_w(px(22.))
            .h(px(19.))
            .px(px(6.))
            .rounded(px(999.))
            .bg(selected_fill())
            .items_center()
            .justify_center()
            .bind_motion(&m)
            .child(
                text(count.to_string())
                    .text_size(px(11.5))
                    .font_weight(weight_semibold())
                    .text_color(accent())
                    .tabular_nums(),
            )
    });

    let clear_btn = button()
        .test_id("group-clear-selected")
        .disabled(move || !ready || state.members.get().is_empty())
        .on_press(move || {
            state.members.set(Vec::new());
            state.drag.set(None);
            state.bump_count();
        })
        .px_1()
        .py(px(2.))
        .rounded(px(CHIP_RADIUS))
        .text_color(accent())
        .opacity(move || {
            if state.members.get().is_empty() {
                0_f32
            } else {
                1_f32
            }
        })
        .cursor_pointer()
        .transition()
        .duration(MOTION_FAST)
        .hover(|s| s.bg(hover_fill()))
        .child(
            text(ct.group_clear_selected)
                .text_size(px(TEXT_CAPTION))
                .font_weight(weight_medium()),
        );

    let list_body = dynamic(move || {
        let selected = state.members.get();
        if selected.is_empty() {
            return view()
                .flex_1()
                .items_center()
                .justify_center()
                .py_10()
                .gap_2()
                .child(symbol(LAYERS, 24., muted()))
                .child(
                    text(ct.group_empty_selected)
                        .text_size(px(TEXT_SMALL))
                        .font_weight(weight_medium())
                        .text_color(muted()),
                )
                .child(
                    text(ct.group_empty_selected_hint)
                        .text_size(px(TEXT_CAPTION))
                        .text_color(with_alpha(muted(), 190)),
                )
                .into_element();
        }

        let drag_now = state.drag.get();
        let exiting = state.exiting_member.get();
        let recently_added = state.recently_added.get();
        let len = selected.len();

        // For large selected counts (>120), use virtualized `list` so "Select all (5000)" stays instant.
        if len > 120 {
            let cand_v = candidates.clone();
            let cmap_v = candidate_map.clone();
            return nsh_core::element::list(
                move || state.members.get().len(),
                move |at| {
                    let cand_v = cand_v.clone();
                    let cmap_v = cmap_v.clone();
                    dynamic(move || {
                        let sel = state.members.get();
                        let Some(name) = sel.get(at.index()).cloned() else {
                            return view().into_element();
                        };
                        let missing = !cmap_v.contains_key(&name);
                        let (display, kind, code) = match cmap_v.get(&name).map(|&idx| &cand_v[idx])
                        {
                            Some(c) => (c.display_name.clone(), c.kind, c.region_code.clone()),
                            None => (
                                without_flag(&name).to_owned(),
                                MemberKind::Node,
                                String::new(),
                            ),
                        };
                        let rm_name = name.clone();
                        view()
                            .w_full()
                            .h(px(SELECTED_ROW_H))
                            .border_b_1()
                            .border_color(group_rule())
                            .flex_row()
                            .items_center()
                            .gap(px(8.))
                            .child(symbol(GRIP_VERTICAL, 14., with_alpha(muted(), 140)))
                            .child(if missing {
                                symbol(TOAST_INFO, 15., warn_color()).into_element()
                            } else {
                                member_icon(&name, kind, &code, FLAG_W, FLAG_H)
                            })
                            .child(
                                text(display)
                                    .flex_1()
                                    .min_w(px(0.))
                                    .text_size(px(13.))
                                    .font_weight(weight_medium())
                                    .text_color(if missing { warn_color() } else { ink() })
                                    .number_of_lines(1),
                            )
                            .when(missing, |v| {
                                v.child(
                                    text(ct.group_member_missing)
                                        .text_size(px(11.))
                                        .text_color(warn_color()),
                                )
                            })
                            .child(
                                button()
                                    .disabled(!ready)
                                    .on_press(move || state.remove_member_animated(rm_name.clone()))
                                    .w(px(24.))
                                    .h(px(24.))
                                    .rounded(px(CHIP_RADIUS))
                                    .items_center()
                                    .justify_center()
                                    .text_color(muted())
                                    .cursor_pointer()
                                    .hover(|s| s.bg(danger_soft()).text_color(danger_color()))
                                    .child(symbol(WIN_CLOSE, 13., muted())),
                            )
                            .into_element()
                    })
                },
            )
            .estimated_item_size(px(SELECTED_ROW_H))
            .flex_1()
            .min_h(px(0.))
            .w_full()
            .into_element();
        }

        // Standard size (<= 120): full drag-and-drop reorder with sibling displacement,
        // insertion indicator line, edge auto-scroll, and animated add/remove.
        let mut stack = view().w_full();
        for (idx, name) in selected.into_iter().enumerate() {
            let missing = !candidate_map.contains_key(&name);
            let (display, kind, code) = match candidate_map.get(&name).map(|&ci| &candidates[ci]) {
                Some(c) => (c.display_name.clone(), c.kind, c.region_code.clone()),
                None => (
                    without_flag(&name).to_owned(),
                    MemberKind::Node,
                    String::new(),
                ),
            };
            let is_dragging_this = drag_now.is_some_and(|d| d.from == idx);
            let show_drop_before = drag_now.is_some_and(|d| d.from != d.target && d.target == idx);
            let drag_offset_y = drag_now.map_or(0., |d| drag_sibling_offset(idx, d));
            let is_exiting = exiting.as_deref() == Some(name.as_str());
            let is_added = recently_added.as_deref() == Some(name.as_str());

            let rm_name = name.clone();
            let handle = {
                let mut h = view()
                    .test_id(&format!("group-selected-drag-{idx}"))
                    .w(px(20.))
                    .h(px(28.))
                    .rounded(px(CHIP_RADIUS))
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .tooltip(setting_tip(ct.group_drag_hint))
                    .hover(|s| s.bg(hover_fill()))
                    .child(symbol(GRIP_VERTICAL, 14., with_alpha(muted(), 175)));
                if ready && len > 1 {
                    let scroll_ref_move = right_scroll_ref;
                    h = h
                        .claim_touches(TouchClaim::on_start())
                        .keep_touches(true)
                        .on_responder_grant(move |_: &ResponderEvent| {
                            state.drag.set(Some(DragState {
                                from: idx,
                                target: idx,
                                delta_y: 0.,
                            }));
                        })
                        .on_responder_move(move |ev: &ResponderEvent| {
                            let cur_len = state.members.get_untracked().len();
                            let dy = ev.gesture.delta.y.0;
                            let target = compute_drag_target(idx, dy, cur_len);
                            state.drag.set(Some(DragState {
                                from: idx,
                                target,
                                delta_y: dy,
                            }));
                            // Edge auto-scroll while dragging near viewport bounds.
                            let sy = state.right_scroll_y.get_untracked();
                            let vh = state.right_view_h.get_untracked();
                            let row_y = idx as f32 * SELECTED_ROW_H + dy - sy;
                            if row_y < DRAG_SCROLL_EDGE && sy > 0. {
                                let next_sy = (sy - DRAG_SCROLL_STEP).max(0.);
                                scroll_ref_move.scroll_to_offset(px(next_sy), false);
                                state.right_scroll_y.set(next_sy);
                            } else if row_y + SELECTED_ROW_H > vh - DRAG_SCROLL_EDGE {
                                let max_sy = ((cur_len as f32 * SELECTED_ROW_H) - vh).max(0.);
                                let next_sy = (sy + DRAG_SCROLL_STEP).min(max_sy);
                                if next_sy > sy {
                                    scroll_ref_move.scroll_to_offset(px(next_sy), false);
                                    state.right_scroll_y.set(next_sy);
                                }
                            }
                        })
                        .on_responder_release(move |_: &ResponderEvent| {
                            if let Some(d) = state.drag.get_untracked()
                                && let Some(next) = reorder_selected(
                                    &state.members.get_untracked(),
                                    d.from,
                                    d.target,
                                )
                            {
                                animate_next(true);
                                state.members.set(next);
                            }
                            state.drag.set(None);
                        })
                        .on_responder_terminate(move |_: &ResponderEvent| {
                            state.drag.set(None);
                        });
                }
                h
            };

            let enter = motion();
            if is_added && !reduce_motion() {
                enter.entering(
                    MotionSpec::new(KeyframeTiming::new(180.).easing(EASE_OUT_EXPO))
                        .values(MotionChannel::Opacity, [0., 1.])
                        .values(MotionChannel::TranslateX, [8., 0.])
                        .values(MotionChannel::TranslateY, [3., 0.]),
                );
            }

            let row = view()
                .test_id(&format!("group-selected-row-{idx}"))
                .w_full()
                .h(px(SELECTED_ROW_H))
                .relative()
                .border_b_1()
                .border_color(group_rule())
                .px(px(2.))
                .flex_row()
                .items_center()
                .gap(px(8.))
                .rounded(px(6.))
                .bg(if is_dragging_this {
                    surface()
                } else if is_added {
                    selected_fill()
                } else {
                    rgba(0).into()
                })
                .translate_y(px(drag_offset_y))
                .translate_x(if is_exiting { px(8.) } else { px(0.) })
                .opacity(if is_exiting { 0_f32 } else { 1_f32 })
                .when(is_dragging_this, |v| v.scale(1.015).shadow_md())
                .when(
                    !is_dragging_this && (drag_now.is_some() || is_exiting),
                    |v| v.transition().duration(140.).ease_out(),
                )
                .when(is_added && !is_dragging_this, |v| {
                    v.transition_colors().duration(380.)
                })
                .bind_motion(&enter)
                .when(show_drop_before, |v| {
                    v.child(
                        view()
                            .absolute()
                            .top_0()
                            .left_0()
                            .right_0()
                            .h(px(2.))
                            .bg(accent()),
                    )
                })
                .child(handle)
                .child(if missing {
                    symbol(TOAST_INFO, 15., warn_color()).into_element()
                } else {
                    member_icon(&name, kind, &code, FLAG_W, FLAG_H)
                })
                .child(
                    text(display)
                        .flex_1()
                        .min_w(px(0.))
                        .text_size(px(13.))
                        .font_weight(weight_medium())
                        .text_color(if missing { warn_color() } else { ink() })
                        .number_of_lines(1)
                        .tooltip(icon_tooltip(name.clone())),
                )
                .when(missing, |v| {
                    v.child(
                        text(ct.group_member_missing)
                            .text_size(px(11.))
                            .text_color(warn_color())
                            .flex_shrink(0.),
                    )
                })
                .child(
                    button()
                        .test_id(&format!("group-selected-remove-{idx}"))
                        .accessibility_label(ct.group_member_remove)
                        .disabled(!ready)
                        .on_press(move || state.remove_member_animated(rm_name.clone()))
                        .w(px(24.))
                        .h(px(24.))
                        .rounded(px(CHIP_RADIUS))
                        .items_center()
                        .justify_center()
                        .text_color(muted())
                        .cursor_pointer()
                        .transition()
                        .duration(MOTION_FAST)
                        .hover(|s| s.bg(danger_soft()).text_color(danger_color()))
                        .active(|s| s.opacity(PRESSED_OPACITY))
                        .child(symbol(WIN_CLOSE, 13., muted())),
                );

            stack = stack.child(row);
        }

        scroll()
            .element_ref(&right_scroll_ref)
            .flex_1()
            .min_h(px(0.))
            .w_full()
            .on_scroll(move |ev: &nsh_core::element::ScrollEvent| {
                state.right_scroll_y.set(ev.offset.y.0);
            })
            .on_layout(move |bounds: &nsh_core::Bounds<nsh_core::Points>| {
                if bounds.size.height.0 > 0. {
                    state.right_view_h.set(bounds.size.height.0);
                }
            })
            .child(stack)
            .into_element()
    });

    view()
        .w_full()
        .h_full()
        .min_h(px(0.))
        .pt_4()
        .pb_3()
        .px(move || {
            if state.panel_width.get() < 580. {
                px(16.)
            } else {
                px(20.)
            }
        })
        .gap(px(10.))
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(
                            text(ct.group_selected)
                                .text_size(px(14.))
                                .font_weight(weight_bold())
                                .text_color(ink()),
                        )
                        .child(count_badge),
                )
                .child(clear_btn),
        )
        .child(list_body)
        .child(
            text(move || {
                if state.kind.get() == "fallback" {
                    t().custom.group_drag_fallback_hint
                } else {
                    t().custom.group_drag_order_hint
                }
            })
            .text_size(px(TEXT_CAPTION))
            .text_color(muted())
            .flex_shrink(0.),
        )
}
