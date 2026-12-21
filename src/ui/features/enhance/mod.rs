//! Enhance workbench panel: snapshot-driven editing, ordered preview, cancellation, confirm and undo.
use crate::features::common::{FeatureCommand, RequestEnvelope};
use crate::features::enhance::i18n::tr;
use crate::service::Message;
use crate::ui::components::{
    accent, action, card, danger_action, danger_soft, edge, field, mint, muted, primary_action,
    section_header, segment_button, surface_alt, tag, warn_color,
};
use nsh_core::prelude::*;
use serde_json::{Value, json};
use std::cell::Cell;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

static UI_REQUEST: AtomicU64 = AtomicU64::new(1);

thread_local! {
    // Reactive reads subscribe to this signal. The async script worker never
    // pushes into the view, so an owned timer publishes fresh snapshots while
    // the enhance panel is mounted.
    // The thread-local handle outlives any one mounted panel. Only polling
    // belongs to the panel and should stop when the user leaves the tab.
    static UI_SNAP: Signal<Value> = Owner::detached().run(|| signal(crate::features::enhance::snapshot()));
    static POLL_OWNER: Cell<Option<Owner>> = const { Cell::new(None) };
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
    let fresh = crate::features::enhance::snapshot();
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
    let snap = crate::features::enhance::snapshot();
    let revision = snap["revision"].as_u64().unwrap_or(0);
    let id = format!("enhance-ui-{}", UI_REQUEST.fetch_add(1, Ordering::Relaxed));
    let envelope = RequestEnvelope::new(id, profile_id.map(str::to_owned), revision);
    crate::session::send(Message::Feature(FeatureCommand::new(
        "enhance", action, envelope, payload,
    )));
    // Dispatch can complete synchronously; start the reactive path immediately
    // while the owned chain still covers the asynchronous worker result.
    refresh_ui_snapshot(crate::features::enhance::snapshot());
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
        _ => r#"{"format":1,"op":"rename","rename":{}}"#.to_owned(),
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

    let header = view()
        .gap_1()
        .child(
            text(tr("enhance.ui.title"))
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(px(18.)),
        )
        .child(
            text(tr("enhance.ui.subtitle"))
                .text_size(px(12.))
                .text_color(muted()),
        );

    let storage = dynamic(move || {
        let snap = snapshot();
        let mut col = view().flex_col().gap_2();
        let ok = snap["storage"]["ok"].as_bool().unwrap_or(true);
        if !ok {
            let code = snap["storage"]["error"].as_str().unwrap_or("");
            col = col.child(
                view().p_3().rounded(px(8.)).bg(danger_soft()).child(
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
                .text_size(px(12.))
                .text_color(muted()),
            );
            if let Some(diags) = last["diagnostics"].as_array() {
                for d in diags {
                    col = col.child(
                        text(diagnostic_text(d))
                            .text_size(px(12.))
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
                    .text_size(px(12.))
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
                .child(text(item_name.clone()).font_weight(FontWeight::SEMIBOLD))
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
                    .text_size(px(12.))
                    .text_color(muted()),
                )
                .child(
                    text(format!(
                        "{}: {}",
                        tr("enhance.ui.authorization_digest"),
                        digest.clone()
                    ))
                    .text_size(px(11.))
                    .text_color(muted()),
                );
            if let Some(issues) = item["issues"].as_array() {
                for issue in issues {
                    body = body.child(
                        text(diagnostic_text(issue))
                            .text_size(px(12.))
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
            let edit = action(tr("enhance.ui.edit"), true, move || {
                editing.set(true);
                selected.set(edit_id.clone());
                name.set(edit_name.clone());
                kind.set(edit_kind.clone());
                scope.set(edit_scope.clone());
                profile.set(edit_profile.clone());
                source.set(edit_source.clone());
                definition.set(edit_def.clone());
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
                        .text_size(px(12.))
                        .text_color(muted()),
                );
            }
            col = col.child(card(body));
        }
        col.into_element()
    });

    let editor_title = move || {
        view()
            .flex_row()
            .gap_2()
            .flex_wrap()
            .items_center()
            .child(text(tr("enhance.ui.editor")).font_weight(FontWeight::SEMIBOLD))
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
                .text_size(px(12.))
                .text_color(muted())
            }))
            .child(
                view()
                    .flex_row()
                    .gap_2()
                    .items_center()
                    .flex_wrap()
                    .child(text(tr("enhance.ui.name")).text_size(px(13.)))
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
                        let mut row = view()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .flex_wrap()
                            .child(segment_button(
                                tr("enhance.ui.scope.global"),
                                !local,
                                true,
                                move || scope.set("global".to_owned()),
                            ))
                            .child(segment_button(
                                tr("enhance.ui.scope.profile"),
                                local,
                                true,
                                move || scope.set("profile".to_owned()),
                            ));
                        if local {
                            let status = crate::session::status();
                            let mut found = false;
                            for c in &status.library.cards {
                                let key = format!("native-{}", c.id);
                                let active = profile.get() == key;
                                found |= active;
                                row = row.child(segment_button(&c.name, active, true, move || {
                                    profile.set(key.clone())
                                }));
                            }
                            if !found {
                                row = row
                                    .child(text(tr("enhance.ui.choose")).text_color(warn_color()));
                            }
                        }
                        row
                    })),
            )
            .child(dynamic(move || {
                text(if kind.get() == "script" {
                    "JavaScript"
                } else {
                    tr("enhance.ui.definition")
                })
                .text_size(px(13.))
            }))
            .child(
                nsh_base::input()
                    .multiline(true)
                    .value(move || definition.get())
                    .on_change(move |v: &str| definition.set(v.to_owned()))
                    .placeholder(tr("enhance.ui.definition_placeholder"))
                    .w_full()
                    .min_h(px(150.))
                    .p_3()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(edge())
                    .bg(surface_alt())
                    .text_size(px(12.)),
            )
            .child(dynamic(move || {
                if local_msg.get().is_empty() {
                    view().into_element()
                } else {
                    text(local_msg.get())
                        .text_size(px(12.))
                        .text_color(warn_color())
                        .into_element()
                }
            }))
            .child(action(tr("enhance.ui.save"), true, move || {
                if name.get().trim().is_empty() {
                    local_msg.set(tr("enhance.ui.need_name").to_owned());
                    return;
                }
                if scope.get() == "profile"
                    && !crate::session::status()
                        .library
                        .cards
                        .iter()
                        .any(|c| format!("native-{}", c.id) == profile.get())
                {
                    local_msg.set(tr("enhance.ui.choose").to_owned());
                    return;
                }
                match parse_definition(&kind.get(), &definition.get()) {
                    Ok(def) => {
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
            }));
        form.child(action(crate::i18n::t().common.cancel, true, move || {
            editing.set(false)
        }))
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
        let busy = matches!(status, "running" | "cancelling");
        let service = crate::session::status();
        let current = service
            .library
            .cards
            .iter()
            .find(|c| {
                c.active
                    && !c
                        .draft
                        .as_ref()
                        .is_some_and(|(key, _)| key.starts_with("enhanced:"))
            })
            .map(|c| c.id);
        if current.is_none() {
            col = col.child(action(crate::i18n::t().studio.open_files, true, open));
        }
        col = col.child(action(
            tr("enhance.ui.preview_current"),
            current.is_some() && !busy,
            move || send("preview_native", json!({"id":current}), None),
        ));
        if !p.is_null() {
            col = col.child(
                text(format!(
                    "{}: {} · job {} · base rev {}",
                    tr("enhance.ui.status"),
                    status_name(status),
                    p["job_id"].as_u64().unwrap_or(0),
                    p["base_revision"].as_u64().unwrap_or(0)
                ))
                .text_size(px(13.)),
            );
            col = col.child(
                text(format!(
                    "{}: {}",
                    tr("enhance.ui.chain_digest"),
                    p["chain_digest"].as_str().unwrap_or("")
                ))
                .text_size(px(11.))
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
                        .text_size(px(12.)),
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
                        .text_size(px(12.))
                        .text_color(step_color),
                    );
                }
            }
            if let Some(diags) = p["diagnostics"].as_array() {
                for d in diags {
                    col = col.child(
                        text(diagnostic_text(d))
                            .text_size(px(12.))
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
                    .text_size(px(11.))
                    .text_color(muted()),
                );
                if let Some(diff) = p.get("diff").filter(|v| !v.is_null()) {
                    col = col.child(text(tr("enhance.ui.diff")).font_weight(FontWeight::SEMIBOLD));
                    col = col.child(text(clipped(&pretty(diff), 6000)).text_size(px(12.)));
                }
            }
            if status == "ready" {
                col = col.child(primary_action(tr("enhance.ui.apply"), true, move || {
                    send("confirm", json!({}), None)
                }));
            }
            if busy {
                col = col.child(action(tr("enhance.ui.cancel"), true, move || {
                    send("cancel", json!({}), None)
                }));
            }
        }
        if let Some(applied) = snap.get("last_applied").filter(|value| !value.is_null()) {
            let digest = applied["tree_digest"].clone();
            col = col.child(primary_action(
                crate::i18n::t().studio.publish,
                !service.library.busy && !busy && p.is_null(),
                move || send("activate", json!({"digest":digest}), None),
            ));
            col = col.child(text(tr("enhance.ui.last_applied")).font_weight(FontWeight::SEMIBOLD));
            col = col.child(
                text(format!(
                    "{}: {}",
                    tr("enhance.ui.tree_digest"),
                    applied["tree_digest"].as_str().unwrap_or("")
                ))
                .text_size(px(11.))
                .text_color(muted()),
            );
            col = col.child(
                text(format!(
                    "{}: {}",
                    tr("enhance.ui.chain_digest"),
                    applied["chain_digest"].as_str().unwrap_or("")
                ))
                .text_size(px(11.))
                .text_color(muted()),
            );
        }
        col = col.child(segment_button(
            tr("enhance.ui.candidate"),
            advanced.get(),
            true,
            move || advanced.set(!advanced.get_untracked()),
        ));
        if !advanced.get() {
            return col.into_element();
        }
        col = col.child(
            text(tr("enhance.ui.candidate_hint"))
                .text_size(px(12.))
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
                .rounded(px(8.))
                .border_1()
                .border_color(edge())
                .bg(surface_alt())
                .text_size(px(12.)),
        );
        col = col.child(primary_action(
            tr("enhance.ui.run_preview"),
            !busy,
            move || match serde_json::from_str::<Value>(&candidate.get()) {
                Ok(value) => {
                    let candidate_profile = value["profile_id"].as_str().map(str::to_owned);
                    if candidate_profile.is_none() {
                        local_msg.set(tr("enhance.ui.candidate_profile").to_owned());
                    } else {
                        local_msg.set(String::new());
                        send(
                            "preview",
                            json!({"candidate": value}),
                            candidate_profile.as_deref(),
                        );
                    }
                }
                Err(_) => local_msg.set(tr("enhance.ui.candidate_invalid").to_owned()),
            },
        ));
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
}
