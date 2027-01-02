//! Logs: app-events / core-logs sources, level chips, keyword search,
//! pause/resume with frozen snapshot, virtual mono list, copy + export.
//! Static counterpart of `src/ui/pages/logs.rs`.

use crate::ui_cpui::CpuiApp;
use crate::ui_cpui::components as c;
use crate::ui_cpui::theme::Palette;
use crate::ui_cpui::toast::ToastLevel;
use crate::ui_shared::tokens;
use clashlite::logs::{Entry, LOG_PAGE, Level};
use clashlite::service::Phase;
use cpui::{Color, FileDialog, Sizing, Style, Ui};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;

struct LogsCache {
    core: bool,
    core_src: Option<std::sync::Weak<VecDeque<Entry>>>,
    events_src: Option<std::sync::Weak<VecDeque<(u64, String, String)>>>,
    src_len: usize,
    ascending: bool,
    core_mask: u8,
    level_idx: usize,
    query: String,
    limit: usize,
    rows: std::rc::Rc<Vec<(u64, String, String)>>,
    total: usize,
}

struct LogsState {
    core: bool,
    ascending: bool,
    frozen_events: Option<Arc<VecDeque<(u64, String, String)>>>,
    frozen_core: Option<Arc<VecDeque<Entry>>>,
    page_limit: usize, // 0 => LOG_PAGE rows shown
    /// Start row index of the expanded duplicate run (NSH `log_expanded`
    /// keyed by run head id); `None` collapses every run to one row.
    expanded: Option<usize>,
    /// Core level checklist mask (NSH `log_core_levels`): bits for
    /// DEBUG/INFO/WARN/ERROR, defaulting to INFO|WARN|ERROR.
    core_mask: u8,
    cache: Option<LogsCache>,
}

const CORE_LEVELS: [&str; 4] = ["DEBUG", "INFO", "WARN", "ERROR"];
const ALL_CORE_LEVELS: u8 = 0b1111;

impl Default for LogsState {
    fn default() -> Self {
        Self {
            core: true,
            ascending: false,
            frozen_events: None,
            frozen_core: None,
            page_limit: 0,
            expanded: None,
            core_mask: 0b1110,
            cache: None,
        }
    }
}

fn core_level_bit(level: &str) -> u8 {
    match level {
        "DEBUG" => 1 << 0,
        "INFO" => 1 << 1,
        "WARN" => 1 << 2,
        "ERROR" => 1 << 3,
        _ => 0,
    }
}

/// Checklist trigger label (NSH `core_level_label`): all levels shows the
/// `全部级别` label, none shows an em dash, otherwise the picked levels
/// joined with ` · ` (default mask: `INFO · WARN · ERROR`).
fn core_level_label(mask: u8, all_label: &str) -> String {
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

/// One visible row after collapsing consecutive duplicates (same level and
/// message): the run head carries the run `count`; when the run is open
/// the remaining rows follow with `count == 1`.
struct DisplayRow {
    index: usize,
    start: usize,
    count: usize,
    open: bool,
}

fn display_rows(rows: &[(u64, String, String)], expanded: Option<usize>) -> Vec<DisplayRow> {
    let mut visible = Vec::with_capacity(rows.len());
    let mut start = 0;
    while start < rows.len() {
        let mut end = start + 1;
        while end < rows.len() && rows[end].1 == rows[start].1 && rows[end].2 == rows[start].2 {
            end += 1;
        }
        let open = expanded == Some(start);
        visible.push(DisplayRow {
            index: start,
            start,
            count: end - start,
            open,
        });
        if open {
            for index in start + 1..end {
                visible.push(DisplayRow {
                    index,
                    start,
                    count: 1,
                    open: true,
                });
            }
        }
        start = end;
    }
    visible
}

thread_local! {
    static STATE: RefCell<LogsState> = RefCell::new(LogsState::default());
}

const ICON_CORE_LOGS: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.65" stroke-linecap="round" stroke-linejoin="round"><rect x="2" y="4" width="20" height="16" rx="4"/><path d="m6 9 3 3-3 3m6 0h5"/></svg>"##;
const ICON_APP_EVENTS: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><path d="M9 3h6q5 0 5 5v8q0 5-5 5H9q-5 0-5-5V8q0-5 5-5Z"/><path d="M8 9h8M8 12.5h8M8 16h5"/></svg>"##;
const ICON_FILTER: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M3 8h6M15 8h6"/><circle cx="12" cy="8" r="2.5"/><path d="M3 16h10M19 16h2"/><circle cx="16" cy="16" r="2.5"/></svg>"##;
const ICON_PAUSE: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.6" stroke-linecap="round" stroke-linejoin="round"><path d="M8 5v14M16 5v14"/></svg>"##;
const ICON_RESUME: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M7 4l12 8-12 8Z"/></svg>"##;
const ICON_EXPORT: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M12 4v11"/><path d="M7.5 11.5 12 16l4.5-4.5"/><path d="M4 17v2a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-2"/></svg>"##;
const ICON_CLEAR: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M3 6h18M9 6V3h6v3M5 6l1 14q0 1 2 1h8q2 0 2-1l1-14M10 10v7M14 10v7"/></svg>"##;

fn with_state<R>(f: impl FnOnce(&mut LogsState) -> R) -> R {
    STATE.with(|s| f(&mut s.borrow_mut()))
}

fn time_only(time: u64) -> String {
    let s = time % 86400;
    format!("{:02}:{:02}:{:02}", s / 3600, (s / 60) % 60, s % 60)
}

fn level_color(pal: &Palette, level: &str) -> Color {
    match level {
        "ERROR" => pal.danger,
        "WARN" | "WARNING" => pal.warn,
        _ => pal.muted,
    }
}

type LogRows = std::rc::Rc<Vec<(u64, String, String)>>;

/// Rows as (time, badge, text). App events keep their stored level label;
/// core entries use the badge, matching NSH.
fn collect_rows(app: &CpuiApp) -> (LogRows, usize) {
    let paused = app.drafts.logs_paused;
    let (core, ascending, core_mask, limit_page) =
        with_state(|s| (s.core, s.ascending, s.core_mask, s.page_limit));
    let level_idx = app.drafts.logs_level;
    let q = app.drafts.logs_search.trim().to_lowercase();
    let limit = LOG_PAGE * (limit_page + 1);
    // Core logs filter by the level checklist mask; app events keep the
    // single-select level (NSH splits the two exactly this way).
    let wanted: Option<&'static str> = match (core, level_idx) {
        (false, 1) => Some("INFO"),
        (false, 2) => Some("WARN"),
        (false, 3) | (false, 4) => Some("ERROR"),
        _ => None,
    };

    if core {
        let mut entries: Arc<VecDeque<Entry>> = if paused {
            with_state(|s| s.frozen_core.clone()).unwrap_or_else(clashlite::session::core_logs)
        } else {
            clashlite::session::core_logs()
        };
        if entries.is_empty() && app.preview {
            entries = Arc::new(preview_core_logs());
        }
        let hit = with_state(|s| {
            let c = s.cache.as_ref()?;
            let weak = c.core_src.as_ref()?;
            (c.core
                && weak.strong_count() > 0
                && std::ptr::eq(weak.as_ptr(), Arc::as_ptr(&entries))
                && c.src_len == entries.len()
                && c.ascending == ascending
                && c.core_mask == core_mask
                && c.level_idx == level_idx
                && c.query == q
                && c.limit == limit)
                .then(|| (std::rc::Rc::clone(&c.rows), c.total))
        });
        if let Some(cached) = hit {
            return cached;
        }
        let mut total = 0usize;
        let mut rows: Vec<(u64, String, String)> = Vec::with_capacity(limit.min(entries.len()));
        let len = entries.len();
        for i in 0..len {
            let e = &entries[if ascending { len - 1 - i } else { i }];
            let badge = e.level.badge();
            if core_mask & core_level_bit(badge) == 0 {
                continue;
            }
            if !q.is_empty() && !clashlite_common::contains_lowered(&e.text, &q) {
                continue;
            }
            total += 1;
            if rows.len() < limit {
                rows.push((e.time, badge.to_owned(), e.text.clone()));
            }
        }
        let rows = std::rc::Rc::new(rows);
        with_state(|s| {
            s.cache = Some(LogsCache {
                core: true,
                core_src: Some(Arc::downgrade(&entries)),
                events_src: None,
                src_len: len,
                ascending,
                core_mask,
                level_idx,
                query: q,
                limit,
                rows: std::rc::Rc::clone(&rows),
                total,
            });
        });
        (rows, total)
    } else {
        let entries: Arc<VecDeque<(u64, String, String)>> = if paused {
            with_state(|s| s.frozen_events.clone()).unwrap_or_else(clashlite::session::events)
        } else {
            clashlite::session::events()
        };
        let hit = with_state(|s| {
            let c = s.cache.as_ref()?;
            let weak = c.events_src.as_ref()?;
            (!c.core
                && weak.strong_count() > 0
                && std::ptr::eq(weak.as_ptr(), Arc::as_ptr(&entries))
                && c.src_len == entries.len()
                && c.ascending == ascending
                && c.core_mask == core_mask
                && c.level_idx == level_idx
                && c.query == q
                && c.limit == limit)
                .then(|| (std::rc::Rc::clone(&c.rows), c.total))
        });
        if let Some(cached) = hit {
            return cached;
        }
        let mut total = 0usize;
        let mut rows: Vec<(u64, String, String)> = Vec::with_capacity(limit.min(entries.len()));
        let len = entries.len();
        for i in 0..len {
            let (time, level, msg) = &entries[if ascending { len - 1 - i } else { i }];
            if wanted.is_some_and(|w| w != level) {
                continue;
            }
            if !q.is_empty() && !clashlite_common::contains_lowered(msg, &q) {
                continue;
            }
            total += 1;
            if rows.len() < limit {
                rows.push((*time, level.clone(), msg.clone()));
            }
        }
        let rows = std::rc::Rc::new(rows);
        with_state(|s| {
            s.cache = Some(LogsCache {
                core: false,
                core_src: None,
                events_src: Some(Arc::downgrade(&entries)),
                src_len: len,
                ascending,
                core_mask,
                level_idx,
                query: q,
                limit,
                rows: std::rc::Rc::clone(&rows),
                total,
            });
        });
        (rows, total)
    }
}

/// Synthetic core logs mirroring the NSH preview fixture (`ui/preview.rs`).
/// The session buffers are newest-first (`push_front` per entry), so the
/// fixture is built in reverse: `demo-15` lands at the head, exactly like
/// NSH seeding through `note_core_logs`.
fn preview_core_logs() -> VecDeque<Entry> {
    (0..32)
        .rev()
        .map(|n| Entry {
            time: 1_700_000_000 + n,
            level: match n % 8 {
                0 => Level::Error,
                4 => Level::Warning,
                _ => Level::Info,
            },
            text: format!("[TCP] demo-{}.example.test:443 → Tokyo", n / 2),
        })
        .collect()
}

fn export_text(rows: &[(u64, String, String)]) -> String {
    clashlite::logs::export(rows.iter().map(|(t, l, m)| (*t, l.as_str(), m.as_str())))
}

/// NSH `chip_action`: a 28px 999px pill capsule with a leading icon,
/// control fill, 1px edge border, and TEXT_SMALL Medium muted label
/// (hover fills `hover_fill` and inks the label).
fn pill_action(
    ui: &mut Ui<'_>,
    pal: &Palette,
    assets: &mut c::IconCache,
    key: &str,
    svg: &str,
    label: &str,
    enabled: bool,
) -> bool {
    let bitmap = assets.bitmap(key, svg, 28, Some(pal.muted));
    let mut style = Style::row()
        .h(28.0)
        .px(12.0)
        .gap(4.0)
        .rounded(tokens::PILL_RADIUS)
        .bg(pal.control)
        .border(1.0, pal.edge)
        .items_center()
        .justify_center();
    if !enabled {
        style = style.opacity(tokens::DISABLED_OPACITY);
    }
    let container = ui.container(style);
    let container = if enabled {
        c::hover_fill_look(container, pal)
    } else {
        container
    };
    let mut clicked = false;
    container.children(|ui| {
        if let Some(bitmap) = &bitmap {
            ui.image(bitmap).size(14.0, 14.0).alt(label.to_owned());
        }
        ui.text(label.to_owned())
            .text_size(tokens::TEXT_SMALL)
            .text_color(pal.muted)
            .font_medium();
        clicked = c::overlay_click(ui, label, enabled);
    });
    clicked
}

pub fn render(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette) {
    let strings = clashlite::i18n::t();
    let l = &strings.logs;
    let (core, ascending, limit_page) = with_state(|s| (s.core, s.ascending, s.page_limit));
    let paused = app.drafts.logs_paused;
    let (rows, total) = collect_rows(app);
    let shown = rows.len();

    // Header: page title only (no count subtitle), then the pill-capsule
    // pause/export/clear actions and the search box (NSH layout).
    ui.row()
        .w(Sizing::FILL)
        .h(c::PAGE_HEADER_H)
        .gap(8.0)
        .items_center()
        .children(|ui| {
            c::page_title(ui, pal, strings.pages.logs);
            ui.spacer();
            if pill_action(
                ui,
                pal,
                &mut app.assets,
                if paused { "logs-resume" } else { "logs-pause" },
                if paused { ICON_RESUME } else { ICON_PAUSE },
                if paused { l.resume } else { l.pause },
                true,
            ) {
                app.drafts.logs_paused = !paused;
                if app.drafts.logs_paused {
                    with_state(|s| {
                        s.frozen_events = Some(clashlite::session::events());
                        s.frozen_core = Some(clashlite::session::core_logs());
                    });
                } else {
                    with_state(|s| {
                        s.frozen_events = None;
                        s.frozen_core = None;
                    });
                }
            }
            if pill_action(
                ui,
                pal,
                &mut app.assets,
                "logs-export",
                ICON_EXPORT,
                l.export,
                true,
            ) {
                ui.show_file_dialog(
                    "logs-export",
                    FileDialog::save_file()
                        .title(l.export_title.to_owned())
                        .file_name("clash-lite-logs.txt".to_owned()),
                );
            }
            if pill_action(
                ui,
                pal,
                &mut app.assets,
                "logs-clear",
                ICON_CLEAR,
                l.clear,
                true,
            ) {
                clashlite::session::clear();
                with_state(|s| {
                    s.page_limit = 0;
                    s.expanded = None;
                    s.frozen_events = None;
                    s.frozen_core = None;
                });
                app.drafts.logs_paused = false;
                app.notify(ToastLevel::Success, l.clear);
            }
            // Search box (NSH): 210px bordered box, magnifier inside the
            // left border, unframed input filling the rest.
            let search_icon = app.assets.bitmap(
                "search",
                include_str!("../../../assets/ui/search.svg"),
                30,
                Some(pal.muted),
            );
            ui.container(
                Style::row()
                    .w(210.0)
                    .h(32.0)
                    .ml(10.0)
                    .px(8.0)
                    .gap(8.0)
                    .rounded(tokens::CONTROL_RADIUS)
                    .bg(pal.surface)
                    .border(1.0, pal.edge)
                    .items_center(),
            )
            .children(|ui| {
                if let Some(bitmap) = &search_icon {
                    ui.image(bitmap).size(15.0, 15.0).alt(l.search.to_owned());
                }
                ui.container(Style::row().fill()).children(|ui| {
                    let _ = ui
                        .text_input(&mut app.drafts.logs_search)
                        .placeholder(l.search.to_owned())
                        .unframed()
                        .w(Sizing::FILL)
                        .changed();
                });
            });
        });
    if let Some(paths) = ui
        .file_dialog_result("logs-export")
        .map(<[PathBuf]>::to_vec)
        && let Some(path) = paths.into_iter().next()
    {
        let text = export_text(&rows);
        match std::fs::write(&path, &text) {
            Ok(()) => app.notify(ToastLevel::Success, l.exported(rows.len())),
            Err(_) => app.notify(ToastLevel::Error, l.export_failed),
        }
    }

    // Source tabs with sliding underline + level dropdown (right).
    let specs: [(&str, &str, bool); 2] = [
        (l.core_logs, ICON_CORE_LOGS, true),
        (l.app_events, ICON_APP_EVENTS, false),
    ];
    let widths: Vec<f32> = specs
        .iter()
        .map(|(label, _, _)| {
            let text_w: f32 = label
                .chars()
                .map(|ch| if ch.is_ascii() { 7.6 } else { 13.8 })
                .sum();
            (17.0 + 7.0 + text_w + 6.0).ceil().max(84.0)
        })
        .collect();
    let active_idx = usize::from(!core);
    let indicator_x = if active_idx == 0 {
        0.0
    } else {
        widths[0] + 25.0
    };
    let core_mask = with_state(|s| s.core_mask);
    let level_options: Vec<(usize, &str)> =
        vec![(0, l.all_levels), (1, "INFO"), (2, "WARN"), (3, "ERROR")];
    // Core trigger summarizes the checklist mask (`INFO · WARN · ERROR`
    // by default); app events show the single selected level.
    let level_label = if core {
        core_level_label(core_mask, l.all_levels)
    } else {
        level_options
            .iter()
            .find(|(idx, _)| *idx == app.drafts.logs_level)
            .map(|(_, label)| (*label).to_owned())
            .unwrap_or_else(|| l.all_levels.to_owned())
    };
    ui.container(Style::column().w(Sizing::FILL).h(42.0))
        .children(|ui| {
            ui.row()
                .w(Sizing::FILL)
                .h(42.0)
                .gap(25.0)
                .items_center()
                .children(|ui| {
                    for (idx, (label, icon, value)) in specs.iter().enumerate() {
                        let active = core == *value;
                        let tint = if active { pal.accent } else { pal.muted };
                        let bitmap = app.assets.bitmap(label, icon, 36, Some(tint));
                        let mut clicked = false;
                        ui.container(
                            Style::row()
                                .w(widths[idx])
                                .h(42.0)
                                .gap(8.0)
                                .items_center()
                                .justify_center(),
                        )
                        .children(|ui| {
                            if let Some(bitmap) = &bitmap {
                                ui.image(bitmap).size(17.0, 17.0).alt((*label).to_owned());
                            }
                            ui.text((*label).to_owned())
                                .text_size(tokens::TEXT_BODY)
                                .text_color(tint)
                                .font_medium();
                            clicked = c::overlay_click(ui, label, true);
                        });
                        if clicked {
                            if !*value {
                                app.drafts.logs_level = 0;
                            }
                            with_state(|s| {
                                s.core = *value;
                                s.page_limit = 0;
                                s.expanded = None;
                            });
                        }
                    }
                    ui.spacer();
                    // Level dropdown trigger (NSH `logs-level-trigger`):
                    // 30px tall, filter icon + label + chevron, opening
                    // the secondary checklist (core) or single-select
                    // (app events) menu.
                    let filter_icon =
                        app.assets
                            .bitmap("logs-filter", ICON_FILTER, 30, Some(pal.muted));
                    let chev_icon = app.assets.bitmap(
                        "chevron-down",
                        include_str!("../../../assets/ui/chevron-down.svg"),
                        24,
                        Some(pal.muted),
                    );
                    // The trigger is a real ghost button (the dropdown
                    // framework anchors on its response rect); at the
                    // small size it carries the filter icon, the mask
                    // summary label, and the chevron.
                    let mut trigger = ui
                        .button(level_label.clone())
                        .ghost()
                        .small()
                        .aria_label(level_label.clone())
                        .tooltip(level_label.clone());
                    if let Some(bitmap) = &filter_icon {
                        trigger = trigger.icon(bitmap);
                    }
                    if let Some(bitmap) = &chev_icon {
                        trigger = trigger.icon_end(bitmap);
                    }
                    let level_resp = trigger.response();
                    c::pointer_cursor(ui, &level_resp, true);
                    {
                        ui.dropdown_menu(&level_resp)
                            .align(cpui::Align::End)
                            .children(|ui| {
                                if core {
                                    // Checklist: checked levels carry a
                                    // `✓` prefix (the framework's checked
                                    // rows do not open in a dropdown_menu);
                                    // picking an item closes the menu, so
                                    // reopen to toggle another level.
                                    let all_on = core_mask & ALL_CORE_LEVELS == ALL_CORE_LEVELS;
                                    let all_text = if all_on {
                                        format!("✓ {}", l.all_levels)
                                    } else {
                                        l.all_levels.to_owned()
                                    };
                                    if ui.menu_item(all_text).clicked() {
                                        with_state(|s| {
                                            s.core_mask = if all_on { 0 } else { ALL_CORE_LEVELS };
                                            s.page_limit = 0;
                                            s.expanded = None;
                                        });
                                    }
                                    ui.menu_separator();
                                    for (idx, lvl) in CORE_LEVELS.iter().enumerate() {
                                        let bit = 1u8 << idx;
                                        let text = if core_mask & bit != 0 {
                                            format!("✓ {lvl}")
                                        } else {
                                            (*lvl).to_owned()
                                        };
                                        if ui.menu_item(text).clicked() {
                                            with_state(|s| {
                                                s.core_mask ^= bit;
                                                s.page_limit = 0;
                                                s.expanded = None;
                                            });
                                        }
                                    }
                                } else {
                                    for (idx, label) in &level_options {
                                        let is_active = app.drafts.logs_level == *idx;
                                        let text = if is_active {
                                            format!("✓ {label}")
                                        } else {
                                            (*label).to_owned()
                                        };
                                        if ui.menu_item(text).clicked() {
                                            app.drafts.logs_level = *idx;
                                            with_state(|s| {
                                                s.page_limit = 0;
                                                s.expanded = None;
                                            });
                                        }
                                    }
                                }
                            });
                    }
                });
            // Hairline under the tab bar (NSH border_b), accent pill above it.
            ui.container(
                Style::default()
                    .absolute()
                    .bottom(0.0)
                    .left(0.0)
                    .w(Sizing::FILL)
                    .h(1.0)
                    .bg(pal.edge),
            )
            .children(|_| {});
            ui.container(
                Style::default()
                    .absolute()
                    .bottom(0.0)
                    .left(indicator_x)
                    .w(widths[active_idx])
                    .h(2.0)
                    .rounded(tokens::PILL_RADIUS)
                    .bg(pal.accent),
            )
            .children(|_| {});
        });

    // The shell renders Logs in a fixed full-height column (no page
    // scroll), so the list simply fills the space left between the pinned
    // header/tab bar above and the footer below, at any window height.
    if rows.is_empty() {
        let msg = if core && app.status.phase != Phase::Running {
            l.not_running.to_owned()
        } else {
            clashlite::i18n::t().common.no_records.to_owned()
        };
        ui.container(
            Style::column()
                .w(Sizing::FILL)
                .h_fill()
                .items_center()
                .justify_center()
                .gap(12.0),
        )
        .children(|ui| {
            ui.text(msg)
                .text_size(tokens::TEXT_BODY)
                .text_color(pal.muted);
        });
        bottom_bar(ui, app, pal, core, ascending, paused, total, 0);
        return;
    }

    // Collapse consecutive duplicate messages (NSH `repeat_runs`): the run
    // head shows one row with a `×N >` chip; expanding reveals the rest.
    let expanded = with_state(|s| s.expanded);
    let display: Vec<(usize, usize, usize, bool)> = display_rows(&rows, expanded)
        .iter()
        .map(|d| (d.index, d.start, d.count, d.open))
        .collect();
    let hidden = rows.len() - display.len();
    let rows_rc = std::rc::Rc::new(rows);
    let display_rc = std::rc::Rc::new(display);
    let row_data = rows_rc.clone();
    let display_data = display_rc.clone();
    let copy_label = clashlite::i18n::t().common.copy;
    ui.list(display_rc.len())
        .estimated_row_height(42.0)
        .h_fill()
        .show(|ui: &mut Ui<'_>, row: usize| {
            let Some(&(index, start, count, open)) = display_data.get(row) else {
                return;
            };
            let Some((time, level, msg)) = row_data.get(index) else {
                return;
            };
            let color = level_color(pal, level);
            let is_last = row + 1 == display_data.len();
            // NSH row (~41px min, 1px bottom divider): muted mono clock,
            // 5px level dot + level in its semantic color (no pill box),
            // then the proportional ink message. Clicking copies the line;
            // the only trailing control is the `×N >` chip on duplicates.
            ui.container(Style::column().w(Sizing::FILL))
                .children(|ui| {
                    c::hover_fill_look(
                        ui.container(
                            Style::row()
                                .w(Sizing::FILL)
                                .min_h(41.0)
                                .py(8.0)
                                .px(16.0)
                                .gap(16.0)
                                .items_center(),
                        ),
                        pal,
                    )
                    .children(|ui| {
                        ui.container(Style::row().w(67.0)).children(|ui| {
                            ui.text(time_only(*time))
                                .text_size(tokens::TEXT_SMALL)
                                .text_color(pal.muted)
                                .mono()
                                .tabular_nums(true);
                        });
                        ui.container(Style::row().w(58.0).gap(8.0).items_center())
                            .children(|ui| {
                                c::status_dot(ui, color, 5.0);
                                ui.text(level.clone())
                                    .text_size(tokens::TEXT_SMALL)
                                    .text_color(color)
                                    .font_medium()
                                    .mono();
                            });
                        ui.container(Style::row().fill()).children(|ui| {
                            let text = if open {
                                msg.clone()
                            } else {
                                msg.chars().take(140).collect::<String>()
                            };
                            ui.text(text)
                                .text_size(tokens::TEXT_BODY)
                                .text_color(pal.ink);
                        });
                        if c::overlay_click(ui, copy_label, true) {
                            ui.copy_text(format!("{} {} {}", time_only(*time), level, msg));
                            app.notify(ToastLevel::Success, clashlite::i18n::t().groups.copied);
                        }
                        if count > 1 {
                            let chev = app.assets.bitmap(
                                if open {
                                    "chevron-down"
                                } else {
                                    "chevron-right"
                                },
                                if open {
                                    include_str!("../../../assets/ui/chevron-down.svg")
                                } else {
                                    include_str!("../../../assets/ui/chevron-right.svg")
                                },
                                24,
                                Some(pal.muted),
                            );
                            let mut chip_clicked = false;
                            ui.container(
                                Style::row()
                                    .h(24.0)
                                    .px(8.0)
                                    .gap(4.0)
                                    .rounded(tokens::CHIP_RADIUS)
                                    .bg(pal.control)
                                    .items_center()
                                    .justify_center(),
                            )
                            .children(|ui| {
                                ui.text(format!("×{count}"))
                                    .text_size(tokens::TEXT_SMALL)
                                    .tabular_nums(true)
                                    .text_color(pal.muted);
                                match &chev {
                                    Some(bitmap) => {
                                        ui.image(bitmap).size(12.0, 12.0).alt("×".to_owned());
                                    }
                                    None => {
                                        ui.text(if open {
                                            "⌄".to_owned()
                                        } else {
                                            "›".to_owned()
                                        })
                                        .text_size(11.0)
                                        .text_color(pal.muted);
                                    }
                                }
                                chip_clicked = c::overlay_click(ui, &format!("×{count}"), true);
                            });
                            if chip_clicked {
                                with_state(|s| {
                                    s.expanded = if open { None } else { Some(start) };
                                });
                            }
                        }
                    });
                    if !is_last {
                        c::divider(ui, pal);
                    }
                });
        });

    if total > shown {
        ui.row().gap(8.0).items_center().children(|ui| {
            ui.text(strings.common.showing(shown, total).to_owned())
                .text_size(tokens::TEXT_SMALL)
                .text_color(pal.muted);
            if c::compact(ui, strings.common.show_more, true) {
                with_state(|s| s.page_limit += 1);
                let _ = limit_page;
            }
        });
    }

    bottom_bar(ui, app, pal, core, ascending, paused, total, hidden);
    let _ = Level::Info;
}

#[allow(clippy::too_many_arguments)]
fn bottom_bar(
    ui: &mut Ui<'_>,
    app: &mut CpuiApp,
    pal: &Palette,
    core: bool,
    ascending: bool,
    paused: bool,
    total: usize,
    hidden: usize,
) {
    let l = &clashlite::i18n::t().logs;
    // NSH footer: status dot + label, hairline, count, spacer, order toggle.
    let (dot_color, status_text) = if paused {
        (pal.muted, l.paused)
    } else if core && app.status.phase != Phase::Running {
        (pal.muted, l.inactive)
    } else {
        (pal.mint, l.updating)
    };
    c::divider(ui, pal);
    ui.row()
        .w(Sizing::FILL)
        .gap(8.0)
        .items_center()
        .children(|ui| {
            c::status_dot(ui, dot_color, 6.0);
            ui.text(status_text.to_owned())
                .text_size(tokens::TEXT_CAPTION)
                .text_color(pal.muted);
            ui.container(Style::row().w(1.0).h(11.0).bg(pal.edge))
                .children(|_| {});
            let count_text = if hidden > 0 {
                format!("{} · {}", l.count(total), l.folded(hidden))
            } else {
                l.count(total)
            };
            ui.text(count_text)
                .text_size(tokens::TEXT_CAPTION)
                .text_color(pal.muted);
            ui.spacer();
            if pill_action(
                ui,
                pal,
                &mut app.assets,
                "arrow-up-down",
                include_str!("../../../assets/ui/arrow-up-down.svg"),
                if ascending { l.oldest } else { l.newest },
                true,
            ) {
                with_state(|s| {
                    s.ascending = !s.ascending;
                    s.page_limit = 0;
                    s.expanded = None;
                });
            }
        });
    let _ = Level::Info;
}

#[cfg(test)]
mod tests {
    use super::*;
    use cpui_test::{Harness, Role};

    #[test]
    fn stamp_format() {
        assert_eq!(time_only(0), "00:00:00");
        assert_eq!(time_only(3661), "01:01:01");
    }

    #[test]
    fn level_colors_distinct() {
        let pal = Palette::new(false, None);
        assert_eq!(level_color(&pal, "ERROR"), pal.danger);
        assert_eq!(level_color(&pal, "WARN"), pal.warn);
        assert_eq!(level_color(&pal, "INFO"), pal.muted);
    }

    #[test]
    fn logs_page_renders_filters() {
        let mut h = Harness::new(CpuiApp::for_test());
        h.app.page = clashlite::preferences::Page::Logs;
        h.frame();
        let l = &clashlite::i18n::t().logs;
        assert!(h.find(Role::Button, l.app_events).is_some());
        assert!(h.find(Role::Button, l.core_logs).is_some());
        // Default core checklist mask: INFO · WARN · ERROR.
        assert!(h.find(Role::Button, "INFO · WARN · ERROR").is_some());
        assert!(h.find(Role::Button, l.pause).is_some());
        assert!(h.find(Role::Button, l.export).is_some());
        assert!(h.find(Role::Button, l.clear).is_some());
    }

    #[test]
    fn level_checklist_toggles_mask_and_all() {
        let mut h = Harness::new(CpuiApp::for_test());
        h.app.page = clashlite::preferences::Page::Logs;
        h.frame();
        let l = &clashlite::i18n::t().logs;
        // Checklist trigger opens the menu; toggling INFO then WARN off
        // (reopening between picks) leaves only ERROR.
        h.click(Role::Button, "INFO · WARN · ERROR");
        h.click(Role::MenuItem, "✓ INFO");
        h.click(Role::Button, "WARN · ERROR");
        h.click(Role::MenuItem, "✓ WARN");
        assert_eq!(with_state(|s| s.core_mask), 0b1000);
        // `全部级别` selects every level from any partial mask.
        h.click(Role::Button, "ERROR");
        h.click(Role::MenuItem, l.all_levels);
        assert_eq!(with_state(|s| s.core_mask), ALL_CORE_LEVELS);
        assert_eq!(
            core_level_label(ALL_CORE_LEVELS, l.all_levels),
            l.all_levels
        );
        assert_eq!(core_level_label(0, l.all_levels), "—");
    }

    #[test]
    fn duplicate_runs_collapse_and_expand() {
        let rows: Vec<(u64, String, String)> = vec![
            (3, "INFO".into(), "same".into()),
            (2, "INFO".into(), "same".into()),
            (1, "WARN".into(), "other".into()),
        ];
        let collapsed = display_rows(&rows, None);
        assert_eq!(collapsed.len(), 2);
        assert_eq!(collapsed[0].count, 2);
        assert!(!collapsed[0].open);
        let expanded = display_rows(&rows, Some(0));
        assert_eq!(expanded.len(), 3);
        assert!(expanded[0].open);
        assert_eq!(expanded[1].index, 1);
        assert_eq!(expanded[1].count, 1);
    }

    #[test]
    fn preview_logs_are_newest_first() {
        let entries = preview_core_logs();
        assert!(entries[0].text.contains("demo-15"));
        assert!(entries[0].time > entries[1].time);
    }
}
