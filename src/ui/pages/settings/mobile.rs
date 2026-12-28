//! Mobile two-level Settings UI inspired by Wmimo.
//!
//! Level 1 presents grouped, touch-friendly category rows with inline search.
//! Level 2 opens the focused category sub-page with a sticky back bar (and
//! Android hardware/gesture Back returns to Level 1 via `settings_mobile_detail`).

use super::*;

const ICON_BACK: &str = r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="m15 18-6-6 6-6"/></svg>"#;

struct CategoryItem {
    tab: usize,
    icon: &'static str,
    label: &'static str,
    tint: AdaptiveColor,
}

fn category_row(i: Inputs, item: CategoryItem, show_divider: bool) -> AnyElement {
    let tab = item.tab;
    let row = button()
        .w_full()
        .min_h(px(56.))
        .px(px(14.))
        .py(px(10.))
        .flex_row()
        .items_center()
        .gap(px(12.))
        .hover(|st| st.bg(hover_fill()))
        .active(|st| st.opacity(PRESSED_OPACITY))
        .on_press(move || {
            i.settings_tab.set(tab);
            i.settings_mobile_detail.set(true);
        })
        .child(
            view()
                .w(px(34.))
                .h(px(34.))
                .rounded(px(9.))
                .bg(with_alpha(item.tint, 34))
                .items_center()
                .justify_center()
                .child(symbol(item.icon, 18., item.tint)),
        )
        .child(
            text(item.label)
                .flex_1()
                .text_size(px(TEXT_BODY))
                .font_weight(FontWeight::MEDIUM)
                .text_color(ink())
                .number_of_lines(1),
        )
        .child(symbol(ICON_CHEVRON, 16., muted()));

    view()
        .w_full()
        .when(show_divider, |v| {
            v.border_b_1().border_color(with_alpha(edge(), 180))
        })
        .child(row)
        .into_element()
}

fn category_group(i: Inputs, items: Vec<CategoryItem>) -> AnyElement {
    let len = items.len();
    let mut inner = view().w_full();
    for (idx, item) in items.into_iter().enumerate() {
        inner = inner.child(category_row(i, item, idx + 1 < len));
    }
    view()
        .w_full()
        .rounded(px(CARD_RADIUS))
        .bg(surface())
        .border_1()
        .border_color(edge())
        .overflow_hidden()
        .child(inner)
        .into_element()
}

pub(super) fn settings_mobile(
    i: Inputs,
    rev: Signal<u64>,
    selected: Signal<Option<Tab>>,
) -> AnyElement {
    let scroll_ref = element_ref();
    effect(move || {
        let _ = i.settings_mobile_detail.get();
        let _ = i.settings_tab.get();
        scroll_ref.scroll_to_offset(px(0.), false);
    });

    let save_banner = move || {
        dynamic(move || {
            if !i.save_failed.get() {
                return view().into_element();
            }
            view()
                .px_3()
                .py(px(10.))
                .rounded(px(CONTROL_RADIUS))
                .bg(with_alpha(danger_color(), 24))
                .border_1()
                .border_color(danger_color())
                .child(text(t().shell.save_failed).text_color(danger_color()))
                .into_element()
        })
    };

    dynamic(move || {
        let _ = i.locale_rev.get();
        let query = i.settings_query.get();
        let trimmed = query.trim().to_lowercase();
        let detail_open = i.settings_mobile_detail.get();
        let active_tab = i.settings_tab.get();
        let labels = tab_labels();
        let current_label = labels.get(active_tab).copied().unwrap_or(labels[0]);

        if detail_open && trimmed.is_empty() {
            let back_bar = view()
                .w_full()
                .px_3()
                .py(px(8.))
                .bg(rail())
                .border_b_1()
                .border_color(edge())
                .flex_row()
                .items_center()
                .gap(px(8.))
                .child(
                    button()
                        .min_h(px(38.))
                        .px(px(10.))
                        .rounded(px(CONTROL_RADIUS))
                        .bg(surface_alt())
                        .border_1()
                        .border_color(edge())
                        .flex_row()
                        .items_center()
                        .gap(px(4.))
                        .active(|st| st.opacity(PRESSED_OPACITY).scale(PRESSED_SCALE))
                        .on_press(move || i.settings_mobile_detail.set(false))
                        .child(symbol(ICON_BACK, 16., ink()))
                        .child(
                            text(t().pages.settings)
                                .text_size(px(TEXT_SMALL))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(ink()),
                        ),
                )
                .child(
                    text(current_label)
                        .flex_1()
                        .text_size(px(TEXT_TITLE))
                        .font_weight(weight_semibold())
                        .text_color(ink())
                        .number_of_lines(1),
                );

            return view()
                .flex_1()
                .w_full()
                .child(back_bar)
                .child(
                    scroll()
                        .element_ref(&scroll_ref)
                        .test_id("settings-scroll")
                        .flex_1()
                        .scrollbar(false)
                        .child(
                            view()
                                .w_full()
                                .px_3()
                                .pt_3()
                                .pb(move || px(crate::ui::shell_mobile::dock_space()))
                                .gap_3()
                                .child(save_banner())
                                .child(tab_page(i, active_tab, true, selected)),
                        ),
                )
                .into_element();
        }

        let search_bar = view()
            .w_full()
            .flex_row()
            .items_center()
            .gap_2()
            .child(
                view()
                    .flex_1()
                    .child(field(i.settings_query, t().shell.search_settings)),
            )
            .when(!trimmed.is_empty(), |v| {
                v.child(icon_button(
                    ICON_CLOSE,
                    38.,
                    16.,
                    true,
                    false,
                    false,
                    t().common.close,
                    move || {
                        i.settings_query.set(String::new());
                        i.settings_search_open.set(false);
                    },
                ))
            });

        let body: AnyElement = if !trimmed.is_empty() {
            search_results_view(i, &trimmed).into_element()
        } else {
            let group_core = category_group(
                i,
                vec![
                    CategoryItem {
                        tab: 0,
                        icon: ICON_APPEARANCE,
                        label: labels[0],
                        tint: accent(),
                    },
                    CategoryItem {
                        tab: 1,
                        icon: ICON_GLOBE,
                        label: labels[1],
                        tint: mint(),
                    },
                ],
            );
            let group_security = category_group(
                i,
                vec![
                    CategoryItem {
                        tab: 2,
                        icon: ICON_SHIELD,
                        label: labels[2],
                        tint: tone(0x818cf8, 0x4f46e5),
                    },
                    CategoryItem {
                        tab: 3,
                        icon: ICON_FOLDER,
                        label: labels[3],
                        tint: tone(0xfbbf24, 0xd97706),
                    },
                ],
            );
            let group_other = category_group(
                i,
                vec![
                    CategoryItem {
                        tab: 4,
                        icon: ICON_CODE,
                        label: labels[4],
                        tint: tone(0x94a3b8, 0x475569),
                    },
                    CategoryItem {
                        tab: 5,
                        icon: ICON_INFO,
                        label: labels[5],
                        tint: muted(),
                    },
                ],
            );
            view()
                .w_full()
                .gap(px(12.))
                .child(group_core)
                .child(group_security)
                .child(group_other)
                .child(
                    view().w_full().items_center().pt(px(8.)).child(
                        text(format!("Clash Lite v{}", env!("CARGO_PKG_VERSION")))
                            .text_size(px(TEXT_CAPTION))
                            .text_color(muted()),
                    ),
                )
                .into_element()
        };

        scroll()
            .element_ref(&scroll_ref)
            .test_id("settings-scroll")
            .flex_1()
            .scrollbar(false)
            .child(
                view()
                    .w_full()
                    .px_3()
                    .pt_3()
                    .pb(move || px(crate::ui::shell_mobile::dock_space()))
                    .gap(px(12.))
                    .child(save_banner())
                    .child(update_banners(rev))
                    .child(search_bar)
                    .child(body),
            )
            .into_element()
    })
    .into_element()
}
