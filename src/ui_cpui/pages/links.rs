//! Live connections: traffic summary, search + route filters, virtual list
//! with 600/1010 breakpoints, per-row disconnect, detail dialog.
//! Static counterpart of `src/ui/pages/links.rs` + `detail.rs`.

use crate::ui_cpui::CpuiApp;
use crate::ui_cpui::components as c;
use crate::ui_cpui::theme::Palette;
use crate::ui_cpui::toast::ToastLevel;
use crate::ui_shared::tokens;
use clashlite::connections::Flow;
use clashlite::service::{Message, Phase};
use cpui::{
    Color, ColorStop, FillRule, GradientShape, LineCap, LineJoin, Path, Rect, Sizing, StrokeStyle,
    Style, Ui,
};
use std::cell::RefCell;
use std::sync::Arc;

#[derive(Default)]
struct LinksState {
    close_all_confirm: bool,
    frozen: Option<Vec<Flow>>,
    sort: usize, // 0 default, 1 down, 2 up, 3 down-rate, 4 up-rate
    desc: bool,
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
    .any(|v| v.to_lowercase().contains(q))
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

    // Snapshot (frozen while paused).
    let snapshot: Arc<Vec<Arc<Flow>>> = if app.drafts.flows_paused {
        let frozen = with_state(|s| s.frozen.clone());
        match frozen {
            Some(fl) => Arc::new(fl.into_iter().map(Arc::new).collect()),
            None => clashlite::session::flows().0,
        }
    } else {
        clashlite::session::flows().0
    };
    let (.., flow_error) = clashlite::session::flows();
    let total = snapshot.len();
    let q = app.drafts.links_search.trim().to_lowercase();
    let route = app.drafts.links_protocol.clone();
    let (sort, desc) = with_state(|s| (s.sort, s.desc));
    let mut flows: Vec<Flow> = snapshot.iter().map(|f| (**f).clone()).collect();
    flows.retain(|f| (q.is_empty() || matches_flow(f, &q)) && matches_route(f, &route));
    if sort != 0 {
        flows.sort_by_key(|f| metric(f, sort));
        if desc {
            flows.reverse();
        }
    }
    let shown = flows.len();

    // Header: page title + count subtitle (left), pause / close-all (right).
    ui.row()
        .w(Sizing::FILL)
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
                    with_state(|s| s.frozen = Some(cur.iter().map(|f| (**f).clone()).collect()));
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
            let flows = std::rc::Rc::new(flows);
            let row_flows = flows.clone();
            let selected_id = app.drafts.selected_flow.clone();
            ui.list(flows.len())
                .row_height(if extreme { 52.0 } else { 56.0 })
                .h(table_body_h)
                .show(|ui: &mut Ui<'_>, row: usize| {
                    let Some(flow) = row_flows.get(row) else {
                        return;
                    };
                    let flow = flow.clone();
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
                        ui.container(Style::row().fill()).children(|ui| {
                            ui.column().gap(1.0).children(|ui| {
                                ui.text(host.clone())
                                    .text_size(tokens::TEXT_BODY)
                                    .text_color(pal.ink)
                                    .font_medium();
                                ui.text(second)
                                    .text_size(tokens::TEXT_CAPTION)
                                    .text_color(pal.muted);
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

fn copy_row(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette, label: &str, value: &str) {
    let l = &clashlite::i18n::t().links;
    ui.row().gap(8.0).items_center().children(|ui| {
        c::b4_info_row(ui, pal, label, value);
        if c::compact(ui, "⧉", !value.is_empty()) {
            ui.copy_text(value.to_owned());
            app.notify(ToastLevel::Success, l.copied);
        }
    });
}

fn render_detail(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette, flow: &Flow, running: bool) {
    let l = &clashlite::i18n::t().links;
    let direct = is_direct(&flow.chain);
    let exit = exit_node(&flow.chain);
    // NSH detail modal shell: 600px max width, 16px radius, 22px padding,
    // 18px section gaps, surface fill with a 1px edge border.
    ui.container(
        Style::column()
            .w(Sizing::FILL)
            .max_w(600.0)
            .p(22.0)
            .gap(18.0)
            .rounded(16.0)
            .bg(pal.surface)
            .border(1.0, pal.edge),
    )
    .children(|ui| {
        c::card_title(ui, pal, l.detail_title);
        {
            // Destination + process.
            ui.column().gap(2.0).children(|ui| {
                ui.text(display_host(&flow.host).to_owned())
                    .text_size(tokens::TEXT_TITLE)
                    .font_semibold()
                    .text_color(pal.ink);
                let sub = [flow.process.clone(), flow.network.clone()]
                    .into_iter()
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join(" · ");
                if !sub.is_empty() {
                    ui.text(sub)
                        .text_size(tokens::TEXT_SMALL)
                        .text_color(pal.muted);
                }
            });
            c::divider(ui, pal);
            copy_row(ui, app, pal, l.host, &flow.host);
            c::b4_info_row(ui, pal, l.matched_rule, &flow.rule);
            ui.row().gap(6.0).children(|ui| {
                if c::compact(ui, l.copy_rule, !flow.rule.is_empty()) {
                    ui.copy_text(flow.rule.clone());
                    app.notify(ToastLevel::Success, l.copied);
                }
                if c::compact(ui, l.copy_host, !flow.host.is_empty()) {
                    ui.copy_text(flow.host.clone());
                    app.notify(ToastLevel::Success, l.copied);
                }
            });
            // Chain hops.
            ui.text(l.chain_title.to_owned())
                .text_size(tokens::TEXT_SMALL)
                .text_color(pal.muted);
            ui.row().gap(6.0).items_center().children(|ui| {
                ui.text(l.local_device.to_owned())
                    .text_size(tokens::TEXT_SMALL)
                    .text_color(pal.ink);
                for hop in flow.chain.split(" → ") {
                    let hop = hop.trim();
                    if hop.is_empty() {
                        continue;
                    }
                    ui.text("→".to_owned()).text_color(pal.muted);
                    let label = if direct && hop.eq_ignore_ascii_case("DIRECT") {
                        l.direct.to_owned()
                    } else {
                        hop.to_owned()
                    };
                    let _ = exit;
                    c::tag(ui, pal, &label, pal.accent);
                }
            });
            c::divider(ui, pal);
            copy_row(ui, app, pal, l.ip, &flow.ip);
            copy_row(ui, app, pal, l.source, &flow.source);
            copy_row(ui, app, pal, l.inbound, &flow.inbound);
            c::b4_info_row(ui, pal, l.started, &flow.start);
            copy_row(ui, app, pal, l.process, &flow.process);
            copy_row(ui, app, pal, l.path, &middle_ellipsis(&flow.path, 64));
            c::b4_info_row(ui, pal, l.download, &bytes(flow.down));
            c::b4_info_row(ui, pal, l.upload, &bytes(flow.up));
            c::b4_info_row(ui, pal, l.down_speed, &rate(flow.download_rate));
            c::b4_info_row(ui, pal, l.up_speed, &rate(flow.upload_rate));
        }
        // Footer (NSH `flow-detail`): disconnect on the left, the primary
        // `新建规则` dropdown on the right opening the secondary menu with
        // the domain / process rule items (icon + title + subtitle).
        let domain = clashlite::routing::domain(display_host(&flow.host));
        let has_rule_target = domain.is_some() || !flow.process.is_empty();
        let chev_icon = app.assets.bitmap(
            "chevron-down",
            include_str!("../../../assets/ui/chevron-down.svg"),
            28,
            Some(pal.on_primary),
        );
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
        let mut rule_resp: Option<cpui::Response> = None;
        ui.row()
            .w(Sizing::FILL)
            .gap(12.0)
            .items_center()
            .justify_between()
            .children(|ui| {
                if c::danger_action(ui, l.close, running && !flow.id.is_empty()) {
                    if flow.id.is_empty() {
                        app.notify(ToastLevel::Warn, l.connection_closed_hint);
                    } else {
                        clashlite::session::send(Message::CloseConnections(Some(flow.id.clone())));
                        app.drafts.selected_flow = None;
                    }
                }
                ui.row().gap(8.0).items_center().children(|ui| {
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
                        trigger =
                            c::hover_look(trigger, pal.accent_hover, Some(tokens::PRESSED_OPACITY));
                    }
                    trigger.children(|ui| {
                        ui.text(l.new_rule.to_owned())
                            .text_size(tokens::TEXT_BODY)
                            .text_color(pal.on_primary)
                            .font_medium();
                        match &chev_icon {
                            Some(bitmap) => {
                                ui.image(bitmap).size(14.0, 14.0).alt(l.new_rule.to_owned());
                            }
                            None => {
                                ui.text("⌄".to_owned())
                                    .text_size(tokens::TEXT_SMALL)
                                    .text_color(pal.on_primary);
                            }
                        }
                        rule_resp =
                            Some(c::overlay_response(ui, l.new_rule, has_rule_target, None));
                    });
                    if c::primary_action(ui, clashlite::i18n::t().common.close, true) {
                        app.drafts.selected_flow = None;
                    }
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
                        app.navigate(clashlite::preferences::Page::Rules);
                    }
                });
        }
    });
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
