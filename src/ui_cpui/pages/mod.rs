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
use crate::ui_cpui::theme::Palette;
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
}

/// Modal dialogs owned by `drafts.dialog`, drawn by the shell's top overlay
/// layer (window-covering scrim, centered, Esc closes) instead of trailing
/// the current page below the fold.
pub fn render_dialogs(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette) {
    if app.drafts.dialog_open("update") {
        update::render(ui, app, pal);
    }
    if app.drafts.dialog_open("custom") {
        let width = custom::dialog_width();
        crate::ui_cpui::components::overlay_panel(ui, pal, width, |ui| {
            custom::render(ui, app, pal);
        });
    }
    if features::dialog_open(app) {
        features::render_dialog(ui, app, pal);
    }
    settings::render_dialogs(ui, app, pal);
}
