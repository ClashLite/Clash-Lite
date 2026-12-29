use super::*;

pub(super) fn home_view(
    page: Signal<Page>,
    i: Inputs,
    picker: Signal<bool>,
    query: Signal<String>,
) -> AnyElement {
    let status = session::status();
    let active = status.network.tun() && status.phase == Phase::Running;
    let empty = status.yaml.is_empty();
    let label = if empty {
        t().common.import_subscription
    } else if active {
        t().settings.android_vpn.disconnect
    } else {
        t().settings.android_vpn.connect
    };
    let height = signal(740f32);
    let available_height = move || (height.get() - safe_area().top.0 - dock_space()).max(0.);
    let side = move || {
        px((available_height() * 0.265)
            .clamp(106., 186.)
            .min(i.mobile_width.get().max(240.) * 0.53))
    };
    let metric = move |down: bool| {
        let caption = if down {
            t().dashboard.live_down
        } else {
            t().dashboard.live_up
        };
        view()
            .flex_1()
            .items_center()
            .gap_1()
            .child(
                text(format!("{}  {caption}", if down { "↓" } else { "↑" }))
                    .text_size(px(13.))
                    .text_color(if down { accent() } else { mint() }),
            )
            .child(dynamic(move || {
                let rate = i
                    .live_rate
                    .get()
                    .map(|r| if down { r.down } else { r.up })
                    .unwrap_or_default();
                let (value, unit) = dashboard::split_metric(dashboard::rate(rate));
                view()
                    .items_center()
                    .child(
                        text(value)
                            .text_size(px(32.))
                            .font_weight(weight_bold())
                            .text_color(ink())
                            .number_of_lines(1),
                    )
                    .child(subtle(unit))
            }))
    };
    let power = button()
        .w(side)
        .h(side)
        .rounded_full()
        .bg(if active { accent() } else { idle_power_fill() })
        .accessibility_label(label)
        .items_center()
        .justify_center()
        .disabled(status.phase == Phase::Starting)
        .active(|s| s.scale(0.96).opacity(PRESSED_OPACITY))
        .on_press(move || {
            if picker.get_untracked() {
                picker.set(false);
            } else if empty {
                navigate(page, Page::Files)
            } else {
                toggle_android_vpn(i)
            }
        })
        .child(symbol(
            pages::settings::ICON_STARTUP,
            60.,
            if active { on_primary() } else { muted() },
        ));
    let node = dynamic(move || {
        let _ = i.proxy_rev.get();
        let snapshot = session::groups().unwrap_or_default();
        let group = snapshot
            .groups
            .iter()
            .find(|g| g.shown(snapshot.mode) && g.selectable());
        let title = group
            .map(|g| g.now.clone())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| {
                if empty {
                    t().common.import_subscription
                } else {
                    t().pages.proxy
                }
                .to_owned()
            });
        let mut content = view().relative().w_full().max_w(px(320.));
        if picker.get()
            && let Some(g) = group
        {
            let name = g.name.clone();
            let now = g.now.clone();
            let members = g.members.clone();
            let limit = signal(80usize);
            content = content.child(
                view()
                    .absolute()
                    .bottom(px(64.))
                    .left(px(0.))
                    .right(px(0.))
                    .shadow_md()
                    .bg(surface())
                    .rounded(px(CARD_RADIUS))
                    .p_3()
                    .gap_2()
                    .child(
                        view()
                            .w_full()
                            .flex_row()
                            .h(px(40.))
                            .flex_shrink(0.)
                            .child(field(query, t().groups.search_nodes)),
                    )
                    .child(scroll().max_h(px(196.)).child(dynamic(move || {
                        let filter = query.get().trim().to_lowercase();
                        let mut rows = view().gap_1();
                        let mut found = false;
                        let mut more = false;
                        for (index, id) in members
                            .iter()
                            .filter(|n| n.to_lowercase().contains(&filter))
                            .enumerate()
                        {
                            if index == limit.get() {
                                more = true;
                                break;
                            }
                            found = true;
                            let target = id.clone();
                            let group = name.clone();
                            rows = rows.child(
                                button()
                                    .w_full()
                                    .min_h(px(44.))
                                    .px_3()
                                    .justify_center()
                                    .rounded(px(CONTROL_RADIUS))
                                    .when(id == &now, |v| v.bg(selected_fill()))
                                    .on_press(move || {
                                        session::send(Message::Proxy(
                                            clashlite::proxy::Request::Select(
                                                group.clone(),
                                                target.clone(),
                                            ),
                                        ));
                                        picker.set(false);
                                        query.set(String::new());
                                    })
                                    .child(
                                        text(id.clone())
                                            .number_of_lines(1)
                                            .text_color(if id == &now { accent() } else { ink() }),
                                    ),
                            );
                        }
                        rows.when(more, |v| {
                            v.child(compact(t().common.show_more, true, move || {
                                limit.set(limit.get_untracked() + 80)
                            }))
                        })
                        .when(!found, |v| v.child(subtle(t().common.no_match)))
                    }))),
            );
        }
        let available = group.is_some();
        content.items_center().child(
            button()
                .when(!empty, |b| b.w_full())
                .when(empty, |b| b.px_5())
                .min_h(px(48.))
                .px_4()
                .bg(selected_fill())
                .rounded_full()
                .flex_row()
                .gap_3()
                .items_center()
                .on_press(move || {
                    if available {
                        picker.set(!picker.get_untracked());
                        query.set(String::new());
                    } else {
                        navigate(page, if empty { Page::Files } else { Page::Proxy })
                    }
                })
                .justify_center()
                .child(
                    text(title)
                        .min_w(px(0.))
                        .number_of_lines(1)
                        .text_color(accent())
                        .font_weight(weight_semibold()),
                )
                .when(!empty, |b| {
                    b.child(symbol(
                        if picker.get() {
                            include_str!("../../assets/ui/chevron-down.svg")
                        } else {
                            include_str!("../../assets/ui/arrow-up.svg")
                        },
                        16.,
                        muted(),
                    ))
                }),
        )
    });
    let content = view()
        .w_full()
        .max_w(px(408.))
        .items_center()
        .child(
            view()
                .w_full()
                .items_center()
                .gap(move || px((available_height() * 0.035).clamp(10., 30.)))
                .opacity(move || if picker.get() { 0_f32 } else { 1_f32 })
                .child(dynamic(move || {
                    let _ = i.proxy_rev.get();
                    dashboard::minimal_region(i, &session::status())
                }))
                .child(
                    view()
                        .w_full()
                        .flex_row()
                        .child(metric(true))
                        .child(metric(false)),
                )
                .child(power),
        )
        .child(view().h(move || px(((available_height() - side().0 - 350.) * 0.45).max(20.))))
        .child(node);
    view()
        .flex_1()
        .w_full()
        .on_layout(move |frame: &nsh_core::Bounds<nsh_core::Points>| {
            let h = frame.size.height.0;
            if h > 0. && (h - height.get_untracked()).abs() >= 0.5 {
                height.set(h);
            }
        })
        .bg_linear_to_b()
        .gradient_from(backdrop())
        .gradient_to(home_tint())
        .child(
            scroll().flex_1().w_full().child(
                view()
                    .w_full()
                    .px_5()
                    .pt(move || {
                        let top = safe_area().top.0;
                        px(top + ((available_height() - side().0 - 350.) * 0.36).max(8.))
                    })
                    .pb(move || px(dock_space()))
                    .items_center()
                    .child(content),
            ),
        )
        .into_element()
}
