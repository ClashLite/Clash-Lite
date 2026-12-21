//! Profiles workbench: subscription sources, download tasks, four-tab editor and
//! masked secrets. This module only reads snapshots and sends typed Feature actions.
use crate::features::common::{FeatureCommand, RequestEnvelope, last_reply};
use crate::features::profiles::{snapshot, tr, tr_args};
use crate::service::Message;
use crate::ui::components::*;
use nsh_core::prelude::*;
use serde_json::{Value, json};
use std::sync::atomic::{AtomicU64, Ordering};

static UI_SEQ: AtomicU64 = AtomicU64::new(1);
const PAGE_LINES: usize = 200;

#[derive(Clone, Copy)]
struct Ui {
    import_mode: Signal<u32>,
    import_name: Signal<String>,
    import_url: Signal<String>,
    import_content: Signal<String>,
    import_pending: Signal<String>,
    import_pending_source: Signal<String>,
    import_pending_text: Signal<String>,
    import_pending_name: Signal<String>,
    search: Signal<String>,
    page: Signal<u32>,
    tab: Signal<u32>,
    notice: Signal<String>,
    pending_select: Signal<String>,
    pending_delete: Signal<String>,
    delete_replacement: Signal<String>,
    rename: Signal<String>,
    link_draft: Signal<String>,
    interval_draft: Signal<String>,
    ua_draft: Signal<String>,
    timeout_draft: Signal<String>,
    proxy_draft: Signal<String>,
    auth_draft: Signal<String>,
    override_draft: Signal<String>,
    max_conc_draft: Signal<String>,
    max_attempts_draft: Signal<String>,
    draft_buffer: Signal<String>,
    undo_stack: Signal<Vec<String>>,
    redo_stack: Signal<Vec<String>>,
    base_text: Signal<String>,
    editor_token: Signal<String>,
    editor_pending: Signal<String>,
    editor_pending_kind: Signal<String>,
    editor_pending_text: Signal<String>,
}

fn sval(v: &Value, k: &str) -> String {
    v.get(k)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}
fn nval(v: &Value, k: &str) -> u64 {
    v.get(k).and_then(Value::as_u64).unwrap_or(0)
}
fn bval(v: &Value, k: &str) -> bool {
    v.get(k).and_then(Value::as_bool).unwrap_or(false)
}
fn list<'a>(v: &'a Value, k: &str) -> &'a [Value] {
    v.get(k)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
}
fn code_label(code: &str) -> String {
    let key = format!("err.{}", code);
    let label = tr(&key);
    if label == key || label.is_empty() {
        code.to_owned()
    } else {
        label
    }
}
fn failure_code(rec: &Value) -> String {
    if let Some(f) = rec.get("failure") {
        if let Some(s) = f.as_str() {
            return s.to_owned();
        }
        if let Some(s) = f.get("code").and_then(Value::as_str) {
            return s.to_owned();
        }
    }
    String::new()
}
fn phase_label(phase: &str) -> String {
    tr(&format!("phase.{}", phase))
}
fn phase_color(phase: &str) -> AdaptiveColor {
    match phase {
        "done" => mint(),
        "failed" | "cancelled" => danger_color(),
        "waiting" | "retry" => warn_color(),
        "idle" => muted(),
        _ => accent(),
    }
}
fn origin_label(origin: &str) -> String {
    tr(&format!("origin.{}", origin))
}
fn moment(t: u64, now: u64) -> String {
    if t == 0 {
        return "—".to_owned();
    }
    if now >= t {
        let sec = (now - t) / 1000;
        if sec < 60 {
            tr_args("ui.ago_seconds", &[("n", sec.to_string())])
        } else if sec < 3600 {
            tr_args("ui.ago_minutes", &[("n", (sec / 60).to_string())])
        } else {
            tr_args("ui.ago_hours", &[("n", (sec / 3600).to_string())])
        }
    } else {
        let sec = (t - now) / 1000;
        if sec < 60 {
            tr_args("ui.in_seconds", &[("n", sec.to_string())])
        } else if sec < 3600 {
            tr_args("ui.in_minutes", &[("n", (sec / 60).to_string())])
        } else {
            tr_args("ui.in_hours", &[("n", (sec / 3600).to_string())])
        }
    }
}
fn send_id(ui: &Ui, action: &str, id: Option<&str>, rev: u64, payload: Value) -> String {
    ui.notice.set(String::new());
    let seq = UI_SEQ.fetch_add(1, Ordering::Relaxed);
    let request_id = format!("ui-profiles-{}", seq);
    let env = RequestEnvelope::new(request_id.clone(), id.map(str::to_owned), rev);
    crate::session::send(Message::Feature(FeatureCommand::new(
        "profiles", action, env, payload,
    )));
    request_id
}
fn send(ui: &Ui, action: &str, id: Option<&str>, rev: u64, payload: Value) {
    let _ = send_id(ui, action, id, rev, payload);
}

/// Only a reply matching the single in-flight import may consume input.
fn import_ack(
    reply_ok: bool,
    source: &str,
    sent_text: &str,
    sent_name: &str,
    current_text: &mut String,
    current_name: &mut String,
) -> bool {
    if !reply_ok {
        return false;
    }
    let unchanged = if source == "url" {
        current_text.trim() == sent_text.trim()
    } else {
        current_text == sent_text
    };
    if unchanged {
        current_text.clear();
    }
    if current_name.trim() == sent_name.trim() {
        current_name.clear();
    }
    true
}

/// Local editor state is advanced only from an acknowledged request.  A
/// rejected request leaves the user's buffer, revision base and both stacks
/// exactly as they were.
fn editor_ack(
    ok: bool,
    kind: &str,
    target: &str,
    base: &mut String,
    buffer: &mut String,
    undo: &mut Vec<String>,
    redo: &mut Vec<String>,
) -> bool {
    if !ok {
        return false;
    }
    match kind {
        "update" => {
            if *base != target {
                undo.push(base.clone());
                if undo.len() > 100 {
                    undo.remove(0);
                }
                redo.clear();
                *base = target.to_owned();
            }
        }
        "undo" => {
            let old = base.clone();
            undo.pop();
            redo.push(old);
            *base = target.to_owned();
            *buffer = target.to_owned();
        }
        "redo" => {
            let old = base.clone();
            redo.pop();
            undo.push(old);
            *base = target.to_owned();
            *buffer = target.to_owned();
        }
        "discard" => {
            undo.clear();
            redo.clear();
        }
        _ => {}
    }
    true
}

fn reconcile_import(ui: &Ui) {
    let pending = ui.import_pending.get();
    if pending.is_empty() {
        return;
    }
    let Some(reply) = last_reply() else {
        return;
    };
    if reply.envelope.request_id != pending {
        return;
    }
    ui.import_pending.set(String::new());
    if !reply.ok {
        return;
    }
    let source = ui.import_pending_source.get();
    let mut text = if source == "url" {
        ui.import_url.get()
    } else {
        ui.import_content.get()
    };
    let mut name = ui.import_name.get();
    let _ = import_ack(
        true,
        &source,
        &ui.import_pending_text.get(),
        &ui.import_pending_name.get(),
        &mut text,
        &mut name,
    );
    if source == "url" {
        ui.import_url.set(text);
    } else {
        ui.import_content.set(text);
    }
    ui.import_name.set(name);
}

fn reconcile_editor(ui: &Ui) {
    let pending = ui.editor_pending.get();
    if pending.is_empty() {
        return;
    }
    let Some(reply) = last_reply() else {
        return;
    };
    if reply.envelope.request_id != pending {
        return;
    }
    let kind = ui.editor_pending_kind.get();
    let target = ui.editor_pending_text.get();
    let mut base = ui.base_text.get();
    let mut buffer = ui.draft_buffer.get();
    let mut undo = ui.undo_stack.get();
    let mut redo = ui.redo_stack.get();
    let accepted = editor_ack(
        reply.ok,
        &kind,
        &target,
        &mut base,
        &mut buffer,
        &mut undo,
        &mut redo,
    );
    ui.editor_pending.set(String::new());
    if !accepted {
        return;
    }
    ui.base_text.set(base);
    ui.draft_buffer.set(buffer);
    ui.undo_stack.set(undo);
    ui.redo_stack.set(redo);
    if kind == "discard" {
        // Re-read the committed raw text on the next detail render.
        ui.editor_token.set(String::new());
    }
}
fn field(sig: Signal<String>, key: &'static str) -> nsh_base::Input {
    nsh_base::input()
        .value(move || sig.get())
        .on_change(move |v: &str| sig.set(v.to_owned()))
        .placeholder(move || tr(key))
        .h(px(36.))
        .min_w(px(130.))
        .flex_1()
        .px_3()
        .rounded(px(8.))
        .border_1()
        .border_color(edge())
        .bg(control())
}
fn area(sig: Signal<String>, key: &'static str) -> nsh_base::Input {
    nsh_base::input()
        .value(move || sig.get())
        .on_change(move |v: &str| sig.set(v.to_owned()))
        .placeholder(move || tr(key))
        .multiline(true)
        .h(px(150.))
        .w_full()
        .px_3()
        .rounded(px(8.))
        .border_1()
        .border_color(edge())
        .bg(control())
}
fn small(text_value: impl Into<String>) -> impl IntoElement {
    let value: String = text_value.into();
    text(value).text_size(px(12.)).text_color(muted())
}
fn section(title_key: &str, body: impl IntoElement) -> AnyElement {
    card(
        view()
            .flex_col()
            .gap_2()
            .child(text(tr(title_key)).font_weight(FontWeight::SEMIBOLD))
            .child(body),
    )
    .into_element()
}
fn row(children: Vec<AnyElement>) -> View {
    let mut r = view()
        .flex_row()
        .items_center()
        .flex_wrap()
        .gap_2()
        .w_full();
    for c in children {
        r = r.child(c);
    }
    r
}
fn button_row(children: Vec<AnyElement>) -> View {
    row(children)
}

pub(crate) fn panel() -> AnyElement {
    let ui = Ui {
        import_mode: signal(0u32),
        import_name: signal(String::new()),
        import_url: signal(String::new()),
        import_content: signal(String::new()),
        import_pending: signal(String::new()),
        import_pending_source: signal(String::new()),
        import_pending_text: signal(String::new()),
        import_pending_name: signal(String::new()),
        search: signal(String::new()),
        page: signal(0u32),
        tab: signal(0u32),
        notice: signal(String::new()),
        pending_select: signal(String::new()),
        pending_delete: signal(String::new()),
        delete_replacement: signal(String::new()),
        rename: signal(String::new()),
        link_draft: signal(String::new()),
        interval_draft: signal(String::new()),
        ua_draft: signal(String::new()),
        timeout_draft: signal(String::new()),
        proxy_draft: signal(String::new()),
        auth_draft: signal(String::new()),
        override_draft: signal(String::new()),
        max_conc_draft: signal(String::new()),
        max_attempts_draft: signal(String::new()),
        draft_buffer: signal(String::new()),
        undo_stack: signal(Vec::new()),
        redo_stack: signal(Vec::new()),
        base_text: signal(String::new()),
        editor_token: signal(String::new()),
        editor_pending: signal(String::new()),
        editor_pending_kind: signal(String::new()),
        editor_pending_text: signal(String::new()),
    };
    dynamic(move || render_page(snapshot(), ui)).into_element()
}

fn render_page(snap: Value, ui: Ui) -> AnyElement {
    let mut page = view()
        .flex_col()
        .gap(px(12.))
        .p_4()
        .w_full()
        .flex_1()
        .child(
            view()
                .flex_col()
                .gap_1()
                .child(
                    text(tr("ui.title"))
                        .font_weight(FontWeight::BOLD)
                        .text_size(px(22.)),
                )
                .child(small(tr("ui.subtitle"))),
        );
    if !bval(&snap, "initialized") {
        page = page.child(card(small(tr("ui.not_initialized"))));
        return page.into_element();
    }
    // Reconcile before building any controls so an acknowledged save/reject
    // is reflected in this render and the reply cannot be consumed twice.
    reconcile_import(&ui);
    reconcile_editor(&ui);
    let now = nval(&snap, "now");
    let records = list(&snap, "records");
    let selected = sval(&snap, "selected");
    let status = crate::session::status();
    let published = status
        .library
        .cards
        .iter()
        .find(|c| c.active)
        .and_then(|c| c.draft.as_ref());
    let active = records
        .iter()
        .find(|r| {
            published.is_some_and(|(key, digest)| {
                *key == format!("profile:{}", sval(r, "id")) && *digest == sval(r, "digest")
            })
        })
        .map(|r| sval(r, "id"))
        .unwrap_or_default();

    // Header and due-task trigger
    let has_links = records.iter().any(|r| bval(r, "has_link"));
    let tick_ui = ui;
    let header = card(
        view()
            .flex_col()
            .gap_2()
            .child(row(vec![
                status_badge(
                    tr_args(
                        "ui.counts",
                        &[("n", records.len().to_string()), ("active", active.clone())],
                    ),
                    accent(),
                    false,
                )
                .into_element(),
                action(&tr("ui.check_due"), true, move || {
                    send(&tick_ui, "tick", None, 0, json!({}))
                })
                .into_element(),
                action(&tr("ui.update_all"), has_links, move || {
                    send(&ui, "update_all", None, 0, json!({}))
                })
                .into_element(),
            ]))
            .child(small(tr_args(
                "ui.global_summary",
                &[
                    (
                        "conc",
                        nval(
                            snap.get("settings").unwrap_or(&Value::Null),
                            "max_concurrency",
                        )
                        .to_string(),
                    ),
                    (
                        "attempts",
                        nval(snap.get("settings").unwrap_or(&Value::Null), "max_attempts")
                            .to_string(),
                    ),
                ],
            ))),
    );
    page = page.child(header);

    // Flash / error strip
    let notice = ui.notice.get();
    if !notice.is_empty() {
        page = page.child(card_tinted(warn_color(), warn_color(), small(notice)));
    }
    page = page.child(small(crate::i18n::t().studio.draft_hint.to_owned()));
    if let Some(reply) = last_reply()
        && reply.module == "profiles"
        && (!reply.ok || !reply.diagnostics.is_empty())
    {
        let mut lines: Vec<String> = Vec::new();
        for d in &reply.diagnostics {
            lines.push(format!("{} · {}", d.code, d.message));
        }
        if !reply.ok && lines.is_empty() {
            lines.push(code_label("request.failed"));
        }
        page = page.child(card_tinted(
            if reply.ok {
                warn_color()
            } else {
                danger_color()
            },
            if reply.ok {
                warn_color()
            } else {
                danger_color()
            },
            small(lines.join("\n")),
        ));
    }
    let last_err = if let Some(e) = snap.get("last_error").filter(|v| !v.is_null()) {
        if let Some(code) = e.get("code").and_then(Value::as_str) {
            code_label(code)
        } else if let Some(code) = e.as_str() {
            code_label(code)
        } else {
            String::new()
        }
    } else {
        String::new()
    };
    if !last_err.is_empty() {
        page = page.child(card_tinted(
            danger_color(),
            danger_color(),
            small(format!("{}: {}", tr("ui.last_error"), last_err)),
        ));
    }
    if let Some(e) = snap.get("persist_error").and_then(Value::as_str)
        && !e.is_empty()
    {
        page = page.child(card_tinted(
            danger_color(),
            danger_color(),
            small(code_label(e)),
        ));
    }

    page = page.child(render_import(ui, &snap, records));
    page = page.child(render_records(ui, &snap, records, &selected, &active, now));
    page = page.child(render_detail(ui, &snap, records, &selected));
    page = page.child(render_tasks(ui, &snap, records));
    page = page.child(render_globals(ui, &snap));
    page.into_element()
}

fn dispatch_import(ui: &Ui, source: &str, payload: Value, sent_text: String, sent_name: String) {
    if !ui.import_pending.get().is_empty() {
        return;
    }
    ui.import_pending_source.set(source.to_owned());
    ui.import_pending_text.set(sent_text);
    ui.import_pending_name.set(sent_name);
    let id = send_id(ui, "import", None, 0, payload);
    ui.import_pending.set(id);
}

fn render_import(ui: Ui, _snap: &Value, records: &[Value]) -> AnyElement {
    let mode = ui.import_mode.get().min(4);
    let import_pending = !ui.import_pending.get().is_empty();
    let mut bar = view()
        .flex_row()
        .items_center()
        .flex_wrap()
        .gap_2()
        .w_full();
    bar = bar
        .child(segment_button(
            &tr("ui.source_url"),
            mode == 0,
            true,
            move || ui.import_mode.set(0),
        ))
        .child(segment_button(
            &tr("ui.source_paste"),
            mode == 1,
            true,
            move || ui.import_mode.set(1),
        ))
        .child(segment_button(
            &tr("ui.source_share"),
            mode == 2,
            true,
            move || ui.import_mode.set(2),
        ))
        .child(segment_button(
            &tr("ui.source_base64"),
            mode == 3,
            true,
            move || ui.import_mode.set(3),
        ))
        .child(segment_button(
            &tr("ui.source_snapshot"),
            mode == 4,
            true,
            move || ui.import_mode.set(4),
        ))
        .child(field(ui.import_name, "ui.name_optional"));
    let mut body = view().flex_col().gap_2().w_full();
    body = body.child(bar);
    if mode == 0 {
        body = body.child(field(ui.import_url, "ui.url_placeholder"));
    } else {
        let (hint, placeholder) = match mode {
            1 => ("ui.paste_hint", "ui.content_placeholder"),
            2 => ("ui.share_hint", "ui.share_placeholder"),
            3 => ("ui.base64_hint", "ui.base64_placeholder"),
            _ => ("ui.snapshot_hint", "ui.snapshot_placeholder"),
        };
        body = body
            .child(small(tr(hint)))
            .child(area(ui.import_content, placeholder));
    }
    let go_ui = ui;
    let go = primary_action(&tr("ui.import_fetch"), !import_pending, move || {
        if !go_ui.import_pending.get().is_empty() {
            return;
        }
        let mode = go_ui.import_mode.get();
        let name = go_ui.import_name.get().trim().to_owned();
        if mode == 0 {
            let url = go_ui.import_url.get().trim().to_owned();
            if url.is_empty() {
                go_ui.notice.set(tr("ui.need_url"));
                return;
            }
            let mut p = json!({"source":"url", "url":url, "fetch":true});
            if !name.is_empty() {
                p["name"] = json!(name);
            }
            // Keep the input until the matching import reply.  A rejected
            // URL/name stays recoverable; the background fetch outcome is
            // reported on the created record and its task.
            dispatch_import(&go_ui, "url", p, url, name);
        } else {
            let content = go_ui.import_content.get();
            if content.trim().is_empty() {
                go_ui.notice.set(tr("ui.need_content"));
                return;
            }
            let source = match mode {
                1 => "content",
                2 => "share",
                3 => "base64",
                _ => "snapshot",
            };
            let mut p = json!({"source":source, "content":content});
            if !name.is_empty() {
                p["name"] = json!(name);
            }
            dispatch_import(&go_ui, source, p, content, name);
        }
    });
    body = body.child(button_row(vec![go.into_element()]));
    if import_pending {
        body = body.child(small(tr("ui.import_pending")));
    }
    body = body.child(small(tr_args(
        "ui.import_hint",
        &[("n", records.len().to_string())],
    )));
    section("ui.import_title", body)
}

fn render_records(
    ui: Ui,
    snap: &Value,
    records: &[Value],
    selected: &str,
    active: &str,
    now: u64,
) -> AnyElement {
    let any_draft = snap
        .get("draft_open")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let mut body = view().flex_col().gap_2().w_full();
    if let Some(undo) = snap.get("undo_delete").and_then(Value::as_object) {
        let name = undo
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        let undo_ui = ui;
        body = body.child(
            view()
                .flex_row()
                .items_center()
                .flex_wrap()
                .gap_2()
                .p_2()
                .rounded(px(8.))
                .bg(surface_alt())
                .border_1()
                .border_color(edge())
                .child(small(tr_args("ui.undo_delete_banner", &[("name", name)])))
                .child(compact(&tr("ui.undo_delete"), !any_draft, move || {
                    send(&undo_ui, "undo_delete", None, 0, json!({}));
                }))
                .into_element(),
        );
    }
    if records.is_empty() {
        body = body.child(small(tr("ui.no_records")));
    }
    for r in records {
        let id = sval(r, "id");
        let rev = nval(r, "revision");
        let name = sval(r, "name");
        let phase = sval(r, "phase");
        let origin = sval(r, "origin");
        let is_active = id == active;
        let mut line = view()
            .flex_col()
            .gap_1()
            .p_3()
            .w_full()
            .rounded(px(8.))
            .border_1()
            .border_color(if id == selected { accent() } else { edge() })
            .bg(if id == selected {
                surface_alt()
            } else {
                surface()
            });
        let mut top = row(vec![]);
        top = top
            .child(text(name.clone()).font_weight(FontWeight::SEMIBOLD))
            .child(tag(origin_label(&origin), muted()).into_element())
            .child(status_badge(phase_label(&phase), phase_color(&phase), true).into_element())
            .child(tag(format!("v{}", rev), muted()).into_element())
            .child(
                small(format!(
                    "{}: {}",
                    tr("ui.updated"),
                    moment(nval(r, "updated_at"), now)
                ))
                .into_element(),
            )
            .child(
                small(tr_args(
                    "ui.usage_saved",
                    &[(
                        "used",
                        human_bytes(
                            r.get("usage")
                                .and_then(|u| u.get("total"))
                                .and_then(Value::as_u64)
                                .unwrap_or(0),
                        ),
                    )],
                ))
                .into_element(),
            );
        if is_active {
            top = top.child(tag(tr("ui.active"), accent()).into_element());
        }
        if bval(r, "has_draft") {
            top = top.child(tag(tr("ui.has_draft"), warn_color()).into_element());
        }
        if bval(r, "has_active_task") {
            top = top.child(tag(tr("ui.busy"), accent()).into_element());
        }
        if bval(r, "needs_user") {
            top = top.child(tag(tr("ui.needs_user"), warn_color()).into_element());
        }
        if bval(r, "has_link") {
            top = top.child(tag(tr("ui.remote"), muted()).into_element());
        }
        if bval(r, "link_locked") {
            top = top.child(tag(tr("ui.link_locked"), warn_color()).into_element());
        }
        line = line.child(top);
        let fc = failure_code(r);
        if !fc.is_empty() {
            line = line.child(small(format!("{}: {}", tr("ui.failure"), code_label(&fc))));
        }
        if nval(r, "attempts") > 0 {
            line = line.child(small(tr_args(
                "ui.attempts",
                &[("n", nval(r, "attempts").to_string())],
            )));
        }
        let last_success = nval(r, "last_success_at");
        line = line.child(small(format!(
            "{}: {}",
            tr("ui.last_success"),
            moment(last_success, now)
        )));
        let next = nval(r, "next_attempt_at");
        if next > 0 && bval(r, "auto_update") {
            line = line.child(small(format!(
                "{}: {}",
                tr("ui.next_attempt"),
                moment(next, now)
            )));
        }
        let select_ui = ui;
        let select_id = id.clone();
        let mut acts = vec![if id == selected {
            action(&tr("ui.selected"), false, || {}).into_element()
        } else {
            action(&tr("ui.select"), true, move || {
                if any_draft {
                    select_ui.pending_select.set(select_id.clone());
                } else {
                    send(&select_ui, "select", None, 0, json!({"id": select_id}));
                }
            })
            .into_element()
        }];
        if id == selected && id != active {
            let activate_ui = ui;
            let a_id = id.clone();
            let revision = r["revision"].as_u64().unwrap_or(0);
            let digest = sval(r, "digest");
            let can = !digest.is_empty()
                && !bval(r, "has_draft")
                && !crate::session::status().library.busy
                && !bval(r, "needs_user")
                && !bval(r, "has_active_task");
            acts.push(
                action(crate::i18n::t().studio.publish, can, move || {
                    send(
                        &activate_ui,
                        "activate",
                        Some(&a_id),
                        revision,
                        json!({"digest":digest}),
                    );
                })
                .into_element(),
            );
        }
        if bval(r, "has_link") {
            let update_ui = ui;
            let u_id = id.clone();
            let busy = bval(r, "has_active_task");
            acts.push(
                action(
                    &tr(if busy { "ui.updating" } else { "ui.update" }),
                    !busy,
                    move || {
                        send(&update_ui, "update", Some(&u_id), 0, json!({}));
                    },
                )
                .into_element(),
            );
        }
        if bval(r, "has_active_task") {
            let cancel_ui = ui;
            let c_id = id.clone();
            acts.push(
                action(&tr("ui.cancel"), true, move || {
                    send(&cancel_ui, "cancel", Some(&c_id), 0, json!({}));
                })
                .into_element(),
            );
        }
        let del_ui = ui;
        let d_id = id.clone();
        acts.push(
            action(&tr("ui.delete"), true, move || {
                del_ui.pending_delete.set(d_id.clone());
                del_ui.delete_replacement.set(String::new());
            })
            .into_element(),
        );
        let act_row = row(acts);
        line = line.child(act_row);
        if ui.pending_delete.get() == id {
            line = line.child(render_delete_choice(ui, r, records, &id, rev));
        }
        if ui.pending_select.get() == id {
            let cancel_ui = ui;
            line = line.child(card_tinted(
                warn_color(),
                warn_color(),
                view()
                    .flex_col()
                    .gap_2()
                    .child(small(tr("ui.unsaved_leave_confirm")))
                    .child(button_row(vec![
                        danger_action(&tr("ui.leave_without_saving"), true, move || {
                            let target = cancel_ui.pending_select.get();
                            cancel_ui.pending_select.set(String::new());
                            cancel_ui.draft_buffer.set(String::new());
                            cancel_ui.editor_token.set(String::new());
                            send(
                                &cancel_ui,
                                "edit_discard",
                                Some(&target),
                                0,
                                json!({"id": target}),
                            );
                            send(
                                &cancel_ui,
                                "select",
                                Some(&target),
                                0,
                                json!({"id": target}),
                            );
                        })
                        .into_element(),
                        action(&tr("ui.stay"), true, move || {
                            cancel_ui.pending_select.set(String::new())
                        })
                        .into_element(),
                    ])),
            ));
        }
        body = body.child(line);
    }
    section("ui.records_title", body)
}

fn human_bytes(n: u64) -> String {
    if n >= 1024 * 1024 {
        format!("{:.1} MB", n as f64 / 1024.0 / 1024.0)
    } else if n >= 1024 {
        format!("{:.1} KB", n as f64 / 1024.0)
    } else {
        format!("{} B", n)
    }
}

fn render_delete_choice(ui: Ui, rec: &Value, records: &[Value], id: &str, rev: u64) -> AnyElement {
    let is_active = bval(rec, "is_active");
    let others: Vec<&Value> = records
        .iter()
        .filter(|r| sval(r, "id") != id && bval(r, "has_content"))
        .collect();
    let mut box_view = view()
        .flex_col()
        .gap_2()
        .p_3()
        .w_full()
        .rounded(px(8.))
        .border_1()
        .border_color(danger_color())
        .bg(surface_alt());
    box_view = box_view.child(small(tr("ui.delete_confirm")));
    let replacement = ui.delete_replacement.get();
    if is_active && !others.is_empty() {
        box_view = box_view.child(small(tr("ui.choose_replacement")));
        let mut choices = row(vec![]);
        for other in &others {
            let oid = sval(other, "id");
            let choice_ui = ui;
            let cid = oid.clone();
            let chosen = replacement == oid;
            choices = choices.child(
                segment_button(
                    &format!("{} {}", if chosen { "●" } else { "○" }, sval(other, "name")),
                    chosen,
                    true,
                    move || {
                        choice_ui.delete_replacement.set(cid.clone());
                    },
                )
                .into_element(),
            );
        }
        box_view = box_view.child(choices);
    }
    let confirm_ui = ui;
    let confirm_id = id.to_owned();
    let can_confirm =
        !is_active || !others.is_empty() && !replacement.is_empty() || others.is_empty();
    let can_delete = if is_active { can_confirm } else { true };
    let mut confirm_payload = json!({"id": id});
    if is_active {
        if others.is_empty() {
            confirm_payload["replacement"] = Value::Null;
        } else {
            confirm_payload["replacement"] = json!(replacement);
        }
    }
    box_view = box_view.child(button_row(vec![
        danger_action(
            &tr("ui.delete_confirm_button"),
            can_delete && can_confirm,
            move || {
                send(
                    &confirm_ui,
                    "delete",
                    Some(&confirm_id),
                    rev,
                    confirm_payload.clone(),
                );
                confirm_ui.pending_delete.set(String::new());
            },
        )
        .into_element(),
        action(&tr("ui.cancel"), true, move || {
            confirm_ui.pending_delete.set(String::new());
            confirm_ui.delete_replacement.set(String::new());
        })
        .into_element(),
    ]));
    box_view.into_element()
}

fn render_detail(ui: Ui, snap: &Value, records: &[Value], selected: &str) -> AnyElement {
    let detail = match snap.get("detail").filter(|v| !v.is_null()) {
        Some(v) => v,
        None => return section("ui.detail_title", small(tr("ui.no_selection"))),
    };
    if !bval(detail, "has_content") {
        let rec = snap
            .get("detail")
            .and_then(|d| d.get("id"))
            .and_then(Value::as_str)
            .unwrap_or(selected);
        let _ = rec;
        return section("ui.detail_title", small(tr("ui.no_content")));
    }
    let rev = records
        .iter()
        .find(|r| sval(r, "id") == selected)
        .map(|r| nval(r, "revision"))
        .unwrap_or(0);
    let is_remote = detail.get("link").map(|v| !v.is_null()).unwrap_or(false)
        || records
            .iter()
            .find(|r| sval(r, "id") == selected)
            .map(|r| bval(r, "has_link"))
            .unwrap_or(false);
    let revealed = bval(detail, "revealed_text");
    let draft_opt = detail.get("draft").filter(|v| bval(v, "open"));
    let draft_exists = draft_opt.is_some();
    let preview = draft_opt
        .and_then(|d| d.get("preview"))
        .unwrap_or(detail.get("preview").unwrap_or(&Value::Null));
    let raw_text = if draft_exists {
        sval(draft_opt.unwrap(), "text")
    } else {
        sval(detail, "raw_text")
    };
    let token = format!(
        "{}:{}:{}:{}",
        selected,
        rev,
        if revealed { 1 } else { 0 },
        if draft_exists { 1 } else { 0 }
    );
    let mut cleared_by_sync = false;
    if ui.editor_token.get() != token {
        ui.editor_token.set(token.clone());
        let snap_text = if draft_exists {
            sval(draft_opt.unwrap(), "text")
        } else {
            sval(detail, "raw_text")
        };
        ui.draft_buffer.set(snap_text.clone());
        ui.base_text.set(snap_text);
        ui.undo_stack.set(Vec::new());
        ui.redo_stack.set(Vec::new());
        // A selection, revision, reveal or server-side draft change makes any
        // in-flight editor command stale; its late reply must be ignored.
        ui.editor_pending.set(String::new());
        ui.editor_pending_kind.set(String::new());
        ui.editor_pending_text.set(String::new());
        cleared_by_sync = true;
    }
    let _ = cleared_by_sync;
    let can_edit = !is_remote && (revealed || !raw_text.contains("<redacted>"));
    let buffer = ui.draft_buffer.get();
    let base = ui.base_text.get();
    let local_dirty = buffer != base;
    let editor_pending = !ui.editor_pending.get().is_empty();
    let mut block = view().flex_col().gap_2().w_full();
    block = block.child(row(vec![
        small(tr_args(
            "ui.rev_digest",
            &[
                ("rev", rev.to_string()),
                (
                    "digest",
                    sval(detail, "raw_digest")
                        .chars()
                        .take(12)
                        .collect::<String>(),
                ),
            ],
        ))
        .into_element(),
        if is_remote {
            tag(tr("ui.remote_readonly"), warn_color()).into_element()
        } else {
            tag(tr("ui.local"), mint()).into_element()
        },
        if !bval(preview, "valid") {
            tag(tr("ui.invalid"), danger_color()).into_element()
        } else {
            tag(tr("ui.valid"), mint()).into_element()
        },
    ]));
    block = block.child(small(tr_args(
        "ui.rule_count",
        &[("n", nval(preview, "rule_count").to_string())],
    )));

    // Reveal controls
    let rv_ui = ui;
    let rv_id = selected.to_owned();
    let mut reveal_actions = vec![
        action(
            &tr(if revealed {
                "ui.hide_content"
            } else {
                "ui.reveal_content"
            }),
            true,
            move || {
                send(
                    &rv_ui,
                    if revealed { "conceal" } else { "reveal" },
                    Some(&rv_id),
                    0,
                    json!({"field":"text"}),
                );
            },
        )
        .into_element(),
    ];
    if is_remote
        && bval(
            records
                .iter()
                .find(|r| sval(r, "id") == selected)
                .unwrap_or(&Value::Null),
            "has_link",
        )
    {
        let lk_ui = ui;
        let lk_id = selected.to_owned();
        let shown = bval(detail, "link_revealed");
        reveal_actions.push(
            action(
                &tr(if shown {
                    "ui.hide_link"
                } else {
                    "ui.reveal_link"
                }),
                true,
                move || {
                    send(
                        &lk_ui,
                        if shown { "conceal" } else { "reveal" },
                        Some(&lk_id),
                        0,
                        json!({"field":"link"}),
                    );
                },
            )
            .into_element(),
        );
    }
    if bval(detail, "has_auth") {
        let ak_ui = ui;
        let ak_id = selected.to_owned();
        let shown = !sval(detail, "auth_header").is_empty();
        reveal_actions.push(
            action(
                &tr(if shown {
                    "ui.hide_auth"
                } else {
                    "ui.reveal_auth"
                }),
                true,
                move || {
                    send(
                        &ak_ui,
                        if shown { "conceal" } else { "reveal" },
                        Some(&ak_id),
                        0,
                        json!({"field":"auth"}),
                    );
                },
            )
            .into_element(),
        );
    }
    block = block.child(row(reveal_actions));
    if bval(detail, "auth_invalid") {
        block = block.child(small(tr("ui.auth_invalid_hint")));
    }
    if let Some(link) = detail
        .get("link")
        .and_then(Value::as_str)
        .filter(|x| !x.is_empty())
    {
        block = block.child(small(format!("{}: {}", tr("ui.secret_shown_once"), link)));
    }
    if let Some(auth) = detail
        .get("auth_header")
        .and_then(Value::as_str)
        .filter(|x| !x.is_empty())
    {
        block = block.child(small(format!("{}: {}", tr("ui.secret_shown_once"), auth)));
    }

    // Diagnostics
    let diags = list(preview, "diagnostics");
    let preview_for_jump = preview.clone();
    if !diags.is_empty() {
        let mut dg = view()
            .flex_col()
            .gap_1()
            .p_3()
            .w_full()
            .rounded(px(8.))
            .border_1()
            .border_color(warn_color())
            .bg(surface_alt());
        for d in diags {
            let path = sval(d, "path");
            let message = sval(d, "message");
            let code = sval(d, "code");
            let severity = sval(d, "severity");
            let diag_line = d.get("syntax_line").and_then(Value::as_u64);
            let preview_for_jump = preview_for_jump.clone();
            let mut drow = row(vec![
                tag(
                    severity.clone(),
                    if severity == "Blocking" || severity == "Error" {
                        danger_color()
                    } else {
                        warn_color()
                    },
                )
                .into_element(),
                small(format!("{} {} — {}", code, path, message)).into_element(),
            ]);
            let jump_ui = ui;
            let jp = path.clone();
            drow = drow.child(
                action(&tr("ui.locate"), true, move || {
                    if let Some(line) = diag_line {
                        jump_ui
                            .page
                            .set(((line.saturating_sub(1)) / PAGE_LINES as u64) as u32);
                        jump_ui.notice.set(String::new());
                    } else {
                        let text_now = tab_text_now(
                            ui.tab.get(),
                            if ui.tab.get() == 0 {
                                ui.draft_buffer.get()
                            } else {
                                String::new()
                            },
                            &preview_for_jump,
                        );
                        let target = jp.clone();
                        jump_to_line(&jump_ui, &text_now, &target);
                    }
                })
                .into_element(),
            );
            dg = dg.child(drow);
        }
        block = block.child(dg);
    }

    // Four view tabs
    let tab = ui.tab.get().min(3);
    let tab_ui = ui;
    let segment = segmented_bar(vec![
        segment_button(&tr("ui.tab_raw"), tab == 0, true, move || {
            tab_ui.tab.set(0);
            tab_ui.page.set(0);
        })
        .into_element(),
        segment_button(&tr("ui.tab_enhanced"), tab == 1, true, move || {
            tab_ui.tab.set(1);
            tab_ui.page.set(0);
        })
        .into_element(),
        segment_button(&tr("ui.tab_final"), tab == 2, true, move || {
            tab_ui.tab.set(2);
            tab_ui.page.set(0);
        })
        .into_element(),
        segment_button(&tr("ui.tab_diff"), tab == 3, true, move || {
            tab_ui.tab.set(3);
            tab_ui.page.set(0);
        })
        .into_element(),
    ]);
    block = block.child(segment);
    let raw_display = if draft_exists {
        raw_text.clone()
    } else {
        sval(detail, "raw_text")
    };
    let tab_text = if tab == 0 {
        raw_display
    } else {
        sval(
            preview,
            ["enhanced_yaml", "final_yaml", "diff"][tab as usize - 1],
        )
    };
    let tab_text_for_lines = tab_text.clone();
    let lines: Vec<&str> = tab_text_for_lines.split('\n').collect();
    let total = lines.len();
    let pc = total.div_ceil(PAGE_LINES).max(1) as u32;
    let page = ui.page.get().min(pc - 1);
    let start = page as usize * PAGE_LINES;
    let end = (start + PAGE_LINES).min(total);
    let mut numbered = String::new();
    for (offset, line) in lines[start..end].iter().enumerate() {
        numbered.push_str(&format!("{:>5} | {}\n", start + offset + 1, line));
    }
    block = block.child(row(vec![
        field(ui.search, "ui.search_placeholder").into_element(),
        action(&tr("ui.find_next"), true, move || {
            let q = ui.search.get().to_lowercase();
            if q.is_empty() {
                return;
            }
            let text_now = tab_text_for_lines.clone();
            let arr: Vec<&str> = text_now.split('\n').collect();
            let cur = (ui.page.get() as usize) * PAGE_LINES;
            let mut found = None;
            for (i, l) in arr.iter().enumerate().skip(cur) {
                if l.to_lowercase().contains(&q) {
                    found = Some(i);
                    break;
                }
            }
            if found.is_none() {
                for (i, l) in arr.iter().enumerate().take(cur) {
                    if l.to_lowercase().contains(&q) {
                        found = Some(i);
                        break;
                    }
                }
            }
            match found {
                Some(i) => ui.page.set((i / PAGE_LINES) as u32),
                None => ui.notice.set(tr("ui.no_match")),
            }
        })
        .into_element(),
        action(&tr("ui.prev_page"), page > 0, move || {
            ui.page.set(page.saturating_sub(1));
        })
        .into_element(),
        small(tr_args(
            "ui.page_of",
            &[
                ("page", (page + 1).to_string()),
                ("pages", pc.to_string()),
                ("lines", total.to_string()),
            ],
        ))
        .into_element(),
        action(&tr("ui.next_page"), page + 1 < pc, move || {
            ui.page.set(page + 1);
        })
        .into_element(),
    ]));
    block = block.child(
        view()
            .p_3()
            .w_full()
            .rounded(px(8.))
            .border_1()
            .border_color(edge())
            .bg(surface_alt())
            .child(text(numbered).text_size(px(11.))),
    );
    block = block.child(small(tr("ui.line_numbers_hint")));

    // Editor
    let mut edit_row = row(vec![]);
    if !is_remote {
        let e_ui = ui;
        let e_id = selected.to_owned();
        if !draft_exists {
            edit_row = edit_row.child(
                action(&tr("ui.edit"), can_edit && !editor_pending, move || {
                    if !e_ui.editor_pending.get().is_empty() {
                        return;
                    }
                    let req = send_id(&e_ui, "edit_open", Some(&e_id), 0, json!({}));
                    e_ui.editor_pending_kind.set("open".into());
                    e_ui.editor_pending_text.set(String::new());
                    e_ui.editor_pending.set(req);
                })
                .into_element(),
            );
        } else {
            let apply_ui = ui;
            let apply_id = selected.to_owned();
            edit_row = edit_row.child(
                primary_action(
                    &tr("ui.apply_validate"),
                    can_edit && local_dirty && !editor_pending,
                    move || {
                        if !apply_ui.editor_pending.get().is_empty() {
                            return;
                        }
                        let t = apply_ui.draft_buffer.get();
                        if t == apply_ui.base_text.get() {
                            return;
                        }
                        // The base and undo stack move only after the backend
                        // acknowledges this exact text at this revision.
                        let req = send_id(
                            &apply_ui,
                            "edit_update",
                            Some(&apply_id),
                            rev,
                            json!({"text": t}),
                        );
                        apply_ui.editor_pending_kind.set("update".into());
                        apply_ui.editor_pending_text.set(t);
                        apply_ui.editor_pending.set(req);
                    },
                )
                .into_element(),
            );
            let can_save = can_edit && !local_dirty && !editor_pending && bval(preview, "valid");
            let save_ui = ui;
            let save_id = selected.to_owned();
            edit_row = edit_row.child(
                primary_action(&tr("ui.save"), can_save, move || {
                    if !save_ui.editor_pending.get().is_empty()
                        || save_ui.draft_buffer.get() != save_ui.base_text.get()
                    {
                        return;
                    }
                    let req = send_id(&save_ui, "edit_save", Some(&save_id), rev, json!({}));
                    save_ui.editor_pending_kind.set("save".into());
                    save_ui.editor_pending_text.set(String::new());
                    save_ui.editor_pending.set(req);
                })
                .into_element(),
            );
            let undo_len = ui.undo_stack.get().len();
            let undo_ui = ui;
            let undo_id = selected.to_owned();
            edit_row = edit_row.child(
                action(
                    &tr("ui.undo"),
                    undo_len > 0 && can_edit && !editor_pending,
                    move || {
                        if !undo_ui.editor_pending.get().is_empty() {
                            return;
                        }
                        let Some(prev) = undo_ui.undo_stack.get().last().cloned() else {
                            return;
                        };
                        let req = send_id(
                            &undo_ui,
                            "edit_update",
                            Some(&undo_id),
                            rev,
                            json!({"text": prev}),
                        );
                        undo_ui.editor_pending_kind.set("undo".into());
                        undo_ui.editor_pending_text.set(prev);
                        undo_ui.editor_pending.set(req);
                    },
                )
                .into_element(),
            );
            let redo_len = ui.redo_stack.get().len();
            let redo_ui = ui;
            let redo_id = selected.to_owned();
            edit_row = edit_row.child(
                action(
                    &tr("ui.redo"),
                    redo_len > 0 && can_edit && !editor_pending,
                    move || {
                        if !redo_ui.editor_pending.get().is_empty() {
                            return;
                        }
                        let Some(next) = redo_ui.redo_stack.get().last().cloned() else {
                            return;
                        };
                        let req = send_id(
                            &redo_ui,
                            "edit_update",
                            Some(&redo_id),
                            rev,
                            json!({"text": next}),
                        );
                        redo_ui.editor_pending_kind.set("redo".into());
                        redo_ui.editor_pending_text.set(next);
                        redo_ui.editor_pending.set(req);
                    },
                )
                .into_element(),
            );
            let discard_ui = ui;
            let discard_id = selected.to_owned();
            edit_row = edit_row.child(
                danger_action(&tr("ui.discard_draft"), !editor_pending, move || {
                    if !discard_ui.editor_pending.get().is_empty() {
                        return;
                    }
                    let req = send_id(&discard_ui, "edit_discard", Some(&discard_id), 0, json!({}));
                    discard_ui.editor_pending_kind.set("discard".into());
                    discard_ui.editor_pending_text.set(String::new());
                    discard_ui.editor_pending.set(req);
                })
                .into_element(),
            );
        }
    }
    block = block.child(edit_row);
    if !is_remote {
        if !can_edit {
            block = block.child(card_tinted(
                warn_color(),
                warn_color(),
                small(tr("ui.reveal_before_edit")),
            ));
        }
        if draft_exists {
            if local_dirty {
                block = block.child(small(tr("ui.apply_before_save")));
            } else if !bval(preview, "valid") {
                block = block.child(small(tr("ui.fix_before_save")));
            }
            if editor_pending {
                // Keep the acknowledged base and buffer immutable while a
                // request is in flight.  The text remains visible, but no
                // local edit can be lost when the reply arrives.
                block = block.child(card_tinted(
                    accent(),
                    accent(),
                    small(tr("ui.editor_sync_pending")),
                ));
                block = block.child(
                    view()
                        .p_3()
                        .w_full()
                        .rounded(px(8.))
                        .border_1()
                        .border_color(edge())
                        .bg(surface_alt())
                        .child(text(buffer.clone()).text_size(px(12.))),
                );
            } else {
                block = block.child(area(ui.draft_buffer, "ui.editor_placeholder"));
            }
            block = block.child(small(tr_args(
                "ui.draft_state",
                &[
                    ("dirty", bval(draft_opt.unwrap(), "dirty").to_string()),
                    ("undo", undo_count(&ui).to_string()),
                ],
            )));
        }
    }

    // Link, schedule, rename, rollback
    block = block.child(divider());
    let mut link_row = row(vec![
        field(ui.link_draft, "ui.link_placeholder").into_element(),
    ]);
    let sl_ui = ui;
    let sl_id = selected.to_owned();
    link_row = link_row.child(
        action(&tr("ui.set_link"), true, move || {
            let v = sl_ui.link_draft.get();
            send(
                &sl_ui,
                "set_link",
                Some(&sl_id),
                0,
                json!({"link": if v.trim().is_empty() { Value::Null } else { json!(v) }}),
            );
            sl_ui.link_draft.set(String::new());
        })
        .into_element(),
    );
    let cl_ui = ui;
    let cl_id = selected.to_owned();
    link_row = link_row.child(
        action(&tr("ui.clear_link"), true, move || {
            send(
                &cl_ui,
                "set_link",
                Some(&cl_id),
                0,
                json!({"link": Value::Null}),
            );
        })
        .into_element(),
    );
    block = block.child(link_row);
    block = block.child(small(tr("ui.link_masked_hint")));

    let mut sched = row(vec![
        field(ui.interval_draft, "ui.interval_placeholder").into_element(),
    ]);
    let on_ui = ui;
    let on_id = selected.to_owned();
    sched = sched.child(
        action(&tr("ui.enable_auto"), true, move || {
            let mut p = json!({"auto_update": true});
            if let Ok(n) = on_ui.interval_draft.get().trim().parse::<u64>() {
                p["interval_minutes"] = json!(n);
            }
            send(&on_ui, "set_schedule", Some(&on_id), 0, p);
            on_ui.interval_draft.set(String::new());
        })
        .into_element(),
    );
    let off_ui = ui;
    let off_id = selected.to_owned();
    sched = sched.child(
        action(&tr("ui.disable_auto"), true, move || {
            send(
                &off_ui,
                "set_schedule",
                Some(&off_id),
                0,
                json!({"auto_update": false}),
            );
        })
        .into_element(),
    );
    block = block.child(sched);
    let rec_now = records
        .iter()
        .find(|r| sval(r, "id") == selected)
        .cloned()
        .unwrap_or(Value::Null);
    block = block.child(small(tr_args(
        "ui.schedule_state",
        &[
            (
                "auto",
                if bval(&rec_now, "auto_update") {
                    tr("ui.on")
                } else {
                    tr("ui.off")
                },
            ),
            ("interval", nval(&rec_now, "interval_minutes").to_string()),
        ],
    )));

    let mut rename_row = row(vec![
        field(ui.rename, "ui.rename_placeholder").into_element(),
    ]);
    let rn_ui = ui;
    let rn_id = selected.to_owned();
    rename_row = rename_row.child(
        action(&tr("ui.rename"), true, move || {
            let v = rn_ui.rename.get();
            if v.trim().is_empty() {
                rn_ui.notice.set(tr("ui.need_name"));
                return;
            }
            send(&rn_ui, "rename", Some(&rn_id), 0, json!({"name": v}));
            rn_ui.rename.set(String::new());
        })
        .into_element(),
    );
    block = block.child(rename_row);

    let hist = list(&rec_now, "history");
    if !hist.is_empty() {
        let mut h = view().flex_col().gap_1().w_full();
        h = h.child(small(tr("ui.history_title")));
        for entry in hist.iter().rev().take(12) {
            let h_digest = sval(entry, "digest");
            let h_rev = nval(entry, "revision");
            let h_ui = ui;
            let h_id = selected.to_owned();
            let mut hr = row(vec![
                small(format!(
                    "v{} · {} · {}",
                    h_rev,
                    moment(nval(entry, "saved_at"), nval(snap, "now")),
                    h_digest.chars().take(12).collect::<String>()
                ))
                .into_element(),
            ]);
            hr = hr.child(
                action(&tr("ui.rollback"), true, move || {
                    send(
                        &h_ui,
                        "rollback",
                        Some(&h_id),
                        0,
                        json!({"digest": h_digest}),
                    );
                })
                .into_element(),
            );
            h = h.child(hr);
        }
        block = block.child(h);
    }

    // Settings per record
    let mut settings = view().flex_col().gap_2().w_full();
    settings = settings.child(small(tr("ui.settings_title")));
    settings = settings.child(small(tr_args(
        "ui.settings_current",
        &[
            (
                "ua",
                if sval(detail, "custom_user_agent").is_empty() {
                    tr("ui.default")
                } else {
                    sval(detail, "custom_user_agent")
                },
            ),
            ("timeout", nval(detail, "timeout_secs").to_string()),
            (
                "proxy",
                if sval(detail, "proxy_mode").is_empty() {
                    tr("ui.default")
                } else {
                    sval(detail, "proxy_mode")
                },
            ),
        ],
    )));
    settings = settings.child(field(ui.ua_draft, "ui.ua_placeholder"));
    settings = settings.child(row(vec![
        field(ui.timeout_draft, "ui.timeout_placeholder").into_element(),
        field(ui.proxy_draft, "ui.proxy_placeholder").into_element(),
    ]));
    settings = settings.child(field(ui.auth_draft, "ui.auth_placeholder"));
    let mut set_row = row(vec![]);
    let set_ui = ui;
    let set_id = selected.to_owned();
    set_row = set_row.child(
        action(&tr("ui.save_settings"), true, move || {
            let mut p = serde_json::Map::new();
            let ua = set_ui.ua_draft.get();
            if !ua.is_empty() {
                p.insert("user_agent".into(), json!(ua));
            }
            let t = set_ui.timeout_draft.get();
            if !t.is_empty() {
                match t.trim().parse::<u64>() {
                    Ok(n) => {
                        p.insert("timeout_secs".into(), json!(n));
                    }
                    Err(_) => {
                        set_ui.notice.set(tr("ui.bad_timeout"));
                    }
                }
            }
            let pr = set_ui.proxy_draft.get();
            if !pr.is_empty() {
                p.insert("proxy".into(), json!(pr));
            }
            let a = set_ui.auth_draft.get();
            if !a.is_empty() {
                p.insert("auth_header".into(), json!(a));
            }
            if p.is_empty() {
                set_ui.notice.set(tr("ui.nothing_to_set"));
                return;
            }
            send(&set_ui, "set_settings", Some(&set_id), 0, Value::Object(p));
            set_ui.ua_draft.set(String::new());
            set_ui.timeout_draft.set(String::new());
            set_ui.proxy_draft.set(String::new());
            set_ui.auth_draft.set(String::new());
        })
        .into_element(),
    );
    let ca_ui = ui;
    let ca_id = selected.to_owned();
    set_row = set_row.child(
        action(&tr("ui.clear_auth"), true, move || {
            send(
                &ca_ui,
                "set_settings",
                Some(&ca_id),
                0,
                json!({"auth_header": ""}),
            );
        })
        .into_element(),
    );
    settings = settings.child(set_row);
    block = block.child(settings);

    section("ui.detail_title", block)
}

fn undo_count(ui: &Ui) -> usize {
    ui.undo_stack.get().len()
}

fn tab_text_now(tab: u32, buffer: String, preview: &Value) -> String {
    match tab {
        0 => buffer,
        1 => sval(preview, "enhanced_yaml"),
        2 => sval(preview, "final_yaml"),
        _ => sval(preview, "diff"),
    }
}
fn jump_to_line(ui: &Ui, text: &str, needle: &str) {
    if needle.is_empty() {
        return;
    }
    let arr: Vec<&str> = text.split('\n').collect();
    if let Some(i) = arr.iter().position(|l| l.contains(needle)) {
        ui.page.set((i / PAGE_LINES) as u32);
    } else {
        let last = needle.rsplit('.').next().unwrap_or(needle);
        if let Some(i) = arr.iter().position(|l| l.contains(last)) {
            ui.page.set((i / PAGE_LINES) as u32);
        } else {
            ui.notice.set(tr("ui.no_match"));
        }
    }
}

fn render_tasks(ui: Ui, snap: &Value, records: &[Value]) -> AnyElement {
    let tasks = list(snap, "tasks");
    let mut body = view().flex_col().gap_2().w_full();
    if tasks.is_empty() {
        body = body.child(small(tr("ui.no_tasks")));
    }
    for t in tasks {
        let tid = sval(t, "id");
        let rid = sval(t, "record_id");
        let name = records
            .iter()
            .find(|r| sval(r, "id") == rid)
            .map(|r| sval(r, "name"))
            .unwrap_or_else(|| rid.clone());
        let phase = sval(t, "phase");
        let mut tr_row = row(vec![
            text(format!("#{} {}", tid, name))
                .font_weight(FontWeight::SEMIBOLD)
                .into_element(),
            status_badge(phase_label(&phase), phase_color(&phase), true).into_element(),
            tag(sval(t, "kind"), muted()).into_element(),
            small(tr_args(
                "ui.task_attempts",
                &[
                    ("n", nval(t, "attempt").to_string()),
                    ("max", nval(t, "max_attempts").to_string()),
                ],
            ))
            .into_element(),
        ]);
        if let Some(batch) = t.get("batch").and_then(Value::as_str) {
            tr_row = tr_row.child(tag(batch.to_owned(), muted()).into_element());
        }
        if bval(t, "cancel_requested") {
            tr_row = tr_row.child(tag(tr("ui.cancel_requested"), warn_color()).into_element());
        }
        if let Some(e) = t
            .get("error")
            .and_then(Value::as_str)
            .filter(|x| !x.is_empty())
        {
            tr_row = tr_row.child(small(code_label(e)).into_element());
        }
        let retry_at = nval(t, "retry_at");
        if retry_at > 0 {
            tr_row = tr_row.child(
                small(tr_args(
                    "ui.retry_at",
                    &[("when", moment(retry_at, nval(snap, "now")))],
                ))
                .into_element(),
            );
        }
        let cancel_ui = ui;
        let cancel_tid = tid.clone();
        if !matches!(phase.as_str(), "done" | "failed" | "cancelled") {
            tr_row = tr_row.child(
                action(&tr("ui.cancel"), true, move || {
                    send(
                        &cancel_ui,
                        "cancel",
                        None,
                        0,
                        json!({"task_id": cancel_tid}),
                    );
                })
                .into_element(),
            );
        }
        body = body.child(tr_row);
    }
    for b in list(snap, "batches") {
        body = body.child(small(tr_args(
            "ui.batch_summary",
            &[
                ("id", sval(b, "id")),
                ("total", nval(b, "total").to_string()),
                ("running", nval(b, "running").to_string()),
                ("success", nval(b, "success").to_string()),
                ("failed", nval(b, "failed").to_string()),
                ("cancelled", nval(b, "cancelled").to_string()),
            ],
        )));
    }
    section("ui.tasks_title", body)
}

fn render_globals(ui: Ui, snap: &Value) -> AnyElement {
    let gs = snap.get("settings").unwrap_or(&Value::Null);
    let mut body = view().flex_col().gap_2().w_full();
    body = body.child(small(tr_args(
        "ui.override_state",
        &[
            (
                "has",
                if bval(gs, "has_override") {
                    tr("ui.on")
                } else {
                    tr("ui.off")
                },
            ),
            (
                "sha",
                sval(gs, "override_sha")
                    .chars()
                    .take(12)
                    .collect::<String>(),
            ),
        ],
    )));
    body = body.child(small(tr("ui.override_hint")));
    let ov = sval(gs, "override_yaml");
    if !ov.is_empty() {
        body = body.child(
            view()
                .p_3()
                .w_full()
                .rounded(px(8.))
                .border_1()
                .border_color(edge())
                .bg(surface_alt())
                .child(text(ov.clone()).text_size(px(11.))),
        );
    }
    if ov.contains("<redacted>") {
        let rv_ui = ui;
        body = body.child(
            action(&tr("ui.reveal_override"), true, move || {
                send(&rv_ui, "reveal", None, 0, json!({"field":"override_yaml"}));
            })
            .into_element(),
        );
        let hd_ui = ui;
        body = body.child(
            action(&tr("ui.hide_override"), true, move || {
                send(&hd_ui, "conceal", None, 0, json!({"field":"override_yaml"}));
            })
            .into_element(),
        );
    }
    let _ = ov;
    body = body.child(area(ui.override_draft, "ui.override_placeholder"));
    let mut ov_row = row(vec![]);
    let ov_ui = ui;
    ov_row = ov_row.child(
        action(&tr("ui.save_override"), true, move || {
            let v = ov_ui.override_draft.get();
            if v.trim().is_empty() {
                ov_ui.notice.set(tr("ui.override_needed"));
                return;
            }
            send(&ov_ui, "set_override", None, 0, json!({"override_yaml": v}));
            ov_ui.override_draft.set(String::new());
        })
        .into_element(),
    );
    let co_ui = ui;
    ov_row = ov_row.child(
        danger_action(&tr("ui.clear_override"), true, move || {
            send(&co_ui, "clear_override", None, 0, json!({}));
        })
        .into_element(),
    );
    body = body.child(ov_row);

    body = body.child(divider());
    body = body.child(small(tr_args(
        "ui.global_current",
        &[(
            "proxy",
            if sval(gs, "current_proxy").is_empty() {
                tr("ui.default")
            } else {
                sval(gs, "current_proxy")
            },
        )],
    )));
    body = body.child(row(vec![
        field(ui.max_conc_draft, "ui.max_conc_placeholder").into_element(),
        field(ui.max_attempts_draft, "ui.max_attempts_placeholder").into_element(),
    ]));
    let gm_ui = ui;
    body = body.child(
        action(&tr("ui.save_globals"), true, move || {
            let mut p = serde_json::Map::new();
            if let Ok(n) = gm_ui.max_conc_draft.get().trim().parse::<u64>() {
                p.insert("max_concurrency".into(), json!(n));
            }
            if let Ok(n) = gm_ui.max_attempts_draft.get().trim().parse::<u64>() {
                p.insert("max_attempts".into(), json!(n));
            }
            if p.is_empty() {
                gm_ui.notice.set(tr("ui.bad_number"));
                return;
            }
            send(&gm_ui, "set_global_settings", None, 0, Value::Object(p));
            gm_ui.max_conc_draft.set(String::new());
            gm_ui.max_attempts_draft.set(String::new());
        })
        .into_element(),
    );
    section("ui.global_title", body)
}

#[cfg(test)]
mod tests {
    use super::{editor_ack, import_ack};

    #[test]
    fn editor_ack_is_the_only_place_local_revision_state_moves() {
        let mut base = "old".to_string();
        let mut buffer = "new".to_string();
        let mut undo = vec!["older".to_string()];
        let mut redo = vec!["future".to_string()];

        assert!(!editor_ack(
            false,
            "update",
            "new",
            &mut base,
            &mut buffer,
            &mut undo,
            &mut redo
        ));
        assert_eq!((base.as_str(), buffer.as_str()), ("old", "new"));
        assert_eq!((undo.len(), redo.len()), (1, 1));

        assert!(editor_ack(
            true,
            "update",
            "new",
            &mut base,
            &mut buffer,
            &mut undo,
            &mut redo
        ));
        assert_eq!((base.as_str(), buffer.as_str()), ("new", "new"));
        assert_eq!(undo, vec!["older".to_string(), "old".to_string()]);
        assert!(redo.is_empty());

        assert!(editor_ack(
            true,
            "undo",
            "old",
            &mut base,
            &mut buffer,
            &mut undo,
            &mut redo
        ));
        assert_eq!((base.as_str(), buffer.as_str()), ("old", "old"));
        assert_eq!(undo, vec!["older".to_string()]);
        assert_eq!(redo, vec!["new".to_string()]);

        assert!(editor_ack(
            true,
            "redo",
            "new",
            &mut base,
            &mut buffer,
            &mut undo,
            &mut redo
        ));
        assert_eq!((base.as_str(), buffer.as_str()), ("new", "new"));
        assert_eq!(undo, vec!["older".to_string(), "old".to_string()]);
        assert!(redo.is_empty());
    }

    #[test]
    fn a_failed_editor_ack_keeps_the_users_unsaved_text_and_history() {
        let mut base = "acked".to_string();
        let mut buffer = "typed but rejected".to_string();
        let mut undo = vec!["previous".to_string()];
        let mut redo = vec!["reverted".to_string()];
        assert!(!editor_ack(
            false,
            "discard",
            "",
            &mut base,
            &mut buffer,
            &mut undo,
            &mut redo
        ));
        assert_eq!(base, "acked");
        assert_eq!(buffer, "typed but rejected");
        assert_eq!(undo, vec!["previous".to_string()]);
        assert_eq!(redo, vec!["reverted".to_string()]);
    }

    #[test]
    fn import_ack_retains_input_on_failure_and_never_clobbers_new_typing() {
        let mut text = "bad input".to_string();
        let mut name = "My sub".to_string();
        assert!(!import_ack(
            false,
            "url",
            "bad input",
            "My sub",
            &mut text,
            &mut name
        ));
        assert_eq!((text.as_str(), name.as_str()), ("bad input", "My sub"));

        assert!(import_ack(
            true,
            "url",
            " https://a.example/sub ",
            "My sub",
            &mut text,
            &mut name
        ));
        // Typing a different URL keeps that field; the untouched name still matches
        // the submitted request and is cleared so the next import starts clean.
        assert_eq!((text.as_str(), name.as_str()), ("bad input", ""));

        let mut url = " https://a.example/sub ".to_string();
        let mut name = "My sub".to_string();
        assert!(import_ack(
            true,
            "url",
            "https://a.example/sub",
            "My sub",
            &mut url,
            &mut name
        ));
        assert!(url.is_empty() && name.is_empty());

        let mut content = "new typing".to_string();
        let mut name = "old name".to_string();
        assert!(import_ack(
            true,
            "base64",
            "old sent",
            "old name",
            &mut content,
            &mut name
        ));
        assert_eq!(content, "new typing");
        assert!(name.is_empty());
    }
}
