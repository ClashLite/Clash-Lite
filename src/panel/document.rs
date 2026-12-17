use super::*;
use crate::subscriptions::{Operation, file_hash, read_snapshot};
use gpui::{
    ElementInputHandler, EntityInputHandler, FocusHandle, Pixels, Point, ScrollStrategy,
    UTF16Selection, UniformListScrollHandle, point, uniform_list,
};
use std::{cell::Cell, ops::Range, path::Path, rc::Rc};
use subscriptions::button;

pub(super) struct Document {
    id: u64,
    saving: bool,
    name: String,
    original: String,
    crlf: bool,
    json: bool,
    text: Vec<u16>,
    lines: Vec<usize>,
    cursor: usize,
    anchor: usize,
    marked: Option<Range<usize>>,
    undo: VecDeque<(Range<usize>, Vec<u16>)>,
    focus: FocusHandle,
    scroll: UniformListScrollHandle,
    theme: Theme,
}
impl Dashboard {
    pub(super) fn open_document(&mut self, id: u64, path: &Path, t: Theme, cx: &mut Context<Self>) {
        self.state.library.result = None;
        match read_snapshot(path) {
            Err(e) => self.state.library.result = Some(Err(e.into())),
            Ok(text) => {
                self.library.document = Some(cx.new(|cx| {
                    let mut doc = Document {
                        id,
                        saving: false,
                        name: path
                            .file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .into_owned(),
                        original: file_hash(&text),
                        crlf: text.contains("\r\n"),
                        json: path
                            .extension()
                            .is_some_and(|e| e.eq_ignore_ascii_case("json")),
                        text: text.replace("\r\n", "\n").encode_utf16().collect(),
                        lines: vec![],
                        cursor: 0,
                        anchor: 0,
                        marked: None,
                        undo: VecDeque::new(),
                        focus: cx.focus_handle(),
                        scroll: Default::default(),
                        theme: t,
                    };
                    doc.index();
                    doc
                }));
            }
        }
    }
    pub(super) fn document_modal(
        &self,
        doc: gpui::Entity<Document>,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let busy = self.state.library.busy;
        let name = doc.read(cx).name.clone();
        let save = doc.clone();
        div()
            .absolute()
            .inset_0()
            .occlude()
            .p_5()
            .bg(rgba(0x080d2070))
            .child(
                col()
                    .size_full()
                    .gap_3()
                    .p_4()
                    .rounded(px(22.))
                    .shadow_lg()
                    .bg(rgb(if t.dark { 0x202127 } else { 0xffffff }))
                    .child(
                        row()
                            .child(title(16.).child("编辑配置"))
                            .child(t.small().flex_1().truncate().child(name))
                            .child(button(t, "取消", !busy).when(!busy, |v| {
                                v.on_click(cx.listener(|this, _, _, cx| {
                                    this.library.document = None;
                                    cx.notify()
                                }))
                            }))
                            .child(
                                button(
                                    t,
                                    if busy {
                                        "校验中…"
                                    } else {
                                        "保存并应用"
                                    },
                                    !busy,
                                )
                                .text_color(rgb(t.blue))
                                .when(!busy, |v| {
                                    v.on_click(move |_, _, cx| {
                                        save.update(cx, |d, cx| {
                                            d.saving = true;
                                            cx.notify()
                                        });
                                        let d = save.read(cx);
                                        let mut text = String::from_utf16_lossy(&d.text);
                                        if d.crlf {
                                            text = text.replace('\n', "\r\n")
                                        }
                                        send(Message::Subscription(Operation::SaveLocal {
                                            id: d.id,
                                            original: d.original.clone(),
                                            text,
                                        }))
                                    })
                                }),
                            ),
                    )
                    .child(doc)
                    .when_some(
                        self.state
                            .library
                            .result
                            .as_ref()
                            .and_then(|r| r.as_ref().err()),
                        |v, e| v.child(t.small().text_color(rgb(t.warn)).child(e.clone())),
                    ),
            )
    }
}
impl Document {
    pub(super) fn unlock(&mut self) {
        self.saving = false;
    }
    fn index(&mut self) {
        self.lines.clear();
        self.lines.push(0);
        self.lines.extend(
            self.text
                .iter()
                .enumerate()
                .filter(|(_, v)| **v == 10)
                .map(|(i, _)| i + 1),
        );
    }
    fn line(&self) -> usize {
        self.lines.partition_point(|v| *v <= self.cursor) - 1
    }
    fn end(&self, i: usize) -> usize {
        self.lines.get(i + 1).map_or(self.text.len(), |v| v - 1)
    }
    fn selection(&self) -> Range<usize> {
        self.anchor.min(self.cursor)..self.anchor.max(self.cursor)
    }
    fn show(&self, cx: &mut Context<Self>) {
        self.scroll
            .scroll_to_item(self.line(), ScrollStrategy::Nearest);
        cx.notify()
    }
    fn replace(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        mark: bool,
        cx: &mut Context<Self>,
    ) {
        if self.saving {
            return;
        }
        let r = range
            .or(self.marked.take())
            .unwrap_or_else(|| self.selection());
        if self.text.get(r.clone()).is_none() {
            return;
        }
        let start = r.start;
        let insert: Vec<_> = text.replace("\r\n", "\n").encode_utf16().collect();
        let end = start + insert.len();
        let old = self.text.splice(r, insert).collect();
        self.undo.push_back((start..end, old));
        while self.undo.len() > 100
            || self.undo.iter().map(|(_, v)| v.len()).sum::<usize>() > 8 * 1024 * 1024
        {
            self.undo.pop_front();
        }
        self.marked = mark.then_some(start..end);
        self.cursor = end;
        self.anchor = end;
        self.index();
        self.show(cx)
    }
    fn boundary(&self, n: usize) -> usize {
        let n = n.min(self.text.len());
        if n > 0
            && self
                .text
                .get(n)
                .is_some_and(|v| (0xdc00..=0xdfff).contains(v))
        {
            n - 1
        } else {
            n
        }
    }
    fn key(&mut self, e: &gpui::KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.saving || self.marked.is_some() {
            return;
        }
        let k = &e.keystroke;
        let ctrl = k.modifiers.control || k.modifiers.platform;
        let i = self.line();
        let pos = self.cursor;
        let prev = self.boundary(pos.saturating_sub(1));
        let next = (pos
            + if self
                .text
                .get(pos)
                .is_some_and(|v| (0xd800..=0xdbff).contains(v))
            {
                2
            } else {
                1
            })
        .min(self.text.len());
        let selection = self.selection();
        let key = k.key.as_str();
        match key {
            "a" if ctrl => {
                self.anchor = 0;
                self.cursor = self.text.len();
            }
            "x" | "c" if ctrl => {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(String::from_utf16_lossy(
                    &self.text[selection],
                )));
                if key == "x" {
                    self.replace(None, "", false, cx)
                }
            }
            "v" if ctrl => {
                if let Some(s) = cx.read_from_clipboard().and_then(|v| v.text()) {
                    self.replace(None, &s, false, cx)
                }
            }
            "z" if ctrl => {
                if let Some((r, old)) = self.undo.pop_back() {
                    self.cursor = r.start + old.len();
                    self.anchor = self.cursor;
                    self.text.splice(r, old);
                    self.index();
                }
            }
            "backspace" | "delete" => {
                if selection.is_empty() {
                    self.anchor = if key == "backspace" { prev } else { next }
                }
                self.replace(None, "", false, cx)
            }
            "enter" => self.replace(None, "\n", false, cx),
            "tab" => self.replace(None, "  ", false, cx),
            "home" | "end" | "left" | "right" | "up" | "down" | "pageup" | "pagedown" => {
                self.cursor = match key {
                    "home" if ctrl => 0,
                    "end" if ctrl => self.text.len(),
                    "home" => self.lines[i],
                    "end" => self.end(i),
                    "left" => prev,
                    "right" => next,
                    _ => {
                        let step = match key {
                            "up" => -1,
                            "down" => 1,
                            "pageup" => -15,
                            _ => 15,
                        };
                        let j = i.saturating_add_signed(step).min(self.lines.len() - 1);
                        self.boundary((self.lines[j] + (pos - self.lines[i])).min(self.end(j)))
                    }
                };
                if !k.modifiers.shift {
                    self.anchor = self.cursor
                }
            }
            _ => return,
        }
        cx.stop_propagation();
        self.show(cx)
    }
}
impl EntityInputHandler for Document {
    fn text_for_range(
        &mut self,
        r: Range<usize>,
        adjusted: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let text = self.text.get(r.clone())?;
        *adjusted = Some(r);
        Some(String::from_utf16_lossy(text))
    }
    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.selection(),
            reversed: self.cursor < self.anchor,
        })
    }
    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked.clone()
    }
    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.marked = None;
        cx.notify()
    }
    fn replace_text_in_range(
        &mut self,
        r: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.replace(r, text, false, cx)
    }
    fn replace_and_mark_text_in_range(
        &mut self,
        r: Option<Range<usize>>,
        text: &str,
        _: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.replace(r, text, true, cx)
    }
    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        b: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        Some(b)
    }
    fn character_index_for_point(
        &mut self,
        _: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        Some(self.cursor)
    }
}
impl Render for Document {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let handle = self.focus.clone();
        if !handle.is_focused(w) {
            handle.focus(w, cx)
        }
        let entity = cx.entity();
        let line = self.line();
        let content = String::from_utf16_lossy(&self.text[self.lines[line]..self.end(line)]);
        let hint = if content.contains("PROCESS-NAME") {
            "PROCESS-NAME  ·  按进程文件名匹配，例如 chrome.exe"
        } else if content.contains("DOMAIN-SUFFIX") {
            "DOMAIN-SUFFIX  ·  匹配域名及子域名"
        } else if content.contains("MATCH") {
            "MATCH  ·  匹配其余连接，通常放在规则末尾"
        } else {
            "规则按从上到下的顺序匹配。DIRECT 直连，REJECT 拒绝，其余填代理组名。"
        };
        let rows = uniform_list(
            "code-lines",
            self.lines.len(),
            cx.processor(move |this, range: Range<usize>, w, cx| {
                range
                    .map(|i| {
                        let start = this.lines[i];
                        let end = this.end(i);
                        let text = String::from_utf16_lossy(&this.text[start..end]);
                        let color = if text.trim_start().starts_with('#') {
                            t.muted
                        } else if text.trim_end().ends_with(':') {
                            t.blue
                        } else {
                            t.ink
                        };
                        let run = gpui::TextRun {
                            len: text.len(),
                            font: gpui::font("Consolas"),
                            color: rgb(color).into(),
                            background_color: None,
                            underline: None,
                            strikethrough: None,
                        };
                        let shaped =
                            w.text_system()
                                .shape_line(text.clone().into(), px(14.), &[run], None);
                        let x = |n: usize| {
                            shaped.x_for_index(
                                String::from_utf16_lossy(&this.text[start..n.clamp(start, end)])
                                    .len(),
                            )
                        };
                        let cursor = x(this.cursor);
                        let sel = this.selection();
                        let (left, right) = (x(sel.start), x(sel.end));
                        let origin = Rc::new(Cell::new(px(0.)));
                        let hit = origin.clone();
                        let layout = shaped.clone();
                        row()
                            .id(("code", i))
                            .w_full()
                            .h(px(23.))
                            .gap_2()
                            .when(i == line, |v| v.bg(rgba(0x6787dd18)))
                            .child(t.small().w(px(54.)).text_right().child((i + 1).to_string()))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .h_full()
                                    .relative()
                                    .overflow_hidden()
                                    .child(
                                        canvas(
                                            |_, _, _| (),
                                            move |b, _, w, cx| {
                                                let offset = if i == line {
                                                    (cursor - b.size.width + px(12.)).max(px(0.))
                                                } else {
                                                    px(0.)
                                                };
                                                let base = b.left() - offset;
                                                origin.set(base);
                                                if right > left {
                                                    w.paint_quad(gpui::fill(
                                                        Bounds::new(
                                                            point(base + left, b.top()),
                                                            size(right - left, px(22.)),
                                                        ),
                                                        rgba(0x558bf548),
                                                    ))
                                                }
                                                let _ = shaped.paint(
                                                    point(base, b.top()),
                                                    px(23.),
                                                    gpui::TextAlign::Left,
                                                    None,
                                                    w,
                                                    cx,
                                                );
                                                if i == line {
                                                    w.paint_quad(gpui::fill(
                                                        Bounds::new(
                                                            point(base + cursor, b.top() + px(2.)),
                                                            size(px(2.), px(19.)),
                                                        ),
                                                        rgb(t.blue),
                                                    ))
                                                }
                                            },
                                        )
                                        .h(px(23.))
                                        .absolute()
                                        .inset_0()
                                        .w_full(),
                                    ),
                            )
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(move |this, e: &gpui::MouseDownEvent, w, cx| {
                                    this.focus.focus(w, cx);
                                    let byte = layout.closest_index_for_x(e.position.x - hit.get());
                                    this.cursor = start + text[..byte].encode_utf16().count();
                                    if !e.modifiers.shift {
                                        this.anchor = this.cursor
                                    }
                                    cx.notify()
                                }),
                            )
                    })
                    .collect()
            }),
        )
        .track_scroll(&self.scroll)
        .flex_1()
        .w_full();
        col()
            .flex_1()
            .min_h_0()
            .gap_2()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .child(
                col()
                    .flex_1()
                    .min_h_0()
                    .relative()
                    .rounded(px(12.))
                    .overflow_hidden()
                    .cursor_text()
                    .bg(rgba(if t.dark { 0x111217ff } else { 0xf4f6faff }))
                    .child(
                        canvas(
                            |_, _, _| (),
                            move |b, _, w, cx| {
                                w.handle_input(&handle, ElementInputHandler::new(b, entity), cx)
                            },
                        )
                        .absolute()
                        .size_full(),
                    )
                    .child(rows),
            )
            .child(t.small().child(hint))
            .child(
                row()
                    .flex_wrap()
                    .gap_2()
                    .children(
                        [
                            ("进程", "PROCESS-NAME,chrome.exe,DIRECT"),
                            ("域名", "DOMAIN-SUFFIX,example.org,DIRECT"),
                            ("兜底", "MATCH,DIRECT"),
                        ]
                        .into_iter()
                        .map(|(label, rule)| {
                            let snippet = if self.json {
                                format!("\"{rule}\"")
                            } else {
                                format!("  - {rule}")
                            };
                            button(t, label, true).on_click(cx.listener(move |this, _, _, cx| {
                                this.replace(None, &snippet, false, cx)
                            }))
                        }),
                    )
                    .child(div().flex_1())
                    .child(t.small().child(format!(
                        "行 {}   列 {}",
                        line + 1,
                        self.cursor - self.lines[line] + 1
                    ))),
            )
    }
}
