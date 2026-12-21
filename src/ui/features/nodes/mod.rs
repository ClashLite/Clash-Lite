//! Nodes workbench panel: snapshot-driven, localized, and intent-only.
use crate::features::common::{self, FeatureCommand, RequestEnvelope};
use crate::service::Message;
use crate::session;
use crate::ui::components::*;
use nsh_core::prelude::*;
use serde_json::{Value, json};
use std::cell::Cell;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

static REQUEST_SEQ: AtomicU64 = AtomicU64::new(1);
fn next_request_id() -> String {
    format!("ui-nodes-{}", REQUEST_SEQ.fetch_add(1, Ordering::SeqCst))
}

#[derive(Clone, Debug, PartialEq, Default)]
struct UiDiag {
    code: String,
    path: String,
    severity: String,
    message: String,
}

#[derive(Clone, Debug, PartialEq, Default)]
struct UiReply {
    request_id: String,
    ok: bool,
    action: String,
    diagnostics: Vec<UiDiag>,
}

#[derive(Clone, Debug, PartialEq)]
struct PreviewInfo {
    preview_id: String,
    digest: String,
    base_revision: u64,
    intent: String,
    summary: String,
}

#[derive(Clone, Copy)]
struct Ui {
    creating: Signal<bool>,
    source: Signal<Option<(u64, String)>>,
    custom_name: Signal<String>,
    tab: Signal<usize>,
    snap: Signal<Value>,
    reply: Signal<Option<UiReply>>,
    preview: Signal<Option<PreviewInfo>>,
    last_request: Signal<(String, String)>,
    form_error: Signal<String>,
    query: Signal<String>,
    page: Signal<usize>,
    sort: Signal<String>,
    region: Signal<String>,
    hide_timeouts: Signal<bool>,
    selected: Signal<Vec<String>>,
    visible_limit: Signal<usize>,
    edit_id: Signal<String>,
    edit_patch: Signal<String>,
    group_open: Signal<bool>,
    group_original: Signal<String>,
    group_name: Signal<String>,
    group_kind: Signal<String>,
    group_sources: Signal<String>,
    group_excludes: Signal<String>,
    group_url: Signal<String>,
    group_interval: Signal<String>,
    group_tolerance: Signal<String>,
    group_strategy: Signal<String>,
    inspect_group: Signal<String>,
    member_query: Signal<String>,
    delay_timeout: Signal<String>,
    delay_scope: Signal<String>,
    delay_group: Signal<String>,
    bulk_filter: Signal<String>,
    bulk_filter_value: Signal<String>,
    bulk_op: Signal<String>,
    bulk_find: Signal<String>,
    bulk_value: Signal<String>,
    bulk_replacement: Signal<String>,
    node_replacement: Signal<String>,
    local_kind: Signal<String>,
    local_name: Signal<String>,
    local_server: Signal<String>,
    local_port: Signal<String>,
    local_extra: Signal<String>,
    rules_text: Signal<String>,
}

thread_local! {
    static POLL_ARMED: Cell<bool> = const { Cell::new(false) };
}
fn poll(u: Ui) {
    // One timer chain per UI thread; repeated renders only refresh subscriptions.
    if POLL_ARMED.with(|armed| armed.replace(true)) {
        return;
    }
    set_timeout(Duration::from_millis(300), move || {
        let fresh = crate::features::nodes::snapshot();
        let previous = u.snap.get_untracked();
        if active_id(&fresh) != active_id(&previous) {
            // Never carry a pending node patch or credentials into a different profile.
            u.tab.set(
                if u.creating.get_untracked() && u.source.get_untracked().is_none() {
                    4
                } else {
                    0
                },
            );
            u.creating.set(false);
            u.preview.set(None);
            u.reply.set(None);
            u.selected.set(Vec::new());
            u.group_open.set(false);
            u.edit_id.set(String::new());
            u.edit_patch.set(String::new());
            u.inspect_group.set(String::new());
            u.form_error.set(String::new());
            u.page.set(0);
            u.query.set(String::new());
            u.region.set(String::new());
            u.local_name.set(String::new());
            u.local_server.set(String::new());
            u.local_port.set("8388".into());
            u.local_extra.set("{}".into());
            u.rules_text.set("[]".into());
        }
        if fresh != previous {
            u.snap.set(fresh);
        }
        if let Some(r) = common::last_reply()
            && r.module == "nodes"
        {
            let (req, action) = u.last_request.get_untracked();
            if r.envelope.request_id == req && action != "load_native" {
                let next = UiReply {
                    request_id: req.clone(),
                    ok: r.ok,
                    action: action.clone(),
                    diagnostics: r
                        .diagnostics
                        .iter()
                        .map(|d| UiDiag {
                            code: d.code.clone(),
                            path: d.path.clone(),
                            severity: format!("{:?}", d.severity).to_lowercase(),
                            message: d.message.clone(),
                        })
                        .collect(),
                };
                if u.reply.get_untracked().as_ref() != Some(&next) {
                    u.reply.set(Some(next));
                    let prev = u.preview.get_untracked();
                    if action == "preview" {
                        if r.ok {
                            let data = &r.data;
                            if let (Some(id), Some(digest)) =
                                (data["preview_id"].as_str(), data["digest"].as_str())
                            {
                                let summary = data
                                    .get("summary")
                                    .map(|v| serde_json::to_string(v).unwrap_or_default())
                                    .unwrap_or_default();
                                u.preview.set(Some(PreviewInfo {
                                    preview_id: id.to_owned(),
                                    digest: digest.to_owned(),
                                    base_revision: data["base_revision"].as_u64().unwrap_or(0),
                                    intent: data["intent"].as_str().unwrap_or_default().to_owned(),
                                    summary,
                                }));
                            } else {
                                u.preview.set(None);
                            }
                        } else {
                            u.preview.set(None);
                        }
                    } else if action == "confirm" {
                        if r.ok {
                            if let Some(p) = prev {
                                match p.intent.as_str() {
                                    "group_save" => {
                                        u.group_open.set(false);
                                        u.form_error.set(String::new());
                                    }
                                    "local_add" => {
                                        u.local_name.set(String::new());
                                        u.local_server.set(String::new());
                                        u.local_port.set(String::new());
                                        u.local_extra.set("{}".into());
                                        u.form_error.set(String::new());
                                    }
                                    "local_edit" => {
                                        u.edit_id.set(String::new());
                                        u.edit_patch.set(String::new());
                                        u.form_error.set(String::new());
                                    }

                                    _ => {}
                                }
                            }
                            u.preview.set(None);
                        } else if r.diagnostics.iter().any(|d| {
                            matches!(
                                d.code.as_str(),
                                "preview_unknown"
                                    | "preview_stale"
                                    | "preview_expired"
                                    | "digest_mismatch"
                                    | "revision_conflict"
                            )
                        }) {
                            u.preview.set(None);
                        }
                    } else if (action == "cancel_preview" || action == "cancel") && r.ok {
                        u.preview.set(None);
                    } else if action == "group_delete" && r.ok {
                        u.inspect_group.set(String::new());
                    }
                }
            }
        }
        poll(u);
    });
}

struct UiState {
    owner: Owner,
    ui: Ui,
}

thread_local! {
    // Panel signals and poll timers must outlive a single tab mount/unmount.
    // create_root gives them a dedicated owner not disposed with the tab dynamic.
    static UI_STATE: UiState = {
        let (owner, ui) = nsh_core::element::create_root(|| Ui {
        creating: signal(false), source: signal(None), custom_name: signal(String::new()),
        tab: signal(0), snap: signal(crate::features::nodes::snapshot()), reply: signal(None), preview: signal(None),
        last_request: signal((String::new(), String::new())), form_error: signal(String::new()),
        query: signal(String::new()), page: signal(0), sort: signal("default".into()), region: signal(String::new()),
        hide_timeouts: signal(false), selected: signal(Vec::new()), visible_limit: signal(80),
        edit_id: signal(String::new()), edit_patch: signal(String::new()),
        group_open: signal(false), group_original: signal(String::new()), group_name: signal(String::new()),
        group_kind: signal("select".into()), group_sources: signal("[]".into()), group_excludes: signal("[]".into()),
        group_url: signal(String::new()), group_interval: signal(String::new()), group_tolerance: signal(String::new()), group_strategy: signal(String::new()),
        inspect_group: signal(String::new()), member_query: signal(String::new()),
        delay_timeout: signal("2000".into()), delay_scope: signal("all".into()), delay_group: signal(String::new()),
        bulk_filter: signal("all".into()), bulk_filter_value: signal(String::new()), bulk_op: signal("rename_literal".into()),
        bulk_find: signal(String::new()), bulk_value: signal(String::new()), bulk_replacement: signal(String::new()),
        node_replacement: signal(String::new()),
        local_kind: signal("ss".into()), local_name: signal(String::new()), local_server: signal(String::new()), local_port: signal("8388".into()), local_extra: signal("{}".into()),
        rules_text: signal("[]".into()),
        });
        UiState { owner, ui }
    };
}
fn ui() -> Ui {
    UI_STATE.with(|state| {
        state.owner.run(|| poll(state.ui));
        state.ui
    })
}
fn tr(key: &str) -> String {
    crate::features::nodes::i18n::text(key)
}

fn active_id(snap: &Value) -> Option<String> {
    snap.get("active_profile")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}
fn active_profile(snap: &Value) -> Option<&Value> {
    let id = active_id(snap)?;
    snap.get("profiles")?
        .as_array()?
        .iter()
        .find(|p| p["profile_id"].as_str() == Some(id.as_str()))
}
fn send(action: &str, payload: Value) {
    let snap = crate::features::nodes::snapshot();
    let revision = snap["global_revision"].as_u64().unwrap_or(0);
    let profile = active_id(&snap);
    let request_id = next_request_id();
    let env = RequestEnvelope::new(request_id.clone(), profile, revision);
    let cmd = FeatureCommand::new("nodes", action, env, payload);
    UI_STATE.with(|state| state.ui.last_request.set((request_id, action.to_owned())));
    session::send(Message::Feature(cmd));
}
fn preview_intent(intent: &str, mut payload: Value) {
    let snap = crate::features::nodes::snapshot();
    if let Some(id) = active_id(&snap)
        && let Some(obj) = payload.as_object_mut()
    {
        obj.insert("profile_id".into(), Value::String(id));
    }
    send("preview", json!({"intent": intent, "payload": payload}));
}
fn parse_value(u: Ui, raw: &str, label: &str) -> Option<Value> {
    match serde_json::from_str::<Value>(raw) {
        Ok(v) => Some(v),
        Err(e) => {
            u.form_error.set(format!("{label}: {e}"));
            None
        }
    }
}
fn clear_error(u: Ui) {
    if !u.form_error.get_untracked().is_empty() {
        u.form_error.set(String::new());
    }
}

fn labeled_input(label: String, sig: Signal<String>, secret: bool) -> AnyElement {
    let input: AnyElement = if secret {
        masked_field(sig, "").into_element()
    } else {
        field(sig, "").into_element()
    };
    view()
        .flex_col()
        .gap_1()
        .min_w(px(150.))
        .child(text(label).text_size(px(TEXT_CAPTION)).text_color(muted()))
        .child(input)
        .into_element()
}
fn badge_color(ok: bool) -> AdaptiveColor {
    if ok { mint() } else { danger_color() }
}

pub(in crate::ui) fn open(source: Option<(u64, String)>) {
    let u = ui();
    let snap = crate::features::nodes::snapshot();
    u.creating
        .set(source.is_some() || active_id(&snap).is_none());
    u.snap.set(snap);
    u.custom_name.set(String::new());
    u.source.set(source);
    clear_error(u);
}

fn creation(u: Ui, existing: bool) -> AnyElement {
    let labels = &crate::i18n::t().studio;
    let source = u.source.get();
    let id = source.as_ref().map(|(id, _)| *id);
    let (label, hint) = match source {
        Some((_, name)) => (
            labels.copy_custom,
            format!("{} · {}", name, labels.copy_hint),
        ),
        None => (labels.new_custom, labels.load_hint.to_string()),
    };
    let mut buttons = view().flex_row().flex_wrap().gap_2().child(primary_action(
        label,
        !session::status().library.busy,
        move || {
            let value = u.custom_name.get_untracked();
            let name = value.trim();
            if name.is_empty() || name.chars().count() > 64 || name.chars().any(char::is_control) {
                u.form_error.set(labels.invalid_custom_name.into());
                return;
            }
            clear_error(u);
            send("load_native", json!({"name":name,"id":id}));
        },
    ));
    if existing {
        buttons = buttons.child(action(&tr("group.cancel"), true, move || {
            clear_error(u);
            u.creating.set(false);
        }));
    }
    let mut form = view()
        .gap_3()
        .test_id("custom-create")
        .child(
            text(tr("ui.title"))
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(px(22.)),
        )
        .child(text(hint).text_color(muted()))
        .child(labeled_input(
            labels.custom_name.into(),
            u.custom_name,
            false,
        ));
    let error = u.form_error.get();
    if !error.is_empty() {
        form = form.child(text(error).text_color(danger_color()));
    }
    form.child(buttons).into_element()
}

fn header(u: Ui, snap: &Value) -> AnyElement {
    let mut box_ = view().flex_col().gap_2().w_full();
    let mut row = view()
        .flex_row()
        .items_center()
        .flex_wrap()
        .gap_2()
        .w_full();
    row = row.child(
        view()
            .flex_col()
            .gap_1()
            .child(
                text(tr("ui.title"))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(22.)),
            )
            .child(
                text(tr("ui.subtitle"))
                    .text_size(px(TEXT_CAPTION))
                    .text_color(muted()),
            ),
    );
    row = row.child(view().flex_1());
    let uid = u;
    row = row.child(action(&tr("ui.refresh"), true, move || {
        uid.snap.set(crate::features::nodes::snapshot());
        uid.reply.set(None);
    }));
    if let Some(profile) = active_profile(snap) {
        let count = active_profile(snap)
            .and_then(|p| p["node_count"].as_u64())
            .unwrap_or(0);
        row = row.child(tag(
            format!(
                "{}: {}",
                vstr(profile, "name"),
                tr("ui.count").replace("{count}", &count.to_string())
            ),
            accent(),
        ));
    }
    box_ = box_.child(row);
    let status = session::status();

    let labels = &crate::i18n::t().studio;
    let mut profiles = view()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap_2()
        .child(action(labels.new_custom, true, move || {
            u.source.set(None);
            u.custom_name.set(String::new());
            clear_error(u);
            u.creating.set(true);
        }))
        .child(primary_action(
            labels.publish,
            active_id(snap).is_some() && !status.library.busy,
            move || send("activate", json!({})),
        ));

    box_ = box_.child(text(labels.draft_hint).text_color(muted()));
    if let Some(list) = snap["profiles"].as_array() {
        for p in list {
            let id = p["profile_id"].as_str().unwrap_or_default().to_owned();
            let name = p["name"].as_str().unwrap_or(&id).to_owned();
            let is_active = p["active"].as_bool().unwrap_or(false);
            let pick = id.clone();
            profiles = profiles.child(segment_button(&name, is_active, true, move || {
                send("profile_select", json!({"profile_id": pick}));
            }));
        }
    }
    box_ = box_.child(profiles);
    box_.into_element()
}

fn feedback(u: Ui) -> AnyElement {
    let mut box_ = view().flex_col().gap_2().w_full();
    let msg = u.form_error.get();
    if !msg.is_empty() {
        let dismiss = u;
        box_ = box_.child(
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .p_2()
                .rounded(px(8.))
                .bg(control())
                .border_1()
                .border_color(danger_color())
                .child(text(msg).text_color(danger_color()).flex_1())
                .child(compact(&tr("group.cancel"), true, move || {
                    dismiss.form_error.set(String::new());
                }))
                .into_element(),
        );
    }
    if let Some(r) = u.reply.get() {
        let color = badge_color(r.ok);
        let action_label = tr(&format!("action.{}", r.action));
        let mut card_view = view()
            .flex_col()
            .gap_1()
            .p_2()
            .rounded(px(8.))
            .bg(surface_alt())
            .border_1()
            .border_color(edge())
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .flex_wrap()
                    .gap_2()
                    .child(status_badge(
                        if r.ok {
                            tr("ui.reply_ok")
                        } else {
                            tr("ui.reply_error")
                        },
                        color,
                        true,
                    ))
                    .child(text(action_label).font_weight(FontWeight::SEMIBOLD))
                    .child(
                        text(r.request_id)
                            .text_color(muted())
                            .text_size(px(TEXT_CAPTION)),
                    ),
            );
        for d in &r.diagnostics {
            let sev_color = match d.severity.as_str() {
                "info" => mint(),
                "warning" => warn_color(),
                _ => {
                    if r.ok {
                        muted()
                    } else {
                        danger_color()
                    }
                }
            };
            card_view = card_view.child(
                text(format!(
                    "{} · {} · {}: {}",
                    d.severity, d.code, d.path, d.message
                ))
                .text_size(px(TEXT_SMALL))
                .text_color(if d.severity == "info" && r.ok {
                    muted()
                } else {
                    sev_color
                }),
            );
        }
        box_ = box_.child(card_view);
    }
    if let Some(p) = u.preview.get() {
        let intent_label = tr(&format!("action.{}", p.intent));
        let mut pv = view()
            .flex_col()
            .gap_2()
            .p_3()
            .rounded(px(10.))
            .bg(surface())
            .border_1()
            .border_color(warn_color())
            .child(
                text(format!(
                    "{}: {} · {}",
                    tr("ui.preview_banner"),
                    intent_label,
                    p.preview_id
                ))
                .font_weight(FontWeight::SEMIBOLD),
            )
            .child(
                text(format!("{} {}", tr("ui.digest"), p.digest))
                    .text_size(px(TEXT_CAPTION))
                    .text_color(muted()),
            )
            .child(
                text(tr("ui.preview_summary"))
                    .text_size(px(TEXT_CAPTION))
                    .text_color(muted()),
            )
            .child(text(p.summary.clone()).text_size(px(TEXT_SMALL)));
        let pid_confirm = p.preview_id.clone();
        let digest_confirm = p.digest.clone();
        let confirm = primary_action(&tr("action.confirm"), true, move || {
            let mut payload = json!({"preview_id": pid_confirm, "digest": digest_confirm});
            if let Some(id) = active_id(&crate::features::nodes::snapshot()) {
                payload["profile_id"] = Value::String(id);
            }
            send("confirm", payload);
        });
        let pid_cancel = p.preview_id.clone();
        let cancel = action(&tr("group.cancel"), true, move || {
            send("cancel_preview", json!({"preview_id": pid_cancel}));
        });
        pv = pv.child(view().flex_row().gap_2().child(confirm).child(cancel));
        box_ = box_.child(pv);
    }
    box_.into_element()
}

fn tabs(u: Ui) -> AnyElement {
    let labels = [
        "ui.tab_nodes",
        "ui.tab_groups",
        "ui.tab_delay",
        "ui.tab_bulk",
        "ui.tab_local",
        "ui.tab_history",
    ];
    let mut bar = Vec::new();
    for (i, key) in labels.iter().enumerate() {
        bar.push(
            segment_button(&tr(key), u.tab.get() == i, true, move || {
                u.tab.set(i);
            })
            .into_element(),
        );
    }
    segmented_bar(bar).into_element()
}

fn node_editor(u: Ui) -> AnyElement {
    if u.edit_id.get().is_empty() {
        return view().into_element();
    }
    let id = u.edit_id.get();
    view()
        .flex_col()
        .gap_2()
        .p_3()
        .rounded(px(10.))
        .bg(surface())
        .border_1()
        .border_color(accent())
        .w_full()
        .child(
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .child(text(tr("ui.edit_node")).font_weight(FontWeight::SEMIBOLD))
                .child(tag(id.clone(), accent()))
                .child(view().flex_1())
                .child(compact(&tr("group.cancel"), true, move || {
                    u.edit_id.set(String::new());
                    u.edit_patch.set(String::new());
                    clear_error(u);
                })),
        )
        .child(
            text(tr("ui.edit_hint"))
                .text_size(px(TEXT_CAPTION))
                .text_color(muted()),
        )
        .child(field(u.edit_patch, ""))
        .child(
            view().flex_row().gap_2().child(
                primary_action(&tr("group.preview"), true, move || {
                    clear_error(u);
                    let raw_id = u.edit_id.get_untracked();
                    if raw_id.is_empty() {
                        return;
                    }
                    let patch = match parse_value(u, &u.edit_patch.get_untracked(), "patch") {
                        Some(v) if v.is_object() => v,
                        _ => {
                            if u.form_error.get_untracked().is_empty() {
                                u.form_error.set(tr("ui.object_required"));
                            }
                            return;
                        }
                    };
                    preview_intent("local_edit", json!({"node_id": raw_id, "patch": patch}));
                })
                .into_element(),
            ),
        )
        .into_element()
}

fn start_edit(u: Ui, node: &Value) {
    let mut seed = serde_json::Map::new();
    let name = node["name"].as_str().unwrap_or_default();
    let kind = node["kind"].as_str().unwrap_or_default();
    seed.insert("name".into(), Value::String(name.to_owned()));
    seed.insert("type".into(), Value::String(kind.to_owned()));
    if let Some(fields) = node["fields"].as_object() {
        for key in ["server", "port"] {
            if let Some(v) = fields.get(key)
                && !v.is_null()
            {
                seed.insert(key.into(), v.clone());
            }
        }
    }
    u.edit_id
        .set(node["node_id"].as_str().unwrap_or_default().to_owned());
    u.edit_patch.set(Value::Object(seed).to_string());
    clear_error(u);
}
fn filtered_nodes(u: Ui, nodes: &[Value]) -> Vec<&Value> {
    let q = u.query.get().trim().to_lowercase();
    let region = u.region.get();
    let hide = u.hide_timeouts.get();
    let mut out: Vec<&Value> = nodes
        .iter()
        .filter(|n| {
            let name = n["name"].as_str().unwrap_or_default().to_lowercase();
            let kind = n["kind"].as_str().unwrap_or_default().to_lowercase();
            let rgn = n["region"].as_str().unwrap_or_default().to_string();
            let provider = n["provider"].as_str().unwrap_or_default().to_lowercase();
            let server = n["fields"]
                .get("server")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_lowercase();
            let by_q = q.is_empty()
                || name.contains(&q)
                || kind.contains(&q)
                || rgn.to_lowercase().contains(&q)
                || provider.contains(&q)
                || server.contains(&q);
            let by_r = region.is_empty() || rgn == region;
            let delay_status = n["delay"]
                .get("status")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let by_hide = !hide || delay_status != "timeout";
            by_q && by_r && by_hide
        })
        .collect();
    match u.sort.get().as_str() {
        "name" => out.sort_by(|a, b| {
            a["name"]
                .as_str()
                .unwrap_or_default()
                .to_lowercase()
                .cmp(&b["name"].as_str().unwrap_or_default().to_lowercase())
        }),
        "delay" => out.sort_by_key(|n| {
            let d = &n["delay"];
            match d.get("status").and_then(Value::as_str) {
                Some("measured") => (
                    0u8,
                    d.get("delay_ms")
                        .and_then(Value::as_u64)
                        .unwrap_or(u64::MAX),
                ),
                Some("timeout") => (1, 0),
                Some("failed") => (2, 0),
                _ => (3, 0),
            }
        }),
        _ => {}
    }
    out
}

fn nodes_tab(u: Ui, snap: &Value, p: &Value) -> AnyElement {
    let nodes = p["nodes"].as_array().map(Vec::as_slice).unwrap_or(&[]);
    let list = filtered_nodes(u, nodes);
    let total = list.len();
    let limit = u.visible_limit.get();
    let selected = u.selected.get();
    let mut box_ = view().flex_col().gap_2().w_full();
    let mut controls = view()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap_2()
        .w_full();
    controls = controls.child(
        view()
            .flex_1()
            .min_w(px(180.))
            .child(search_field(u.query, u.page, "")),
    );
    controls = controls.child(action(
        &tr("ui.sort_default"),
        u.sort.get() == "default",
        move || {
            u.sort.set("default".into());
            u.page.set(0);
            u.visible_limit.set(80);
        },
    ));
    controls = controls.child(action(
        &tr("ui.sort_name"),
        u.sort.get() == "name",
        move || {
            u.sort.set("name".into());
            u.page.set(0);
            u.visible_limit.set(80);
        },
    ));
    controls = controls.child(action(
        &tr("ui.sort_delay"),
        u.sort.get() == "delay",
        move || {
            u.sort.set("delay".into());
            u.page.set(0);
            u.visible_limit.set(80);
        },
    ));
    controls = controls.child(action(
        &tr("ui.hide_timeouts"),
        !u.hide_timeouts.get(),
        move || {
            let n = !u.hide_timeouts.get_untracked();
            u.hide_timeouts.set(n);
            u.page.set(0);
            u.visible_limit.set(80);
        },
    ));
    box_ = box_.child(controls);
    let mut regions: Vec<String> = nodes
        .iter()
        .filter_map(|n| n["region"].as_str())
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect();
    regions.sort();
    regions.dedup();
    if !regions.is_empty() {
        let mut row = view().flex_row().flex_wrap().items_center().gap_1();
        row = row.child(segment_button(
            &tr("ui.all_regions"),
            u.region.get().is_empty(),
            true,
            move || {
                u.region.set(String::new());
                u.page.set(0);
                u.visible_limit.set(80);
            },
        ));
        for code in &regions {
            let c = code.clone();
            row = row.child(segment_button(
                code,
                u.region.get() == *code,
                true,
                move || {
                    u.region.set(c.clone());
                    u.page.set(0);
                    u.visible_limit.set(80);
                },
            ));
        }
        box_ = box_.child(row);
    }
    let nodes_owned: Vec<Value> = nodes.to_vec();
    box_ = box_.child(
        view()
            .flex_row()
            .flex_wrap()
            .gap_2()
            .items_center()
            .child(text(format!("{} / {}", total, nodes.len())).text_color(muted()))
            .child(text(
                tr("ui.selected_count").replace("{count}", &selected.len().to_string()),
            ))
            .child(compact(&tr("ui.select_visible"), total > 0, move || {
                let mut s = u.selected.get_untracked();
                for id in filtered_nodes(u, &nodes_owned)
                    .iter()
                    .filter_map(|n| n["node_id"].as_str())
                {
                    if !s.iter().any(|x| x == id) {
                        s.push(id.to_owned());
                    }
                }
                u.selected.set(s);
            }))
            .child(compact(
                &tr("ui.clear_selection"),
                !selected.is_empty(),
                move || {
                    u.selected.set(Vec::new());
                },
            ))
            .child(compact(
                &tr("delay.start"),
                !selected.is_empty(),
                move || {
                    let ids = u.selected.get_untracked();
                    send("delay_start", json!({"node_ids": ids}));
                },
            )),
    );
    box_ = box_.child(
        view()
            .flex_row()
            .flex_wrap()
            .gap_2()
            .items_center()
            .child(
                text(tr("ui.delete_replacement"))
                    .text_size(px(TEXT_CAPTION))
                    .text_color(muted()),
            )
            .child(
                view()
                    .min_w(px(160.))
                    .max_w(px(220.))
                    .child(field(u.node_replacement, "")),
            ),
    );
    if nodes.is_empty() {
        box_ = box_.child(text(tr("ui.empty_nodes")).text_color(muted()));
    }
    for (index, n) in list.iter().take(limit).enumerate() {
        let node_id = n["node_id"].as_str().unwrap_or_default().to_owned();
        let is_selected = selected.iter().any(|x| x == &node_id);
        let mut card_row = view()
            .flex_col()
            .gap_1()
            .p_3()
            .rounded(px(10.))
            .bg(surface())
            .border_1()
            .border_color(if is_selected { accent() } else { edge() })
            .w_full();
        let mut top = view()
            .flex_row()
            .items_center()
            .flex_wrap()
            .gap_2()
            .w_full();
        let sid = node_id.clone();
        top = top.child(segment_button(
            if is_selected { "✓" } else { "+" },
            is_selected,
            true,
            move || {
                let mut s = u.selected.get_untracked();
                if let Some(pos) = s.iter().position(|x| x == &sid) {
                    s.remove(pos);
                } else {
                    s.push(sid.clone());
                }
                u.selected.set(s);
            },
        ));
        top = top.child(
            text(n["name"].as_str().unwrap_or_default().to_string())
                .font_weight(FontWeight::SEMIBOLD),
        );
        // Badges: kind, origin, state, delay.
        top = top.child(tag(node_kind_label(n), tone(0xa5b4fc, 0x4f46e5)));
        if node_id.is_empty() {
            top = top.child(tag("-", muted()));
        }
        top = top.child(tag(
            if n["origin"].as_str() == Some("local") {
                tr("node.origin_local")
            } else {
                tr("node.origin_subscription")
            },
            upload_tint(),
        ));
        if let Some(region) = n["region"].as_str().filter(|s| !s.is_empty()) {
            top = top.child(tag(region.to_owned(), mint()));
        }
        if let Some(provider) = n["provider"].as_str() {
            top = top.child(tag(
                format!("{}: {}", tr("node.provider"), provider),
                muted(),
            ));
        }
        if n["disabled"].as_bool().unwrap_or(false) {
            top = top.child(status_badge(tr("node.disabled"), warn_color(), true));
        }
        if n["deleted"].as_bool().unwrap_or(false) {
            top = top.child(status_badge(tr("node.deleted"), danger_color(), true));
        }
        if !n["present"].as_bool().unwrap_or(true)
            || !n["active"].as_bool().unwrap_or(true)
                && !n["deleted"].as_bool().unwrap_or(false)
                && !n["disabled"].as_bool().unwrap_or(false)
        {
            top = top.child(status_badge(tr("node.missing"), warn_color(), true));
        }
        if n["local_override"].as_bool().unwrap_or(false) {
            top = top.child(tag(tr("ui.local_override"), tone(0xd8b4fe, 0x9333ea)));
        }
        top = top.child(delay_badge(n));
        top = top.child(view().flex_1());
        let edit_node = (*n).clone();
        let euid = u;
        top = top.child(compact(&tr("node.edit"), true, move || {
            start_edit(euid, &edit_node);
        }));
        card_row = card_row.child(top);
        // Transitions and delete. Keep direct commands explicit; destructive actions go through preview+confirm.
        let mut actions_row = view().flex_row().flex_wrap().items_center().gap_2();
        let deleted = n["deleted"].as_bool().unwrap_or(false);
        let disabled = n["disabled"].as_bool().unwrap_or(false);
        let nid = node_id.clone();
        if deleted {
            actions_row = actions_row.child(compact(&tr("node.restore"), true, move || {
                send(
                    "local_transition",
                    json!({"node_id": nid, "transition": "restore"}),
                );
            }));
        } else {
            let nid2 = node_id.clone();
            if disabled {
                actions_row = actions_row.child(compact(&tr("node.enable"), true, move || {
                    send(
                        "local_transition",
                        json!({"node_id": nid2, "transition": "enable"}),
                    );
                }));
            } else {
                actions_row = actions_row.child(compact(&tr("node.disable"), true, move || {
                    send(
                        "local_transition",
                        json!({"node_id": nid2, "transition": "disable"}),
                    );
                }));
            }
        }
        if n["origin"].as_str() == Some("subscription") {
            let nid3 = node_id.clone();
            actions_row = actions_row.child(compact(&tr("node.reset"), true, move || {
                send(
                    "local_transition",
                    json!({"node_id": nid3, "transition": "reset"}),
                );
            }));
        }
        let nid4 = node_id.clone();
        actions_row = actions_row.child(compact(&tr("node.delete"), !deleted, move || {
            let mut payload = json!({"node_id": nid4});
            let rep = u.node_replacement.get_untracked().trim().to_owned();
            if !rep.is_empty() {
                payload["replacement_node_id"] = Value::String(rep);
            }
            preview_intent("node_delete", payload);
        }));
        if let Some(fields) = n["fields"].as_object() {
            let mut meta = String::new();
            for (k, v) in fields {
                if let Some(s) = v.as_str() {
                    if !meta.is_empty() {
                        meta.push_str(" · ");
                    }
                    meta.push_str(&format!("{k}: {s}"));
                }
            }
            if !meta.is_empty() {
                card_row =
                    card_row.child(text(meta).text_size(px(TEXT_CAPTION)).text_color(muted()));
            }
        }
        if let Some(fp) = n["fingerprint"].as_str() {
            card_row = card_row.child(
                text(format!("{} {}", tr("node.fingerprint"), fp))
                    .text_size(px(TEXT_CAPTION))
                    .text_color(muted()),
            );
        }
        card_row = card_row.child(actions_row);
        box_ = box_.child(card_row);
        let _ = index;
    }
    if total > limit {
        box_ = box_.child(action(&tr("ui.load_more"), true, move || {
            let n = u.visible_limit.get_untracked();
            u.visible_limit.set((n + 80).min(5000));
        }));
    }
    let _ = snap;
    box_.into_element()
}

fn node_kind_label(n: &Value) -> String {
    let kind = n["kind"].as_str().unwrap_or_default();
    let key = n["kind_label_key"].as_str().unwrap_or_default();
    let label = if key.is_empty() {
        format!("local.kind_{kind}")
    } else {
        key.to_owned()
    };
    tr(&label)
}
fn delay_badge(n: &Value) -> AnyElement {
    match n.get("delay") {
        Some(d) if d.is_object() => match d["status"].as_str().unwrap_or_default() {
            "measured" => status_badge(
                format!("{} ms", d["delay_ms"].as_u64().unwrap_or(0)),
                mint(),
                false,
            )
            .into_element(),
            "timeout" => status_badge(tr("node.timeout"), danger_color(), false).into_element(),
            "failed" => status_badge(tr("node.failed"), danger_color(), false).into_element(),
            other => status_badge(other.to_owned(), muted(), false).into_element(),
        },
        _ => tag(tr("node.untested"), muted()).into_element(),
    }
}

fn vstr(v: &Value, key: &str) -> String {
    match v.get(key) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Null) | None => String::new(),
        Some(other) => other.to_string(),
    }
}
fn load_group_form(u: Ui, def: &Value) {
    u.group_original.set(vstr(def, "name"));
    u.group_name.set(vstr(def, "name"));
    u.group_kind.set(
        if def
            .get("type")
            .and_then(Value::as_str)
            .is_some_and(|s| !s.is_empty())
        {
            vstr(def, "type")
        } else {
            "select".into()
        },
    );
    u.group_sources.set(
        serde_json::to_string_pretty(def.get("sources").unwrap_or(&json!([])))
            .unwrap_or_else(|_| "[]".into()),
    );
    u.group_excludes.set(
        serde_json::to_string_pretty(def.get("excludes").unwrap_or(&json!([])))
            .unwrap_or_else(|_| "[]".into()),
    );
    for (sig, key) in [
        (&u.group_url, "url"),
        (&u.group_interval, "interval"),
        (&u.group_tolerance, "tolerance"),
        (&u.group_strategy, "strategy"),
    ] {
        sig.set(match def.get(key) {
            Some(Value::String(s)) => s.clone(),
            Some(Value::Number(n)) => n.to_string(),
            _ => String::new(),
        });
    }
    u.group_open.set(true);
    clear_error(u);
}
fn open_new_group(u: Ui) {
    u.group_original.set(String::new());
    u.group_name.set(String::new());
    u.group_kind.set("select".into());
    u.group_sources.set("[]".into());
    u.group_excludes.set("[]".into());
    for sig in [
        u.group_url,
        u.group_interval,
        u.group_tolerance,
        u.group_strategy,
    ] {
        sig.set(String::new());
    }
    u.group_open.set(true);
    clear_error(u);
}
fn save_group_form(u: Ui) {
    clear_error(u);
    let name = u.group_name.get_untracked().trim().to_owned();
    if name.is_empty() {
        u.form_error.set(tr("err.group_name_empty"));
        return;
    }
    let Some(sources) = parse_value(u, &u.group_sources.get_untracked(), "sources") else {
        return;
    };
    let Some(excludes) = parse_value(u, &u.group_excludes.get_untracked(), "excludes") else {
        return;
    };
    if !sources.is_array() || !excludes.is_array() {
        u.form_error.set(tr("ui.array_required"));
        return;
    }
    let kind = u.group_kind.get_untracked();
    let mut group = json!({"name": name, "type": kind, "sources": sources, "excludes": excludes});
    let url = u.group_url.get_untracked().trim().to_owned();
    if !url.is_empty() {
        group["url"] = Value::String(url);
    }
    for (key, raw) in [
        ("interval", u.group_interval.get_untracked()),
        ("tolerance", u.group_tolerance.get_untracked()),
    ] {
        let raw = raw.trim().to_owned();
        if raw.is_empty() {
            continue;
        }
        match raw.parse::<u64>() {
            Ok(n) => group[key] = json!(n),
            Err(_) => {
                u.form_error
                    .set(format!("{}: {}", key, tr("ui.number_invalid")));
                return;
            }
        }
    }
    let strategy = u.group_strategy.get_untracked().trim().to_owned();
    if !strategy.is_empty() {
        group["strategy"] = Value::String(strategy);
    }
    let original = u.group_original.get_untracked();
    let mut payload = json!({"group": group});
    if !original.trim().is_empty() {
        payload["old_name"] = Value::String(original);
    }
    preview_intent("group_save", payload);
}
fn groups_tab(u: Ui, _snap: &Value, p: &Value) -> AnyElement {
    let groups = p["groups"].as_array().cloned().unwrap_or_default();
    let selections = p.get("selections").cloned().unwrap_or(json!({}));
    let mut box_ = view().flex_col().gap_3().w_full();
    let mut head = view()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap_2()
        .w_full();
    head = head.child(
        text(format!("{}: {}", tr("group.title"), groups.len()))
            .font_weight(FontWeight::SEMIBOLD)
            .text_size(px(TEXT_TITLE)),
    );
    head = head.child(view().flex_1());
    head = head.child(primary_action(&tr("group.new"), true, move || {
        open_new_group(u);
    }));
    box_ = box_.child(head);
    if u.group_open.get() {
        let mut kind_bar = view().flex_row().flex_wrap().gap_1().items_center();
        for kind in ["select", "url-test", "fallback", "load-balance"] {
            let k = kind.to_owned();
            kind_bar = kind_bar.child(segment_button(
                &tr(&format!("group.kind_{}", kind.replace('-', "_"))),
                u.group_kind.get() == kind,
                true,
                move || {
                    u.group_kind.set(k.clone());
                    if k == "select" {
                        u.group_url.set(String::new());
                        u.group_interval.set(String::new());
                        u.group_tolerance.set(String::new());
                        u.group_strategy.set(String::new());
                    }
                    if k == "url-test" || k == "fallback" {
                        u.group_strategy.set(String::new());
                    }
                    if k != "url-test" {
                        u.group_tolerance.set(String::new());
                    }
                    if k != "load-balance" {
                        u.group_strategy.set(String::new());
                    }
                },
            ));
        }
        let original = u.group_original.get();
        let mut form = view()
            .flex_col()
            .gap_2()
            .p_3()
            .rounded(px(10.))
            .bg(surface())
            .border_1()
            .border_color(accent())
            .w_full();
        let mut form_head = view().flex_row().items_center().gap_2();
        form_head = form_head
            .child(
                text(if original.is_empty() {
                    tr("group.new")
                } else {
                    format!("{}: {}", tr("group.edit"), original)
                })
                .font_weight(FontWeight::SEMIBOLD),
            )
            .child(view().flex_1());
        form_head = form_head.child(compact(&tr("group.cancel"), true, move || {
            u.group_open.set(false);
            clear_error(u);
        }));
        form = form
            .child(form_head)
            .child(labeled_input(tr("group.name_label"), u.group_name, false))
            .child(
                view()
                    .flex_col()
                    .gap_1()
                    .child(
                        text(tr("group.type_label"))
                            .text_size(px(TEXT_CAPTION))
                            .text_color(muted()),
                    )
                    .child(kind_bar),
            )
            .child(
                view()
                    .flex_col()
                    .gap_1()
                    .child(
                        text(tr("group.sources_json"))
                            .text_size(px(TEXT_CAPTION))
                            .text_color(muted()),
                    )
                    .child(field(u.group_sources, "")),
            )
            .child(
                view()
                    .flex_col()
                    .gap_1()
                    .child(
                        text(tr("group.excludes_json"))
                            .text_size(px(TEXT_CAPTION))
                            .text_color(muted()),
                    )
                    .child(field(u.group_excludes, "")),
            )
            .child(
                view()
                    .flex_row()
                    .flex_wrap()
                    .gap_2()
                    .child(labeled_input(tr("group.field_url"), u.group_url, false))
                    .child(labeled_input(
                        tr("group.field_interval"),
                        u.group_interval,
                        false,
                    ))
                    .child(labeled_input(
                        tr("group.field_tolerance"),
                        u.group_tolerance,
                        false,
                    ))
                    .child(labeled_input(
                        tr("group.field_strategy"),
                        u.group_strategy,
                        false,
                    )),
            )
            .child(view().flex_row().gap_2().child(primary_action(
                &tr("group.preview"),
                true,
                move || {
                    save_group_form(u);
                },
            )));
        box_ = box_.child(form);
    }
    if groups.is_empty() {
        box_ = box_.child(text(tr("group.empty")).text_color(muted()));
    }
    for g in &groups {
        let name = vstr(g, "name");
        let kind = vstr(g, "kind");
        let def = g.get("def").cloned().unwrap_or(json!({}));
        let members = g["members"].as_array().cloned().unwrap_or_default();
        let excluded = g["excluded"].as_array().cloned().unwrap_or_default();
        let invalid = g["invalid"].as_array().cloned().unwrap_or_default();
        let cycle = g["cycle"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join(" → ")
            })
            .unwrap_or_default();
        let selection = selections.get(&name).filter(|v| v.is_object());
        let expanded = u.inspect_group.get() == name;
        let mut card_ = view()
            .flex_col()
            .gap_2()
            .p_3()
            .rounded(px(10.))
            .bg(surface())
            .border_1()
            .border_color(if expanded { accent() } else { edge() })
            .w_full();
        let mut top = view().flex_row().flex_wrap().items_center().gap_2();
        top = top.child(text(name.clone()).font_weight(FontWeight::SEMIBOLD));
        top = top.child(tag(
            tr(&format!("group.kind_{}", kind.replace('-', "_"))),
            tone(0xa5b4fc, 0x4f46e5),
        ));
        top = top.child(tag(
            format!("{}: {}", tr("group.members"), members.len()),
            mint(),
        ));
        if !excluded.is_empty() {
            top = top.child(tag(
                format!("{}: {}", tr("group.excluded"), excluded.len()),
                warn_color(),
            ));
        }
        if let Some(sel) = selection {
            top = top.child(status_badge(
                format!("{}: {}", tr("group.selected"), vstr(sel, "member_name")),
                upload_tint(),
                true,
            ));
        }
        if !invalid.is_empty() {
            top = top.child(status_badge(tr("group.invalid"), danger_color(), true));
        }
        if !cycle.is_empty() {
            top = top.child(status_badge(
                tr("group.cycle_present"),
                danger_color(),
                true,
            ));
        }
        top = top.child(view().flex_1());
        let dclone = def.clone();
        top = top.child(compact(&tr("group.edit"), true, move || {
            load_group_form(u, &dclone);
        }));
        let n1 = name.clone();
        top = top.child(compact(&tr("group.inspect"), true, move || {
            if u.inspect_group.get_untracked() == n1 {
                u.inspect_group.set(String::new());
            } else {
                u.member_query.set(String::new());
                u.inspect_group.set(n1.clone());
            }
        }));
        let n2 = name.clone();
        top = top.child(action(&tr("group.delete"), true, move || {
            clear_error(u);
            preview_intent("group_delete", json!({"name": n2}));
        }));
        card_ = card_.child(top);
        if !cycle.is_empty() {
            card_ = card_.child(
                text(format!("{}: {}", tr("group.cycle_path"), cycle))
                    .text_color(danger_color())
                    .text_size(px(TEXT_SMALL)),
            );
        }
        for d in &invalid {
            card_ = card_.child(
                text(format!(
                    "{} · {}: {}",
                    vstr(d, "code"),
                    vstr(d, "path"),
                    vstr(d, "message")
                ))
                .text_color(danger_color())
                .text_size(px(TEXT_SMALL)),
            );
        }
        if let Some(reason) = g["empty_reason"].as_str().filter(|s| !s.is_empty()) {
            card_ = card_.child(
                text(format!("{}: {}", tr("group.empty_reason"), reason))
                    .text_color(warn_color())
                    .text_size(px(TEXT_SMALL)),
            );
        }
        if let Some(sel) = selection {
            let gname = name.clone();
            let state = vstr(sel, "state");
            let mut selrow = view().flex_row().flex_wrap().items_center().gap_2();
            selrow = selrow
                .child(
                    text(format!(
                        "{} {} ({})",
                        tr("group.selected"),
                        vstr(sel, "member_name"),
                        state
                    ))
                    .text_size(px(TEXT_CAPTION)),
                )
                .child(compact(&tr("group.clear_selection"), true, move || {
                    send("selection_save", json!({"group": gname, "clear": true}));
                }));
            card_ = card_.child(selrow);
        }
        if expanded {
            let mut mem_box = view().flex_col().gap_2().w_full();
            mem_box = mem_box.child(field(u.member_query, ""));
            let mq = u.member_query.get().trim().to_lowercase();
            let filtered_members: Vec<&Value> = members
                .iter()
                .filter(|m| {
                    mq.is_empty()
                        || vstr(m, "name").to_lowercase().contains(&mq)
                        || vstr(m, "member_id").to_lowercase().contains(&mq)
                        || vstr(m, "kind").to_lowercase().contains(&mq)
                        || vstr(m, "region").to_lowercase().contains(&mq)
                        || vstr(m, "provider").to_lowercase().contains(&mq)
                })
                .collect();
            mem_box = mem_box.child(
                text(format!(
                    "{} {} / {}",
                    tr("group.member_list"),
                    filtered_members.len(),
                    members.len()
                ))
                .text_size(px(TEXT_CAPTION))
                .text_color(muted()),
            );
            let selected_member = selection
                .and_then(|s| s["member_id"].as_str())
                .unwrap_or_default()
                .to_owned();
            for m in filtered_members.iter().take(120) {
                let mid = vstr(m, "member_id");
                let gname = name.clone();
                let pid = mid.clone();
                let active = selected_member == mid;
                let label = format!(
                    "{} · {} · {} · {}",
                    vstr(m, "name"),
                    vstr(m, "kind"),
                    vstr(m, "region"),
                    vstr(m, "provider")
                );
                mem_box = mem_box.child(segment_button(&label, active, true, move || {
                    clear_error(u);
                    send("selection_save", json!({"group": gname, "member_id": pid}));
                }));
            }
            if filtered_members.len() > 120 {
                mem_box = mem_box.child(
                    text(format!(
                        "{} (120/{})",
                        tr("ui.truncated"),
                        filtered_members.len()
                    ))
                    .text_size(px(TEXT_CAPTION))
                    .text_color(muted()),
                );
            }
            if !excluded.is_empty() {
                let mut ex = view().flex_row().flex_wrap().gap_1();
                for e in excluded.iter().take(50) {
                    ex = ex.child(tag(
                        format!(
                            "{}: {} ({})",
                            vstr(e, "name"),
                            vstr(e, "reason"),
                            vstr(e, "source_kind")
                        ),
                        warn_color(),
                    ));
                }
                mem_box = mem_box.child(ex);
            }
            card_ = card_.child(mem_box);
        }
        box_ = box_.child(card_);
    }
    box_.into_element()
}

fn delay_tab(u: Ui, _snap: &Value, p: &Value) -> AnyElement {
    let mut box_ = view().flex_col().gap_3().w_full();
    box_ = box_.child(
        text(tr("delay.title"))
            .font_weight(FontWeight::SEMIBOLD)
            .text_size(px(TEXT_TITLE)),
    );
    let mut form = view()
        .flex_col()
        .gap_2()
        .p_3()
        .rounded(px(10.))
        .bg(surface())
        .border_1()
        .border_color(edge())
        .w_full();
    form = form
        .child(view().flex_row().flex_wrap().items_center().gap_2())
        .child(labeled_input(
            tr("delay.timeout_ms"),
            u.delay_timeout,
            false,
        ));
    let mut scopes = view().flex_row().flex_wrap().gap_1().items_center();
    for (key, label) in [
        ("all", "delay.scope_all"),
        ("selected", "delay.scope_selected"),
        ("group", "delay.scope_group"),
    ] {
        let k = key.to_owned();
        scopes = scopes.child(segment_button(
            &tr(label),
            u.delay_scope.get() == key,
            true,
            move || {
                u.delay_scope.set(k.clone());
                clear_error(u);
            },
        ));
    }
    form = form.child(scopes);
    if u.delay_scope.get() == "group" {
        let mut gs = view().flex_row().flex_wrap().gap_1().items_center();
        if let Some(arr) = p["groups"].as_array() {
            for g in arr {
                let gname = vstr(g, "name");
                let gsel = gname.clone();
                gs = gs.child(segment_button(
                    &gname,
                    u.delay_group.get() == gname,
                    true,
                    move || {
                        u.delay_group.set(gsel.clone());
                    },
                ));
            }
        }
        form = form.child(gs);
    }
    form = form.child(
        view()
            .flex_row()
            .items_center()
            .gap_2()
            .child(primary_action(&tr("delay.start"), true, move || {
                clear_error(u);
                let timeout = match u.delay_timeout.get_untracked().trim().parse::<u64>() {
                    Ok(v) => v,
                    Err(_) => {
                        u.form_error
                            .set(format!("timeout_ms: {}", tr("ui.number_invalid")));
                        return;
                    }
                };
                let mut payload = json!({"timeout_ms": timeout});
                match u.delay_scope.get_untracked().as_str() {
                    "selected" => {
                        let ids = u.selected.get_untracked();
                        if ids.is_empty() {
                            u.form_error.set(tr("ui.no_selection"));
                            return;
                        }
                        payload["node_ids"] = json!(ids);
                    }
                    "group" => {
                        let g = u.delay_group.get_untracked();
                        if g.trim().is_empty() {
                            u.form_error.set(tr("ui.group_required"));
                            return;
                        }
                        payload["group"] = Value::String(g);
                    }
                    _ => {}
                }
                send("delay_start", payload);
            })),
    );
    box_ = box_.child(form);
    // Batches
    let batches = p["delay_batches"].as_array().cloned().unwrap_or_default();
    if batches.is_empty() {
        box_ = box_.child(text(tr("delay.no_batches")).text_color(muted()));
    }
    for b in batches.iter().rev() {
        let bid = vstr(b, "batch_id");
        let status = vstr(b, "status");
        let valid = b["valid"].as_bool().unwrap_or(false);
        let mut row = view()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap_2()
            .p_2()
            .rounded(px(8.))
            .bg(surface_alt())
            .w_full();
        row = row.child(
            text(format!(
                "{} · {} {}/{}",
                bid,
                status,
                b["done"].as_u64().unwrap_or(0),
                b["total"].as_u64().unwrap_or(0)
            ))
            .font_weight(FontWeight::SEMIBOLD),
        );
        if let Some(g) = b["group"].as_str().filter(|s| !s.is_empty()) {
            row = row.child(tag(
                format!("{}: {}", tr("delay.scope_group"), g),
                tone(0xa5b4fc, 0x4f46e5),
            ));
        }
        if !valid {
            row = row.child(status_badge(tr("delay.stale"), warn_color(), true));
        }
        row = row.child(view().flex_1());
        if status == "running" && valid {
            let b2 = bid.clone();
            row = row.child(compact(&tr("delay.cancel"), true, move || {
                send("delay_cancel", json!({"batch_id": b2}));
            }));
        }
        box_ = box_.child(row);
    }
    // Results
    let nodes = p["nodes"].as_array().cloned().unwrap_or_default();
    let measured: Vec<&Value> = nodes.iter().filter(|n| n["delay"].is_object()).collect();
    let mut rhead = view().flex_row().flex_wrap().items_center().gap_2();
    rhead = rhead.child(
        text(format!("{} ({})", tr("delay.results"), measured.len()))
            .font_weight(FontWeight::SEMIBOLD)
            .text_size(px(TEXT_TITLE)),
    );
    rhead = rhead.child(compact(&tr("delay.start_selected"), true, move || {
        let ids = u.selected.get_untracked();
        if ids.is_empty() {
            u.form_error.set(tr("ui.no_selection"));
            return;
        }
        send("delay_start", json!({"node_ids": ids}));
    }));
    box_ = box_.child(rhead);
    for n in measured.iter().take(120) {
        let d = &n["delay"];
        let status = vstr(d, "status");
        let value = if status == "measured" {
            format!("{} ms", d["delay_ms"].as_u64().unwrap_or(0))
        } else {
            tr(&format!(
                "node.{}",
                if status == "timeout" {
                    "timeout"
                } else {
                    "failed"
                }
            ))
        };
        let color = if status == "measured" {
            mint()
        } else {
            danger_color()
        };
        box_ = box_.child(
            view()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(text(vstr(n, "name")).font_weight(FontWeight::SEMIBOLD))
                .child(status_badge(value, color, false))
                .child(
                    text(format!(
                        "{} · {} · {}",
                        vstr(d, "batch_id"),
                        tr("delay.measured_at"),
                        d["measured_at"].as_u64().unwrap_or(0)
                    ))
                    .text_size(px(TEXT_CAPTION))
                    .text_color(muted()),
                ),
        );
    }
    if measured.len() > 120 {
        box_ = box_.child(
            text(format!("{} (120/{})", tr("ui.truncated"), measured.len()))
                .text_size(px(TEXT_CAPTION))
                .text_color(muted()),
        );
    }
    box_.into_element()
}

fn bulk_tab(u: Ui, _snap: &Value, _p: &Value) -> AnyElement {
    let mut box_ = view().flex_col().gap_3().w_full();
    box_ = box_.child(
        text(tr("bulk.title"))
            .font_weight(FontWeight::SEMIBOLD)
            .text_size(px(TEXT_TITLE)),
    );
    let mut form = view()
        .flex_col()
        .gap_2()
        .p_3()
        .rounded(px(10.))
        .bg(surface())
        .border_1()
        .border_color(edge())
        .w_full();
    form = form.child(
        text(tr("bulk.hint"))
            .text_size(px(TEXT_CAPTION))
            .text_color(muted()),
    );
    let mut fbar = view().flex_row().flex_wrap().items_center().gap_1();
    for (key, label) in [
        ("all", "bulk.filter_all"),
        ("region", "bulk.filter_region"),
        ("keyword", "bulk.filter_keyword"),
        ("regex", "bulk.filter_regex"),
        ("provider", "bulk.filter_provider"),
    ] {
        let k = key.to_owned();
        fbar = fbar.child(segment_button(
            &tr(label),
            u.bulk_filter.get() == key,
            true,
            move || {
                u.bulk_filter.set(k.clone());
                clear_error(u);
            },
        ));
    }
    form = form.child(
        view()
            .flex_col()
            .gap_1()
            .child(
                text(tr("bulk.filter"))
                    .text_size(px(TEXT_CAPTION))
                    .text_color(muted()),
            )
            .child(fbar),
    );
    if u.bulk_filter.get() != "all" {
        form = form.child(labeled_input(
            tr("bulk.filter_value"),
            u.bulk_filter_value,
            false,
        ));
    }
    let mut obar = view().flex_row().flex_wrap().items_center().gap_1();
    for (key, label) in [
        ("rename_literal", "bulk.op_rename_literal"),
        ("prefix", "bulk.op_prefix"),
        ("suffix", "bulk.op_suffix"),
        ("disable", "bulk.op_disable"),
        ("enable", "bulk.op_enable"),
        ("delete", "bulk.op_delete"),
        ("restore", "bulk.op_restore"),
    ] {
        let k = key.to_owned();
        obar = obar.child(segment_button(
            &tr(label),
            u.bulk_op.get() == key,
            true,
            move || {
                u.bulk_op.set(k.clone());
                if matches!(k.as_str(), "delete" | "restore" | "disable" | "enable") {
                    u.bulk_value.set(String::new());
                }
                clear_error(u);
            },
        ));
    }
    form = form.child(
        view()
            .flex_col()
            .gap_1()
            .child(
                text(tr("bulk.op"))
                    .text_size(px(TEXT_CAPTION))
                    .text_color(muted()),
            )
            .child(obar),
    );
    match u.bulk_op.get().as_str() {
        "rename_literal" => {
            form = form.child(
                view()
                    .flex_row()
                    .flex_wrap()
                    .gap_2()
                    .items_end()
                    .child(labeled_input(tr("bulk.find"), u.bulk_find, false))
                    .child(labeled_input(tr("bulk.replace"), u.bulk_value, false)),
            );
        }
        "prefix" | "suffix" => {
            form = form.child(labeled_input(tr("bulk.affix"), u.bulk_value, false));
        }
        "delete" => {
            form = form.child(labeled_input(
                tr("bulk.replacement"),
                u.bulk_replacement,
                false,
            ));
        }
        _ => {}
    }
    form = form.child(
        view()
            .flex_row()
            .items_center()
            .gap_2()
            .child(primary_action(&tr("bulk.preview"), true, move || {
                clear_error(u);
                let fkind = u.bulk_filter.get_untracked();
                let fvalue = u.bulk_filter_value.get_untracked().trim().to_owned();
                if fkind != "all" && fvalue.is_empty() {
                    u.form_error.set(tr("ui.filter_value_required"));
                    return;
                }
                let mut filter = json!({"kind": fkind});
                if fkind != "all" {
                    filter["value"] = Value::String(fvalue);
                }
                let op_kind = u.bulk_op.get_untracked();
                let mut op = json!({"kind": op_kind});
                match op_kind.as_str() {
                    "rename_literal" => {
                        op["find"] = Value::String(u.bulk_find.get_untracked());
                        op["replace"] = Value::String(u.bulk_value.get_untracked());
                    }
                    "prefix" | "suffix" => {
                        op["value"] = Value::String(u.bulk_value.get_untracked());
                    }
                    _ => {}
                }
                let mut payload = json!({"filter": filter, "op": op});
                if op_kind == "delete" {
                    let rep = u.bulk_replacement.get_untracked().trim().to_owned();
                    if !rep.is_empty() {
                        payload["replacement_node_id"] = Value::String(rep);
                    }
                }
                preview_intent("bulk_apply", payload);
            })),
    );
    box_ = box_.child(form);
    box_.into_element()
}

fn local_tab(u: Ui, snap: &Value, p: &Value) -> AnyElement {
    let mut box_ = view().flex_col().gap_3().w_full();
    let local = &p["local"];
    box_ = box_.child(
        view()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(
                text(tr("local.title"))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(TEXT_TITLE)),
            )
            .child(tag(
                format!(
                    "{}: {}",
                    tr("local.added"),
                    local["added"].as_u64().unwrap_or(0)
                ),
                mint(),
            ))
            .child(tag(
                format!(
                    "{}: {}",
                    tr("local.edits"),
                    local["edits"].as_u64().unwrap_or(0)
                ),
                accent(),
            ))
            .child(tag(
                format!(
                    "{}: {}",
                    tr("local.disabled"),
                    local["disabled"].as_u64().unwrap_or(0)
                ),
                warn_color(),
            ))
            .child(tag(
                format!(
                    "{}: {}",
                    tr("local.deleted"),
                    local["deleted"].as_u64().unwrap_or(0)
                ),
                danger_color(),
            )),
    );
    // Add local node.
    let mut form = view()
        .flex_col()
        .gap_2()
        .p_3()
        .rounded(px(10.))
        .bg(surface())
        .border_1()
        .border_color(edge())
        .w_full();
    form = form.child(text(tr("local.add_title")).font_weight(FontWeight::SEMIBOLD));
    let mut kinds = view().flex_row().flex_wrap().gap_1();
    if let Some(specs) = snap["node_kinds"].as_array() {
        let current = u.local_kind.get();
        for spec in specs {
            let kind = vstr(spec, "kind");
            let k = kind.clone();
            let label_key = vstr(spec, "label_key");
            let label = if label_key.is_empty() {
                kind.clone()
            } else {
                tr(&label_key)
            };
            kinds = kinds.child(segment_button(&label, current == kind, true, move || {
                u.local_kind.set(k.clone());
                clear_error(u);
            }));
        }
    }
    form = form.child(
        view()
            .flex_col()
            .gap_1()
            .child(
                text(tr("local.kind"))
                    .text_size(px(TEXT_CAPTION))
                    .text_color(muted()),
            )
            .child(kinds),
    );
    form = form.child(
        view()
            .flex_row()
            .flex_wrap()
            .gap_2()
            .child(labeled_input(tr("local.name"), u.local_name, false))
            .child(labeled_input(tr("local.server"), u.local_server, false))
            .child(labeled_input(tr("local.port"), u.local_port, false)),
    );
    form = form.child(
        view()
            .flex_col()
            .gap_1()
            .child(
                text(tr("local.extra"))
                    .text_size(px(TEXT_CAPTION))
                    .text_color(muted()),
            )
            .child(field(u.local_extra, "")),
    );
    form = form.child(
        text(tr("local.extra_hint"))
            .text_size(px(TEXT_CAPTION))
            .text_color(muted()),
    );
    form = form.child(primary_action(&tr("local.preview_add"), true, move || {
        clear_error(u);
        let name = u.local_name.get_untracked().trim().to_owned();
        if name.is_empty() {
            u.form_error.set(tr("err.node_name_empty"));
            return;
        }
        let kind = u.local_kind.get_untracked();
        let extra = match parse_value(u, &u.local_extra.get_untracked(), "extra") {
            Some(v) if v.is_object() => v,
            _ => {
                if u.form_error.get_untracked().is_empty() {
                    u.form_error.set(tr("ui.object_required"));
                }
                return;
            }
        };
        let mut node = extra;
        node["name"] = Value::String(name);
        node["type"] = Value::String(kind);
        let server = u.local_server.get_untracked().trim().to_owned();
        if !server.is_empty() {
            node["server"] = Value::String(server);
        }
        let port = u.local_port.get_untracked().trim().to_owned();
        if !port.is_empty() {
            match port.parse::<u64>() {
                Ok(n) => node["port"] = json!(n),
                Err(_) => {
                    u.form_error
                        .set(format!("port: {}", tr("ui.number_invalid")));
                    return;
                }
            }
        }
        preview_intent("local_add", json!({"node": node}));
    }));
    box_ = box_.child(form);
    // Local rules editor.
    let mut rules = view()
        .flex_col()
        .gap_2()
        .p_3()
        .rounded(px(10.))
        .bg(surface())
        .border_1()
        .border_color(edge())
        .w_full();
    rules = rules.child(
        text(format!(
            "{} ({})",
            tr("local.rules_title"),
            p["rules"].as_array().map(Vec::len).unwrap_or(0)
        ))
        .font_weight(FontWeight::SEMIBOLD),
    );
    rules = rules.child(
        text(tr("local.rules_hint"))
            .text_size(px(TEXT_CAPTION))
            .text_color(muted()),
    );
    rules = rules.child(field(u.rules_text, ""));
    let p_rules = serde_json::to_string_pretty(p.get("rules").unwrap_or(&json!([])))
        .unwrap_or_else(|_| "[]".into());
    rules = rules.child(
        view()
            .flex_row()
            .flex_wrap()
            .gap_2()
            .items_center()
            .child(compact(&tr("local.load_rules"), true, move || {
                let raw = serde_json::to_string_pretty(
                    u.snap
                        .get_untracked()
                        .get("active_profile")
                        .and(None)
                        .unwrap_or(&Value::Null),
                )
                .unwrap_or_default();
                let _ = raw;
                let s = crate::features::nodes::snapshot();
                let pid = active_id(&s);
                let rs = pid
                    .and_then(|id| {
                        s["profiles"]
                            .as_array()
                            .and_then(|a| {
                                a.iter()
                                    .find(|p| p["profile_id"].as_str() == Some(id.as_str()))
                            })
                            .and_then(|p| p.get("rules"))
                            .cloned()
                    })
                    .unwrap_or(json!([]));
                u.rules_text
                    .set(serde_json::to_string_pretty(&rs).unwrap_or_else(|_| "[]".into()));
                clear_error(u);
            }))
            .child(primary_action(
                &tr("local.preview_rules"),
                true,
                move || {
                    clear_error(u);
                    let rules_value = match parse_value(u, &u.rules_text.get_untracked(), "rules") {
                        Some(v) if v.is_array() => v,
                        _ => {
                            if u.form_error.get_untracked().is_empty() {
                                u.form_error.set(tr("ui.array_required"));
                            }
                            return;
                        }
                    };
                    preview_intent("rules_save", json!({"rules": rules_value}));
                },
            )),
    );
    box_ = box_.child(rules);
    let _ = p_rules;
    box_.into_element()
}

fn history_tab(_u: Ui, snap: &Value, p: &Value) -> AnyElement {
    let mut box_ = view().flex_col().gap_3().w_full();
    box_ = box_.child(
        text(tr("ui.tab_history"))
            .font_weight(FontWeight::SEMIBOLD)
            .text_size(px(TEXT_TITLE)),
    );
    let mut info = view()
        .flex_col()
        .gap_1()
        .p_3()
        .rounded(px(10.))
        .bg(surface())
        .border_1()
        .border_color(edge())
        .w_full();
    for (label, value) in [
        ("ui.status_schema", snap["schema_version"].to_string()),
        ("ui.status_initialized", snap["initialized"].to_string()),
        ("ui.status_load_error", snap["load_error"].to_string()),
        ("ui.status_persist_error", snap["persist_error"].to_string()),
        ("ui.status_profile", vstr(p, "profile_id")),
        ("ui.status_origin", vstr(p, "origin")),
        ("ui.status_stage", vstr(p, "stage")),
        (
            "ui.status_source_revision",
            p["source_revision"].to_string(),
        ),
        (
            "ui.status_module_revision",
            p["module_revision"].to_string(),
        ),
        ("ui.status_source_digest", vstr(p, "source_digest")),
        ("ui.status_composed_digest", vstr(p, "composed_digest")),
        (
            "ui.status_delay_count",
            p["delay_results_count"].to_string(),
        ),
    ] {
        info = info.child(
            view()
                .flex_row()
                .flex_wrap()
                .gap_2()
                .child(
                    text(tr(label))
                        .text_size(px(TEXT_CAPTION))
                        .text_color(muted()),
                )
                .child(text(value).text_size(px(TEXT_SMALL))),
        );
    }
    box_ = box_.child(info);
    if let Some(providers) = p["providers"].as_array()
        && !providers.is_empty()
    {
        box_ = box_.child(text(tr("ui.providers")).font_weight(FontWeight::SEMIBOLD));
        for provider in providers.iter().take(50) {
            box_ = box_.child(
                view()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(text(vstr(provider, "name")).font_weight(FontWeight::SEMIBOLD))
                    .child(tag(vstr(provider, "status"), muted()))
                    .child(
                        text(format!(
                            "{}: {}",
                            tr("ui.provider_nodes"),
                            provider["node_count"].as_u64().unwrap_or(0)
                        ))
                        .text_size(px(TEXT_CAPTION))
                        .text_color(muted()),
                    ),
            );
        }
    }
    if let Some(unmanaged) = snap["unmanaged_groups"].as_array() {
        box_ = box_.child(
            text(format!(
                "{} ({})",
                tr("ui.unmanaged_groups"),
                unmanaged.len()
            ))
            .font_weight(FontWeight::SEMIBOLD),
        );
        for group in unmanaged {
            let name = vstr(group, "name");
            let members = group["members"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .collect::<Vec<_>>()
                        .join(", ")
                })
                .unwrap_or_default();
            box_ = box_.child(
                text(format!("{name}: {members}"))
                    .text_size(px(TEXT_SMALL))
                    .text_color(muted()),
            );
        }
    }
    if let Some(caps) = snap.get("capabilities") {
        box_ = box_.child(
            text(format!("{} {}", tr("ui.capabilities"), caps))
                .text_size(px(TEXT_CAPTION))
                .text_color(muted()),
        );
    }
    box_.into_element()
}

fn render(u: Ui) -> AnyElement {
    let snap = u.snap.get();
    if u.creating.get() || (!snap.is_null() && active_profile(&snap).is_none()) {
        return creation(u, active_profile(&snap).is_some());
    }
    let tab = u.tab.get();
    let mut box_ = view().flex_col().gap_3().w_full();
    box_ = box_.child(header(u, &snap));
    box_ = box_.child(feedback(u));
    if active_profile(&snap).is_some() {
        box_ = box_.child(node_editor(u)).child(tabs(u));
    }
    let body = if snap.is_null() {
        view()
            .child(text(tr("ui.not_initialized")).text_color(warn_color()))
            .into_element()
    } else if let Some(p) = active_profile(&snap) {
        match tab {
            0 => nodes_tab(u, &snap, p),
            1 => groups_tab(u, &snap, p),
            2 => delay_tab(u, &snap, p),
            3 => bulk_tab(u, &snap, p),
            4 => local_tab(u, &snap, p),
            _ => history_tab(u, &snap, p),
        }
    } else {
        creation(u, false)
    };
    box_ = box_.child(body);
    box_.into_element()
}

/// Nodes workbench entry. All interaction is sent through Message::Feature and
/// renders only the sanitized snapshot plus the cached reply metadata.
pub(crate) fn panel() -> AnyElement {
    let u = ui();
    view()
        .flex_col()
        .w_full()
        .items_stretch()
        .child(dynamic(move || render(u)))
        .into_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[component]
    fn ReentryProbe() -> impl IntoElement {
        let show_nodes = signal(true);
        view()
            .flex_col()
            .w_full()
            .child(action("leave-nodes", true, move || show_nodes.set(false)))
            .child(action("enter-nodes", true, move || show_nodes.set(true)))
            .child(dynamic(move || {
                if show_nodes.get() {
                    // Polling fixtures in other tests may hold thousands of nodes.
                    // Give this preview its own empty snapshot on every mount.
                    let mut state = ui();
                    state.snap = signal(json!({"profiles":[]}));
                    render(state)
                } else {
                    view()
                        .w_full()
                        .child(text("other-module-visible"))
                        .into_element()
                }
            }))
    }

    #[test]
    fn panel_survives_leave_rerender_and_reentry_headless() {
        let _session = crate::ui::tests::preview_session();
        let config = nsh_engine::EngineConfig {
            viewport: nsh_core::Size::new(px(980.), px(720.)),
            ui_sets: vec![crate::ui::widget_registry()],
            ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<ReentryProbe>())
        };
        let mut app = nsh_testing::Headless::start(config).unwrap();
        app.wait_for(&tr("ui.title")).unwrap();
        app.wait_for("id:custom-create").unwrap();
        app.press("leave-nodes").unwrap();
        app.wait_for("other-module-visible").unwrap();
        app.wait_for_gone(&tr("ui.title"), Duration::from_secs(2))
            .unwrap();
        // Keep the panel unmounted across the polling interval, then remount it.
        std::thread::sleep(Duration::from_millis(450));
        app.press("enter-nodes").unwrap();
        app.wait_for(&tr("ui.title")).unwrap();
        app.wait_for("id:custom-create").unwrap();
        app.press(crate::i18n::t().studio.new_custom).unwrap();
        app.wait_for(crate::i18n::t().studio.invalid_custom_name)
            .unwrap();
        app.press("leave-nodes").unwrap();
        app.wait_for("other-module-visible").unwrap();
    }
}
