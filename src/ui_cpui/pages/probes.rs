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
        // NSH tints the monochrome mark brand red (0xff0033).
        Some(Color::hex(0xff0033)),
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

type PrivacyRx = std::sync::mpsc::Receiver<Result<(String, String, String), String>>;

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
    tools_open: [bool; 4],
    stream_busy: Vec<usize>,
    stream_results: HashMap<usize, String>,
    stream_pending: HashMap<usize, std::sync::mpsc::Receiver<Result<Measurement, String>>>,
    privacy_busy: bool,
    privacy_summary: Option<String>,
    privacy_pending: Option<PrivacyRx>,
}

const STREAM_SITES: [(&str, &str); 2] = [
    ("Netflix", "www.netflix.com"),
    ("Disney+", "www.disneyplus.com"),
];

fn media_status(code: u16) -> &'static str {
    let p = &clashlite::i18n::t().probes;
    match code {
        200..=299 => p.reachable,
        300..=399 => p.redirected,
        403 => p.forbidden,
        451 => p.restricted,
        _ => p.unverified,
    }
}

fn spawn_stream(index: usize, host: &'static str, port: Option<u16>) {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(run_probe(&probe_url(host), port));
    });
    with_state(|s| {
        if !s.stream_busy.contains(&index) {
            s.stream_busy.push(index);
        }
        s.stream_pending.insert(index, rx);
    });
}

fn mask_ip(ip: &str) -> String {
    let parts: Vec<&str> = ip.split('.').collect();
    if parts.len() == 4 {
        format!("{}.{}.•••.•••", parts[0], parts[1])
    } else {
        ip.chars().take(6).collect::<String>() + "•••"
    }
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
    let stream_keys: Vec<usize> = with_state(|s| s.stream_pending.keys().copied().collect());
    for index in stream_keys {
        let rx = with_state(|s| s.stream_pending.remove(&index));
        let Some(rx) = rx else { continue };
        match rx.try_recv() {
            Ok(result) => with_state(|s| {
                s.stream_busy.retain(|b| *b != index);
                let label = match &result {
                    Ok(m) => media_status(m.code).to_owned(),
                    Err(e) => e.clone(),
                };
                s.stream_results.insert(index, label);
            }),
            Err(std::sync::mpsc::TryRecvError::Empty) => with_state(|s| {
                s.stream_pending.insert(index, rx);
            }),
            Err(_) => with_state(|s| {
                s.stream_busy.retain(|b| *b != index);
                s.stream_results
                    .insert(index, clashlite::i18n::t().probes.no_response.to_owned());
            }),
        }
    }
    let privacy_rx = with_state(|s| s.privacy_pending.take());
    if let Some(rx) = privacy_rx {
        match rx.try_recv() {
            Ok(result) => with_state(|s| {
                s.privacy_busy = false;
                s.privacy_summary = Some(match result {
                    Ok((ip, city, country)) => {
                        let place = if city.is_empty() {
                            country
                        } else if country.is_empty() {
                            city
                        } else {
                            format!("{city} · {country}")
                        };
                        if place.is_empty() {
                            mask_ip(&ip)
                        } else {
                            format!("{} · {place}", mask_ip(&ip))
                        }
                    }
                    Err(e) => e,
                });
            }),
            Err(std::sync::mpsc::TryRecvError::Empty) => with_state(|s| {
                s.privacy_pending = Some(rx);
            }),
            Err(_) => with_state(|s| {
                s.privacy_busy = false;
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

fn tool_icon(
    app: &mut CpuiApp,
    pal: &Palette,
    index: usize,
    key: &str,
    svg: &str,
) -> Option<cpui::Bitmap> {
    let open = with_state(|s| s.tools_open[index]);
    let tint = if open { pal.accent } else { pal.muted };
    app.assets.bitmap(key, svg, 32, Some(tint))
}

fn tool_row(
    ui: &mut Ui<'_>,
    pal: &Palette,
    index: usize,
    bitmap: Option<cpui::Bitmap>,
    heading: &str,
    summary: &str,
    body: impl FnOnce(&mut Ui<'_>),
) {
    let open = with_state(|s| s.tools_open[index]);
    // 15px vector chevron (canvas): an `IconCache` fetch here would clash
    // with the body closure's `app` capture at every call site.
    c::divider(ui, pal);
    ui.container(Style::column().w(Sizing::FILL))
        .children(|ui| {
            // Full-row hover fill (NSH `tool_row` button hover) with the
            // row label, muted summary, and chevron at the right edge.
            c::hover_fill_look(
                ui.container(
                    Style::row()
                        .w(Sizing::FILL)
                        .h(48.0)
                        .gap(12.0)
                        .items_center(),
                ),
                pal,
            )
            .children(|ui| {
                if let Some(bitmap) = &bitmap {
                    ui.image(bitmap).size(16.0, 16.0).alt(heading.to_owned());
                }
                if open {
                    ui.text(heading.to_owned())
                        .text_size(tokens::TEXT_BODY)
                        .font_semibold()
                        .text_color(pal.accent);
                } else {
                    c::row_label(ui, pal, heading);
                }
                ui.spacer();
                ui.text(summary.to_owned())
                    .text_size(tokens::TEXT_SMALL)
                    .text_color(pal.muted);
                if open {
                    c::chevron_down(ui, pal);
                } else {
                    c::chevron_right(ui, pal);
                }
                let clicked = c::overlay_click(ui, heading, true);
                if clicked {
                    with_state(|s| s.tools_open[index] = !s.tools_open[index]);
                }
            });
            if open {
                ui.column()
                    .w(Sizing::FILL)
                    .gap(12.0)
                    .pt(4.0)
                    .pb(16.0)
                    .children(body);
            }
        });
}

pub fn render(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette) {
    poll_probes();
    let strings = clashlite::i18n::t();
    let p = &strings.probes;
    let port = route_port(app);
    let ready = port.is_some();
    let scope_label = match clashlite::ipinfo::Route::current(&app.status) {
        Some(clashlite::ipinfo::Route::Local) => p.route_local,
        Some(clashlite::ipinfo::Route::Proxy(_)) => p.route_proxy,
        None => p.route_unavailable,
    };
    let (busy, results) = with_state(|s| (s.busy.clone(), s.results.clone()));
    let any_busy = !busy.is_empty();
    let done_count = results.len();
    let err_count = results.values().filter(|r| r.is_err()).count();
    let run_label = if any_busy {
        p.testing
    } else if done_count > 0 {
        p.retest_all
    } else {
        p.test_all
    };

    // Header: sites title + scope, inverse run-all button (right).
    ui.row()
        .w(Sizing::FILL)
        .gap(12.0)
        .items_center()
        .pt(12.0)
        .pb(8.0)
        .children(|ui| {
            c::page_title(ui, pal, p.sites);
            ui.container(Style::column().w(1.0).h(14.0).bg(pal.edge))
                .children(|_| {});
            ui.text(scope_label.to_owned())
                .text_size(tokens::TEXT_SMALL)
                .text_color(pal.muted);
            ui.spacer();
            let inv_bg = cpui::Color::hex(tokens::INVERSE_FILL.pick(pal.dark));
            let inv_fg = cpui::Color::hex(tokens::INVERSE_FG.pick(pal.dark));
            let inv_edge = cpui::Color::hex(tokens::INVERSE_EDGE.pick(pal.dark));
            let run_icon = app.assets.bitmap(
                if done_count > 0 {
                    "refresh"
                } else {
                    "media-play"
                },
                if done_count > 0 {
                    include_str!("../../../assets/ui/refresh.svg")
                } else {
                    include_str!("../../../assets/ui/media-play.svg")
                },
                32,
                Some(inv_fg),
            );
            let mut run_clicked = false;
            // NSH inverse run-all: hover paints `inverse_fill_hover`.
            let container = ui.container(
                Style::row()
                    .h(33.0)
                    .px(12.0)
                    .gap(6.0)
                    .items_center()
                    .rounded(tokens::SUBCARD_RADIUS)
                    .bg(inv_bg)
                    .border(1.0, inv_edge),
            );
            let container = if ready && !any_busy {
                c::hover_look(
                    container,
                    pal.inverse_fill_hover,
                    Some(tokens::PRESSED_OPACITY),
                )
            } else {
                container
            };
            container.children(|ui| {
                if !any_busy && let Some(bitmap) = &run_icon {
                    ui.image(bitmap).size(14.0, 14.0).alt(run_label.to_owned());
                }
                ui.text(run_label.to_owned())
                    .text_size(tokens::TEXT_SMALL)
                    .text_color(inv_fg)
                    .font_semibold();
                run_clicked = c::overlay_click(ui, run_label, ready && !any_busy);
            });
            if run_clicked {
                for (i, (_, host)) in SITES.iter().enumerate() {
                    spawn_probe(i, host, port);
                }
            }
        });

    // Segmented status strip: one clickable bar per site.
    ui.row()
        .w(Sizing::FILL)
        .gap(4.0)
        .h(12.0)
        .items_center()
        .children(|ui| {
            for (i, (name, host)) in SITES.iter().enumerate() {
                let seg = if busy.contains(&i) {
                    pal.accent
                } else {
                    match results.get(&i) {
                        Some(Ok(m)) if m.code >= 400 => pal.warn,
                        Some(Ok(_)) => pal.mint,
                        Some(Err(_)) => pal.danger,
                        None => pal.edge,
                    }
                };
                let mut clicked = false;
                ui.container(Style::row().fill().h(12.0).items_center().justify_center())
                    .children(|ui| {
                        ui.container(Style::row().w(Sizing::FILL).h(4.0).rounded(2.0).bg(seg))
                            .children(|_| {});
                        clicked = c::overlay_response(
                            ui,
                            name,
                            ready && !busy.contains(&i),
                            Some((*name).to_owned()),
                        )
                        .clicked();
                    });
                if clicked {
                    spawn_probe(i, host, port);
                }
            }
        });

    // Summary bar: site count (left), retry failed (right).
    ui.row()
        .w(Sizing::FILL)
        .gap(20.0)
        .h(40.0)
        .px(1.0)
        .items_center()
        .children(|ui| {
            ui.text(p.filter_all(SITES.len()).to_owned())
                .text_size(tokens::TEXT_SMALL)
                .font_medium()
                .text_color(pal.muted);
            ui.spacer();
            if !any_busy
                && err_count > 0
                && ui
                    .button(p.retry_failed.to_owned())
                    .ghost()
                    .small()
                    .aria_label(p.retry_failed.to_owned())
                    .clicked()
            {
                for (i, (_, host)) in SITES.iter().enumerate() {
                    if results.get(&i).is_some_and(|r| r.is_err()) {
                        spawn_probe(i, host, port);
                    }
                }
            }
        });

    if !ready {
        ui.text(p.not_ready.to_owned())
            .text_size(tokens::TEXT_SMALL)
            .text_color(pal.muted);
    }

    // Site tiles in a 4-column (2 on narrow) equal grid.
    let (win_w, _) = ui.window_size();
    let cols = if win_w >= 860.0 { 4usize } else { 2usize };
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

    // Tool rows: speed / diagnose / streaming / privacy.
    ui.container(Style::column().w(Sizing::FILL).mt(20.0).px(2.0))
        .children(|ui| {
            let speed_summary = app
                .status
                .bandwidth
                .rates
                .iter()
                .max_by_key(|(_, r)| *r)
                .map(|(name, rate)| format!("{name} · {}", clashlite::bandwidth::speed(*rate)))
                .unwrap_or_else(|| "Cloudflare".to_owned());
            tool_row(
                ui,
                pal,
                0,
                tool_icon(
                    app,
                    pal,
                    0,
                    p.speed_title,
                    include_str!("../../../assets/ui/download.svg"),
                ),
                p.speed_title,
                &speed_summary,
                |ui| render_speed(ui, app, pal),
            );
            let diagnose_summary = with_state(|s| {
                s.diagnosis.as_ref().map_or_else(
                    || p.diagnose_summary.to_owned(),
                    |checks| {
                        let fails = checks
                            .iter()
                            .filter(|c| c.level == clashlite::diagnose::Level::Fail)
                            .count();
                        let warns = checks
                            .iter()
                            .filter(|c| c.level == clashlite::diagnose::Level::Warn)
                            .count();
                        if fails + warns == 0 {
                            p.diagnose_all_ok.to_owned()
                        } else {
                            format!(
                                "{} {} · {} {}",
                                warns,
                                clashlite::diagnose::Level::Warn as u8,
                                fails,
                                clashlite::diagnose::Level::Fail as u8
                            )
                        }
                    },
                )
            });
            tool_row(
                ui,
                pal,
                1,
                tool_icon(
                    app,
                    pal,
                    1,
                    p.diagnose_row_title,
                    include_str!("../../../assets/ui/activity.svg"),
                ),
                p.diagnose_row_title,
                &diagnose_summary,
                |ui| render_diagnosis(ui, app, pal),
            );
            tool_row(
                ui,
                pal,
                2,
                tool_icon(
                    app,
                    pal,
                    2,
                    p.streaming_title,
                    include_str!("../../../assets/ui/media-play.svg"),
                ),
                p.streaming_title,
                "Netflix · Disney+",
                |ui| render_streaming(ui, app, pal, ready, port),
            );
            let privacy_summary = with_state(|s| {
                s.privacy_summary
                    .clone()
                    .unwrap_or_else(|| p.privacy_summary.to_owned())
            });
            tool_row(
                ui,
                pal,
                3,
                tool_icon(
                    app,
                    pal,
                    3,
                    p.privacy_row_title,
                    include_str!("../../../assets/ui/shield-check.svg"),
                ),
                p.privacy_row_title,
                &privacy_summary,
                |ui| render_privacy(ui, app, pal, ready),
            );
        });
}

fn render_streaming(
    ui: &mut Ui<'_>,
    _app: &mut CpuiApp,
    pal: &Palette,
    ready: bool,
    port: Option<u16>,
) {
    let p = &clashlite::i18n::t().probes;
    let (busy, results) = with_state(|s| (s.stream_busy.clone(), s.stream_results.clone()));
    ui.row()
        .w(Sizing::FILL)
        .gap(12.0)
        .items_stretch()
        .children(|ui| {
            for (i, (name, host)) in STREAM_SITES.iter().enumerate() {
                let is_busy = busy.contains(&i);
                let status = if is_busy {
                    p.testing.to_owned()
                } else {
                    results
                        .get(&i)
                        .cloned()
                        .unwrap_or_else(|| p.untested.to_owned())
                };
                let color = if is_busy {
                    pal.accent
                } else if results.contains_key(&i) {
                    pal.mint
                } else {
                    pal.muted
                };
                ui.container(Style::column().fill()).children(|ui| {
                    c::card(ui, pal, |ui| {
                        ui.row().gap(12.0).items_center().children(|ui| {
                            ui.column().fill().gap(2.0).children(|ui| {
                                ui.text((*name).to_owned())
                                    .text_size(tokens::TEXT_BODY)
                                    .font_semibold()
                                    .text_color(pal.ink);
                                ui.text(status)
                                    .text_size(tokens::TEXT_SMALL)
                                    .text_color(color);
                            });
                            if c::icon_button(ui, pal, "↻", p.detect, ready && !is_busy, is_busy)
                            {
                                spawn_stream(i, host, port);
                            }
                        });
                    });
                });
            }
        });
}

fn render_privacy(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette, ready: bool) {
    let p = &clashlite::i18n::t().probes;
    let (busy, summary) = with_state(|s| (s.privacy_busy, s.privacy_summary.clone()));
    ui.row().gap(12.0).items_center().children(|ui| {
        if let Some(bitmap) = app.assets.bitmap(
            "shield-check",
            include_str!("../../../assets/ui/shield-check.svg"),
            36,
            Some(pal.muted),
        ) {
            ui.image(&bitmap)
                .size(19.0, 19.0)
                .alt(p.privacy_check_label.to_owned());
        }
        ui.text(p.privacy_check_label.to_owned())
            .text_size(tokens::TEXT_BODY)
            .text_color(pal.ink);
        ui.spacer();
        if c::primary_action(ui, p.privacy_start, ready && !busy) {
            let route = match route_port(app) {
                Some(port) => clashlite::ipinfo::Route::Proxy(port),
                None => clashlite::ipinfo::Route::Local,
            };
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let result = clashlite::ipinfo::lookup(route)
                    .map(|info| (info.ip.to_string(), info.city, info.country))
                    .map_err(|e| e.to_string());
                let _ = tx.send(result);
            });
            with_state(|s| {
                s.privacy_busy = true;
                s.privacy_pending = Some(rx);
            });
        }
    });
    if busy {
        ui.text(p.testing.to_owned())
            .text_size(tokens::TEXT_SMALL)
            .text_color(pal.muted);
    } else if let Some(summary) = &summary {
        ui.text(summary.clone())
            .text_size(tokens::TEXT_SMALL)
            .text_color(pal.muted);
    }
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
    let badge: Option<(cpui::Color, &str)> = match &result {
        Some(Ok(m)) if m.code < 400 => Some((pal.mint, "✓")),
        Some(Ok(_)) => Some((pal.warn, "!")),
        Some(Err(_)) => Some((pal.danger, "✕")),
        _ => None,
    };
    let tint = if pal.dark && MONO_HOSTS.contains(&host) {
        Some(pal.ink)
    } else {
        MARKS[index].2
    };
    // NSH keycap edges: neutral cap edge normally, soft red/amber tints
    // for failed/refused outcomes.
    let border = match &result {
        Some(Err(_)) => Color::hex(tokens::Tone::new(0x784846, 0xedc6c3).pick(pal.dark)),
        Some(Ok(m)) if m.code >= 400 => {
            Color::hex(tokens::Tone::new(0x745939, 0xedd5b0).pick(pal.dark))
        }
        _ => Color::hex(tokens::Tone::new(0x383e47, 0xdee2e8).pick(pal.dark)),
    };
    let enabled = ready && !busy;
    // NSH site tile: hover lifts the border to `cap_edge_hover`
    // (tone(0x739ac6, 0x7d9fc8)); the translate_y(-1) press is dropped
    // with the rest of CPUI motion.
    let container = ui.container(
        Style::column()
            .w(Sizing::FILL)
            .p(16.0)
            .gap(12.0)
            .rounded(tokens::CARD_RADIUS)
            .bg(if pal.dark {
                pal.surface_alt
            } else {
                pal.surface
            })
            .border(1.0, border),
    );
    let container = if enabled {
        container.hover(|s| {
            s.border(
                1.0,
                Color::hex(tokens::Tone::new(0x739ac6, 0x7d9fc8).pick(pal.dark)),
            )
        })
    } else {
        container
    };
    container.children(|ui| {
        ui.container(
            Style::column()
                .w(Sizing::FILL)
                .h(85.0)
                .gap(4.0)
                .items_center()
                .justify_center(),
        )
        .children(|ui| {
            ui.container(Style::row().w(34.0).h(34.0).items_center().justify_center())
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
                    if let Some((color, glyph)) = badge {
                        ui.container(
                            Style::row()
                                .absolute()
                                .right(-5.0)
                                .bottom(-3.0)
                                .w(16.0)
                                .h(16.0)
                                .rounded(8.0)
                                .bg(color)
                                .border(2.0, pal.surface)
                                .items_center()
                                .justify_center(),
                        )
                        .children(|ui| {
                            ui.text(glyph.to_owned())
                                .text_size(9.0)
                                .text_color(pal.on_primary)
                                .font_bold();
                        });
                    }
                });
            c::row_label(ui, pal, name);
            ui.text(status_label)
                .text_size(tokens::TEXT_SMALL)
                .font_medium()
                .tabular_nums(true)
                .text_color(status_color);
        });
        let clicked =
            c::overlay_response(ui, name, enabled, Some(p.tile_tip(host).to_owned())).clicked();
        if clicked {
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

    ui.column().w(Sizing::FILL).gap(12.0).children(|ui| {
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
                        .tabular_nums(true)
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
    ui.column().w(Sizing::FILL).gap(12.0).children(|ui| {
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
        // Diagnosis run button lives inside the collapsed tool row.
        h.resize(1200, 1100);
        h.click(Role::Button, p.diagnose_row_title);
        assert!(
            h.find(Role::Button, clashlite::i18n::t().diagnose.run)
                .is_some()
        );
    }
}
