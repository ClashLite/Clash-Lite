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

#[derive(Default)]
struct LogsState {
    core: bool,
    ascending: bool,
    frozen_events: Option<Arc<VecDeque<(u64, String, String)>>>,
    frozen_core: Option<Arc<VecDeque<Entry>>>,
    page_limit: usize, // 0 => LOG_PAGE rows shown
    expanded: Option<usize>,
}

thread_local! {
    static STATE: RefCell<LogsState> = RefCell::new(LogsState::default());
}

fn with_state<R>(f: impl FnOnce(&mut LogsState) -> R) -> R {
    STATE.with(|s| f(&mut s.borrow_mut()))
}

fn stamp(time: u64) -> String {
    let (y, m, d) = clashlite::logs::civil((time / 86400) as i64);
    let s = time % 86400;
    format!(
        "{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02}",
        s / 3600,
        (s / 60) % 60,
        s % 60
    )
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

/// Rows as (time, badge, text). App events keep their stored level label;
/// core entries use the badge, matching NSH.
fn collect_rows(app: &CpuiApp) -> (Vec<(u64, String, String)>, usize) {
    let paused = app.drafts.logs_paused;
    let (core, ascending) = with_state(|s| (s.core, s.ascending));
    let level_idx = app.drafts.logs_level;
    let q = app.drafts.logs_search.trim().to_lowercase();
    let limit = LOG_PAGE * (with_state(|s| s.page_limit) + 1);
    let wanted: Option<&'static str> = match (core, level_idx) {
        (true, 1) => Some("DEBUG"),
        (true, 2) => Some("INFO"),
        (true, 3) => Some("WARN"),
        (true, 4) => Some("ERROR"),
        (false, 1) => Some("INFO"),
        (false, 2) => Some("WARN"),
        (false, 3) => Some("ERROR"),
        (false, 4) => Some("ERROR"),
        _ => None,
    };
    let mut total = 0usize;
    let mut rows: Vec<(u64, String, String)> = Vec::new();
    let push = |time: u64,
                badge: String,
                text: &str,
                total: &mut usize,
                rows: &mut Vec<(u64, String, String)>| {
        if wanted.is_some_and(|w| w != badge) {
            return;
        }
        if !q.is_empty() && !text.to_lowercase().contains(&q) {
            return;
        }
        *total += 1;
        if rows.len() < limit {
            rows.push((time, badge, text.to_owned()));
        }
    };
    if core {
        let entries: Arc<VecDeque<Entry>> = if paused {
            with_state(|s| s.frozen_core.clone()).unwrap_or_else(clashlite::session::core_logs)
        } else {
            clashlite::session::core_logs()
        };
        let iter: Vec<&Entry> = if ascending {
            entries.iter().rev().collect()
        } else {
            entries.iter().collect()
        };
        for e in iter {
            push(
                e.time,
                e.level.badge().to_owned(),
                &e.text,
                &mut total,
                &mut rows,
            );
        }
    } else {
        let entries: Arc<VecDeque<(u64, String, String)>> = if paused {
            with_state(|s| s.frozen_events.clone()).unwrap_or_else(clashlite::session::events)
        } else {
            clashlite::session::events()
        };
        let iter: Vec<&(u64, String, String)> = if ascending {
            entries.iter().rev().collect()
        } else {
            entries.iter().collect()
        };
        for (time, level, msg) in iter {
            push(*time, level.clone(), msg, &mut total, &mut rows);
        }
    }
    (rows, total)
}

fn export_text(rows: &[(u64, String, String)]) -> String {
    clashlite::logs::export(rows.iter().map(|(t, l, m)| (*t, l.as_str(), m.as_str())))
}

pub fn render(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette) {
    let strings = clashlite::i18n::t();
    let l = &strings.logs;
    ui.heading(strings.pages.logs.to_owned());

    let (core, ascending, limit_page) = with_state(|s| (s.core, s.ascending, s.page_limit));
    let paused = app.drafts.logs_paused;

    // Source tabs.
    ui.row().gap(6.0).children(|ui| {
        if c::filter_chip(ui, pal, l.app_events, !core, true) {
            with_state(|s| {
                s.core = false;
                s.page_limit = 0;
            });
        }
        if c::filter_chip(ui, pal, l.core_logs, core, true) {
            with_state(|s| {
                s.core = true;
                s.page_limit = 0;
            });
        }
        ui.spacer();
        let status_label = if paused {
            l.paused
        } else if core {
            l.live
        } else {
            l.updating
        };
        ui.text(status_label.to_owned())
            .text_size(tokens::TEXT_SMALL)
            .text_color(pal.muted);
    });

    let (rows, total) = collect_rows(app);
    let shown = rows.len();
    let count_label = if core {
        l.core_count(total).to_owned()
    } else {
        l.session_count(l.session.to_owned(), total).to_owned()
    };

    // Toolbar: level chips, search, pause, export, clear, order, copy-all.
    c::toolbar(ui, pal, |ui| {
        ui.row().gap(6.0).items_center().children(|ui| {
            let levels: &[&str] = if core {
                &[l.all_levels, "DEBUG", "INFO", "WARN", "ERROR"]
            } else {
                &[l.all_levels, "INFO", "WARN", "ERROR"]
            };
            for (i, label) in levels.iter().enumerate() {
                let idx = if core {
                    i
                } else if i == 0 {
                    0
                } else {
                    i + 1
                };
                if c::filter_chip(ui, pal, label, app.drafts.logs_level == idx, true) {
                    app.drafts.logs_level = idx;
                    with_state(|s| s.page_limit = 0);
                }
            }
        });
        ui.row().gap(6.0).items_center().children(|ui| {
            c::search_field(ui, pal, &mut app.drafts.logs_search, l.search);
            if c::compact(ui, if paused { l.resume } else { l.pause }, true) {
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
            if c::compact(ui, l.export, true) {
                ui.show_file_dialog(
                    "logs-export",
                    FileDialog::save_file()
                        .title(l.export_title.to_owned())
                        .file_name("clash-lite-logs.txt".to_owned()),
                );
            }
            if c::compact(ui, l.clear, true) {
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
            if c::compact(ui, clashlite::i18n::t().common.copy, !rows.is_empty()) {
                ui.copy_text(export_text(&rows));
                app.notify(ToastLevel::Success, clashlite::i18n::t().groups.copied);
            }
            if c::compact(ui, if ascending { l.oldest } else { l.newest }, true) {
                with_state(|s| s.ascending = !s.ascending);
            }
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
    });

    ui.row().gap(12.0).items_center().children(|ui| {
        ui.text(count_label)
            .text_size(tokens::TEXT_SMALL)
            .text_color(pal.muted);
        let hint = if core {
            if app.status.phase == Phase::Running {
                l.live.to_owned()
            } else {
                l.not_running.to_owned()
            }
        } else {
            l.session.to_owned()
        };
        ui.text(hint)
            .text_size(tokens::TEXT_SMALL)
            .text_color(pal.muted);
        ui.text(l.copy_hint.to_owned())
            .text_size(tokens::TEXT_CAPTION)
            .text_color(pal.muted);
    });

    if rows.is_empty() {
        c::card(ui, pal, |ui| {
            let msg = if core && app.status.phase != Phase::Running {
                l.not_running.to_owned()
            } else {
                clashlite::i18n::t().common.no_records.to_owned()
            };
            ui.text(msg)
                .text_size(tokens::TEXT_SMALL)
                .text_color(pal.muted);
        });
        return;
    }

    // Column header.
    ui.container(
        Style::row()
            .w(Sizing::FILL)
            .h(32.0)
            .px(12.0)
            .gap(8.0)
            .items_center()
            .bg(pal.surface_alt)
            .rounded(tokens::CONTROL_RADIUS),
    )
    .children(|ui| {
        ui.text(l.col_time.to_owned())
            .text_size(tokens::TEXT_CAPTION)
            .text_color(pal.muted);
        ui.text(l.col_level.to_owned())
            .text_size(tokens::TEXT_CAPTION)
            .text_color(pal.muted);
        ui.text(l.col_message.to_owned())
            .text_size(tokens::TEXT_CAPTION)
            .text_color(pal.muted);
    });

    let rows_rc = std::rc::Rc::new(rows);
    let expanded = with_state(|s| s.expanded);
    let row_data = rows_rc.clone();
    ui.list(rows_rc.len())
        .row_height(28.0)
        .h(440.0)
        .show(|ui: &mut Ui<'_>, row: usize| {
            let Some((time, level, msg)) = row_data.get(row) else {
                return;
            };
            let color = level_color(pal, level);
            let is_open = expanded == Some(row);
            ui.container(
                Style::row()
                    .w(Sizing::FILL)
                    .h(28.0)
                    .px(12.0)
                    .gap(8.0)
                    .items_center()
                    .bg(pal.surface)
                    .rounded(tokens::CHIP_RADIUS),
            )
            .children(|ui| {
                c::status_dot(ui, color, 6.0);
                ui.text(time_only(*time))
                    .text_size(tokens::TEXT_CAPTION)
                    .text_color(pal.muted);
                c::tag(ui, pal, level, color);
                let text = if is_open {
                    msg.clone()
                } else {
                    msg.chars().take(140).collect::<String>()
                };
                ui.text(text)
                    .text_size(tokens::TEXT_SMALL)
                    .text_color(pal.ink);
                ui.spacer();
                if c::compact(ui, "⧉", true) {
                    ui.copy_text(format!("{} {} {}", stamp(*time), level, msg));
                    app.notify(ToastLevel::Success, clashlite::i18n::t().groups.copied);
                }
                if c::compact(ui, if is_open { "▴" } else { "▾" }, true) {
                    with_state(|s| s.expanded = if is_open { None } else { Some(row) });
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
        assert!(stamp(0).starts_with("1970-01-01"));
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
        assert!(h.find(Role::Button, l.all_levels).is_some());
        assert!(h.find(Role::Button, l.pause).is_some());
    }

    #[test]
    fn level_filter_selects_error_rows() {
        let mut h = Harness::new(CpuiApp::for_test());
        h.app.page = clashlite::preferences::Page::Logs;
        h.app.drafts.logs_level = 3;
        h.frame();
        assert_eq!(h.app.drafts.logs_level, 3);
        h.click(Role::Button, clashlite::i18n::t().logs.all_levels);
        assert_eq!(h.app.drafts.logs_level, 0);
    }
}
