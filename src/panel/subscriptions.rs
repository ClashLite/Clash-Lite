use super::*;
use crate::subscriptions::{Card, Operation, Source, now};

#[derive(Default)]
pub(super) struct Editor {
    pub(super) document: Option<gpui::Entity<document::Document>>,
    edit: Option<u64>,
    remove: bool,
    name: String,
    url: String,
    replace: String,
    focus: Option<(Field, gpui::FocusHandle)>,
    select: bool,
}
#[derive(Clone, Copy, PartialEq)]
enum Field {
    Url,
    Name,
    Replacement,
}
impl Editor {
    fn value(&mut self, field: Field) -> &mut String {
        match field {
            Field::Url => &mut self.url,
            Field::Name => &mut self.name,
            Field::Replacement => &mut self.replace,
        }
    }
    fn submit(&self, field: Field) {
        if field == Field::Url {
            if !self.url.trim().is_empty() {
                submit(Operation::Import(Source::Remote(self.url.trim().into())))
            }
        } else if let Some(id) = self.edit {
            submit(Operation::Edit {
                id,
                name: self.name.clone(),
                source: (!self.replace.trim().is_empty())
                    .then(|| Source::Remote(self.replace.trim().into())),
            })
        }
    }
}
fn submit(op: Operation) {
    send(Message::Subscription(op))
}
fn interval_label(mins: Option<u64>) -> String {
    match mins {
        None | Some(0) => "关闭".into(),
        Some(m) if m % 1440 == 0 => format!("每 {} 天", m / 1440),
        Some(m) if m % 60 == 0 => format!("每 {} 小时", m / 60),
        Some(m) => format!("每 {m} 分钟"),
    }
}
fn age(time: u64) -> String {
    if time == 0 {
        return "尚未更新".into();
    }
    match now().saturating_sub(time) {
        0..60 => "刚刚更新".into(),
        v @ 60..3600 => format!("{} 分钟前", v / 60),
        v @ 3600..86400 => format!("{} 小时前", v / 3600),
        v => format!("{} 天前", v / 86400),
    }
}
pub(super) fn button(t: Theme, label: &'static str, enabled: bool) -> gpui::Stateful<gpui::Div> {
    t.control()
        .id(label)
        .h(px(32.))
        .text_size(px(13.))
        .rounded(px(12.))
        .px_3()
        .child(label)
        .when(!enabled, |v| v.opacity(0.45))
        .when(enabled, |v| {
            v.cursor_pointer()
                .hover(move |x| x.bg(rgba(if t.dark { 0xffffff1c } else { 0x476dec17 })))
                .active(|x| x.opacity(0.7))
        })
}
impl Dashboard {
    fn input(&self, field: Field, t: Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let ed = &self.library;
        let (hint, value) = match field {
            Field::Url => ("粘贴订阅链接", &ed.url),
            Field::Name => ("订阅名称", &ed.name),
            Field::Replacement => ("新链接，留空保留原地址", &ed.replace),
        };
        let focused = ed.focus.as_ref().filter(|(f, _)| *f == field);
        let handle = focused
            .map(|(_, h)| h.clone())
            .unwrap_or_else(|| cx.focus_handle());
        let active = focused.is_some();
        let text = if value.is_empty() {
            String::new()
        } else if field == Field::Name {
            value.clone()
        } else {
            url::Url::parse(value)
                .ok()
                .and_then(|u| u.host_str().map(|h| format!("{}://{h}/••••••", u.scheme())))
                .unwrap_or_else(|| "•".repeat(value.chars().count().min(24)))
        };
        row()
            .id(hint)
            .flex_1()
            .min_w_0()
            .h(px(40.))
            .gap_2()
            .px_3()
            .rounded(px(15.))
            .border_1()
            .border_color(if active { rgb(t.blue) } else { rgba(t.edge) })
            .bg(rgba(if t.dark { 0x08090d65 } else { 0xffffffb0 }))
            .cursor_text()
            .track_focus(&handle)
            .when(field == Field::Url, |v| v.child(icon(Icon::Links, t.muted)))
            .child(style::field_text(t, text, hint, active, ed.select))
            .when(field != Field::Name, |v| {
                v.child(
                    t.small()
                        .id("paste")
                        .cursor_pointer()
                        .text_color(rgb(t.blue))
                        .child(if value.is_empty() { "粘贴" } else { "清空" })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            let val = this.library.value(field);
                            if val.is_empty() {
                                if let Some(s) = cx.read_from_clipboard().and_then(|v| v.text()) {
                                    *val = s.trim().chars().take(16385).collect();
                                }
                            } else {
                                val.clear()
                            }
                            cx.notify()
                        })),
                )
            })
            .on_click(cx.listener(move |this, _, w, cx| {
                this.library.focus = Some((field, handle.clone()));
                this.library.select = false;
                handle.focus(w, cx);
                cx.notify()
            }))
            .on_mouse_down_out(cx.listener(move |this, _, _, cx| {
                if this
                    .library
                    .focus
                    .as_ref()
                    .is_some_and(|(f, _)| *f == field)
                {
                    this.library.focus = None;
                    cx.notify()
                }
            }))
            .on_key_down(cx.listener(move |this, e: &gpui::KeyDownEvent, _, cx| {
                if this.state.library.busy {
                    return;
                }
                let ed = &mut this.library;
                let k = &e.keystroke;
                let ctrl = k.modifiers.control || k.modifiers.platform;
                match k.key.as_str() {
                    "escape" => ed.focus = None,
                    "enter" => ed.submit(field),
                    "a" if ctrl => ed.select = true,
                    _ => {
                        let limit: usize = if field == Field::Name { 65 } else { 16385 };
                        let selected = std::mem::take(&mut ed.select);
                        let val = ed.value(field);
                        let insert = match k.key.as_str() {
                            "backspace" | "delete" => {
                                if selected {
                                    val.clear()
                                } else {
                                    val.pop();
                                }
                                String::new()
                            }
                            "v" if ctrl => cx
                                .read_from_clipboard()
                                .and_then(|v| v.text())
                                .unwrap_or_default()
                                .trim()
                                .to_owned(),
                            "space" if !ctrl => " ".into(),
                            _ if !ctrl => k.key_char.clone().unwrap_or_else(|| {
                                if k.key.chars().count() == 1 {
                                    k.key.clone()
                                } else {
                                    String::new()
                                }
                            }),
                            _ => String::new(),
                        };
                        if !insert.is_empty() {
                            if selected {
                                val.clear()
                            }
                            val.extend(
                                insert
                                    .chars()
                                    .filter(|c| !c.is_control())
                                    .take(limit.saturating_sub(val.chars().count())),
                            )
                        }
                    }
                }
                cx.notify()
            }))
    }
    fn profile_card(&self, c: &Card, t: Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let id = c.id;
        let enabled = !self.state.library.busy && self.state.phase != "starting";
        let editing = self.library.edit == Some(id);
        let path = c.local.clone();
        let name = c.name.clone();
        let tone = if c.remote { t.blue } else { t.mint };
        let mut card = t
            .card()
            .id(("profile", id as usize))
            .w_full()
            .p_4()
            .gap_3()
            .rounded(px(20.))
            .when(c.active, |v| v.border_color(rgb(t.blue)))
            .child(
                row()
                    .gap_3()
                    .child(
                        row()
                            .size(px(38.))
                            .flex_none()
                            .justify_center()
                            .rounded(px(13.))
                            .bg(rgba((tone << 8) | 28))
                            .child(icon(if c.remote { Icon::Links } else { Icon::Files }, tone)),
                    )
                    .child(
                        col()
                            .flex_1()
                            .gap_1()
                            .child(title(15.).truncate().child(name.clone()))
                            .child(t.small().truncate().child(format!(
                                "{}  ·  {}",
                                if c.remote { "远程" } else { "本地" },
                                c.origin
                            ))),
                    )
                    .when(c.active, |v| {
                        v.child(
                            row()
                                .gap_1()
                                .flex_none()
                                .text_size(px(12.))
                                .text_color(rgb(t.blue))
                                .child(div().size(px(6.)).rounded_full().bg(rgb(t.blue)))
                                .child("当前"),
                        )
                    }),
            );
        if editing {
            let cancel = button(t, "取消", true).on_click(cx.listener(|this, _, _, cx| {
                this.library = Default::default();
                cx.notify()
            }));
            if self.library.remove {
                return card
                    .child(t.small().child("仅移除订阅及缓存，保留源文件。"))
                    .child(
                        row().justify_end().child(cancel).child(
                            button(t, "确认移除", enabled)
                                .text_color(rgb(t.warn))
                                .when(enabled, |v| {
                                    v.on_click(move |_, _, _| submit(Operation::Remove(id)))
                                }),
                        ),
                    );
            }
            let edit_name = self.library.name.clone();
            return card
                .child(row().child(self.input(Field::Name, t, cx)))
                .when(c.remote, |v| {
                    v.child(row().child(self.input(Field::Replacement, t, cx)))
                        .child(
                            col()
                                .gap_1()
                                .child(t.small().child("自动更新周期"))
                                .child(row().gap_1().flex_wrap().children(
                                    [
                                        (None, "关闭"),
                                        (Some(60), "1h"),
                                        (Some(360), "6h"),
                                        (Some(720), "12h"),
                                        (Some(1440), "24h"),
                                        (Some(10080), "7d"),
                                    ]
                                    .into_iter()
                                    .enumerate()
                                    .map(|(i, (val, label))| {
                                        let active = c.interval == val;
                                        t.control()
                                            .id(("interval", i))
                                            .h(px(28.))
                                            .px_2()
                                            .text_size(px(12.))
                                            .rounded(px(10.))
                                            .child(label)
                                            .when(active, |x| {
                                                x.border_color(rgb(t.blue)).text_color(rgb(t.blue))
                                            })
                                            .when(!enabled, |x| x.opacity(0.45))
                                            .when(enabled, |x| {
                                                x.cursor_pointer()
                                                    .hover(move |b| b.border_color(rgb(t.blue)))
                                                    .on_click(move |_, _, _| {
                                                        submit(Operation::SetInterval {
                                                            id,
                                                            interval: val,
                                                        })
                                                    })
                                            })
                                    }),
                                )),
                        )
                })
                .when(!c.remote, |v| {
                    v.child(button(t, "更换本地文件", enabled).justify_center().when(
                        enabled,
                        |v| {
                            v.on_click(move |_, _, cx| {
                                let paths = cx.prompt_for_paths(PathPromptOptions {
                                    files: true,
                                    directories: false,
                                    multiple: false,
                                    prompt: Some("选择替换文件".into()),
                                });
                                let name = edit_name.clone();
                                cx.spawn(async move |_| {
                                    if let Ok(Ok(Some(paths))) = paths.await
                                        && let Some(path) = paths.into_iter().next()
                                    {
                                        submit(Operation::Edit {
                                            id,
                                            name,
                                            source: Some(Source::Local(path)),
                                        })
                                    }
                                })
                                .detach();
                            })
                        },
                    ))
                })
                .child(
                    row()
                        .gap_2()
                        .child(button(t, "移除", enabled).text_color(rgb(t.warn)).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.library.remove = true;
                                cx.notify()
                            }),
                        ))
                        .child(div().flex_1())
                        .child(cancel)
                        .child(button(t, "保存", enabled).text_color(rgb(t.blue)).when(
                            enabled,
                            |v| {
                                v.on_click(
                                    cx.listener(|this, _, _, _| this.library.submit(Field::Name)),
                                )
                            },
                        )),
                );
        }
        card = card
            .child(
                row()
                    .justify_between()
                    .child(
                        t.small().child(
                            c.nodes
                                .map_or_else(|| "YAML".into(), |n| format!("{n} 个节点")),
                        ),
                    )
                    .child(t.small().child(if c.remote && c.interval.is_some() {
                        format!("{}  ·  {}自动更新", age(c.updated), interval_label(c.interval))
                    } else {
                        age(c.updated)
                    })),
            )
            .child(t.line());
        card.child(
            row()
                .gap_2()
                .when(!c.remote, |v| {
                    v.child(button(t, "编辑文件", enabled).px_2().when(enabled, |v| {
                        v.on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(path) = &path {
                                this.open_document(id, path, t, cx);
                            }
                            cx.notify()
                        }))
                    }))
                })
                .child(button(t, "更新", enabled).px_2().when(enabled, |v| {
                    v.on_click(move |_, _, _| submit(Operation::Update(id)))
                }))
                .child(button(t, "管理", enabled).px_2().when(enabled, |v| {
                    v.on_click(cx.listener(move |this, _, _, cx| {
                        this.library = Editor {
                            edit: Some(id),
                            name: name.clone(),
                            ..Default::default()
                        };
                        cx.notify()
                    }))
                }))
                .child(div().flex_1())
                .when(!c.active, |v| {
                    v.child(
                        button(t, "切换", enabled)
                            .px_2()
                            .text_color(rgb(t.blue))
                            .when(enabled, |v| {
                                v.on_click(move |_, _, _| submit(Operation::Select(id)))
                            }),
                    )
                }),
        )
    }
    pub(super) fn subscriptions(
        &self,
        t: Theme,
        width: gpui::Pixels,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let lib = &self.state.library;
        let enabled = !lib.busy && self.state.phase != "starting";
        let can_import = enabled && !self.library.url.trim().is_empty();
        let width = f32::from(width);
        let cols = (((width - if width < 820. { 72. } else { 182. } - 48. + 12.) / 326.).floor()
            as usize)
            .max(1);
        let mut page =
            col()
                .gap_3()
                .pb_6()
                .child(
                    t.card().p_3().rounded(px(22.)).child(
                        row()
                            .gap_2()
                            .child(self.input(Field::Url, t, cx))
                            .child(
                                button(t, "导入", can_import)
                                    .h(px(40.))
                                    .px_4()
                                    .rounded(px(15.))
                                    .bg(rgb(if t.dark { 0x345fc0 } else { t.blue }))
                                    .text_color(rgb(0xffffff))
                                    .when(can_import, |v| {
                                        v.hover(|v| v.bg(rgb(0x4173d7))).on_click(cx.listener(
                                            |this, _, _, _| this.library.submit(Field::Url),
                                        ))
                                    }),
                            )
                            .child(t.button("local", "本地文件", enabled, pick)),
                    ),
                )
                .child(
                    row()
                        .mt_2()
                        .child(title(15.).child("我的订阅"))
                        .child(t.small().child(lib.cards.len().to_string()))
                        .child(div().flex_1())
                        .when(lib.busy, |v| {
                            v.child(t.small().text_color(rgb(t.blue)).child("正在处理订阅…"))
                        })
                        .when(!lib.busy, |v| {
                            v.when_some(lib.result.as_ref(), |v, r| {
                                v.child(
                                    t.small()
                                        .text_color(rgb(if r.is_ok() { t.mint } else { t.warn }))
                                        .child(match r {
                                            Ok(s) | Err(s) => s.clone(),
                                        }),
                                )
                            })
                        }),
                );
        if lib.cards.is_empty() {
            page = page.child(
                t.card()
                    .items_center()
                    .py_8()
                    .child(icon(Icon::Files, t.muted))
                    .child(title(16.).child("添加第一份配置"))
                    .child(
                        t.small()
                            .child("导入 Clash 订阅链接或本地 YAML / JSON 文件后自动选中。"),
                    ),
            )
        }
        for chunk in lib.cards.chunks(cols) {
            let mut line = row().items_start().flex_none();
            for i in 0..cols {
                line = line.child(
                    col()
                        .flex_1()
                        .when_some(chunk.get(i), |v, c| v.child(self.profile_card(c, t, cx))),
                )
            }
            page = page.child(line)
        }
        page
    }
}
