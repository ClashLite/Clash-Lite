//! Live connections: traffic summary, search + route filters, virtual list
//! with 600/1010 breakpoints, per-row disconnect, detail dialog.
//! Static counterpart of `src/ui/pages/links.rs` + `detail.rs`.

use crate::ui_cpui::CpuiApp;
use crate::ui_cpui::components as c;
use crate::ui_cpui::theme::{Palette, weight_medium, weight_semibold};
use crate::ui_cpui::toast::ToastLevel;
use crate::ui_shared::tokens;
use clashlite::connections::Flow;
use clashlite::service::{Message, Phase};
use cpui::{
    Color, ColorStop, FillRule, GradientShape, LineCap, LineJoin, Path, Place, Rect, Sizing,
    StrokeStyle, Style, Ui,
};
use std::cell::RefCell;
use std::sync::Arc;

struct LinksViewCache {
    snapshot: std::sync::Weak<Vec<Arc<Flow>>>,
    query: String,
    route: String,
    sort: usize,
    desc: bool,
    rows: Arc<Vec<Arc<Flow>>>,
}

#[derive(Default)]
struct LinksState {
    close_all_confirm: bool,
    frozen: Option<Arc<Vec<Arc<Flow>>>>,
    view_cache: Option<LinksViewCache>,
    sort: usize, // 0 default, 1 down, 2 up, 3 down-rate, 4 up-rate
    desc: bool,
    detail_for: Option<String>,
    chain_expanded: bool,
    copied_key: Option<String>,
    app_icons: std::collections::HashMap<String, Option<cpui::Bitmap>>,
    pending_icons: std::collections::HashSet<String>,
    icon_rx: Option<std::sync::mpsc::Receiver<(String, Option<(u32, u32, Vec<u8>)>)>>,
    icon_tx: Option<std::sync::mpsc::Sender<(String, Option<(u32, u32, Vec<u8>)>)>>,
}

fn poll_app_icons() {
    with_state(|s| {
        if let Some(rx) = &s.icon_rx {
            while let Ok((key, rgba)) = rx.try_recv() {
                s.pending_icons.remove(&key);
                let bmp = rgba.and_then(|(w, h, bytes)| cpui::Bitmap::from_rgba(w, h, bytes));
                if s.app_icons.len() >= 96 {
                    s.app_icons.clear();
                }
                s.app_icons.insert(key, bmp);
            }
        }
    });
}

fn get_app_icon(path: &str, waker: Option<cpui::Waker>) -> Option<cpui::Bitmap> {
    let bundle = crate::ui_shared::app_icons::outermost_app_bundle(path)?.to_owned();
    with_state(|s| {
        if let Some(cached) = s.app_icons.get(&bundle) {
            return cached.clone();
        }
        if !s.pending_icons.insert(bundle.clone()) {
            return None;
        }
        if s.icon_tx.is_none() {
            let (tx, rx) = std::sync::mpsc::channel();
            s.icon_tx = Some(tx);
            s.icon_rx = Some(rx);
        }
        let tx = s.icon_tx.clone()?;
        std::thread::spawn(move || {
            let rgba = crate::ui_shared::app_icons::load_app_icon_rgba(&bundle, 48);
            let _ = tx.send((bundle, rgba));
            if let Some(w) = waker {
                w.wake();
            }
        });
        None
    })
}

thread_local! {
    static STATE: RefCell<LinksState> = RefCell::new(LinksState::default());
}

fn with_state<R>(f: impl FnOnce(&mut LinksState) -> R) -> R {
    STATE.with(|s| f(&mut s.borrow_mut()))
}

pub fn bytes(n: u64) -> String {
    match n {
        0..=1023 => format!("{n} B"),
        1024..=1048575 => format!("{:.1} KiB", n as f64 / 1024.),
        1048576..=1073741823 => format!("{:.1} MiB", n as f64 / 1048576.),
        _ => format!("{:.2} GiB", n as f64 / 1073741824.),
    }
}

fn rate(n: Option<u64>) -> String {
    match n {
        None | Some(0) => "—".into(),
        Some(v) if v < 1024 => format!("{v} B/s"),
        Some(v) => clashlite::bandwidth::speed(v),
    }
}

fn exit_node(chain: &str) -> &str {
    chain
        .rsplit(" → ")
        .next()
        .map_or(chain, str::trim)
        .trim_matches(|c| c == ' ' || c == '\t')
}

fn is_direct(chain: &str) -> bool {
    exit_node(chain).eq_ignore_ascii_case("DIRECT")
}

fn matches_flow(flow: &Flow, q: &str) -> bool {
    [
        flow.process.as_str(),
        flow.host.as_str(),
        flow.ip.as_str(),
        flow.chain.as_str(),
        flow.rule.as_str(),
    ]
    .iter()
    .any(|v| clashlite_common::contains_lowered(v, q))
}

fn matches_route(flow: &Flow, route: &str) -> bool {
    match route {
        "proxy" => !is_direct(&flow.chain),
        "direct" => is_direct(&flow.chain),
        _ => true,
    }
}

fn metric(flow: &Flow, index: usize) -> u64 {
    match index {
        1 => flow.down,
        2 => flow.up,
        3 => flow.download_rate.unwrap_or_default(),
        4 => flow.upload_rate.unwrap_or_default(),
        _ => 0,
    }
}

fn display_host(host: &str) -> &str {
    // Strip a trailing default :80/:443 outside brackets, like NSH.
    if let Some(rest) = host.strip_prefix('[') {
        if let Some(end) = rest.find(']') {
            let suffix = &rest[end + 1..];
            if let Some(port) = suffix.strip_prefix(':')
                && port.bytes().all(|b| b.is_ascii_digit())
                && (port == "80" || port == "443")
            {
                return &host[..host.len() - suffix.len()];
            }
        }
        return host;
    }
    if host.matches(':').count() == 1
        && let Some((name, port)) = host.split_once(':')
        && !name.is_empty()
        && port.bytes().all(|b| b.is_ascii_digit())
        && (port == "80" || port == "443")
    {
        return name;
    }
    host
}

fn middle_ellipsis(path: &str, max_chars: usize) -> String {
    if path.chars().count() <= max_chars || max_chars < 8 {
        return path.to_owned();
    }
    let sep = if path.contains('\\') && !path.contains('/') {
        '\\'
    } else {
        '/'
    };
    let parts: Vec<&str> = path.split(sep).collect();
    if parts.len() >= 4 {
        let sep_str = sep.to_string();
        let lead = if parts[0].is_empty() { 3 } else { 2 }.min(parts.len() - 2);
        let tail = parts.len() - lead;
        let candidate = format!(
            "{}{}{}{}",
            parts[..lead].join(&sep_str),
            sep_str,
            "…",
            parts[parts.len() - tail.min(2)..].join(&sep_str)
        );
        if candidate.chars().count() <= max_chars {
            return candidate;
        }
    }
    let budget = max_chars.saturating_sub(1);
    let head_len = budget / 2;
    let tail_len = budget - head_len;
    let head: String = path.chars().take(head_len).collect();
    let tail: String = path
        .chars()
        .rev()
        .take(tail_len)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    format!("{head}…{tail}")
}

fn split_rate(value: Option<u64>) -> (String, String) {
    match value {
        Some(v) => {
            let text = rate(Some(v));
            match text.split_once(' ') {
                Some((n, u)) => (n.to_owned(), u.to_owned()),
                None => (text, String::new()),
            }
        }
        None => ("—".to_owned(), String::new()),
    }
}

#[allow(clippy::too_many_arguments)]
fn spark_panel(
    ui: &mut Ui<'_>,
    pal: &Palette,
    label: &str,
    value: Option<u64>,
    color: Color,
    values: Vec<u64>,
    chart_w: f32,
    big: f32,
) {
    let (num, unit) = split_rate(value);
    ui.container(Style::row().fill().gap(12.0).items_center())
        .children(|ui| {
            ui.column().gap(2.0).children(|ui| {
                ui.text(label.to_owned())
                    .text_size(tokens::TEXT_SMALL)
                    .text_color(pal.muted);
                ui.row().gap(4.0).items_end().children(|ui| {
                    ui.text(num)
                        .text_size(big)
                        .text_color(pal.ink)
                        .font_semibold()
                        .tabular_nums(true);
                    if !unit.is_empty() {
                        // NSH lifts the unit 2px off the row's bottom edge
                        // so it sits on the big number's baseline.
                        ui.container(Style::row().pb(2.0)).children(|ui| {
                            ui.text(unit)
                                .text_size(tokens::TEXT_SMALL)
                                .text_color(pal.muted)
                                .font_medium();
                        });
                    }
                });
            });
            ui.spacer();
            ui.canvas(chart_w, 44.0).paint(move |p| {
                let (w, h) = p.size();
                if w <= 0.0 || h <= 0.0 {
                    return;
                }
                // NSH `sparkline_drawing`: one polyline on a baseline 4px
                // above the bottom (33px amplitude in the 44px canvas),
                // filled to the bottom edge with a downward-fading
                // gradient. Empty/single input draws the flat baseline.
                let base = h - 4.0;
                let amp = (h - 11.0).max(0.0);
                let peak = values.iter().copied().max().unwrap_or(0).max(1) as f32;
                let points: Vec<(f32, f32)> = if values.len() < 2 {
                    vec![(0.0, base), (w, base)]
                } else {
                    values
                        .iter()
                        .enumerate()
                        .map(|(i, v)| {
                            (
                                w * i as f32 / (values.len() - 1) as f32,
                                base - *v as f32 / peak * amp,
                            )
                        })
                        .collect()
                };
                let mut stroke = Path::new();
                let mut area = Path::new();
                for (idx, &(x, y)) in points.iter().enumerate() {
                    if idx == 0 {
                        stroke.move_to(x, y);
                        area.move_to(x, y);
                    } else {
                        stroke.line_to(x, y);
                        area.line_to(x, y);
                    }
                }
                area.line_to(w, h).line_to(0.0, h).close();
                let fade = [
                    ColorStop::new(color.alpha(0.28), 0.0),
                    ColorStop::new(color.alpha(0.0), 1.0),
                ];
                p.fill_path_gradient(
                    &area,
                    FillRule::NonZero,
                    GradientShape::Linear(180.0),
                    &fade,
                    Rect::new(0.0, 0.0, w, h),
                );
                p.stroke_path(
                    &stroke,
                    StrokeStyle::new(1.6)
                        .cap(LineCap::Round)
                        .join(LineJoin::Round),
                    color,
                );
            });
        });
}

fn traffic_panels(ui: &mut Ui<'_>, app: &CpuiApp, pal: &Palette, extreme: bool) {
    let l = &clashlite::i18n::t().links;
    let running = app.status.phase == Phase::Running;
    let chart_w = if extreme { 76.0 } else { 128.0 };
    let big = if extreme { 20.0 } else { 24.0 };
    let samples: Vec<(u64, u64)> = if running {
        app.status
            .samples
            .iter()
            .rev()
            .take(45)
            .copied()
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect()
    } else {
        Vec::new()
    };
    let down_values: Vec<u64> = samples.iter().map(|s| s.0).collect();
    let up_values: Vec<u64> = samples.iter().map(|s| s.1).collect();
    let rate = app.status.rate;
    ui.row()
        .w(Sizing::FILL)
        .gap(if extreme { 12.0 } else { 24.0 })
        .items_center()
        .children(|ui| {
            spark_panel(
                ui,
                pal,
                l.down_speed,
                rate.map(|r| r.down),
                pal.primary_fill,
                down_values,
                chart_w,
                big,
            );
            ui.container(Style::column().w(1.0).h(48.0).bg(pal.edge))
                .children(|_| {});
            spark_panel(
                ui,
                pal,
                l.up_speed,
                rate.map(|r| r.up),
                pal.mint,
                up_values,
                chart_w,
                big,
            );
        });
}

fn next_sort((order, desc): (usize, bool), key: usize) -> (usize, bool) {
    if order != key {
        (key, true)
    } else if desc {
        (key, false)
    } else {
        (0, true)
    }
}

#[allow(clippy::too_many_arguments)]
fn sort_header(
    ui: &mut Ui<'_>,
    pal: &Palette,
    assets: &mut c::IconCache,
    label: &str,
    key: usize,
    sort: usize,
    desc: bool,
    width: f32,
) -> bool {
    let active = sort == key;
    // NSH header sort arrow: chevron-down when descending, arrow-up when
    // ascending (12px SVGs in accent), absent on inactive columns.
    let arrow = if active {
        if desc {
            assets.bitmap(
                "chevron-down",
                include_str!("../../../assets/ui/chevron-down.svg"),
                24,
                Some(pal.accent),
            )
        } else {
            assets.bitmap(
                "arrow-up",
                include_str!("../../../assets/ui/arrow-up.svg"),
                24,
                Some(pal.accent),
            )
        }
    } else {
        None
    };
    let mut clicked = false;
    c::hover_fill_look(
        ui.container(
            Style::row()
                .w(width)
                .h(20.0)
                .items_center()
                .justify_end()
                .gap(4.0)
                .rounded(tokens::CHIP_RADIUS),
        ),
        pal,
    )
    .children(|ui| {
        ui.text(label.to_owned())
            .text_size(tokens::TEXT_CAPTION)
            .text_color(if active { pal.accent } else { pal.muted });
        if let Some(bitmap) = &arrow {
            ui.image(bitmap).size(12.0, 12.0).alt(label.to_owned());
        }
        clicked = c::overlay_click(ui, label, true);
    });
    clicked
}

pub fn render(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette) {
    let strings = clashlite::i18n::t();
    let l = &strings.links;
    let running = app.status.phase == Phase::Running;
    let (win_w, win_h) = ui.window_size();
    // NSH tiers key off the content-pane width (window minus sidebar), so
    // at 1100/860 the header is the compact 目标|出口/规则|排序下拉 form.
    let sidebar_w = if app.sidebar_collapsed || win_w < tokens::NARROW_WINDOW {
        tokens::SIDEBAR_COLLAPSED_WIDTH
    } else {
        tokens::SIDEBAR_WIDTH
    };
    let content_w = win_w - sidebar_w;
    let wide = content_w >= 1010.0;
    let extreme = content_w < 600.0;
    // NSH column widths, shared verbatim by the header row and the body
    // rows so every column (and the trailing action) lines up exactly:
    // metric cells are 88px, the narrow speed/sort cell is 98px, and the
    // trailing cell is a fixed slot holding the row's close button.
    let metric_width = 88.0;
    let speed_width = if wide || extreme { metric_width } else { 98.0 };
    let trailing_width = 32.0;

    // Snapshot (frozen while paused). Read session::flows() once per frame.
    let (live_flows, flow_error) = clashlite::session::flows();
    let snapshot: Arc<Vec<Arc<Flow>>> = if app.drafts.flows_paused {
        with_state(|s| s.frozen.clone()).unwrap_or_else(|| Arc::clone(&live_flows))
    } else {
        live_flows
    };
    let total = snapshot.len();
    let q = app.drafts.links_search.trim().to_lowercase();
    let route = app.drafts.links_protocol.clone();
    let (sort, desc) = with_state(|s| (s.sort, s.desc));
    let flows: Arc<Vec<Arc<Flow>>> = with_state(|s| {
        if let Some(cache) = &s.view_cache
            && cache.snapshot.strong_count() > 0
            && std::ptr::eq(cache.snapshot.as_ptr(), Arc::as_ptr(&snapshot))
            && cache.query == q
            && cache.route == route
            && cache.sort == sort
            && cache.desc == desc
        {
            return Arc::clone(&cache.rows);
        }
        let rows = if q.is_empty() && route.is_empty() && sort == 0 {
            Arc::clone(&snapshot)
        } else {
            let mut filtered: Vec<Arc<Flow>> = snapshot
                .iter()
                .filter(|f| {
                    matches_route(f, &route) && (q.is_empty() || matches_flow(f, &q))
                })
                .cloned()
                .collect();
            if sort != 0 {
                filtered.sort_by_key(|f| metric(f, sort));
                if desc {
                    filtered.reverse();
                }
            }
            Arc::new(filtered)
        };
        s.view_cache = Some(LinksViewCache {
            snapshot: Arc::downgrade(&snapshot),
            query: q.clone(),
            route: route.clone(),
            sort,
            desc,
            rows: Arc::clone(&rows),
        });
        rows
    });
    let shown = flows.len();

    // Header: page title + count subtitle (left), pause / close-all (right).
    ui.row()
        .w(Sizing::FILL)
        .h(c::PAGE_HEADER_H)
        .gap(8.0)
        .items_center()
        .children(|ui| {
            c::page_title(ui, pal, strings.pages.links);
            let label = if !route.is_empty() || !q.is_empty() {
                l.count_filtered(shown, total)
            } else {
                l.count(total)
            };
            ui.text(label)
                .text_size(tokens::TEXT_SMALL)
                .text_color(pal.muted)
                .tabular_nums(true);
            ui.spacer();
            let paused = app.drafts.flows_paused;
            if c::action(ui, if paused { l.resume } else { l.pause }, running) {
                app.drafts.flows_paused = !paused;
                if app.drafts.flows_paused {
                    let cur = clashlite::session::flows().0;
                    with_state(|s| s.frozen = Some(cur));
                } else {
                    with_state(|s| s.frozen = None);
                }
            }
            if c::action(ui, l.close_all, running) {
                with_state(|s| s.close_all_confirm = true);
            }
        });

    // Traffic panels: live down/up rates with sparklines (NSH layout).
    traffic_panels(ui, app, pal, extreme);

    // Tools: search (fills) + route segmented filter.
    ui.row()
        .w(Sizing::FILL)
        .gap(8.0)
        .items_center()
        .children(|ui| {
            ui.container(Style::row().fill()).children(|ui| {
                c::search_field(ui, pal, &mut app.drafts.links_search, l.search);
            });
            let mut route_idx = match route.as_str() {
                "proxy" => 1,
                "direct" => 2,
                _ => 0,
            };
            if c::segmented_bar(
                ui,
                pal,
                l.filter_all,
                &mut route_idx,
                &[l.filter_all, l.filter_proxy, l.filter_direct],
            ) {
                app.drafts.links_protocol = ["", "proxy", "direct"][route_idx.min(2)].to_owned();
            }
        });

    // Table card: sortable header + body (empty state or virtual list).
    // The body fills the remaining viewport height: window height minus
    // the 40px title bar, 16px top/bottom content padding, the 32px
    // header row, 44px traffic panels, 32px tools row, three 12px page
    // gaps, and the 36px table header. (The shell scrolls as one column,
    // so a plain fill height would collapse; sizing from the window is
    // the groups/rules list pattern.)
    let table_body_h = (win_h - 252.0).clamp(160.0, 1400.0);
    ui.container(
        Style::column()
            .w(Sizing::FILL)
            .rounded(tokens::CARD_RADIUS)
            .border(1.0, pal.edge)
            .bg(pal.surface),
    )
    .children(|ui| {
        ui.container(
            Style::row()
                .w(Sizing::FILL)
                .h(36.0)
                .px(12.0)
                .gap(8.0)
                .items_center()
                .bg(pal.surface_alt)
                .rounded_t(tokens::CARD_RADIUS),
        )
        .children(|ui| {
            ui.container(Style::row().fill()).children(|ui| {
                ui.text(l.target_process.to_owned())
                    .text_size(tokens::TEXT_CAPTION)
                    .text_color(pal.muted);
            });
            if !extreme {
                let label = if wide { l.exit } else { l.exit_rule };
                ui.container(Style::row().fill()).children(|ui| {
                    ui.text(label.to_owned())
                        .text_size(tokens::TEXT_CAPTION)
                        .text_color(pal.muted);
                });
            }
            if wide {
                ui.container(Style::row().fill()).children(|ui| {
                    ui.text(l.rule.to_owned())
                        .text_size(tokens::TEXT_CAPTION)
                        .text_color(pal.muted);
                });
                for (key, label) in [
                    (1usize, l.download),
                    (2, l.upload),
                    (3, l.down_speed),
                    (4, l.up_speed),
                ] {
                    if sort_header(
                        ui,
                        pal,
                        &mut app.assets,
                        label,
                        key,
                        sort,
                        desc,
                        metric_width,
                    ) {
                        with_state(|s| {
                            let next = next_sort((s.sort, s.desc), key);
                            s.sort = next.0;
                            s.desc = next.1;
                        });
                    }
                }
            } else if !extreme {
                // Sort dropdown (NSH `sort_mode` slot): current mode label
                // + chevron-down, opening the crisp secondary menu with
                // the three sort modes as checked items.
                let mode_label = match (sort, desc) {
                    (3, true) => l.sort_down_first,
                    (4, true) => l.sort_up_first,
                    _ => l.sort_default,
                };
                let chev_icon = app.assets.bitmap(
                    "chevron-down",
                    include_str!("../../../assets/ui/chevron-down.svg"),
                    24,
                    Some(pal.muted),
                );
                let mut sort_resp = None;
                c::hover_fill_look(
                    ui.container(
                        Style::row()
                            .w(speed_width)
                            .h(20.0)
                            .items_center()
                            .justify_center()
                            .gap(4.0)
                            .rounded(tokens::CHIP_RADIUS),
                    ),
                    pal,
                )
                .children(|ui| {
                    ui.text(mode_label.to_owned())
                        .text_size(tokens::TEXT_CAPTION)
                        .text_color(pal.muted);
                    match &chev_icon {
                        Some(bitmap) => {
                            ui.image(bitmap).size(12.0, 12.0).alt(mode_label.to_owned());
                        }
                        None => {
                            ui.text("⌄".to_owned())
                                .text_size(11.0)
                                .text_color(pal.muted);
                        }
                    }
                    sort_resp = Some(c::overlay_response(ui, mode_label, true, None));
                });
                if let Some(resp) = &sort_resp {
                    ui.dropdown_menu(resp)
                        .align(cpui::Align::End)
                        .children(|ui| {
                            for (value, label) in [
                                ((0usize, true), l.sort_default),
                                ((3, true), l.sort_down_first),
                                ((4, true), l.sort_up_first),
                            ] {
                                let checked = (sort, desc) == value || (value.0 == 0 && sort == 0);
                                let text = if checked {
                                    format!("✓ {label}")
                                } else {
                                    (*label).to_owned()
                                };
                                if ui.menu_item(text).clicked() {
                                    with_state(|s| {
                                        s.sort = value.0;
                                        s.desc = value.1;
                                    });
                                }
                            }
                        });
                }
            }
            ui.container(Style::row().w(trailing_width))
                .children(|_| {});
        });

        if !running || flows.is_empty() {
            let reason = if !running {
                l.not_running.to_owned()
            } else if let Some(e) = &flow_error {
                e.clone()
            } else if total > 0 {
                l.no_match.to_owned()
            } else {
                l.none.to_owned()
            };
            ui.container(
                Style::column()
                    .w(Sizing::FILL)
                    .h(table_body_h)
                    .items_center()
                    .justify_center()
                    .gap(12.0),
            )
            .children(|ui| {
                if let Some(bitmap) = app.assets.bitmap(
                    "link",
                    include_str!("../../../assets/ui/link.svg"),
                    40,
                    Some(pal.muted),
                ) {
                    ui.image(&bitmap).size(20.0, 20.0).alt(reason.clone());
                }
                ui.text(reason)
                    .text_size(tokens::TEXT_BODY)
                    .text_color(pal.muted);
            });
        } else {
            if cfg!(target_os = "macos") {
                poll_app_icons();
            }
            let row_flows = Arc::clone(&flows);
            let selected_id = app.drafts.selected_flow.clone();
            ui.list(flows.len())
                .row_height(if extreme { 52.0 } else { 56.0 })
                .h(table_body_h)
                .show(|ui: &mut Ui<'_>, row: usize| {
                    let Some(flow) = row_flows.get(row) else {
                        return;
                    };
                    let flow = Arc::clone(flow);
                    let direct = is_direct(&flow.chain);
                    let exit = exit_node(&flow.chain).to_owned();
                    let exit_label = if direct {
                        l.direct.to_owned()
                    } else if exit.is_empty() {
                        "—".into()
                    } else {
                        exit
                    };
                    let host = display_host(&flow.host).to_owned();
                    let proc = if flow.process.is_empty() {
                        "—".into()
                    } else {
                        flow.process.clone()
                    };
                    let second = if extreme {
                        format!("{proc} · {exit_label}")
                    } else {
                        [proc.clone(), flow.network.clone()]
                            .into_iter()
                            .filter(|s| !s.is_empty())
                            .collect::<Vec<_>>()
                            .join(" · ")
                    };
                    let is_sel = selected_id.as_deref() == Some(flow.id.as_str());
                    let bg: Color = if is_sel {
                        pal.selected_fill
                    } else {
                        pal.surface
                    };
                    // NSH connection row: hover_fill on hover; a selected
                    // row keeps its selected fill.
                    let container = ui.container(
                        Style::row()
                            .w(Sizing::FILL)
                            .h(if extreme { 52.0 } else { 56.0 })
                            .px(12.0)
                            .gap(8.0)
                            .items_center()
                            .bg(bg)
                            .rounded(tokens::CONTROL_RADIUS),
                    );
                    let container = if is_sel {
                        c::hover_look(container, pal.selected_fill, Some(tokens::PRESSED_OPACITY))
                    } else {
                        c::hover_fill_look(container, pal)
                    };
                    container.children(|ui| {
                        ui.container(Style::row().fill().min_w(0.0).gap(10.0).items_center())
                            .children(|ui| {
                                let native_bmp = if cfg!(target_os = "macos")
                                    && !flow.path.is_empty()
                                {
                                    get_app_icon(&flow.path, app.waker.clone())
                                } else {
                                    None
                                };
                                if let Some(bmp) = native_bmp {
                                    ui.image(&bmp)
                                        .size(26.0, 26.0)
                                        .alt(host.clone());
                                } else {
                                    // Monogram badge fallback when no `.app` bundle icon is available.
                                    let badge_src = if !flow.process.is_empty() {
                                        flow.process.as_str()
                                    } else {
                                        host.as_str()
                                    };
                                    let glyph: String = badge_src
                                        .chars()
                                        .find(|ch| ch.is_alphanumeric())
                                        .map(|ch| ch.to_ascii_uppercase().to_string())
                                        .unwrap_or_else(|| "·".to_owned());
                                    ui.container(
                                        Style::row()
                                            .w(26.0)
                                            .h(26.0)
                                            .rounded(tokens::CHIP_RADIUS)
                                            .bg(pal.surface_alt)
                                            .border(1.0, pal.edge)
                                            .items_center()
                                            .justify_center(),
                                    )
                                    .children(|ui| {
                                        ui.text(glyph)
                                            .text_size(tokens::TEXT_CAPTION)
                                            .font_semibold()
                                            .text_color(pal.muted);
                                    });
                                }
                                ui.column().fill().min_w(0.0).gap(1.0).children(|ui| {
                                    ui.text(host.clone())
                                        .text_size(tokens::TEXT_BODY)
                                        .text_color(pal.ink)
                                        .font_medium()
                                        .truncate();
                                    ui.text(second)
                                        .text_size(tokens::TEXT_CAPTION)
                                        .text_color(pal.muted)
                                        .truncate();
                                });
                            });
                        if !extreme {
                            ui.container(Style::row().fill()).children(|ui| {
                                ui.column().gap(1.0).children(|ui| {
                                    ui.text(exit_label.clone())
                                        .text_size(tokens::TEXT_SMALL)
                                        .text_color(pal.ink);
                                    if !wide {
                                        ui.text(flow.rule.clone())
                                            .text_size(tokens::TEXT_CAPTION)
                                            .text_color(pal.muted);
                                    }
                                });
                            });
                        }
                        if wide {
                            ui.container(Style::row().fill()).children(|ui| {
                                ui.text(flow.rule.clone())
                                    .text_size(tokens::TEXT_SMALL)
                                    .text_color(pal.muted);
                            });
                            for (text, color) in [
                                (bytes(flow.down), pal.ink),
                                (bytes(flow.up), pal.ink),
                                (
                                    rate(flow.download_rate),
                                    if flow.download_rate.unwrap_or(0) > 0 {
                                        pal.upload_tint
                                    } else {
                                        pal.muted
                                    },
                                ),
                                (
                                    rate(flow.upload_rate),
                                    if flow.upload_rate.unwrap_or(0) > 0 {
                                        pal.mint
                                    } else {
                                        pal.muted
                                    },
                                ),
                            ] {
                                ui.container(
                                    Style::row().w(metric_width).items_center().justify_end(),
                                )
                                .children(|ui| {
                                    ui.text(text)
                                        .text_size(tokens::TEXT_SMALL)
                                        .tabular_nums(true)
                                        .text_color(color);
                                });
                            }
                        } else if !extreme {
                            // Same fixed cell as the header's sort slot,
                            // content right-aligned like NSH's speed cell.
                            ui.container(Style::row().w(speed_width).items_center().justify_end())
                                .children(|ui| {
                                    ui.text(format!(
                                        "↓ {}  ↑ {}",
                                        rate(flow.download_rate),
                                        rate(flow.upload_rate)
                                    ))
                                    .text_size(tokens::TEXT_SMALL)
                                    .tabular_nums(true)
                                    .text_color(pal.muted);
                                });
                        }
                        if c::overlay_click(ui, l.open_detail, true) {
                            app.drafts.selected_flow = Some(flow.id.clone());
                        }
                        ui.container(
                            Style::row()
                                .w(trailing_width)
                                .items_center()
                                .justify_center(),
                        )
                        .children(|ui| {
                            if c::icon_button(ui, pal, "✕", l.close, running, false) {
                                clashlite::session::send(Message::CloseConnections(Some(
                                    flow.id.clone(),
                                )));
                            }
                        });
                    });
                });
        }
    });

    // Close-all confirmation.
    if with_state(|s| s.close_all_confirm) {
        c::modal_shell(
            ui,
            pal,
            l.close_all,
            |ui| {
                ui.text(l.close_all.to_owned())
                    .text_size(tokens::TEXT_SMALL)
                    .text_color(pal.muted);
            },
            |ui| {
                c::dialog_footer(ui, pal, |ui| {
                    if c::action(ui, strings.common.cancel, true) {
                        with_state(|s| s.close_all_confirm = false);
                    }
                    if c::danger_action(ui, l.confirm_close_all, running) {
                        with_state(|s| s.close_all_confirm = false);
                        clashlite::session::send(Message::CloseConnections(None));
                    }
                });
            },
        );
    }

    // Detail dialog for the selected flow.
    if let Some(id) = &app.drafts.selected_flow
        && let Some(flow) = clashlite::session::flows()
            .0
            .iter()
            .find(|f| &f.id == id)
            .cloned()
    {
        render_detail(ui, app, pal, &flow, running);
    }
}

const ICON_COPY: &str = include_str!("../../../assets/ui/copy.svg");
const ICON_CLOSE: &str = include_str!("../../../assets/ui/window-close.svg");
const ICON_LAPTOP: &str = include_str!("../../../assets/ui/laptop.svg");
const ICON_LAYERS: &str = include_str!("../../../assets/ui/layers.svg");
const ICON_ARROW_RIGHT: &str = include_str!("../../../assets/ui/arrow-right.svg");
const ICON_EARTH: &str = include_str!("../../../assets/ui/earth.svg");
const ICON_ARROW_DOWN_LINE: &str = include_str!("../../../assets/ui/arrow-down-line.svg");
const ICON_ARROW_UP_LINE: &str = include_str!("../../../assets/ui/arrow-up-line.svg");
const ICON_CLOCK: &str = include_str!("../../../assets/ui/clock.svg");
const ICON_UNLINK: &str = include_str!("../../../assets/ui/unlink.svg");
const ICON_CHEVRON_DOWN: &str = include_str!("../../../assets/ui/chevron-down.svg");

/// NSH detail geometry (`src/ui/pages/links/detail.rs`).
const MODAL_MAX_W: f32 = 600.;
const MODAL_RADIUS: f32 = 16.;
const MODAL_PAD: f32 = 22.;
const MODAL_GAP: f32 = 18.;
const LABEL_COL_W: f32 = 76.;
const COPY_BTN_W: f32 = 28.;
const ICON_BOX: f32 = 46.;
const NODE_CIRCLE_H: f32 = 42.;
const NODE_CIRCLE_V: f32 = 30.;

fn detail_icon(
    ui: &mut Ui<'_>,
    app: &mut CpuiApp,
    key: &str,
    svg: &str,
    size: f32,
    color: Color,
    alt: &str,
) {
    let raster = ((size * 2.0) as u32).max(1);
    match app.assets.bitmap(key, svg, raster, Some(color)) {
        Some(b) => {
            ui.image(&b).size(size, size).alt(alt.to_owned());
        }
        None => {
            ui.text(alt.to_owned()).text_size(size).text_color(color);
        }
    }
}

fn split_bytes(n: u64) -> (String, String) {
    match bytes(n).split_once(' ') {
        Some((num, unit)) => (num.to_owned(), unit.to_owned()),
        None => (bytes(n), String::new()),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum ChainNode {
    Local,
    Group(String),
    Exit {
        name: String,
        region: Option<String>,
    },
    Direct,
    Reject(String),
    Collapsed {
        count: usize,
        hidden: Vec<String>,
    },
}

fn parse_chain_hops(chain: &str) -> Vec<ChainNode> {
    let trimmed = chain.trim();
    if trimmed.is_empty() {
        return vec![ChainNode::Local];
    }
    if is_direct(trimmed) {
        return vec![ChainNode::Local, ChainNode::Direct];
    }
    let hops: Vec<&str> = trimmed
        .split(" → ")
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if hops.is_empty() {
        return vec![ChainNode::Local];
    }
    let mut nodes = Vec::with_capacity(hops.len() + 1);
    nodes.push(ChainNode::Local);
    let last_idx = hops.len() - 1;
    for (idx, hop) in hops.into_iter().enumerate() {
        if idx == last_idx {
            if hop.eq_ignore_ascii_case("DIRECT") {
                nodes.push(ChainNode::Direct);
            } else if hop.eq_ignore_ascii_case("REJECT") {
                nodes.push(ChainNode::Reject(hop.to_owned()));
            } else {
                nodes.push(ChainNode::Exit {
                    name: hop.to_owned(),
                    region: clashlite::regions::region(hop),
                });
            }
        } else {
            nodes.push(ChainNode::Group(hop.to_owned()));
        }
    }
    nodes
}

fn collapse_chain_nodes(nodes: &[ChainNode], expanded: bool) -> Vec<ChainNode> {
    if expanded || nodes.len() <= 4 {
        return nodes.to_vec();
    }
    let hidden: Vec<String> = nodes[2..nodes.len() - 1]
        .iter()
        .map(|n| match n {
            ChainNode::Group(name) | ChainNode::Reject(name) | ChainNode::Exit { name, .. } => {
                name.clone()
            }
            ChainNode::Local => clashlite::i18n::t().links.local_device.to_owned(),
            ChainNode::Direct => clashlite::i18n::t().links.direct.to_owned(),
            ChainNode::Collapsed { .. } => String::new(),
        })
        .filter(|s| !s.is_empty())
        .collect();
    if hidden.is_empty() {
        return nodes.to_vec();
    }
    vec![
        nodes[0].clone(),
        nodes[1].clone(),
        ChainNode::Collapsed {
            count: hidden.len(),
            hidden,
        },
        nodes[nodes.len() - 1].clone(),
    ]
}

fn chain_node_label(node: &ChainNode) -> String {
    let l = &clashlite::i18n::t().links;
    match node {
        ChainNode::Local => l.local_device.to_owned(),
        ChainNode::Direct => l.direct.to_owned(),
        ChainNode::Group(name) | ChainNode::Reject(name) | ChainNode::Exit { name, .. } => {
            name.clone()
        }
        ChainNode::Collapsed { .. } => String::new(),
    }
}

/// NSH `copy_icon_button`: 26x26, CONTROL_RADIUS-2 corners, 14px copy
/// glyph (mint while the copied state is held, muted otherwise).
fn copy_icon_button(
    ui: &mut Ui<'_>,
    app: &mut CpuiApp,
    pal: &Palette,
    key: &str,
    raw_value: &str,
    a11y_label: &str,
    copied_key: &Option<String>,
) -> bool {
    let copied = copied_key.as_deref() == Some(key);
    let mut clicked = false;
    let style = Style::row()
        .w(26.0)
        .h(26.0)
        .rounded(tokens::CONTROL_RADIUS - 2.0)
        .items_center()
        .justify_center();
    c::hover_fill_look(ui.container(style), pal).children(|ui| {
        detail_icon(
            ui,
            app,
            "copy",
            ICON_COPY,
            14.0,
            if copied { pal.mint } else { pal.muted },
            a11y_label,
        );
        clicked = c::overlay_click(ui, a11y_label, !raw_value.is_empty());
    });
    clicked
}

/// NSH `detail_row`: 76px muted label, 13px value ("—" muted when empty),
/// 28px copy slot (button only when a raw value exists). Returns true
/// when the copy button was pressed.
#[allow(clippy::too_many_arguments)]
fn detail_row(
    ui: &mut Ui<'_>,
    app: &mut CpuiApp,
    pal: &Palette,
    copied_key: &Option<String>,
    label: &str,
    display_value: &str,
    raw_value: &str,
    copy_key: &str,
    copy_label: &str,
) -> bool {
    let has_value = !raw_value.is_empty();
    let shown = if display_value.is_empty() {
        "—"
    } else {
        display_value
    };
    let mut copied_now = false;
    ui.row()
        .w(Sizing::FILL)
        .min_h(26.0)
        .gap(12.0)
        .items_center()
        .children(|ui| {
            ui.container(Style::row().w(LABEL_COL_W).items_center())
                .children(|ui| {
                    ui.text(label.to_owned())
                        .text_size(tokens::TEXT_SMALL)
                        .text_color(pal.muted);
                });
            ui.text(shown.to_owned())
                .text_size(13.0)
                .text_color(if has_value { pal.ink } else { pal.muted });
            ui.container(Style::row().w(COPY_BTN_W).items_end().justify_center())
                .children(|ui| {
                    if has_value {
                        copied_now = copy_icon_button(
                            ui, app, pal, copy_key, raw_value, copy_label, copied_key,
                        );
                    }
                });
        });
    copied_now
}

fn chain_circle_colors(pal: &Palette) -> (Color, Color) {
    if pal.dark {
        (Color::hex(0x252830), Color::hex(0x333742))
    } else {
        (Color::hex(0xedeff3), Color::hex(0xe0e3ea))
    }
}

fn chain_node_icon(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette, node: &ChainNode, size: f32) {
    let icon_sz = if size >= 40. { 19. } else { 16. };
    match node {
        ChainNode::Local => {
            detail_icon(ui, app, "laptop", ICON_LAPTOP, icon_sz, pal.accent, "local")
        }
        ChainNode::Group(_) => {
            detail_icon(ui, app, "layers", ICON_LAYERS, icon_sz, pal.accent, "group")
        }
        ChainNode::Direct => detail_icon(
            ui,
            app,
            "arrow-right",
            ICON_ARROW_RIGHT,
            icon_sz,
            pal.mint,
            "direct",
        ),
        ChainNode::Reject(_) => {
            ui.text("✕".to_owned())
                .text_size(icon_sz - 2.0)
                .text_color(pal.danger);
        }
        ChainNode::Exit { region, .. } => match region.as_deref() {
            Some(code) if !code.is_empty() => {
                ui.text(crate::ui_cpui::pages::home::flag_emoji(code))
                    .text_size(if size >= 40. { 17.0 } else { 14.0 });
            }
            _ => detail_icon(ui, app, "earth", ICON_EARTH, icon_sz, pal.accent, "exit"),
        },
        ChainNode::Collapsed { count, .. } => {
            ui.text(clashlite::i18n::t().links.more_hops(*count))
                .text_size(tokens::TEXT_SMALL)
                .font_weight(weight_semibold())
                .text_color(pal.accent);
        }
    }
}

fn chain_circle(
    ui: &mut Ui<'_>,
    app: &mut CpuiApp,
    pal: &Palette,
    node: &ChainNode,
    size: f32,
) -> bool {
    let (bg, edge) = chain_circle_colors(pal);
    let collapsed = matches!(node, ChainNode::Collapsed { .. });
    let mut clicked = false;
    let style = Style::row()
        .w(size)
        .h(size)
        .rounded(tokens::PILL_RADIUS)
        .bg(if collapsed {
            pal.accent.alpha(26.0 / 255.0)
        } else {
            bg
        })
        .border(
            1.0,
            if collapsed {
                pal.accent.alpha(90.0 / 255.0)
            } else {
                edge
            },
        )
        .items_center()
        .justify_center();
    let container = ui.container(style);
    if collapsed {
        let label = clashlite::i18n::t().links.expand_chain;
        container.children(|ui| {
            chain_node_icon(ui, app, pal, node, size);
            clicked = c::overlay_click(ui, label, true);
        });
    } else {
        c::hover_look(
            container,
            if pal.dark {
                Color::hex(0x2f333e)
            } else {
                Color::hex(0xe3e6ec)
            },
            Some(tokens::PRESSED_OPACITY),
        )
        .children(|ui| {
            chain_node_icon(ui, app, pal, node, size);
        });
    }
    clicked
}

fn horizontal_chain_view(
    ui: &mut Ui<'_>,
    app: &mut CpuiApp,
    pal: &Palette,
    nodes: &[ChainNode],
) -> bool {
    let mut expand = false;
    ui.row()
        .w(Sizing::FILL)
        .pt(2.0)
        .pb(4.0)
        .items_start()
        .justify_between()
        .children(|ui| {
            for (idx, node) in nodes.iter().enumerate() {
                let collapsed = matches!(node, ChainNode::Collapsed { .. });
                ui.container(
                    Style::column()
                        .min_w(72.0)
                        .max_w(148.0)
                        .items_center()
                        .gap(8.0),
                )
                .children(|ui| {
                    if chain_circle(ui, app, pal, node, NODE_CIRCLE_H) {
                        expand = true;
                    }
                    ui.text(if collapsed {
                        " ".to_owned()
                    } else {
                        chain_node_label(node)
                    })
                    .text_size(tokens::TEXT_SMALL)
                    .text_color(pal.ink);
                });
                if idx + 1 < nodes.len() {
                    // Connector: hairline + arrow glyph (NSH canvas line).
                    ui.row()
                        .w(Sizing::FILL)
                        .min_w(28.0)
                        .h(NODE_CIRCLE_H)
                        .px(4.0)
                        .gap(2.0)
                        .items_center()
                        .justify_center()
                        .children(|ui| {
                            ui.container(
                                Style::row()
                                    .w(Sizing::FILL)
                                    .h(1.0)
                                    .bg(pal.accent.alpha(0.45)),
                            )
                            .children(|_| {});
                            ui.text("→".to_owned())
                                .text_size(12.0)
                                .text_color(pal.accent.alpha(235.0 / 255.0));
                            ui.container(
                                Style::row()
                                    .w(Sizing::FILL)
                                    .h(1.0)
                                    .bg(pal.accent.alpha(0.45)),
                            )
                            .children(|_| {});
                        });
                }
            }
        });
    expand
}

fn vertical_chain_view(
    ui: &mut Ui<'_>,
    app: &mut CpuiApp,
    pal: &Palette,
    nodes: &[ChainNode],
    allow_collapse: bool,
) -> bool {
    let mut collapse = false;
    ui.column().w(Sizing::FILL).pt(2.0).gap(0.0).children(|ui| {
        for (idx, node) in nodes.iter().enumerate() {
            ui.row()
                .w(Sizing::FILL)
                .gap(12.0)
                .items_center()
                .children(|ui| {
                    chain_circle(ui, app, pal, node, NODE_CIRCLE_V);
                    ui.text(chain_node_label(node))
                        .text_size(13.0)
                        .text_color(pal.ink);
                });
            if idx + 1 < nodes.len() {
                ui.container(
                    Style::column()
                        .w(NODE_CIRCLE_V)
                        .h(16.0)
                        .items_center()
                        .justify_center(),
                )
                .children(|ui| {
                    ui.container(Style::row().w(1.0).h(16.0).bg(pal.accent.alpha(0.45)))
                        .children(|_| {});
                });
            }
        }
        if allow_collapse {
            let style = Style::row()
                .h(26.0)
                .px(8.0)
                .rounded(tokens::CONTROL_RADIUS - 2.0)
                .items_center()
                .justify_center();
            let container = c::hover_fill_look(ui.container(style), pal);
            container.children(|ui| {
                ui.text(clashlite::i18n::t().links.collapse_chain.to_owned())
                    .text_size(tokens::TEXT_CAPTION)
                    .text_color(pal.accent);
                collapse = c::overlay_click(ui, clashlite::i18n::t().links.collapse_chain, true);
            });
        }
    });
    collapse
}

#[allow(clippy::too_many_arguments)]
fn stat_block(
    ui: &mut Ui<'_>,
    app: &mut CpuiApp,
    pal: &Palette,
    icon_key: &str,
    svg: &str,
    icon_color: Color,
    label: &str,
    num: &str,
    unit: &str,
) {
    ui.column().gap(6.0).children(|ui| {
        ui.row().gap(5.0).items_center().children(|ui| {
            detail_icon(ui, app, icon_key, svg, 13.0, icon_color, label);
            ui.text(label.to_owned())
                .text_size(12.0)
                .text_color(pal.muted);
        });
        ui.row().gap(4.0).items_end().children(|ui| {
            ui.text(num.to_owned())
                .text_size(17.5)
                .tabular_nums(true)
                .font_weight(weight_semibold())
                .text_color(pal.ink);
            if !unit.is_empty() {
                ui.text(unit.to_owned())
                    .text_size(12.0)
                    .text_color(pal.muted);
            }
        });
    });
}

fn render_detail(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette, flow: &Flow, _running: bool) {
    let l = &clashlite::i18n::t().links;
    // Per-flow transient state (expanded chain / held copy highlight).
    with_state(|s| {
        if s.detail_for.as_deref() != Some(flow.id.as_str()) {
            s.detail_for = Some(flow.id.clone());
            s.chain_expanded = false;
            s.copied_key = None;
        }
    });
    let expanded = with_state(|s| s.chain_expanded);
    let copied_key = with_state(|s| s.copied_key.clone());
    let (ww, wh) = ui.window_size();
    let panel_w = MODAL_MAX_W.min((ww - 40.0).max(240.0));
    let max_h = wh * 0.92;
    let narrow = panel_w < 490.0;
    let full_nodes = parse_chain_hops(&flow.chain);
    let has_hidden = full_nodes.len() > 4;
    let rule_color = pal.muted.alpha(36.0 / 255.0);
    let mut do_close = false;
    let mut do_disconnect = false;
    let mut rule_resp: Option<cpui::Response> = None;

    ui.overlay(Place::Fill)
        .w(Sizing::FILL)
        .h(Sizing::FILL)
        .bg(Color::hex(0x000000).alpha(0.47))
        .items_center()
        .justify_center()
        .p(20.0)
        .children(|ui| {
            ui.container(
                Style::column()
                    .w(panel_w)
                    .max_h(max_h)
                    .p(MODAL_PAD)
                    .gap(MODAL_GAP)
                    .rounded(MODAL_RADIUS)
                    .bg(pal.surface)
                    .border(1.0, pal.edge),
            )
            .children(|ui| {
                // Header (NSH pinned): 16px SemiBold title + 28px close.
                ui.row()
                    .w(Sizing::FILL)
                    .items_center()
                    .justify_between()
                    .gap(12.0)
                    .children(|ui| {
                        ui.text(l.detail_title.to_owned())
                            .text_size(16.0)
                            .font_weight(weight_semibold())
                            .text_color(pal.ink);
                        let style = Style::row()
                            .w(28.0)
                            .h(28.0)
                            .rounded(tokens::CONTROL_RADIUS)
                            .items_center()
                            .justify_center();
                        let container = c::hover_fill_look(ui.container(style), pal);
                        container.children(|ui| {
                            detail_icon(
                                ui,
                                app,
                                "window-close",
                                ICON_CLOSE,
                                15.0,
                                pal.muted,
                                l.close_detail,
                            );
                            do_close = c::overlay_click(ui, l.close_detail, true);
                        });
                    });
                // Scroll body: identity / stats / chain / rule / details.
                ui.scroll()
                    .w(Sizing::FILL)
                    .max_h((max_h - 150.0).max(160.0))
                    .children(|ui| {
                        ui.column().w(Sizing::FILL).gap(MODAL_GAP).children(|ui| {
                            // 1. Identity: 46px mark, host 16.5 SemiBold +
                            // inline copy, meta "process · inbound · network".
                            let host_meta = [
                                flow.process.as_str(),
                                flow.inbound.as_str(),
                                flow.network.as_str(),
                            ]
                            .into_iter()
                            .filter(|s| !s.is_empty())
                            .collect::<Vec<_>>()
                            .join("  ·  ");
                            ui.row()
                                .w(Sizing::FILL)
                                .gap(14.0)
                                .items_center()
                                .children(|ui| {
                                    ui.container(
                                        Style::row()
                                            .w(ICON_BOX)
                                            .h(ICON_BOX)
                                            .rounded(11.0)
                                            .bg(pal.surface_alt)
                                            .items_center()
                                            .justify_center(),
                                    )
                                    .children(|ui| {
                                        detail_icon(
                                            ui,
                                            app,
                                            "app-window",
                                            include_str!("../../../assets/ui/app-window.svg"),
                                            24.0,
                                            pal.muted,
                                            &flow.process,
                                        );
                                    });
                                    ui.column().gap(4.0).children(|ui| {
                                        ui.row().gap(6.0).items_center().children(|ui| {
                                            ui.text(flow.host.clone())
                                                .text_size(16.5)
                                                .font_weight(weight_semibold())
                                                .text_color(pal.ink);
                                            if !flow.host.is_empty()
                                                && flow.host != "—"
                                                && copy_icon_button(
                                                    ui,
                                                    app,
                                                    pal,
                                                    "host",
                                                    &flow.host,
                                                    l.copy_host,
                                                    &copied_key,
                                                )
                                            {
                                                ui.copy_text(flow.host.clone());
                                                with_state(|s| {
                                                    s.copied_key = Some("host".to_owned())
                                                });
                                                app.notify(ToastLevel::Success, l.copied);
                                            }
                                        });
                                        if !host_meta.is_empty() {
                                            ui.text(host_meta)
                                                .text_size(tokens::TEXT_SMALL)
                                                .text_color(pal.muted);
                                        }
                                    });
                                });
                            // 2. Traffic stats box (surface_alt, r11,
                            // px18 py14): down | up | started.
                            let (down_num, down_unit) = split_bytes(flow.down);
                            let (up_num, up_unit) = split_bytes(flow.up);
                            let started_text = if flow.start.is_empty() {
                                "—".to_owned()
                            } else {
                                flow.start.clone()
                            };
                            let mut stats = |ui: &mut Ui<'_>| {
                                if narrow {
                                    ui.column().w(Sizing::FILL).gap(12.0).children(|ui| {
                                        ui.row().w(Sizing::FILL).gap(16.0).items_center().children(
                                            |ui| {
                                                stat_block(
                                                    ui,
                                                    app,
                                                    pal,
                                                    "arrow-down-line",
                                                    ICON_ARROW_DOWN_LINE,
                                                    pal.accent,
                                                    l.download,
                                                    &down_num,
                                                    &down_unit,
                                                );
                                                ui.container(
                                                    Style::row().w(1.0).h(34.0).bg(rule_color),
                                                )
                                                .children(|_| {});
                                                stat_block(
                                                    ui,
                                                    app,
                                                    pal,
                                                    "arrow-up-line",
                                                    ICON_ARROW_UP_LINE,
                                                    pal.mint,
                                                    l.upload,
                                                    &up_num,
                                                    &up_unit,
                                                );
                                            },
                                        );
                                        ui.container(
                                            Style::row().w(Sizing::FILL).h(1.0).bg(rule_color),
                                        )
                                        .children(|_| {});
                                        ui.column().gap(6.0).children(|ui| {
                                            ui.row().gap(5.0).items_center().children(|ui| {
                                                detail_icon(
                                                    ui, app, "clock", ICON_CLOCK, 13.0, pal.muted,
                                                    l.started,
                                                );
                                                ui.text(l.started.to_owned())
                                                    .text_size(12.0)
                                                    .text_color(pal.muted);
                                            });
                                            ui.text(started_text.clone())
                                                .text_size(15.5)
                                                .tabular_nums(true)
                                                .font_weight(weight_semibold())
                                                .text_color(pal.ink);
                                        });
                                    });
                                } else {
                                    ui.row().w(Sizing::FILL).gap(18.0).items_center().children(
                                        |ui| {
                                            stat_block(
                                                ui,
                                                app,
                                                pal,
                                                "arrow-down-line",
                                                ICON_ARROW_DOWN_LINE,
                                                pal.accent,
                                                l.download,
                                                &down_num,
                                                &down_unit,
                                            );
                                            ui.container(
                                                Style::row().w(1.0).h(36.0).bg(rule_color),
                                            )
                                            .children(|_| {});
                                            stat_block(
                                                ui,
                                                app,
                                                pal,
                                                "arrow-up-line",
                                                ICON_ARROW_UP_LINE,
                                                pal.mint,
                                                l.upload,
                                                &up_num,
                                                &up_unit,
                                            );
                                            ui.container(
                                                Style::row().w(1.0).h(36.0).bg(rule_color),
                                            )
                                            .children(|_| {});
                                            ui.column().gap(6.0).children(|ui| {
                                                ui.row().gap(5.0).items_center().children(|ui| {
                                                    detail_icon(
                                                        ui, app, "clock", ICON_CLOCK, 13.0,
                                                        pal.muted, l.started,
                                                    );
                                                    ui.text(l.started.to_owned())
                                                        .text_size(12.0)
                                                        .text_color(pal.muted);
                                                });
                                                ui.text(started_text.clone())
                                                    .text_size(15.5)
                                                    .tabular_nums(true)
                                                    .font_weight(weight_semibold())
                                                    .text_color(pal.ink);
                                            });
                                        },
                                    );
                                }
                            };
                            ui.container(
                                Style::column()
                                    .w(Sizing::FILL)
                                    .bg(pal.surface_alt)
                                    .rounded(11.0)
                                    .px(18.0)
                                    .py(14.0),
                            )
                            .children(&mut stats);
                            // 3. Proxy chain visualization + matched rule.
                            ui.column().w(Sizing::FILL).gap(12.0).children(|ui| {
                                ui.text(l.chain_title.to_owned())
                                    .text_size(13.5)
                                    .font_weight(weight_semibold())
                                    .text_color(pal.ink);
                                let toggle_chain = if narrow || expanded {
                                    let shown = if expanded && !narrow {
                                        full_nodes.clone()
                                    } else {
                                        collapse_chain_nodes(&full_nodes, true)
                                    };
                                    vertical_chain_view(
                                        ui,
                                        app,
                                        pal,
                                        &shown,
                                        has_hidden && expanded && !narrow,
                                    )
                                } else {
                                    let shown = collapse_chain_nodes(&full_nodes, false);
                                    horizontal_chain_view(ui, app, pal, &shown)
                                };
                                if toggle_chain {
                                    with_state(|s| s.chain_expanded = !s.chain_expanded);
                                }
                                if detail_row(
                                    ui,
                                    app,
                                    pal,
                                    &copied_key,
                                    l.matched_rule,
                                    &flow.rule,
                                    &flow.rule,
                                    "rule",
                                    l.copy_rule,
                                ) {
                                    ui.copy_text(flow.rule.clone());
                                    with_state(|s| s.copied_key = Some("rule".to_owned()));
                                    app.notify(ToastLevel::Success, l.copied);
                                }
                            });
                            ui.container(Style::row().w(Sizing::FILL).h(1.0).bg(rule_color))
                                .children(|_| {});
                            // 4. Connection details: source / target / path.
                            ui.column().w(Sizing::FILL).gap(10.0).children(|ui| {
                                if detail_row(
                                    ui,
                                    app,
                                    pal,
                                    &copied_key,
                                    l.source,
                                    &flow.source,
                                    &flow.source,
                                    "source",
                                    l.copy_source,
                                ) {
                                    ui.copy_text(flow.source.clone());
                                    with_state(|s| s.copied_key = Some("source".to_owned()));
                                    app.notify(ToastLevel::Success, l.copied);
                                }
                                if detail_row(
                                    ui,
                                    app,
                                    pal,
                                    &copied_key,
                                    l.target_address,
                                    &flow.ip,
                                    &flow.ip,
                                    "target",
                                    l.copy_target,
                                ) {
                                    ui.copy_text(flow.ip.clone());
                                    with_state(|s| s.copied_key = Some("target".to_owned()));
                                    app.notify(ToastLevel::Success, l.copied);
                                }
                                let display_path = middle_ellipsis(&flow.path, 52);
                                if detail_row(
                                    ui,
                                    app,
                                    pal,
                                    &copied_key,
                                    l.path,
                                    &display_path,
                                    &flow.path,
                                    "path",
                                    l.copy_path,
                                ) {
                                    ui.copy_text(flow.path.clone());
                                    with_state(|s| s.copied_key = Some("path".to_owned()));
                                    app.notify(ToastLevel::Success, l.copied);
                                }
                            });
                        });
                    });
                // Footer (pinned): disconnect left, new-rule primary right.
                let domain = clashlite::routing::domain(display_host(&flow.host));
                let has_rule_target = domain.is_some() || !flow.process.is_empty();
                let can_disconnect = !flow.id.is_empty();
                let chev_icon =
                    app.assets
                        .bitmap("chevron-down", ICON_CHEVRON_DOWN, 28, Some(pal.on_primary));
                let earth_icon = app.assets.bitmap(
                    "earth",
                    include_str!("../../../assets/ui/earth.svg"),
                    30,
                    Some(pal.muted),
                );
                let app_icon = app.assets.bitmap(
                    "app-window",
                    include_str!("../../../assets/ui/app-window.svg"),
                    30,
                    Some(pal.muted),
                );
                ui.row()
                    .w(Sizing::FILL)
                    .pt(4.0)
                    .gap(12.0)
                    .items_center()
                    .justify_between()
                    .children(|ui| {
                        let mut style = Style::row()
                            .h(34.0)
                            .px(10.0)
                            .gap(7.0)
                            .rounded(tokens::CONTROL_RADIUS)
                            .items_center()
                            .justify_center();
                        if !can_disconnect {
                            style = style.opacity(tokens::DISABLED_OPACITY);
                        }
                        let container = ui.container(style);
                        let container = if can_disconnect {
                            c::hover_look(
                                container,
                                Color::hex(tokens::DANGER_SOFT.pick(pal.dark)),
                                Some(tokens::PRESSED_OPACITY),
                            )
                        } else {
                            container
                        };
                        container.children(|ui| {
                            detail_icon(ui, app, "unlink", ICON_UNLINK, 15.0, pal.danger, l.close);
                            ui.text(l.close.to_owned())
                                .text_size(tokens::TEXT_BODY)
                                .font_weight(weight_medium())
                                .text_color(pal.danger);
                            do_disconnect = c::overlay_click(ui, l.close, can_disconnect);
                        });
                        let mut trigger = ui.container(
                            Style::row()
                                .h(34.0)
                                .px(14.0)
                                .gap(8.0)
                                .rounded(tokens::CONTROL_RADIUS)
                                .bg(pal.primary_fill)
                                .items_center()
                                .justify_center(),
                        );
                        if has_rule_target {
                            trigger = c::hover_look(
                                trigger,
                                pal.accent_hover,
                                Some(tokens::PRESSED_OPACITY),
                            );
                        } else {
                            trigger = trigger.opacity(tokens::DISABLED_OPACITY);
                        }
                        trigger.children(|ui| {
                            ui.text(l.new_rule.to_owned())
                                .text_size(tokens::TEXT_BODY)
                                .text_color(pal.on_primary)
                                .font_weight(weight_medium());
                            match &chev_icon {
                                Some(bitmap) => {
                                    ui.image(bitmap).size(14.0, 14.0).alt(l.new_rule.to_owned());
                                }
                                None => {
                                    detail_icon(
                                        ui,
                                        app,
                                        "chevron-down",
                                        ICON_CHEVRON_DOWN,
                                        14.0,
                                        pal.on_primary,
                                        l.new_rule,
                                    );
                                }
                            }
                            rule_resp =
                                Some(c::overlay_response(ui, l.new_rule, has_rule_target, None));
                        });
                    });
                if let Some(resp) = &rule_resp {
                    ui.dropdown_menu(resp)
                        .align(cpui::Align::End)
                        .children(|ui| {
                            let mut domain_item = ui
                                .menu_item(l.new_rule_domain_title)
                                .disabled(domain.is_none());
                            if let Some(bitmap) = &earth_icon {
                                domain_item = domain_item.icon(bitmap);
                            }
                            if let Some(d) = &domain {
                                domain_item = domain_item.description(d.clone());
                            }
                            if domain_item.clicked()
                                && let Some(d) = &domain
                            {
                                app.drafts.rules_search = d.clone();
                                app.drafts.selected_flow = None;
                                with_state(|s| s.detail_for = None);
                                app.navigate(clashlite::preferences::Page::Rules);
                            }
                            let mut proc_item = ui
                                .menu_item(l.new_rule_process_title)
                                .disabled(flow.process.is_empty());
                            if let Some(bitmap) = &app_icon {
                                proc_item = proc_item.icon(bitmap);
                            }
                            if !flow.process.is_empty() {
                                proc_item = proc_item.description(flow.process.clone());
                            }
                            if proc_item.clicked() {
                                app.drafts.rules_search = flow.process.clone();
                                app.drafts.selected_flow = None;
                                with_state(|s| s.detail_for = None);
                                app.navigate(clashlite::preferences::Page::Rules);
                            }
                        });
                }
            });
        });
    if do_disconnect && !flow.id.is_empty() {
        clashlite::session::send(Message::CloseConnections(Some(flow.id.clone())));
        app.drafts.selected_flow = None;
        with_state(|s| s.detail_for = None);
    } else if do_close {
        app.drafts.selected_flow = None;
        with_state(|s| s.detail_for = None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cpui_test::{Harness, Role};

    fn flow(id: &str, chain: &str) -> Flow {
        Flow {
            id: id.into(),
            host: "example.com:443".into(),
            ip: "93.184.216.34".into(),
            network: "tcp".into(),
            process: "browser".into(),
            path: "/Applications/browser".into(),
            chain: chain.into(),
            rule: "MATCH,Proxy".into(),
            down: 2048,
            up: 1024,
            ..Default::default()
        }
    }

    #[test]
    fn exit_and_direct_helpers() {
        assert!(is_direct("DIRECT"));
        assert!(is_direct("Group → DIRECT"));
        assert!(!is_direct("Group → Node"));
        assert_eq!(exit_node("Group → Node"), "Node");
        assert_eq!(display_host("example.com:443"), "example.com");
        assert_eq!(display_host("example.com:8443"), "example.com:8443");
    }

    #[test]
    fn route_and_search_filter() {
        let f = flow("1", "Group → Node");
        assert!(matches_route(&f, "proxy"));
        assert!(!matches_route(&f, "direct"));
        assert!(matches_flow(&f, "browser"));
        assert!(!matches_flow(&f, "zzz"));
    }

    #[test]
    fn links_page_renders_toolbar() {
        let mut h = Harness::new(CpuiApp::for_test());
        h.app.page = clashlite::preferences::Page::Links;
        h.frame();
        let l = &clashlite::i18n::t().links;
        assert!(
            h.find(Role::Button, l.pause).is_some() || h.find(Role::Button, l.resume).is_some()
        );
        assert!(h.find(Role::Button, l.close_all).is_some());
        assert!(h.find(Role::RadioButton, l.filter_proxy).is_some());
    }
}
