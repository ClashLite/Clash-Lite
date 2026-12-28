use super::Page;
use crate::ui::components::{TEXT_TITLE, action, divider, ink, modal_shell};
use clashlite::i18n::t;
use nsh_core::prelude::*;

pub(super) mod enhance;
mod migration;
mod network;
pub(super) mod nodes;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Tab {
    Nodes,
    Enhance,
    Network,
    Migration,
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
            if cfg!(target_os = "android") {
                None
            } else {
                Some(0.88)
            },
            true,
            close,
            view()
                .when(cfg!(target_os = "android"), |v| v.flex_shrink(1.))
                .when(!cfg!(target_os = "android"), |v| v.flex_1())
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
                                .font_weight(crate::ui::components::weight_semibold())
                                .text_color(ink()),
                        )
                        .when(cfg!(target_os = "android"), |v| {
                            v.child(crate::ui::components::modal_close(close))
                        })
                        .when(!cfg!(target_os = "android"), |v| {
                            v.child(action(t().studio.back, true, close))
                        }),
                )
                .child(divider())
                .child(
                    scroll()
                        .when(cfg!(target_os = "android"), |v| v.flex_shrink(1.))
                        .when(!cfg!(target_os = "android"), |v| v.flex_1())
                        .scrollbar(true)
                        .child(body),
                ),
        )
        .into_element()
    });
    view()
        .flex_col()
        .items_stretch()
        .w_full()
        .when(parent == Page::Settings, |v| v.flex_1())
        .child(native())
        .child(modal)
        .into_element()
}
