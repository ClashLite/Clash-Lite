use super::Page;
use crate::ui::components::{TEXT_TITLE, action, divider, ink, modal_shell, primary_action};
use clashlite::i18n::t;
use nsh_core::prelude::*;

pub(super) mod enhance;
mod migration;
mod network;
pub(super) mod nodes;
mod onboarding;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Tab {
    Nodes,
    Enhance,
    Network,
    Migration,
}

/// Opens the onboarding page. The caller's page is where closing returns to. A manual
/// entry starts a new import; the first-run entry shows what the engine resumed.
pub(in crate::ui) fn open_onboarding(inputs: &super::Inputs, page: Signal<Page>, restart: bool) {
    if restart {
        onboarding::begin();
    }
    inputs.welcome_from.set(page.get_untracked());
    page.set(Page::Welcome);
}

/// Closes the onboarding page the way its close control, Esc and "done" do.
pub(super) fn close_onboarding(inputs: &super::Inputs, page: Signal<Page>) {
    let origin = inputs.welcome_from.get_untracked();
    onboarding::leave();
    inputs.welcome_from.set(Page::Home);
    page.set(origin);
}

/// The independent onboarding page. The shell hides the sidebar here, so the way out is
/// part of the page: back to where the user came from, or on to the library.
pub(super) fn welcome(inputs: super::Inputs, page: Signal<Page>) -> AnyElement {
    let close_inputs = inputs;
    let done_inputs = inputs;
    let files_inputs = inputs;
    view()
        .flex_col()
        .items_stretch()
        .gap_3()
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_3()
                .child(
                    text(t().onboarding.title)
                        .text_size(px(TEXT_TITLE))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(ink()),
                )
                .child(
                    action(t().nav.close, true, move || {
                        close_onboarding(&close_inputs, page)
                    })
                    .test_id("onboarding-page-close"),
                ),
        )
        .child(onboarding::panel())
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .gap_2()
                .child(
                    action(t().onboarding.view_library, true, move || {
                        onboarding::leave();
                        files_inputs.welcome_from.set(Page::Home);
                        page.set(Page::Files);
                    })
                    .test_id("onboarding-page-files"),
                )
                .child(
                    primary_action(t().onboarding.finish, true, move || {
                        close_onboarding(&done_inputs, page)
                    })
                    .test_id("onboarding-page-done"),
                ),
        )
        .into_element()
}

pub(super) fn section(
    parent: Page,
    page: Signal<Page>,
    selected: Signal<Option<Tab>>,
    native: impl Fn() -> AnyElement + 'static,
) -> AnyElement {
    let _ = (parent, page);
    let modal = dynamic(move || {
        let Some(tab) = selected.get() else {
            return view().into_element();
        };
        let close = move || selected.set(None);
        let heading = match tab {
            Tab::Nodes => t().studio.nodes,
            Tab::Enhance => t().studio.enhance_global,
            Tab::Network => t().studio.network,
            Tab::Migration => t().studio.migration,
        };
        let body = match tab {
            Tab::Nodes => nodes::panel(),
            Tab::Enhance => enhance::panel(close),
            Tab::Network => network::panel(),
            Tab::Migration => migration::panel(),
        };
        modal_shell(
            860.,
            Some(0.88),
            true,
            close,
            view()
                .flex_1()
                .gap_3()
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .child(
                            text(heading)
                                .text_size(px(TEXT_TITLE))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(ink()),
                        )
                        .child(action(t().studio.back, true, close)),
                )
                .child(divider())
                .child(scroll().flex_1().scrollbar(true).child(body)),
        )
        .into_element()
    });
    view()
        .flex_col()
        .items_stretch()
        .w_full()
        .child(native())
        .child(modal)
        .into_element()
}
