use super::Page;
use crate::i18n::t;
use crate::ui::components::segment_button;
use nsh_core::prelude::*;

mod compat;
mod enhance;
mod migration;
mod network;
mod nodes;
mod onboarding;
mod profiles;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Tab {
    Nodes,
    Profiles,
    Compat,
    Enhance,
    Network,
    Migration,
    Onboarding,
}

impl Tab {
    fn label(self) -> &'static str {
        let s = &t().studio;
        match self {
            Tab::Nodes => s.nodes,
            Tab::Profiles => s.profiles,
            Tab::Compat => s.compat,
            Tab::Enhance => s.enhance,
            Tab::Network => s.network,
            Tab::Migration => s.migration,
            Tab::Onboarding => s.onboarding,
        }
    }
}

pub(super) fn welcome(page: Signal<Page>) -> AnyElement {
    view()
        .flex_col()
        .items_stretch()
        .gap_3()
        .child(onboarding::panel())
        .child(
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
    native: impl Fn() -> AnyElement + 'static,
) -> AnyElement {
    let (label, tools): (_, &[Tab]) = match parent {
        Page::Proxy => (t().pages.proxy, &[Tab::Nodes]),
        Page::Files => (t().pages.files, &[Tab::Profiles, Tab::Enhance, Tab::Compat]),
        Page::Settings => (
            t().pages.settings,
            &[Tab::Network, Tab::Migration, Tab::Onboarding],
        ),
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
                    if tool == Tab::Onboarding {
                        page.set(Page::Welcome);
                    } else {
                        selected.set(Some(tool));
                    }
                },
            ));
        }
        row
    });
    let content = dynamic(move || match selected.get() {
        None => native(),
        Some(Tab::Nodes) => nodes::panel(),
        Some(Tab::Profiles) => profiles::panel(),
        Some(Tab::Compat) => compat::panel(),
        Some(Tab::Enhance) => enhance::panel(),
        Some(Tab::Network) => network::panel(),
        Some(Tab::Migration) => migration::panel(),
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
