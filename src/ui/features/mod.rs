use super::{Inputs, Page};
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

// Android can deliver Back through the modal or the root listener while
// the native modal is being attached. Both must respect pending edits.
pub(super) fn back(selected: Signal<Option<Tab>>) -> bool {
    let Some(tab) = selected.get_untracked() else {
        return false;
    };
    // Inner overlays consume Back first: the interface picker menu, then
    // Enhance's own editor stack. Only then does Back close the dialog.
    let consumed = (tab == Tab::Enhance && enhance::handle_escape())
        || (tab == Tab::Network && network::handle_escape());
    if !consumed {
        selected.set(None);
    }
    true
}

pub(super) fn section(
    parent: Page,
    inputs: Inputs,
    selected: Signal<Option<Tab>>,
    native: impl Fn() -> AnyElement + 'static,
) -> AnyElement {
    let modal = dynamic(move || {
        let Some(tab) = selected.get() else {
            return view().into_element();
        };
        let close = move || selected.set(None);
        if matches!(tab, Tab::Enhance | Tab::Network) {
            // These editors provide their own pinned header, footer and Escape handling.
            let panel = if tab == Tab::Network {
                network::panel(close)
            } else {
                enhance::panel(close)
            };
            return nsh_core::element::modal()
                .animation(nsh_core::ModalAnimation::None)
                .close_on_escape(false)
                .on_cancel(move || {
                    back(selected);
                })
                .on_close(close)
                .child(
                    view()
                        .flex_1()
                        .p_4()
                        .items_center()
                        .justify_center()
                        .child(
                            view()
                                .absolute()
                                .inset_0()
                                .bg(rgba(0x00000078))
                                .test_id("modal-backdrop")
                                .on_press(move || {
                                    back(selected);
                                }),
                        )
                        .child(panel),
                )
                .into_element();
        }
        let heading = match tab {
            Tab::Nodes => t().studio.nodes,
            Tab::Enhance => t().studio.enhance_global,
            Tab::Network => t().studio.network,
            Tab::Migration => t().studio.migration,
        };
        let body = match tab {
            Tab::Nodes => nodes::panel(),
            Tab::Enhance => view().into_element(),
            Tab::Network => view().into_element(),
            Tab::Migration => migration::panel(move |reason| inputs.notify_warn(reason)),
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
