use crate::ui_cpui::CpuiApp;
use crate::ui_cpui::components as c;
use crate::ui_cpui::theme::Palette;
use cpui::Ui;

pub fn render(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette) {
    super::placeholder(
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
