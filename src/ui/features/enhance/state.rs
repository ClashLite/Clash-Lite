//! Shared reactive state, backend dispatchers, source metadata resolution,
//! and pure helpers for the v4 Subscription Extensions UI.

use clashlite::features::common::{FeatureCommand, RequestEnvelope};
use clashlite::features::enhance::i18n::tr;
use clashlite::service::Message;
use nsh_core::prelude::*;
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

static UI_REQUEST: AtomicU64 = AtomicU64::new(1);

thread_local! {
    pub(super) static UI_SNAP: Signal<Value> = Owner::detached().run(|| signal(clashlite::features::enhance::snapshot()));
    static POLL_OWNER: Cell<Option<Owner>> = const { Cell::new(None) };
    static POLL_TIMER: Cell<bool> = const { Cell::new(false) };
    static POLL_SETTLE: RefCell<PollSettle> = RefCell::new(PollSettle::new());
    static OPEN_SOURCE: RefCell<Option<Option<(String, String)>>> = const { RefCell::new(None) };
    static ACTIVE_STATE: Cell<Option<EnhanceState>> = const { Cell::new(None) };
}

/// Poll interval while an async enhance operation is in flight or settling.
pub(super) const POLL_INTERVAL: Duration = Duration::from_millis(80);
/// Post-send settle budget: 375 ticks at 80ms (30s). Covers a script dry-run
/// (default budget 1s plus worker startup grace) and a multi-source precheck
/// (per-source chain budget 5s), then stops even if the snapshot never changes.
const SETTLE_TICKS: u32 = 375;
/// `activate` completes through the service status publish, not through an
/// enhance snapshot change, so its settle window only needs to be a safety net.
const ACTIVATE_SETTLE_TICKS: u32 = 25;

/// Bounded settle state armed by every `send`.
///
/// The service processes commands asynchronously, so the snapshot taken right
/// after `send` usually predates the reply. Polling continues at
/// `POLL_INTERVAL` while a preview is `running`/`cancelling`, or until the
/// snapshot differs from the pre-send baseline (the reply landed), or until
/// the settle budget runs out. When it returns `None` no timer is left
/// scheduled: idle panels cost nothing until the next render, `send`, or open.
#[derive(Default)]
pub(super) struct PollSettle {
    baseline: Option<Value>,
    ticks_left: u32,
}

impl PollSettle {
    pub(super) fn new() -> Self {
        Self::default()
    }

    pub(super) fn kick(&mut self, baseline: &Value, ticks: u32) {
        self.baseline = Some(baseline.clone());
        self.ticks_left = ticks;
    }

    pub(super) fn clear(&mut self) {
        self.baseline = None;
        self.ticks_left = 0;
    }

    /// Next delay after observing `fresh`, or `None` to stop scheduling.
    pub(super) fn on_snapshot(&mut self, fresh: &Value) -> Option<Duration> {
        if let Some(delay) = poll_delay(fresh) {
            return Some(delay);
        }
        let changed = self.baseline.as_ref().is_some_and(|base| base != fresh);
        if self.baseline.is_some() && !changed {
            if self.ticks_left == 0 {
                self.clear();
                return None;
            }
            self.ticks_left -= 1;
            return Some(POLL_INTERVAL);
        }
        self.clear();
        None
    }
}

pub(crate) fn open(source: Option<(String, String)>) {
    OPEN_SOURCE.with(|slot| *slot.borrow_mut() = Some(source));
}

pub(super) fn take_open_source() -> Option<(String, String)> {
    OPEN_SOURCE.with(|slot| slot.borrow_mut().take().flatten())
}

pub(super) fn register_active_state(state: EnhanceState) {
    ACTIVE_STATE.with(|slot| slot.set(Some(state)));
    cleanup(move || {
        ACTIVE_STATE.with(|slot| {
            if slot.get().is_some_and(|s| s.token == state.token) {
                slot.set(None);
            }
        });
    });
}

pub(super) fn current_active_state() -> Option<EnhanceState> {
    ACTIVE_STATE.with(Cell::get)
}

pub(super) fn snapshot() -> Value {
    UI_SNAP.with(Signal::get)
}

pub(super) fn snapshot_differs(prev: &Value, next: &Value) -> bool {
    prev != next
}

pub(super) fn refresh_ui_snapshot(fresh: Value) -> bool {
    UI_SNAP.with(|state| {
        if !snapshot_differs(&state.get_untracked(), &fresh) {
            false
        } else {
            state.set(fresh);
            true
        }
    })
}

/// `Some(POLL_INTERVAL)` only while a preview runs in the background
/// (`running`/`cancelling`); `None` when idle. `preview` is the only
/// snapshot field with an in-flight state: dry-runs and prechecks are
/// synchronous on the service side and surface only as a changed
/// `last_dry_run`/`last_precheck`, which the post-send settle window waits for.
pub(super) fn poll_delay(snap: &Value) -> Option<Duration> {
    match snap["preview"]["status"].as_str() {
        Some("running" | "cancelling") => Some(POLL_INTERVAL),
        _ => None,
    }
}

#[cfg(test)]
pub(super) fn should_poll(snap: &Value) -> bool {
    poll_delay(snap).is_some()
}

fn schedule_poll(owner: Owner, delay: Duration) {
    POLL_TIMER.with(|slot| slot.set(true));
    owner.run(|| {
        set_timeout(delay, move || poll_tick(owner));
    });
}

/// Arm the bounded settle window with the pre-send snapshot as baseline and
/// make sure a timer is ticking. A no-op scheduling-wise when one already is.
fn kick_polling(baseline: &Value, ticks: u32) {
    let Some(owner) = POLL_OWNER.with(Cell::get) else {
        return;
    };
    if !owner.is_live() {
        return;
    }
    POLL_SETTLE.with(|slot| slot.borrow_mut().kick(baseline, ticks));
    if POLL_TIMER.with(Cell::get) {
        return;
    }
    schedule_poll(owner, POLL_INTERVAL);
}

fn poll_tick(owner: Owner) {
    POLL_TIMER.with(|slot| slot.set(false));
    if !owner.is_live() {
        POLL_SETTLE.with(|slot| slot.borrow_mut().clear());
        return;
    }
    let fresh = clashlite::features::enhance::snapshot();
    refresh_ui_snapshot(fresh.clone());
    if !owner.is_live() {
        POLL_SETTLE.with(|slot| slot.borrow_mut().clear());
        return;
    }
    let delay = POLL_SETTLE.with(|slot| slot.borrow_mut().on_snapshot(&fresh));
    if let Some(delay) = delay {
        schedule_poll(owner, delay);
    }
}

pub(super) fn arm_polling() {
    let owner = Owner::current();
    if !owner.is_live() {
        return;
    }
    let already_armed = POLL_OWNER.with(|slot| slot.get() == Some(owner));
    if !already_armed {
        POLL_OWNER.with(|slot| slot.set(Some(owner)));
        POLL_TIMER.with(|slot| slot.set(false));
        POLL_SETTLE.with(|slot| slot.borrow_mut().clear());
        cleanup(move || {
            POLL_OWNER.with(|slot| {
                if slot.get() == Some(owner) {
                    slot.set(None);
                    POLL_TIMER.with(|timer| timer.set(false));
                    POLL_SETTLE.with(|settle| settle.borrow_mut().clear());
                }
            });
        });
    }
    // One immediate refresh per render/open while no timer is running. The
    // tick stops scheduling again when idle, so this never self-sustains:
    // an unchanged snapshot sets no signal and renders nothing new.
    if POLL_TIMER.with(Cell::get) {
        return;
    }
    schedule_poll(owner, Duration::ZERO);
}

pub(super) fn send(action: &str, payload: Value, profile_id: Option<&str>) {
    let snap = clashlite::features::enhance::snapshot();
    let revision = snap["revision"].as_u64().unwrap_or(0);
    let id = format!("enhance-ui-{}", UI_REQUEST.fetch_add(1, Ordering::Relaxed));
    let envelope = RequestEnvelope::new(id, profile_id.map(str::to_owned), revision);
    clashlite::session::send(Message::Feature(FeatureCommand::new(
        "enhance", action, envelope, payload,
    )));
    refresh_ui_snapshot(clashlite::features::enhance::snapshot());
    // The reply lands asynchronously; keep polling briefly until it changes
    // the snapshot (or a preview reports busy), then stop. Without this a
    // dry-run/precheck result would never be picked up while idle.
    let ticks = if action == "activate" {
        ACTIVATE_SETTLE_TICKS
    } else {
        SETTLE_TICKS
    };
    kick_polling(&snap, ticks);
}

/// Active view inside the v4 single-layer modal container.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum EnhanceView {
    List,
    RuleEditor,
    NodesEditor,
    ConfigEditor,
    ScriptEditor,
    Preview,
}

/// Which logical extension flavor a list item represents in v4 UI.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DisplayKind {
    Rule,
    Nodes,
    Config,
    Script,
}

impl DisplayKind {
    pub(super) fn of_item(item: &Value) -> Self {
        match item["kind"].as_str() {
            Some("script") => Self::Script,
            Some("nodes") => Self::Nodes,
            _ => {
                if parse_rule_from_definition(&item["definition"]).is_some() {
                    Self::Rule
                } else {
                    Self::Config
                }
            }
        }
    }

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Rule => tr("enhance.v4.kind_rule"),
            Self::Nodes => tr("enhance.v4.kind_nodes"),
            Self::Config => tr("enhance.v4.kind_config"),
            Self::Script => tr("enhance.v4.kind_script"),
        }
    }
}

/// Overlay dialog shown over the current v4 view (single modal shell, no OS nested modals).
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Overlay {
    NewMenu {
        scope_global: bool,
    },
    Help(DisplayKind),
    TrustReview {
        item_id: String,
        name: String,
        scope_label: String,
        summary: String,
        digest: String,
        revoke: bool,
    },
    DeleteConfirm {
        item_id: String,
        name: String,
    },
    DiscardConfirm,
    ExecOrder,
    ManualJson,
    History {
        item_id: String,
        name: String,
    },
    RuleBatch,
    ScriptLibrary,
    ScriptDryRunConfirm,
    PrecheckAll,
    PublishConfirm {
        profile_id: String,
        name: String,
        digest: String,
    },
}

/// Formats a path string like `log-level` or `proxies[0].name` into typed JSON segments.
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
        // Handle bracket indices like `proxies[0]`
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

pub(super) fn format_path_json(path: &Value) -> String {
    let Some(arr) = path.as_array() else {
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

pub(super) const RULE_TYPES: &[&str] = &[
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

pub(super) fn rule_type_label(ty: &str) -> &'static str {
    match ty {
        "DOMAIN" => tr("enhance.v4.rule_type_domain"),
        "DOMAIN-KEYWORD" => tr("enhance.v4.rule_type_keyword"),
        "IP-CIDR" => tr("enhance.v4.rule_type_cidr"),
        "IP-CIDR6" => tr("enhance.v4.rule_type_cidr6"),
        "PROCESS-NAME" => tr("enhance.v4.rule_type_process"),
        "GEOIP" => tr("enhance.v4.rule_type_geoip"),
        "GEOSITE" => tr("enhance.v4.rule_type_geosite"),
        "RULE-SET" => tr("enhance.v4.rule_type_ruleset"),
        _ => tr("enhance.v4.rule_type_suffix"),
    }
}

pub(super) fn rule_line(rule_type: &str, value: &str, target: &str, no_resolve: bool) -> String {
    let mut line = format!("{rule_type},{},{}", value.trim(), target.trim());
    if no_resolve && matches!(rule_type, "IP-CIDR" | "IP-CIDR6" | "GEOIP" | "RULE-SET") {
        line.push_str(",no-resolve");
    }
    line
}

pub(super) fn suggest_rule_name(rule_type: &str, value: &str, target_kind: &str) -> String {
    let val = value.trim();
    if val.is_empty() {
        return tr("enhance.v4.kind_rule").to_owned();
    }
    let suffix = match target_kind {
        "direct" => tr("enhance.v4.target_direct"),
        "reject" => tr("enhance.v4.target_reject"),
        _ => tr("enhance.v4.target_group"),
    };
    let short = if rule_type == "PROCESS-NAME" {
        val
    } else {
        val.split('/').next().unwrap_or(val)
    };
    format!("{short} {suffix}")
}

/// Parses a single-rule `Kind::Merge` definition back into structured rule editor fields.
/// Returns `(rule_type, value, target, no_resolve, position)` where position is `"top"|"bottom"|"delete"`.
pub(super) fn parse_rule_from_definition(
    def: &Value,
) -> Option<(String, String, String, bool, String)> {
    let ops = def.get("ops")?.as_array()?;
    if ops.len() != 1 {
        return None;
    }
    let op = ops[0].as_object()?;
    let op_name = op.get("op")?.as_str()?;
    let path = op.get("path")?.as_array()?;
    if path.first().and_then(Value::as_str) != Some("rules") {
        return None;
    }
    if op_name == "delete" && path.len() == 2 {
        return Some((
            "DOMAIN-SUFFIX".into(),
            String::new(),
            "DIRECT".into(),
            false,
            "delete".into(),
        ));
    }
    if !matches!(op_name, "prepend" | "append") || path.len() != 1 {
        return None;
    }
    let arr = op.get("value")?.as_array()?;
    if arr.len() != 1 {
        return None;
    }
    let rule = arr[0].as_str()?;
    let parts: Vec<&str> = rule.split(',').map(str::trim).collect();
    if parts.len() < 3 || !RULE_TYPES.contains(&parts[0]) {
        return None;
    }
    let no_resolve = parts
        .get(3)
        .is_some_and(|p| p.eq_ignore_ascii_case("no-resolve"));
    let pos = if op_name == "append" { "bottom" } else { "top" };
    Some((
        parts[0].to_owned(),
        parts[1].to_owned(),
        parts[2].to_owned(),
        no_resolve,
        pos.to_owned(),
    ))
}

pub(super) fn build_rule_definition(
    rule_type: &str,
    value: &str,
    target: &str,
    no_resolve: bool,
    position: &str,
) -> Value {
    let line = rule_line(rule_type, value, target, no_resolve);
    if position == "delete" {
        json!({
            "format": 1,
            "ops": [{"op": "delete", "path": ["rules", 0]}]
        })
    } else {
        let op = if position == "bottom" {
            "append"
        } else {
            "prepend"
        };
        json!({
            "format": 1,
            "ops": [{"op": op, "path": ["rules"], "value": [line]}]
        })
    }
}

pub(super) fn item_brief(item: &Value) -> String {
    match DisplayKind::of_item(item) {
        DisplayKind::Rule => {
            if let Some((_, val, target, _, _)) = parse_rule_from_definition(&item["definition"]) {
                let target_label = match target.as_str() {
                    "DIRECT" => tr("enhance.v4.target_direct"),
                    "REJECT" => tr("enhance.v4.target_reject"),
                    other => other,
                };
                format!("{val} → {target_label}")
            } else {
                tr("enhance.v4.kind_rule").to_owned()
            }
        }
        DisplayKind::Nodes => {
            let def = &item["definition"];
            match def["op"].as_str() {
                Some("delete") => {
                    let count = def["names"].as_array().map_or(0, Vec::len);
                    format!("{} {count}", tr("enhance.v4.nodes_remove_tag"))
                }
                Some("dynamic") => {
                    let pat = def["pattern"].as_str().unwrap_or("");
                    let rep = def["replacement"].as_str().unwrap_or("");
                    if pat.is_empty() {
                        tr("enhance.v4.nodes_mode_dynamic").to_owned()
                    } else {
                        format!("{pat} → {rep}")
                    }
                }
                _ => {
                    if let Some(map) = def["rename"].as_object()
                        && let Some((k, v)) = map.iter().next()
                    {
                        format!("{k} → {}", v.as_str().unwrap_or(""))
                    } else {
                        tr("enhance.v4.kind_nodes").to_owned()
                    }
                }
            }
        }
        DisplayKind::Config => {
            if let Some(ops) = item["definition"]["ops"].as_array()
                && let Some(first) = ops.first()
            {
                let op = first["op"].as_str().unwrap_or("replace");
                let path = format_path_json(&first["path"]);
                let op_label = match op {
                    "merge" => tr("enhance.v4.config_op_merge"),
                    "delete" => tr("enhance.v4.config_op_delete"),
                    "prepend" => tr("enhance.v4.config_op_prepend"),
                    "append" => tr("enhance.v4.config_op_append"),
                    _ => tr("enhance.v4.config_op_replace"),
                };
                if path.is_empty() {
                    op_label.to_owned()
                } else {
                    format!("{op_label} {path}")
                }
            } else {
                "JSON".to_owned()
            }
        }
        DisplayKind::Script => "JavaScript".to_owned(),
    }
}

pub(super) const SCRIPT_TEMPLATES: &[(&str, &str)] = &[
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

/// Resolves normal (non-enhanced) subscriptions as `(id, name, active)` tuples.
pub(super) fn normal_sources() -> Vec<(String, String, bool)> {
    clashlite::session::status()
        .library
        .cards
        .iter()
        .filter(|c| {
            !c.draft
                .as_ref()
                .is_some_and(|(key, _)| key.starts_with("enhanced:"))
        })
        .map(|c| (c.id.to_string(), c.name.clone(), c.active))
        .collect()
}

/// If the currently active subscription is an enhanced copy, returns its original source ID.
pub(super) fn active_source_id() -> Option<String> {
    let s = clashlite::session::status();
    if let Some(c) = s.library.cards.iter().find(|c| c.active) {
        if let Some((key, _)) = &c.draft
            && let Some(orig) = key.strip_prefix("enhanced:")
        {
            return Some(orig.strip_prefix("native-").unwrap_or(orig).to_owned());
        }
        return Some(c.id.to_string());
    }
    normal_sources().first().map(|(id, _, _)| id.clone())
}

pub(super) fn source_name(id: &str) -> String {
    if id.is_empty() {
        return tr("enhance.v4.scope_global").to_owned();
    }
    normal_sources()
        .into_iter()
        .find(|(cid, _, _)| cid == id)
        .map(|(_, name, _)| name)
        .unwrap_or_else(|| format!("#{id}"))
}

pub(super) fn preview_target_profile(selected_source: &str) -> Option<String> {
    if !selected_source.is_empty() {
        return Some(format!("native-{selected_source}"));
    }
    active_source_id().map(|id| format!("native-{id}"))
}

pub(super) fn source_nodes_list(source_id: &str) -> Vec<String> {
    let pid = if source_id.is_empty() {
        active_source_id().map(|id| format!("native-{id}"))
    } else {
        Some(format!("native-{source_id}"))
    };
    let Some(pid) = pid else {
        return Vec::new();
    };
    let meta = clashlite::features::enhance::source_meta(&pid);
    meta["nodes"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

pub(super) fn source_groups_list(source_id: &str) -> Vec<String> {
    let pid = if source_id.is_empty() {
        active_source_id().map(|id| format!("native-{id}"))
    } else {
        Some(format!("native-{source_id}"))
    };
    let Some(pid) = pid else {
        return Vec::new();
    };
    let meta = clashlite::features::enhance::source_meta(&pid);
    meta["groups"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

pub(super) fn source_rules_list(source_id: &str) -> (Vec<String>, bool) {
    let pid = if source_id.is_empty() {
        active_source_id().map(|id| format!("native-{id}"))
    } else {
        Some(format!("native-{source_id}"))
    };
    let Some(pid) = pid else {
        return (Vec::new(), false);
    };
    let meta = clashlite::features::enhance::source_meta(&pid);
    let rules = meta["rules"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    let has_fallback = meta["has_fallback_rule"].as_bool().unwrap_or(false);
    (rules, has_fallback)
}

pub(super) fn preview_belongs(pending: &Value, target: Option<&str>) -> bool {
    !pending.is_null() && target.is_some_and(|t| pending["profile_id"].as_str() == Some(t))
}

pub(super) fn applied_belongs(applied: &Value, target: Option<&str>) -> bool {
    !applied.is_null()
        && target.is_some_and(|t| applied["enhanced"]["profile_id"].as_str() == Some(t))
}

pub(super) fn preview_current(pending: &Value, revision: u64) -> bool {
    pending["base_revision"].as_u64() == Some(revision)
}

pub(super) fn draft_is_published(
    draft: &Option<(String, String)>,
    key: &str,
    digest: &str,
) -> bool {
    draft
        .as_ref()
        .is_some_and(|(dk, dd)| dk == key && dd == digest)
}

pub(super) fn diagnostic_text(d: &Value) -> String {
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
        format!("{message}{line}")
    } else {
        format!("{message}{line} · {path}")
    }
}

pub(super) fn clipped(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        text.to_owned()
    } else {
        format!("{}…", text.chars().take(max).collect::<String>())
    }
}

pub(super) fn active_chain_items(snap: &Value, source_id: &str) -> Vec<Value> {
    let items = snap["items"].as_array().cloned().unwrap_or_default();
    let target = if source_id.is_empty() {
        active_source_id().map(|id| format!("native-{id}"))
    } else {
        Some(format!("native-{source_id}"))
    };
    let mut global_items = Vec::new();
    let mut profile_items = Vec::new();
    for it in items {
        if !it["enabled"].as_bool().unwrap_or(false) || !it["trusted"].as_bool().unwrap_or(false) {
            continue;
        }
        match it["scope"].as_str() {
            Some("global") => global_items.push(it),
            Some("profile")
                if target
                    .as_deref()
                    .is_some_and(|t| it["profile_id"].as_str() == Some(t)) =>
            {
                profile_items.push(it);
            }
            _ => {}
        }
    }
    global_items.extend(profile_items);
    global_items
}

/// Complete reactive state container for the v4 Subscription Extensions panel.
#[derive(Clone, Copy)]
pub(super) struct EnhanceState {
    pub(super) token: u64,
    pub(super) view: Signal<EnhanceView>,
    pub(super) overlay: Signal<Option<Overlay>>,
    pub(super) selected_source: Signal<String>,
    pub(super) panel_width: Signal<f32>,
    pub(super) panel_height: Signal<f32>,
    // Current editor target
    pub(super) editing_id: Signal<String>,
    pub(super) draft_name: Signal<String>,
    pub(super) draft_name_touched: Signal<bool>,
    pub(super) draft_scope: Signal<String>,
    pub(super) draft_profile: Signal<String>,
    pub(super) draft_baseline: Signal<String>,
    pub(super) draft_error: Signal<String>,
    pub(super) pending_trust_enable: Signal<bool>,
    // List drag state
    pub(super) drag_id: Signal<Option<String>>,
    pub(super) drag_over_id: Signal<Option<String>>,
    // Rule editor state
    pub(super) rule_type: Signal<String>,
    pub(super) rule_value: Signal<String>,
    pub(super) rule_target_kind: Signal<String>,
    pub(super) rule_target_group: Signal<String>,
    pub(super) rule_pos: Signal<String>,
    pub(super) rule_no_resolve: Signal<bool>,
    pub(super) rule_batch_text: Signal<String>,
    // Nodes editor state
    pub(super) nodes_mode: Signal<String>,
    pub(super) nodes_find: Signal<String>,
    pub(super) nodes_replace: Signal<String>,
    pub(super) nodes_search: Signal<String>,
    pub(super) nodes_excluded: Signal<HashSet<String>>,
    pub(super) nodes_dyn_include: Signal<String>,
    pub(super) nodes_dyn_exclude: Signal<String>,
    pub(super) nodes_dyn_pattern: Signal<String>,
    pub(super) nodes_dyn_rep: Signal<String>,
    // Config override editor state
    pub(super) cfg_visual: Signal<bool>,
    pub(super) cfg_op: Signal<String>,
    pub(super) cfg_path: Signal<String>,
    pub(super) cfg_value: Signal<String>,
    pub(super) cfg_val_type: Signal<String>,
    pub(super) cfg_raw_json: Signal<String>,
    pub(super) cfg_ops_extra: Signal<Vec<Value>>,
    // Script editor state
    pub(super) script_source: Signal<String>,
    pub(super) script_cursor: Signal<(u32, u32)>,
    pub(super) script_expanded: Signal<bool>,
    pub(super) script_dry_run_msg: Signal<String>,
    // Preview state
    pub(super) preview_filter: Signal<i32>,
    pub(super) tech_open: Signal<bool>,
    pub(super) manual_json: Signal<String>,
    pub(super) manual_msg: Signal<String>,
    pub(super) publishing: Signal<bool>,
}

impl EnhanceState {
    pub(super) fn new(opened_source: Option<(String, String)>) -> Self {
        let initial_src = opened_source
            .map(|(id, _)| id)
            .or_else(active_source_id)
            .unwrap_or_default();
        Self {
            token: UI_REQUEST.fetch_add(1, Ordering::Relaxed),
            view: signal(EnhanceView::List),
            overlay: signal(None),
            selected_source: signal(initial_src.clone()),
            panel_width: signal(812.),
            panel_height: signal(576.),
            editing_id: signal(String::new()),
            draft_name: signal(String::new()),
            draft_name_touched: signal(false),
            draft_scope: signal("profile".into()),
            draft_profile: signal(initial_src),
            draft_baseline: signal(String::new()),
            draft_error: signal(String::new()),
            pending_trust_enable: signal(false),
            drag_id: signal(None),
            drag_over_id: signal(None),
            rule_type: signal("DOMAIN-SUFFIX".into()),
            rule_value: signal(String::new()),
            rule_target_kind: signal("direct".into()),
            rule_target_group: signal(String::new()),
            rule_pos: signal("top".into()),
            rule_no_resolve: signal(false),
            rule_batch_text: signal(String::new()),
            nodes_mode: signal("replace".into()),
            nodes_find: signal(String::new()),
            nodes_replace: signal(String::new()),
            nodes_search: signal(String::new()),
            nodes_excluded: signal(HashSet::new()),
            nodes_dyn_include: signal(String::new()),
            nodes_dyn_exclude: signal(String::new()),
            nodes_dyn_pattern: signal(String::new()),
            nodes_dyn_rep: signal(String::new()),
            cfg_visual: signal(true),
            cfg_op: signal("replace".into()),
            cfg_path: signal("log-level".into()),
            cfg_value: signal("info".into()),
            cfg_val_type: signal("string".into()),
            cfg_raw_json: signal(String::new()),
            cfg_ops_extra: signal(Vec::new()),
            script_source: signal("function main(input) {\n  return input;\n}".into()),
            script_cursor: signal((1, 1)),
            script_expanded: signal(false),
            script_dry_run_msg: signal(String::new()),
            preview_filter: signal(-1),
            tech_open: signal(false),
            manual_json: signal(
                "{ \"profile_id\": \"demo\", \"revision\": 1, \"tree\": {} }".into(),
            ),
            manual_msg: signal(String::new()),
            publishing: signal(false),
        }
    }

    pub(super) fn editor_signature(self) -> String {
        json!([
            self.draft_name.get_untracked(),
            self.draft_scope.get_untracked(),
            self.draft_profile.get_untracked(),
            self.rule_type.get_untracked(),
            self.rule_value.get_untracked(),
            self.rule_target_kind.get_untracked(),
            self.rule_target_group.get_untracked(),
            self.rule_pos.get_untracked(),
            self.rule_no_resolve.get_untracked(),
            self.nodes_mode.get_untracked(),
            self.nodes_find.get_untracked(),
            self.nodes_replace.get_untracked(),
            self.nodes_dyn_include.get_untracked(),
            self.nodes_dyn_exclude.get_untracked(),
            self.nodes_dyn_pattern.get_untracked(),
            self.nodes_dyn_rep.get_untracked(),
            self.cfg_op.get_untracked(),
            self.cfg_path.get_untracked(),
            self.cfg_value.get_untracked(),
            self.cfg_val_type.get_untracked(),
            self.cfg_raw_json.get_untracked(),
            self.script_source.get_untracked(),
        ])
        .to_string()
    }

    pub(super) fn is_dirty(self) -> bool {
        matches!(
            self.view.get_untracked(),
            EnhanceView::RuleEditor
                | EnhanceView::NodesEditor
                | EnhanceView::ConfigEditor
                | EnhanceView::ScriptEditor
        ) && self.editor_signature() != self.draft_baseline.get_untracked()
    }

    pub(super) fn open_new(self, kind: DisplayKind, scope_global: bool) {
        self.overlay.set(None);
        self.editing_id.set(String::new());
        self.draft_error.set(String::new());
        self.draft_name_touched.set(false);
        self.pending_trust_enable.set(false);
        let src = self.selected_source.get_untracked();
        if scope_global || src.is_empty() {
            self.draft_scope.set("global".into());
            self.draft_profile.set(String::new());
        } else {
            self.draft_scope.set("profile".into());
            self.draft_profile.set(src.clone());
        }
        match kind {
            DisplayKind::Rule => {
                self.draft_name.set(String::new());
                self.rule_type.set("DOMAIN-SUFFIX".into());
                self.rule_value.set(String::new());
                self.rule_target_kind.set("direct".into());
                self.rule_target_group.set(
                    source_groups_list(&src)
                        .into_iter()
                        .next()
                        .unwrap_or_default(),
                );
                self.rule_pos.set("top".into());
                self.rule_no_resolve.set(false);
                self.view.set(EnhanceView::RuleEditor);
            }
            DisplayKind::Nodes => {
                self.draft_name.set(String::new());
                self.nodes_mode.set("replace".into());
                self.nodes_find.set(String::new());
                self.nodes_replace.set(String::new());
                self.nodes_search.set(String::new());
                self.nodes_excluded.set(HashSet::new());
                self.nodes_dyn_include.set(String::new());
                self.nodes_dyn_exclude.set(String::new());
                self.nodes_dyn_pattern.set(String::new());
                self.nodes_dyn_rep.set(String::new());
                self.view.set(EnhanceView::NodesEditor);
            }
            DisplayKind::Config => {
                self.draft_name.set(String::new());
                self.cfg_visual.set(true);
                self.cfg_op.set("replace".into());
                self.cfg_path.set("log-level".into());
                self.cfg_value.set("info".into());
                self.cfg_val_type.set("string".into());
                self.cfg_raw_json.set(
                    r#"{"format":1,"ops":[{"op":"replace","path":["log-level"],"value":"info"}]}"#
                        .into(),
                );
                self.cfg_ops_extra.set(Vec::new());
                self.view.set(EnhanceView::ConfigEditor);
            }
            DisplayKind::Script => {
                self.draft_name.set(String::new());
                self.script_source
                    .set("function main(input) {\n  return input;\n}".into());
                self.script_cursor.set((1, 1));
                self.script_expanded.set(false);
                self.script_dry_run_msg.set(String::new());
                self.view.set(EnhanceView::ScriptEditor);
            }
        }
        self.draft_baseline.set(self.editor_signature());
    }

    pub(super) fn open_edit_item(self, item: &Value) {
        self.overlay.set(None);
        self.draft_error.set(String::new());
        self.draft_name_touched.set(true);
        self.pending_trust_enable.set(false);
        self.editing_id
            .set(item["id"].as_str().unwrap_or("").to_owned());
        self.draft_name
            .set(item["name"].as_str().unwrap_or("").to_owned());
        let sc = item["scope"].as_str().unwrap_or("global");
        self.draft_scope.set(sc.to_owned());
        let pid = item["profile_id"]
            .as_str()
            .map(|p| p.strip_prefix("native-").unwrap_or(p).to_owned())
            .unwrap_or_default();
        self.draft_profile.set(pid.clone());
        let def = &item["definition"];
        match DisplayKind::of_item(item) {
            DisplayKind::Rule => {
                if let Some((rt, rv, tgt, nr, pos)) = parse_rule_from_definition(def) {
                    self.rule_type.set(rt);
                    self.rule_value.set(rv);
                    match tgt.as_str() {
                        "DIRECT" => self.rule_target_kind.set("direct".into()),
                        "REJECT" => self.rule_target_kind.set("reject".into()),
                        other => {
                            self.rule_target_kind.set("group".into());
                            self.rule_target_group.set(other.to_owned());
                        }
                    }
                    self.rule_no_resolve.set(nr);
                    self.rule_pos.set(pos);
                }
                self.view.set(EnhanceView::RuleEditor);
            }
            DisplayKind::Nodes => {
                self.nodes_excluded.set(HashSet::new());
                self.nodes_search.set(String::new());
                match def["op"].as_str() {
                    Some("delete") => {
                        self.nodes_mode.set("remove".into());
                        let joined = def["names"]
                            .as_array()
                            .map(|a| {
                                a.iter()
                                    .filter_map(Value::as_str)
                                    .collect::<Vec<_>>()
                                    .join(",")
                            })
                            .unwrap_or_default();
                        self.nodes_find.set(joined);
                        self.nodes_replace.set(String::new());
                    }
                    Some("dynamic") => {
                        self.nodes_mode.set("dynamic".into());
                        let join = |k: &str| {
                            def[k]
                                .as_array()
                                .map(|a| {
                                    a.iter()
                                        .filter_map(Value::as_str)
                                        .collect::<Vec<_>>()
                                        .join(", ")
                                })
                                .unwrap_or_default()
                        };
                        self.nodes_dyn_include.set(join("include"));
                        self.nodes_dyn_exclude.set(join("exclude"));
                        self.nodes_dyn_pattern
                            .set(def["pattern"].as_str().unwrap_or("").to_owned());
                        self.nodes_dyn_rep
                            .set(def["replacement"].as_str().unwrap_or("").to_owned());
                    }
                    _ => {
                        self.nodes_mode.set("exact".into());
                        if let Some(map) = def["rename"].as_object()
                            && let Some((k, v)) = map.iter().next()
                        {
                            self.nodes_find.set(k.clone());
                            self.nodes_replace.set(v.as_str().unwrap_or("").to_owned());
                        }
                    }
                }
                self.view.set(EnhanceView::NodesEditor);
            }
            DisplayKind::Config => {
                let raw = serde_json::to_string_pretty(def).unwrap_or_else(|_| "{}".into());
                self.cfg_raw_json.set(raw);
                if let Some(ops) = def["ops"].as_array()
                    && !ops.is_empty()
                {
                    let first = &ops[0];
                    self.cfg_op
                        .set(first["op"].as_str().unwrap_or("replace").to_owned());
                    self.cfg_path.set(format_path_json(&first["path"]));
                    match first.get("value") {
                        Some(Value::String(s)) => {
                            self.cfg_val_type.set("string".into());
                            self.cfg_value.set(s.clone());
                        }
                        Some(Value::Number(n)) => {
                            self.cfg_val_type.set("number".into());
                            self.cfg_value.set(n.to_string());
                        }
                        Some(Value::Bool(b)) => {
                            self.cfg_val_type.set("bool".into());
                            self.cfg_value.set(b.to_string());
                        }
                        Some(other) => {
                            self.cfg_val_type.set("json".into());
                            self.cfg_value
                                .set(serde_json::to_string(other).unwrap_or_default());
                        }
                        None => self.cfg_value.set(String::new()),
                    }
                    self.cfg_ops_extra.set(ops[1..].to_vec());
                    self.cfg_visual.set(true);
                } else {
                    self.cfg_visual.set(false);
                }
                self.view.set(EnhanceView::ConfigEditor);
            }
            DisplayKind::Script => {
                self.script_source
                    .set(def["source"].as_str().unwrap_or("").to_owned());
                self.script_cursor.set((1, 1));
                self.script_expanded.set(false);
                self.script_dry_run_msg.set(String::new());
                self.view.set(EnhanceView::ScriptEditor);
            }
        }
        self.draft_baseline.set(self.editor_signature());
    }

    pub(super) fn request_back(self) {
        if self.overlay.get_untracked().is_some() {
            self.overlay.set(None);
            return;
        }
        if self.is_dirty() {
            self.overlay.set(Some(Overlay::DiscardConfirm));
            return;
        }
        self.view.set(EnhanceView::List);
        self.draft_error.set(String::new());
    }
}
