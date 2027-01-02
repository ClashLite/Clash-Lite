use super::labeled_input;
use super::nodes_tab::vstr;
use super::state::*;
use crate::ui::components::*;
use nsh_core::prelude::*;
use serde_json::{Value, json};

pub(super) fn source_row(kind: &str, value: String) -> SourceRow {
    SourceRow {
        kind: signal(kind.to_owned()),
        value: signal(value),
    }
}

pub(super) fn display_member_ref(p: &Value, raw: &str) -> String {
    let raw = raw.trim();
    if let Some(id) = raw.strip_prefix("n:") {
        return p["nodes"]
            .as_array()
            .and_then(|nodes| nodes.iter().find(|n| n["node_id"].as_str() == Some(id)))
            .and_then(|n| n["name"].as_str())
            .map(str::to_owned)
            .unwrap_or_else(|| raw.to_owned());
    }
    raw.strip_prefix("g:")
        .or_else(|| raw.strip_prefix("b:"))
        .unwrap_or(raw)
        .to_owned()
}

pub(super) fn source_rows_from(p: &Value, def: &Value, key: &str) -> Vec<SourceRow> {
    def.get(key)
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    let kind = item["kind"].as_str()?;
                    let value = match kind {
                        "hand" => item["members"]
                            .as_array()?
                            .iter()
                            .filter_map(Value::as_str)
                            .map(|raw| display_member_ref(p, raw))
                            .collect::<Vec<_>>()
                            .join(", "),
                        "region" => item["region"].as_str()?.to_owned(),
                        "keyword" => item["keyword"].as_str()?.to_owned(),
                        "regex" => item["pattern"].as_str()?.to_owned(),
                        "providers" => item["names"]
                            .as_array()?
                            .iter()
                            .filter_map(Value::as_str)
                            .collect::<Vec<_>>()
                            .join(", "),
                        _ => return None,
                    };
                    Some(source_row(kind, value))
                })
                .collect()
        })
        .unwrap_or_default()
}

pub(super) fn build_source_rows(
    rows: Vec<SourceRow>,
    allow_hand: bool,
    section: &str,
) -> Result<Vec<Value>, String> {
    let mut out = Vec::new();
    for (index, row) in rows.iter().enumerate() {
        let kind = row.kind.get_untracked();
        let raw = row.value.get_untracked();
        let value = raw.trim();
        let source = match kind.as_str() {
            "hand" if allow_hand => {
                let members = source_terms(&raw);
                if members.is_empty() {
                    return Err(format!(
                        "{}: {section}[{index}] {}",
                        tr("group.sources"),
                        tr("err.source_value_required")
                    ));
                }
                json!({"kind": "hand", "members": members})
            }
            "region" if !value.is_empty() => json!({"kind": "region", "region": value}),
            "keyword" if !value.is_empty() => json!({"kind": "keyword", "keyword": value}),
            "regex" if !value.is_empty() => json!({"kind": "regex", "pattern": value}),
            "providers" => {
                let names = source_terms(&raw);
                if names.is_empty() {
                    return Err(format!(
                        "{}: {section}[{index}] {}",
                        tr("group.sources"),
                        tr("err.source_value_required")
                    ));
                }
                json!({"kind": "providers", "names": names})
            }
            _ => {
                return Err(format!(
                    "{}: {section}[{index}] {}",
                    tr("group.sources"),
                    tr("err.source_value_required")
                ));
            }
        };
        out.push(source);
    }
    Ok(out)
}

pub(super) fn remove_source_row(rows: Signal<Vec<SourceRow>>, index: usize) {
    let mut current = rows.get_untracked();
    if index < current.len() {
        current.remove(index);
        rows.set(current);
    }
}

pub(super) fn source_editor(
    rows_sig: Signal<Vec<SourceRow>>,
    allow_hand: bool,
    add_label: String,
) -> AnyElement {
    let mut box_ = view().flex_col().gap_2().w_full();
    let kinds: &[&str] = if allow_hand {
        &["hand", "region", "keyword", "regex", "providers"]
    } else {
        &["region", "keyword", "regex", "providers"]
    };
    let snapshot = rows_sig.get_untracked();
    for (index, row) in snapshot.iter().copied().enumerate() {
        let mut line = view()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap_1()
            .w_full();
        for kind in kinds {
            let k = (*kind).to_owned();
            let k2 = k.clone();
            line = line.child(segment_button(
                &tr(&format!("group.source_{}", kind.replace('-', "_"))),
                row.kind.get() == *kind,
                true,
                move || row.kind.set(k2.clone()),
            ));
        }
        line = line
            .child(view().flex_1().min_w(px(180.)).child(field(row.value, "")))
            .child(compact(&tr("group.remove"), true, move || {
                remove_source_row(rows_sig, index);
            }));
        box_ = box_.child(line);
        let hint_kind = row.kind.get();
        let hint_key = if hint_kind == "providers" {
            "group.source_help_providers".to_owned()
        } else {
            format!("group.source_help_{hint_kind}")
        };
        box_ = box_.child(
            text(tr(&hint_key))
                .text_size(px(TEXT_CAPTION))
                .text_color(muted()),
        );
    }
    box_ = box_.child(compact(&add_label, true, move || {
        let mut current = rows_sig.get_untracked();
        let first = if allow_hand { "hand" } else { "region" };
        current.push(source_row(first, String::new()));
        rows_sig.set(current);
    }));
    box_.into_element()
}

pub(super) fn replacement_selector(
    label: String,
    sig: Signal<String>,
    p: &Value,
    exclude: Option<&str>,
) -> AnyElement {
    let selected_id = sig.get();
    let selected_name = p["nodes"]
        .as_array()
        .and_then(|nodes| {
            nodes
                .iter()
                .find(|n| n["node_id"].as_str() == Some(selected_id.as_str()))
        })
        .and_then(|n| n["name"].as_str())
        .unwrap_or("")
        .to_owned();
    let box_ = view().flex_col().gap_1().w_full().child(
        text(format!(
            "{label}: {}",
            if selected_name.is_empty() {
                tr("ui.preview_none")
            } else {
                selected_name
            }
        ))
        .text_size(px(TEXT_CAPTION))
        .text_color(muted()),
    );
    let mut row = view().flex_row().flex_wrap().gap_1().w_full();
    for n in p["nodes"].as_array().into_iter().flatten() {
        let id = vstr(n, "node_id");
        let valid = !id.is_empty()
            && n["present"].as_bool().unwrap_or(true)
            && !n["deleted"].as_bool().unwrap_or(false)
            && !n["disabled"].as_bool().unwrap_or(false)
            && n["active"].as_bool().unwrap_or(true);
        if !valid || exclude == Some(id.as_str()) {
            continue;
        }
        let pick = id.clone();
        row = row.child(compact(
            &format!(
                "{}{}",
                if selected_id == id { "✓ " } else { "" },
                vstr(n, "name")
            ),
            true,
            move || {
                if sig.get_untracked() == pick {
                    sig.set(String::new());
                } else {
                    sig.set(pick.clone());
                }
            },
        ));
    }
    box_.child(row).into_element()
}

pub(super) fn load_group_form(u: Ui, def: &Value, p: &Value) {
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
    u.group_sources_rows
        .set(source_rows_from(p, def, "sources"));
    u.group_excludes_rows
        .set(source_rows_from(p, def, "excludes"));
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
pub(super) fn open_new_group(u: Ui) {
    u.group_original.set(String::new());
    u.group_name.set(String::new());
    u.group_kind.set("select".into());
    u.group_sources.set("[]".into());
    u.group_excludes.set("[]".into());
    u.group_sources_rows.set(Vec::new());
    u.group_excludes_rows.set(Vec::new());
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
pub(super) fn save_group_form(u: Ui) {
    clear_error(u);
    let name = u.group_name.get_untracked().trim().to_owned();
    if name.is_empty() {
        u.form_error.set(tr("err.group_name_empty"));
        return;
    }
    let sources = match build_source_rows(u.group_sources_rows.get_untracked(), true, "sources") {
        Ok(rows) => rows,
        Err(message) => {
            u.form_error.set(message);
            return;
        }
    };
    let excludes = match build_source_rows(u.group_excludes_rows.get_untracked(), false, "excludes")
    {
        Ok(rows) => rows,
        Err(message) => {
            u.form_error.set(message);
            return;
        }
    };
    let kind = u.group_kind.get_untracked();
    let mut group = json!({"name": name, "type": kind, "sources": sources, "excludes": excludes});
    let url = u.group_url.get_untracked().trim().to_owned();
    if group_field_applicable(&kind, "url") && !url.is_empty() {
        group["url"] = Value::String(url);
    }
    for (key, raw) in [
        ("interval", u.group_interval.get_untracked()),
        ("tolerance", u.group_tolerance.get_untracked()),
    ] {
        if !group_field_applicable(&kind, key) {
            continue;
        }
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
    if group_field_applicable(&kind, "strategy") && !strategy.is_empty() {
        group["strategy"] = Value::String(strategy);
    }
    let original = u.group_original.get_untracked();
    let mut payload = json!({"group": group});
    if !original.trim().is_empty() {
        payload["old_name"] = Value::String(original);
    }
    preview_intent("group_save", payload);
}
/// The backend drops fields that the selected group kind does not use. The form mirrors
/// that capability table so a value typed before switching kinds is neither shown nor sent.
pub(super) fn group_field_applicable(kind: &str, field: &str) -> bool {
    clashlite::features::nodes::group::capabilities(kind)
        .iter()
        .any(|c| c.field == field && c.applicable)
}
pub(super) fn groups_tab(u: Ui, _snap: &Value, p: &Value) -> AnyElement {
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
            .font_weight(crate::ui::components::weight_semibold())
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
            .rounded(px(SUBCARD_RADIUS))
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
                .font_weight(crate::ui::components::weight_semibold()),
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
                        text(tr("group.sources"))
                            .text_size(px(TEXT_CAPTION))
                            .text_color(muted()),
                    )
                    .child(source_editor(
                        u.group_sources_rows,
                        true,
                        tr("group.add_source"),
                    )),
            )
            .child(
                view()
                    .flex_col()
                    .gap_1()
                    .child(
                        text(tr("group.excludes"))
                            .text_size(px(TEXT_CAPTION))
                            .text_color(muted()),
                    )
                    .child(source_editor(
                        u.group_excludes_rows,
                        false,
                        tr("group.add_exclude"),
                    )),
            );
        {
            let mut fields = view().flex_row().flex_wrap().gap_2();
            for (field, sig, label) in [
                ("url", u.group_url, "group.field_url"),
                ("interval", u.group_interval, "group.field_interval"),
                ("tolerance", u.group_tolerance, "group.field_tolerance"),
                ("strategy", u.group_strategy, "group.field_strategy"),
            ] {
                if group_field_applicable(&u.group_kind.get(), field) {
                    fields = fields.child(labeled_input(tr(label), sig, false));
                }
            }
            form = form.child(fields);
        }
        form = form.child(view().flex_row().gap_2().child(primary_action(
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
            .rounded(px(SUBCARD_RADIUS))
            .bg(surface())
            .border_1()
            .border_color(if expanded { accent() } else { edge() })
            .w_full();
        let selectable = kind == "select";
        let mut top = view().flex_row().flex_wrap().items_center().gap_2();
        top = top.child(text(name.clone()).font_weight(crate::ui::components::weight_semibold()));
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
        if let Some(sel) = selection.filter(|_| selectable) {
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
        let p_load = p.clone();
        top = top.child(compact(&tr("group.edit"), true, move || {
            load_group_form(u, &dclone, &p_load);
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
        let n_dup = name.clone();
        top = top.child(compact(&tr("group.duplicate"), true, move || {
            clear_error(u);
            preview_intent("group_duplicate", json!({"name": n_dup}));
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
        if let Some(sel) = selection.filter(|_| selectable) {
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
                        || clashlite_common::contains_lowered(
                            m["name"].as_str().unwrap_or_default(),
                            &mq,
                        )
                        || clashlite_common::contains_lowered(
                            m["member_id"].as_str().unwrap_or_default(),
                            &mq,
                        )
                        || clashlite_common::contains_lowered(
                            m["kind"].as_str().unwrap_or_default(),
                            &mq,
                        )
                        || clashlite_common::contains_lowered(
                            m["region"].as_str().unwrap_or_default(),
                            &mq,
                        )
                        || clashlite_common::contains_lowered(
                            m["provider"].as_str().unwrap_or_default(),
                            &mq,
                        )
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
                if selectable {
                    mem_box = mem_box.child(segment_button(&label, active, true, move || {
                        clear_error(u);
                        send("selection_save", json!({"group": gname, "member_id": pid}));
                    }));
                } else {
                    mem_box = mem_box.child(
                        text(if active {
                            format!("✓ {label}")
                        } else {
                            label
                        })
                        .text_size(px(TEXT_SMALL))
                        .text_color(muted()),
                    );
                }
            }
            if !selectable {
                mem_box = mem_box.child(
                    text(tr("group.auto_selection_hint"))
                        .text_size(px(TEXT_CAPTION))
                        .text_color(muted()),
                );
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
