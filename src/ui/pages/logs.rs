use super::*;
use crate::ui::icons::ICON_EXPORT;
use clashlite::logs::{LOG_PAGE, LogRow, visible_rows};
use std::{collections::VecDeque, sync::Arc};

#[cfg(target_os = "macos")]
const MONO_FONT: &str = "SF Mono";
#[cfg(windows)]
const MONO_FONT: &str = "Consolas";
#[cfg(not(any(target_os = "macos", windows)))]
const MONO_FONT: &str = "monospace";

const ICON_PAUSE: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.6" stroke-linecap="round" stroke-linejoin="round"><path d="M8 5v14M16 5v14"/></svg>"##;
const ICON_RESUME: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M7 4l12 8-12 8Z"/></svg>"##;
const ICON_CLEAR: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M3 6h18M9 6V3h6v3M5 6l1 14q0 1 2 1h8q2 0 2-1l1-14M10 10v7M14 10v7"/></svg>"##;
const ICON_APP_EVENTS: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><path d="M9 3h6q5 0 5 5v8q0 5-5 5H9q-5 0-5-5V8q0-5 5-5Z"/><path d="M8 9h8M8 12.5h8M8 16h5"/></svg>"##;
const ICON_CORE_LOGS: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.65" stroke-linecap="round" stroke-linejoin="round"><rect x="2" y="4" width="20" height="16" rx="4"/><path d="m6 9 3 3-3 3m6 0h5"/></svg>"##;
const ICON_FILTER: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M3 8h6M15 8h6"/><circle cx="12" cy="8" r="2.5"/><path d="M3 16h10M19 16h2"/><circle cx="16" cy="16" r="2.5"/></svg>"##;
const ICON_SORT: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="m21 16-4 4-4-4m4 4V4M3 8l4-4 4 4M7 4v16"/></svg>"##;

// Session buffers use copy-on-write, so pausing does not stop either producer.
#[derive(Clone, PartialEq)]
pub(in crate::ui) struct Snapshot {
    events: Arc<VecDeque<LogRow>>,
    core: Arc<VecDeque<clashlite::logs::Entry>>,
}

fn level_dot(level: &str) -> View {
    status_dot(
        match level {
            "ERROR" => danger_color(),
            "WARN" => warn_color(),
            _ => muted(),
        },
        5.,
    )
}

fn copy_log_line(i: Inputs, line: String) {
    run_task(i.owner, async move {
        let result = nsh_core::element::set_clipboard_text(line).await;
        if matches!(result, nsh_core::element::ClipboardWrite::Failed) {
            i.notify_error(t().files.copy_failed);
        } else {
            i.notify_info(t().groups.copied);
        }
    });
}

pub(in crate::ui) const CORE_LEVELS: [&str; 4] = ["DEBUG", "INFO", "WARN", "ERROR"];
pub(in crate::ui) const DEFAULT_CORE_LEVELS: u8 = 0b1110;
const ALL_CORE_LEVELS: u8 = 0b1111;

fn core_level_bit(level: &str) -> u8 {
    match level {
        "DEBUG" => 1 << 0,
        "INFO" => 1 << 1,
        "WARN" => 1 << 2,
        "ERROR" => 1 << 3,
        _ => 0,
    }
}

fn core_level_label(mask: u8, all_label: &'static str) -> String {
    if mask & ALL_CORE_LEVELS == ALL_CORE_LEVELS {
        return all_label.to_owned();
    }
    let picked: Vec<&str> = CORE_LEVELS
        .iter()
        .enumerate()
        .filter(|(idx, _)| mask & (1 << idx) != 0)
        .map(|(_, &name)| name)
        .collect();
    if picked.is_empty() {
        "—".to_owned()
    } else {
        picked.join(" · ")
    }
}

fn visible_rows_mask<'a>(
    entries: impl IntoIterator<Item = (u64, &'a str, &'a str)>,
    mask: u8,
    query: &str,
    limit: usize,
) -> (usize, Vec<LogRow>) {
    let capacity = limit.min(LOG_PAGE);
    let mut rows = Vec::with_capacity(capacity);
    let mut total = 0;
    for (time, entry_level, msg) in entries {
        if mask & core_level_bit(entry_level) == 0 {
            continue;
        }
        if !query.is_empty() && !msg.to_lowercase().contains(query) {
            continue;
        }
        total += 1;
        if rows.len() < limit {
            rows.push((time, entry_level.to_owned(), msg.to_owned()));
        }
    }
    (total, rows)
}

fn repeat_runs(rows: &[LogRow]) -> Vec<std::ops::Range<usize>> {
    if rows.is_empty() {
        return Vec::new();
    }
    let mut runs = Vec::new();
    let mut start = 0;
    for i in 1..rows.len() {
        if rows[i].1 != rows[start].1 || rows[i].2 != rows[start].2 {
            runs.push(start..i);
            start = i;
        }
    }
    runs.push(start..rows.len());
    runs
}

fn count_levels<'a>(entries: impl IntoIterator<Item = &'a str>, levels: &[&str]) -> Vec<usize> {
    let mut counts = vec![0usize; levels.len()];
    for entry_level in entries {
        counts[0] += 1;
        for (idx, &lvl) in levels.iter().enumerate().skip(1) {
            if entry_level == lvl {
                counts[idx] += 1;
                break;
            }
        }
    }
    counts
}

pub(in crate::ui) fn logs_with(i: Inputs, rev: Signal<u64>) -> impl IntoElement {
    dynamic(move || {
        let _ = rev.get();
        logs(i)
    })
}

pub(in crate::ui) fn logs(i: Inputs) -> impl IntoElement {
    #[cfg(target_os = "android")]
    let dock = Some(crate::ui::mobile_nav::dock_space());
    #[cfg(not(target_os = "android"))]
    let dock = None;
    logs_layout(i, dock)
}

pub(in crate::ui) fn logs_layout(i: Inputs, dock: Option<f32>) -> impl IntoElement {
    let f = i.logs;
    let l = &t().logs;
    let core = i.log_core.get();
    let paused = i.log_snapshot.get();
    let is_paused = paused.is_some();
    let ascending = i.log_ascending.get();
    let expanded = i.log_expanded.get();
    let core_mask = i.log_core_levels.get() & ALL_CORE_LEVELS;
    let levels: &[&str] = if core {
        &[l.all_levels, "DEBUG", "INFO", "WARN", "ERROR"]
    } else {
        &[l.all_levels, "INFO", "WARN", "ERROR"]
    };
    let tab = f.tab.get().min(levels.len() - 1);
    let q = f.query.get().trim().to_lowercase();
    let level = (tab != 0).then(|| levels[tab]);
    let limit = LOG_PAGE * (f.page.get() + 1);

    fn ordered<T>(entries: &VecDeque<T>, ascending: bool) -> Box<dyn Iterator<Item = &T> + '_> {
        if ascending {
            Box::new(entries.iter().rev())
        } else {
            Box::new(entries.iter())
        }
    }
    let (level_counts, total, matching): (Vec<usize>, usize, Vec<LogRow>) = if core {
        let entries = paused
            .as_ref()
            .map(|s| s.core.clone())
            .unwrap_or_else(session::core_logs);
        let counts = count_levels(entries.iter().map(|e| e.level.badge()), levels);
        let (total, rows) = visible_rows_mask(
            ordered(&entries, ascending).map(|e| (e.time, e.level.badge(), e.text.as_str())),
            core_mask,
            &q,
            limit,
        );
        (counts, total, rows)
    } else {
        let entries = paused
            .as_ref()
            .map(|s| s.events.clone())
            .unwrap_or_else(session::events);
        let counts = count_levels(entries.iter().map(|(_, lvl, _)| lvl.as_str()), levels);
        let (total, rows) = visible_rows(
            ordered(&entries, ascending)
                .map(|(time, level, msg)| (*time, level.as_str(), msg.as_str())),
            level,
            &q,
            limit,
        );
        (counts, total, rows)
    };

    // Header row: Title + raised Pause/Resume button + Export + Clear + Search
    let pause_btn = chip_action(
        if is_paused { l.resume } else { l.pause },
        Some(if is_paused { ICON_RESUME } else { ICON_PAUSE }),
        false,
        true,
        move || {
            i.log_snapshot.set((!is_paused).then(|| Snapshot {
                events: session::events(),
                core: session::core_logs(),
            }));
        },
    )
    .test_id("logs-pause-btn");

    let export_btn = chip_action(l.export, Some(ICON_EXPORT), false, true, move || {
        export(i, i.log_core.get_untracked())
    });

    let clear_btn = chip_action(l.clear, Some(ICON_CLEAR), false, true, move || {
        session::clear();
        i.log_expanded.set(None);
        i.log_snapshot.set(None);
        i.logs.page.set(0);
    });

    let mobile = dock.is_some();
    let search_box = view()
        .when(!mobile, |v| v.w(px(210.)).min_w(px(140.)).ml(px(10.)))
        .when(mobile, |v| v.flex_1().min_w(px(0.)))
        .h(px(if mobile { 34. } else { 30. }))
        .px(px(8.))
        .rounded(px(CONTROL_RADIUS))
        .bg(surface())
        .border_1()
        .border_color(edge())
        .flex_row()
        .items_center()
        .gap(px(8.))
        .child(symbol(SEARCH, 15., muted()))
        .child(
            nsh_base::input()
                .test_id("logs-search")
                .value(move || f.query.get())
                .on_change(move |q: &str| {
                    f.query.set(q.to_owned());
                    f.page.set(0);
                })
                .placeholder(l.search)
                .flex_1()
                .h(px(28.))
                .text_size(px(TEXT_SMALL))
                .bg(rgba(0)),
        );

    // Tab bar with linear icons, brand-blue active state, sliding underline, and level dropdown
    let source_specs = [
        (l.core_logs, ICON_CORE_LOGS, true),
        (l.app_events, ICON_APP_EVENTS, false),
    ];
    let source_widths: Vec<f32> = source_specs
        .iter()
        .map(|(label, _, _)| {
            let text_w: f32 = label
                .chars()
                .map(|c| if c.is_ascii() { 7.6 } else { 13.8 })
                .sum();
            (17. + 7. + text_w + 6.).ceil().max(84.)
        })
        .collect();
    let source_gap = if mobile { 16. } else { 25_f32 };
    let source_active_idx = usize::from(!core);
    let source_indicator_x = if source_active_idx == 0 {
        0.
    } else {
        source_widths[0] + source_gap
    };
    let source_indicator_w = source_widths[source_active_idx];
    let mut source_row = view()
        .h(px(42.))
        .flex_row()
        .items_center()
        .gap(px(source_gap));
    for (idx, (label, icon, value)) in source_specs.into_iter().enumerate() {
        let active = core == value;
        let tab_color = if active { accent() } else { muted() };
        source_row = source_row.child(
            button()
                .cursor_pointer()
                .w(px(source_widths[idx]))
                .h(px(42.))
                .flex_row()
                .items_center()
                .justify_center()
                .gap(px(8.))
                .text_size(px(TEXT_BODY))
                .text_color(tab_color)
                .transition_colors()
                .duration(MOTION_FAST)
                .when(!active, |b| b.hover(|s| s.text_color(ink())))
                .on_press(move || {
                    i.log_core.set(value);
                    i.log_expanded.set(None);
                    f.tab.set(0);
                    f.page.set(0);
                })
                .child(symbol(icon, 17., tab_color))
                .child(text(label).number_of_lines(1).font_weight(if active {
                    FontWeight::MEDIUM
                } else {
                    crate::ui::components::weight_medium()
                })),
        );
    }
    let source_indicator = view()
        .key("logs-source-indicator")
        .absolute()
        .bottom(px(0.))
        .left(px(0.))
        .h(px(2.))
        .w(px(source_indicator_w))
        .rounded(px(PILL_RADIUS))
        .bg(accent())
        .pointer_events(PointerEvents::None)
        .transition_transform()
        .ease_spring(pill_spring())
        .translate_x(px(source_indicator_x));
    let source_tabs = view().child(source_row).child(source_indicator);

    let level_label = if core {
        core_level_label(core_mask, l.all_levels)
    } else {
        levels[tab].to_owned()
    };
    let mut level_menu = nsh_base::menu()
        .align(nsh_core::overlay::Align::End)
        .offset(px(4.))
        .margin(px(8.))
        .trigger(
            view()
                .test_id("logs-level-trigger")
                .accessible(true)
                .flex_row()
                .items_center()
                .gap(px(6.))
                .h(px(30.))
                .px(px(8.))
                .rounded(px(CHIP_RADIUS))
                .text_size(px(TEXT_SMALL))
                .text_color(muted())
                .cursor_pointer()
                .transition()
                .duration(MOTION_FAST)
                .hover(|s| s.bg(hover_fill()).text_color(ink()))
                .child(symbol(ICON_FILTER, 15., muted()))
                .child(
                    text(level_label)
                        .number_of_lines(1)
                        .font_weight(FontWeight::MEDIUM),
                )
                .child(symbol(ARROW_DOWN, 12., muted())),
        )
        .popup_style(|s| menu_popup_style(s, 172., SUBCARD_RADIUS, 5., true))
        .popup_starting_style(|s| menu_starting_style(s, true))
        .popup_ending_style(|s| menu_ending_style(s, true));
    if core {
        let all_on = core_mask == ALL_CORE_LEVELS;
        let all_count = level_counts.first().copied().unwrap_or(0);
        let check_box = |checked: bool| {
            view()
                .w(px(14.))
                .h(px(14.))
                .rounded(px(4.))
                .border_1()
                .border_color(if checked { primary_fill() } else { edge() })
                .bg(if checked { primary_fill() } else { surface() })
                .items_center()
                .justify_center()
                .when(checked, |b| b.child(symbol(CHECK, 10., on_primary())))
        };
        let hover_all = hover_fill();
        level_menu = level_menu
            .child(
                nsh_base::menu_item()
                    .close_on_select(false)
                    .on_select(move || {
                        let cur = i.log_core_levels.get_untracked() & ALL_CORE_LEVELS;
                        i.log_core_levels.set(if cur == ALL_CORE_LEVELS {
                            0
                        } else {
                            ALL_CORE_LEVELS
                        });
                        f.page.set(0);
                    })
                    .h(px(30.))
                    .px(px(8.))
                    .rounded(px(CHIP_RADIUS))
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover_all))
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap(px(8.))
                            .child(check_box(all_on))
                            .child(
                                text(l.all_levels)
                                    .number_of_lines(1)
                                    .text_size(px(TEXT_SMALL))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(ink()),
                            ),
                    )
                    .child(
                        text(all_count.to_string())
                            .number_of_lines(1)
                            .font_family(MONO_FONT)
                            .text_size(px(TEXT_SMALL))
                            .text_color(muted()),
                    ),
            )
            .child(nsh_base::menu_separator().h(px(1.)).my_1().bg(edge()));
        for (bit_idx, &lvl) in CORE_LEVELS.iter().enumerate() {
            let bit = 1u8 << bit_idx;
            let checked = core_mask & bit != 0;
            let count = level_counts.get(bit_idx + 1).copied().unwrap_or(0);
            let hover = hover_fill();
            level_menu = level_menu.child(
                nsh_base::menu_item()
                    .test_id(&format!("logs-level-{lvl}"))
                    .close_on_select(false)
                    .on_select(move || {
                        let cur = i.log_core_levels.get_untracked() & ALL_CORE_LEVELS;
                        i.log_core_levels.set(cur ^ bit);
                        f.page.set(0);
                    })
                    .h(px(30.))
                    .px(px(8.))
                    .rounded(px(CHIP_RADIUS))
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover))
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap(px(8.))
                            .child(check_box(checked))
                            .child(
                                text(lvl)
                                    .number_of_lines(1)
                                    .text_size(px(TEXT_SMALL))
                                    .font_weight(if checked {
                                        FontWeight::MEDIUM
                                    } else {
                                        crate::ui::components::weight_medium()
                                    })
                                    .text_color(if checked { ink() } else { muted() }),
                            ),
                    )
                    .child(
                        text(count.to_string())
                            .number_of_lines(1)
                            .font_family(MONO_FONT)
                            .text_size(px(TEXT_SMALL))
                            .text_color(muted()),
                    ),
            );
        }
    } else {
        for (idx, &lvl) in levels.iter().enumerate() {
            let active = tab == idx;
            let count = level_counts.get(idx).copied().unwrap_or(0);
            let hover = hover_fill();
            level_menu = level_menu.child(
                nsh_base::menu_item()
                    .on_select(move || {
                        f.tab.set(idx);
                        f.page.set(0);
                    })
                    .h(px(30.))
                    .px(px(8.))
                    .rounded(px(CHIP_RADIUS))
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .when(active, |m| m.bg(selected_fill()))
                    .cursor_pointer()
                    .when(!active, move |m| m.hover(move |s| s.bg(hover)))
                    .child(
                        text(lvl)
                            .number_of_lines(1)
                            .text_size(px(TEXT_SMALL))
                            .font_weight(if active {
                                FontWeight::MEDIUM
                            } else {
                                crate::ui::components::weight_medium()
                            })
                            .text_color(if active { accent() } else { ink() }),
                    )
                    .child(
                        text(count.to_string())
                            .number_of_lines(1)
                            .font_family(MONO_FONT)
                            .text_size(px(TEXT_SMALL))
                            .text_color(muted()),
                    ),
            );
        }
    }

    let tab_bar = view()
        .h(px(42.))
        .flex_row()
        .items_center()
        .border_b_1()
        .border_color(edge())
        .child(source_tabs)
        .child(view().flex_1());
    let (header_bar, tab_bar) = if mobile {
        (
            view()
                .pt_3()
                .gap_2()
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(search_box)
                        .child(level_menu),
                )
                .child(
                    view()
                        .flex_row()
                        .flex_wrap()
                        .gap_2()
                        .child(pause_btn)
                        .child(export_btn)
                        .child(clear_btn),
                ),
            tab_bar,
        )
    } else {
        (
            view()
                .h(px(66.))
                .flex_row()
                .items_center()
                .gap(px(4.))
                .child(
                    text(t().pages.logs)
                        .number_of_lines(1)
                        .font_weight(crate::ui::components::weight_semibold())
                        .text_size(px(TEXT_PAGE))
                        .text_color(ink()),
                )
                .child(view().flex_1().min_w(px(8.)))
                .child(pause_btn)
                .child(export_btn)
                .child(clear_btn)
                .child(search_box),
            tab_bar.child(level_menu),
        )
    };
    // Log list rows
    let row_border = edge();
    let mut visible_entries: Vec<(usize, usize, bool, LogRow, &LogRow)> = Vec::new();
    let mut hidden = 0;
    let runs = repeat_runs(&matching);
    for run in runs {
        let count = run.len();
        let key = &matching[if ascending { run.start } else { run.end - 1 }];
        let open = expanded.as_ref() == Some(key);
        if !open {
            hidden += count - 1;
        }
        for (offset, item) in matching[run].iter().enumerate() {
            if offset > 0 && !open {
                break;
            }
            visible_entries.push((offset, count, open, item.clone(), key));
        }
    }

    let total_visible = visible_entries.len();
    let found = total_visible > 0;
    let mut rows = view().pt(px(4.));
    for (row_idx, (offset, count, open, (time, lvl, msg), key)) in
        visible_entries.into_iter().enumerate()
    {
        let is_last = row_idx + 1 == total_visible;
        let clock = clashlite::traffic::clock(time);
        let copy_text = format!("{clock} {lvl} {msg}");
        let color = match lvl.as_str() {
            "ERROR" => danger_color(),
            "WARN" => warn_color(),
            _ => muted(),
        };
        let row = view()
            .w_full()
            .flex_row()
            .items_center()
            .group()
            .when(!is_last, |v| v.border_b_1().border_color(row_border))
            .when(lvl == "WARN", |v| {
                v.bg_linear_to_r()
                    .gradient_from(rgba(0))
                    .gradient_via(with_alpha(warn_color(), 16))
                    .gradient_via_position(nsh_core::geometry::Percentage(0.14))
                    .gradient_to(rgba(0))
            })
            .when(lvl == "ERROR", |v| {
                v.bg_linear_to_r()
                    .gradient_from(rgba(0))
                    .gradient_via(with_alpha(danger_color(), 18))
                    .gradient_via_position(nsh_core::geometry::Percentage(0.14))
                    .gradient_to(rgba(0))
            })
            .hover(|s| s.bg(hover_fill()))
            .child(
                button()
                    .flex_1()
                    .min_w(px(0.))
                    .when(!mobile, |b| b.flex_row().items_center().gap(px(16.)))
                    .when(mobile, |b| b.flex_col().items_start().gap_1())
                    .px(px(4.))
                    .py(px(8.))
                    .min_h(px(41.))
                    .when(true, pressable)
                    .on_press(move || copy_log_line(i, copy_text.clone()))
                    .child(
                        view()
                            .flex_row()
                            .gap(px(if mobile { 8. } else { 16. }))
                            .items_center()
                            .child(
                                text(clock)
                                    .w(px(67.))
                                    .font_family(MONO_FONT)
                                    .text_size(px(TEXT_SMALL))
                                    .text_color(muted()),
                            )
                            .child(
                                view()
                                    .w(px(58.))
                                    .flex_row()
                                    .items_center()
                                    .gap(px(8.))
                                    .child(level_dot(&lvl))
                                    .child(
                                        text(lvl.clone())
                                            .font_family(MONO_FONT)
                                            .text_size(px(TEXT_SMALL))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(color),
                                    ),
                            ),
                    )
                    .child(
                        text(msg.clone())
                            .when(!mobile, |v| v.flex_1())
                            .when(mobile, |v| v.w_full())
                            .text_size(px(TEXT_BODY))
                            .text_color(ink()),
                    )
                    .when(!mobile, |b| {
                        b.child(
                            view()
                                .opacity(0.)
                                .group_hover(|s| s.opacity(1.))
                                .child(symbol(COPY, 14., muted())),
                        )
                    }),
            )
            .when(offset == 0 && count > 1, |v| {
                let key = key.clone();
                v.child(
                    button()
                        .flex_row()
                        .items_center()
                        .gap_1()
                        .mr_2()
                        .px_2()
                        .h(px(24.))
                        .rounded(px(CHIP_RADIUS))
                        .bg(control())
                        .when(true, pressable)
                        .on_press(move || i.log_expanded.set((!open).then(|| key.clone())))
                        .child(subtle(format!("×{count}")))
                        .child(symbol(
                            if open { ARROW_DOWN } else { CHEVRON_RIGHT },
                            12.,
                            muted(),
                        )),
                )
            });
        rows = rows.child(row);
    }

    let list = rows
        .when(!found, |v| {
            v.child(
                view()
                    .w_full()
                    .items_center()
                    .when(!mobile, |v| v.mt(px(70.)))
                    .when(mobile, |v| v.py(px(40.)))
                    .child(
                        text(t().common.no_records)
                            .text_size(px(TEXT_SMALL))
                            .text_color(muted()),
                    ),
            )
        })
        .when(total > limit, |v| {
            v.child(
                view()
                    .flex_row()
                    .justify_between()
                    .items_center()
                    .px_1()
                    .py_3()
                    .child(subtle(t().common.showing(limit, total)))
                    .child(ghost_action(t().common.show_more, true, move || {
                        f.page.set(f.page.get_untracked() + 1)
                    })),
            )
        });

    // Bottom footer bar: live status | count | sort toggle
    let (status_color, status_label) = if is_paused {
        (muted(), l.paused)
    } else if core && session::status().phase != Phase::Running {
        (muted(), l.inactive)
    } else {
        (mint(), l.updating)
    };
    let count_text = if hidden > 0 {
        format!("{} · {}", l.count(total), l.folded(hidden))
    } else {
        l.count(total)
    };
    let summary = view()
        .when(mobile, |v| {
            v.flex_1().min_w(px(0.)).items_start().gap_1().py_2()
        })
        .when(!mobile, |v| v.flex_row().items_center().gap(px(12.)))
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(8.))
                .child(status_dot(status_color, 6.))
                .child(
                    text(status_label)
                        .text_size(px(TEXT_CAPTION))
                        .text_color(muted()),
                ),
        )
        .when(!mobile, |v| v.child(view().w(px(1.)).h(px(11.)).bg(edge())))
        .child(
            text(count_text)
                .test_id("logs-count")
                .text_size(px(TEXT_CAPTION))
                .text_color(muted()),
        );
    let footer = view()
        .px(px(if mobile { 0. } else { 24. }))
        .items_center()
        .child(
            view()
                .w_full()
                .max_w(px(CONTENT_MAX_WIDTH))
                .min_h(px(49.))
                .flex_row()
                .items_center()
                .gap(px(12.))
                .border_t_1()
                .border_color(edge())
                .child(summary)
                .when(!mobile, |v| v.child(view().flex_1()))
                .child(
                    chip_action(
                        if ascending { l.oldest } else { l.newest },
                        Some(ICON_SORT),
                        false,
                        true,
                        move || {
                            i.log_ascending.set(!ascending);
                            f.page.set(0);
                        },
                    )
                    .test_id("logs-order-toggle"),
                ),
        );

    // Subtle 110px blue-gray top gradient wash across header and tab bar
    let top_gradient = view()
        .absolute()
        .top(px(0.))
        .left(px(0.))
        .right(px(0.))
        .h(px(110.))
        .pointer_events(PointerEvents::None)
        .bg_linear_to_b()
        .gradient_from(with_alpha(accent(), 10))
        .gradient_to(rgba(0));

    let (list, footer) = if let Some(space) = dock {
        let card = view()
            .child(
                view()
                    .w_full()
                    .rounded(px(CARD_RADIUS))
                    .bg(surface())
                    .border_1()
                    .border_color(edge())
                    .mt_3()
                    .px_3()
                    .child(list)
                    .child(footer),
            )
            .pb(px(space));
        (card.into_element(), None)
    } else {
        (list.into_element(), Some(footer))
    };
    let pane = view()
        .flex_1()
        .child(top_gradient)
        .child(
            view().px(px(24.)).items_center().child(
                view()
                    .w_full()
                    .max_w(px(CONTENT_MAX_WIDTH))
                    .child(header_bar)
                    .child(tab_bar),
            ),
        )
        .child(
            scroll()
                .test_id("logs-scroll")
                .flex_1()
                .scrollbar(true)
                .child(
                    view()
                        .px(px(24.))
                        .pb_2()
                        .items_center()
                        .child(view().w_full().max_w(px(CONTENT_MAX_WIDTH)).child(list)),
                ),
        );
    pane.when_some(footer, |v, f| v.child(f))
}

/// Saves every line of the chosen source, ignoring the level and search filters.
#[cfg(target_os = "android")]
pub(in crate::ui) fn diagnostic(i: Inputs, source: Option<bool>) {
    let app = session::events();
    let core = session::core_logs();
    let mut entries: Vec<_> = app
        .iter()
        .filter(|_| source != Some(true))
        .map(|(time, level, msg)| (*time, level.as_str(), msg.as_str(), false))
        .chain(
            core.iter()
                .filter(|_| source != Some(false))
                .map(|e| (e.time, e.level.badge(), e.text.as_str(), true)),
        )
        .collect();
    entries.sort_by_key(|e| e.0);
    let count = entries.len();
    let text = clashlite::logs::diagnostic(&session::status(), entries);
    save_report(i, text, count);
}

#[cfg(target_os = "android")]
fn export(i: Inputs, core: bool) {
    diagnostic(i, Some(core))
}

#[cfg(not(target_os = "android"))]
fn export(i: Inputs, core: bool) {
    let text = if core {
        let entries = session::core_logs();
        clashlite::logs::export(
            entries
                .iter()
                .map(|e| (e.time, e.level.badge(), e.text.as_str())),
        )
    } else {
        let events = session::events();
        clashlite::logs::export(
            events
                .iter()
                .map(|(time, level, msg)| (*time, level.as_str(), msg.as_str())),
        )
    };
    let count = text.lines().count();
    save_report(i, text, count);
}

fn save_report(i: Inputs, text: String, count: usize) {
    let l = &t().logs;
    run_task(i.owner, async move {
        match crate::ui::platform_io::save_text_file(
            l.export_title,
            "clash-lite-logs.txt",
            "Text",
            &["txt", "log"],
            "txt",
            text,
        )
        .await
        {
            Ok(true) => i.notify_success(&l.exported(count)),
            Ok(false) => {}
            Err(_) => i.notify_error(l.export_failed),
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logs_toolbar_and_tab_icons_parse_cleanly() {
        for svg in [
            ICON_PAUSE,
            ICON_RESUME,
            ICON_EXPORT,
            ICON_CLEAR,
            ICON_APP_EVENTS,
            ICON_CORE_LOGS,
            ICON_FILTER,
            ICON_SORT,
        ] {
            assert!(nsh_core::svg::drawing(svg).is_ok());
        }
    }

    #[test]
    fn visible_rows_counts_all_matches_but_owns_only_displayed_messages_in_order() {
        let source = [
            (50u64, "ERROR", "alpha newest"),
            (40, "INFO", "unrelated"),
            (30, "WARN", "Alpha middle"),
            (20, "DEBUG", "ALPHA oldest"),
        ];
        let entries = || {
            source
                .iter()
                .map(|(time, level, message)| (*time, *level, *message))
        };

        let (total, rows) = visible_rows(entries(), None, "alpha", 2);
        assert_eq!(total, 3);
        assert_eq!(
            rows,
            vec![
                (50, "ERROR".to_owned(), "alpha newest".to_owned()),
                (30, "WARN".to_owned(), "Alpha middle".to_owned()),
            ]
        );

        let (total, rows) = visible_rows(entries(), None, "alpha", 10);
        assert_eq!(total, 3);
        assert_eq!(rows.len(), 3);
        assert_eq!(
            rows.iter().map(|(time, _, _)| *time).collect::<Vec<_>>(),
            vec![50, 30, 20]
        );
        assert_eq!(source[0].2, "alpha newest");
    }

    #[test]
    fn core_level_mask_excludes_debug_by_default_and_formats_labels() {
        assert_eq!(DEFAULT_CORE_LEVELS & core_level_bit("DEBUG"), 0);
        assert_ne!(DEFAULT_CORE_LEVELS & core_level_bit("INFO"), 0);
        assert_ne!(DEFAULT_CORE_LEVELS & core_level_bit("WARN"), 0);
        assert_ne!(DEFAULT_CORE_LEVELS & core_level_bit("ERROR"), 0);

        assert_eq!(core_level_label(ALL_CORE_LEVELS, "All"), "All");
        assert_eq!(core_level_label(0, "All"), "—");
        assert_eq!(
            core_level_label(DEFAULT_CORE_LEVELS, "All"),
            "INFO · WARN · ERROR"
        );
        assert_eq!(core_level_label(core_level_bit("DEBUG"), "All"), "DEBUG");

        let source = [
            (40u64, "ERROR", "err"),
            (30, "WARN", "warn"),
            (20, "INFO", "info"),
            (10, "DEBUG", "dbg"),
        ];
        let entries = || source.iter().map(|&(t, l, m)| (t, l, m));
        let (total, rows) = visible_rows_mask(entries(), DEFAULT_CORE_LEVELS, "", 10);
        assert_eq!(total, 3);
        assert_eq!(
            rows.iter().map(|r| r.1.as_str()).collect::<Vec<_>>(),
            vec!["ERROR", "WARN", "INFO"]
        );
        let (total, rows) = visible_rows_mask(entries(), core_level_bit("DEBUG"), "", 10);
        assert_eq!(total, 1);
        assert_eq!(rows[0].1, "DEBUG");
    }

    #[test]
    fn visible_rows_preserves_level_filtering_and_unfiltered_order() {
        let source = [
            (80u64, "WARN", "Ärger im synthetic log"),
            (70, "INFO", "synthetic start"),
            (60, "ERROR", "synthetic failure"),
        ];
        let entries = || {
            source
                .iter()
                .map(|(time, level, message)| (*time, *level, *message))
        };

        let (total, rows) = visible_rows(entries(), Some("WARN"), "", 200);
        assert_eq!(total, 1);
        assert_eq!(rows[0].0, 80);

        let (total, rows) = visible_rows(entries(), None, "ärger", 200);
        assert_eq!(total, 1);
        assert_eq!(rows[0].2, "Ärger im synthetic log");

        let (total, rows) = visible_rows(entries(), None, "", 2);
        assert_eq!(total, 3);
        assert_eq!(
            rows.iter().map(|(time, _, _)| *time).collect::<Vec<_>>(),
            vec![80, 70]
        );
    }

    #[test]
    fn repeat_runs_groups_adjacent_level_and_message_ignoring_time() {
        let row =
            |time: u64, level: &str, message: &str| (time, level.to_owned(), message.to_owned());

        assert!(repeat_runs(&[]).is_empty());

        assert_eq!(repeat_runs(&[row(1, "INFO", "only")]), vec![0..1]);

        // Adjacent repeats form one run even when time decreases.
        let rows = vec![
            row(30, "INFO", "same"),
            row(20, "INFO", "same"),
            row(10, "INFO", "same"),
        ];
        assert_eq!(repeat_runs(&rows), vec![0..3]);

        // Non-adjacent repeats are not merged.
        let rows = vec![
            row(40, "WARN", "repeat"),
            row(30, "WARN", "repeat"),
            row(20, "INFO", "other"),
            row(10, "WARN", "repeat"),
        ];
        assert_eq!(repeat_runs(&rows), vec![0..2, 2..3, 3..4]);

        // A level change starts a new run even with the same message.
        let rows = vec![
            row(30, "INFO", "same"),
            row(20, "WARN", "same"),
            row(10, "WARN", "same"),
        ];
        assert_eq!(repeat_runs(&rows), vec![0..1, 1..3]);

        // Reverse-time order does not reorder or affect grouping by position.
        let rows = vec![
            row(30, "INFO", "first"),
            row(10, "INFO", "second"),
            row(20, "INFO", "second"),
        ];
        assert_eq!(repeat_runs(&rows), vec![0..1, 1..3]);
    }
}
