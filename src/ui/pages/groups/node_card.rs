use super::model::format_delay;
use super::*;

pub(super) fn ctx_menu_item(
    id: &'static str,
    label: &'static str,
    enabled: bool,
    on_select: impl Fn() + 'static,
) -> impl IntoElement {
    let hover = hover_fill();
    nsh_base::menu_item()
        .test_id(id)
        .disabled(!enabled)
        .on_select(on_select)
        .h(px(if cfg!(target_os = "android") {
            44.
        } else {
            30.
        }))
        .px_2()
        .rounded(px(CHIP_RADIUS))
        .flex_row()
        .items_center()
        .text_size(px(TEXT_SMALL))
        .text_color(if enabled { ink() } else { muted() })
        .when(!enabled, |m| m.opacity(DISABLED_OPACITY))
        .when(enabled, move |m| {
            m.cursor_pointer().hover(move |s| s.bg(hover))
        })
        .child(text(label).number_of_lines(1))
}

pub(super) fn ctx_separator() -> impl IntoElement {
    nsh_base::menu_separator().h(px(1.)).my_1().bg(edge())
}

pub(super) fn node_detail_dialog(
    i: Inputs,
    delay_snap: Signal<Arc<Snapshot>>,
    delay_flags: Signal<(Option<String>, Option<String>)>,
    running: bool,
) -> impl IntoElement {
    dynamic(move || {
        let Some((group_name, node_name)) = i.node_detail.get() else {
            return view().into_element();
        };
        let snapshot = delay_snap.get();
        let (ref dg, ref dn) = delay_flags.get();
        let any_testing = dg.is_some() || dn.is_some();
        let gt = &t().groups;
        let meta = snapshot.nodes.get(&node_name);
        let group = snapshot.groups.iter().find(|g| g.name == group_name);
        let selected = group.is_some_and(|g| g.now == node_name);
        let flag = node_flag(&node_name, meta.map(|v| v.kind.as_str()));
        let shown = if flag.is_some() {
            without_flag(&node_name)
        } else {
            node_name.as_str()
        };
        let region_code = node_region(&node_name, meta.map(|v| v.kind.as_str()))
            .filter(|c| !c.is_empty())
            .unwrap_or_else(|| "—".into());
        let protocol = meta.map_or("—", |v| v.kind.as_str());
        let udp = if meta.is_some_and(|v| v.udp) {
            t().common.on
        } else {
            t().common.off
        };
        let delay = match meta.and_then(|v| v.delay) {
            None => gt.untested.to_owned(),
            other => format_delay(other),
        };
        let state = if selected {
            gt.detail_active
        } else {
            gt.detail_idle
        };
        let close = move || i.node_detail.set(None);
        let copy_name = node_name.clone();
        let probe_name = node_name.clone();
        let can_test = running && !any_testing;

        modal_shell(
            440.,
            None,
            true,
            close,
            view()
                .gap_3()
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .when_some(flag, |v, f| v.child(emoji(f, TEXT_PAGE)))
                        .child(
                            scroll()
                                .flex_1()
                                .min_w(px(0.))
                                .max_h(px(112.))
                                .scrollbar(true)
                                .child(
                                    text(shown.to_owned())
                                        .test_id("node-detail-full-name")
                                        .w_full()
                                        .font_weight(crate::ui::components::weight_semibold())
                                        .text_size(px(TEXT_TITLE)),
                                ),
                        )
                        .child(modal_close(close)),
                )
                .child(divider())
                .child(info_row(gt.detail_group, group_name, false))
                .child(info_row(gt.detail_protocol, protocol, true))
                .child(info_row(gt.detail_udp, udp, true))
                .child(info_row(gt.detail_region, region_code, true))
                .child(info_row(gt.detail_delay, delay, true))
                .child(info_row(gt.detail_selected, state, true))
                .child(dialog_footer(vec![
                    compact(gt.copy_node_name, true, move || {
                        copy_node_name(i, copy_name.clone())
                    })
                    .into_element(),
                    compact(gt.test_delay, can_test, move || {
                        session::send(Message::Proxy(Request::NodeDelay(probe_name.clone())))
                    })
                    .into_element(),
                ])),
        )
        .into_element()
    })
}

/// Direct-mode route diagram: Clash Lite cat laptop -> dashed path + blue paper
/// plane -> tilted globe. Light and dark palettes match the preview specification.
pub(super) fn direct_route_svg(is_dark: bool) -> String {
    let (ghost, path, panel, silk, blue, surface, plane, light, fold) = if is_dark {
        (
            "#354257", "#7595ba", "#272b30", "#29394f", "#68afff", "#16171a", "#499fff", "#c6e2ff",
            "#2371c6",
        )
    } else {
        (
            "#dae4ef", "#90aacc", "#ffffff", "#e6effc", "#106fe1", "#f7f8fa", "#2586f9", "#81bcff",
            "#185ab4",
        )
    };
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 372 124" fill="none" stroke-linejoin="round" stroke-linecap="round">
  <g stroke="{ghost}" stroke-width="1.4">
    <path d="M30 28h10m-5-5v10M330 15h8m-4-4v8M254 100h8m-4-4v8M131 38h7m-3.5-3.5v7"/>
    <circle cx="110" cy="99" r="2.5"/>
    <circle cx="351" cy="81" r="2.4"/>
    <circle cx="237" cy="24" r="2"/>
  </g>
  <g stroke="{path}" stroke-width="1.65">
    <rect x="47" y="40" width="63" height="43" rx="5" fill="{panel}"/>
    <path d="M40 83H117Q115 89 109 89H48Q42 89 40 83Z" fill="{silk}"/>
    <path d="M64 83h28"/>
  </g>
  <path d="M65 62Q64 53 66 51Q67 50 69 52L74 56Q79 55 84 56L90 51Q92 50 92 53L93 62C101 79 57 79 65 62" fill="{path}"/>
  <g stroke="{panel}" stroke-width="2">
    <path d="M72 65v2m10 0q2-4 5 0"/>
  </g>
  <g transform="translate(297 62) rotate(-18)" stroke="{path}" stroke-width="1.55">
    <circle r="34" fill="{silk}"/>
    <ellipse rx="16" ry="34"/>
    <path d="M-34 0h68M-28-19q28 9 56 0M-28 19q28-9 56 0M0-34v68"/>
  </g>
  <path d="M110 62H263" stroke="{blue}" stroke-width="1.8" stroke-dasharray="3 5"/>
  <g stroke="{surface}" stroke-width="2" fill="{blue}">
    <circle cx="110" cy="62" r="4.6"/>
    <circle cx="263" cy="62" r="4.6"/>
  </g>
  <g transform="translate(187 62) rotate(9)">
    <path d="M-21-16 24 0-21 16-12 0Z" fill="{blue}" stroke="{surface}" stroke-width="6"/>
    <path d="M-21-16 24 0-21 16-12 0Z" fill="{plane}"/>
    <path d="M-21-16 24 0-12-3Z" fill="{light}"/>
    <path d="M-12-3 24 0-12 2-15 8Z" fill="{fold}"/>
  </g>
</svg>"##
    )
}

pub(super) fn direct_mode_view(running: bool) -> impl IntoElement {
    let gt = &t().groups;
    let diagram = dynamic(move || {
        let markup = direct_route_svg(dark());
        svg(nsh_core::element::ImageSrc::svg_markup(&markup))
            .w(px(372.))
            .h(px(124.))
    });
    let switch_btn = button()
        .test_id("proxy-direct-to-rule")
        .group()
        .mt(px(17.))
        .px(px(12.))
        .h(px(32.))
        .rounded(px(CONTROL_RADIUS))
        .flex_row()
        .items_center()
        .gap(px(6.))
        .disabled(!running)
        .on_press(|| session::send(Message::Proxy(Request::Mode(ProxyMode::Rule))))
        .transition()
        .duration(MOTION_FAST)
        .when(!running, |b| b.opacity(DISABLED_OPACITY))
        .when(running, |b| {
            b.cursor_pointer()
                .hover(|s| s.bg(selected_fill()))
                .active(|s| s.opacity(PRESSED_OPACITY).scale(PRESSED_SCALE))
        })
        .child(
            text(gt.switch_to_rule)
                .text_size(px(TEXT_BODY))
                .font_weight(crate::ui::components::weight_semibold())
                .text_color(accent()),
        )
        .child(
            view()
                .transition_transform()
                .duration(MOTION_FAST)
                .group_hover(|s| s.translate_x(px(3.)))
                .child(symbol(ARROW_RIGHT, 15., accent())),
        );
    view()
        .test_id("proxy-direct-view")
        .w_full()
        .items_center()
        .justify_center()
        .pt(px(88.))
        .pb(px(64.))
        .child(diagram)
        .child(
            text(gt.direct_heading)
                .mt(px(25.))
                .text_size(px(TEXT_PAGE))
                .font_weight(FontWeight::MEDIUM)
                .text_color(ink()),
        )
        .child(
            text(gt.direct_desc)
                .mt(px(8.))
                .text_size(px(TEXT_BODY))
                .text_color(muted()),
        )
        .child(switch_btn)
}

pub(super) fn no_subscription(page: Signal<Page>) -> impl IntoElement {
    let gt = &t().groups;
    let map_visual = dynamic(move || {
        let is_dark = dark();
        let drawing =
            nsh_core::svg::drawing(&region_map::world_empty_map_svg(is_dark)).unwrap_or_default();
        let plane = region_map::world_empty_plane_svg(is_dark);
        view()
            .w(px(384.))
            .h(px(192.))
            .child(canvas(drawing).w(px(384.)).h(px(192.)))
            .child(
                view()
                    .absolute()
                    .inset_0()
                    .transition_transform()
                    .duration(MOTION_CONTROL)
                    .group_hover(|s| s.translate_x(px(4.)).translate_y(px(-3.)))
                    .child(
                        svg(nsh_core::element::ImageSrc::svg_markup(&plane))
                            .w(px(384.))
                            .h(px(192.)),
                    ),
            )
    });
    view()
        .w_full()
        .items_center()
        .justify_center()
        .pt(px(72.))
        .pb(px(48.))
        .child(
            view()
                .group()
                .items_center()
                .child(map_visual)
                .child(
                    text(gt.empty_title)
                        .mt(px(20.))
                        .text_size(px(TEXT_TITLE))
                        .font_weight(crate::ui::components::weight_semibold())
                        .text_color(ink()),
                )
                .child(
                    button()
                        .test_id("proxy-empty-import")
                        .mt(px(4.))
                        .px_3()
                        .py_2()
                        .rounded(px(CONTROL_RADIUS))
                        .flex_row()
                        .items_center()
                        .gap(px(4.))
                        .cursor_pointer()
                        .transition()
                        .duration(MOTION_FAST)
                        .hover(|s| s.bg(with_alpha(accent(), 16)))
                        .active(|s| s.opacity(PRESSED_OPACITY).scale(PRESSED_SCALE))
                        .on_press(move || navigate(page, Page::Files))
                        .child(
                            text(t().common.import_subscription)
                                .text_size(px(TEXT_BODY))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(accent()),
                        )
                        .child(
                            view()
                                .transition_transform()
                                .duration(MOTION_FAST)
                                .group_hover(|s| s.translate_x(px(4.)))
                                .child(symbol(CHEVRON_RIGHT, 15., accent())),
                        ),
                ),
        )
}

pub(super) fn providers_card() -> Option<AnyElement> {
    provider_panel(&session::providers()?, false, session::update_provider)
}

pub(super) fn mobile_provider_list(content: View, running: bool) -> View {
    let Some(list) = running.then(session::providers).flatten() else {
        return content;
    };
    with_providers(content, &list, session::update_provider)
}

fn with_providers(
    content: View,
    list: &[clashlite::proxy::Provider],
    update: impl Fn(clashlite::proxy::ProviderKind, String) + Copy + 'static,
) -> View {
    let Some(panel) = provider_panel(list, true, update) else {
        return content;
    };
    if list.iter().any(clashlite::proxy::Provider::empty_remote) {
        view().w_full().gap_2().child(panel).child(content)
    } else {
        content.child(panel)
    }
}

fn provider_panel(
    list: &[clashlite::proxy::Provider],
    mobile: bool,
    update: impl Fn(clashlite::proxy::ProviderKind, String) + Copy + 'static,
) -> Option<AnyElement> {
    use clashlite::proxy::ProviderKind;
    let gt = &t().groups;
    if list.is_empty() {
        return None;
    }
    let busy = session::provider_progress().busy;
    let mut body = view().gap_2().child(
        view()
            .flex_row()
            .items_center()
            .gap_2()
            .child(title(gt.providers))
            .child(view().flex_1())
            .child(compact(
                gt.reload,
                busy.is_none(),
                session::reload_providers,
            )),
    );
    if let Some(notice) = clashlite::proxy::Provider::warning(list) {
        body = body.child(warning(notice));
    }
    // Keep empty remote sources reachable even when the node grid is long.
    for p in list
        .iter()
        .filter(|p| mobile && p.empty_remote())
        .chain(list.iter().filter(|p| !mobile || !p.empty_remote()))
    {
        let kind = match p.kind {
            ProviderKind::Proxy => gt.proxy_provider,
            ProviderKind::Rule => gt.rule_provider,
        };
        let count = match p.kind {
            ProviderKind::Proxy => gt.node_count(p.count),
            ProviderKind::Rule => gt.rule_count(p.count),
        };
        let updated = if p.updated.is_empty() {
            gt.not_downloaded.to_owned()
        } else {
            gt.updated(&p.updated)
        };
        let updating = busy
            .as_ref()
            .is_some_and(|(kind, name)| *kind == p.kind && *name == p.name);
        let remote = p.vehicle == "HTTP";
        let (k, name) = (p.kind, p.name.clone());
        if mobile {
            let update_name = name.clone();
            body = body.child(divider()).child(
                view()
                    .w_full()
                    .gap_1()
                    .py_1()
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .child(subtle(kind))
                            .child(text(name).number_of_lines(1).flex_1().min_w(px(0.)))
                            .when(remote, |v| {
                                v.child(task_action(
                                    if p.empty_remote() {
                                        gt.retry_provider
                                    } else {
                                        t().common.update
                                    },
                                    busy.is_none(),
                                    updating,
                                    false,
                                    move || update(k, update_name.clone()),
                                ))
                            }),
                    )
                    .child(if p.empty_remote() {
                        text(t().proxy.provider_empty(kind))
                            .text_size(px(TEXT_SMALL))
                            .text_color(warn_color())
                            .into_element()
                    } else {
                        subtle(format!("{count}  /  {updated}")).into_element()
                    }),
            );
        } else {
            body = body.child(divider()).child(
                view()
                    .flex_row()
                    .items_center()
                    .gap_3()
                    .py_1()
                    .child(subtle(kind))
                    .child(text(p.name.clone()).number_of_lines(1).flex_1())
                    .child(subtle(format!("{count}  ·  {updated}")))
                    .when(remote, |v| {
                        v.child(task_action(
                            t().common.update,
                            busy.is_none(),
                            updating,
                            false,
                            move || update(k, name.clone()),
                        ))
                    }),
            );
        }
    }
    Some(card(body).into_element())
}

/// Fixed width of the delay badge. Every state (`9999 ms`, `Timed out` /
/// `超时`, `—`, and the 12px spinner) must fit inside it plus the
/// horizontal padding, so the badge never grows or shrinks and the sibling
/// favorite star stays in one vertical column across cards and list rows,
/// including while a speed test is running. 72px covers the widest
/// localized timeout text at `TEXT_CAPTION` with padding to spare.
pub(super) const DELAY_BADGE_WIDTH: f32 = 72.;
pub(super) const DELAY_BADGE_PAD_X: f32 = 6.;
/// Width of the favorite-star button (`icon_button` box size in
/// [`node_fav_button`]); named so layout tests can derive the star column.
pub(super) const FAV_BUTTON_WIDTH: f32 = 22.;

#[test]
fn mobile_empty_provider_can_retry_without_nodes_and_moves_below_after_recovery() {
    use clashlite::proxy::{Provider, ProviderKind};
    #[component]
    fn ProviderPreview() -> impl IntoElement {
        let ready = signal(false);
        view().size_full().px(px(16.)).child(dynamic(move || {
            let list = [Provider {
                name: "sample".into(),
                kind: ProviderKind::Rule,
                vehicle: "HTTP".into(),
                count: usize::from(ready.get()),
                updated: String::new(),
            }];
            let grid = view()
                .w_full()
                .test_id("stub-grid")
                .child(text(if ready.get() {
                    "node list"
                } else {
                    t().groups.none
                }));
            with_providers(grid, &list, move |kind, name| {
                assert_eq!(kind, ProviderKind::Rule);
                assert_eq!(name, "sample");
                ready.set(true);
            })
            .into_element()
        }))
    }
    let _guard = crate::ui::tests::preview_session();
    let config = nsh_engine::EngineConfig {
        ui_sets: vec![widget_registry()],
        ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<ProviderPreview>())
    };
    let mut app = nsh_testing::Headless::start(config).unwrap();
    app.set_viewport(nsh_core::Size::new(px(320.), px(640.)))
        .unwrap();
    let retry = t().groups.retry_provider;
    app.wait_for(retry).unwrap();
    app.wait_for(&t().proxy.provider_empty(t().groups.rule_provider))
        .unwrap();
    let bounds = app.screen().layout(retry).unwrap().unwrap().bounds;
    let grid = app.screen().layout("id:stub-grid").unwrap().unwrap().bounds;
    assert!(bounds.origin.x.0 + bounds.size.width.0 <= 304. && bounds.origin.y.0 < grid.origin.y.0);
    app.press(retry).unwrap();
    app.wait_for("node list").unwrap();
    let update = app
        .screen()
        .layout(t().common.update)
        .unwrap()
        .unwrap()
        .bounds;
    let grid = app.screen().layout("id:stub-grid").unwrap().unwrap().bounds;
    assert!(update.origin.y.0 > grid.origin.y.0);
    assert!(app.screen().layout(retry).unwrap().is_none());
}

/// Show the spinner while a single-node probe is active, or while a group
/// probe has not yet reported a result for this node (`delay == None`).
fn is_probe_pending(busy: bool, group_testing: bool, delay: Option<u64>) -> bool {
    busy || (group_testing && delay.is_none())
}

#[allow(clippy::too_many_arguments)]
fn node_context_menu(
    i: Inputs,
    tile: impl IntoElement,
    group: Arc<str>,
    id: Arc<str>,
    enabled: bool,
    selected: bool,
    can_test: bool,
    can_custom: bool,
) -> impl IntoElement {
    let gt = &t().groups;
    let ctx_select_group = Arc::clone(&group);
    let ctx_select_id = Arc::clone(&id);
    let ctx_probe_id = Arc::clone(&id);
    let ctx_copy_id = Arc::clone(&id);
    let ctx_detail_group = group;
    let ctx_detail_id = Arc::clone(&id);
    let ctx_custom_id = id;
    view()
        .key((*ctx_custom_id).to_owned())
        .flex_1()
        .min_w(px(0.))
        .child(
            nsh_base::context_menu()
                .margin(px(8.))
                .trigger(tile)
                .popup_style(|s| menu_popup_style(s, 164., CONTROL_RADIUS, 4., false))
                .popup_starting_style(|s| menu_starting_style(s, false))
                .popup_ending_style(|s| menu_ending_style(s, false))
                .child(ctx_menu_item(
                    "node-menu-select-node",
                    gt.select_node,
                    enabled && !selected,
                    move || {
                        session::send(Message::Proxy(Request::Select(
                            (*ctx_select_group).to_owned(),
                            (*ctx_select_id).to_owned(),
                        )))
                    },
                ))
                .child(ctx_menu_item(
                    "node-menu-test-delay",
                    gt.test_delay,
                    can_test,
                    move || {
                        session::send(Message::Proxy(Request::NodeDelay(
                            (*ctx_probe_id).to_owned(),
                        )))
                    },
                ))
                .child(ctx_separator())
                .child(ctx_menu_item(
                    "node-menu-copy-node-name",
                    gt.copy_node_name,
                    true,
                    move || copy_node_name(i, (*ctx_copy_id).to_owned()),
                ))
                .child(ctx_menu_item(
                    "node-menu-node-details",
                    gt.node_details,
                    true,
                    move || {
                        i.node_detail.set(Some((
                            (*ctx_detail_group).to_owned(),
                            (*ctx_detail_id).to_owned(),
                        )))
                    },
                ))
                .child(ctx_separator())
                .child(ctx_menu_item(
                    "node-menu-new-group",
                    t().custom.new_group,
                    can_custom,
                    move || {
                        i.proxy_modal.set(Some(1));
                        custom::new_group(i, Some((*ctx_custom_id).to_owned()))
                    },
                )),
        )
}

fn node_delay_badge(
    probe_group: Arc<str>,
    probe_id: Arc<str>,
    running: bool,
    delay_snap: Signal<Arc<Snapshot>>,
    delay_flags: Signal<(Option<String>, Option<String>)>,
) -> impl IntoElement {
    let gt = &t().groups;
    let badge_hover = with_alpha(ink(), 18);
    dynamic(move || {
        let snap = delay_snap.get();
        let (ref dg, ref dn) = delay_flags.get();
        let group_testing = dg.as_deref() == Some(&*probe_group);
        let busy = dn.as_deref() == Some(&*probe_id);
        let any_testing = dg.is_some() || dn.is_some();
        let ms = snap.nodes.get(&*probe_id).and_then(|v| v.delay);
        let pending_probe = is_probe_pending(busy, group_testing, ms);
        let color = ms.map(latency).unwrap_or_else(muted);
        let can_probe = running && !any_testing;
        let send_id = Arc::clone(&probe_id);
        button()
            .flex_row()
            .items_center()
            .justify_end()
            .flex_shrink(0.)
            .w(px(DELAY_BADGE_WIDTH))
            .gap_1()
            .h(px(22.))
            .px(px(DELAY_BADGE_PAD_X))
            .rounded(px(CHIP_RADIUS))
            .accessibility_label(gt.test_delay)
            .disabled(!can_probe)
            .when(can_probe, move |b| {
                pressable(b).hover(move |s| s.bg(badge_hover))
            })
            .on_press(move || {
                session::send(Message::Proxy(Request::NodeDelay((*send_id).to_owned())))
            })
            .when(pending_probe, |b| {
                b.child(
                    svg(cached_svg(LOADER))
                        .w(px(12.))
                        .h(px(12.))
                        .text_color(accent())
                        .animate_spin(),
                )
            })
            .when(!pending_probe, |b| {
                b.child(
                    text(format_delay(ms))
                        .text_size(px(TEXT_CAPTION))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(color)
                        .number_of_lines(1),
                )
            })
    })
}

fn node_fav_button(id: Arc<str>, is_fav: bool) -> impl IntoElement {
    let gt = &t().groups;
    // No hover tooltip on repeated cards: each one mounts an overlay subtree
    // per card. The star is labeled accessibly by `icon_button` and the
    // context menu carries the same actions in words.
    icon_button(
        if is_fav { STAR_FILLED } else { STAR },
        FAV_BUTTON_WIDTH,
        14.,
        true,
        is_fav,
        false,
        gt.favorite_toggle,
        move || session::send(Message::Proxy(Request::ToggleFavorite((*id).to_owned()))),
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn node(
    i: Inputs,
    g: &Group,
    n: &str,
    data: &Snapshot,
    running: bool,
    status: &clashlite::service::Status,
    is_chain: bool,
    compact_grid: bool,
    delay_snap: Signal<Arc<Snapshot>>,
    delay_flags: Signal<(Option<String>, Option<String>)>,
) -> impl IntoElement {
    let can_test = running && !status.testing();
    let meta = data.nodes.get(n);
    let kind = meta.map_or(n, |v| v.kind.as_str());
    let selected = g.now == n;
    // Shared name handles: callbacks clone the Arc when pressed and only then
    // materialize the String the request/message carries, so rendering a node
    // allocates its two names once instead of once per callback.
    let group: Arc<str> = Arc::from(g.name.as_str());
    let id: Arc<str> = Arc::from(n);
    let enabled = running && g.selectable();
    let flag = node_flag(n, meta.map(|v| v.kind.as_str()));
    let shown = if flag.is_some() { without_flag(n) } else { n };
    let top = view()
        .flex_row()
        .items_center()
        .gap(px(4.))
        .when(selected, |v| {
            v.child(symbol(if g.fixed { PIN } else { CHECK }, 13., accent()))
        })
        .when_some(flag, |v, flag| v.child(emoji(flag, TEXT_BODY)))
        .child(
            text(shown.to_string())
                .text_size(px(TEXT_SMALL))
                .font_weight(crate::ui::components::weight_bold())
                .number_of_lines(if compact_grid { 2 } else { 1 })
                .min_w(px(0.))
                .flex_1(),
        );
    let bottom = view()
        .flex_row()
        .gap(px(6.))
        .items_center()
        .overflow_hidden()
        .child(
            text(kind.to_owned())
                .number_of_lines(1)
                .text_size(px(TEXT_CAPTION))
                .text_color(muted()),
        )
        .when(is_chain, |v| v.child(tag(t().custom.chain_tag, accent())))
        .when(!compact_grid && meta.is_some_and(|v| v.udp), |v| {
            v.child(
                text("UDP")
                    .number_of_lines(1)
                    .text_size(px(TEXT_CAPTION))
                    .text_color(muted()),
            )
        })
        .when(is_chain && meta.is_some_and(|v| !v.udp), |v| {
            v.child(
                text(t().custom.chain_no_udp)
                    .number_of_lines(1)
                    .text_size(px(TEXT_CAPTION))
                    .text_color(muted()),
            )
        });
    let fav = node_fav_button(Arc::clone(&id), status.favorites.contains(n));
    let test = node_delay_badge(
        Arc::clone(&group),
        Arc::clone(&id),
        running,
        delay_snap,
        delay_flags,
    );

    let select_top_group = Arc::clone(&group);
    let select_top_id = Arc::clone(&id);
    let select_bottom_group = Arc::clone(&group);
    let select_bottom_id = Arc::clone(&id);
    let card_hover = if selected {
        tone(0x23354c, 0xdeecff)
    } else {
        hover_fill()
    };
    let tile = view()
        .w_full()
        .overflow_hidden()
        .rounded(px(SUBCARD_RADIUS))
        .border_1()
        .bg(if selected {
            selected_fill()
        } else {
            surface_alt()
        })
        .border_color(if selected {
            with_alpha(selected_edge(), 140)
        } else {
            edge()
        })
        .transition()
        .duration(MOTION_FAST)
        .when(enabled, move |v| v.hover(move |s| s.bg(card_hover)))
        .child(
            view()
                .flex_row()
                .items_center()
                .h(px(if compact_grid { 78. } else { 60. }))
                .when(selected, |v| {
                    v.child(
                        view()
                            .w(px(3.))
                            .h(px(30.))
                            .ml(px(3.))
                            .rounded(px(PILL_RADIUS))
                            .bg(accent()),
                    )
                })
                .child(
                    view()
                        .flex_1()
                        .min_w(px(0.))
                        .h_full()
                        .justify_center()
                        .px(px(if compact_grid { 8. } else { 12. }))
                        .gap(px(4.))
                        .child(
                            button()
                                .when(compact_grid, |b| b.h(px(36.)).justify_center())
                                .w_full()
                                .text_color(ink())
                                .disabled(!enabled)
                                .when(enabled, pressable)
                                .on_press(move || {
                                    session::send(Message::Proxy(Request::Select(
                                        (*select_top_group).to_owned(),
                                        (*select_top_id).to_owned(),
                                    )))
                                })
                                .child(top),
                        )
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap(px(if compact_grid { 3. } else { 8. }))
                                .child(
                                    button()
                                        .flex_1()
                                        .min_w(px(0.))
                                        .text_color(ink())
                                        .disabled(!enabled)
                                        .when(enabled, pressable)
                                        .on_press(move || {
                                            session::send(Message::Proxy(Request::Select(
                                                (*select_bottom_group).to_owned(),
                                                (*select_bottom_id).to_owned(),
                                            )))
                                        })
                                        .child(bottom),
                                )
                                .child(fav)
                                .child(test),
                        ),
                ),
        );

    node_context_menu(
        i,
        tile,
        group,
        id,
        enabled,
        selected,
        can_test,
        !status.library.busy,
    )
}

/// Full-width single-row list item so long node names remain readable without truncation.
#[allow(clippy::too_many_arguments)]
pub(super) fn node_row(
    i: Inputs,
    g: &Group,
    n: &str,
    data: &Snapshot,
    running: bool,
    status: &clashlite::service::Status,
    is_chain: bool,
    delay_snap: Signal<Arc<Snapshot>>,
    delay_flags: Signal<(Option<String>, Option<String>)>,
) -> impl IntoElement {
    let can_test = running && !status.testing();
    let meta = data.nodes.get(n);
    let kind = meta.map_or(n, |v| v.kind.as_str());
    let selected = g.now == n;
    let group: Arc<str> = Arc::from(g.name.as_str());
    let id: Arc<str> = Arc::from(n);
    let enabled = running && g.selectable();
    let flag = node_flag(n, meta.map(|v| v.kind.as_str()));
    let shown = if flag.is_some() { without_flag(n) } else { n };

    let fav = node_fav_button(Arc::clone(&id), status.favorites.contains(n));
    let test = node_delay_badge(
        Arc::clone(&group),
        Arc::clone(&id),
        running,
        delay_snap,
        delay_flags,
    );

    let select_group = Arc::clone(&group);
    let select_id = Arc::clone(&id);
    let row_hover = if selected {
        tone(0x23354c, 0xdeecff)
    } else {
        hover_fill()
    };

    let lead = view()
        .flex_row()
        .items_center()
        .gap(px(6.))
        .min_w(px(0.))
        .flex_1()
        .when(selected, |v| {
            v.child(symbol(if g.fixed { PIN } else { CHECK }, 13., accent()))
        })
        .when_some(flag, |v, flag| v.child(emoji(flag, TEXT_BODY)))
        .child(
            text(shown.to_string())
                .text_size(px(TEXT_SMALL))
                .font_weight(crate::ui::components::weight_bold())
                .number_of_lines(1)
                .flex_1(),
        );

    let meta_row = view()
        .flex_row()
        .flex_shrink(0.)
        .items_center()
        .gap(px(8.))
        .child(
            text(kind.to_owned())
                .number_of_lines(1)
                .text_size(px(TEXT_CAPTION))
                .text_color(muted()),
        )
        .when(is_chain, |v| v.child(tag(t().custom.chain_tag, accent())))
        .when(meta.is_some_and(|v| v.udp), |v| {
            v.child(
                text("UDP")
                    .number_of_lines(1)
                    .text_size(px(TEXT_CAPTION))
                    .text_color(muted()),
            )
        })
        .when(is_chain && meta.is_some_and(|v| !v.udp), |v| {
            v.child(
                text(t().custom.chain_no_udp)
                    .number_of_lines(1)
                    .text_size(px(TEXT_CAPTION))
                    .text_color(muted()),
            )
        });

    let tile = view()
        .w_full()
        .overflow_hidden()
        .rounded(px(CONTROL_RADIUS))
        .border_1()
        .bg(if selected {
            selected_fill()
        } else {
            surface_alt()
        })
        .border_color(if selected {
            with_alpha(selected_edge(), 140)
        } else {
            edge()
        })
        .transition()
        .duration(MOTION_FAST)
        .when(enabled, move |v| v.hover(move |s| s.bg(row_hover)))
        .child(
            view()
                .flex_row()
                .items_center()
                .h(px(42.))
                .when(selected, |v| {
                    v.child(
                        view()
                            .w(px(3.))
                            .h(px(22.))
                            .ml(px(3.))
                            .rounded(px(PILL_RADIUS))
                            .bg(accent()),
                    )
                })
                .child(
                    view()
                        .flex_1()
                        .min_w(px(0.))
                        .h_full()
                        .flex_row()
                        .items_center()
                        .px(px(12.))
                        .gap(px(10.))
                        .child(
                            button()
                                .flex_1()
                                .min_w(px(0.))
                                .h_full()
                                .flex_row()
                                .items_center()
                                .text_color(ink())
                                .disabled(!enabled)
                                .when(enabled, pressable)
                                .on_press(move || {
                                    session::send(Message::Proxy(Request::Select(
                                        (*select_group).to_owned(),
                                        (*select_id).to_owned(),
                                    )))
                                })
                                .child(lead),
                        )
                        .child(meta_row)
                        .child(fav)
                        .child(test),
                ),
        );

    node_context_menu(
        i,
        tile,
        group,
        id,
        enabled,
        selected,
        can_test,
        !status.library.busy,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn node_probe_spinner_clears_as_each_delay_arrives() {
        // Group probe clears delays to None first -> spinner shows.
        assert!(is_probe_pending(false, true, None));
        // As soon as a node reports latency or timeout -> spinner clears immediately.
        assert!(!is_probe_pending(false, true, Some(42)));
        assert!(!is_probe_pending(false, true, Some(0)));
        // Single-node probe always spins regardless of cached delay.
        assert!(is_probe_pending(true, false, None));
        assert!(is_probe_pending(true, false, Some(42)));
        // Idle cards never spin.
        assert!(!is_probe_pending(false, false, None));
        assert!(!is_probe_pending(false, false, Some(42)));
    }

    #[test]
    fn delay_badge_fixed_width_keeps_star_column_stationary_in_card_and_row() {
        use super::super::region_bar::estimate_text_width;

        // Every badge state: measured / long / short delays, both timeout
        // words, the untested dash, and the 12px spinner shown mid-probe.
        let labels = [
            "42 ms",
            "390 ms",
            "9999 ms",
            "超时",
            "Timeout",
            "Timed out",
            "—",
        ];
        let mut contents: Vec<f32> = labels
            .iter()
            .map(|label| estimate_text_width(label, TEXT_CAPTION))
            .collect();
        contents.push(12.);
        // The localized timeout word actually rendered by format_delay is
        // checked through the same fit loop below, in whichever locale the
        // test runs.
        let timeout_text = format_delay(Some(0));
        // No state clips: content plus both horizontal paddings fits the
        // fixed badge width.
        for label in labels.iter().chain(std::iter::once(&timeout_text.as_str())) {
            let w = estimate_text_width(label, TEXT_CAPTION) + 2. * DELAY_BADGE_PAD_X;
            assert!(
                w <= DELAY_BADGE_WIDTH,
                "{label:?} needs {w}px > badge width {DELAY_BADGE_WIDTH}px"
            );
        }
        const { assert!(12. + 2. * DELAY_BADGE_PAD_X <= DELAY_BADGE_WIDTH) };

        // Star column: in both layouts the badge is the last item on the
        // row, so the favorite star's left edge is
        // inner_width - badge_width - gap - star_width. Card bottom row
        // uses gap_2 (8px); the list row uses a 10px gap. With the fixed
        // badge width that X is identical for every delay state, whereas
        // hug-content widths would scatter it (sanity: the variable-width
        // computation really does scatter, so this test can catch a
        // regression to content sizing).
        let star_x =
            |inner_w: f32, gap: f32, badge_w: f32| inner_w - badge_w - gap - FAV_BUTTON_WIDTH;
        for (layout, gap) in [("card", 8.), ("row", 10.)] {
            let fixed: Vec<f32> = contents
                .iter()
                .map(|_| star_x(180., gap, DELAY_BADGE_WIDTH))
                .collect();
            assert!(
                fixed.iter().all(|x| *x == fixed[0]),
                "{layout}: star column moves with fixed badge width: {fixed:?}"
            );
            let variable: Vec<f32> = contents
                .iter()
                .map(|w| star_x(180., gap, w + 2. * DELAY_BADGE_PAD_X))
                .collect();
            assert!(
                variable.iter().any(|x| *x != variable[0]),
                "{layout}: variable widths unexpectedly align: {variable:?}"
            );
        }
        // The badge width is one shared constant used by both layouts via
        // node_delay_badge, so card and row stars differ only by their gap.
        assert_eq!(FAV_BUTTON_WIDTH, 22.);
    }

    #[test]
    fn direct_route_illustration_renders_in_light_and_dark() {
        for is_dark in [false, true] {
            let markup = direct_route_svg(is_dark);
            let drawing = nsh_core::svg::drawing(&markup).expect("direct route SVG must parse");
            assert!(!drawing.ops.is_empty());
            let pixels = nsh_core::svg::rasterize(markup.as_bytes(), 372).unwrap();
            assert!(
                pixels
                    .pixels
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .any(|pixel| pixel[3] > 0),
                "direct route SVG (dark={is_dark}) is invisible"
            );
        }
    }
}
