use super::Page;
use crate::i18n::t;
use crate::ui::components::segment_button;
use nsh_core::prelude::*;

#[cfg(any(test, feature = "experimental-workbenches"))]
mod compat;
mod enhance;
mod migration;
mod network;
mod nodes;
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

pub(super) fn section(
    parent: Page,
    page: Signal<Page>,
    selected: Signal<Option<Tab>>,
    files_tab: Signal<Option<Tab>>,
    native: impl Fn() -> AnyElement + 'static,
) -> AnyElement {
    #[cfg(not(any(test, feature = "experimental-workbenches")))]
    let _ = page;
    let (label, tools): (_, &[Tab]) = match parent {
        Page::Proxy => (t().pages.proxy, &[Tab::Nodes]),
        #[cfg(any(test, feature = "experimental-workbenches"))]
        Page::Files => (t().pages.files, &[Tab::Profiles, Tab::Enhance, Tab::Compat]),
        #[cfg(not(any(test, feature = "experimental-workbenches")))]
        Page::Files => (t().pages.files, &[Tab::Enhance]),
        #[cfg(any(test, feature = "experimental-workbenches"))]
        Page::Settings => (
            t().pages.settings,
            &[Tab::Network, Tab::Migration, Tab::Onboarding],
        ),
        #[cfg(not(any(test, feature = "experimental-workbenches")))]
        Page::Settings => (t().pages.settings, &[Tab::Network, Tab::Migration]),
        _ => return native(),
    };
    let bar = dynamic(move || {
        let current = selected.get();
        let mut row = view()
            .flex_row()
            .items_center()
            .flex_wrap()
            .gap_1()
            .child(segment_button(label, current.is_none(), true, move || {
                selected.set(None)
            }));
        for &tool in tools {
            row = row.child(segment_button(
                tool.label(),
                current == Some(tool),
                true,
                move || {
                    #[cfg(any(test, feature = "experimental-workbenches"))]
                    if tool == Tab::Onboarding {
                        page.set(Page::Welcome);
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
        Some(Tab::Nodes) => nodes::panel(move || {
            files_tab.set(None);
            crate::ui::navigate(page, Page::Files);
        }),
        #[cfg(any(test, feature = "experimental-workbenches"))]
        Some(Tab::Profiles) => profiles::panel(),
        #[cfg(any(test, feature = "experimental-workbenches"))]
        Some(Tab::Compat) => compat::panel(),
        Some(Tab::Enhance) => enhance::panel(move || {
            files_tab.set(None);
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
        .child(bar)
        .child(content)
        .into_element()
}
