use super::*;
use crate::ui::regions::{node_flag, node_region, without_flag};
use clashlite::proxy::{Group, Node, ProxyMode, Request, Snapshot};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

mod model;
mod node_card;
mod region_bar;

use model::{
    SearchIndexCache, effective_delay, effective_delay_indexed, filtered_members_indexed,
    format_delay, group_index, group_kind_label, group_regions,
};
pub(in crate::ui) use model::{node_columns, node_rows};
use node_card::{
    ctx_menu_item, ctx_separator, direct_mode_view, no_subscription, node, node_detail_dialog,
    node_row, providers_card,
};

const ICON_LAYOUT_GRID: &str = r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect width="7" height="7" x="3" y="3" rx="1"/><rect width="7" height="7" x="14" y="3" rx="1"/><rect width="7" height="7" x="14" y="14" rx="1"/><rect width="7" height="7" x="3" y="14" rx="1"/></svg>"#;
const ICON_LAYOUT_LIST: &str = r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><line x1="8" x2="21" y1="6" y2="6"/><line x1="8" x2="21" y1="12" y2="12"/><line x1="8" x2="21" y1="18" y2="18"/><line x1="3" x2="3.01" y1="6" y2="6"/><line x1="3" x2="3.01" y1="12" y2="12"/><line x1="3" x2="3.01" y1="18" y2="18"/></svg>"#;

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
        if matches!(result, nsh_core::element::ClipboardWrite::Failed) {
            i.notify_error(t().files.copy_failed);
        } else {
            i.notify_info(t().groups.copied);
        }
    });
}
fn mode_icon(mode: ProxyMode) -> &'static str {
    match mode {
        ProxyMode::Rule => ROUTE,
        ProxyMode::Global => EARTH,
        ProxyMode::Direct => ARROW_RIGHT,
    }
}

/// Persistent reactive mode switcher for the proxy groups header. Keeping the
/// pill and segment buttons mounted across mode changes lets NSH's GPU spring
/// animate smoothly between Rule, Global, and Direct without remounting.
fn mode_tabs_reactive(
    mode_sig: Signal<ProxyMode>,
    running_sig: Signal<bool>,
) -> impl IntoElement + use<> {
    let seg_h = BTN_H - 6.;
    let widths: [f32; 3] =
        ProxyMode::ALL.map(|m| segment_width(m.label(), true, SegmentSize::Default));
    let row_w: f32 = widths.iter().sum::<f32>() + (widths.len().saturating_sub(1) as f32) * 2.;
    let bar_w = row_w + 6.;
    let pill_metrics = move |mode: ProxyMode| -> (f32, f32) {
        let idx = ProxyMode::ALL.iter().position(|&m| m == mode).unwrap_or(0);
        let left: f32 = 2. + widths[..idx].iter().sum::<f32>() + (idx as f32) * 2.;
        (left, widths[idx])
    };

    let mut row = view().flex_row().items_center().gap(px(2.));
    for (idx, m) in ProxyMode::ALL.into_iter().enumerate() {
        let w = widths[idx];
        let id = match m {
            ProxyMode::Rule => "proxy-mode-rule",
            ProxyMode::Global => "proxy-mode-global",
            ProxyMode::Direct => "proxy-mode-direct",
        };
        let icon = view().child(dynamic(move || {
            let active = mode_sig.get() == m;
            let running = running_sig.get();
            let color = if active && running {
                on_primary()
            } else if active {
                accent()
            } else {
                muted()
            };
            symbol(mode_icon(m), 15., color)
        }));
        let hover = hover_fill();
        let b = button()
            .test_id(id)
            .disabled(move || !running_sig.get())
            .on_press(move || session::send(Message::Proxy(Request::Mode(m))))
            .w(px(w))
            .h(px(seg_h))
            .items_center()
            .justify_center()
            .rounded(px(PILL_RADIUS))
            .text_size(px(TEXT_SMALL))
            .transition_colors()
            .duration(MOTION_CONTROL)
            .flex_row()
            .gap(px(6.))
            .cursor_pointer()
            .opacity(move || {
                if running_sig.get() {
                    1.
                } else {
                    DISABLED_OPACITY
                }
            })
            .text_color(move || {
                let active = mode_sig.get() == m;
                let running = running_sig.get();
                if active && running {
                    on_primary()
                } else if active {
                    accent()
                } else {
                    muted()
                }
            })
            .hover(move |s| {
                if running_sig.get_untracked() && mode_sig.get_untracked() != m {
                    s.bg(hover).text_color(ink())
                } else {
                    s
                }
            })
            .active(|s| s.scale(PRESSED_SCALE))
            .child(icon)
            .child(dynamic(move || {
                text(m.label())
                    .number_of_lines(1)
                    .font_weight(if mode_sig.get() == m {
                        crate::ui::components::weight_semibold()
                    } else {
                        crate::ui::components::weight_medium()
                    })
            }));
        row = row.child(b);
    }

    let pill = view()
        .key("pill")
        .absolute()
        .top(px(2.))
        .left(px(0.))
        .h(px(seg_h))
        .w(move || px(pill_metrics(mode_sig.get()).1))
        .rounded(px(PILL_RADIUS))
        .bg(move || {
            if running_sig.get() {
                primary_fill()
            } else {
                selected_fill()
            }
        })
        .pointer_events(PointerEvents::None)
        .transition()
        .ease_spring(pill_spring())
        .translate_x(move || px(pill_metrics(mode_sig.get()).0));

    view()
        .key("proxy-mode-pill")
        .test_id("proxy-mode-tabs")
        .flex_row()
        .flex_shrink(0.)
        .w(px(bar_w))
        .max_w_full()
        .min_w(px(0.))
        .items_center()
        .p(px(2.))
        .rounded(px(PILL_RADIUS))
        .bg(control())
        .border_1()
        .border_color(edge())
        .child(pill)
        .child(row)
}

/// Prominent home outbound mode switcher using the shared `SegmentSize::Large` pill bar.
pub(in crate::ui) fn mode_bar_wide(mode: ProxyMode, running: bool) -> impl IntoElement + use<> {
    home_segmented(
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
                            on_primary()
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
    if cfg!(target_os = "android") {
        return icon_button(
            icon,
            36.,
            17.,
            enabled,
            false,
            false,
            label.to_owned(),
            press,
        )
        .bg(control())
        .border_1()
        .border_color(edge())
        .rounded(px(CONTROL_RADIUS));
    }
    chip_action(label, Some(icon), false, enabled, press)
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
    let glyph = svg(cached_svg(icon))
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
    icon_button(WIN_CLOSE, 24., 12., true, false, false, label, press).tooltip(icon_tooltip(label))
}

pub(in crate::ui) fn header_controls(i: Inputs, rev: Signal<u64>) -> impl IntoElement {
    // Split tools and mode tabs into separate dynamic slots so toggling Direct
    // mode never shifts or remounts the sliding segmented pill control.
    let tools = dynamic(move || {
        let _ = rev.get();
        let _ = i.locale_rev.get();
        let status = session::status();
        if status.yaml.is_empty() {
            return view();
        }
        let running = status.phase == Phase::Running;
        let snapshot = session::groups().unwrap_or_default();
        let mode = if running { status.mode } else { snapshot.mode };
        if mode == ProxyMode::Direct {
            return view();
        }
        let chain_count = custom::chain_count();
        let group_count = custom::group_count();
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
        let tools = view()
            .flex_row()
            .items_center()
            .gap(px(4.))
            .mr(px(if cfg!(target_os = "android") { 0. } else { 12. }));
        #[cfg(target_os = "android")]
        let tools = tools.when(i.mobile_width.get() >= 350., |row| {
            let grid = i.node_grid.get();
            let shape=if grid {
                    r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8"><rect x="3" y="4" width="18" height="6" rx="2"/><rect x="3" y="14" width="18" height="6" rx="2"/></svg>"#
                } else {
                    r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8"><rect x="3" y="3" width="7" height="7" rx="2"/><rect x="14" y="3" width="7" height="7" rx="2"/><rect x="3" y="14" width="7" height="7" rx="2"/><rect x="14" y="14" width="7" height="7" rx="2"/></svg>"#
                };

            row.child(header_tool_button(shape, t().groups.toggle_grid, true, move || {
                let Some(dir) = clashlite::platform::android::data_dir() else {
                    i.notify_error(t().shell.save_failed);
                    return;
                };
                let file = dir.join("node-grid");
                let result = if grid { std::fs::remove_file(file) } else { std::fs::write(file,b"1") };
                if result.is_ok() { i.node_grid.set(!grid); } else { i.notify_error(t().shell.save_failed); }
            }).test_id("proxy-layout-btn"))
        });
        if !has_active_profile(&status) {
            return tools;
        }
        tools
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
            )
    });
    let read_header_state = || {
        let status = session::status();
        let has_yaml = !status.yaml.is_empty();
        let running = status.phase == Phase::Running;
        let mode = if !has_yaml {
            ProxyMode::Rule
        } else if running {
            status.mode
        } else {
            session::groups().map_or(status.mode, |g| g.mode)
        };
        (has_yaml, running, mode)
    };
    let (init_yaml, init_running, init_mode) = read_header_state();
    let has_yaml_sig = signal(init_yaml);
    let running_sig = signal(init_running);
    let mode_sig = signal(init_mode);
    effect(move || {
        let _ = rev.get();
        let (has_yaml, running, mode) = read_header_state();
        if has_yaml_sig.get_untracked() != has_yaml {
            has_yaml_sig.set(has_yaml);
        }
        if running_sig.get_untracked() != running {
            running_sig.set(running);
        }
        if mode_sig.get_untracked() != mode {
            mode_sig.set(mode);
        }
    });
    let tabs = dynamic(move || {
        let _ = i.locale_rev.get();
        if !has_yaml_sig.get() {
            return view().into_element();
        }
        if cfg!(target_os = "android") {
            let mode = mode_sig.get();
            let running = running_sig.get();
            #[cfg(target_os = "android")]
            let show_icons = i.mobile_width.get() >= 370.;
            #[cfg(not(target_os = "android"))]
            let show_icons = true;
            return sliding_segmented(
                "mobile-proxy-modes",
                ProxyMode::ALL
                    .into_iter()
                    .map(|m| {
                        SegmentSpec::new(m.label(), m == mode, running, move || {
                            session::send(Message::Proxy(Request::Mode(m)))
                        })
                        .icon(show_icons.then(|| {
                            symbol(
                                mode_icon(m),
                                14.,
                                if m == mode && running {
                                    on_primary()
                                } else {
                                    muted()
                                },
                            )
                            .into_element()
                        }))
                    })
                    .collect(),
            )
            .into_element();
        }
        mode_tabs_reactive(mode_sig, running_sig).into_element()
    });
    if cfg!(target_os = "android") {
        view()
            .w_full()
            .flex_row()
            .items_center()
            .justify_between()
            .gap_2()
            .child(view().flex_1().min_w(px(0.)).child(tabs))
            .child(tools)
    } else {
        view()
            .flex_row()
            .flex_wrap()
            .items_center()
            .child(tools)
            .child(tabs)
    }
}

fn has_active_profile(status: &clashlite::service::Status) -> bool {
    status.library.cards.iter().any(|card| card.active)
}

fn proxy_management_modal(i: Inputs) -> impl IntoElement {
    dynamic(move || {
        let Some(kind) = i.proxy_modal.get() else {
            return view().into_element();
        };
        let close = move || i.proxy_modal.set(None);
        if kind == 0 {
            return custom::chains_modal(i, close).into_element();
        }
        custom::groups_modal(i, close).into_element()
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

// On Android propagate the bounded height from the page down to the node list.
// Desktop uses the outer scroll view and keeps its expandable grid.
fn board_frame() -> View {
    board_frame_for(cfg!(target_os = "android"))
}

fn board_frame_for(mobile: bool) -> View {
    view().when(mobile, |v| v.flex_1().min_h(px(0.)).w_full())
}

fn empty_node_board(mobile: bool, running: bool) -> AnyElement {
    let empty = card(subtle(t().groups.none));
    if mobile {
        scroll()
            .flex_1()
            .w_full()
            .child(node_card::mobile_provider_list(
                view().w_full().child(empty),
                running,
            ))
            .into_element()
    } else {
        empty.into_element()
    }
}

pub(in crate::ui) fn proxies(i: Inputs, page: Signal<Page>) -> impl IntoElement {
    let s = session::status();
    let running = s.phase == Phase::Running;
    let snapshot = session::groups().unwrap_or_default();
    let mode = if running { s.mode } else { snapshot.mode };
    let gt = &t().groups;

    if s.yaml.is_empty() {
        let empty = view().gap_4().child(no_subscription(page));
        #[cfg(target_os = "android")]
        let empty = board_frame().child(scroll().flex_1().child(empty));
        return empty;
    }

    if mode == ProxyMode::Direct {
        let direct = direct_mode_view(running);
        #[cfg(target_os = "android")]
        let direct = scroll().flex_1().child(direct);
        return board_frame()
            .gap_3()
            .when(cfg!(target_os = "android"), |v| {
                v.child(header_controls(i, i.proxy_rev))
            })
            .child(direct)
            .child(proxy_management_modal(i));
    }

    // Empty modal hosts must not add layout gaps after the pinned footer.
    let mut out = board_frame()
        .when(!cfg!(target_os = "android"), |v| v.gap_3())
        .when(cfg!(target_os = "android"), |v| {
            v.child(view().mb_3().child(header_controls(i, i.proxy_rev)))
        });
    let alert = |message: String| {
        view()
            .when(cfg!(target_os = "android"), |v| v.mb_3())
            .flex_row()
            .items_center()
            .gap_3()
            .px_3()
            .py_2()
            .rounded(px(CONTROL_RADIUS))
            .bg(with_alpha(danger_color(), 22))
            .child(view().flex_1().child(warning(message)))
    };
    if let Some(error) = session::provider_progress().error {
        out = out.child(alert(error).child(compact(gt.reload, true, session::reload_providers)));
    }
    if let Some(e) = session::error() {
        let stale = session::groups_stale();
        let banner = if stale { gt.stale(e) } else { e };
        out = out.child(alert(banner).when(stale, |v| {
            v.child(compact(t().common.refresh, true, || refresh(Page::Proxy)))
        }));
    }

    #[cfg(target_os = "android")]
    let mobile_grid = Some((i.node_grid, i.mobile_width));
    #[cfg(not(target_os = "android"))]
    let mobile_grid = None;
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

    let sources = (running && !cfg!(target_os = "android"))
        .then(providers_card)
        .flatten();
    // Keep one shared reactive pair for delay progress so 200ms ticks update
    // only each card's latency/spinner badge and the toolbar test button
    // without tearing down the scroll view, search box, or context menus.
    let delay_snap = signal_with(
        Arc::clone(&snapshot),
        nsh_core::element::reactive::SignalEquals::Never,
    );
    let delay_flags = signal((s.delay_group.clone(), s.delay_node.clone()));
    let delay_settle_rev = signal(0u64);
    let was_testing = stored(s.testing());
    effect(move || {
        let _ = i.proxy_delay_rev.get();
        if let Some(next) = session::groups() {
            delay_snap.set(next);
        }
        let st = session::status();
        let now_testing = st.testing();
        let flags = (st.delay_group.clone(), st.delay_node.clone());
        if delay_flags.get_untracked() != flags {
            delay_flags.set(flags);
        }
        if was_testing.replace(now_testing) && !now_testing {
            delay_settle_rev.set(delay_settle_rev.get_untracked().wrapping_add(1));
        }
    });
    let detail = node_detail_dialog(i, delay_snap, delay_flags, running);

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

        // Column count comes from the shell breakpoint signal (same effective
        // content width); no page-local on_layout needed here.
        return out
            .child(
                board_frame().child(match global_source {
                    Some(source) => group_board(
                        i,
                        source,
                        mobile_grid,
                        s.clone(),
                        delay_snap,
                        delay_flags,
                        delay_settle_rev,
                    )
                    .into_element(),
                    None => empty_node_board(mobile_grid.is_some(), running),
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

    out.child(board_frame().child(dynamic(move || {
        if group_sources.is_empty() {
            return empty_node_board(mobile_grid.is_some(), running);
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
            .gap(px(8.))
            .pt(px(2.))
            .pb(px(6.));
        let mobile = cfg!(target_os = "android");
        let total = group_sources
            .iter()
            .map(|src| group_button_width(&src.group().name))
            .sum::<f32>()
            + 8. * group_sources.len().saturating_sub(1) as f32;
        #[cfg(target_os = "android")]
        let scrollable = total > i.mobile_width.get() - 40.;
        #[cfg(not(target_os = "android"))]
        let scrollable = {
            let _ = total;
            group_sources.len() > 5
        };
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
        let keycaps: AnyElement = if mobile && scrollable {
            horizontal_choices(keycap_row.w(px(total)).flex_shrink(0.), total, backdrop())
                .into_element()
        } else if scrollable {
            scroll()
                .horizontal()
                .w_full()
                .child(keycap_row)
                .into_element()
        } else {
            keycap_row.w_full().into_element()
        };

        board_frame()
            .gap(px(6.))
            .child(keycaps)
            .child(group_board(
                i,
                active_source,
                mobile_grid,
                s.clone(),
                delay_snap,
                delay_flags,
                delay_settle_rev,
            ))
            .into_element()
    })))
    .when_some(sources, |v, c| v.child(c))
    .child(proxy_management_modal(i))
    .child(detail)
}

fn group_button_width(name: &str) -> f32 {
    (name
        .chars()
        .map(|c| {
            if c.is_ascii() {
                8.5
            } else if c as u32 > 0xffff {
                19.
            } else {
                14.
            }
        })
        .sum::<f32>()
        + 50.)
        .clamp(104., 240.)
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

    let (rec_edge, stamp, recess) = if cfg!(target_os = "android") {
        (selected_edge(), accent(), selected_fill())
    } else {
        (rec_edge, stamp, recess)
    };
    let select_name = g_name.clone();
    let icon_markup = group_keycap_icon(g);
    let cap_btn = button()
        .test_id(&format!("proxy-keycap-{idx}"))
        .w_full()
        .h(px(38.))
        .justify_center()
        .rounded(px(SUBCARD_RADIUS))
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
                .h_full()
                .gap(px(8.))
                .px(px(12.))
                .min_w(px(0.))
                .child(symbol(
                    icon_markup,
                    16.,
                    if chosen { stamp } else { muted() },
                ))
                .child(
                    text(g.name.clone())
                        .when(cfg!(target_os = "android"), |v| {
                            v.min_w(px(0.)).flex_shrink(1.)
                        })
                        .number_of_lines(1)
                        .text_size(px(TEXT_BODY))
                        .font_weight(if chosen {
                            FontWeight::MEDIUM
                        } else {
                            crate::ui::components::weight_medium()
                        }),
                ),
        );

    let keycap = view()
        .h(px(41.))
        .when(scrollable && !cfg!(target_os = "android"), |v| {
            v.min_w(px(128.)).flex_shrink(0.)
        })
        .when(scrollable && cfg!(target_os = "android"), |v| {
            v.w(px(group_button_width(&g.name)))
                .flex_shrink(0.)
                .overflow_hidden()
        })
        .when(!scrollable, |v| {
            v.flex_1().min_w(px(if cfg!(target_os = "android") {
                group_button_width(&g.name)
            } else {
                104.
            }))
        })
        // Bottom ~2px solid keycap thickness layer underneath the cap face.
        .child(
            view()
                .absolute()
                .left(px(0.))
                .right(px(0.))
                .top(px(3.))
                .bottom(px(0.))
                .rounded(px(SUBCARD_RADIUS))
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
    let can_custom = !status.library.busy && has_active_profile(&status);

    nsh_base::context_menu()
        .margin(px(8.))
        .trigger(keycap)
        .popup_style(|s| menu_popup_style(s, 168., CONTROL_RADIUS, 4., false))
        .popup_starting_style(|s| menu_starting_style(s, false))
        .popup_ending_style(|s| menu_ending_style(s, false))
        .child(ctx_menu_item(
            "group-menu-test-delay",
            gt.test_delay,
            can_test && !status.testing(),
            move || session::send(Message::Proxy(Request::Delay(test_id.clone()))),
        ))
        .when(g.fixed && running, |m| {
            m.child(ctx_menu_item(
                "group-menu-unpin",
                gt.unpin,
                true,
                move || session::send(Message::Proxy(Request::Unpin(unpin_id.clone()))),
            ))
        })
        .child(ctx_separator())
        .when(has_now, |m| {
            m.child(ctx_menu_item(
                "group-menu-copy-current-node",
                gt.copy_current_node,
                true,
                move || copy_node_name(i, copy_now.clone()),
            ))
        })
        .child(ctx_menu_item(
            "group-menu-new-group",
            t().custom.new_group,
            can_custom,
            move || {
                i.proxy_modal.set(Some(1));
                custom::new_group(i, None)
            },
        ))
        .child(ctx_menu_item(
            "group-menu-new-chain",
            t().custom.new_chain,
            can_custom,
            move || {
                i.proxy_modal.set(Some(0));
                custom::new_chain(i)
            },
        ))
        .when(is_custom, |m| {
            m.child(ctx_menu_item(
                "group-menu-edit",
                t().common.edit,
                can_custom,
                move || {
                    i.proxy_modal.set(Some(1));
                    custom::edit_group(i, &edit_id)
                },
            ))
        })
}

// Each board owns a fixed group. Keep only a weak reference so an old
// delay snapshot cannot keep its node map alive between searches.
#[derive(Default)]
struct RegionsCache {
    snapshot: std::sync::Weak<Snapshot>,
    counts: Vec<(String, usize)>,
}

impl RegionsCache {
    fn get(&mut self, snapshot: &Arc<Snapshot>, group: &Group) -> &[(String, usize)] {
        let key = Arc::downgrade(snapshot);
        if !self.snapshot.ptr_eq(&key) {
            self.counts = group_regions(group, &snapshot.nodes).1;
            self.snapshot = key;
        }
        &self.counts
    }
}

#[test]
fn region_counts_follow_snapshot_changes_between_searches() {
    let group = Group {
        members: (0..1000).map(|i| format!("HK-{i:04}")).collect(),
        ..Default::default()
    };
    let mut snapshot = Arc::new(Snapshot {
        nodes: group
            .members
            .iter()
            .map(|name| {
                (
                    name.clone(),
                    clashlite::proxy::Node {
                        kind: "Shadowsocks".into(),
                        ..Default::default()
                    },
                )
            })
            .collect(),
        ..Default::default()
    });
    let mut cache = RegionsCache::default();
    let expected = group_regions(&group, &snapshot.nodes).1;
    assert!(!expected.is_empty());
    for _ in 0..50 {
        assert_eq!(cache.get(&snapshot, &group), expected);
    }
    Arc::make_mut(&mut snapshot).nodes.insert(
        group.members[0].clone(),
        clashlite::proxy::Node {
            kind: "Selector".into(),
            ..Default::default()
        },
    );
    let updated = group_regions(&group, &snapshot.nodes).1;
    assert_ne!(expected, updated);
    assert_eq!(cache.get(&snapshot, &group), updated);
}

fn group_board(
    i: Inputs,
    source: GroupSource,
    mobile_grid: Option<(Signal<bool>, Signal<f32>)>,
    status: Arc<clashlite::service::Status>,
    delay_snap: Signal<Arc<Snapshot>>,
    delay_flags: Signal<(Option<String>, Option<String>)>,
    delay_settle_rev: Signal<u64>,
) -> impl IntoElement {
    let running = status.phase == Phase::Running;
    let mobile = mobile_grid.is_some();
    let gt = &t().groups;
    let snapshot = Arc::clone(source.snapshot());
    let g = source.group();
    let g_name = g.name.clone();
    let has_members = !g.members.is_empty();
    let can_test = running && has_members && g.kind != gt.all_kind;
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
                .min_w(px(if mobile { 72. } else { 160. }))
                .flex_row()
                .items_center()
                .gap(px(8.))
                .px(px(12.))
                .h(px(32.))
                .rounded(px(CONTROL_RADIUS))
                .border_1()
                .border_color(tile_edge)
                .bg(surface())
                .child(symbol(SEARCH, 15., muted()))
                .child(
                    crate::ui::components::themed_input()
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

    let layout_btn = dynamic(move || {
        let list_view = i.node_list_view.get();
        toolset_icon_button(
            if list_view {
                ICON_LAYOUT_GRID
            } else {
                ICON_LAYOUT_LIST
            },
            if list_view {
                gt.view_cards
            } else {
                gt.view_list
            },
            list_view,
            false,
            true,
            false,
            move || {
                let next = !i.node_list_view.get_untracked();
                i.node_list_view.set(next);
                session::send(Message::Set(Change::NodeListView(next)));
            },
        )
        .test_id("proxy-layout-toggle")
    });

    let test_btn = {
        let name = g_name.clone();
        dynamic(move || {
            let (ref dg, ref dn) = delay_flags.get();
            let testing_this = dg.as_deref() == Some(name.as_str());
            let any_testing = dg.is_some() || dn.is_some();
            let id = name.clone();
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
                    can_test && !any_testing,
                    false,
                    move || session::send(Message::Proxy(Request::Delay(id.clone()))),
                )
                .test_id("proxy-test-delay")
            }
        })
    };

    let unpin_btn = (g.fixed && running).then(|| {
        let id = g_name.clone();
        chip_action(gt.unpin, Some(PIN), true, true, move || {
            session::send(Message::Proxy(Request::Unpin(id.clone())))
        })
    });

    let toolbar = view()
        .when(mobile, |v| v.flex_wrap())
        .flex_row()
        .items_center()
        .gap(px(12.))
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
                .when(!mobile, |v| v.child(layout_btn))
                .child(view().w(px(1.)).h(px(17.)).bg(edge()).mx(px(4.)))
                .child(test_btn),
        );

    let regions_cache = std::cell::RefCell::new(RegionsCache::default());
    let search_cache = std::cell::RefCell::new(SearchIndexCache::default());
    let region_state = region_bar::RegionBarState::new();
    let body = dynamic(move || {
        let g = source.group();
        let chains = custom::chain_names();
        let list_view = !mobile && i.node_list_view.get();
        let cols = match mobile_grid {
            Some((grid, width)) if grid.get() && width.get() >= 350. => 2,
            Some(_) => 1,
            None if list_view => 1,
            None => i.columns.get(),
        };
        let compact_grid = mobile && cols == 2;
        let all = i.more.get();
        let by_delay = i.group_sort.get().contains(&g.name);
        let hide = i.group_hide_timeouts.get().contains(&g.name);
        let only_fav = i.group_only_favorites.get().contains(&g.name);
        if by_delay || hide {
            let _ = delay_settle_rev.get();
        }
        let current_snap = if by_delay || hide {
            delay_snap.get_untracked()
        } else {
            Arc::clone(&snapshot)
        };
        let group_q = i
            .group_queries
            .get()
            .get(&g.name)
            .map(|s| s.trim().to_lowercase())
            .unwrap_or_default();
        let regions = regions_cache.borrow_mut().get(&current_snap, g).to_vec();
        let region = i
            .group_regions
            .get()
            .get(&g.name)
            .filter(|r| regions.iter().any(|(code, _)| code == *r))
            .cloned();

        let mut members = {
            let mut guard = search_cache.borrow_mut();
            let search_texts = guard.texts(&current_snap, g);
            filtered_members_indexed(
                g,
                &current_snap.nodes,
                search_texts,
                "",
                &group_q,
                hide,
                only_fav.then_some(&status.favorites),
                region.as_deref(),
                by_delay,
            )
        };
        let total_filtered = members.len();
        let any_filter = !group_q.is_empty() || hide || only_fav || region.is_some();

        let mut body = board_frame_for(mobile).gap(px(if mobile { 10. } else { 12. }));

        if regions.len() > 1 {
            body = body.child(region_bar::region_filter_bar(
                i,
                g.name.clone(),
                regions,
                region.clone(),
                region_state,
            ));
        }

        let page_limit = if list_view {
            (i.node_rows.get().max(2) * 3 / 2).max(4)
        } else {
            cols * i.node_rows.get().max(2)
        };
        let more = !mobile && members.len() > page_limit;
        let expanded = mobile || all.contains(&g.name);
        let mut grid_content = view().w_full();
        if !expanded {
            members.truncate(page_limit);
        }

        if members.is_empty() {
            let clear_name = g.name.clone();
            grid_content = grid_content.child(
                view()
                    .w_full()
                    .items_center()
                    .justify_center()
                    .py(px(36.))
                    .gap(px(12.))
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
        } else if expanded {
            // Expanded lists can hold thousands of cards: virtualize by row
            // so only rows near the viewport exist, reusing the enclosing
            // scroll view (`ListViewport::Parent`, as the rules page does).
            // Each list row is one visual row of `cols` cards at the fixed
            // 60px or 78px body, 2px border and 8px row gap.
            let names: std::rc::Rc<Vec<String>> =
                std::rc::Rc::new(members.iter().map(|n| (*n).clone()).collect());
            let row_source = source.clone();
            let row_status = Arc::clone(&status);
            let row_chains: std::rc::Rc<std::collections::HashSet<String>> =
                std::rc::Rc::new(chains);
            let row_count = names.len().div_ceil(cols);
            let key_names = std::rc::Rc::clone(&names);
            let list = nsh_core::element::list(row_count, move |at| {
                let names = std::rc::Rc::clone(&names);
                let row_source = row_source.clone();
                let row_status = Arc::clone(&row_status);
                let row_chains = std::rc::Rc::clone(&row_chains);
                dynamic(move || {
                    let start = at.index() * cols;
                    let Some(chunk) = names.get(start..(start + cols).min(names.len())) else {
                        return view().into_element();
                    };
                    let g = row_source.group();
                    if list_view {
                        let n = &chunk[0];
                        return view()
                            .pb(px(6.))
                            .child(node_row(
                                i,
                                g,
                                n,
                                row_source.snapshot(),
                                running,
                                &row_status,
                                row_chains.contains(n.as_str()),
                                delay_snap,
                                delay_flags,
                            ))
                            .into_element();
                    }
                    let mut row = view().flex_row().gap(px(8.)).pb(px(8.));
                    for n in chunk {
                        row = row.child(node(
                            i,
                            g,
                            n,
                            row_source.snapshot(),
                            running,
                            &row_status,
                            row_chains.contains(n.as_str()),
                            compact_grid,
                            delay_snap,
                            delay_flags,
                        ));
                    }
                    for _ in chunk.len()..cols {
                        row = row.child(view().flex_1());
                    }
                    row.into_element()
                })
            })
            .key_at(move |idx| key_names.get(idx * cols).cloned().unwrap_or_default())
            .viewport(nsh_core::ListViewport::Parent)
            .estimated_item_size(px(if list_view {
                48.
            } else if compact_grid {
                88.
            } else {
                70.
            }))
            .w_full();
            grid_content = grid_content.child(list);
        } else if list_view {
            let mut list_col = view().gap(px(6.));
            for n in members {
                list_col = list_col.child(node_row(
                    i,
                    g,
                    n,
                    &snapshot,
                    running,
                    &status,
                    chains.contains(n.as_str()),
                    delay_snap,
                    delay_flags,
                ));
            }
            grid_content = grid_content.child(list_col);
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
                        compact_grid,
                        delay_snap,
                        delay_flags,
                    ));
                }
                for _ in chunk.len()..cols {
                    row = row.child(view().flex_1());
                }
                grid = grid.child(row);
            }
            grid_content = grid_content.child(grid);
        }

        if mobile {
            let grid_content = node_card::mobile_provider_list(grid_content, running);
            // Reset scroll only for a new result set, never for a delay refresh.
            let list_key = format!(
                "node-list:{:?}",
                (&g.name, &group_q, &region, hide, only_fav, by_delay, cols)
            );
            body = body.child(
                scroll()
                    .key(list_key)
                    .test_id("proxy-scroll")
                    .flex_1()
                    .min_h(px(0.))
                    .w_full()
                    .scrollbar(true)
                    .child(grid_content),
            );
        } else {
            body = body.child(grid_content);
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
        let footer = view()
            .test_id("node-list-footer")
            .when(mobile, |v| v.w_full().flex_shrink(0.))
            .when(!mobile, |v| v.mt(px(4.)))
            .child(divider())
            .child(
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
                        v.child(
                            text(gt.current_node)
                                .text_size(px(TEXT_SMALL))
                                .text_color(muted()),
                        )
                        .child(
                            button()
                                .flex_row()
                                .items_center()
                                .gap(px(4.))
                                .h(px(26.))
                                .when(mobile, |b| {
                                    b.min_w(px(0.)).flex_shrink(1.).overflow_hidden()
                                })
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
                                        .min_w(px(0.))
                                        .text_size(px(TEXT_SMALL))
                                        .font_weight(FontWeight::MEDIUM)
                                        .number_of_lines(1),
                                ),
                        )
                    })
                    .child(view().flex_1())
                    .child(
                        text(gt.nodes_ratio(total_filtered, g.members.len()))
                            .text_size(px(TEXT_SMALL))
                            .text_color(muted()),
                    ),
            );

        body.child(footer)
    });

    board_frame_for(mobile)
        .gap(px(12.))
        .child(toolbar)
        .child(body)
}

#[test]
fn mobile_grid_keeps_footer_and_last_row_reachable_at_both_sizes() {
    use crate::ui::tests::{install_demo_session, preview_session};
    use clashlite::proxy::Node;
    let _guard = preview_session();
    install_demo_session();
    for (ms, expected) in [
        (0, danger_color()),
        (1, mint()),
        (99, mint()),
        (100, accent()),
        (299, accent()),
        (300, warn_color()),
        (500, warn_color()),
        (501, danger_color()),
    ] {
        assert!(latency(ms) == expected, "delay {ms}");
    }
    let old = session::groups();
    let (tx, rx) = std::sync::mpsc::channel();
    session::bind_commands(tx);
    #[component]
    fn GridPreview() -> impl IntoElement {
        let i = Inputs::new();
        let grid = signal(false);
        let s = session::groups().unwrap();
        let snap = signal_with(s.clone(), nsh_core::element::reactive::SignalEquals::Never);
        let flags = signal((None, None));
        let status = Arc::new(clashlite::service::Status {
            phase: Phase::Running,
            ..Default::default()
        });
        view()
            .h_full()
            .w_full()
            .child(action("grid", true, move || {
                grid.set(!grid.get_untracked())
            }))
            .child(group_board(
                i,
                GroupSource::Indexed(s, 0),
                Some((grid, signal(360.))),
                status,
                snap,
                flags,
                signal(0),
            ))
    }
    for count in [120, 1200] {
        let names: Vec<_> = (0..count).map(|n| format!("fixture-{n:04}")).collect();
        let last = names.last().unwrap().clone();
        let nodes = names
            .iter()
            .enumerate()
            .map(|(index, n)| {
                (
                    n.clone(),
                    Node {
                        kind: "ss".into(),
                        udp: true,
                        delay: Some([0, 15, 201, 500][index % 4]),
                    },
                )
            })
            .collect();
        let group = Group {
            name: "Fixture".into(),
            kind: "Selector".into(),
            now: names[1].clone(),
            members: names,
            fixed: false,
        };
        session::note_groups(Ok(Snapshot {
            groups: vec![group],
            nodes,
            ..Default::default()
        }));
        let config = nsh_engine::EngineConfig {
            viewport: nsh_core::Size::new(px(360.), px(680.)),
            ui_sets: vec![crate::ui::widget_registry()],
            ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<GridPreview>())
        };
        let mut app = nsh_testing::Headless::start(config).unwrap();
        let bounds = |app: &nsh_testing::Headless, id: &str| {
            app.screen().layout(id).unwrap().unwrap().bounds
        };
        for (step, grid) in [false, true, false].into_iter().enumerate() {
            if step != 0 {
                app.press("grid").unwrap();
            }
            app.wait_for("fixture-0000").unwrap();
            assert!(!app.shows(&last));
            let a = bounds(&app, "fixture-0000");
            let b = bounds(&app, "fixture-0002");
            assert_eq!(
                (a.origin.y.0 - b.origin.y.0).abs() < 100.,
                grid,
                "{a:?} {b:?}"
            );
            let footer = bounds(&app, "id:node-list-footer");
            let ratio = t().groups.nodes_ratio(count, count);
            app.wait_for(&ratio).unwrap();
            assert!(footer.origin.y.0 + footer.size.height.0 <= 681.);
            // Exercise a small drag, then jump to the end without simulating
            // thousands of 10-point drag frames in debug builds.
            app.scroll("id:proxy-scroll", px(30.)).unwrap();
            app.wheel(
                "id:proxy-scroll",
                nsh_core::Point::new(px(0.), px(150_000.)),
            )
            .unwrap();
            app.wait_for(&last).unwrap();
            let end = bounds(&app, &last);
            assert!(
                end.origin.y.0 + end.size.height.0 <= footer.origin.y.0,
                "{end:?} / {footer:?}"
            );
            assert_eq!(footer, bounds(&app, "id:node-list-footer"));
            app.wait_for(t().groups.current_node).unwrap();
            app.press(&last).unwrap();
            assert!(
                rx.try_iter()
                    .any(|m| matches!(m, Message::Proxy(Request::Select(group, node))
                if group == "Fixture" && node == last))
            );
            eprintln!("count={count} grid={grid} last={end:?} footer={footer:?}");
        }
    }
    session::note_groups(Ok(old.as_deref().cloned().unwrap_or_default()));
}
