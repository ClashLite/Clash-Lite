use super::style::signal;
use super::*;
use crate::proxy::{Group, Reply, Request, Snapshot};
use std::collections::HashSet;

#[derive(Default)]
pub(super) struct Browser {
    pub(super) data: Snapshot,
    open: HashSet<String>,
    sorted: bool,
    expanded: HashSet<String>,
    loaded: bool,
    busy: Option<String>,
    pub(super) error: Option<String>,
    query: String,
    focus: Option<gpui::FocusHandle>,
}
impl Browser {
    pub(super) fn is_loading(&self) -> bool {
        self.busy.is_some()
    }
    pub(super) fn request(&mut self, req: Request) {
        if self.busy.is_some() {
            return;
        }
        self.error = None;
        self.busy = Some(match &req {
            Request::Delay(g) => format!("正在测速 · {g}"),
            Request::Refresh => "正在读取代理组".into(),
            _ => "正在切换".into(),
        });
        send(Message::Proxy(req));
    }
    pub(super) fn refresh(&mut self) {
        self.request(Request::Refresh)
    }
    pub(super) fn receive(&mut self, reply: Reply) {
        self.busy = None;
        match reply {
            Err(e) => self.error = Some(e),
            Ok(data) => {
                if !self.loaded {
                    self.open
                        .extend(data.groups.iter().take(2).map(|g| g.name.clone()));
                }
                if data.mode == "global" && self.data.mode != "global" {
                    self.open.insert("GLOBAL".into());
                }
                self.loaded = true;
                self.data = data;
                self.error = None;
            }
        }
    }
}
fn action(
    t: Theme,
    id: &'static str,
    label: &'static str,
    active: bool,
) -> gpui::Stateful<gpui::Div> {
    t.control()
        .id(id)
        .h(px(36.))
        .px_3()
        .rounded(px(14.))
        .justify_center()
        .child(label)
        .when(active, |v| {
            v.text_color(rgb(t.blue)).border_color(rgb(t.blue))
        })
}
impl Dashboard {
    fn request_button(
        &self,
        t: Theme,
        button: gpui::Stateful<gpui::Div>,
        req: Request,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let enabled = self.proxies.busy.is_none()
            && (self.state.phase == "running" || matches!(req, Request::Refresh));
        button
            .when(!enabled, |v| v.opacity(0.65))
            .when(enabled, |v| {
                v.cursor_pointer()
                    .hover(move |v| v.border_color(rgb(t.blue)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.proxies.request(req.clone());
                        cx.notify()
                    }))
            })
    }
    fn search(&self, t: Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let focus = self
            .proxies
            .focus
            .clone()
            .unwrap_or_else(|| cx.focus_handle());
        let q = &self.proxies.query;
        let active = self.proxies.focus.is_some();
        t.control()
            .id("node-search")
            .flex_1()
            .min_w_0()
            .h(px(36.))
            .rounded(px(14.))
            .track_focus(&focus)
            .cursor_text()
            .when(active, |v| v.border_color(rgb(t.blue)))
            .child(style::field_text(
                t,
                q.clone(),
                "搜索代理组或节点",
                active,
                false,
            ))
            .on_click(cx.listener(move |this, _, w, cx| {
                this.proxies.focus = Some(focus.clone());
                focus.focus(w, cx);
                cx.notify()
            }))
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                if this.proxies.focus.take().is_some() {
                    cx.notify()
                }
            }))
            .on_key_down(cx.listener(|this, e: &gpui::KeyDownEvent, _, cx| {
                if this.proxies.focus.is_none() {
                    return;
                }
                let q = &mut this.proxies.query;
                let m = e.keystroke.modifiers;
                match e.keystroke.key.as_str() {
                    "escape" => {
                        q.clear();
                        this.proxies.focus = None
                    }
                    "backspace" => {
                        q.pop();
                    }
                    "v" if m.control || m.platform => {
                        if let Some(text) = cx.read_from_clipboard().and_then(|v| v.text()) {
                            q.extend(text.trim().chars().take(100))
                        }
                    }
                    "space" => q.push(' '),
                    k if k.chars().count() == 1 && !m.control && !m.platform => q.push_str(k),
                    _ => return,
                }
                if q.len() > 512 {
                    q.clear()
                }
                cx.notify()
            }))
    }
    pub(super) fn proxy_page(
        &self,
        t: Theme,
        width: gpui::Pixels,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let p = &self.proxies;
        let live = self.state.phase == "running";
        let mode = if live { &self.state.mode } else { &p.data.mode };
        let modes = row()
            .gap(px(2.))
            .p(px(3.))
            .rounded(px(15.))
            .bg(rgba(if t.dark { 0x090a1099 } else { 0x2e426413 }))
            .children(
                [("rule", "规则"), ("global", "全局"), ("direct", "直连")]
                    .into_iter()
                    .map(|(m, label)| {
                        self.request_button(
                            t,
                            action(t, m, label, false)
                                .rounded(px(12.))
                                .h(px(30.))
                                .px_4()
                                .when(mode != m, |v| {
                                    v.bg(rgba(0)).border_color(rgba(0)).text_color(rgb(t.muted))
                                })
                                .when(mode == m, |v| {
                                    v.text_color(rgb(t.blue)).bg(rgb(if t.dark {
                                        0x303440
                                    } else {
                                        0xffffff
                                    }))
                                }),
                            Request::Mode(m.into()),
                            cx,
                        )
                    }),
            );
        let filter = row()
            .gap_2()
            .flex_1()
            .min_w_0()
            .child(self.search(t, cx))
            .when(!p.query.is_empty(), |v| {
                v.child(
                    action(t, "clear-search", "清空", false)
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.proxies.query.clear();
                            cx.notify()
                        })),
                )
            })
            .child(
                action(t, "sort", "按延迟", p.sorted)
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.proxies.sorted = !this.proxies.sorted;
                        cx.notify()
                    })),
            )
            .child(self.request_button(
                t,
                action(t, "refresh", "刷新", false),
                Request::Refresh,
                cx,
            ));
        let mut page = col().gap_3().pb_6().child(if width < px(950.) {
            col().gap_2().child(modes).child(filter)
        } else {
            row().child(modes).child(filter)
        });
        if !live {
            page = page.child(self.status(t, width >= px(880.)))
        }
        if let Some(err) = &p.error {
            page = page.child(t.small().text_color(rgb(t.warn)).child(err.clone()))
        }
        if let Some(msg) = &p.busy {
            page = page.child(t.small().truncate().child(msg.clone()))
        } else if !live && !p.data.groups.is_empty() {
            page = page.child(
                t.small()
                    .child("本地预览 · 启动后可切换模式、选择节点和测速"),
            )
        }
        let report = &self.state.bandwidth;
        if live && !report.message.is_empty() {
            page = page.child(
                row()
                    .child(
                        t.small()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(rgb(t.blue))
                            .child(report.message.clone()),
                    )
                    .when(report.running, |v| {
                        v.child(
                            action(t, "cancel-bandwidth", "取消测速", false)
                                .cursor_pointer()
                                .on_click(|_, _, _| send(Message::Bandwidth(None))),
                        )
                    }),
            );
        }
        let cols = columns(f32::from(width));
        let query = p.query.to_lowercase();
        let mut count = 0;
        for (i, group) in p.data.groups.iter().enumerate() {
            let matching = group.name.to_lowercase().contains(&query);
            let mut members: Vec<_> = group
                .members
                .iter()
                .filter(|n| matching || n.to_lowercase().contains(&query))
                .collect();
            if !matching && members.is_empty() {
                continue;
            }
            count += 1;
            let expanded = p.open.contains(&group.name) || !query.is_empty();
            let name = group.name.clone();
            let mut tile = t.card().gap_2().p_3().rounded(px(22.)).id(("group", i));
            let heading = row()
                .gap_2()
                .flex_1()
                .min_w_0()
                .id("toggle")
                .cursor_pointer()
                .child(
                    div()
                        .text_color(rgb(t.muted))
                        .text_size(px(13.))
                        .child(if expanded { "▾" } else { "▸" }),
                )
                .child(
                    title(15.)
                        .flex_none()
                        .max_w(px(144.))
                        .truncate()
                        .child(name.clone()),
                )
                .child(
                    t.small()
                        .text_size(px(12.))
                        .rounded(px(7.))
                        .px_2()
                        .py(px(2.))
                        .bg(rgba(t.edge))
                        .child(format!("{}", members.len())),
                )
                .child(
                    t.small()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(if group.now.is_empty() {
                            group.kind.clone()
                        } else {
                            format!("{}  ·  {}", group.kind, group.now)
                        }),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    if !this.proxies.open.remove(&name) {
                        this.proxies.open.insert(name.clone());
                    }
                    this.proxies.query.clear();
                    cx.notify()
                }));
            let mut head = row().child(heading);
            if live && !group.members.is_empty() {
                let (label, req) = if group.fixed {
                    ("恢复自动", Request::Unpin(group.name.clone()))
                } else {
                    ("测延迟", Request::Delay(group.name.clone()))
                };
                head = head.child(
                    self.request_button(
                        t,
                        action(t, "delay", label, false)
                            .text_size(px(12.))
                            .h(px(30.))
                            .rounded(px(12.))
                            .gap_1(),
                        req,
                        cx,
                    ),
                );
            }
            tile = tile.child(head);
            if expanded {
                if live && !group.members.is_empty() && !report.running {
                    let mut controls = row().flex_wrap().gap_2().child(
                        t.small()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child("GitHub 下载 · 每节点 4 MiB"),
                    );
                    for (auto, id, label) in [
                        (false, "download", "只测速"),
                        (true, "fastest", "测速并选最快"),
                    ] {
                        if auto && !group.selectable() {
                            continue;
                        }
                        let key = group.name.clone();
                        controls = controls.child(
                            action(t, id, label, auto)
                                .text_size(px(12.))
                                .h(px(30.))
                                .cursor_pointer()
                                .hover(move |v| v.border_color(rgb(t.blue)))
                                .on_click(move |_, _, _| {
                                    send(Message::Bandwidth(Some((key.clone(), auto))))
                                }),
                        );
                    }
                    tile = tile.child(controls);
                }
                if p.sorted {
                    members.sort_by_key(|n| {
                        p.data
                            .nodes
                            .get(*n)
                            .and_then(|n| n.delay)
                            .filter(|d| *d > 0)
                            .unwrap_or(u64::MAX)
                    })
                }
                if members.is_empty() {
                    tile = tile.child(t.small().child("暂无节点"))
                }
                let limit = cols * 10;
                let more = members.len() > limit;
                let show_all = p.expanded.contains(&group.name);
                if !show_all {
                    members.truncate(limit)
                }
                for (r, chunk) in members.chunks(cols).enumerate() {
                    let mut line = row().gap_2();
                    for (j, node) in chunk.iter().enumerate() {
                        line = line.child(div().flex_1().min_w_0().child(self.node(
                            t,
                            group,
                            node,
                            r * cols + j,
                            cx,
                        )));
                    }
                    for _ in chunk.len()..cols {
                        line = line.child(div().flex_1())
                    }
                    tile = tile.child(line);
                }
                if more {
                    let key = group.name.clone();
                    tile = tile.child(
                        action(
                            t,
                            "show-all",
                            if show_all {
                                "收起更多"
                            } else {
                                "显示全部节点"
                            },
                            false,
                        )
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if !this.proxies.expanded.remove(&key) {
                                this.proxies.expanded.insert(key.clone());
                            }
                            cx.notify()
                        })),
                    );
                }
            }
            page = page.child(tile);
        }
        if count == 0 && p.busy.is_none() && p.error.is_none() {
            page = page.child(
                t.card()
                    .child(t.small().child(if !query.is_empty() {
                        "没有匹配的代理组或节点"
                    } else if self.state.yaml.is_empty() {
                        "请先选择包含代理组的本地配置。"
                    } else {
                        "当前配置没有可显示的代理组。"
                    }))
                    .when(self.state.yaml.is_empty(), |v| {
                        v.child(t.button("pick", "选择配置文件", self.state.phase == "idle", pick))
                    }),
            )
        }
        page
    }
    fn node(
        &self,
        t: Theme,
        g: &Group,
        name: &str,
        index: usize,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let selected = g.now == name;
        let meta = self.proxies.data.nodes.get(name);
        let kind = meta.map_or(name, |n| n.kind.as_str());
        let label = if meta.is_some_and(|n| n.udp) {
            format!("{kind} · UDP")
        } else {
            kind.to_owned()
        };
        let (latency, color, strength) = signal(t, meta.and_then(|n| n.delay));
        let bars = style::bars(color, strength);
        let full = name.to_owned();
        let item = col()
            .id(("node", index))
            .w_full()
            .h(px(60.))
            .justify_center()
            .gap(px(3.))
            .px(px(11.))
            .rounded(px(15.))
            .border_1()
            .border_color(rgba(if t.dark { 0xffffff0e } else { 0x24324c10 }))
            .bg(rgba(if t.dark { 0xffffff08 } else { 0xffffffad }))
            .when(selected, |v| {
                v.bg(linear_gradient(
                    120.,
                    linear_color_stop(rgba(if t.dark { 0x4675d647 } else { 0x83b0ff45 }), 0.),
                    linear_color_stop(rgba(if t.dark { 0x708cff20 } else { 0x90b6ff24 }), 1.),
                ))
                .border_color(rgba(if t.dark { 0x8baeffa0 } else { 0x4b84e0a0 }))
            })
            .tooltip(move |_, cx| cx.new(|_| NodeHint(full.clone())).into())
            .child(
                row()
                    .gap_1()
                    .child(
                        title(13.)
                            .line_height(px(19.))
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(name.to_owned()),
                    )
                    .when_some(self.state.bandwidth.rates.get(name), |v, n| {
                        v.child(
                            t.small()
                                .text_size(px(11.))
                                .text_color(rgb(if *n > 0 { t.mint } else { t.warn }))
                                .child(crate::bandwidth::speed(*n)),
                        )
                    })
                    .when(selected, |v| {
                        v.child(
                            div()
                                .size(px(15.))
                                .rounded_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .bg(rgb(if t.dark { 0x8bb5ff } else { 0x3b72d9 }))
                                .text_color(rgb(if t.dark { 0x13294b } else { 0xffffff }))
                                .text_size(px(11.))
                                .line_height(px(15.))
                                .child(if g.fixed { "◆" } else { "✓" }),
                        )
                    }),
            )
            .child(
                row()
                    .gap_1()
                    .text_size(px(11.))
                    .line_height(px(16.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(rgb(t.muted))
                            .child(label),
                    )
                    .child(bars)
                    .child(div().text_color(rgb(color)).child(latency)),
            );
        if g.selectable() && self.state.phase == "running" && self.proxies.busy.is_none() {
            let request = Request::Select(g.name.clone(), name.to_owned());
            item.cursor_pointer()
                .hover(move |v| v.border_color(rgb(t.blue)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.proxies.request(request.clone());
                    cx.notify()
                }))
        } else {
            item
        }
    }
}

struct NodeHint(String);
impl Render for NodeHint {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .max_w(px(460.))
            .px_3()
            .py_2()
            .rounded(px(12.))
            .bg(rgb(0x191b21))
            .text_color(rgb(0xf4f4f6))
            .text_size(px(13.))
            .child(self.0.clone())
    }
}

fn columns(width: f32) -> usize {
    let sidebar = if width < 820. { 72. } else { 182. };
    // 24px page gutters, 12px panel padding, 1px border and 8px gaps.
    let inner = width - sidebar - 48. - 26.;
    ((inner + 8.) / 180.).floor().max(1.) as usize
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn signal_boundaries() {
        for dark in [true, false] {
            for (ms, count) in [
                (0, 0),
                (99, 4),
                (100, 3),
                (299, 3),
                (300, 2),
                (500, 2),
                (501, 1),
            ] {
                assert_eq!(signal(Theme::new(dark), Some(ms)).2, count);
            }
        }
    }
    #[test]
    fn compact_grid_scales_with_window() {
        assert_eq!(columns(640.), 2);
        assert_eq!(columns(980.), 4);
        assert_eq!(columns(1560.), 7);
    }
}
