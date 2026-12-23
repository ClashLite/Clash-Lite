use super::*;
const LOG_PAGE: usize = 200;
type LogRow = (u64, String, String);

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

pub(in crate::ui) fn logs(i: Inputs) -> impl IntoElement {
    let f = i.logs;
    let core = i.log_core.get();
    let all = t().common.all;
    let levels: &[&str] = if core {
        &[all, "DEBUG", "INFO", "WARN", "ERROR"]
    } else {
        &[all, "INFO", "WARN", "ERROR"]
    };
    let tab = f.tab.get().min(levels.len() - 1);
    let q = f.query.get().trim().to_lowercase();
    let source = segmented_bar(
        [(t().logs.app_events, false), (t().logs.core_logs, true)]
            .into_iter()
            .map(|(label, value)| {
                segment_button(label, core == value, true, move || {
                    i.log_core.set(value);
                    f.tab.set(0);
                    f.page.set(0);
                })
                .into_element()
            })
            .collect(),
    );
    let mut controls = view().gap_3().child(
        view()
            .flex_row()
            .items_center()
            .gap_2()
            .flex_wrap()
            .child(source)
            .child(f.tabs(levels))
            .child(f.search(t().logs.search))
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(compact(t().logs.export, true, move || export(i, core)))
                    .child(compact(t().logs.clear, true, session::clear)),
            ),
    );
    let level = (tab != 0).then(|| levels[tab]);
    let limit = LOG_PAGE * (f.page.get() + 1);
    let (total, matching): (usize, Vec<LogRow>) = if core {
        let s = session::status();
        let chosen = s.prefs.core_log;
        let picker = segmented_bar(
            crate::logs::Level::ALL
                .into_iter()
                .map(|level| {
                    segment_button(level.label(), level == chosen, true, move || {
                        session::send(Message::Set(crate::preferences::Change::CoreLog(level)))
                    })
                    .into_element()
                })
                .collect(),
        );
        controls = controls.child(divider()).child(
            view()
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
                })),
        );
        let entries = session::core_logs();
        visible_rows(
            entries
                .iter()
                .map(|e| (e.time, e.level.badge(), e.text.as_str())),
            level,
            &q,
            limit,
        )
    } else {
        controls = controls.child(subtle(t().logs.session));
        let entries = session::events();
        visible_rows(
            entries
                .iter()
                .map(|(time, level, msg)| (*time, level.as_str(), msg.as_str())),
            level,
            &q,
            limit,
        )
    };
    let mut rows = view().px_4().py_2();
    let mut found = false;
    for (time, level, msg) in matching {
        if found {
            rows = rows.child(divider());
        }
        found = true;
        let level_color = match level.as_str() {
            "ERROR" => danger_color(),
            "WARN" => warn_color(),
            "DEBUG" => muted(),
            _ => accent(),
        };
        rows = rows.child(
            view()
                .flex_row()
                .items_center()
                .gap_3()
                .py(px(7.))
                .child(
                    text(crate::traffic::clock(time))
                        .w(px(64.))
                        .text_size(px(TEXT_SMALL))
                        .text_color(muted()),
                )
                .child(
                    view().w(px(52.)).child(
                        text(level)
                            .text_size(px(TEXT_SMALL))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(level_color),
                    ),
                )
                .child(text(msg).flex_1().text_size(px(TEXT_SMALL))),
        );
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
                    .child(subtle(t().common.showing(limit, total)))
                    .child(compact(t().common.show_more, true, move || {
                        f.page.set(f.page.get_untracked() + 1)
                    })),
            )
        });
    view()
        .flex_1()
        .gap_4()
        .child(
            view().px_5().items_center().child(
                view()
                    .w_full()
                    .max_w(px(CONTENT_MAX_WIDTH))
                    .child(toolbar(controls)),
            ),
        )
        .child(
            scroll()
                .test_id("logs-scroll")
                .flex_1()
                .scrollbar(true)
                .child(
                    view().px_5().pb_3().items_center().child(
                        view()
                            .w_full()
                            .max_w(px(CONTENT_MAX_WIDTH))
                            .rounded(px(CARD_RADIUS))
                            .bg(surface())
                            .border_1()
                            .border_color(edge())
                            .overflow_hidden()
                            .child(list),
                    ),
                ),
        )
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
