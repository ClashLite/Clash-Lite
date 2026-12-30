//! Custom proxy groups and proxy chains (CPUI counterpart of
//! `src/ui/pages/custom.rs`). Lists, create/edit editors with full
//! validation, delete cascades and rename cascades all persist through the
//! same `Message::Subscription(Operation::Custom)` whole-list replace the
//! NSH frontend uses.
//!
//! The CPUI shell owns no per-page editor state slot, so the editor drafts
//! live in thread-local state inside this module (the UI renders on one
//! thread; headless tests get one store per test thread).

use crate::ui_cpui::CpuiApp;
use crate::ui_cpui::components as c;
use crate::ui_cpui::theme::Palette;
use cpui::Ui;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

pub fn render(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette) {
    let strings = clashlite::i18n::t();
    let ct = &strings.custom;
    let mut st = with_state(|s| s.clone());
    let lists = Lists::active(app).unwrap_or_default();
    let ready = !app.status.library.busy && app.status.library.cards.iter().any(|card| card.active);
    let snap = snapshot(app);

    ui.heading(ct.groups_title.to_owned());
    ui.text(ct.chains_hint.to_owned())
        .text_size(crate::ui_shared::tokens::TEXT_SMALL)
        .text_color(pal.muted);

    let tabs = [ct.groups_title, ct.chains_title];
    c::segmented_bar(ui, pal, ct.groups_title, &mut st.tab, &tabs);

    if st.editing_group {
        render_group_editor(ui, app, pal, &mut st, &lists, &snap, ready);
    } else if st.editing_chain {
        render_chain_editor(ui, app, pal, &mut st, &lists, &snap, ready);
    } else if st.tab == 0 {
        render_group_list(ui, app, pal, &mut st, &lists, ready);
    } else {
        render_chain_list(ui, app, pal, &mut st, &lists, &snap, ready);
    }

    if c::ghost_action(ui, strings.common.close, true) {
        app.drafts.close_dialog();
        with_state(|s| *s = UiState::default());
        return;
    }
    with_state(|s| *s = st);
}
