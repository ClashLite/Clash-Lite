use super::*;
use crate::preferences::Change;
use gpui::{FocusHandle, KeyDownEvent};
use std::num::NonZeroU16;

#[derive(Default)]
pub(super) struct Editor {
    focus: Option<FocusHandle>,
    port: Option<String>,
    pages: Option<usize>,
    anchor: std::rc::Rc<std::cell::Cell<Bounds<gpui::Pixels>>>,
    menu_focus: Option<FocusHandle>,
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
    t.control()
        .id(label)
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
                            .child(t.small().child("127.0.0.1 :"))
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
            .child(update_controls(t, &s.update));
        let base = col().gap_4().pb_6();
        if columns {
            base.flex_row()
                .items_start()
                .child(col().flex_1().child(network))
                .child(col().flex_1().gap_4().child(appearance).child(about))
        } else {
            base.child(network).child(appearance).child(about)
        }
    }
}

fn update_controls(t: Theme, state: &crate::updater::State) -> gpui::Div {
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
            format!("发现新版本 v{}  ·  {:.1} MiB", p.version, mib(p.size))
        }
        State::Downloading { received, package } => {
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
                        .child(
                            t.small()
                                .text_color(rgb(t.blue))
                                .child(format!("{:.0}%", ratio * 100.)),
                        ),
                );
            format!("正在下载 v{}", package.version)
        }
        State::Verifying(v) => format!("正在校验 v{v} 的 SHA-256…"),
        State::Ready(v) => {
            buttons = buttons.child(button("show-update", "打开文件夹", Action::Open));
            format!("v{v} 已通过校验。退出 Clash Lite 后解压到新目录运行。")
        }
    };
    if !matches!(
        state,
        State::Checking | State::Downloading { .. } | State::Verifying(_)
    ) {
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
    fn validates_mixed_port() {
        for v in ["0", "", "65536", "-1", "http", "123456"] {
            assert!(valid_port(v).is_none());
        }
        for v in ["1", "7890", "65535"] {
            assert!(valid_port(v).is_some());
        }
    }
}
