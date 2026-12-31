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
use crate::ui_shared::tokens;
use clashlite::features::common::{FeatureCommand, RequestEnvelope};
use clashlite::i18n::{feature_format, feature_locales, feature_tr};
use clashlite::service::Message;
use cpui::{Color, FileDialog, Sizing, Style, Ui};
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
    #[cfg(test)]
    network_fixture: Option<Value>,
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
    with_state(|s| {
        s.tab = tab.min(3);
        s.network.iface_open = false;
        s.network.iface_query.clear();
    });
    app.drafts.open_dialog(DIALOG_KINDS[tab.min(3)]);
}

pub fn dialog_open(app: &CpuiApp) -> bool {
    DIALOG_KINDS.iter().any(|k| app.drafts.dialog_open(k))
}

/// Whether the network dialog's interface picker menu is currently open
/// (the shell lets it consume the first Esc).
pub(crate) fn interface_picker_open() -> bool {
    with_state(|s| s.tab == 1 && s.network.iface_open)
}

/// Shell-level overlay (Wave 4): the Settings > Advanced tab keeps only
/// the NSH three sections; these editors live in a centered overlay that
/// the shell draws after the page, with the four-way segmented switcher
/// so every editor stays reachable from any entry point.
pub fn render_dialog(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette) {
    let strings = clashlite::i18n::t();
    let tab = std::cell::Cell::new(with_state(|s| s.tab));
    // The advanced DNS/TUN editor owns its fixed tabs and footer.
    if tab.get() == 1 {
        network::render(ui, app, pal);
        return;
    }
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
            ui.column().gap(12.0).children(|ui| {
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
                c::divider(ui, pal);
            });
        },
        |ui| match tab.get() {
            0 => enhance::render(ui, app, pal),
            1 => {} // The network dialog is rendered at the overlay root on the next frame.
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

// ============================ ENHANCE =======================================

#[derive(Default)]
struct EnhanceState {
    view: EnhanceView,
    // editor drafts
    edit_id: String,
    edit_kind: usize, // 0 rule(merge) 1 config(merge) 2 script 3 nodes
    scope_idx: usize,
    profile_id: String,
    name: String,
    name_touched: bool,
    opened_sig: String,
    selected_source: String,
    overlay: String,
    new_global: bool,
    history_id: String,
    manual_text: String,
    manual_msg: String,
    batch_text: String,
    pending_trust_name: String,
    rule_target_kind_idx: usize,
    rule_group: String,
    cfg_visual: bool,
    cfg_op_idx: usize,
    cfg_path: String,
    cfg_value: String,
    cfg_extra_ops: Vec<Value>,
    script_expanded: bool,
    dry_confirm: bool,
    preview_filter: usize,
    tech_open: bool,
    publish_confirm: bool,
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
        let op_path = op.get("path").and_then(Value::as_array);
        if name == "delete"
            && op_path.is_some_and(|p| {
                p.len() == 2 && p[0].as_str() == Some("rules") && p[1].as_u64() == Some(0)
            })
        {
            return Some((
                "DOMAIN-SUFFIX,,DIRECT".to_owned(),
                "delete".to_owned(),
                false,
            ));
        }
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

    pub(super) const CFG_OPS: [&str; 5] = ["replace", "merge", "delete", "prepend", "append"];

    pub(super) fn parse_path_text(raw: &str) -> Result<Vec<Value>, String> {
        let trimmed = raw.trim().trim_start_matches('/').trim();
        if trimmed.is_empty() {
            return Ok(Vec::new());
        }
        if trimmed.starts_with('[')
            && let Ok(Value::Array(arr)) = serde_json::from_str::<Value>(trimmed)
            && arr.iter().all(|v| v.is_string() || v.as_u64().is_some())
        {
            return Ok(arr);
        }
        let mut segs = Vec::new();
        let sep = if trimmed.contains('/') && !trimmed.contains('.') {
            '/'
        } else {
            '.'
        };
        for part in trimmed.split(sep) {
            let p = part.trim();
            if p.is_empty() {
                continue;
            }
            let mut rest = p;
            while let Some(open) = rest.find('[') {
                let head = &rest[..open];
                if !head.is_empty() {
                    segs.push(Value::String(head.to_owned()));
                }
                let after = &rest[open + 1..];
                let Some(close) = after.find(']') else {
                    return Err("Unclosed bracket in path".into());
                };
                let idx_str = after[..close].trim();
                let idx: u64 = idx_str
                    .parse()
                    .map_err(|_| format!("Invalid array index: {idx_str}"))?;
                segs.push(Value::Number(idx.into()));
                rest = &after[close + 1..];
            }
            if !rest.is_empty() {
                if rest.bytes().all(|b| b.is_ascii_digit())
                    && let Ok(idx) = rest.parse::<u64>()
                    && !trimmed.starts_with(rest)
                {
                    segs.push(Value::Number(idx.into()));
                } else {
                    segs.push(Value::String(rest.to_owned()));
                }
            }
        }
        Ok(segs)
    }

    pub(super) fn format_path_json(path: Option<&Value>) -> String {
        let Some(arr) = path.and_then(Value::as_array) else {
            return String::new();
        };
        let mut out = String::new();
        for seg in arr {
            match seg {
                Value::String(k) => {
                    if !out.is_empty() {
                        out.push('.');
                    }
                    out.push_str(k);
                }
                Value::Number(n) => {
                    out.push('[');
                    out.push_str(&n.to_string());
                    out.push(']');
                }
                _ => {}
            }
        }
        out
    }

    pub(super) fn cfg_coerce(text: &str) -> Value {
        let t = text.trim();
        match t {
            "true" => return Value::Bool(true),
            "false" => return Value::Bool(false),
            _ => {}
        }
        if let Ok(n) = t.parse::<u64>() {
            return json!(n);
        }
        if let Ok(n) = t.parse::<i64>() {
            return json!(n);
        }
        if (t.starts_with('[') || t.starts_with('{'))
            && let Ok(v) = serde_json::from_str::<Value>(t)
        {
            return v;
        }
        Value::String(t.to_owned())
    }

    pub(super) fn comma_values(text: &str) -> Value {
        json!(
            text.split([',', '\n'])
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect::<Vec<_>>()
        )
    }

    pub(super) fn build_definition(st: &EnhanceState) -> Result<Value, String> {
        match st.edit_kind {
            0 if st.rule_position_idx == 2 => Ok(json!({
                "format": 1,
                "ops": [{"op": "delete", "path": ["rules", 0]}]
            })),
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
                    "include":comma_values(&st.nodes_include),
                    "exclude":comma_values(&st.nodes_exclude),
                    "pattern":st.nodes_pattern,"replacement":st.nodes_replacement,
                    "action":"rename"
                })),
            },
            _ => {
                if st.cfg_visual {
                    let op_name = CFG_OPS[st.cfg_op_idx.min(CFG_OPS.len() - 1)];
                    let path = parse_path_text(&st.cfg_path)?;
                    let mut first = json!({"op": op_name, "path": path});
                    if op_name != "delete" {
                        first["value"] = cfg_coerce(&st.cfg_value);
                    }
                    let mut ops = vec![first];
                    ops.extend(st.cfg_extra_ops.iter().cloned());
                    return Ok(json!({"format": 1, "ops": ops}));
                }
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
            2 => "function main(input) {\n  return input;\n}".into(),
            1 => "{\n  \"format\": 1,\n  \"ops\": [{\"op\": \"replace\", \"path\": [\"mode\"], \"value\": \"global\"}]\n}\n".into(),
            _ => String::new(),
        };
        st.profile_id.clear();
        st.name_touched = false;
        st.rule_target = "DIRECT".into();
        st.rule_target_kind_idx = 0;
        st.rule_group.clear();
        st.cfg_visual = true;
        st.cfg_op_idx = 0;
        st.cfg_path = "mode".into();
        st.cfg_value = "global".into();
        st.cfg_extra_ops = Vec::new();
        st.script_expanded = false;
        st.dry_confirm = false;
        st.overlay.clear();
        st.nodes_op_idx = 0;
        st.nodes_old.clear();
        st.nodes_new.clear();
        st.nodes_names.clear();
        st.nodes_include.clear();
        st.nodes_exclude.clear();
        st.nodes_pattern.clear();
        st.nodes_replacement.clear();
        st.error.clear();
        st.opened_sig = draft_sig(st);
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
                    st.rule_position_idx = match pos.as_str() {
                        "append" => 1,
                        "delete" => 2,
                        _ => 0,
                    };
                    st.rule_target_kind_idx = match st.rule_target.as_str() {
                        "DIRECT" => 0,
                        "REJECT" => 2,
                        _ => 1,
                    };
                    if st.rule_target_kind_idx == 1 {
                        st.rule_group = st.rule_target.clone();
                    }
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
                                .join(", ")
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
                if let Some(ops) = def.get("ops").and_then(Value::as_array)
                    && let Some(first) = ops.first()
                {
                    st.cfg_visual = true;
                    st.cfg_op_idx = CFG_OPS
                        .iter()
                        .position(|o| *o == get_str(first, "op"))
                        .unwrap_or(0);
                    st.cfg_path = format_path_json(first.get("path"));
                    st.cfg_value = match first.get("value") {
                        Some(Value::String(s)) => s.clone(),
                        Some(v) => v.to_string(),
                        None => String::new(),
                    };
                    st.cfg_extra_ops = ops.iter().skip(1).cloned().collect();
                } else {
                    st.cfg_visual = false;
                }
            }
        }
        st.profile_id = item
            .get("profile_id")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        st.scope_idx = if st.profile_id.is_empty() { 0 } else { 1 };
        st.name_touched = true;
        st.script_expanded = false;
        st.dry_confirm = false;
        st.overlay.clear();
        st.error.clear();
        st.opened_sig = draft_sig(st);
        st.view = EnhanceView::Editor;
    }

    pub(super) fn draft_sig(st: &EnhanceState) -> String {
        [
            st.name.clone(),
            st.profile_id.clone(),
            st.rule_type_idx.to_string(),
            st.rule_value.clone(),
            st.rule_target.clone(),
            st.rule_position_idx.to_string(),
            st.rule_no_resolve.to_string(),
            st.code_text.clone(),
            st.nodes_op_idx.to_string(),
            st.nodes_old.clone(),
            st.nodes_new.clone(),
            st.nodes_names.clone(),
            st.nodes_include.clone(),
            st.nodes_exclude.clone(),
            st.nodes_pattern.clone(),
            st.nodes_replacement.clone(),
            st.cfg_visual.to_string(),
            st.cfg_op_idx.to_string(),
            st.cfg_path.clone(),
            st.cfg_value.clone(),
        ]
        .join("\u{1f}")
    }

    /// Normal (non-enhanced-draft) subscriptions, NSH `normal_sources`.
    pub(super) fn normal_sources(app: &CpuiApp) -> Vec<(u64, String, bool)> {
        app.status
            .library
            .cards
            .iter()
            .filter(|c| {
                !c.draft
                    .as_ref()
                    .is_some_and(|(key, _)| key.starts_with("enhanced:"))
            })
            .map(|c| (c.id, c.name.clone(), c.active))
            .collect()
    }

    pub(super) fn resolve_source_id(app: &CpuiApp, selected: &str) -> String {
        let sources = normal_sources(app);
        if !selected.is_empty() && sources.iter().any(|(id, _, _)| id.to_string() == selected) {
            return selected.to_owned();
        }
        if let Some(card) = app.status.library.cards.iter().find(|c| c.active) {
            if let Some((key, _)) = &card.draft
                && let Some(orig) = key.strip_prefix("enhanced:")
            {
                return orig.strip_prefix("native-").unwrap_or(orig).to_owned();
            }
            return card.id.to_string();
        }
        sources
            .first()
            .map(|(id, _, _)| id.to_string())
            .unwrap_or_default()
    }

    pub(super) fn source_name_of(app: &CpuiApp, id: &str) -> String {
        if id.is_empty() {
            return enh("enhance.v4.scope_global").to_owned();
        }
        normal_sources(app)
            .into_iter()
            .find(|(cid, _, _)| cid.to_string() == id)
            .map(|(_, name, _)| name)
            .unwrap_or_else(|| format!("#{id}"))
    }

    pub(super) fn source_groups(pid_native: &str) -> Vec<String> {
        let meta = clashlite::features::enhance::source_meta(pid_native);
        meta.get("groups")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default()
    }

    pub(super) fn source_nodes(pid_native: &str) -> Vec<String> {
        let meta = clashlite::features::enhance::source_meta(pid_native);
        meta.get("nodes")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default()
    }

    pub(super) fn source_rules(pid_native: &str) -> (Vec<String>, bool) {
        let meta = clashlite::features::enhance::source_meta(pid_native);
        let rules = meta
            .get("rules")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        let has_fallback = get_bool(&meta, "has_fallback_rule");
        (rules, has_fallback)
    }

    pub(super) fn clipped(text: &str, max: usize) -> String {
        if text.chars().count() <= max {
            text.to_owned()
        } else {
            format!("{}…", text.chars().take(max).collect::<String>())
        }
    }

    pub(super) fn diagnostic_text(d: &Value) -> String {
        let code = get_str(d, "code");
        let local = enh(&code);
        let message = if local.is_empty() {
            let m = get_str(d, "message");
            if m.is_empty() { code.clone() } else { m }
        } else {
            local.to_owned()
        };
        let path = get_str(d, "path");
        let line = d
            .get("line")
            .and_then(Value::as_u64)
            .map(|n| format!(" (line {n})"))
            .unwrap_or_default();
        if path.is_empty() {
            format!("{message}{line}")
        } else {
            format!("{message}{line} · {path}")
        }
    }

    pub(super) fn item_brief(item: &Value) -> String {
        match kind_of(item) {
            0 => {
                if let Some((line, _, _)) = parse_rule(&item["definition"]) {
                    let body = line.strip_suffix(",no-resolve").unwrap_or(&line);
                    let mut parts = body.splitn(3, ',');
                    let _ty = parts.next().unwrap_or_default();
                    let val = parts.next().unwrap_or_default();
                    let target = parts.next().unwrap_or_default();
                    let target_label = match target {
                        "DIRECT" => enh("enhance.v4.target_direct"),
                        "REJECT" => enh("enhance.v4.target_reject"),
                        other => other,
                    };
                    format!("{val} → {target_label}")
                } else {
                    enh("enhance.v4.kind_rule").to_owned()
                }
            }
            3 => {
                let def = &item["definition"];
                match get_str(def, "op").as_str() {
                    "delete" => {
                        let count = def
                            .get("names")
                            .and_then(Value::as_array)
                            .map_or(0, Vec::len);
                        format!("{} {count}", enh("enhance.v4.nodes_remove_tag"))
                    }
                    "dynamic" => {
                        let pat = get_str(def, "pattern");
                        let rep = get_str(def, "replacement");
                        if pat.is_empty() {
                            enh("enhance.v4.nodes_mode_dynamic").to_owned()
                        } else {
                            format!("{pat} → {rep}")
                        }
                    }
                    _ => {
                        if let Some(map) = def.get("rename").and_then(Value::as_object)
                            && let Some((k, v)) = map.iter().next()
                        {
                            format!("{k} → {}", v.as_str().unwrap_or(""))
                        } else {
                            enh("enhance.v4.kind_nodes").to_owned()
                        }
                    }
                }
            }
            2 => "JavaScript".to_owned(),
            _ => {
                if let Some(ops) = item["definition"].get("ops").and_then(Value::as_array)
                    && let Some(first) = ops.first()
                {
                    let op_label = match get_str(first, "op").as_str() {
                        "merge" => enh("enhance.v4.config_op_merge"),
                        "delete" => enh("enhance.v4.config_op_delete"),
                        "prepend" => enh("enhance.v4.config_op_prepend"),
                        "append" => enh("enhance.v4.config_op_append"),
                        _ => enh("enhance.v4.config_op_replace"),
                    };
                    let path = format_path_json(first.get("path"));
                    if path.is_empty() {
                        op_label.to_owned()
                    } else {
                        format!("{op_label} {path}")
                    }
                } else {
                    "JSON".to_owned()
                }
            }
        }
    }

    pub(super) fn rule_type_label(ty: &str) -> &'static str {
        match ty {
            "DOMAIN" => enh("enhance.v4.rule_type_domain"),
            "DOMAIN-KEYWORD" => enh("enhance.v4.rule_type_keyword"),
            "IP-CIDR" => enh("enhance.v4.rule_type_cidr"),
            "IP-CIDR6" => enh("enhance.v4.rule_type_cidr6"),
            "PROCESS-NAME" => enh("enhance.v4.rule_type_process"),
            "GEOIP" => enh("enhance.v4.rule_type_geoip"),
            "GEOSITE" => enh("enhance.v4.rule_type_geosite"),
            "RULE-SET" => enh("enhance.v4.rule_type_ruleset"),
            _ => enh("enhance.v4.rule_type_suffix"),
        }
    }

    pub(super) fn suggest_rule_name(rule_type: &str, value: &str, target_kind: &str) -> String {
        let val = value.trim();
        if val.is_empty() {
            return enh("enhance.v4.kind_rule").to_owned();
        }
        let suffix = match target_kind {
            "direct" => enh("enhance.v4.target_direct"),
            "reject" => enh("enhance.v4.target_reject"),
            _ => enh("enhance.v4.target_group"),
        };
        let short = if rule_type == "PROCESS-NAME" {
            val
        } else {
            val.split('/').next().unwrap_or(val)
        };
        format!("{short} {suffix}")
    }

    pub(super) fn render(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette) {
        let snap = clashlite::features::enhance::snapshot();
        let revision = rev_of(&snap);
        let items: Vec<Value> = get_arr(&snap, "items").to_vec();
        let view = with_state(|s| s.enhance.view);
        render_overlays(ui, app, pal, &snap, revision, &items);
        if let Some(storage) = snap.get("storage")
            && !get_bool(storage, "ok")
        {
            c::card_tinted(ui, pal, pal.surface_alt, pal.warn, |ui| {
                ui.row().gap(8.0).items_center().children(|ui| {
                    let code = get_str(storage, "error");
                    let localized = enh(&code);
                    ui.container(Style::column().fill()).children(|ui| {
                        ui.text(if localized.is_empty() {
                            &code
                        } else {
                            localized
                        })
                        .text_size(tokens::TEXT_SMALL)
                        .text_color(pal.warn);
                    });
                    if c::compact(ui, enh("enhance.ui.recover"), true) {
                        send_feature(
                            "enhance",
                            "recover",
                            None,
                            revision,
                            json!({"confirm": true}),
                        );
                    }
                });
            });
        }
        match view {
            EnhanceView::Editor => render_editor(ui, app, pal, &snap, revision),
            EnhanceView::Preview => render_preview(ui, app, pal, &snap, revision),
            EnhanceView::List => render_list(ui, app, pal, &snap, revision, &items),
        }
    }

    fn overlay_close() {
        with_state(|s| s.enhance.overlay.clear());
    }

    fn render_overlays(
        ui: &mut Ui<'_>,
        app: &mut CpuiApp,
        pal: &Palette,
        snap: &Value,
        revision: u64,
        items: &[Value],
    ) {
        let strings = clashlite::i18n::t();
        let overlay = with_state(|s| s.enhance.overlay.clone());
        let selected = resolve_source_id(app, &with_state(|s| s.enhance.selected_source.clone()));
        // More-tools menu.
        if overlay == "menu" {
            c::card(ui, pal, |ui| {
                if c::action(ui, enh("enhance.v4.exec_order"), true) {
                    with_state(|s| s.enhance.overlay = "exec".into());
                }
                if c::action(ui, enh("enhance.v4.manual_json"), true) {
                    with_state(|s| s.enhance.overlay = "manual".into());
                }
                if c::action(ui, enh("enhance.v4.precheck_all"), true) {
                    send_feature("enhance", "precheck_all_native", None, revision, json!({}));
                    with_state(|s| s.enhance.overlay = "precheck".into());
                }
                if c::action(ui, enh("enhance.v4.script_library"), true) {
                    with_state(|s| s.enhance.overlay = "library".into());
                }
                if c::action(ui, enh("enhance.v4.rule_batch_btn"), true) {
                    with_state(|s| s.enhance.overlay = "batch".into());
                }
                if c::compact(ui, enh("enhance.v4.close"), true) {
                    overlay_close();
                }
            });
        }
        // New-extension menu (scope preserved from the invoking button).
        if overlay == "new" {
            let global = with_state(|s| s.enhance.new_global);
            c::card(ui, pal, |ui| {
                for (kind, title_key, sub_key) in [
                    (0usize, "enhance.v4.kind_rule", "enhance.v4.kind_rule_sub"),
                    (3, "enhance.v4.kind_nodes", "enhance.v4.kind_nodes_sub"),
                    (1, "enhance.v4.kind_config", "enhance.v4.kind_config_sub"),
                    (2, "enhance.v4.kind_script", "enhance.v4.kind_script_sub"),
                ] {
                    ui.row().gap(8.0).items_center().children(|ui| {
                        if c::compact(ui, enh(title_key), true) {
                            with_state(|s| {
                                open_new(&mut s.enhance, kind, !global);
                                if !global {
                                    s.enhance.profile_id = format!("native-{selected}");
                                    s.enhance.scope_idx = 1;
                                    let sig = draft_sig(&s.enhance);
                                    s.enhance.opened_sig = sig;
                                }
                            });
                        }
                        ui.column().gap(2.0).children(|ui| {
                            hint(ui, pal, enh(sub_key));
                        });
                        ui.spacer();
                        if c::compact(ui, "+", true) {
                            with_state(|s| {
                                open_new(&mut s.enhance, kind, !global);
                                if !global {
                                    s.enhance.profile_id = format!("native-{selected}");
                                    s.enhance.scope_idx = 1;
                                    let sig = draft_sig(&s.enhance);
                                    s.enhance.opened_sig = sig;
                                }
                            });
                        }
                    });
                }
                ui.row().gap(8.0).justify_end().children(|ui| {
                    if c::compact(ui, enh("enhance.v4.close"), true) {
                        overlay_close();
                    }
                });
            });
        }
        // Execution order.
        if overlay == "exec" {
            let pid = format!("native-{selected}");
            let mut chain: Vec<Value> = items
                .iter()
                .filter(|it| {
                    get_bool(it, "enabled")
                        && get_bool(it, "trusted")
                        && (get_str(it, "scope") == "global" || get_str(it, "profile_id") == pid)
                })
                .cloned()
                .collect();
            chain.sort_by_key(|it| get_u64(it, "order"));
            c::card(ui, pal, |ui| {
                c::section_label(ui, pal, enh("enhance.v4.exec_order"));
                if chain.is_empty() {
                    hint(ui, pal, enh("enhance.v4.empty_group"));
                }
                for (i, it) in chain.iter().enumerate() {
                    ui.text(format!(
                        "{}  {}  ·  {}",
                        i + 1,
                        get_str(it, "name"),
                        if get_str(it, "scope") == "global" {
                            enh("enhance.v4.global_title")
                        } else {
                            enh("enhance.v4.profile_title")
                        }
                    ))
                    .text_size(tokens::TEXT_SMALL)
                    .text_color(pal.ink);
                }
                ui.row().gap(8.0).justify_end().children(|ui| {
                    if c::compact(ui, enh("enhance.v4.close"), true) {
                        overlay_close();
                    }
                });
            });
        }
        // Manual JSON candidate preview.
        if overlay == "manual" {
            let mut text = with_state(|s| s.enhance.manual_text.clone());
            let msg = with_state(|s| s.enhance.manual_msg.clone());
            c::card(ui, pal, |ui| {
                c::section_label(ui, pal, enh("enhance.v4.manual_json"));
                hint(ui, pal, enh("enhance.ui.candidate_hint"));
                c::multiline_field(ui, pal, &mut text, "", 6, true);
                if !msg.is_empty() {
                    ui.text(msg)
                        .text_size(tokens::TEXT_CAPTION)
                        .text_color(pal.warn);
                }
                ui.row().gap(8.0).justify_end().children(|ui| {
                    if c::compact(ui, enh("enhance.v4.close"), true) {
                        overlay_close();
                    }
                    if c::primary_action(ui, enh("enhance.ui.run_preview"), true) {
                        match serde_json::from_str::<Value>(text.trim()) {
                            Err(e) => {
                                with_state(|s| s.enhance.manual_msg = e.to_string());
                            }
                            Ok(val) => match val.get("profile_id").and_then(Value::as_str) {
                                None => {
                                    with_state(|s| {
                                        s.enhance.manual_msg =
                                            enh("enhance.ui.candidate_profile").to_owned();
                                    });
                                }
                                Some(pid) => {
                                    let pid = pid.to_owned();
                                    send_feature(
                                        "enhance",
                                        "preview",
                                        Some(pid),
                                        revision,
                                        json!({"candidate": val}),
                                    );
                                    overlay_close();
                                    with_state(|s| s.enhance.view = EnhanceView::Preview);
                                }
                            },
                        }
                    }
                });
            });
            with_state(|s| s.enhance.manual_text = text);
        }
        // Rule batch import.
        if overlay == "batch" {
            let mut text = with_state(|s| s.enhance.batch_text.clone());
            c::card(ui, pal, |ui| {
                c::section_label(ui, pal, enh("enhance.v4.rule_batch_title"));
                hint(ui, pal, strings.custom.batch_hint);
                c::multiline_field(
                    ui,
                    pal,
                    &mut text,
                    "DOMAIN-SUFFIX,example.com,DIRECT",
                    6,
                    true,
                );
                ui.row().gap(8.0).justify_end().children(|ui| {
                    if c::compact(ui, enh("enhance.v4.close"), true) {
                        overlay_close();
                    }
                    if c::primary_action(ui, enh("enhance.v4.rule_batch_apply"), true) {
                        let valid_lines: Vec<Value> = text
                            .lines()
                            .map(str::trim)
                            .filter(|l| {
                                !l.is_empty() && !l.starts_with('#') && l.split(',').count() >= 3
                            })
                            .map(|l| Value::String(l.to_owned()))
                            .collect();
                        if !valid_lines.is_empty() {
                            let stored = with_state(|s| s.enhance.selected_source.clone());
                            let (scope, pid) = if stored.is_empty() {
                                ("global", Value::Null)
                            } else {
                                ("profile", json!(format!("native-{stored}")))
                            };
                            let count = valid_lines.len();
                            send_feature(
                                "enhance",
                                "save",
                                None,
                                revision,
                                json!({"item": {
                                    "name": fmt(feature_locales::ENHANCE, "enhance.v4.rule_batch_name", &[("n", &count.to_string())]),
                                    "kind": "merge",
                                    "scope": scope,
                                    "profile_id": pid,
                                    "source": "manual",
                                    "format_version": 1,
                                    "definition": {"format": 1, "ops": [{"op": "prepend", "path": ["rules"], "value": valid_lines}]}
                                }}),
                            );
                        }
                        overlay_close();
                    }
                });
            });
            with_state(|s| s.enhance.batch_text = text);
        }
        // Script template library.
        if overlay == "library" {
            const TEMPLATES: [(&str, &str); 4] = [
                (
                    "enhance.v4.tpl_basic",
                    "function main(input) {\n  return input;\n}",
                ),
                (
                    "enhance.v4.tpl_log_level",
                    "function main(input) {\n  input[\"log-level\"] = \"info\";\n  return input;\n}",
                ),
                (
                    "enhance.v4.tpl_prepend_rule",
                    "function main(input) {\n  const rules = input.rules || [];\n  rules.unshift(\"DOMAIN-SUFFIX,example.com,DIRECT\");\n  input.rules = rules;\n  return input;\n}",
                ),
                (
                    "enhance.v4.tpl_filter_expired",
                    "function main(input) {\n  const list = input.proxies || [];\n  input.proxies = list.filter(p => !String(p.name || \"\").includes(\"__WORD__\"));\n  return input;\n}",
                ),
            ];
            c::card(ui, pal, |ui| {
                c::section_label(ui, pal, enh("enhance.v4.script_templates"));
                for (label_key, body) in TEMPLATES {
                    if c::compact(ui, enh(label_key), true) {
                        let body =
                            body.replace("__WORD__", enh("enhance.v4.tpl_filter_expired_word"));
                        with_state(|s| {
                            open_new(&mut s.enhance, 2, false);
                            s.enhance.code_text = body;
                            let sig = draft_sig(&s.enhance);
                            s.enhance.opened_sig = sig;
                        });
                    }
                }
                c::divider(ui, pal);
                hint(ui, pal, enh("enhance.v4.script_url_hint"));
                ui.row().gap(8.0).justify_end().children(|ui| {
                    if c::compact(ui, enh("enhance.v4.close"), true) {
                        overlay_close();
                    }
                });
            });
        }
        // Cross-subscription precheck results.
        if overlay == "precheck" {
            let results: Vec<Value> = snap
                .get("last_precheck")
                .map(|l| get_arr(l, "results").to_vec())
                .unwrap_or_default();
            c::card(ui, pal, |ui| {
                c::section_label(ui, pal, enh("enhance.v4.precheck_all"));
                if results.is_empty() {
                    hint(
                        ui,
                        pal,
                        if normal_sources(app).is_empty() {
                            enh("enhance.v4.source_global_only")
                        } else {
                            enh("enhance.v4.precheck_running")
                        },
                    );
                }
                for entry in &results {
                    let name = {
                        let n = get_str(entry, "name");
                        if n.is_empty() {
                            get_str(entry, "profile_id")
                        } else {
                            n
                        }
                    };
                    let (status_text, color) = match get_str(entry, "status").as_str() {
                        "ok" => (
                            format!(
                                "+{} / ~{} / -{}",
                                get_u64(entry, "added"),
                                get_u64(entry, "changed"),
                                get_u64(entry, "removed")
                            ),
                            pal.mint,
                        ),
                        "no_match" => (enh("enhance.v4.no_changes_title").to_owned(), pal.muted),
                        "failed" => (get_str(entry, "reason"), pal.danger),
                        _ => (enh("enhance.v4.precheck_skip").to_owned(), pal.muted),
                    };
                    ui.row().gap(8.0).items_center().children(|ui| {
                        ui.text(name)
                            .text_size(tokens::TEXT_SMALL)
                            .text_color(pal.ink);
                        ui.spacer();
                        ui.text(status_text)
                            .text_size(tokens::TEXT_SMALL)
                            .text_color(color);
                    });
                }
                ui.row().gap(8.0).justify_end().children(|ui| {
                    if c::compact(ui, enh("enhance.v4.close"), true) {
                        overlay_close();
                    }
                    if c::action(ui, enh("enhance.ui.preview"), true) {
                        send_feature("enhance", "precheck_all_native", None, revision, json!({}));
                    }
                });
            });
        }
        // Per-kind guide.
        if overlay == "help" {
            let kind = with_state(|s| s.enhance.edit_kind);
            let body = match kind {
                0 => enh("enhance.v4.kind_rule_sub"),
                3 => enh("enhance.v4.nodes_dyn_hint"),
                2 => enh("enhance.ui.worker_unavailable"),
                _ => enh("enhance.v4.config_hint_merge"),
            };
            c::card(ui, pal, |ui| {
                c::section_label(ui, pal, enh("enhance.v4.help"));
                ui.text(body.to_owned())
                    .text_size(tokens::TEXT_SMALL)
                    .text_color(pal.muted);
                ui.row().gap(8.0).justify_end().children(|ui| {
                    if c::compact(ui, enh("enhance.v4.close"), true) {
                        overlay_close();
                    }
                });
            });
        }
        // Item history.
        if overlay == "history" {
            let hist_id = with_state(|s| s.enhance.history_id.clone());
            if let Some(item) = items.iter().find(|i| get_str(i, "id") == hist_id) {
                let history: Vec<Value> = get_arr(item, "history").to_vec();
                c::card(ui, pal, |ui| {
                    c::section_label(
                        ui,
                        pal,
                        &format!("{} · {}", enh("enhance.v4.history"), get_str(item, "name")),
                    );
                    if history.is_empty() {
                        hint(ui, pal, enh("enhance.v4.history_empty"));
                    }
                    for (idx, h) in history.iter().enumerate() {
                        c::divider(ui, pal);
                        ui.row().gap(8.0).items_center().children(|ui| {
                            ui.container(Style::column().fill().gap(2.0))
                                .children(|ui| {
                                    ui.text(format!(
                                        "rev {} · {}",
                                        get_u64(h, "rev"),
                                        get_str(h, "name")
                                    ))
                                    .text_size(tokens::TEXT_SMALL)
                                    .text_color(pal.ink);
                                    c::muted_caption(ui, pal, &clipped(&get_str(h, "digest"), 24));
                                });
                            if c::compact(ui, enh("enhance.v4.restore_draft"), true) {
                                send_feature(
                                    "enhance",
                                    "restore_version",
                                    None,
                                    revision,
                                    json!({"id": hist_id, "history_index": idx}),
                                );
                                overlay_close();
                            }
                        });
                    }
                    ui.row().gap(8.0).justify_end().children(|ui| {
                        if c::compact(ui, enh("enhance.v4.close"), true) {
                            overlay_close();
                        }
                    });
                });
            }
        }
        // Discard-changes confirmation (editor back layer).
        if overlay == "discard" {
            c::card(ui, pal, |ui| {
                c::section_label(ui, pal, enh("enhance.v4.discard_title"));
                ui.text(enh("enhance.v4.discard_desc").to_owned())
                    .text_size(tokens::TEXT_SMALL)
                    .text_color(pal.muted);
                ui.row().gap(8.0).justify_end().children(|ui| {
                    if c::compact(ui, enh("enhance.v4.close"), true) {
                        overlay_close();
                    }
                    if c::danger_action(ui, enh("enhance.v4.discard_confirm"), true) {
                        overlay_close();
                        with_state(|s| s.enhance.view = EnhanceView::List);
                    }
                });
            });
        }
        // Script dry-run confirmation.
        if with_state(|s| s.enhance.dry_confirm) {
            let code = with_state(|s| s.enhance.code_text.clone());
            c::card(ui, pal, |ui| {
                c::section_label(ui, pal, enh("enhance.v4.script_review_title"));
                ui.text(enh("enhance.v4.script_review_desc").to_owned())
                    .text_size(tokens::TEXT_SMALL)
                    .text_color(pal.muted);
                ui.row().gap(8.0).justify_end().children(|ui| {
                    if c::compact(ui, enh("enhance.v4.close"), true) {
                        with_state(|s| s.enhance.dry_confirm = false);
                    }
                    if c::primary_action(ui, enh("enhance.v4.script_run_once"), true) {
                        send_feature(
                            "enhance",
                            "dry_run_script",
                            None,
                            revision,
                            json!({"reviewed": true, "source": code}),
                        );
                        with_state(|s| s.enhance.dry_confirm = false);
                    }
                });
            });
        }
        // Trust review / revoke (always opens this card, NSH TrustReview).
        let trust_id = with_state(|s| s.enhance.trust_review.clone());
        if let Some(id) = trust_id
            && let Some(item) = items.iter().find(|i| get_str(i, "id") == id)
        {
            let trusted = get_bool(item, "trusted");
            let scope_label = if get_str(item, "scope") == "global" {
                enh("enhance.v4.scope_global").to_owned()
            } else {
                let pid = get_str(item, "profile_id");
                source_name_of(app, pid.strip_prefix("native-").unwrap_or(&pid))
            };
            let summary = if kind_of(item) == 2 {
                get_str(&item["definition"], "source")
            } else {
                serde_json::to_string_pretty(&item["definition"]).unwrap_or_default()
            };
            c::card(ui, pal, |ui| {
                c::section_label(
                    ui,
                    pal,
                    if trusted {
                        enh("enhance.v4.revoke_modal_title")
                    } else {
                        enh("enhance.v4.trust_modal_title")
                    },
                );
                ui.text(format!("{}  ·  {scope_label}", get_str(item, "name")))
                    .text_size(tokens::TEXT_SMALL)
                    .font_weight(crate::ui_cpui::theme::weight_medium())
                    .text_color(pal.ink);
                c::card_tinted(ui, pal, pal.surface_alt, pal.edge, |ui| {
                    ui.text(clipped(&summary, 1200))
                        .text_size(tokens::TEXT_CAPTION)
                        .text_color(pal.ink);
                    c::muted_caption(
                        ui,
                        pal,
                        &format!("SHA-256: {}", clipped(&get_str(item, "digest"), 40)),
                    );
                });
                if trusted {
                    ui.text(enh("enhance.v4.revoke_modal_note").to_owned())
                        .text_size(tokens::TEXT_CAPTION)
                        .text_color(pal.warn);
                } else {
                    hint(ui, pal, enh("enhance.v4.trust_modal_note"));
                }
                ui.row().gap(8.0).justify_end().children(|ui| {
                    if c::compact(ui, enh("enhance.v4.close"), true) {
                        with_state(|s| s.enhance.trust_review = None);
                    }
                    if trusted {
                        if c::danger_action(ui, enh("enhance.v4.revoke_action"), true) {
                            send_feature(
                                "enhance",
                                "trust",
                                None,
                                revision,
                                json!({"id": id, "trusted": false}),
                            );
                            with_state(|s| s.enhance.trust_review = None);
                        }
                    } else if c::primary_action(ui, enh("enhance.v4.trust_and_enable"), true) {
                        send_feature(
                            "enhance",
                            "trust",
                            None,
                            revision,
                            json!({"id": id, "trusted": true}),
                        );
                        send_feature(
                            "enhance",
                            "set_enabled",
                            None,
                            revision,
                            json!({"id": id, "enabled": true}),
                        );
                        with_state(|s| s.enhance.trust_review = None);
                    }
                });
            });
        }
        // Delete confirmation.
        let delete_id = with_state(|s| s.enhance.confirm_delete.clone());
        if let Some(id) = delete_id
            && let Some(item) = items.iter().find(|i| get_str(i, "id") == id)
        {
            c::card(ui, pal, |ui| {
                c::section_label(ui, pal, enh("enhance.v4.delete_title"));
                ui.text(fmt(
                    feature_locales::ENHANCE,
                    "enhance.v4.delete_desc",
                    &[("name", &get_str(item, "name"))],
                ))
                .text_size(tokens::TEXT_SMALL)
                .text_color(pal.muted);
                ui.row().gap(8.0).justify_end().children(|ui| {
                    if c::compact(ui, enh("enhance.v4.close"), true) {
                        with_state(|s| s.enhance.confirm_delete = None);
                    }
                    if c::danger_action(ui, enh("enhance.ui.delete"), true) {
                        send_feature("enhance", "delete", None, revision, json!({"id": id}));
                        with_state(|s| s.enhance.confirm_delete = None);
                    }
                });
            });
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
        // Trust-after-save: surface the review card for the just-saved item.
        let pending_name = with_state(|s| s.enhance.pending_trust_name.clone());
        if !pending_name.is_empty()
            && let Some(item) = items
                .iter()
                .find(|i| get_str(i, "name") == pending_name && !get_bool(i, "trusted"))
        {
            let id = get_str(item, "id");
            with_state(|s| {
                s.enhance.trust_review = Some(id);
                s.enhance.pending_trust_name.clear();
            });
        }
        let sources = normal_sources(app);
        let stored_source = with_state(|s| s.enhance.selected_source.clone());
        let selected = resolve_source_id(app, &stored_source);
        // Header: title, Undo, more-tools, New.
        ui.row()
            .w(Sizing::FILL)
            .gap(8.0)
            .items_center()
            .children(|ui| {
                ui.text(enh("enhance.v4.title").to_owned())
                    .text_size(17.0)
                    .font_weight(crate::ui_cpui::theme::weight_semibold())
                    .text_color(pal.ink);
                ui.spacer();
                if c::compact(ui, enh("enhance.v4.undo"), get_bool(snap, "can_undo")) {
                    send_feature("enhance", "undo", None, revision, json!({}));
                }
                if c::compact(ui, enh("enhance.v4.more_tools"), true) {
                    with_state(|s| {
                        s.enhance.overlay = if s.enhance.overlay == "menu" {
                            String::new()
                        } else {
                            "menu".into()
                        };
                    });
                }
                if !items.is_empty()
                    && c::action(ui, enh("enhance.v4.new_extension"), items.len() < 64)
                {
                    with_state(|s| {
                        s.enhance.overlay = "new".into();
                        s.enhance.new_global = false;
                    });
                }
            });
        // Source selector toolbar.
        ui.row()
            .w(Sizing::FILL)
            .gap(8.0)
            .items_center()
            .flex_wrap()
            .children(|ui| {
                hint(ui, pal, enh("enhance.v4.preview_source"));
                if !sources.is_empty() {
                    let opts: Vec<(usize, String)> = sources
                        .iter()
                        .enumerate()
                        .map(|(i, (_, n, _))| (i, n.clone()))
                        .collect();
                    let mut sel = sources
                        .iter()
                        .position(|(id, _, _)| id.to_string() == selected)
                        .unwrap_or(0);
                    if c::dropdown_w(
                        ui,
                        pal,
                        enh("enhance.v4.preview_source"),
                        &mut sel,
                        &opts,
                        136.0,
                    ) {
                        let id = sources[sel].0.to_string();
                        with_state(|s| s.enhance.selected_source = id);
                    }
                }
                ui.spacer();
                let count_text = if items.is_empty() {
                    format!("{} / 64", items.len())
                } else {
                    format!("{} / 64  {}", items.len(), enh("enhance.v4.order_hint"))
                };
                c::muted_caption(ui, pal, &count_text);
            });
        if sources.is_empty() {
            ui.row().gap(8.0).items_center().flex_wrap().children(|ui| {
                ui.text(enh("enhance.v4.source_global_only").to_owned())
                    .text_size(tokens::TEXT_CAPTION)
                    .text_color(pal.warn);
                if c::compact(ui, strings.studio.open_files, true) {
                    app.page = clashlite::preferences::Page::Files;
                }
            });
        }
        if !stored_source.is_empty()
            && !sources
                .iter()
                .any(|(id, _, _)| id.to_string() == stored_source)
        {
            ui.text(enh("enhance.ui.preview_source_missing").to_owned())
                .text_size(tokens::TEXT_CAPTION)
                .text_color(pal.warn);
        }
        if snap.get("worker_available").and_then(Value::as_bool) == Some(false) {
            ui.text(enh("enhance.ui.worker_unavailable").to_owned())
                .text_size(tokens::TEXT_CAPTION)
                .text_color(pal.warn);
        }
        if items.is_empty() {
            // NSH 2x2 empty state: centered layers icon + heading + 2x2 full-card horizontal buttons.
            ui.container(
                Style::column()
                    .w(Sizing::FILL)
                    .gap(8.0)
                    .items_center()
                    .justify_center()
                    .pt(24.0)
                    .pb(12.0)
                    .px(16.0),
            )
            .children(|ui| {
                c::svg_icon(
                    ui,
                    &mut app.assets,
                    "enhance-empty-layers",
                    include_str!("../../../assets/ui/layers.svg"),
                    30,
                    Some(pal.muted),
                );
                ui.text(enh("enhance.v4.empty_title").to_owned())
                    .text_size(17.0)
                    .font_weight(crate::ui_cpui::theme::weight_semibold())
                    .text_color(pal.ink);
                ui.text(enh("enhance.v4.empty_desc").to_owned())
                    .text_size(tokens::TEXT_SMALL)
                    .text_color(pal.muted);
            });
            for row_kinds in [[0usize, 3], [1, 2]] {
                ui.row().w(Sizing::FILL).gap(10.0).children(|ui| {
                    for kind in row_kinds {
                        let (title_key, sub_key, icon_key, icon_svg) = match kind {
                            0 => (
                                "enhance.v4.kind_rule",
                                "enhance.v4.kind_rule_sub",
                                "enhance-kind-rule",
                                include_str!("../../../assets/ui/route.svg"),
                            ),
                            3 => (
                                "enhance.v4.kind_nodes",
                                "enhance.v4.kind_nodes_sub",
                                "enhance-kind-nodes",
                                include_str!("../../../assets/ui/wifi.svg"),
                            ),
                            1 => (
                                "enhance.v4.kind_config",
                                "enhance.v4.kind_config_sub",
                                "enhance-kind-config",
                                include_str!("../../../assets/ui/sliders-horizontal.svg"),
                            ),
                            _ => (
                                "enhance.v4.kind_script",
                                "enhance.v4.kind_script_sub",
                                "enhance-kind-script",
                                include_str!("../../../assets/ui/code.svg"),
                            ),
                        };
                        let title = enh(title_key);
                        let mut clicked = false;
                        c::hover_look(
                            ui.container(
                                Style::row()
                                    .fill()
                                    .min_h(72.0)
                                    .p(16.0)
                                    .gap(12.0)
                                    .items_center()
                                    .rounded(10.0)
                                    .bg(pal.surface)
                                    .border(1.0, pal.edge),
                            ),
                            pal.hover_fill,
                            Some(tokens::PRESSED_OPACITY),
                        )
                        .children(|ui| {
                            c::svg_icon(
                                ui,
                                &mut app.assets,
                                icon_key,
                                icon_svg,
                                20,
                                Some(pal.muted),
                            );
                            ui.container(Style::column().fill().gap(2.0))
                                .children(|ui| {
                                    ui.text(title.to_owned())
                                        .text_size(13.5)
                                        .font_weight(crate::ui_cpui::theme::weight_semibold())
                                        .text_color(pal.ink)
                                        .truncate();
                                    ui.text(enh(sub_key).to_owned())
                                        .text_size(tokens::TEXT_CAPTION)
                                        .text_color(pal.muted)
                                        .truncate();
                                });
                            c::svg_icon(
                                ui,
                                &mut app.assets,
                                "enhance-empty-plus",
                                include_str!("../../../assets/ui/plus.svg"),
                                14,
                                Some(pal.muted),
                            );
                            clicked = c::overlay_click(ui, title, true);
                        });
                        if clicked {
                            let global = sources.is_empty();
                            with_state(|s| {
                                open_new(&mut s.enhance, kind, global);
                                if !global {
                                    s.enhance.profile_id = format!("native-{selected}");
                                    s.enhance.scope_idx = 1;
                                    let sig = draft_sig(&s.enhance);
                                    s.enhance.opened_sig = sig;
                                }
                            });
                        }
                    }
                });
            }
        } else {
            let pid = format!("native-{selected}");
            let global_items: Vec<Value> = items
                .iter()
                .filter(|i| get_str(i, "scope") == "global")
                .cloned()
                .collect();
            let profile_items: Vec<Value> = items
                .iter()
                .filter(|i| get_str(i, "scope") == "profile" && get_str(i, "profile_id") == pid)
                .cloned()
                .collect();
            let groups_data = [
                (
                    global_items,
                    enh("enhance.v4.global_title").to_owned(),
                    enh("enhance.v4.global_sub").to_owned(),
                    true,
                ),
                (
                    profile_items,
                    enh("enhance.v4.profile_title").to_owned(),
                    fmt(
                        feature_locales::ENHANCE,
                        "enhance.v4.profile_sub",
                        &[("name", &source_name_of(app, &selected))],
                    ),
                    false,
                ),
            ];
            for (group_items, gtitle, gsub, is_global) in groups_data {
                ui.row().gap(8.0).items_center().children(|ui| {
                    ui.column().gap(2.0).children(|ui| {
                        ui.text(gtitle.clone())
                            .text_size(14.0)
                            .font_weight(crate::ui_cpui::theme::weight_semibold())
                            .text_color(pal.ink);
                        if !gsub.is_empty() {
                            c::muted_caption(ui, pal, &gsub);
                        }
                    });
                    ui.spacer();
                    let can_add = items.len() < 64 && (is_global || !selected.is_empty());
                    if c::compact(ui, &format!("+ {}", enh("enhance.v4.add")), can_add) {
                        with_state(|s| {
                            s.enhance.overlay = "new".into();
                            s.enhance.new_global = is_global;
                        });
                    }
                });
                if group_items.is_empty() {
                    c::muted_caption(ui, pal, enh("enhance.v4.empty_group"));
                }
                let total_in_group = group_items.len();
                for (gidx, item) in group_items.iter().enumerate() {
                    c::divider(ui, pal);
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
                    let mut enabled_box = get_bool(item, "enabled");
                    ui.row()
                        .w(Sizing::FILL)
                        .gap(12.0)
                        .items_center()
                        .px(4.0)
                        .py(6.0)
                        .children(|ui| {
                            if c::compact(ui, "↑", gidx > 0) {
                                send_feature(
                                    "enhance",
                                    "move",
                                    None,
                                    revision,
                                    json!({"id": id, "direction": "up"}),
                                );
                            }
                            if c::compact(ui, "↓", gidx + 1 < total_in_group) {
                                send_feature(
                                    "enhance",
                                    "move",
                                    None,
                                    revision,
                                    json!({"id": id, "direction": "down"}),
                                );
                            }
                            ui.container(Style::column().fill().gap(2.0))
                                .children(|ui| {
                                    c::section_label(ui, pal, &name);
                                    c::muted_caption(
                                        ui,
                                        pal,
                                        &format!("{kind_label} · {}", item_brief(item)),
                                    );
                                });
                            if c::compact(
                                ui,
                                if trusted {
                                    enh("enhance.v4.trusted")
                                } else {
                                    enh("enhance.v4.review_trust")
                                },
                                true,
                            ) {
                                with_state(|s| s.enhance.trust_review = Some(id.clone()));
                            }
                            let was = enabled_box;
                            if c::toggle(ui, pal, &name, &mut enabled_box, true)
                                && enabled_box != was
                            {
                                if enabled_box && !trusted {
                                    with_state(|s| s.enhance.trust_review = Some(id.clone()));
                                } else {
                                    send_feature(
                                        "enhance",
                                        "set_enabled",
                                        None,
                                        revision,
                                        json!({"id": id, "enabled": enabled_box}),
                                    );
                                }
                            }
                            if c::compact(ui, strings.common.edit, true) {
                                with_state(|s| open_edit(&mut s.enhance, item));
                            }
                            if c::compact(ui, enh("enhance.ui.duplicate"), true) {
                                send_feature(
                                    "enhance",
                                    "duplicate",
                                    None,
                                    revision,
                                    json!({"id": id}),
                                );
                            }
                            if c::compact(ui, enh("enhance.v4.history"), true) {
                                with_state(|s| {
                                    s.enhance.history_id = id.clone();
                                    s.enhance.overlay = "history".into();
                                });
                            }
                            if c::danger_action(ui, enh("enhance.ui.delete"), true) {
                                with_state(|s| s.enhance.confirm_delete = Some(id.clone()));
                            }
                        });
                }
            }
        }
        // Footer: status + Preview.
        let active_count = items
            .iter()
            .filter(|i| get_bool(i, "enabled") && get_bool(i, "trusted"))
            .count();
        ui.row()
            .w(Sizing::FILL)
            .pt(8.0)
            .gap(8.0)
            .items_center()
            .children(|ui| {
                c::muted_caption(
                    ui,
                    pal,
                    &format!(
                        "{} · {}",
                        fmt(
                            feature_locales::ENHANCE,
                            "enhance.v4.footer_active",
                            &[("count", &active_count.to_string())]
                        ),
                        enh("enhance.v4.footer_trust_note")
                    ),
                );
                ui.spacer();
                let numeric_id: u64 = selected.parse().unwrap_or(0);
                let source_nm = source_name_of(app, &selected);
                if c::primary_action(
                    ui,
                    enh("enhance.v4.preview_btn"),
                    !items.is_empty() && !selected.is_empty(),
                ) {
                    send_feature(
                        "enhance",
                        "preview_native",
                        Some(format!("native-{selected}")),
                        revision,
                        json!({"id": numeric_id, "name": source_nm}),
                    );
                    with_state(|s| {
                        s.enhance.view = EnhanceView::Preview;
                        s.enhance.preview_filter = 0;
                        s.enhance.publish_confirm = false;
                    });
                }
            });
    }

    fn render_editor(
        ui: &mut Ui<'_>,
        app: &mut CpuiApp,
        pal: &Palette,
        snap: &Value,
        revision: u64,
    ) {
        let _ = snap;
        let sources = normal_sources(app);
        let selected = resolve_source_id(app, &with_state(|s| s.enhance.selected_source.clone()));
        // Pull drafts out for field binding.
        let mut name = with_state(|s| s.enhance.name.clone());
        let mut name_touched = with_state(|s| s.enhance.name_touched);
        let mut profile_id = with_state(|s| s.enhance.profile_id.clone());
        let kind_idx = with_state(|s| s.enhance.edit_kind);
        let edit_id = with_state(|s| s.enhance.edit_id.clone());
        let mut rule_type_idx = with_state(|s| s.enhance.rule_type_idx);
        let mut rule_value = with_state(|s| s.enhance.rule_value.clone());
        let mut rule_target_kind = with_state(|s| s.enhance.rule_target_kind_idx);
        let mut rule_group = with_state(|s| s.enhance.rule_group.clone());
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
        let mut cfg_visual = with_state(|s| s.enhance.cfg_visual);
        let mut cfg_op_idx = with_state(|s| s.enhance.cfg_op_idx);
        let mut cfg_path = with_state(|s| s.enhance.cfg_path.clone());
        let mut cfg_value = with_state(|s| s.enhance.cfg_value.clone());
        let mut cfg_extra_ops = with_state(|s| s.enhance.cfg_extra_ops.clone());
        let mut script_expanded = with_state(|s| s.enhance.script_expanded);
        let error = with_state(|s| s.enhance.error.clone());
        let pid_native = if profile_id.is_empty() {
            format!("native-{selected}")
        } else {
            profile_id.clone()
        };
        let editor_title = match kind_idx {
            0 => {
                if edit_id.is_empty() {
                    enh("enhance.v4.rule_new")
                } else {
                    enh("enhance.v4.rule_edit")
                }
            }
            1 => enh("enhance.v4.kind_config"),
            2 => enh("enhance.v4.kind_script"),
            _ => enh("enhance.v4.kind_nodes"),
        };
        let mut back_clicked = false;
        ui.row().gap(8.0).items_center().children(|ui| {
            if c::ghost_action(ui, enh("enhance.v4.back_edit"), true) {
                back_clicked = true;
            }
            ui.text(editor_title.to_owned())
                .text_size(17.0)
                .font_weight(crate::ui_cpui::theme::weight_semibold())
                .text_color(pal.ink);
            ui.spacer();
            if kind_idx == 0 && c::compact(ui, enh("enhance.v4.rule_batch_btn"), true) {
                with_state(|s| s.enhance.overlay = "batch".into());
            }
            if kind_idx == 2 && c::compact(ui, enh("enhance.v4.script_library"), true) {
                with_state(|s| s.enhance.overlay = "library".into());
            }
            if c::compact(ui, enh("enhance.v4.help"), true) {
                with_state(|s| s.enhance.overlay = "help".into());
            }
        });
        c::card(ui, pal, |ui| {
            field_label(ui, pal, enh("enhance.v4.basic_info"));
            field_label(ui, pal, enh("enhance.v4.name"));
            if c::field(
                ui,
                pal,
                &mut name,
                enh("enhance.ui.name_placeholder"),
                false,
            ) {
                name_touched = true;
            }
            field_label(ui, pal, enh("enhance.ui.scope_label"));
            {
                let mut opts: Vec<(usize, String)> =
                    vec![(0, enh("enhance.v4.scope_global").to_owned())];
                for (i, (_, n, _)) in sources.iter().enumerate() {
                    opts.push((i + 1, n.clone()));
                }
                let mut sel = if profile_id.is_empty() {
                    0
                } else {
                    sources
                        .iter()
                        .position(|(id, _, _)| format!("native-{id}") == profile_id)
                        .map(|i| i + 1)
                        .unwrap_or(0)
                };
                if c::dropdown_w(
                    ui,
                    pal,
                    enh("enhance.ui.scope_label"),
                    &mut sel,
                    &opts,
                    200.0,
                ) {
                    profile_id = if sel == 0 {
                        String::new()
                    } else {
                        format!("native-{}", sources[sel - 1].0)
                    };
                }
            }
            match kind_idx {
                0 => {
                    let ty = RULE_TYPES[rule_type_idx.min(RULE_TYPES.len() - 1)];
                    field_label(ui, pal, enh("enhance.v4.match_cond"));
                    let mut sel = rule_type_idx;
                    let opts: Vec<(usize, String)> = RULE_TYPES
                        .iter()
                        .enumerate()
                        .map(|(i, t)| (i, rule_type_label(t).to_owned()))
                        .collect();
                    if c::dropdown_w(
                        ui,
                        pal,
                        enh("enhance.v4.match_cond"),
                        &mut sel,
                        &opts,
                        124.0,
                    ) {
                        rule_type_idx = sel;
                    }
                    let value_changed = c::field(ui, pal, &mut rule_value, "office.example", false);
                    let hint_text = match ty {
                        "DOMAIN-SUFFIX" => fmt(
                            feature_locales::ENHANCE,
                            "enhance.v4.rule_hint_suffix",
                            &[(
                                "val",
                                if rule_value.trim().is_empty() {
                                    "example.com"
                                } else {
                                    rule_value.trim()
                                },
                            )],
                        ),
                        "DOMAIN" => enh("enhance.v4.rule_hint_domain").to_owned(),
                        "DOMAIN-KEYWORD" => enh("enhance.v4.rule_hint_keyword").to_owned(),
                        "IP-CIDR" | "IP-CIDR6" => enh("enhance.v4.rule_hint_cidr").to_owned(),
                        "PROCESS-NAME" => enh("enhance.v4.rule_hint_process").to_owned(),
                        _ => enh("enhance.v4.rule_hint_geo").to_owned(),
                    };
                    hint(ui, pal, &hint_text);
                    let eligible = matches!(ty, "IP-CIDR" | "IP-CIDR6" | "GEOIP" | "RULE-SET");
                    if eligible {
                        ui.row().gap(7.0).items_center().children(|ui| {
                            let mut box_style = Style::row()
                                .w(15.0)
                                .h(15.0)
                                .rounded(4.0)
                                .items_center()
                                .justify_center();
                            box_style = if no_resolve {
                                box_style.bg(pal.primary_fill).border(1.0, pal.primary_fill)
                            } else {
                                box_style.bg(pal.surface).border(1.0, pal.edge)
                            };
                            ui.container(box_style).children(|ui| {
                                if no_resolve {
                                    ui.text("✓".to_owned())
                                        .text_size(10.0)
                                        .text_color(pal.on_primary);
                                }
                                if c::overlay_click(ui, enh("enhance.v4.no_resolve"), true) {
                                    no_resolve = !no_resolve;
                                }
                            });
                            c::muted_caption(ui, pal, enh("enhance.v4.no_resolve"));
                        });
                    }
                    field_label(ui, pal, enh("enhance.v4.route_way"));
                    field_label(ui, pal, enh("enhance.v4.target"));
                    let targets = [
                        enh("enhance.v4.target_direct"),
                        enh("enhance.v4.target_group"),
                        enh("enhance.v4.target_reject"),
                    ];
                    c::segmented_bar(
                        ui,
                        pal,
                        enh("enhance.v4.target"),
                        &mut rule_target_kind,
                        &targets,
                    );
                    let groups = source_groups(&pid_native);
                    if rule_target_kind == 1 {
                        let gopts: Vec<(usize, String)> = if groups.is_empty() {
                            vec![(0, "PROXY".to_owned())]
                        } else {
                            groups
                                .iter()
                                .enumerate()
                                .map(|(i, g)| (i, g.clone()))
                                .collect()
                        };
                        let mut gsel = groups.iter().position(|g| *g == rule_group).unwrap_or(0);
                        if c::dropdown_w(
                            ui,
                            pal,
                            enh("enhance.v4.target"),
                            &mut gsel,
                            &gopts,
                            150.0,
                        ) {
                            rule_group = if groups.is_empty() {
                                "PROXY".into()
                            } else {
                                groups[gsel].clone()
                            };
                        }
                    }
                    let resolved_target = match rule_target_kind {
                        0 => "DIRECT".to_owned(),
                        2 => "REJECT".to_owned(),
                        _ => {
                            if groups.contains(&rule_group) {
                                rule_group.clone()
                            } else if rule_group.is_empty() {
                                groups.first().cloned().unwrap_or_else(|| "PROXY".into())
                            } else {
                                rule_group.clone()
                            }
                        }
                    };
                    if !name_touched && (value_changed || rule_target_kind == 1) {
                        let tk = match rule_target_kind {
                            0 => "direct",
                            2 => "reject",
                            _ => "group",
                        };
                        name = suggest_rule_name(ty, &rule_value, tk);
                    }
                    field_label(ui, pal, enh("enhance.v4.rule_pos"));
                    let positions = [
                        enh("enhance.v4.pos_top"),
                        enh("enhance.v4.pos_bottom"),
                        enh("enhance.v4.pos_delete"),
                    ];
                    let pos_opts: Vec<(usize, String)> = positions
                        .iter()
                        .enumerate()
                        .map(|(i, p)| (i, (*p).to_owned()))
                        .collect();
                    let mut psel = rule_pos;
                    if c::dropdown_w(
                        ui,
                        pal,
                        enh("enhance.v4.rule_pos"),
                        &mut psel,
                        &pos_opts,
                        124.0,
                    ) {
                        rule_pos = psel;
                    }
                    let (existing_rules, has_fallback) = source_rules(&pid_native);
                    if rule_pos == 1 && has_fallback {
                        ui.text(enh("enhance.v4.rule_fallback_warn").to_owned())
                            .text_size(tokens::TEXT_CAPTION)
                            .text_color(pal.warn);
                    }
                    if !rule_value.trim().is_empty()
                        && existing_rules.iter().any(|r| {
                            r.to_lowercase()
                                .starts_with(&format!("{ty},{}", rule_value.trim()).to_lowercase())
                        })
                    {
                        ui.text(enh("enhance.v4.rule_dup_warn").to_owned())
                            .text_size(tokens::TEXT_CAPTION)
                            .text_color(pal.warn);
                    }
                    if rule_target_kind == 1
                        && !groups.contains(&resolved_target)
                        && resolved_target != "PROXY"
                    {
                        ui.text(enh("enhance.v4.rule_missing_target").to_owned())
                            .text_size(tokens::TEXT_CAPTION)
                            .text_color(pal.warn);
                    }
                    field_label(ui, pal, enh("enhance.v4.rule_preview"));
                    ui.row().gap(2.0).items_center().children(|ui| {
                        ui.text(format!("{ty},"))
                            .text_size(tokens::TEXT_SMALL)
                            .font_weight(crate::ui_cpui::theme::weight_semibold())
                            .text_color(pal.ink);
                        c::muted_caption(
                            ui,
                            pal,
                            &format!(
                                "{},",
                                if rule_value.trim().is_empty() {
                                    "…"
                                } else {
                                    rule_value.trim()
                                }
                            ),
                        );
                        let suffix = if no_resolve && eligible {
                            ", no-resolve"
                        } else {
                            ""
                        };
                        ui.text(format!("{resolved_target}{suffix}"))
                            .text_size(tokens::TEXT_SMALL)
                            .font_weight(crate::ui_cpui::theme::weight_medium())
                            .text_color(pal.accent);
                    });
                    // Stash resolved target for write-back below.
                    rule_group = if rule_target_kind == 1 {
                        resolved_target
                    } else {
                        rule_group.clone()
                    };
                }
                3 => {
                    field_label(ui, pal, enh("enhance.v4.nodes_edit_way"));
                    let ops = [
                        enh("enhance.v4.nodes_op_rename"),
                        enh("enhance.v4.nodes_op_delete"),
                        enh("enhance.v4.nodes_op_dynamic"),
                    ];
                    c::segmented_bar(ui, pal, "op", &mut nodes_op, &ops);
                    match nodes_op {
                        0 => {
                            field_label(ui, pal, enh("enhance.v4.nodes_find"));
                            c::field(ui, pal, &mut n_old, "", false);
                            field_label(ui, pal, enh("enhance.v4.nodes_replace"));
                            c::field(ui, pal, &mut n_new, "", false);
                        }
                        1 => {
                            c::multiline_field(ui, pal, &mut n_names, "", 4, false);
                        }
                        _ => {
                            field_label(ui, pal, enh("enhance.v4.nodes_dyn_include"));
                            c::field(
                                ui,
                                pal,
                                &mut n_inc,
                                enh("enhance.v4.nodes_dyn_include"),
                                false,
                            );
                            field_label(ui, pal, enh("enhance.v4.nodes_dyn_exclude"));
                            c::field(
                                ui,
                                pal,
                                &mut n_exc,
                                enh("enhance.v4.nodes_dyn_exclude"),
                                false,
                            );
                            field_label(ui, pal, enh("enhance.v4.nodes_dyn_pattern"));
                            c::field(
                                ui,
                                pal,
                                &mut n_pat,
                                enh("enhance.v4.nodes_dyn_pattern"),
                                false,
                            );
                            field_label(ui, pal, enh("enhance.v4.nodes_dyn_rep"));
                            c::field(ui, pal, &mut n_rep, enh("enhance.v4.nodes_dyn_rep"), false);
                            hint(ui, pal, enh("enhance.v4.nodes_dyn_hint"));
                        }
                    }
                    field_label(ui, pal, enh("enhance.v4.nodes_effect_preview"));
                    let node_names = source_nodes(&pid_native);
                    let delete_names = parse_lines(&n_names);
                    let mut matched: Vec<String> = Vec::new();
                    for node_name in &node_names {
                        let shown = match nodes_op {
                            0 => {
                                if !n_old.trim().is_empty() && *node_name == n_old.trim() {
                                    Some(format!("{node_name} → {}", n_new.trim()))
                                } else {
                                    None
                                }
                            }
                            1 => {
                                if delete_names.contains(node_name) {
                                    Some(node_name.clone())
                                } else {
                                    None
                                }
                            }
                            _ => clashlite::features::enhance::dynamic_replace_preview(
                                node_name, &n_pat, &n_rep,
                            )
                            .filter(|new| new != node_name)
                            .map(|new| format!("{node_name} → {new}")),
                        };
                        if let Some(row) = shown {
                            matched.push(row);
                        }
                    }
                    for row in matched.iter().take(10) {
                        c::muted_caption(ui, pal, row);
                    }
                    if matched.len() > 10 {
                        c::muted_caption(ui, pal, &format!("+{}", matched.len() - 10));
                    }
                }
                1 => {
                    ui.row().gap(8.0).justify_end().children(|ui| {
                        if c::compact(
                            ui,
                            if cfg_visual {
                                enh("enhance.v4.config_mode_json")
                            } else {
                                enh("enhance.v4.config_mode_visual")
                            },
                            true,
                        ) {
                            if cfg_visual {
                                let op_name = CFG_OPS[cfg_op_idx.min(CFG_OPS.len() - 1)];
                                let path = parse_path_text(&cfg_path).unwrap_or_default();
                                let mut first = json!({"op": op_name, "path": path});
                                if op_name != "delete" {
                                    first["value"] = cfg_coerce(&cfg_value);
                                }
                                let mut ops = vec![first];
                                ops.extend(cfg_extra_ops.iter().cloned());
                                code_text = serde_json::to_string_pretty(&json!({
                                    "format": 1, "ops": ops
                                }))
                                .unwrap_or_default();
                                cfg_visual = false;
                            } else if let Ok(def) = serde_json::from_str::<Value>(code_text.trim())
                                && let Some(ops) = def.get("ops").and_then(Value::as_array)
                                && let Some(first) = ops.first()
                            {
                                cfg_op_idx = CFG_OPS
                                    .iter()
                                    .position(|o| *o == get_str(first, "op"))
                                    .unwrap_or(0);
                                cfg_path = format_path_json(first.get("path"));
                                cfg_value = match first.get("value") {
                                    Some(Value::String(s)) => s.clone(),
                                    Some(v) => v.to_string(),
                                    None => String::new(),
                                };
                                cfg_extra_ops = ops.iter().skip(1).cloned().collect();
                                cfg_visual = true;
                            }
                        }
                    });
                    if cfg_visual {
                        field_label(ui, pal, enh("enhance.v4.config_op"));
                        let op_labels = [
                            enh("enhance.v4.config_op_replace"),
                            enh("enhance.v4.config_op_merge"),
                            enh("enhance.v4.config_op_delete"),
                            enh("enhance.v4.config_op_prepend"),
                            enh("enhance.v4.config_op_append"),
                        ];
                        let opts: Vec<(usize, String)> = op_labels
                            .iter()
                            .enumerate()
                            .map(|(i, l)| (i, (*l).to_owned()))
                            .collect();
                        let mut sel = cfg_op_idx;
                        if c::dropdown_w(
                            ui,
                            pal,
                            enh("enhance.v4.config_op"),
                            &mut sel,
                            &opts,
                            140.0,
                        ) {
                            cfg_op_idx = sel;
                        }
                        field_label(ui, pal, enh("enhance.v4.config_path"));
                        c::field(ui, pal, &mut cfg_path, "log-level", false);
                        if CFG_OPS[cfg_op_idx.min(CFG_OPS.len() - 1)] != "delete" {
                            field_label(ui, pal, enh("enhance.v4.config_value"));
                            c::field(ui, pal, &mut cfg_value, "info", false);
                        }
                        hint(
                            ui,
                            pal,
                            enh(match CFG_OPS[cfg_op_idx.min(CFG_OPS.len() - 1)] {
                                "merge" => "enhance.v4.config_hint_merge",
                                "delete" => "enhance.v4.config_hint_delete",
                                "prepend" => "enhance.v4.config_hint_prepend",
                                "append" => "enhance.v4.config_hint_append",
                                _ => "enhance.v4.config_hint_replace",
                            }),
                        );
                        field_label(ui, pal, enh("enhance.v4.config_preview"));
                        ui.row().gap(6.0).items_center().children(|ui| {
                            ui.text(op_labels[cfg_op_idx.min(op_labels.len() - 1)].to_owned())
                                .text_size(tokens::TEXT_SMALL)
                                .font_weight(crate::ui_cpui::theme::weight_semibold())
                                .text_color(pal.ink);
                            c::muted_caption(ui, pal, &format!("/{cfg_path}"));
                            if CFG_OPS[cfg_op_idx.min(CFG_OPS.len() - 1)] != "delete" {
                                ui.text(cfg_value.clone())
                                    .text_size(tokens::TEXT_SMALL)
                                    .text_color(pal.accent);
                            }
                        });
                    } else {
                        field_label(ui, pal, enh("enhance.ui.definition"));
                        c::multiline_field(ui, pal, &mut code_text, "", 10, true);
                    }
                }
                _ => {
                    ui.container(
                        Style::column()
                            .w(Sizing::FILL)
                            .rounded(10.0)
                            .border(1.0, pal.edge)
                            .bg(pal.surface_alt),
                    )
                    .children(|ui| {
                        ui.row()
                            .w(Sizing::FILL)
                            .gap(8.0)
                            .items_center()
                            .px(12.0)
                            .py(8.0)
                            .children(|ui| {
                                c::row_label(ui, pal, "main.js");
                                ui.spacer();
                                if c::compact(ui, enh("enhance.v4.script_dry_run"), true) {
                                    with_state(|s| {
                                        s.enhance.code_text = code_text.clone();
                                        s.enhance.dry_confirm = true;
                                    });
                                }
                                if c::compact(
                                    ui,
                                    if script_expanded {
                                        enh("enhance.v4.script_shrink")
                                    } else {
                                        enh("enhance.v4.script_expand")
                                    },
                                    true,
                                ) {
                                    script_expanded = !script_expanded;
                                }
                                c::muted_caption(ui, pal, "JavaScript");
                            });
                        c::divider(ui, pal);
                        ui.container(Style::column().w(Sizing::FILL).p(12.0))
                            .children(|ui| {
                                c::multiline_field(
                                    ui,
                                    pal,
                                    &mut code_text,
                                    "",
                                    if script_expanded { 16 } else { 10 },
                                    true,
                                );
                            });
                        c::divider(ui, pal);
                        ui.row()
                            .w(Sizing::FILL)
                            .gap(8.0)
                            .items_center()
                            .px(12.0)
                            .py(8.0)
                            .children(|ui| {
                                c::muted_caption(ui, pal, enh("enhance.v4.script_sandbox"));
                                ui.spacer();
                                c::muted_caption(ui, pal, "UTF-8");
                            });
                    });
                }
            }
            if !error.is_empty() {
                ui.text(error.clone())
                    .text_size(tokens::TEXT_SMALL)
                    .text_color(pal.danger);
            }
        });
        // Write drafts back; rule_target resolved from target kind above.
        let resolved_rule_target = match rule_target_kind {
            0 => "DIRECT".to_owned(),
            2 => "REJECT".to_owned(),
            _ => {
                if rule_group.is_empty() {
                    "PROXY".into()
                } else {
                    rule_group.clone()
                }
            }
        };
        with_state(|s| {
            s.enhance.name = name.clone();
            s.enhance.name_touched = name_touched;
            s.enhance.profile_id = profile_id.clone();
            s.enhance.scope_idx = if profile_id.is_empty() { 0 } else { 1 };
            s.enhance.rule_type_idx = rule_type_idx;
            s.enhance.rule_value = rule_value.clone();
            s.enhance.rule_target = resolved_rule_target.clone();
            s.enhance.rule_target_kind_idx = rule_target_kind;
            s.enhance.rule_group = rule_group.clone();
            s.enhance.rule_position_idx = rule_pos;
            s.enhance.rule_no_resolve = no_resolve;
            s.enhance.code_text = code_text.clone();
            s.enhance.nodes_op_idx = nodes_op;
            s.enhance.nodes_old = n_old.clone();
            s.enhance.nodes_new = n_new.clone();
            s.enhance.nodes_names = n_names.clone();
            s.enhance.nodes_include = n_inc.clone();
            s.enhance.nodes_exclude = n_exc.clone();
            s.enhance.nodes_pattern = n_pat.clone();
            s.enhance.nodes_replacement = n_rep.clone();
            s.enhance.cfg_visual = cfg_visual;
            s.enhance.cfg_op_idx = cfg_op_idx;
            s.enhance.cfg_path = cfg_path.clone();
            s.enhance.cfg_value = cfg_value.clone();
            s.enhance.cfg_extra_ops = cfg_extra_ops.clone();
            s.enhance.script_expanded = script_expanded;
        });
        if back_clicked {
            let dirty = with_state(|s| draft_sig(&s.enhance) != s.enhance.opened_sig);
            if dirty {
                with_state(|s| s.enhance.overlay = "discard".into());
            } else {
                with_state(|s| s.enhance.view = EnhanceView::List);
            }
            return;
        }
        // Footer: status + Cancel / Save draft / Review & enable.
        ui.row().gap(8.0).items_center().children(|ui| {
            c::muted_caption(ui, pal, enh("enhance.v4.footer_trust_note"));
            ui.spacer();
            if c::ghost_action(ui, enh("enhance.v4.cancel"), true) {
                let dirty = with_state(|s| {
                    draft_sig(&s.enhance) != s.enhance.opened_sig
                });
                if dirty {
                    with_state(|s| s.enhance.overlay = "discard".into());
                } else {
                    with_state(|s| s.enhance.view = EnhanceView::List);
                }
            }
            let attempt = |trust_after: bool| {
                let st_snapshot = with_state(|s| EnhanceState {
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
                    cfg_visual: s.enhance.cfg_visual,
                    cfg_op_idx: s.enhance.cfg_op_idx,
                    cfg_path: s.enhance.cfg_path.clone(),
                    cfg_value: s.enhance.cfg_value.clone(),
                    cfg_extra_ops: s.enhance.cfg_extra_ops.clone(),
                    ..EnhanceState::default()
                });
                let nm = with_state(|s| s.enhance.name.trim().to_owned());
                let res = if nm.is_empty() {
                    Err(enh("enhance.ui.need_name").to_owned())
                } else {
                    build_definition(&st_snapshot)
                };
                match res {
                    Ok(definition) => {
                        let profile_id =
                            with_state(|s| s.enhance.profile_id.clone());
                        let edit_id = with_state(|s| s.enhance.edit_id.clone());
                        let kind = backend_kind(st_snapshot.edit_kind);
                        send_feature(
                            "enhance",
                            "save",
                            None,
                            revision,
                            json!({"item":{
                                "id":edit_id,"name":nm,"kind":kind,
                                "scope":if profile_id.is_empty() {"global"} else {"profile"},
                                "profile_id":if profile_id.is_empty() { Value::Null } else { json!(profile_id) },
                                "source":"manual",
                                "format_version":1,"definition":definition
                            }}),
                        );
                        with_state(|s| {
                            s.enhance.error.clear();
                            s.enhance.view = EnhanceView::List;
                            if trust_after {
                                s.enhance.pending_trust_name =
                                    s.enhance.name.trim().to_owned();
                            }
                        });
                    }
                    Err(e) => {
                        with_state(|s| s.enhance.error = e);
                    }
                }
            };
            if c::action(ui, enh("enhance.v4.save_draft"), true) {
                attempt(false);
            }
            if c::primary_action(ui, enh("enhance.v4.check_enable"), true) {
                attempt(true);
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
        let sources = normal_sources(app);
        let selected = resolve_source_id(app, &with_state(|s| s.enhance.selected_source.clone()));
        let target_pid = format!("native-{selected}");
        let preview = snap.get("preview").cloned().unwrap_or(Value::Null);
        let status = get_str(&preview, "status");
        let belongs = !preview.is_null()
            && preview.get("profile_id").and_then(Value::as_str) == Some(target_pid.as_str());
        let current = preview.get("base_revision").and_then(Value::as_u64) == Some(revision);
        // Header: back + title + source picker (sends preview on change).
        ui.row().gap(8.0).items_center().children(|ui| {
            if c::ghost_action(ui, enh("enhance.v4.back_edit"), true) {
                with_state(|s| s.enhance.view = EnhanceView::List);
            }
            ui.text(enh("enhance.v4.preview_btn").to_owned())
                .text_size(17.0)
                .font_weight(crate::ui_cpui::theme::weight_semibold())
                .text_color(pal.ink);
            ui.spacer();
            if !sources.is_empty() {
                let opts: Vec<(usize, String)> = sources
                    .iter()
                    .enumerate()
                    .map(|(i, (_, n, _))| (i, n.clone()))
                    .collect();
                let mut sel = sources
                    .iter()
                    .position(|(id, _, _)| id.to_string() == selected)
                    .unwrap_or(0);
                if c::dropdown_w(
                    ui,
                    pal,
                    enh("enhance.v4.preview_source"),
                    &mut sel,
                    &opts,
                    140.0,
                ) {
                    let (id, nm, _) = &sources[sel];
                    with_state(|s| {
                        s.enhance.selected_source = id.to_string();
                        s.enhance.publish_confirm = false;
                    });
                    send_feature(
                        "enhance",
                        "preview_native",
                        Some(format!("native-{id}")),
                        revision,
                        json!({"id": id, "name": nm}),
                    );
                }
            }
        });
        // Lifecycle banners.
        if status == "running" || status == "cancelling" {
            ui.row().gap(8.0).items_center().children(|ui| {
                ui.text(enh(&format!("enhance.ui.status.{status}")).to_owned())
                    .text_size(tokens::TEXT_SMALL)
                    .text_color(pal.accent);
                if c::action(ui, strings.common.cancel, true) {
                    send_feature("enhance", "cancel", None, revision, json!({}));
                }
            });
        }
        if !preview.is_null() && !current {
            ui.text(enh("enhance.ui.preview_outdated").to_owned())
                .text_size(tokens::TEXT_CAPTION)
                .text_color(pal.warn);
        }
        for d in get_arr(&preview, "diagnostics") {
            ui.text(diagnostic_text(d))
                .text_size(tokens::TEXT_SMALL)
                .text_color(pal.danger);
        }
        let diff = preview.get("diff").cloned().unwrap_or(Value::Null);
        let entries: Vec<Value> = diff
            .get("entries")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let added = entries
            .iter()
            .filter(|e| get_str(e, "change") == "added")
            .count();
        let removed = entries
            .iter()
            .filter(|e| get_str(e, "change") == "removed")
            .count();
        let changed = entries.len().saturating_sub(added + removed);
        let mut filter_idx = with_state(|s| s.enhance.preview_filter);
        let filter_labels = [
            format!("{} {}", enh("enhance.v4.preview_all"), entries.len()),
            format!("{} {added}", enh("enhance.v4.preview_added")),
            format!("{} {changed}", enh("enhance.v4.preview_changed")),
            format!("{} {removed}", enh("enhance.v4.preview_removed")),
        ];
        let filter_refs: Vec<&str> = filter_labels.iter().map(String::as_str).collect();
        ui.row().gap(8.0).items_center().flex_wrap().children(|ui| {
            if c::segmented_bar(
                ui,
                pal,
                enh("enhance.v4.preview_btn"),
                &mut filter_idx,
                &filter_refs,
            ) {
                with_state(|s| s.enhance.preview_filter = filter_idx);
            }
            ui.spacer();
            if c::compact(ui, enh("enhance.v4.exec_order"), true) {
                with_state(|s| s.enhance.overlay = "exec".into());
            }
        });
        let filtered: Vec<&Value> = entries
            .iter()
            .filter(|e| match filter_idx {
                1 => get_str(e, "change") == "added",
                2 => !matches!(get_str(e, "change").as_str(), "added" | "removed"),
                3 => get_str(e, "change") == "removed",
                _ => true,
            })
            .collect();
        if filtered.is_empty() {
            ui.container(
                Style::column()
                    .w(Sizing::FILL)
                    .gap(4.0)
                    .items_center()
                    .justify_center()
                    .py(24.0)
                    .px(16.0),
            )
            .children(|ui| {
                ui.text(enh("enhance.v4.no_changes_title").to_owned())
                    .text_size(15.0)
                    .font_weight(crate::ui_cpui::theme::weight_semibold())
                    .text_color(pal.ink);
                ui.text(enh("enhance.v4.no_changes_desc").to_owned())
                    .text_size(tokens::TEXT_SMALL)
                    .text_color(pal.muted);
            });
        } else {
            ui.row().gap(8.0).px(4.0).py(6.0).children(|ui| {
                ui.container(Style::column().w(72.0)).children(|ui| {
                    c::muted_caption(ui, pal, enh("enhance.v4.col_type"));
                });
                ui.container(Style::column().w(130.0)).children(|ui| {
                    c::muted_caption(ui, pal, enh("enhance.v4.col_field"));
                });
                c::muted_caption(ui, pal, enh("enhance.v4.col_content"));
            });
            c::divider(ui, pal);
            let category_label = |cat: &str| -> &'static str {
                match cat {
                    "rule" => enh("enhance.v4.kind_rule"),
                    "node" => enh("enhance.v4.kind_nodes"),
                    "group" => enh("enhance.v4.target_group"),
                    _ => enh("enhance.v4.config_fields"),
                }
            };
            for e in &filtered {
                let change = get_str(e, "change");
                let (clabel, color) = match change.as_str() {
                    "added" => (enh("enhance.v4.preview_added"), pal.accent),
                    "removed" => (enh("enhance.v4.preview_removed"), pal.danger),
                    _ => (enh("enhance.v4.preview_changed"), pal.mint),
                };
                let before = e.get("before").and_then(Value::as_str);
                let after = e.get("after").and_then(Value::as_str);
                let path = get_str(e, "path");
                let content = match (before, after) {
                    (Some(b), Some(a)) => format!("{b} → {a}"),
                    (None, Some(a)) => a.to_owned(),
                    (Some(b), None) => b.to_owned(),
                    (None, None) => path.clone(),
                };
                ui.row()
                    .gap(8.0)
                    .items_center()
                    .px(4.0)
                    .py(6.0)
                    .children(|ui| {
                        ui.container(Style::column().w(72.0)).children(|ui| {
                            ui.text(clabel.to_owned())
                                .text_size(tokens::TEXT_SMALL)
                                .font_weight(crate::ui_cpui::theme::weight_medium())
                                .text_color(color);
                        });
                        ui.container(Style::column().w(130.0)).children(|ui| {
                            ui.text(category_label(&get_str(e, "category")).to_owned())
                                .text_size(tokens::TEXT_SMALL)
                                .text_color(pal.ink);
                        });
                        ui.container(Style::column().fill()).children(|ui| {
                            ui.text(content)
                                .text_size(tokens::TEXT_SMALL)
                                .text_color(pal.ink);
                        });
                    });
                c::divider(ui, pal);
            }
            if get_bool(&diff, "truncated") {
                let total =
                    get_u64(&diff, "added") + get_u64(&diff, "removed") + get_u64(&diff, "changed");
                ui.text(fmt(
                    feature_locales::ENHANCE,
                    "enhance.v4.truncated_note",
                    &[("total", &total.to_string())],
                ))
                .text_size(tokens::TEXT_CAPTION)
                .text_color(pal.warn);
            }
            let structural = get_u64(&diff, "structural_changes");
            if structural > 0 {
                c::muted_caption(
                    ui,
                    pal,
                    &fmt(
                        feature_locales::ENHANCE,
                        "enhance.v4.structural_note",
                        &[("count", &structural.to_string())],
                    ),
                );
            }
        }
        // Technical details (folded).
        let tech_open = with_state(|s| s.enhance.tech_open);
        ui.row().gap(8.0).children(|ui| {
            if c::compact(ui, enh("enhance.v4.tech_details"), true) {
                with_state(|s| s.enhance.tech_open = !s.enhance.tech_open);
            }
        });
        if tech_open && belongs {
            let tech_text = format!(
                "job: {}\nbase_revision: {}\nchain_digest: {}\ntree_digest: {}\nentries: {}",
                get_u64(&preview, "job_id"),
                get_u64(&preview, "base_revision"),
                clipped(
                    preview
                        .get("chain_digest")
                        .and_then(Value::as_str)
                        .unwrap_or("—"),
                    48
                ),
                clipped(
                    preview
                        .get("tree_digest")
                        .and_then(Value::as_str)
                        .unwrap_or("—"),
                    48
                ),
                entries.len(),
            );
            c::card_tinted(ui, pal, pal.surface_alt, pal.edge, |ui| {
                ui.text(tech_text)
                    .text_size(tokens::TEXT_CAPTION)
                    .text_color(pal.muted);
            });
        }
        // Published banner (already-confirmed result for this source).
        let applied = snap.get("last_applied").cloned().unwrap_or(Value::Null);
        let applied_belongs = !applied.is_null()
            && applied
                .get("enhanced")
                .and_then(|e| e.get("profile_id"))
                .and_then(Value::as_str)
                == Some(target_pid.as_str());
        if applied_belongs {
            let digest = get_str(&applied, "tree_digest");
            let pid = applied
                .get("enhanced")
                .and_then(|e| e.get("profile_id"))
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            let draft_key = format!("enhanced:{pid}");
            let published = app.status.library.cards.iter().any(|c| {
                c.draft
                    .as_ref()
                    .is_some_and(|(k, d)| *k == draft_key && *d == digest)
            });
            c::card_tinted(ui, pal, pal.surface_alt, pal.edge, |ui| {
                ui.row()
                    .gap(12.0)
                    .items_center()
                    .justify_between()
                    .children(|ui| {
                        ui.container(Style::column().fill()).children(|ui| {
                            ui.text(
                                if published {
                                    enh("enhance.ui.published_hint")
                                } else {
                                    enh("enhance.ui.confirmed_hint")
                                }
                                .to_owned(),
                            )
                            .text_size(tokens::TEXT_CAPTION)
                            .text_color(pal.muted);
                        });
                        if !published
                            && c::primary_action(ui, enh("enhance.v4.publish_switch"), true)
                        {
                            with_state(|s| s.enhance.publish_confirm = true);
                        }
                    });
            });
            let _ = digest;
        }
        // Publish confirmation (two-step).
        if applied_belongs && with_state(|s| s.enhance.publish_confirm) {
            let digest = get_str(&applied, "tree_digest");
            c::card(ui, pal, |ui| {
                c::section_label(ui, pal, enh("enhance.v4.publish_modal_title"));
                ui.text(fmt(
                    feature_locales::ENHANCE,
                    "enhance.v4.publish_modal_desc",
                    &[("name", &source_name_of(app, &selected))],
                ))
                .text_size(tokens::TEXT_SMALL)
                .text_color(pal.muted);
                ui.row().gap(8.0).justify_end().children(|ui| {
                    if c::ghost_action(ui, enh("enhance.v4.publish_later"), true) {
                        with_state(|s| s.enhance.publish_confirm = false);
                    }
                    if c::primary_action(ui, enh("enhance.v4.publish_switch"), true) {
                        send_feature(
                            "enhance",
                            "activate",
                            None,
                            revision,
                            json!({"digest": digest}),
                        );
                        with_state(|s| {
                            s.enhance.publish_confirm = false;
                            s.enhance.view = EnhanceView::List;
                        });
                    }
                });
            });
        }
        // Footer: note + Back + Confirm (NSH PublishConfirm flow).
        let can_confirm = belongs && status == "ready" && current && !entries.is_empty();
        ui.row().gap(8.0).items_center().children(|ui| {
            c::muted_caption(ui, pal, enh("enhance.v4.preview_footer_note"));
            ui.spacer();
            if c::ghost_action(ui, enh("enhance.v4.back_edit"), true) {
                with_state(|s| s.enhance.view = EnhanceView::List);
            }
            if c::primary_action(ui, enh("enhance.v4.confirm_result"), can_confirm) {
                with_state(|s| s.enhance.publish_confirm = true);
            }
        });
        if with_state(|s| s.enhance.publish_confirm) && !applied_belongs {
            let digest = get_str(&preview, "tree_digest");
            c::card(ui, pal, |ui| {
                c::section_label(ui, pal, enh("enhance.v4.publish_modal_title"));
                ui.text(fmt(
                    feature_locales::ENHANCE,
                    "enhance.v4.publish_modal_desc",
                    &[("name", &source_name_of(app, &selected))],
                ))
                .text_size(tokens::TEXT_SMALL)
                .text_color(pal.muted);
                ui.row().gap(8.0).justify_end().children(|ui| {
                    if c::ghost_action(ui, enh("enhance.v4.publish_later"), true) {
                        with_state(|s| s.enhance.publish_confirm = false);
                    }
                    if c::primary_action(ui, enh("enhance.v4.publish_switch"), true) {
                        send_feature("enhance", "confirm", None, revision, json!({}));
                        if !digest.is_empty() {
                            send_feature(
                                "enhance",
                                "activate",
                                None,
                                revision,
                                json!({"digest": digest}),
                            );
                        }
                        with_state(|s| {
                            s.enhance.publish_confirm = false;
                            s.enhance.view = EnhanceView::List;
                        });
                    }
                });
            });
        }
    }
}

// ============================ NETWORK =======================================

#[derive(Clone)]
struct NetworkState {
    seeded: bool,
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
    policy_focus: Option<usize>,
    migrate_text: String,
    seed_key: String,
    seed_values: std::sync::Arc<Value>,
    focus_path: String,
    /// Advanced DNS/TUN dialog page: 0 DNS, 1 TUN.
    page: usize,
    /// Outbound-interface picker menu open + its search text.
    iface_open: bool,
    iface_query: String,
}

impl Default for NetworkState {
    fn default() -> Self {
        Self {
            seeded: false,
            seed_values: std::sync::Arc::default(),
            focus_path: String::new(),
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
            policy_focus: None,
            migrate_text: String::new(),
            seed_key: String::new(),
            page: 1,
            iface_open: false,
            iface_query: String::new(),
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
#[allow(dead_code)]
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
    let nameserver = {
        let parsed = parse_lines(&st.nameserver);
        if parsed.is_empty() {
            json!(["system"])
        } else {
            json!(parsed)
        }
    };
    json!({
        "dns":{
            "nameserver":nameserver,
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
    // NSH dns_section: a lone "system" renders as an empty box; clearing
    // the box submits ["system"] again (see network_settings).
    st.nameserver = lines(&dns, "nameserver");
    if st.nameserver.trim() == "system" {
        st.nameserver.clear();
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
    st.mtu = match &tun["mtu"] {
        Value::String(value) => value.clone(),
        Value::Null => String::new(),
        value => value.to_string(),
    };
    st.interface_text = get_str(&tun, "interface");
    st.ipv6_route = get_bool(&tun, "ipv6_route");
    st.device = get_str(&tun, "device");
    st.hijack = lines(&tun, "dns_hijack");
    st.exclude = lines(&tun, "route_exclude_address");
    st.seed_values = std::sync::Arc::new(network_settings(st));
    st.seeded = true;
}

fn net_field_label(path: &str) -> &'static str {
    let base = path.split('[').next().unwrap_or(path);
    match base {
        "dns.nameserver" => net("field_dns_nameserver"),
        "dns.fallback" => net("field_dns_fallback"),
        "dns.policy" => net("field_dns_policy"),
        "dns.enhanced_mode" => net("field_dns_enhanced_mode"),
        "dns.fake_ip_range" => net("field_dns_fake_ip_range"),
        "dns.fake_ip_filter" => net("field_dns_fake_ip_filter"),
        "dns.default_nameserver" => net("field_dns_default_nameserver"),
        "dns.proxy_server_nameserver" => net("field_dns_proxy_nameserver"),
        "dns.direct_nameserver" => net("field_dns_direct_nameserver"),
        "dns.respect_rules" => net("field_dns_respect_rules"),
        "dns.fallback_filter" => net("field_dns_fallback_filter"),
        "dns.ipv6" | "ipv6" => net("field_dns_ipv6"),
        "tun.stack" => net("field_tun_stack"),
        "tun.auto_route" => net("field_tun_auto_route"),
        "tun.auto_detect_interface" => net("field_tun_auto_detect"),
        "tun.strict_route" => net("field_tun_strict_route"),
        "tun.dns_hijack" => net("field_tun_dns_hijack"),
        "tun.route_exclude_address" => net("field_tun_route_exclude"),
        "tun.mtu" => net("field_tun_mtu"),
        "tun.interface" => net("field_tun_interface"),
        "tun.ipv6_route" => net("field_tun_ipv6_route"),
        "tun.device" => net("field_tun_device"),
        _ => net("field_other"),
    }
}

fn net_diagnostic_hint(code: &str) -> &'static str {
    match code {
        "settings.invalid_type" | "settings.unknown_field" => net("diag_settings"),
        "dns.nameserver_empty" => net("diag_dns_required"),
        "dns.too_many" => net("diag_dns_too_many"),
        "dns.server_empty"
        | "dns.server_scheme"
        | "dns.server_port"
        | "dns.server_userinfo"
        | "dns.server_syntax"
        | "dns.duplicate_server"
        | "dns.default_server_not_ip" => net("diag_dns_server"),
        "dns.bootstrap_cycle" => net("diag_dns_bootstrap"),
        "dns.policy_pattern" => net("diag_dns_policy_pattern"),
        "dns.policy_empty" => net("diag_dns_policy_empty"),
        "dns.policy_duplicate" => net("diag_dns_policy_duplicate"),
        "dns.enhanced_mode" => net("diag_dns_mode"),
        "dns.fake_ip_range_invalid" => net("diag_dns_fake_ip_range"),
        "dns.fake_ip_conflict_route" | "dns.fake_ip_conflict_resolver" => {
            net("diag_dns_fake_ip_conflict")
        }
        "dns.fake_ip_filter_invalid" | "dns.duplicate_pattern" => net("diag_dns_fake_ip_filter"),
        "dns.fallback_filter_ipcidr"
        | "dns.fallback_filter_domain"
        | "dns.fallback_filter_geoip_code" => net("diag_dns_fallback_filter"),
        "dns.respect_rules_needs_server" => net("diag_dns_respect_rules"),
        "dns.ipv6_disabled_warning" => net("diag_dns_ipv6_disabled"),
        "dns.inherit_empty" => net("diag_dns_inherit_empty"),
        "tun.stack" => net("diag_tun_stack"),
        "tun.cidr_invalid" => net("diag_tun_cidr_invalid"),
        "tun.cidr_duplicate" => net("diag_tun_cidr_duplicate"),
        "tun.cidr_overlap" => net("diag_tun_cidr_overlap"),
        "tun.excludes_all" => net("diag_tun_excludes_all"),
        "tun.mtu_invalid" => net("diag_tun_mtu"),
        "tun.mtu_ipv6" => net("diag_tun_mtu_ipv6"),
        "tun.dns_hijack" => net("diag_tun_dns_hijack"),
        "tun.interface_conflict" => net("diag_tun_interface_conflict"),
        "tun.interface_auto_requires_detection" => net("diag_tun_interface_auto"),
        "tun.unknown_interface" => net("diag_tun_unknown_interface"),
        "tun.device" => net("diag_tun_device"),
        "tun.ipv6_route_disabled" => net("diag_tun_ipv6_route_disabled"),
        "platform.tun_unavailable" => net("diag_platform_tun"),
        "platform.fake_ip_unavailable" => net("diag_platform_fake_ip"),
        "platform.ipv6_unavailable" => net("diag_platform_ipv6"),
        "validation.failed" => net("diag_validation_failed"),
        "revision.conflict" | "edit.conflict" | "candidate.stale" | "candidate.conflict" => {
            net("diag_edit_conflict")
        }
        "preview.missing" => net("diag_preview_missing"),
        "preview.expired" => net("diag_preview_expired"),
        "preview.stale" | "preview.digest_mismatch" | "preview.digest_missing" => {
            net("diag_preview_stale")
        }
        "compat.authorization_required"
        | "compat.authorization_expired"
        | "compat.authorization_invalid"
        | "compat.authorization_mismatch"
        | "compat.host_only" => net("diag_authorization"),
        "compat.adoption_required" => net("diag_adoption"),
        "host.permission_denied" => net("diag_host_permission"),
        "host.interface_unavailable" => net("diag_interface_unavailable"),
        "host.recovery_required" => net("diag_host_recovery"),
        "host.external_conflict" | "host.external_preserved" => net("diag_external_changed"),
        "host.partial_failure" | "host.interrupted" => net("diag_partial_failure"),
        "draft.unsaved" => net("diag_draft_unsaved"),
        "state.write_failed" => net("diag_state_write_failed"),
        "profile.mismatch" => net("diag_profile_mismatch"),
        "invalid_payload" => net("diag_invalid_payload"),
        "plan.failed" => net("diag_plan_failed"),
        "retry.nothing" => net("diag_retry_nothing"),
        "request_id_conflict" => net("diag_request_conflict"),
        "migration.invalid_yaml" | "migration.invalid_legacy" | "migration.unsupported_shape" => {
            net("diag_migration")
        }
        _ => net("diag_generic"),
    }
}

fn net_policy_index_from_path(path: &str) -> Option<usize> {
    path.strip_prefix("dns.policy[")
        .and_then(|rest| rest.split(']').next())
        .and_then(|n| n.parse::<usize>().ok())
}

fn net_preview_value(v: &Value) -> String {
    let s = match v {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    };
    if s.chars().count() > 140 {
        format!("{}…", s.chars().take(140).collect::<String>())
    } else {
        s
    }
}

mod network {
    use super::*;

    /// Fixed DNS/TUN underline tab: label plus a 2px bar
    /// in accent when selected, edge-tone otherwise.
    fn dialog_tab(ui: &mut Ui<'_>, pal: &Palette, label: &str, selected: bool) -> bool {
        let mut clicked = false;
        ui.container(Style::column().gap(6.0).px(6.0).items_center())
            .children(|ui| {
                ui.text(label.to_owned())
                    .text_size(tokens::TEXT_BODY)
                    .font_weight(if selected {
                        crate::ui_cpui::theme::weight_semibold()
                    } else {
                        crate::ui_cpui::theme::weight_medium()
                    })
                    .text_color(if selected { pal.accent } else { pal.muted });
                ui.container(
                    Style::row()
                        .w(Sizing::FILL)
                        .h(2.0)
                        .rounded(1.0)
                        .bg(if selected { pal.accent } else { pal.edge }),
                )
                .children(|_| {});
                clicked = c::overlay_click(ui, label, true);
            });
        clicked
    }

    /// Compact label + toggle pair for the TUN checks row.
    fn compact_toggle(ui: &mut Ui<'_>, pal: &Palette, label: &str, on: &mut bool) {
        ui.row().gap(8.0).items_center().children(|ui| {
            ui.text(label.to_owned())
                .text_size(tokens::TEXT_BODY)
                .text_color(pal.ink);
            c::toggle(ui, pal, label, on, true);
        });
    }

    fn interface_picker(ui: &mut Ui<'_>, pal: &Palette, st: &mut NetworkState, ifaces: &[String]) {
        let auto_label = net("interface_auto").to_owned();
        let current = st.interface_text.trim().to_owned();
        let is_auto_current = current.is_empty() || current == "auto";
        let display = if is_auto_current {
            auto_label.clone()
        } else {
            current.clone()
        };
        let mut anchor = None;
        ui.container(
            Style::row()
                .w(Sizing::FILL)
                .gap(12.0)
                .items_center()
                .justify_between(),
        )
        .children(|ui| {
            ui.text(net("interface_label").to_owned())
                .text_size(tokens::TEXT_BODY)
                .text_color(pal.ink);

            ui.container(
                Style::row()
                    .fill()
                    .max_w(240.0)
                    .h(34.0)
                    .px(11.0)
                    .gap(8.0)
                    .items_center()
                    .justify_between()
                    .rounded(tokens::CONTROL_RADIUS)
                    .bg(pal.control)
                    .border(1.0, pal.edge),
            )
            .children(|ui| {
                ui.container(Style::row().fill()).children(|ui| {
                    ui.text(display.clone())
                        .text_size(tokens::TEXT_BODY)
                        .text_color(pal.ink)
                        .truncate();
                });
                c::chevron_down(ui, pal);
                anchor = Some(c::overlay_response(
                    ui,
                    net("interface_label"),
                    true,
                    Some(display.clone()),
                ));
            });
        });
        let Some(anchor) = anchor else {
            return;
        };
        if anchor.clicked() {
            st.iface_query.clear();
        }
        let mut picked = None;
        st.iface_open = ui
            .popover(&anchor)
            .align(cpui::Align::End)
            .w(274.)
            .children(|ui| {
                let submit = ui
                    .text_input(&mut st.iface_query)
                    .w(Sizing::FILL)
                    .placeholder(net("interface_search"))
                    .submitted();
                let options = crate::ui_shared::network::interface_options(
                    ifaces,
                    &st.iface_query,
                    &current,
                    &auto_label,
                );
                if submit {
                    picked = options.first().cloned();
                }
                ui.scroll().w(Sizing::FILL).max_h(163.0).children(|ui| {
                    ui.column().w(Sizing::FILL).gap(2.0).children(|ui| {
                        for name in &options {
                            let is_auto = name == "auto";
                            let is_current = *name == current || (is_auto && is_auto_current);
                            let is_custom = !is_auto
                                && !ifaces.iter().any(|known| known == name)
                                && *name != current;
                            let label = if is_auto {
                                auto_label.clone()
                            } else if is_custom {
                                format!("{}: {name}", net("interface_custom"))
                            } else {
                                name.clone()
                            };
                            let mut row_clicked = false;
                            let row = ui.container(
                                Style::row()
                                    .w(Sizing::FILL)
                                    .min_h(31.0)
                                    .px(9.0)
                                    .py(6.0)
                                    .gap(6.0)
                                    .items_center()
                                    .justify_between()
                                    .rounded(6.0)
                                    .bg(if is_current {
                                        pal.selected_fill
                                    } else {
                                        pal.surface
                                    }),
                            );
                            let row = if is_current {
                                row
                            } else {
                                c::hover_fill_look(row, pal)
                            };
                            row.children(|ui| {
                                ui.container(Style::column().fill()).children(|ui| {
                                    ui.text(label.clone())
                                        .text_size(tokens::TEXT_SMALL)
                                        .font_weight(if is_current {
                                            crate::ui_cpui::theme::weight_semibold()
                                        } else {
                                            crate::ui_cpui::theme::weight_medium()
                                        })
                                        .text_color(if is_current { pal.accent } else { pal.ink });
                                });
                                if is_current {
                                    ui.text("✓".to_owned())
                                        .text_size(tokens::TEXT_SMALL)
                                        .text_color(pal.accent);
                                }
                                row_clicked =
                                    c::overlay_response(ui, &label, true, Some(name.clone()))
                                        .clicked();
                            });
                            if row_clicked {
                                picked = Some(name.clone());
                            }
                        }
                    });
                });
                c::muted_caption(ui, pal, net("interfaces_hint"));
                if picked.is_some() {
                    ui.close_popover();
                }
            })
            .is_some();
        if let Some(name) = picked {
            st.auto_detect = name == "auto";
            st.interface_text = name;
            st.iface_open = false;
            st.iface_query.clear();
        }
    }

    pub(super) fn render(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette) {
        let strings = clashlite::i18n::t();
        #[cfg(test)]
        let snap = with_state(|s| s.network_fixture.clone())
            .unwrap_or_else(clashlite::features::network::snapshot);
        #[cfg(not(test))]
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
        if !initialized {
            let mut close_clicked = false;
            c::overlay_panel_sized(
                ui,
                pal,
                tokens::NETWORK_DIALOG_WIDTH,
                tokens::NETWORK_DIALOG_HEIGHT,
                |ui| {
                    ui.row()
                        .w(Sizing::FILL)
                        .items_center()
                        .justify_between()
                        .children(|ui| {
                            c::card_title(ui, pal, strings.studio.network);
                            ui.spacer();
                            if c::close_button(ui, pal, strings.common.close) {
                                close_clicked = true;
                            }
                        });
                },
                |ui| {
                    c::card(ui, pal, |ui| {
                        ui.text(net("init_missing").to_owned())
                            .text_size(tokens::TEXT_SMALL)
                            .font_weight(crate::ui_cpui::theme::weight_semibold())
                            .text_color(pal.ink);
                        ui.text(net("refresh_missing").to_owned())
                            .text_size(tokens::TEXT_SMALL)
                            .text_color(pal.warn);
                    });
                },
                |_| {},
            );
            with_state(|s| s.network = st);
            if close_clicked {
                app.drafts.close_dialog();
            }
            return;
        }
        // Reseed only when the backend identity (profile/source/revision)
        // changes, so typing in a local draft is never clobbered.
        let source_str = snap
            .get("source")
            .and_then(Value::as_str)
            .unwrap_or("recommended")
            .to_owned();
        let seed_key = format!(
            "{}|{source_str}|{revision}",
            profile_id.clone().unwrap_or_default()
        );
        if !st.seeded || st.seed_key != seed_key {
            let draft = snap.get("draft").cloned().unwrap_or(Value::Null);
            seed_network(&mut st, &draft);
            st.seed_key = seed_key;
        }
        st.source_idx = match source_str.as_str() {
            "inherit" => 1,
            "custom" => 2,
            _ => 0,
        };
        let focus_path = get_str(&snap["view"], "focus_path");
        if st.focus_path != focus_path {
            if focus_path.starts_with("dns") || focus_path == "ipv6" {
                st.page = 0;
            } else if focus_path.starts_with("tun") {
                st.page = 1;
            }
            st.focus_path = focus_path;
            st.iface_open = false;
        }
        let can = snap.get("can").cloned().unwrap_or(Value::Null);
        let dirty = get_bool(&snap, "is_dirty");
        let technical = snap
            .get("view")
            .and_then(|v| v.get("diagnostics_details"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        // Footer state is captured before the panel call: the content
        // closure owns the draft, the footer re-reads it from state.
        let footer_view = snap.get("view").cloned().unwrap_or(Value::Null);
        let footer_provenance_open = get_bool(&footer_view, "provenance_open");
        let footer_migrate_open = get_bool(&footer_view, "migrate_open");
        let footer_preview_digest = snap
            .get("preview")
            .map(|p| get_str(p, "digest"))
            .unwrap_or_default();
        let page_cell = std::cell::Cell::new(st.page.min(1));
        let mut close_clicked = false;
        c::overlay_panel_sized(
            ui,
            pal,
            tokens::NETWORK_DIALOG_WIDTH,
            tokens::NETWORK_DIALOG_HEIGHT,
            |ui| {
                ui.column().gap(8.0).children(|ui| {
                    ui.row()
                        .w(Sizing::FILL)
                        .items_center()
                        .justify_between()
                        .children(|ui| {
                            c::card_title(ui, pal, strings.studio.network);
                            ui.spacer();
                            if c::close_button(ui, pal, strings.common.close) {
                                close_clicked = true;
                            }
                        });
                    ui.row().gap(20.0).children(|ui| {
                        if dialog_tab(ui, pal, net("tab_dns"), page_cell.get() == 0) {
                            page_cell.set(0);
                        }
                        if dialog_tab(ui, pal, net("tab_tun"), page_cell.get() == 1) {
                            page_cell.set(1);
                        }
                    });
                    c::divider(ui, pal);
                });
            },
            |ui| {
                if st.page != page_cell.get() {
                    st.page = page_cell.get();
                    st.iface_open = false;
                    st.iface_query.clear();
                }
                // ---- Diagnostics card (second, NSH diagnostics_card) ----
                {
                    let view = snap.get("view").cloned().unwrap_or(Value::Null);
                    let focus_path = get_str(&view, "focus_path");
                    let diags = get_arr(&snap, "diagnostics").to_vec();
                    if !diags.is_empty() || !focus_path.is_empty() {
                        c::card(ui, pal, |ui| {
                            c::section_header(ui, pal, net("diagnostics_title"), None, |ui| {
                                if !focus_path.is_empty()
                                    && c::compact(ui, net("clear_focus"), true)
                                {
                                    send_feature(
                                        "network",
                                        "view",
                                        profile_id.clone(),
                                        revision,
                                        json!({"focus_path": ""}),
                                    );
                                }
                            });
                            if !focus_path.is_empty() {
                                let shown = if technical {
                                    format!("{} · {focus_path}", net_field_label(&focus_path))
                                } else {
                                    net_field_label(&focus_path).to_owned()
                                };
                                ui.text(format!("{}: {shown}", net("focus_is")))
                                    .text_size(tokens::TEXT_CAPTION)
                                    .text_color(pal.warn);
                            }
                            if c::compact(
                                ui,
                                if technical {
                                    net("diagnostics_details_close")
                                } else {
                                    net("diagnostics_details_open")
                                },
                                true,
                            ) {
                                send_feature(
                                    "network",
                                    "view",
                                    profile_id.clone(),
                                    revision,
                                    json!({"diagnostics_details": !technical}),
                                );
                            }
                            for d in &diags {
                                let severity = get_str(d, "severity");
                                let color = if severity == "blocking" || severity == "error" {
                                    pal.danger
                                } else {
                                    pal.warn
                                };
                                let path = get_str(d, "path");
                                let code = get_str(d, "code");
                                let hint_text = net_diagnostic_hint(&code);
                                let title = if path.is_empty() {
                                    hint_text.to_owned()
                                } else {
                                    format!("{hint_text} · {}", net_field_label(&path))
                                };
                                c::card_tinted(ui, pal, pal.surface_alt, color, |ui| {
                                    ui.row().gap(12.0).items_center().children(|ui| {
                                        ui.column().gap(4.0).children(|ui| {
                                            ui.text(title.clone())
                                                .text_size(tokens::TEXT_SMALL)
                                                .font_weight(crate::ui_cpui::theme::weight_medium())
                                                .text_color(color);
                                            if technical {
                                                c::muted_caption(
                                                    ui,
                                                    pal,
                                                    &format!(
                                                        "{code} · {path} · {}",
                                                        get_str(d, "message")
                                                    ),
                                                );
                                            }
                                        });
                                        ui.spacer();
                                        if !path.is_empty() && c::compact(ui, net("locate"), true) {
                                            send_feature(
                                                "network",
                                                "view",
                                                profile_id.clone(),
                                                revision,
                                                json!({"focus_path": path}),
                                            );
                                        }
                                    });
                                });
                            }
                        });
                    }
                }
                // ---- Diff card (NSH diff_section) ----
                {
                    let blocks: Vec<(&str, Value)> = [
                        (
                            "diff_saved_title",
                            snap.get("diff_saved").cloned().unwrap_or(Value::Null),
                        ),
                        (
                            "diff_preview_title",
                            snap.get("diff_preview").cloned().unwrap_or(Value::Null),
                        ),
                        (
                            "diff_applied_title",
                            snap.get("diff_applied").cloned().unwrap_or(Value::Null),
                        ),
                    ]
                    .into_iter()
                    .filter(|(_, v)| v.as_array().is_some_and(|a| !a.is_empty()))
                    .collect();
                    if !blocks.is_empty() {
                        c::card(ui, pal, |ui| {
                            c::section_header(ui, pal, net("diff_title"), None, |_| {});
                            for (label_key, entries) in &blocks {
                                ui.text(net(label_key).to_owned())
                                    .text_size(tokens::TEXT_SMALL)
                                    .font_weight(crate::ui_cpui::theme::weight_medium())
                                    .text_color(pal.muted);
                                for e in entries.as_array().cloned().unwrap_or_default().iter() {
                                    c::card_tinted(ui, pal, pal.surface_alt, pal.edge, |ui| {
                                        ui.text(get_str(e, "path"))
                                            .text_size(tokens::TEXT_SMALL)
                                            .font_weight(crate::ui_cpui::theme::weight_medium())
                                            .text_color(pal.ink);
                                        let before =
                                            e.get("before").cloned().unwrap_or(Value::Null);
                                        let after = e.get("after").cloned().unwrap_or(Value::Null);
                                        c::muted_caption(
                                            ui,
                                            pal,
                                            &format!(
                                                "{}: {}",
                                                net("before"),
                                                net_preview_value(&before)
                                            ),
                                        );
                                        ui.text(format!(
                                            "{}: {}",
                                            net("after"),
                                            net_preview_value(&after)
                                        ))
                                        .text_size(tokens::TEXT_CAPTION)
                                        .text_color(pal.accent);
                                    });
                                }
                            }
                        });
                    }
                }
                if st.page == 0 {
                    // ---- DNS card ----
                    c::card(ui, pal, |ui| {
                        c::section_header(ui, pal, net("dns_title"), Some(net("dns_hint")), |_| {});
                        let modes = [
                            net("mode_inherit"),
                            net("mode_redir_host"),
                            net("mode_fake_ip"),
                        ];
                        let unsupported = !clashlite::dns::FAKE_IP_SUPPORTED;
                        let before_mode = st.enhanced_idx;
                        c::b4_row(
                            ui,
                            pal,
                            net("dns_enhanced"),
                            if unsupported {
                                Some(net("fake_ip_unsupported"))
                            } else {
                                None
                            },
                            |ui| {
                                c::segmented_bar(
                                    ui,
                                    pal,
                                    net("dns_enhanced"),
                                    &mut st.enhanced_idx,
                                    &modes,
                                );
                            },
                        );
                        if unsupported && st.enhanced_idx == 2 {
                            st.enhanced_idx = before_mode.min(1);
                        }
                        c::divider(ui, pal);
                        c::switch_tile(
                            ui,
                            pal,
                            net("dns_respect_rules"),
                            "",
                            &mut st.respect_rules,
                            true,
                        );
                        c::divider(ui, pal);
                        c::switch_tile(ui, pal, net("dns_ipv6"), "", &mut st.ipv6, true);
                        c::divider(ui, pal);
                        c::b4_row(ui, pal, net("dns_fake_ip_range"), None, |ui| {
                            ui.container(Style::column().w(220.0)).children(|ui| {
                                c::field(ui, pal, &mut st.fake_range, "198.18.0.1/16", false);
                            });
                        });
                        for (label_key, value, _rows) in [
                            ("dns_nameserver", &mut st.nameserver, 2),
                            ("dns_fallback", &mut st.fallback, 2),
                            ("dns_default", &mut st.default_ns, 2),
                            ("dns_proxy", &mut st.proxy_ns, 2),
                            ("dns_direct", &mut st.direct_ns, 2),
                            ("dns_fake_ip_filter", &mut st.fake_filter, 2),
                        ] {
                            c::divider(ui, pal);
                            field_label(ui, pal, net(label_key));
                            hint(ui, pal, net("list_hint"));
                            c::multiline_field(ui, pal, value, net("list_hint"), 2, false);
                        }
                    });
                    // ---- Fallback filter card ----
                    c::card(ui, pal, |ui| {
                        c::section_header(ui, pal, net("dns_fallback_filter"), None, |_| {});
                        c::switch_tile(ui, pal, net("fb_geoip"), "", &mut st.fb_geoip, true);
                        c::divider(ui, pal);
                        c::b4_row(ui, pal, net("fb_code"), None, |ui| {
                            ui.container(Style::column().w(140.0)).children(|ui| {
                                c::field(ui, pal, &mut st.fb_code, "CN", false);
                            });
                        });
                        c::divider(ui, pal);
                        field_label(ui, pal, net("fb_ipcidr"));
                        hint(ui, pal, net("list_hint"));
                        c::multiline_field(ui, pal, &mut st.fb_ipcidr, net("list_hint"), 2, false);
                        c::divider(ui, pal);
                        field_label(ui, pal, net("fb_domain"));
                        hint(ui, pal, net("list_hint"));
                        c::multiline_field(ui, pal, &mut st.fb_domain, net("list_hint"), 2, false);
                    });
                    // ---- Policy card ----
                    c::card(ui, pal, |ui| {
                        c::section_header(
                            ui,
                            pal,
                            net("policy_title"),
                            Some(net("policy_hint")),
                            |ui| {
                                if c::action(ui, net("policy_add"), true) {
                                    st.policy.push((String::new(), String::new()));
                                    st.policy_focus = Some(st.policy.len() - 1);
                                }
                            },
                        );
                        let backend_focus = snap
                            .get("view")
                            .and_then(|v| v.get("focus_path"))
                            .and_then(Value::as_str)
                            .and_then(net_policy_index_from_path);
                        let q = st.policy_search.trim().to_lowercase();
                        let ids: Vec<usize> = st
                            .policy
                            .iter()
                            .enumerate()
                            .filter(|(i, (pattern, servers))| {
                                st.policy_focus == Some(*i)
                                    || backend_focus == Some(*i)
                                    || q.is_empty()
                                    || pattern.to_lowercase().contains(&q)
                                    || servers.to_lowercase().contains(&q)
                            })
                            .map(|(i, _)| i)
                            .collect();
                        if !st.policy.is_empty() || !st.policy_search.is_empty() {
                            ui.row().gap(8.0).items_center().children(|ui| {
                                ui.container(Style::column().fill()).children(|ui| {
                                    c::search_field(
                                        ui,
                                        pal,
                                        &mut st.policy_search,
                                        net("policy_search_hint"),
                                    );
                                });
                                if !st.policy_search.is_empty()
                                    && c::compact(ui, net("policy_clear_search"), true)
                                {
                                    st.policy_search.clear();
                                }
                                c::muted_caption(
                                    ui,
                                    pal,
                                    &fmt(
                                        feature_locales::NETWORK,
                                        "policy_count",
                                        &[
                                            ("shown", &ids.len().to_string()),
                                            ("total", &st.policy.len().to_string()),
                                        ],
                                    ),
                                );
                            });
                        }
                        if st.policy.is_empty() {
                            ui.text(net("policy_empty").to_owned())
                                .text_size(tokens::TEXT_SMALL)
                                .text_color(pal.muted);
                        } else if ids.is_empty() {
                            ui.text(net("policy_no_matches").to_owned())
                                .text_size(tokens::TEXT_SMALL)
                                .text_color(pal.muted);
                        }
                        let mut remove_idx: Option<usize> = None;
                        let mut move_idx: Option<(usize, i32)> = None;
                        for &i in &ids {
                            let focused = st.policy_focus == Some(i) || backend_focus == Some(i);
                            let total = st.policy.len();
                            let (pattern, servers) = &mut st.policy[i];
                            c::card_tinted(
                                ui,
                                pal,
                                pal.surface_alt,
                                if focused { pal.accent } else { pal.edge },
                                |ui| {
                                    ui.row().gap(8.0).items_center().children(|ui| {
                                        ui.text(format!("#{i} · {pattern}", i = i + 1))
                                            .text_size(tokens::TEXT_SMALL)
                                            .font_weight(crate::ui_cpui::theme::weight_semibold())
                                            .text_color(if focused { pal.accent } else { pal.ink });
                                        ui.spacer();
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
                                    field_label(ui, pal, net("policy_pattern"));
                                    c::field(
                                        ui,
                                        pal,
                                        pattern,
                                        net("policy_pattern_placeholder"),
                                        false,
                                    );
                                    field_label(ui, pal, net("policy_servers"));
                                    hint(ui, pal, net("list_hint"));
                                    c::multiline_field(
                                        ui,
                                        pal,
                                        servers,
                                        net("list_hint"),
                                        2,
                                        false,
                                    );
                                },
                            );
                        }
                        if let Some(i) = remove_idx
                            && i < st.policy.len()
                        {
                            st.policy.remove(i);
                            st.policy_focus = None;
                        }
                        if let Some((i, d)) = move_idx {
                            let j = (i as i32 + d)
                                .clamp(0, st.policy.len().saturating_sub(1) as i32)
                                as usize;
                            if i != j && i < st.policy.len() && j < st.policy.len() {
                                st.policy.swap(i, j);
                                st.policy_focus = Some(j);
                            }
                        }
                    });
                }
                if st.page == 1 {
                    // ---- TUN card (compact: stack, device+MTU pair, one interface
                    // picker, compact route checks, hijack + excluded routes) ----
                    ui.column().w(Sizing::FILL).gap(10.).children(|ui| {
                        let stacks = [net("stack_system"), net("stack_gvisor"), net("stack_mixed")];
                        c::b4_row(ui, pal, net("tun_stack"), None, |ui| {
                            c::segmented_bar(ui, pal, net("tun_stack"), &mut st.stack_idx, &stacks);
                        });
                        c::divider(ui, pal);
                        // Device name + MTU share one row.
                        ui.row()
                            .w(Sizing::FILL)
                            .gap(16.0)
                            .items_center()
                            .children(|ui| {
                                ui.container(Style::column().fill().gap(4.0))
                                    .children(|ui| {
                                        ui.text(net("tun_device").to_owned())
                                            .text_size(tokens::TEXT_BODY)
                                            .text_color(pal.ink);
                                        c::field(
                                            ui,
                                            pal,
                                            &mut st.device,
                                            net("tun_scalar_hint"),
                                            false,
                                        );
                                    });
                                ui.container(Style::column().fill().gap(4.0))
                                    .children(|ui| {
                                        ui.text(net("tun_mtu").to_owned())
                                            .text_size(tokens::TEXT_BODY)
                                            .text_color(pal.ink);
                                        c::field(ui, pal, &mut st.mtu, "1500", false);
                                    });
                            });
                        c::divider(ui, pal);
                        let ifaces: Vec<String> = snap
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
                        interface_picker(ui, pal, &mut st, &ifaces);
                        c::divider(ui, pal);
                        // Route checks stay compact on one wrapping row; automatic
                        // detection is expressed by the picker above (`auto`).
                        ui.row()
                            .gap(12.0)
                            .flex_wrap()
                            .items_center()
                            .children(|ui| {
                                compact_toggle(ui, pal, net("tun_auto_route"), &mut st.auto_route);
                                compact_toggle(
                                    ui,
                                    pal,
                                    net("tun_strict_route"),
                                    &mut st.strict_route,
                                );
                                compact_toggle(ui, pal, net("tun_ipv6_route"), &mut st.ipv6_route);
                            });
                        c::divider(ui, pal);
                        ui.row()
                            .w(Sizing::FILL)
                            .justify_between()
                            .items_center()
                            .children(|ui| {
                                field_label(ui, pal, net("tun_dns_hijack"));
                                hint(ui, pal, net("list_hint"));
                            });
                        c::multiline_field(ui, pal, &mut st.hijack, net("list_hint"), 2, false);
                        c::divider(ui, pal);
                        ui.row()
                            .w(Sizing::FILL)
                            .justify_between()
                            .items_center()
                            .children(|ui| {
                                field_label(ui, pal, net("tun_route_exclude"));
                                hint(ui, pal, net("list_hint"));
                            });
                        c::multiline_field(ui, pal, &mut st.exclude, net("list_hint"), 2, false);
                        hint(ui, pal, net("tun_hint"));
                    });
                }
                // ---- Overview card (NSH overview_card) ----
                {
                    let applied = app.status.dns.custom
                        && app.status.dns.advanced.as_ref().is_some_and(|s| {
                            clashlite::features::network::model_digest(s)
                                == snap
                                    .get("preview")
                                    .and_then(|p| p.get("settings_digest"))
                                    .and_then(Value::as_str)
                                    .unwrap_or("")
                        });
                    let (badge_label, badge_color) = if !get_bool(&snap, "valid") {
                        (net("status_invalid"), pal.danger)
                    } else if applied && !dirty {
                        (net("status_applied"), pal.mint)
                    } else if get_bool(&snap, "preview_valid") {
                        (net("preview_ready"), pal.accent)
                    } else if dirty {
                        (net("status_dirty"), pal.warn)
                    } else if get_bool(&snap, "has_saved") {
                        (net("status_saved"), pal.accent)
                    } else {
                        (net("status_not_applied"), pal.muted)
                    };
                    let source_desc = match source_str.as_str() {
                        "inherit" => net("source_desc_inherit"),
                        "custom" => net("source_desc_custom"),
                        _ => net("source_desc_recommended"),
                    };
                    let current_profile = active_card(app).map(|(id, _)| id);
                    c::card(ui, pal, |ui| {
                        c::section_header(ui, pal, net("title"), Some(net("subtitle")), |ui| {
                            c::status_badge(ui, pal, badge_label, badge_color, true);
                        });
                        c::divider(ui, pal);
                        let source_labels = [
                            net("source_recommended"),
                            net("source_inherit"),
                            net("source_custom"),
                        ];
                        let before_source = st.source_idx;
                        c::b4_row(ui, pal, net("source_label"), Some(source_desc), |ui| {
                            if c::segmented_bar(
                                ui,
                                pal,
                                net("source_label"),
                                &mut st.source_idx,
                                &source_labels,
                            ) && st.source_idx != before_source
                            {
                                let source =
                                    ["recommended", "inherit", "custom"][st.source_idx.min(2)];
                                send_feature(
                                    "network",
                                    "source",
                                    profile_id.clone(),
                                    revision,
                                    json!({"source": source}),
                                );
                            }
                        });
                        c::divider(ui, pal);
                        ui.row().gap(8.0).flex_wrap().items_center().children(|ui| {
                            if get_bool(&can, "cancel") && c::action(ui, net("action_cancel"), true)
                            {
                                send_feature(
                                    "network",
                                    "cancel",
                                    profile_id.clone(),
                                    revision,
                                    Value::Null,
                                );
                            }
                            if get_bool(&can, "retry") && c::action(ui, net("action_retry"), true) {
                                send_feature(
                                    "network",
                                    "retry",
                                    profile_id.clone(),
                                    revision,
                                    Value::Null,
                                );
                            }
                            if get_bool(&can, "discard")
                                && c::action(ui, net("action_discard"), true)
                            {
                                send_feature(
                                    "network",
                                    "discard",
                                    profile_id.clone(),
                                    revision,
                                    Value::Null,
                                );
                                st.seeded = false;
                            }
                            ui.spacer();
                            if c::action(
                                ui,
                                strings.studio.load_current,
                                current_profile.is_some() && !dirty,
                            ) {
                                send_feature(
                                    "network",
                                    "load_native",
                                    profile_id.clone(),
                                    revision,
                                    json!({"id": current_profile}),
                                );
                            }
                            if c::action(ui, net("action_reset"), get_bool(&can, "reset")) {
                                send_feature(
                                    "network",
                                    "reset_defaults",
                                    profile_id.clone(),
                                    revision,
                                    Value::Null,
                                );
                                st.seeded = false;
                            }
                        });
                        if app.status.save_failed {
                            ui.text(strings.service.save_failed)
                                .text_size(tokens::TEXT_CAPTION)
                                .text_color(pal.warn);
                        }
                        let host = snap.get("host").cloned().unwrap_or(Value::Null);
                        let degraded = get_str(&host, "degraded");
                        if !degraded.is_empty() {
                            ui.text(format!("{}: {degraded}", net("reason_iface_unavailable")))
                                .text_size(tokens::TEXT_CAPTION)
                                .text_color(pal.danger);
                        }
                        if get_bool(&host, "pending_recovery") {
                            ui.text(net("reason_host_recovery").to_owned())
                                .text_size(tokens::TEXT_CAPTION)
                                .text_color(pal.warn);
                        }
                        if let Some(f) = snap.get("last_failure").filter(|v| v.is_object()) {
                            let code = get_str(f, "code");
                            let detail = if technical {
                                format!(" ({code})")
                            } else {
                                String::new()
                            };
                            ui.text(format!(
                                "{}: {}{detail} · {}",
                                net("last_failure"),
                                net_diagnostic_hint(&code),
                                net("retry_hint")
                            ))
                            .text_size(tokens::TEXT_CAPTION)
                            .text_color(pal.danger);
                        }
                        for n in get_arr(&snap, "notices") {
                            let code = n.as_str().unwrap_or_default();
                            let detail = if technical {
                                format!(" ({code})")
                            } else {
                                String::new()
                            };
                            ui.text(format!("{}{detail}", net_diagnostic_hint(code)))
                                .text_size(tokens::TEXT_CAPTION)
                                .text_color(pal.warn);
                        }
                    });
                }
                // ---- Provenance / YAML import folds (toggles live in the pinned
                // footer; the sections themselves stay in the scrolling body) ----
                let view = snap.get("view").cloned().unwrap_or(Value::Null);
                let provenance_open = get_bool(&view, "provenance_open");
                let migrate_open = get_bool(&view, "migrate_open");
                if provenance_open {
                    let details = get_bool(&view, "provenance_details");
                    c::card(ui, pal, |ui| {
                        c::section_header(
                            ui,
                            pal,
                            net("provenance_title"),
                            Some(net("provenance_hint")),
                            |_| {},
                        );
                        if c::compact(
                            ui,
                            if details {
                                net("provenance_details_close")
                            } else {
                                net("provenance_details_open")
                            },
                            true,
                        ) {
                            send_feature(
                                "network",
                                "view",
                                profile_id.clone(),
                                revision,
                                json!({"provenance_details": !details}),
                            );
                        }
                        if let Some(fields) = snap.get("provenance").and_then(Value::as_object) {
                            for (path, source) in fields {
                                c::divider(ui, pal);
                                let source_code = source.as_str().unwrap_or("");
                                let label = match source_code {
                                    "explicit" => net("provenance_explicit"),
                                    "inherited" => net("provenance_inherited"),
                                    "recommended" => net("provenance_recommended"),
                                    "custom" => net("provenance_custom"),
                                    "unset" => net("provenance_unset"),
                                    _ => net("reason_unknown"),
                                };
                                ui.row()
                                    .gap(12.0)
                                    .items_center()
                                    .justify_between()
                                    .children(|ui| {
                                        ui.column().gap(4.0).children(|ui| {
                                            ui.text(net_field_label(path).to_owned())
                                                .text_size(tokens::TEXT_SMALL)
                                                .text_color(pal.ink);
                                            if details {
                                                c::muted_caption(
                                                    ui,
                                                    pal,
                                                    &format!("{path} · {source_code}"),
                                                );
                                            }
                                        });
                                        ui.text(label.to_owned())
                                            .text_size(tokens::TEXT_CAPTION)
                                            .text_color(if source_code == "explicit" {
                                                pal.accent
                                            } else {
                                                pal.muted
                                            });
                                    });
                            }
                        }
                    });
                }
                if migrate_open {
                    c::card(ui, pal, |ui| {
                        c::section_header(
                            ui,
                            pal,
                            net("migrate_title"),
                            Some(net("migrate_hint")),
                            |_| {},
                        );
                        c::multiline_field(
                            ui,
                            pal,
                            &mut st.migrate_text,
                            net("migrate_placeholder"),
                            4,
                            false,
                        );
                        ui.row().gap(8.0).children(|ui| {
                            if c::action(ui, net("migrate_button"), true) {
                                send_feature(
                                    "network",
                                    "migrate",
                                    profile_id.clone(),
                                    revision,
                                    json!({"yaml": st.migrate_text}),
                                );
                            }
                        });
                    });
                }
                with_state(|s| s.network = st);
            },
            |ui| {
                // Compare the normalized controls, then submit only the fields the
                // user edited. Hidden DNS/TUN fields and inherited values stay intact.
                let mut patch = Vec::new();
                with_state(|s| {
                    crate::ui_shared::network::diff_leaves(
                        &s.network.seed_values,
                        &network_settings(&s.network),
                        &mut Vec::new(),
                        &mut patch,
                    )
                });
                let footer_can_save = !patch.is_empty() || get_bool(&can, "save");
                let footer_can_preview = patch.is_empty() && get_bool(&can, "preview");
                let footer_can_apply = patch.is_empty() && get_bool(&can, "apply");
                let footer_preview_primary =
                    !footer_can_save && footer_can_preview && !footer_can_apply;
                ui.row()
                    .w(Sizing::FILL)
                    .gap(8.0)
                    .flex_wrap()
                    .items_center()
                    .children(|ui| {
                        if c::compact(
                            ui,
                            if footer_provenance_open {
                                net("provenance_close")
                            } else {
                                net("provenance_open")
                            },
                            true,
                        ) {
                            send_feature(
                                "network",
                                "view",
                                profile_id.clone(),
                                revision,
                                json!({"provenance_open": !footer_provenance_open}),
                            );
                        }
                        if c::compact(
                            ui,
                            if footer_migrate_open {
                                net("migrate_close")
                            } else {
                                net("migrate_open")
                            },
                            true,
                        ) {
                            send_feature(
                                "network",
                                "view",
                                profile_id.clone(),
                                revision,
                                json!({"migrate_open": !footer_migrate_open}),
                            );
                        }
                        ui.spacer();
                        if if footer_can_save {
                            c::primary_action(ui, net("action_save"), true)
                        } else {
                            c::action(ui, net("action_save"), false)
                        } {
                            if !patch.is_empty() {
                                send_feature(
                                    "network",
                                    "edit",
                                    profile_id.clone(),
                                    revision,
                                    json!({"patch":patch}),
                                );
                            }
                            send_feature(
                                "network",
                                "save",
                                profile_id.clone(),
                                revision,
                                Value::Null,
                            );
                        }
                        if if footer_preview_primary {
                            c::primary_action(ui, net("action_preview"), footer_can_preview)
                        } else {
                            c::action(ui, net("action_preview"), footer_can_preview)
                        } {
                            send_feature(
                                "network",
                                "preview",
                                profile_id.clone(),
                                revision,
                                Value::Null,
                            );
                        }
                        if if footer_can_apply {
                            c::primary_action(ui, net("action_apply"), true)
                        } else {
                            c::action(ui, net("action_apply"), false)
                        } {
                            send_feature(
                                "network",
                                "apply",
                                profile_id.clone(),
                                revision,
                                json!({"digest": footer_preview_digest}),
                            );
                        }
                    });
            },
        );
        if close_clicked {
            with_state(|s| s.network.iface_open = false);
            app.drafts.close_dialog();
        }
    }
}

// ============================ NODES =========================================

#[derive(Clone, Default)]
struct PreviewInfo {
    id: String,
    digest: String,
    intent: String,
    summary: String,
}

#[derive(Clone, Default)]
struct ReplyInfo {
    ok: bool,
    action: String,
    request_id: String,
    diagnostics: Vec<(String, String, String, String)>,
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
    delay_timeout: String,
    delay_scope_idx: usize,
    delay_group: String,
    bulk_filter_idx: usize,
    bulk_filter_value: String,
    bulk_op_idx: usize,
    bulk_find: String,
    bulk_value: String,
    bulk_replacement: String,
    rules: Vec<(usize, String, String)>,
    region: String,
    visible_limit: usize,
    node_replacement: String,
    inspect_group: String,
    member_query: String,
    reply: Option<ReplyInfo>,
    pending_node: String,
    local_kind_idx: usize,
    local_name: String,
    local_server: String,
    local_port: String,
    local_extra: String,
    local_advanced: bool,
    local_fields: Vec<(String, String)>,
    edit_advanced: bool,
    rules_text: String,
    rules_advanced: bool,
    creating: bool,
    active_seen: String,
    last_action: String,
    group_strategy: String,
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
            group_sources: Vec::new(),
            group_excludes: Vec::new(),
            group_url: String::new(),
            group_interval: String::new(),
            group_tolerance: String::new(),
            group_strategy: String::new(),
            delay_timeout: "2000".into(),
            delay_scope_idx: 0,
            delay_group: String::new(),
            bulk_filter_idx: 0,
            bulk_filter_value: String::new(),
            bulk_op_idx: 0,
            bulk_find: String::new(),
            bulk_value: String::new(),
            bulk_replacement: String::new(),
            rules: Vec::new(),
            region: String::new(),
            visible_limit: 80,
            node_replacement: String::new(),
            inspect_group: String::new(),
            member_query: String::new(),
            reply: None,
            pending_node: String::new(),
            local_kind_idx: 0,
            local_name: String::new(),
            local_server: String::new(),
            local_port: "8388".into(),
            local_extra: "{}".into(),
            local_advanced: false,
            local_fields: Vec::new(),
            edit_advanced: false,
            rules_text: "[]".into(),
            rules_advanced: false,
            creating: false,
            active_seen: String::new(),
            last_action: String::new(),
        }
    }
}

const GROUP_TYPES: [&str; 4] = ["select", "url-test", "fallback", "load-balance"];
const SOURCE_KINDS: [&str; 5] = ["hand", "region", "keyword", "regex", "providers"];
fn split_terms(text: &str) -> Vec<String> {
    text.split([',', '，', '\n'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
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
        st.last_action = "preview".into();
    }

    fn nvstr(v: &Value, key: &str) -> String {
        match v.get(key) {
            Some(Value::String(s)) => s.clone(),
            Some(Value::Null) | None => String::new(),
            Some(other) => other.to_string(),
        }
    }

    fn needs_node_of(p: &Value) -> bool {
        get_str(p, "stage") == "custom"
            && get_u64(p, "node_count") == 0
            && p.get("providers")
                .and_then(Value::as_object)
                .is_none_or(|m| m.is_empty())
    }

    fn send_tracked(
        st: &mut NodesState,
        action: &str,
        active_id: &str,
        revision: u64,
        payload: Value,
    ) {
        let profile = if active_id.is_empty() {
            None
        } else {
            Some(active_id.to_owned())
        };
        let req = send_feature("nodes", action, profile, revision, payload);
        st.pending_req = req;
        st.last_action = action.to_owned();
    }

    fn reset_protocol_drafts(st: &mut NodesState, edit: bool) {
        if edit {
            for (_, v) in &mut st.edit_fields {
                v.clear();
            }
            st.edit_extra = "{}".into();
            st.edit_advanced = false;
        } else {
            for (_, v) in &mut st.local_fields {
                v.clear();
            }
            st.local_extra = "{}".into();
            st.local_advanced = false;
        }
    }

    fn preview_text(intent: &str, summary: &Value) -> String {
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
        match intent {
            "group_save" => {
                let matched = names(summary.get("matched"));
                let total = get_u64(summary, "matched_total");
                let excluded = names(summary.get("excluded"));
                format!(
                    "{}: {} ({})\n{} ({total}): {}\n{}: {}",
                    nod("group.name_label"),
                    nvstr(summary, "group"),
                    nvstr(summary, "kind"),
                    nod("group.members"),
                    if matched.is_empty() {
                        nod("group.empty")
                    } else {
                        &matched
                    },
                    nod("group.excluded"),
                    if excluded.is_empty() {
                        nod("ui.preview_none")
                    } else {
                        &excluded
                    }
                )
            }
            "node_delete" => {
                let groups = names(summary.get("affected_groups"));
                let rules = get_u64(summary, "affected_rules");
                let replacement = get_str(summary, "replacement_name");
                format!(
                    "{}: {}\n{}: {}\n{}: {}\n{}: {}",
                    nod("node.delete"),
                    nvstr(summary, "node_name"),
                    nod("ui.preview_affected_groups"),
                    if groups.is_empty() {
                        nod("ui.preview_none").to_owned()
                    } else {
                        groups
                    },
                    nod("ui.preview_affected_rules"),
                    rules,
                    nod("ui.preview_replacement"),
                    if replacement.is_empty() {
                        nod("ui.preview_none").to_owned()
                    } else {
                        replacement
                    }
                )
            }
            "local_duplicate" => {
                format!("{}: {}", nod("node.duplicate"), nvstr(summary, "name"))
            }
            "group_duplicate" => {
                format!("{}: {}", nod("group.duplicate"), nvstr(summary, "group"))
            }
            _ => serde_json::to_string_pretty(summary).unwrap_or_default(),
        }
    }

    fn poll_reply(st: &mut NodesState, snap: &Value) {
        let current = get_str(snap, "active_profile");
        if !st.active_seen.is_empty() && !current.is_empty() && current != st.active_seen {
            let active = get_arr(snap, "profiles")
                .iter()
                .find(|p| get_str(p, "profile_id") == current)
                .cloned()
                .unwrap_or(Value::Null);
            st.tab = if needs_node_of(&active) { 4 } else { 0 };
            st.creating = false;
            st.preview = None;
            st.reply = None;
            st.checked.clear();
            st.group_open = false;
            st.edit_open = false;
            st.inspect_group.clear();
            st.error.clear();
            st.search.clear();
            st.region.clear();
            st.visible_limit = 80;
            st.local_name.clear();
            st.local_server.clear();
            st.local_port = "8388".into();
            reset_protocol_drafts(st, false);
            st.rules_text = "[]".into();
            st.rules.clear();
            st.rules_advanced = false;
        }
        if !current.is_empty() {
            st.active_seen = current;
        }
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
        let action = st.last_action.clone();
        if action == "load_native" {
            return;
        }
        let info = ReplyInfo {
            ok: reply.ok,
            action: action.clone(),
            request_id: reply.envelope.request_id.clone(),
            diagnostics: reply
                .diagnostics
                .iter()
                .map(|d| {
                    (
                        format!("{:?}", d.severity).to_lowercase(),
                        d.code.clone(),
                        d.path.clone(),
                        d.message.clone(),
                    )
                })
                .collect(),
        };
        let prev_preview = st.preview.clone();
        st.reply = Some(info);
        if action == "preview" {
            if reply.ok {
                let data = &reply.data;
                if let (Some(id), Some(digest)) = (
                    data.get("preview_id").and_then(Value::as_str),
                    data.get("digest").and_then(Value::as_str),
                ) {
                    let intent = get_str(data, "intent");
                    let summary = if intent == "local_add" {
                        st.pending_node.clone()
                    } else {
                        preview_text(
                            &intent,
                            data.get("summary")
                                .cloned()
                                .as_ref()
                                .unwrap_or(&Value::Null),
                        )
                    };
                    st.preview = Some(PreviewInfo {
                        id: id.to_owned(),
                        digest: digest.to_owned(),
                        intent,
                        summary,
                    });
                } else {
                    st.preview = None;
                }
            } else {
                st.preview = None;
            }
        } else if action == "confirm" {
            if reply.ok {
                if let Some(p) = prev_preview {
                    match p.intent.as_str() {
                        "group_save" => {
                            st.group_open = false;
                            st.error.clear();
                        }
                        "local_add" => {
                            st.local_name.clear();
                            st.local_server.clear();
                            st.local_port.clear();
                            st.local_fields = protocol_field_slots(st.local_kind_idx, snap);
                            reset_protocol_drafts(st, false);
                            st.tab = 0;
                            st.error.clear();
                        }
                        "local_edit" => {
                            st.edit_open = false;
                            st.error.clear();
                        }
                        _ => {}
                    }
                }
                st.preview = None;
            } else if reply.diagnostics.iter().any(|d| {
                matches!(
                    d.code.as_str(),
                    "preview_unknown"
                        | "preview_stale"
                        | "preview_expired"
                        | "digest_mismatch"
                        | "revision_conflict"
                )
            }) {
                st.preview = None;
            }
        } else if (action == "cancel_preview" || action == "cancel") && reply.ok {
            st.preview = None;
        } else if action == "group_delete" && reply.ok {
            st.inspect_group.clear();
        }
    }

    fn protocol_field_slots(kind_idx: usize, snap: &Value) -> Vec<(String, String)> {
        kind_specs(snap, kind_idx)
            .iter()
            .filter(|s| {
                let k = get_str(s, "key");
                !matches!(k.as_str(), "name" | "server" | "port")
            })
            .map(|s| (get_str(s, "key"), String::new()))
            .collect()
    }

    fn labeled(
        ui: &mut Ui<'_>,
        pal: &Palette,
        label: &str,
        value: &mut String,
        hint_text: &str,
        secret: bool,
    ) {
        c::muted_caption(ui, pal, label);
        if secret {
            c::masked_field(ui, pal, value, hint_text);
        } else {
            c::field(ui, pal, value, hint_text, false);
        }
    }

    fn replacement_selector(
        ui: &mut Ui<'_>,
        pal: &Palette,
        label: &str,
        selected: &mut String,
        active: &Value,
        exclude: Option<&str>,
    ) {
        let selected_name = get_arr(active, "nodes")
            .iter()
            .find(|n| get_str(n, "node_id") == *selected)
            .map(|n| get_str(n, "name"))
            .unwrap_or_default();
        c::muted_caption(
            ui,
            pal,
            &format!(
                "{label}: {}",
                if selected_name.is_empty() {
                    nod("ui.preview_none")
                } else {
                    &selected_name
                }
            ),
        );
        ui.row().gap(4.0).flex_wrap().items_center().children(|ui| {
            for n in get_arr(active, "nodes") {
                let id = get_str(n, "node_id");
                let valid = !id.is_empty()
                    && get_bool(n, "present")
                    && !get_bool(n, "deleted")
                    && !get_bool(n, "disabled")
                    && n.get("active").and_then(Value::as_bool).unwrap_or(true);
                if !valid || exclude == Some(id.as_str()) {
                    continue;
                }
                if c::compact(
                    ui,
                    &format!(
                        "{}{}",
                        if *selected == id { "✓ " } else { "" },
                        get_str(n, "name")
                    ),
                    true,
                ) {
                    if *selected == id {
                        selected.clear();
                    } else {
                        *selected = id.clone();
                    }
                }
            }
        });
    }

    fn kind_selector_row(
        ui: &mut Ui<'_>,
        _pal: &Palette,
        snap: &Value,
        current_idx: usize,
    ) -> Option<usize> {
        let mut picked = None;
        ui.row().gap(4.0).flex_wrap().items_center().children(|ui| {
            for (i, label) in kind_names(snap) {
                if i == current_idx {
                    if c::primary_action(ui, &label, true) {
                        picked = Some(i);
                    }
                } else if c::compact(ui, &label, true) {
                    picked = Some(i);
                }
            }
        });
        picked
    }

    fn protocol_fields(
        ui: &mut Ui<'_>,
        pal: &Palette,
        snap: &Value,
        kind_idx: usize,
        fields: &mut [(String, String)],
    ) {
        let specs = kind_specs(snap, kind_idx);
        let filtered: Vec<Value> = specs
            .iter()
            .filter(|s| {
                let k = get_str(s, "key");
                !matches!(k.as_str(), "name" | "server" | "port")
            })
            .cloned()
            .collect();
        let mut any_secret = false;
        for (spec, (_, value)) in filtered.iter().zip(fields.iter_mut()) {
            let label_key = get_str(spec, "label_key");
            let label = if label_key.is_empty() {
                get_str(spec, "key")
            } else {
                nod(&label_key).to_owned()
            };
            let input = get_str(spec, "input");
            let secret = get_bool(spec, "secret");
            if secret {
                any_secret = true;
            }
            match input.as_str() {
                "select" => {
                    c::row_label(ui, pal, &label);
                    ui.row().gap(4.0).flex_wrap().items_center().children(|ui| {
                        for option in get_arr(spec, "options") {
                            let opt = option.as_str().unwrap_or_default().to_owned();
                            if *value == opt {
                                if c::primary_action(ui, &opt, true) {
                                    *value = opt.clone();
                                }
                            } else if c::compact(ui, &opt, true) {
                                *value = opt.clone();
                            }
                        }
                    });
                }
                "bool" => {
                    c::row_label(ui, pal, &label);
                    ui.row().gap(4.0).flex_wrap().items_center().children(|ui| {
                        for (raw, lab) in [("true", nod("group.yes")), ("false", nod("group.no"))] {
                            if *value == raw {
                                if c::primary_action(ui, lab, true) {
                                    *value = raw.to_owned();
                                }
                            } else if c::compact(ui, lab, true) {
                                *value = raw.to_owned();
                            }
                        }
                    });
                }
                _ => {
                    labeled(ui, pal, &label, value, "", secret);
                }
            }
        }
        if any_secret {
            c::muted_caption(ui, pal, nod("ui.keep_secret_hint"));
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
                "bool" => json!(raw == "true"),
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
        if snap.is_null() {
            ui.text(nod("ui.not_initialized").to_owned())
                .text_color(pal.warn);
            return;
        }
        let revision = get_u64(&snap, "global_revision");
        let active_profile_id = get_str(&snap, "active_profile");
        let profiles: Vec<Value> = get_arr(&snap, "profiles").to_vec();
        let active = profiles
            .iter()
            .find(|p| get_str(p, "profile_id") == active_profile_id)
            .cloned()
            .unwrap_or(Value::Null);
        let active_id = if active_profile_id.is_empty() {
            String::new()
        } else {
            active_profile_id.clone()
        };
        let has_active = !active.is_null();

        let mut st = with_state(|s| s.nodes.clone());
        poll_reply(&mut st, &snap);

        // Creation gate: NSH renders only the creation form while creating
        // or while no profile is active.
        if st.creating || !has_active {
            let labels = &strings.studio;
            let copy_source = active_card(app);
            let (primary_label, hint_text, copy_id): (&'static str, String, Option<u64>) =
                match &copy_source {
                    Some((id, name)) => (
                        labels.copy_custom,
                        format!("{name} · {}", labels.copy_hint),
                        Some(*id),
                    ),
                    None => (labels.new_custom, labels.load_hint.to_owned(), None),
                };
            let busy = app.status.library.busy;
            ui.text(nod("ui.title").to_owned())
                .text_size(tokens::TEXT_PAGE)
                .font_weight(crate::ui_cpui::theme::weight_semibold())
                .text_color(pal.ink);
            hint(ui, pal, &hint_text);
            labeled(
                ui,
                pal,
                labels.custom_name,
                &mut st.new_profile_name,
                "",
                false,
            );
            if !st.error.is_empty() {
                ui.text(st.error.clone()).text_color(pal.danger);
            }
            ui.row().gap(8.0).flex_wrap().items_center().children(|ui| {
                if c::primary_action(ui, primary_label, !busy) {
                    let name = st.new_profile_name.trim();
                    if name.is_empty()
                        || name.chars().count() > 64
                        || name.chars().any(char::is_control)
                    {
                        st.error = labels.invalid_custom_name.to_owned();
                    } else if profiles
                        .iter()
                        .any(|p| get_str(p, "stage") == "custom" && get_str(p, "name") == name)
                    {
                        st.error = nod("err.duplicate_profile").to_owned();
                    } else {
                        st.error.clear();
                        st.last_action = "load_native".into();
                        let req = send_feature(
                            "nodes",
                            "load_native",
                            None,
                            revision,
                            json!({"name": name, "id": copy_id}),
                        );
                        st.pending_req = req;
                    }
                }
                if has_active && c::action(ui, nod("group.cancel"), true) {
                    st.error.clear();
                    st.creating = false;
                }
            });
            with_state(|s| s.nodes = st);
            return;
        }

        // Header: title/subtitle, Refresh, active tag.
        ui.row().gap(8.0).flex_wrap().items_center().children(|ui| {
            ui.column().gap(4.0).children(|ui| {
                ui.text(nod("ui.title").to_owned())
                    .text_size(tokens::TEXT_PAGE)
                    .font_weight(crate::ui_cpui::theme::weight_semibold())
                    .text_color(pal.ink);
                c::muted_caption(ui, pal, nod("ui.subtitle"));
            });
            ui.spacer();
            if c::action(ui, nod("ui.refresh"), true) {
                st.reply = None;
            }
            let count = get_u64(&active, "node_count");
            c::tag(
                ui,
                pal,
                &format!(
                    "{}: {}",
                    get_str(&active, "name"),
                    fmt(
                        feature_locales::NODES,
                        "ui.count",
                        &[("count", &count.to_string())]
                    )
                ),
                pal.accent,
            );
        });
        if let Some(publish) = snap.get("publish").filter(|p| p.is_object()) {
            let (message, color) = if get_bool(publish, "stale") {
                (nod("ui.publish_stale").to_owned(), pal.muted)
            } else if get_bool(publish, "ok") {
                (
                    fmt(
                        feature_locales::NODES,
                        "ui.publish_ok",
                        &[("time", &get_u64(publish, "at_ms").to_string())],
                    ),
                    pal.mint,
                )
            } else {
                (
                    fmt(
                        feature_locales::NODES,
                        "ui.publish_failed",
                        &[("error", &get_str(publish, "error"))],
                    ),
                    pal.danger,
                )
            };
            ui.text(format!("{}: {message}", nod("ui.publish_status")))
                .text_color(color);
        }
        hint(ui, pal, strings.studio.draft_hint);
        // Profiles row: New, Publish, per-profile segment stops.
        {
            let busy = app.status.library.busy;
            ui.row().gap(8.0).flex_wrap().items_center().children(|ui| {
                if c::action(ui, strings.studio.new_custom, true) {
                    st.creating = true;
                    st.new_profile_name.clear();
                    st.error.clear();
                }
                if c::primary_action(
                    ui,
                    strings.studio.publish,
                    has_active && !needs_node_of(&active) && st.preview.is_none() && !busy,
                ) {
                    send_tracked(&mut st, "activate", &active_id, revision, json!({}));
                }
                if !profiles.is_empty() {
                    let mut seen: std::collections::HashMap<String, usize> =
                        std::collections::HashMap::new();
                    let mut labels: Vec<String> = Vec::new();
                    for p in &profiles {
                        let raw_name = get_str(p, "name");
                        let entry = seen.entry(raw_name.clone()).or_insert(0);
                        *entry += 1;
                        labels.push(if *entry > 1 {
                            format!("{raw_name} ({entry})")
                        } else {
                            raw_name
                        });
                    }
                    let label_refs: Vec<&str> = labels.iter().map(String::as_str).collect();
                    let mut sel = profiles
                        .iter()
                        .position(|p| get_str(p, "profile_id") == active_id)
                        .unwrap_or(0);
                    let before = sel;
                    if c::segmented_bar(ui, pal, nod("ui.title"), &mut sel, &label_refs)
                        && sel != before
                    {
                        let pid = get_str(&profiles[sel], "profile_id");
                        send_tracked(
                            &mut st,
                            "profile_select",
                            &pid,
                            revision,
                            json!({"profile_id": pid}),
                        );
                    }
                }
            });
        }
        // Feedback: form-error banner, undo banner, reply card, preview card.
        if !st.error.is_empty() {
            ui.container(
                Style::row()
                    .w(Sizing::FILL)
                    .gap(8.0)
                    .items_center()
                    .p(8.0)
                    .rounded(tokens::CONTROL_RADIUS)
                    .bg(pal.control)
                    .border(1.0, pal.danger),
            )
            .children(|ui| {
                ui.container(Style::column().fill()).children(|ui| {
                    ui.text(st.error.clone()).text_color(pal.danger);
                });
                if c::compact(ui, nod("group.cancel"), true) {
                    st.error.clear();
                }
            });
        }
        if let Some(undo) = snap.get("undo_delete").filter(|v| v.is_object()) {
            let label = get_str(undo, "label");
            ui.container(
                Style::row()
                    .w(Sizing::FILL)
                    .gap(8.0)
                    .flex_wrap()
                    .items_center()
                    .p(8.0)
                    .rounded(tokens::CONTROL_RADIUS)
                    .bg(pal.surface_alt)
                    .border(1.0, pal.edge),
            )
            .children(|ui| {
                ui.container(Style::column().fill()).children(|ui| {
                    ui.text(fmt(
                        feature_locales::NODES,
                        "ui.undo_delete_banner",
                        &[("name", &label)],
                    ))
                    .text_size(tokens::TEXT_SMALL)
                    .text_color(pal.ink);
                });
                if c::compact(ui, nod("ui.undo_delete"), true) {
                    send_tracked(&mut st, "undo_delete", &active_id, revision, json!({}));
                }
            });
        }
        if let Some(reply) = st.reply.clone()
            && (!reply.ok || !reply.diagnostics.is_empty())
        {
            c::card_tinted(ui, pal, pal.surface_alt, pal.edge, |ui| {
                ui.row().gap(8.0).flex_wrap().items_center().children(|ui| {
                    c::status_badge(
                        ui,
                        pal,
                        if reply.ok {
                            nod("ui.reply_ok")
                        } else {
                            nod("ui.reply_error")
                        },
                        if reply.ok { pal.mint } else { pal.danger },
                        true,
                    );
                    ui.text(nod(&format!("action.{}", reply.action)).to_owned())
                        .font_weight(crate::ui_cpui::theme::weight_semibold())
                        .text_color(pal.ink);
                    c::muted_caption(ui, pal, &reply.request_id);
                });
                for (severity, code, path, message) in &reply.diagnostics {
                    let sev_color = match severity.as_str() {
                        "info" => pal.mint,
                        "warning" => pal.warn,
                        _ => {
                            if reply.ok {
                                pal.muted
                            } else {
                                pal.danger
                            }
                        }
                    };
                    ui.text(format!("{severity} · {code} · {path}: {message}"))
                        .text_size(tokens::TEXT_SMALL)
                        .text_color(if severity == "info" && reply.ok {
                            pal.muted
                        } else {
                            sev_color
                        });
                }
            });
        }
        if let Some(pv) = st.preview.clone() {
            c::card_tinted(ui, pal, pal.surface, pal.warn, |ui| {
                ui.text(format!(
                    "{} · {}",
                    nod("ui.preview_banner"),
                    nod(&format!("action.{}", pv.intent))
                ))
                .font_weight(crate::ui_cpui::theme::weight_semibold())
                .text_color(pal.ink);
                c::muted_caption(ui, pal, nod("ui.preview_summary"));
                ui.text(pv.summary.clone())
                    .text_size(tokens::TEXT_SMALL)
                    .text_color(pal.ink);
                ui.row().gap(8.0).children(|ui| {
                    if c::primary_action(ui, nod("action.confirm"), true) {
                        let fresh = get_str(&snap, "active_profile");
                        send_tracked(
                            &mut st,
                            "confirm",
                            &active_id,
                            revision,
                            json!({"preview_id": pv.id, "digest": pv.digest, "profile_id": fresh}),
                        );
                    }
                    if c::action(ui, nod("group.cancel"), true) {
                        send_tracked(
                            &mut st,
                            "cancel_preview",
                            &active_id,
                            revision,
                            json!({"preview_id": pv.id}),
                        );
                    }
                });
            });
            if pv.intent == "local_add" {
                with_state(|s| s.nodes = st);
                return;
            }
        }
        // Node editor floats above the sub-tabs (NSH mod.rs:376-378).
        if st.edit_open {
            render_node_editor(ui, pal, &mut st, &snap, &active_id, revision);
        }
        let tabs = [
            nod("ui.tab_nodes"),
            nod("ui.tab_groups"),
            nod("ui.tab_delay"),
            nod("ui.tab_bulk"),
            nod("ui.tab_local"),
            nod("ui.tab_history"),
        ];
        c::segmented_bar(ui, pal, nod("ui.title"), &mut st.tab, &tabs);
        match st.tab {
            1 => render_groups(ui, pal, &mut st, &snap, &active, &active_id, revision),
            2 => render_delay(ui, pal, &mut st, &snap, &active, &active_id, revision),
            3 => render_bulk(ui, pal, &mut st, &active, &active_id, revision),
            4 => render_local(ui, pal, &mut st, &snap, &active, &active_id, revision),
            5 => render_history(ui, pal, &snap, &active),
            _ => render_nodes(ui, pal, &mut st, &snap, &active, &active_id, revision),
        }
        with_state(|s| s.nodes = st);
    }

    fn start_edit(st: &mut NodesState, node: &Value, snap: &Value) {
        reset_protocol_drafts(st, true);
        let text = |v: &Value| match v {
            Value::String(s) => s.clone(),
            Value::Null => String::new(),
            other => other.to_string(),
        };
        st.edit_name = get_str(node, "name");
        let kind = get_str(node, "kind");
        st.edit_kind_idx = get_arr(snap, "node_kinds")
            .iter()
            .position(|k| get_str(k, "kind") == kind)
            .unwrap_or(0);
        let fields = node.get("fields").and_then(Value::as_object);
        st.edit_server = fields
            .and_then(|f| f.get("server"))
            .map(text)
            .unwrap_or_default();
        st.edit_port = fields
            .and_then(|f| f.get("port"))
            .map(text)
            .unwrap_or_default();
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
                    fields.and_then(|f| f.get(&k)).map(text).unwrap_or_default()
                };
                (k, v)
            })
            .collect();
        st.edit_node_id = get_str(node, "node_id");
        st.edit_open = true;
        st.error.clear();
    }

    fn cancel_edit(st: &mut NodesState) {
        st.edit_open = false;
        st.edit_node_id.clear();
        reset_protocol_drafts(st, true);
        st.edit_name.clear();
        st.edit_server.clear();
        st.edit_port.clear();
        st.error.clear();
    }

    #[allow(clippy::too_many_arguments)]
    fn render_nodes(
        ui: &mut Ui<'_>,
        pal: &Palette,
        st: &mut NodesState,
        snap: &Value,
        active: &Value,
        active_id: &str,
        revision: u64,
    ) {
        let strings = clashlite::i18n::t();
        if needs_node_of(active) {
            hint(ui, pal, strings.studio.load_hint);
            if c::primary_action(ui, nod("local.add_title"), true) {
                st.tab = 4;
            }
            return;
        }
        let all_nodes: Vec<Value> = get_arr(active, "nodes").to_vec();
        // Controls row: search + sort actions + hide-timeouts toggle action.
        ui.row().gap(8.0).flex_wrap().items_center().children(|ui| {
            ui.container(Style::column().fill()).children(|ui| {
                c::search_field(ui, pal, &mut st.search, "");
            });
            for (idx, key) in ["ui.sort_default", "ui.sort_name", "ui.sort_delay"]
                .iter()
                .enumerate()
            {
                if c::action(ui, nod(key), st.sort_idx == idx) {
                    st.sort_idx = idx;
                    st.visible_limit = 80;
                }
            }
            if c::action(ui, nod("ui.hide_timeouts"), !st.hide_timeouts) {
                st.hide_timeouts = !st.hide_timeouts;
                st.visible_limit = 80;
            }
        });
        // Region filter row.
        let mut regions: Vec<String> = all_nodes
            .iter()
            .map(|n| get_str(n, "region"))
            .filter(|s| !s.is_empty())
            .collect();
        regions.sort();
        regions.dedup();
        if !regions.is_empty() {
            ui.row().gap(4.0).flex_wrap().items_center().children(|ui| {
                if c::compact(
                    ui,
                    &format!(
                        "{}{}",
                        if st.region.is_empty() { "✓ " } else { "" },
                        nod("ui.all_regions")
                    ),
                    true,
                ) {
                    st.region.clear();
                    st.visible_limit = 80;
                }
                for code in &regions {
                    if c::compact(
                        ui,
                        &format!("{}{}", if st.region == *code { "✓ " } else { "" }, code),
                        true,
                    ) {
                        st.region = code.clone();
                        st.visible_limit = 80;
                    }
                }
            });
        }
        // Filtered list (NSH filtered_nodes).
        let q = st.search.trim().to_lowercase();
        let mut list: Vec<Value> = all_nodes
            .iter()
            .filter(|n| {
                let server = n
                    .get("fields")
                    .and_then(|f| f.get("server"))
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_lowercase();
                let by_q = q.is_empty()
                    || get_str(n, "name").to_lowercase().contains(&q)
                    || get_str(n, "kind").to_lowercase().contains(&q)
                    || get_str(n, "region").to_lowercase().contains(&q)
                    || get_str(n, "provider").to_lowercase().contains(&q)
                    || server.contains(&q);
                let by_r = st.region.is_empty() || get_str(n, "region") == st.region;
                let delay_status = n
                    .get("delay")
                    .and_then(|d| d.get("status"))
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                let by_hide = !st.hide_timeouts || delay_status != "timeout";
                by_q && by_r && by_hide
            })
            .cloned()
            .collect();
        match st.sort_idx {
            1 => list.sort_by(|a, b| {
                get_str(a, "name")
                    .to_lowercase()
                    .cmp(&get_str(b, "name").to_lowercase())
            }),
            2 => list.sort_by_key(|n| {
                let d = n.get("delay").cloned().unwrap_or(Value::Null);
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
        let total = list.len();
        ui.row().gap(8.0).flex_wrap().items_center().children(|ui| {
            c::muted_caption(ui, pal, &format!("{} / {}", total, all_nodes.len()));
            ui.text(fmt(
                feature_locales::NODES,
                "ui.selected_count",
                &[("count", &st.checked.len().to_string())],
            ))
            .text_color(pal.ink);
            if c::compact(ui, nod("ui.select_visible"), total > 0) {
                for n in &list {
                    let id = get_str(n, "node_id");
                    if !id.is_empty() && !st.checked.contains(&id) {
                        st.checked.push(id);
                    }
                }
            }
            if c::compact(ui, nod("ui.clear_selection"), !st.checked.is_empty()) {
                st.checked.clear();
            }
            if c::compact(ui, nod("delay.start"), !st.checked.is_empty()) {
                send_tracked(
                    st,
                    "delay_start",
                    active_id,
                    revision,
                    json!({"node_ids": st.checked}),
                );
            }
        });
        replacement_selector(
            ui,
            pal,
            nod("ui.delete_replacement"),
            &mut st.node_replacement,
            active,
            None,
        );
        if all_nodes.is_empty() {
            c::muted_caption(ui, pal, nod("ui.empty_nodes"));
        }
        let limit = st.visible_limit.max(1);
        for node in list.iter().take(limit) {
            let node_id = get_str(node, "node_id");
            let is_selected = st.checked.contains(&node_id);
            let deleted = get_bool(node, "deleted");
            let disabled = get_bool(node, "disabled");
            ui.container(
                Style::column()
                    .w(Sizing::FILL)
                    .gap(4.0)
                    .p(12.0)
                    .rounded(10.0)
                    .bg(pal.surface)
                    .border(1.0, if is_selected { pal.accent } else { pal.edge }),
            )
            .children(|ui| {
                ui.row().gap(8.0).flex_wrap().items_center().children(|ui| {
                    if c::compact(ui, if is_selected { "✓" } else { "+" }, true) {
                        if is_selected {
                            st.checked.retain(|id| id != &node_id);
                        } else {
                            st.checked.push(node_id.clone());
                        }
                    }
                    ui.text(get_str(node, "name"))
                        .font_weight(crate::ui_cpui::theme::weight_semibold())
                        .text_color(pal.ink);
                    let kind_key = get_str(node, "kind_label_key");
                    let kind_label = if kind_key.is_empty() {
                        nod(&format!("local.kind_{}", get_str(node, "kind"))).to_owned()
                    } else {
                        nod(&kind_key).to_owned()
                    };
                    c::tag(ui, pal, &kind_label, Color::hex(0x4f46e5));
                    if node_id.is_empty() {
                        c::tag(ui, pal, "-", pal.muted);
                    }
                    c::tag(
                        ui,
                        pal,
                        if get_str(node, "origin") == "local" {
                            nod("node.origin_local")
                        } else {
                            nod("node.origin_subscription")
                        },
                        pal.mint,
                    );
                    let region = get_str(node, "region");
                    if !region.is_empty() {
                        c::tag(ui, pal, &region, pal.mint);
                    }
                    let provider = node.get("provider").and_then(Value::as_str);
                    if let Some(provider) = provider {
                        c::tag(
                            ui,
                            pal,
                            &format!("{}: {provider}", nod("node.provider")),
                            pal.muted,
                        );
                    }
                    if disabled {
                        c::status_badge(ui, pal, nod("node.disabled"), pal.warn, true);
                    }
                    if deleted {
                        c::status_badge(ui, pal, nod("node.deleted"), pal.danger, true);
                    }
                    if !get_bool(node, "present")
                        && node.get("present").and_then(Value::as_bool) != Some(true)
                        || !node.get("present").and_then(Value::as_bool).unwrap_or(true)
                        || (!node.get("active").and_then(Value::as_bool).unwrap_or(true)
                            && !deleted
                            && !disabled)
                    {
                        c::status_badge(ui, pal, nod("node.missing"), pal.warn, true);
                    }
                    if get_bool(node, "local_override") {
                        c::tag(ui, pal, nod("ui.local_override"), Color::hex(0x9333ea));
                    }
                    let delay = node.get("delay").cloned().unwrap_or(Value::Null);
                    if delay.is_object() {
                        match get_str(&delay, "status").as_str() {
                            "measured" => c::status_badge(
                                ui,
                                pal,
                                &format!("{} ms", get_u64(&delay, "delay_ms")),
                                pal.mint,
                                false,
                            ),
                            "timeout" => {
                                c::status_badge(ui, pal, nod("node.timeout"), pal.danger, false)
                            }
                            "failed" => {
                                c::status_badge(ui, pal, nod("node.failed"), pal.danger, false)
                            }
                            other => c::status_badge(ui, pal, other, pal.muted, false),
                        };
                    } else {
                        c::tag(ui, pal, nod("node.untested"), pal.muted);
                    }
                    ui.spacer();
                    if c::compact(ui, nod("node.edit"), true) {
                        start_edit(st, node, snap);
                    }
                });
                if let Some(fields) = node.get("fields").and_then(Value::as_object) {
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
                        c::muted_caption(ui, pal, &meta);
                    }
                }
                if let Some(fp) = node.get("fingerprint").and_then(Value::as_str) {
                    c::muted_caption(ui, pal, &format!("{} {fp}", nod("node.fingerprint")));
                }
                ui.row().gap(8.0).flex_wrap().items_center().children(|ui| {
                    if deleted {
                        if c::compact(ui, nod("node.restore"), true) {
                            send_tracked(
                                st,
                                "local_transition",
                                active_id,
                                revision,
                                json!({"node_id": node_id, "transition": "restore"}),
                            );
                        }
                    } else if disabled {
                        if c::compact(ui, nod("node.enable"), true) {
                            send_tracked(
                                st,
                                "local_transition",
                                active_id,
                                revision,
                                json!({"node_id": node_id, "transition": "enable"}),
                            );
                        }
                    } else if c::compact(ui, nod("node.disable"), true) {
                        send_tracked(
                            st,
                            "local_transition",
                            active_id,
                            revision,
                            json!({"node_id": node_id, "transition": "disable"}),
                        );
                    }
                    if get_str(node, "origin") == "subscription"
                        && c::compact(ui, nod("node.reset"), true)
                    {
                        send_tracked(
                            st,
                            "local_transition",
                            active_id,
                            revision,
                            json!({"node_id": node_id, "transition": "reset"}),
                        );
                    }
                    if !deleted && c::compact(ui, nod("node.duplicate"), true) {
                        send_preview(
                            st,
                            "local_duplicate",
                            active_id,
                            revision,
                            json!({"node_id": node_id}),
                        );
                    }
                    if c::compact(ui, nod("node.delete"), !deleted) {
                        let mut payload = json!({"node_id": node_id});
                        let rep = st.node_replacement.trim().to_owned();
                        if !rep.is_empty() && rep != node_id {
                            payload["replacement_node_id"] = json!(rep);
                        }
                        send_preview(st, "node_delete", active_id, revision, payload);
                    }
                });
            });
        }
        if total > limit && c::action(ui, nod("ui.load_more"), true) {
            st.visible_limit = (limit + 80).min(5000);
        }
    }

    fn render_node_editor(
        ui: &mut Ui<'_>,
        pal: &Palette,
        st: &mut NodesState,
        snap: &Value,
        active_id: &str,
        revision: u64,
    ) {
        let kind = kind_name(snap, st.edit_kind_idx);
        c::card_tinted(ui, pal, pal.surface, pal.accent, |ui| {
            ui.row().gap(8.0).items_center().children(|ui| {
                ui.text(format!("{}: {}", nod("ui.edit_node"), st.edit_name.clone()))
                    .font_weight(crate::ui_cpui::theme::weight_semibold())
                    .text_color(pal.ink);
                ui.spacer();
                if c::compact(ui, nod("group.cancel"), true) {
                    cancel_edit(st);
                }
            });
            c::muted_caption(ui, pal, nod("local.kind"));
            if let Some(picked) = kind_selector_row(ui, pal, snap, st.edit_kind_idx)
                && picked != st.edit_kind_idx
            {
                st.edit_kind_idx = picked;
                for (_, v) in &mut st.edit_fields {
                    v.clear();
                }
                st.edit_fields = protocol_field_slots(picked, snap);
                st.error.clear();
            }
            labeled(ui, pal, nod("local.name"), &mut st.edit_name, "", false);
            if kind != "direct" {
                ui.row().gap(8.0).flex_wrap().items_center().children(|ui| {
                    ui.container(Style::column().fill()).children(|ui| {
                        labeled(ui, pal, nod("local.server"), &mut st.edit_server, "", false);
                    });
                    ui.container(Style::column().w(160.0)).children(|ui| {
                        labeled(ui, pal, nod("local.port"), &mut st.edit_port, "", false);
                    });
                });
            }
            protocol_fields(ui, pal, snap, st.edit_kind_idx, &mut st.edit_fields);
            if c::action(ui, nod("local.extra"), true) {
                st.edit_advanced = !st.edit_advanced;
            }
            if st.edit_advanced {
                c::field(ui, pal, &mut st.edit_extra, "", false);
                c::muted_caption(ui, pal, nod("local.extra_hint"));
            }
            ui.row().gap(8.0).children(|ui| {
                if c::primary_action(ui, nod("group.preview"), true) {
                    st.error.clear();
                    if st.edit_name.trim().is_empty() {
                        st.error = nod("err.node_name_empty").to_owned();
                        return;
                    }
                    let extra = match parse_extra(&st.edit_extra) {
                        Ok(m) => m,
                        Err(e) => {
                            st.error = if e == nod("ui.object_required") {
                                e
                            } else {
                                format!("extra: {e}")
                            };
                            return;
                        }
                    };
                    let mut patch = extra;
                    let specs = kind_specs(snap, st.edit_kind_idx);
                    if let Err(e) = apply_field_bindings(&mut patch, &st.edit_fields, &specs) {
                        st.error = e;
                        return;
                    }
                    let kind_now = kind_name(snap, st.edit_kind_idx);
                    patch.insert("name".into(), json!(st.edit_name.trim()));
                    patch.insert("type".into(), json!(kind_now.clone()));
                    if kind_now != "direct" && !st.edit_server.trim().is_empty() {
                        patch.insert("server".into(), json!(st.edit_server.trim()));
                    }
                    if kind_now != "direct" && !st.edit_port.trim().is_empty() {
                        match st.edit_port.trim().parse::<u64>() {
                            Ok(p) => {
                                patch.insert("port".into(), json!(p));
                            }
                            Err(_) => {
                                st.error = format!("port: {}", nod("ui.number_invalid"));
                                return;
                            }
                        }
                    }
                    if kind_now == "direct" {
                        patch.remove("server");
                        patch.remove("port");
                    }
                    send_preview(
                        st,
                        "local_edit",
                        active_id,
                        revision,
                        json!({"node_id": st.edit_node_id.clone(), "patch": patch}),
                    );
                }
            });
        });
    }

    fn display_member_ref(active: &Value, raw: &str) -> String {
        let raw = raw.trim();
        if let Some(id) = raw.strip_prefix("n:") {
            return get_arr(active, "nodes")
                .iter()
                .find(|n| get_str(n, "node_id") == id)
                .map(|n| get_str(n, "name"))
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| raw.to_owned());
        }
        raw.strip_prefix("g:")
            .or_else(|| raw.strip_prefix("b:"))
            .unwrap_or(raw)
            .to_owned()
    }

    fn source_rows_from(active: &Value, def: &Value, key: &str) -> Vec<(usize, String)> {
        let Some(items) = def.get(key).and_then(Value::as_array) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for item in items {
            let kind = get_str(item, "kind");
            let Some(kind_idx) = SOURCE_KINDS.iter().position(|k| *k == kind) else {
                continue;
            };
            let value = match kind.as_str() {
                "hand" => {
                    let Some(members) = item.get("members").and_then(Value::as_array) else {
                        continue;
                    };
                    members
                        .iter()
                        .filter_map(Value::as_str)
                        .map(|raw| display_member_ref(active, raw))
                        .collect::<Vec<_>>()
                        .join(", ")
                }
                "region" => get_str(item, "region"),
                "keyword" => get_str(item, "keyword"),
                "regex" => get_str(item, "pattern"),
                "providers" => item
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
                _ => continue,
            };
            out.push((kind_idx, value));
        }
        out
    }

    fn build_source_rows(
        rows: &[(usize, String)],
        allow_hand: bool,
        section: &str,
    ) -> Result<Vec<Value>, String> {
        let err = |index: usize| {
            format!(
                "{}: {section}[{index}] {}",
                nod("group.sources"),
                nod("err.source_value_required")
            )
        };
        let mut out = Vec::new();
        for (index, (kind_idx, raw)) in rows.iter().enumerate() {
            let kind = SOURCE_KINDS[(*kind_idx).min(SOURCE_KINDS.len() - 1)];
            let source = match kind {
                "hand" if allow_hand => {
                    let members = split_terms(raw);
                    if members.is_empty() {
                        return Err(err(index));
                    }
                    json!({"kind": "hand", "members": members})
                }
                "region" if !raw.trim().is_empty() => {
                    json!({"kind": "region", "region": raw.trim()})
                }
                "keyword" if !raw.trim().is_empty() => {
                    json!({"kind": "keyword", "keyword": raw.trim()})
                }
                "regex" if !raw.trim().is_empty() => {
                    json!({"kind": "regex", "pattern": raw.trim()})
                }
                "providers" => {
                    let names = split_terms(raw);
                    if names.is_empty() {
                        return Err(err(index));
                    }
                    json!({"kind": "providers", "names": names})
                }
                _ => return Err(err(index)),
            };
            out.push(source);
        }
        Ok(out)
    }

    fn group_applicable(kind: &str, field: &str) -> bool {
        clashlite::features::nodes::group::capabilities(kind)
            .iter()
            .any(|c| c.field == field && c.applicable)
    }

    fn open_new_group(st: &mut NodesState) {
        st.group_open = true;
        st.group_editing_old.clear();
        st.group_name.clear();
        st.group_type_idx = 0;
        st.group_sources = Vec::new();
        st.group_excludes = Vec::new();
        st.group_url.clear();
        st.group_interval.clear();
        st.group_tolerance.clear();
        st.group_strategy.clear();
        st.error.clear();
    }

    fn load_group_form(st: &mut NodesState, group: &Value, active: &Value) {
        let def = group.get("def").cloned().unwrap_or(Value::Null);
        st.group_editing_old = get_str(&def, "name");
        if st.group_editing_old.is_empty() {
            st.group_editing_old = get_str(group, "name");
        }
        st.group_name = st.group_editing_old.clone();
        let kind = get_str(&def, "type");
        let kind = if kind.is_empty() {
            "select"
        } else {
            kind.as_str()
        };
        st.group_type_idx = GROUP_TYPES.iter().position(|t| *t == kind).unwrap_or(0);
        st.group_sources = source_rows_from(active, &def, "sources");
        st.group_excludes = source_rows_from(active, &def, "excludes");
        let text = |k: &str| match def.get(k) {
            Some(Value::String(s)) => s.clone(),
            Some(Value::Number(n)) => n.to_string(),
            _ => String::new(),
        };
        st.group_url = text("url");
        st.group_interval = text("interval");
        st.group_tolerance = text("tolerance");
        st.group_strategy = text("strategy");
        st.group_open = true;
        st.error.clear();
    }

    fn source_editor_rows(
        ui: &mut Ui<'_>,
        pal: &Palette,
        rows: &mut Vec<(usize, String)>,
        allow_hand: bool,
        add_label_key: &str,
    ) {
        let kinds: &[usize] = if allow_hand {
            &[0, 1, 2, 3, 4]
        } else {
            &[1, 2, 3, 4]
        };
        let mut remove_idx: Option<usize> = None;
        for (i, (kind_idx, value)) in rows.iter_mut().enumerate() {
            ui.row().gap(4.0).flex_wrap().items_center().children(|ui| {
                for &k in kinds {
                    let label = nod(&format!(
                        "group.source_{}",
                        SOURCE_KINDS[k].replace('-', "_")
                    ));
                    if *kind_idx == k {
                        if c::primary_action(ui, label, true) {
                            *kind_idx = k;
                        }
                    } else if c::compact(ui, label, true) {
                        *kind_idx = k;
                    }
                }
                ui.container(Style::column().fill()).children(|ui| {
                    c::field(ui, pal, value, "", false);
                });
                if c::compact(ui, nod("group.remove"), true) {
                    remove_idx = Some(i);
                }
            });
            let kind_name = SOURCE_KINDS[*kind_idx];
            let help_key = if kind_name == "providers" {
                "group.source_help_providers".to_owned()
            } else {
                format!("group.source_help_{kind_name}")
            };
            c::muted_caption(ui, pal, nod(&help_key));
        }
        if let Some(i) = remove_idx
            && i < rows.len()
        {
            rows.remove(i);
        }
        if c::compact(ui, nod(add_label_key), true) {
            rows.push((if allow_hand { 0 } else { 1 }, String::new()));
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_groups(
        ui: &mut Ui<'_>,
        pal: &Palette,
        st: &mut NodesState,
        snap: &Value,
        active: &Value,
        active_id: &str,
        revision: u64,
    ) {
        let _ = snap;
        let groups: Vec<Value> = get_arr(active, "groups").to_vec();
        let selections = active.get("selections").cloned().unwrap_or(json!({}));
        ui.row().gap(8.0).flex_wrap().items_center().children(|ui| {
            ui.text(format!("{}: {}", nod("group.title"), groups.len()))
                .text_size(tokens::TEXT_TITLE)
                .font_weight(crate::ui_cpui::theme::weight_semibold())
                .text_color(pal.ink);
            ui.spacer();
            if c::primary_action(ui, nod("group.new"), true) {
                open_new_group(st);
            }
        });
        if st.group_open {
            render_group_editor(ui, pal, st, active_id, revision);
        }
        if groups.is_empty() {
            c::muted_caption(ui, pal, nod("group.empty"));
        }
        for group in &groups {
            let gname = get_str(group, "name");
            let gkind = get_str(group, "kind");
            let members: Vec<Value> = get_arr(group, "members").to_vec();
            let excluded: Vec<Value> = get_arr(group, "excluded").to_vec();
            let invalid: Vec<Value> = get_arr(group, "invalid").to_vec();
            let cycle = get_arr(group, "cycle")
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(" → ");
            let selection = selections.get(&gname).filter(|v| v.is_object()).cloned();
            let selectable = gkind == "select";
            let expanded = st.inspect_group == gname;
            c::card_tinted(
                ui,
                pal,
                pal.surface,
                if expanded { pal.accent } else { pal.edge },
                |ui| {
                    ui.row().gap(8.0).flex_wrap().items_center().children(|ui| {
                        ui.text(gname.clone())
                            .font_weight(crate::ui_cpui::theme::weight_semibold())
                            .text_color(pal.ink);
                        c::tag(
                            ui,
                            pal,
                            nod(&format!("group.kind_{}", gkind.replace('-', "_"))),
                            Color::hex(0x4f46e5),
                        );
                        c::tag(
                            ui,
                            pal,
                            &format!("{}: {}", nod("group.members"), members.len()),
                            pal.mint,
                        );
                        if !excluded.is_empty() {
                            c::tag(
                                ui,
                                pal,
                                &format!("{}: {}", nod("group.excluded"), excluded.len()),
                                pal.warn,
                            );
                        }
                        if selectable && let Some(sel) = &selection {
                            c::status_badge(
                                ui,
                                pal,
                                &format!(
                                    "{}: {}",
                                    nod("group.selected"),
                                    get_str(sel, "member_name")
                                ),
                                pal.accent,
                                true,
                            );
                        }
                        if !invalid.is_empty() {
                            c::status_badge(ui, pal, nod("group.invalid"), pal.danger, true);
                        }
                        if !cycle.is_empty() {
                            c::status_badge(ui, pal, nod("group.cycle_present"), pal.danger, true);
                        }
                        ui.spacer();
                        if c::compact(ui, nod("group.edit"), true) {
                            load_group_form(st, group, active);
                        }
                        if c::compact(ui, nod("group.inspect"), true) {
                            if st.inspect_group == gname {
                                st.inspect_group.clear();
                            } else {
                                st.member_query.clear();
                                st.inspect_group = gname.clone();
                            }
                        }
                        if c::compact(ui, nod("group.duplicate"), true) {
                            st.error.clear();
                            send_preview(
                                st,
                                "group_duplicate",
                                active_id,
                                revision,
                                json!({"name": gname}),
                            );
                        }
                        if c::action(ui, nod("group.delete"), true) {
                            st.error.clear();
                            send_preview(
                                st,
                                "group_delete",
                                active_id,
                                revision,
                                json!({"name": gname}),
                            );
                        }
                    });
                    if !cycle.is_empty() {
                        ui.text(format!("{}: {cycle}", nod("group.cycle_path")))
                            .text_size(tokens::TEXT_SMALL)
                            .text_color(pal.danger);
                    }
                    for d in &invalid {
                        ui.text(format!(
                            "{} · {}: {}",
                            get_str(d, "code"),
                            get_str(d, "path"),
                            get_str(d, "message")
                        ))
                        .text_size(tokens::TEXT_SMALL)
                        .text_color(pal.danger);
                    }
                    let empty_reason = group
                        .get("empty_reason")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned();
                    if !empty_reason.is_empty() {
                        ui.text(fmt(
                            feature_locales::NODES,
                            "group.empty_reason",
                            &[("reason", &empty_reason)],
                        ))
                        .text_size(tokens::TEXT_SMALL)
                        .text_color(pal.warn);
                    }
                    if selectable && let Some(sel) = &selection {
                        ui.row().gap(8.0).flex_wrap().items_center().children(|ui| {
                            c::muted_caption(
                                ui,
                                pal,
                                &format!(
                                    "{} {} ({})",
                                    nod("group.selected"),
                                    get_str(sel, "member_name"),
                                    get_str(sel, "state")
                                ),
                            );
                            if c::compact(ui, nod("group.clear_selection"), true) {
                                send_tracked(
                                    st,
                                    "selection_save",
                                    active_id,
                                    revision,
                                    json!({"group": gname, "clear": true}),
                                );
                            }
                        });
                    }
                    if expanded {
                        c::field(ui, pal, &mut st.member_query, "", false);
                        let mq = st.member_query.trim().to_lowercase();
                        let filtered: Vec<&Value> = members
                            .iter()
                            .filter(|m| {
                                mq.is_empty()
                                    || get_str(m, "name").to_lowercase().contains(&mq)
                                    || get_str(m, "member_id").to_lowercase().contains(&mq)
                                    || get_str(m, "kind").to_lowercase().contains(&mq)
                                    || get_str(m, "region").to_lowercase().contains(&mq)
                                    || get_str(m, "provider").to_lowercase().contains(&mq)
                            })
                            .collect();
                        c::muted_caption(
                            ui,
                            pal,
                            &format!(
                                "{} {} / {}",
                                nod("group.member_list"),
                                filtered.len(),
                                members.len()
                            ),
                        );
                        let selected_member = selection
                            .as_ref()
                            .map(|s| get_str(s, "member_id"))
                            .unwrap_or_default();
                        for m in filtered.iter().take(120) {
                            let mid = get_str(m, "member_id");
                            let label = format!(
                                "{} · {} · {} · {}",
                                get_str(m, "name"),
                                get_str(m, "kind"),
                                get_str(m, "region"),
                                get_str(m, "provider")
                            );
                            if selectable {
                                if c::compact(
                                    ui,
                                    &format!(
                                        "{}{label}",
                                        if selected_member == mid { "✓ " } else { "" }
                                    ),
                                    true,
                                ) {
                                    st.error.clear();
                                    send_tracked(
                                        st,
                                        "selection_save",
                                        active_id,
                                        revision,
                                        json!({"group": gname, "member_id": mid}),
                                    );
                                }
                            } else {
                                c::muted_caption(
                                    ui,
                                    pal,
                                    &if selected_member == mid {
                                        format!("✓ {label}")
                                    } else {
                                        label
                                    },
                                );
                            }
                        }
                        if !selectable {
                            c::muted_caption(ui, pal, nod("group.auto_selection_hint"));
                        }
                        if filtered.len() > 120 {
                            c::muted_caption(
                                ui,
                                pal,
                                &format!("{} (120/{})", nod("ui.truncated"), filtered.len()),
                            );
                        }
                        if !excluded.is_empty() {
                            ui.row().gap(4.0).flex_wrap().items_center().children(|ui| {
                                for e in excluded.iter().take(50) {
                                    c::tag(
                                        ui,
                                        pal,
                                        &format!(
                                            "{}: {} ({})",
                                            get_str(e, "name"),
                                            get_str(e, "reason"),
                                            get_str(e, "source_kind")
                                        ),
                                        pal.warn,
                                    );
                                }
                            });
                        }
                    }
                },
            );
        }
    }

    fn render_group_editor(
        ui: &mut Ui<'_>,
        pal: &Palette,
        st: &mut NodesState,
        active_id: &str,
        revision: u64,
    ) {
        c::card_tinted(ui, pal, pal.surface, pal.accent, |ui| {
            ui.row().gap(8.0).items_center().children(|ui| {
                ui.text(if st.group_editing_old.is_empty() {
                    nod("group.new").to_owned()
                } else {
                    format!("{}: {}", nod("group.edit"), st.group_editing_old)
                })
                .font_weight(crate::ui_cpui::theme::weight_semibold())
                .text_color(pal.ink);
                ui.spacer();
                if c::compact(ui, nod("group.cancel"), true) {
                    st.group_open = false;
                    st.error.clear();
                }
            });
            labeled(
                ui,
                pal,
                nod("group.name_label"),
                &mut st.group_name,
                "",
                false,
            );
            c::muted_caption(ui, pal, nod("group.type_label"));
            let type_labels: Vec<&str> = GROUP_TYPES
                .iter()
                .map(|t| nod(&format!("group.kind_{}", t.replace('-', "_"))))
                .collect();
            if c::segmented_bar(
                ui,
                pal,
                nod("group.type_label"),
                &mut st.group_type_idx,
                &type_labels,
            ) {
                match GROUP_TYPES[st.group_type_idx.min(3)] {
                    "select" => {
                        st.group_url.clear();
                        st.group_interval.clear();
                        st.group_tolerance.clear();
                        st.group_strategy.clear();
                    }
                    "url-test" | "fallback" => {
                        st.group_strategy.clear();
                    }
                    _ => {}
                }
                if GROUP_TYPES[st.group_type_idx.min(3)] != "url-test" {
                    st.group_tolerance.clear();
                }
                if GROUP_TYPES[st.group_type_idx.min(3)] != "load-balance" {
                    st.group_strategy.clear();
                }
            }
            c::muted_caption(ui, pal, nod("group.sources"));
            source_editor_rows(ui, pal, &mut st.group_sources, true, "group.add_source");
            c::muted_caption(ui, pal, nod("group.excludes"));
            source_editor_rows(ui, pal, &mut st.group_excludes, false, "group.add_exclude");
            let gtype = GROUP_TYPES[st.group_type_idx.min(3)];
            ui.row().gap(8.0).flex_wrap().items_center().children(|ui| {
                for (field, value, label_key) in [
                    ("url", &mut st.group_url, "group.field_url"),
                    ("interval", &mut st.group_interval, "group.field_interval"),
                    (
                        "tolerance",
                        &mut st.group_tolerance,
                        "group.field_tolerance",
                    ),
                    ("strategy", &mut st.group_strategy, "group.field_strategy"),
                ] {
                    if group_applicable(gtype, field) {
                        ui.container(Style::column().w(200.0)).children(|ui| {
                            labeled(ui, pal, nod(label_key), value, "", false);
                        });
                    }
                }
            });
            ui.row().gap(8.0).children(|ui| {
                if c::primary_action(ui, nod("group.preview"), true) {
                    st.error.clear();
                    let name = st.group_name.trim().to_owned();
                    if name.is_empty() {
                        st.error = nod("err.group_name_empty").to_owned();
                        return;
                    }
                    let sources = match build_source_rows(&st.group_sources, true, "sources") {
                        Ok(v) => v,
                        Err(e) => {
                            st.error = e;
                            return;
                        }
                    };
                    let excludes = match build_source_rows(&st.group_excludes, false, "excludes") {
                        Ok(v) => v,
                        Err(e) => {
                            st.error = e;
                            return;
                        }
                    };
                    let gtype_now = GROUP_TYPES[st.group_type_idx.min(3)];
                    let mut group = json!({
                        "name": name,
                        "type": gtype_now,
                        "sources": sources,
                        "excludes": excludes
                    });
                    let url = st.group_url.trim().to_owned();
                    if group_applicable(gtype_now, "url") && !url.is_empty() {
                        group["url"] = json!(url);
                    }
                    for (key, raw) in [
                        ("interval", st.group_interval.clone()),
                        ("tolerance", st.group_tolerance.clone()),
                    ] {
                        if !group_applicable(gtype_now, key) {
                            continue;
                        }
                        let raw = raw.trim().to_owned();
                        if raw.is_empty() {
                            continue;
                        }
                        match raw.parse::<u64>() {
                            Ok(n) => group[key] = json!(n),
                            Err(_) => {
                                st.error = format!("{key}: {}", nod("ui.number_invalid"));
                                return;
                            }
                        }
                    }
                    let strategy = st.group_strategy.trim().to_owned();
                    if group_applicable(gtype_now, "strategy") && !strategy.is_empty() {
                        group["strategy"] = json!(strategy);
                    }
                    let mut payload = json!({"group": group});
                    if !st.group_editing_old.trim().is_empty() {
                        payload["old_name"] = json!(st.group_editing_old);
                    }
                    send_preview(st, "group_save", active_id, revision, payload);
                }
            });
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn render_delay(
        ui: &mut Ui<'_>,
        pal: &Palette,
        st: &mut NodesState,
        _snap: &Value,
        active: &Value,
        active_id: &str,
        revision: u64,
    ) {
        ui.text(nod("delay.title").to_owned())
            .text_size(tokens::TEXT_TITLE)
            .font_weight(crate::ui_cpui::theme::weight_semibold())
            .text_color(pal.ink);
        c::card_tinted(ui, pal, pal.surface, pal.edge, |ui| {
            labeled(
                ui,
                pal,
                nod("delay.timeout_ms"),
                &mut st.delay_timeout,
                "",
                false,
            );
            let scopes = [
                nod("delay.scope_all"),
                nod("delay.scope_selected"),
                nod("delay.scope_group"),
            ];
            if c::segmented_bar(
                ui,
                pal,
                nod("delay.title"),
                &mut st.delay_scope_idx,
                &scopes,
            ) {
                st.error.clear();
            }
            if st.delay_scope_idx == 2 {
                ui.row().gap(4.0).flex_wrap().items_center().children(|ui| {
                    for g in get_arr(active, "groups") {
                        let gname = get_str(g, "name");
                        if st.delay_group == gname {
                            if c::primary_action(ui, &gname, true) {
                                st.delay_group = gname.clone();
                            }
                        } else if c::compact(ui, &gname, true) {
                            st.delay_group = gname.clone();
                        }
                    }
                });
            }
            ui.row().gap(8.0).children(|ui| {
                if c::primary_action(ui, nod("delay.start"), true) {
                    st.error.clear();
                    let timeout_ms: u64 = match st.delay_timeout.trim().parse() {
                        Ok(n) => n,
                        Err(_) => {
                            st.error = format!("timeout_ms: {}", nod("ui.number_invalid"));
                            return;
                        }
                    };
                    let mut payload = json!({"timeout_ms": timeout_ms});
                    match st.delay_scope_idx {
                        1 => {
                            if st.checked.is_empty() {
                                st.error = nod("ui.no_selection").to_owned();
                                return;
                            }
                            payload["node_ids"] = json!(st.checked);
                        }
                        2 => {
                            if st.delay_group.trim().is_empty() {
                                st.error = nod("ui.group_required").to_owned();
                                return;
                            }
                            payload["group"] = json!(st.delay_group);
                        }
                        _ => {}
                    }
                    send_tracked(st, "delay_start", active_id, revision, payload);
                }
            });
        });
        let batches: Vec<Value> = get_arr(active, "delay_batches").to_vec();
        if batches.is_empty() {
            c::muted_caption(ui, pal, nod("delay.no_batches"));
        }
        for batch in batches.iter().rev() {
            let bid = get_str(batch, "batch_id");
            let status = get_str(batch, "status");
            let valid = get_bool(batch, "valid");
            c::card_tinted(ui, pal, pal.surface_alt, pal.edge, |ui| {
                ui.row().gap(8.0).flex_wrap().items_center().children(|ui| {
                    ui.text(format!(
                        "{bid} · {status} {}/{}",
                        get_u64(batch, "done"),
                        get_u64(batch, "total")
                    ))
                    .font_weight(crate::ui_cpui::theme::weight_semibold())
                    .text_color(pal.ink);
                    let group_name = get_str(batch, "group");
                    if !group_name.is_empty() {
                        c::tag(
                            ui,
                            pal,
                            &format!("{}: {group_name}", nod("delay.scope_group")),
                            Color::hex(0x4f46e5),
                        );
                    }
                    if !valid {
                        c::status_badge(ui, pal, nod("delay.stale"), pal.warn, true);
                    }
                    ui.spacer();
                    if status == "running" && valid && c::compact(ui, nod("delay.cancel"), true) {
                        send_tracked(
                            st,
                            "delay_cancel",
                            active_id,
                            revision,
                            json!({"batch_id": bid}),
                        );
                    }
                });
            });
        }
        let measured: Vec<&Value> = get_arr(active, "nodes")
            .iter()
            .filter(|n| n.get("delay").is_some_and(Value::is_object))
            .collect();
        ui.row().gap(8.0).flex_wrap().items_center().children(|ui| {
            ui.text(format!("{} ({})", nod("delay.results"), measured.len()))
                .font_weight(crate::ui_cpui::theme::weight_semibold())
                .text_size(tokens::TEXT_TITLE)
                .text_color(pal.ink);
            if c::compact(ui, nod("delay.start_selected"), true) {
                if st.checked.is_empty() {
                    st.error = nod("ui.no_selection").to_owned();
                } else {
                    send_tracked(
                        st,
                        "delay_start",
                        active_id,
                        revision,
                        json!({"node_ids": st.checked}),
                    );
                }
            }
        });
        for n in measured.iter().take(120) {
            let d = n.get("delay").cloned().unwrap_or(Value::Null);
            let dstatus = get_str(&d, "status");
            let (value, color) = if dstatus == "measured" {
                (format!("{} ms", get_u64(&d, "delay_ms")), pal.mint)
            } else if dstatus == "timeout" {
                (nod("node.timeout").to_owned(), pal.danger)
            } else {
                (nod("node.failed").to_owned(), pal.danger)
            };
            ui.row().gap(8.0).flex_wrap().items_center().children(|ui| {
                ui.text(get_str(n, "name"))
                    .font_weight(crate::ui_cpui::theme::weight_semibold())
                    .text_color(pal.ink);
                c::status_badge(ui, pal, &value, color, false);
                c::muted_caption(
                    ui,
                    pal,
                    &format!(
                        "{} · {} {}",
                        get_str(&d, "batch_id"),
                        nod("delay.measured_at"),
                        get_u64(&d, "measured_at")
                    ),
                );
            });
        }
        if measured.len() > 120 {
            c::muted_caption(
                ui,
                pal,
                &format!("{} (120/{})", nod("ui.truncated"), measured.len()),
            );
        }
    }

    fn render_bulk(
        ui: &mut Ui<'_>,
        pal: &Palette,
        st: &mut NodesState,
        active: &Value,
        active_id: &str,
        revision: u64,
    ) {
        ui.text(nod("bulk.title").to_owned())
            .text_size(tokens::TEXT_TITLE)
            .font_weight(crate::ui_cpui::theme::weight_semibold())
            .text_color(pal.ink);
        c::card_tinted(ui, pal, pal.surface, pal.edge, |ui| {
            c::muted_caption(ui, pal, nod("bulk.hint"));
            c::muted_caption(ui, pal, nod("bulk.filter"));
            let filters = [
                nod("bulk.filter_all"),
                nod("bulk.filter_region"),
                nod("bulk.filter_keyword"),
                nod("bulk.filter_regex"),
                nod("bulk.filter_provider"),
            ];
            if c::segmented_bar(
                ui,
                pal,
                nod("bulk.filter"),
                &mut st.bulk_filter_idx,
                &filters,
            ) {
                st.error.clear();
            }
            if st.bulk_filter_idx > 0 {
                labeled(
                    ui,
                    pal,
                    nod("bulk.filter_value"),
                    &mut st.bulk_filter_value,
                    "",
                    false,
                );
            }
            c::muted_caption(ui, pal, nod("bulk.op"));
            let ops = [
                nod("bulk.op_rename_literal"),
                nod("bulk.op_prefix"),
                nod("bulk.op_suffix"),
                nod("bulk.op_disable"),
                nod("bulk.op_enable"),
                nod("bulk.op_delete"),
                nod("bulk.op_restore"),
            ];
            if c::segmented_bar(ui, pal, nod("bulk.op"), &mut st.bulk_op_idx, &ops) {
                if matches!(st.bulk_op_idx, 3..=6) {
                    st.bulk_value.clear();
                }
                st.error.clear();
            }
            match st.bulk_op_idx {
                0 => {
                    ui.row().gap(8.0).flex_wrap().items_center().children(|ui| {
                        ui.container(Style::column().fill()).children(|ui| {
                            labeled(ui, pal, nod("bulk.find"), &mut st.bulk_find, "", false);
                        });
                        ui.container(Style::column().fill()).children(|ui| {
                            labeled(ui, pal, nod("bulk.replace"), &mut st.bulk_value, "", false);
                        });
                    });
                }
                1 | 2 => {
                    labeled(ui, pal, nod("bulk.affix"), &mut st.bulk_value, "", false);
                }
                5 => {
                    replacement_selector(
                        ui,
                        pal,
                        nod("bulk.replacement"),
                        &mut st.bulk_replacement,
                        active,
                        None,
                    );
                }
                _ => {}
            }
            ui.row().gap(8.0).children(|ui| {
                if c::primary_action(ui, nod("bulk.preview"), true) {
                    st.error.clear();
                    let filter_kind = ["all", "region", "keyword", "regex", "provider"]
                        [st.bulk_filter_idx.min(4)];
                    let fvalue = st.bulk_filter_value.trim().to_owned();
                    if filter_kind != "all" && fvalue.is_empty() {
                        st.error = nod("ui.filter_value_required").to_owned();
                        return;
                    }
                    let mut filter = json!({"kind": filter_kind});
                    if filter_kind != "all" {
                        filter["value"] = json!(fvalue);
                    }
                    let op_kind = [
                        "rename_literal",
                        "prefix",
                        "suffix",
                        "disable",
                        "enable",
                        "delete",
                        "restore",
                    ][st.bulk_op_idx.min(6)];
                    let mut op = json!({"kind": op_kind});
                    match op_kind {
                        "rename_literal" => {
                            op["find"] = json!(st.bulk_find);
                            op["replace"] = json!(st.bulk_value);
                        }
                        "prefix" | "suffix" => {
                            op["value"] = json!(st.bulk_value);
                        }
                        _ => {}
                    }
                    let mut payload = json!({"filter": filter, "op": op});
                    if op_kind == "delete" {
                        let rep = st.bulk_replacement.trim().to_owned();
                        if !rep.is_empty() {
                            payload["replacement_node_id"] = json!(rep);
                        }
                    }
                    send_preview(st, "bulk_apply", active_id, revision, payload);
                }
            });
        });
    }

    fn rules_value(rows: &[(usize, String, String)]) -> Value {
        let kinds = clashlite::features::nodes::localnode::RULE_KINDS;
        Value::Array(
            rows.iter()
                .map(|(k, v, t)| {
                    let kind = kinds[*k].to_ascii_uppercase();
                    json!({
                        "kind": kind,
                        "value": if kind == "MATCH" { String::new() } else { v.trim().to_owned() },
                        "target": t.trim()
                    })
                })
                .collect(),
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn render_local(
        ui: &mut Ui<'_>,
        pal: &Palette,
        st: &mut NodesState,
        snap: &Value,
        active: &Value,
        active_id: &str,
        revision: u64,
    ) {
        let local = active.get("local").cloned().unwrap_or(Value::Null);
        ui.row().gap(8.0).flex_wrap().items_center().children(|ui| {
            ui.text(nod("local.title").to_owned())
                .text_size(tokens::TEXT_TITLE)
                .font_weight(crate::ui_cpui::theme::weight_semibold())
                .text_color(pal.ink);
            c::tag(
                ui,
                pal,
                &format!("{}: {}", nod("local.added"), get_u64(&local, "added")),
                pal.mint,
            );
            c::tag(
                ui,
                pal,
                &format!("{}: {}", nod("local.edits"), get_u64(&local, "edits")),
                pal.accent,
            );
            c::tag(
                ui,
                pal,
                &format!("{}: {}", nod("local.disabled"), get_u64(&local, "disabled")),
                pal.warn,
            );
            c::tag(
                ui,
                pal,
                &format!("{}: {}", nod("local.deleted"), get_u64(&local, "deleted")),
                pal.danger,
            );
        });
        // Keep the add-form protocol slots aligned with the current kind.
        {
            let expected = protocol_field_slots(st.local_kind_idx, snap);
            if st
                .local_fields
                .iter()
                .map(|(k, _)| k.clone())
                .collect::<Vec<_>>()
                != expected.iter().map(|(k, _)| k.clone()).collect::<Vec<_>>()
            {
                let old: std::collections::HashMap<String, String> =
                    st.local_fields.iter().cloned().collect();
                st.local_fields = expected
                    .into_iter()
                    .map(|(k, _)| {
                        let v = old.get(&k).cloned().unwrap_or_default();
                        (k, v)
                    })
                    .collect();
            }
        }
        c::card_tinted(ui, pal, pal.surface, pal.edge, |ui| {
            c::section_label(ui, pal, nod("local.add_title"));
            c::muted_caption(ui, pal, nod("local.kind"));
            if let Some(picked) = kind_selector_row(ui, pal, snap, st.local_kind_idx)
                && picked != st.local_kind_idx
            {
                st.local_kind_idx = picked;
                for (_, v) in &mut st.local_fields {
                    v.clear();
                }
                st.local_fields = protocol_field_slots(picked, snap);
                st.error.clear();
            }
            let kind_now = kind_name(snap, st.local_kind_idx);
            ui.row().gap(8.0).flex_wrap().items_center().children(|ui| {
                ui.container(Style::column().fill()).children(|ui| {
                    labeled(ui, pal, nod("local.name"), &mut st.local_name, "", false);
                });
                if kind_now != "direct" {
                    ui.container(Style::column().w(220.0)).children(|ui| {
                        labeled(
                            ui,
                            pal,
                            nod("local.server"),
                            &mut st.local_server,
                            "",
                            false,
                        );
                    });
                    ui.container(Style::column().w(140.0)).children(|ui| {
                        labeled(ui, pal, nod("local.port"), &mut st.local_port, "", false);
                    });
                }
            });
            protocol_fields(ui, pal, snap, st.local_kind_idx, &mut st.local_fields);
            if c::action(ui, nod("local.extra"), true) {
                st.local_advanced = !st.local_advanced;
            }
            if st.local_advanced {
                c::field(ui, pal, &mut st.local_extra, "", false);
                c::muted_caption(ui, pal, nod("local.extra_hint"));
            }
            ui.row().gap(8.0).children(|ui| {
                if c::primary_action(ui, nod("local.preview_add"), true) {
                    st.error.clear();
                    let name = st.local_name.trim().to_owned();
                    if name.is_empty() {
                        st.error = nod("err.node_name_empty").to_owned();
                        return;
                    }
                    let extra_val: Value = match serde_json::from_str(st.local_extra.trim()) {
                        Ok(v) => v,
                        Err(e) => {
                            st.error = format!("extra: {e}");
                            return;
                        }
                    };
                    if !extra_val.is_object() {
                        st.error = nod("ui.object_required").to_owned();
                        return;
                    }
                    let mut patch = extra_val.as_object().cloned().unwrap_or_default();
                    let specs = kind_specs(snap, st.local_kind_idx);
                    if let Err(e) = apply_field_bindings(&mut patch, &st.local_fields, &specs) {
                        st.error = e;
                        return;
                    }
                    let kind_t = kind_name(snap, st.local_kind_idx);
                    patch.insert("name".into(), json!(name));
                    patch.insert("type".into(), json!(kind_t.clone()));
                    let server = st.local_server.trim().to_owned();
                    if !server.is_empty() {
                        patch.insert("server".into(), json!(server));
                    }
                    let port = st.local_port.trim().to_owned();
                    if kind_t != "direct" && !port.is_empty() {
                        match port.parse::<u64>() {
                            Ok(n) => {
                                patch.insert("port".into(), json!(n));
                            }
                            Err(_) => {
                                st.error = format!("port: {}", nod("ui.number_invalid"));
                                return;
                            }
                        }
                    }
                    if kind_t == "direct" {
                        patch.remove("server");
                        patch.remove("port");
                    }
                    st.pending_node = format!(
                        "{} · {}",
                        patch
                            .get("name")
                            .and_then(Value::as_str)
                            .unwrap_or_default(),
                        kind_t
                    );
                    send_preview(st, "local_add", active_id, revision, json!({"node": patch}));
                }
            });
        });
        // Local rules editor.
        let kinds = clashlite::features::nodes::localnode::RULE_KINDS;
        c::card_tinted(ui, pal, pal.surface, pal.edge, |ui| {
            c::section_label(
                ui,
                pal,
                &format!(
                    "{} ({})",
                    nod("local.rules_title"),
                    get_arr(active, "rules").len()
                ),
            );
            c::muted_caption(ui, pal, nod("local.rules_hint"));
            if st.rules_advanced {
                c::multiline_field(ui, pal, &mut st.rules_text, "", 6, true);
                c::muted_caption(ui, pal, nod("local.rules_advanced_hint"));
            } else {
                if st.rules.is_empty() {
                    c::muted_caption(ui, pal, nod("local.rules_empty"));
                }
                let mut remove_idx: Option<usize> = None;
                for (i, (kind_idx, value, target)) in st.rules.iter_mut().enumerate() {
                    ui.row().gap(8.0).flex_wrap().items_center().children(|ui| {
                        ui.column().gap(4.0).children(|ui| {
                            c::muted_caption(ui, pal, nod("local.rule_type"));
                            let mut sel = *kind_idx;
                            let opts: Vec<(usize, String)> = kinds
                                .iter()
                                .enumerate()
                                .map(|(j, k)| (j, (*k).to_owned()))
                                .collect();
                            if c::dropdown(ui, pal, nod("local.rule_type"), &mut sel, &opts) {
                                *kind_idx = sel;
                            }
                        });
                        ui.container(Style::column().fill()).children(|ui| {
                            labeled(ui, pal, nod("local.rule_value"), value, "", false);
                        });
                        ui.container(Style::column().fill()).children(|ui| {
                            labeled(ui, pal, nod("local.rule_target"), target, "", false);
                        });
                        if c::compact(ui, nod("local.remove_rule"), true) {
                            remove_idx = Some(i);
                        }
                    });
                }
                if let Some(i) = remove_idx
                    && i < st.rules.len()
                {
                    st.rules.remove(i);
                }
                c::muted_caption(ui, pal, nod("local.rules_target_hint"));
            }
            ui.row().gap(8.0).flex_wrap().items_center().children(|ui| {
                if !st.rules_advanced && c::compact(ui, nod("local.add_rule"), true) {
                    let domain_idx = kinds.iter().position(|k| *k == "DOMAIN").unwrap_or(0);
                    st.rules.push((domain_idx, String::new(), String::new()));
                }
                if c::compact(
                    ui,
                    if st.rules_advanced {
                        nod("local.structured_rules")
                    } else {
                        nod("local.advanced_rules")
                    },
                    true,
                ) {
                    if !st.rules_advanced {
                        st.rules_text = serde_json::to_string_pretty(&rules_value(&st.rules))
                            .unwrap_or_else(|_| "[]".into());
                        st.rules_advanced = true;
                        st.error.clear();
                    } else {
                        match serde_json::from_str::<Value>(st.rules_text.trim())
                            .ok()
                            .and_then(|v| {
                                v.as_array().and_then(|items| {
                                    let mut drafts = Vec::new();
                                    for item in items {
                                        let k = item.get("kind")?.as_str()?;
                                        let t = item.get("target")?.as_str()?;
                                        let val = item
                                            .get("value")
                                            .and_then(Value::as_str)
                                            .unwrap_or_default()
                                            .to_owned();
                                        drafts.push((
                                            kinds.iter().position(|x| *x == k).unwrap_or(0),
                                            val,
                                            t.to_owned(),
                                        ));
                                    }
                                    Some(drafts)
                                })
                            }) {
                            Some(drafts) => {
                                st.rules = drafts;
                                st.rules_advanced = false;
                                st.error.clear();
                            }
                            None => {
                                st.error = nod("local.rules_json_invalid").to_owned();
                            }
                        }
                    }
                }
                if c::compact(ui, nod("local.load_rules"), true) {
                    let fresh = clashlite::features::nodes::snapshot();
                    let fresh_active = get_arr(&fresh, "profiles")
                        .iter()
                        .find(|p| get_str(p, "profile_id") == active_id)
                        .cloned()
                        .unwrap_or(Value::Null);
                    let source = fresh_active
                        .get("rules_editable")
                        .filter(|v| !v.is_null())
                        .or_else(|| fresh_active.get("rules"))
                        .cloned()
                        .unwrap_or(Value::Null);
                    let mut drafts: Vec<(usize, String, String)> = Vec::new();
                    if let Some(items) = source.as_array() {
                        for item in items {
                            let k = get_str(item, "kind");
                            drafts.push((
                                kinds.iter().position(|x| *x == k).unwrap_or(0),
                                get_str(item, "value"),
                                get_str(item, "target"),
                            ));
                        }
                    }
                    st.rules_text = serde_json::to_string_pretty(&rules_value(&drafts))
                        .unwrap_or_else(|_| "[]".into());
                    st.rules = drafts;
                    st.error.clear();
                }
                if c::primary_action(ui, nod("local.preview_rules"), true) {
                    st.error.clear();
                    let rules_val = if st.rules_advanced {
                        match serde_json::from_str::<Value>(st.rules_text.trim()) {
                            Ok(v) if v.is_array() => v,
                            Ok(_) => {
                                st.error = nod("ui.array_required").to_owned();
                                return;
                            }
                            Err(e) => {
                                st.error = format!("rules: {e}");
                                return;
                            }
                        }
                    } else {
                        rules_value(&st.rules)
                    };
                    send_preview(
                        st,
                        "rules_save",
                        active_id,
                        revision,
                        json!({"rules": rules_val}),
                    );
                }
            });
        });
    }

    fn render_history(ui: &mut Ui<'_>, pal: &Palette, snap: &Value, active: &Value) {
        ui.text(nod("ui.tab_history").to_owned())
            .text_size(tokens::TEXT_TITLE)
            .font_weight(crate::ui_cpui::theme::weight_semibold())
            .text_color(pal.ink);
        let vs = |v: Option<&Value>| -> String { v.map(Value::to_string).unwrap_or_default() };
        c::card_tinted(ui, pal, pal.surface, pal.edge, |ui| {
            for (label_key, value) in [
                ("ui.status_schema", vs(snap.get("schema_version"))),
                ("ui.status_initialized", vs(snap.get("initialized"))),
                ("ui.status_load_error", vs(snap.get("load_error"))),
                ("ui.status_persist_error", vs(snap.get("persist_error"))),
                ("ui.status_profile", get_str(active, "profile_id")),
                ("ui.status_origin", get_str(active, "origin")),
                ("ui.status_stage", get_str(active, "stage")),
                (
                    "ui.status_source_revision",
                    vs(active.get("source_revision")),
                ),
                (
                    "ui.status_module_revision",
                    vs(active.get("module_revision")),
                ),
                ("ui.status_source_digest", get_str(active, "source_digest")),
                (
                    "ui.status_composed_digest",
                    get_str(active, "composed_digest"),
                ),
                (
                    "ui.status_delay_count",
                    vs(active.get("delay_results_count")),
                ),
            ] {
                ui.row().gap(8.0).flex_wrap().items_center().children(|ui| {
                    ui.container(Style::column().w(200.0)).children(|ui| {
                        c::muted_caption(ui, pal, nod(label_key));
                    });
                    ui.text(value)
                        .text_size(tokens::TEXT_SMALL)
                        .text_color(pal.ink);
                });
            }
        });
        let providers: Vec<Value> = get_arr(active, "providers")
            .iter()
            .filter(|v| v.is_object())
            .cloned()
            .collect();
        if !providers.is_empty() {
            c::section_label(ui, pal, nod("ui.providers"));
            for provider in providers.iter().take(50) {
                ui.row().gap(8.0).flex_wrap().items_center().children(|ui| {
                    ui.text(get_str(provider, "name"))
                        .font_weight(crate::ui_cpui::theme::weight_semibold())
                        .text_color(pal.ink);
                    c::tag(ui, pal, &get_str(provider, "status"), pal.muted);
                    c::muted_caption(
                        ui,
                        pal,
                        &format!(
                            "{}: {}",
                            nod("ui.provider_nodes"),
                            get_u64(provider, "node_count")
                        ),
                    );
                });
            }
        }
        if let Some(unmanaged) = snap.get("unmanaged_groups").and_then(Value::as_array) {
            c::section_label(
                ui,
                pal,
                &format!("{} ({})", nod("ui.unmanaged_groups"), unmanaged.len()),
            );
            for group in unmanaged {
                let members = group
                    .get("members")
                    .and_then(Value::as_array)
                    .map(|a| {
                        a.iter()
                            .filter_map(Value::as_str)
                            .collect::<Vec<_>>()
                            .join(", ")
                    })
                    .unwrap_or_default();
                ui.text(format!("{}: {members}", get_str(group, "name")))
                    .text_size(tokens::TEXT_SMALL)
                    .text_color(pal.muted);
            }
        }
        if let Some(caps) = snap.get("capabilities") {
            c::muted_caption(ui, pal, &format!("{} {caps}", nod("ui.capabilities")));
        }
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
    dv_saved_rev: u64,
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
            dv_keep: "10".into(),
            dv_seeded: false,
            dv_saved_rev: 0,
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
        let snap = clashlite::features::migration::snapshot();
        let revision = get_u64(&snap, "revision");
        let busy = get_bool(&snap, "busy") || app.status.library.busy;
        let mut st = with_state(|s| s.migration.clone());
        // NSH native.rs: a new fingerprint resets only the selection +
        // confirm state; the typed path is never rewritten from the snap.
        let source = snap.get("source").cloned().unwrap_or(Value::Null);
        let fingerprint = get_str(&source, "fingerprint");
        if fingerprint != st.fingerprint_seen {
            st.fingerprint_seen = fingerprint;
            st.excluded.clear();
            st.active_choice = None;
            st.confirm_apply = false;
        }
        // A failed save keeps the revision unchanged, so the password draft
        // stays available for correction (NSH native.rs:144-156).
        let saved_rev = get_u64(&snap, "webdav_saved_rev");
        if saved_rev > st.dv_saved_rev {
            st.dv_saved_rev = saved_rev;
            st.dv_password.clear();
            st.confirm_webdav_clear = false;
            st.confirm_restore.clear();
        }
        // File-picker results (this frame).
        if let Some(picked) = ui
            .file_dialog_result("migration-source-file")
            .and_then(|paths| paths.first())
            .map(|p| p.to_string_lossy().into_owned())
        {
            st.path = picked;
            st.confirm_apply = false;
            send_feature(
                "migration",
                "scan",
                None,
                revision,
                json!({"path": st.path}),
            );
        }
        if let Some(picked) = ui
            .file_dialog_result("migration-source-folder")
            .and_then(|paths| paths.first())
            .map(|p| p.to_string_lossy().into_owned())
        {
            st.path = picked;
            st.confirm_apply = false;
            send_feature(
                "migration",
                "scan",
                None,
                revision,
                json!({"path": st.path}),
            );
        }
        let panels = [mig("ui.heading"), mig("ui.webdav_title")];
        c::segmented_bar(ui, pal, mig("ui.heading"), &mut st.panel, &panels);
        // Feedback banner directly under the sub-tabs (NSH native.rs:174-185):
        // error wins over notice, one card only.
        let banner_err = get_str(&snap, "error");
        let banner_notice = get_str(&snap, "notice");
        if !banner_err.is_empty() {
            c::card(ui, pal, |ui| {
                ui.text(banner_err)
                    .text_size(tokens::TEXT_CAPTION)
                    .text_color(pal.warn);
            });
        } else if !banner_notice.is_empty() {
            c::card(ui, pal, |ui| {
                hint(ui, pal, &banner_notice);
            });
        }
        if st.panel == 1 {
            render_webdav(ui, pal, &mut st, &snap, revision, busy);
            with_state(|s| s.migration = st);
            return;
        }
        let profiles: Vec<Value> = get_arr(&snap, "profiles").to_vec();
        let has_prefs = get_bool(&snap, "has_prefs");
        let has_dns = get_bool(&snap, "has_dns");
        c::card(ui, pal, |ui| {
            hint(ui, pal, mig("ui.intro"));
            c::field(ui, pal, &mut st.path, mig("ui.path_hint"), false);
            ui.row().gap(8.0).flex_wrap().items_center().children(|ui| {
                if c::primary_action(ui, mig("ui.pick_source"), !busy) {
                    ui.show_file_dialog(
                        "migration-source-file",
                        FileDialog::open_file().title(mig("ui.pick_source_title").to_owned()),
                    );
                }
                if c::action(ui, mig("ui.pick_source_folder"), !busy) {
                    ui.show_file_dialog(
                        "migration-source-folder",
                        FileDialog::open_folder()
                            .title(mig("ui.pick_source_folder_title").to_owned()),
                    );
                }
                if c::action(ui, mig("ui.load"), !busy && !st.path.trim().is_empty()) {
                    st.confirm_apply = false;
                    send_feature(
                        "migration",
                        "scan",
                        None,
                        revision,
                        json!({"path": st.path.trim()}),
                    );
                }
                if c::action(ui, mig("ui.clear_plan"), !busy) {
                    st.path.clear();
                    st.confirm_apply = false;
                    send_feature("migration", "clear", None, revision, json!({}));
                }
            });
            if !source.is_null() {
                hint(
                    ui,
                    pal,
                    &format!(
                        "{} · +{} / !{}",
                        get_str(&source, "format"),
                        get_u64(&snap, "valid_count"),
                        get_u64(&snap, "invalid_count")
                    ),
                );
                let mut source_active_count = 0usize;
                for p in &profiles {
                    if get_bool(p, "valid")
                        && !st.excluded.contains(&get_str(p, "stable"))
                        && get_bool(p, "active")
                    {
                        source_active_count += 1;
                    }
                }
                for p in profiles.iter().take(20) {
                    let stable = get_str(p, "stable");
                    let name = get_str(p, "name");
                    let valid = get_bool(p, "valid");
                    if !valid {
                        c::muted_caption(ui, pal, &format!("[SKIP] {name}"));
                        continue;
                    }
                    let included = !st.excluded.contains(&stable);
                    let is_active = match st.active_choice.as_deref() {
                        Some("") => false,
                        Some(c) => included && c == stable,
                        None => included && get_bool(p, "active"),
                    };
                    ui.row().gap(8.0).flex_wrap().items_center().children(|ui| {
                        let toggle = if included {
                            mig("ui.include_item")
                        } else {
                            mig("ui.skip_item")
                        };
                        if c::compact(ui, toggle, !busy) {
                            st.confirm_apply = false;
                            if included {
                                st.excluded.push(stable.clone());
                                if st.active_choice.as_deref() == Some(stable.as_str()) {
                                    st.active_choice = Some(String::new());
                                }
                            } else {
                                st.excluded.retain(|s| s != &stable);
                            }
                        }
                        c::muted_caption(
                            ui,
                            pal,
                            &if is_active {
                                format!("{name} · {}", mig("ui.active_tag"))
                            } else {
                                name.clone()
                            },
                        );
                        if included && (source_active_count > 1 || st.active_choice.is_some()) {
                            let set_label = if is_active {
                                mig("ui.active_tag")
                            } else {
                                mig("ui.select_active")
                            };
                            if c::compact(ui, set_label, !busy && !is_active) {
                                st.confirm_apply = false;
                                st.active_choice = Some(stable.clone());
                            }
                        }
                    });
                }
                if source_active_count > 1 || st.active_choice.is_some() {
                    ui.row().gap(8.0).flex_wrap().items_center().children(|ui| {
                        if source_active_count > 1 && st.active_choice.is_none() {
                            ui.text(mig("diag.multiple_active").to_owned())
                                .text_size(tokens::TEXT_CAPTION)
                                .text_color(pal.warn);
                        }
                        if c::compact(
                            ui,
                            mig("ui.active_none"),
                            !busy && st.active_choice.as_deref() != Some(""),
                        ) {
                            st.confirm_apply = false;
                            st.active_choice = Some(String::new());
                        }
                    });
                }
                let selected_param: Option<Vec<String>> = if st.excluded.is_empty() {
                    None
                } else {
                    Some(selection(&st, &profiles))
                };
                let active_param = st.active_choice.clone();
                if has_prefs
                    && c::switch_tile(ui, pal, mig("item.prefs"), "", &mut st.include_prefs, !busy)
                {
                    st.confirm_apply = false;
                }
                if has_dns
                    && c::switch_tile(ui, pal, mig("item.dns"), "", &mut st.include_dns, !busy)
                {
                    st.confirm_apply = false;
                }
                let matches_source = get_str(&snap, "source_path") == st.path;
                if c::primary_action(ui, mig("ui.preview"), !busy && matches_source) {
                    st.confirm_apply = false;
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
                    let plan_selected: Option<Vec<String>> = plan
                        .get("selected_candidates")
                        .and_then(Value::as_array)
                        .map(|arr| {
                            arr.iter()
                                .filter_map(Value::as_str)
                                .map(str::to_owned)
                                .collect()
                        });
                    let plan_active = plan
                        .get("active_candidate")
                        .and_then(Value::as_str)
                        .map(str::to_owned);
                    let matches_flags = plan.get("include_prefs").and_then(Value::as_bool)
                        == Some(st.include_prefs)
                        && plan.get("include_dns").and_then(Value::as_bool) == Some(st.include_dns)
                        && plan_selected == selected_param
                        && plan_active == active_param;
                    if !matches_flags || !matches_source {
                        hint(ui, pal, mig("ui.plan_stale"));
                    } else {
                        let token = get_u64(&plan, "token");
                        let duplicate_names = get_u64(&summary, "duplicate_names");
                        c::card(ui, pal, |ui| {
                            heading(ui, pal, mig("ui.plan_title"));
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
                            let skipped = get_u64(&summary, "skipped_invalid");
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
                            if duplicate_names > 0 {
                                ui.text(mig("ui.plan_duplicate_names").to_owned())
                                    .text_size(tokens::TEXT_CAPTION)
                                    .text_color(pal.warn);
                            }
                            if get_bool(&summary, "active_conflict") {
                                ui.text(mig("ui.plan_active_conflict").to_owned())
                                    .text_size(tokens::TEXT_CAPTION)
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
                                !busy,
                            );
                            let can_apply = !busy && st.confirm_apply && duplicate_names == 0;
                            if c::primary_action(ui, mig("ui.apply"), can_apply) {
                                st.confirm_apply = false;
                                let mut payload = json!({
                                    "token": token,
                                    "confirm": true,
                                    "include_prefs": st.include_prefs,
                                    "include_dns": st.include_dns,
                                });
                                if let Some(sel) = &selected_param {
                                    payload["selected_candidates"] = json!(sel);
                                }
                                if let Some(act) = &active_param {
                                    payload["active_candidate"] = json!(act);
                                }
                                send_feature("migration", "apply_native", None, revision, payload);
                            }
                        });
                    }
                }
            }
        });
        // Restore point (undo).
        let undo = snap.get("undo").cloned().unwrap_or(Value::Null);
        if !undo.is_null() {
            c::card(ui, pal, |ui| {
                heading(ui, pal, mig("ui.restore_points_title"));
                hint(ui, pal, mig("ui.last_apply"));
                if get_bool(&undo, "interrupted") {
                    hint(ui, pal, mig("ui.undo_interrupted"));
                }
                c::switch_tile(
                    ui,
                    pal,
                    mig("ui.undo_confirm"),
                    "",
                    &mut st.confirm_undo,
                    !busy,
                );
                if c::primary_action(ui, mig("ui.undo"), !busy && st.confirm_undo) {
                    st.confirm_undo = false;
                    send_feature(
                        "migration",
                        "undo_native",
                        None,
                        revision,
                        json!({"id": get_u64(&undo, "id")}),
                    );
                }
                c::switch_tile(
                    ui,
                    pal,
                    mig("ui.discard_confirm"),
                    "",
                    &mut st.confirm_discard,
                    !busy,
                );
                if c::danger_action(
                    ui,
                    mig("ui.discard_restore_point"),
                    !busy && st.confirm_discard,
                ) {
                    st.confirm_discard = false;
                    send_feature(
                        "migration",
                        "discard_undo",
                        None,
                        revision,
                        json!({"id": get_u64(&undo, "id")}),
                    );
                }
            });
        }
        with_state(|s| s.migration = st);
    }

    fn render_webdav(
        ui: &mut Ui<'_>,
        pal: &Palette,
        st: &mut MigrationState,
        snap: &Value,
        revision: u64,
        busy: bool,
    ) {
        if !st.dv_seeded {
            if let Some(wd) = snap.get("webdav").filter(|v| v.is_object()) {
                st.dv_endpoint = get_str(wd, "endpoint");
                st.dv_user = get_str(wd, "username");
                let remote = get_str(wd, "remote");
                st.dv_remote = if remote.is_empty() {
                    "clash-lite".into()
                } else {
                    remote
                };
                st.dv_keep = wd
                    .get("keep")
                    .and_then(Value::as_u64)
                    .unwrap_or(10)
                    .to_string();
            }
            st.dv_seeded = true;
        }
        let webdav = snap.get("webdav").cloned().unwrap_or(Value::Null);
        let has_dav = webdav.is_object();
        let has_password = get_bool(&webdav, "has_password");
        c::card(ui, pal, |ui| {
            heading(ui, pal, mig("ui.webdav_title"));
            hint(ui, pal, mig("ui.remote_hint"));
            hint(ui, pal, mig("ui.webdav_endpoint"));
            c::field(
                ui,
                pal,
                &mut st.dv_endpoint,
                "https://example.invalid/dav",
                false,
            );
            hint(ui, pal, mig("ui.webdav_user"));
            c::field(ui, pal, &mut st.dv_user, mig("ui.placeholder_user"), false);
            hint(ui, pal, mig("ui.webdav_password"));
            hint(
                ui,
                pal,
                if has_password {
                    mig("ui.webdav_password_saved")
                } else {
                    mig("ui.webdav_password_none")
                },
            );
            c::masked_field(ui, pal, &mut st.dv_password, mig("ui.placeholder_password"));
            hint(ui, pal, mig("ui.webdav_remote"));
            c::field(ui, pal, &mut st.dv_remote, "clash-lite", false);
            hint(ui, pal, mig("ui.webdav_keep"));
            c::field(ui, pal, &mut st.dv_keep, "10", false);
            c::switch_tile(
                ui,
                pal,
                mig("ui.export_links"),
                "",
                &mut st.include_links,
                !busy,
            );
            ui.row().gap(8.0).flex_wrap().items_center().children(|ui| {
                if c::primary_action(ui, mig("ui.webdav_save"), !busy) {
                    let keep: u64 = st.dv_keep.trim().parse().unwrap_or(10);
                    send_feature(
                        "migration",
                        "webdav_save",
                        None,
                        revision,
                        json!({
                            "endpoint": st.dv_endpoint,
                            "username": st.dv_user,
                            "password": st.dv_password,
                            "remote": st.dv_remote,
                            "keep": keep
                        }),
                    );
                }
                if c::action(ui, mig("ui.webdav_test"), !busy && has_dav && has_password) {
                    send_feature("migration", "webdav_test", None, revision, json!({}));
                }
                if c::action(
                    ui,
                    mig("ui.webdav_backup"),
                    !busy && has_dav && has_password,
                ) {
                    send_feature(
                        "migration",
                        "webdav_upload",
                        None,
                        revision,
                        json!({"include_links": st.include_links}),
                    );
                }
                if c::action(ui, mig("ui.webdav_list"), !busy && has_dav && has_password) {
                    send_feature("migration", "webdav_list", None, revision, json!({}));
                }
                if c::action(ui, mig("ui.webdav_clear_password"), !busy && has_password) {
                    st.confirm_webdav_clear = false;
                    send_feature(
                        "migration",
                        "webdav_forget_password",
                        None,
                        revision,
                        json!({}),
                    );
                }
                if st.confirm_webdav_clear && has_dav {
                    hint(ui, pal, mig("ui.webdav_remove_confirm"));
                    if c::action(ui, mig("ui.cancel_action"), true) {
                        st.confirm_webdav_clear = false;
                    }
                    if c::danger_action(ui, mig("ui.webdav_remove_do"), !busy) {
                        st.confirm_webdav_clear = false;
                        send_feature("migration", "webdav_clear", None, revision, json!({}));
                    }
                } else if c::danger_action(ui, mig("ui.webdav_remove"), !busy && has_dav) {
                    st.confirm_webdav_clear = true;
                }
            });
            for v in get_arr(snap, "webdav_versions").iter().take(15) {
                let name = get_str(v, "name");
                if name.is_empty() {
                    continue;
                }
                ui.row().gap(8.0).flex_wrap().items_center().children(|ui| {
                    c::muted_caption(ui, pal, &name);
                    if st.confirm_restore == name {
                        hint(ui, pal, mig("ui.webdav_restore_confirm"));
                        if c::action(ui, mig("ui.cancel_action"), true) {
                            st.confirm_restore.clear();
                        }
                        if c::action(ui, mig("ui.webdav_restore_do"), !busy) {
                            st.confirm_restore.clear();
                            send_feature(
                                "migration",
                                "webdav_restore",
                                None,
                                revision,
                                json!({"name": name, "confirm": true}),
                            );
                        }
                    } else if c::action(ui, mig("ui.webdav_restore"), !busy) {
                        st.confirm_restore = name.clone();
                    }
                });
            }
        });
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
        // Empty list: the 2x2 kind cards are the entry points (NSH list.rs).
        h.click(Role::Button, enh("enhance.v4.kind_rule"));
        assert!(
            h.find(Role::Button, enh("enhance.v4.check_enable"))
                .is_some()
        );
        // Empty name blocks save with the need-name message.
        h.scroll_at((600.0, 450.0), 0.0, 600.0);
        h.click(Role::Button, enh("enhance.v4.check_enable"));
        assert!(
            h.all(Role::Label)
                .iter()
                .any(|e| e.name() == Some(enh("enhance.ui.need_name")))
        );
    }

    fn network_dialog(width: u32) -> Harness<CpuiApp> {
        let mut h = harness();
        with_state(|s| {
            s.network_fixture = Some(json!({
                "initialized": true, "draft": recommended_settings(),
                "platform":{"known_interfaces":(0..64).map(|i|format!("utun{i}")).collect::<Vec<_>>()},
                "valid": true, "can": {"save":true}
            }))
        });
        open(&mut h.app, 1);
        h.resize(width as f32, 762);
        h.frame();
        h
    }

    #[test]
    fn network_interface_edit_preserves_inherited_dns_and_ipv6() {
        let mut draft = recommended_settings();
        draft["ipv6"] = Value::Null;
        let mut st = NetworkState::default();
        seed_network(&mut st, &draft);
        st.interface_text = "utun1".into();
        st.auto_detect = false;
        let mut patch = Vec::new();
        crate::ui_shared::network::diff_leaves(
            &st.seed_values,
            &network_settings(&st),
            &mut Vec::new(),
            &mut patch,
        );
        assert_eq!(patch.len(), 2);
        assert!(patch.iter().all(|p| p["path"][0] == "tun"));
    }

    #[test]
    fn network_tab_renders_dns_and_tun_sections() {
        let mut h = network_dialog(860);
        assert!(h.find(Role::Label, net("tun_mtu")).is_some());
        assert!(h.find(Role::Label, net("tun_route_exclude")).is_some());
        assert!(h.find(Role::Label, net("dns_nameserver")).is_none());
        h.click(Role::Button, net("interface_label"));
        h.frame();
        h.click(Role::Button, "utun1");
        h.frame();
        h.click(Role::Button, net("tab_dns"));
        h.frame();
        assert!(h.find(Role::Label, net("dns_nameserver")).is_some());
        assert!(h.find(Role::Label, net("tun_mtu")).is_none());
        assert!(h.find(Role::Button, net("provenance_open")).is_some());
        h.click(Role::Button, net("tab_tun"));
        h.frame();
        let settings = with_state(|s| network_settings(&s.network));
        assert_eq!(settings["tun"]["interface"], "utun1");
        assert_eq!(settings["tun"]["auto_detect_interface"], false);
    }

    #[test]
    fn network_interface_picker_esc_closes_menu_before_dialog() {
        for width in [860, 390] {
            let mut h = network_dialog(width);
            let trigger = h.find(Role::Button, net("interface_label")).unwrap().rect();
            let margin = ((width as f32 - tokens::NETWORK_DIALOG_WIDTH) / 2.).max(16.);
            assert!(trigger.x >= margin && trigger.x + trigger.w <= width as f32 - margin);
            let before = h.find(Role::Label, net("tun_dns_hijack")).unwrap().rect();
            h.click(Role::Button, net("interface_label"));
            h.frame();
            assert!(interface_picker_open());
            assert_eq!(
                before,
                h.find(Role::Label, net("tun_dns_hijack")).unwrap().rect()
            );
            h.key(cpui::Key::Escape);
            h.frame();
            assert!(!interface_picker_open());
            assert!(h.app.drafts.dialog_open("feature-network"));
            h.key(cpui::Key::Escape);
            h.frame();
            assert!(!h.app.drafts.dialog_open("feature-network"));
        }
    }

    #[test]
    fn nodes_tab_renders_six_subtabs() {
        let mut h = harness();
        h.resize(1200, 1600);
        open_tab(&mut h, clashlite::i18n::t().studio.nodes);
        // Depending on harness backend init, NSH renders either only the
        // creation form (no active profile), the not-initialized warning
        // (null snapshot), or the full header + six sub-tabs.
        let t = clashlite::i18n::t();
        let creation_button = h.find(Role::Button, t.studio.new_custom).is_some()
            || h.find(Role::Button, t.studio.copy_custom).is_some();
        if creation_button {
            assert!(h.find(Role::Label, nod("ui.title")).is_some());
            return;
        }
        if h.find(Role::RadioButton, nod("ui.tab_nodes")).is_some() {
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
            return;
        }
        assert!(
            h.find(Role::Label, nod("ui.not_initialized")).is_some(),
            "expected creation gate, six sub-tabs, or not-initialized state"
        );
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
        assert!(h.find(Role::Button, mig("ui.pick_source")).is_some());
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
