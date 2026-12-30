use crate::ui_cpui::components as c;
use crate::ui_cpui::theme::Palette;
use crate::ui_cpui::{CpuiApp, toast::ToastLevel};
use crate::ui_shared::ids;
use clashlite::preferences::{Page, UiBackend};
use cpui::Ui;

pub fn render(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette) {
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
        4 => super::features::render(ui, app, pal),
        5 => super::placeholder(
            ui,
            app,
            pal,
            strings.settings.tab_about,
            "about: Wave 2 slot",
        ),
        _ => super::placeholder(ui, app, pal, "settings", "settings: Wave 2 slot"),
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
        if app.drafts.ui_engine_index == 0
            && c::primary_action(ui, basic.ui_engine_switch_now, true)
        {
            crate::relaunch_with_backend(app.dir.clone(), UiBackend::Nsh, Page::Settings);
        }
    });
}
