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

struct LogsState {
    core: bool,
    ascending: bool,
    frozen_events: Option<Arc<VecDeque<(u64, String, String)>>>,
    frozen_core: Option<Arc<VecDeque<Entry>>>,
    page_limit: usize, // 0 => LOG_PAGE rows shown
    expanded: Option<usize>,
}

impl Default for LogsState {
    fn default() -> Self {
        Self {
            core: true,
            ascending: false,
            frozen_events: None,
            frozen_core: None,
            page_limit: 0,
            expanded: None,
        }
    }
}

thread_local! {
    static STATE: RefCell<LogsState> = RefCell::new(LogsState::default());
}

const ICON_CORE_LOGS: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.65" stroke-linecap="round" stroke-linejoin="round"><rect x="2" y="4" width="20" height="16" rx="4"/><path d="m6 9 3 3-3 3m6 0h5"/></svg>"##;
const ICON_APP_EVENTS: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><path d="M9 3h6q5 0 5 5v8q0 5-5 5H9q-5 0-5-5V8q0-5 5-5Z"/><path d="M8 9h8M8 12.5h8M8 16h5"/></svg>"##;
const ICON_FILTER: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M3 8h6M15 8h6"/><circle cx="12" cy="8" r="2.5"/><path d="M3 16h10M19 16h2"/><circle cx="16" cy="16" r="2.5"/></svg>"##;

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
        let mut entries: Arc<VecDeque<Entry>> = if paused {
            with_state(|s| s.frozen_core.clone()).unwrap_or_else(clashlite::session::core_logs)
        } else {
            clashlite::session::core_logs()
        };
        // The NSH preview seeds demo core logs into the session
        // (`ui/preview.rs`); the CPUI preview fixture does not, so mirror
        // the same 32 synthetic entries here when the session is empty.
        if entries.is_empty() && app.preview {
            entries = Arc::new(preview_core_logs());
        }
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

/// Synthetic core logs mirroring the NSH preview fixture (`ui/preview.rs`).
fn preview_core_logs() -> VecDeque<Entry> {
    (0..32)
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

pub fn render(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette) {
    let strings = clashlite::i18n::t();
    let l = &strings.logs;
    let (core, ascending, limit_page) = with_state(|s| (s.core, s.ascending, s.page_limit));
    let paused = app.drafts.logs_paused;
    let (rows, total) = collect_rows(app);
    let shown = rows.len();
    let count_label = if core {
        l.core_count(total).to_owned()
    } else {
        l.session_count(l.session.to_owned(), total).to_owned()
    };

    // Header: title + count subtitle, pause/export/clear, search (NSH layout).
    ui.row()
        .w(Sizing::FILL)
        .gap(8.0)
        .items_center()
        .children(|ui| {
            ui.heading(strings.pages.logs.to_owned());
            ui.text(count_label.clone())
                .text_size(tokens::TEXT_SMALL)
                .text_color(pal.muted);
            ui.spacer();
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
            ui.container(Style::row().w(200.0)).children(|ui| {
                c::search_field(ui, pal, &mut app.drafts.logs_search, l.search);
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
    let level_options: Vec<(usize, String)> = if core {
        vec![
            (0, l.all_levels.to_owned()),
            (1, "DEBUG".to_owned()),
            (2, "INFO".to_owned()),
            (3, "WARN".to_owned()),
            (4, "ERROR".to_owned()),
        ]
    } else {
        vec![
            (0, l.all_levels.to_owned()),
            (1, "INFO".to_owned()),
            (2, "WARN".to_owned()),
            (3, "ERROR".to_owned()),
        ]
    };
    let level_label = level_options
        .iter()
        .find(|(idx, _)| *idx == app.drafts.logs_level)
        .map(|(_, label)| label.clone())
        .unwrap_or_else(|| l.all_levels.to_owned());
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
                            with_state(|s| {
                                s.core = *value;
                                s.page_limit = 0;
                                s.expanded = None;
                            });
                        }
                    }
                    ui.spacer();
                    // Level dropdown trigger + menu.
                    let filter_icon =
                        app.assets
                            .bitmap("logs-filter", ICON_FILTER, 32, Some(pal.muted));
                    let chev_icon = app.assets.bitmap(
                        "chevron-down",
                        include_str!("../../../assets/ui/chevron-down.svg"),
                        32,
                        Some(pal.muted),
                    );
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
                    let resp = trigger.response();
                    ui.dropdown_menu(&resp).children(|ui| {
                        for (idx, label) in &level_options {
                            let is_active = app.drafts.logs_level == *idx;
                            let text = if is_active {
                                format!("✓ {label}")
                            } else {
                                label.clone()
                            };
                            if ui.menu_item(text).clicked() {
                                app.drafts.logs_level = *idx;
                                with_state(|s| s.page_limit = 0);
                            }
                        }
                    });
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

    // The page renders inside the shell's scroll column, whose height is
    // content-sized, so a fill-sized middle would collapse. Size the middle
    // from the window instead (the groups/rules list pattern) so the footer
    // stays pinned at the bottom of the viewport like NSH's flex_1 scroll.
    let (_, win_h) = ui.window_size();
    let list_h = (win_h - 228.0).clamp(220.0, 1200.0);
    if rows.is_empty() {
        let msg = if core && app.status.phase != Phase::Running {
            l.not_running.to_owned()
        } else {
            clashlite::i18n::t().common.no_records.to_owned()
        };
        ui.container(
            Style::column()
                .w(Sizing::FILL)
                .h(list_h)
                .items_center()
                .justify_center()
                .gap(12.0),
        )
        .children(|ui| {
            ui.text(msg)
                .text_size(tokens::TEXT_BODY)
                .text_color(pal.muted);
        });
        bottom_bar(ui, app, pal, core, ascending, paused, total);
        return;
    }

    let rows_rc = std::rc::Rc::new(rows);
    let expanded = with_state(|s| s.expanded);
    let row_data = rows_rc.clone();
    ui.list(rows_rc.len())
        .row_height(28.0)
        .h(list_h)
        .show(|ui: &mut Ui<'_>, row: usize| {
            let Some((time, level, msg)) = row_data.get(row) else {
                return;
            };
            let color = level_color(pal, level);
            let is_open = expanded == Some(row);
            c::hover_fill_look(
                ui.container(
                    Style::row()
                        .w(Sizing::FILL)
                        .h(28.0)
                        .px(12.0)
                        .gap(8.0)
                        .items_center()
                        .bg(pal.surface)
                        .rounded(tokens::CHIP_RADIUS),
                ),
                pal,
            )
            .children(|ui| {
                c::status_dot(ui, color, 6.0);
                ui.text(time_only(*time))
                    .text_size(tokens::TEXT_CAPTION)
                    .text_color(pal.muted)
                    .mono();
                c::tag(ui, pal, level, color);
                let text = if is_open {
                    msg.clone()
                } else {
                    msg.chars().take(140).collect::<String>()
                };
                ui.text(text)
                    .text_size(tokens::TEXT_SMALL)
                    .text_color(pal.ink)
                    .mono();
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

    bottom_bar(ui, app, pal, core, ascending, paused, total);
    let _ = Level::Info;
}

fn bottom_bar(
    ui: &mut Ui<'_>,
    app: &CpuiApp,
    pal: &Palette,
    core: bool,
    ascending: bool,
    paused: bool,
    total: usize,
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
            ui.text(l.count(total))
                .text_size(tokens::TEXT_CAPTION)
                .text_color(pal.muted);
            ui.spacer();
            if c::compact(ui, if ascending { l.oldest } else { l.newest }, true) {
                with_state(|s| s.ascending = !s.ascending);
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
        h.frame();
        let l = &clashlite::i18n::t().logs;
        // Level dropdown trigger (named by the current level) opens the menu.
        h.click(Role::Button, l.all_levels);
        h.click(Role::MenuItem, "ERROR");
        assert_eq!(h.app.drafts.logs_level, 4);
        // Back to all levels via the trigger (now named ERROR) + menu item.
        h.click(Role::Button, "ERROR");
        h.click(Role::MenuItem, l.all_levels);
        assert_eq!(h.app.drafts.logs_level, 0);
    }
}
