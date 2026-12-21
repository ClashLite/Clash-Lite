use super::Page;
use crate::i18n::t;
use crate::ui::components::{TEXT_TITLE, compact, ink, modal_shell, segment_button};
use nsh_core::prelude::*;

#[cfg(any(test, feature = "experimental-workbenches"))]
mod compat;
pub(super) mod enhance;
mod migration;
mod network;
pub(super) mod nodes;
#[cfg(any(test, feature = "experimental-workbenches"))]
mod onboarding;
#[cfg(any(test, feature = "experimental-workbenches"))]
mod profiles;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Tab {
    Nodes,
    #[cfg(any(test, feature = "experimental-workbenches"))]
    Profiles,
    #[cfg(any(test, feature = "experimental-workbenches"))]
    Compat,
    Enhance,
    Network,
    Migration,
    #[cfg(any(test, feature = "experimental-workbenches"))]
    Onboarding,
}

impl Tab {
    fn label(self) -> &'static str {
        let s = &t().studio;
        match self {
            Tab::Nodes => s.nodes,
            #[cfg(any(test, feature = "experimental-workbenches"))]
            Tab::Profiles => s.profiles,
            #[cfg(any(test, feature = "experimental-workbenches"))]
            Tab::Compat => s.compat,
            Tab::Enhance => s.enhance,
            Tab::Network => s.network,
            Tab::Migration => s.migration,
            #[cfg(any(test, feature = "experimental-workbenches"))]
            Tab::Onboarding => s.onboarding,
        }
    }
}

pub(super) fn welcome(page: Signal<Page>) -> AnyElement {
    let body = view().flex_col().items_stretch().gap_3();
    #[cfg(any(test, feature = "experimental-workbenches"))]
    let body = body.child(onboarding::panel());
    body.child(
        view()
            .flex_row()
            .flex_wrap()
            .gap_2()
            .child(segment_button(t().pages.home, false, true, move || {
                page.set(Page::Home)
            }))
            .child(segment_button(t().pages.files, false, true, move || {
                page.set(Page::Files)
            })),
    )
    .into_element()
}

pub(super) fn onboarding_modal(open: Signal<bool>, page: Signal<Page>) -> AnyElement {
    let close = move || open.set(false);
    let header = view()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_3()
        .child(
            text(t().studio.onboarding)
                .text_size(px(TEXT_TITLE))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(ink()),
        )
        .child(compact(t().nav.close, true, close).test_id("onboarding-modal-close"));
    let body = view().flex_col().items_stretch().gap_3();
    #[cfg(any(test, feature = "experimental-workbenches"))]
    let body = body.child(onboarding::panel());
    let footer = view()
        .flex_row()
        .flex_wrap()
        .gap_2()
        .child(
            segment_button(t().pages.home, false, true, move || {
                open.set(false);
                page.set(Page::Home);
            })
            .test_id("onboarding-modal-home"),
        )
        .child(
            segment_button(t().pages.files, false, true, move || {
                open.set(false);
                page.set(Page::Files);
            })
            .test_id("onboarding-modal-files"),
        );
    let content = view()
        .test_id("onboarding-modal")
        .flex_col()
        .flex_1()
        .min_h(px(0.))
        .gap_3()
        .child(header)
        .child(scroll().flex_1().min_h(px(0.)).w_full().child(body))
        .child(footer);
    modal_shell(720., Some(0.84), true, close, content).into_element()
}

pub(super) fn section(
    parent: Page,
    page: Signal<Page>,
    selected: Signal<Option<Tab>>,
    onboarding_open: Signal<bool>,
    native: impl Fn() -> AnyElement + 'static,
) -> AnyElement {
    #[cfg(not(any(test, feature = "experimental-workbenches")))]
    let _ = (page, onboarding_open);
    let tools: &[Tab] = match parent {
        #[cfg(any(test, feature = "experimental-workbenches"))]
        Page::Files => &[Tab::Profiles, Tab::Compat],
        #[cfg(any(test, feature = "experimental-workbenches"))]
        Page::Settings => &[Tab::Onboarding],
        _ => &[],
    };
    let bar = dynamic(move || {
        let current = selected.get();
        let mut row = view().flex_row().items_center().flex_wrap().gap_1();
        if current.is_some() {
            row = row.child(segment_button(t().studio.back, false, true, move || {
                selected.set(None)
            }));
        }
        for &tool in tools {
            row = row.child(segment_button(
                tool.label(),
                current == Some(tool),
                true,
                move || {
                    #[cfg(any(test, feature = "experimental-workbenches"))]
                    if tool == Tab::Onboarding {
                        onboarding_open.set(true);
                        return;
                    }
                    selected.set(Some(tool));
                },
            ));
        }
        row
    });
    let content = dynamic(move || match selected.get() {
        None => native(),
        Some(Tab::Nodes) => nodes::panel(),
        #[cfg(any(test, feature = "experimental-workbenches"))]
        Some(Tab::Profiles) => profiles::panel(),
        #[cfg(any(test, feature = "experimental-workbenches"))]
        Some(Tab::Compat) => compat::panel(),
        Some(Tab::Enhance) => enhance::panel(move || {
            selected.set(None);
        }),
        Some(Tab::Network) => network::panel(),
        Some(Tab::Migration) => migration::panel(),
        #[cfg(any(test, feature = "experimental-workbenches"))]
        Some(Tab::Onboarding) => welcome(page),
    });
    view()
        .flex_col()
        .items_stretch()
        .w_full()
        .gap_3()
        .when(!tools.is_empty() || selected.get().is_some(), |v| {
            v.child(bar)
        })
        .child(content)
        .into_element()
}
