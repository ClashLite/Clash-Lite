use super::*;
use crate::ui::regions::{node_flag, node_region, region_flag, without_flag};
use clashlite::proxy::{Group, Node, ProxyMode, Request, Snapshot};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

mod model;
mod node_card;

pub(in crate::ui) use model::node_columns;
use model::{
    effective_delay, effective_delay_indexed, filtered_members, format_delay, group_index,
    group_kind_label, group_regions, matches_query, matches_query_lowered,
};
use node_card::{
    chip, ctx_menu_item, ctx_separator, no_subscription, node, node_detail_dialog, providers_card,
};

const MODE_TAB_W: f32 = 58.;
/// Home mode segments: equal width, tall enough to read as the primary
/// outbound choice; with the track padding and border the bar is 44 tall.
const MODE_BAR_SEGMENT_W: f32 = 88.;
const MODE_BAR_SEGMENT_H: f32 = 38.;
const MODE_TAB_GAP: f32 = 4.;
const MODE_INDICATOR_W: f32 = 28.;

pub(super) fn options_bar<T: Copy + PartialEq + 'static>(
    items: impl IntoIterator<Item = (String, T)>,
    current: T,
    enabled: bool,
    pick: impl Fn(T) + Copy + 'static,
) -> impl IntoElement {
    sliding_segmented(
        "groups-options-bar",
        items
            .into_iter()
            .map(|(label, value)| {
                SegmentSpec::new(label, value == current, enabled, move || pick(value))
            })
            .collect(),
    )
}
fn toggle(set: Signal<HashSet<String>>, key: &str) {
    let mut values = set.get_untracked();
    if !values.remove(key) {
        values.insert(key.to_owned());
    }
    set.set(values);
}
fn set_insert(set: Signal<HashSet<String>>, key: &str) {
    let mut values = set.get_untracked();
    if values.insert(key.to_owned()) {
        set.set(values);
    }
}
fn set_map_value(map: Signal<HashMap<String, String>>, key: &str, value: String) {
    let mut values = map.get_untracked();
    if value.is_empty() {
        values.remove(key);
    } else {
        values.insert(key.to_owned(), value);
    }
    map.set(values);
}
fn copy_node_name(i: Inputs, name: String) {
    run_task(i.owner, async move {
        let result = nsh_core::element::set_clipboard_text(name).await;
        i.notify(
            if matches!(result, nsh_core::element::ClipboardWrite::Failed) {
                t().files.copy_failed
            } else {
                t().groups.copied
            },
        );
    });
}
/// Minimalist underline mode switcher for the proxy groups header, with a sliding accent bar.
pub(in crate::ui) fn mode_tabs(mode: ProxyMode, running: bool) -> impl IntoElement + use<> {
    let active_idx = ProxyMode::ALL.iter().position(|&m| m == mode).unwrap_or(0);
    let mut row = view().flex_row().items_center().gap(px(MODE_TAB_GAP));
    for m in ProxyMode::ALL {
        let active = m == mode;
        let b = button()
            .disabled(!running)
            .on_press(move || session::send(Message::Proxy(Request::Mode(m))))
            .w(px(MODE_TAB_W))
            .h(px(BTN_H - 4.))
            .items_center()
            .justify_center()
            .rounded(px(CHIP_RADIUS))
            .text_size(px(TEXT_SMALL))
            .transition()
            .duration(MOTION_FAST)
            .child(text(m.label()).font_weight(if active {
                FontWeight::SEMIBOLD
            } else {
                FontWeight::MEDIUM
            }));
        let b = if !running {
            b.opacity(DISABLED_OPACITY)
                .text_color(if active { accent() } else { muted() })
        } else if active {
            b.cursor_pointer().text_color(accent())
        } else {
            pressable(b)
                .text_color(muted())
                .hover(|s| s.text_color(ink()))
        };
        row = row.child(b);
    }
    let offset = active_idx as f32 * (MODE_TAB_W + MODE_TAB_GAP);
    let indicator = view()
        .h(px(2.5))
        .w(px(MODE_INDICATOR_W))
        .ml(px((MODE_TAB_W - MODE_INDICATOR_W) / 2.))
        .rounded(px(PILL_RADIUS))
        .bg(accent())
        .when(!running, |v| v.opacity(DISABLED_OPACITY))
        .transition_transform()
        .ease_spring(pill_spring())
        .translate_x(px(offset));
    view().gap(px(2.)).child(row).child(indicator)
}
/// The outbound mode as one shared pill: the selected segment carries the
/// accent fill and its icon, the rest stay quiet until hovered.
pub(in crate::ui) fn mode_bar_wide(mode: ProxyMode, running: bool) -> impl IntoElement + use<> {
    let idx = ProxyMode::ALL.iter().position(|&m| m == mode).unwrap_or(0);
    let target_x = 2. + (idx as f32) * (MODE_BAR_SEGMENT_W + 2.);
    let fill = primary_fill();
    let pill = view()
        .key("home-mode-pill")
        .absolute()
        .top(px(2.))
        .left(px(0.))
        .w(px(MODE_BAR_SEGMENT_W))
        .h(px(MODE_BAR_SEGMENT_H))
        .rounded(px(PILL_RADIUS))
        .bg(if running { fill } else { selected_fill() })
        .pointer_events(PointerEvents::None)
        .transition_transform()
        .ease_spring(pill_spring())
        .translate_x(px(target_x));

    let mut row = view().flex_row().items_center().gap(px(2.));
    for m in ProxyMode::ALL {
        let active = m == mode;
        let icon: AnyElement = match m {
            ProxyMode::Rule => glyph(Page::Rules).into_element(),
            ProxyMode::Global => glyph(Page::Proxy).into_element(),
            ProxyMode::Direct => symbol(
                ARROW_RIGHT,
                15.,
                if active && running {
                    rgb(0xffffff).into()
                } else if active {
                    accent()
                } else {
                    muted()
                },
            )
            .into_element(),
        };
        let b = button()
            .disabled(!running)
            .on_press(move || session::send(Message::Proxy(Request::Mode(m))))
            .flex_row()
            .items_center()
            .justify_center()
            .gap(px(6.))
            .w(px(MODE_BAR_SEGMENT_W))
            .h(px(MODE_BAR_SEGMENT_H))
            .rounded(px(PILL_RADIUS))
            .transition_colors()
            .duration(MOTION_CONTROL)
            .test_id(match m {
                ProxyMode::Rule => "home-mode-rule",
                ProxyMode::Global => "home-mode-global",
                ProxyMode::Direct => "home-mode-direct",
            })
            .text_color(if active && running {
                rgb(0xffffff).into()
            } else if active {
                accent()
            } else {
                muted()
            })
            .child(icon)
            .child(text(m.label()).font_weight(if active {
                FontWeight::SEMIBOLD
            } else {
                FontWeight::MEDIUM
            }));
        let b = if !running {
            b.opacity(DISABLED_OPACITY)
        } else if active {
            pressable(b)
        } else {
            let hover = hover_fill();
            pressable(b).hover(move |s| s.bg(hover).text_color(ink()))
        };
        row = row.child(b);
    }
    view()
        .flex_row()
        .flex_shrink(0.)
        .items_center()
        .p(px(2.))
        .rounded(px(PILL_RADIUS))
        .bg(control())
        .border_1()
        .border_color(edge())
        .test_id("home-mode-bar")
        .child(pill)
        .child(row)
}

fn icon_tooltip(label: &'static str) -> View {
    view()
        .px_2()
        .py_1()
        .rounded(px(CHIP_RADIUS))
        .bg(surface_alt())
        .border_1()
        .border_color(edge())
        .child(text(label).text_size(px(TEXT_CAPTION)).text_color(ink()))
}

fn group_icon_button(
    icon: &'static str,
    label: &'static str,
    active: bool,
    enabled: bool,
    spinning: bool,
    press: impl Fn() + 'static,
) -> nsh_base::ButtonElement {
    let hover = hover_fill();
    let glyph = svg(nsh_core::element::ImageSrc::svg_markup(icon))
        .w(px(15.))
        .h(px(15.))
        .when(spinning, |s| s.animate_spin());
    let b = button()
        .w(px(28.))
        .h(px(28.))
        .rounded(px(CONTROL_RADIUS))
        .items_center()
        .justify_center()
        .accessibility_label(label)
        .tooltip(icon_tooltip(label))
        .disabled(!enabled)
        .on_press(press)
        .border_1()
        .border_color(if active { selected_edge() } else { edge() })
        .bg(if active { selected_fill() } else { control() })
        .text_color(if active || spinning {
            accent()
        } else {
            muted()
        })
        .transition()
        .duration(MOTION_FAST)
        .child(glyph);
    if !enabled {
        if spinning {
            b
        } else {
            b.opacity(DISABLED_OPACITY)
        }
    } else if active {
        pressable(b)
    } else {
        pressable(b).hover(move |s| s.bg(hover).text_color(ink()))
    }
}

fn close_icon_button(label: &'static str, press: impl Fn() + 'static) -> nsh_base::ButtonElement {
    let hover = hover_fill();
    button()
        .w(px(24.))
        .h(px(24.))
        .rounded(px(CHIP_RADIUS))
        .items_center()
        .justify_center()
        .accessibility_label(label)
        .tooltip(icon_tooltip(label))
        .text_color(muted())
        .when(true, pressable)
        .hover(move |s| s.bg(hover).text_color(ink()))
        .on_press(press)
        .child(
            svg(nsh_core::element::ImageSrc::svg_markup(WIN_CLOSE))
                .w(px(12.))
                .h(px(12.)),
        )
}

fn global_search_bar(i: Inputs) -> impl IntoElement {
    let f = i.proxy;
    let gt = &t().groups;
    dynamic(move || {
        let open = i.proxy_search_open.get();
        let focus_rev = i.proxy_search_focus.get();
        if !open && f.query.get_untracked().is_empty() {
            return view().into_element();
        }
        view()
            .pb_3()
            .child(
                view()
                    .test_id("proxy-global-search")
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .px_3()
                    .h(px(36.))
                    .rounded(px(CONTROL_RADIUS))
                    .border_1()
                    .border_color(edge())
                    .bg(surface())
                    .child(symbol(SEARCH, 15., muted()))
                    .child(
                        nsh_base::input()
                            .key(format!("proxy-global-search-{focus_rev}"))
                            .test_id("proxy-global-search-input")
                            .auto_focus(true)
                            .select_text_on_focus(true)
                            .value(move || f.query.get())
                            .on_change(move |q: &str| f.query.set(q.to_owned()))
                            .on_key_press(move |k: &str| {
                                if k == "Escape" {
                                    f.query.set(String::new());
                                    i.proxy_search_open.set(false);
                                }
                            })
                            .placeholder(gt.search)
                            .flex_1()
                            .h(px(BTN_H))
                            .bg(rgba(0)),
                    )
                    .child(close_icon_button(t().common.close, move || {
                        f.query.set(String::new());
                        i.proxy_search_open.set(false);
                    })),
            )
            .into_element()
    })
}

pub(in crate::ui) fn header_controls(i: Inputs, rev: Signal<u64>) -> impl IntoElement {
    dynamic(move || {
        let _ = rev.get();
        let _ = i.locale_rev.get();
        let status = session::status();
        let running = status.phase == Phase::Running;
        let snapshot = session::groups().unwrap_or_default();
        let mode = if running { status.mode } else { snapshot.mode };
        let chain_count = custom::chain_names().len();
        let group_count = custom::group_names().len();
        let chains_label = if chain_count > 0 {
            format!("{} {chain_count}", t().custom.chains_title)
        } else {
            t().custom.chains_title.to_owned()
        };
        let groups_label = if group_count > 0 {
            format!("{} {group_count}", t().custom.groups_title)
        } else {
            t().custom.groups_title.to_owned()
        };
        view()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(
                ghost_action(&chains_label, !status.yaml.is_empty(), move || {
                    i.proxy_modal.set(Some(0));
                })
                .test_id("proxy-chains-btn"),
            )
            .child(
                ghost_action(&groups_label, !status.yaml.is_empty(), move || {
                    i.proxy_modal.set(Some(1));
                })
                .test_id("proxy-custom-groups-btn"),
            )
            .child(mode_tabs(mode, running))
    })
}

fn proxy_management_modal(i: Inputs) -> impl IntoElement {
    dynamic(move || {
        let Some(kind) = i.proxy_modal.get() else {
            return view().into_element();
        };
        let close = move || i.proxy_modal.set(None);
        let content = if kind == 0 {
            custom::chains_card(i).into_element()
        } else {
            custom::groups_card(i).into_element()
        };
        modal_shell(
            620.,
            None,
            true,
            close,
            view().gap_3().child(content).child(dialog_footer(vec![
                action(t().common.close, true, close).into_element(),
            ])),
        )
        .into_element()
    })
}

/// Handle to one rendered group. Cloning it copies an `Arc` and an index, never
/// the group's member list, so expanding a thousand-node group stays cheap.
#[derive(Clone)]
enum GroupSource {
    /// A group inside the shared snapshot, addressed by position.
    Indexed(Arc<Snapshot>, usize),
    /// The synthetic all-nodes group, which has no snapshot slot.
    Synthetic(Arc<Snapshot>, Arc<Group>),
}

impl GroupSource {
    fn group(&self) -> &Group {
        match self {
            Self::Indexed(snapshot, index) => &snapshot.groups[*index],
            Self::Synthetic(_, group) => group,
        }
    }

    fn snapshot(&self) -> &Arc<Snapshot> {
        match self {
            Self::Indexed(snapshot, _) | Self::Synthetic(snapshot, _) => snapshot,
        }
    }
}

pub(in crate::ui) fn proxies(i: Inputs, page: Signal<Page>) -> impl IntoElement {
    let s = session::status();
    let running = s.phase == Phase::Running;
    let snapshot = session::groups().unwrap_or_default();
    let mode = if running { s.mode } else { snapshot.mode };
    let f = i.proxy;
    let gt = &t().groups;

    if s.yaml.is_empty() {
        return view().gap_4().child(no_subscription(page));
    }

    let mut out = view().gap_3();
    if let Some(e) = session::error() {
        let stale = session::groups_stale();
        let banner = if stale { t().groups.stale(e) } else { e };
        out = out.child(
            view()
                .flex_row()
                .items_center()
                .gap_3()
                .px_3()
                .py_2()
                .rounded(px(CONTROL_RADIUS))
                .bg(with_alpha(danger_color(), 22))
                .child(view().flex_1().child(warning(banner)))
                .when(stale, |v| {
                    v.child(compact(t().common.refresh, true, || refresh(Page::Proxy)))
                }),
        );
    }
    let mut group_sources: Vec<GroupSource> = Vec::with_capacity(snapshot.groups.len());
    for (index, g) in snapshot.groups.iter().enumerate() {
        if g.shown(mode) {
            group_sources.push(GroupSource::Indexed(Arc::clone(&snapshot), index));
        }
    }
    if group_sources.is_empty() && !snapshot.nodes.is_empty() {
        group_sources.push(GroupSource::Synthetic(
            Arc::clone(&snapshot),
            Arc::new(Group {
                name: gt.all_nodes.into(),
                kind: gt.all_kind.into(),
                members: snapshot.nodes.keys().cloned().collect(),
                ..Default::default()
            }),
        ));
    }
    // Built once per render for large snapshots; every group header reuses it
    // for nested-delay walks. Small snapshots keep the linear walk instead.
    let delay_index: Arc<HashMap<String, usize>> = Arc::new(if snapshot.groups.len() > 16 {
        group_index(&snapshot.groups)
    } else {
        HashMap::new()
    });

    let sources = running.then(providers_card).flatten();
    let detail = node_detail_dialog(i, Arc::clone(&snapshot), running, s.clone());
    view().child(global_search_bar(i)).child(
        out.child(
            view()
                .on_layout(move |frame: &nsh_core::Bounds<nsh_core::Points>| {
                    let count = node_columns(frame.size.width.0);
                    if i.columns.get_untracked() != count {
                        i.columns.set(count);
                    }
                })
                .child(dynamic(move || {
                    let mine = custom::group_names();
                    let global_q = f.query.get().trim().to_lowercase();
                    let mut list = view().gap_3();
                    let mut found = false;
                    for source in &group_sources {
                        let g = source.group();
                        if !global_q.is_empty() {
                            // global_q is lowercased once above; member matching
                            // never allocates for ASCII names/kinds.
                            let group_matches = matches_query(&g.name, None, &global_q);
                            let any_member = g.members.iter().any(|n| {
                                matches_query_lowered(n, snapshot.nodes.get(n.as_str()), &global_q)
                            });
                            if !group_matches && !any_member {
                                continue;
                            }
                        }
                        found = true;
                        list = list.child(group_card(
                            i,
                            source.clone(),
                            Arc::clone(&delay_index),
                            running,
                            s.clone(),
                            mine.contains(&g.name),
                            global_q.clone(),
                        ));
                    }
                    list.when(!found, |v| {
                        v.child(card(subtle(if global_q.is_empty() {
                            gt.none
                        } else {
                            gt.no_match
                        })))
                    })
                })),
        )
        .when_some(sources, |v, c| v.child(c))
        .child(proxy_management_modal(i))
        .child(detail),
    )
}

#[allow(clippy::too_many_arguments)]
fn group_card(
    i: Inputs,
    source: GroupSource,
    delay_index: Arc<HashMap<String, usize>>,
    running: bool,
    status: Arc<clashlite::service::Status>,
    is_custom: bool,
    global_q: String,
) -> impl IntoElement {
    let gt = &t().groups;
    let snapshot = source.snapshot();
    let g = source.group();
    let g_name = g.name.clone();
    let has_members = !g.members.is_empty();
    let can_test = running && has_members && g.kind != gt.all_kind;
    let testing_this = status.delay_group.as_ref() == Some(&g.name);
    let current_delay = if delay_index.is_empty() {
        effective_delay(g, &snapshot.groups, &snapshot.nodes)
    } else {
        effective_delay_indexed(g, &snapshot.groups, &delay_index, &snapshot.nodes)
    };
    let delay_color = current_delay.map(latency).unwrap_or_else(muted);

    let toggle_open = {
        let name = g_name.clone();
        let active_global = !global_q.is_empty();
        move || {
            if active_global {
                i.proxy.query.set(String::new());
                i.proxy_search_open.set(false);
                set_insert(i.group_open, &name);
            } else {
                toggle(i.group_open, &name);
            }
        }
    };

    let count_badge = {
        let source = source.clone();
        let snapshot = Arc::clone(source.snapshot());
        let status = Arc::clone(&status);
        let global_q = global_q.clone();
        dynamic(move || {
            let g = source.group();
            let group_q = i
                .group_queries
                .get()
                .get(&g.name)
                .map(|s| s.trim().to_lowercase())
                .unwrap_or_default();
            let hide = i.group_hide_timeouts.get().contains(&g.name);
            let only_fav = i.group_only_favorites.get().contains(&g.name);
            let region = i.group_regions.get().get(&g.name).cloned();
            let count = filtered_members(
                g,
                &snapshot.nodes,
                &global_q,
                &group_q,
                hide,
                only_fav.then_some(&status.favorites),
                region.as_deref(),
                false,
            )
            .len();
            text(count.to_string())
                .text_size(px(TEXT_SMALL))
                .text_color(muted())
        })
    };

    let now_flag = node_flag(&g.now, snapshot.nodes.get(&g.now).map(|v| v.kind.as_str()));
    let caption = |value: String| {
        text(value)
            .text_color(muted())
            .text_size(px(TEXT_SMALL))
            .number_of_lines(1)
    };
    let line1 = view()
        .flex_row()
        .items_center()
        .gap_2()
        .min_w(px(0.))
        .child(
            text(g.name.clone())
                .number_of_lines(1)
                .font_weight(FontWeight::BOLD)
                .text_size(px(TEXT_TITLE))
                .text_color(ink()),
        )
        .child(count_badge)
        .when(is_custom, |v| {
            v.child(status_badge(t().rules.custom.into(), accent(), false))
        });

    let kind_text = group_kind_label(&g.kind);
    let line2 = view()
        .flex_row()
        .items_center()
        .gap(px(6.))
        .min_w(px(0.))
        .child(caption(kind_text))
        .when(!g.now.is_empty(), |v| {
            let v = v
                .child(caption("·".into()))
                .when(g.fixed, |v| v.child(symbol(PIN, 12., accent())));
            match &now_flag {
                Some(flag) => v
                    .child(emoji(flag.clone(), TEXT_SMALL))
                    .child(caption(without_flag(&g.now).to_owned()).flex_1()),
                None => v.child(caption(g.now.clone()).flex_1()),
            }
        });

    let is_open_name = g_name.clone();
    let is_open_global = !global_q.is_empty();
    let is_open = move || is_open_global || i.group_open.get().contains(&is_open_name);

    let delay_view = view()
        .flex_row()
        .items_center()
        .gap(px(5.))
        .when(testing_this, |v| {
            v.child(
                svg(nsh_core::element::ImageSrc::svg_markup(LOADER))
                    .w(px(13.))
                    .h(px(13.))
                    .text_color(accent())
                    .animate_spin(),
            )
        })
        .child(
            text(format_delay(current_delay))
                .text_size(px(TEXT_SMALL))
                .font_weight(FontWeight::MEDIUM)
                .text_color(delay_color)
                .number_of_lines(1),
        );

    // Collapsed header shows only status (group identity, active node, latency & signal);
    // clicking anywhere on it expands the smart action toolbar and nodes below.
    let head_trigger = {
        let is_open = is_open.clone();
        button()
            .w_full()
            .flex_row()
            .items_center()
            .gap_3()
            .px_4()
            .py_3()
            .cursor_pointer()
            .transition_colors()
            .duration(MOTION_FAST)
            .hover(|v| v.bg(hover_fill()))
            .active(|v| v.opacity(PRESSED_OPACITY))
            .on_press(toggle_open.clone())
            .child(
                view()
                    .flex_1()
                    .min_w(px(0.))
                    .gap(px(4.))
                    .child(line1)
                    .child(line2),
            )
            .child(delay_view)
            .child(dynamic(move || {
                symbol(if is_open() { ARROW_UP } else { ARROW_DOWN }, 16., muted())
            }))
    };

    let head = {
        let test_id = g_name.clone();
        let unpin_id = g_name.clone();
        let copy_now = g.now.clone();
        let edit_id = g_name.clone();
        let has_now = !g.now.is_empty();
        let can_custom = !status.library.busy;
        let menu_open_name = g_name.clone();
        let menu_open_global = !global_q.is_empty();
        nsh_base::context_menu()
            .trigger(head_trigger)
            .popup_style(|s| {
                s.bg(surface())
                    .border_1()
                    .border_color(edge())
                    .rounded(px(CONTROL_RADIUS))
                    .p_1()
                    .min_w(px(168.))
                    .shadow_lg()
            })
            .child(ctx_menu_item(
                gt.test_delay,
                can_test && !status.testing(),
                move || session::send(Message::Proxy(Request::Delay(test_id.clone()))),
            ))
            .child(dynamic(move || {
                let open = menu_open_global || i.group_open.get().contains(&menu_open_name);
                ctx_menu_item(
                    if open {
                        gt.collapse_group
                    } else {
                        gt.expand_group
                    },
                    true,
                    toggle_open.clone(),
                )
            }))
            .when(g.fixed && running, |m| {
                m.child(ctx_menu_item(gt.unpin, true, move || {
                    session::send(Message::Proxy(Request::Unpin(unpin_id.clone())))
                }))
            })
            .child(ctx_separator())
            .when(has_now, |m| {
                m.child(ctx_menu_item(gt.copy_current_node, true, move || {
                    copy_node_name(i, copy_now.clone())
                }))
            })
            .child(ctx_menu_item(t().custom.new_group, can_custom, move || {
                i.proxy_modal.set(Some(1));
                custom::new_group(i, None)
            }))
            .child(ctx_menu_item(t().custom.new_chain, can_custom, move || {
                i.proxy_modal.set(Some(0));
                custom::new_chain(i)
            }))
            .when(is_custom, |m| {
                m.child(ctx_menu_item(t().common.edit, can_custom, move || {
                    i.proxy_modal.set(Some(1));
                    custom::edit_group(i, &edit_id)
                }))
            })
    };

    let expanded_panel = dynamic(move || {
        if !is_open() {
            return view().into_element();
        }
        let source = source.clone();
        let snapshot = Arc::clone(source.snapshot());
        let status = Arc::clone(&status);
        let global_q = global_q.clone();
        let g_name = g_name.clone();
        let g = source.group();
        let q_get = g_name.clone();
        let q_set = g_name.clone();
        let q_esc = g_name.clone();
        let q_clear_check = g_name.clone();
        let q_clear_run = g_name.clone();
        let search_box = view()
            .flex_1()
            .min_w(px(160.))
            .max_w(px(300.))
            .flex_row()
            .items_center()
            .gap_2()
            .px(px(10.))
            .h(px(30.))
            .rounded(px(CONTROL_RADIUS))
            .border_1()
            .border_color(edge())
            .bg(control())
            .child(symbol(SEARCH, 14., muted()))
            .child(
                nsh_base::input()
                    .value(move || {
                        i.group_queries
                            .get()
                            .get(&q_get)
                            .cloned()
                            .unwrap_or_default()
                    })
                    .on_change(move |v: &str| set_map_value(i.group_queries, &q_set, v.to_owned()))
                    .on_key_press(move |k: &str| {
                        if k == "Escape" {
                            set_map_value(i.group_queries, &q_esc, String::new());
                        }
                    })
                    .placeholder(gt.search_nodes)
                    .flex_1()
                    .h(px(28.))
                    .bg(rgba(0)),
            )
            .child(dynamic(move || {
                let has_text = i
                    .group_queries
                    .get()
                    .get(&q_clear_check)
                    .is_some_and(|v| !v.is_empty());
                let key = q_clear_run.clone();
                view().when(has_text, |v| {
                    v.child(close_icon_button(t().common.clear, move || {
                        set_map_value(i.group_queries, &key, String::new());
                    }))
                })
            }));

        let sort_chip = {
            let name = g_name.clone();
            dynamic(move || {
                let by_delay = i.group_sort.get().contains(&name);
                let id = name.clone();
                chip(by_delay, move || toggle(i.group_sort, &id))
                    .child(symbol(SORT, 13., if by_delay { accent() } else { muted() }))
                    .child(text(if by_delay {
                        gt.sort_default
                    } else {
                        gt.sort_delay
                    }))
            })
        };

        let hide_chip = {
            let name = g_name.clone();
            dynamic(move || {
                let hide = i.group_hide_timeouts.get().contains(&name);
                let id = name.clone();
                chip(hide, move || toggle(i.group_hide_timeouts, &id))
                    .child(symbol(
                        if hide { EYE_OFF } else { EYE },
                        13.,
                        if hide { accent() } else { muted() },
                    ))
                    .child(text(if hide {
                        gt.show_timeouts
                    } else {
                        gt.hide_timeouts
                    }))
            })
        };

        let fav_count = g
            .members
            .iter()
            .filter(|n| status.favorites.contains(n.as_str()))
            .count();
        let fav_chip = {
            let name = g_name.clone();
            dynamic(move || {
                let only_fav = i.group_only_favorites.get().contains(&name);
                if fav_count == 0 && !only_fav {
                    return view().into_element();
                }
                let id = name.clone();
                chip(only_fav, move || toggle(i.group_only_favorites, &id))
                    .child(text(gt.favorites(fav_count)))
                    .into_element()
            })
        };

        // Keep the lightning button in place during testing: clicking the spinning
        // button cancels the active probe without injecting extra toolbar buttons.
        let test_btn = {
            let id = g_name.clone();
            if testing_this {
                group_icon_button(LOADER, gt.cancel_delay, true, true, true, || {
                    session::send(Message::Proxy(Request::CancelDelay))
                })
            } else {
                group_icon_button(
                    ZAP,
                    gt.test_delay,
                    false,
                    can_test && !status.testing(),
                    false,
                    move || session::send(Message::Proxy(Request::Delay(id.clone()))),
                )
            }
        };

        let unpin_btn = (g.fixed && running).then(|| {
            let id = g_name.clone();
            chip(true, move || {
                session::send(Message::Proxy(Request::Unpin(id.clone())))
            })
            .child(symbol(PIN, 13., accent()))
            .child(text(gt.unpin))
        });

        let smart_toolbar = view()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(search_box)
            .child(view().flex_1())
            .when_some(unpin_btn, |v, b| v.child(b))
            .child(fav_chip)
            .child(sort_chip)
            .child(hide_chip)
            .child(test_btn);

        let body = dynamic(move || {
            let g = source.group();
            let chains = custom::chain_names();
            let cols = i.columns.get();
            let all = i.more.get();
            let by_delay = i.group_sort.get().contains(&g.name);
            let hide = i.group_hide_timeouts.get().contains(&g.name);
            let only_fav = i.group_only_favorites.get().contains(&g.name);
            let group_q = i
                .group_queries
                .get()
                .get(&g.name)
                .map(|s| s.trim().to_lowercase())
                .unwrap_or_default();
            let (servers, regions) = group_regions(g, &snapshot.nodes);
            let region = i
                .group_regions
                .get()
                .get(&g.name)
                .filter(|r| regions.iter().any(|(code, _)| code == *r))
                .cloned();

            let mut members = filtered_members(
                g,
                &snapshot.nodes,
                &global_q,
                &group_q,
                hide,
                only_fav.then_some(&status.favorites),
                region.as_deref(),
                by_delay,
            );
            let any_filter =
                !global_q.is_empty() || !group_q.is_empty() || hide || only_fav || region.is_some();

            let mut body = view().gap_3();

            if regions.len() > 1 {
                let g_all = g.name.clone();
                let mut places = view().flex_row().items_center().gap_2().child(
                    chip(region.is_none(), move || {
                        set_map_value(i.group_regions, &g_all, String::new())
                    })
                    .child(text(gt.all(servers))),
                );
                for (code, n) in regions {
                    let active = region.as_deref() == Some(code.as_str());
                    let flag = region_flag(&code);
                    let g_pick = g.name.clone();
                    places = places.child(
                        chip(active, move || {
                            set_map_value(
                                i.group_regions,
                                &g_pick,
                                if active { String::new() } else { code.clone() },
                            )
                        })
                        .child(emoji(flag, TEXT_SMALL))
                        .child(text(n.to_string())),
                    );
                }
                body = body.child(scroll().horizontal().w_full().child(places));
            }

            let more = members.len() > cols * 10;
            let expanded = all.contains(&g.name);
            if !expanded {
                members.truncate(cols * 10);
            }
            if members.is_empty() {
                body = body.child(subtle(if any_filter { gt.no_match } else { gt.no_nodes }));
            }
            for chunk in members.chunks(cols) {
                let mut row = view().flex_row().gap_2();
                for n in chunk {
                    row = row.child(node(
                        i,
                        g,
                        n,
                        &snapshot,
                        running,
                        &status,
                        chains.contains(n.as_str()),
                    ));
                }
                for _ in chunk.len()..cols {
                    row = row.child(view().flex_1());
                }
                body = body.child(row);
            }
            if more {
                let name = g.name.clone();
                body = body.child(compact(
                    if expanded { gt.collapse } else { gt.expand },
                    true,
                    move || toggle(i.more, &name),
                ));
            }
            body
        });

        view()
            .child(divider())
            .child(
                view()
                    .px_4()
                    .py_3()
                    .gap_3()
                    .child(smart_toolbar)
                    .child(body),
            )
            .into_element()
    });

    view()
        .overflow_hidden()
        .bg(surface())
        .border_1()
        .border_color(edge())
        .rounded(px(CARD_RADIUS))
        .child(head)
        .child(expanded_panel)
}
