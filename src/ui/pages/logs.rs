use super::*;
const LOG_PAGE: usize = 200;
type LogRow = (u64, String, String);

#[cfg(target_os = "macos")]
const MONO_FONT: &str = "SF Mono";
#[cfg(windows)]
const MONO_FONT: &str = "Consolas";
#[cfg(not(any(target_os = "macos", windows)))]
const MONO_FONT: &str = "monospace";

const ICON_EXPORT: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"/><polyline points="7 10 12 15 17 10"/><line x1="12" y1="15" x2="12" y2="3"/></svg>"##;
const ICON_CLEAR: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><polyline points="3 6 5 6 21 6"/><path d="M19 6l-1 14a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2L5 6"/><path d="M10 11v6"/><path d="M14 11v6"/><path d="M9 6V4a1 1 0 0 1 1-1h4a1 1 0 0 1 1 1v2"/></svg>"##;

/// Header action buttons (Export + Clear) placed at the top-right of the Logs page header.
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
            .px(px(10.))
            .rounded(px(CONTROL_RADIUS))
            .cursor_pointer()
            .text_size(px(TEXT_SMALL))
            .text_color(muted())
            .transition()
            .duration(MOTION_FAST)
            .hover(move |s| s.bg(hover).text_color(ink()))
            .active(|s| s.opacity(PRESSED_OPACITY))
            .on_press(press)
            .child(symbol(icon, 15., muted()))
            .child(text(label).font_weight(FontWeight::MEDIUM))
    }
    view()
        .flex_row()
        .items_center()
        .gap_1()
        .child(icon_btn(ICON_EXPORT, t().logs.export, move || {
            export(i, i.log_core.get_untracked())
        }))
        .child(icon_btn(ICON_CLEAR, t().logs.clear, session::clear))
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

/// Counts every matching record in source order, but owns messages only for rows on screen.
pub(crate) fn visible_rows<'a>(
    entries: impl IntoIterator<Item = (u64, &'a str, &'a str)>,
    level: Option<&str>,
    query: &str,
    limit: usize,
) -> (usize, Vec<LogRow>) {
    let capacity = limit.min(LOG_PAGE);
    let mut rows = Vec::with_capacity(capacity);
    let mut total = 0;
    for (time, entry_level, msg) in entries {
        if level.is_some_and(|level| level != entry_level) {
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

pub(in crate::ui) fn logs(i: Inputs) -> impl IntoElement {
    let f = i.logs;
    let core = i.log_core.get();
    let zh = crate::i18n::current_tag() == "zh-CN";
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

    let (level_counts, total, matching, core_bar): (
        Vec<usize>,
        usize,
        Vec<LogRow>,
        Option<AnyElement>,
    ) = if core {
        let s = session::status();
        let chosen = s.prefs.core_log;
        let picker = segmented_bar(
            crate::logs::Level::ALL
                .into_iter()
                .map(|lvl| {
                    segment_button(lvl.label(), lvl == chosen, true, move || {
                        session::send(Message::Set(crate::preferences::Change::CoreLog(lvl)))
                    })
                    .into_element()
                })
                .collect(),
        );
        let bar = view()
            .flex_row()
            .items_center()
            .gap_2()
            .flex_wrap()
            .child(subtle(t().logs.record_level))
            .child(picker)
            .child(subtle(if s.phase != Phase::Running {
                t().logs.not_running
            } else if chosen == crate::logs::Level::Off {
                t().logs.off
            } else {
                t().logs.live
            }))
            .into_element();
        let entries = session::core_logs();
        let counts = count_levels(entries.iter().map(|e| e.level.badge()), levels);
        let (total, rows) = visible_rows(
            entries
                .iter()
                .map(|e| (e.time, e.level.badge(), e.text.as_str())),
            level,
            &q,
            limit,
        );
        (counts, total, rows, Some(bar))
    } else {
        let entries = session::events();
        let counts = count_levels(entries.iter().map(|(_, lvl, _)| lvl.as_str()), levels);
        let (total, rows) = visible_rows(
            entries
                .iter()
                .map(|(time, level, msg)| (*time, level.as_str(), msg.as_str())),
            level,
            &q,
            limit,
        );
        (counts, total, rows, None)
    };

    // Primary underline tabs: App events | Core logs
    let mut source_tabs = view().flex_row().items_center().gap_5();
    for (label, value) in [(t().logs.app_events, false), (t().logs.core_logs, true)] {
        let active = core == value;
        source_tabs = source_tabs.child(
            button()
                .cursor_pointer()
                .pb(px(8.))
                .border_b(px(2.))
                .border_color(if active {
                    accent()
                } else {
                    with_alpha(accent(), 0)
                })
                .text_size(px(TEXT_BODY))
                .text_color(if active { ink() } else { muted() })
                .transition()
                .duration(MOTION_FAST)
                .when(!active, |b| b.hover(|s| s.text_color(ink())))
                .on_press(move || {
                    i.log_core.set(value);
                    f.tab.set(0);
                    f.page.set(0);
                })
                .child(text(label).font_weight(if active {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::MEDIUM
                })),
        );
    }

    // Level filters with live counts
    let mut level_bar = view().flex_row().flex_wrap().items_center().gap_1();
    for (idx, &lvl) in levels.iter().enumerate() {
        let active = tab == idx;
        let count = level_counts.get(idx).copied().unwrap_or(0);
        let count_color = match lvl {
            "WARN" if count > 0 => warn_color(),
            "ERROR" if count > 0 => danger_color(),
            _ => muted(),
        };
        let hover = hover_fill();
        level_bar = level_bar.child(
            button()
                .cursor_pointer()
                .flex_row()
                .items_center()
                .gap(px(6.))
                .h(px(30.))
                .px(px(10.))
                .rounded(px(CONTROL_RADIUS))
                .when(active, |b| b.bg(surface_alt()))
                .transition()
                .duration(MOTION_FAST)
                .when(!active, move |b| b.hover(move |s| s.bg(hover)))
                .active(|s| s.opacity(PRESSED_OPACITY))
                .on_press(move || {
                    f.tab.set(idx);
                    f.page.set(0);
                })
                .child(
                    text(lvl)
                        .text_size(px(TEXT_SMALL))
                        .font_weight(if active {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::MEDIUM
                        })
                        .text_color(if active { ink() } else { muted() }),
                )
                .child(
                    text(count.to_string())
                        .text_size(px(TEXT_CAPTION))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(count_color),
                ),
        );
    }

    // Search input with leading search icon
    let search_box = view()
        .w(px(240.))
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
        .justify_between()
        .gap_3()
        .child(level_bar)
        .child(search_box);

    // Table header
    let table_head = view()
        .gap(px(0.))
        .child(divider())
        .child(
            view()
                .flex_row()
                .items_center()
                .gap_3()
                .px_3()
                .py(px(8.))
                .child(
                    text(if zh { "时间 ↓" } else { "Time ↓" })
                        .w(px(76.))
                        .text_size(px(TEXT_CAPTION))
                        .text_color(muted()),
                )
                .child(
                    text(if zh { "级别" } else { "Level" })
                        .w(px(58.))
                        .text_size(px(TEXT_CAPTION))
                        .text_color(muted()),
                )
                .child(
                    text(if zh { "事件内容" } else { "Message" })
                        .flex_1()
                        .text_size(px(TEXT_CAPTION))
                        .text_color(muted()),
                ),
        )
        .child(divider());

    let top_chrome = view()
        .gap_3()
        .child(view().child(source_tabs).child(divider()))
        .child(filter_row)
        .when_some(core_bar, |v, bar| v.child(bar))
        .child(table_head);

    let mut rows = view().gap(px(1.));
    let found = !matching.is_empty();
    for (time, lvl, msg) in matching {
        let clock = crate::traffic::clock(time);
        let copy_text = format!("{clock} {lvl} {msg}");
        let is_warn = lvl == "WARN";
        let is_error = lvl == "ERROR";
        let level_color = if is_error {
            danger_color()
        } else if is_warn {
            warn_color()
        } else {
            muted()
        };
        let row_bg = if is_error {
            Some(with_alpha(danger_color(), 22))
        } else if is_warn {
            Some(with_alpha(warn_color(), 20))
        } else {
            None
        };
        let stripe_color = if is_error {
            Some(danger_color())
        } else if is_warn {
            Some(warn_color())
        } else {
            None
        };
        let hover = hover_fill();
        let row = button()
            .w_full()
            .flex_row()
            .items_center()
            .gap_3()
            .pr_3()
            .pl(px(if stripe_color.is_some() { 9. } else { 12. }))
            .py(px(8.))
            .cursor_pointer()
            .when_some(row_bg, |b, bg| b.bg(bg))
            .when_some(stripe_color, |b, c| b.border_l(px(3.)).border_color(c))
            .transition()
            .duration(MOTION_FAST)
            .hover(move |s| s.bg(hover))
            .active(|s| s.opacity(PRESSED_OPACITY))
            .on_press(move || copy_log_line(i, copy_text.clone()))
            .child(
                text(clock)
                    .w(px(76.))
                    .font_family(MONO_FONT)
                    .text_size(px(TEXT_SMALL))
                    .text_color(muted()),
            )
            .child(
                text(lvl)
                    .w(px(58.))
                    .font_family(MONO_FONT)
                    .text_size(px(TEXT_SMALL))
                    .font_weight(if is_warn || is_error {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::MEDIUM
                    })
                    .text_color(level_color),
            )
            .child(
                text(msg)
                    .flex_1()
                    .text_size(px(TEXT_SMALL))
                    .text_color(ink()),
            );
        rows = rows.child(row);
    }

    let list = rows
        .when(!found, |v| {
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
        });

    let footer_left = if core {
        if zh {
            format!("内核日志 · {total} 条记录")
        } else {
            format!("Core logs · {total} records")
        }
    } else if zh {
        format!("{} · {total} 条记录", t().logs.session)
    } else {
        format!("{} · {total} records", t().logs.session)
    };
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
                        text(footer_left)
                            .text_size(px(TEXT_CAPTION))
                            .text_color(muted()),
                    )
                    .child(
                        text(if zh {
                            "点击记录复制"
                        } else {
                            "Click any row to copy"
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
        crate::logs::export(
            entries
                .iter()
                .map(|e| (e.time, e.level.badge(), e.text.as_str())),
        )
    } else {
        let events = session::events();
        crate::logs::export(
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
}
