use super::model::format_delay;
use super::*;

pub(super) fn ctx_menu_item(
    label: &'static str,
    enabled: bool,
    on_select: impl Fn() + 'static,
) -> impl IntoElement {
    let hover = hover_fill();
    nsh_base::menu_item()
        .disabled(!enabled)
        .on_select(on_select)
        .h(px(30.))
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
    snapshot: Arc<Snapshot>,
    running: bool,
    status: Arc<clashlite::service::Status>,
) -> impl IntoElement {
    dynamic(move || {
        let Some((group_name, node_name)) = i.node_detail.get() else {
            return view().into_element();
        };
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
        let can_test = running && !status.testing();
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
                            text(shown.to_owned())
                                .flex_1()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_size(px(TEXT_TITLE))
                                .number_of_lines(2),
                        ),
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
                    action(t().common.close, true, close).into_element(),
                ])),
        )
        .into_element()
    })
}

/// A filter chip that is on or off inside an expanded proxy group.
pub(super) fn chip(active: bool, press: impl Fn() + 'static) -> nsh_base::ButtonElement {
    let hover = hover_fill();
    button()
        .on_press(press)
        .flex_row()
        .items_center()
        .gap(px(5.))
        .h(px(28.))
        .px(px(9.))
        .rounded(px(CONTROL_RADIUS))
        .when(active, |b| b.bg(selected_fill()))
        .text_color(if active { accent() } else { muted() })
        .text_size(px(TEXT_SMALL))
        .font_weight(if active {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::MEDIUM
        })
        .cursor_pointer()
        .transition()
        .duration(MOTION_FAST)
        .when(!active, move |b| {
            b.hover(move |v| v.bg(hover).text_color(ink()))
        })
        .active(|v| v.opacity(PRESSED_OPACITY))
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
                        .text_size(px(16.))
                        .font_weight(FontWeight::SEMIBOLD)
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
                        .gap(px(5.))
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
    use clashlite::proxy::ProviderKind;
    let gt = &t().groups;
    let list = session::providers()?;
    if list.is_empty() {
        return None;
    }
    let busy = session::provider_busy();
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
    for p in list.iter() {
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
        let updating = busy.as_deref() == Some(p.name.as_str());
        let remote = p.vehicle == "HTTP";
        let (k, name) = (p.kind, p.name.clone());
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
                        move || session::update_provider(k, name.clone()),
                    ))
                }),
        );
    }
    Some(card(body).into_element())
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
) -> impl IntoElement {
    let gt = &t().groups;
    let can_test = running && !status.testing();
    let group_testing = status.delay_group.as_deref() == Some(g.name.as_str());
    let busy = status.delay_node.as_deref() == Some(n);
    let meta = data.nodes.get(n);
    let kind = meta.map_or(n, |v| v.kind.as_str());
    let ms = meta.and_then(|v| v.delay);
    let pending_probe = busy || (group_testing && ms.is_none());
    let color = ms.map(latency).unwrap_or_else(muted);
    let selected = g.now == n;
    // Shared name handles: callbacks clone the Arc when pressed and only then
    // materialize the String the request/message carries, so rendering a node
    // allocates its two names once instead of once per callback.
    let group: Arc<str> = Arc::from(g.name.as_str());
    let id: Arc<str> = Arc::from(n);
    let enabled = running && g.selectable();
    let flag = node_flag(n, meta.map(|v| v.kind.as_str()));
    let shown = if flag.is_some() { without_flag(n) } else { n };
    let mut top = view()
        .flex_row()
        .items_center()
        .gap(px(5.))
        .when(selected, |v| {
            v.child(symbol(if g.fixed { PIN } else { CHECK }, 13., accent()))
        })
        .when_some(flag, |v, flag| v.child(emoji(flag, TEXT_BODY)))
        .child(
            text(shown.to_string())
                .text_size(px(TEXT_SMALL))
                .font_weight(FontWeight::BOLD)
                .number_of_lines(1)
                .flex_1(),
        );
    // Keep top mutable-clean if extended later; no-op bind avoided.
    let _ = &mut top;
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
    let fav_name = Arc::clone(&id);
    let is_fav = status.favorites.contains(n);
    let fav = button()
        .w(px(22.))
        .h(px(22.))
        .items_center()
        .justify_center()
        .rounded(px(CHIP_RADIUS))
        .cursor_pointer()
        .hover(|v| v.bg(hover_fill()))
        .accessibility_label(gt.favorite_toggle)
        .tooltip(icon_tooltip(gt.favorite_toggle))
        .on_press(move || {
            session::send(Message::Proxy(Request::ToggleFavorite(
                (*fav_name).to_owned(),
            )))
        })
        .child(
            text(if is_fav { "★" } else { "☆" })
                .text_size(px(TEXT_CAPTION))
                .text_color(if is_fav { accent() } else { muted() }),
        );
    let probe = Arc::clone(&id);
    let badge_hover = with_alpha(ink(), 18);
    let test = button()
        .flex_row()
        .items_center()
        .gap_1()
        .h(px(22.))
        .px(px(6.))
        .rounded(px(CHIP_RADIUS))
        .tooltip(icon_tooltip(gt.test_delay))
        .disabled(!can_test)
        .when(can_test, move |b| {
            pressable(b).hover(move |s| s.bg(badge_hover))
        })
        .on_press(move || session::send(Message::Proxy(Request::NodeDelay((*probe).to_owned()))))
        .when(pending_probe, |b| {
            b.child(
                svg(nsh_core::element::ImageSrc::svg_markup(LOADER))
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
        });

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
                .h(px(60.))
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
                        .px(px(10.))
                        .gap(px(4.))
                        .child(
                            button()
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
                                .gap_2()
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

    let ctx_select_group = Arc::clone(&group);
    let ctx_select_id = Arc::clone(&id);
    let ctx_probe_id = Arc::clone(&id);
    let ctx_copy_id = Arc::clone(&id);
    let ctx_detail_group = group;
    let ctx_detail_id = Arc::clone(&id);
    let ctx_custom_id = id;
    let can_custom = !status.library.busy;
    view().flex_1().min_w(px(0.)).child(
        nsh_base::context_menu()
            .trigger(tile)
            .popup_style(|s| {
                s.bg(surface())
                    .border_1()
                    .border_color(edge())
                    .rounded(px(CONTROL_RADIUS))
                    .p_1()
                    .min_w(px(164.))
                    .shadow_lg()
            })
            .child(ctx_menu_item(
                gt.select_node,
                enabled && !selected,
                move || {
                    session::send(Message::Proxy(Request::Select(
                        (*ctx_select_group).to_owned(),
                        (*ctx_select_id).to_owned(),
                    )))
                },
            ))
            .child(ctx_menu_item(gt.test_delay, can_test, move || {
                session::send(Message::Proxy(Request::NodeDelay(
                    (*ctx_probe_id).to_owned(),
                )))
            }))
            .child(ctx_separator())
            .child(ctx_menu_item(gt.copy_node_name, true, move || {
                copy_node_name(i, (*ctx_copy_id).to_owned())
            }))
            .child(ctx_menu_item(gt.node_details, true, move || {
                i.node_detail.set(Some((
                    (*ctx_detail_group).to_owned(),
                    (*ctx_detail_id).to_owned(),
                )))
            }))
            .child(ctx_separator())
            .child(ctx_menu_item(t().custom.new_group, can_custom, move || {
                i.proxy_modal.set(Some(1));
                custom::new_group(i, Some((*ctx_custom_id).to_owned()))
            })),
    )
}
