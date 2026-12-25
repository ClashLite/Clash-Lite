use super::Page;
use crate::ui::components::{TEXT_TITLE, ink, segment_button};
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
                    segment_button(t().nav.close, false, true, move || {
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
                    segment_button(t().onboarding.view_library, false, true, move || {
                        onboarding::leave();
                        files_inputs.welcome_from.set(Page::Home);
                        page.set(Page::Files);
                    })
                    .test_id("onboarding-page-files"),
                )
                .child(
                    segment_button(t().onboarding.finish, false, true, move || {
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
    let bar = dynamic(move || {
        let current = selected.get();
        view()
            .flex_row()
            .items_center()
            .flex_wrap()
            .gap_1()
            .when(current.is_some(), |row| {
                row.child(segment_button(t().studio.back, false, true, move || {
                    selected.set(None)
                }))
            })
    });
    let content = dynamic(move || match selected.get() {
        None => native(),
        Some(Tab::Nodes) => nodes::panel(),
        Some(Tab::Enhance) => enhance::panel(move || {
            selected.set(None);
        }),
        Some(Tab::Network) => network::panel(),
        Some(Tab::Migration) => migration::panel(),
    });
    view()
        .flex_col()
        .items_stretch()
        .w_full()
        .gap_3()
        .when(selected.get().is_some(), |v| v.child(bar))
        .child(content)
        .into_element()
}
