use super::*;
mod activity;
mod library;
mod probes;
pub(super) use activity::{links, logs, rules};
pub(super) use library::{Editor, age, files, usage_line};
pub(super) use probes::{Checks, SITES, tests};
#[derive(Clone, Copy)]
pub(super) struct Filter {
    query: Signal<String>,
    tab: Signal<usize>,
    page: Signal<usize>,
}
impl Filter {
    pub(super) fn new() -> Self {
        Self {
            query: signal(String::new()),
            tab: signal(0),
            page: signal(0),
        }
    }
    fn search(self, hint: &'static str) -> impl IntoElement {
        search_field(self.query, self.page, hint)
    }
    fn tabs(self, labels: &[&str]) -> impl IntoElement {
        let active = self.tab.get();
        let items = labels
            .iter()
            .enumerate()
            .map(|(k, label)| {
                segment_button(label, k == active, true, move || {
                    self.tab.set(k);
                    self.page.set(0);
                })
                .into_element()
            })
            .collect();
        segmented_bar(items)
    }
}
pub(super) fn title(t: impl Into<String>) -> impl IntoElement {
    text(t.into())
        .font_weight(FontWeight::SEMIBOLD)
        .text_size(px(16.))
}
pub(super) fn subtle(t: impl Into<String>) -> impl IntoElement {
    text(t.into()).text_color(rgb(muted())).text_size(px(13.))
}
fn warning(t: impl Into<String>) -> impl IntoElement {
    text(t.into()).text_color(rgb(danger_color()))
}
fn empty(page: Signal<Page>, msg: &'static str) -> impl IntoElement {
    let missing = session::status().yaml.is_empty();
    card(
        view()
            .flex_row()
            .gap_3()
            .items_center()
            .child(icon_badge(
                if missing { Page::Files } else { Page::Home },
                accent(),
                ICON_BADGE_SIZE,
            ))
            .child(view().flex_1().child(subtle(msg)))
            .child(action(
                if missing {
                    "导入订阅"
                } else {
                    "返回首页"
                },
                true,
                move || navigate(page, if missing { Page::Files } else { Page::Home }),
            )),
    )
}
pub(super) fn latency(ms: u64) -> u32 {
    match ms {
        1..=99 => tone(0x65d8c1, 0x047760),
        100..=299 => accent(),
        300..=500 => tone(0xffce67, 0x936100),
        _ => tone(0xff958b, 0xb43d38),
    }
}
fn bytes(n: u64) -> String {
    match n {
        0..=1023 => format!("{n} B"),
        1024..=1048575 => format!("{:.1} KiB", n as f64 / 1024.),
        1048576..=1073741823 => format!("{:.1} MiB", n as f64 / 1048576.),
        _ => format!("{:.2} GiB", n as f64 / 1073741824.),
    }
}
mod groups;
pub(super) use groups::{mode_bar, proxies};

pub(super) fn settings(i: Inputs) -> impl IntoElement {
    dynamic(move || settings_content(i))
}
fn settings_content(i: Inputs) -> impl IntoElement {
    let s = session::status();
    let port = i.port;

    let query = i.settings_query.get().trim().to_ascii_lowercase();
    let show = |words: &str| words.contains(&query);
    let sys = show(
        "系统设置 订阅链接 密钥环 断网保护 加密 dns doh dot 开机自启 登录 系统代理 tun 模式 虚拟网卡 启动时开启系统代理",
    );
    let net = show("本地代理 端口设置 端口占用时顺延 跟随配置 监听");
    let dns = show("dns 自定义 dns 主 dns 备用 dns 域名策略 fake-ip 清除 dns 缓存");
    let basic = show("基础设置 界面 主题模式 浅色 深色 跟随系统 启动页面");
    let paths = show("目录 数据目录 订阅目录 程序目录");
    let updates = show("版本与更新 自动检查更新 内核 concord clash lite 下载");
    let mut system = view().gap_1().child(title("系统设置"));
    for (key, label, active) in [
        ("tun", "虚拟网卡模式 (TUN)", s.network.tun()),
        ("system", "系统代理", s.network.system()),
    ] {
        if !cfg!(windows) && key == "tun" {
            continue;
        }
        system = system.child(setting_switch(
            label,
            active,
            commands::can_toggle(&s, active),
            move || {
                if let Some(msg) = commands::command(key, &session::status()) {
                    session::send(msg);
                }
            },
        ));
    }
    #[cfg(unix)]
    {
        let enabled = s.prefs.vault.is_some();
        let previous = s.prefs.previous_vault;
        system = system
            .child(setting_switch(
                "保护订阅链接",
                enabled,
                !s.library.busy && !i.vault_busy.get(),
                move || {
                    if enabled {
                        session::send(Message::Set(Change::Vault(None)));
                        return;
                    }
                    i.vault_busy.set(true);
                    let (tx, rx) = async_channel::bounded(1);
                    std::thread::spawn(move || {
                        let _ = tx.send_blocking(crate::subscriptions::vault::create(previous));
                    });
                    run_task(i.owner, async move {
                        i.vault_busy.set(false);
                        match rx.recv().await {
                            Ok(Ok(id)) => session::send(Message::Set(Change::Vault(Some(id)))),
                            _ => i.notify("系统密钥服务不可用，未修改订阅"),
                        }
                    });
                },
            ))
            .child(subtle(if cfg!(target_os = "macos") {
                "钥匙串保存密钥。关闭后链接将以明文保存。"
            } else {
                "需要 secret-tool 和已解锁的密钥环。关闭后链接将以明文保存。"
            }));
    }
    let login = i.login.get();
    let system = system
        .child(setting_switch(
            "开机自启",
            login.unwrap_or(false),
            login.is_some(),
            move || i.toggle_login(),
        ))
        .child(subtle("当前用户登录后以普通权限启动，TUN 需单独授权。"))
        .child(setting_switch(
            "断网保护",
            s.prefs.fail_closed,
            crate::network::supported(),
            || {
                session::send(Message::Set(Change::FailClosed(
                    !session::status().prefs.fail_closed,
                )))
            },
        ))
        .child(subtle(
            "服务异常时保留系统代理，仅影响遵循该设置的应用。主动退出仍恢复。",
        ))
        .child(setting_switch(
            "加密 DNS",
            s.prefs.secure_dns,
            !s.library.busy && !s.dns.custom,
            || {
                session::send(Message::Set(Change::SecureDns(
                    !session::status().prefs.secure_dns,
                )))
            },
        ))
        .child(subtle(
            "使用 Cloudflare DoH / DoT，保留订阅域名策略。修改会重启服务。",
        ))
        .child(setting_switch(
            "启动时开启系统代理",
            s.prefs.startup_proxy,
            crate::network::supported(),
            || {
                session::send(Message::Set(Change::StartupProxy(
                    !session::status().prefs.startup_proxy,
                )))
            },
        ));
    let saved = s
        .prefs
        .mixed_port
        .map(|p| p.to_string())
        .unwrap_or_default();
    let network = card(
        view()
            .gap_3()
            .child(title("本地代理"))
            .child(
                view()
                    .flex_row()
                    .gap_2()
                    .items_center()
                    .flex_wrap()
                    .child(text("端口设置"))
                    .child(view().flex_1())
                    .child(view().w(px(120.)).flex_row().child(field(port, "跟随配置"))),
            )
            .child(dynamic(move || {
                view().gap_2().when(port.get() != saved, |v| {
                    v.child(
                        view()
                            .flex_row()
                            .gap_2()
                            .justify_end()
                            .child(action("取消", true, {
                                let original = saved.clone();
                                move || {
                                    port.set(original.clone());
                                    i.port_error.set(false);
                                }
                            }))
                            .child(primary_action("保存端口", true, move || {
                                let raw = port.get_untracked();
                                let raw = raw.trim();
                                let parsed = (raw.len() <= 5
                                    && raw.bytes().all(|c| c.is_ascii_digit()))
                                .then(|| raw.parse().ok())
                                .flatten();
                                let err = !raw.is_empty() && parsed.is_none();
                                i.port_error.set(err);
                                if !err {
                                    session::send(Message::Set(Change::MixedPort(parsed)));
                                }
                            })),
                    )
                    .child(subtle("清空后保存可跟随配置，修改会短暂中断连接。"))
                })
            }))
            .when(i.port_error.get(), |v| {
                v.child(warning("请输入 1 到 65535，或留空跟随配置。"))
            })
            .when(s.phase == Phase::Running, |v| {
                v.child(subtle(format!(
                    "正在监听  {}",
                    s.endpoint.replace("127.0.0.1:", "")
                )))
            })
            .child(setting_switch(
                "端口占用时顺延",
                s.prefs.fallback,
                true,
                || {
                    session::send(Message::Set(Change::Fallback(
                        !session::status().prefs.fallback,
                    )))
                },
            ))
            .child(setting_switch(
                "允许局域网连接",
                s.prefs.allow_lan,
                cfg!(not(target_os = "macos")) && !s.library.busy,
                || {
                    session::send(Message::Set(Change::AllowLan(
                        !session::status().prefs.allow_lan,
                    )))
                },
            ))
            .child(subtle(lan_hint(&s))),
    );
    let appearance = card(
        view()
            .gap_3()
            .child(title("基础设置"))
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(text("启动页面"))
                    .child(view().flex_1())
                    .child(
                        dropdown(move || {
                            PAGES
                                .iter()
                                .find(|(id, _)| *id == s.prefs.page)
                                .unwrap()
                                .1
                                .to_owned()
                        })
                        .items(
                            PAGES
                                .iter()
                                .map(|(_, label)| nsh_base::SelectItem::new(*label, *label))
                                .collect::<Vec<_>>(),
                        )
                        .value(Some(SharedString::from(
                            PAGES.iter().find(|(id, _)| *id == s.prefs.page).unwrap().1,
                        )))
                        .on_change(|value: &Option<SharedString>| {
                            if let Some((id, _)) = PAGES
                                .iter()
                                .find(|(_, name)| value.as_deref() == Some(*name))
                            {
                                session::send(Message::Set(Change::Open(*id)));
                            }
                        })
                        .w(px(126.)),
                    ),
            )
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .flex_wrap()
                    .child(text("主题模式"))
                    .child(view().flex_1())
                    .child(segmented_bar(vec![
                        theme_button("浅色", Some(false), s.prefs.dark).into_element(),
                        theme_button("深色", Some(true), s.prefs.dark).into_element(),
                        theme_button("系统", None, s.prefs.dark).into_element(),
                    ])),
            ),
    );
    let mut folders = view().gap_1().child(title("目录"));
    for (label, key) in [
        ("数据目录", "data"),
        ("订阅目录", "profiles"),
        ("程序目录", "bin"),
    ] {
        folders = folders.child(setting_nav(label, move || reveal(key)));
    }
    let wide = i.layout.get() >= 800;
    let column = || view().gap_4().when(wide, |v| v.flex_1());
    let left = column()
        .when(sys, |v| v.child(card(system)))
        .when(net, |v| v.child(network))
        .when(dns, |v| v.child(card(dns_card(i, &s))));
    let right = column()
        .when(basic, |v| v.child(appearance))
        .when(paths, |v| v.child(card(folders)))
        .when(updates, |v| v.child(card(update_controls(false))));
    view()
        .gap_4()
        .when(wide, |v| v.flex_row().items_start())
        .when(sys || net || dns, |v| v.child(left))
        .when(basic || paths || updates, |v| v.child(right))
        .when(!(sys || net || dns || basic || paths || updates), |v| {
            v.child(card(subtle("没有匹配的设置")))
        })
}
fn lan_hint(s: &crate::service::Status) -> String {
    if cfg!(target_os = "macos") {
        return "macOS 暂不支持。系统代理检测要求端口只监听本机。".into();
    }
    if !s.prefs.allow_lan {
        return "仅本机可用。开启后同一局域网的设备可通过本机端口上网，修改会重启服务。".into();
    }
    match (
        s.phase == Phase::Running,
        crate::core::lan_address(),
        s.http_port,
    ) {
        (true, Some(ip), Some(port)) => {
            format!("其他设备可使用 {ip}:{port}。仅接受私有网段地址，请确认防火墙已放行。")
        }
        _ => "服务运行后显示局域网地址。仅接受私有网段地址。".into(),
    }
}
impl Inputs {
    pub(super) fn reset_dns(self, dns: &crate::dns::Settings) {
        self.dns_main
            .set(crate::dns::format_servers(&dns.nameserver));
        self.dns_fallback
            .set(crate::dns::format_servers(&dns.fallback));
        self.dns_policy.set(crate::dns::format_policy(&dns.policy));
        self.dns_error.set(String::new());
    }
    fn edited_dns(self, base: &crate::dns::Settings) -> Result<crate::dns::Settings, &'static str> {
        let next = crate::dns::Settings {
            custom: base.custom,
            nameserver: crate::dns::parse_servers(&self.dns_main.get_untracked())?,
            fallback: crate::dns::parse_servers(&self.dns_fallback.get_untracked())?,
            policy: crate::dns::parse_policy(&self.dns_policy.get_untracked())?,
            fake_ip: base.fake_ip,
        };
        next.validate()?;
        Ok(next)
    }
}
fn labeled_field(
    label: &'static str,
    value: Signal<String>,
    hint: &'static str,
) -> impl IntoElement {
    view()
        .flex_row()
        .items_center()
        .gap_2()
        .child(text(label).w(px(72.)))
        .child(field(value, hint))
}
fn dns_card(i: Inputs, s: &crate::service::Status) -> impl IntoElement {
    let saved = s.dns.clone();
    let running = s.phase == Phase::Running;
    let ready = !s.library.busy;
    let mut body = view().gap_3().child(title("DNS")).child(setting_switch(
        "自定义 DNS",
        saved.custom,
        ready,
        {
            let saved = saved.clone();
            move || {
                if saved.custom {
                    session::send(Message::Dns(crate::dns::Settings {
                        custom: false,
                        ..saved.clone()
                    }));
                    return;
                }
                match i.edited_dns(&crate::dns::Settings {
                    custom: true,
                    ..saved.clone()
                }) {
                    Ok(next) => {
                        i.dns_error.set(String::new());
                        session::send(Message::Dns(next));
                    }
                    Err(e) => i.dns_error.set(e.into()),
                }
            }
        },
    ));
    body = body
        .child(subtle(if saved.custom {
            "替换订阅和「加密 DNS」的解析服务器，保留订阅中未覆盖的域名策略。修改会重启服务。"
        } else {
            "先填写主 DNS 再开启。未开启时使用订阅设置或「加密 DNS」。"
        }))
        .child(labeled_field(
            "主 DNS",
            i.dns_main,
            "223.5.5.5, https://dns.example/dns-query",
        ))
        .child(labeled_field("备用 DNS", i.dns_fallback, "可留空"))
        .child(labeled_field(
            "域名策略",
            i.dns_policy,
            "+.corp.example=192.0.2.1; geosite:cn=223.5.5.5",
        ));
    if cfg!(windows) {
        let fake = saved.fake_ip;
        let base = saved.clone();
        body = body
            .child(setting_switch(
                "Fake-IP",
                fake,
                ready && saved.custom,
                move || {
                    session::send(Message::Dns(crate::dns::Settings {
                        fake_ip: !fake,
                        ..base.clone()
                    }))
                },
            ))
            .child(subtle(
                "仅在 TUN 模式下生效。关闭 TUN 后部分应用可能需要重新连接。",
            ));
    }
    let edited = i.dns_main.get() != crate::dns::format_servers(&saved.nameserver)
        || i.dns_fallback.get() != crate::dns::format_servers(&saved.fallback)
        || i.dns_policy.get() != crate::dns::format_policy(&saved.policy);
    let error = i.dns_error.get();
    body.when(!error.is_empty(), |v| v.child(warning(error)))
        .child(
            view()
                .flex_row()
                .gap_2()
                .justify_end()
                .when(edited, |v| {
                    let original = saved.clone();
                    let base = saved.clone();
                    v.child(action("取消", true, move || i.reset_dns(&original)))
                        .child(primary_action("保存 DNS", ready, move || {
                            match i.edited_dns(&base) {
                                Ok(next) => {
                                    i.dns_error.set(String::new());
                                    session::send(Message::Dns(next));
                                }
                                Err(e) => i.dns_error.set(e.into()),
                            }
                        }))
                })
                .child(action("清除 DNS 缓存", running, || {
                    session::send(Message::FlushDns)
                })),
        )
        .when_some(s.notice.clone(), |v, n| v.child(subtle(n)))
}
fn update_controls(dialog: bool) -> impl IntoElement {
    use crate::updater::{Action as Update, State};
    let s = session::status();
    let mut update = view()
        .gap_3()
        .child(section_header(
            "版本与更新",
            Some(format!(
                "Clash Lite {}  ·  Concord {}",
                env!("CARGO_PKG_VERSION"),
                s.version
            )),
            None,
        ))
        .child(setting_switch(
            "自动检查更新",
            s.prefs.auto_update_check,
            true,
            || {
                session::send(Message::Set(Change::AutoUpdateCheck(
                    !session::status().prefs.auto_update_check,
                )))
            },
        ))
        .when(
            matches!(s.update.as_ref(), State::Available(_) | State::Ready(_)),
            |v| v.child(subtle(update_label(&s.update))),
        );
    let package = match s.update.as_ref() {
        State::Available(pkg) | State::Ready(pkg) | State::Downloading { package: pkg, .. } => {
            Some(pkg)
        }
        _ => None,
    };
    if dialog
        && let Some(pkg) = package
        && !pkg.notes.trim().is_empty()
    {
        update = update.child(text(numbered_notes(&pkg.notes)));
    }
    update = match s.update.as_ref() {
        State::Available(pkg) => update
            .child(subtle(format!(
                "新版本 {}  ·  大小 {}",
                pkg.version,
                bytes(pkg.size)
            )))
            .child(primary_action("下载更新", true, || {
                session::send(Message::Update(Update::Download))
            })),
        State::Downloading {
            received,
            speed,
            package,
            retries,
            port,
        } => {
            let route = port.map_or_else(
                || "默认网络".to_owned(),
                |p| format!("Clash Lite · 127.0.0.1:{p}"),
            );
            let route = if *retries > 0 {
                format!("{route} · 已重连 {retries} 次")
            } else {
                route
            };
            let percent = (*received as f32 / package.size.max(1) as f32).clamp(0., 1.);
            update
                .child(subtle(format!("v{} · {route}", package.version)))
                .child(
                    view().h(px(6.)).rounded(px(3.)).bg(rgb(edge())).child(
                        view()
                            .w(relative(percent))
                            .h(px(6.))
                            .rounded(px(3.))
                            .bg(rgb(accent())),
                    ),
                )
                .child(subtle(format!(
                    "{:.1}%   {} / {}    {}/s",
                    percent * 100.,
                    bytes(*received),
                    bytes(package.size),
                    bytes(speed.unwrap_or_default())
                )))
                .child(danger_action("取消下载", true, || {
                    session::send(Message::Update(Update::Cancel))
                }))
        }
        State::Ready(_pkg) => {
            #[cfg(target_os = "macos")]
            if _pkg.installer {
                update = update
                    .child(subtle("打开 DMG 后 Clash Lite 将退出。请将新版拖入「应用程序」，选择「替换」，再重新打开。订阅和设置会保留。"))
                    .child(primary_action("打开 DMG 并退出", true, || {
                        session::send(Message::Update(Update::Install))
                    }));
            }
            #[cfg(windows)]
            if _pkg.installer {
                update = update
                    .child(subtle("安装时将退出 Clash Lite，代理会暂时中断。"))
                    .child(primary_action("安装新版", true, || {
                        session::send(Message::Update(Update::Install))
                    }));
            }
            update.child(action("打开下载目录", true, || {
                session::send(Message::Update(Update::Open))
            }))
        }
        state => {
            let busy = matches!(state, State::Checking | State::Verifying(_));
            let failed = matches!(state, State::Missing(_) | State::Failed(_));
            let label = match state {
                State::Checking => "检查中…",
                State::Verifying(_) => "校验中…",
                State::Missing(_) | State::Failed(_) => "重新检查",
                _ => "检查更新",
            };
            let status = match state {
                State::Idle | State::Checking => "软件更新",
                State::Empty => "暂无正式发布版本",
                State::Verifying(_) => "安装包校验",
                State::Missing(_) | State::Failed(_) => "检查或更新失败",
                _ => "已是最新版本",
            };
            update
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .h(px(42.))
                        .child(text(status))
                        .child(view().flex_1())
                        .child(compact(label, !busy, || {
                            session::send(Message::Update(Update::Check))
                        })),
                )
                .when(failed, |v| v.child(warning(update_label(state))))
        }
    };

    let processing = matches!(
        s.update.as_ref(),
        State::Downloading { .. } | State::Verifying(_)
    );
    if !dialog && (package.is_some() || processing) {
        update = update.child(
            view()
                .flex_row()
                .gap_2()
                .flex_wrap()
                .child(action(
                    if processing {
                        "查看下载进度"
                    } else {
                        "更新内容"
                    },
                    true,
                    || session::send(Message::Update(Update::Details)),
                ))
                .when(!processing, |v| {
                    v.child(action("检查更新", true, || {
                        session::send(Message::Update(Update::Check))
                    }))
                }),
        );
    }
    update.child(
        view()
            .flex_row()
            .gap_2()
            .child(action("发布页面", true, || {
                crate::commands::open_url("https://github.com/ClashLite/Clash-Lite/releases");
            }))
            .child(action("官网仓库", true, || {
                crate::commands::open_url("https://github.com/ClashLite/ClashLite-web");
            })),
    )
}
fn numbered_notes(notes: &str) -> String {
    notes
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .enumerate()
        .map(|(n, s)| {
            let plain = s.trim_start_matches(|c: char| c.is_ascii_digit());
            let label = plain
                .strip_prefix(". ")
                .or_else(|| plain.strip_prefix("、"))
                .unwrap_or(s);
            format!(
                "{}. {}",
                n + 1,
                ["- ", "• ", "* "]
                    .iter()
                    .find_map(|p| label.strip_prefix(p))
                    .unwrap_or(label)
            )
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}
fn popup(content: impl IntoElement, close: impl Fn() + Copy + 'static) -> impl IntoElement {
    modal_shell(
        580.,
        None,
        true,
        close,
        view()
            .gap_3()
            .child(scroll().child(content))
            .child(action("关闭", true, close)),
    )
}
pub(super) fn update_dialog() -> impl IntoElement {
    use crate::updater::{Action, State};
    let s = session::status();
    let close = || session::send(Message::Update(Action::Dismiss));
    if s.update_confirm
        && let State::Ready(pkg) = s.update.as_ref()
    {
        let install = pkg.installer && cfg!(any(windows, target_os = "macos"));
        return modal_shell(
            370.,
            None,
            true,
            close,
            view()
                .gap_3()
                .child(title(if install {
                    "立即升级？"
                } else {
                    "下载完成"
                }))
                .child(subtle(if install {
                    if cfg!(windows) {
                        "安装将退出 Clash Lite，代理会短暂中断。"
                    } else {
                        "打开 DMG 后将退出，请替换应用程序。"
                    }
                } else {
                    "打开下载目录查看新版安装包？"
                }))
                .child(
                    view()
                        .flex_row()
                        .gap_2()
                        .child(action("取消", true, close))
                        .child(primary_action("确认", true, move || {
                            #[cfg(any(windows, target_os = "macos"))]
                            if install {
                                session::send(Message::Update(Action::Install));
                                return;
                            }
                            session::send(Message::Update(Action::Open))
                        })),
                ),
        )
        .into_element();
    }
    let busy = matches!(
        s.update.as_ref(),
        State::Downloading { .. } | State::Verifying(_)
    );
    modal_shell(
        580.,
        None,
        true,
        close,
        view()
            .gap_3()
            .child(scroll().child(update_controls(true)))
            .child(action(if busy { "后台下载" } else { "关闭" }, true, close)),
    )
    .into_element()
}
#[test]
fn release_notes_are_numbered_once() {
    assert_eq!(
        numbered_notes("1. 修复\n\n- 新功能"),
        "1. 修复\n\n2. 新功能"
    );
}
