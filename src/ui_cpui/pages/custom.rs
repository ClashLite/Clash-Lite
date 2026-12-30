use crate::ui_cpui::CpuiApp;
use crate::ui_cpui::components as c;
use crate::ui_cpui::theme::Palette;
use cpui::Ui;

pub fn render(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette) {
    super::placeholder(ui, app, pal, "custom", "custom: Wave 2 slot");
    if c::ghost_action(ui, clashlite::i18n::t().common.close, true) {
        app.drafts.close_dialog();
    }
}
