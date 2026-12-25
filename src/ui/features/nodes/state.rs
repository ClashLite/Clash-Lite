use super::nodes_tab::vstr;
use clashlite::features::common::{self, FeatureCommand, RequestEnvelope};
use clashlite::service::Message;
use clashlite::session;
use nsh_core::prelude::*;
use serde_json::{Value, json};
use std::cell::Cell;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

static REQUEST_SEQ: AtomicU64 = AtomicU64::new(1);
pub(super) fn next_request_id() -> String {
    format!("ui-nodes-{}", REQUEST_SEQ.fetch_add(1, Ordering::SeqCst))
}

#[derive(Clone, Debug, PartialEq, Default)]
pub(super) struct UiDiag {
    pub(super) code: String,
    pub(super) path: String,
    pub(super) severity: String,
    pub(super) message: String,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub(super) struct UiReply {
    pub(super) request_id: String,
    pub(super) ok: bool,
    pub(super) action: String,
    pub(super) diagnostics: Vec<UiDiag>,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct PreviewInfo {
    pub(super) preview_id: String,
    pub(super) digest: String,
    pub(super) base_revision: u64,
    pub(super) intent: String,
    pub(super) summary: String,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct SourceRow {
    pub(super) kind: Signal<String>,
    pub(super) value: Signal<String>,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct RuleRow {
    pub(super) kind: Signal<String>,
    pub(super) value: Signal<String>,
    pub(super) target: Signal<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct RuleDraft {
    pub(super) kind: String,
    pub(super) value: String,
    pub(super) target: String,
}

pub(super) struct ProtocolBinding {
    pub(super) key: String,
    pub(super) input: String,
    pub(super) secret: bool,
    pub(super) sig: Signal<String>,
}

#[derive(Clone, Copy)]
pub(super) struct Ui {
    pub(super) creating: Signal<bool>,
    pub(super) source: Signal<Option<(u64, String)>>,
    pub(super) custom_name: Signal<String>,
    pub(super) tab: Signal<usize>,
    pub(super) snap: Signal<Value>,
    pub(super) reply: Signal<Option<UiReply>>,
    pub(super) preview: Signal<Option<PreviewInfo>>,
    pub(super) last_request: Signal<(String, String)>,
    pub(super) form_error: Signal<String>,
    pub(super) query: Signal<String>,
    pub(super) page: Signal<usize>,
    pub(super) sort: Signal<String>,
    pub(super) region: Signal<String>,
    pub(super) hide_timeouts: Signal<bool>,
    pub(super) selected: Signal<Vec<String>>,
    pub(super) visible_limit: Signal<usize>,
    pub(super) edit_id: Signal<String>,
    pub(super) edit_patch: Signal<String>,
    pub(super) group_open: Signal<bool>,
    pub(super) group_original: Signal<String>,
    pub(super) group_name: Signal<String>,
    pub(super) group_kind: Signal<String>,
    pub(super) group_sources: Signal<String>,
    pub(super) group_excludes: Signal<String>,
    pub(super) group_sources_rows: Signal<Vec<SourceRow>>,
    pub(super) group_excludes_rows: Signal<Vec<SourceRow>>,
    pub(super) group_url: Signal<String>,
    pub(super) group_interval: Signal<String>,
    pub(super) group_tolerance: Signal<String>,
    pub(super) group_strategy: Signal<String>,
    pub(super) inspect_group: Signal<String>,
    pub(super) member_query: Signal<String>,
    pub(super) delay_timeout: Signal<String>,
    pub(super) delay_scope: Signal<String>,
    pub(super) delay_group: Signal<String>,
    pub(super) bulk_filter: Signal<String>,
    pub(super) bulk_filter_value: Signal<String>,
    pub(super) bulk_op: Signal<String>,
    pub(super) bulk_find: Signal<String>,
    pub(super) bulk_value: Signal<String>,
    pub(super) bulk_replacement: Signal<String>,
    pub(super) node_replacement: Signal<String>,
    pub(super) local_kind: Signal<String>,
    pub(super) local_name: Signal<String>,
    pub(super) local_server: Signal<String>,
    pub(super) local_port: Signal<String>,
    pub(super) local_extra: Signal<String>,
    pub(super) protocol_fields: [Signal<String>; 8],
    pub(super) pending_node: Signal<String>,
    pub(super) advanced: Signal<bool>,
    pub(super) rules_text: Signal<String>,
    pub(super) rule_rows: Signal<Vec<RuleRow>>,
    pub(super) rules_advanced: Signal<bool>,
}

thread_local! {
    static POLL_ARMED: Cell<bool> = const { Cell::new(false) };
}
pub(super) fn poll(u: Ui) {
    // One timer chain per UI thread; repeated renders only refresh subscriptions.
    if POLL_ARMED.with(|armed| armed.replace(true)) {
        return;
    }
    set_timeout(Duration::from_millis(300), move || {
        let fresh = clashlite::features::nodes::snapshot();
        let previous = u.snap.get_untracked();
        if active_id(&fresh) != active_id(&previous) {
            // Never carry a pending node patch or credentials into a different profile.
            u.tab
                .set(if active_profile(&fresh).is_some_and(needs_node) {
                    4
                } else {
                    0
                });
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
            reset_protocol(u);
            u.rules_text.set("[]".into());
            u.rule_rows.set(Vec::new());
            u.rules_advanced.set(false);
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
                                let summary = if data["intent"] == "local_add" {
                                    u.pending_node.get_untracked()
                                } else {
                                    preview_text(
                                        data["intent"].as_str().unwrap_or_default(),
                                        &data["summary"],
                                    )
                                };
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
                                        reset_protocol(u);
                                        u.tab.set(0);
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

pub(super) struct UiState {
    pub(super) owner: Owner,
    pub(super) ui: Ui,
}

thread_local! {
    // Panel signals and poll timers must outlive a single tab mount/unmount.
    // create_root gives them a dedicated owner not disposed with the tab dynamic.
    pub(super) static UI_STATE: UiState = {
        let (owner, ui) = nsh_core::element::create_root(|| Ui {
        creating: signal(false), source: signal(None), custom_name: signal(String::new()),
        protocol_fields: std::array::from_fn(|_| signal(String::new())), advanced: signal(false),
        pending_node: signal(String::new()),
        tab: signal(0), snap: signal(clashlite::features::nodes::snapshot()), reply: signal(None), preview: signal(None),
        last_request: signal((String::new(), String::new())), form_error: signal(String::new()),
        query: signal(String::new()), page: signal(0), sort: signal("default".into()), region: signal(String::new()),
        hide_timeouts: signal(false), selected: signal(Vec::new()), visible_limit: signal(80),
        edit_id: signal(String::new()), edit_patch: signal(String::new()),
        group_open: signal(false), group_original: signal(String::new()), group_name: signal(String::new()),
        group_kind: signal("select".into()), group_sources: signal("[]".into()), group_excludes: signal("[]".into()),
        group_sources_rows: signal(Vec::new()), group_excludes_rows: signal(Vec::new()),
        group_url: signal(String::new()), group_interval: signal(String::new()), group_tolerance: signal(String::new()), group_strategy: signal(String::new()),
        inspect_group: signal(String::new()), member_query: signal(String::new()),
        delay_timeout: signal("2000".into()), delay_scope: signal("all".into()), delay_group: signal(String::new()),
        bulk_filter: signal("all".into()), bulk_filter_value: signal(String::new()), bulk_op: signal("rename_literal".into()),
        bulk_find: signal(String::new()), bulk_value: signal(String::new()), bulk_replacement: signal(String::new()),
        node_replacement: signal(String::new()),
        local_kind: signal("ss".into()), local_name: signal(String::new()), local_server: signal(String::new()), local_port: signal("8388".into()), local_extra: signal("{}".into()),
        rules_text: signal("[]".into()),
        rule_rows: signal(Vec::new()), rules_advanced: signal(false),
        });
        UiState { owner, ui }
    };
}
pub(super) fn ui() -> Ui {
    UI_STATE.with(|state| {
        state.owner.run(|| poll(state.ui));
        state.ui
    })
}
pub(super) fn tr(key: &str) -> String {
    clashlite::features::nodes::i18n::text(key)
}

pub(super) fn active_id(snap: &Value) -> Option<String> {
    snap.get("active_profile")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}
pub(super) fn needs_node(p: &Value) -> bool {
    p["stage"] == "custom"
        && p["node_count"] == 0
        && p["providers"].as_object().is_none_or(|m| m.is_empty())
}

pub(super) fn reset_protocol(u: Ui) {
    for field in u.protocol_fields {
        field.set(String::new());
    }
    u.local_extra.set("{}".into());
    u.advanced.set(false);
}

/// Switching protocol replaces the typed protocol fields, but the optional JSON
/// escape hatch belongs to the user: keep its text and open state instead of
/// silently discarding what they wrote for another protocol.
pub(super) fn switch_protocol(u: Ui, kind: String) {
    if u.local_kind.get_untracked() == kind {
        return;
    }
    for field in u.protocol_fields {
        field.set(String::new());
    }
    u.local_kind.set(kind);
}

pub(super) fn active_profile(snap: &Value) -> Option<&Value> {
    let id = active_id(snap)?;
    snap.get("profiles")?
        .as_array()?
        .iter()
        .find(|p| p["profile_id"].as_str() == Some(id.as_str()))
}

pub(super) fn source_terms(raw: &str) -> Vec<String> {
    raw.split([',', '，', '\n'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}

pub(super) fn preview_text(intent: &str, summary: &Value) -> String {
    match intent {
        "group_save" => {
            let names = |v: Option<&Value>| {
                v.and_then(Value::as_array)
                    .map(|a| {
                        a.iter()
                            .filter_map(Value::as_str)
                            .collect::<Vec<_>>()
                            .join(", ")
                    })
                    .unwrap_or_default()
            };
            let matched = names(summary.get("matched"));
            let total = summary["matched_total"].as_u64().unwrap_or(0);
            let excluded = names(summary.get("excluded"));
            format!(
                "{}: {} ({})\n{} ({}): {}\n{}: {}",
                tr("group.name_label"),
                vstr(summary, "group"),
                vstr(summary, "kind"),
                tr("group.members"),
                total,
                if matched.is_empty() {
                    tr("group.empty")
                } else {
                    matched
                },
                tr("group.excluded"),
                if excluded.is_empty() {
                    tr("ui.preview_none")
                } else {
                    excluded
                }
            )
        }
        "node_delete" => {
            let groups = summary["affected_groups"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .collect::<Vec<_>>()
                        .join(", ")
                })
                .unwrap_or_default();
            let rules = summary["affected_rules"].as_u64().unwrap_or(0);
            let replacement = summary["replacement_name"].as_str().unwrap_or("");
            format!(
                "{}: {}\n{}: {}\n{}: {}\n{}: {}",
                tr("node.delete"),
                vstr(summary, "node_name"),
                tr("ui.preview_affected_groups"),
                if groups.is_empty() {
                    tr("ui.preview_none")
                } else {
                    groups
                },
                tr("ui.preview_affected_rules"),
                rules,
                tr("ui.preview_replacement"),
                if replacement.is_empty() {
                    tr("ui.preview_none")
                } else {
                    replacement.to_owned()
                }
            )
        }
        "local_duplicate" => {
            format!("{}: {}", tr("node.duplicate"), vstr(summary, "name"))
        }
        "group_duplicate" => {
            format!("{}: {}", tr("group.duplicate"), vstr(summary, "group"))
        }
        _ => serde_json::to_string_pretty(summary).unwrap_or_default(),
    }
}
pub(super) fn send(action: &str, payload: Value) {
    let snap = clashlite::features::nodes::snapshot();
    let revision = snap["global_revision"].as_u64().unwrap_or(0);
    let profile = active_id(&snap);
    let request_id = next_request_id();
    let env = RequestEnvelope::new(request_id.clone(), profile, revision);
    let cmd = FeatureCommand::new("nodes", action, env, payload);
    UI_STATE.with(|state| state.ui.last_request.set((request_id, action.to_owned())));
    session::send(Message::Feature(cmd));
}
pub(super) fn preview_intent(intent: &str, mut payload: Value) {
    let snap = clashlite::features::nodes::snapshot();
    if let Some(id) = active_id(&snap)
        && let Some(obj) = payload.as_object_mut()
    {
        obj.insert("profile_id".into(), Value::String(id));
    }
    send("preview", json!({"intent": intent, "payload": payload}));
}
pub(super) fn parse_value(u: Ui, raw: &str, label: &str) -> Option<Value> {
    match serde_json::from_str::<Value>(raw) {
        Ok(v) => Some(v),
        Err(e) => {
            u.form_error.set(format!("{label}: {e}"));
            None
        }
    }
}
pub(super) fn clear_error(u: Ui) {
    if !u.form_error.get_untracked().is_empty() {
        u.form_error.set(String::new());
    }
}
