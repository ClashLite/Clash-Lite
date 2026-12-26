//! Enhance workbench panel: snapshot-driven editing, ordered preview, cancellation, confirm and undo.
use crate::ui::components::{
    CONTROL_RADIUS, TEXT_BODY, TEXT_CAPTION, TEXT_PAGE, TEXT_SMALL, accent, action, card, compact,
    danger_action, danger_soft, edge, field, mint, muted, primary_action, section_header,
    segment_button, segmented_bar, surface_alt, tag, warn_color,
};
use clashlite::features::common::{FeatureCommand, RequestEnvelope};
use clashlite::features::enhance::i18n::tr;
use clashlite::service::Message;
use nsh_core::prelude::*;
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

static UI_REQUEST: AtomicU64 = AtomicU64::new(1);

thread_local! {
    // Reactive reads subscribe to this signal. The async script worker never
    // pushes into the view, so an owned timer publishes fresh snapshots while
    // the enhance panel is mounted.
    // The thread-local handle outlives any one mounted panel. Only polling
    // belongs to the panel and should stop when the user leaves the tab.
    static UI_SNAP: Signal<Value> = Owner::detached().run(|| signal(clashlite::features::enhance::snapshot()));
    static POLL_OWNER: Cell<Option<Owner>> = const { Cell::new(None) };
    // The library and the workbench are mounted by different owners. Carry the
    // clicked source across that handoff once, rather than deriving it from the
    // active card (which is the enhanced copy after publishing).
    static OPEN_SOURCE: RefCell<Option<Option<(String, String)>>> = const { RefCell::new(None) };
}

/// Opens the workbench on the clicked source, or on the global view when
/// `source` is `None`. The panel consumes this selection when it is mounted.
pub(crate) fn open(source: Option<(String, String)>) {
    OPEN_SOURCE.with(|slot| *slot.borrow_mut() = Some(source));
}

fn take_open_source() -> Option<(String, String)> {
    OPEN_SOURCE.with(|slot| slot.borrow_mut().take().flatten())
}

/// The profile whose result belongs in the current preview view. Global mode
/// follows the active draft; an applied copy points back to its original
/// source so that the workbench remains reachable after publication.
fn preview_target(
    selected_source: &str,
    active_normal: Option<&str>,
    active_applied_source: Option<&str>,
) -> Option<String> {
    if !selected_source.is_empty() {
        return Some(format!("native-{selected_source}"));
    }
    active_normal
        .or(active_applied_source)
        .map(|id| format!("native-{id}"))
}

fn source_id_from_profile(profile_id: &str) -> &str {
    profile_id.strip_prefix("native-").unwrap_or(profile_id)
}

fn preview_available(
    selected_source: &str,
    selected_valid: bool,
    active_normal: Option<&str>,
) -> bool {
    selected_valid && (!selected_source.is_empty() || active_normal.is_some())
}

fn preview_belongs(pending: &Value, target: Option<&str>, available: bool) -> bool {
    available
        && !pending.is_null()
        && target.is_some_and(|target| pending["profile_id"].as_str() == Some(target))
}

fn applied_belongs(applied: &Value, target: Option<&str>) -> bool {
    !applied.is_null()
        && target.is_some_and(|target| applied["enhanced"]["profile_id"].as_str() == Some(target))
}

fn preview_current(pending: &Value, revision: u64) -> bool {
    pending["base_revision"].as_u64() == Some(revision)
}

fn draft_is_published(draft: &Option<(String, String)>, key: &str, digest: &str) -> bool {
    draft
        .as_ref()
        .is_some_and(|(draft_key, draft_digest)| draft_key == key && draft_digest == digest)
}

fn snapshot() -> Value {
    UI_SNAP.with(|state| state.get())
}

fn refresh_ui_snapshot(fresh: Value) -> bool {
    UI_SNAP.with(|state| {
        if state.get_untracked() == fresh {
            false
        } else {
            state.set(fresh);
            true
        }
    })
}

fn poll_delay(snap: &Value) -> Duration {
    match snap["preview"]["status"].as_str() {
        Some("running" | "cancelling") => Duration::from_millis(80),
        _ => Duration::from_millis(600),
    }
}

fn poll_tick(owner: Owner) {
    if !owner.is_live() {
        return;
    }
    let fresh = clashlite::features::enhance::snapshot();
    refresh_ui_snapshot(fresh.clone());
    if !owner.is_live() {
        return;
    }
    let delay = poll_delay(&fresh);
    owner.run(|| {
        set_timeout(delay, move || poll_tick(owner));
    });
}

/// Each dynamic view run owns its panel tree. Replacing the tab disposes that
/// owner; `is_live` then ends the chain without another timer being armed.
fn arm_polling() {
    let owner = Owner::current();
    if !owner.is_live() {
        return;
    }
    let already_armed = POLL_OWNER.with(|slot| slot.get() == Some(owner));
    if already_armed {
        return;
    }
    POLL_OWNER.with(|slot| slot.set(Some(owner)));
    cleanup(move || {
        POLL_OWNER.with(|slot| {
            if slot.get() == Some(owner) {
                slot.set(None);
            }
        });
    });
    owner.run(|| {
        set_timeout(Duration::from_millis(0), move || poll_tick(owner));
    });
}

fn send(action: &str, payload: Value, profile_id: Option<&str>) {
    // Use the current backend snapshot for the envelope revision, not a value
    // that may be one timer tick old. All UI writes still go through session.
    let snap = clashlite::features::enhance::snapshot();
    let revision = snap["revision"].as_u64().unwrap_or(0);
    let id = format!("enhance-ui-{}", UI_REQUEST.fetch_add(1, Ordering::Relaxed));
    let envelope = RequestEnvelope::new(id, profile_id.map(str::to_owned), revision);
    clashlite::session::send(Message::Feature(FeatureCommand::new(
        "enhance", action, envelope, payload,
    )));
    // Dispatch can complete synchronously; start the reactive path immediately
    // while the owned chain still covers the asynchronous worker result.
    refresh_ui_snapshot(clashlite::features::enhance::snapshot());
}

fn pretty(value: &Value) -> String {
    serde_json::to_string_pretty(value).unwrap_or_else(|_| "null".to_owned())
}

fn clipped(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        text.to_owned()
    } else {
        format!("{}…", text.chars().take(max).collect::<String>())
    }
}

fn code_text(code: &str) -> String {
    let local = tr(code);
    if local.is_empty() {
        code.to_owned()
    } else {
        local.to_owned()
    }
}

fn diagnostic_text(d: &Value) -> String {
    let code = d["code"].as_str().unwrap_or("");
    let local = tr(code);
    let message = if local.is_empty() {
        d["message"].as_str().unwrap_or(code).to_owned()
    } else {
        local.to_owned()
    };
    let path = d["path"].as_str().unwrap_or("");
    let line = d["line"]
        .as_u64()
        .map(|n| format!(" (line {n})"))
        .unwrap_or_default();
    if path.is_empty() {
        format!("{code}: {message}{line}")
    } else {
        format!("{code}: {message}{line} · {path}")
    }
}

fn parse_definition(kind: &str, raw: &str) -> serde_json::Result<Value> {
    if kind == "script" {
        Ok(json!({"format":1,"source":raw}))
    } else {
        serde_json::from_str(raw)
    }
}

fn template(kind: &str) -> String {
    match kind {
        "merge" => {
            r#"{"format":1,"ops":[{"op":"replace","path":["proxies",0,"name"],"value":"Renamed"}]}"#
                .to_owned()
        }
        "script" => r#"{"format":1,"source":"function main(input) { return input; }"}"#.to_owned(),
        _ => r#"{"format":1,"op":"rename","rename":{"Old":"Renamed"}}"#.to_owned(),
    }
}

fn kind_name(kind: &str) -> &'static str {
    match kind {
        "merge" => tr("enhance.ui.kind.merge"),
        "script" => tr("enhance.ui.kind.script"),
        _ => tr("enhance.ui.kind.nodes"),
    }
}

fn status_name(status: &str) -> &'static str {
    match status {
        "ok" => tr("enhance.ui.status.ok"),
        "running" => tr("enhance.ui.status.running"),
        "cancelling" => tr("enhance.ui.status.cancelling"),
        "cancelled" => tr("enhance.ui.status.cancelled"),
        "ready" => tr("enhance.ui.status.ready"),
        "failed" => tr("enhance.ui.status.failed"),
        _ => tr("enhance.ui.status.idle"),
    }
}

pub(crate) fn panel(open: impl Fn() + Copy + 'static) -> AnyElement {
    arm_polling();
    let opened_source = take_open_source();
    let editing = signal(false);
    let advanced = signal(false);
    let selected = signal(String::new());
    let name = signal(String::new());
    let kind = signal("merge".to_owned());
    let scope = signal("global".to_owned());
    let profile = signal(String::new());
    let source = signal("manual".to_owned());
    let definition = signal(template("merge"));
    let candidate = signal(String::new());
    let local_msg = signal(String::new());
    let rename_old = signal(String::new());
    let rename_new = signal(String::new());
    let delete_names = signal(String::new());
    let nodes_delete = signal(false);
    let nodes_raw = signal(false);
    let preview_source_id = signal(
        opened_source
            .as_ref()
            .map(|(id, _)| id.clone())
            .unwrap_or_default(),
    );
    let preview_source_name = signal(opened_source.map(|(_, name)| name).unwrap_or_default());
    let publishing = signal(false);

    let header = view()
        .gap_1()
        .child(
            text(tr("enhance.ui.title"))
                .font_weight(crate::ui::components::weight_semibold())
                .text_size(px(TEXT_PAGE)),
        )
        .child(
            text(tr("enhance.ui.subtitle"))
                .text_size(px(TEXT_SMALL))
                .text_color(muted()),
        );

    let storage = dynamic(move || {
        let snap = snapshot();
        let mut col = view().flex_col().gap_2();
        let ok = snap["storage"]["ok"].as_bool().unwrap_or(true);
        if !ok {
            let code = snap["storage"]["error"].as_str().unwrap_or("");
            col = col.child(
                view()
                    .p_3()
                    .rounded(px(CONTROL_RADIUS))
                    .bg(danger_soft())
                    .child(
                        view()
                            .flex_col()
                            .gap_2()
                            .child(text(code_text(code)).text_color(warn_color()))
                            .child(action(tr("enhance.ui.recover"), true, move || {
                                send("recover", json!({"confirm": true}), None);
                            })),
                    ),
            );
        }
        if !snap["worker_available"].as_bool().unwrap_or(false) {
            col = col.child(text(tr("enhance.ui.worker_unavailable")).text_color(warn_color()));
        }
        if let Some(notice) = snap["storage"]["notice"].as_str() {
            col = col.child(
                text(format!(
                    "{}: {}",
                    tr("enhance.ui.notice"),
                    code_text(notice)
                ))
                .text_color(warn_color()),
            );
        }
        let last = snap.get("last_event").cloned().unwrap_or(Value::Null);
        if let Some(action_name) = last["action"].as_str() {
            let ok_last = last["ok"].as_bool().unwrap_or(false);
            let label = if ok_last {
                tr("enhance.ui.last_ok").to_owned()
            } else {
                tr("enhance.ui.last_failed").to_owned()
            };
            col = col.child(
                text(format!(
                    "{label}: {action_name} · rev {}",
                    last["revision"].as_u64().unwrap_or(0)
                ))
                .text_size(px(TEXT_SMALL))
                .text_color(muted()),
            );
            if let Some(diags) = last["diagnostics"].as_array() {
                for d in diags {
                    col = col.child(
                        text(diagnostic_text(d))
                            .text_size(px(TEXT_SMALL))
                            .text_color(warn_color()),
                    );
                }
            }
        }
        let undo = snap["can_undo"].as_bool().unwrap_or(false);
        col = col.child(
            view()
                .flex_row()
                .gap_2()
                .flex_wrap()
                .child(primary_action(tr("enhance.ui.undo"), undo, move || {
                    send("undo", json!({}), None)
                }))
                .child(
                    text(format!(
                        "{} · {}",
                        tr("enhance.ui.revision"),
                        snap["revision"].as_u64().unwrap_or(0)
                    ))
                    .text_size(px(TEXT_SMALL))
                    .text_color(muted()),
                ),
        );
        col.into_element()
    });

    let items_view = dynamic(move || {
        let snap = snapshot();
        let items = snap["items"].as_array().cloned().unwrap_or_default();
        let mut col = view().flex_col().gap_2().child(section_header(
            tr("enhance.ui.items"),
            Some(format!("{} / 64", items.len())),
            None,
        ));
        if items.is_empty() {
            col = col.child(text(tr("enhance.ui.empty")).text_color(muted()));
        }
        for item in items {
            let id = item["id"].as_str().unwrap_or("").to_owned();
            let item_name = item["name"].as_str().unwrap_or("").to_owned();
            let item_kind = item["kind"].as_str().unwrap_or("merge").to_owned();
            let item_scope = item["scope"].as_str().unwrap_or("global").to_owned();
            let item_profile = item["profile_id"].as_str().unwrap_or("").to_owned();
            let item_source = item["source"].as_str().unwrap_or("manual").to_owned();
            let item_definition = if item_kind == "script" {
                item["definition"]["source"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned()
            } else {
                pretty(&item["definition"])
            };
            let trusted = item["trusted"].as_bool().unwrap_or(false);
            let enabled = item["enabled"].as_bool().unwrap_or(false);
            let digest = item["digest"].as_str().unwrap_or("").to_owned();
            let scope_text = if item_scope == "global" {
                tr("enhance.ui.scope.global").to_owned()
            } else {
                format!("{}: {}", tr("enhance.ui.scope.profile"), item_profile)
            };
            let head = view()
                .flex_row()
                .gap_2()
                .items_center()
                .flex_wrap()
                .child(
                    text(item_name.clone()).font_weight(crate::ui::components::weight_semibold()),
                )
                .child(tag(kind_name(&item_kind), accent()))
                .child(tag(scope_text, muted()))
                .child(tag(
                    if trusted {
                        tr("enhance.ui.trusted")
                    } else {
                        tr("enhance.ui.untrusted")
                    },
                    if trusted { mint() } else { warn_color() },
                ))
                .child(tag(
                    if enabled {
                        tr("enhance.ui.enabled")
                    } else {
                        tr("enhance.ui.disabled")
                    },
                    if enabled { mint() } else { muted() },
                ));
            let mut body = view()
                .flex_col()
                .gap_2()
                .child(head)
                .child(
                    text(format!(
                        "ID {} · {} · {}",
                        id.clone(),
                        tr("enhance.ui.source"),
                        item_source.clone()
                    ))
                    .text_size(px(TEXT_SMALL))
                    .text_color(muted()),
                )
                .child(
                    text(format!(
                        "{}: {}",
                        tr("enhance.ui.authorization_digest"),
                        digest.clone()
                    ))
                    .text_size(px(TEXT_CAPTION))
                    .text_color(muted()),
                );
            if let Some(issues) = item["issues"].as_array() {
                for issue in issues {
                    body = body.child(
                        text(diagnostic_text(issue))
                            .text_size(px(TEXT_SMALL))
                            .text_color(warn_color()),
                    );
                }
            }
            let edit_id = id.clone();
            let edit_name = item_name.clone();
            let edit_kind = item_kind.clone();
            let edit_scope = item_scope.clone();
            let edit_profile = item_profile.clone();
            let edit_source = item_source.clone();
            let edit_def = item_definition.clone();
            let edit_value: Value = serde_json::from_str(&edit_def).unwrap_or(Value::Null);
            let edit_old = edit_value["rename"]
                .as_object()
                .and_then(|map| map.iter().next().map(|(old, _)| old.clone()))
                .unwrap_or_default();
            let edit_new = edit_value["rename"]
                .get(edit_old.as_str())
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            let edit_delete = edit_value["op"].as_str() == Some("delete");
            let edit_delete_names = edit_value["delete"]
                .as_array()
                .map(|names| {
                    names
                        .iter()
                        .filter_map(Value::as_str)
                        .collect::<Vec<_>>()
                        .join("\n")
                })
                .unwrap_or_default();
            let edit_nodes_raw = !edit_delete
                && !(edit_value["op"].as_str() == Some("rename")
                    && edit_value["rename"]
                        .as_object()
                        .is_some_and(|map| map.len() == 1));
            let edit = action(tr("enhance.ui.edit"), true, move || {
                editing.set(true);
                selected.set(edit_id.clone());
                name.set(edit_name.clone());
                kind.set(edit_kind.clone());
                scope.set(edit_scope.clone());
                profile.set(edit_profile.clone());
                source.set(edit_source.clone());
                definition.set(edit_def.clone());
                rename_old.set(edit_old.clone());
                rename_new.set(edit_new.clone());
                delete_names.set(edit_delete_names.clone());
                nodes_delete.set(edit_delete);
                nodes_raw.set(edit_nodes_raw);
                local_msg.set(String::new());
            });
            let up_id = id.clone();
            let up = action(
                tr("enhance.ui.move_up"),
                item["order"].as_u64().unwrap_or(0) > 0,
                move || send("move", json!({"id": up_id, "direction": "up"}), None),
            );
            let down_id = id.clone();
            let down = action(tr("enhance.ui.move_down"), true, move || {
                send("move", json!({"id": down_id, "direction": "down"}), None)
            });
            let dup_id = id.clone();
            let duplicate = action(tr("enhance.ui.duplicate"), true, move || {
                send("duplicate", json!({"id": dup_id}), None)
            });
            let del_id = id.clone();
            let delete = danger_action(tr("enhance.ui.delete"), true, move || {
                send("delete", json!({"id": del_id}), None)
            });
            let trust_id = id.clone();
            let next_trust = !trusted;
            let trust = action(
                if trusted {
                    tr("enhance.ui.revoke_trust")
                } else {
                    tr("enhance.ui.trust")
                },
                true,
                move || {
                    send(
                        "trust",
                        json!({"id": trust_id, "trusted": next_trust}),
                        None,
                    )
                },
            );
            let enable_id = id.clone();
            let next_enabled = !enabled;
            let enable = action(
                if enabled {
                    tr("enhance.ui.disable")
                } else {
                    tr("enhance.ui.enable")
                },
                trusted || enabled,
                move || {
                    send(
                        "set_enabled",
                        json!({"id": enable_id, "enabled": next_enabled}),
                        None,
                    )
                },
            );
            let controls = view()
                .flex_row()
                .gap_2()
                .flex_wrap()
                .child(edit)
                .child(up)
                .child(down)
                .child(duplicate)
                .child(trust)
                .child(enable)
                .child(delete);
            body = body.child(controls);
            if !trusted {
                body = body.child(
                    text(tr("enhance.ui.trust_hint"))
                        .text_size(px(TEXT_SMALL))
                        .text_color(muted()),
                );
            }
            col = col.child(card(body));
        }
        col.into_element()
    });

    let editor_title = move || {
        view().flex_row().gap_2().flex_wrap().items_center().child(
            text(tr("enhance.ui.editor")).font_weight(crate::ui::components::weight_semibold()),
        )
    };
    let new_buttons = view()
        .flex_row()
        .gap_2()
        .flex_wrap()
        .child(action(tr("enhance.ui.new_merge"), true, move || {
            editing.set(true);
            selected.set(String::new());
            name.set(String::new());
            kind.set("merge".to_owned());
            scope.set("global".to_owned());
            profile.set(String::new());
            source.set("manual".to_owned());
            definition.set(pretty(
                &serde_json::from_str(&template("merge")).expect("merge template"),
            ));
            rename_old.set(String::new());
            rename_new.set(String::new());
            delete_names.set(String::new());
            nodes_delete.set(false);
            nodes_raw.set(false);
            local_msg.set(String::new());
        }))
        .child(action(tr("enhance.ui.new_script"), true, move || {
            editing.set(true);
            selected.set(String::new());
            name.set(String::new());
            kind.set("script".to_owned());
            scope.set("global".to_owned());
            profile.set(String::new());
            source.set("manual".to_owned());
            definition.set("function main(input) {\n  return input;\n}".to_owned());
            rename_old.set(String::new());
            rename_new.set(String::new());
            delete_names.set(String::new());
            nodes_delete.set(false);
            nodes_raw.set(false);
            local_msg.set(String::new());
        }))
        .child(action(tr("enhance.ui.new_nodes"), true, move || {
            editing.set(true);
            selected.set(String::new());
            name.set(String::new());
            kind.set("nodes".to_owned());
            scope.set("global".to_owned());
            profile.set(String::new());
            source.set("manual".to_owned());
            definition.set(pretty(
                &serde_json::from_str(&template("nodes")).expect("node template"),
            ));
            rename_old.set(String::new());
            rename_new.set(String::new());
            delete_names.set(String::new());
            nodes_delete.set(false);
            nodes_raw.set(false);
            local_msg.set(String::new());
        }));
    let editor_form = dynamic(move || {
        if !editing.get() {
            return view().into_element();
        }
        let form = view()
            .flex_col()
            .gap_2()
            .test_id("enhance-editor")
            .child(editor_title())
            .child(dynamic(move || {
                text(format!(
                    "{}: {} · {}: {}",
                    tr("enhance.ui.kind_label"),
                    kind_name(&kind.get()),
                    tr("enhance.ui.scope_label"),
                    if scope.get() == "profile" {
                        tr("enhance.ui.scope.profile")
                    } else {
                        tr("enhance.ui.scope.global")
                    }
                ))
                .text_size(px(TEXT_SMALL))
                .text_color(muted())
            }))
            .child(
                view()
                    .flex_row()
                    .gap_2()
                    .items_center()
                    .flex_wrap()
                    .child(text(tr("enhance.ui.name")).text_size(px(TEXT_BODY)))
                    .child(field(name, tr("enhance.ui.name_placeholder"))),
            )
            .child(
                view()
                    .flex_row()
                    .gap_2()
                    .items_center()
                    .flex_wrap()
                    .child(dynamic(move || {
                        let local = scope.get() == "profile";
                        let mut scope_row =
                            view().flex_row().items_center().gap_2().flex_wrap().child(
                                segmented_bar(vec![
                                    segment_button(
                                        tr("enhance.ui.scope.global"),
                                        !local,
                                        true,
                                        move || scope.set("global".to_owned()),
                                    )
                                    .into_element(),
                                    segment_button(
                                        tr("enhance.ui.scope.profile"),
                                        local,
                                        true,
                                        move || scope.set("profile".to_owned()),
                                    )
                                    .into_element(),
                                ]),
                            );
                        if local {
                            let status = clashlite::session::status();
                            let mut profile_btns = Vec::new();
                            let mut found = false;
                            for c in &status.library.cards {
                                let key = format!("native-{}", c.id);
                                let active = profile.get() == key;
                                found |= active;
                                profile_btns.push(
                                    segment_button(&c.name, active, true, move || {
                                        profile.set(key.clone())
                                    })
                                    .into_element(),
                                );
                            }
                            if !profile_btns.is_empty() {
                                scope_row = scope_row.child(segmented_bar(profile_btns));
                            }
                            if !found {
                                scope_row = scope_row
                                    .child(text(tr("enhance.ui.choose")).text_color(warn_color()));
                            }
                        }
                        scope_row
                    })),
            )
            .child(dynamic(move || {
                text(if kind.get() == "script" {
                    "JavaScript"
                } else {
                    tr("enhance.ui.definition")
                })
                .text_size(px(TEXT_BODY))
            }))
            .child(dynamic(move || {
                if kind.get() == "nodes" && !nodes_raw.get() {
                    view()
                        .flex_col()
                        .gap_2()
                        .child(
                            text(if nodes_delete.get() {
                                tr("enhance.ui.nodes_delete_hint")
                            } else {
                                tr("enhance.ui.rename_hint")
                            })
                            .text_size(px(TEXT_SMALL))
                            .text_color(muted()),
                        )
                        .child(action(
                            if nodes_delete.get() {
                                tr("enhance.ui.nodes_rename_mode")
                            } else {
                                tr("enhance.ui.nodes_delete_mode")
                            },
                            true,
                            move || nodes_delete.set(!nodes_delete.get()),
                        ))
                        .child(if nodes_delete.get() {
                            field(delete_names, tr("enhance.ui.nodes_delete_names")).into_element()
                        } else {
                            view()
                                .flex_row()
                                .gap_2()
                                .flex_wrap()
                                .child(field(rename_old, tr("enhance.ui.rename_old")))
                                .child(field(rename_new, tr("enhance.ui.rename_new")))
                                .into_element()
                        })
                        .into_element()
                } else {
                    let mut raw = view().flex_col().gap_2();
                    if kind.get() == "nodes" {
                        raw = raw.child(
                            text(tr("enhance.ui.nodes_advanced"))
                                .text_size(px(TEXT_SMALL))
                                .text_color(muted()),
                        );
                    }
                    raw.child(
                        nsh_base::input()
                            .multiline(true)
                            .value(move || definition.get())
                            .on_change(move |v: &str| definition.set(v.to_owned()))
                            .placeholder(tr("enhance.ui.definition_placeholder"))
                            .w_full()
                            .min_h(px(150.))
                            .p_3()
                            .rounded(px(CONTROL_RADIUS))
                            .border_1()
                            .border_color(edge())
                            .bg(surface_alt())
                            .text_size(px(TEXT_SMALL)),
                    )
                    .into_element()
                }
            }))
            .child(dynamic(move || {
                if local_msg.get().is_empty() {
                    view().into_element()
                } else {
                    text(local_msg.get())
                        .text_size(px(TEXT_SMALL))
                        .text_color(warn_color())
                        .into_element()
                }
            }));
        let save_btn = primary_action(tr("enhance.ui.save"), true, move || {
            if name.get().trim().is_empty() {
                local_msg.set(tr("enhance.ui.need_name").to_owned());
                return;
            }
            if scope.get() == "profile"
                && !clashlite::session::status()
                    .library
                    .cards
                    .iter()
                    .any(|c| format!("native-{}", c.id) == profile.get())
            {
                local_msg.set(tr("enhance.ui.choose").to_owned());
                return;
            }
            if kind.get() == "nodes"
                && !nodes_raw.get()
                && nodes_delete.get()
                && delete_names
                    .get()
                    .lines()
                    .all(|name| name.trim().is_empty())
            {
                local_msg.set(tr("enhance.ui.nodes_delete_required").to_owned());
                return;
            }
            if kind.get() == "nodes"
                && !nodes_raw.get()
                && !nodes_delete.get()
                && (rename_old.get().trim().is_empty() || rename_new.get().trim().is_empty())
            {
                local_msg.set(tr("enhance.ui.rename_required").to_owned());
                return;
            }
            match parse_definition(&kind.get(), &definition.get()) {
                Ok(mut def) => {
                    if kind.get() == "nodes" && !nodes_raw.get() && nodes_delete.get() {
                        let targets: Vec<String> = delete_names
                            .get()
                            .lines()
                            .map(str::trim)
                            .filter(|name| !name.is_empty())
                            .map(str::to_owned)
                            .collect();
                        def = json!({"format":1, "op":"delete", "delete": targets});
                    } else if kind.get() == "nodes" && !nodes_raw.get() {
                        let mut map = serde_json::Map::new();
                        map.insert(
                            rename_old.get().trim().to_owned(),
                            Value::String(rename_new.get().trim().to_owned()),
                        );
                        def = json!({"format":1, "op":"rename", "rename": map});
                    }
                    let scope_value = scope.get();
                    let profile_value = if scope_value == "profile" {
                        Some(profile.get().trim().to_owned())
                    } else {
                        None
                    };
                    let payload = json!({"item": {
                    "id": selected.get(), "name": name.get().trim().to_owned(),
                    "kind": kind.get(), "scope": scope_value, "profile_id": profile_value,
                    "source": source.get(), "format_version": 1, "definition": def
                    }});
                    local_msg.set(String::new());
                    send("save", payload, None);
                }
                Err(_) => local_msg.set(tr("enhance.ui.definition_invalid").to_owned()),
            }
        });
        form.child(
            view()
                .flex_row()
                .flex_wrap()
                .gap_2()
                .child(action(
                    clashlite::i18n::t().common.cancel,
                    true,
                    move || editing.set(false),
                ))
                .child(save_btn),
        )
        .into_element()
    });
    let editor = card(
        view()
            .flex_col()
            .gap_2()
            .child(new_buttons)
            .child(editor_form),
    );

    let preview_view = dynamic(move || {
        let snap = snapshot();
        let p = snap.get("preview").cloned().unwrap_or(Value::Null);
        let mut col =
            view()
                .flex_col()
                .gap_2()
                .child(section_header(tr("enhance.ui.preview"), None, None));
        let status = p["status"].as_str().unwrap_or("");
        let pending_busy = matches!(status, "running" | "cancelling");
        let service = clashlite::session::status();
        let cards = &service.library.cards;
        let normal: Vec<(String, String, bool)> = service
            .library
            .cards
            .iter()
            .filter(|c| {
                !c.draft
                    .as_ref()
                    .is_some_and(|(key, _)| key.starts_with("enhanced:"))
            })
            .map(|c| (c.id.to_string(), c.name.clone(), c.active))
            .collect();
        let selected_source = preview_source_id.get();
        let selected_valid =
            selected_source.is_empty() || normal.iter().any(|(id, _, _)| id == &selected_source);
        let active_normal = normal
            .iter()
            .find(|(_, _, active)| *active)
            .map(|(id, _, _)| id.clone());
        let active_applied_source = cards
            .iter()
            .find(|c| c.active)
            .and_then(|c| c.draft.as_ref())
            .and_then(|(key, _)| key.strip_prefix("enhanced:"))
            .map(|profile| source_id_from_profile(profile).to_owned());
        let available =
            preview_available(&selected_source, selected_valid, active_normal.as_deref());
        let target = preview_target(
            &selected_source,
            active_normal.as_deref(),
            active_applied_source.as_deref(),
        );
        let belongs = preview_belongs(&p, target.as_deref(), available);
        let revision = snap["revision"].as_u64().unwrap_or(0);
        let pending_current = belongs && preview_current(&p, revision);
        col = col.child(text(tr("enhance.ui.preview_source")).text_size(px(TEXT_BODY)));
        let mut source_segments = vec![
            segment_button(
                tr("enhance.ui.preview_global"),
                selected_source.is_empty(),
                true,
                move || {
                    preview_source_id.set(String::new());
                    preview_source_name.set(String::new());
                    publishing.set(false);
                },
            )
            .into_element(),
        ];
        for (id, card_name, _) in normal {
            let chosen = selected_source == id;
            let pick_id = id.clone();
            let pick_name = card_name.clone();
            source_segments.push(
                segment_button(&card_name, chosen, true, move || {
                    preview_source_id.set(pick_id.clone());
                    preview_source_name.set(pick_name.clone());
                    publishing.set(false);
                })
                .into_element(),
            );
        }
        col = col.child(view().flex_row().child(segmented_bar(source_segments)));
        if !selected_valid {
            col = col.child(
                text(tr("enhance.ui.preview_source_missing"))
                    .text_size(px(TEXT_SMALL))
                    .text_color(warn_color()),
            );
        } else if !selected_source.is_empty() {
            col = col.child(
                text(format!(
                    "{}: {}",
                    tr("enhance.ui.preview_selected"),
                    preview_source_name.get()
                ))
                .text_size(px(TEXT_SMALL))
                .text_color(muted()),
            );
        } else if active_normal.is_none() {
            col = col
                .child(
                    text(tr("enhance.ui.preview_no_source"))
                        .text_size(px(TEXT_SMALL))
                        .text_color(warn_color()),
                )
                .child(view().flex_row().child(action(
                    clashlite::i18n::t().studio.open_files,
                    true,
                    open,
                )));
        }
        col = col.child(view().flex_row().flex_wrap().gap_2().child(primary_action(
            tr("enhance.ui.preview_current"),
            !pending_busy && available,
            move || {
                let id = preview_source_id.get();
                let name = preview_source_name.get();
                publishing.set(false);
                if id.is_empty() {
                    send("preview_native", json!({}), None);
                } else {
                    send(
                        "preview_native",
                        json!({"id": id.parse::<u64>().ok(), "name": name}),
                        None,
                    );
                }
            },
        )));
        if let Some(stale) = snap
            .get("stale_applied")
            .filter(|stale| !stale.is_null())
            .filter(|stale| {
                target
                    .as_deref()
                    .is_some_and(|target| stale["profile_id"].as_str() == Some(target))
            })
        {
            col = col.child(
                text(tr("enhance.ui.applied_invalidated"))
                    .font_weight(crate::ui::components::weight_semibold())
                    .text_size(px(TEXT_SMALL))
                    .text_color(warn_color()),
            );
            col = col.child(
                text(format!(
                    "{}: {}",
                    tr("enhance.ui.tree_digest"),
                    stale["tree_digest"].as_str().unwrap_or("")
                ))
                .text_size(px(TEXT_CAPTION))
                .text_color(muted()),
            );
        }
        if belongs {
            col = col.child(
                text(format!(
                    "{}: {} · job {} · base rev {}",
                    tr("enhance.ui.status"),
                    status_name(status),
                    p["job_id"].as_u64().unwrap_or(0),
                    p["base_revision"].as_u64().unwrap_or(0)
                ))
                .text_size(px(TEXT_BODY)),
            );
            col = col.child(
                text(format!(
                    "{}: {}",
                    tr("enhance.ui.chain_digest"),
                    p["chain_digest"].as_str().unwrap_or("")
                ))
                .text_size(px(TEXT_CAPTION))
                .text_color(muted()),
            );
            if let Some(chain) = p["chain"].as_array() {
                for step in chain {
                    col = col.child(
                        text(format!(
                            "{}. {} [{}] · {}",
                            step["index"].as_u64().unwrap_or(0),
                            step["name"].as_str().unwrap_or(""),
                            step["kind"].as_str().unwrap_or(""),
                            clipped(step["digest"].as_str().unwrap_or(""), 16)
                        ))
                        .text_size(px(TEXT_SMALL)),
                    );
                }
            }
            if let Some(steps) = p["steps"].as_array() {
                for step in steps {
                    let step_status = step["status"].as_str().unwrap_or("");
                    let step_color = if step_status == "ok" {
                        mint()
                    } else {
                        warn_color()
                    };
                    col = col.child(
                        text(format!(
                            "{} {} · {} ms · {}",
                            status_name(step_status),
                            step["name"].as_str().unwrap_or(""),
                            step["duration_ms"].as_u64().unwrap_or(0),
                            clipped(step["output_digest"].as_str().unwrap_or(""), 16)
                        ))
                        .text_size(px(TEXT_SMALL))
                        .text_color(step_color),
                    );
                }
            }
            if let Some(diags) = p["diagnostics"].as_array() {
                for d in diags {
                    col = col.child(
                        text(diagnostic_text(d))
                            .text_size(px(TEXT_SMALL))
                            .text_color(warn_color()),
                    );
                }
            }
            if status == "ready" {
                col = col.child(
                    text(format!(
                        "{}: {}",
                        tr("enhance.ui.tree_digest"),
                        p["tree_digest"].as_str().unwrap_or("")
                    ))
                    .text_size(px(TEXT_CAPTION))
                    .text_color(muted()),
                );
                if let Some(diff) = p.get("diff").filter(|v| !v.is_null()) {
                    col = col.child(
                        text(tr("enhance.ui.diff"))
                            .font_weight(crate::ui::components::weight_semibold()),
                    );
                    col = col.child(text(clipped(&pretty(diff), 6000)).text_size(px(TEXT_SMALL)));
                }
            }
            if pending_current && status == "ready" {
                col = col.child(view().flex_row().child(primary_action(
                    tr("enhance.ui.apply"),
                    true,
                    move || {
                        publishing.set(false);
                        send("confirm", json!({}), None)
                    },
                )));
            }
            if status == "ready" && !pending_current {
                col = col.child(
                    text(tr("enhance.ui.preview_outdated"))
                        .text_size(px(TEXT_SMALL))
                        .text_color(warn_color()),
                );
            }
        }
        if pending_busy {
            if !belongs {
                col = col.child(
                    text(tr("enhance.ui.preview_other_running"))
                        .text_size(px(TEXT_SMALL))
                        .text_color(warn_color()),
                );
            }
            col = col.child(view().flex_row().child(action(
                tr("enhance.ui.cancel"),
                true,
                move || send("cancel", json!({}), None),
            )));
        }
        let applied = snap.get("last_applied").cloned().unwrap_or(Value::Null);
        let applied = if applied_belongs(&applied, target.as_deref()) {
            applied
        } else {
            Value::Null
        };
        if !applied.is_null() {
            let digest = applied["tree_digest"].as_str().unwrap_or("").to_owned();
            let profile_id = applied["enhanced"]["profile_id"].as_str().unwrap_or("");
            let draft_key = format!("enhanced:{profile_id}");
            let published = cards
                .iter()
                .any(|c| draft_is_published(&c.draft, &draft_key, &digest));
            col = col.child(
                text(tr("enhance.ui.applied_title"))
                    .font_weight(crate::ui::components::weight_semibold())
                    .text_size(px(TEXT_BODY)),
            );
            col = col.child(
                text(if published {
                    tr("enhance.ui.published_hint")
                } else {
                    tr("enhance.ui.confirmed_hint")
                })
                .text_size(px(TEXT_SMALL))
                .text_color(muted()),
            );
            if published {
                col = col.child(view().flex_row().child(primary_action(
                    tr("enhance.ui.published"),
                    false,
                    move || {},
                )));
            } else {
                let publish_digest = digest.clone();
                col = col.child(view().flex_row().child(primary_action(
                    tr("enhance.ui.publish_action"),
                    !service.library.busy && !pending_busy,
                    move || {
                        publishing.set(true);
                        send("activate", json!({"digest": publish_digest}), None);
                    },
                )));
            }
            if publishing.get() && service.library.busy {
                col = col.child(
                    text(tr("enhance.ui.publishing"))
                        .text_size(px(TEXT_SMALL))
                        .text_color(muted()),
                );
            } else if publishing.get()
                && let Some(Err(error)) = &service.library.result
            {
                col = col.child(
                    text(format!("{}: {error}", tr("enhance.ui.publish_failed")))
                        .text_size(px(TEXT_SMALL))
                        .text_color(warn_color()),
                );
            }
            col = col.child(
                text(format!("{}: {}", tr("enhance.ui.tree_digest"), digest))
                    .text_size(px(TEXT_CAPTION))
                    .text_color(muted()),
            );
            col = col.child(
                text(format!(
                    "{}: {}",
                    tr("enhance.ui.chain_digest"),
                    applied["chain_digest"].as_str().unwrap_or("")
                ))
                .text_size(px(TEXT_CAPTION))
                .text_color(muted()),
            );
        }
        col = col.child(view().flex_row().child(compact(
            tr("enhance.ui.candidate"),
            true,
            move || advanced.set(!advanced.get_untracked()),
        )));
        if !advanced.get() {
            return col.into_element();
        }
        col = col.child(
            text(tr("enhance.ui.candidate_hint"))
                .text_size(px(TEXT_SMALL))
                .text_color(muted()),
        );
        col = col.child(
            nsh_base::input()
                .multiline(true)
                .value(move || candidate.get())
                .on_change(move |v: &str| candidate.set(v.to_owned()))
                .placeholder(tr("enhance.ui.candidate_placeholder"))
                .w_full()
                .min_h(px(120.))
                .p_3()
                .rounded(px(CONTROL_RADIUS))
                .border_1()
                .border_color(edge())
                .bg(surface_alt())
                .text_size(px(TEXT_SMALL)),
        );
        col = col.child(view().flex_row().child(primary_action(
            tr("enhance.ui.run_preview"),
            !pending_busy,
            move || match serde_json::from_str::<Value>(&candidate.get()) {
                Ok(value) => {
                    let candidate_profile = value["profile_id"].as_str().map(str::to_owned);
                    if candidate_profile.is_none() {
                        local_msg.set(tr("enhance.ui.candidate_profile").to_owned());
                    } else {
                        local_msg.set(String::new());
                        publishing.set(false);
                        send(
                            "preview",
                            json!({"candidate": value}),
                            candidate_profile.as_deref(),
                        );
                    }
                }
                Err(_) => local_msg.set(tr("enhance.ui.candidate_invalid").to_owned()),
            },
        )));
        col.into_element()
    });

    view()
        .flex_col()
        .gap_3()
        .w_full()
        .child(header)
        .child(storage)
        .child(items_view)
        .child(editor)
        .child(card(preview_view))
        .into_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[component]
    fn TogglePreview() -> impl IntoElement {
        let visible = signal(true);
        view()
            .flex_col()
            .child(action("switch-panel", true, move || {
                visible.set(!visible.get_untracked())
            }))
            .child(dynamic(move || {
                if visible.get() {
                    panel(|| {})
                } else {
                    text("away").into_element()
                }
            }))
    }
    #[test]
    fn reopening_preserves_list_preview_and_undo() {
        let config = nsh_engine::EngineConfig {
            viewport: nsh_core::Size::new(px(840.), px(720.)),
            ui_sets: vec![crate::ui::widget_registry()],
            ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<TogglePreview>())
        };
        let mut app = nsh_testing::Headless::start(config).unwrap();
        for _ in 0..2 {
            app.wait_for(tr("enhance.ui.new_script")).unwrap();
            app.wait_for(tr("enhance.ui.items")).unwrap();
            app.wait_for(tr("enhance.ui.undo")).unwrap();
            app.wait_for(tr("enhance.ui.preview")).unwrap();
            app.press("switch-panel").unwrap();
            app.wait_for("away").unwrap();
            app.press("switch-panel").unwrap();
        }
    }

    #[test]
    fn templates_are_valid_owned_json_and_clipping_is_bounded() {
        let js = "function main(input) {\n  return input;\n}";
        assert_eq!(
            parse_definition("script", js).unwrap(),
            json!({"format":1,"source":js})
        );
        assert!(parse_definition("merge", js).is_err());
        for kind in ["merge", "script", "nodes"] {
            let value: Value = serde_json::from_str(&template(kind)).expect("template JSON");
            assert_eq!(value["format"], 1);
            assert!(!kind_name(kind).is_empty());
        }
        assert_eq!(clipped("abc", 3), "abc");
        assert_eq!(clipped("abcdef", 3), "abc…");
        assert_eq!(clipped("你好世界", 2), "你好…");
        assert_eq!(pretty(&json!({"a": 1})), "{\n  \"a\": 1\n}");
    }

    #[test]
    fn owned_poll_publishes_snapshots_and_uses_fast_delay_while_busy() {
        // Signals need an entered reactive runtime. A dedicated thread keeps
        // the thread-local UI signal from leaking into the other UI tests.
        std::thread::spawn(|| {
            let runtime = nsh_core::element::Runtime::default();
            let _entered = runtime.enter();
            let idle = json!({"revision": 1, "preview": null, "ui_test": true});
            assert!(refresh_ui_snapshot(idle.clone()));
            assert_eq!(snapshot(), idle);
            assert!(!refresh_ui_snapshot(idle.clone()));
            assert_eq!(poll_delay(&idle), Duration::from_millis(600));
            let running = json!({"revision": 2, "preview": {"status": "running"}});
            assert!(refresh_ui_snapshot(running.clone()));
            assert_eq!(snapshot(), running);
            assert_eq!(poll_delay(&running), Duration::from_millis(80));
            assert_eq!(
                poll_delay(&json!({"preview": {"status": "cancelling"}})),
                Duration::from_millis(80)
            );
            assert_eq!(
                poll_delay(&json!({"preview": {"status": "ready"}})),
                Duration::from_millis(600)
            );
        })
        .join()
        .expect("poll UI test thread");
    }

    #[test]
    fn diagnostics_and_statuses_take_localized_labels() {
        let with_line = diagnostic_text(
            &json!({"code": "enhance.script.timeout", "line": 7, "path": "/tree/proxies/0"}),
        );
        assert!(with_line.starts_with("enhance.script.timeout: "));
        assert!(with_line.contains("(line 7)"));
        assert!(with_line.contains("/tree/proxies/0"));
        assert_eq!(
            code_text("enhance.script.timeout"),
            tr("enhance.script.timeout")
        );
        assert!(!status_name("ok").is_empty());
        assert!(!status_name("failed").is_empty());
        assert!(!status_name("cancelled").is_empty());
    }

    #[test]
    fn clicked_source_crosses_the_panel_handoff_once() {
        let chosen = Some(("7".to_owned(), "Sub A".to_owned()));
        open(chosen.clone());
        assert_eq!(take_open_source(), chosen);
        assert_eq!(take_open_source(), None);
        open(None);
        assert_eq!(take_open_source(), None);
    }

    #[test]
    fn preview_and_confirmation_only_follow_their_selected_source() {
        assert_eq!(
            preview_target("", Some("1"), Some("2")).as_deref(),
            Some("native-1")
        );
        assert_eq!(
            preview_target("", None, Some("2")).as_deref(),
            Some("native-2")
        );
        assert_eq!(
            preview_target("3", Some("1"), Some("2")).as_deref(),
            Some("native-3")
        );
        assert_eq!(preview_target("", None, None), None);
        assert!(preview_available("3", true, None));
        assert!(!preview_available("", true, None));
        assert!(!preview_available("3", false, Some("1")));

        let ready = json!({
            "profile_id": "native-3",
            "base_revision": 4,
            "status": "ready"
        });
        assert!(preview_belongs(&ready, Some("native-3"), true));
        assert!(!preview_belongs(&ready, Some("native-1"), true));
        assert!(!preview_belongs(&ready, Some("native-3"), false));
        assert!(preview_current(&ready, 4));
        assert!(!preview_current(&ready, 5));
        let applied = json!({"enhanced": {"profile_id": "native-3"}});
        assert!(applied_belongs(&applied, Some("native-3")));
        assert!(!applied_belongs(&applied, Some("native-1")));
        assert!(!applied_belongs(&Value::Null, Some("native-3")));
    }

    #[test]
    fn published_copy_requires_both_key_and_digest_to_match() {
        let draft = Some(("enhanced:3".to_owned(), "digest".to_owned()));
        assert!(draft_is_published(&draft, "enhanced:3", "digest"));
        assert!(!draft_is_published(&draft, "enhanced:3", "newer"));
        assert!(!draft_is_published(&draft, "enhanced:4", "digest"));
        assert!(!draft_is_published(&None, "enhanced:3", "digest"));
    }
}
