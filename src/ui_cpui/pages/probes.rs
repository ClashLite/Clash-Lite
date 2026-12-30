//! Network tests: fixed site tiles with resvg-cached brand marks, per-site
//! and all-site latency probes, semantic latency colors, one-click
//! diagnosis with grouped results and redacted copyable report.
//! Static counterpart of `src/ui/pages/probes.rs`.

use crate::ui_cpui::CpuiApp;
use crate::ui_cpui::components as c;
use crate::ui_cpui::theme::Palette;
use crate::ui_cpui::toast::ToastLevel;
use crate::ui_shared::tokens;
use clashlite::service::{Message, Phase};
use cpui::{Color, Sizing, Style, Ui};
use std::cell::RefCell;
use std::collections::HashMap;

pub const SITES: [(&str, &str); 8] = [
    ("Apple", "www.apple.com"),
    ("Microsoft", "www.microsoft.com"),
    ("Google", "www.google.com"),
    ("GitHub", "github.com"),
    ("YouTube", "www.youtube.com"),
    ("X", "x.com"),
    ("ChatGPT", "chatgpt.com"),
    ("Gemini", "gemini.google.com"),
];

/// (host, svg, dark-mode tint for monochrome marks) — rasterized through
/// `ui_shared::raster` via the component icon cache, like NSH site icons.
const MARKS: [(&str, &str, Option<Color>); 8] = [
    (
        "www.apple.com",
        include_str!("../../../assets/marks/apple.svg"),
        None,
    ),
    (
        "www.microsoft.com",
        include_str!("../../../assets/marks/microsoft.svg"),
        None,
    ),
    (
        "www.google.com",
        include_str!("../../../assets/marks/google.svg"),
        None,
    ),
    (
        "github.com",
        include_str!("../../../assets/marks/github.svg"),
        None,
    ),
    (
        "www.youtube.com",
        include_str!("../../../assets/marks/youtube.svg"),
        None,
    ),
    ("x.com", include_str!("../../../assets/marks/x.svg"), None),
    (
        "chatgpt.com",
        include_str!("../../../assets/marks/chatgpt.svg"),
        None,
    ),
    (
        "gemini.google.com",
        include_str!("../../../assets/marks/gemini.svg"),
        None,
    ),
];

/// Hosts whose brand mark is monochrome black: light ink in dark mode.
const MONO_HOSTS: [&str; 4] = ["www.apple.com", "github.com", "x.com", "chatgpt.com"];

#[derive(Clone, Debug, PartialEq)]
struct Measurement {
    code: u16,
    ms: u64,
}

#[derive(Default)]
struct ProbeState {
    results: HashMap<usize, Result<Measurement, String>>,
    busy: Vec<usize>,
    pending: HashMap<usize, std::sync::mpsc::Receiver<Result<Measurement, String>>>,
    diagnosis: Option<Vec<clashlite::diagnose::Check>>,
    diagnosis_running: bool,
    diagnosis_pending: Option<std::sync::mpsc::Receiver<Vec<clashlite::diagnose::Check>>>,
    report_open: bool,
    speed_group: String,
}

thread_local! {
    static STATE: RefCell<ProbeState> = RefCell::new(ProbeState::default());
}

fn with_state<R>(f: impl FnOnce(&mut ProbeState) -> R) -> R {
    STATE.with(|s| f(&mut s.borrow_mut()))
}

fn latency_color(pal: &Palette, ms: u64) -> Color {
    match ms {
        1..=99 => pal.mint,
        100..=299 => pal.accent,
        300..=500 => pal.warn,
        _ => pal.danger,
    }
}

fn route_port(app: &CpuiApp) -> Option<u16> {
    app.status.http_port
}

fn probe_url(host: &str) -> String {
    format!("https://{host}/")
}

/// Run one probe on a worker thread with curl through the local proxy port
/// (or direct when no port is published), mirroring NSH `request`.
fn spawn_probe(index: usize, host: &'static str, port: Option<u16>) {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let result = run_probe(&probe_url(host), port);
        let _ = tx.send(result);
    });
    with_state(|s| {
        s.busy.push(index);
        s.pending.insert(index, rx);
    });
}

fn run_probe(url: &str, port: Option<u16>) -> Result<Measurement, String> {
    let none = clashlite::i18n::t().probes.no_response;
    let mut curl = clashlite::subscriptions::curl()
        .map_err(|_| clashlite::i18n::t().probes.no_curl.to_owned())?;
    curl.arg("-q");
    let (bypass, proxy) = match port {
        Some(p) => ("", format!("http://127.0.0.1:{p}")),
        None => ("*", String::new()),
    };
    let output = curl
        .args([
            "--silent",
            "--head",
            "--noproxy",
            bypass,
            "--proxy",
            &proxy,
            "--max-time",
            "10",
            "-o",
            "/dev/null",
            "-w",
            "%{http_code} %{time_total}",
            url,
        ])
        .output()
        .map_err(|_| none.to_owned())?;
    if !output.status.success() && output.stdout.is_empty() {
        return Err(clashlite::i18n::t().probes.connect_failed.to_owned());
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let (code_s, secs_s) = text.trim().split_once(' ').ok_or_else(|| none.to_owned())?;
    let code: u16 = code_s
        .parse()
        .ok()
        .filter(|n| (100..600).contains(n))
        .ok_or_else(|| none.to_owned())?;
    let secs: f64 = secs_s
        .parse()
        .ok()
        .filter(|n: &f64| n.is_finite() && *n >= 0.)
        .ok_or_else(|| none.to_owned())?;
    Ok(Measurement {
        code,
        ms: ((secs * 1000.).round() as u64).max(1),
    })
}

fn poll_probes() {
    let pending: Vec<usize> = with_state(|s| s.pending.keys().copied().collect());
    for index in pending {
        let rx = with_state(|s| s.pending.remove(&index));
        let Some(rx) = rx else { continue };
        match rx.try_recv() {
            Ok(result) => with_state(|s| {
                s.busy.retain(|b| *b != index);
                s.results.insert(index, result);
            }),
            Err(std::sync::mpsc::TryRecvError::Empty) => with_state(|s| {
                s.pending.insert(index, rx);
            }),
            Err(_) => with_state(|s| {
                s.busy.retain(|b| *b != index);
                s.results.insert(
                    index,
                    Err(clashlite::i18n::t().probes.no_response.to_owned()),
                );
            }),
        }
    }
    let diag_rx = with_state(|s| s.diagnosis_pending.take());
    if let Some(rx) = diag_rx {
        match rx.try_recv() {
            Ok(checks) => with_state(|s| {
                s.diagnosis = Some(checks);
                s.diagnosis_running = false;
                s.report_open = true;
            }),
            Err(std::sync::mpsc::TryRecvError::Empty) => with_state(|s| {
                s.diagnosis_pending = Some(rx);
            }),
            Err(_) => with_state(|s| {
                s.diagnosis_running = false;
            }),
        }
    }
}

fn diagnosis_input(app: &CpuiApp) -> clashlite::diagnose::Input {
    let port = app
        .status
        .http_port
        .filter(|_| app.status.phase == Phase::Running);
    let env_proxy = clashlite::network::diagnostic_env_proxy(port, clashlite::diagnose::listening);
    #[cfg(any(windows, target_os = "linux"))]
    let system_proxy = clashlite::network::diagnostic_proxy(app.status.network, port);
    #[cfg(not(any(windows, target_os = "linux")))]
    let system_proxy = app.status.system_proxy.clone();
    // Core errors in the last ten minutes, counted from the log buffer.
    let now = clashlite::subscriptions::now();
    let core_errors = clashlite::session::core_logs()
        .iter()
        .filter(|e| e.level == clashlite::logs::Level::Error && now.saturating_sub(e.time) <= 600)
        .count();
    clashlite::diagnose::Input {
        running: app.status.phase == Phase::Running,
        version: app.status.version.clone(),
        port,
        mode: app.status.network,
        system_proxy,
        env_proxy,
        app_error: clashlite::session::error().is_some() || app.status.error.is_some(),
        core_errors,
    }
}

fn run_diagnosis(input: clashlite::diagnose::Input) -> Vec<clashlite::diagnose::Check> {
    clashlite::diagnose::run(
        &input,
        clashlite::diagnose::listening,
        clashlite::diagnose::resolve,
        |url, port| run_probe(url, Some(port)).map(|m| (m.code, m.ms)),
    )
}

pub fn render(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette) {
    poll_probes();
    let strings = clashlite::i18n::t();
    let p = &strings.probes;
    ui.heading(strings.pages.test.to_owned());

    let port = route_port(app);
    let ready = port.is_some();
    let scope_label = if ready {
        p.route_proxy
    } else {
        p.route_unavailable
    };
    let (busy, results) = with_state(|s| (s.busy.clone(), s.results.clone()));
    let any_busy = !busy.is_empty();
    let done_count = results.len();
    let err_count = results.values().filter(|r| r.is_err()).count();

    // Header: scope + run-all.
    ui.row().gap(8.0).items_center().children(|ui| {
        ui.text(p.sites.to_owned())
            .text_size(tokens::TEXT_PAGE)
            .font_semibold()
            .text_color(pal.ink);
        c::divider(ui, pal);
        ui.text(scope_label.to_owned())
            .text_size(tokens::TEXT_SMALL)
            .text_color(pal.muted);
        ui.spacer();
        let run_label = if any_busy {
            p.testing
        } else if done_count > 0 {
            p.retest_all
        } else {
            p.test_all
        };
        if c::primary_action(ui, run_label, ready && !any_busy) {
            for (i, (_, host)) in SITES.iter().enumerate() {
                spawn_probe(i, host, port);
            }
        }
    });
    if !ready {
        ui.text(p.not_ready.to_owned())
            .text_size(tokens::TEXT_SMALL)
            .text_color(pal.muted);
    }

    // Segmented status strip.
    ui.row().gap(4.0).h(12.0).children(|ui| {
        for (i, (name, _)) in SITES.iter().enumerate() {
            let seg = if busy.contains(&i) {
                pal.accent
            } else {
                match results.get(&i) {
                    Some(Ok(m)) => latency_color(pal, m.ms),
                    Some(Err(_)) => pal.danger,
                    None => pal.edge,
                }
            };
            let idx = i;
            let host_name = *name;
            ui.container(
                Style::row()
                    .fill()
                    .h(12.0)
                    .items_center()
                    .justify_center()
                    .rounded(tokens::CHIP_RADIUS),
            )
            .children(move |ui| {
                let _ = (idx, host_name);
                let _ = seg;
                ui.text("▬".to_owned())
                    .text_size(tokens::TEXT_CAPTION)
                    .text_color(seg);
            });
        }
    });

    ui.row().gap(8.0).items_center().children(|ui| {
        ui.text(p.filter_all(SITES.len()).to_owned())
            .text_size(tokens::TEXT_SMALL)
            .text_color(pal.muted);
        ui.spacer();
        if !any_busy && err_count > 0 && c::compact(ui, p.retry_failed, ready) {
            for (i, (_, host)) in SITES.iter().enumerate() {
                if results.get(&i).is_some_and(|r| r.is_err()) {
                    spawn_probe(i, host, port);
                }
            }
        }
    });

    // Site tiles in a 4-column (2 on narrow) equal grid.
    let (win_w, _) = ui.window_size();
    let cols = if win_w >= 860.0 { 4 } else { 2 };
    let mut idx = 0;
    while idx < SITES.len() {
        let row: Vec<usize> = (idx..(idx + cols).min(SITES.len())).collect();
        let n = row.len();
        ui.container(Style::row().w(Sizing::FILL).gap(12.0).items_stretch())
            .children(|ui| {
                for i in &row {
                    let i = *i;
                    ui.container(Style::column().fill()).children(|ui| {
                        render_tile(ui, app, pal, i, ready, port);
                    });
                }
                for _ in n..cols {
                    ui.container(Style::column().fill()).children(|_| {});
                }
            });
        idx += cols;
    }

    // Speed-test summary from the last bandwidth report.
    render_speed(ui, app, pal);

    // Diagnosis panel.
    render_diagnosis(ui, app, pal);
}

fn render_tile(
    ui: &mut Ui<'_>,
    app: &mut CpuiApp,
    pal: &Palette,
    index: usize,
    ready: bool,
    port: Option<u16>,
) {
    let p = &clashlite::i18n::t().probes;
    let (name, host) = SITES[index];
    let busy = with_state(|s| s.busy.contains(&index));
    let result = with_state(|s| s.results.get(&index).cloned());
    let (status_label, status_color) = match (&result, busy) {
        (_, true) => (p.testing.to_owned(), pal.accent),
        (Some(Ok(m)), _) => {
            if m.code >= 400 {
                (format!("HTTP {}", m.code), pal.warn)
            } else {
                (format!("{} ms", m.ms), latency_color(pal, m.ms))
            }
        }
        (Some(Err(e)), _) => (e.clone(), pal.danger),
        (None, _) => (
            if ready {
                clashlite::i18n::t().dashboard.tap_test.to_owned()
            } else {
                p.untested.to_owned()
            },
            pal.muted,
        ),
    };
    let tint = if pal.dark && MONO_HOSTS.contains(&host) {
        Some(pal.ink)
    } else {
        MARKS[index].2
    };
    let border = match &result {
        Some(Err(_)) => pal.danger,
        Some(Ok(m)) if m.code >= 400 => pal.warn,
        _ => pal.edge,
    };
    c::card_tinted(ui, pal, pal.surface, border, |ui| {
        ui.container(Style::column().w(Sizing::FILL).gap(4.0).items_center())
            .children(|ui| {
                let svg = MARKS[index].1;
                let key = MARKS[index].0;
                let mut rendered = false;
                if let Some(bitmap) = app.assets.bitmap(key, svg, 48, tint) {
                    ui.image(&bitmap).size(31.0, 31.0).alt(name.to_owned());
                    rendered = true;
                }
                if !rendered {
                    ui.text(name.chars().take(2).collect::<String>())
                        .text_size(tokens::TEXT_TITLE)
                        .text_color(pal.muted);
                }
                ui.text(name.to_owned())
                    .text_size(tokens::TEXT_BODY)
                    .font_semibold()
                    .text_color(pal.ink);
                ui.text(status_label)
                    .text_size(tokens::TEXT_SMALL)
                    .text_color(status_color);
            });
        if c::primary_action(ui, p.test, ready && !busy) {
            spawn_probe(index, host, port);
        }
    });
}

fn render_speed(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette) {
    let p = &clashlite::i18n::t().probes;
    let report = &app.status.bandwidth;
    let groups = clashlite::session::groups();
    let eligible: Vec<String> = groups
        .as_ref()
        .map(|g| {
            g.groups
                .iter()
                .filter(|gr| !gr.members.is_empty() && gr.shown(app.status.mode))
                .map(|gr| gr.name.clone())
                .collect()
        })
        .unwrap_or_default();
    let current = with_state(|s| s.speed_group.clone());
    let group = eligible
        .iter()
        .find(|g| **g == current)
        .or_else(|| eligible.first())
        .cloned();
    let mut rates: Vec<(&String, &u64)> = report.rates.iter().collect();
    rates.sort_by_key(|(_, r)| std::cmp::Reverse(**r));
    let max_rate = rates.first().map(|(_, r)| **r).unwrap_or(0).max(1);

    c::card(ui, pal, |ui| {
        c::section_header(ui, pal, p.speed_title, Some(p.speed_hint), |_| {});
        if rates.is_empty() {
            ui.text(if group.is_none() {
                p.no_groups.to_owned()
            } else if app.status.delay_group.is_some() {
                p.delay_running.to_owned()
            } else {
                p.speed_quota_hint.to_owned()
            })
            .text_size(tokens::TEXT_SMALL)
            .text_color(pal.muted);
        } else {
            for (name, rate) in &rates {
                ui.row().gap(8.0).items_center().children(|ui| {
                    ui.text((*name).clone())
                        .text_size(tokens::TEXT_SMALL)
                        .text_color(pal.ink);
                    let _ = ui.progress((**rate as f64 / max_rate as f64).clamp(0.0, 1.0));
                    ui.text(clashlite::bandwidth::speed(**rate))
                        .text_size(tokens::TEXT_SMALL)
                        .text_color(pal.muted);
                });
            }
        }
        if report.running && !report.message.is_empty() {
            ui.text(report.message.clone())
                .text_size(tokens::TEXT_SMALL)
                .text_color(pal.muted);
        }
        ui.row().gap(8.0).items_center().children(|ui| {
            ui.text(p.speed_quota_hint.to_owned())
                .text_size(tokens::TEXT_CAPTION)
                .text_color(pal.muted);
            ui.spacer();
            if let Some(g) = &group {
                let can_test = app.status.phase == Phase::Running && !app.status.testing();
                if report.running {
                    if c::danger_action(ui, clashlite::i18n::t().common.stop, true) {
                        clashlite::session::send(Message::Bandwidth(None));
                    }
                } else if c::primary_action(
                    ui,
                    if rates.is_empty() {
                        p.speed_start
                    } else {
                        p.speed_retest
                    },
                    can_test,
                ) {
                    clashlite::session::send(Message::Bandwidth(Some((g.clone(), false))));
                }
                if c::compact(ui, p.speed_select, can_test) {
                    clashlite::session::send(Message::Bandwidth(Some((g.clone(), true))));
                }
            }
        });
    });
}

fn render_diagnosis(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette) {
    let p = &clashlite::i18n::t().probes;
    let d = &clashlite::i18n::t().diagnose;
    let (checks, running, open) =
        with_state(|s| (s.diagnosis.clone(), s.diagnosis_running, s.report_open));
    c::card(ui, pal, |ui| {
        c::section_header(
            ui,
            pal,
            p.diagnose_row_title,
            Some(if checks.is_some() {
                p.diagnose_done
            } else {
                p.diagnose_summary
            }),
            |ui| {
                if c::primary_action(
                    ui,
                    if running {
                        d.running
                    } else if checks.is_some() {
                        p.diagnose_rerun
                    } else {
                        d.run
                    },
                    !running,
                ) {
                    let input = diagnosis_input(app);
                    let (tx, rx) = std::sync::mpsc::channel();
                    std::thread::spawn(move || {
                        let _ = tx.send(run_diagnosis(input));
                    });
                    with_state(|s| {
                        s.diagnosis_running = true;
                        s.diagnosis_pending = Some(rx);
                    });
                }
            },
        );
        ui.text(d.hint.to_owned())
            .text_size(tokens::TEXT_SMALL)
            .text_color(pal.muted);
        let Some(checks) = checks else {
            ui.text(p.diagnose_idle_hint.to_owned())
                .text_size(tokens::TEXT_SMALL)
                .text_color(pal.muted);
            return;
        };
        let passes = checks
            .iter()
            .filter(|c| c.level == clashlite::diagnose::Level::Pass)
            .count();
        let warns = checks
            .iter()
            .filter(|c| c.level == clashlite::diagnose::Level::Warn)
            .count();
        let fails = checks
            .iter()
            .filter(|c| c.level == clashlite::diagnose::Level::Fail)
            .count();
        if warns == 0 && fails == 0 {
            c::status_badge(ui, pal, p.diagnose_all_ok, pal.mint, true);
        } else {
            ui.text(format!(
                "{} {} · {} {} · {} {}",
                passes,
                clashlite::diagnose::Level::Pass as u8,
                warns,
                clashlite::diagnose::Level::Warn as u8,
                fails,
                clashlite::diagnose::Level::Fail as u8,
            ))
            .text_size(tokens::TEXT_SMALL)
            .text_color(pal.muted);
        }
        // Toggle detailed report.
        if c::compact(
            ui,
            if open {
                p.diagnose_hide_report
            } else {
                p.diagnose_view_report
            },
            true,
        ) {
            with_state(|s| s.report_open = !s.report_open);
        }
        if open {
            render_check_group(ui, pal, "Pass", &checks);
            render_check_group(ui, pal, "Warn", &checks);
            render_check_group(ui, pal, "Fail", &checks);
        }
        // Redacted report copy (states/counts only, never addresses).
        if c::compact(ui, d.copy, true) {
            let report = clashlite::diagnose::report(
                &checks,
                clashlite::DISPLAY_VERSION,
                clashlite::subscriptions::now(),
            );
            ui.copy_text(report);
            app.notify(ToastLevel::Success, d.copied);
        }
    });
}

fn render_check_group(
    ui: &mut Ui<'_>,
    pal: &Palette,
    group: &str,
    checks: &[clashlite::diagnose::Check],
) {
    use clashlite::diagnose::Level;
    let (level, color) = match group {
        "Pass" => (Level::Pass, pal.mint),
        "Warn" => (Level::Warn, pal.warn),
        _ => (Level::Fail, pal.danger),
    };
    let items: Vec<&clashlite::diagnose::Check> =
        checks.iter().filter(|c| c.level == level).collect();
    if items.is_empty() {
        return;
    }
    let p = &clashlite::i18n::t().probes;
    let _ = p;
    ui.text(group.to_owned())
        .text_size(tokens::TEXT_SMALL)
        .font_semibold()
        .text_color(color);
    for check in items {
        ui.row().gap(8.0).items_center().children(|ui| {
            c::status_dot(ui, color, 8.0);
            ui.text(check.name.to_owned())
                .text_size(tokens::TEXT_SMALL)
                .text_color(pal.ink);
            ui.text(check.detail.clone())
                .text_size(tokens::TEXT_SMALL)
                .text_color(pal.muted);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cpui_test::{Harness, Role};

    #[test]
    fn latency_semantic_colors() {
        let pal = Palette::new(false, None);
        assert_eq!(latency_color(&pal, 50), pal.mint);
        assert_eq!(latency_color(&pal, 150), pal.accent);
        assert_eq!(latency_color(&pal, 400), pal.warn);
        assert_eq!(latency_color(&pal, 900), pal.danger);
    }

    #[test]
    fn sites_table_is_fixed_eight() {
        assert_eq!(SITES.len(), 8);
        assert!(SITES.iter().any(|(_, h)| *h == "github.com"));
        for (host, svg, _) in MARKS {
            assert!(svg.contains("<svg"), "{host} mark is not svg");
        }
    }

    #[test]
    fn probes_page_renders_tiles_and_diagnosis() {
        let mut h = Harness::new(CpuiApp::for_test());
        h.app.page = clashlite::preferences::Page::Test;
        h.frame();
        let p = &clashlite::i18n::t().probes;
        assert!(
            h.find(Role::Button, p.test_all).is_some() || h.find(Role::Button, p.testing).is_some()
        );
        assert!(h.find(Role::Label, "GitHub").is_some());
        assert!(
            h.find(Role::Button, clashlite::i18n::t().diagnose.run)
                .is_some()
        );
    }
}
