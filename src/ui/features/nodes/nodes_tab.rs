use super::groups_tab::replacement_selector;
use super::labeled_input;
use super::state::*;
use crate::ui::components::*;
use nsh_core::prelude::*;
use serde_json::{Value, json};

pub(super) fn protocol_fields_view(u: Ui, snap: &Value) -> (AnyElement, Vec<ProtocolBinding>) {
    let mut box_ = view().flex_col().gap_2();
    let current = u.local_kind.get();
    let mut bindings = Vec::new();
    if let Some(fields) = snap["node_kinds"]
        .as_array()
        .and_then(|kinds| kinds.iter().find(|spec| spec["kind"] == current))
        .and_then(|spec| spec["fields"].as_array())
    {
        for (spec, input) in fields
            .iter()
            .filter(|f| !matches!(f["key"].as_str(), Some("server" | "port" | "name")))
            .zip(u.protocol_fields)
        {
            let key = vstr(spec, "key");
            let label = tr(&vstr(spec, "label_key"));
            let input_kind = vstr(spec, "input");
            let secret = spec["secret"] == true;
            if input_kind == "select" {
                let mut choices = view().flex_row().flex_wrap().gap_1();
                for option in spec["options"].as_array().into_iter().flatten() {
                    let value = option.as_str().unwrap_or_default().to_owned();
                    let selected = input.get() == value;
                    let v = value.clone();
                    choices = choices.child(segment_button(&value, selected, true, move || {
                        input.set(v.clone())
                    }));
                }
                box_ = box_.child(text(label)).child(choices);
            } else if input_kind == "bool" {
                let mut choices = view().flex_row().flex_wrap().gap_1();
                for (value, label) in [("true", tr("group.yes")), ("false", tr("group.no"))] {
                    let selected = input.get() == value;
                    let v = value.to_owned();
                    choices = choices.child(segment_button(&label, selected, true, move || {
                        input.set(v.clone())
                    }));
                }
                box_ = box_.child(text(label)).child(choices);
            } else {
                box_ = box_.child(labeled_input(label, input, secret));
            }
            bindings.push(ProtocolBinding {
                key,
                input: input_kind,
                secret,
                sig: input,
            });
        }
    }
    if bindings.iter().any(|b| b.secret) {
        box_ = box_.child(
            text(tr("ui.keep_secret_hint"))
                .text_size(px(TEXT_CAPTION))
                .text_color(muted()),
        );
    }
    (box_.into_element(), bindings)
}

pub(super) fn apply_bindings(
    node: &mut Value,
    bindings: &[ProtocolBinding],
    form_error: Signal<String>,
) -> bool {
    for binding in bindings {
        let raw = binding.sig.get_untracked();
        if raw.is_empty() {
            continue;
        }
        let value = match binding.input.as_str() {
            "bool" => Value::Bool(raw == "true"),
            "port" | "number" => match raw.trim().parse::<u64>() {
                Ok(n) => json!(n),
                Err(_) => {
                    form_error.set(format!("{}: {}", binding.key, tr("ui.number_invalid")));
                    return false;
                }
            },
            _ => Value::String(raw),
        };
        node[&binding.key] = value;
    }
    true
}

pub(super) fn kind_selector(snap: &Value, u: Ui) -> AnyElement {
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
    kinds.into_element()
}

pub(super) fn node_editor(u: Ui, snap: &Value) -> AnyElement {
    if u.edit_id.get().is_empty() {
        return view().into_element();
    }
    let display_name = u.local_name.get();
    let (fields_box, bindings) = protocol_fields_view(u, snap);
    view()
        .flex_col()
        .gap_2()
        .p_3()
        .rounded(px(SUBCARD_RADIUS))
        .bg(surface())
        .border_1()
        .border_color(accent())
        .w_full()
        .child(
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .child(
                    text(format!("{}: {}", tr("ui.edit_node"), display_name))
                        .font_weight(crate::ui::components::weight_semibold()),
                )
                .child(view().flex_1())
                .child(compact(&tr("group.cancel"), true, move || {
                    u.edit_id.set(String::new());
                    u.edit_patch.set(String::new());
                    reset_protocol(u);
                    u.local_name.set(String::new());
                    u.local_server.set(String::new());
                    u.local_port.set(String::new());
                    clear_error(u);
                })),
        )
        .child(
            text(tr("local.kind"))
                .text_size(px(TEXT_CAPTION))
                .text_color(muted()),
        )
        .child(kind_selector(snap, u))
        .child(labeled_input(tr("local.name"), u.local_name, false))
        .when(u.local_kind.get() != "direct", |row| {
            row.child(labeled_input(tr("local.server"), u.local_server, false))
                .child(labeled_input(tr("local.port"), u.local_port, false))
        })
        .child(fields_box)
        .child(action(&tr("local.extra"), true, move || {
            u.advanced.set(!u.advanced.get_untracked())
        }))
        .when(u.advanced.get(), |col| {
            col.child(field(u.local_extra, "")).child(
                text(tr("local.extra_hint"))
                    .text_size(px(TEXT_CAPTION))
                    .text_color(muted()),
            )
        })
        .child(
            view().flex_row().gap_2().child(
                primary_action(&tr("group.preview"), true, move || {
                    clear_error(u);
                    let raw_id = u.edit_id.get_untracked();
                    if raw_id.is_empty() {
                        return;
                    }
                    let name = u.local_name.get_untracked().trim().to_owned();
                    if name.is_empty() {
                        u.form_error.set(tr("err.node_name_empty"));
                        return;
                    }
                    let extra = match parse_value(u, &u.local_extra.get_untracked(), "extra") {
                        Some(v) if v.is_object() => v,
                        _ => {
                            if u.form_error.get_untracked().is_empty() {
                                u.form_error.set(tr("ui.object_required"));
                            }
                            return;
                        }
                    };
                    let kind = u.local_kind.get_untracked();
                    let mut patch = extra;
                    patch["name"] = Value::String(name);
                    patch["type"] = Value::String(kind.clone());
                    if !apply_bindings(&mut patch, &bindings, u.form_error) {
                        return;
                    }
                    let server = u.local_server.get_untracked().trim().to_owned();
                    if !server.is_empty() && kind != "direct" {
                        patch["server"] = Value::String(server);
                    }
                    let port = u.local_port.get_untracked().trim().to_owned();
                    if !port.is_empty() && kind != "direct" {
                        match port.parse::<u64>() {
                            Ok(n) => patch["port"] = json!(n),
                            Err(_) => {
                                u.form_error
                                    .set(format!("port: {}", tr("ui.number_invalid")));
                                return;
                            }
                        }
                    }
                    if kind == "direct" {
                        patch.as_object_mut().unwrap().remove("port");
                        patch.as_object_mut().unwrap().remove("server");
                    }
                    u.edit_patch.set(String::new());
                    preview_intent("local_edit", json!({"node_id": raw_id, "patch": patch}));
                })
                .into_element(),
            ),
        )
        .into_element()
}

pub(super) fn start_edit(u: Ui, node: &Value, snap: &Value) {
    reset_protocol(u);
    let name = node["name"].as_str().unwrap_or_default();
    let kind = node["kind"].as_str().unwrap_or_default();
    let fields = node["fields"].as_object();
    let text = |v: &Value| match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    };
    u.local_name.set(name.to_owned());
    u.local_kind.set(kind.to_owned());
    u.local_server.set(
        fields
            .and_then(|f| f.get("server"))
            .map(text)
            .unwrap_or_default(),
    );
    u.local_port.set(
        fields
            .and_then(|f| f.get("port"))
            .map(text)
            .unwrap_or_default(),
    );
    if let Some(specs) = snap["node_kinds"]
        .as_array()
        .and_then(|kinds| kinds.iter().find(|spec| spec["kind"] == kind))
        .and_then(|spec| spec["fields"].as_array())
    {
        for (spec, input) in specs
            .iter()
            .filter(|f| !matches!(f["key"].as_str(), Some("server" | "port" | "name")))
            .zip(u.protocol_fields)
        {
            if spec["secret"] == true {
                input.set(String::new());
            } else if let Some(v) = fields.and_then(|f| f.get(vstr(spec, "key").as_str())) {
                input.set(text(v));
            }
        }
    }
    u.edit_id
        .set(node["node_id"].as_str().unwrap_or_default().to_owned());
    u.edit_patch.set(String::new());
    clear_error(u);
}
pub(super) fn filtered_nodes(u: Ui, nodes: &[Value]) -> Vec<&Value> {
    let q = u.query.get().trim().to_lowercase();
    let region = u.region.get();
    let hide = u.hide_timeouts.get();
    let mut out: Vec<&Value> = nodes
        .iter()
        .filter(|n| {
            let rgn = n["region"].as_str().unwrap_or_default();
            let by_r = region.is_empty() || rgn == region;
            if !by_r {
                return false;
            }
            if hide {
                let delay_status = n["delay"]
                    .get("status")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                if delay_status == "timeout" {
                    return false;
                }
            }
            if q.is_empty() {
                return true;
            }
            let name = n["name"].as_str().unwrap_or_default();
            let kind = n["kind"].as_str().unwrap_or_default();
            let provider = n["provider"].as_str().unwrap_or_default();
            let server = n["fields"]
                .get("server")
                .and_then(Value::as_str)
                .unwrap_or_default();
            clashlite_common::contains_lowered(name, &q)
                || clashlite_common::contains_lowered(kind, &q)
                || clashlite_common::contains_lowered(rgn, &q)
                || clashlite_common::contains_lowered(provider, &q)
                || clashlite_common::contains_lowered(server, &q)
        })
        .collect();
    match u.sort.get().as_str() {
        "name" => out.sort_by_cached_key(|n| n["name"].as_str().unwrap_or_default().to_lowercase()),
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

pub(super) fn nodes_tab(u: Ui, snap: &Value, p: &Value) -> AnyElement {
    if needs_node(p) {
        return view()
            .flex_col()
            .gap_2()
            .child(text(clashlite::i18n::t().studio.load_hint))
            .child(primary_action(&tr("local.add_title"), true, move || {
                u.tab.set(4)
            }))
            .into_element();
    }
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
    box_ = box_.child(replacement_selector(
        tr("ui.delete_replacement"),
        u.node_replacement,
        p,
        None,
    ));
    if nodes.is_empty() {
        box_ = box_.child(text(tr("ui.empty_nodes")).text_color(muted()));
    }
    let shared_snap = std::rc::Rc::new(snap.clone());
    for (index, n) in list.iter().take(limit).enumerate() {
        let node_id = n["node_id"].as_str().unwrap_or_default().to_owned();
        let is_selected = selected.iter().any(|x| x == &node_id);
        let mut card_row = view()
            .flex_col()
            .gap_1()
            .p_3()
            .rounded(px(SUBCARD_RADIUS))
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
                .font_weight(crate::ui::components::weight_semibold()),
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
        let edit_snap = std::rc::Rc::clone(&shared_snap);
        let euid = u;
        top = top.child(compact(&tr("node.edit"), true, move || {
            start_edit(euid, &edit_node, &edit_snap);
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
        if !deleted {
            let nid_dup = node_id.clone();
            actions_row = actions_row.child(compact(&tr("node.duplicate"), true, move || {
                preview_intent("local_duplicate", json!({"node_id": nid_dup}));
            }));
        }
        actions_row = actions_row.child(compact(&tr("node.delete"), !deleted, move || {
            let mut payload = json!({"node_id": nid4});
            let rep = u.node_replacement.get_untracked().trim().to_owned();
            if !rep.is_empty() && rep != nid4 {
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

pub(super) fn node_kind_label(n: &Value) -> String {
    let kind = n["kind"].as_str().unwrap_or_default();
    let key = n["kind_label_key"].as_str().unwrap_or_default();
    let label = if key.is_empty() {
        format!("local.kind_{kind}")
    } else {
        key.to_owned()
    };
    tr(&label)
}
pub(super) fn delay_badge(n: &Value) -> AnyElement {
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

pub(super) fn vstr(v: &Value, key: &str) -> String {
    match v.get(key) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Null) | None => String::new(),
        Some(other) => other.to_string(),
    }
}
