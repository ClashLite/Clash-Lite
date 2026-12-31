use super::*;
use crate::ui::icons::ICON_EXPORT;
use clashlite::logs::view::{ALL_CORE_LEVELS, core_level_bit, count_levels, repeat_runs};
pub(in crate::ui) use clashlite::logs::view::{CORE_LEVELS, DEFAULT_CORE_LEVELS};
#[cfg(test)]
use clashlite::logs::visible_rows;
use clashlite::logs::{LOG_PAGE, LogRow};
use nsh_core::element::computed;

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

#[derive(PartialEq)]
struct LogModel {
    counts: Vec<usize>,
    total: usize,
    rows: std::sync::Arc<Vec<LogRow>>,
    ids: std::sync::Arc<Vec<u64>>,
    visible: std::sync::Arc<Vec<DisplayRow>>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct DisplayRow {
    index: usize,
    key: u64,
    count: usize,
    open: bool,
}

#[cfg(test)]
fn matching_rows<'a>(
    entries: impl Iterator<Item = (u64, u64, &'a str, &'a str)>,
    accepts: impl Fn(&str) -> bool,
    query: &str,
    limit: usize,
) -> (usize, Vec<LogRow>, Vec<u64>) {
    let mut rows = Vec::with_capacity(limit.min(LOG_PAGE));
    let mut ids = Vec::with_capacity(rows.capacity());
    let mut total = 0;
    for (id, time, level, msg) in entries {
        if !accepts(level) || (!query.is_empty() && !msg.to_lowercase().contains(query)) {
            continue;
        }
        total += 1;
        if rows.len() < limit {
            rows.push((time, level.to_owned(), msg.to_owned()));
            ids.push(id);
        }
    }
    (total, rows, ids)
}

fn build_visible(
    rows: &[LogRow],
    ids: &[u64],
    ascending: bool,
    expanded: Option<u64>,
) -> Vec<DisplayRow> {
    let mut visible = Vec::with_capacity(rows.len());
    for run in repeat_runs(rows) {
        let key = ids[if ascending { run.start } else { run.end - 1 }];
        let open = expanded == Some(key);
        let count = run.len();
        for (offset, index) in run.enumerate() {
            if offset > 0 && !open {
                break;
            }
            visible.push(DisplayRow {
                index,
                key,
                count: if offset == 0 { count } else { 1 },
                open,
            });
        }
    }
    visible
}

/// Position 0 is the all-levels total; the rest follow `CORE_LEVELS` order
/// for core logs and INFO/WARN/ERROR for app events.
fn level_labels(core: bool) -> Vec<&'static str> {
    if core {
        vec!["", "DEBUG", "INFO", "WARN", "ERROR"]
    } else {
        vec!["", "INFO", "WARN", "ERROR"]
    }
}

/// `level_key` is the core-level mask for core logs, the tab index otherwise.
fn level_accepts(core: bool, level_key: u64, level: &str) -> bool {
    if core {
        (level_key as u8) & core_level_bit(level) != 0
    } else {
        match level_key {
            0 => true,
            1 => level == "INFO",
            2 => level == "WARN",
            3 => level == "ERROR",
            _ => false,
        }
    }
}

fn bump_count(counts: &mut [usize], labels: &[&str], level: &str, delta: isize) {
    if counts.is_empty() {
        return;
    }
    for (idx, &label) in labels.iter().enumerate().skip(1) {
        if level == label {
            counts[idx] = (counts[idx] as isize + delta).max(0) as usize;
            return;
        }
    }
}

#[derive(Clone)]
struct CachedEntry {
    id: u64,
    time: u64,
    level: String,
    text: String,
    lower: String,
}

#[derive(Default)]
struct CachedSource {
    core: bool,
    head: u64,
    arc_id: usize,
    revision: u64,
    /// Newest-first, mirroring the snapshot deque.
    entries: Vec<CachedEntry>,
    counts: Vec<usize>,
}

struct CachedView {
    core: bool,
    query: String,
    level_key: u64,
    ascending: bool,
    limit: usize,
    revision: u64,
    total: usize,
    rows: std::sync::Arc<Vec<LogRow>>,
    ids: std::sync::Arc<Vec<u64>>,
    expanded: Option<u64>,
    visible: std::sync::Arc<Vec<DisplayRow>>,
}

/// Derived log view, reused while the snapshot is unchanged and updated
/// from the cached per-entry data when entries are only appended (the
/// common live case). Any other change falls back to a rescan of the
/// cached entries, which never re-lowercases unchanged messages.
#[derive(Default)]
struct LogViewCache {
    source: Option<CachedSource>,
    view: Option<CachedView>,
}

fn cached_entry(id: u64, time: u64, level: &str, text: &str) -> CachedEntry {
    CachedEntry {
        id,
        time,
        level: level.to_owned(),
        text: text.to_owned(),
        lower: text.to_lowercase(),
    }
}

fn rebuild_source(
    src: &mut CachedSource,
    core: bool,
    head: u64,
    arc_id: usize,
    entries: &[(u64, &str, &str)],
) {
    let labels = level_labels(core);
    src.counts = count_levels(entries.iter().map(|&(_, level, _)| level), &labels);
    src.entries = entries
        .iter()
        .enumerate()
        .map(|(idx, &(time, level, text))| {
            cached_entry(head.wrapping_sub(idx as u64), time, level, text)
        })
        .collect();
    src.core = core;
    src.head = head;
    src.arc_id = arc_id;
    src.revision += 1;
}

fn entry_matches_view(core: bool, level_key: u64, query: &str, entry: &CachedEntry) -> bool {
    level_accepts(core, level_key, &entry.level)
        && (query.is_empty() || entry.lower.contains(query))
}

impl LogViewCache {
    /// `entries` is newest-first. `query` must already be trimmed and
    /// lowercased, matching the search normalization at the call site.
    #[allow(clippy::too_many_arguments)]
    fn resolve(
        &mut self,
        core: bool,
        head: u64,
        arc_id: usize,
        entries: &[(u64, &str, &str)],
        query: &str,
        level_key: u64,
        ascending: bool,
        limit: usize,
        expanded: Option<u64>,
    ) -> LogModel {
        let labels = level_labels(core);
        let mut src = self.source.take().unwrap_or_default();
        let mut changed = false;
        // Appended-only delta, precomputed against the old view before the
        // source cache mutates: new matches in newest-first (deque) order
        // and how many evicted entries matched.
        let mut delta: Option<(Vec<(u64, LogRow)>, usize)> = None;

        let same_head_len = src.core == core
            && src.head == head
            && src.entries.len() == entries.len()
            && src.counts.len() == labels.len();
        if same_head_len
            && src
                .entries
                .iter()
                .zip(entries.iter())
                .all(|(c, &(time, level, text))| {
                    c.time == time && c.level == level && c.text == text
                })
        {
            src.arc_id = arc_id;
        } else if src.core == core && src.counts.len() == labels.len() {
            let appended = head.wrapping_sub(src.head);
            let appended_len = usize::try_from(appended).ok().unwrap_or(usize::MAX);
            let retained = entries.len().checked_sub(appended_len);
            let can_append = appended > 0
                && retained.is_some_and(|retained| {
                    retained > 0
                        && retained <= src.entries.len()
                        && src.entries[..retained]
                            .iter()
                            .zip(entries[appended_len..].iter())
                            .all(|(c, &(time, level, text))| {
                                c.time == time && c.level == level && c.text == text
                            })
                });
            if can_append {
                let retained = retained.unwrap();
                if let Some(view) = &self.view
                    && view.core == core
                    && view.query == query
                    && view.level_key == level_key
                    && view.ascending == ascending
                    && view.limit == limit
                {
                    let new_matches: Vec<(u64, LogRow)> = entries[..appended_len]
                        .iter()
                        .enumerate()
                        .filter_map(|(idx, &(time, level, text))| {
                            let candidate = CachedEntry {
                                id: head.wrapping_sub(idx as u64),
                                time,
                                level: level.to_owned(),
                                text: text.to_owned(),
                                lower: text.to_lowercase(),
                            };
                            entry_matches_view(core, level_key, query, &candidate).then_some((
                                candidate.id,
                                (time, level.to_owned(), text.to_owned()),
                            ))
                        })
                        .collect();
                    let evicted_matches = src.entries[retained..]
                        .iter()
                        .filter(|e| entry_matches_view(core, level_key, query, e))
                        .count();
                    delta = Some((new_matches, evicted_matches));
                }
                let mut old = std::mem::take(&mut src.entries);
                let evicted: Vec<CachedEntry> = old.drain(retained..).collect();
                for entry in &evicted {
                    bump_count(&mut src.counts, &labels, &entry.level, -1);
                }
                let mut fresh: Vec<CachedEntry> = entries[..appended_len]
                    .iter()
                    .enumerate()
                    .map(|(idx, &(time, level, text))| {
                        cached_entry(head.wrapping_sub(idx as u64), time, level, text)
                    })
                    .collect();
                for entry in &fresh {
                    bump_count(&mut src.counts, &labels, &entry.level, 1);
                }
                fresh.extend(old);
                src.entries = fresh;
                src.counts[0] = src.entries.len();
                src.head = head;
                src.arc_id = arc_id;
                src.revision += 1;
                changed = true;
            } else {
                rebuild_source(&mut src, core, head, arc_id, entries);
                changed = true;
            }
        } else {
            rebuild_source(&mut src, core, head, arc_id, entries);
            changed = true;
        }
        let revision = src.revision;

        let key_matches = self.view.as_ref().is_some_and(|view| {
            view.core == core
                && view.query == query
                && view.level_key == level_key
                && view.ascending == ascending
                && view.limit == limit
        });

        let mut view = self.view.take().unwrap_or(CachedView {
            core,
            query: query.to_owned(),
            level_key,
            ascending,
            limit,
            revision: 0,
            total: 0,
            rows: std::sync::Arc::new(Vec::new()),
            ids: std::sync::Arc::new(Vec::new()),
            expanded: None,
            visible: std::sync::Arc::new(Vec::new()),
        });

        if key_matches && !changed {
            if view.expanded != expanded {
                view.visible =
                    std::sync::Arc::new(build_visible(&view.rows, &view.ids, ascending, expanded));
                view.expanded = expanded;
            }
        } else if changed && key_matches {
            if let Some((new_matches, evicted_matches)) = delta {
                let old_total = view.total;
                let incremental = if ascending {
                    // Old rows must hold every remaining match to refill
                    // from the front after eviction.
                    evicted_matches == 0 || old_total <= limit
                } else {
                    true
                };
                if incremental {
                    let mut rows: Vec<LogRow> = Vec::new();
                    let mut ids: Vec<u64> = Vec::new();
                    if ascending {
                        let keep_from = if old_total <= limit {
                            evicted_matches.min(view.rows.len())
                        } else {
                            0
                        };
                        rows.extend(view.rows[keep_from.min(view.rows.len())..].iter().cloned());
                        ids.extend(view.ids[keep_from.min(view.ids.len())..].iter().copied());
                        for (id, row) in new_matches.iter().rev() {
                            rows.push(row.clone());
                            ids.push(*id);
                        }
                    } else {
                        for (id, row) in &new_matches {
                            rows.push(row.clone());
                            ids.push(*id);
                        }
                        let drop_tail = if old_total <= limit {
                            evicted_matches.min(view.rows.len())
                        } else {
                            0
                        };
                        let keep = view.rows.len() - drop_tail;
                        rows.extend(view.rows[..keep].iter().cloned());
                        ids.extend(view.ids[..keep].iter().copied());
                    }
                    rows.truncate(limit);
                    ids.truncate(limit);
                    view.total = old_total - evicted_matches + new_matches.len();
                    view.rows = std::sync::Arc::new(rows);
                    view.ids = std::sync::Arc::new(ids);
                    view.visible = std::sync::Arc::new(build_visible(
                        &view.rows, &view.ids, ascending, expanded,
                    ));
                    view.expanded = expanded;
                    view.revision = revision;
                } else {
                    rescan_view(
                        &mut view, &src, core, query, level_key, ascending, limit, expanded,
                    );
                }
            } else {
                rescan_view(
                    &mut view, &src, core, query, level_key, ascending, limit, expanded,
                );
            }
        } else {
            rescan_view(
                &mut view, &src, core, query, level_key, ascending, limit, expanded,
            );
        }

        let model = LogModel {
            counts: src.counts.clone(),
            total: view.total,
            rows: view.rows.clone(),
            ids: view.ids.clone(),
            visible: view.visible.clone(),
        };
        self.source = Some(src);
        self.view = Some(view);
        model
    }
}

#[allow(clippy::too_many_arguments)]
fn rescan_view(
    view: &mut CachedView,
    src: &CachedSource,
    core: bool,
    query: &str,
    level_key: u64,
    ascending: bool,
    limit: usize,
    expanded: Option<u64>,
) {
    let len = src.entries.len();
    let mut rows: Vec<LogRow> = Vec::with_capacity(limit.min(LOG_PAGE));
    let mut ids: Vec<u64> = Vec::with_capacity(rows.capacity());
    let mut total = 0usize;
    for at in 0..len {
        let entry = &src.entries[if ascending { len - 1 - at } else { at }];
        if !entry_matches_view(core, level_key, query, entry) {
            continue;
        }
        total += 1;
        if rows.len() < limit {
            rows.push((entry.time, entry.level.clone(), entry.text.clone()));
            ids.push(entry.id);
        }
    }
    view.core = core;
    view.query = query.to_owned();
    view.level_key = level_key;
    view.ascending = ascending;
    view.limit = limit;
    view.revision = src.revision;
    view.total = total;
    view.visible = std::sync::Arc::new(build_visible(&rows, &ids, ascending, expanded));
    view.expanded = expanded;
    view.rows = std::sync::Arc::new(rows);
    view.ids = std::sync::Arc::new(ids);
}

pub(in crate::ui) fn logs_with(i: Inputs, rev: Signal<u64>) -> impl IntoElement {
    let cache = std::rc::Rc::new(std::cell::RefCell::new(LogViewCache::default()));
    dynamic(move || {
        #[cfg(target_os = "android")]
        let dock = Some(crate::ui::mobile_nav::dock_space());
        #[cfg(not(target_os = "android"))]
        let dock = None;
        logs(i, rev, cache.clone(), dock)
    })
}

#[cfg(test)]
pub(in crate::ui) fn logs_layout(i: Inputs, dock: Option<f32>) -> impl IntoElement {
    logs(i, signal(0), Default::default(), dock)
}

fn logs(
    i: Inputs,
    rev: Signal<u64>,
    cache: std::rc::Rc<std::cell::RefCell<LogViewCache>>,
    dock: Option<f32>,
) -> impl IntoElement {
    let f = i.logs;
    let l = &t().logs;
    let core = i.log_core.get();
    let paused = i.log_snapshot.get();
    let is_paused = paused.is_some();
    let ascending = i.log_ascending.get();

    let core_mask = i.log_core_levels.get() & ALL_CORE_LEVELS;
    let levels: &[&str] = if core {
        &[l.all_levels, "DEBUG", "INFO", "WARN", "ERROR"]
    } else {
        &[l.all_levels, "INFO", "WARN", "ERROR"]
    };
    let tab = f.tab.get().min(levels.len() - 1);
    let model = computed(move || {
        let snapshot = paused.clone().unwrap_or_else(|| {
            rev.get();
            session::log_snapshot()
        });
        let expanded = i.log_expanded.get();
        let query = f.query.get().trim().to_lowercase();
        let limit = LOG_PAGE * (f.page.get() + 1);
        let head = snapshot.heads[usize::from(core)];
        let arc_id = if core {
            std::sync::Arc::as_ptr(&snapshot.core) as usize
        } else {
            std::sync::Arc::as_ptr(&snapshot.events) as usize
        };
        let entries: Vec<(u64, &str, &str)> = if core {
            snapshot
                .core
                .iter()
                .map(|e| (e.time, e.level.badge(), e.text.as_str()))
                .collect()
        } else {
            snapshot
                .events
                .iter()
                .map(|(time, level, msg)| (*time, level.as_str(), msg.as_str()))
                .collect()
        };
        let level_key = if core {
            u64::from(core_mask)
        } else {
            tab as u64
        };
        cache.borrow_mut().resolve(
            core, head, arc_id, &entries, &query, level_key, ascending, limit, expanded,
        )
    });
    let level_count = move |index: usize| move || model.with(|m| m.counts[index].to_string());

    // Header row: Title + raised Pause/Resume button + Export + Clear + Search
    let pause_btn = chip_action(
        if is_paused { l.resume } else { l.pause },
        Some(if is_paused { ICON_RESUME } else { ICON_PAUSE }),
        false,
        true,
        move || {
            i.log_snapshot.set((!is_paused).then(session::log_snapshot));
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
        let all_count = level_count(0);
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
                        text(all_count)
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
            let count = level_count(bit_idx + 1);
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
                        text(count)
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
            let count = level_count(idx);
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
                        text(count)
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
    let cells = nsh_core::element::list(
        move || model.with(|m| m.visible.len()),
        move |at| {
            // Cells are recycled. Track both the row and its position, and
            // rebuild only when the data displayed by this cell changes.
            let cell = computed(move || {
                model.with(|m| {
                    let pos = at.index();
                    let row = m.visible.get(pos)?;
                    Some((
                        row.key,
                        row.count,
                        row.open,
                        m.rows[row.index].clone(),
                        pos + 1 == m.visible.len(),
                    ))
                })
            });
            dynamic(move || {
                let Some((key, count, open, (time, lvl, msg), is_last)) = cell.get() else {
                    return view();
                };
                let clock = clashlite::traffic::clock(time);
                let copy_text = format!("{clock} {lvl} {msg}");
                let color = match lvl.as_str() {
                    "ERROR" => danger_color(),
                    "WARN" => warn_color(),
                    _ => muted(),
                };
                view()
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
                            .flex_row()
                            .gap(px(if mobile { 8. } else { 16. }))
                            .items_center()
                            .px(px(4.))
                            .py(px(8.))
                            .min_h(px(41.))
                            .when(true, pressable)
                            .on_press(move || copy_log_line(i, copy_text.clone()))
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
                    .when(count > 1, |v| {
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
                                .on_press(move || i.log_expanded.set((!open).then_some(key)))
                                .child(subtle(format!("×{count}")))
                                .child(symbol(
                                    if open { ARROW_DOWN } else { CHEVRON_RIGHT },
                                    12.,
                                    muted(),
                                )),
                        )
                    })
            })
        },
    )
    .key_at(move |idx| model.with(|m| m.visible.get(idx).map(|row| m.ids[row.index])))
    .viewport(nsh_core::ListViewport::Parent)
    .estimated_item_size(px(42.))
    .w_full();

    let list = view().pt(px(4.)).child(cells).child(dynamic(move || {
        let total = model.with(|m| m.total);
        let limit = LOG_PAGE * (f.page.get() + 1);
        if total == 0 {
            view().w_full().items_center().mt(px(70.)).child(
                text(t().common.no_records)
                    .text_size(px(TEXT_SMALL))
                    .text_color(muted()),
            )
        } else if total > limit {
            view()
                .flex_row()
                .justify_between()
                .items_center()
                .px_1()
                .py_3()
                .child(subtle(t().common.showing(limit, total)))
                .child(ghost_action(t().common.show_more, true, move || {
                    f.page.set(f.page.get_untracked() + 1)
                }))
        } else {
            view()
        }
    }));

    // Bottom footer bar: live status | count | sort toggle
    let inactive = computed(move || {
        rev.get();
        core && session::status().phase != Phase::Running
    });
    let status = dynamic(move || {
        let (status_color, status_label) = if is_paused {
            (muted(), l.paused)
        } else if inactive.get() {
            (muted(), l.inactive)
        } else {
            (mint(), l.updating)
        };
        view()
            .flex_row()
            .items_center()
            .gap(px(8.))
            .child(status_dot(status_color, 6.))
            .child(
                text(status_label)
                    .text_size(px(TEXT_CAPTION))
                    .text_color(muted()),
            )
    });
    let count_text = move || {
        model.with(|m| {
            let hidden = m.rows.len() - m.visible.len();
            let total = m.total;
            if hidden > 0 {
                format!("{} · {}", l.count(total), l.folded(hidden))
            } else {
                l.count(total)
            }
        })
    };
    let summary = view()
        .when(mobile, |v| {
            v.flex_1().min_w(px(0.)).items_start().gap_1().py_2()
        })
        .when(!mobile, |v| v.flex_row().items_center().gap(px(12.)))
        .child(status)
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
        let entries = || source.iter().map(|&(t, l, m)| (t, t, l, m));
        let (total, rows, _) = matching_rows(
            entries(),
            |l| DEFAULT_CORE_LEVELS & core_level_bit(l) != 0,
            "",
            10,
        );
        assert_eq!(total, 3);
        assert_eq!(
            rows.iter().map(|r| r.1.as_str()).collect::<Vec<_>>(),
            vec!["ERROR", "WARN", "INFO"]
        );
        let (total, rows, _) = matching_rows(
            entries(),
            |l| core_level_bit("DEBUG") & core_level_bit(l) != 0,
            "",
            10,
        );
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

    #[allow(clippy::too_many_arguments)]
    fn reference_model(
        core: bool,
        head: u64,
        entries: &[(u64, &str, &str)],
        query: &str,
        level_key: u64,
        ascending: bool,
        limit: usize,
        expanded: Option<u64>,
    ) -> LogModel {
        let labels = level_labels(core);
        let counts = count_levels(entries.iter().map(|&(_, level, _)| level), &labels);
        let len = entries.len();
        let display = (0..len).map(|at| {
            let index = if ascending { len - 1 - at } else { at };
            let (time, level, text) = entries[index];
            (head.wrapping_sub(index as u64), time, level, text)
        });
        let (total, rows, ids) = matching_rows(
            display,
            |level| level_accepts(core, level_key, level),
            query,
            limit,
        );
        LogModel {
            visible: std::sync::Arc::new(build_visible(&rows, &ids, ascending, expanded)),
            counts,
            total,
            rows: std::sync::Arc::new(rows),
            ids: std::sync::Arc::new(ids),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn assert_parity(
        cache: &mut LogViewCache,
        core: bool,
        head: u64,
        arc_id: usize,
        entries: &[(u64, &str, &str)],
        query: &str,
        level_key: u64,
        ascending: bool,
        limit: usize,
        expanded: Option<u64>,
    ) -> LogModel {
        let expected = reference_model(
            core, head, entries, query, level_key, ascending, limit, expanded,
        );
        let got = cache.resolve(
            core, head, arc_id, entries, query, level_key, ascending, limit, expanded,
        );
        assert_eq!(got.counts, expected.counts, "counts");
        assert_eq!(got.total, expected.total, "total");
        assert_eq!(*got.rows, *expected.rows, "rows");
        assert_eq!(*got.ids, *expected.ids, "ids");
        assert_eq!(*got.visible, *expected.visible, "visible");
        got
    }

    #[test]
    fn log_view_cache_hits_unchanged_and_invalidates_on_key_change() {
        let entries: [(u64, &str, &str); 3] = [
            (30, "ERROR", "Alpha newest"),
            (20, "WARN", "alpha middle"),
            (10, "INFO", "other oldest"),
        ];
        let mut cache = LogViewCache::default();
        let first = assert_parity(
            &mut cache, true, 3, 10, &entries, "alpha", 0b1110, false, 200, None,
        );
        let revision = cache.source.as_ref().unwrap().revision;
        let second = assert_parity(
            &mut cache, true, 3, 10, &entries, "alpha", 0b1110, false, 200, None,
        );
        assert_eq!(cache.source.as_ref().unwrap().revision, revision);
        assert!(std::sync::Arc::ptr_eq(&first.rows, &second.rows));
        assert!(std::sync::Arc::ptr_eq(&first.visible, &second.visible));

        // Query, level mask, direction and limit changes rescan but keep
        // the per-entry cache (no revision bump, no re-lowercasing).
        assert_parity(
            &mut cache, true, 3, 10, &entries, "", 0b1110, false, 200, None,
        );
        assert_parity(
            &mut cache, true, 3, 10, &entries, "", 0b1000, false, 200, None,
        );
        assert_parity(
            &mut cache, true, 3, 10, &entries, "", 0b1110, true, 200, None,
        );
        assert_parity(
            &mut cache,
            true,
            3,
            10,
            &entries,
            "",
            0b1110,
            true,
            1,
            Some(2),
        );
        assert_eq!(cache.source.as_ref().unwrap().revision, revision);

        // Switching source invalidates and rebuilds counts for its labels.
        assert_parity(&mut cache, false, 3, 20, &entries, "", 0, false, 200, None);
        assert_parity(&mut cache, false, 3, 20, &entries, "", 2, false, 200, None);

        // Same head/length but different text (a different snapshot Arc
        // with mutated content) is detected and rebuilt.
        let mutated: [(u64, &str, &str); 3] = [
            (30, "ERROR", "changed"),
            (20, "WARN", "alpha middle"),
            (10, "INFO", "other oldest"),
        ];
        let got = assert_parity(
            &mut cache, true, 3, 30, &mutated, "", 0b1111, false, 200, None,
        );
        assert_eq!(got.rows[0].2, "changed");
        assert!(cache.source.as_ref().unwrap().revision > revision);
    }

    #[test]
    fn log_view_cache_incremental_append_matches_recompute_with_eviction_and_folding() {
        // Newest-first snapshots over a simulated ring of capacity 6.
        let cache = LogViewCache::default();
        let all: u64 = 0b1111;
        let initial: [(u64, &str, &str); 4] = [
            (100, "INFO", "repeat"),
            (100, "INFO", "repeat"),
            (99, "WARN", "repeat"),
            (98, "INFO", "alpha start"),
        ];
        for ascending in [false, true] {
            let mut fresh_cache = LogViewCache::default();
            assert_parity(
                &mut fresh_cache,
                true,
                4,
                1,
                &initial,
                "",
                all,
                ascending,
                3,
                None,
            );
            // Same-second identical messages separated by another level
            // stay in separate repeat groups.
            let stepped: [(u64, &str, &str); 6] = [
                (101, "INFO", "repeat"),
                (100, "INFO", "repeat"),
                (100, "INFO", "repeat"),
                (99, "WARN", "repeat"),
                (98, "INFO", "alpha start"),
                (97, "ERROR", "tail"),
            ];
            assert_parity(
                &mut fresh_cache,
                true,
                6,
                2,
                &stepped,
                "",
                all,
                ascending,
                3,
                None,
            );
            assert_parity(
                &mut fresh_cache,
                true,
                6,
                2,
                &stepped,
                "repeat",
                all,
                ascending,
                10,
                Some(6),
            );
            // Full-ring eviction: two appended, two oldest evicted.
            let evicted: [(u64, &str, &str); 6] = [
                (103, "WARN", "repeat"),
                (102, "INFO", "repeat"),
                (101, "INFO", "repeat"),
                (100, "INFO", "repeat"),
                (100, "INFO", "repeat"),
                (99, "WARN", "repeat"),
            ];
            assert_parity(
                &mut fresh_cache,
                true,
                8,
                3,
                &evicted,
                "",
                all,
                ascending,
                3,
                None,
            );
            assert_parity(
                &mut fresh_cache,
                true,
                8,
                3,
                &evicted,
                "ALPHA".to_lowercase().as_str(),
                all,
                ascending,
                3,
                None,
            );
            // Appending a whole new ring (retained == 0) rebuilds.
            let replaced: [(u64, &str, &str); 6] = [
                (109, "ERROR", "new ring"),
                (108, "INFO", "repeat"),
                (107, "INFO", "repeat"),
                (106, "DEBUG", "dbg"),
                (105, "WARN", "repeat"),
                (104, "INFO", "repeat"),
            ];
            assert_parity(
                &mut fresh_cache,
                true,
                14,
                4,
                &replaced,
                "",
                all,
                ascending,
                4,
                None,
            );
            // Clear: head unchanged, contents dropped, then refilled.
            assert_parity(
                &mut fresh_cache,
                true,
                14,
                5,
                &[],
                "",
                all,
                ascending,
                4,
                None,
            );
            let refilled: [(u64, &str, &str); 2] =
                [(116, "INFO", "after clear"), (115, "INFO", "after clear")];
            assert_parity(
                &mut fresh_cache,
                true,
                16,
                6,
                &refilled,
                "",
                all,
                ascending,
                4,
                None,
            );
        }
        let _ = cache;
    }

    #[test]
    fn log_view_cache_same_key_append_with_eviction_in_both_directions() {
        // Descending, total beyond the limit: evicted tail matches were
        // never on screen, so only the prepended matches shift rows.
        let mut cache = LogViewCache::default();
        let initial: [(u64, &str, &str); 4] = [
            (40, "INFO", "a"),
            (30, "INFO", "a"),
            (20, "WARN", "b"),
            (10, "INFO", "tail"),
        ];
        assert_parity(&mut cache, true, 4, 1, &initial, "", 0b1111, false, 2, None);
        let appended: [(u64, &str, &str); 4] = [
            (50, "INFO", "a"),
            (40, "INFO", "a"),
            (30, "INFO", "a"),
            (20, "WARN", "b"),
        ];
        let got = assert_parity(
            &mut cache, true, 5, 2, &appended, "", 0b1111, false, 2, None,
        );
        assert_eq!(
            got.visible.iter().map(|r| r.count).collect::<Vec<_>>(),
            vec![2]
        );

        // Descending, everything on screen: evicted matches drop off the
        // tail of the cached rows.
        let mut cache = LogViewCache::default();
        assert_parity(
            &mut cache, true, 4, 1, &initial, "", 0b1111, false, 10, None,
        );
        assert_parity(
            &mut cache, true, 5, 2, &appended, "", 0b1111, false, 10, None,
        );

        // Ascending with eviction past the limit rescans from cached
        // entries; parity with a full recompute is the contract.
        let mut cache = LogViewCache::default();
        assert_parity(&mut cache, true, 4, 1, &initial, "", 0b1111, true, 2, None);
        assert_parity(&mut cache, true, 5, 2, &appended, "", 0b1111, true, 2, None);
        // Ascending append without eviction extends the cached rows.
        let grown: [(u64, &str, &str); 5] = [
            (60, "ERROR", "c"),
            (50, "INFO", "a"),
            (40, "INFO", "a"),
            (30, "INFO", "a"),
            (20, "WARN", "b"),
        ];
        assert_parity(&mut cache, true, 6, 3, &grown, "", 0b1111, true, 2, None);
        assert_parity(&mut cache, true, 6, 3, &grown, "", 0b1111, true, 10, None);
    }

    #[test]
    fn log_view_cache_incremental_append_keeps_counts_and_lowercase() {
        let mut cache = LogViewCache::default();
        let initial: [(u64, &str, &str); 2] = [(20, "WARN", "Ärger"), (10, "INFO", "plain")];
        let first = assert_parity(
            &mut cache, true, 2, 1, &initial, "ärger", 0b1111, false, 200, None,
        );
        assert_eq!(first.counts, vec![2, 0, 1, 1, 0]);
        let appended: [(u64, &str, &str); 3] = [
            (30, "ERROR", "new ÄRGER"),
            (20, "WARN", "Ärger"),
            (10, "INFO", "plain"),
        ];
        let got = assert_parity(
            &mut cache, true, 3, 2, &appended, "ärger", 0b1111, false, 200, None,
        );
        assert_eq!(got.counts, vec![3, 0, 1, 1, 1]);
        assert_eq!(got.total, 2);
        let cached_lower: Vec<&str> = cache
            .source
            .as_ref()
            .unwrap()
            .entries
            .iter()
            .map(|e| e.lower.as_str())
            .collect();
        assert_eq!(cached_lower, vec!["new ärger", "ärger", "plain"]);
    }
}
