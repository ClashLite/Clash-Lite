use super::*;
mod custom;
mod home;
mod library;
mod links;
pub(crate) mod logs;
mod probes;
mod rules;
mod settings;
mod update;
pub(super) use custom::CustomForm;
pub(super) use home::home;
#[cfg(test)]
pub(super) use home::system_proxy_status;
pub(super) use library::{Editor, age, files, profile_columns, usage_line};
pub(super) use links::links;
pub(super) use logs::logs;
pub(super) use probes::{Checks, SITES, site_columns, tests};
pub(super) use rules::rules;
pub(super) use settings::settings;
use update::update_controls;
pub(super) use update::update_dialog;
#[derive(Clone, Copy)]
pub(super) struct Filter {
    query: Signal<String>,
    tab: Signal<usize>,
    page: Signal<usize>,
}
impl Filter {
    pub(super) fn new() -> Self {
        Self {
            query: signal(String::new()),
            tab: signal(0),
            page: signal(0),
        }
    }
    fn search(self, hint: &'static str) -> impl IntoElement {
        search_field(self.query, self.page, hint)
    }
    pub(in crate::ui) fn clear(self) {
        self.query.set(String::new());
    }
    fn tabs(self, labels: &[&str]) -> impl IntoElement {
        let active = self.tab.get();
        let items = labels
            .iter()
            .enumerate()
            .map(|(k, label)| {
                segment_button(label, k == active, true, move || {
                    self.tab.set(k);
                    self.page.set(0);
                })
                .into_element()
            })
            .collect();
        segmented_bar(items)
    }
}
pub(super) fn title(t: impl Into<String>) -> impl IntoElement {
    text(t.into())
        .font_weight(FontWeight::SEMIBOLD)
        .text_size(px(TEXT_TITLE))
}
pub(super) fn subtle(t: impl Into<String>) -> impl IntoElement {
    text(t.into()).text_color(muted()).text_size(px(TEXT_SMALL))
}
fn warning(t: impl Into<String>) -> impl IntoElement {
    text(t.into()).text_color(danger_color())
}
fn empty(page: Signal<Page>, msg: &'static str) -> impl IntoElement {
    let missing = session::status().yaml.is_empty();
    card(
        view()
            .flex_row()
            .gap_3()
            .items_center()
            .child(icon_badge(
                if missing { Page::Files } else { Page::Home },
                accent(),
                ICON_BADGE_SIZE,
            ))
            .child(view().flex_1().child(subtle(msg)))
            .child(action(
                if missing {
                    t().common.import_subscription
                } else {
                    t().common.back_home
                },
                true,
                move || navigate(page, if missing { Page::Files } else { Page::Home }),
            )),
    )
}
/// A centered icon and message for a list or table with nothing in it.
fn blank_state(icon: Page, msg: impl Into<String>) -> View {
    view()
        .items_center()
        .justify_center()
        .gap_3()
        .py(px(40.))
        .px_4()
        .child(icon_badge(icon, muted(), ICON_BADGE_SIZE))
        .child(
            text(msg.into())
                .text_center()
                .max_w(px(360.))
                .text_size(px(TEXT_SMALL))
                .text_color(muted()),
        )
}
pub(super) fn latency(ms: u64) -> AdaptiveColor {
    match ms {
        1..=99 => mint(),
        100..=299 => accent(),
        300..=500 => warn_color(),
        _ => danger_color(),
    }
}
pub(super) fn bytes(n: u64) -> String {
    match n {
        0..=1023 => format!("{n} B"),
        1024..=1048575 => format!("{:.1} KiB", n as f64 / 1024.),
        1048576..=1073741823 => format!("{:.1} MiB", n as f64 / 1048576.),
        _ => format!("{:.2} GiB", n as f64 / 1073741824.),
    }
}
mod groups;
use groups::options_bar;
pub(super) use groups::{mode_bar_wide, mode_tabs, node_columns, proxies};

fn popup(content: impl IntoElement, close: impl Fn() + Copy + 'static) -> impl IntoElement {
    modal_shell(
        580.,
        None,
        true,
        close,
        view()
            .gap_3()
            .child(scroll().child(content))
            .child(action(t().common.close, true, close)),
    )
}
