use super::*;
use crate::ui::regions::{node_flag, node_region, region_pill_label, without_flag};
use clashlite::proxy::{Group, Node, ProxyMode, Request, Snapshot};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

mod model;
mod node_card;

pub(in crate::ui) use model::node_columns;
use model::{
    effective_delay, effective_delay_indexed, filtered_members, format_delay, group_index,
    group_kind_label, group_regions,
};
use node_card::{
    chip, ctx_menu_item, ctx_separator, direct_mode_view, no_subscription, node,
    node_detail_dialog, providers_card,
};

const KEYCAP_MOTION_MS: f32 = 95.;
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

fn set_remove(set: Signal<HashSet<String>>, key: &str) {
    let mut values = set.get_untracked();
    if values.remove(key) {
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
fn mode_icon(mode: ProxyMode) -> &'static str {
    match mode {
        ProxyMode::Rule => ROUTE,
        ProxyMode::Global => EARTH,
        ProxyMode::Direct => ARROW_RIGHT,
    }
}

/// Segmented mode switcher for the proxy groups header with icons and raised active pill.
pub(in crate::ui) fn mode_tabs(mode: ProxyMode, running: bool) -> impl IntoElement + use<> {
    let track = tone(0x15181c, 0xe8ebef);
    let mut row = view()
        .flex_row()
        .items_center()
        .gap(px(2.))
        .p(px(3.))
        .rounded(px(10.))
        .bg(track)
        .test_id("proxy-mode-tabs");
    for m in ProxyMode::ALL {
        let active = m == mode;
        let icon_color = if active { accent() } else { muted() };
        let b = button()
            .test_id(match m {
                ProxyMode::Rule => "proxy-mode-rule",
                ProxyMode::Global => "proxy-mode-global",
                ProxyMode::Direct => "proxy-mode-direct",
            })
            .disabled(!running)
            .on_press(move || session::send(Message::Proxy(Request::Mode(m))))
            .flex_row()
            .items_center()
            .justify_center()
            .gap(px(5.))
            .h(px(28.))
            .px(px(12.))
            .rounded(px(7.))
            .text_size(px(TEXT_SMALL))
            .transition()
            .duration(MOTION_FAST)
            .when(active, |b| b.bg(surface()).shadow_sm())
            .child(symbol(mode_icon(m), 15., icon_color))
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
    row
}

/// Prominent home outbound mode switcher using the shared `SegmentSize::Large` pill bar.
pub(in crate::ui) fn mode_bar_wide(mode: ProxyMode, running: bool) -> impl IntoElement + use<> {
    sliding_segmented_sized(
        "home-mode-pill",
        SegmentSize::Large,
        ProxyMode::ALL
            .into_iter()
            .map(|m| {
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
                SegmentSpec::new(m.label(), active, running, move || {
                    session::send(Message::Proxy(Request::Mode(m)))
                })
                .icon(Some(icon))
                .test_id(match m {
                    ProxyMode::Rule => "home-mode-rule",
                    ProxyMode::Global => "home-mode-global",
                    ProxyMode::Direct => "home-mode-direct",
                })
            })
            .collect(),
    )
    .test_id("home-mode-bar")
}

fn header_tool_button(
    icon: &'static str,
    label: &str,
    enabled: bool,
    press: impl Fn() + 'static,
) -> nsh_base::ButtonElement {
    let hover = hover_fill();
    let b = button()
        .disabled(!enabled)
        .on_press(press)
        .flex_row()
        .items_center()
        .gap(px(5.))
        .px(px(8.))
        .h(px(30.))
        .rounded(px(CHIP_RADIUS))
        .text_color(ink())
        .text_size(px(TEXT_SMALL))
        .transition()
        .duration(MOTION_FAST)
        .child(symbol(icon, 15., muted()))
        .child(text(label.to_owned()).font_weight(FontWeight::MEDIUM));
    if !enabled {
        return b.opacity(DISABLED_OPACITY);
    }
    b.cursor_pointer()
        .hover(move |s| s.bg(hover))
        .active(|s| s.opacity(PRESSED_OPACITY).scale(PRESSED_SCALE))
}

fn toolset_icon_button(
    icon: &'static str,
    label: &'static str,
    active: bool,
    accent_idle: bool,
    enabled: bool,
    spinning: bool,
    press: impl Fn() + 'static,
) -> nsh_base::ButtonElement {
    let tile_edge = tone(0x3c424b, 0xdfe3e9);
    let hover_edge = tone(0x5c6b7e, 0xb5c7dc);
    let hover_bg = tone(0x2d3239, 0xebedf1);
    let glyph = svg(nsh_core::element::ImageSrc::svg_markup(icon))
        .w(px(16.))
        .h(px(16.))
        .when(spinning, |s| s.animate_spin());
    let b = button()
        .w(px(34.))
        .h(px(32.))
        .rounded(px(CONTROL_RADIUS))
        .items_center()
        .justify_center()
        .accessibility_label(label)
        .tooltip(icon_tooltip(label))
        .disabled(!enabled)
        .on_press(press)
        .border_1()
        .border_color(if active { selected_edge() } else { tile_edge })
        .bg(if active { selected_fill() } else { surface() })
        .text_color(if active || spinning || accent_idle {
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
        pressable(b).hover(move |s| s.border_color(hover_edge).bg(hover_bg))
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

pub(in crate::ui) fn header_controls(i: Inputs, rev: Signal<u64>) -> impl IntoElement {
    dynamic(move || {
        let _ = rev.get();
        let _ = i.locale_rev.get();
        let status = session::status();
        if status.yaml.is_empty() {
            return view();
        }
        let running = status.phase == Phase::Running;
        let snapshot = session::groups().unwrap_or_default();
        let mode = if running { status.mode } else { snapshot.mode };
        let show_tools = mode != ProxyMode::Direct;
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
            .gap(px(10.))
            .when(show_tools, |v| {
                v.child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(4.))
                        .child(
                            header_tool_button(LINK, &chains_label, true, move || {
                                i.proxy_modal.set(Some(0));
                            })
                            .test_id("proxy-chains-btn"),
                        )
                        .child(
                            header_tool_button(LAYERS, &groups_label, true, move || {
                                i.proxy_modal.set(Some(1));
                            })
                            .test_id("proxy-custom-groups-btn"),
                        ),
                )
            })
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
/// the group's member list, so switching groups stays cheap even for large profiles.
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

/// The keycap icon of a group: by kind, then by words common in the names
/// subscriptions give their groups. Those names are third-party data, so the
/// Chinese terms are matched rather than translated.
fn group_keycap_icon(g: &Group) -> &'static str {
    match g.kind.as_str() {
        "URLTest" => return AUTO_GAUGE,
        "LoadBalance" => return SLIDERS,
        "Fallback" => return ROUTE,
        _ => {}
    }
    let lower = g.name.to_lowercase();
    if lower.contains("流媒体") // l10n: data
        || lower.contains("media")
        || lower.contains("netflix")
        || lower.contains("youtube")
        || lower.contains("stream")
        || lower.contains("video")
        || lower.contains("bili")
        || lower.contains("disney")
        || lower.contains("spotify")
    {
        return MEDIA_PLAY;
    }
    if lower.contains("其他") // l10n: data
        || lower.contains("other")
        || lower.contains("final")
        || lower.contains("漏网") // l10n: data
        || lower.contains("全球") // l10n: data
        || lower.contains("global")
    {
        return EARTH;
    }
    if lower.contains("自动") // l10n: data
        || lower.contains("auto")
    {
        return AUTO_GAUGE;
    }
    SELECT_CURSOR
}

pub(in crate::ui) fn proxies(i: Inputs, page: Signal<Page>) -> impl IntoElement {
    let s = session::status();
    let running = s.phase == Phase::Running;
    let snapshot = session::groups().unwrap_or_default();
    let mode = if running { s.mode } else { snapshot.mode };
    let gt = &t().groups;

    if s.yaml.is_empty() {
        return view().gap_4().child(no_subscription(page));
    }

    if mode == ProxyMode::Direct {
        return view()
            .gap_3()
            .child(direct_mode_view(running))
            .child(proxy_management_modal(i));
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

    let synthetic_all = |snapshot: &Arc<Snapshot>| {
        GroupSource::Synthetic(
            Arc::clone(snapshot),
            Arc::new(Group {
                name: gt.all_nodes.into(),
                kind: gt.all_kind.into(),
                members: snapshot.nodes.keys().cloned().collect(),
                ..Default::default()
            }),
        )
    };

    let sources = running.then(providers_card).flatten();
    let detail = node_detail_dialog(i, Arc::clone(&snapshot), running, s.clone());

    if mode == ProxyMode::Global {
        let global_source = snapshot
            .groups
            .iter()
            .position(|g| g.name == clashlite::proxy::GLOBAL)
            .map(|idx| GroupSource::Indexed(Arc::clone(&snapshot), idx))
            .or_else(|| {
                (!snapshot.groups.is_empty())
                    .then(|| GroupSource::Indexed(Arc::clone(&snapshot), 0))
            })
            .or_else(|| (!snapshot.nodes.is_empty()).then(|| synthetic_all(&snapshot)));

        return out
            .child(
                view()
                    .on_layout(move |frame: &nsh_core::Bounds<nsh_core::Points>| {
                        let count = node_columns(frame.size.width.0);
                        if i.columns.get_untracked() != count {
                            i.columns.set(count);
                        }
                    })
                    .child(match global_source {
                        Some(source) => group_board(i, source, running, s.clone()).into_element(),
                        None => card(subtle(gt.none)).into_element(),
                    }),
            )
            .when_some(sources, |v, c| v.child(c))
            .child(proxy_management_modal(i))
            .child(detail);
    }

    let mut group_sources: Vec<GroupSource> = Vec::with_capacity(snapshot.groups.len());
    for (index, g) in snapshot.groups.iter().enumerate() {
        if g.shown(ProxyMode::Rule) {
            group_sources.push(GroupSource::Indexed(Arc::clone(&snapshot), index));
        }
    }
    if group_sources.is_empty() && !snapshot.nodes.is_empty() {
        group_sources.push(synthetic_all(&snapshot));
    }

    let delay_index: Arc<HashMap<String, usize>> = Arc::new(if snapshot.groups.len() > 16 {
        group_index(&snapshot.groups)
    } else {
        HashMap::new()
    });

    out.child(
        view()
            .on_layout(move |frame: &nsh_core::Bounds<nsh_core::Points>| {
                let count = node_columns(frame.size.width.0);
                if i.columns.get_untracked() != count {
                    i.columns.set(count);
                }
            })
            .child(dynamic(move || {
                if group_sources.is_empty() {
                    return card(subtle(gt.none)).into_element();
                }
                let mine = custom::group_names();
                let picked_name = i.selected_group.get();
                let active_idx = group_sources
                    .iter()
                    .position(|src| src.group().name == picked_name)
                    .unwrap_or(0);
                let active_source = group_sources[active_idx].clone();

                let mut keycap_row = view()
                    .test_id("proxy-keycaps")
                    .flex_row()
                    .items_center()
                    .gap(px(9.))
                    .pt(px(2.))
                    .pb(px(6.));
                let scrollable = group_sources.len() > 5;
                for (idx, src) in group_sources.iter().enumerate() {
                    let g = src.group();
                    keycap_row = keycap_row.child(group_keycap(
                        i,
                        idx,
                        src.clone(),
                        idx == active_idx,
                        scrollable,
                        Arc::clone(&delay_index),
                        running,
                        s.clone(),
                        mine.contains(&g.name),
                    ));
                }
                let keycaps: AnyElement = if scrollable {
                    scroll()
                        .horizontal()
                        .w_full()
                        .child(keycap_row)
                        .into_element()
                } else {
                    keycap_row.w_full().into_element()
                };

                view()
                    .gap(px(6.))
                    .child(keycaps)
                    .child(group_board(i, active_source, running, s.clone()))
                    .into_element()
            })),
    )
    .when_some(sources, |v, c| v.child(c))
    .child(proxy_management_modal(i))
    .child(detail)
}

/// Independent thin mechanical keycap without a gray tray base.
/// Features a 2px bottom solid lip, top-left micro indicator (no glow), recessed
/// light-blue selected state (`translate_y(2px)`), and tactile press displacement.
#[allow(clippy::too_many_arguments)]
fn group_keycap(
    i: Inputs,
    idx: usize,
    source: GroupSource,
    chosen: bool,
    scrollable: bool,
    delay_index: Arc<HashMap<String, usize>>,
    running: bool,
    status: Arc<clashlite::service::Status>,
    is_custom: bool,
) -> impl IntoElement {
    let gt = &t().groups;
    let snapshot = source.snapshot();
    let g = source.group();
    let g_name = g.name.clone();
    let has_members = !g.members.is_empty();
    let can_test = running && has_members && g.kind != gt.all_kind;
    let current_delay = if delay_index.is_empty() {
        effective_delay(g, &snapshot.groups, &snapshot.nodes)
    } else {
        effective_delay_indexed(g, &snapshot.groups, &delay_index, &snapshot.nodes)
    };

    let tip = if g.now.is_empty() {
        format!(
            "{} · {}",
            group_kind_label(&g.kind),
            gt.node_count(g.members.len())
        )
    } else if current_delay.is_some() {
        format!(
            "{} {} ({}) · {}",
            gt.current_node,
            without_flag(&g.now),
            format_delay(current_delay),
            gt.node_count(g.members.len())
        )
    } else {
        format!(
            "{} {} · {}",
            gt.current_node,
            without_flag(&g.now),
            gt.node_count(g.members.len())
        )
    };

    let face = tone(0x343a43, 0xffffff);
    let rim = tone(0x464d59, 0xd7dce4);
    let side = tone(0x252a31, 0xe4e8ee);
    let lip = tone(0x111418, 0xc6cdd7);
    let recess = tone(0x243e60, 0xe2efff);
    let rec_edge = tone(0x3f6897, 0xa6c8f6);
    let stamp = tone(0x84bdfd, 0x1c67ca);
    let hover_edge = tone(0x7595ba, 0x90aacc);

    let select_name = g_name.clone();
    let icon_markup = group_keycap_icon(g);
    let cap_btn = button()
        .test_id(&format!("proxy-keycap-{idx}"))
        .w_full()
        .h(px(38.))
        .rounded(px(9.))
        .border_1()
        .border_color(if chosen { rec_edge } else { rim })
        .bg(if chosen { recess } else { face })
        .text_color(if chosen { stamp } else { ink() })
        .cursor_pointer()
        .tooltip(icon_tooltip(tip))
        .transition()
        .duration(KEYCAP_MOTION_MS)
        .translate_y(px(if chosen { 2. } else { 0. }))
        .when(!chosen, move |b| {
            b.hover(move |s| s.border_color(hover_edge).text_color(stamp))
        })
        .active(|s| s.translate_y(px(3.)))
        .on_press(move || {
            i.selected_group.set(select_name.clone());
        })
        // Top-left micro indicator bar (no glow).
        .child(
            view()
                .absolute()
                .left(px(9.))
                .top(px(7.))
                .w(px(11.))
                .h(px(2.))
                .rounded(px(3.))
                .bg(if chosen { stamp } else { rim })
                .pointer_events(PointerEvents::None),
        )
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_center()
                .gap(px(7.))
                .px(px(12.))
                .min_w(px(0.))
                .child(symbol(
                    icon_markup,
                    16.,
                    if chosen { stamp } else { muted() },
                ))
                .child(
                    text(g.name.clone())
                        .number_of_lines(1)
                        .text_size(px(13.))
                        .font_weight(if chosen {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::MEDIUM
                        }),
                ),
        );

    let keycap = view()
        .h(px(41.))
        .when(scrollable, |v| v.min_w(px(128.)).flex_shrink(0.))
        .when(!scrollable, |v| v.flex_1().min_w(px(104.)))
        // Bottom ~2px solid keycap thickness layer underneath the cap face.
        .child(
            view()
                .absolute()
                .left(px(0.))
                .right(px(0.))
                .top(px(3.))
                .bottom(px(0.))
                .rounded(px(9.))
                .bg(if chosen { rec_edge } else { side })
                .border_1()
                .border_color(if chosen { rec_edge } else { lip })
                .pointer_events(PointerEvents::None),
        )
        .child(cap_btn);

    let test_id = g_name.clone();
    let unpin_id = g_name.clone();
    let copy_now = g.now.clone();
    let edit_id = g_name.clone();
    let has_now = !g.now.is_empty();
    let can_custom = !status.library.busy;

    nsh_base::context_menu()
        .trigger(keycap)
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
}

fn group_board(
    i: Inputs,
    source: GroupSource,
    running: bool,
    status: Arc<clashlite::service::Status>,
) -> impl IntoElement {
    let gt = &t().groups;
    let snapshot = Arc::clone(source.snapshot());
    let g = source.group();
    let g_name = g.name.clone();
    let has_members = !g.members.is_empty();
    let can_test = running && has_members && g.kind != gt.all_kind;
    let testing_this = status.delay_group.as_ref() == Some(&g.name);
    let tile_edge = tone(0x3c424b, 0xdfe3e9);

    let search_box = {
        let g_name = g_name.clone();
        dynamic(move || {
            let focus_rev = i.proxy_search_focus.get();
            let auto_focus = i.proxy_search_open.get();
            let q_get = g_name.clone();
            let q_set = g_name.clone();
            let q_esc = g_name.clone();
            let q_clear_check = g_name.clone();
            let q_clear_run = g_name.clone();
            view()
                .flex_1()
                .min_w(px(160.))
                .flex_row()
                .items_center()
                .gap(px(8.))
                .px(px(11.))
                .h(px(32.))
                .rounded(px(CONTROL_RADIUS))
                .border_1()
                .border_color(tile_edge)
                .bg(surface())
                .child(symbol(SEARCH, 15., muted()))
                .child(
                    nsh_base::input()
                        .key(format!("proxy-node-search-{g_name}-{focus_rev}"))
                        .test_id("proxy-node-search")
                        .auto_focus(auto_focus)
                        .select_text_on_focus(auto_focus)
                        .value(move || {
                            i.group_queries
                                .get()
                                .get(&q_get)
                                .cloned()
                                .unwrap_or_default()
                        })
                        .on_change(move |v: &str| {
                            set_map_value(i.group_queries, &q_set, v.to_owned())
                        })
                        .on_key_press(move |k: &str| {
                            if k == "Escape" {
                                set_map_value(i.group_queries, &q_esc, String::new());
                                i.proxy_search_open.set(false);
                            }
                        })
                        .placeholder(gt.search_nodes_proto)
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
                }))
        })
    };

    let fav_btn = {
        let name = g_name.clone();
        dynamic(move || {
            let only_fav = i.group_only_favorites.get().contains(&name);
            let id = name.clone();
            toolset_icon_button(
                if only_fav { STAR_FILLED } else { STAR },
                gt.only_favorites,
                only_fav,
                false,
                true,
                false,
                move || toggle(i.group_only_favorites, &id),
            )
            .test_id("proxy-filter-fav")
        })
    };

    let sort_btn = {
        let name = g_name.clone();
        dynamic(move || {
            let by_delay = i.group_sort.get().contains(&name);
            let id = name.clone();
            toolset_icon_button(
                SORT,
                if by_delay {
                    gt.sort_default
                } else {
                    gt.sort_delay
                },
                by_delay,
                false,
                true,
                false,
                move || toggle(i.group_sort, &id),
            )
            .test_id("proxy-filter-sort")
        })
    };

    let hide_btn = {
        let name = g_name.clone();
        dynamic(move || {
            let hide = i.group_hide_timeouts.get().contains(&name);
            let id = name.clone();
            toolset_icon_button(
                if hide { EYE } else { EYE_OFF },
                if hide {
                    gt.show_timeouts
                } else {
                    gt.hide_timeouts
                },
                hide,
                false,
                true,
                false,
                move || toggle(i.group_hide_timeouts, &id),
            )
            .test_id("proxy-filter-hide")
        })
    };

    let test_btn = {
        let id = g_name.clone();
        if testing_this {
            toolset_icon_button(LOADER, gt.cancel_delay, true, true, true, true, || {
                session::send(Message::Proxy(Request::CancelDelay))
            })
            .test_id("proxy-test-delay")
        } else {
            toolset_icon_button(
                ZAP,
                gt.test_delay,
                false,
                true,
                can_test && !status.testing(),
                false,
                move || session::send(Message::Proxy(Request::Delay(id.clone()))),
            )
            .test_id("proxy-test-delay")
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

    let toolbar = view()
        .flex_row()
        .items_center()
        .gap(px(10.))
        .child(search_box)
        .when_some(unpin_btn, |v, b| v.child(b))
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(6.))
                .child(fav_btn)
                .child(sort_btn)
                .child(hide_btn)
                .child(view().w(px(1.)).h(px(17.)).bg(edge()).mx(px(3.)))
                .child(test_btn),
        );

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
        let (_servers, regions) = group_regions(g, &snapshot.nodes);
        let region = i
            .group_regions
            .get()
            .get(&g.name)
            .filter(|r| regions.iter().any(|(code, _)| code == *r))
            .cloned();

        let mut members = filtered_members(
            g,
            &snapshot.nodes,
            "",
            &group_q,
            hide,
            only_fav.then_some(&status.favorites),
            region.as_deref(),
            by_delay,
        );
        let total_filtered = members.len();
        let any_filter = !group_q.is_empty() || hide || only_fav || region.is_some();

        let region_pill = |label: String, active: bool, press: Box<dyn Fn()>| {
            let idle_bg = tone(0x2d3239, 0xebedf1);
            let hover_bg = edge();
            let b = button()
                .on_press(press)
                .h(px(26.))
                .min_w(px(43.))
                .px(px(10.))
                .rounded(px(CHIP_RADIUS))
                .items_center()
                .justify_center()
                .text_size(px(12.))
                .bg(if active { ink() } else { idle_bg })
                .text_color(if active { surface() } else { muted() })
                .cursor_pointer()
                .transition()
                .duration(MOTION_FAST)
                .child(text(label).font_weight(if active {
                    FontWeight::MEDIUM
                } else {
                    FontWeight::NORMAL
                }));
            if active {
                pressable(b)
            } else {
                pressable(b).hover(move |s| s.bg(hover_bg).text_color(ink()))
            }
        };

        let mut body = view().gap(px(10.));

        if regions.len() > 1 {
            let g_all = g.name.clone();
            let mut places = view()
                .test_id("proxy-region-bar")
                .flex_row()
                .items_center()
                .gap(px(6.))
                .child(region_pill(
                    gt.all_regions.to_owned(),
                    region.is_none(),
                    Box::new(move || set_map_value(i.group_regions, &g_all, String::new())),
                ));
            for (code, _n) in regions {
                let active = region.as_deref() == Some(code.as_str());
                let label = region_pill_label(&code);
                let g_pick = g.name.clone();
                places = places.child(region_pill(
                    label,
                    active,
                    Box::new(move || {
                        set_map_value(
                            i.group_regions,
                            &g_pick,
                            if active { String::new() } else { code.clone() },
                        )
                    }),
                ));
            }
            body = body.child(scroll().horizontal().w_full().child(places));
        }

        let more = members.len() > cols * 10;
        let expanded = all.contains(&g.name);
        if !expanded {
            members.truncate(cols * 10);
        }

        if members.is_empty() {
            let clear_name = g.name.clone();
            body = body.child(
                view()
                    .w_full()
                    .items_center()
                    .justify_center()
                    .py(px(36.))
                    .gap(px(10.))
                    .child(subtle(if any_filter { gt.no_match } else { gt.no_nodes }))
                    .when(any_filter, |v| {
                        v.child(compact(gt.clear_filters, true, move || {
                            set_map_value(i.group_queries, &clear_name, String::new());
                            set_map_value(i.group_regions, &clear_name, String::new());
                            set_remove(i.group_hide_timeouts, &clear_name);
                            set_remove(i.group_only_favorites, &clear_name);
                        }))
                    }),
            );
        } else {
            let mut grid = view().gap(px(8.));
            for chunk in members.chunks(cols) {
                let mut row = view().flex_row().gap(px(8.));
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
                grid = grid.child(row);
            }
            body = body.child(grid);
        }

        if more {
            let name = g.name.clone();
            body = body.child(compact(
                if expanded { gt.collapse } else { gt.expand },
                true,
                move || toggle(i.more, &name),
            ));
        }

        let now_flag = node_flag(&g.now, snapshot.nodes.get(&g.now).map(|v| v.kind.as_str()));
        let clear_for_now = g.name.clone();
        let footer = view().mt(px(4.)).child(divider()).child(
            view()
                .flex_row()
                .items_center()
                .gap(px(8.))
                .h(px(40.))
                .when(!g.now.is_empty(), |v| {
                    let shown_now = if now_flag.is_some() {
                        without_flag(&g.now).to_owned()
                    } else {
                        g.now.clone()
                    };
                    v.child(text(gt.current_node).text_size(px(12.)).text_color(muted()))
                        .child(
                            button()
                                .flex_row()
                                .items_center()
                                .gap(px(5.))
                                .h(px(26.))
                                .px(px(8.))
                                .rounded(px(CHIP_RADIUS))
                                .bg(selected_fill())
                                .text_color(accent())
                                .cursor_pointer()
                                .transition()
                                .duration(MOTION_FAST)
                                .on_press(move || {
                                    set_map_value(i.group_queries, &clear_for_now, String::new());
                                    set_map_value(i.group_regions, &clear_for_now, String::new());
                                    set_remove(i.group_hide_timeouts, &clear_for_now);
                                    set_remove(i.group_only_favorites, &clear_for_now);
                                })
                                .when_some(now_flag, |b, f| b.child(emoji(f, 12.)))
                                .child(
                                    text(shown_now)
                                        .text_size(px(12.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .number_of_lines(1),
                                ),
                        )
                })
                .child(view().flex_1())
                .child(
                    text(gt.nodes_ratio(total_filtered, g.members.len()))
                        .text_size(px(12.))
                        .text_color(muted()),
                ),
        );

        body.child(footer)
    });

    view().gap(px(10.)).child(toolbar).child(body)
}
