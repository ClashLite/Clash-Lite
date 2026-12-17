use super::*;
use crate::connections::Flow;
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Metric {
    Download,
    Upload,
    DownRate,
    UpRate,
}

impl Metric {
    fn value(self, flow: &Flow) -> Option<u64> {
        match self {
            Self::Download => Some(flow.down),
            Self::Upload => Some(flow.up),
            Self::DownRate => flow.download_rate,
            Self::UpRate => flow.upload_rate,
        }
    }
}

#[derive(Default)]
pub(super) struct Connections {
    pub token: u64,
    requested: Option<Instant>,
    sampled: Option<Instant>,
    error: Option<String>,
    items: Vec<Flow>,
    visible: Vec<usize>,
    query: String,
    sort: Option<(Metric, bool)>,
    scroll: gpui::UniformListScrollHandle,
    drag: std::rc::Rc<std::cell::Cell<Option<gpui::Pixels>>>,
    icons: HashMap<String, Option<Arc<RenderImage>>>,
    #[cfg(windows)]
    loading: bool,
}
impl Connections {
    pub fn reset(&mut self) {
        *self = Self {
            token: self.token.wrapping_add(1),
            ..Default::default()
        };
    }
    pub fn reset_samples(&mut self) {
        let query = std::mem::take(&mut self.query);
        let sort = self.sort;
        self.reset();
        self.query = query;
        self.sort = sort;
    }
    pub fn search(&mut self, query: String) {
        self.query = query.trim().to_lowercase();
        self.refresh_view(true);
    }
    fn toggle(&mut self, metric: Metric) {
        self.sort = match self.sort {
            Some((current, true)) if current == metric => Some((metric, false)),
            Some((current, false)) if current == metric => None,
            _ => Some((metric, true)),
        };
        self.refresh_view(true);
    }
    fn refresh_view(&mut self, top: bool) {
        let items = &self.items;
        self.visible.clear();
        self.visible.extend((0..items.len()).filter(|&i| {
            let f = &items[i];
            self.query.is_empty()
                || [&f.process, &f.host, &f.ip]
                    .iter()
                    .any(|v| v.to_lowercase().contains(&self.query))
        }));
        if let Some((metric, descending)) = self.sort {
            self.visible.sort_unstable_by_key(|&i| {
                let value = metric.value(&items[i]);
                (
                    value.is_none(),
                    value.map(|n| if descending { u64::MAX - n } else { n }),
                    &items[i].id,
                )
            });
        }
        if top {
            self.scroll
                .0
                .borrow()
                .base_handle
                .set_offset(Default::default());
        }
    }
    pub fn request(&mut self) {
        if self
            .requested
            .is_none_or(|last| last.elapsed() >= Duration::from_millis(800))
        {
            self.requested = Some(Instant::now());
            send(Message::Connections(self.token))
        }
    }
    pub fn accept(&mut self, result: Result<Vec<Flow>, String>, now: Instant) {
        let mut items = match result {
            Ok(items) => items,
            Err(e) => {
                self.error = Some(e);
                self.items.clear();
                self.visible.clear();
                self.sampled = None;
                return;
            }
        };
        self.error = None;
        if let Some(previous) = self.sampled.replace(now) {
            let dt = now.duration_since(previous).as_secs_f64();
            let last: HashMap<_, _> = self.items.iter().map(|f| (&f.id, (f.down, f.up))).collect();
            for f in &mut items {
                if let Some(&(d, u)) = last.get(&f.id)
                    && dt > 0.
                    && !f.id.is_empty()
                {
                    let speed = |n: u64| (n as f64 / dt).round() as u64;
                    f.download_rate = f.down.checked_sub(d).map(speed);
                    f.upload_rate = f.up.checked_sub(u).map(speed);
                }
            }
        }
        self.items = items;
        self.refresh_view(false);
    }
}

fn amount(n: u64) -> String {
    if n >= 1 << 30 {
        format!("{:.2} GiB", n as f64 / (1 << 30) as f64)
    } else {
        rate(Some(n)).trim_end_matches("/s").into()
    }
}
fn label(text: &str) -> String {
    if text.is_empty() {
        "—".into()
    } else {
        text.to_owned()
    }
}
struct Detail(String);
impl Render for Detail {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .max_w(px(460.))
            .p_3()
            .rounded(px(12.))
            .bg(rgb(0x191b21))
            .text_color(rgb(0xf4f4f6))
            .text_size(px(13.))
            .child(self.0.clone())
    }
}

impl Dashboard {
    #[cfg(windows)]
    pub(super) fn load_icons(&mut self, cx: &mut Context<Self>) {
        let state = &mut self.links;
        if state.loading {
            return;
        }
        let active: std::collections::HashSet<_> = state
            .items
            .iter()
            .map(|v| v.path.as_str())
            .filter(|p| !p.is_empty())
            .collect();
        state.icons.retain(|k, _| active.contains(k.as_str()));
        let paths: Vec<_> = active
            .into_iter()
            .filter(|p| !state.icons.contains_key(*p))
            .take(12.min(96usize.saturating_sub(state.icons.len())))
            .map(str::to_owned)
            .collect();
        if paths.is_empty() {
            return;
        }
        state.loading = true;
        let token = state.token;
        let task = cx.background_executor().spawn(async move {
            paths
                .into_iter()
                .map(|p| {
                    let img = exe_icon::load(&p);
                    (p, img)
                })
                .collect::<Vec<_>>()
        });
        cx.spawn(async move |this, cx| {
            let icons = task.await;
            let _ = this.update(cx, |this, cx| {
                if this.links.token == token {
                    this.links.loading = false;
                    this.links.icons.extend(icons);
                    cx.notify();
                }
            });
        })
        .detach()
    }
    fn flow_scrollbar(&self, t: Theme) -> impl IntoElement + use<> {
        let handle = self.links.scroll.0.borrow().base_handle.clone();
        let drag = self.links.drag.clone();
        let enabled = self.routing.selected.is_none();
        canvas(
            |_, _, _| (),
            move |b, _, window, _| {
                use gpui::{MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, point};
                let max = handle.max_offset().y;
                let height = b.size.height;
                if max <= px(0.) || height <= px(28.) {
                    drag.set(None);
                    return;
                }
                let thumb = (height * (height / (height + max))).max(px(26.));
                let travel = height - thumb;
                let top = b.top() + travel * (-handle.offset().y / max).clamp(0., 1.);
                let rect = |y, h| Bounds::new(point(b.left() + px(3.), y), size(px(5.), h));
                window.paint_quad(
                    gpui::fill(rect(b.top(), height), rgba(t.edge)).corner_radii(px(3.)),
                );
                window.paint_quad(
                    gpui::fill(
                        rect(top, thumb),
                        rgb(if drag.get().is_some() {
                            t.blue
                        } else {
                            t.muted
                        }),
                    )
                    .corner_radii(px(3.)),
                );
                if !enabled {
                    drag.set(None);
                    return;
                }
                let seek = move |y: gpui::Pixels, offset: gpui::Pixels| {
                    let fraction = ((y - b.top() - offset) / travel).clamp(0., 1.);
                    handle.set_offset(point(px(0.), -max * fraction));
                };
                let down = drag.clone();
                let jump = seek.clone();
                window.on_mouse_event(move |e: &MouseDownEvent, phase, w, cx| {
                    if phase.capture() && e.button == MouseButton::Left && b.contains(&e.position) {
                        let y = e.position.y;
                        let grab = if y >= top && y <= top + thumb {
                            y - top
                        } else {
                            thumb * 0.5
                        };
                        down.set(Some(grab));
                        jump(y, grab);
                        cx.stop_propagation();
                        w.refresh();
                    }
                });
                let moving = drag.clone();
                window.on_mouse_event(move |e: &MouseMoveEvent, phase, w, cx| {
                    if phase.capture()
                        && let Some(offset) = moving.get()
                    {
                        if e.dragging() {
                            seek(e.position.y, offset);
                            cx.stop_propagation();
                        } else {
                            moving.set(None);
                        }
                        w.refresh();
                    }
                });
                window.on_mouse_event(move |e: &MouseUpEvent, phase, w, _| {
                    if phase.capture() && e.button == MouseButton::Left && drag.take().is_some() {
                        w.refresh();
                    }
                });
            },
        )
        .absolute()
        .right(px(-3.))
        .top_0()
        .h_full()
        .w(px(11.))
    }
    pub(super) fn connections(
        &self,
        t: Theme,
        width: gpui::Pixels,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let running = self.state.phase == "running";
        let wide = width >= px(1260.);
        let narrow = width < px(910.);
        let count = self.links.visible.len();
        let total = self.links.items.len();
        let summary = if self.links.query.is_empty() {
            format!("活动连接   {total}")
        } else {
            format!("匹配   {count} / {total}")
        };
        let state = if !running {
            "启动服务后可查看经过 Clash Lite 的连接。"
        } else if let Some(e) = &self.links.error {
            e
        } else if self.links.sampled.is_none() {
            "正在读取连接…"
        } else if total > 0 {
            "没有匹配的连接"
        } else {
            "暂无活动连接"
        };
        use Metric::*;
        let metric = |key: Metric, name: &'static str| {
            let arrow = match self.links.sort {
                Some((m, true)) if m == key => " ↓",
                Some((m, false)) if m == key => " ↑",
                _ => "",
            };
            t.small()
                .id(("metric", key as usize))
                .cursor_pointer()
                .text_size(px(12.))
                .text_right()
                .when(!arrow.is_empty(), |v| v.text_color(rgb(t.blue)))
                .hover(move |v| v.text_color(rgb(t.blue)))
                .child(format!("{name}{arrow}"))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.links.toggle(key);
                    cx.notify()
                }))
        };
        let column = |speed, amount, rate_name, total_name| {
            col()
                .w(px(if wide { 88. } else { 82. }))
                .child(metric(speed, rate_name))
                .when(!wide, |v| v.child(metric(amount, total_name)))
        };
        let header = row()
            .px_3()
            .gap_2()
            .h(px(if wide { 36. } else { 44. }))
            .flex_none()
            .child(
                t.small()
                    .w(px(if narrow { 100. } else { 138. }))
                    .child("进程"),
            )
            .child(t.small().flex_1().child("目标主机"))
            .child(
                t.small()
                    .flex_1()
                    .child(if wide { "链路" } else { "链路 / 规则" }),
            )
            .when(wide, |v| {
                v.child(t.small().flex_1().child("规则"))
                    .child(metric(Download, "下载量").w(px(88.)))
                    .child(metric(Upload, "上传量").w(px(88.)))
            })
            .child(column(DownRate, Download, "下载速度", "下载量"))
            .child(column(UpRate, Upload, "上传速度", "上传量"));
        col()
            .h_full()
            .pb_5()
            .gap_3()
            .child(
                row()
                    .flex_wrap()
                    .child(title(15.).child(summary))
                    .child(self.app_search(t, cx))
                    .child(
                        t.small()
                            .text_color(rgb(t.blue))
                            .child(format!("↓  {}", rate(self.state.rate.map(|r| r.down)))),
                    )
                    .child(
                        t.small()
                            .text_color(rgb(t.mint))
                            .child(format!("↑  {}", rate(self.state.rate.map(|r| r.up)))),
                    ),
            )
            .child(
                t.card()
                    .p_2()
                    .gap_0()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .child(header)
                    .child(t.line())
                    .when(count == 0, |v| {
                        v.child(t.small().py_8().text_center().child(state.to_owned()))
                    })
                    .when(count > 0, |v| {
                        v.child(
                            div()
                                .relative()
                                .flex_1()
                                .min_h_0()
                                .child(
                                    gpui::uniform_list(
                                        "flows",
                                        count,
                                        cx.processor(
                                            move |this, range: std::ops::Range<usize>, _, cx| {
                                                range
                                                    .map(|i| {
                                                        this.flow_row(
                                                            this.links.visible[i],
                                                            t,
                                                            narrow,
                                                            wide,
                                                            cx,
                                                        )
                                                    })
                                                    .collect()
                                            },
                                        ),
                                    )
                                    .track_scroll(&self.links.scroll)
                                    .size_full(),
                                )
                                .child(self.flow_scrollbar(t)),
                        )
                    }),
            )
    }
    fn flow_row(
        &self,
        i: usize,
        t: Theme,
        narrow: bool,
        wide: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let f = &self.links.items[i];
        let app = f.process.clone();
        let can_route = crate::routing::validate_process(&app).is_ok()
            && self.state.library.cards.iter().any(|c| c.active);
        let action = if can_route {
            "右键设置应用分流"
        } else {
            "当前连接无法设置应用分流"
        };
        let ip = if f.ip.is_empty() || f.host.contains(&f.ip) {
            String::new()
        } else {
            format!("  ·  {}", f.ip)
        };
        let hint = format!(
            "{}   →   {}  {}{ip}\n链路   {}\n规则   {}\n下载   {}   ·   {}\n上传   {}   ·   {}\n{action}",
            label(&f.process),
            f.host,
            f.network,
            label(&f.chain),
            label(&f.rule),
            amount(f.down),
            rate(f.download_rate),
            amount(f.up),
            rate(f.upload_rate)
        );
        let icon_img = self.links.icons.get(&f.path).cloned().flatten();
        let process = row()
            .w(px(if narrow { 100. } else { 138. }))
            .gap_2()
            .when_some(icon_img.clone(), |v, img| {
                v.child(
                    canvas(
                        |_, _, _| (),
                        move |b, _, w, _| {
                            let _ = w.paint_image(b, b, Default::default(), img, 0, false);
                        },
                    )
                    .size(px(18.))
                    .flex_none(),
                )
            })
            .when(icon_img.is_none(), |v| v.child(icon(Icon::Links, t.muted)))
            .child(div().min_w_0().truncate().child(label(&f.process)));
        let speed = |speed: Option<u64>, total: u64, color| {
            col()
                .w(px(if wide { 88. } else { 82. }))
                .text_right()
                .child(div().text_color(rgb(color)).child(rate(speed)))
                .when(!wide, |v| {
                    v.child(t.small().text_size(px(11.)).child(amount(total)))
                })
        };
        row()
            .id(("flow", i))
            .w_full()
            .h(px(if wide { 42. } else { 54. }))
            .px_3()
            .gap_2()
            .border_b_1()
            .border_color(rgba(t.edge))
            .text_size(px(12.))
            .hover(|v| v.bg(rgba(0x5088e613)))
            .when(can_route, |v| {
                v.on_mouse_down(
                    gpui::MouseButton::Right,
                    cx.listener(move |this, _, _, cx| {
                        this.routing.selected = Some(routes::Selection::App(app.clone()));
                        this.proxies.refresh();
                        cx.notify();
                    }),
                )
            })
            .tooltip(move |_, cx| cx.new(|_| Detail(hint.clone())).into())
            .child(process)
            .child(
                col()
                    .flex_1()
                    .child(div().truncate().child(f.host.clone()))
                    .when(!wide, |v| {
                        v.child(t.small().text_size(px(11.)).child(f.network.clone()))
                    }),
            )
            .child(
                col()
                    .flex_1()
                    .child(
                        div()
                            .truncate()
                            .text_color(rgb(if f.chain == "DIRECT" { t.mint } else { t.ink }))
                            .child(label(&f.chain)),
                    )
                    .when(!wide, |v| {
                        v.child(
                            t.small()
                                .text_size(px(11.))
                                .truncate()
                                .child(label(&f.rule)),
                        )
                    }),
            )
            .when(wide, |v| {
                v.child(div().flex_1().min_w_0().truncate().child(label(&f.rule)))
                    .child(div().w(px(88.)).text_right().child(amount(f.down)))
                    .child(div().w(px(88.)).text_right().child(amount(f.up)))
            })
            .child(speed(f.download_rate, f.down, t.blue))
            .child(speed(f.upload_rate, f.up, t.mint))
    }
}
#[test]
fn flow_rates_follow_id_not_row() {
    let mut state = Connections::default();
    let now = Instant::now();
    let flow = |id: &str, down| Flow {
        id: id.into(),
        down,
        ..Default::default()
    };
    state.accept(Ok(vec![flow("a", 42)]), now);
    state.accept(
        Ok(vec![flow("b", 500), flow("a", 1042)]),
        now + Duration::from_secs(2),
    );
    assert_eq!(state.items[0].download_rate, None);
    assert_eq!(state.items[1].download_rate, Some(500));
    state.reset();
    assert!(state.items.is_empty());
}

#[test]
fn filter_and_sort_live_rows() {
    let mut state = Connections::default();
    let flow = |id: &str, down| Flow {
        id: id.into(),
        process: format!("App{id}.exe"),
        host: format!("cdn{id}.example:443"),
        ip: format!("192.0.2.{id}"),
        down,
        up: 1000 - down,
        ..Default::default()
    };
    let now = Instant::now();
    state.accept(Ok(vec![flow("1", 20), flow("2", 80)]), now);
    for query in ["APP2", "cdn2.", "192.0.2.2"] {
        state.search(query.into());
        assert_eq!(state.visible, [1]);
    }
    state.toggle(Metric::Download);
    state.accept(
        Ok(vec![flow("2", 90), flow("1", 70), flow("3", 200)]),
        now + Duration::from_secs(1),
    );
    assert_eq!(state.visible, [0]);
    state.search(String::new());
    assert_eq!(state.visible, [2, 0, 1]);
    state.toggle(Metric::Upload);
    assert_eq!(state.visible, [1, 0, 2]);
    state.toggle(Metric::DownRate);
    assert_eq!(state.visible, [1, 0, 2]);
    state.toggle(Metric::DownRate);
    assert_eq!(state.visible, [0, 1, 2]);
    state.toggle(Metric::DownRate);
    assert!(state.sort.is_none());
}
