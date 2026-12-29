//! Page slots for Wave 2. Each function owns exactly one page (or the
//! update/custom/features subsystems) and only touches `app.drafts`, so the
//! four Wave 2 tracks never need to edit `mod.rs` or `shell.rs`.

use crate::ui_cpui::components as c;
use crate::ui_cpui::theme::Palette;
use crate::ui_cpui::{CpuiApp, toast::ToastLevel};
use crate::ui_shared::ids;
use clashlite::preferences::{Page, UiBackend};
use cpui::Ui;

pub fn render(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette) {
    match app.page {
        Page::Home => home(ui, app, pal),
        Page::Proxy => groups(ui, app, pal),
        Page::Files => library(ui, app, pal),
        Page::Links => links(ui, app, pal),
        Page::Rules => rules(ui, app, pal),
        Page::Logs => logs(ui, app, pal),
        Page::Test => probes(ui, app, pal),
        Page::Settings => settings(ui, app, pal),
    }
    // Dialog-hosted subsystems render over the current page when open.
    if app.drafts.dialog_open("update") {
        update(ui, app, pal);
    }
    if app.drafts.dialog_open("custom") {
        custom(ui, app, pal);
    }
}

fn placeholder(ui: &mut Ui<'_>, app: &CpuiApp, pal: &Palette, title: &str, body: &str) {
    ui.heading(title.to_owned());
    c::card(ui, pal, |ui| {
        c::info_row(ui, pal, "page", ids::page_id(app.page), false);
        ui.text(body.to_owned())
            .text_size(crate::ui_shared::tokens::TEXT_SMALL)
            .text_color(pal.muted);
    });
}

pub fn home(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette) {
    let strings = clashlite::i18n::t();
    ui.heading(strings.pages.home.to_owned());
    c::card(ui, pal, |ui| {
        c::b4_info_row(ui, pal, "state", &format!("{:?}", app.status.phase));
        c::b4_info_row(ui, pal, "profile", &app.status.yaml.clone());
        c::b4_info_row(ui, pal, "mode", app.status.mode.label());
        let mut on = app.status.network.system();
        if c::switch_tile(ui, pal, strings.common.system_proxy, "", &mut on, true) {
            crate::ui_cpui::toggle_command("system", &app.status.clone());
        }
        let mut tun_on = app.status.network.tun();
        if c::switch_tile(ui, pal, strings.common.tun_mode, "", &mut tun_on, true) {
            crate::ui_cpui::toggle_command("tun", &app.status.clone());
        }
    });
}

pub fn groups(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette) {
    placeholder(
        ui,
        app,
        pal,
        clashlite::i18n::t().pages.proxy,
        "groups: Wave 2 slot",
    );
    if c::primary_action(ui, "custom", true) {
        app.drafts.open_dialog("custom");
    }
}

pub fn library(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette) {
    placeholder(
        ui,
        app,
        pal,
        clashlite::i18n::t().pages.files,
        "library: Wave 2 slot",
    );
}

pub fn links(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette) {
    placeholder(
        ui,
        app,
        pal,
        clashlite::i18n::t().pages.links,
        "links: Wave 2 slot",
    );
}

pub fn rules(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette) {
    placeholder(
        ui,
        app,
        pal,
        clashlite::i18n::t().pages.rules,
        "rules: Wave 2 slot",
    );
}

pub fn logs(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette) {
    placeholder(
        ui,
        app,
        pal,
        clashlite::i18n::t().pages.logs,
        "logs: Wave 2 slot",
    );
}

pub fn probes(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette) {
    placeholder(
        ui,
        app,
        pal,
        clashlite::i18n::t().pages.test,
        "probes: Wave 2 slot",
    );
}

pub fn settings(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette) {
    let strings = clashlite::i18n::t();
    ui.heading(strings.pages.settings.to_owned());
    let tab_items = [
        strings.settings.tab_general,
        strings.settings.tab_network,
        strings.settings.tab_security,
        strings.settings.tab_data,
        strings.settings.tab_advanced,
        strings.settings.tab_about,
    ];
    c::segmented_bar(
        ui,
        pal,
        strings.settings.tab_general,
        &mut app.settings_tab,
        &tab_items,
    );
    match app.settings_tab {
        0 => settings_general(ui, app, pal),
        5 => placeholder(
            ui,
            app,
            pal,
            strings.settings.tab_about,
            "about: Wave 2 slot",
        ),
        4 => features(ui, app, pal),
        _ => placeholder(ui, app, pal, "settings", "settings: Wave 2 slot"),
    }
}

fn settings_general(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette) {
    let strings = clashlite::i18n::t();
    let basic = &strings.settings.basic;
    c::card(ui, pal, |ui| {
        ui.text(basic.ui_engine.to_owned())
            .text_size(crate::ui_shared::tokens::TEXT_BODY)
            .text_color(pal.ink);
        ui.text(basic.ui_engine_hint.to_owned())
            .text_size(crate::ui_shared::tokens::TEXT_SMALL)
            .text_color(pal.muted);
        let items = [ids::UI_ENGINE_NSH_LABEL, ids::UI_ENGINE_CPUI_LABEL];
        let changed = c::segmented_bar(
            ui,
            pal,
            basic.ui_engine,
            &mut app.drafts.ui_engine_index,
            &items,
        );
        if changed {
            let backend = if app.drafts.ui_engine_index == 1 {
                UiBackend::Cpui
            } else {
                UiBackend::Nsh
            };
            if app.status.prefs.ui_backend != backend {
                clashlite::session::send(clashlite::service::Message::Set(
                    clashlite::preferences::Change::UiBackend(backend),
                ));
                app.notify(ToastLevel::Success, strings.common.saved);
            }
        }
        // Running frontend here is CPUI; offer the switch back to NSH.
        if app.drafts.ui_engine_index == 0
            && c::primary_action(ui, basic.ui_engine_switch_now, true)
        {
            crate::relaunch_with_backend(app.dir.clone(), UiBackend::Nsh, Page::Settings);
        }
    });
}

pub fn update(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette) {
    placeholder(
        ui,
        app,
        pal,
        clashlite::i18n::t().common.update,
        "update: Wave 2 slot",
    );
}

pub fn custom(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette) {
    placeholder(ui, app, pal, "custom", "custom: Wave 2 slot");
    if c::ghost_action(ui, clashlite::i18n::t().common.close, true) {
        app.drafts.close_dialog();
    }
}

pub fn features(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette) {
    placeholder(
        ui,
        app,
        pal,
        clashlite::i18n::t().settings.tab_advanced,
        "features/enhance/network/nodes: Wave 2 slot",
    );
}
