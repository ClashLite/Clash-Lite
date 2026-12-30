use crate::ui_cpui::CpuiApp;
use crate::ui_cpui::components as c;
use crate::ui_cpui::theme::Palette;
use cpui::Ui;

pub fn render(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette) {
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
