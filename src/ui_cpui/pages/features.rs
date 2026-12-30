use crate::ui_cpui::CpuiApp;
use crate::ui_cpui::theme::Palette;
use cpui::Ui;

pub fn render(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette) {
    super::placeholder(
        ui,
        app,
        pal,
        clashlite::i18n::t().settings.tab_advanced,
        "features/enhance/network/nodes: Wave 2 slot",
    );
}
