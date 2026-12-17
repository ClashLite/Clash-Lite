use crate::network::Mode;
use crate::{Action, Message, Status, Update};
use gpui::{
    App, Bounds, FontWeight, PathPromptOptions, RenderImage, TitlebarOptions, Window,
    WindowAppearance, WindowBackgroundAppearance, WindowBounds, WindowOptions, canvas, div,
    linear_color_stop, linear_gradient, prelude::*, px, rgb, rgba, size,
};
use std::{
    io::{self, BufRead, Write},
    sync::Arc,
};

struct Dashboard {
    state: Status,
    logo: Arc<RenderImage>,
    site_icons: site_icons::SiteIcons,
    opaque: bool,
    page: Page,
    proxies: groups::Browser,
    editor: settings::Editor,
    library: subscriptions::Editor,
    routing: routes::Routing,
    samples: VecDeque<[u64; 2]>,
    events: VecDeque<(usize, String)>,
    log_filter: usize,
    probes: diagnostics::Probes,
    links: links::Connections,
    #[cfg(windows)]
    app_icons: exe_icon::Cache,
    #[cfg(windows)]
    caption: Option<bool>,
}
fn send(msg: Message) {
    let mut out = io::stdout().lock();
    if serde_json::to_writer(&mut out, &msg).is_ok() {
        let _ = out.write_all(b"\n");
        let _ = out.flush();
    }
}
fn pick(cx: &mut App) {
    let paths = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: Some("选择 YAML / JSON 配置".into()),
    });
    cx.spawn(async move |_| {
        if let Ok(Ok(Some(paths))) = paths.await
            && let Some(path) = paths.into_iter().next()
        {
            send(Message::Pick(path))
        }
    })
    .detach();
}
fn rate(n: Option<u64>) -> String {
    match n {
        None => "—".into(),
        Some(n) if n < 1024 => format!("{n} B/s"),
        Some(n) if n < 1048576 => format!("{:.1} KiB/s", n as f64 / 1024.),
        Some(n) => format!("{:.2} MiB/s", n as f64 / 1048576.),
    }
}
mod apps;
mod art;
mod diagnostics;
mod document;
#[cfg(windows)]
mod exe_icon;
mod groups;
mod links;
mod routes;
mod style;
mod subscriptions;
use art::{Icon, icon};
use std::collections::VecDeque;
use style::{Theme, col, row, title};
const LIMIT: usize = 60;
mod settings;
mod site_icons;
use crate::preferences::Page;
use Page::*;
impl Page {
    fn label(self) -> (&'static str, Icon) {
        match self {
            Home => ("首页", Icon::Home),
            Proxy => ("代理", Icon::Proxy),
            Files => ("订阅", Icon::Files),
            Links => ("连接", Icon::Links),
            Rules => ("规则", Icon::Rules),
            Logs => ("日志", Icon::Logs),
            Test => ("测试", Icon::Test),
            Settings => ("设置", Icon::Settings),
        }
    }
}

fn phase(s: &Status) -> &'static str {
    match s.phase.as_str() {
        "running" => "运行中",
        "starting" => "正在校验配置",
        "idle" if s.error.is_some() => "已停止",
        "idle" if s.available && !s.yaml.is_empty() => "准备就绪",
        "idle" => "未启动",
        _ => "正在连接后台",
    }
}
fn mode(s: &Status) -> &'static str {
    match s.mode.as_str() {
        "direct" => "直连",
        "rule" => "规则",
        "global" => "全局",
        _ => "—",
    }
}
impl Dashboard {
    // Keep history even on hidden pages. A flat, full chart is unchanged
    // until a different sample arrives, including when traffic is zero.
    fn sample(&mut self, rate: crate::core::Rate) -> bool {
        let point = [rate.down, rate.up];
        if self.samples.len() == LIMIT {
            if self.samples.iter().all(|v| *v == point) {
                return false;
            }
            self.samples.pop_front();
        }
        self.samples.push_back(point);
        true
    }

    fn receive(&mut self, s: Status) -> bool {
        if self.state.phase.is_empty() && !s.phase.is_empty() {
            self.page = s.prefs.page;
        }
        let first_sample = self.state.rate.is_none() && s.rate.is_some();
        // Compare all non-traffic fields, including subscription results and preferences.
        self.state.rate = s.rate;
        if self.state == s {
            return match s.rate {
                Some(r) if s.phase == "running" => {
                    let changed = self.sample(r);
                    match self.page {
                        Home => changed,
                        Links => changed && !self.links.paused,
                        Test => first_sample,
                        _ => false,
                    }
                }
                _ => false,
            };
        }
        if s.phase != "running" {
            self.samples.clear()
        } else if first_sample && let Some(r) = s.rate {
            self.sample(r);
        }
        if phase(&s) != phase(&self.state)
            || s.error != self.state.error
            || s.available != self.state.available
            || s.yaml != self.state.yaml
        {
            if self.events.len() == LIMIT {
                self.events.pop_front();
            }
            let msg = if let Some(err) = &s.error {
                err.clone()
            } else if self.state.phase == "idle" && s.phase == "idle" {
                format!("已更新配置文件 · {}", phase(&s))
            } else {
                format!("Concord · {}", phase(&s))
            };
            self.events
                .push_back((if s.error.is_some() { 3 } else { 1 }, msg));
        }
        if self.state.phase != s.phase || self.state.endpoint != s.endpoint {
            self.probes.reset();
            self.links.reset_samples();
        }
        if s.network_error != self.state.network_error {
            if let Some(error) = &s.network_error {
                self.events.push_back((2, error.clone()));
            }
        } else if s.network != self.state.network {
            self.events.push_back((
                1,
                format!(
                    "系统代理 {}   ·   TUN {}",
                    if s.network.system() {
                        "开启"
                    } else {
                        "关闭"
                    },
                    if s.network.tun() { "开启" } else { "关闭" }
                ),
            ));
        }
        if self.state.library.busy
            && !s.library.busy
            && let Some(result) = &s.library.result
        {
            self.events.push_back(match result {
                Ok(msg) => (1, msg.clone()),
                Err(msg) => (3, msg.clone()),
            });
        }
        while self.events.len() > LIMIT {
            self.events.pop_front();
        }
        if self.state.library.busy
            && !self.state.library.automatic
            && !s.library.busy
            && matches!(s.library.result, Some(Ok(_)))
        {
            self.library = Default::default();
            self.routing.selected = None;
        }
        let reload = self.state.library.cards != s.library.cards
            || self.state.phase != s.phase
            || self.state.yaml != s.yaml;
        self.state = s;
        if reload {
            self.proxies = Default::default();
            if matches!(self.page, Proxy | Rules)
                && matches!(self.state.phase.as_str(), "idle" | "running")
            {
                if self.page == Rules {
                    self.routing.rules.clear();
                    send(Message::ReadRules)
                } else {
                    self.proxies.refresh()
                }
            }
        }
        true
    }
    fn app_icon(
        &self,
        name: &str,
        path: &str,
        fallback: Icon,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        if let Some(host) = site_icons::process_brand(name, path)
            && let Some(mark) = self.site_icons.get(host, 19.)
        {
            return mark.into_any_element();
        }
        #[cfg(windows)]
        {
            self.app_icons.element(name, path, fallback, t, cx)
        }
        #[cfg(not(windows))]
        {
            let _ = (name, path, cx);
            icon(fallback, t.muted).into_any_element()
        }
    }
    fn navigate(&mut self, page: Page, cx: &mut Context<Self>) {
        self.editor = Default::default();
        self.library = Default::default();
        self.links.reset();
        #[cfg(windows)]
        self.app_icons.clear();
        self.page = page;
        if page == Links && self.state.phase == "running" {
            self.links.request();
        }
        self.routing = Default::default();
        if page == Rules {
            self.scan(cx);
            send(Message::ReadRules);
        } else if page == Proxy {
            self.proxies.refresh()
        }
    }
    fn sidebar(&self, t: Theme, compact: bool, cx: &mut Context<Self>) -> gpui::Div {
        let logo = self.logo.clone();
        let nav = |page: Page| {
            let (name, glyph) = page.label();
            let selected = self.page == page;
            let fg = if selected { t.ink } else { t.muted };
            t.control()
                .id(name)
                .gap_3()
                .text_color(rgb(fg))
                .when(!selected, |v| v.bg(rgba(0)).border_color(rgba(0)))
                .when(compact, |v| v.px_0().justify_center())
                .cursor_pointer()
                .hover(move |v| v.bg(rgba(if t.dark { 0xffffff12 } else { 0xffffffb0 })))
                .child(icon(glyph, if selected { t.blue } else { fg }))
                .when(!compact, |v| v.child(name))
                .when(
                    page == Settings
                        && matches!(
                            self.state.update.as_ref(),
                            crate::updater::State::Available(_) | crate::updater::State::Ready(_)
                        ),
                    |v| {
                        v.relative().child(
                            div()
                                .absolute()
                                .right(px(6.))
                                .top(px(6.))
                                .size(px(7.))
                                .rounded_full()
                                .bg(rgb(t.blue)),
                        )
                    },
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.navigate(page, cx);
                    cx.notify()
                }))
        };
        let group = |pages: Vec<Page>| col().gap_1().children(pages.into_iter().map(nav));
        col()
            .w(px(if compact { 72. } else { 182. }))
            .flex_none()
            .h_full()
            .px_3()
            .py_4()
            .gap_4()
            .border_r_1()
            .border_color(rgba(t.edge))
            .bg(rgba(if t.dark { 0x09090c66 } else { 0xffffff47 }))
            .child(
                row()
                    .h(px(40.))
                    .flex_none()
                    .justify_center()
                    .gap_2()
                    .child(
                        canvas(
                            |_, _, _| (),
                            move |b, _, w, _| {
                                let _ = w.paint_image(b, b, Default::default(), logo, 0, false);
                            },
                        )
                        .size(px(32.)),
                    )
                    .when(!compact, |x| x.child(title(18.).child("Clash Lite"))),
            )
            .child(
                col()
                    .id("navigation")
                    .overflow_y_scroll()
                    .flex_1()
                    .gap_3()
                    .child(group(vec![Home, Proxy, Files]))
                    .child(t.line())
                    .child(group(vec![Links, Rules, Logs, Test]))
                    .child(div().flex_1())
                    .child(nav(Settings)),
            )
    }
    fn files(&self, t: Theme, cx: &mut Context<Self>) -> gpui::Div {
        let s = &self.state;
        let empty = s.yaml.is_empty();
        t.card().child(
            row()
                .child(icon(Icon::Files, t.blue))
                .child(title(15.).child("当前订阅"))
                .child(t.small().flex_1().min_w_0().truncate().child(if empty {
                    "尚未导入".into()
                } else {
                    s.yaml.clone()
                }))
                .child(
                    t.control()
                        .id("subscriptions")
                        .cursor_pointer()
                        .child(if empty {
                            "导入订阅"
                        } else {
                            "管理订阅"
                        })
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.page = Files;
                            cx.notify()
                        })),
                ),
        )
    }
    fn traffic(&self, t: Theme) -> gpui::Div {
        let r = self.state.rate;
        let metric = |glyph: Icon, c, name: &'static str, value| {
            row()
                .gap_2()
                .flex_1()
                .child(icon(glyph, c))
                .child(t.small().child(name))
                .child(title(18.).child(rate(value)))
        };
        t.card()
            .child(
                row()
                    .justify_between()
                    .child(title(16.).child("实时流量"))
                    .child(t.small().child(if self.samples.is_empty() {
                        "等待采样"
                    } else {
                        "最近 60 次采样"
                    })),
            )
            .child(
                row()
                    .child(metric(Icon::Down, t.blue, "下载", r.map(|v| v.down)))
                    .child(metric(Icon::Up, t.mint, "上传", r.map(|v| v.up))),
            )
            .child(art::plot(
                self.samples.iter().copied().collect(),
                [t.blue, t.mint],
                t.edge,
            ))
    }
    fn network_controls(&self, t: Theme) -> gpui::Div {
        let s = &self.state;
        let running = s.phase == "running";
        let mut options = row().gap_2().flex_wrap();
        for (label, current, next) in [
            (
                "系统代理",
                s.network.system(),
                s.network.with_system(!s.network.system()),
            ),
            ("TUN", s.network.tun(), s.network.with_tun(!s.network.tun())),
        ] {
            let enabled = running && (!s.recovery || current) && !s.library.busy;
            options = options.child(
                row()
                    .id(label)
                    .gap_2()
                    .child(label)
                    .child(
                        row()
                            .w(px(38.))
                            .h(px(22.))
                            .p(px(3.))
                            .rounded_full()
                            .bg(if current {
                                rgb(t.blue)
                            } else {
                                rgba(0x88889966)
                            })
                            .when(current, |v| v.justify_end())
                            .child(div().size(px(16.)).rounded_full().bg(rgb(0xffffff))),
                    )
                    .when(!enabled, |v| v.opacity(0.55))
                    .when(enabled, |v| {
                        v.cursor_pointer()
                            .on_click(move |_, _, _| send(Message::Network(next)))
                    }),
            );
        }
        let note = if s.recovery {
            "恢复未完成，已暂停网络接管。下次启动时会再次检查。"
        } else if !running {
            "启动后可独立开启系统代理和 TUN。TUN 需要管理员权限。"
        } else if s.network.tun() {
            "TUN 正在接管路由和 DNS，请避免与其他 VPN 同时使用。"
        } else if s.network.system() {
            "支持系统代理的应用将使用当前端口。"
        } else {
            "两个开关均已关闭。应用可手动连接上方代理地址。"
        };
        col()
            .gap_2()
            .child(t.line())
            .child(
                row()
                    .justify_between()
                    .flex_wrap()
                    .child(title(14.).child("网络接入"))
                    .child(options),
            )
            .child(t.small().child(note))
            .when_some(s.network_error.clone(), |v, e| {
                v.child(t.small().text_color(rgb(t.warn)).child(e))
            })
    }
    fn status(&self, t: Theme, wide: bool) -> gpui::Div {
        let s = &self.state;
        let running = s.phase == "running";
        let ready = s.available && !s.yaml.is_empty();
        let tone = if s.error.is_some() {
            t.warn
        } else if running {
            t.mint
        } else {
            t.muted
        };
        let hint = if running {
            format!("{}模式   ·   {}", mode(s), s.endpoint)
        } else if s.phase == "starting" {
            "正在检查版本、端口和规则".into()
        } else if ready {
            s.prefs.mixed_port.map_or_else(
                || "使用当前订阅的端口".to_owned(),
                |p| format!("混合 127.0.0.1:{p}"),
            )
        } else {
            "请导入订阅链接或本地文件".into()
        };
        t.card()
            .gap_2()
            .child(
                row()
                    .child(
                        col()
                            .flex_1()
                            .gap_1()
                            .child(
                                row()
                                    .gap_2()
                                    .child(div().size(px(8.)).rounded_full().bg(rgb(tone)))
                                    .child(t.small().child("代理服务")),
                            )
                            .child(title(26.).child(phase(s)))
                            .child(t.small().child(hint)),
                    )
                    .when(wide, |v| {
                        v.child(div().w(px(156.)).child(art::waves(t.dark)))
                    })
                    .when(running, |x| {
                        x.child(t.button("restart", "重启", true, |_| {
                            send(Message::Run(Action::Restart))
                        }))
                    })
                    .child(t.button(
                        "power",
                        if running { "停止" } else { "启动" },
                        running || s.phase == "idle" && ready,
                        move |_| {
                            send(Message::Run(if running {
                                Action::Stop
                            } else {
                                Action::Start
                            }))
                        },
                    )),
            )
            .when(cfg!(windows), |v| v.child(self.network_controls(t)))
            .when_some(s.error.clone(), |v, e| {
                v.child(t.small().text_color(rgb(t.warn)).child(e))
            })
    }
    fn content(&self, t: Theme, width: gpui::Pixels, cx: &mut Context<Self>) -> gpui::Div {
        let s = &self.state;
        let item = |name: &'static str, value: String| {
            row()
                .justify_between()
                .child(name)
                .child(t.small().min_w_0().truncate().child(value))
        };
        let info = |name: &'static str, note: &'static str| {
            t.card()
                .child(title(16.).child(name))
                .child(t.small().child(note))
        };
        let wide = width >= px(880.);
        let columns = width >= px(1210.);
        let base = col().gap_4().pb_6();
        match self.page {
            Home if columns => base
                .flex_row()
                .items_start()
                .child(
                    col()
                        .flex_1()
                        .gap_4()
                        .child(self.status(t, false))
                        .child(self.files(t, cx)),
                )
                .child(col().flex_1().child(self.traffic(t))),
            Home => base
                .child(self.status(t, wide))
                .child(self.files(t, cx))
                .child(self.traffic(t)),
            Proxy => self.proxy_page(t, width, cx),
            Files => self.subscriptions(t, width, cx),
            Links => self.connections(t, width, cx),
            Rules => self.routes(t, cx),
            Logs => self.logs(t, cx),
            Test => base.child(self.sites(t, width, cx)).child(
                info("本地启动检查", "状态来自当前服务。")
                    .child(t.line())
                    .child(item("YAML 配置", selected(&s.yaml)))
                    .child(item("内核状态", phase(s).into()))
                    .child(item(
                        "流量采样",
                        if s.rate.is_some() {
                            "已收到".into()
                        } else {
                            "等待采样".into()
                        },
                    )),
            ),
            Settings => self.settings(t, columns, cx),
        }
    }
}
fn selected(name: &str) -> String {
    if name.is_empty() {
        "未选择"
    } else {
        "已选择"
    }
    .into()
}
impl Render for Dashboard {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let dark = self.state.prefs.dark.unwrap_or(matches!(
            window.appearance(),
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        ));
        let t = Theme::new(dark);
        let width = window.viewport_size().width;
        let (base, tint) = if dark {
            (0x101013, 0x161924)
        } else {
            (0xf1f3f8, 0xe2e9f8)
        };
        #[cfg(windows)]
        if self.caption != Some(dark) && style::sync_caption(window, t, base) {
            self.caption = Some(dark);
        }
        let alpha = if self.opaque { 255 } else { 217 };
        let compact = width < px(820.);
        div()
            .size_full()
            .flex()
            .bg(linear_gradient(
                135.,
                linear_color_stop(rgba((base << 8) | alpha), 0.),
                linear_color_stop(rgba((tint << 8) | alpha), 1.),
            ))
            .text_color(rgb(t.ink))
            .text_size(px(14.))
            .when(cfg!(windows), |x| x.font_family("Microsoft YaHei UI"))
            .child(self.sidebar(t, compact, cx))
            .child(
                col()
                    .flex_1()
                    .h_full()
                    .px_6()
                    .child(
                        row()
                            .h(px(74.))
                            .flex_none()
                            .justify_between()
                            .child(title(22.).child(if self.page == Proxy {
                                "代理组"
                            } else {
                                self.page.label().0
                            }))
                            .child(
                                t.small()
                                    .when(self.state.save_failed, |v| v.text_color(rgb(t.warn)))
                                    .child(if self.state.save_failed {
                                        "保存失败，请检查目录权限"
                                    } else if self.state.network_error.is_some() {
                                        "网络接入需检查"
                                    } else {
                                        match self.state.network {
                                            Mode::Local if self.state.recovery => "系统代理待恢复",
                                            Mode::Local => "",
                                            Mode::Both => "系统代理 + TUN 已开启",
                                            Mode::System => "系统代理已开启",
                                            Mode::Tun => "TUN 已开启",
                                        }
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .id(("page", self.page as usize))
                            .flex_1()
                            .when(self.page != Links, |v| v.overflow_y_scroll())
                            .when(self.page == Links, |v| v.min_h_0().overflow_hidden())
                            .child(self.content(t, width, cx)),
                    ),
            )
            .when(
                matches!(self.page, Rules | Links) && self.routing.selected.is_some(),
                |v| v.child(self.route_picker(t, cx)),
            )
            .when_some(self.library.document.clone(), |v, doc| {
                v.child(self.document_modal(doc, t, cx))
            })
            .when(
                self.state.update_prompt
                    && self.library.document.is_none()
                    && (!matches!(self.page, Rules | Links) || self.routing.selected.is_none()),
                |v| {
                    v.child(settings::update_modal(
                        t,
                        &self.state.update,
                        window.viewport_size().height,
                    ))
                },
            )
    }
}
pub fn run() {
    let (tx, rx) = async_channel::bounded(8);
    std::thread::spawn(move || {
        for line in io::stdin().lock().lines().map_while(Result::ok) {
            if let Ok(event) = serde_json::from_str::<Update>(&line)
                && tx.send_blocking(event).is_err()
            {
                break;
            }
        }
    });
    gpui_platform::application().run(move |cx: &mut App| {
        cx.on_window_closed(|cx, _| cx.quit()).detach();
        let opaque = cfg!(target_os = "linux") || std::env::var_os("CLASHLITE_OPAQUE").is_some();
        // Share the tray pixels with the panel without linking general-purpose image decoders.
        let mut pixels = image::RgbaImage::from_raw(
            64,
            64,
            include_bytes!(concat!(env!("OUT_DIR"), "/tray.rgba")).to_vec(),
        )
        .unwrap();
        let options = WindowOptions {
            icon: Some(Arc::new(pixels.clone())),
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(980.), px(650.)),
                cx,
            ))),
            window_min_size: Some(size(px(640.), px(460.))),
            titlebar: Some(TitlebarOptions {
                title: Some("Clash Lite".into()),
                ..Default::default()
            }),
            window_background: if opaque {
                WindowBackgroundAppearance::Opaque
            } else if cfg!(windows) {
                WindowBackgroundAppearance::MicaBackdrop
            } else {
                WindowBackgroundAppearance::Blurred
            },
            ..Default::default()
        };
        let opening = cx.open_window(options, move |window, cx| {
            cx.new(|cx: &mut Context<Dashboard>| {
                // GPUI reapplies the system title-bar mode on WM_SETTINGCHANGE,
                // even if the app has an explicit light/dark preference.
                #[cfg(windows)]
                cx.observe_window_appearance(window, |this, _, cx| {
                    this.caption = None;
                    cx.notify();
                })
                .detach();
                cx.observe_window_visibility(window, |_, _, window, cx| {
                    if window.is_visible() {
                        cx.notify();
                    }
                })
                .detach();
                Dashboard {
                    state: Status::default(),
                    page: Home,
                    proxies: Default::default(),
                    editor: Default::default(),
                    library: Default::default(),
                    routing: Default::default(),
                    samples: VecDeque::new(),
                    events: VecDeque::new(),
                    log_filter: 0,
                    probes: Default::default(),
                    links: Default::default(),
                    #[cfg(windows)]
                    app_icons: Default::default(),
                    #[cfg(windows)]
                    caption: None,
                    opaque,
                    site_icons: site_icons::SiteIcons::preload(),
                    logo: {
                        for pixel in pixels.pixels_mut() {
                            pixel.0.swap(0, 2)
                        }
                        Arc::new(RenderImage::new([image::Frame::new(pixels)]))
                    },
                }
            })
        });
        cx.spawn(async move |cx| {
            let Ok(handle) = opening.await else {
                cx.update(|cx| cx.quit());
                return;
            };
            cx.update(|cx| cx.activate(true));
            while let Ok(update) = rx.recv().await {
                if handle
                    .update(cx, |this, window, cx| match update {
                        Update::Status(s) => {
                            let initial = this.state.phase.is_empty();
                            let repaint = this.receive(s);
                            if this.page == Links
                                && this.state.phase == "running"
                                && window.is_visible()
                            {
                                this.links.request();
                            }
                            if !this.state.library.busy
                                && let Some(doc) = &this.library.document
                            {
                                doc.update(cx, |d, _| d.unlock());
                            }
                            if initial && this.page == Rules {
                                this.scan(cx);
                            }
                            if repaint && window.is_visible() {
                                cx.notify();
                            }
                        }
                        Update::Flows((token, result)) => {
                            if this.page == Links
                                && this.state.phase == "running"
                                && token == this.links.token
                                && window.is_visible()
                            {
                                this.links.accept(result, std::time::Instant::now());
                                cx.notify();
                            }
                        }
                        Update::Groups(mut reply) => {
                            if let Ok(snapshot) = &mut reply
                                && let Some(rules) = snapshot.rules.take()
                            {
                                if this.page != Rules {
                                    return;
                                }
                                this.routing.rules = rules;
                            }
                            this.proxies.receive(reply);
                            if matches!(this.page, Proxy | Rules | Links) && window.is_visible() {
                                cx.notify();
                            }
                        }
                        Update::Light => {
                            if this.library.document.is_none() {
                                window.remove_window();
                            } else {
                                window.activate_window();
                            }
                        }
                        Update::Navigate(_) if this.library.document.is_some() => {}
                        Update::Navigate(page) => {
                            this.navigate(page, cx);
                            cx.notify();
                        }
                        Update::Focus => {
                            cx.activate(true);
                            window.activate_window();
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::Rate;

    fn panel() -> Dashboard {
        Dashboard {
            state: Status::default(),
            page: Home,
            proxies: Default::default(),
            editor: Default::default(),
            library: Default::default(),
            routing: Default::default(),
            samples: VecDeque::new(),
            events: VecDeque::new(),
            log_filter: 0,
            probes: Default::default(),
            links: Default::default(),
            #[cfg(windows)]
            app_icons: Default::default(),
            #[cfg(windows)]
            caption: None,
            opaque: true,
            site_icons: Default::default(),
            logo: Arc::new(RenderImage::new([image::Frame::new(
                image::RgbaImage::new(1, 1),
            )])),
        }
    }

    #[test]
    fn traffic_is_bounded_and_resets_when_stopped() {
        let mut panel = panel();
        for up in 0..=LIMIT as u64 {
            panel.receive(Status {
                phase: "running".into(),
                rate: Some(Rate { up, down: up * 2 }),
                ..Default::default()
            });
        }
        assert_eq!(panel.samples.len(), LIMIT);
        assert_eq!(panel.samples.front(), Some(&[2, 1]));
        assert_eq!(panel.events.len(), 1);
        panel.receive(Status {
            phase: "idle".into(),
            ..Default::default()
        });
        assert!(panel.samples.is_empty());
        assert_eq!(panel.events.len(), 2);
    }

    #[test]
    fn only_visible_metrics_need_traffic_updates() {
        let mut panel = panel();
        let mut s = Status {
            phase: "running".into(),
            ..Default::default()
        };
        assert!(panel.receive(s.clone()));
        panel.page = Test;
        s.rate = Some(Rate { up: 0, down: 0 });
        assert!(panel.receive(s.clone()));
        for page in [Test, Settings, Files, Logs, Rules, Proxy] {
            panel.page = page;
            assert!(!panel.receive(s.clone()));
        }
        panel.page = Links;
        assert!(panel.receive(s.clone()));
        panel.page = Home;
        for _ in panel.samples.len()..LIMIT {
            assert!(panel.receive(s.clone()));
        }
        assert!(!panel.receive(s.clone()));
        s.rate = Some(Rate { up: 1, down: 0 });
        assert!(panel.receive(s.clone()));
        assert!(panel.receive(s.clone())); // Previous spike moves left.
        panel.page = Files;
        s.library.busy = true;
        assert!(panel.receive(s));
    }

    #[test]
    fn setup_requires_configuration_and_surfaces_errors() {
        let mut state = Status {
            phase: "idle".into(),
            available: true,
            ..Default::default()
        };
        assert_eq!(phase(&state), "未启动");
        state.yaml = "local.yaml".into();
        assert_eq!(phase(&state), "准备就绪");
        state.error = Some("配置错误".into());
        assert_eq!(phase(&state), "已停止");
    }
}
