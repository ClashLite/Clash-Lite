use super::groups_tab::replacement_selector;
use super::labeled_input;
use super::nodes_tab::{apply_bindings, protocol_fields_view, vstr};
use super::state::*;
use crate::ui::components::*;
use nsh_core::prelude::*;
use serde_json::{Value, json};

pub(super) fn rule_row(kind: &str, value: &str, target: &str) -> RuleRow {
    RuleRow {
        kind: signal(kind.to_owned()),
        value: signal(value.to_owned()),
        target: signal(target.to_owned()),
    }
}

pub(super) fn rule_drafts_from_value(value: &Value) -> Option<Vec<RuleDraft>> {
    let items = value.as_array()?;
    let mut drafts = Vec::with_capacity(items.len());
    for item in items {
        let kind = item.get("kind")?.as_str()?;
        let target = item.get("target")?.as_str()?;
        let value = item
            .get("value")
            .and_then(Value::as_str)
            .unwrap_or_default();
        drafts.push(RuleDraft {
            kind: kind.to_owned(),
            value: value.to_owned(),
            target: target.to_owned(),
        });
    }
    Some(drafts)
}

/// Prefer the display-name form so the structured editor never shows `n:`/`g:`
/// internal references to the user. Older snapshots fall back to the raw list.
pub(super) fn rule_drafts_from_profile(p: &Value) -> Vec<RuleDraft> {
    p.get("rules_editable")
        .or_else(|| p.get("rules"))
        .and_then(rule_drafts_from_value)
        .unwrap_or_default()
}

pub(super) fn rule_rows_from_drafts(drafts: Vec<RuleDraft>) -> Vec<RuleRow> {
    drafts
        .iter()
        .map(|d| rule_row(&d.kind, &d.value, &d.target))
        .collect()
}

pub(super) fn rule_drafts_from_rows(rows: &[RuleRow]) -> Vec<RuleDraft> {
    rows.iter()
        .map(|row| RuleDraft {
            kind: row.kind.get_untracked(),
            value: row.value.get_untracked(),
            target: row.target.get_untracked(),
        })
        .collect()
}

/// Serialize rows into the rule objects the backend already normalizes. MATCH
/// takes no match value, so anything typed there is dropped before sending.
pub(super) fn rules_value_from_drafts(drafts: &[RuleDraft]) -> Value {
    Value::Array(
        drafts
            .iter()
            .map(|draft| {
                let kind = draft.kind.trim().to_ascii_uppercase();
                let value = if kind == "MATCH" {
                    String::new()
                } else {
                    draft.value.trim().to_owned()
                };
                json!({"kind": kind, "value": value, "target": draft.target.trim()})
            })
            .collect(),
    )
}

pub(super) fn delay_tab(u: Ui, _snap: &Value, p: &Value) -> AnyElement {
    let mut box_ = view().flex_col().gap_3().w_full();
    box_ = box_.child(
        text(tr("delay.title"))
            .font_weight(crate::ui::components::weight_semibold())
            .text_size(px(TEXT_TITLE)),
    );
    let mut form = view()
        .flex_col()
        .gap_2()
        .p_3()
        .rounded(px(SUBCARD_RADIUS))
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
            .rounded(px(CONTROL_RADIUS))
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
            .font_weight(crate::ui::components::weight_semibold()),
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
            .font_weight(crate::ui::components::weight_semibold())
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
                .child(text(vstr(n, "name")).font_weight(crate::ui::components::weight_semibold()))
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

pub(super) fn bulk_tab(u: Ui, _snap: &Value, p: &Value) -> AnyElement {
    let mut box_ = view().flex_col().gap_3().w_full();
    box_ = box_.child(
        text(tr("bulk.title"))
            .font_weight(crate::ui::components::weight_semibold())
            .text_size(px(TEXT_TITLE)),
    );
    let mut form = view()
        .flex_col()
        .gap_2()
        .p_3()
        .rounded(px(SUBCARD_RADIUS))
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
            form = form.child(replacement_selector(
                tr("bulk.replacement"),
                u.bulk_replacement,
                p,
                None,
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

pub(super) fn local_tab(u: Ui, snap: &Value, p: &Value) -> AnyElement {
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
                    .font_weight(crate::ui::components::weight_semibold())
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
        .rounded(px(SUBCARD_RADIUS))
        .bg(surface())
        .border_1()
        .border_color(edge())
        .w_full();
    form = form
        .child(text(tr("local.add_title")).font_weight(crate::ui::components::weight_semibold()));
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
                switch_protocol(u, k.clone());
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
            .when(u.local_kind.get() != "direct", |row| {
                row.child(labeled_input(tr("local.server"), u.local_server, false))
                    .child(labeled_input(tr("local.port"), u.local_port, false))
            }),
    );
    let (fields_box, bindings) = protocol_fields_view(u, snap);
    form = form.child(fields_box);
    form = form.child(action(&tr("local.extra"), true, move || {
        u.advanced.set(!u.advanced.get_untracked())
    }));
    if u.advanced.get() {
        form = form.child(field(u.local_extra, ""));
        form = form.child(
            text(tr("local.extra_hint"))
                .text_size(px(TEXT_CAPTION))
                .text_color(muted()),
        );
    }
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
        if !apply_bindings(&mut node, &bindings, u.form_error) {
            return;
        }
        node["name"] = Value::String(name);
        node["type"] = Value::String(kind);
        let server = u.local_server.get_untracked().trim().to_owned();
        if !server.is_empty() {
            node["server"] = Value::String(server);
        }
        let port = u.local_port.get_untracked().trim().to_owned();
        if node["type"] != "direct" && !port.is_empty() {
            match port.parse::<u64>() {
                Ok(n) => node["port"] = json!(n),
                Err(_) => {
                    u.form_error
                        .set(format!("port: {}", tr("ui.number_invalid")));
                    return;
                }
            }
        }
        if node["type"] == "direct" {
            node.as_object_mut().unwrap().remove("port");
            node.as_object_mut().unwrap().remove("server");
        }
        u.pending_node
            .set(format!("{} · {}", vstr(&node, "name"), vstr(&node, "type")));
        preview_intent("local_add", json!({"node": node}));
    }));
    box_ = box_.child(form);
    // Local rules editor.
    let mut rules = view()
        .flex_col()
        .gap_2()
        .p_3()
        .rounded(px(SUBCARD_RADIUS))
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
        .font_weight(crate::ui::components::weight_semibold()),
    );
    rules = rules.child(
        text(tr("local.rules_hint"))
            .text_size(px(TEXT_CAPTION))
            .text_color(muted()),
    );
    if u.rules_advanced.get() {
        rules = rules.child(field(u.rules_text, ""));
        rules = rules.child(
            text(tr("local.rules_advanced_hint"))
                .text_size(px(TEXT_CAPTION))
                .text_color(muted()),
        );
    } else {
        let rows = u.rule_rows.get();
        if rows.is_empty() {
            rules = rules.child(text(tr("local.rules_empty")).text_color(muted()));
        }
        for (index, row) in rows.into_iter().enumerate() {
            let mut line = view()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap_2()
                .w_full();
            let kinds: Vec<nsh_base::SelectItem> =
                clashlite::features::nodes::localnode::RULE_KINDS
                    .iter()
                    .map(|k| nsh_base::SelectItem::new((*k).to_owned(), (*k).to_owned()))
                    .collect();
            let picker = dropdown(move || row.kind.get())
                .items(kinds)
                .value(move || Some(row.kind.get().into()))
                .on_change(move |v: &Option<SharedString>| {
                    let next: String = v.as_deref().unwrap_or_default().to_owned();
                    row.kind.set(next)
                });
            line = line
                .child(
                    view()
                        .flex_col()
                        .gap_1()
                        .child(
                            text(tr("local.rule_type"))
                                .text_size(px(TEXT_CAPTION))
                                .text_color(muted()),
                        )
                        .child(picker),
                )
                .child(labeled_input(tr("local.rule_value"), row.value, false))
                .child(labeled_input(tr("local.rule_target"), row.target, false))
                .child(compact(&tr("local.remove_rule"), true, move || {
                    let mut current = u.rule_rows.get_untracked();
                    if index < current.len() {
                        current.remove(index);
                        u.rule_rows.set(current);
                    }
                }));
            rules = rules.child(line);
        }
        rules = rules.child(
            text(tr("local.rules_target_hint"))
                .text_size(px(TEXT_CAPTION))
                .text_color(muted()),
        );
    }
    let mut buttons = view().flex_row().flex_wrap().gap_2().items_center();
    if !u.rules_advanced.get() {
        buttons = buttons.child(compact(&tr("local.add_rule"), true, move || {
            let mut current = u.rule_rows.get_untracked();
            current.push(rule_row("DOMAIN", "", ""));
            u.rule_rows.set(current);
        }));
    }
    let advanced_label = if u.rules_advanced.get() {
        tr("local.structured_rules")
    } else {
        tr("local.advanced_rules")
    };
    buttons = buttons.child(compact(&advanced_label, true, move || {
        let next = !u.rules_advanced.get_untracked();
        if next {
            // Carry the structured rows into the JSON editor so both views edit the same rules.
            let value =
                rules_value_from_drafts(&rule_drafts_from_rows(&u.rule_rows.get_untracked()));
            u.rules_text
                .set(serde_json::to_string_pretty(&value).unwrap_or_else(|_| "[]".into()));
        } else {
            let parsed = serde_json::from_str::<Value>(&u.rules_text.get_untracked()).ok();
            match parsed.as_ref().and_then(rule_drafts_from_value) {
                Some(drafts) => u.rule_rows.set(rule_rows_from_drafts(drafts)),
                None => {
                    u.form_error.set(tr("local.rules_json_invalid"));
                    return;
                }
            }
        }
        clear_error(u);
        u.rules_advanced.set(next);
    }));
    buttons = buttons.child(compact(&tr("local.load_rules"), true, move || {
        let s = clashlite::features::nodes::snapshot();
        let rs = active_id(&s)
            .and_then(|id| {
                s["profiles"].as_array().and_then(|a| {
                    a.iter()
                        .find(|p| p["profile_id"].as_str() == Some(id.as_str()))
                })
            })
            .map(rule_drafts_from_profile)
            .unwrap_or_default();
        let value = rules_value_from_drafts(&rs);
        u.rules_text
            .set(serde_json::to_string_pretty(&value).unwrap_or_else(|_| "[]".into()));
        u.rule_rows.set(rule_rows_from_drafts(rs));
        clear_error(u);
    }));
    buttons = buttons.child(primary_action(
        &tr("local.preview_rules"),
        true,
        move || {
            clear_error(u);
            let rules_value = if u.rules_advanced.get_untracked() {
                match parse_value(u, &u.rules_text.get_untracked(), "rules") {
                    Some(v) if v.is_array() => v,
                    _ => {
                        if u.form_error.get_untracked().is_empty() {
                            u.form_error.set(tr("ui.array_required"));
                        }
                        return;
                    }
                }
            } else {
                rules_value_from_drafts(&rule_drafts_from_rows(&u.rule_rows.get_untracked()))
            };
            preview_intent("rules_save", json!({"rules": rules_value}));
        },
    ));
    rules = rules.child(buttons);
    box_ = box_.child(rules);
    box_.into_element()
}

pub(super) fn history_tab(_u: Ui, snap: &Value, p: &Value) -> AnyElement {
    let mut box_ = view().flex_col().gap_3().w_full();
    box_ = box_.child(
        text(tr("ui.tab_history"))
            .font_weight(crate::ui::components::weight_semibold())
            .text_size(px(TEXT_TITLE)),
    );
    let mut info = view()
        .flex_col()
        .gap_1()
        .p_3()
        .rounded(px(SUBCARD_RADIUS))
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
        box_ = box_
            .child(text(tr("ui.providers")).font_weight(crate::ui::components::weight_semibold()));
        for provider in providers.iter().take(50) {
            box_ = box_.child(
                view()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(
                        text(vstr(provider, "name"))
                            .font_weight(crate::ui::components::weight_semibold()),
                    )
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
            .font_weight(crate::ui::components::weight_semibold()),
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
