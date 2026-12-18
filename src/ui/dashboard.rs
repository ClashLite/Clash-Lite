use super::*;
use crate::preferences::Dashboard;
use crate::service::Status;

pub(super) fn editor(state: Signal<Option<Dashboard>>, draft: Dashboard) -> impl IntoElement {
    let close = move || state.set(None);
    let mut options = view()
        .child(title("自定义首页"))
        .child(subtle("选择要显示的卡片，代理控制始终保留。"));
    macro_rules! option {
        ($label:literal,$key:ident) => {
            options = options.child(setting_switch($label, draft.$key, true, move || {
                state.set(Some(Dashboard {
                    $key: !draft.$key,
                    ..draft
                }));
            }));
        };
    }
    option!("实时流量", traffic);
    option!("当前订阅", subscription);
    option!("策略组", groups);
    option!("网站连通性", sites);
    option!("网络保护", protection);
    modal_shell(
        420.,
        None,
        true,
        close,
        options.child(divider()).child(
            view()
                .flex_row()
                .gap_2()
                .pt_3()
                .child(action("恢复默认", true, move || {
                    state.set(Some(Dashboard::default()))
                }))
                .child(view().flex_1())
                .child(action("取消", true, close))
                .child(primary_action("保存布局", true, move || {
                    session::send(Message::Set(Change::Dashboard(draft)));
                    close();
                })),
        ),
    )
}

fn rate(value: u64) -> String {
    if value < 1024 {
        format!("{value} B/s")
    } else {
        crate::bandwidth::speed(value)
    }
}

fn traffic(s: &Status) -> AnyElement {
    let peak = s
        .samples
        .iter()
        .fold((0, 0), |(d, u), &(down, up)| (d.max(down), u.max(up)));
    let data = view()
        .flex_row()
        .gap_3()
        .child(metric_tile(
            "↓  下载",
            s.rate.map_or("—".into(), |r| rate(r.down)),
            accent(),
        ))
        .child(metric_tile(
            "↑  上传",
            s.rate.map_or("—".into(), |r| rate(r.up)),
            upload_tint(),
        ));
    let plot = traffic_plot(&s.samples, edge(), accent(), upload_tint());
    card(
        view()
            .gap_3()
            .child(section_header(
                "实时流量",
                Some(if s.samples.is_empty() {
                    "等待连接".into()
                } else {
                    format!("最近 {} 次采样", s.samples.len())
                }),
                None,
            ))
            .child(data)
            .child(
                svg(nsh_core::element::ImageSrc::svg_markup(&plot))
                    .w_full()
                    .h(px(84.)),
            )
            .when(!s.samples.is_empty(), |v| {
                v.child(
                    view()
                        .flex_row()
                        .justify_between()
                        .flex_wrap()
                        .child(subtle(format!("↓ 峰值 {}", rate(peak.0))))
                        .child(subtle(format!("↑ 峰值 {}", rate(peak.1)))),
                )
            }),
    )
    .into_element()
}

fn heading(page: Signal<Page>, id: Page, label: &'static str) -> impl IntoElement {
    button()
        .flex_row()
        .items_center()
        .gap_2()
        .cursor_pointer()
        .on_press(move || navigate(page, id))
        .hover(|v| v.opacity(0.78))
        .child(icon_badge(id, accent(), 30.))
        .child(title(label))
        .child(view().flex_1())
        .child(chevron(false))
}

fn subscription(page: Signal<Page>, s: &Status) -> AnyElement {
    let current = s.library.cards.iter().find(|c| c.active);
    let name = if s.yaml.is_empty() {
        "尚未导入".to_string()
    } else {
        s.yaml.clone()
    };
    let mut body = view()
        .gap_3()
        .child(heading(page, Page::Files, "当前订阅"))
        .child(
            text(name)
                .number_of_lines(1)
                .text_size(px(19.))
                .font_weight(FontWeight::SEMIBOLD),
        );
    if let Some(c) = current {
        let source = if c.remote {
            "远程订阅"
        } else {
            "本地文件"
        };
        let nodes = c
            .nodes
            .map_or(String::new(), |n| format!("  ·  {n} 个节点"));
        body = body
            .child(subtle(format!("{source}{nodes}")))
            .child(subtle(age(c.updated)));
        if let Some(line) = c
            .usage
            .map(|u| usage_line(&u, crate::subscriptions::now()))
            .filter(|line| !line.is_empty())
        {
            body = body.child(subtle(line));
        }
    } else {
        body = body.child(subtle("前往订阅页管理链接和本地文件"));
    }
    card(body).into_element()
}

fn groups(page: Signal<Page>, running: bool) -> AnyElement {
    let mut body = view().gap_3().child(heading(page, Page::Proxy, "策略组"));
    let groups = if running {
        session::group_preview()
    } else {
        vec![]
    };
    if groups.is_empty() {
        body = body.child(subtle(if running {
            "暂无策略组"
        } else {
            "启动后显示当前节点"
        }));
    }
    for (name, node) in groups {
        body = body.child(
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .child(view().flex_1().child(text(name).number_of_lines(1)))
                .child(
                    view().flex_1().items_end().child(
                        text(if node.is_empty() {
                            "自动分配".into()
                        } else {
                            node
                        })
                        .number_of_lines(1)
                        .text_color(rgb(accent()))
                        .text_size(px(13.)),
                    ),
                ),
        );
    }
    card(body).into_element()
}

fn sites(page: Signal<Page>, i: Inputs, ready: bool) -> AnyElement {
    let mut body = view()
        .gap_2()
        .child(heading(page, Page::Test, "网站连通性"));
    for index in [3, 2, 0] {
        let (name, host) = SITES[index];
        let (label, color) = i.checks.summary(index);
        body = body.child(
            button()
                .flex_row()
                .gap_2()
                .items_center()
                .h(px(28.))
                .disabled(!ready)
                .when(ready, |b| {
                    b.cursor_pointer().hover(|v| v.bg(rgb(surface_alt())))
                })
                .on_press(move || i.checks.run(index))
                .child(icons::mark(i, "", "", host, 18.))
                .child(text(name))
                .child(view().flex_1())
                .child(
                    text(if ready && label == "未测试" {
                        "点击测试".into()
                    } else {
                        label
                    })
                    .text_size(px(13.))
                    .text_color(rgb(color)),
                ),
        );
    }
    card(body).into_element()
}

pub(super) fn layout(
    page: Signal<Page>,
    i: Inputs,
    s: &Status,
    columns: bool,
    status: AnyElement,
) -> AnyElement {
    let prefs = s.prefs.dashboard;
    let mut top = view()
        .gap_4()
        .when(columns, |v| v.flex_row())
        .child(view().when(columns, |v| v.flex_1()).child(card(status)));
    if prefs.traffic {
        top = top.child(view().when(columns, |v| v.flex_1()).child(traffic(s)));
    }
    let mut grid = view().gap_4().child(top);
    let mut items = Vec::new();
    if prefs.subscription {
        items.push(subscription(page, s));
    }
    if prefs.groups {
        items.push(groups(page, s.phase == Phase::Running));
    }
    if prefs.sites {
        items.push(sites(
            page,
            i,
            s.phase == Phase::Running && s.http_port.is_some(),
        ));
    }
    if prefs.protection {
        let on = |v| if v { "已开启" } else { "已关闭" };
        items.push(
            card(
                view()
                    .gap_3()
                    .child(heading(page, Page::Settings, "网络保护"))
                    .child(info_row("断网保护", on(s.prefs.fail_closed), false))
                    .child(info_row("加密 DNS", on(s.prefs.secure_dns), false))
                    .child(info_row(
                        "端口",
                        s.http_port.map_or("—".into(), |n| n.to_string()),
                        false,
                    )),
            )
            .into_element(),
        );
    }
    let width = i.layout.get();
    let count = if width >= 1150 && items.len() == 4 {
        4
    } else if width >= 855 && items.len() == 3 {
        3
    } else if width >= 570 {
        2
    } else {
        1
    };
    let mut iter = items.into_iter();
    while iter.len() > 0 {
        let mut row = view().flex_row().gap_4();
        for item in iter.by_ref().take(count) {
            row = row.child(view().flex_1().child(item));
        }
        grid = grid.child(row);
    }
    grid.into_element()
}
