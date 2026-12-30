//! Window shell: integrated title bar with traffic-light insets, instant
//! sidebar (<860px auto-collapses), bottom status card with mini traffic
//! chart, centered content column and the toast layer on top.

use crate::ui_cpui::theme::Palette;
use crate::ui_cpui::{CpuiApp, pages, toast};
use crate::ui_shared::{ids, tokens};
use clashlite::preferences::Page;
use cpui::{Color, Key, Rect, Sizing, Style, Ui};

pub fn render(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette) {
    // Esc closes the top modal dialog before any widget claims the key.
    if app.drafts.dialog.is_some() && ui.take_key(Key::Escape) {
        app.drafts.close_dialog();
    }
    let (width, _height) = ui.window_size();
    let collapsed = app.sidebar_collapsed || width < tokens::NARROW_WINDOW;
    let insets = ui.title_bar_insets();
    ui.container(
        Style::column()
            .w(Sizing::FILL)
            .h(Sizing::FILL)
            .bg(pal.backdrop),
    )
    .children(|ui| {
        // Title bar.
        ui.container(
            Style::row()
                .w(Sizing::FILL)
                .h(tokens::TITLE_BAR_HEIGHT)
                .pl(insets.left + 12.0)
                .pr(insets.right + 12.0)
                .items_center()
                .gap(8.0)
                .bg(pal.rail)
                .border(1.0, pal.edge),
        )
        .children(|ui| {
            ui.text("Clash Lite")
                .text_size(tokens::TEXT_BODY)
                .text_color(pal.ink)
                .font_semibold();
            ui.spacer();
            if ui
                .button("☰".to_owned())
                .ghost()
                .small()
                .aria_label(ids::SIDEBAR_TOGGLE.to_owned())
                .aria_description(ids::SIDEBAR_TOGGLE.to_owned())
                .tooltip(ids::SIDEBAR_TOGGLE.to_owned())
                .clicked()
            {
                app.sidebar_collapsed = !app.sidebar_collapsed;
            }
        });

        // Body: sidebar + content.
        ui.container(
            Style::row()
                .w(Sizing::FILL)
                .h(Sizing::FILL)
                .bg(pal.backdrop),
        )
        .children(|ui| {
            sidebar(ui, app, pal, collapsed);
            ui.container(Style::column().fill().bg(pal.backdrop))
                .children(|ui| {
                    toast::render(ui, pal, &app.toasts.clone());
                    ui.container(Style::row().w(Sizing::FILL).justify_center().p(16.0))
                        .children(|ui| {
                            ui.container(
                                Style::column()
                                    .w(Sizing::FILL)
                                    .max_w(tokens::CONTENT_MAX_WIDTH)
                                    .gap(12.0),
                            )
                            .children(|ui| {
                                pages::render(ui, app, pal);
                            });
                        });
                });
        });

        // Top overlay layer: modal dialogs cover the whole window.
        pages::render_dialogs(ui, app, pal);
    });
}

fn sidebar(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette, collapsed: bool) {
    let width = if collapsed {
        tokens::SIDEBAR_COLLAPSED_WIDTH
    } else {
        tokens::SIDEBAR_WIDTH
    };
    let strings = clashlite::i18n::t();
    ui.container(
        Style::column()
            .w(width)
            .h(Sizing::FILL)
            .p(10.0)
            .gap(4.0)
            .bg(pal.rail),
    )
    .children(|ui| {
        for (page, label) in page_labels(strings) {
            let selected = app.page == page;
            let text = if collapsed {
                label.chars().next().unwrap_or('?').to_string()
            } else {
                label.to_owned()
            };
            let mut button = ui
                .button(text)
                .aria_label(label.to_owned())
                .aria_description(ids::page_id(page).to_owned())
                .tooltip(label.to_owned());
            button = if selected {
                button.primary()
            } else {
                button.ghost()
            };
            if button.clicked() {
                app.navigate(page);
            }
        }
        ui.spacer();
        status_card(ui, app, pal, collapsed);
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

fn status_card(ui: &mut Ui<'_>, app: &CpuiApp, pal: &Palette, collapsed: bool) {
    let status = &app.status;
    let running = status.phase == clashlite::service::Phase::Running;
    let dot_color: Color = if running { pal.mint } else { pal.muted };
    ui.container(
        Style::column()
            .w(Sizing::FILL)
            .gap(6.0)
            .p(10.0)
            .rounded(tokens::SUBCARD_RADIUS)
            .bg(pal.surface_alt),
    )
    .children(|ui| {
        ui.row().gap(6.0).items_center().children(|ui| {
            crate::ui_cpui::components::status_dot(ui, dot_color, 8.0);
            if !collapsed {
                ui.text(format!("{:?}", status.phase))
                    .text_size(tokens::TEXT_SMALL)
                    .text_color(pal.ink);
            }
        });
        if !collapsed {
            if !status.yaml.is_empty() {
                ui.text(status.yaml.clone())
                    .text_size(tokens::TEXT_CAPTION)
                    .text_color(pal.muted);
            }
            traffic_mini(ui, app, pal);
        }
    });
}

fn traffic_mini(ui: &mut Ui<'_>, app: &CpuiApp, pal: &Palette) {
    let samples: Vec<(u64, u64)> = app.status.samples.iter().copied().collect();
    if samples.len() < 2 {
        return;
    }
    let down_color = pal.primary_fill;
    let up_color = pal.upload_tint;
    ui.canvas(132.0, 30.0).paint(move |p| {
        let (w, h) = p.size();
        let max = samples
            .iter()
            .map(|(d, u)| (*d).max(*u))
            .max()
            .unwrap_or(1)
            .max(1) as f32;
        let point = |i: usize, v: u64| {
            let x = w * i as f32 / (samples.len() - 1) as f32;
            let y = h - (v as f32 / max) * (h - 4.0) - 2.0;
            (x, y)
        };
        for (i, (down, up)) in samples.iter().enumerate().skip(1) {
            let prev = samples[i - 1];
            p.line(point(i - 1, prev.0), point(i, *down), 1.5, down_color);
            p.line(point(i - 1, prev.1), point(i, *up), 1.5, up_color);
        }
        let _ = Rect::new(0.0, 0.0, w, h);
    });
}
