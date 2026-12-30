//! Page dispatcher for the CPUI frontend. Each page/subsystem lives in its
//! own submodule so parallel development never contends on `mod.rs`.

pub mod custom;
pub mod features;
pub mod groups;
pub mod home;
pub mod library;
pub mod links;
pub mod logs;
pub mod probes;
pub mod rules;
pub mod settings;
pub mod update;

use crate::ui_cpui::CpuiApp;
use crate::ui_cpui::components as c;
use crate::ui_cpui::theme::Palette;
use crate::ui_shared::ids;
use clashlite::preferences::Page;
use cpui::Ui;

pub fn render(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette) {
    match app.page {
        Page::Home => home::render(ui, app, pal),
        Page::Proxy => groups::render(ui, app, pal),
        Page::Files => library::render(ui, app, pal),
        Page::Links => links::render(ui, app, pal),
        Page::Rules => rules::render(ui, app, pal),
        Page::Logs => logs::render(ui, app, pal),
        Page::Test => probes::render(ui, app, pal),
        Page::Settings => settings::render(ui, app, pal),
    }
    if app.drafts.dialog_open("update") {
        update::render(ui, app, pal);
    }
    if app.drafts.dialog_open("custom") {
        custom::render(ui, app, pal);
    }
}

pub(super) fn placeholder(ui: &mut Ui<'_>, app: &CpuiApp, pal: &Palette, title: &str, body: &str) {
    ui.heading(title.to_owned());
    c::card(ui, pal, |ui| {
        c::info_row(ui, pal, "page", ids::page_id(app.page), false);
        ui.text(body.to_owned())
            .text_size(crate::ui_shared::tokens::TEXT_SMALL)
            .text_color(pal.muted);
    });
}
