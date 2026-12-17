//! NSH window and tray. Closing the window hides it. Quit is explicit.
use crate::commands::{self, can_start};
use crate::preferences::{Change, Page};
use crate::service::{Action, Message};
use crate::session;
use crate::subscriptions::{Operation, Source};
mod components;
mod pages;
use components::*;
use nsh_base::button;
use pages::*;
#[derive(Clone, Copy)]
struct Inputs {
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
    let inputs = Inputs {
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
    };
    effect(move || {
        let visible = open.get();
        session::VISIBLE.store(visible, std::sync::atomic::Ordering::Relaxed);
        if visible {
            refresh(page.get());
        }
    });
    let wake = session::take_wake();
    let open_task = open;
    set_color_scheme(appearance(session::status().prefs.dark));
    let page_task = page;
    let rev_task = rev;
    spawn(async move {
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
            inputs.files.complete(&status);
            let key = (status.yaml, status.http_port);
            if key != last_check {
                inputs.checks.reset();
                last_check = key;
            }
            rev_task.set(rev_task.get_untracked().wrapping_add(1));
            set_tray(menu(open_task, page_task));
        }
    });
    set_tray(menu(open, page));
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

fn navigate(page: Signal<Page>, id: Page) {
    page.set(id);
    session::send(Message::Set(Change::Open(id)));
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
        home(page).into_element()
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
                .bg(rgb(tone(0x303136, 0xebeef6)))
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
                        .child(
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
                        ),
                )
                .child(
                    view().flex_1().rounded(px(18.)).overflow_hidden().child(
                        scroll()
                            .flex_1()
                            .child(view().gap_4().pb_3().child(content)),
                    ),
                ),
        )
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
        let base = if selected { control() } else { rail() };
        interactive(button())
            .selected(selected)
            .on_press(move || navigate(page, id))
            .accessibility_label(label)
            .flex_row()
            .items_center()
            .gap_3()
            .when(small, |v| v.justify_center())
            .when(!small, |v| v.px_4())
            .h(px(40.))
            .rounded(px(16.))
            .border_1()
            .border_color(rgb(if selected { edge() } else { rail() }))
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

fn home(page: Signal<Page>) -> impl IntoElement {
    let s = session::status();
    let running = s.phase == "running";
    let empty = s.yaml.is_empty();
    let name = if empty {
        "添加第一份订阅"
    } else {
        &s.yaml
    };
    let desc = if empty {
        "导入订阅链接或本地 YAML、JSON 文件".to_owned()
    } else if running {
        format!(
            "{}   ·   {}",
            match s.mode.as_str() {
                "rule" => "规则",
                "global" => "全局",
                "direct" => "直连",
                m => m,
            },
            s.endpoint
        )
    } else {
        "当前订阅".to_owned()
    };
    let mut actions = view().flex_row().flex_wrap().gap_2();
    if !empty {
        actions = if running {
            actions
                .child(action("停止", true, || {
                    session::send(Message::Run(Action::Stop))
                }))
                .child(action("重启", true, || {
                    session::send(Message::Run(Action::Restart))
                }))
        } else {
            actions.child(action("启动", can_start(&s), || {
                session::send(Message::Run(Action::Start))
            }))
        };
    }
    actions = actions.child(action(
        if empty {
            "导入订阅"
        } else {
            "管理订阅"
        },
        true,
        move || navigate(page, Page::Files),
    ));
    let hero = view()
        .flex_row()
        .items_center()
        .rounded(px(24.))
        .p_6()
        .bg(rgb(surface()))
        .border_1()
        .border_color(rgb(edge()))
        .child(
            view()
                .flex_1()
                .gap_3()
                .child(
                    text(name.to_owned())
                        .text_size(px(24.))
                        .font_weight(FontWeight::BOLD),
                )
                .child(text(desc).text_color(rgb(muted())))
                .child(actions),
        )
        .child(
            svg(nsh_core::element::ImageSrc::svg_markup(HORIZON))
                .flex_1()
                .h(px(144.)),
        );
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
    view()
        .gap_4()
        .child(hero)
        .when_some(s.error.or(s.network_error), |v, e| {
            v.child(text(e).text_color(rgb(0xf07070)))
        })
        .child(switches)
        .child(traffic)
}
fn theme_button(
    label: &'static str,
    value: Option<bool>,
    current: Option<bool>,
) -> impl IntoElement {
    action(label, true, move || {
        set_color_scheme(appearance(value));
        session::send(Message::Set(Change::Theme(value)));
    })
    .selected(current == value)
    .when(current == value, selected_button)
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
        session::send(Message::Set(Change::Open(id)));
    };
    tray()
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
                "出站模式",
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
            profile_menu(&status),
            node_menu(&status),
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
            MenuItem::new("连接").on_select(move || show(Page::Links)),
            MenuItem::new("日志").on_select(move || show(Page::Logs)),
            MenuItem::new("设置").on_select(move || show(Page::Settings)),
            MenuItem::separator(),
            MenuItem::new("退出").on_select(|| session::send(Message::Quit)),
        ])
}

fn profile_menu(status: &crate::service::Status) -> MenuItem {
    let mut items = vec![MenuItem::new("管理订阅").on_select(|| {
        session::ask_show();
    })];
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

fn node_menu(status: &crate::service::Status) -> MenuItem {
    let mut items = vec![MenuItem::new("管理代理").on_select(session::ask_show)];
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
