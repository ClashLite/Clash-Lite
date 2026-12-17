//! NSH window and tray. Closing the window hides it. Quit is explicit.
use crate::commands::{self, can_start};
use crate::preferences::{Change, Page};
use crate::service::{Action, Message};
use crate::session;
use crate::subscriptions::{Operation, Source};
mod apps;
mod components;
#[cfg(windows)]
mod exe_icon;
mod icons;
mod pages;
mod site_icons;
use components::*;
use nsh_base::button;
use pages::*;
#[derive(Clone, Copy)]
struct Inputs {
    owner: Owner,
    #[cfg(windows)]
    icon_rev: Signal<u64>,
    catalog: Signal<std::rc::Rc<Vec<apps::Application>>>,
    scanning: Signal<bool>,
    route_open: Signal<bool>,
    retarget: Signal<Option<crate::routing::Rule>>,
    url: Signal<String>,
    files: Editor,
    checks: Checks,
    proxy: Filter,
    flow_rev: Signal<u64>,
    links: Filter,
    rules: Filter,
    logs: Filter,
    flips: Signal<std::collections::HashSet<String>>,
    more: Signal<std::collections::HashSet<String>>,
    columns: Signal<usize>,
    layout: Signal<usize>,
    settings_query: Signal<String>,
    speed_group: Signal<String>,
    sort: Signal<(usize, bool)>,
    site: Signal<bool>,
    notice: Signal<String>,
    port_error: Signal<bool>,
    process: Signal<String>,
    target: Signal<String>,
    port: Signal<String>,
}

use nsh_core::desktop::{QuitMode, WindowAttributes};
use nsh_core::element::desktop::{self, MenuItem, set_quit_mode, set_tray, tray, window};
use nsh_core::prelude::*;

const PAGES: [(Page, &str); 8] = [
    (Page::Home, "首页"),
    (Page::Proxy, "代理"),
    (Page::Files, "订阅"),
    (Page::Links, "连接"),
    (Page::Rules, "规则"),
    (Page::Logs, "日志"),
    (Page::Test, "测试"),
    (Page::Settings, "设置"),
];

#[component]
pub fn App() -> impl IntoElement {
    set_quit_mode(QuitMode::Explicit);
    let open = signal(session::start_open());
    let page = signal(session::status().prefs.page);
    let rev = signal(0u64);
    let collapsed = signal(false);
    let inputs = Inputs::new();
    #[cfg(windows)]
    icons::init(inputs.icon_rev);
    effect(move || {
        let visible = open.get();
        session::VISIBLE.store(visible, std::sync::atomic::Ordering::Relaxed);
        session::set_page(page.get());
        set_tray(menu(open, page));
        if visible {
            refresh(page.get());
            if page.get() == Page::Rules {
                inputs.scan_apps();
            }
        }
    });
    let wake = session::take_wake();
    let open_task = open;
    set_color_scheme(appearance(session::status().prefs.dark));
    let page_task = page;
    let rev_task = rev;
    spawn(async move {
        let mut started = false;
        let mut last_check = (String::new(), None);
        loop {
            if wake.recv().await.is_err() {
                break;
            }
            if session::quit_requested() {
                #[cfg(debug_assertions)]
                if session::data_dir().ends_with(crate::DEV_DIR) {
                    let visible = if open_task.get_untracked() {
                        b"1"
                    } else {
                        b"0"
                    };
                    let _ = std::fs::write(session::data_dir().join("dev-visible"), visible);
                }
                desktop::quit();
                break;
            }
            if session::take_show() {
                open_task.set(true);
            }
            inputs
                .flow_rev
                .set(inputs.flow_rev.get_untracked().wrapping_add(1));
            if !session::take_shell_change() {
                continue;
            }
            let status = session::status();
            if !started && session::INITIALIZED.load(std::sync::atomic::Ordering::Acquire) {
                started = true;
                page_task.set(status.prefs.page);
                inputs.port.set(
                    status
                        .prefs
                        .mixed_port
                        .map(|v| v.to_string())
                        .unwrap_or_default(),
                );
                set_color_scheme(appearance(status.prefs.dark));
            }
            inputs.files.complete(&status);
            let key = (status.yaml, status.http_port);
            if key != last_check {
                inputs.route_open.set(false);
                inputs.retarget.set(None);
                inputs.checks.reset();
                last_check = key;
            }
            rev_task.set(rev_task.get_untracked().wrapping_add(1));
            set_tray(menu(open_task, page_task));
        }
    });
    let shown = open;
    let current = page;
    window()
        .id("clash-lite")
        .title("Clash Lite")
        .open(move || shown.get())
        .restore_bounds(true)
        .attributes({
            let mut attrs = WindowAttributes::default();
            attrs.close_on_press = Some(false);
            attrs
        })
        .on_close_press(move |_| shown.set(false))
        .content(move || dynamic(move || shell(shown, current, rev, collapsed, inputs)))
}

// A click can immediately replace its own button. Keep work that updates
// app state alive until the application is disposed, across page rebuilds.
fn run_task(owner: Owner, task: impl Future<Output = ()> + 'static) {
    owner.run(|| {
        spawn(task);
    });
}
impl Inputs {
    fn new() -> Self {
        Self {
            owner: Owner::current(),
            #[cfg(windows)]
            icon_rev: signal(0),
            catalog: signal(Default::default()),
            scanning: signal(false),
            route_open: signal(false),
            retarget: signal(None),
            url: signal(String::new()),
            files: Editor::new(),
            checks: Checks::new(),
            proxy: Filter::new(),
            flow_rev: signal(0),
            links: Filter::new(),
            rules: Filter::new(),
            logs: Filter::new(),
            flips: signal(Default::default()),
            more: signal(Default::default()),
            columns: signal(4),
            layout: signal(830),
            settings_query: signal(String::new()),
            speed_group: signal(String::new()),
            sort: signal((0, true)),
            site: signal(false),
            notice: signal(String::new()),
            port_error: signal(false),
            process: signal(String::new()),
            target: signal(String::new()),
            port: signal(
                session::status()
                    .prefs
                    .mixed_port
                    .map(|v| v.to_string())
                    .unwrap_or_default(),
            ),
        }
    }

    fn scan_apps(self) {
        if self.scanning.get_untracked() {
            return;
        }
        self.scanning.set(true);
        let (tx, rx) = async_channel::bounded(1);
        std::thread::spawn(move || {
            let _ = tx.send_blocking(apps::discover());
        });
        run_task(self.owner, async move {
            if let Ok(items) = rx.recv().await {
                self.catalog.set(std::rc::Rc::new(items));
            }
            self.scanning.set(false);
        });
    }
}
fn navigate(page: Signal<Page>, id: Page) {
    page.set(id);
}
fn refresh(id: Page) {
    match id {
        Page::Links => session::send(Message::Connections(0)),
        Page::Proxy | Page::Rules | Page::Test => {
            session::send(Message::Proxy(crate::proxy::Request::Refresh))
        }
        _ => {}
    }
    if id == Page::Rules {
        session::send(Message::ReadRules);
    }
}
fn shell(
    open: Signal<bool>,
    page: Signal<Page>,
    rev: Signal<u64>,
    collapsed: Signal<bool>,
    inputs: Inputs,
) -> impl IntoElement {
    let _ = rev.get();
    let _ = open.get();
    let current = page.get();
    let status = session::status();
    let running = status.phase == "running";
    let title = PAGES.iter().find(|p| p.0 == current).unwrap().1;
    let content = if current == Page::Home {
        home(page, inputs.layout.get()).into_element()
    } else {
        page_body(page, inputs)
    };
    view()
        .flex_1()
        .flex_row()
        .bg(rgb(rail()))
        .text_color(rgb(ink()))
        .text_size(px(14.))
        .child(sidebar(page, collapsed))
        .child(
            view()
                .flex_1()
                .bg(rgb(tone(
                    if current == Page::Links {
                        0x18191f
                    } else if current == Page::Settings {
                        0x1e2028
                    } else {
                        0x303136
                    },
                    0xebeef6,
                )))
                .rounded_tl(px(24.))
                .rounded_bl(px(24.))
                .p_6()
                .gap_5()
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(text(title).font_weight(FontWeight::BOLD).text_size(px(22.)))
                        .when(current == Page::Settings, |v| {
                            v.child(
                                view()
                                    .w(px(210.))
                                    .flex_row()
                                    .child(field(inputs.settings_query, "搜索设置")),
                            )
                        })
                        .when(current != Page::Settings, |v| {
                            v.child(
                                view()
                                    .flex_row()
                                    .gap_2()
                                    .items_center()
                                    .child(
                                        view()
                                            .w(px(8.))
                                            .h(px(8.))
                                            .rounded(px(4.))
                                            .bg(rgb(if running { 0x26bf91 } else { muted() })),
                                    )
                                    .child(
                                        text(commands::phase_label(&status))
                                            .text_size(px(12.))
                                            .text_color(rgb(muted())),
                                    ),
                            )
                        }),
                )
                .child(
                    view()
                        .flex_1()
                        .rounded(px(if current == Page::Settings { 10. } else { 18. }))
                        .overflow_hidden()
                        .on_layout(move |frame: &nsh_core::Bounds<nsh_core::Points>| {
                            let width = frame.size.width.0 as usize;
                            if width > 0 && width != inputs.layout.get_untracked() {
                                inputs.layout.set(width);
                            }
                        })
                        .child(if current == Page::Links {
                            content
                        } else {
                            scroll()
                                .flex_1()
                                .child(
                                    view()
                                        .gap_4()
                                        .pb_3()
                                        .when(status.save_failed, |v| {
                                            v.child(
                                                text("保存失败，请检查目录权限")
                                                    .text_color(rgb(0xe66767)),
                                            )
                                        })
                                        .child(content),
                                )
                                .into_element()
                        }),
                ),
        )
        .when(status.update_prompt, |v| v.child(pages::update_dialog()))
}
fn sidebar(page: Signal<Page>, collapsed: Signal<bool>) -> impl IntoElement {
    let small = collapsed.get();
    let header = view()
        .flex_row()
        .items_center()
        .justify_center()
        .gap_2()
        .h(px(48.))
        .when(!small, |v| {
            v.child(
                svg(nsh_core::element::ImageSrc::svg_markup(LOGO))
                    .w(px(32.))
                    .h(px(32.)),
            )
            .child(
                text("Clash Lite")
                    .text_size(px(18.))
                    .font_weight(FontWeight::BOLD),
            )
        })
        .child(sidebar_toggle(collapsed));
    let nav = move |id, label: &'static str| {
        let selected = page.get() == id;
        let base = if selected {
            tone(0x303032, 0xe5e6ea)
        } else {
            rail()
        };
        interactive(button())
            .on_press(move || navigate(page, id))
            .accessibility_label(label)
            .flex_row()
            .items_center()
            .gap_3()
            .when(small, |v| v.justify_center())
            .when(!small, |v| v.px_4())
            .h(px(40.))
            .rounded(px(16.))
            .bg(rgb(base))
            .text_color(rgb(if selected { ink() } else { muted() }))
            .child(
                view()
                    .text_color(rgb(if selected { accent() } else { muted() }))
                    .child(glyph(id)),
            )
            .when(!small, |v| {
                v.child(text(label).font_weight(FontWeight::MEDIUM))
            })
    };
    let mut items = view().gap_1();
    for (id, label) in PAGES {
        if id == Page::Settings {
            continue;
        }
        if id == Page::Links {
            items = items.child(view().my_3().h(px(1.)).bg(rgb(edge())));
        }
        items = items.child(nav(id, label));
    }
    view()
        .w(px(if small { 72. } else { 198. }))
        .px_3()
        .py_4()
        .gap_4()
        .bg(rgb(rail()))
        .child(header)
        .child(scroll().flex_1().child(items))
        .child(nav(Page::Settings, "设置"))
}
fn page_body(page: Signal<Page>, inputs: Inputs) -> AnyElement {
    match page.get() {
        Page::Home => unreachable!(),
        Page::Proxy => proxies(inputs, page).into_element(),
        Page::Files => files(inputs).into_element(),
        Page::Links => links(inputs, page).into_element(),
        Page::Rules => rules(inputs, page).into_element(),
        Page::Logs => logs(inputs).into_element(),
        Page::Test => tests(inputs, page).into_element(),
        Page::Settings => settings(inputs).into_element(),
    }
}

fn home(page: Signal<Page>, width: usize) -> impl IntoElement {
    let s = session::status();
    let running = s.phase == "running";
    let empty = s.yaml.is_empty();
    let columns = width >= 964;
    let phase = match s.phase.as_str() {
        "running" => "运行中",
        "starting" => "正在校验配置",
        "idle" if s.error.is_some() => "已停止",
        "idle" if s.available && !empty => "准备就绪",
        "idle" => "未启动",
        _ => "正在连接后台",
    };
    let hint = if running {
        format!(
            "{}模式   ·   {}",
            match s.mode.as_str() {
                "rule" => "规则",
                "direct" => "直连",
                "global" => "全局",
                other => other,
            },
            s.endpoint
        )
    } else if s.phase == "starting" {
        "正在检查版本、端口和规则".into()
    } else if empty {
        "请导入订阅链接或本地文件".into()
    } else {
        s.prefs.mixed_port.map_or_else(
            || "使用当前订阅的端口".to_string(),
            |p| format!("混合 127.0.0.1:{p}"),
        )
    };
    let files = card(
        view()
            .flex_row()
            .items_center()
            .gap_3()
            .child(glyph(Page::Files))
            .child(title("当前订阅"))
            .child(
                view().flex_1().child(
                    text(if empty {
                        "尚未导入".to_string()
                    } else {
                        s.yaml.clone()
                    })
                    .number_of_lines(1)
                    .text_color(rgb(muted())),
                ),
            )
            .child(action(
                if empty {
                    "导入订阅"
                } else {
                    "管理订阅"
                },
                true,
                move || navigate(page, Page::Files),
            )),
    );
    let hero = view()
        .flex_row()
        .gap_2()
        .items_center()
        .child(
            view()
                .flex_1()
                .gap_1()
                .child(
                    view()
                        .flex_row()
                        .gap_2()
                        .items_center()
                        .child(view().w(px(8.)).h(px(8.)).rounded(px(4.)).bg(rgb(
                            if s.error.is_some() {
                                latency(0)
                            } else if running {
                                0x26bf91
                            } else {
                                muted()
                            },
                        )))
                        .child(subtle("代理服务")),
                )
                .child(text(phase).text_size(px(26.)).font_weight(FontWeight::BOLD))
                .child(subtle(hint)),
        )
        .when(!columns && width >= 690, |v| {
            v.child(
                svg(nsh_core::element::ImageSrc::svg_markup(HORIZON))
                    .w(px(156.))
                    .h(px(84.)),
            )
        })
        .when(running, |v| {
            v.child(action("重启", true, || {
                session::send(Message::Run(Action::Restart))
            }))
        })
        .child(action(
            if running { "停止" } else { "启动" },
            running || can_start(&s),
            move || {
                session::send(Message::Run(if running {
                    Action::Stop
                } else {
                    Action::Start
                }))
            },
        ));
    let mut switches = view().flex_row().flex_wrap().gap_4();
    for (key, label, active) in [
        ("system", "系统代理", s.network.system()),
        ("tun", "TUN 模式", s.network.tun()),
    ] {
        let enabled = cfg!(windows) && (running || active);
        switches = switches.child(switch(label, active, enabled, move || {
            if let Some(msg) = commands::command(key, &session::status()) {
                session::send(msg);
            }
        }));
    }
    let mut metrics = view().flex_row().gap_5();
    let rates = s.rate.as_ref();
    for (label, value, color) in [
        ("↓  下载", rates.map(|r| r.down), accent()),
        ("↑  上传", rates.map(|r| r.up), tone(0x49dbbc, 0x008571)),
    ] {
        let rate = match value {
            None => "—".into(),
            Some(n) if n < 1024 => format!("{n} B/s"),
            Some(n) => crate::bandwidth::speed(n),
        };
        metrics = metrics.child(
            view()
                .flex_row()
                .items_center()
                .gap_3()
                .flex_1()
                .child(text(label).text_color(rgb(color)))
                .child(
                    text(rate)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_size(px(18.)),
                ),
        );
    }
    let plot = traffic_plot(&s.samples, edge(), accent(), tone(0x49dbbc, 0x008571));
    let traffic = view()
        .p_5()
        .rounded(px(24.))
        .bg(rgb(surface()))
        .border_1()
        .border_color(rgb(edge()))
        .gap_4()
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    text("实时流量")
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_size(px(16.)),
                )
                .child(
                    text(if rates.is_some() {
                        "最近 61 次采样"
                    } else {
                        "等待连接"
                    })
                    .text_size(px(12.))
                    .text_color(rgb(muted())),
                ),
        )
        .child(metrics)
        .child(
            svg(nsh_core::element::ImageSrc::svg_markup(&plot))
                .w_full()
                .h(px(96.)),
        );
    let status = view()
        .gap_3()
        .child(hero)
        .when_some(s.error.or(s.network_error), |v, e| {
            v.child(text(e).text_color(rgb(0xf07070)))
        })
        .child(switches)
        .child(
            text(if s.recovery {
                "恢复未完成，已暂停网络接管。下次启动时会再次检查。"
            } else if !cfg!(windows) {
                "可在应用中手动填写本地代理地址。"
            } else if !running {
                "启动后可独立开启系统代理和 TUN。TUN 需要管理员权限。"
            } else if s.network.tun() {
                "TUN 正在接管路由和 DNS，请避免与其他 VPN 同时使用。"
            } else if s.network.system() {
                "支持系统代理的应用将使用当前端口。"
            } else {
                "系统代理与 TUN 均已关闭，可手动使用上方代理地址。"
            })
            .text_color(rgb(muted()))
            .text_size(px(12.)),
        );
    let left = view().gap_4().child(card(status)).child(files);
    if columns {
        view()
            .flex_row()
            .items_start()
            .gap_4()
            .child(left.flex_1())
            .child(view().flex_1().child(traffic))
    } else {
        left.child(traffic)
    }
}
fn theme_button(
    label: &'static str,
    value: Option<bool>,
    current: Option<bool>,
) -> impl IntoElement {
    let selected = current == value;
    let hover = tone(0x383b48, 0xe1e6ef);
    button()
        .cursor_pointer()
        .selected(selected)
        .w(px(54.))
        .h(px(30.))
        .rounded(px(7.))
        .items_center()
        .justify_center()
        .when(selected, |b| b.bg(rgb(tone(0x424655, 0xffffff))))
        .when(!selected, |b| b.hover(move |s| s.bg(rgb(hover))))
        .on_press(move || {
            set_color_scheme(appearance(value));
            session::send(Message::Set(Change::Theme(value)));
        })
        .child(text(label).text_size(px(13.)).text_color(rgb(if selected {
            ink()
        } else {
            muted()
        })))
}

fn reveal(id: &str) {
    let dir = session::data_dir();
    let folder = match id {
        "bin" => std::env::current_exe()
            .ok()
            .and_then(|path| path.parent().map(|path| path.to_owned()))
            .unwrap_or(dir),
        "profiles" => dir.join("profiles"),
        _ => dir,
    };
    commands::reveal_folder(&folder);
}

fn update_label(state: &crate::updater::State) -> String {
    use crate::updater::State::*;
    match state {
        Idle => "尚未检查更新".into(),
        Checking => "正在检查更新".into(),
        Empty | Current => "已是当前版本".into(),
        Missing(err) | Failed(err) => err.clone(),
        Available(pkg) => format!("可更新到 {}", pkg.version),
        Downloading {
            received, package, ..
        } => {
            format!("正在下载 {}（{received} 字节）", package.version)
        }
        Verifying(_) => "正在校验".into(),
        Ready(pkg) => format!("{} 已下载", pkg.version),
    }
}

fn menu(open: Signal<bool>, page: Signal<Page>) -> nsh_core::element::desktop::Tray {
    let status = session::status();
    let label = commands::phase_label(&status);
    let running = status.phase == "running";
    let show = move |id: Page| {
        page.set(id);
        open.set(true);
    };
    tray()
        .icon(icons::tray_image(&status))
        .tooltip(format!("Clash Lite · {label}"))
        .on_click(move |_| open.set(true))
        .menu([
            MenuItem::new("仪表板").on_select(move || show(Page::Home)),
            MenuItem::separator(),
            MenuItem::new(label).disabled(true),
            MenuItem::new("启动")
                .disabled(!can_start(&status))
                .on_select(|| session::send(Message::Run(Action::Start))),
            MenuItem::new("停止")
                .disabled(!running)
                .on_select(|| session::send(Message::Run(Action::Stop))),
            MenuItem::new("重启")
                .disabled(!running)
                .on_select(|| session::send(Message::Run(Action::Restart))),
            MenuItem::separator(),
            MenuItem::submenu(
                match status.mode.as_str() {
                    "rule" => "出站模式 (规则)",
                    "global" => "出站模式 (全局)",
                    "direct" => "出站模式 (直连)",
                    _ => "出站模式",
                },
                [
                    MenuItem::new("规则")
                        .checked(running && status.mode == "rule")
                        .disabled(!running)
                        .on_select(|| {
                            session::send(Message::Proxy(crate::proxy::Request::Mode(
                                "rule".into(),
                            )))
                        }),
                    MenuItem::new("全局")
                        .checked(running && status.mode == "global")
                        .disabled(!running)
                        .on_select(|| {
                            session::send(Message::Proxy(crate::proxy::Request::Mode(
                                "global".into(),
                            )))
                        }),
                    MenuItem::new("直连")
                        .checked(running && status.mode == "direct")
                        .disabled(!running)
                        .on_select(|| {
                            session::send(Message::Proxy(crate::proxy::Request::Mode(
                                "direct".into(),
                            )))
                        }),
                ],
            ),
            profile_menu(&status, move || show(Page::Files)),
            node_menu(&status, move || show(Page::Proxy)),
            MenuItem::separator(),
            MenuItem::new("系统代理")
                .checked(status.network.system())
                .disabled(!cfg!(windows))
                .on_select(|| {
                    if let Some(msg) = commands::command("system", &session::status()) {
                        session::send(msg);
                    }
                }),
            MenuItem::new("TUN 模式")
                .checked(status.network.tun())
                .disabled(!cfg!(windows))
                .on_select(|| {
                    if let Some(msg) = commands::command("tun", &session::status()) {
                        session::send(msg);
                    }
                }),
            MenuItem::separator(),
            MenuItem::new("轻量模式")
                .checked(!open.get_untracked())
                .on_select(move || open.set(!open.get_untracked())),
            MenuItem::submenu(
                "打开目录",
                [
                    MenuItem::new("数据目录").on_select(|| reveal("data")),
                    MenuItem::new("订阅目录").on_select(|| reveal("profiles")),
                    MenuItem::new("程序目录").on_select(|| reveal("bin")),
                ],
            ),
            MenuItem::submenu(
                "更多",
                [
                    MenuItem::new("连接").on_select(move || show(Page::Links)),
                    MenuItem::new("日志").on_select(move || show(Page::Logs)),
                    MenuItem::new("设置").on_select(move || show(Page::Settings)),
                ],
            ),
            MenuItem::separator(),
            MenuItem::new("退出").on_select(|| session::send(Message::Quit)),
        ])
}

fn profile_menu(status: &crate::service::Status, manage: impl Fn() + 'static) -> MenuItem {
    let mut items = vec![MenuItem::new("管理订阅").on_select(manage)];
    for card in status.library.cards.iter().take(40) {
        let id = format!("sub:{}", card.id);
        items.push(
            MenuItem::new(card.name.clone())
                .checked(card.active)
                .disabled(status.library.busy || card.active)
                .on_select(move || {
                    if let Some(msg) = commands::command(&id, &session::status()) {
                        session::send(msg);
                    }
                }),
        );
    }
    MenuItem::submenu("订阅", items)
}

fn node_menu(status: &crate::service::Status, manage: impl Fn() + 'static) -> MenuItem {
    let mut items = vec![MenuItem::new("管理代理").on_select(manage)];
    if status.phase == "running"
        && let Some(snapshot) = session::groups()
    {
        for group in snapshot
            .groups
            .iter()
            .filter(|g| g.selectable() && (g.name != "GLOBAL" || snapshot.mode == "global"))
            .take(12)
        {
            let mut nodes = Vec::new();
            for node in group.members.iter().take(32) {
                let id = serde_json::to_string(&(&group.name, node)).unwrap_or_default();
                let title = if node == &group.now {
                    format!("✓ {node}")
                } else {
                    node.clone()
                };
                nodes.push(MenuItem::new(title).on_select(move || {
                    if let Some(msg) = commands::command(&id, &session::status()) {
                        session::send(msg);
                    }
                }));
            }
            items.push(MenuItem::submenu(group.name.clone(), nodes));
        }
    }
    MenuItem::submenu("代理", items)
}

fn appearance(value: Option<bool>) -> Appearance {
    match value {
        None => Appearance::System,
        Some(true) => Appearance::Dark,
        Some(false) => Appearance::Light,
    }
}
fn traffic_plot(
    samples: &std::collections::VecDeque<(u64, u64)>,
    grid: u32,
    download: u32,
    upload: u32,
) -> String {
    let mut plot = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 600 96" preserveAspectRatio="none"><path stroke="#{:06x}" fill="none" d="M0 6H600M0 34H600M0 62H600M0 90H600"/>"##,
        grid
    );
    let peak = samples
        .iter()
        .map(|(d, u)| (*d).max(*u))
        .max()
        .unwrap_or(0)
        .max(1) as f64;
    for (down, color) in [(true, download), (false, upload)] {
        let mut points = String::new();
        for (i, (d, u)) in samples.iter().rev().enumerate() {
            let y = 90. - 84. * (if down { *d } else { *u }) as f64 / peak;
            points.push_str(&format!("{},{y:.1} ", 600 - i * 10));
        }
        if !points.is_empty() {
            plot.push_str(&format!(r##"<polyline points="{points}" fill="none" stroke="#{color:06x}" stroke-width="2"/>"##));
        }
    }
    plot.push_str("</svg>");
    plot
}
#[cfg(test)]
mod dashboard_test {
    use super::*;
    #[component]
    fn Preview() -> impl IntoElement {
        let i = Inputs::new();
        let visible = signal(true);
        let page = signal(Page::Files);
        let rev = signal(0);
        let collapsed = signal(false);
        dynamic(move || shell(visible, page, rev, collapsed, i))
    }

    #[test]
    fn edit_local_and_navigate() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("demo.yaml");
        std::fs::write(&path, "rules:\n  - MATCH,DIRECT\n").unwrap();
        session::install(dir.path().to_owned(), true, true);
        let mut state = session::status();
        state.phase = "running".into();
        state.yaml = "demo.yaml".into();
        state.library.cards.push(crate::subscriptions::Card {
            id: 1,
            name: "demo".into(),
            origin: "demo.yaml".into(),
            local: Some(path.clone()),
            active: true,
            updated: 0,
            remote: false,
            nodes: None,
            routes: Default::default(),
            interval: None,
        });
        session::note_status(state);
        session::note_flows((
            0,
            Ok((0..100)
                .map(|n| crate::connections::Flow {
                    id: n.to_string(),
                    host: format!("row-{n}.test"),
                    down: n,
                    ..Default::default()
                })
                .collect()),
        ));
        let config = nsh_engine::EngineConfig {
            ui_sets: vec![nsh_base::registry_of([
                nsh_base::parts::core as nsh_base::parts::Part
            ])],
            ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<Preview>())
        };
        let mut app = nsh_testing::Headless::start(config).unwrap();
        app.set_viewport(nsh_core::Size::new(px(1100.), px(720.)))
            .unwrap();
        app.wait_for("编辑文件").unwrap();
        app.press("编辑文件").unwrap();
        app.wait_for("保存并应用").unwrap();
        app.press("取消").unwrap();
        app.wait_for("编辑文件").unwrap();
        std::fs::remove_file(&path).unwrap();
        app.press("编辑文件").unwrap();
        app.wait_for("无法读写配置，请检查文件路径与权限。")
            .unwrap();
        std::fs::write(&path, "rules:\r\n  - MATCH,DIRECT\r\n").unwrap();
        app.press("编辑文件").unwrap();
        app.wait_for("保存并应用").unwrap();
        app.press("取消").unwrap();
        for (page, expected) in [
            ("首页", "实时流量"),
            ("代理", "测试延迟"),
            ("连接", "暂停刷新"),
            ("规则", "应用与网站分流"),
            ("日志", "清空"),
            ("测试", "网站连通性"),
            ("设置", "本地代理"),
            ("订阅", "编辑文件"),
        ] {
            if page == "首页" || page == "设置" {
                app.set_viewport(nsh_core::Size::new(px(1450.), px(840.)))
                    .unwrap();
            } else if page == "代理" {
                app.set_viewport(nsh_core::Size::new(px(980.), px(650.)))
                    .unwrap();
            }
            app.press(page).unwrap();
            app.wait_for(expected).unwrap();
            if page == "连接" {
                app.wait_for("row-0.test").unwrap();
                app.scroll("text:row-0.test", px(8000.)).unwrap();
                app.wait_for("row-99.test").unwrap();
                app.press("下载量").unwrap();
                app.wait_for("row-99.test").unwrap();
            }
            if page == "代理" {
                app.press("测试延迟").unwrap();
            }
            if page == "日志" {
                app.press("ERROR").unwrap();
                app.wait_for("暂无匹配记录").unwrap();
                app.press("全部").unwrap();
            }
            if page == "规则" {
                assert!(!app.shows("指定网站节点"));
                app.press("＋").unwrap();
                app.press("GitHub").unwrap();
                app.wait_for("分流设置").unwrap();
                app.press("关闭").unwrap();
            }
        }
        let (tx, rx) = std::sync::mpsc::channel();
        session::bind_commands(tx);
        assert!(rx.try_iter().any(
            |m| matches!(m,Message::Proxy(crate::proxy::Request::Delay(ref g)) if g=="GLOBAL")
        ));
        app.press("编辑文件").unwrap();
        app.wait_for("保存并应用").unwrap();
        app.wait_for("text:2").unwrap();
        app.press("全部折叠").unwrap();
        app.wait_for_gone("text:2", std::time::Duration::from_secs(2))
            .unwrap();
        app.press("全部展开").unwrap();
        app.wait_for("text:2").unwrap();
        app.type_text("id:document-text", "new-").unwrap();
        app.press("全部折叠").unwrap();
        app.press("保存并应用").unwrap();
        let Some(Operation::SaveLocal { id, original, text }) =
            rx.try_iter().find_map(|msg| match msg {
                Message::Subscription(op) => Some(op),
                _ => None,
            })
        else {
            panic!("missing save request")
        };
        assert_eq!(id, 1);
        assert_eq!(text, "new-rules:\r\n  - MATCH,DIRECT\r\n");
        assert_eq!(
            original,
            crate::subscriptions::file_hash("rules:\r\n  - MATCH,DIRECT\r\n")
        );
    }
}
