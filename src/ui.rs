//! NSH window and tray. Closing the window hides it. Quit is explicit.
use crate::commands::{self, can_start};
use crate::preferences::{Change, Page};
use crate::service::{Action, Message};
use crate::session;
use crate::subscriptions::{Operation, Source};
use nsh_base::button;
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
    let wake = session::take_wake();
    let open_task = open;
    let page_task = page;
    let rev_task = rev;
    spawn(async move {
        loop {
            if wake.recv().await.is_err() {
                break;
            }
            if session::quit_requested() {
                desktop::quit();
                break;
            }
            if session::take_show() {
                open_task.set(true);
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
        .content(move || shell(shown, current, rev))
}

fn shell(open: Signal<bool>, page: Signal<Page>, rev: Signal<u64>) -> impl IntoElement {
    let _ = rev.get();
    let _ = open.get();
    view()
        .flex_1()
        .flex_row()
        .bg(rgb(0x101114))
        .text_color(rgb(0xf4f4f5))
        .child(sidebar(page))
        .child(
            view()
                .flex_1()
                .p_4()
                .gap_3()
                .child(scroll().flex_1().child(page_body(page))),
        )
}

fn sidebar(page: Signal<Page>) -> impl IntoElement {
    let mut bar = view().w(px(168.)).p_3().gap_2().bg(rgb(0x18181b));
    for (id, label) in PAGES {
        let selected = page.get() == id;
        bar = bar.child(
            button()
                .selected(selected)
                .on_press(move || {
                    page.set(id);
                    session::send(Message::Set(Change::Open(id)));
                    if matches!(id, Page::Links) {
                        session::send(Message::Connections(0));
                    }
                    if matches!(id, Page::Proxy | Page::Rules) {
                        session::send(Message::Proxy(crate::proxy::Request::Refresh));
                    }
                    if id == Page::Rules {
                        session::send(Message::ReadRules);
                    }
                })
                .px_3()
                .py_2()
                .rounded(px(10.))
                .bg(if selected { rgb(0x27272a) } else { rgb(0x18181b) })
                .child(text(label)),
        );
    }
    bar
}

fn page_body(page: Signal<Page>) -> AnyElement {
    match page.get() {
        Page::Home => home().into_element(),
        Page::Proxy => proxies().into_element(),
        Page::Files => files().into_element(),
        Page::Links => links().into_element(),
        Page::Rules => rules().into_element(),
        Page::Logs => logs().into_element(),
        Page::Test => tests().into_element(),
        Page::Settings => settings().into_element(),
    }
}

fn home() -> impl IntoElement {
    let status = session::status();
    let label = commands::phase_label(&status);
    let rate = status.rate.clone();
    view().gap_3().child(text(label).text_size(px(22.))).child(text(format!(
        "订阅 {} · 模式 {} · {}",
        status.yaml,
        status.mode,
        status.endpoint
    )))
    .child(text(match rate {
        Some(rate) => format!("↑ {}  ↓ {}", crate::bandwidth::speed(rate.up), crate::bandwidth::speed(rate.down)),
        None => "暂无流量".into(),
    }))
    .when_some(status.error.clone(), |view, err| view.child(text(err).text_color(rgb(0xf59e0b))))
    .child(row_actions())
}

fn row_actions() -> impl IntoElement {
    let status = session::status();
    view()
        .flex_row()
        .gap_2()
        .child(action("启动", can_start(&status), || {
            session::send(Message::Run(Action::Start));
        }))
        .child(action("停止", status.phase == "running", || {
            session::send(Message::Run(Action::Stop));
        }))
        .child(action("重启", status.phase == "running", || {
            session::send(Message::Run(Action::Restart));
        }))
}

fn proxies() -> impl IntoElement {
    let status = session::status();
    let mut column = view().gap_3().child(text("出站模式")).child(
        view()
            .flex_row()
            .gap_2()
            .child(mode_button("规则", "rule", &status.mode))
            .child(mode_button("全局", "global", &status.mode))
            .child(mode_button("直连", "direct", &status.mode)),
    );
    if let Some(snapshot) = session::groups() {
        for group in snapshot
            .groups
            .iter()
            .filter(|g| g.selectable() && (g.name != "GLOBAL" || snapshot.mode == "global"))
            .take(24)
        {
            column = column.child(text(format!("{} · {}", group.name, group.now)));
            for node in group.members.iter().take(24) {
                let id = serde_json::to_string(&(&group.name, node)).unwrap_or_default();
                let title = if node == &group.now {
                    format!("✓ {node}")
                } else {
                    node.clone()
                };
                column = column.child(action(&title, status.phase == "running", move || {
                    if let Some(msg) = commands::command(&id, &session::status()) {
                        session::send(msg);
                    }
                }));
            }
        }
    }
    column
}

fn mode_button(label: &'static str, mode: &'static str, current: &str) -> impl IntoElement {
    action(label, true, move || {
        session::send(Message::Proxy(crate::proxy::Request::Mode(mode.into())));
    })
    .selected(current == mode)
}

fn files() -> impl IntoElement {
    let status = session::status();
    let url = signal(String::new());
    let mut column = view()
        .gap_3()
        .child(text("订阅"))
        .child(
            view()
                .flex_row()
                .gap_2()
                .child(
                    nsh_base::input()
                        .value(move || url.get())
                        .on_change(move |value: &str| url.set(value.to_owned()))
                        .placeholder("https:// 订阅链接")
                        .flex_1(),
                )
                .child(action("导入链接", !status.library.busy, move || {
                    let value = url.get_untracked().trim().to_owned();
                    if !value.is_empty() {
                        session::send(Message::Subscription(Operation::Import(Source::Remote(
                            value,
                        ))));
                    }
                }))
                .child(action("选择文件", !status.library.busy, || {
                    spawn(async {
                        let picked = file_dialog().title("选择 YAML / JSON 配置").open_file().await;
                        if let Ok(Some(path)) = picked {
                            session::send(Message::Subscription(Operation::Import(Source::Local(
                                path,
                            ))));
                        }
                    });
                })),
        );
    for card in status.library.cards.iter().take(40) {
        let id = card.id;
        let name = card.name.clone();
        column = column.child(
            view()
                .flex_row()
                .gap_2()
                .child(text(if card.active {
                    format!("● {name}")
                } else {
                    name
                }))
                .child(action("使用", !card.active && !status.library.busy, move || {
                    session::send(Message::Subscription(Operation::Select(id)));
                }))
                .child(action("更新", card.remote && !status.library.busy, move || {
                    session::send(Message::Subscription(Operation::Update(id)));
                }))
                .child(action("移除", !status.library.busy, move || {
                    session::send(Message::Subscription(Operation::Remove(id)));
                })),
        );
    }
    if let Some(result) = status.library.result.clone() {
        let line = match result {
            Ok(text) => text,
            Err(text) => text,
        };
        column = column.child(text(line));
    }
    column
}

fn links() -> impl IntoElement {
    let (flows, error) = session::flows();
    let mut column = view().gap_2().child(text("活动连接")).child(action(
        "刷新",
        true,
        || session::send(Message::Connections(0)),
    ));
    if let Some(error) = error {
        column = column.child(text(error));
    }
    for flow in flows.iter().take(80) {
        column = column.child(text(format!(
            "{}  {}  {}  ↑{} ↓{}",
            flow.process, flow.host, flow.rule, flow.up, flow.down
        )));
    }
    column
}

fn rules() -> impl IntoElement {
    let mut column = view().gap_2().child(text("规则覆盖跟当前订阅走"));
    if let Some(snapshot) = session::groups()
        && let Some(rules) = snapshot.rules
    {
        for rule in rules.iter().take(80) {
            column = column.child(text(rule.line.clone()));
        }
    } else {
        column = column.child(text("打开本页时向内核读取规则"));
    }
    let process = signal(String::new());
    let target = signal(String::new());
    column = column.child(text("进程规则")).child(
        view()
            .flex_row()
            .gap_2()
            .child(
                nsh_base::input()
                    .value(move || process.get())
                    .on_change(move |value: &str| process.set(value.to_owned()))
                    .placeholder("进程名"),
            )
            .child(
                nsh_base::input()
                    .value(move || target.get())
                    .on_change(move |value: &str| target.set(value.to_owned()))
                    .placeholder("目标"),
            )
            .child(action("添加", true, move || {
                let status = session::status();
                let Some(card) = status.library.cards.iter().find(|c| c.active) else {
                    return;
                };
                let id = card.id;
                let process = process.get_untracked().trim().to_owned();
                let target = target.get_untracked().trim().to_owned();
                if process.is_empty() {
                    return;
                }
                session::send(Message::Subscription(Operation::Route {
                    id,
                    process,
                    target: (!target.is_empty()).then_some(target),
                }));
            })),
    );
    column
}

fn logs() -> impl IntoElement {
    let status = session::status();
    let mut lines = Vec::new();
    if let Some(err) = &status.error {
        lines.push(err.clone());
    }
    if let Some(err) = &status.network_error {
        lines.push(err.clone());
    }
    if status.save_failed {
        lines.push("配置没有保存成功".into());
    }
    if let Some(result) = &status.library.result {
        lines.push(match result {
            Ok(text) | Err(text) => text.clone(),
        });
    }
    lines.push(format!("更新：{}", update_label(&status.update)));
    let mut column = view().gap_2().child(text("本次服务状态"));
    for line in lines {
        column = column.child(text(line));
    }
    column
}

fn tests() -> impl IntoElement {
    let status = session::status();
    let mut column = view()
        .gap_2()
        .child(text(if status.bandwidth.message.is_empty() {
            "带宽探测".into()
        } else {
            status.bandwidth.message.clone()
        }))
        .child(action("开始", !status.bandwidth.running, || {
            let name = session::groups().and_then(|s| {
                s.groups
                    .into_iter()
                    .find(|g| g.selectable())
                    .map(|g| g.name)
            });
            if let Some(name) = name {
                session::send(Message::Bandwidth(Some((name, false))));
            }
        }))
        .child(action("停止", status.bandwidth.running, || {
            session::send(Message::Bandwidth(None));
        }));
    for (name, rate) in &status.bandwidth.rates {
        column = column.child(text(format!("{name}  {}", crate::bandwidth::speed(*rate))));
    }
    column
}

fn settings() -> impl IntoElement {
    let status = session::status();
    let port = signal(
        status
            .prefs
            .mixed_port
            .map(|p| p.to_string())
            .unwrap_or_default(),
    );
    view()
        .gap_3()
        .child(text("外观"))
        .child(
            view()
                .flex_row()
                .gap_2()
                .child(theme_button("跟随系统", None, status.prefs.dark))
                .child(theme_button("浅色", Some(false), status.prefs.dark))
                .child(theme_button("深色", Some(true), status.prefs.dark)),
        )
        .child(text("混合端口"))
        .child(
            view()
                .flex_row()
                .gap_2()
                .child(
                    nsh_base::input()
                        .value(move || port.get())
                        .on_change(move |value: &str| port.set(value.to_owned()))
                        .placeholder("7890"),
                )
                .child(action("保存端口", true, move || {
                    let parsed = port.get_untracked().trim().parse().ok();
                    session::send(Message::Set(Change::MixedPort(parsed)));
                })),
        )
        .child(action(
            if status.prefs.startup_proxy {
                "启动时系统代理：开"
            } else {
                "启动时系统代理：关"
            },
            true,
            move || {
                session::send(Message::Set(Change::StartupProxy(
                    !session::status().prefs.startup_proxy,
                )));
            },
        ))
        .child(action(
            if status.prefs.auto_update_check {
                "自动检查更新：开"
            } else {
                "自动检查更新：关"
            },
            true,
            move || {
                session::send(Message::Set(Change::AutoUpdateCheck(
                    !session::status().prefs.auto_update_check,
                )));
            },
        ))
        .child(action("检查更新", true, || {
            session::send(Message::Update(crate::updater::Action::Check));
        }))
        .child(text(update_label(&status.update)))
        .child(action("打开数据目录", true, || reveal("data")))
        .child(action("打开订阅目录", true, || reveal("profiles")))
        .child(action("打开程序目录", true, || reveal("bin")))
}

fn theme_button(label: &'static str, value: Option<bool>, current: Option<bool>) -> impl IntoElement {
    action(label, true, move || {
        session::send(Message::Set(Change::Theme(value)));
    })
    .selected(current == value)
}

fn action(
    label: &str,
    enabled: bool,
    press: impl Fn() + 'static,
) -> nsh_base::ButtonElement {
    button()
        .disabled(!enabled)
        .on_press(press)
        .px_3()
        .py_2()
        .rounded(px(10.))
        .bg(rgb(0x27272a))
        .child(text(label.to_owned()))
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
        Downloading { received, package, .. } => {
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
                            session::send(Message::Proxy(crate::proxy::Request::Mode("rule".into())))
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
    let mut items = vec![MenuItem::new("管理代理").on_select(|| session::ask_show())];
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
