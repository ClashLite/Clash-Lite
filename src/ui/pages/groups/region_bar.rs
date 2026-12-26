//! Responsive region shortcut bar + searchable "More regions" floating popover
//! for Proxy Groups. Replaces the legacy horizontally scrolling pill strip.

use super::*;
use crate::ui::flags::flag_badge;
use crate::ui::regions::{
    Continent, region_continent, region_display_name, region_matches_query, region_short_label,
};

/// High-frequency shortcut order. Missing regions are skipped and backfilled
/// from the remaining group regions (preserving node-count stability).
pub(super) const PREFERRED_REGIONS: &[&str] =
    &["HK", "SG", "JP", "US", "TW", "KR", "GB", "DE", "CA", "AU"];

const BAR_HEIGHT: f32 = 32.;
const BTN_HEIGHT: f32 = 28.;
const BTN_GAP: f32 = 4.;
const MIN_MORE_GAP: f32 = 10.;
const ALL_PAD_X: f32 = 10.;
const REGION_PAD_X: f32 = 8.;
const FLAG_GAP: f32 = 5.;
const MORE_CHROME_W: f32 = 8. + 14. + 5. + 4. + 12. + 8.; // pad + globe + gap + gap + chevron + pad
const POPOVER_MAX_W: f32 = 388.;
const POPOVER_MIN_W: f32 = 256.;
const POPOVER_MAX_LIST_H: f32 = 360.;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ShortcutLayout {
    pub(super) visible: Vec<String>,
    pub(super) show_more: bool,
}

/// Orders distinct group region codes deterministically: preferred regions
/// first, then the remaining codes in `group_regions` order (count desc,
/// code asc, unknown `""` last). Never depends on latency or online state.
pub(super) fn ordered_regions(regions: &[(String, usize)]) -> Vec<String> {
    let mut out = Vec::with_capacity(regions.len());
    let mut seen = HashSet::with_capacity(regions.len());
    for &pref in PREFERRED_REGIONS {
        if regions.iter().any(|(c, _)| c == pref) && seen.insert(pref) {
            out.push(pref.to_owned());
        }
    }
    for (code, _) in regions {
        if seen.insert(code.as_str()) {
            out.push(code.clone());
        }
    }
    out
}

/// Estimates rendered label width in DIPs for `TEXT_SMALL` (12.5pt) so the
/// shortcut bar never clips a button or pushes "More regions" off-screen.
pub(super) fn estimate_text_width(label: &str, font_size: f32) -> f32 {
    let mut w = 0.0_f32;
    for ch in label.chars() {
        w += if ch > '\u{2E7F}' {
            font_size * 1.05
        } else if ch.is_ascii_uppercase() || ch.is_ascii_digit() {
            font_size * 0.65
        } else if ch.is_ascii_lowercase() {
            font_size * 0.56
        } else {
            font_size * 0.36
        };
    }
    w
}

pub(super) fn region_button_width(label: &str) -> f32 {
    REGION_PAD_X * 2. + crate::ui::flags::FLAG_W + FLAG_GAP + estimate_text_width(label, TEXT_SMALL)
}

/// Packs shortcut buttons into `available_w` without horizontal scrolling,
/// wrapping, or truncation. Hides "More regions" when every region fits, and
/// promotes a selected non-shortcut region into the visible bar by replacing
/// trailing shortcuts when needed.
pub(super) fn compute_shortcut_layout(
    ordered: &[String],
    selected: Option<&str>,
    available_w: f32,
    all_label: &str,
    more_label: &str,
    label_fn: impl Fn(&str) -> String,
) -> ShortcutLayout {
    if ordered.is_empty() {
        return ShortcutLayout {
            visible: Vec::new(),
            show_more: false,
        };
    }
    let all_w = ALL_PAD_X * 2. + estimate_text_width(all_label, TEXT_SMALL);
    let widths: Vec<f32> = ordered
        .iter()
        .map(|code| region_button_width(&label_fn(code)))
        .collect();
    let total_all_fit = all_w + widths.iter().sum::<f32>() + BTN_GAP * (ordered.len() as f32);
    if available_w > 0. && total_all_fit <= available_w {
        return ShortcutLayout {
            visible: ordered.to_vec(),
            show_more: false,
        };
    }

    let more_w = MORE_CHROME_W + estimate_text_width(more_label, TEXT_SMALL);
    let budget = (available_w - more_w - MIN_MORE_GAP).max(all_w);
    let mut visible = Vec::new();
    let mut used = all_w;
    for (code, &w) in ordered.iter().zip(&widths) {
        if used + BTN_GAP + w <= budget {
            used += BTN_GAP + w;
            visible.push(code.clone());
        } else {
            break;
        }
    }

    // Ensure a selected non-shortcut region stays visible in the bar.
    if let Some(sel) = selected
        && !visible.iter().any(|c| c == sel)
        && let Some(pos) = ordered.iter().position(|c| c == sel)
    {
        let sel_w = widths[pos];
        while let Some(last) = visible.last() {
            if used + BTN_GAP + sel_w <= budget {
                break;
            }
            if let Some(last_pos) = ordered.iter().position(|c| c == last) {
                used -= BTN_GAP + widths[last_pos];
            }
            visible.pop();
        }
        if used + BTN_GAP + sel_w <= budget
            || visible.is_empty() && all_w + BTN_GAP + sel_w <= available_w - more_w
        {
            visible.push(sel.to_owned());
        }
    }

    ShortcutLayout {
        visible,
        show_more: true,
    }
}

/// Groups matching regions into fixed geographic order, skipping empty groups.
pub(super) fn grouped_filtered_regions(
    ordered: &[String],
    query: &str,
) -> Vec<(Continent, Vec<String>)> {
    let query_lower = query.trim().to_lowercase();
    let mut buckets: Vec<(Continent, Vec<String>)> = Continent::ALL
        .into_iter()
        .map(|c| (c, Vec::new()))
        .collect();
    for code in ordered {
        if !region_matches_query(code, &query_lower) {
            continue;
        }
        let cont = region_continent(code);
        if let Some((_, list)) = buckets.iter_mut().find(|(c, _)| *c == cont) {
            list.push(code.clone());
        }
    }
    buckets.retain(|(_, list)| !list.is_empty());
    buckets
}

fn popover_columns(popover_w: f32) -> usize {
    if popover_w >= 348. {
        4
    } else if popover_w >= 268. {
        3
    } else {
        2
    }
}

fn shortcut_button(
    code: Option<String>,
    label: String,
    active: bool,
    press: impl Fn() + 'static,
) -> impl IntoElement {
    let hover = hover_fill();
    let sel_bg = selected_fill();
    let sel_fg = accent();
    let is_all = code.is_none();
    let test_id = match code.as_deref() {
        None => "proxy-region-all".to_owned(),
        Some("") => "proxy-region-chip-other".to_owned(),
        Some(c) => format!("proxy-region-chip-{}", c.to_ascii_lowercase()),
    };
    button()
        .test_id(&test_id)
        .accessibility_label(label.clone())
        .on_press(press)
        .flex_row()
        .items_center()
        .flex_shrink(0.)
        .h(px(BTN_HEIGHT))
        .px(px(if is_all { ALL_PAD_X } else { REGION_PAD_X }))
        .gap(px(FLAG_GAP))
        .rounded(px(CONTROL_RADIUS))
        .bg(if active {
            sel_bg
        } else {
            fixed(0x000000).opacity(0.)
        })
        .text_color(if active { sel_fg } else { muted() })
        .cursor_pointer()
        .transition()
        .duration(MOTION_FAST)
        .when(!active, |b| b.hover(move |s| s.bg(hover).text_color(ink())))
        .active(|s| s.opacity(PRESSED_OPACITY))
        .when_some(code, |b, c| b.child(flag_badge(&c)))
        .child(
            text(label)
                .text_size(px(TEXT_SMALL))
                .font_weight(if active {
                    FontWeight::MEDIUM
                } else {
                    FontWeight::NORMAL
                })
                .number_of_lines(1),
        )
}

#[derive(Clone, Copy)]
pub(super) struct RegionBarState {
    bar_width: Signal<f32>,
    popover_open: Signal<bool>,
    region_query: Signal<String>,
    highlight_idx: Signal<Option<usize>>,
    popover_avail: Signal<(f32, f32)>,
}

impl RegionBarState {
    pub(super) fn new() -> Self {
        Self {
            bar_width: signal(0.0_f32),
            popover_open: signal(false),
            region_query: signal(String::new()),
            highlight_idx: signal(None),
            popover_avail: signal((0.0_f32, 0.0_f32)),
        }
    }
}

/// Persistent region filter bar mounted below the node search toolbar.
/// Quantizes its measured width into `12pt` steps so resizing the window
/// updates only this bar and never rebuilds the node card list.
pub(super) fn region_filter_bar(
    i: Inputs,
    group_name: String,
    regions: Vec<(String, usize)>,
    selected: Option<String>,
    state: RegionBarState,
) -> impl IntoElement {
    let RegionBarState {
        bar_width,
        popover_open,
        region_query,
        highlight_idx,
        popover_avail,
    } = state;
    let gt = &t().groups;
    let ordered = std::rc::Rc::new(ordered_regions(&regions));
    let search_ref = element_ref();
    let ordered_key = ordered.clone();
    let group_key = group_name.clone();
    // Scope ArrowUp/ArrowDown/Enter keyboard navigation strictly while the
    // popover is open so typing or navigating elsewhere is never affected.
    effect(move || {
        if !popover_open.get() {
            return;
        }
        let ordered_down = ordered_key.clone();
        let ordered_up = ordered_key.clone();
        let ordered_enter = ordered_key.clone();
        let g_enter = group_key.clone();
        on_key_with(
            "down",
            KeyOptions {
                when: nsh_core::keymap::When::Always,
                ..Default::default()
            },
            move |_| {
                let flat: Vec<String> =
                    grouped_filtered_regions(&ordered_down, &region_query.get_untracked())
                        .into_iter()
                        .flat_map(|(_, list)| list)
                        .collect();
                if !flat.is_empty() {
                    let next = match highlight_idx.get_untracked() {
                        Some(cur) => (cur + 1) % flat.len(),
                        None => 0,
                    };
                    highlight_idx.set(Some(next));
                }
            },
        );
        on_key_with(
            "up",
            KeyOptions {
                when: nsh_core::keymap::When::Always,
                ..Default::default()
            },
            move |_| {
                let flat: Vec<String> =
                    grouped_filtered_regions(&ordered_up, &region_query.get_untracked())
                        .into_iter()
                        .flat_map(|(_, list)| list)
                        .collect();
                if !flat.is_empty() {
                    let next = match highlight_idx.get_untracked() {
                        Some(0) | None => flat.len() - 1,
                        Some(cur) => cur - 1,
                    };
                    highlight_idx.set(Some(next));
                }
            },
        );
        on_key_with(
            "enter",
            KeyOptions {
                when: nsh_core::keymap::When::Always,
                ..Default::default()
            },
            move |_| {
                let flat: Vec<String> =
                    grouped_filtered_regions(&ordered_enter, &region_query.get_untracked())
                        .into_iter()
                        .flat_map(|(_, list)| list)
                        .collect();
                if let Some(pick) = highlight_idx
                    .get_untracked()
                    .and_then(|idx| flat.get(idx))
                    .or_else(|| flat.first())
                {
                    set_map_value(i.group_regions, &g_enter, pick.clone());
                    popover_open.set(false);
                    region_query.set(String::new());
                    highlight_idx.set(None);
                }
            },
        );
    });

    let ordered_bar = ordered.clone();
    let group_bar = group_name.clone();
    let sel_bar = selected.clone();
    let search_ref_open = search_ref;
    let more_label = gt.more_regions;
    let all_label = gt.all_regions;
    let search_placeholder = gt.search_regions;
    let no_match_label = gt.no_region_match;

    view()
        .test_id("proxy-region-bar")
        .w_full()
        .h(px(BAR_HEIGHT))
        .on_layout(move |bounds: &nsh_core::Bounds<nsh_core::Points>| {
            let w = bounds.size.width.0;
            if w <= 0. {
                return;
            }
            let quantized = (w / 12.).floor() * 12.;
            if (quantized - bar_width.get_untracked()).abs() >= 12. {
                bar_width.set(quantized);
            }
        })
        .child(dynamic(move || {
            let avail = bar_width.get();
            let layout = compute_shortcut_layout(
                &ordered_bar,
                sel_bar.as_deref(),
                avail,
                all_label,
                more_label,
                region_short_label,
            );
            let g_all = group_bar.clone();
            let mut left = view()
                .flex_1()
                .min_w(px(0.))
                .overflow_hidden()
                .flex_row()
                .items_center()
                .gap(px(BTN_GAP))
                .child(shortcut_button(
                    None,
                    all_label.to_owned(),
                    sel_bar.is_none(),
                    move || {
                        set_map_value(i.group_regions, &g_all, String::new());
                        popover_open.set(false);
                    },
                ));
            for code in layout.visible {
                let active = sel_bar.as_deref() == Some(code.as_str());
                let label = region_short_label(&code);
                let g_pick = group_bar.clone();
                let pick_code = code.clone();
                left = left.child(shortcut_button(Some(code), label, active, move || {
                    set_map_value(
                        i.group_regions,
                        &g_pick,
                        if active {
                            String::new()
                        } else {
                            pick_code.clone()
                        },
                    );
                    popover_open.set(false);
                }));
            }

            let mut row = view()
                .flex_row()
                .items_center()
                .justify_between()
                .w_full()
                .h(px(BAR_HEIGHT))
                .gap(px(8.))
                .child(left);

            if layout.show_more {
                let ordered_pop = ordered_bar.clone();
                let group_pop = group_bar.clone();
                let sel_pop = sel_bar.clone();
                let search_ref_focus = search_ref_open;
                let hover = hover_fill();
                let sel_bg = selected_fill();
                let trigger = button()
                    .test_id("proxy-region-more")
                    .accessibility_label(more_label)
                    .flex_row()
                    .items_center()
                    .flex_shrink(0.)
                    .h(px(BTN_HEIGHT))
                    .px(px(8.))
                    .gap(px(5.))
                    .rounded(px(CONTROL_RADIUS))
                    .bg(move || {
                        if popover_open.get() {
                            sel_bg
                        } else {
                            fixed(0x000000).opacity(0.)
                        }
                    })
                    .cursor_pointer()
                    .transition()
                    .duration(MOTION_FAST)
                    .hover(move |s| {
                        s.bg(if popover_open.get_untracked() {
                            sel_bg
                        } else {
                            hover
                        })
                    })
                    .active(|s| s.opacity(PRESSED_OPACITY))
                    .child(dynamic(move || {
                        let color = if popover_open.get() {
                            accent()
                        } else {
                            muted()
                        };
                        symbol(EARTH, 14., color)
                    }))
                    .child(
                        text(more_label)
                            .text_size(px(TEXT_SMALL))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(move || {
                                if popover_open.get() {
                                    accent()
                                } else {
                                    muted()
                                }
                            })
                            .number_of_lines(1),
                    )
                    .child(
                        view()
                            .transition()
                            .duration(MOTION_MENU_IN)
                            .ease_out()
                            .rotate(move || {
                                Radians(if popover_open.get() {
                                    std::f32::consts::PI
                                } else {
                                    0.
                                })
                            })
                            .child(dynamic(move || {
                                let color = if popover_open.get() {
                                    accent()
                                } else {
                                    muted()
                                };
                                symbol(ARROW_DOWN, 12., color)
                            })),
                    );

                let pop = nsh_base::popover()
                    .open(move || Some(popover_open.get()))
                    .on_open_change(move |ev: &nsh_base::PopoverEvent| {
                        if let nsh_base::PopoverEvent::OpenChange(open, _) = *ev {
                            popover_open.set(open);
                            if !open {
                                region_query.set(String::new());
                                highlight_idx.set(None);
                            }
                        }
                    })
                    .on_open(move || {
                        highlight_idx.set(None);
                        search_ref_focus.focus();
                    })
                    .on_position(move |ev: &nsh_base::PopoverEvent| {
                        if let nsh_base::PopoverEvent::Position(_, _, available) = *ev {
                            let prev = popover_avail.get_untracked();
                            let next = (available.width.0, available.height.0);
                            if (next.0 - prev.0).abs() >= 8. || (next.1 - prev.1).abs() >= 8. {
                                popover_avail.set(next);
                            }
                        }
                    })
                    .placement(nsh_core::overlay::Placement::Bottom)
                    .align(nsh_core::overlay::Align::End)
                    .offset(px(6.))
                    .margin(px(8.))
                    .close_on_escape(true)
                    .close_on_press_outside(true)
                    .popup_style(|s| menu_popup_style(s, POPOVER_MIN_W, CARD_RADIUS, 14., true))
                    .popup_starting_style(|s| menu_starting_style(s, true))
                    .popup_ending_style(|s| menu_ending_style(s, true))
                    .trigger(trigger)
                    .child(dynamic(move || {
                        let (avail_w, avail_h) = popover_avail.get();
                        let pop_w = if avail_w > 0. {
                            (avail_w - 28.).clamp(POPOVER_MIN_W, POPOVER_MAX_W)
                        } else {
                            POPOVER_MAX_W
                        };
                        let inner_w = (pop_w - 28.).max(POPOVER_MIN_W - 28.);
                        let list_max_h = if avail_h > 0. {
                            (avail_h - 92.).clamp(120., POPOVER_MAX_LIST_H)
                        } else {
                            POPOVER_MAX_LIST_H
                        };
                        let cols = popover_columns(pop_w);
                        let q = region_query.get();
                        let search_bar = view()
                            .flex_row()
                            .items_center()
                            .gap(px(8.))
                            .h(px(BTN_H))
                            .px(px(10.))
                            .rounded(px(CONTROL_RADIUS))
                            .bg(control())
                            .border_1()
                            .border_color(edge())
                            .child(symbol(SEARCH, 14., muted()))
                            .child(
                                nsh_base::input()
                                    .test_id("proxy-region-search")
                                    .element_ref(&search_ref_open)
                                    .value(move || region_query.get())
                                    .placeholder(search_placeholder)
                                    .on_change(move |next: &str| {
                                        region_query.set(next.to_owned());
                                        highlight_idx.set(if next.trim().is_empty() {
                                            None
                                        } else {
                                            Some(0)
                                        });
                                    })
                                    .flex_1()
                                    .min_w(px(0.))
                                    .h(px(BTN_H))
                                    .text_size(px(TEXT_SMALL))
                                    .text_color(ink()),
                            )
                            .when(!q.is_empty(), |v| {
                                v.child(
                                    button()
                                        .test_id("proxy-region-search-clear")
                                        .accessibility_label(t().common.clear)
                                        .on_press(move || {
                                            region_query.set(String::new());
                                            highlight_idx.set(None);
                                            search_ref_open.focus();
                                        })
                                        .w(px(18.))
                                        .h(px(18.))
                                        .rounded(px(4.))
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .hover(|s| s.bg(hover_fill()))
                                        .child(symbol(WIN_CLOSE, 11., muted())),
                                )
                            });

                        let groups = grouped_filtered_regions(&ordered_pop, &q);
                        let list_body = if groups.is_empty() {
                            view()
                                .w_full()
                                .py(px(28.))
                                .items_center()
                                .justify_center()
                                .child(subtle(no_match_label))
                        } else {
                            let hi = highlight_idx.get();
                            let mut flat_idx = 0usize;
                            let mut body = view().gap(px(4.));
                            for (g_idx, (cont, codes)) in groups.into_iter().enumerate() {
                                if g_idx > 0 {
                                    body = body.child(
                                        view().my(px(6.)).h(px(1.)).w_full().bg(group_rule()),
                                    );
                                }
                                body = body.child(
                                    text(cont.label())
                                        .text_size(px(TEXT_CAPTION))
                                        .text_color(muted())
                                        .px(px(6.))
                                        .pb(px(4.)),
                                );
                                for chunk in codes.chunks(cols) {
                                    let mut r = view().flex_row().gap(px(4.)).mb(px(2.));
                                    for code in chunk {
                                        let active = sel_pop.as_deref() == Some(code.as_str());
                                        let focused = hi == Some(flat_idx);
                                        flat_idx += 1;
                                        let g_pick = group_pop.clone();
                                        let pick_code = code.clone();
                                        let display = region_display_name(code);
                                        let item_id = if code.is_empty() {
                                            "proxy-region-option-other".to_owned()
                                        } else {
                                            format!(
                                                "proxy-region-option-{}",
                                                code.to_ascii_lowercase()
                                            )
                                        };
                                        let hover = hover_fill();
                                        let sel_bg = selected_fill();
                                        let sel_edge = selected_edge();
                                        r = r.child(
                                            button()
                                                .test_id(&item_id)
                                                .accessibility_label(display.clone())
                                                .on_press(move || {
                                                    set_map_value(
                                                        i.group_regions,
                                                        &g_pick,
                                                        pick_code.clone(),
                                                    );
                                                    popover_open.set(false);
                                                    region_query.set(String::new());
                                                    highlight_idx.set(None);
                                                })
                                                .flex_1()
                                                .min_w(px(0.))
                                                .h(px(30.))
                                                .px(px(6.))
                                                .rounded(px(CHIP_RADIUS))
                                                .flex_row()
                                                .items_center()
                                                .gap(px(6.))
                                                .bg(if active {
                                                    sel_bg
                                                } else if focused {
                                                    hover
                                                } else {
                                                    fixed(0x000000).opacity(0.)
                                                })
                                                .when(focused && !active, |b| {
                                                    b.border_1().border_color(sel_edge)
                                                })
                                                .text_color(if active { accent() } else { ink() })
                                                .cursor_pointer()
                                                .transition_colors()
                                                .duration(MOTION_FAST)
                                                .hover(
                                                    move |s| {
                                                        if !active { s.bg(hover) } else { s }
                                                    },
                                                )
                                                .child(flag_badge(code))
                                                .child(
                                                    text(display)
                                                        .text_size(px(TEXT_SMALL))
                                                        .font_weight(if active {
                                                            FontWeight::MEDIUM
                                                        } else {
                                                            FontWeight::NORMAL
                                                        })
                                                        .number_of_lines(1)
                                                        .min_w(px(0.)),
                                                ),
                                        );
                                    }
                                    for _ in chunk.len()..cols {
                                        r = r.child(view().flex_1());
                                    }
                                    body = body.child(r);
                                }
                            }
                            body
                        };

                        view()
                            .test_id("proxy-region-popover")
                            .w(px(inner_w))
                            .gap(px(10.))
                            .child(search_bar)
                            .child(
                                scroll()
                                    .max_h(px(list_max_h))
                                    .w_full()
                                    .scrollbar(true)
                                    .child(list_body),
                            )
                    }));
                row = row.child(pop);
            }

            row
        }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(codes: &[&str]) -> Vec<(String, usize)> {
        codes
            .iter()
            .enumerate()
            .map(|(i, c)| ((*c).to_owned(), 100 - i))
            .collect()
    }

    #[test]
    fn ordered_regions_prefers_common_then_preserves_stable_tail() {
        let input = list(&["FR", "DE", "ZZ", "US", "JP", "HK", "", "SG", "HK"]);
        let ordered = ordered_regions(&input);
        assert_eq!(ordered, vec!["HK", "SG", "JP", "US", "DE", "FR", "ZZ", ""]);
    }

    #[test]
    fn shortcut_layout_hides_more_when_all_fit_and_promotes_selected_when_narrow() {
        let few = vec!["HK".into(), "SG".into(), "JP".into()];
        let all_fit =
            compute_shortcut_layout(&few, None, 600., "全部", "更多地区", |c| c.to_owned());
        assert!(!all_fit.show_more);
        assert_eq!(all_fit.visible, few);

        let many: Vec<String> = [
            "HK", "SG", "JP", "US", "TW", "KR", "GB", "DE", "CA", "AU", "BR", "AR", "ZA",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect();
        let narrow = compute_shortcut_layout(&many, None, 360., "全部", "更多地区", |c| {
            c.to_owned()
        });
        assert!(narrow.show_more);
        assert!(!narrow.visible.is_empty());
        assert!(narrow.visible.len() < many.len());

        // Selecting a non-shortcut region promotes it into the visible bar.
        let promoted =
            compute_shortcut_layout(&many, Some("ZA"), 360., "全部", "更多地区", |c| {
                c.to_owned()
            });
        assert!(promoted.show_more);
        assert!(promoted.visible.iter().any(|c| c == "ZA"));

        // Clearing back to "All" restores the preferred order.
        let reset = compute_shortcut_layout(&many, None, 360., "全部", "更多地区", |c| {
            c.to_owned()
        });
        assert_eq!(reset.visible, narrow.visible);
    }

    #[test]
    fn grouped_filtered_regions_matches_iso_en_zh_and_skips_empty_groups() {
        let codes: Vec<String> = ["HK", "DE", "US", "BR", "AU", "ZA", ""]
            .into_iter()
            .map(str::to_owned)
            .collect();
        let all = grouped_filtered_regions(&codes, "");
        assert_eq!(all.len(), 6);
        assert_eq!(all[0].0, Continent::Asia);
        assert_eq!(all[1].0, Continent::Europe);
        assert_eq!(all[2].0, Continent::Americas);
        assert_eq!(all[2].1, vec!["US", "BR"]);

        let by_iso = grouped_filtered_regions(&codes, "de");
        assert_eq!(by_iso, vec![(Continent::Europe, vec!["DE".into()])]);

        let by_en = grouped_filtered_regions(&codes, "brazil");
        assert_eq!(by_en, vec![(Continent::Americas, vec!["BR".into()])]);

        let by_zh = grouped_filtered_regions(&codes, "香港");
        assert_eq!(by_zh, vec![(Continent::Asia, vec!["HK".into()])]);

        assert!(grouped_filtered_regions(&codes, "nonexistent-xyz").is_empty());
    }
}
