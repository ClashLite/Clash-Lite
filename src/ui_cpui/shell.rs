//! Window shell mirroring the NSH frame (`src/ui/shell.rs`): a slim rail
//! title bar with the sidebar toggle beside the traffic lights, brand row,
//! icon navigation with a selected pill, the NSH bottom status block
//! (phase, takeover rows, live rates), and a rounded-top-left content pane
//! that scrolls as one column. Modal dialogs render in the top overlay
//! layer after the pane.

use crate::ui_cpui::theme::{Palette, weight_bold, weight_medium, weight_semibold};
use crate::ui_cpui::{CpuiApp, pages, toast};
use crate::ui_shared::{ids, tokens};
use clashlite::preferences::Page;
use cpui::{
    Bitmap, Color, FillRule, FontWeight, Key, LineCap, Path, Rect, Sizing, StrokeStyle, Style, Ui,
};
use std::sync::LazyLock;

const GLYPH_HOME: &str = include_str!("../../assets/ui/home.svg");
const GLYPH_PROXY: &str = include_str!("../../assets/ui/wifi.svg");
const GLYPH_FILES: &str = include_str!("../../assets/ui/rss.svg");
const GLYPH_LINKS: &str = include_str!("../../assets/ui/link.svg");
const GLYPH_RULES: &str = include_str!("../../assets/ui/route.svg");
const GLYPH_LOGS: &str = include_str!("../../assets/ui/scroll-text.svg");
const GLYPH_TEST: &str = include_str!("../../assets/ui/activity.svg");
const GLYPH_SETTINGS: &str = include_str!("../../assets/ui/settings.svg");
const GLYPH_TOGGLE: &str = include_str!("../../assets/ui/panel-left.svg");
const GLYPH_CHEVRON_DOWN: &str = include_str!("../../assets/ui/chevron-down.svg");
const GLYPH_ARROW_UP: &str = include_str!("../../assets/ui/arrow-up.svg");
#[cfg(not(target_os = "macos"))]
const GLYPH_WIN_MIN: &str = include_str!("../../assets/ui/window-minimize.svg");
#[cfg(not(target_os = "macos"))]
const GLYPH_WIN_MAX: &str = include_str!("../../assets/ui/window-maximize.svg");
#[cfg(not(target_os = "macos"))]
const GLYPH_WIN_CLOSE: &str = include_str!("../../assets/ui/window-close.svg");

fn app_icon_bitmap() -> &'static Bitmap {
    static ICON: LazyLock<Bitmap> = LazyLock::new(|| {
        let img = image::load_from_memory(include_bytes!("../../icons/tray-default.png"))
            .expect("bundled app icon")
            .to_rgba8();
        let (w, h) = img.dimensions();
        Bitmap::from_rgba(w, h, img.into_raw()).expect("app icon bitmap")
    });
    &ICON
}

pub fn render(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette) {
    // The anchored menu consumes Escape before the dialog.
    if app.drafts.dialog.is_some()
        && !pages::features::interface_picker_open()
        && ui.take_key(Key::Escape)
    {
        app.drafts.close_dialog();
    }
    let (width, _height) = ui.window_size();
    let collapsed = app.sidebar_collapsed || width < tokens::NARROW_WINDOW;
    let insets = ui.title_bar_insets();
    ui.container(Style::column().w(Sizing::FILL).h(Sizing::FILL).bg(pal.rail))
        .children(|ui| {
            // Title bar: traffic-light inset, then the sidebar toggle.
            // NSH hard-codes the toggle's left padding (86px on macOS right
            // beside the traffic lights, 24px elsewhere); keep the toggle
            // anchored there instead of drifting with a measured inset.
            let toggle_pl = if cfg!(target_os = "macos") {
                86.0
            } else if insets.left > 1.0 {
                insets.left + 8.0
            } else {
                24.0
            };
            let bar_style = Style::row()
                .w(Sizing::FILL)
                .h(tokens::TITLE_BAR_HEIGHT)
                .pl(toggle_pl)
                .pr(if cfg!(target_os = "macos") {
                    insets.right + 12.0
                } else {
                    4.0
                })
                .items_center()
                .bg(pal.rail);
            let bar = ui.container(bar_style);
            let bar = if cfg!(target_os = "windows") {
                bar.drag_window()
            } else {
                bar
            };
            bar.children(|ui| {
                if let Some(bitmap) =
                    app.assets
                        .bitmap("panel-left", GLYPH_TOGGLE, 32, Some(pal.muted))
                {
                    // NSH `top_sidebar_toggle`: 28px box on the rail,
                    // `rail_hover` fill + ink glyph on hover.
                    crate::ui_cpui::components::rail_hover_look(
                        ui.container(
                            Style::row()
                                .w(28.0)
                                .h(28.0)
                                .rounded(tokens::CONTROL_RADIUS)
                                .items_center()
                                .justify_center(),
                        ),
                        pal,
                    )
                    .children(|ui| {
                        ui.image(&bitmap)
                            .size(16.0, 16.0)
                            .alt(ids::SIDEBAR_TOGGLE.to_owned());
                        if crate::ui_cpui::components::overlay_click(ui, ids::SIDEBAR_TOGGLE, true)
                        {
                            app.sidebar_collapsed = !app.sidebar_collapsed;
                        }
                    });
                }
                #[cfg(not(target_os = "macos"))]
                {
                    ui.spacer();
                    window_buttons(ui, app, pal);
                }
            });

            // Body: rail + rounded content pane.
            ui.container(Style::row().w(Sizing::FILL).h(Sizing::FILL).bg(pal.rail))
                .children(|ui| {
                    sidebar(ui, app, pal, collapsed);
                    ui.container(
                        Style::column()
                            .fill()
                            .bg(pal.backdrop)
                            .rounded_tl(14.0)
                            .border(1.0, pal.edge),
                    )
                    .children(|ui| {
                        // Logs pins its header, tabs, list, and footer to
                        // the viewport (NSH flex column), so it renders in
                        // a fixed full-height column instead of the shared
                        // page scroll; every other page scrolls as one
                        // column. The padding and max-width column below
                        // are the same either way, with a fill height on
                        // Logs so the list can take the remaining space.
                        let logs = app.page == Page::Logs;
                        let outer = if logs {
                            ui.container(Style::column().w(Sizing::FILL).h(Sizing::FILL))
                        } else {
                            ui.scroll().fill()
                        };
                        outer.children(|ui| {
                            // NSH shell padding: px_5/pt_4/pb_5; Settings
                            // manages its own px(20) header/scroll/footer.
                            let pad = if app.page == Page::Settings {
                                Style::row().w(Sizing::FILL).justify_center().p(0.0)
                            } else if logs {
                                Style::row()
                                    .w(Sizing::FILL)
                                    .h(Sizing::FILL)
                                    .justify_center()
                                    .px(20.0)
                                    .pt(16.0)
                                    .pb(20.0)
                            } else {
                                Style::row()
                                    .w(Sizing::FILL)
                                    .justify_center()
                                    .px(20.0)
                                    .pt(16.0)
                                    .pb(20.0)
                            };
                            ui.container(pad).children(|ui| {
                                let col = if app.page == Page::Settings {
                                    Style::column().w(Sizing::FILL).gap(0.0)
                                } else if logs {
                                    Style::column()
                                        .w(Sizing::FILL)
                                        .h(Sizing::FILL)
                                        .max_w(tokens::CONTENT_MAX_WIDTH)
                                        .gap(12.0)
                                } else {
                                    Style::column()
                                        .w(Sizing::FILL)
                                        .max_w(tokens::CONTENT_MAX_WIDTH)
                                        .gap(12.0)
                                };
                                ui.container(col).children(|ui| {
                                    pages::render(ui, app, pal);
                                });
                            });
                        });
                    });
                });

            // Top overlay layer: modal dialogs and floating toast stack.
            pages::render_dialogs(ui, app, pal);
            toast::render(ui, pal, &app.toasts.clone());
        });
}

fn glyph_for(page: Page) -> &'static str {
    match page {
        Page::Home => GLYPH_HOME,
        Page::Proxy => GLYPH_PROXY,
        Page::Files => GLYPH_FILES,
        Page::Links => GLYPH_LINKS,
        Page::Rules => GLYPH_RULES,
        Page::Logs => GLYPH_LOGS,
        Page::Test => GLYPH_TEST,
        Page::Settings => GLYPH_SETTINGS,
    }
}

fn nav_item(
    ui: &mut Ui<'_>,
    app: &mut CpuiApp,
    pal: &Palette,
    page: Page,
    label: &str,
    collapsed: bool,
) {
    let selected = app.page == page;
    let tint = if selected { pal.accent } else { pal.muted };
    let icon = app
        .assets
        .bitmap(ids::page_id(page), glyph_for(page), 36, Some(tint));
    let mut style = Style::row()
        .w(Sizing::FILL)
        .h(38.0)
        .gap(12.0)
        .items_center()
        .rounded(tokens::SUBCARD_RADIUS)
        .bg(if selected {
            if pal.dark {
                Color::hex(0x1f3654)
            } else {
                Color::hex(0xd8e8ff)
            }
        } else {
            pal.rail
        })
        .border(
            1.0,
            if selected {
                pal.accent.alpha(36.0 / 255.0)
            } else {
                pal.rail
            },
        );
    style = if collapsed {
        style.justify_center()
    } else {
        style.px(12.0)
    };
    // NSH `nav_button_bare`: unselected items hover with `rail_hover`;
    // the selected pill keeps its fill (no hover repaint).
    let container = ui.container(style);
    let container = if selected {
        container
    } else {
        crate::ui_cpui::components::rail_hover_look(container, pal)
    };
    container.children(|ui| {
        if let Some(bitmap) = &icon {
            ui.image(bitmap).size(18.0, 18.0).alt(label.to_owned());
        }
        if !collapsed {
            // NSH `nav_button_bare`: selected label is Medium in ink on the
            // selected fill; resting labels are Medium (`weight_medium()`)
            // in muted.
            ui.text(label.to_owned())
                .text_size(tokens::TEXT_BODY)
                .font_weight(if selected {
                    FontWeight::MEDIUM
                } else {
                    weight_medium()
                })
                .text_color(if selected { pal.ink } else { pal.muted })
                .truncate();
        }
        // Click surface covering the whole row (transparent; the rail
        // hover look on the container paints the hover fill).
        if crate::ui_cpui::components::overlay_click(ui, label, true) {
            app.navigate(page);
        }
    });
}

fn sidebar(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette, collapsed: bool) {
    // Slide the width over the shared sidebar motion (320ms); with theme
    // motion off it snaps. `animate_with` durations are per unit range,
    // so animate the normalized 0..1 span and map it onto the width
    // range. Inner content switches at the midpoint so labels never
    // wrap mid-slide.
    let span = tokens::SIDEBAR_WIDTH - tokens::SIDEBAR_COLLAPSED_WIDTH;
    let t = ui.animate_with(
        "sidebar-w",
        if collapsed { 0.0 } else { 1.0 },
        crate::ui_cpui::theme::sidebar_motion(),
    );
    let width = tokens::SIDEBAR_COLLAPSED_WIDTH + t * span;
    let collapsed = width < 130.0;
    let strings = clashlite::i18n::t();
    ui.container(
        Style::column()
            .w(width)
            .h(Sizing::FILL)
            .px(12.0)
            .pt(8.0)
            .pb(12.0)
            .gap(12.0)
            .bg(pal.rail),
    )
    .children(|ui| {
        // Brand row.
        let mut brand = Style::row()
            .w(Sizing::FILL)
            .h(44.0)
            .items_center()
            .gap(8.0)
            .overflow_hidden();
        if !collapsed {
            brand = brand.pl(8.0);
        } else {
            brand = brand.justify_center();
        }
        ui.container(brand).children(|ui| {
            ui.image(app_icon_bitmap())
                .size(28.0, 28.0)
                .alt("Clash Lite".to_owned());
            if !collapsed {
                ui.text("Clash Lite".to_owned())
                    .text_size(tokens::TEXT_PAGE)
                    .font_weight(weight_bold())
                    .text_color(pal.ink)
                    .truncate();
            }
        });

        // Primary navigation; Settings sits pinned at the bottom.
        let mut nav: Vec<(Page, &str)> = page_labels(strings).to_vec();
        let settings = nav.pop().expect("settings last");
        ui.column().w(Sizing::FILL).gap(2.0).children(|ui| {
            for (page, label) in nav {
                if page == Page::Links {
                    ui.container(Style::row().w(Sizing::FILL).my(8.0))
                        .children(|ui| {
                            crate::ui_cpui::components::divider(ui, pal);
                        });
                }
                nav_item(ui, app, pal, page, label, collapsed);
            }
        });
        ui.spacer();
        status_block(ui, app, pal, collapsed);
        nav_item(ui, app, pal, settings.0, settings.1, collapsed);
    });
}

fn page_labels(strings: &clashlite::i18n::Strings) -> [(Page, &'static str); 8] {
    let p = &strings.pages;
    [
        (Page::Home, p.home),
        (Page::Proxy, p.proxy),
        (Page::Files, p.files),
        (Page::Links, p.links),
        (Page::Rules, p.rules),
        (Page::Logs, p.logs),
        (Page::Test, p.test),
        (Page::Settings, p.settings),
    ]
}

fn phase_label(status: &clashlite::service::Status) -> &'static str {
    let t = clashlite::i18n::t();
    use clashlite::service::Phase;
    match status.phase {
        Phase::Starting => t.phase.checking,
        Phase::Idle if status.library.busy => t.phase.processing,
        Phase::Idle if status.yaml.is_empty() => t.phase.no_profile,
        Phase::Running => t.home.running,
        _ if status.error.is_some() => t.phase.failed,
        _ => t.phase.stopped,
    }
}

fn status_dot_color(status: &clashlite::service::Status, pal: &Palette) -> Color {
    use clashlite::service::Phase;
    if status.error.is_some() || status.network_error.is_some() {
        pal.danger
    } else if clashlite::commands::takeover_warning(status).is_some() {
        pal.warn
    } else if status.phase == Phase::Running && status.network.active() {
        pal.mint
    } else {
        pal.muted
    }
}

fn system_proxy_label(status: &clashlite::service::Status) -> (&'static str, bool) {
    let t = clashlite::i18n::t();
    let enabled = status.network.system();
    #[cfg(windows)]
    {
        use clashlite::network::ProxyOwner;
        match status.system_proxy.as_ref().map(|p| p.owner) {
            Some(ProxyOwner::External) => return (t.system_proxy.external_short, false),
            Some(ProxyOwner::Unknown) => return ("—", false),
            Some(ProxyOwner::None) => return (t.common.off, false),
            _ if enabled => return (t.common.on, true),
            _ => return (t.common.off, false),
        }
    }
    #[allow(unreachable_code)]
    if enabled {
        (t.common.on, true)
    } else {
        (t.common.off, false)
    }
}

fn compact_rate_parts(value: u64) -> (String, &'static str) {
    const KIB: f64 = 1024.;
    const MIB: f64 = 1024. * 1024.;
    const GIB: f64 = 1024. * 1024. * 1024.;
    if value < 1024 {
        (value.to_string(), "B/s")
    } else if value < 1024 * 1024 {
        (format!("{:.0}", value as f64 / KIB), "KiB/s")
    } else if value < 1024 * 1024 * 1024 {
        let m = value as f64 / MIB;
        if m >= 100. {
            (format!("{m:.0}"), "MiB/s")
        } else {
            (format!("{m:.1}"), "MiB/s")
        }
    } else {
        let g = value as f64 / GIB;
        if g >= 10. {
            (format!("{g:.0}"), "GiB/s")
        } else {
            (format!("{g:.1}"), "GiB/s")
        }
    }
}

#[cfg(not(target_os = "macos"))]
fn window_buttons(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette) {
    let t = clashlite::i18n::t();
    let maxed = ui.window_maximized();
    let items: [(&str, &str, &str, bool); 3] = [
        ("win-min", GLYPH_WIN_MIN, t.common.minimize, false),
        (
            "win-max",
            GLYPH_WIN_MAX,
            if maxed {
                t.common.restore
            } else {
                t.common.maximize
            },
            false,
        ),
        ("win-close", GLYPH_WIN_CLOSE, t.common.close, true),
    ];
    for (key, svg, label, danger) in items {
        let hover_bg = if danger {
            Color::hex(0xe81123)
        } else {
            pal.rail_hover
        };
        let icon = app.assets.bitmap(key, svg, 24, Some(pal.muted));
        let mut clicked = false;
        crate::ui_cpui::components::hover_look(
            ui.container(
                Style::row()
                    .w(40.0)
                    .h(tokens::TITLE_BAR_HEIGHT)
                    .items_center()
                    .justify_center(),
            ),
            hover_bg,
            Some(tokens::PRESSED_OPACITY),
        )
        .children(|ui| {
            if let Some(bitmap) = &icon {
                ui.image(bitmap).size(12.0, 12.0).alt(label.to_owned());
            }
            clicked = crate::ui_cpui::components::overlay_click(ui, label, true);
        });
        if clicked {
            match key {
                "win-min" => ui.minimize_window(),
                "win-max" => ui.set_window_maximized(!maxed),
                _ => ui.close_window(),
            }
        }
    }
}

fn draw_rate_sparkline(
    ui: &mut Ui<'_>,
    samples: Option<&std::collections::VecDeque<(u64, u64)>>,
    down: bool,
    color: Color,
    live: bool,
) {
    const W: f32 = 54.0;
    const H: f32 = 18.0;
    const MAX_SAMPLES: usize = 18;
    const FLOOR_BPS: f64 = 4096.0;
    let base_y = H - 1.5;
    let mut vals: Vec<f64> = if live && let Some(samples) = samples {
        samples
            .iter()
            .rev()
            .take(MAX_SAMPLES)
            .map(|&(d, u)| if down { d } else { u } as f64)
            .collect()
    } else {
        Vec::new()
    };
    vals.reverse();
    let all_zero = vals.len() < 2 || vals.iter().all(|&v| v <= 0.0);
    let pts: Vec<(f32, f32)> = if all_zero {
        Vec::new()
    } else {
        let peak = vals.iter().copied().fold(FLOOR_BPS, f64::max);
        let top_y = 2.0;
        let span_y = base_y - top_y;
        let span_x = W - 1.5;
        let denom = (vals.len() - 1) as f32;
        vals.into_iter()
            .enumerate()
            .map(|(i, v)| {
                let x = 0.75 + span_x * (i as f32 / denom);
                let norm = (v / peak).clamp(0.0, 1.0) as f32;
                let y = base_y - norm * span_y;
                (x, y)
            })
            .collect()
    };
    ui.canvas(W, H).paint(move |p| {
        if pts.is_empty() {
            let line_color = if live { color } else { color.alpha(0.35) };
            p.line((0.75, base_y), (W - 0.75, base_y), 1.5, line_color);
            return;
        }
        let mut stroke = Path::new();
        let mut fill = Path::new();
        stroke.move_to(pts[0].0, pts[0].1);
        fill.move_to(pts[0].0, H);
        fill.line_to(pts[0].0, pts[0].1);
        for &(x, y) in &pts[1..] {
            stroke.line_to(x, y);
            fill.line_to(x, y);
        }
        if let Some(&(x, _)) = pts.last() {
            fill.line_to(x, H);
        }
        fill.close();
        p.fill_path(&fill, FillRule::NonZero, color.alpha(0.14));
        p.stroke_path(&stroke, StrokeStyle::new(1.5).cap(LineCap::Round), color);
    });
}

fn status_block(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette, collapsed: bool) {
    let status = &app.status;
    let strings = clashlite::i18n::t();
    let dot = status_dot_color(status, pal);
    let live = status.phase == clashlite::service::Phase::Running;
    let (down, up) = if live {
        status.rate.map_or((0, 0), |r| (r.down, r.up))
    } else {
        (0, 0)
    };
    if collapsed {
        ui.container(Style::column().w(Sizing::FILL).gap(6.0).items_center())
            .children(|ui| {
                crate::ui_cpui::components::status_dot(ui, dot, 8.0);
                // Always show compact rate lanes; zero when idle.
                for (value, key, svg, color) in [
                    (down, "chevron-down", GLYPH_CHEVRON_DOWN, pal.accent),
                    (up, "arrow-up", GLYPH_ARROW_UP, pal.mint),
                ] {
                    let (num, unit) = compact_rate_parts(value);
                    let chevron = app.assets.bitmap(key, svg, 32, Some(color));
                    ui.column().gap(1.0).items_center().children(|ui| {
                        if let Some(bitmap) = &chevron {
                            ui.image(bitmap).size(12.0, 12.0).alt(unit.to_owned());
                        }
                        ui.text(num)
                            .text_size(13.0)
                            .font_weight(weight_semibold())
                            .tabular_nums(true)
                            .text_color(if live { pal.ink } else { pal.muted });
                        ui.text(unit.to_owned())
                            .text_size(10.0)
                            .text_color(pal.muted);
                    });
                }
            });
        return;
    }
    let traffic = if live {
        Some(clashlite::session::home_traffic())
    } else {
        None
    };
    let samples = traffic.as_ref().map(|t| t.samples.as_ref());
    ui.container(Style::column().w(Sizing::FILL).gap(4.0))
        .children(|ui| {
            // Header: hairline, halo dot + phase label, hairline.
            ui.row()
                .w(Sizing::FILL)
                .h(20.0)
                .gap(6.0)
                .items_center()
                .children(|ui| {
                    ui.container(Style::row().fill().h(1.0).bg(pal.edge))
                        .children(|_| {});
                    ui.canvas(14.0, 14.0).paint(move |p| {
                        p.rounded(Rect::new(0.0, 0.0, 14.0, 14.0), 7.0, dot.alpha(0.22));
                        p.rounded(Rect::new(3.5, 3.5, 7.0, 7.0), 3.5, dot);
                    });
                    ui.text(phase_label(status).to_owned())
                        .text_size(11.0)
                        .font_weight(weight_semibold())
                        .text_color(pal.muted);
                    ui.container(Style::row().fill().h(1.0).bg(pal.edge))
                        .children(|_| {});
                });
            // Takeover rows.
            let (sys_label, sys_on) = system_proxy_label(status);
            let tun_on = status.network.tun();
            for (label, value, on) in [
                (strings.common.system_proxy, sys_label, sys_on),
                (
                    strings.common.tun_mode,
                    if tun_on {
                        strings.common.on
                    } else {
                        strings.common.off
                    },
                    tun_on,
                ),
            ] {
                ui.row()
                    .w(Sizing::FILL)
                    .h(20.0)
                    .px(8.0)
                    .items_center()
                    .justify_between()
                    .children(|ui| {
                        ui.text(label.to_owned())
                            .text_size(11.5)
                            .text_color(pal.muted);
                        ui.text(value.to_owned())
                            .text_size(11.5)
                            .font_weight(if on {
                                weight_semibold()
                            } else {
                                FontWeight::NORMAL
                            })
                            .text_color(if on { pal.mint } else { pal.muted });
                    });
            }
            // Live rates: always visible with 0 B/s + flat baseline when idle/zero.
            ui.row().w(Sizing::FILL).gap(0.0).children(|ui| {
                for (value, is_down, key, svg, color) in [
                    (down, true, "chevron-down", GLYPH_CHEVRON_DOWN, pal.accent),
                    (up, false, "arrow-up", GLYPH_ARROW_UP, pal.mint),
                ] {
                    let (num, unit) = compact_rate_parts(value);
                    let chevron = app.assets.bitmap(key, svg, 32, Some(color));
                    ui.column().fill().gap(1.0).items_center().children(|ui| {
                        ui.row().gap(3.0).items_center().children(|ui| {
                            if let Some(bitmap) = &chevron {
                                ui.image(bitmap).size(12.0, 12.0).alt(unit.to_owned());
                            }
                            ui.text(num)
                                .text_size(14.0)
                                .font_weight(weight_semibold())
                                .tabular_nums(true)
                                .text_color(if live { pal.ink } else { pal.muted });
                        });
                        ui.text(unit.to_owned())
                            .text_size(10.0)
                            .text_color(pal.muted);
                        draw_rate_sparkline(ui, samples, is_down, color, live);
                    });
                }
            });
        });
}
