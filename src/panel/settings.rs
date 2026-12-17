use super::*;
use crate::preferences::{Change, UserAgent};
use gpui::{FocusHandle, KeyDownEvent};
use std::num::NonZeroU16;

#[derive(Default)]
pub(super) struct Editor {
    focus: Option<FocusHandle>,
    port: Option<String>,
    pages: Option<usize>,
    anchor: std::rc::Rc<std::cell::Cell<Bounds<gpui::Pixels>>>,
    menu_focus: Option<FocusHandle>,
    ua: Option<usize>,
    ua_anchor: std::rc::Rc<std::cell::Cell<Bounds<gpui::Pixels>>>,
    ua_focus: Option<FocusHandle>,
}
impl Editor {
    fn commit(&mut self) {
        if let Some(port) = self.port.as_deref().and_then(valid_port) {
            send(Message::Set(Change::MixedPort(Some(port))));
            self.port = None;
        }
    }
    fn key(&mut self, event: &KeyDownEvent, cx: &mut App) {
        let Some(draft) = self.port.as_mut() else {
            return;
        };
        let modifiers = event.keystroke.modifiers;
        let key = event.keystroke.key.as_str();
        match key {
            "escape" => self.port = None,
            "enter" => self.commit(),
            "backspace" => {
                draft.pop();
            }
            "delete" => draft.clear(),
            "a" if modifiers.control || modifiers.platform => draft.clear(),
            "v" if modifiers.control || modifiers.platform => {
                if let Some(text) = cx.read_from_clipboard().and_then(|v| v.text())
                    && valid_port(text.trim()).is_some()
                {
                    *draft = text.trim().to_owned()
                }
            }
            k if k.len() == 1 && k.as_bytes()[0].is_ascii_digit() && draft.len() < 5 => {
                draft.push_str(k)
            }
            _ => {}
        }
    }
}

fn valid_port(raw: &str) -> Option<NonZeroU16> {
    if raw.len() > 5 || !raw.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    raw.parse().ok()
}

fn choice(t: Theme, label: &'static str, selected: bool) -> gpui::Stateful<gpui::Div> {
    choice_id(t, label, label, selected)
}

fn choice_id(
    t: Theme,
    id: &'static str,
    label: &'static str,
    selected: bool,
) -> gpui::Stateful<gpui::Div> {
    t.control()
        .id(id)
        .child(label)
        .cursor_pointer()
        .justify_center()
        .when(selected, |v| {
            v.border_color(rgb(t.blue)).text_color(rgb(t.blue))
        })
        .hover(move |v| v.border_color(rgb(t.blue)))
}
impl Dashboard {
    fn page_select(&self, t: Theme, cx: &mut Context<Self>) -> gpui::Div {
        use gpui::{Anchor, anchored, deferred, point};
        const PAGES: [Page; 8] = [Home, Proxy, Files, Links, Rules, Logs, Test, Settings];
        let selected = self.state.prefs.page;
        let anchor = self.editor.anchor.clone();
        let bounds = anchor.get();
        let focus = self
            .editor
            .menu_focus
            .clone()
            .unwrap_or_else(|| cx.focus_handle());
        let trigger = t
            .control()
            .id("open-page")
            .w(px(164.))
            .justify_between()
            .cursor_pointer()
            .track_focus(&focus)
            .when(self.editor.pages.is_some(), |v| v.border_color(rgb(t.blue)))
            .child(selected.label().0)
            .child(t.small().child(if self.editor.pages.is_some() {
                "▴"
            } else {
                "▾"
            }))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.editor.ua = None;
                this.editor.menu_focus = Some(focus.clone());
                focus.focus(window, cx);
                this.editor.pages = if this.editor.pages.is_some() {
                    None
                } else {
                    Some(selected as usize)
                };
                cx.notify();
            }))
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, _, cx| {
                let current = this.editor.pages.unwrap_or(selected as usize);
                this.editor.pages = match event.keystroke.key.as_str() {
                    "up" => Some((current + PAGES.len() - 1) % PAGES.len()),
                    "down" => Some((current + 1) % PAGES.len()),
                    "escape" => None,
                    "enter" | "space" if this.editor.pages.is_some() => {
                        send(Message::Set(Change::Open(PAGES[current])));
                        None
                    }
                    "enter" | "space" => Some(current),
                    _ => return,
                };
                cx.notify()
            }));
        div()
            .child(trigger)
            .on_children_prepainted(move |items, _, _| {
                if let Some(b) = items.first() {
                    anchor.set(*b);
                }
            })
            .when_some(self.editor.pages, |v, current| {
                let menu = col()
                    .id("page-options")
                    .occlude()
                    .w(px(164.))
                    .p_1()
                    .rounded(px(16.))
                    .border_1()
                    .border_color(rgba(t.edge))
                    .bg(rgb(if t.dark { 0x222329 } else { 0xffffff }))
                    .shadow_lg()
                    .on_mouse_down_out(cx.listener(
                        move |this, event: &gpui::MouseDownEvent, _, cx| {
                            if !bounds.contains(&event.position) {
                                this.editor.pages = None;
                                cx.notify()
                            }
                        },
                    ))
                    .children(PAGES.into_iter().enumerate().map(|(i, page)| {
                        let (label, glyph) = page.label();
                        row()
                            .id(("option", i))
                            .h(px(33.))
                            .px_3()
                            .rounded(px(12.))
                            .cursor_pointer()
                            .when(i == current, |v| {
                                v.bg(rgba(if t.dark { 0xffffff16 } else { 0x3567cc16 }))
                            })
                            .hover(move |v| {
                                v.bg(rgba(if t.dark { 0xffffff22 } else { 0x3567cc22 }))
                            })
                            .child(icon(glyph, if page == selected { t.blue } else { t.muted }))
                            .child(div().flex_1().child(label))
                            .when(page == selected, |v| {
                                v.child(div().text_color(rgb(t.blue)).child("✓"))
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                send(Message::Set(Change::Open(page)));
                                this.editor.pages = None;
                                cx.notify()
                            }))
                    }));
                v.child(
                    deferred(
                        anchored()
                            .anchor(Anchor::TopRight)
                            .attach(bounds, Anchor::BottomRight)
                            .offset(point(px(0.), px(5.)))
                            .snap_to_window_with_margin(px(8.))
                            .child(menu),
                    )
                    .priority(2),
                )
            })
    }
    fn ua_select(&self, t: Theme, cx: &mut Context<Self>) -> gpui::Div {
        use gpui::{Anchor, anchored, deferred, point};
        let options = UserAgent::ALL;
        let selected = self.state.prefs.user_agent;
        let selected_idx = options.iter().position(|&u| u == selected).unwrap_or(0);
        let anchor = self.editor.ua_anchor.clone();
        let bounds = anchor.get();
        let focus = self
            .editor
            .ua_focus
            .clone()
            .unwrap_or_else(|| cx.focus_handle());
        let trigger = t
            .control()
            .id("ua-select")
            .w(px(196.))
            .justify_between()
            .cursor_pointer()
            .track_focus(&focus)
            .when(self.editor.ua.is_some(), |v| v.border_color(rgb(t.blue)))
            .child(div().min_w_0().truncate().child(selected.label()))
            .child(t.small().child(if self.editor.ua.is_some() {
                "▴"
            } else {
                "▾"
            }))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.editor.pages = None;
                this.editor.ua_focus = Some(focus.clone());
                focus.focus(window, cx);
                this.editor.ua = if this.editor.ua.is_some() {
                    None
                } else {
                    Some(selected_idx)
                };
                cx.notify();
            }))
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, _, cx| {
                let current = this.editor.ua.unwrap_or(selected_idx);
                this.editor.ua = match event.keystroke.key.as_str() {
                    "up" => Some((current + options.len() - 1) % options.len()),
                    "down" => Some((current + 1) % options.len()),
                    "escape" => None,
                    "enter" | "space" if this.editor.ua.is_some() => {
                        send(Message::Set(Change::UserAgent(options[current])));
                        None
                    }
                    "enter" | "space" => Some(current),
                    _ => return,
                };
                cx.notify()
            }));
        div()
            .child(trigger)
            .on_children_prepainted(move |items, _, _| {
                if let Some(b) = items.first() {
                    anchor.set(*b);
                }
            })
            .when_some(self.editor.ua, |v, current| {
                let menu = col()
                    .id("ua-options")
                    .occlude()
                    .w(px(216.))
                    .p_1()
                    .rounded(px(16.))
                    .border_1()
                    .border_color(rgba(t.edge))
                    .bg(rgb(if t.dark { 0x222329 } else { 0xffffff }))
                    .shadow_lg()
                    .on_mouse_down_out(cx.listener(
                        move |this, event: &gpui::MouseDownEvent, _, cx| {
                            if !bounds.contains(&event.position) {
                                this.editor.ua = None;
                                cx.notify()
                            }
                        },
                    ))
                    .children(options.into_iter().enumerate().map(|(i, ua)| {
                        row()
                            .id(("ua-option", i))
                            .h(px(33.))
                            .px_3()
                            .rounded(px(12.))
                            .cursor_pointer()
                            .when(i == current, |v| {
                                v.bg(rgba(if t.dark { 0xffffff16 } else { 0x3567cc16 }))
                            })
                            .hover(move |v| {
                                v.bg(rgba(if t.dark { 0xffffff22 } else { 0x3567cc22 }))
                            })
                            .child(div().flex_1().min_w_0().truncate().child(ua.label()))
                            .when(ua == selected, |v| {
                                v.child(div().text_color(rgb(t.blue)).child("✓"))
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                send(Message::Set(Change::UserAgent(ua)));
                                this.editor.ua = None;
                                cx.notify()
                            }))
                    }));
                v.child(
                    deferred(
                        anchored()
                            .anchor(Anchor::TopRight)
                            .attach(bounds, Anchor::BottomRight)
                            .offset(point(px(0.), px(5.)))
                            .snap_to_window_with_margin(px(8.))
                            .child(menu),
                    )
                    .priority(2),
                )
            })
    }

    pub(super) fn settings(&self, t: Theme, columns: bool, cx: &mut Context<Self>) -> gpui::Div {
        let s = &self.state;
        let prefs = s.prefs;
        let focus = self
            .editor
            .focus
            .clone()
            .unwrap_or_else(|| cx.focus_handle());
        let editing = self.editor.port.as_deref();
        let invalid = editing.is_some_and(|v| valid_port(v).is_none());
        let input = t
            .control()
            .id("port")
            .w(px(92.))
            .justify_center()
            .cursor_text()
            .track_focus(&focus)
            .when(editing.is_some(), |v| {
                v.border_color(rgb(if invalid { t.warn } else { t.blue }))
            })
            .child(if let Some(value) = editing {
                value.to_string()
            } else {
                prefs
                    .mixed_port
                    .map_or(crate::core::DEFAULT_PORT, NonZeroU16::get)
                    .to_string()
            })
            .gap_0()
            .when(editing.is_some(), |v| v.child(style::caret(t)))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.editor.focus = Some(focus.clone());
                this.editor.port.get_or_insert_with(String::new);
                focus.focus(window, cx);
                cx.notify()
            }))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                this.editor.key(event, cx);
                cx.notify()
            }));
        let switch = |id: &'static str, on: bool, change: Change| {
            div()
                .id(id)
                .flex()
                .items_center()
                .w(px(44.))
                .h(px(26.))
                .px(px(3.))
                .rounded_full()
                .cursor_pointer()
                .bg(rgb(if on {
                    if t.dark { 0x517ed6 } else { 0x3567cc }
                } else {
                    0x858895
                }))
                .when(on, |v| v.justify_end())
                .child(div().size(px(20.)).rounded_full().bg(rgb(0xffffff)))
                .on_click(move |_, _, _| send(Message::Set(change)))
        };
        let network =
            t.card()
                .gap_3()
                .child(title(16.).child("本地代理"))
                .child(
                    row().justify_between().child("混合端口").child(
                        row()
                            .gap_2()
                            .child(t.small().child(if prefs.allow_lan {
                                "0.0.0.0 :"
                            } else {
                                "127.0.0.1 :"
                            }))
                            .child(input)
                            .when(editing.is_some(), |v| {
                                v.child(choice(t, "保存", !invalid).when(!invalid, |b| {
                                    b.on_click(cx.listener(|this, _, _, cx| {
                                        this.editor.commit();
                                        cx.notify()
                                    }))
                                }))
                                .child(
                                    choice(t, "取消", false).on_click(cx.listener(
                                        |this, _, _, cx| {
                                            this.editor.port = None;
                                            cx.notify()
                                        },
                                    )),
                                )
                            })
                            .when(editing.is_none(), |v| {
                                v.child(choice(t, "跟随配置", prefs.mixed_port.is_none()).on_click(
                                    |_, _, _| send(Message::Set(Change::MixedPort(None))),
                                ))
                            }),
                    ),
                )
                .child(
                    t.small()
                        .when(invalid, |v| v.text_color(rgb(t.warn)))
                        .child(if invalid {
                            "请输入 1 至 65535 之间的端口号"
                        } else if s.phase == "starting" {
                            "正在应用配置…"
                        } else if s.phase == "running" {
                            "修改端口将立即重启，当前代理连接会短暂中断。"
                        } else if prefs.mixed_port.is_some() {
                            "点击端口号修改，按 Enter 保存。"
                        } else {
                            "点击端口号可自定义。跟随配置时，未指定任何端口则使用 7890。"
                        }),
                )
                .when_some(s.error.clone(), |v, e| {
                    v.child(t.small().text_color(rgb(t.warn)).child(e))
                })
                .child(t.line())
                .child(
                    row()
                        .justify_between()
                        .child("端口被占用时自动顺延")
                        .child(switch(
                            "fallback",
                            prefs.fallback,
                            Change::Fallback(!prefs.fallback),
                        )),
                )
                .child(t.line())
                .child(
                    col()
                        .gap_1()
                        .child(
                            row()
                                .justify_between()
                                .child("局域网共享（allow-lan）")
                                .child(switch(
                                    "allow-lan",
                                    prefs.allow_lan,
                                    Change::AllowLan(!prefs.allow_lan),
                                )),
                        )
                        .child(t.small().child(if prefs.allow_lan {
                            "已允许局域网设备通过本机 IP 连接代理端口。"
                        } else {
                            "仅监听本机回环 127.0.0.1，局域网设备不可访问。"
                        })),
                )
                .child(t.line())
                .child(
                    row().justify_between().child("IPv6").child(
                        row().gap_2().children(
                            [
                                ("ipv6-follow", "跟随配置", None),
                                ("ipv6-on", "开启", Some(true)),
                                ("ipv6-off", "关闭", Some(false)),
                            ]
                            .into_iter()
                            .map(|(id, name, val)| {
                                choice_id(t, id, name, prefs.ipv6 == val)
                                    .on_click(move |_, _, _| send(Message::Set(Change::Ipv6(val))))
                            }),
                        ),
                    ),
                )
                .when(cfg!(windows), |v| {
                    v.child(t.line()).child(
                        row()
                            .justify_between()
                            .child("启动时开启系统代理")
                            .child(switch(
                                "startup-proxy",
                                prefs.startup_proxy,
                                Change::StartupProxy(!prefs.startup_proxy),
                            )),
                    )
                })
                .when(!s.endpoint.is_empty(), |v| {
                    v.children(s.endpoint.split(" · ").map(|address| {
                        row()
                            .justify_between()
                            .child("当前代理地址")
                            .child(t.small().child(address.to_owned()))
                    }))
                });
        let appearance = t
            .card()
            .gap_3()
            .child(title(16.).child("界面"))
            .child(
                row().justify_between().child("主题").child(
                    row().gap_2().children(
                        [
                            ("跟随系统", None),
                            ("浅色", Some(false)),
                            ("深色", Some(true)),
                        ]
                        .into_iter()
                        .map(|(name, dark)| {
                            choice(t, name, prefs.dark == dark)
                                .on_click(move |_, _, _| send(Message::Set(Change::Theme(dark))))
                        }),
                    ),
                ),
            )
            .child(t.line())
            .child(
                row()
                    .justify_between()
                    .child("打开面板时显示")
                    .child(self.page_select(t, cx)),
            );
        let about = t
            .card()
            .gap_3()
            .child(title(16.).child("版本与更新"))
            .child(
                row()
                    .justify_between()
                    .child("Clash Lite")
                    .child(t.small().child(format!("v{}", env!("CARGO_PKG_VERSION")))),
            )
            .child(
                row()
                    .justify_between()
                    .child("内核版本")
                    .child(t.small().child(if s.available {
                        format!("Concord {}", s.version)
                    } else {
                        "未安装".into()
                    })),
            )
            .child(t.line())
            .child(row().justify_between().child("自动检查更新").child(switch(
                "auto-update-check",
                prefs.auto_update_check,
                Change::AutoUpdateCheck(!prefs.auto_update_check),
            )))
            .when(!s.update_prompt, |v| {
                v.child(update_controls(t, &s.update, false))
            });
        let ecosystem = t
            .card()
            .gap_3()
            .child(title(16.).child("内核与规则生态"))
            .child(
                col()
                    .gap_1()
                    .child(
                        row()
                            .justify_between()
                            .child("外部提供者（Providers）")
                            .child(switch(
                                "providers",
                                prefs.providers,
                                Change::Providers(!prefs.providers),
                            )),
                    )
                    .child(
                        t.small()
                            .child("允许透传 proxy-providers 与 rule-providers 远程节点集与规则集。"),
                    ),
            )
            .child(t.line())
            .child(
                col()
                    .gap_1()
                    .child(
                        row()
                            .justify_between()
                            .child("自定义 DNS")
                            .child(switch(
                                "custom-dns",
                                prefs.custom_dns,
                                Change::CustomDns(!prefs.custom_dns),
                            )),
                    )
                    .child(
                        t.small()
                            .child("透传 YAML 中的 dns 配置，支持 Fake-IP、Redir-Host、DoH 与 DoT。"),
                    ),
            )
            .child(t.line())
            .child(
                col()
                    .gap_1()
                    .child(
                        row()
                            .justify_between()
                            .child("自定义入站（Listeners）")
                            .child(switch(
                                "listeners",
                                prefs.listeners,
                                Change::Listeners(!prefs.listeners),
                            )),
                    )
                    .child(t.small().child("透传 YAML 中的 listeners 复杂入站监听器配置。")),
            )
            .child(t.line())
            .child(
                col()
                    .gap_1()
                    .child(
                        row()
                            .justify_between()
                            .child("订阅 User-Agent")
                            .child(self.ua_select(t, cx)),
                    )
                    .child(t.small().child(format!(
                        "导入或更新远程订阅时使用：{}",
                        prefs.user_agent.header()
                    ))),
            )
            .child(t.line())
            .child(geodata_controls(t, &s.geodata));
        let base = col().gap_4().pb_6();
        if columns {
            base.flex_row()
                .items_start()
                .child(col().flex_1().gap_4().child(network).child(ecosystem))
                .child(col().flex_1().gap_4().child(appearance).child(about))
        } else {
            base.child(network)
                .child(ecosystem)
                .child(appearance)
                .child(about)
        }
    }
}

fn note_text(line: &str) -> Option<&str> {
    let line = line.trim();
    let text = ["- ", "* ", "+ ", "• "]
        .iter()
        .find_map(|prefix| line.strip_prefix(prefix))
        .or_else(|| {
            let rest = line.trim_start_matches(|c: char| c.is_ascii_digit());
            if rest.len() == line.len() {
                return None;
            }
            rest.strip_prefix(". ").or_else(|| rest.strip_prefix(") "))
        })
        .unwrap_or(line)
        .trim();
    (!text.is_empty()).then_some(text)
}

pub(super) fn update_modal(
    t: Theme,
    state: &crate::updater::State,
    height: gpui::Pixels,
) -> gpui::Div {
    use crate::updater::{Action, State};
    let package = match state {
        State::Available(p) | State::Ready(p) | State::Downloading { package: p, .. } => Some(p),
        _ => None,
    };
    let heading = match state {
        State::Available(_) => "发现新版本",
        State::Downloading { .. } => "正在下载更新",
        State::Ready(p) if p.installer => "新版已下载，是否安装？",
        State::Ready(_) => "更新已就绪",
        State::Failed(_) => "更新失败",
        _ => "版本更新",
    };
    let dismiss = match state {
        State::Downloading { .. } => "后台下载",
        State::Available(_) => "稍后提醒",
        State::Ready(p) if p.installer => "稍后安装",
        _ => "关闭",
    };
    row()
        .absolute()
        .inset_0()
        .occlude()
        .justify_center()
        .bg(rgba(0x080d2070))
        .child(
            col()
                .w(px(490.))
                .max_w_full()
                .gap_4()
                .p_5()
                .rounded(px(22.))
                .shadow_lg()
                .bg(rgb(if t.dark { 0x202127 } else { 0xffffff }))
                .child(
                    row()
                        .justify_between()
                        .child(title(19.).child(heading))
                        .child(t.button("hide-update", dismiss, true, |_| {
                            send(Message::Update(Action::Dismiss))
                        })),
                )
                .when_some(package, |v, p| {
                    v.child(row().child(title(16.).child("Clash Lite")).child(
                        t.small().text_color(rgb(t.blue)).child(format!(
                            "v{}  →  v{}",
                            env!("CARGO_PKG_VERSION"),
                            p.version
                        )),
                    ))
                    .child(
                        col()
                            .id("update-notes")
                            .max_h((height - px(320.)).clamp(px(110.), px(320.)))
                            .overflow_y_scroll()
                            .gap_2()
                            .children(p.notes.lines().filter_map(note_text).enumerate().map(
                                |(i, text)| {
                                    div()
                                        .flex()
                                        .flex_none()
                                        .w_full()
                                        .items_start()
                                        .gap_2()
                                        .line_height(px(22.))
                                        .child(
                                            div()
                                                .flex_none()
                                                .w(px(24.))
                                                .text_right()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(rgb(t.blue))
                                                .child(format!("{}.", i + 1)),
                                        )
                                        .child(div().flex_1().min_w_0().child(text.to_owned()))
                                },
                            )),
                    )
                    .child(t.line())
                })
                .child(update_controls(t, state, true)),
        )
}

fn geodata_controls(t: Theme, geo: &crate::geodata::Status) -> gpui::Div {
    let summary = if geo.files.iter().any(|(_, size)| *size > 0) {
        geo.files
            .iter()
            .map(|(name, size)| {
                if *size > 0 {
                    format!("{name} {:.1} MiB", *size as f64 / 1048576.)
                } else {
                    format!("{name} 未就绪")
                }
            })
            .collect::<Vec<_>>()
            .join(" · ")
    } else {
        "使用随包内置 GeoSite.dat 与 Country.mmdb".into()
    };
    let (status_text, color) = if let Some(err) = &geo.error {
        (err.clone(), Some(t.warn))
    } else if let Some(msg) = &geo.message {
        (msg.clone(), (!geo.busy).then_some(t.mint))
    } else {
        ("从 MetaCubeX 在线更新最新地理规则库".into(), None)
    };
    col()
        .gap_2()
        .child(
            row()
                .justify_between()
                .child("地理规则数据（GeoData）")
                .child(t.button(
                    "update-geodata",
                    if geo.busy { "更新中…" } else { "在线更新" },
                    !geo.busy,
                    |_| send(Message::UpdateGeoData),
                )),
        )
        .child(t.small().child(summary))
        .child(
            t.small()
                .when_some(color, |el, c| el.text_color(rgb(c)))
                .child(status_text),
        )
}

fn update_controls(t: Theme, state: &crate::updater::State, modal: bool) -> gpui::Div {
    use crate::updater::{Action, State};
    let mib = |n: u64| n as f64 / 1048576.;
    let button =
        |id, label, action| t.button(id, label, true, move |_| send(Message::Update(action)));
    let mut buttons = row().gap_2().flex_wrap();
    let mut details = col().gap_2();
    let text = match state {
        State::Idle => "从 GitHub Releases 获取稳定版".into(),
        State::Checking => "正在检查 GitHub Releases…".into(),
        State::Empty => "GitHub 暂无正式发布版本".into(),
        State::Current => "已是最新稳定版".into(),
        State::Missing(v) => format!("v{v} 尚未提供当前平台的安装包"),
        State::Failed(e) => e.clone(),
        State::Available(p) => {
            buttons = buttons.child(button("download-update", "下载更新", Action::Download));
            let kind = if p.installer {
                "Windows 安装包 EXE"
            } else {
                "便携版 ZIP"
            };
            if modal {
                format!("{kind}  ·  {:.1} MiB", mib(p.size))
            } else {
                format!("v{}  ·  {kind}  ·  {:.1} MiB", p.version, mib(p.size))
            }
        }
        State::Downloading {
            received,
            package,
            speed,
            retries,
            port,
        } => {
            let ratio = (*received as f32 / package.size.max(1) as f32).min(1.);
            buttons = buttons.child(button("cancel-update", "取消下载", Action::Cancel));
            details = details
                .child(
                    div()
                        .w_full()
                        .h(px(6.))
                        .rounded_full()
                        .bg(rgba(t.edge))
                        .child(
                            div()
                                .h_full()
                                .w(gpui::relative(ratio))
                                .rounded_full()
                                .bg(rgb(t.blue)),
                        ),
                )
                .child(
                    row()
                        .justify_between()
                        .child(t.small().child(format!(
                            "{:.1} / {:.1} MiB",
                            mib(*received),
                            mib(package.size)
                        )))
                        .flex_wrap()
                        .child(t.small().child(rate(*speed)))
                        .child(
                            t.small()
                                .text_color(rgb(t.blue))
                                .child(format!("{:.0}%", ratio * 100.)),
                        ),
                );
            let route = port.map_or_else(
                || "默认网络".to_string(),
                |port| format!("Clash Lite · 127.0.0.1:{port}"),
            );
            if *retries > 0 {
                format!("{route}  ·  已重连 {retries} 次")
            } else {
                format!("v{}  ·  {route}", package.version)
            }
        }
        State::Verifying(v) => format!("正在校验 v{v} 的 SHA-256…"),
        #[cfg(windows)]
        State::Ready(p) if p.installer => {
            buttons = buttons
                .child(button("install-update", "安装新版", Action::Install))
                .child(button("show-update", "打开文件夹", Action::Open));
            format!(
                "v{} 安装包已通过 SHA-256 校验。点击安装将打开安装向导并退出当前程序，代理会暂时中断。安装完成后请重新打开 Clash Lite。",
                p.version
            )
        }
        State::Ready(p) => {
            buttons = buttons.child(button("show-update", "打开文件夹", Action::Open));
            format!(
                "v{} 已通过校验。退出 Clash Lite 后解压到新目录运行。",
                p.version
            )
        }
    };
    if !modal
        && matches!(
            state,
            State::Available(_) | State::Ready(_) | State::Downloading { .. }
        )
    {
        buttons = buttons.child(button("update-details", "更新内容", Action::Details));
    }
    if (!modal || matches!(state, State::Failed(_)))
        && !matches!(
            state,
            State::Checking | State::Downloading { .. } | State::Verifying(_)
        )
    {
        buttons = buttons.child(button("check-update", "检查更新", Action::Check));
    }
    col()
        .gap_2()
        .child(
            t.small()
                .when(matches!(state, State::Failed(_)), |el| {
                    el.text_color(rgb(t.warn))
                })
                .when(
                    matches!(state, State::Ready(_) | State::Available(_)),
                    |el| el.text_color(rgb(t.mint)),
                )
                .child(text),
        )
        .child(details)
        .child(buttons)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn normalizes_update_list_markers() {
        let notes = "- 下载\n\n2. 分流\n* 图标\n4) 界面\n1.2.3 版本";
        assert_eq!(
            notes.lines().filter_map(note_text).collect::<Vec<_>>(),
            ["下载", "分流", "图标", "界面", "1.2.3 版本"]
        );
    }

    #[test]
    fn validates_mixed_port() {
        for v in ["0", "", "65536", "-1", "http", "123456"] {
            assert!(valid_port(v).is_none());
        }
        for v in ["1", "7890", "65535"] {
            assert!(valid_port(v).is_some());
        }
    }
}
