use super::*;
use clashlite::logs::{LOG_PAGE, LogRow, visible_rows};
use std::{collections::VecDeque, sync::Arc};

#[cfg(target_os = "macos")]
const MONO_FONT: &str = "SF Mono";
#[cfg(windows)]
const MONO_FONT: &str = "Consolas";
#[cfg(not(any(target_os = "macos", windows)))]
const MONO_FONT: &str = "monospace";

const ICON_EXPORT: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"/><polyline points="7 10 12 15 17 10"/><line x1="12" y1="15" x2="12" y2="3"/></svg>"##;
const ICON_CLEAR: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><polyline points="3 6 5 6 21 6"/><path d="M19 6l-1 14a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2L5 6"/><path d="M10 11v6"/><path d="M14 11v6"/><path d="M9 6V4a1 1 0 0 1 1-1h4a1 1 0 0 1 1 1v2"/></svg>"##;

// Session buffers use copy-on-write, so pausing does not stop either producer.
#[derive(Clone, PartialEq)]
pub(in crate::ui) struct Snapshot {
    events: Arc<VecDeque<LogRow>>,
    core: Arc<VecDeque<clashlite::logs::Entry>>,
}

pub(in crate::ui) fn live_status(i: Inputs, rev: Signal<u64>) -> impl IntoElement {
    dynamic(move || {
        let _ = rev.get();
        let l = &t().logs;
        let (color, label) = if i.log_snapshot.get().is_some() {
            (muted(), l.paused)
        } else if i.log_core.get() && {
            let s = session::status();
            s.phase != Phase::Running || s.prefs.core_log == clashlite::logs::Level::Off
        } {
            (muted(), l.inactive)
        } else {
            (mint(), l.updating)
        };
        view()
            .flex_row()
            .items_center()
            .gap_2()
            .child(status_dot(color, 6.))
            .child(subtle(label))
    })
}

fn level_dot(level: &str) -> View {
    status_dot(
        match level {
            "ERROR" => danger_color(),
            "WARN" => warn_color(),
            "INFO" => tone(0x8bb4ea, 0x749aca),
            _ => muted(),
        },
        6.,
    )
}

pub(in crate::ui) fn header_controls(i: Inputs) -> impl IntoElement {
    fn icon_btn(
        icon: &'static str,
        label: &'static str,
        press: impl Fn() + 'static,
    ) -> impl IntoElement {
        let hover = hover_fill();
        button()
            .flex_row()
            .items_center()
            .gap(px(6.))
            .h(px(BTN_H))
            .px_3()
            .rounded(px(CONTROL_RADIUS))
            .border_1()
            .border_color(edge())
            .bg(control())
            .text_size(px(TEXT_SMALL))
            .text_color(ink())
            .when(true, pressable)
            .hover(move |s| s.bg(hover))
            .on_press(press)
            .child(symbol(icon, 14., muted()))
            .child(text(label).font_weight(FontWeight::MEDIUM))
    }
    view()
        .flex_row()
        .items_center()
        .gap_2()
        .child(dynamic(move || {
            let paused = i.log_snapshot.get().is_some();
            compact(
                if paused {
                    t().links.resume
                } else {
                    t().links.pause
                },
                true,
                move || {
                    i.log_snapshot.set((!paused).then(|| Snapshot {
                        events: session::events(),
                        core: session::core_logs(),
                    }));
                },
            )
        }))
        .child(icon_btn(ICON_EXPORT, t().logs.export, move || {
            export(i, i.log_core.get_untracked())
        }))
        .child(icon_btn(ICON_CLEAR, t().logs.clear, move || {
            session::clear();
            i.log_expanded.set(None);
            i.log_snapshot.set(None);
            i.logs.page.set(0);
        }))
}

fn copy_log_line(i: Inputs, line: String) {
    run_task(i.owner, async move {
        let result = nsh_core::element::set_clipboard_text(line).await;
        i.notify(
            if matches!(result, nsh_core::element::ClipboardWrite::Failed) {
                t().files.copy_failed
            } else {
                t().groups.copied
            },
        );
    });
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

#[cfg(test)]
pub(in crate::ui) fn logs(i: Inputs) -> impl IntoElement {
    logs_with(i, signal(0))
}

pub(in crate::ui) fn logs_with(i: Inputs, rev: Signal<u64>) -> impl IntoElement {
    let f = i.logs;

    fn ordered<T>(entries: &VecDeque<T>, ascending: bool) -> Box<dyn Iterator<Item = &T> + '_> {
        if ascending {
            Box::new(entries.iter().rev())
        } else {
            Box::new(entries.iter())
        }
    }

    // Keep the search input, source switcher, and scroll container mounted
    // across incoming log events (`rev`) so typing and scroll state stay smooth.
    let source_tabs = dynamic(move || {
        let core = i.log_core.get();
        sliding_segmented(
            "logs-source-tabs",
            [(t().logs.app_events, false), (t().logs.core_logs, true)]
                .into_iter()
                .map(|(label, value)| {
                    SegmentSpec::new(label, core == value, true, move || {
                        i.log_core.set(value);
                        i.log_expanded.set(None);
                        f.tab.set(0);
                        f.page.set(0);
                    })
                })
                .collect(),
        )
        .test_id("logs-source-tabs")
    });

    let level_filters = dynamic(move || {
        let _ = rev.get();
        let core = i.log_core.get();
        let paused = i.log_snapshot.get();
        let all = t().common.all;
        let levels: &[&str] = if core {
            &[all, "DEBUG", "INFO", "WARN", "ERROR"]
        } else {
            &[all, "INFO", "WARN", "ERROR"]
        };
        let tab = f.tab.get().min(levels.len() - 1);
        let level_counts = if core {
            let entries = paused
                .as_ref()
                .map(|s| s.core.clone())
                .unwrap_or_else(session::core_logs);
            count_levels(entries.iter().map(|e| e.level.badge()), levels)
        } else {
            let entries = paused
                .as_ref()
                .map(|s| s.events.clone())
                .unwrap_or_else(session::events);
            count_levels(entries.iter().map(|(_, lvl, _)| lvl.as_str()), levels)
        };
        // Level filters with live counts and a shared GPU sliding highlight pill
        let level_widths: Vec<f32> = levels
            .iter()
            .enumerate()
            .map(|(idx, &lvl)| {
                let count = level_counts.get(idx).copied().unwrap_or(0);
                let label_w: f32 = lvl
                    .chars()
                    .map(|c| if c.is_ascii() { 7.4 } else { 13.0 })
                    .sum();
                let count_digits = count.to_string().len() as f32;
                let dot_w = if idx != 0 { 13. } else { 0. };
                (18. + dot_w + label_w + 6. + count_digits * 7.2).ceil()
            })
            .collect();
        let pill_left: f32 = 2. + level_widths[..tab].iter().sum::<f32>() + (tab as f32) * 2.;
        let pill_w = level_widths[tab];
        let mut level_row = view().flex_row().items_center().gap(px(2.));
        for (idx, &lvl) in levels.iter().enumerate() {
            let active = tab == idx;
            let count = level_counts.get(idx).copied().unwrap_or(0);
            let count_color = match lvl {
                _ if active => with_alpha(fixed(0xffffff), 215),
                "WARN" if count > 0 => warn_color(),
                "ERROR" if count > 0 => danger_color(),
                _ => muted(),
            };
            let hover = hover_fill();
            level_row = level_row.child(
                button()
                    .cursor_pointer()
                    .flex_row()
                    .items_center()
                    .justify_center()
                    .gap(px(6.))
                    .w(px(level_widths[idx]))
                    .h(px(26.))
                    .rounded(px(PILL_RADIUS))
                    .transition_colors()
                    .duration(MOTION_CONTROL)
                    .when(true, pressable)
                    .when(!active, move |b| b.hover(move |s| s.bg(hover)))
                    .on_press(move || {
                        f.tab.set(idx);
                        f.page.set(0);
                    })
                    .when(idx != 0, |b| {
                        b.child(if active {
                            status_dot(fixed(0xffffff), 6.)
                        } else {
                            level_dot(lvl)
                        })
                    })
                    .child(
                        text(lvl)
                            .number_of_lines(1)
                            .text_size(px(TEXT_SMALL))
                            .font_weight(if active {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::MEDIUM
                            })
                            .text_color(if active { fixed(0xffffff) } else { muted() }),
                    )
                    .child(
                        text(count.to_string())
                            .number_of_lines(1)
                            .font_family(MONO_FONT)
                            .text_size(px(TEXT_CAPTION))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(count_color),
                    ),
            );
        }
        let level_pill = view()
            .key("logs-level-pill")
            .absolute()
            .top(px(2.))
            .left(px(0.))
            .h(px(26.))
            .w(px(pill_w))
            .rounded(px(PILL_RADIUS))
            .bg(primary_fill())
            .pointer_events(PointerEvents::None)
            .transition_transform()
            .ease_spring(pill_spring())
            .translate_x(px(pill_left));
        view()
            .test_id("logs-level-filters")
            .flex_row()
            .max_w_full()
            .min_w(px(0.))
            .items_center()
            .p(px(2.))
            .rounded(px(PILL_RADIUS))
            .bg(control())
            .border_1()
            .border_color(edge())
            .child(level_pill)
            .child(level_row)
    });

    // Search input with leading search icon
    let search_box = view()
        .test_id("logs-search")
        .w(px(220.))
        .min_w(px(150.))
        .h(px(32.))
        .px(px(10.))
        .rounded(px(CONTROL_RADIUS))
        .border_1()
        .border_color(edge())
        .bg(control())
        .flex_row()
        .items_center()
        .gap_2()
        .child(symbol(SEARCH, 14., muted()))
        .child(
            nsh_base::input()
                .value(move || f.query.get())
                .on_change(move |q: &str| {
                    f.query.set(q.to_owned());
                    f.page.set(0);
                })
                .placeholder(t().logs.search)
                .flex_1()
                .h(px(30.))
                .bg(rgba(0)),
        );

    let filter_row = view()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap_2()
        .child(source_tabs)
        .child(view().w(px(1.)).h(px(18.)).bg(edge()).mx(px(2.)))
        .child(level_filters)
        .child(view().flex_1().min_w(px(8.)))
        .child(search_box);

    let core_bar = dynamic(move || {
        if !i.log_core.get() {
            return view().into_element();
        }
        let _ = rev.get();
        let s = session::status();
        let chosen = s.prefs.core_log;
        let picker = sliding_segmented(
            "logs-core-level",
            clashlite::logs::Level::ALL
                .into_iter()
                .map(|lvl| {
                    SegmentSpec::new(lvl.label(), lvl == chosen, true, move || {
                        session::send(Message::Set(clashlite::preferences::Change::CoreLog(lvl)))
                    })
                })
                .collect(),
        );
        view()
            .flex_row()
            .items_center()
            .gap_2()
            .flex_wrap()
            .child(subtle(t().logs.record_level))
            .child(picker)
            .child(subtle(if s.phase != Phase::Running {
                t().logs.not_running
            } else if chosen == clashlite::logs::Level::Off {
                t().logs.off
            } else {
                t().logs.live
            }))
            .into_element()
    });

    // Table header
    let table_head = view()
        .flex_row()
        .items_center()
        .gap_3()
        .px_3()
        .h(px(30.))
        .rounded(px(CHIP_RADIUS))
        .bg(surface_alt())
        .text_size(px(TEXT_CAPTION))
        .text_color(muted())
        .child(
            button()
                .w(px(86.))
                .flex_row()
                .items_center()
                .cursor_pointer()
                .hover(|s| s.text_color(ink()))
                .on_press(move || {
                    i.log_ascending.set(!i.log_ascending.get_untracked());
                    f.page.set(0);
                })
                .child(text(move || {
                    if i.log_ascending.get() {
                        t().logs.ascending
                    } else {
                        t().logs.col_time
                    }
                })),
        )
        .child(text(t().logs.col_level).w(px(74.)))
        .child(text(t().logs.col_message).flex_1());

    let top_chrome = view()
        .gap_3()
        .child(filter_row)
        .child(core_bar)
        .child(table_head);

    let footer_meta = signal((false, 0usize, 0usize));

    let list = dynamic(move || {
        let _ = rev.get();
        let core = i.log_core.get();
        let paused = i.log_snapshot.get();
        let ascending = i.log_ascending.get();
        let expanded = i.log_expanded.get();
        let all = t().common.all;
        let levels: &[&str] = if core {
            &[all, "DEBUG", "INFO", "WARN", "ERROR"]
        } else {
            &[all, "INFO", "WARN", "ERROR"]
        };
        let tab = f.tab.get().min(levels.len() - 1);
        let q = f.query.get().trim().to_lowercase();
        let level = (tab != 0).then(|| levels[tab]);
        let limit = LOG_PAGE * (f.page.get() + 1);
        let (total, matching) = if core {
            let entries = paused
                .as_ref()
                .map(|s| s.core.clone())
                .unwrap_or_else(session::core_logs);
            visible_rows(
                ordered(&entries, ascending).map(|e| (e.time, e.level.badge(), e.text.as_str())),
                level,
                &q,
                limit,
            )
        } else {
            let entries = paused
                .as_ref()
                .map(|s| s.events.clone())
                .unwrap_or_else(session::events);
            visible_rows(
                ordered(&entries, ascending)
                    .map(|(time, level, msg)| (*time, level.as_str(), msg.as_str())),
                level,
                &q,
                limit,
            )
        };
        let mut rows = view().gap(px(1.));
        let found = !matching.is_empty();
        let mut hidden = 0;
        for run in repeat_runs(&matching) {
            let count = run.len();
            let key = &matching[if ascending { run.start } else { run.end - 1 }];
            let open = expanded.as_ref() == Some(key);
            if !open {
                hidden += count - 1;
            }
            for (offset, (time, lvl, msg)) in matching[run].iter().enumerate() {
                if offset > 0 && !open {
                    break;
                }
                let clock = clashlite::traffic::clock(*time);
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
                    .rounded(px(CHIP_RADIUS))
                    .when(lvl == "ERROR", |v| v.bg(with_alpha(danger_color(), 16)))
                    .hover(|s| s.bg(hover_fill()))
                    .child(
                        button()
                            .flex_1()
                            .min_w(px(0.))
                            .flex_row()
                            .items_center()
                            .gap_3()
                            .px_3()
                            .py(px(8.))
                            .min_h(px(36.))
                            .when(true, pressable)
                            .on_press(move || copy_log_line(i, copy_text.clone()))
                            .child(
                                text(clock)
                                    .w(px(86.))
                                    .font_family(MONO_FONT)
                                    .text_size(px(TEXT_SMALL))
                                    .text_color(muted()),
                            )
                            .child(
                                view()
                                    .w(px(74.))
                                    .flex_row()
                                    .items_center()
                                    .gap_2()
                                    .child(level_dot(lvl))
                                    .child(
                                        text(lvl.clone())
                                            .font_family(MONO_FONT)
                                            .text_size(px(TEXT_CAPTION))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(color),
                                    ),
                            )
                            .child(
                                text(msg.clone())
                                    .flex_1()
                                    .text_size(px(TEXT_BODY))
                                    .text_color(ink()),
                            )
                            .child(
                                view()
                                    .opacity(0.)
                                    .group_hover(|s| s.opacity(1.))
                                    .child(symbol(COPY, 14., muted())),
                            ),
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
        }
        footer_meta.set((core, total, hidden));
        rows.when(!found, |v| {
            v.child(blank_state(Page::Logs, t().common.no_records))
        })
        .when(total > limit, |v| {
            v.child(
                view()
                    .flex_row()
                    .justify_between()
                    .items_center()
                    .px_3()
                    .py_3()
                    .child(subtle(t().common.showing(limit, total)))
                    .child(ghost_action(t().common.show_more, true, move || {
                        f.page.set(f.page.get_untracked() + 1)
                    })),
            )
        })
    });

    let footer = view().px_5().items_center().child(
        view()
            .w_full()
            .max_w(px(CONTENT_MAX_WIDTH))
            .child(divider())
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .py_2()
                    .child(
                        text(move || {
                            let (core, total, hidden) = footer_meta.get();
                            let left = if core {
                                t().logs.core_count(total)
                            } else {
                                t().logs.session_count(t().logs.session, total)
                            };
                            if hidden > 0 {
                                format!("{} · {}", left, t().logs.folded(hidden))
                            } else {
                                left
                            }
                        })
                        .text_size(px(TEXT_CAPTION))
                        .text_color(muted()),
                    )
                    .child(
                        text(move || {
                            if i.log_ascending.get() {
                                t().logs.oldest
                            } else {
                                t().logs.newest
                            }
                        })
                        .text_size(px(TEXT_CAPTION))
                        .text_color(muted()),
                    ),
            ),
    );

    view()
        .flex_1()
        .gap_2()
        .child(
            view().px_5().items_center().child(
                view()
                    .w_full()
                    .max_w(px(CONTENT_MAX_WIDTH))
                    .child(top_chrome),
            ),
        )
        .child(
            scroll()
                .test_id("logs-scroll")
                .flex_1()
                .scrollbar(true)
                .child(
                    view()
                        .px_5()
                        .pb_2()
                        .items_center()
                        .child(view().w_full().max_w(px(CONTENT_MAX_WIDTH)).child(list)),
                ),
        )
        .child(footer)
}
/// Saves every line of the chosen source, ignoring the level and search filters.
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
    let l = &t().logs;
    run_task(i.owner, async move {
        let Ok(Some(mut path)) = file_dialog()
            .title(l.export_title)
            .file_name("clash-lite-logs.txt")
            .filter(FileFilter::new("Text", ["txt", "log"]))
            .save_file()
            .await
        else {
            return;
        };
        if path.extension().is_none() {
            path.set_extension("txt");
        }
        match std::fs::write(&path, text) {
            Ok(()) => i.notify(&l.exported(count)),
            Err(_) => i.notify(l.export_failed),
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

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
