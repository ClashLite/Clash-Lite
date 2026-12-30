//! Advanced feature editors (CPUI counterpart of `src/ui/features/`):
//! Enhance, Network (advanced DNS/TUN), Nodes workshop and Migration.
//! Every subsystem is snapshot-driven and writes through the same
//! `Message::Feature(FeatureCommand)` intents the NSH frontend sends;
//! destructive nodes/migration operations use the backend preview
//! transactions exactly like NSH. Page-local drafts live in thread-local
//! state in this module (the shell owns no per-page slot).

use crate::ui_cpui::CpuiApp;
use crate::ui_cpui::components as c;
use crate::ui_cpui::theme::Palette;
use crate::ui_cpui::toast::ToastLevel;
use crate::ui_shared::tokens;
use clashlite::features::common::{FeatureCommand, RequestEnvelope};
use clashlite::i18n::{feature_format, feature_locales, feature_tr};
use clashlite::service::Message;
use cpui::{Sizing, Style, Ui};
use serde_json::{Value, json};
use std::cell::RefCell;

thread_local! {
    static STATE: RefCell<FeatState> = RefCell::new(FeatState::default());
}

#[derive(Default)]
struct FeatState {
    tab: usize,
    seq: u64,
    enhance: EnhanceState,
    network: NetworkState,
    nodes: NodesState,
    migration: MigrationState,
}

fn with_state<R>(f: impl FnOnce(&mut FeatState) -> R) -> R {
    STATE.with(|s| f(&mut s.borrow_mut()))
}

fn next_seq() -> u64 {
    with_state(|s| {
        s.seq += 1;
        s.seq
    })
}

fn loc(table: clashlite::i18n::FeatureTable, key: &str) -> &'static str {
    feature_tr(table, key).unwrap_or("")
}
fn enh(key: &str) -> &'static str {
    loc(feature_locales::ENHANCE, key)
}
fn net(key: &str) -> &'static str {
    loc(feature_locales::NETWORK, key)
}
fn nod(key: &str) -> &'static str {
    loc(feature_locales::NODES, key)
}
fn mig(key: &str) -> &'static str {
    loc(feature_locales::MIGRATION, key)
}
fn fmt(table: clashlite::i18n::FeatureTable, key: &str, args: &[(&str, &str)]) -> String {
    feature_format(loc(table, key), args)
}

fn send_feature(
    module: &str,
    action: &str,
    profile_id: Option<String>,
    revision: u64,
    payload: Value,
) -> String {
    let request_id = format!(
        "{module}-cpui-{}-{request_seq}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0),
        request_seq = next_seq()
    );
    let cmd = FeatureCommand::new(
        module,
        action,
        RequestEnvelope::new(request_id.clone(), profile_id, revision),
        payload,
    );
    clashlite::session::send(Message::Feature(cmd));
    request_id
}

// --- JSON snapshot helpers ---------------------------------------------------

fn get_str(v: &Value, key: &str) -> String {
    v.get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}
fn get_bool(v: &Value, key: &str) -> bool {
    v.get(key).and_then(Value::as_bool).unwrap_or(false)
}
fn get_u64(v: &Value, key: &str) -> u64 {
    v.get(key).and_then(Value::as_u64).unwrap_or(0)
}
fn get_arr<'a>(v: &'a Value, key: &str) -> &'a [Value] {
    v.get(key)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
}
fn rev_of(v: &Value) -> u64 {
    get_u64(v, "revision").max(get_u64(v, "global_revision"))
}
fn parse_lines(text: &str) -> Vec<String> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(str::to_owned)
        .collect()
}
fn lines_value(text: &str) -> Value {
    json!(parse_lines(text))
}

fn active_card(app: &CpuiApp) -> Option<(u64, String)> {
    app.status
        .library
        .cards
        .iter()
        .find(|c| c.active)
        .map(|c| (c.id, c.name.clone()))
}

/// Dialog kinds for the four feature editors, opened from their inline
/// entry rows (订阅扩展 / 高级 DNS 与 TUN / 自定义配置 / 备份与迁移).
pub const DIALOG_KINDS: [&str; 4] = [
    "feature-enhance",
    "feature-network",
    "feature-nodes",
    "feature-migration",
];

/// Opens the feature-editor overlay on `tab` (0 enhance, 1 network,
/// 2 nodes, 3 migration) from wherever the entry row lives.
pub fn open(app: &mut CpuiApp, tab: usize) {
    with_state(|s| s.tab = tab.min(3));
    app.drafts.open_dialog(DIALOG_KINDS[tab.min(3)]);
}

pub fn dialog_open(app: &CpuiApp) -> bool {
    DIALOG_KINDS.iter().any(|k| app.drafts.dialog_open(k))
}

/// Shell-level overlay (Wave 4): the Settings > Advanced tab keeps only
/// the NSH three sections; these editors live in a centered overlay that
/// the shell draws after the page, with the four-way segmented switcher
/// so every editor stays reachable from any entry point.
pub fn render_dialog(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette) {
    let strings = clashlite::i18n::t();
    let tab = std::cell::Cell::new(with_state(|s| s.tab));
    let mut close_clicked = false;
    let labels = [
        strings.studio.enhance_global,
        strings.studio.network,
        strings.studio.nodes,
        strings.studio.migration,
    ];
    c::overlay_panel_with_header(
        ui,
        pal,
        860.0,
        |ui| {
            ui.row()
                .w(Sizing::FILL)
                .gap(12.0)
                .items_center()
                .justify_between()
                .children(|ui| {
                    let mut current = tab.get();
                    if c::segmented_bar(
                        ui,
                        pal,
                        strings.settings.tab_advanced,
                        &mut current,
                        &labels,
                    ) {
                        tab.set(current);
                        with_state(|s| s.tab = current);
                    }
                    if c::close_button(ui, pal, strings.common.close) {
                        close_clicked = true;
                    }
                });
        },
        |ui| match tab.get() {
            0 => enhance::render(ui, app, pal),
            1 => network::render(ui, app, pal),
            2 => nodes::render(ui, app, pal),
            _ => migration::render(ui, app, pal),
        },
    );
    if close_clicked {
        app.drafts.close_dialog();
    }
}

/// Editor (modal) title: NSH `section_header` typography via
/// [`c::card_title`] (TEXT_TITLE SemiBold), never the framework heading.
fn heading(ui: &mut Ui<'_>, pal: &Palette, text: &str) {
    c::card_title(ui, pal, text);
}
fn hint(ui: &mut Ui<'_>, pal: &Palette, text: &str) {
    c::muted_caption(ui, pal, text);
}
fn field_label(ui: &mut Ui<'_>, pal: &Palette, text: &str) {
    c::row_label(ui, pal, text);
}

/// Centered empty-state line (NSH muted empty copy, zero clipped text):
/// full-width centered column so short hints never hug the left edge or
/// leave an awkward void inside a card.
fn empty_line(ui: &mut Ui<'_>, pal: &Palette, text: &str) {
    ui.container(
        Style::column()
            .w(Sizing::FILL)
            .gap(6.0)
            .items_center()
            .justify_center()
            .py(12.0)
            .px(16.0),
    )
    .children(|ui| {
        c::muted_caption(ui, pal, text);
    });
}

/// Centered empty card (NSH empty views): card title + muted description,
/// centered with breathing room instead of a left-aligned void.
fn empty_card(ui: &mut Ui<'_>, pal: &Palette, title: &str, desc: &str) {
    c::card(ui, pal, |ui| {
        ui.container(
            Style::column()
                .w(Sizing::FILL)
                .gap(6.0)
                .items_center()
                .justify_center()
                .py(20.0)
                .px(24.0),
        )
        .children(|ui| {
            c::card_title(ui, pal, title);
            c::muted_caption(ui, pal, desc);
        });
    });
}

// ============================ ENHANCE =======================================

#[derive(Default)]
struct EnhanceState {
    view: EnhanceView,
    // editor drafts
    edit_id: String,
    edit_kind: usize, // 0 rule(merge) 1 config(merge) 2 script 3 nodes
    scope_idx: usize,
    profile_idx: usize,
    name: String,
    rule_type_idx: usize,
    rule_value: String,
    rule_target: String,
    rule_position_idx: usize, // 0 prepend 1 append
    rule_no_resolve: bool,
    code_text: String,   // config definition JSON / script source
    nodes_op_idx: usize, // 0 rename 1 delete 2 dynamic
    nodes_old: String,
    nodes_new: String,
    nodes_names: String,
    nodes_include: String,
    nodes_exclude: String,
    nodes_pattern: String,
    nodes_replacement: String,
    error: String,
    confirm_delete: Option<String>,
    trust_review: Option<String>,
    new_menu: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum EnhanceView {
    #[default]
    List,
    Editor,
    Preview,
}

const RULE_TYPES: [&str; 9] = [
    "DOMAIN-SUFFIX",
    "DOMAIN",
    "DOMAIN-KEYWORD",
    "IP-CIDR",
    "IP-CIDR6",
    "PROCESS-NAME",
    "GEOIP",
    "GEOSITE",
    "RULE-SET",
];

mod enhance {
    use super::*;

    fn kind_of(item: &Value) -> usize {
        // Mirror NSH DisplayKind::of_item: script->2(code), nodes->3,
        // merge with single rule op->0 else config->1.
        match get_str(item, "kind").as_str() {
            "script" => 2,
            "nodes" => 3,
            _ => {
                let def = item.get("definition").cloned().unwrap_or(Value::Null);
                if parse_rule(&def).is_some() { 0 } else { 1 }
            }
        }
    }

    pub(super) fn parse_rule(def: &Value) -> Option<(String, String, bool)> {
        // Returns (rule_line, position, no_resolve) for a single prepend/append rules op.
        let ops = def.get("ops")?.as_array()?;
        if ops.len() != 1 {
            return None;
        }
        let op = &ops[0];
        let name = get_str(op, "op");
        if name != "prepend" && name != "append" {
            return None;
        }
        let path = op.get("path")?.as_array()?;
        if path.len() != 1 || path[0].as_str() != Some("rules") {
            return None;
        }
        let value = op.get("value")?.as_array()?;
        if value.len() != 1 {
            return None;
        }
        let line = value[0].as_str()?.to_owned();
        let no_resolve = line.ends_with(",no-resolve");
        Some((line, name, no_resolve))
    }

    pub(super) fn build_definition(st: &EnhanceState) -> Result<Value, String> {
        match st.edit_kind {
            0 => {
                let value = st.rule_value.trim();
                if value.is_empty() {
                    return Err(enh("enhance.ui.need_name").to_owned());
                }
                let ty = RULE_TYPES[st.rule_type_idx.min(RULE_TYPES.len() - 1)];
                let target = if st.rule_target.trim().is_empty() {
                    "PROXY"
                } else {
                    st.rule_target.trim()
                };
                let no_resolve = st.rule_no_resolve
                    && matches!(ty, "IP-CIDR" | "IP-CIDR6" | "GEOIP" | "RULE-SET");
                let suffix = if no_resolve { ",no-resolve" } else { "" };
                let line = format!("{ty},{value},{target}{suffix}");
                let op = if st.rule_position_idx == 1 {
                    "append"
                } else {
                    "prepend"
                };
                Ok(json!({"format":1,"ops":[{"op":op,"path":["rules"],"value":[line]}]}))
            }
            2 => Ok(json!({"format":1,"source": st.code_text})),
            3 => match st.nodes_op_idx {
                0 => {
                    let old = st.nodes_old.trim();
                    let new = st.nodes_new.trim();
                    if old.is_empty() || new.is_empty() || new.contains(',') {
                        return Err(enh("enhance.v4.nodes_invalid_new").to_owned());
                    }
                    Ok(json!({"format":1,"op":"rename","rename":{old:new}}))
                }
                1 => {
                    let names = parse_lines(&st.nodes_names);
                    if names.is_empty() {
                        return Err(enh("enhance.v4.nodes_none_selected").to_owned());
                    }
                    Ok(json!({"format":1,"op":"delete","names":names}))
                }
                _ => Ok(json!({
                    "format":1,"op":"dynamic",
                    "include":parse_lines(&st.nodes_include),
                    "exclude":parse_lines(&st.nodes_exclude),
                    "pattern":st.nodes_pattern,"replacement":st.nodes_replacement,
                    "action":"rename"
                })),
            },
            _ => {
                let v: Value =
                    serde_json::from_str(st.code_text.trim()).map_err(|e| format!("{e}"))?;
                if !v.is_object() {
                    return Err(enh("enhance.ui.definition_invalid").to_owned());
                }
                Ok(v)
            }
        }
    }

    fn backend_kind(edit_kind: usize) -> &'static str {
        match edit_kind {
            2 => "script",
            3 => "nodes",
            _ => "merge",
        }
    }

    fn open_new(st: &mut EnhanceState, kind: usize, scope_profile: bool) {
        st.edit_id.clear();
        st.edit_kind = kind;
        st.scope_idx = if scope_profile { 1 } else { 0 };
        st.name.clear();
        st.rule_type_idx = 0;
        st.rule_value.clear();
        st.rule_target.clear();
        st.rule_position_idx = 0;
        st.rule_no_resolve = false;
        st.code_text = match kind {
            2 => "function main(config) {\n  return config;\n}\n".into(),
            1 => "{\n  \"format\": 1,\n  \"ops\": [{\"op\": \"replace\", \"path\": [\"mode\"], \"value\": \"global\"}]\n}\n".into(),
            _ => String::new(),
        };
        st.nodes_op_idx = 0;
        st.nodes_old.clear();
        st.nodes_new.clear();
        st.nodes_names.clear();
        st.nodes_include.clear();
        st.nodes_exclude.clear();
        st.nodes_pattern.clear();
        st.nodes_replacement.clear();
        st.error.clear();
        st.view = EnhanceView::Editor;
        st.new_menu = false;
    }

    fn open_edit(st: &mut EnhanceState, item: &Value) {
        st.edit_id = get_str(item, "id");
        st.edit_kind = kind_of(item);
        st.scope_idx = if get_str(item, "scope") == "profile" {
            1
        } else {
            0
        };
        st.name = get_str(item, "name");
        let def = item.get("definition").cloned().unwrap_or(Value::Null);
        match st.edit_kind {
            0 => {
                if let Some((line, pos, nr)) = parse_rule(&def) {
                    let body = line.strip_suffix(",no-resolve").unwrap_or(&line);
                    let mut parts = body.splitn(3, ',');
                    let ty = parts.next().unwrap_or_default();
                    st.rule_type_idx = RULE_TYPES.iter().position(|t| *t == ty).unwrap_or(0);
                    st.rule_value = parts.next().unwrap_or_default().to_owned();
                    st.rule_target = parts.next().unwrap_or_default().to_owned();
                    st.rule_position_idx = if pos == "append" { 1 } else { 0 };
                    st.rule_no_resolve = nr;
                }
            }
            2 => {
                st.code_text = def
                    .get("source")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned();
            }
            3 => {
                let op = get_str(&def, "op");
                st.nodes_op_idx = match op.as_str() {
                    "delete" => 1,
                    "dynamic" => 2,
                    _ => 0,
                };
                if let Some(rename) = def.get("rename").and_then(Value::as_object)
                    && let Some((k, v)) = rename.iter().next()
                {
                    st.nodes_old = k.clone();
                    st.nodes_new = v.as_str().unwrap_or_default().to_owned();
                }
                if let Some(names) = def.get("names").and_then(Value::as_array) {
                    st.nodes_names = names
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect::<Vec<_>>()
                        .join("\n");
                }
                let lines = |k: &str| -> String {
                    def.get(k)
                        .and_then(Value::as_array)
                        .map(|a| {
                            a.iter()
                                .filter_map(Value::as_str)
                                .map(str::to_owned)
                                .collect::<Vec<_>>()
                                .join("\n")
                        })
                        .unwrap_or_default()
                };
                st.nodes_include = lines("include");
                st.nodes_exclude = lines("exclude");
                st.nodes_pattern = get_str(&def, "pattern");
                st.nodes_replacement = get_str(&def, "replacement");
            }
            _ => {
                st.code_text = serde_json::to_string_pretty(&def).unwrap_or_default();
            }
        }
        // profile choice by stored profile_id "native-{id}"
        let pid = item
            .get("profile_id")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if let Some(num) = pid.strip_prefix("native-") {
            st.profile_idx = num.parse::<usize>().unwrap_or(0).max(1);
            // resolved against cards at render; store raw numeric id in name field hack avoided:
            // keep the numeric id in profile_idx offset by card scan below via stored id string.
            st.error = pid.to_owned(); // temporary carrier, cleared before save validation
        } else {
            st.error.clear();
        }
        st.view = EnhanceView::Editor;
    }

    fn profile_options(app: &CpuiApp) -> Vec<(u64, String)> {
        app.status
            .library
            .cards
            .iter()
            .map(|card| (card.id, card.name.clone()))
            .collect()
    }

    pub(super) fn render(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette) {
        let snap = clashlite::features::enhance::snapshot();
        let revision = rev_of(&snap);
        let items: Vec<Value> = get_arr(&snap, "items").to_vec();
        let view = with_state(|s| s.enhance.view);
        heading(ui, pal, enh("enhance.v4.title"));
        hint(ui, pal, enh("enhance.v4.subtitle"));
        if let Some(storage) = snap.get("storage")
            && !get_bool(storage, "ok")
        {
            ui.text(get_str(storage, "error")).text_color(pal.danger);
            if c::action(ui, enh("enhance.ui.recover"), true) {
                send_feature(
                    "enhance",
                    "recover",
                    None,
                    revision,
                    json!({"confirm":true}),
                );
            }
        }
        match view {
            EnhanceView::Editor => render_editor(ui, app, pal, &snap, revision),
            EnhanceView::Preview => render_preview(ui, app, pal, &snap, revision),
            EnhanceView::List => render_list(ui, app, pal, &snap, revision, &items),
        }
    }

    fn render_list(
        ui: &mut Ui<'_>,
        app: &mut CpuiApp,
        pal: &Palette,
        snap: &Value,
        revision: u64,
        items: &[Value],
    ) {
        let strings = clashlite::i18n::t();
        // Trust review inline card.
        let trust_id = with_state(|s| s.enhance.trust_review.clone());
        if let Some(id) = trust_id
            && let Some(item) = items.iter().find(|i| get_str(i, "id") == id)
        {
            c::card(ui, pal, |ui| {
                c::section_label(ui, pal, enh("enhance.v4.review_trust"));
                c::row_label(ui, pal, &get_str(item, "name"));
                hint(ui, pal, &get_str(item, "digest"));
                if c::primary_action(ui, enh("enhance.v4.trust_and_enable"), true) {
                    send_feature(
                        "enhance",
                        "trust",
                        None,
                        revision,
                        json!({"id":id,"trusted":true}),
                    );
                    send_feature(
                        "enhance",
                        "set_enabled",
                        None,
                        revision,
                        json!({"id":id,"enabled":true}),
                    );
                    with_state(|s| s.enhance.trust_review = None);
                    app.notify(ToastLevel::Success, strings.common.saved);
                }
                if c::ghost_action(ui, strings.common.cancel, true) {
                    with_state(|s| s.enhance.trust_review = None);
                }
            });
        }
        let new_menu = with_state(|s| s.enhance.new_menu);
        if c::primary_action(ui, enh("enhance.v4.new_extension"), true) {
            with_state(|s| s.enhance.new_menu = !s.enhance.new_menu);
        }
        if new_menu {
            c::card(ui, pal, |ui| {
                for (kind, label_key) in [
                    (0usize, "enhance.v4.kind_rule"),
                    (3, "enhance.v4.kind_nodes"),
                    (1, "enhance.v4.kind_config"),
                    (2, "enhance.v4.kind_script"),
                ] {
                    if c::action(ui, enh(label_key), true) {
                        with_state(|s| open_new(&mut s.enhance, kind, false));
                    }
                }
            });
        }
        if items.is_empty() {
            empty_card(
                ui,
                pal,
                enh("enhance.v4.empty_title"),
                enh("enhance.v4.empty_desc"),
            );
        } else {
            c::card(ui, pal, |ui| {
                for (idx, item) in items.iter().enumerate() {
                    if idx > 0 {
                        c::divider(ui, pal);
                    }
                    let id = get_str(item, "id");
                    let name = get_str(item, "name");
                    let kind = kind_of(item);
                    let kind_label = enh(match kind {
                        0 => "enhance.v4.kind_rule",
                        2 => "enhance.v4.kind_script",
                        3 => "enhance.v4.kind_nodes",
                        _ => "enhance.v4.kind_config",
                    });
                    let trusted = get_bool(item, "trusted");
                    let mut enabled = get_bool(item, "enabled");
                    let issues: Vec<String> = get_arr(item, "issues")
                        .iter()
                        .map(|i| get_str(i, "message"))
                        .filter(|m| !m.is_empty())
                        .collect();
                    c::hover_fill_look(
                        ui.row()
                            .gap(8.0)
                            .px(8.0)
                            .mx(-8.0)
                            .py(4.0)
                            .rounded(tokens::CONTROL_RADIUS),
                        pal,
                    )
                    .children(|ui| {
                        ui.column().gap(2.0).children(|ui| {
                            c::row_label(ui, pal, &name);
                            hint(
                                ui,
                                pal,
                                &format!("{kind_label} · {}", get_str(item, "scope")),
                            );
                            ui.text(
                                if trusted {
                                    enh("enhance.v4.trusted")
                                } else {
                                    enh("enhance.ui.untrusted")
                                }
                                .to_owned(),
                            )
                            .text_size(tokens::TEXT_SMALL)
                            .text_color(if trusted {
                                pal.mint
                            } else {
                                pal.warn
                            });
                            for issue in &issues {
                                ui.text(issue.clone())
                                    .text_size(tokens::TEXT_SMALL)
                                    .text_color(pal.danger);
                            }
                        });
                        let was = enabled;
                        if c::toggle(ui, pal, &name, &mut enabled, trusted) && enabled != was {
                            if enabled && !trusted {
                                with_state(|s| s.enhance.trust_review = Some(id.clone()));
                            } else {
                                send_feature(
                                    "enhance",
                                    "set_enabled",
                                    None,
                                    revision,
                                    json!({"id":id,"enabled":enabled}),
                                );
                            }
                        }
                    });
                    ui.row().gap(6.0).children(|ui| {
                        if c::compact(ui, strings.common.edit, true) {
                            with_state(|s| open_edit(&mut s.enhance, item));
                        }
                        let trust_label = if trusted {
                            enh("enhance.v4.revoke_action")
                        } else {
                            enh("enhance.v4.review_trust")
                        };
                        if c::compact(ui, trust_label, true) {
                            if trusted {
                                send_feature(
                                    "enhance",
                                    "trust",
                                    None,
                                    revision,
                                    json!({"id":id,"trusted":false}),
                                );
                            } else {
                                with_state(|s| s.enhance.trust_review = Some(id.clone()));
                            }
                        }
                        if c::compact(ui, enh("enhance.v4.trust_and_enable"), true) {
                            // duplicate action below is a separate menu entry in NSH; reuse label via ui.duplicate
                            let _ = &id;
                        }
                        if c::compact(ui, enh("enhance.ui.duplicate"), true) {
                            send_feature("enhance", "duplicate", None, revision, json!({"id":id}));
                        }
                        if c::compact(ui, "↑", idx > 0) {
                            send_feature(
                                "enhance",
                                "move",
                                None,
                                revision,
                                json!({"id":id,"direction":"up"}),
                            );
                        }
                        if c::compact(ui, "↓", idx + 1 < items.len()) {
                            send_feature(
                                "enhance",
                                "move",
                                None,
                                revision,
                                json!({"id":id,"direction":"down"}),
                            );
                        }
                        if c::danger_action(ui, strings.common.remove, true) {
                            with_state(|s| s.enhance.confirm_delete = Some(id.clone()));
                        }
                    });
                    if with_state(|s| s.enhance.confirm_delete.as_deref() == Some(id.as_str())) {
                        ui.text(fmt(
                            feature_locales::ENHANCE,
                            "enhance.ui.delete_confirm",
                            &[("name", &name)],
                        ))
                        .text_color(pal.danger);
                        if c::ghost_action(ui, strings.common.cancel, true) {
                            with_state(|s| s.enhance.confirm_delete = None);
                        }
                        if c::danger_action(ui, strings.common.remove, true) {
                            send_feature("enhance", "delete", None, revision, json!({"id":id}));
                            with_state(|s| s.enhance.confirm_delete = None);
                            app.notify(ToastLevel::Success, strings.common.remove);
                        }
                    }
                }
            });
        }
        ui.row().gap(8.0).children(|ui| {
            if get_bool(snap, "can_undo") && c::action(ui, enh("enhance.ui.undo"), true) {
                send_feature("enhance", "undo", None, revision, json!({}));
            }
            if let Some((id, name)) = active_card(app)
                && c::action(ui, enh("enhance.v4.preview_btn"), true)
            {
                send_feature(
                    "enhance",
                    "preview_native",
                    Some(format!("native-{id}")),
                    revision,
                    json!({"id":id,"name":name}),
                );
                with_state(|s| s.enhance.view = EnhanceView::Preview);
            }
            if c::action(ui, enh("enhance.v4.preview_all"), true) {
                send_feature("enhance", "precheck_all_native", None, revision, json!({}));
                with_state(|s| s.enhance.view = EnhanceView::Preview);
            }
        });
        if let Some(last) = snap.get("last_precheck") {
            for r in get_arr(last, "results") {
                hint(
                    ui,
                    pal,
                    &format!("{}: {}", get_str(r, "name"), get_str(r, "status")),
                );
            }
        }
    }

    fn render_editor(
        ui: &mut Ui<'_>,
        app: &mut CpuiApp,
        pal: &Palette,
        snap: &Value,
        revision: u64,
    ) {
        let strings = clashlite::i18n::t();
        let cards = profile_options(app);
        // Pull drafts out for field binding.
        let mut name = with_state(|s| s.enhance.name.clone());
        let mut kind_idx = with_state(|s| s.enhance.edit_kind);
        let mut scope_idx = with_state(|s| s.enhance.scope_idx);
        let mut profile_idx =
            with_state(|s| s.enhance.profile_idx.min(cards.len().saturating_sub(1)));
        let mut rule_type_idx = with_state(|s| s.enhance.rule_type_idx);
        let mut rule_value = with_state(|s| s.enhance.rule_value.clone());
        let mut rule_target = with_state(|s| s.enhance.rule_target.clone());
        let mut rule_pos = with_state(|s| s.enhance.rule_position_idx);
        let mut no_resolve = with_state(|s| s.enhance.rule_no_resolve);
        let mut code_text = with_state(|s| s.enhance.code_text.clone());
        let mut nodes_op = with_state(|s| s.enhance.nodes_op_idx);
        let mut n_old = with_state(|s| s.enhance.nodes_old.clone());
        let mut n_new = with_state(|s| s.enhance.nodes_new.clone());
        let mut n_names = with_state(|s| s.enhance.nodes_names.clone());
        let mut n_inc = with_state(|s| s.enhance.nodes_include.clone());
        let mut n_exc = with_state(|s| s.enhance.nodes_exclude.clone());
        let mut n_pat = with_state(|s| s.enhance.nodes_pattern.clone());
        let mut n_rep = with_state(|s| s.enhance.nodes_replacement.clone());
        let error = with_state(|s| s.enhance.error.clone());
        // error may carry the stored profile id carrier from open_edit; only
        // show it when it is not a native-... carrier.
        let show_error = !error.is_empty() && !error.starts_with("native-");

        c::card(ui, pal, |ui| {
            c::card_title(ui, pal, enh("enhance.v4.new_extension"));
            field_label(ui, pal, enh("enhance.ui.name"));
            c::field(
                ui,
                pal,
                &mut name,
                enh("enhance.ui.name_placeholder"),
                false,
            );
            field_label(ui, pal, enh("enhance.ui.kind_label"));
            let kind_labels = [
                enh("enhance.v4.kind_rule"),
                enh("enhance.v4.kind_config"),
                enh("enhance.v4.kind_script"),
                enh("enhance.v4.kind_nodes"),
            ];
            c::segmented_bar(
                ui,
                pal,
                enh("enhance.ui.kind_label"),
                &mut kind_idx,
                &kind_labels,
            );
            field_label(ui, pal, enh("enhance.ui.scope_label"));
            let scopes = [
                enh("enhance.ui.scope.global"),
                enh("enhance.ui.scope.profile"),
            ];
            c::segmented_bar(
                ui,
                pal,
                enh("enhance.ui.scope_label"),
                &mut scope_idx,
                &scopes,
            );
            if scope_idx == 1 {
                if cards.is_empty() {
                    hint(ui, pal, enh("enhance.ui.choose"));
                } else {
                    let opts: Vec<(usize, String)> = cards
                        .iter()
                        .enumerate()
                        .map(|(i, (id, n))| (i, format!("{n} ({id})")))
                        .collect();
                    let mut sel = profile_idx;
                    if c::dropdown(ui, pal, enh("enhance.ui.profile_id"), &mut sel, &opts) {
                        profile_idx = sel;
                    }
                }
            }
            match kind_idx {
                0 => {
                    field_label(ui, pal, "Type");
                    let mut sel = rule_type_idx;
                    let opts: Vec<(usize, String)> = RULE_TYPES
                        .iter()
                        .enumerate()
                        .map(|(i, t)| (i, (*t).to_owned()))
                        .collect();
                    if c::dropdown(ui, pal, "Type", &mut sel, &opts) {
                        rule_type_idx = sel;
                    }
                    field_label(ui, pal, enh("enhance.ui.name"));
                    c::field(ui, pal, &mut rule_value, "example.com", false);
                    c::field(ui, pal, &mut rule_target, "PROXY", false);
                    let pos = [
                        enh("enhance.v4.rule_position_prepend"),
                        enh("enhance.v4.rule_position_append"),
                    ];
                    c::segmented_bar(ui, pal, "position", &mut rule_pos, &pos);
                    ui.row().gap(8.0).items_center().children(|ui| {
                        c::toggle(ui, pal, enh("enhance.v4.no_resolve"), &mut no_resolve, true);
                        c::row_label(ui, pal, enh("enhance.v4.no_resolve"));
                    });
                }
                3 => {
                    let ops = [
                        enh("enhance.v4.nodes_op_rename"),
                        enh("enhance.v4.nodes_op_delete"),
                        enh("enhance.v4.nodes_op_dynamic"),
                    ];
                    c::segmented_bar(ui, pal, "op", &mut nodes_op, &ops);
                    match nodes_op {
                        0 => {
                            c::field(ui, pal, &mut n_old, enh("enhance.ui.rename_old"), false);
                            c::field(ui, pal, &mut n_new, enh("enhance.ui.rename_new"), false);
                        }
                        1 => {
                            c::multiline_field(ui, pal, &mut n_names, "", 4, false);
                        }
                        _ => {
                            c::field(ui, pal, &mut n_inc, "include", false);
                            c::field(ui, pal, &mut n_exc, "exclude", false);
                            c::field(ui, pal, &mut n_pat, "pattern", false);
                            c::field(ui, pal, &mut n_rep, "replacement", false);
                        }
                    }
                }
                _ => {
                    field_label(ui, pal, enh("enhance.ui.definition"));
                    c::multiline_field(ui, pal, &mut code_text, "", 10, true);
                }
            }
            if show_error {
                ui.text(error.clone())
                    .text_size(tokens::TEXT_SMALL)
                    .text_color(pal.danger);
            }
        });
        // write drafts back
        with_state(|s| {
            s.enhance.name = name;
            s.enhance.edit_kind = kind_idx;
            s.enhance.scope_idx = scope_idx;
            s.enhance.profile_idx = profile_idx;
            s.enhance.rule_type_idx = rule_type_idx;
            s.enhance.rule_value = rule_value;
            s.enhance.rule_target = rule_target;
            s.enhance.rule_position_idx = rule_pos;
            s.enhance.rule_no_resolve = no_resolve;
            s.enhance.code_text = code_text;
            s.enhance.nodes_op_idx = nodes_op;
            s.enhance.nodes_old = n_old;
            s.enhance.nodes_new = n_new;
            s.enhance.nodes_names = n_names;
            s.enhance.nodes_include = n_inc;
            s.enhance.nodes_exclude = n_exc;
            s.enhance.nodes_pattern = n_pat;
            s.enhance.nodes_replacement = n_rep;
        });

        ui.row().gap(8.0).children(|ui| {
            if c::ghost_action(ui, enh("enhance.v4.back_edit"), true) {
                with_state(|s| s.enhance.view = EnhanceView::List);
            }
            if c::primary_action(ui, strings.common.save, true) {
                let st_snapshot = with_state(|s| {
                    // Rebuild a value copy for definition building.
                    EnhanceState {
                        edit_kind: s.enhance.edit_kind,
                        rule_type_idx: s.enhance.rule_type_idx,
                        rule_value: s.enhance.rule_value.clone(),
                        rule_target: s.enhance.rule_target.clone(),
                        rule_position_idx: s.enhance.rule_position_idx,
                        rule_no_resolve: s.enhance.rule_no_resolve,
                        code_text: s.enhance.code_text.clone(),
                        nodes_op_idx: s.enhance.nodes_op_idx,
                        nodes_old: s.enhance.nodes_old.clone(),
                        nodes_new: s.enhance.nodes_new.clone(),
                        nodes_names: s.enhance.nodes_names.clone(),
                        nodes_include: s.enhance.nodes_include.clone(),
                        nodes_exclude: s.enhance.nodes_exclude.clone(),
                        nodes_pattern: s.enhance.nodes_pattern.clone(),
                        nodes_replacement: s.enhance.nodes_replacement.clone(),
                        ..EnhanceState::default()
                    }
                });
                let nm = with_state(|s| s.enhance.name.clone());
                let res = if nm.trim().is_empty() {
                    Err(enh("enhance.ui.need_name").to_owned())
                } else {
                    build_definition(&st_snapshot)
                };
                match res {
                    Ok(definition) => {
                        let scope_idx = with_state(|s| s.enhance.scope_idx);
                        let edit_id = with_state(|s| s.enhance.edit_id.clone());
                        let profile_id: Option<String> = if scope_idx == 1 {
                            let cards2 = profile_options(app);
                            let idx = with_state(|s| s.enhance.profile_idx)
                                .min(cards2.len().saturating_sub(1));
                            cards2.get(idx).map(|(id, _)| format!("native-{id}"))
                        } else {
                            None
                        };
                        if scope_idx == 1 && profile_id.is_none() {
                            with_state(|s| s.enhance.error = enh("enhance.ui.choose").to_owned());
                        } else {
                            let kind = backend_kind(st_snapshot.edit_kind);
                            send_feature(
                                "enhance",
                                "save",
                                profile_id.clone(),
                                revision,
                                json!({"item":{
                                    "id":edit_id,"name":nm.trim(),"kind":kind,
                                    "scope":if scope_idx==1 {"profile"} else {"global"},
                                    "profile_id":profile_id,"source":"manual",
                                    "format_version":1,"definition":definition
                                }}),
                            );
                            let _ = snap;
                            with_state(|s| {
                                s.enhance.error.clear();
                                s.enhance.view = EnhanceView::List;
                            });
                            app.notify(ToastLevel::Success, strings.common.saved);
                        }
                    }
                    Err(e) => {
                        with_state(|s| s.enhance.error = e.clone());
                        app.notify(ToastLevel::Warn, e);
                    }
                }
            }
        });
    }

    fn render_preview(
        ui: &mut Ui<'_>,
        app: &mut CpuiApp,
        pal: &Palette,
        snap: &Value,
        revision: u64,
    ) {
        let strings = clashlite::i18n::t();
        let preview = snap.get("preview").cloned().unwrap_or(Value::Null);
        c::card(ui, pal, |ui| {
            c::card_title(ui, pal, enh("enhance.ui.preview"));
            let status = get_str(&preview, "status");
            hint(ui, pal, &format!("{}: {status}", enh("enhance.ui.status")));
            for d in get_arr(&preview, "diagnostics") {
                ui.text(get_str(d, "message"))
                    .text_size(tokens::TEXT_SMALL)
                    .text_color(pal.danger);
            }
            if let Some(diff) = preview.get("diff") {
                let entries = diff
                    .get("entries")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                c::row_label(
                    ui,
                    pal,
                    &fmt(
                        feature_locales::ENHANCE,
                        "enhance.v4.preview_added",
                        &[("count", &get_u64(diff, "added").to_string())],
                    ),
                );
                for e in entries.iter().take(40) {
                    let path = get_str(e, "path");
                    let change = get_str(e, "change");
                    let after = e.get("after").map(Value::to_string).unwrap_or_default();
                    let before = e.get("before").map(Value::to_string).unwrap_or_default();
                    hint(ui, pal, &format!("{path} [{change}] {before} → {after}"));
                }
                if get_bool(diff, "truncated") {
                    hint(ui, pal, enh("enhance.v4.truncated_note"));
                }
            }
        });
        ui.row().gap(8.0).children(|ui| {
            if c::ghost_action(ui, enh("enhance.v4.back_edit"), true) {
                with_state(|s| s.enhance.view = EnhanceView::List);
            }
            let ready = get_str(&preview, "status") == "ready";
            if ready && c::primary_action(ui, enh("enhance.v4.confirm_result"), true) {
                send_feature("enhance", "confirm", None, revision, json!({}));
                let digest = get_str(&preview, "tree_digest");
                if !digest.is_empty() {
                    send_feature(
                        "enhance",
                        "activate",
                        None,
                        revision,
                        json!({"digest":digest}),
                    );
                }
                app.notify(ToastLevel::Success, strings.common.saved);
                with_state(|s| s.enhance.view = EnhanceView::List);
            }
            if !get_str(&preview, "status").is_empty() && c::action(ui, strings.common.cancel, true)
            {
                send_feature("enhance", "cancel", None, revision, json!({}));
            }
        });
    }
}

// ============================ NETWORK =======================================

#[derive(Clone)]
struct NetworkState {
    seeded: bool,
    load_sent: bool,
    source_idx: usize,
    nameserver: String,
    fallback: String,
    default_ns: String,
    proxy_ns: String,
    direct_ns: String,
    enhanced_idx: usize,
    fake_range: String,
    fake_filter: String,
    respect_rules: bool,
    ipv6: bool,
    fb_geoip: bool,
    fb_code: String,
    fb_ipcidr: String,
    fb_domain: String,
    stack_idx: usize,
    auto_route: bool,
    auto_detect: bool,
    strict_route: bool,
    mtu: String,
    interface_text: String,
    ipv6_route: bool,
    device: String,
    hijack: String,
    exclude: String,
    policy: Vec<(String, String)>,
    policy_search: String,
    error: String,
}

impl Default for NetworkState {
    fn default() -> Self {
        Self {
            seeded: false,
            load_sent: false,
            source_idx: 0,
            nameserver: "system".into(),
            fallback: String::new(),
            default_ns: String::new(),
            proxy_ns: String::new(),
            direct_ns: String::new(),
            enhanced_idx: 0,
            fake_range: "198.18.0.1/16".into(),
            fake_filter:
                "*.lan\n+.local\n+.home.arpa\n+.msftconnecttest.com\n+.msftncsi.com\ntime.*.com"
                    .into(),
            respect_rules: false,
            ipv6: true,
            fb_geoip: false,
            fb_code: "CN".into(),
            fb_ipcidr: String::new(),
            fb_domain: String::new(),
            stack_idx: 2,
            auto_route: true,
            auto_detect: true,
            strict_route: true,
            mtu: "1500".into(),
            interface_text: "auto".into(),
            ipv6_route: false,
            device: "ClashLite".into(),
            hijack: "any:53".into(),
            exclude: String::new(),
            policy: Vec::new(),
            policy_search: String::new(),
            error: String::new(),
        }
    }
}

fn recommended_settings() -> Value {
    json!({
        "dns":{"nameserver":["system"],"fallback":[],"policy":[],"enhanced_mode":"inherit",
        "fake_ip_range":"198.18.0.1/16","fake_ip_filter":["*.lan","+.local","+.home.arpa",
        "+.msftconnecttest.com","+.msftncsi.com","time.*.com"],"default_nameserver":[],
        "proxy_server_nameserver":[],"direct_nameserver":[],"respect_rules":false,
        "fallback_filter":{"geoip":false,"geoip_code":"CN","ipcidr":[],"domain":[]}},
        "tun":{"stack":"mixed","auto_route":true,"auto_detect_interface":true,"strict_route":true,
        "dns_hijack":["any:53"],"route_exclude_address":[],"mtu":1500,"interface":"auto",
        "ipv6_route":false,"device":"ClashLite"},
        "ipv6": null
    })
}

fn valid_server(s: &str) -> bool {
    if s == "system" {
        return true;
    }
    if s.len() > 256 || s.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return false;
    }
    if let Some((scheme, rest)) = s.split_once("://") {
        return matches!(scheme, "udp" | "tcp" | "tls" | "https" | "quic")
            && url::Url::parse(s).is_ok_and(|u| u.host_str().is_some_and(|h| !h.is_empty()))
            && !rest.contains('@');
    }
    s.parse::<std::net::IpAddr>().is_ok() || s.parse::<std::net::SocketAddr>().is_ok()
}

fn valid_pattern(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 253
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '*' | '+' | ':'))
}

fn valid_cidr(s: &str) -> bool {
    let Some((ip, bits)) = s.split_once('/') else {
        return false;
    };
    let Ok(addr) = ip.parse::<std::net::IpAddr>() else {
        return false;
    };
    let Ok(b) = bits.parse::<u32>() else {
        return false;
    };
    match addr {
        std::net::IpAddr::V4(_) => b <= 32,
        std::net::IpAddr::V6(_) => b <= 128,
    }
}

fn valid_hijack(s: &str) -> bool {
    let body = s
        .strip_prefix("udp://")
        .or_else(|| s.strip_prefix("tcp://"))
        .unwrap_or(s);
    if let Some(port) = body.strip_prefix("any:") {
        return port.parse::<u16>().is_ok_and(|p| p != 0);
    }
    body.parse::<std::net::SocketAddr>()
        .is_ok_and(|a| a.port() != 0)
}

/// Local mirror of the backend network validation core rules
/// (`src/features/network/validate.rs`).
fn network_validate(settings: &Value, known_interfaces: &[String]) -> Vec<String> {
    let mut errs: Vec<String> = Vec::new();
    let dns = settings.get("dns").cloned().unwrap_or(Value::Null);
    let tun = settings.get("tun").cloned().unwrap_or(Value::Null);
    let servers = |v: &Value, key: &str, errs: &mut Vec<String>, required: bool| {
        let arr = v
            .get(key)
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        if required && arr.is_empty() {
            errs.push(net("diag_dns_required").to_owned());
            return;
        }
        if arr.len() > 8 {
            errs.push(net("diag_dns_too_many").to_owned());
        }
        let mut seen: Vec<String> = Vec::new();
        for s in &arr {
            let s = s.as_str().unwrap_or_default();
            if !valid_server(s) {
                errs.push(net("diag_dns_server").to_owned());
            }
            let low = s.to_lowercase();
            if seen.contains(&low) {
                errs.push("duplicate_server".into());
            }
            seen.push(low);
        }
    };
    servers(&dns, "nameserver", &mut errs, true);
    servers(&dns, "fallback", &mut errs, false);
    servers(&dns, "proxy_server_nameserver", &mut errs, false);
    servers(&dns, "direct_nameserver", &mut errs, false);
    // default_nameserver: bootstrap only (system / IP / IP:port)
    if let Some(arr) = dns.get("default_nameserver").and_then(Value::as_array) {
        if arr.len() > 8 {
            errs.push(net("diag_dns_too_many").to_owned());
        }
        for s in arr {
            let s = s.as_str().unwrap_or_default();
            let ok = s == "system"
                || s.parse::<std::net::IpAddr>().is_ok()
                || s.parse::<std::net::SocketAddr>().is_ok();
            if !ok {
                errs.push(net("diag_dns_bootstrap").to_owned());
            }
        }
    }
    let mode = get_str(&dns, "enhanced_mode");
    if !matches!(mode.as_str(), "inherit" | "redir-host" | "fake-ip") {
        errs.push(net("diag_dns_mode").to_owned());
    }
    let range = get_str(&dns, "fake_ip_range");
    let range_ok = {
        let mut ok = false;
        if let Some((ip, bits)) = range.split_once('/')
            && let (Ok(std::net::IpAddr::V4(_)), Ok(b)) =
                (ip.parse::<std::net::IpAddr>(), bits.parse::<u32>())
        {
            ok = true;
            if mode == "fake-ip" && !(8..=30).contains(&b) {
                ok = false;
            }
        }
        ok
    };
    if !range_ok {
        errs.push(net("diag_dns_fake_ip_range").to_owned());
    }
    if let Some(arr) = dns.get("fake_ip_filter").and_then(Value::as_array) {
        let mut seen: Vec<String> = Vec::new();
        for s in arr {
            let s = s.as_str().unwrap_or_default();
            if !valid_pattern(s) {
                errs.push(net("diag_dns_fake_ip_filter").to_owned());
            }
            let low = s.to_lowercase();
            if seen.contains(&low) {
                errs.push(net("diag_dns_fake_ip_filter").to_owned());
            }
            seen.push(low);
        }
    }
    if let Some(arr) = dns.get("policy").and_then(Value::as_array) {
        let mut seen: Vec<String> = Vec::new();
        for row in arr {
            let pattern = get_str(row, "pattern");
            if !valid_pattern(&pattern) {
                errs.push(net("diag_dns_policy_pattern").to_owned());
            }
            let low = pattern.to_lowercase();
            if seen.contains(&low) {
                errs.push(net("diag_dns_policy_duplicate").to_owned());
            }
            seen.push(low);
            let srvs = row
                .get("servers")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            if srvs.is_empty() || srvs.len() > 8 {
                errs.push(net("diag_dns_policy_empty").to_owned());
            }
            for s in &srvs {
                if !valid_server(s.as_str().unwrap_or_default()) {
                    errs.push(net("diag_dns_server").to_owned());
                }
            }
        }
    }
    if get_bool(&dns, "respect_rules")
        && dns
            .get("proxy_server_nameserver")
            .and_then(Value::as_array)
            .is_none_or(|a| a.is_empty())
    {
        errs.push(net("diag_dns_respect_rules").to_owned());
    }
    // TUN
    let stack = get_str(&tun, "stack");
    if !matches!(stack.as_str(), "system" | "gvisor" | "mixed") {
        errs.push(net("diag_tun_stack").to_owned());
    }
    match tun.get("mtu").and_then(Value::as_u64) {
        Some(mtu) if (576..=65535).contains(&mtu) => {
            if get_bool(&tun, "ipv6_route") && mtu < 1280 {
                errs.push(net("diag_tun_mtu_ipv6").to_owned());
            }
        }
        _ => errs.push(net("diag_tun_mtu").to_owned()),
    }
    let device = get_str(&tun, "device");
    if device.is_empty()
        || device.len() > 32
        || device == "auto"
        || !device
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
    {
        errs.push(net("diag_tun_device").to_owned());
    }
    if let Some(arr) = tun.get("dns_hijack").and_then(Value::as_array) {
        for s in arr {
            if !valid_hijack(s.as_str().unwrap_or_default()) {
                errs.push(net("diag_tun_dns_hijack").to_owned());
            }
        }
    }
    if let Some(arr) = tun.get("route_exclude_address").and_then(Value::as_array) {
        let mut seen: Vec<String> = Vec::new();
        for s in arr {
            let s = s.as_str().unwrap_or_default();
            if !valid_cidr(s) {
                errs.push(net("diag_tun_cidr_invalid").to_owned());
                continue;
            }
            if s.rsplit('/').next() == Some("0") {
                errs.push(net("diag_tun_excludes_all").to_owned());
            }
            let norm = s.to_lowercase();
            if seen.contains(&norm) {
                errs.push(net("diag_tun_cidr_duplicate").to_owned());
            }
            seen.push(norm);
        }
    }
    let iface = get_str(&tun, "interface");
    let auto_detect = get_bool(&tun, "auto_detect_interface");
    if iface == "auto" || iface.is_empty() {
        if !auto_detect {
            errs.push(net("diag_tun_interface_auto").to_owned());
        }
    } else {
        if auto_detect {
            errs.push(net("diag_tun_interface_conflict").to_owned());
        }
        if !known_interfaces.is_empty() && !known_interfaces.iter().any(|i| i == &iface) {
            errs.push(net("diag_tun_unknown_interface").to_owned());
        }
    }
    if get_bool(&tun, "ipv6_route") && settings.get("ipv6").and_then(Value::as_bool) == Some(false)
    {
        errs.push(net("diag_tun_ipv6_route_disabled").to_owned());
    }
    errs.dedup();
    errs
}

fn network_settings(st: &NetworkState) -> Value {
    let enhanced = ["inherit", "redir-host", "fake-ip"][st.enhanced_idx.min(2)];
    let stack = ["system", "gvisor", "mixed"][st.stack_idx.min(2)];
    let mtu: Value = st
        .mtu
        .trim()
        .parse::<u64>()
        .map_or_else(|_| json!(st.mtu.trim()), |n| json!(n));
    let policy: Vec<Value> = st
        .policy
        .iter()
        .map(|(pattern, servers)| json!({"pattern":pattern.trim(),"servers":parse_lines(servers)}))
        .collect();
    json!({
        "dns":{
            "nameserver":lines_value(&st.nameserver),
            "fallback":lines_value(&st.fallback),
            "policy":policy,
            "enhanced_mode":enhanced,
            "fake_ip_range":st.fake_range.trim(),
            "fake_ip_filter":lines_value(&st.fake_filter),
            "default_nameserver":lines_value(&st.default_ns),
            "proxy_server_nameserver":lines_value(&st.proxy_ns),
            "direct_nameserver":lines_value(&st.direct_ns),
            "respect_rules":st.respect_rules,
            "fallback_filter":{
                "geoip":st.fb_geoip,"geoip_code":st.fb_code.trim(),
                "ipcidr":lines_value(&st.fb_ipcidr),"domain":lines_value(&st.fb_domain)
            }
        },
        "tun":{
            "stack":stack,
            "auto_route":st.auto_route,
            "auto_detect_interface":st.auto_detect,
            "strict_route":st.strict_route,
            "dns_hijack":lines_value(&st.hijack),
            "route_exclude_address":lines_value(&st.exclude),
            "mtu":mtu,
            "interface":st.interface_text.trim(),
            "ipv6_route":st.ipv6_route,
            "device":st.device.trim()
        },
        "ipv6": st.ipv6
    })
}

fn seed_network(st: &mut NetworkState, draft: &Value) {
    let fallback = recommended_settings();
    let draft = if draft.is_object() { draft } else { &fallback };
    let dns = draft.get("dns").cloned().unwrap_or(Value::Null);
    let tun = draft.get("tun").cloned().unwrap_or(Value::Null);
    let lines = |v: &Value, key: &str| -> String {
        v.get(key)
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
                    .join("\n")
            })
            .unwrap_or_default()
    };
    st.nameserver = lines(&dns, "nameserver");
    if st.nameserver.trim().is_empty() {
        st.nameserver = "system".into();
    }
    st.fallback = lines(&dns, "fallback");
    st.default_ns = lines(&dns, "default_nameserver");
    st.proxy_ns = lines(&dns, "proxy_server_nameserver");
    st.direct_ns = lines(&dns, "direct_nameserver");
    st.enhanced_idx = match get_str(&dns, "enhanced_mode").as_str() {
        "redir-host" => 1,
        "fake-ip" => 2,
        _ => 0,
    };
    st.fake_range = get_str(&dns, "fake_ip_range");
    if st.fake_range.is_empty() {
        st.fake_range = "198.18.0.1/16".into();
    }
    st.fake_filter = lines(&dns, "fake_ip_filter");
    st.respect_rules = get_bool(&dns, "respect_rules");
    st.ipv6 = draft.get("ipv6").and_then(Value::as_bool).unwrap_or(true);
    if let Some(fb) = dns.get("fallback_filter") {
        st.fb_geoip = get_bool(fb, "geoip");
        st.fb_code = get_str(fb, "geoip_code");
        st.fb_ipcidr = lines(fb, "ipcidr");
        st.fb_domain = lines(fb, "domain");
    }
    st.policy = get_arr(&dns, "policy")
        .iter()
        .map(|row| {
            let servers = row
                .get("servers")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect::<Vec<_>>()
                        .join("\n")
                })
                .unwrap_or_default();
            (get_str(row, "pattern"), servers)
        })
        .collect();
    st.stack_idx = match get_str(&tun, "stack").as_str() {
        "system" => 0,
        "gvisor" => 1,
        _ => 2,
    };
    st.auto_route = get_bool(&tun, "auto_route");
    st.auto_detect = get_bool(&tun, "auto_detect_interface");
    st.strict_route = get_bool(&tun, "strict_route");
    st.mtu = tun
        .get("mtu")
        .map(Value::to_string)
        .unwrap_or_else(|| "1500".into());
    st.interface_text = get_str(&tun, "interface");
    if st.interface_text.is_empty() {
        st.interface_text = "auto".into();
    }
    st.ipv6_route = get_bool(&tun, "ipv6_route");
    st.device = get_str(&tun, "device");
    st.hijack = lines(&tun, "dns_hijack");
    st.exclude = lines(&tun, "route_exclude_address");
    st.seeded = true;
}

mod network {
    use super::*;

    pub(super) fn render(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette) {
        let strings = clashlite::i18n::t();
        let snap = clashlite::features::network::snapshot();
        let initialized = get_bool(&snap, "initialized");
        let profile_id = snap
            .get("profile")
            .map(|p| get_str(p, "id"))
            .filter(|s| !s.is_empty());
        let revision = snap
            .get("profile")
            .map(|p| get_u64(p, "revision"))
            .unwrap_or(0);
        let mut st = with_state(|s| s.network.clone());
        if !st.seeded {
            let draft = snap.get("draft").cloned().unwrap_or(Value::Null);
            seed_network(&mut st, &draft);
        }
        if !initialized
            && !st.load_sent
            && let Some((id, _)) = active_card(app)
        {
            send_feature("network", "load_native", None, 0, json!({"id":id}));
            st.load_sent = true;
        }
        if let Some(source) = snap.get("source").and_then(Value::as_str) {
            st.source_idx = match source {
                "inherit" => 1,
                "custom" => 2,
                _ => 0,
            };
        }

        heading(ui, pal, net("title"));
        hint(ui, pal, net("subtitle"));
        if !initialized {
            hint(ui, pal, net("init_missing"));
        }
        let dirty = get_bool(&snap, "is_dirty");
        let valid = snap.get("valid").and_then(Value::as_bool).unwrap_or(false);
        hint(
            ui,
            pal,
            &format!(
                "{} · {}",
                if dirty {
                    net("status_dirty")
                } else {
                    net("status_clean")
                },
                if valid {
                    net("status_valid")
                } else {
                    net("status_invalid")
                }
            ),
        );
        field_label(ui, pal, net("source_label"));
        let source_labels = [
            net("source_recommended"),
            net("source_inherit"),
            net("source_custom"),
        ];
        let before_source = st.source_idx;
        if c::segmented_bar(
            ui,
            pal,
            net("source_label"),
            &mut st.source_idx,
            &source_labels,
        ) && st.source_idx != before_source
        {
            let source = ["recommended", "inherit", "custom"][st.source_idx.min(2)];
            send_feature(
                "network",
                "source",
                profile_id.clone(),
                revision,
                json!({"source":source}),
            );
        }
        hint(ui, pal, net("source_hint"));

        // DNS card
        c::card(ui, pal, |ui| {
            c::section_label(ui, pal, net("dns_title"));
            hint(ui, pal, net("dns_hint"));
            field_label(ui, pal, net("dns_nameserver"));
            c::multiline_field(ui, pal, &mut st.nameserver, "", 3, false);
            field_label(ui, pal, net("dns_fallback"));
            c::multiline_field(ui, pal, &mut st.fallback, "", 2, false);
            field_label(ui, pal, net("dns_default"));
            c::multiline_field(ui, pal, &mut st.default_ns, "", 2, false);
            field_label(ui, pal, net("dns_proxy"));
            c::multiline_field(ui, pal, &mut st.proxy_ns, "", 2, false);
            field_label(ui, pal, net("dns_direct"));
            c::multiline_field(ui, pal, &mut st.direct_ns, "", 2, false);
            field_label(ui, pal, net("dns_enhanced"));
            let modes = [
                net("mode_inherit"),
                net("mode_redir_host"),
                net("mode_fake_ip"),
            ];
            c::segmented_bar(ui, pal, net("dns_enhanced"), &mut st.enhanced_idx, &modes);
            field_label(ui, pal, net("dns_fake_ip_range"));
            c::field(ui, pal, &mut st.fake_range, "198.18.0.1/16", false);
            field_label(ui, pal, net("dns_fake_ip_filter"));
            c::multiline_field(ui, pal, &mut st.fake_filter, "", 3, false);
            c::switch_tile(
                ui,
                pal,
                net("dns_respect_rules"),
                "",
                &mut st.respect_rules,
                true,
            );
            c::switch_tile(ui, pal, net("dns_ipv6"), "", &mut st.ipv6, true);
            hint(ui, pal, net("list_hint"));
        });
        // Policy card
        c::card(ui, pal, |ui| {
            c::section_label(ui, pal, net("policy_title"));
            hint(ui, pal, net("policy_hint"));
            c::search_field(ui, pal, &mut st.policy_search, net("policy_search"));
            let q = st.policy_search.trim().to_lowercase();
            let total = st.policy.len();
            let mut remove_idx: Option<usize> = None;
            let mut move_idx: Option<(usize, i32)> = None;
            for (i, (pattern, servers)) in st.policy.iter_mut().enumerate() {
                let shown = q.is_empty()
                    || pattern.to_lowercase().contains(&q)
                    || servers.to_lowercase().contains(&q);
                if !shown {
                    continue;
                }
                c::divider(ui, pal);
                c::field(ui, pal, pattern, net("policy_pattern_placeholder"), false);
                c::multiline_field(ui, pal, servers, net("policy_add_servers"), 2, false);
                ui.row().gap(6.0).children(|ui| {
                    if c::compact(ui, net("policy_up"), i > 0) {
                        move_idx = Some((i, -1));
                    }
                    if c::compact(ui, net("policy_down"), i + 1 < total) {
                        move_idx = Some((i, 1));
                    }
                    if c::danger_action(ui, net("policy_remove"), true) {
                        remove_idx = Some(i);
                    }
                });
            }
            if st.policy.is_empty() {
                empty_line(ui, pal, net("policy_empty"));
            } else {
                hint(
                    ui,
                    pal,
                    &fmt(
                        feature_locales::NETWORK,
                        "policy_count",
                        &[("count", &total.to_string())],
                    ),
                );
            }
            if let Some(i) = remove_idx
                && i < st.policy.len()
            {
                st.policy.remove(i);
            }
            if let Some((i, d)) = move_idx {
                let j = (i as i32 + d).clamp(0, st.policy.len().saturating_sub(1) as i32) as usize;
                if i != j && i < st.policy.len() && j < st.policy.len() {
                    st.policy.swap(i, j);
                }
            }
            if c::action(ui, net("policy_add"), true) {
                st.policy.push((String::new(), String::new()));
            }
        });
        // Fallback filter card
        c::card(ui, pal, |ui| {
            c::section_label(ui, pal, net("fb_title"));
            c::switch_tile(ui, pal, net("fb_geoip"), "", &mut st.fb_geoip, true);
            field_label(ui, pal, net("fb_code"));
            c::field(ui, pal, &mut st.fb_code, "CN", false);
            field_label(ui, pal, net("fb_ipcidr"));
            c::multiline_field(ui, pal, &mut st.fb_ipcidr, "", 3, false);
            field_label(ui, pal, net("fb_domain"));
            c::multiline_field(ui, pal, &mut st.fb_domain, "", 3, false);
        });
        // TUN card
        c::card(ui, pal, |ui| {
            c::section_label(ui, pal, net("tun_title"));
            hint(ui, pal, net("tun_hint"));
            field_label(ui, pal, net("tun_stack"));
            let stacks = [net("stack_system"), net("stack_gvisor"), net("stack_mixed")];
            c::segmented_bar(ui, pal, net("tun_stack"), &mut st.stack_idx, &stacks);
            c::switch_tile(ui, pal, net("tun_auto_route"), "", &mut st.auto_route, true);
            if c::switch_tile(
                ui,
                pal,
                net("tun_auto_detect"),
                "",
                &mut st.auto_detect,
                true,
            ) && st.auto_detect
            {
                st.interface_text = "auto".into();
            }
            c::switch_tile(
                ui,
                pal,
                net("tun_strict_route"),
                "",
                &mut st.strict_route,
                true,
            );
            c::switch_tile(ui, pal, net("tun_ipv6_route"), "", &mut st.ipv6_route, true);
            field_label(ui, pal, net("tun_mtu"));
            c::field(ui, pal, &mut st.mtu, "1500", false);
            field_label(ui, pal, net("tun_interface"));
            c::field(ui, pal, &mut st.interface_text, "auto", false);
            field_label(ui, pal, net("tun_device"));
            c::field(ui, pal, &mut st.device, "ClashLite", false);
            field_label(ui, pal, net("tun_dns_hijack"));
            c::multiline_field(ui, pal, &mut st.hijack, "any:53", 2, false);
            field_label(ui, pal, net("tun_route_exclude"));
            c::multiline_field(ui, pal, &mut st.exclude, "", 4, false);
            hint(ui, pal, net("tun_scalar_hint"));
        });
        // Diagnostics
        let diags: Vec<String> = get_arr(&snap, "diagnostics")
            .iter()
            .map(|d| {
                let m = get_str(d, "message");
                if m.is_empty() { get_str(d, "code") } else { m }
            })
            .filter(|m| !m.is_empty())
            .collect();
        if !diags.is_empty() || !st.error.is_empty() {
            c::card(ui, pal, |ui| {
                c::section_label(ui, pal, net("diagnostics_title"));
                if !st.error.is_empty() {
                    ui.text(st.error.clone()).text_color(pal.danger);
                }
                for d in &diags {
                    ui.text(d.clone())
                        .text_size(tokens::TEXT_SMALL)
                        .text_color(pal.danger);
                }
            });
        }
        let can = snap.get("can").cloned().unwrap_or(Value::Null);
        ui.row().gap(8.0).children(|ui| {
            if c::action(ui, net("action_discard"), dirty) {
                send_feature(
                    "network",
                    "discard",
                    profile_id.clone(),
                    revision,
                    Value::Null,
                );
                st.seeded = false;
            }
            if c::action(ui, net("action_reset"), true) {
                send_feature(
                    "network",
                    "reset_defaults",
                    profile_id.clone(),
                    revision,
                    Value::Null,
                );
                st.seeded = false;
            }
            if c::primary_action(ui, net("action_save"), get_bool(&can, "save") || !dirty) {
                let settings = network_settings(&st);
                let known: Vec<String> = snap
                    .get("platform")
                    .and_then(|p| p.get("known_interfaces"))
                    .and_then(Value::as_array)
                    .map(|a| {
                        a.iter()
                            .filter_map(Value::as_str)
                            .map(str::to_owned)
                            .collect()
                    })
                    .unwrap_or_default();
                let errs = network_validate(&settings, &known);
                if errs.is_empty() {
                    st.error.clear();
                    send_feature(
                        "network",
                        "edit",
                        profile_id.clone(),
                        revision,
                        json!({"settings":settings}),
                    );
                    send_feature("network", "save", profile_id.clone(), revision, Value::Null);
                    app.notify(ToastLevel::Success, strings.common.saved);
                } else {
                    st.error = errs.join("; ");
                    app.notify(ToastLevel::Warn, st.error.clone());
                }
            }
            if c::action(
                ui,
                net("action_preview"),
                get_bool(&can, "preview") || !dirty,
            ) {
                send_feature(
                    "network",
                    "preview",
                    profile_id.clone(),
                    revision,
                    Value::Null,
                );
            }
            let preview_digest = snap
                .get("preview")
                .map(|p| get_str(p, "digest"))
                .unwrap_or_default();
            if c::primary_action(
                ui,
                net("action_apply"),
                get_bool(&can, "apply") && !preview_digest.is_empty(),
            ) {
                send_feature(
                    "network",
                    "apply",
                    profile_id.clone(),
                    revision,
                    json!({"digest":preview_digest}),
                );
                app.notify(ToastLevel::Success, strings.common.saved);
            }
            let has_preview = snap
                .get("preview")
                .is_some_and(|p| !p.is_null() && !get_str(p, "digest").is_empty());
            if has_preview && c::action(ui, net("action_cancel"), true) {
                send_feature(
                    "network",
                    "cancel",
                    profile_id.clone(),
                    revision,
                    Value::Null,
                );
            }
            if snap.get("last_failure").is_some_and(|v| !v.is_null())
                && c::action(ui, net("action_retry"), true)
            {
                send_feature(
                    "network",
                    "retry",
                    profile_id.clone(),
                    revision,
                    Value::Null,
                );
            }
        });
        with_state(|s| s.network = st);
    }
}

// ============================ NODES =========================================

#[derive(Clone, Default)]
struct PreviewInfo {
    id: String,
    digest: String,
    intent: String,
    profile_id: String,
}

#[derive(Clone)]
struct NodesState {
    tab: usize,
    search: String,
    sort_idx: usize,
    hide_timeouts: bool,
    checked: Vec<String>,
    preview: Option<PreviewInfo>,
    pending_req: String,
    seen_reply: String,
    error: String,
    new_profile_name: String,
    edit_open: bool,
    edit_node_id: String,
    edit_name: String,
    edit_kind_idx: usize,
    edit_server: String,
    edit_port: String,
    edit_extra: String,
    edit_fields: Vec<(String, String)>,
    group_open: bool,
    group_editing_old: String,
    group_name: String,
    group_type_idx: usize,
    group_sources: Vec<(usize, String)>,
    group_excludes: Vec<(usize, String)>,
    group_url: String,
    group_interval: String,
    group_tolerance: String,
    group_strategy_idx: usize,
    group_search: String,
    delay_timeout: String,
    delay_scope_idx: usize,
    delay_group: String,
    bulk_filter_idx: usize,
    bulk_filter_value: String,
    bulk_op_idx: usize,
    bulk_find: String,
    bulk_replace: String,
    bulk_value: String,
    rules: Vec<(usize, String, String)>,
}

impl Default for NodesState {
    fn default() -> Self {
        Self {
            tab: 0,
            search: String::new(),
            sort_idx: 0,
            hide_timeouts: false,
            checked: Vec::new(),
            preview: None,
            pending_req: String::new(),
            seen_reply: String::new(),
            error: String::new(),
            new_profile_name: String::new(),
            edit_open: false,
            edit_node_id: String::new(),
            edit_name: String::new(),
            edit_kind_idx: 0,
            edit_server: String::new(),
            edit_port: String::new(),
            edit_extra: "{}".into(),
            edit_fields: Vec::new(),
            group_open: false,
            group_editing_old: String::new(),
            group_name: String::new(),
            group_type_idx: 0,
            group_sources: vec![(0, String::new())],
            group_excludes: Vec::new(),
            group_url: "https://www.gstatic.com/generate_204".into(),
            group_interval: "300".into(),
            group_tolerance: "50".into(),
            group_strategy_idx: 0,
            group_search: String::new(),
            delay_timeout: "2000".into(),
            delay_scope_idx: 0,
            delay_group: String::new(),
            bulk_filter_idx: 0,
            bulk_filter_value: String::new(),
            bulk_op_idx: 0,
            bulk_find: String::new(),
            bulk_replace: String::new(),
            bulk_value: String::new(),
            rules: Vec::new(),
        }
    }
}

const GROUP_TYPES: [&str; 4] = ["select", "url-test", "fallback", "load-balance"];
const SOURCE_KINDS: [&str; 5] = ["hand", "region", "keyword", "regex", "providers"];
const RULE_KINDS: [&str; 12] = [
    "DOMAIN",
    "DOMAIN-SUFFIX",
    "DOMAIN-KEYWORD",
    "IP-CIDR",
    "IP-CIDR6",
    "GEOIP",
    "RULE-SET",
    "PROCESS-NAME",
    "DST-PORT",
    "SRC-PORT",
    "MATCH",
    "AND",
];

fn split_terms(text: &str) -> Vec<String> {
    text.split([',', '，', '\n'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}

fn source_json(kind_idx: usize, value: &str) -> Value {
    match SOURCE_KINDS[kind_idx.min(SOURCE_KINDS.len() - 1)] {
        "region" => json!({"kind":"region","region":value.trim()}),
        "keyword" => json!({"kind":"keyword","keyword":value.trim()}),
        "regex" => json!({"kind":"regex","pattern":value.trim()}),
        "providers" => json!({"kind":"providers","names":split_terms(value)}),
        _ => json!({"kind":"hand","members":split_terms(value)}),
    }
}

fn source_value(src: &Value) -> String {
    match get_str(src, "kind").as_str() {
        "region" => get_str(src, "region"),
        "keyword" => get_str(src, "keyword"),
        "regex" => get_str(src, "pattern"),
        "providers" => src
            .get("names")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .unwrap_or_default(),
        _ => src
            .get("members")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .unwrap_or_default(),
    }
}

mod nodes {
    use super::*;

    fn send_preview(
        st: &mut NodesState,
        intent: &str,
        active: &str,
        revision: u64,
        mut payload: Value,
    ) {
        if let Some(obj) = payload.as_object_mut() {
            obj.insert("profile_id".into(), json!(active));
        }
        let req = send_feature(
            "nodes",
            "preview",
            Some(active.to_owned()),
            revision,
            json!({"intent":intent,"payload":payload}),
        );
        st.pending_req = req;
    }

    fn poll_reply(st: &mut NodesState) {
        if st.pending_req.is_empty() {
            return;
        }
        let Some(reply) = clashlite::features::common::last_reply() else {
            return;
        };
        if reply.envelope.request_id != st.pending_req || reply.module != "nodes" {
            return;
        }
        if st.seen_reply == st.pending_req {
            return;
        }
        st.seen_reply = st.pending_req.clone();
        st.pending_req.clear();
        if reply
            .data
            .get("preview")
            .and_then(Value::as_bool)
            .unwrap_or(false)
        {
            st.preview = Some(PreviewInfo {
                id: get_str(&reply.data, "preview_id"),
                digest: get_str(&reply.data, "digest"),
                intent: get_str(&reply.data, "intent"),
                profile_id: get_str(&reply.data, "profile_id"),
            });
            st.error.clear();
        } else if !reply.ok
            && let Some(d) = reply.diagnostics.first()
        {
            st.error = d.message.clone();
        }
    }

    fn parse_extra(text: &str) -> Result<serde_json::Map<String, Value>, String> {
        let v: Value = serde_json::from_str(text.trim()).map_err(|e| e.to_string())?;
        match v {
            Value::Object(m) => Ok(m),
            _ => Err(nod("ui.object_required").to_owned()),
        }
    }

    fn apply_field_bindings(
        patch: &mut serde_json::Map<String, Value>,
        fields: &[(String, String)],
        specs: &[Value],
    ) -> Result<(), String> {
        for (key, raw) in fields {
            let raw = raw.trim();
            if raw.is_empty() {
                continue;
            }
            let spec = specs.iter().find(|s| get_str(s, "key") == *key);
            let input = spec.map(|s| get_str(s, "input")).unwrap_or_default();
            let value = match input.as_str() {
                "bool" => json!(raw.eq_ignore_ascii_case("true")),
                "port" | "number" => {
                    let n: u64 = raw
                        .parse()
                        .map_err(|_| format!("{key}: {}", nod("ui.number_invalid")))?;
                    json!(n)
                }
                _ => json!(raw),
            };
            patch.insert(key.clone(), value);
        }
        Ok(())
    }

    fn kind_specs(snap: &Value, kind_idx: usize) -> Vec<Value> {
        let kinds = get_arr(snap, "node_kinds");
        kinds
            .get(kind_idx)
            .and_then(|k| k.get("fields"))
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
    }

    fn kind_names(snap: &Value) -> Vec<(usize, String)> {
        let kinds = get_arr(snap, "node_kinds");
        if kinds.is_empty() {
            return vec![(0, "ss".into())];
        }
        kinds
            .iter()
            .enumerate()
            .map(|(i, k)| {
                let label_key = get_str(k, "label_key");
                let label = if label_key.is_empty() {
                    get_str(k, "kind")
                } else {
                    nod(&label_key).to_owned()
                };
                (i, label)
            })
            .collect()
    }

    fn kind_name(snap: &Value, idx: usize) -> String {
        get_arr(snap, "node_kinds")
            .get(idx)
            .map(|k| get_str(k, "kind"))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "ss".into())
    }

    pub(super) fn render(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette) {
        let strings = clashlite::i18n::t();
        let snap = clashlite::features::nodes::snapshot();
        let revision = get_u64(&snap, "global_revision");
        let active_profile = get_str(&snap, "active_profile");
        let profiles: Vec<Value> = get_arr(&snap, "profiles").to_vec();
        let active = profiles
            .iter()
            .find(|p| get_str(p, "profile_id") == active_profile)
            .or_else(|| profiles.iter().find(|p| get_bool(p, "active")))
            .cloned()
            .unwrap_or(Value::Null);
        let active_id = if active_profile.is_empty() {
            get_str(&active, "profile_id")
        } else {
            active_profile.clone()
        };

        let mut st = with_state(|s| s.nodes.clone());
        poll_reply(&mut st);

        heading(ui, pal, strings.studio.nodes);
        hint(ui, pal, nod("ui.subtitle"));

        // Profile creation / copy (NSH load_native entry points).
        c::card(ui, pal, |ui| {
            field_label(ui, pal, strings.studio.custom_name);
            c::field(ui, pal, &mut st.new_profile_name, "", false);
            ui.row().gap(8.0).children(|ui| {
                if c::action(ui, strings.studio.new_custom, true) {
                    let name = st.new_profile_name.trim();
                    if name.is_empty()
                        || name.chars().count() > 64
                        || name.chars().any(char::is_control)
                    {
                        st.error = strings.studio.invalid_custom_name.to_owned();
                    } else {
                        st.error.clear();
                        send_feature(
                            "nodes",
                            "load_native",
                            None,
                            revision,
                            json!({"name":name,"id":null}),
                        );
                    }
                }
                if let Some((id, _)) = active_card(app)
                    && c::action(ui, strings.studio.copy_custom, true)
                {
                    let name = st.new_profile_name.trim();
                    if name.is_empty()
                        || name.chars().count() > 64
                        || name.chars().any(char::is_control)
                    {
                        st.error = strings.studio.invalid_custom_name.to_owned();
                    } else {
                        st.error.clear();
                        send_feature(
                            "nodes",
                            "load_native",
                            None,
                            revision,
                            json!({"name":name,"id":id}),
                        );
                    }
                }
            });
            hint(ui, pal, strings.studio.copy_hint);
        });
        if !profiles.is_empty() {
            let opts: Vec<(usize, String)> = profiles
                .iter()
                .enumerate()
                .map(|(i, p)| (i, get_str(p, "name")))
                .collect();
            let mut sel = profiles
                .iter()
                .position(|p| get_str(p, "profile_id") == active_id)
                .unwrap_or(0);
            if c::dropdown(ui, pal, "profile", &mut sel, &opts) {
                let pid = get_str(&profiles[sel], "profile_id");
                send_feature(
                    "nodes",
                    "profile_select",
                    Some(pid.clone()),
                    revision,
                    json!({"profile_id":pid}),
                );
                st.checked.clear();
                st.preview = None;
                st.edit_open = false;
                st.group_open = false;
            }
        }
        // Publish / undo banners.
        if let Some(pubstate) = snap.get("publish").filter(|v| !v.is_null()) {
            let msg = if get_bool(pubstate, "ok") {
                fmt(
                    feature_locales::NODES,
                    "ui.publish_ok",
                    &[("time", &get_u64(pubstate, "at_ms").to_string())],
                )
            } else if get_bool(pubstate, "stale") {
                nod("ui.publish_stale").to_owned()
            } else {
                fmt(
                    feature_locales::NODES,
                    "ui.publish_failed",
                    &[("error", &get_str(pubstate, "error"))],
                )
            };
            hint(ui, pal, &msg);
        }
        if let Some(undo) = snap.get("undo_delete").filter(|v| !v.is_null()) {
            ui.text(nod("ui.undo_delete_banner").to_owned())
                .text_color(pal.warn);
            hint(ui, pal, &get_str(undo, "label"));
            if c::action(ui, nod("ui.undo_delete"), true) {
                send_feature(
                    "nodes",
                    "undo_delete",
                    Some(active_id.clone()),
                    revision,
                    json!({}),
                );
            }
        }
        if !st.error.is_empty() {
            ui.text(st.error.clone()).text_color(pal.danger);
        }
        let busy = app.status.library.busy;
        let needs_node = get_str(&active, "stage") == "custom"
            && get_u64(&active, "node_count") == 0
            && active
                .get("providers")
                .and_then(Value::as_object)
                .is_none_or(|o| o.is_empty());
        if c::primary_action(
            ui,
            strings.studio.publish,
            !needs_node && st.preview.is_none() && !busy && !active_id.is_empty(),
        ) {
            send_feature(
                "nodes",
                "activate",
                Some(active_id.clone()),
                revision,
                json!({}),
            );
            app.notify(ToastLevel::Success, strings.common.saved);
        }
        if needs_node && st.tab != 4 && !st.edit_open && !profiles.is_empty() {
            st.tab = 4;
        }

        // Preview transaction card.
        if let Some(pv) = st.preview.clone() {
            c::card(ui, pal, |ui| {
                c::section_label(ui, pal, nod("ui.preview_banner"));
                hint(
                    ui,
                    pal,
                    &format!("{} · {}", pv.intent, &pv.digest[..pv.digest.len().min(12)]),
                );
                ui.row().gap(8.0).children(|ui| {
                    if c::primary_action(ui, nod("action.confirm"), true) {
                        send_feature(
                            "nodes", "confirm", Some(pv.profile_id.clone()), revision,
                            json!({"preview_id":pv.id,"digest":pv.digest,"profile_id":pv.profile_id}),
                        );
                        st.preview = None;
                        app.notify(ToastLevel::Success, strings.common.saved);
                    }
                    if c::ghost_action(ui, strings.common.cancel, true) {
                        send_feature(
                            "nodes", "cancel_preview", Some(pv.profile_id.clone()), revision,
                            json!({"preview_id":pv.id}),
                        );
                        st.preview = None;
                    }
                });
            });
        }

        let tabs = [
            nod("ui.tab_nodes"),
            nod("ui.tab_groups"),
            nod("ui.tab_delay"),
            nod("ui.tab_bulk"),
            nod("ui.tab_local"),
            nod("ui.tab_history"),
        ];
        c::segmented_bar(ui, pal, nod("ui.tab_nodes"), &mut st.tab, &tabs);
        match st.tab {
            1 => render_groups(ui, app, pal, &mut st, &snap, &active, &active_id, revision),
            2 => render_delay(ui, app, pal, &mut st, &snap, &active, &active_id, revision),
            3 => render_bulk(ui, app, pal, &mut st, &active_id, revision),
            4 => render_local(ui, app, pal, &mut st, &snap, &active, &active_id, revision),
            5 => render_history(ui, pal, &snap, &active),
            _ => render_nodes(ui, app, pal, &mut st, &snap, &active, &active_id, revision),
        }
        with_state(|s| s.nodes = st);
    }

    fn transition(
        st: &NodesState,
        active_id: &str,
        revision: u64,
        node_id: &str,
        transition: &str,
    ) {
        let _ = st;
        send_feature(
            "nodes",
            "local_transition",
            Some(active_id.to_owned()),
            revision,
            json!({"node_id":node_id,"transition":transition}),
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn render_nodes(
        ui: &mut Ui<'_>,
        _app: &mut CpuiApp,
        pal: &Palette,
        st: &mut NodesState,
        snap: &Value,
        active: &Value,
        active_id: &str,
        revision: u64,
    ) {
        let strings = clashlite::i18n::t();
        c::search_field(ui, pal, &mut st.search, nod("ui.search_placeholder"));
        let sorts = [
            nod("ui.sort_default"),
            nod("ui.sort_name"),
            nod("ui.sort_delay"),
        ];
        c::segmented_bar(ui, pal, nod("ui.sort_default"), &mut st.sort_idx, &sorts);
        c::switch_tile(
            ui,
            pal,
            nod("ui.hide_timeouts"),
            "",
            &mut st.hide_timeouts,
            true,
        );
        let mut nodes: Vec<Value> = get_arr(active, "nodes").to_vec();
        let q = st.search.trim().to_lowercase();
        nodes.retain(|n| {
            if q.is_empty() {
                return true;
            }
            [
                get_str(n, "name"),
                get_str(n, "kind"),
                get_str(n, "region"),
                get_str(n, "provider"),
            ]
            .iter()
            .any(|f| f.to_lowercase().contains(&q))
        });
        if st.hide_timeouts {
            nodes.retain(|n| {
                n.get("delay")
                    .and_then(|d| d.get("status"))
                    .and_then(Value::as_str)
                    != Some("timeout")
            });
        }
        match st.sort_idx {
            1 => nodes.sort_by_key(|a| get_str(a, "name")),
            2 => nodes.sort_by_key(|n| {
                n.get("delay")
                    .and_then(|d| d.get("delay_ms"))
                    .and_then(Value::as_u64)
                    .unwrap_or(u64::MAX)
            }),
            _ => {}
        }
        ui.text(fmt(
            feature_locales::NODES,
            "ui.count",
            &[("count", &nodes.len().to_string())],
        ))
        .text_size(tokens::TEXT_SMALL)
        .text_color(pal.muted);
        if c::action(ui, nod("ui.select_visible"), !nodes.is_empty()) {
            st.checked = nodes.iter().map(|n| get_str(n, "node_id")).collect();
        }
        if c::action(ui, nod("ui.clear_selection"), !st.checked.is_empty()) {
            st.checked.clear();
        }
        if nodes.is_empty() {
            empty_line(ui, pal, nod("ui.empty_nodes"));
        }
        // Editor (edit existing local node).
        if st.edit_open {
            render_node_editor(ui, pal, st, snap, active_id, revision, true);
        }
        if !nodes.is_empty() {
            c::card(ui, pal, |ui| {
                for (idx, node) in nodes.iter().take(120).enumerate() {
                    if idx > 0 {
                        c::divider(ui, pal);
                    }
                    let node_id = get_str(node, "node_id");
                    let name = get_str(node, "name");
                    let mut checked = st.checked.contains(&node_id);
                    let delay = node.get("delay").cloned().unwrap_or(Value::Null);
                    let delay_text = if delay.is_null() {
                        String::new()
                    } else if let Some(ms) = delay.get("delay_ms").and_then(Value::as_u64) {
                        fmt(
                            feature_locales::NODES,
                            "node.delay_ms",
                            &[("ms", &ms.to_string())],
                        )
                    } else {
                        get_str(&delay, "status")
                    };
                    ui.row().gap(8.0).items_center().children(|ui| {
                        if c::toggle(ui, pal, &name, &mut checked, true) {
                            if checked {
                                if !st.checked.contains(&node_id) {
                                    st.checked.push(node_id.clone());
                                }
                            } else {
                                st.checked.retain(|id| id != &node_id);
                            }
                        }
                        ui.column().gap(2.0).children(|ui| {
                            c::row_label(ui, pal, &name);
                            hint(
                                ui,
                                pal,
                                &format!(
                                    "{} · {} · {}",
                                    get_str(node, "kind"),
                                    get_str(node, "region"),
                                    delay_text
                                ),
                            );
                            if get_bool(node, "disabled") {
                                ui.text(nod("node.disabled").to_owned())
                                    .text_size(tokens::TEXT_SMALL)
                                    .text_color(pal.warn);
                            }
                            if get_bool(node, "deleted") {
                                ui.text(nod("node.deleted").to_owned())
                                    .text_size(tokens::TEXT_SMALL)
                                    .text_color(pal.danger);
                            }
                            if get_bool(node, "local_override") {
                                hint(ui, pal, nod("ui.local_override"));
                            }
                        });
                    });
                    ui.row().gap(6.0).children(|ui| {
                        if get_bool(node, "deleted") {
                            if c::compact(ui, nod("node.restore"), true) {
                                transition(st, active_id, revision, &node_id, "restore");
                            }
                        } else if get_bool(node, "disabled") {
                            if c::compact(ui, nod("node.enable"), true) {
                                transition(st, active_id, revision, &node_id, "enable");
                            }
                        } else if c::compact(ui, nod("node.disable"), true) {
                            transition(st, active_id, revision, &node_id, "disable");
                        }
                        if get_str(node, "origin") == "subscription"
                            && !get_bool(node, "deleted")
                            && c::compact(ui, nod("node.reset"), true)
                        {
                            transition(st, active_id, revision, &node_id, "reset");
                        }
                        if c::compact(ui, nod("node.edit"), true) {
                            st.edit_open = true;
                            st.edit_node_id = node_id.clone();
                            st.edit_name = name.clone();
                            let kinds = kind_names(snap);
                            st.edit_kind_idx = kinds
                                .iter()
                                .position(|(_, label)| label == &get_str(node, "kind"))
                                .unwrap_or(0);
                            // kind_names labels are localized; resolve by raw kind list instead.
                            let raw_kinds: Vec<String> = get_arr(snap, "node_kinds")
                                .iter()
                                .map(|k| get_str(k, "kind"))
                                .collect();
                            if let Some(pos) =
                                raw_kinds.iter().position(|k| k == &get_str(node, "kind"))
                            {
                                st.edit_kind_idx = pos;
                            }
                            if let Some(fields) = node.get("fields").and_then(Value::as_object) {
                                st.edit_server = fields
                                    .get("server")
                                    .and_then(Value::as_str)
                                    .unwrap_or_default()
                                    .to_owned();
                                st.edit_port =
                                    fields.get("port").map(Value::to_string).unwrap_or_default();
                                st.edit_fields = kind_specs(snap, st.edit_kind_idx)
                                    .iter()
                                    .filter(|s| {
                                        let k = get_str(s, "key");
                                        !matches!(k.as_str(), "name" | "server" | "port")
                                    })
                                    .map(|s| {
                                        let k = get_str(s, "key");
                                        let secret = get_bool(s, "secret");
                                        let v = if secret {
                                            String::new()
                                        } else {
                                            fields
                                                .get(&k)
                                                .map(|v| {
                                                    v.as_str()
                                                        .map(str::to_owned)
                                                        .unwrap_or_else(|| v.to_string())
                                                })
                                                .unwrap_or_default()
                                        };
                                        (k, v)
                                    })
                                    .collect();
                            }
                        }
                        if c::compact(ui, nod("node.duplicate"), true) {
                            send_preview(
                                st,
                                "local_duplicate",
                                active_id,
                                revision,
                                json!({"node_id":node_id}),
                            );
                        }
                        if c::danger_action(ui, nod("node.delete"), true) {
                            send_preview(
                                st,
                                "node_delete",
                                active_id,
                                revision,
                                json!({"node_id":node_id}),
                            );
                        }
                    });
                }
            });
        }
        let _ = strings;
    }

    fn render_node_editor(
        ui: &mut Ui<'_>,
        pal: &Palette,
        st: &mut NodesState,
        snap: &Value,
        active_id: &str,
        revision: u64,
        is_edit: bool,
    ) {
        let strings = clashlite::i18n::t();
        c::card(ui, pal, |ui| {
            c::card_title(ui, pal, nod("ui.edit_node"));
            field_label(ui, pal, nod("node.name"));
            c::field(ui, pal, &mut st.edit_name, "", false);
            let kinds = kind_names(snap);
            let mut sel = st.edit_kind_idx.min(kinds.len().saturating_sub(1));
            if c::dropdown(ui, pal, "kind", &mut sel, &kinds) {
                st.edit_kind_idx = sel;
                st.edit_fields = kind_specs(snap, sel)
                    .iter()
                    .filter(|s| {
                        let k = get_str(s, "key");
                        !matches!(k.as_str(), "name" | "server" | "port")
                    })
                    .map(|s| (get_str(s, "key"), String::new()))
                    .collect();
            }
            let kind = kind_name(snap, st.edit_kind_idx);
            if kind != "direct" {
                field_label(ui, pal, nod("node.server"));
                c::field(ui, pal, &mut st.edit_server, "", false);
                field_label(ui, pal, nod("node.port"));
                c::field(ui, pal, &mut st.edit_port, "", false);
            }
            for (key, value) in &mut st.edit_fields {
                field_label(ui, pal, key);
                c::field(ui, pal, value, "", false);
            }
            if is_edit {
                hint(ui, pal, nod("ui.keep_secret_hint"));
            }
            field_label(ui, pal, nod("ui.local_extra"));
            c::multiline_field(ui, pal, &mut st.edit_extra, "{}", 3, true);
            ui.row().gap(8.0).children(|ui| {
                if c::ghost_action(ui, strings.common.cancel, true) {
                    st.edit_open = false;
                }
                if c::primary_action(ui, strings.common.save, true) {
                    if st.edit_name.trim().is_empty() {
                        st.error = nod("err.node_name_empty").to_owned();
                        return;
                    }
                    let extra = match parse_extra(&st.edit_extra) {
                        Ok(m) => m,
                        Err(e) => {
                            st.error = e;
                            return;
                        }
                    };
                    let mut patch = extra;
                    patch.insert("name".into(), json!(st.edit_name.trim()));
                    patch.insert("type".into(), json!(kind_name(snap, st.edit_kind_idx)));
                    if kind_name(snap, st.edit_kind_idx) != "direct" {
                        if !st.edit_server.trim().is_empty() {
                            patch.insert("server".into(), json!(st.edit_server.trim()));
                        }
                        if let Ok(p) = st.edit_port.trim().parse::<u64>() {
                            patch.insert("port".into(), json!(p));
                        }
                    }
                    let specs = kind_specs(snap, st.edit_kind_idx);
                    if let Err(e) = apply_field_bindings(&mut patch, &st.edit_fields, &specs) {
                        st.error = e;
                        return;
                    }
                    st.error.clear();
                    let payload = if is_edit {
                        json!({"node_id":st.edit_node_id,"patch":patch})
                    } else {
                        json!({"node":patch})
                    };
                    send_preview(
                        st,
                        if is_edit { "local_edit" } else { "local_add" },
                        active_id,
                        revision,
                        payload,
                    );
                    st.edit_open = false;
                }
            });
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn render_groups(
        ui: &mut Ui<'_>,
        app: &mut CpuiApp,
        pal: &Palette,
        st: &mut NodesState,
        snap: &Value,
        active: &Value,
        active_id: &str,
        revision: u64,
    ) {
        let strings = clashlite::i18n::t();
        let groups: Vec<Value> = get_arr(active, "groups").to_vec();
        if c::primary_action(ui, nod("group.new"), true) {
            st.group_open = true;
            st.group_editing_old.clear();
            st.group_name.clear();
            st.group_type_idx = 0;
            st.group_sources = vec![(0, String::new())];
            st.group_excludes.clear();
        }
        if st.group_open {
            render_group_editor(ui, pal, st, active_id, revision);
        }
        for group in &groups {
            let gname = get_str(group, "name");
            let gkind = get_str(group, "kind");
            c::card(ui, pal, |ui| {
                ui.row().gap(8.0).children(|ui| {
                    ui.column().gap(2.0).children(|ui| {
                        c::row_label(ui, pal, &gname);
                        hint(
                            ui,
                            pal,
                            &format!(
                                "{} · {}",
                                gkind,
                                fmt(
                                    feature_locales::NODES,
                                    "group.members_count",
                                    &[("count", &get_arr(group, "members").len().to_string())]
                                )
                            ),
                        );
                        for inv in get_arr(group, "invalid") {
                            ui.text(get_str(inv, "message"))
                                .text_size(tokens::TEXT_SMALL)
                                .text_color(pal.danger);
                        }
                        let empty_reason = get_str(group, "empty_reason");
                        if !empty_reason.is_empty() {
                            hint(ui, pal, &empty_reason);
                        }
                    });
                    if c::compact(ui, strings.common.edit, true) {
                        st.group_open = true;
                        st.group_editing_old = gname.clone();
                        st.group_name = gname.clone();
                        st.group_type_idx =
                            GROUP_TYPES.iter().position(|t| *t == gkind).unwrap_or(0);
                        let def = group.get("def").cloned().unwrap_or(Value::Null);
                        let rows = |key: &str| -> Vec<(usize, String)> {
                            def.get(key)
                                .and_then(Value::as_array)
                                .map(|a| {
                                    a.iter()
                                        .map(|s| {
                                            let k = SOURCE_KINDS
                                                .iter()
                                                .position(|x| *x == get_str(s, "kind"))
                                                .unwrap_or(0);
                                            (k, source_value(s))
                                        })
                                        .collect()
                                })
                                .unwrap_or_default()
                        };
                        st.group_sources = rows("sources");
                        if st.group_sources.is_empty() {
                            st.group_sources = vec![(0, String::new())];
                        }
                        st.group_excludes = rows("excludes");
                        st.group_url = get_str(&def, "url");
                        if st.group_url.is_empty() {
                            st.group_url = "https://www.gstatic.com/generate_204".into();
                        }
                        st.group_interval = def
                            .get("interval")
                            .map(Value::to_string)
                            .unwrap_or_else(|| "300".into());
                        st.group_tolerance = def
                            .get("tolerance")
                            .map(Value::to_string)
                            .unwrap_or_else(|| "50".into());
                        st.group_strategy_idx = if get_str(&def, "strategy") == "consistent-hashing"
                        {
                            1
                        } else {
                            0
                        };
                    }
                    if c::compact(ui, nod("group.duplicate"), true) {
                        send_preview(
                            st,
                            "group_duplicate",
                            active_id,
                            revision,
                            json!({"name":gname}),
                        );
                    }
                    if c::danger_action(ui, nod("group.delete"), true) {
                        send_preview(
                            st,
                            "group_delete",
                            active_id,
                            revision,
                            json!({"name":gname}),
                        );
                    }
                });
                // Members (select groups are clickable selection_save targets).
                let members: Vec<Value> = get_arr(group, "members").to_vec();
                if gkind == "select" {
                    c::search_field(
                        ui,
                        pal,
                        &mut st.group_search,
                        nod("group.search_placeholder"),
                    );
                    let q = st.group_search.trim().to_lowercase();
                    for m in members.iter().take(120) {
                        let mname = get_str(m, "name");
                        if !q.is_empty() && !mname.to_lowercase().contains(&q) {
                            continue;
                        }
                        if c::compact(ui, &mname, true) {
                            send_feature(
                                "nodes",
                                "selection_save",
                                Some(active_id.to_owned()),
                                revision,
                                json!({"group":gname,"member_id":get_str(m, "member_id")}),
                            );
                        }
                    }
                } else {
                    hint(ui, pal, nod("group.auto_selection_hint"));
                    for m in members.iter().take(20) {
                        hint(ui, pal, &get_str(m, "name"));
                    }
                }
            });
        }
        if groups.is_empty() {
            empty_line(ui, pal, nod("group.empty"));
        }
        let _ = app;
        let _ = snap;
    }

    fn render_group_editor(
        ui: &mut Ui<'_>,
        pal: &Palette,
        st: &mut NodesState,
        active_id: &str,
        revision: u64,
    ) {
        let strings = clashlite::i18n::t();
        c::card(ui, pal, |ui| {
            c::card_title(ui, pal, nod("group.edit"));
            field_label(ui, pal, nod("group.name"));
            c::field(ui, pal, &mut st.group_name, "", false);
            let type_labels: Vec<&str> = GROUP_TYPES.iter().map(|t| strategy_label_of(t)).collect();
            c::segmented_bar(
                ui,
                pal,
                nod("group.type"),
                &mut st.group_type_idx,
                &type_labels,
            );
            let gtype = GROUP_TYPES[st.group_type_idx.min(3)];
            field_label(ui, pal, nod("group.sources"));
            let mut remove_src: Option<usize> = None;
            let sources_len = st.group_sources.len();
            for (i, (kind_idx, value)) in st.group_sources.iter_mut().enumerate() {
                let mut sel = *kind_idx;
                let opts: Vec<(usize, String)> = SOURCE_KINDS
                    .iter()
                    .enumerate()
                    .map(|(j, k)| (j, (*k).to_owned()))
                    .collect();
                if c::dropdown(ui, pal, "source", &mut sel, &opts) {
                    *kind_idx = sel;
                }
                c::field(ui, pal, value, "", false);
                if c::compact(ui, strings.common.remove, sources_len > 1) {
                    remove_src = Some(i);
                }
            }
            if let Some(i) = remove_src {
                st.group_sources.remove(i);
            }
            if c::action(ui, nod("group.add_source"), true) {
                st.group_sources.push((0, String::new()));
            }
            field_label(ui, pal, nod("group.excludes"));
            let mut remove_exc: Option<usize> = None;
            for (i, (kind_idx, value)) in st.group_excludes.iter_mut().enumerate() {
                let mut sel = *kind_idx;
                let opts: Vec<(usize, String)> = SOURCE_KINDS
                    .iter()
                    .enumerate()
                    .filter(|(j, _)| *j != 0)
                    .map(|(j, k)| (j, (*k).to_owned()))
                    .collect();
                if c::dropdown(ui, pal, "exclude", &mut sel, &opts) {
                    *kind_idx = sel;
                }
                c::field(ui, pal, value, "", false);
                if c::compact(ui, strings.common.remove, true) {
                    remove_exc = Some(i);
                }
            }
            if let Some(i) = remove_exc {
                st.group_excludes.remove(i);
            }
            if c::action(ui, nod("group.add_exclude"), true) {
                st.group_excludes.push((1, String::new()));
            }
            if gtype != "select" {
                field_label(ui, pal, nod("group.url"));
                c::field(ui, pal, &mut st.group_url, "", false);
                field_label(ui, pal, nod("group.interval"));
                c::field(ui, pal, &mut st.group_interval, "", false);
            }
            if gtype == "url-test" {
                field_label(ui, pal, nod("group.tolerance"));
                c::field(ui, pal, &mut st.group_tolerance, "", false);
            }
            if gtype == "load-balance" {
                let strategies = [
                    nod("group.strategy_round_robin"),
                    nod("group.strategy_consistent_hashing"),
                ];
                c::segmented_bar(
                    ui,
                    pal,
                    nod("group.strategy"),
                    &mut st.group_strategy_idx,
                    &strategies,
                );
            }
            ui.row().gap(8.0).children(|ui| {
                if c::ghost_action(ui, strings.common.cancel, true) {
                    st.group_open = false;
                }
                if c::primary_action(ui, strings.common.save, true) {
                    let name = st.group_name.trim();
                    if name.is_empty() {
                        st.error = nod("err.group_name_empty").to_owned();
                        return;
                    }
                    if st.group_sources.iter().any(|(_, v)| v.trim().is_empty()) {
                        st.error = nod("err.source_value_required").to_owned();
                        return;
                    }
                    let mut group = json!({
                        "name":name,
                        "type":gtype,
                        "sources":st.group_sources.iter().map(|(k, v)| source_json(*k, v)).collect::<Vec<_>>(),
                        "excludes":st.group_excludes.iter().map(|(k, v)| source_json(*k, v)).collect::<Vec<_>>()
                    });
                    if gtype != "select" {
                        let interval: u64 = match st.group_interval.trim().parse() {
                            Ok(n) => n,
                            Err(_) => {
                                st.error = nod("ui.number_invalid").to_owned();
                                return;
                            }
                        };
                        group["url"] = json!(st.group_url.trim());
                        group["interval"] = json!(interval);
                    }
                    if gtype == "url-test" {
                        match st.group_tolerance.trim().parse::<u64>() {
                            Ok(n) => group["tolerance"] = json!(n),
                            Err(_) => {
                                st.error = nod("ui.number_invalid").to_owned();
                                return;
                            }
                        }
                    }
                    if gtype == "load-balance" {
                        group["strategy"] = json!(if st.group_strategy_idx == 1 {
                            "consistent-hashing"
                        } else {
                            "round-robin"
                        });
                    }
                    st.error.clear();
                    let mut payload = json!({"group":group});
                    if !st.group_editing_old.is_empty() {
                        payload["old_name"] = json!(st.group_editing_old);
                    }
                    send_preview(st, "group_save", active_id, revision, payload);
                    st.group_open = false;
                }
            });
        });
    }

    fn strategy_label_of(kind: &str) -> &'static str {
        let gt = &clashlite::i18n::t().groups;
        match kind {
            "url-test" => gt.kind_url_test,
            "fallback" => gt.kind_fallback,
            "load-balance" => gt.kind_load_balance,
            _ => gt.kind_selector,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_delay(
        ui: &mut Ui<'_>,
        app: &mut CpuiApp,
        pal: &Palette,
        st: &mut NodesState,
        snap: &Value,
        active: &Value,
        active_id: &str,
        revision: u64,
    ) {
        let strings = clashlite::i18n::t();
        field_label(ui, pal, nod("delay.timeout"));
        c::field(ui, pal, &mut st.delay_timeout, "2000", false);
        let scopes = [
            nod("delay.scope_all"),
            nod("delay.scope_selected"),
            nod("delay.scope_group"),
        ];
        c::segmented_bar(
            ui,
            pal,
            nod("delay.scope"),
            &mut st.delay_scope_idx,
            &scopes,
        );
        if st.delay_scope_idx == 2 {
            let groups: Vec<Value> = get_arr(active, "groups").to_vec();
            let opts: Vec<(usize, String)> = groups
                .iter()
                .enumerate()
                .map(|(i, g)| (i, get_str(g, "name")))
                .collect();
            let mut sel = groups
                .iter()
                .position(|g| get_str(g, "name") == st.delay_group)
                .unwrap_or(0);
            if !opts.is_empty() && c::dropdown(ui, pal, nod("delay.scope_group"), &mut sel, &opts) {
                st.delay_group = get_str(&groups[sel], "name");
            }
        }
        ui.row().gap(8.0).children(|ui| {
            if c::primary_action(ui, nod("delay.start"), !active_id.is_empty()) {
                let timeout_ms: u64 = match st.delay_timeout.trim().parse() {
                    Ok(n) => n,
                    Err(_) => {
                        st.error = nod("ui.number_invalid").to_owned();
                        return;
                    }
                };
                st.error.clear();
                let mut payload = json!({"timeout_ms":timeout_ms});
                match st.delay_scope_idx {
                    1 => payload["node_ids"] = json!(st.checked),
                    2 => payload["group"] = json!(st.delay_group),
                    _ => {}
                }
                send_feature(
                    "nodes",
                    "delay_start",
                    Some(active_id.to_owned()),
                    revision,
                    payload,
                );
            }
        });
        for batch in get_arr(active, "delay_batches") {
            hint(
                ui,
                pal,
                &format!(
                    "{} · {} · {}/{}",
                    get_str(batch, "status"),
                    get_str(batch, "group"),
                    get_u64(batch, "done"),
                    get_u64(batch, "total")
                ),
            );
            if get_str(batch, "status") == "running" && c::action(ui, strings.common.stop, true) {
                send_feature(
                    "nodes",
                    "delay_cancel",
                    Some(active_id.to_owned()),
                    revision,
                    json!({"batch_id":get_str(batch, "batch_id")}),
                );
            }
        }
        let _ = (app, snap);
    }

    fn render_bulk(
        ui: &mut Ui<'_>,
        app: &mut CpuiApp,
        pal: &Palette,
        st: &mut NodesState,
        active_id: &str,
        revision: u64,
    ) {
        let strings = clashlite::i18n::t();
        let filters = [
            nod("bulk.filter_all"),
            nod("bulk.filter_region"),
            nod("bulk.filter_keyword"),
            nod("bulk.filter_regex"),
            nod("bulk.filter_provider"),
        ];
        c::segmented_bar(
            ui,
            pal,
            nod("bulk.filter"),
            &mut st.bulk_filter_idx,
            &filters,
        );
        if st.bulk_filter_idx > 0 {
            c::field(ui, pal, &mut st.bulk_filter_value, "", false);
        }
        let ops = [
            nod("bulk.op_rename_literal"),
            nod("bulk.op_prefix"),
            nod("bulk.op_suffix"),
            nod("bulk.op_disable"),
            nod("bulk.op_enable"),
            nod("bulk.op_delete"),
            nod("bulk.op_restore"),
        ];
        c::segmented_bar(ui, pal, nod("bulk.op"), &mut st.bulk_op_idx, &ops);
        match st.bulk_op_idx {
            0..=2 => {
                c::field(ui, pal, &mut st.bulk_find, nod("bulk.find"), false);
                c::field(ui, pal, &mut st.bulk_replace, nod("bulk.replace"), false);
            }
            5 => {
                c::field(
                    ui,
                    pal,
                    &mut st.bulk_value,
                    nod("ui.delete_replacement"),
                    false,
                );
            }
            _ => {}
        }
        if c::primary_action(ui, nod("bulk.apply"), !active_id.is_empty()) {
            let filter_kind =
                ["all", "region", "keyword", "regex", "provider"][st.bulk_filter_idx.min(4)];
            let op_kind = [
                "rename_literal",
                "prefix",
                "suffix",
                "disable",
                "enable",
                "delete",
                "restore",
            ][st.bulk_op_idx.min(6)];
            let mut payload = json!({
                "filter":{"kind":filter_kind,"value":st.bulk_filter_value.trim()},
                "op":{"kind":op_kind,"find":st.bulk_find,"replace":st.bulk_replace,"value":st.bulk_value.trim()}
            });
            if op_kind == "delete" && !st.bulk_value.trim().is_empty() {
                payload["replacement_node_id"] = json!(st.bulk_value.trim());
            }
            send_preview(st, "bulk_apply", active_id, revision, payload);
            app.notify(ToastLevel::Success, strings.common.saved);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_local(
        ui: &mut Ui<'_>,
        app: &mut CpuiApp,
        pal: &Palette,
        st: &mut NodesState,
        snap: &Value,
        active: &Value,
        active_id: &str,
        revision: u64,
    ) {
        let strings = clashlite::i18n::t();
        // Add-local-node form (reuses the node editor drafts via edit_* state).
        if c::primary_action(ui, nod("node.add_local"), true) {
            st.edit_open = true;
            st.edit_node_id.clear();
            st.edit_name.clear();
            st.edit_server.clear();
            st.edit_port.clear();
            st.edit_extra = "{}".into();
            st.edit_fields = kind_specs(snap, st.edit_kind_idx)
                .iter()
                .filter(|s| {
                    let k = get_str(s, "key");
                    !matches!(k.as_str(), "name" | "server" | "port")
                })
                .map(|s| (get_str(s, "key"), String::new()))
                .collect();
        }
        if st.edit_open && st.edit_node_id.is_empty() {
            render_node_editor(ui, pal, st, snap, active_id, revision, false);
        }
        // Local rules editor.
        c::card(ui, pal, |ui| {
            c::section_label(ui, pal, nod("ui.local_rules"));
            let mut remove_idx: Option<usize> = None;
            for (i, (kind_idx, value, target)) in st.rules.iter_mut().enumerate() {
                let mut sel = *kind_idx;
                let opts: Vec<(usize, String)> = RULE_KINDS
                    .iter()
                    .enumerate()
                    .map(|(j, k)| (j, (*k).to_owned()))
                    .collect();
                if c::dropdown(ui, pal, "kind", &mut sel, &opts) {
                    *kind_idx = sel;
                }
                c::field(ui, pal, value, "", false);
                c::field(ui, pal, target, "", false);
                if c::compact(ui, strings.common.remove, true) {
                    remove_idx = Some(i);
                }
            }
            if let Some(i) = remove_idx {
                st.rules.remove(i);
            }
            if c::action(ui, nod("ui.add_rule"), true) {
                st.rules.push((1, String::new(), String::new()));
            }
            if c::primary_action(ui, strings.common.save, true) {
                let rules: Vec<Value> = st
                    .rules
                    .iter()
                    .map(|(k, v, t)| {
                        let kind = RULE_KINDS[*k];
                        json!({
                            "kind":kind,
                            "value":if kind == "MATCH" { "" } else { v.trim() },
                            "target":t.trim()
                        })
                    })
                    .collect();
                send_preview(
                    st,
                    "rules_save",
                    active_id,
                    revision,
                    json!({"rules":rules}),
                );
            }
        });
        // Seed rules from snapshot once when the editor is empty.
        if st.rules.is_empty() {
            st.rules = get_arr(active, "rules_editable")
                .iter()
                .map(|r| {
                    let k = RULE_KINDS
                        .iter()
                        .position(|x| *x == get_str(r, "kind"))
                        .unwrap_or(0);
                    (k, get_str(r, "value"), get_str(r, "target"))
                })
                .collect();
        }
        let _ = app;
    }

    fn render_history(ui: &mut Ui<'_>, pal: &Palette, snap: &Value, active: &Value) {
        c::card(ui, pal, |ui| {
            c::section_label(ui, pal, nod("ui.tab_history"));
            hint(
                ui,
                pal,
                &format!(
                    "{}: {}",
                    nod("ui.status_schema"),
                    get_u64(snap, "schema_version")
                ),
            );
            hint(
                ui,
                pal,
                &format!(
                    "{}: {}",
                    nod("ui.status_initialized"),
                    get_bool(snap, "initialized")
                ),
            );
            if let Some(local) = active.get("local") {
                hint(
                    ui,
                    pal,
                    &format!(
                        "{}: +{} / ~{} / ×{} / {}",
                        nod("ui.local_override"),
                        get_arr(local, "added").len(),
                        get_arr(local, "edits").len(),
                        get_arr(local, "disabled").len(),
                        get_arr(local, "deleted").len()
                    ),
                );
            }
            for batch in get_arr(active, "delay_batches") {
                hint(
                    ui,
                    pal,
                    &format!(
                        "{} · {} · {}/{} · {}",
                        get_str(batch, "batch_id"),
                        get_str(batch, "status"),
                        get_u64(batch, "done"),
                        get_u64(batch, "total"),
                        get_str(batch, "group")
                    ),
                );
            }
        });
    }
}

// ============================ MIGRATION =====================================

#[derive(Clone)]
struct MigrationState {
    panel: usize,
    path: String,
    include_prefs: bool,
    include_dns: bool,
    include_links: bool,
    excluded: Vec<String>,
    active_choice: Option<String>,
    fingerprint_seen: String,
    confirm_apply: bool,
    confirm_undo: bool,
    confirm_discard: bool,
    confirm_webdav_clear: bool,
    confirm_restore: String,
    dv_endpoint: String,
    dv_user: String,
    dv_password: String,
    dv_remote: String,
    dv_keep: String,
    dv_seeded: bool,
}

impl Default for MigrationState {
    fn default() -> Self {
        Self {
            panel: 0,
            path: String::new(),
            include_prefs: true,
            include_dns: true,
            include_links: false,
            excluded: Vec::new(),
            active_choice: None,
            fingerprint_seen: String::new(),
            confirm_apply: false,
            confirm_undo: false,
            confirm_discard: false,
            confirm_webdav_clear: false,
            confirm_restore: String::new(),
            dv_endpoint: String::new(),
            dv_user: String::new(),
            dv_password: String::new(),
            dv_remote: String::new(),
            dv_keep: "5".into(),
            dv_seeded: false,
        }
    }
}

mod migration {
    use super::*;

    fn selection(st: &MigrationState, profiles: &[Value]) -> Vec<String> {
        let mut out: Vec<String> = profiles
            .iter()
            .filter(|p| get_bool(p, "valid") && !st.excluded.contains(&get_str(p, "stable")))
            .map(|p| get_str(p, "stable"))
            .collect();
        out.sort();
        out.dedup();
        out
    }

    fn preview_payload(st: &MigrationState, profiles: &[Value]) -> Value {
        let mut p = json!({"include_prefs":st.include_prefs,"include_dns":st.include_dns});
        if !st.excluded.is_empty() {
            p["selected_candidates"] = json!(selection(st, profiles));
        }
        if let Some(choice) = &st.active_choice {
            p["active_candidate"] = json!(choice);
        }
        p
    }

    pub(super) fn render(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette) {
        let strings = clashlite::i18n::t();
        let snap = clashlite::features::migration::snapshot();
        let revision = get_u64(&snap, "revision");
        let mut st = with_state(|s| s.migration.clone());
        let source = snap.get("source").cloned().unwrap_or(Value::Null);
        let fingerprint = get_str(&source, "fingerprint");
        if !fingerprint.is_empty() && fingerprint != st.fingerprint_seen {
            st.fingerprint_seen = fingerprint.clone();
            st.excluded.clear();
            st.active_choice = None;
            st.confirm_apply = false;
            st.confirm_undo = false;
            st.path = get_str(&snap, "source_path");
        }
        if st.path.is_empty() {
            st.path = get_str(&snap, "source_path");
        }
        let panels = [mig("ui.heading"), mig("ui.webdav_title")];
        c::segmented_bar(ui, pal, mig("ui.heading"), &mut st.panel, &panels);
        if st.panel == 1 {
            render_webdav(ui, app, pal, &mut st, &snap, revision);
            with_state(|s| s.migration = st);
            return;
        }
        heading(ui, pal, mig("ui.heading"));
        hint(ui, pal, mig("ui.intro"));
        hint(ui, pal, mig("ui.path_hint"));
        c::field(ui, pal, &mut st.path, "", false);
        ui.row().gap(8.0).children(|ui| {
            if c::primary_action(ui, mig("ui.load"), !st.path.trim().is_empty()) {
                send_feature(
                    "migration",
                    "scan",
                    None,
                    revision,
                    json!({"path":st.path.trim()}),
                );
            }
            if c::action(ui, mig("ui.clear_plan"), !source.is_null()) {
                send_feature("migration", "clear", None, revision, json!({}));
                st.excluded.clear();
                st.active_choice = None;
                st.confirm_apply = false;
            }
        });
        if !source.is_null() {
            hint(
                ui,
                pal,
                &format!(
                    "{} · {}",
                    get_str(&source, "label"),
                    get_str(&source, "format")
                ),
            );
            for note in get_arr(&source, "notes") {
                hint(ui, pal, note.as_str().unwrap_or_default());
            }
        }
        let profiles: Vec<Value> = get_arr(&snap, "profiles").to_vec();
        let has_prefs = get_bool(&snap, "has_prefs");
        let has_dns = get_bool(&snap, "has_dns");
        if has_prefs {
            c::switch_tile(ui, pal, mig("item.prefs"), "", &mut st.include_prefs, true);
        }
        if has_dns {
            c::switch_tile(ui, pal, mig("item.dns"), "", &mut st.include_dns, true);
        }
        let active_count = profiles.iter().filter(|p| get_bool(p, "active")).count();
        // No scanned profiles yet: the path hint above is the empty state;
        // skip the card entirely instead of rendering an empty void.
        if !profiles.is_empty() {
            c::card(ui, pal, |ui| {
                for (idx, p) in profiles.iter().take(20).enumerate() {
                    if idx > 0 {
                        c::divider(ui, pal);
                    }
                    let stable = get_str(p, "stable");
                    let name = get_str(p, "name");
                    let valid = get_bool(p, "valid");
                    let included = valid && !st.excluded.contains(&stable);
                    ui.row().gap(8.0).children(|ui| {
                        let label = if get_bool(p, "active") {
                            format!("{name} · {}", mig("ui.active_tag"))
                        } else {
                            name.clone()
                        };
                        if valid {
                            c::row_label(ui, pal, &label);
                        } else {
                            c::muted_caption(ui, pal, &format!("[SKIP] {label}"));
                        }
                        if valid {
                            let toggle = if included {
                                mig("ui.include_item")
                            } else {
                                mig("ui.skip_item")
                            };
                            if c::compact(ui, toggle, true) {
                                if included {
                                    st.excluded.push(stable.clone());
                                } else {
                                    st.excluded.retain(|s| s != &stable);
                                }
                                st.confirm_apply = false;
                            }
                            if active_count > 1 || st.active_choice.is_some() {
                                let chosen = st.active_choice.as_deref() == Some(stable.as_str());
                                if c::compact(ui, mig("ui.select_active"), !chosen) {
                                    st.active_choice = Some(stable.clone());
                                    st.confirm_apply = false;
                                }
                            }
                        }
                    });
                    if !valid {
                        hint(ui, pal, &get_str(p, "reason"));
                    }
                }
                if (active_count > 1 || st.active_choice.is_some())
                    && c::action(
                        ui,
                        mig("ui.active_none"),
                        st.active_choice.as_deref() != Some(""),
                    )
                {
                    st.active_choice = Some(String::new());
                    st.confirm_apply = false;
                }
            });
        }
        // Preview + plan review.
        let matches_source = {
            let sp = get_str(&snap, "source_path");
            sp.is_empty() || sp == st.path.trim()
        };
        if c::primary_action(
            ui,
            mig("ui.preview"),
            !profiles.is_empty() && matches_source,
        ) {
            send_feature(
                "migration",
                "preview_native",
                None,
                revision,
                preview_payload(&st, &profiles),
            );
        }
        let plan = snap.get("plan").cloned().unwrap_or(Value::Null);
        if !plan.is_null() {
            let summary = plan.get("summary").cloned().unwrap_or(Value::Null);
            let plan_matches = get_bool(&plan, "include_prefs") == st.include_prefs
                && get_bool(&plan, "include_dns") == st.include_dns;
            if plan_matches {
                c::card(ui, pal, |ui| {
                    c::section_label(ui, pal, mig("ui.plan_title"));
                    hint(
                        ui,
                        pal,
                        &fmt(
                            feature_locales::MIGRATION,
                            "ui.plan_profiles",
                            &[("n", &get_u64(&summary, "profiles").to_string())],
                        ),
                    );
                    hint(
                        ui,
                        pal,
                        &fmt(
                            feature_locales::MIGRATION,
                            "ui.plan_active",
                            &[("n", &get_u64(&summary, "active_profiles").to_string())],
                        ),
                    );
                    let skipped =
                        get_u64(&summary, "skipped_invalid") + get_u64(&summary, "skipped_by_user");
                    if skipped > 0 {
                        hint(
                            ui,
                            pal,
                            &fmt(
                                feature_locales::MIGRATION,
                                "ui.plan_skipped",
                                &[("n", &skipped.to_string())],
                            ),
                        );
                    }
                    if get_u64(&summary, "same_name") > 0 {
                        hint(
                            ui,
                            pal,
                            &fmt(
                                feature_locales::MIGRATION,
                                "ui.plan_same_name",
                                &[("n", &get_u64(&summary, "same_name").to_string())],
                            ),
                        );
                    }
                    if get_u64(&summary, "duplicate_names") > 0 {
                        ui.text(fmt(
                            feature_locales::MIGRATION,
                            "ui.plan_duplicate_names",
                            &[("n", &get_u64(&summary, "duplicate_names").to_string())],
                        ))
                        .text_color(pal.danger);
                    }
                    if get_bool(&summary, "active_conflict") {
                        ui.text(mig("ui.plan_active_conflict").to_owned())
                            .text_color(pal.warn);
                    }
                    let keys = summary
                        .get("prefs_changed_keys")
                        .and_then(Value::as_array)
                        .map(|a| {
                            a.iter()
                                .filter_map(Value::as_str)
                                .map(str::to_owned)
                                .collect::<Vec<_>>()
                                .join(", ")
                        })
                        .unwrap_or_default();
                    if !keys.is_empty() {
                        hint(
                            ui,
                            pal,
                            &fmt(
                                feature_locales::MIGRATION,
                                "ui.plan_prefs_changed",
                                &[("keys", &keys)],
                            ),
                        );
                    }
                    if get_bool(&summary, "dns_changed") {
                        hint(ui, pal, mig("ui.plan_dns_changed"));
                    }
                    c::switch_tile(
                        ui,
                        pal,
                        mig("ui.confirm_check"),
                        "",
                        &mut st.confirm_apply,
                        true,
                    );
                });
                let token = get_u64(&plan, "token");
                let can_apply = st.confirm_apply && get_u64(&summary, "duplicate_names") == 0;
                if c::danger_action(ui, mig("ui.apply"), can_apply) {
                    let mut payload = preview_payload(&st, &profiles);
                    payload["token"] = json!(token);
                    payload["confirm"] = json!(true);
                    send_feature("migration", "apply_native", None, revision, payload);
                    st.confirm_apply = false;
                    app.notify(ToastLevel::Success, strings.common.saved);
                }
            } else {
                hint(ui, pal, mig("ui.plan_stale"));
            }
        }
        // Restore point (undo).
        let undo = snap.get("undo").cloned().unwrap_or(Value::Null);
        if !undo.is_null() {
            c::card(ui, pal, |ui| {
                c::section_label(ui, pal, mig("ui.restore_points_title"));
                if get_bool(&undo, "interrupted") {
                    ui.text(mig("ui.undo_interrupted").to_owned())
                        .text_color(pal.warn);
                }
                if let Some(sum) = undo.get("summary") {
                    hint(ui, pal, &sum.to_string());
                }
                c::switch_tile(
                    ui,
                    pal,
                    mig("ui.undo_confirm"),
                    "",
                    &mut st.confirm_undo,
                    true,
                );
                if c::action(ui, mig("ui.undo"), st.confirm_undo) {
                    send_feature(
                        "migration",
                        "undo_native",
                        None,
                        revision,
                        json!({"id":get_u64(&undo, "id")}),
                    );
                    st.confirm_undo = false;
                }
                c::switch_tile(
                    ui,
                    pal,
                    mig("ui.discard_confirm"),
                    "",
                    &mut st.confirm_discard,
                    true,
                );
                if c::danger_action(ui, mig("ui.discard_restore_point"), st.confirm_discard) {
                    send_feature(
                        "migration",
                        "discard_undo",
                        None,
                        revision,
                        json!({"id":get_u64(&undo, "id")}),
                    );
                    st.confirm_discard = false;
                }
            });
        }
        if let Some(notice) = snap.get("notice").and_then(Value::as_str)
            && !notice.is_empty()
        {
            hint(ui, pal, notice);
        }
        if let Some(err) = snap.get("error").and_then(Value::as_str)
            && !err.is_empty()
        {
            ui.text(err.to_owned()).text_color(pal.danger);
        }
        with_state(|s| s.migration = st);
    }

    fn render_webdav(
        ui: &mut Ui<'_>,
        app: &mut CpuiApp,
        pal: &Palette,
        st: &mut MigrationState,
        snap: &Value,
        revision: u64,
    ) {
        let strings = clashlite::i18n::t();
        if !st.dv_seeded {
            if let Some(wd) = snap.get("webdav").filter(|v| !v.is_null()) {
                st.dv_endpoint = get_str(wd, "endpoint");
                st.dv_user = get_str(wd, "username");
                st.dv_remote = get_str(wd, "remote");
                st.dv_keep = wd
                    .get("keep")
                    .map(Value::to_string)
                    .unwrap_or_else(|| "5".into());
            }
            st.dv_seeded = true;
        }
        heading(ui, pal, mig("ui.webdav_title"));
        hint(ui, pal, mig("ui.remote_hint"));
        field_label(ui, pal, mig("ui.webdav_endpoint"));
        c::field(ui, pal, &mut st.dv_endpoint, "", false);
        field_label(ui, pal, mig("ui.webdav_user"));
        c::field(ui, pal, &mut st.dv_user, "", false);
        field_label(ui, pal, mig("ui.webdav_password"));
        c::masked_field(ui, pal, &mut st.dv_password, "");
        if snap
            .get("webdav")
            .and_then(|w| w.get("has_password"))
            .and_then(Value::as_bool)
            .unwrap_or(false)
        {
            hint(ui, pal, mig("ui.webdav_password_saved"));
        }
        field_label(ui, pal, mig("ui.webdav_remote"));
        c::field(ui, pal, &mut st.dv_remote, "", false);
        field_label(ui, pal, mig("ui.webdav_keep"));
        c::field(ui, pal, &mut st.dv_keep, "5", false);
        ui.row().gap(8.0).children(|ui| {
            if c::primary_action(ui, mig("ui.webdav_save"), true) {
                let keep: u64 = st.dv_keep.trim().parse().unwrap_or(5).clamp(1, 50);
                send_feature(
                    "migration",
                    "webdav_save",
                    None,
                    revision,
                    json!({
                        "endpoint":st.dv_endpoint.trim(),"username":st.dv_user.trim(),
                        "password":st.dv_password,"remote":st.dv_remote.trim(),"keep":keep
                    }),
                );
                st.dv_password.clear();
                app.notify(ToastLevel::Success, strings.common.saved);
            }
            if c::action(ui, mig("ui.webdav_test"), true) {
                send_feature("migration", "webdav_test", None, revision, json!({}));
            }
            if c::action(ui, mig("ui.webdav_list"), true) {
                send_feature("migration", "webdav_list", None, revision, json!({}));
            }
            if c::action(ui, mig("ui.webdav_clear_password"), true) {
                send_feature(
                    "migration",
                    "webdav_forget_password",
                    None,
                    revision,
                    json!({}),
                );
            }
        });
        c::switch_tile(ui, pal, mig("item.prefs"), "", &mut st.include_links, true);
        if c::action(ui, mig("ui.webdav_backup"), true) {
            send_feature(
                "migration",
                "webdav_upload",
                None,
                revision,
                json!({"include_links":st.include_links}),
            );
        }
        // Version list (restore is two-step confirmed).
        for v in get_arr(snap, "webdav_versions") {
            let name = get_str(v, "name");
            ui.row().gap(8.0).items_center().children(|ui| {
                c::row_label(ui, pal, &name);
                hint(ui, pal, &get_u64(v, "bytes").to_string());
                if st.confirm_restore == name {
                    if c::danger_action(ui, mig("ui.webdav_restore_do"), true) {
                        send_feature(
                            "migration",
                            "webdav_restore",
                            None,
                            revision,
                            json!({"name":name,"confirm":true}),
                        );
                        st.confirm_restore.clear();
                    }
                    if c::ghost_action(ui, strings.common.cancel, true) {
                        st.confirm_restore.clear();
                    }
                } else if c::action(ui, mig("ui.webdav_restore"), true) {
                    st.confirm_restore = name.clone();
                }
            });
        }
        // Clear whole WebDAV config (two-step).
        if st.confirm_webdav_clear {
            ui.text(mig("ui.webdav_remove_confirm").to_owned())
                .text_color(pal.danger);
            if c::danger_action(ui, mig("ui.webdav_remove_do"), true) {
                send_feature("migration", "webdav_clear", None, revision, json!({}));
                st.confirm_webdav_clear = false;
            }
            if c::ghost_action(ui, strings.common.cancel, true) {
                st.confirm_webdav_clear = false;
            }
        } else if c::danger_action(ui, mig("ui.webdav_remove"), true) {
            st.confirm_webdav_clear = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui_cpui::CpuiApp;
    use clashlite::preferences::Page;
    use cpui_test::{Harness, Role};

    fn harness() -> Harness<CpuiApp> {
        with_state(|s| *s = FeatState::default());
        let mut app = CpuiApp::for_test();
        app.page = Page::Settings;
        // Feature editors open as shell overlays from their entry rows.
        app.drafts.open_dialog("feature-enhance");
        Harness::new(app)
    }

    fn open_tab(h: &mut Harness<CpuiApp>, label: &str) {
        h.resize(1200, 900);
        h.click(Role::RadioButton, label);
    }

    #[test]
    fn enhance_list_and_new_rule_editor_render() {
        let mut h = harness();
        open_tab(&mut h, clashlite::i18n::t().studio.enhance_global);
        assert!(
            h.find(Role::Button, enh("enhance.v4.new_extension"))
                .is_some()
        );
        h.click(Role::Button, enh("enhance.v4.new_extension"));
        h.click(Role::Button, enh("enhance.v4.kind_rule"));
        assert!(
            h.find(Role::Button, clashlite::i18n::t().common.save)
                .is_some()
        );
        // Empty name blocks save with the need-name message.
        h.scroll_at((600.0, 450.0), 0.0, 600.0);
        h.click(Role::Button, clashlite::i18n::t().common.save);
        assert!(
            h.all(Role::Label)
                .iter()
                .any(|e| e.name() == Some(enh("enhance.ui.need_name")))
                || h.app
                    .toasts
                    .iter()
                    .any(|t| t.message == enh("enhance.ui.need_name"))
        );
    }

    #[test]
    fn network_tab_renders_dns_and_tun_sections() {
        let mut h = harness();
        open_tab(&mut h, clashlite::i18n::t().studio.network);
        assert!(h.find(Role::Label, net("tun_title")).is_some());
        assert!(h.find(Role::Label, net("dns_nameserver")).is_some());
        assert!(h.find(Role::Label, net("tun_mtu")).is_some());
        assert!(h.find(Role::Label, net("tun_route_exclude")).is_some());
        assert!(h.find(Role::Button, net("action_save")).is_some());
    }

    #[test]
    fn nodes_tab_renders_six_subtabs() {
        let mut h = harness();
        open_tab(&mut h, clashlite::i18n::t().studio.nodes);
        for key in [
            "ui.tab_nodes",
            "ui.tab_groups",
            "ui.tab_delay",
            "ui.tab_bulk",
            "ui.tab_local",
            "ui.tab_history",
        ] {
            assert!(
                h.find(Role::RadioButton, nod(key)).is_some(),
                "missing tab {key}"
            );
        }
        // Taller window so the features subtab content sits inside the
        // settings scroll viewport (advanced sections render above it).
        h.resize(1200, 1600);
        h.click(Role::RadioButton, nod("ui.tab_groups"));
        assert!(h.find(Role::Button, nod("group.new")).is_some());
        h.click(Role::RadioButton, nod("ui.tab_local"));
        assert!(h.find(Role::Button, nod("node.add_local")).is_some());
    }

    #[test]
    fn migration_tab_renders_scan_and_webdav() {
        let mut h = harness();
        open_tab(&mut h, clashlite::i18n::t().studio.migration);
        // The panel segmented stop shares this name, so match via `all`.
        assert!(
            h.all(Role::Label)
                .iter()
                .any(|e| e.name() == Some(mig("ui.heading")))
        );
        assert!(h.find(Role::Button, mig("ui.load")).is_some());
        h.click(Role::RadioButton, mig("ui.webdav_title"));
        assert!(h.find(Role::Label, mig("ui.webdav_endpoint")).is_some());
        assert!(h.find(Role::Button, mig("ui.webdav_save")).is_some());
    }

    #[test]
    fn network_validate_accepts_recommended_and_rejects_bad_tun() {
        let ok = recommended_settings();
        assert!(
            network_validate(&ok, &[]).is_empty(),
            "{:?}",
            network_validate(&ok, &[])
        );
        let mut bad = ok.clone();
        bad["tun"]["mtu"] = json!(100);
        bad["tun"]["stack"] = json!("bogus");
        bad["tun"]["route_exclude_address"] = json!(["999.0.0.0/24", "10.0.0.0/0"]);
        bad["dns"]["nameserver"] = json!([]);
        let errs = network_validate(&bad, &[]);
        assert!(errs.len() >= 3, "{errs:?}");
    }

    #[test]
    fn network_settings_round_trips_editable_fields() {
        let mut st = NetworkState::default();
        seed_network(&mut st, &recommended_settings());
        st.mtu = "1400".into();
        st.stack_idx = 0;
        st.exclude = "192.168.0.0/16\n".into();
        let v = network_settings(&st);
        assert_eq!(v["tun"]["mtu"], json!(1400));
        assert_eq!(v["tun"]["stack"], json!("system"));
        assert_eq!(v["tun"]["route_exclude_address"], json!(["192.168.0.0/16"]));
        assert_eq!(v["dns"]["nameserver"], json!(["system"]));
    }

    #[test]
    fn enhance_rule_definition_builds_prepend_op() {
        let st = EnhanceState {
            edit_kind: 0,
            rule_type_idx: 0,
            rule_value: "example.com".into(),
            rule_target: "DIRECT".into(),
            ..EnhanceState::default()
        };
        let def = enhance::build_definition(&st).expect("rule definition");
        assert_eq!(
            enhance::parse_rule(&def).map(|(line, _, _)| line),
            Some("DOMAIN-SUFFIX,example.com,DIRECT".into())
        );
    }
}
