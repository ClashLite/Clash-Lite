//! MigrationPlan construction, dedupe, selection/resolution and deterministic apply.
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

use super::locale::tr;
use super::model::*;
use super::source::{Candidate, Loaded};
use crate::features::common::{Diagnostic, Severity};

pub(crate) const PREF_KEYS: &[&str] = &[
    "dashboard",
    "dark",
    "page",
    "mixed_port",
    "fallback",
    "fail_closed",
    "secure_dns",
    "auto_update_check",
    "update_channel",
    "core_log",
    "probe_target",
    "language",
    "global_shortcuts",
    "auto_restart",
    "silent_start",
    "keep_in_dock",
    "ipv6",
];

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub(crate) struct TargetDoc {
    #[serde(default)]
    pub revision: u64,
    #[serde(default)]
    pub preferences: Value,
    #[serde(default)]
    pub dns: Value,
    #[serde(default)]
    pub profiles: Vec<Value>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

pub(crate) fn doc_value(doc: &TargetDoc) -> Value {
    serde_json::to_value(doc).unwrap_or(Value::Null)
}

pub(crate) fn doc_hash(doc: &TargetDoc) -> String {
    sha256_hex(canonical(&doc_value(doc)).as_bytes())
}

pub(crate) struct LoadedTarget {
    pub doc: TargetDoc,
    pub bytes: Option<Vec<u8>>,
    pub hash: String,
    pub exists: bool,
}

pub(crate) fn load_target(path: &std::path::Path) -> Result<LoadedTarget, String> {
    let meta = match std::fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            // A missing target is the same empty document that a saved empty target reloads as.
            // Default::default() leaves preferences/dns as null, which load_target normalizes to {}.
            let doc = TargetDoc {
                preferences: json!({}),
                dns: json!({}),
                ..TargetDoc::default()
            };
            let hash = doc_hash(&doc);
            return Ok(LoadedTarget {
                doc,
                bytes: None,
                hash,
                exists: false,
            });
        }
        Err(_) => return Err("target_read_failed".into()),
    };
    if meta.file_type().is_symlink() {
        return Err("target_symlink".into());
    }
    if !meta.is_file() {
        return Err("target_invalid".into());
    }
    if meta.len() > MAX_TARGET_BYTES {
        return Err("target_too_large".into());
    }
    let bytes = std::fs::read(path).map_err(|_| "target_read_failed".to_string())?;
    let v: Value = serde_json::from_slice(&bytes).map_err(|_| "target_invalid".to_string())?;
    if !v.is_object() {
        return Err("target_invalid".into());
    }
    if v.get("preferences")
        .map(|p| !p.is_object() && !p.is_null())
        .unwrap_or(false)
    {
        return Err("target_invalid".into());
    }
    if v.get("dns")
        .map(|p| !p.is_object() && !p.is_null())
        .unwrap_or(false)
    {
        return Err("target_invalid".into());
    }
    if v.get("profiles").map(|p| !p.is_array()).unwrap_or(false) {
        return Err("target_invalid".into());
    }
    let mut doc: TargetDoc =
        serde_json::from_slice(&bytes).map_err(|_| "target_invalid".to_string())?;
    if doc.preferences.is_null() {
        doc.preferences = json!({});
    }
    if doc.dns.is_null() {
        doc.dns = json!({});
    }
    if doc.profiles.len() > MAX_TARGET_PROFILES {
        return Err("target_too_many_profiles".into());
    }
    let hash = doc_hash(&doc);
    Ok(LoadedTarget {
        doc,
        bytes: Some(bytes),
        hash,
        exists: true,
    })
}

pub(crate) fn filter_prefs(v: &Value) -> Map<String, Value> {
    let mut out = Map::new();
    if let Some(o) = v.as_object() {
        for k in PREF_KEYS {
            if let Some(val) = o.get(*k) {
                out.insert((*k).to_string(), val.clone());
            }
        }
    }
    out
}

pub(crate) fn profile_semantic(v: &Value) -> String {
    let mut m = Map::new();
    m.insert("name".into(), v.get("name").cloned().unwrap_or(Value::Null));
    m.insert(
        "config".into(),
        v.get("config").cloned().unwrap_or(Value::Null),
    );
    m.insert("link".into(), v.get("link").cloned().unwrap_or(Value::Null));
    m.insert(
        "interval".into(),
        v.get("interval").cloned().unwrap_or(Value::Null),
    );
    format!("p:{}", sha256_hex(canonical(&Value::Object(m)).as_bytes()))
}

pub(crate) fn candidate_semantic(c: &Candidate) -> String {
    let mut m = Map::new();
    m.insert("name".into(), json!(c.name));
    m.insert("config".into(), json!(c.config));
    m.insert(
        "link".into(),
        match &c.link {
            Some(l) => json!(l),
            None => Value::Null,
        },
    );
    m.insert(
        "interval".into(),
        match c.interval {
            Some(i) => json!(i),
            None => Value::Null,
        },
    );
    format!("p:{}", sha256_hex(canonical(&Value::Object(m)).as_bytes()))
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub(crate) struct DedupeEntry {
    pub stable: String,
    pub semantic: String,
    pub name: String,
    pub target_hash: String,
    pub at: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub(crate) struct Item {
    pub id: String,
    pub key: String,
    pub kind: String,
    pub name: String,
    pub state: String,
    #[serde(default)]
    pub base_state: String,
    pub selected: bool,
    #[serde(default)]
    pub resolution: Option<String>,
    #[serde(default)]
    pub active_resolution: Option<String>,
    #[serde(default)]
    pub requires_decision: bool,
    #[serde(default)]
    pub decisions: Vec<String>,
    #[serde(default)]
    pub active_choices: Vec<String>,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub depends_on: Vec<String>,
    #[serde(default)]
    pub dependents: Vec<String>,
    pub origin: String,
    pub source_ref: String,
    pub summary: Value,
    pub diagnostics: Vec<Diagnostic>,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub(crate) struct Plan {
    pub digest: String,
    pub created: u64,
    pub target_hash: String,
    pub target_revision: u64,
    pub target_name: String,
    pub source_label: String,
    pub source_fp: String,
    pub items: Vec<Item>,
    #[serde(default)]
    pub warnings: Vec<String>,
    #[serde(default)]
    pub stale: bool,
    #[serde(default)]
    pub ready: bool,
}

fn item_id(key: &str) -> String {
    format!("it-{}", &sha256_hex(key.as_bytes())[..12])
}

pub(crate) fn compute_digest(plan: &Plan) -> String {
    let items: Vec<Value> = plan.items.iter().map(|i| json!({
        "id": i.id, "selected": i.selected, "resolution": i.resolution, "active_resolution": i.active_resolution, "state": i.state
    })).collect();
    let v = json!({ "v": 1, "target_hash": plan.target_hash, "source_fp": plan.source_fp, "items": items });
    sha256_hex(canonical(&v).as_bytes())
}

pub(crate) fn compute_ready(plan: &Plan) -> bool {
    if plan.stale || plan.warnings.iter().any(|w| w == "item_limit_exceeded") {
        return false;
    }
    let mut any = false;
    for i in &plan.items {
        if !i.selected {
            continue;
        }
        any = true;
        if i.state == "blocked" || i.requires_decision {
            return false;
        }
    }
    any
}

pub(crate) fn recompute(plan: &mut Plan) {
    // Children follow their parent selection.
    let mut parent_state: BTreeMap<String, (bool, String, String)> = BTreeMap::new();
    for i in &plan.items {
        if i.kind == "profile" {
            parent_state.insert(
                i.id.clone(),
                (i.selected, i.state.clone(), i.origin.clone()),
            );
        }
    }
    for i in &mut plan.items {
        if (i.kind == "group" || i.kind == "rule")
            && let Some(dep) = i.depends_on.first()
            && let Some((sel, st, _)) = parent_state.get(dep)
        {
            i.selected = *sel;
            i.state = if !*sel {
                "skipped".into()
            } else if st == "blocked" {
                "blocked".into()
            } else {
                st.clone()
            };
        }
        let conflict_pending = !i.decisions.is_empty() && i.resolution.is_none();
        let active_pending = !i.active_choices.is_empty() && i.active_resolution.is_none();
        i.requires_decision = conflict_pending || active_pending;
        if i.resolution.as_deref() == Some("skip") {
            i.selected = false;
            i.state = "skipped".into();
        }
    }
    plan.ready = compute_ready(plan);
    plan.digest = compute_digest(plan);
}

fn has_external_missing(c: &Candidate, loaded: &Loaded) -> bool {
    if let Some(v) = parse_config(&c.config)
        && let Some(o) = v.as_object()
    {
        for key in ["proxy-providers", "rule-providers"] {
            if let Some(provs) = o.get(key).and_then(Value::as_object) {
                for (_, p) in provs {
                    if let Some(path) = p.get("path").and_then(Value::as_str)
                        && !path.contains("://")
                    {
                        let base = c
                            .source_ref
                            .rsplit_once('/')
                            .map(|(d, _)| format!("{d}/"))
                            .unwrap_or_default();
                        let rel = format!("{base}{path}");
                        if !loaded
                            .head
                            .paths
                            .iter()
                            .any(|x| x == &rel || x.ends_with(&format!("/{path}")) || x == path)
                        {
                            return true;
                        }
                    }
                }
            }
        }
    }
    false
}

fn dynamic_provider(c: &Candidate) -> bool {
    if let Some(v) = parse_config(&c.config)
        && let Some(o) = v.as_object()
    {
        for key in ["proxy-providers", "rule-providers"] {
            if let Some(provs) = o.get(key).and_then(Value::as_object) {
                for (_, p) in provs {
                    if p.get("url").and_then(Value::as_str).is_some() {
                        return true;
                    }
                }
            }
        }
    }
    false
}

/// Build a fresh migration plan from loaded source data, target document and prior dedupe state.
pub(crate) fn build(
    loaded: &Loaded,
    target: &LoadedTarget,
    dedupe: &[DedupeEntry],
    now: u64,
    target_name: &str,
) -> Plan {
    let mut plan = Plan {
        created: now,
        target_hash: target.hash.clone(),
        target_revision: target.doc.revision,
        target_name: target_name.to_string(),
        source_label: loaded.head.label.clone(),
        source_fp: loaded.head.fingerprint.clone(),
        ..Default::default()
    };
    let mut items: Vec<Item> = Vec::new();
    let mut limit_exceeded = false;
    let add = |items: &mut Vec<Item>, item: Item, limit_exceeded: &mut bool| {
        if items.len() >= MAX_ITEMS {
            *limit_exceeded = true;
            return;
        }
        items.push(item);
    };

    // Existing target profile semaphores.
    let existing_sem: Vec<String> = target.doc.profiles.iter().map(profile_semantic).collect();
    let existing_names: Vec<String> = target
        .doc
        .profiles
        .iter()
        .map(|p| {
            p.get("name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string()
        })
        .collect();
    let existing_active = target
        .doc
        .profiles
        .iter()
        .filter(|p| p.get("active").and_then(Value::as_bool).unwrap_or(false))
        .count();
    if existing_active > 1 {
        plan.warnings.push("target_multiple_active".into());
    }
    let candidate_active_count = loaded
        .candidates
        .iter()
        .filter(|c| c.active && c.invalid.is_none())
        .count();

    // Multiple active candidates require a choice per item.
    for (idx, c) in loaded.candidates.iter().enumerate() {
        let key = format!("profile:{}", c.stable);
        let id = item_id(&key);
        let mut diags: Vec<Diagnostic> = Vec::new();
        let mut summary = json!({
            "active": c.active, "has_link": c.link.is_some(), "interval": c.interval, "origin": c.origin,
            "converted": c.converted, "index": idx,
        });
        if let Some(l) = &c.link {
            summary["link"] = link_summary(l);
        }
        let parsed = parse_config(&c.config);
        let mut summary = {
            let mut s = summary;
            s["config"] = config_summary(&c.config);
            s["groups"] = json!(
                parsed
                    .as_ref()
                    .and_then(|v| v.get("proxy-groups"))
                    .and_then(Value::as_array)
                    .map(|a| a.len())
                    .unwrap_or(0)
            );
            s["rules"] = json!(
                parsed
                    .as_ref()
                    .and_then(|v| v.get("rules"))
                    .and_then(Value::as_array)
                    .map(|a| a.len())
                    .unwrap_or(0)
            );
            s
        };
        let mut base_state = if c.converted || c.interval_changed || !c.notes.is_empty() {
            "converted"
        } else {
            "direct"
        }
        .to_string();
        let mut selected = true;
        let mut decisions: Vec<String> = Vec::new();
        let mut active_choices: Vec<String> = Vec::new();
        let mut reason: Option<String> = None;

        for code in &c.notes {
            diags.push(diagnostic(
                code,
                &c.source_ref,
                Severity::Info,
                false,
                false,
            ));
        }
        if c.invalid.is_some() {
            let code = c.invalid.clone().unwrap();
            diags.push(diagnostic(
                &code,
                &c.source_ref,
                Severity::Error,
                false,
                false,
            ));
            base_state = "blocked".into();
            selected = false;
        } else if loaded.head.has_dns && false {
        } else if has_external_missing(c, loaded) {
            diags.push(diagnostic(
                "external_resource_missing",
                &c.source_ref,
                Severity::Blocking,
                false,
                false,
            ));
            base_state = "blocked".into();
            selected = false;
        } else if parsed.is_none() {
            diags.push(diagnostic(
                "config_invalid",
                &c.source_ref,
                Severity::Error,
                false,
                false,
            ));
            base_state = "blocked".into();
            selected = false;
        }
        if c.origin == "snapshot" || dynamic_provider(c) {
            diags.push(diagnostic(
                "provider_dynamic_note",
                &c.source_ref,
                Severity::Info,
                false,
                false,
            ));
        }

        if base_state != "blocked" {
            let sem = candidate_semantic(c);
            if existing_sem.iter().any(|s| s == &sem) {
                base_state = "skipped".into();
                selected = false;
                reason = Some("duplicate_existing".into());
                diags.push(diagnostic(
                    "duplicate_existing",
                    &c.source_ref,
                    Severity::Info,
                    false,
                    false,
                ));
            } else if let Some(rec) = dedupe.iter().find(|d| d.stable == c.stable) {
                if rec.semantic == sem {
                    base_state = "skipped".into();
                    selected = false;
                    reason = Some("duplicate_previous".into());
                    diags.push(diagnostic(
                        "duplicate_previous",
                        &c.source_ref,
                        Severity::Info,
                        false,
                        false,
                    ));
                } else if rec.target_hash == target.hash {
                    base_state = "review".into();
                    decisions = vec!["replace".into(), "skip".into()];
                    reason = Some("same_source_changed".into());
                    diags.push(diagnostic(
                        "same_source_changed",
                        &c.source_ref,
                        Severity::Warning,
                        false,
                        true,
                    ));
                }
            }
            if base_state != "skipped"
                && base_state != "review"
                && existing_names.iter().any(|n| n == &c.name)
            {
                base_state = "review".into();
                decisions = vec!["keep_both".into(), "replace".into(), "skip".into()];
                reason = Some("name_conflict".into());
                diags.push(diagnostic(
                    "name_conflict",
                    &c.source_ref,
                    Severity::Warning,
                    false,
                    true,
                ));
                let existing = target
                    .doc
                    .profiles
                    .iter()
                    .find(|p| p.get("name").and_then(Value::as_str) == Some(c.name.as_str()));
                if let Some(e) = existing {
                    let mut diff = Map::new();
                    diff.insert(
                        "config".into(),
                        json!(e.get("config").and_then(Value::as_str).map(config_summary)),
                    );
                    diff.insert("new_config".into(), json!(summary.get("config").cloned()));
                    diff.insert(
                        "interval_old".into(),
                        e.get("interval").cloned().unwrap_or(Value::Null),
                    );
                    diff.insert("interval_new".into(), json!(c.interval));
                    summary["diff"] = Value::Object(diff);
                }
            }
        }

        // Activation conflicts only for still-selectable items.
        if base_state != "blocked"
            && base_state != "skipped"
            && c.active
            && (existing_active > 0 || candidate_active_count > 1)
        {
            active_choices = if existing_active > 0 && candidate_active_count == 1 {
                vec!["use_imported".into(), "keep_existing".into()]
            } else {
                vec!["activate".into(), "inactive".into()]
            };
            if reason.is_none() {
                reason = Some("active_conflict".into());
                diags.push(diagnostic(
                    "active_conflict",
                    &c.source_ref,
                    Severity::Warning,
                    false,
                    true,
                ));
            } else {
                diags.push(diagnostic(
                    "active_conflict",
                    &c.source_ref,
                    Severity::Warning,
                    false,
                    true,
                ));
            }
        }

        let diags_len = diags.len();
        let _ = diags_len;
        add(
            &mut items,
            Item {
                id: id.clone(),
                key: key.clone(),
                kind: "profile".into(),
                name: c.name.clone(),
                state: base_state.clone(),
                base_state: base_state.clone(),
                selected,
                resolution: None,
                active_resolution: None,
                requires_decision: !decisions.is_empty() || !active_choices.is_empty(),
                decisions,
                active_choices,
                reason,
                depends_on: vec![],
                dependents: vec![],
                origin: c.origin.clone(),
                source_ref: c.source_ref.clone(),
                summary,
                diagnostics: diags,
            },
            &mut limit_exceeded,
        );

        if base_state != "blocked" {
            let groups = parsed
                .as_ref()
                .and_then(|v| v.get("proxy-groups"))
                .and_then(Value::as_array)
                .map(|a| a.len())
                .unwrap_or(0);
            let rules = parsed
                .as_ref()
                .and_then(|v| v.get("rules"))
                .and_then(Value::as_array)
                .map(|a| a.len())
                .unwrap_or(0);
            let gid = item_id(&format!("groups:{}", c.stable));
            let rid = item_id(&format!("rules:{}", c.stable));
            for (kid, kind, count, label_key) in [
                (&gid, "group", groups, "item.groups"),
                (&rid, "rule", rules, "item.rules"),
            ] {
                add(
                    &mut items,
                    Item {
                        id: kid.clone(),
                        key: format!("{kind}:{}", c.stable),
                        kind: kind.into(),
                        name: super::locale::tr_args(label_key, &[("n", &count.to_string())]),
                        state: if base_state == "blocked" {
                            "blocked".into()
                        } else {
                            base_state.clone()
                        },
                        base_state: base_state.clone(),
                        selected,
                        resolution: None,
                        active_resolution: None,
                        requires_decision: false,
                        decisions: vec![],
                        active_choices: vec![],
                        reason: None,
                        depends_on: vec![id.clone()],
                        dependents: vec![],
                        origin: c.origin.clone(),
                        source_ref: c.source_ref.clone(),
                        summary: json!({"count": count, "index": idx}),
                        diagnostics: vec![],
                    },
                    &mut limit_exceeded,
                );
            }
            if let Some(pi) = items.iter_mut().find(|i| i.id == id) {
                pi.dependents = vec![gid, rid];
            }
        }
    }

    // Preferences item (whitelist only).
    if let Some(p) = &loaded.prefs {
        let filtered = filter_prefs(p);
        let key = "prefs".to_string();
        let id = item_id(&key);
        if !filtered.is_empty() {
            let valid =
                crate::features::common::from_json_value::<crate::preferences::Preferences>(
                    &Value::Object(filtered.clone()),
                )
                .is_ok();
            let mut diags = vec![diagnostic(
                "prefs_filtered",
                "prefs",
                Severity::Info,
                false,
                false,
            )];
            if valid {
                add(
                    &mut items,
                    Item {
                        id,
                        key,
                        kind: "prefs".into(),
                        name: tr("item.prefs"),
                        state: "converted".into(),
                        base_state: "converted".into(),
                        selected: true,
                        resolution: None,
                        active_resolution: None,
                        requires_decision: false,
                        decisions: vec![],
                        active_choices: vec![],
                        reason: None,
                        depends_on: vec![],
                        dependents: vec![],
                        origin: "settings".into(),
                        source_ref: loaded.head.label.clone(),
                        summary: json!({"keys": filtered.keys().cloned().collect::<Vec<_>>()}),
                        diagnostics: diags,
                    },
                    &mut limit_exceeded,
                );
            } else {
                diags.push(diagnostic(
                    "prefs_invalid",
                    "prefs",
                    Severity::Error,
                    false,
                    false,
                ));
                add(
                    &mut items,
                    Item {
                        id,
                        key,
                        kind: "prefs".into(),
                        name: tr("item.prefs"),
                        state: "blocked".into(),
                        base_state: "blocked".into(),
                        selected: false,
                        resolution: None,
                        active_resolution: None,
                        requires_decision: false,
                        decisions: vec![],
                        active_choices: vec![],
                        reason: None,
                        depends_on: vec![],
                        dependents: vec![],
                        origin: "settings".into(),
                        source_ref: loaded.head.label.clone(),
                        summary: json!({"keys": filtered.keys().cloned().collect::<Vec<_>>()}),
                        diagnostics: diags,
                    },
                    &mut limit_exceeded,
                );
            }
        }
    }

    // DNS item.
    if let Some(d) = &loaded.dns {
        let key = "dns".to_string();
        let id = item_id(&key);
        let valid = crate::features::common::from_json_value::<crate::dns::Settings>(d)
            .map(|s| s.validate().is_ok())
            .unwrap_or(false);
        let same = doc_hash(&TargetDoc {
            dns: d.clone(),
            ..Default::default()
        }) == doc_hash(&TargetDoc {
            dns: target.doc.dns.clone(),
            ..Default::default()
        });
        let mut diags = Vec::new();
        if !valid {
            diags.push(diagnostic(
                "dns_invalid",
                "dns",
                Severity::Error,
                false,
                false,
            ));
        }
        let dns_keys: Vec<String> = d
            .as_object()
            .map(|m| m.keys().cloned().collect())
            .unwrap_or_default();
        let (state, selected, reason) = if !valid {
            ("blocked".to_string(), false, None)
        } else if same {
            (
                "skipped".to_string(),
                false,
                Some("duplicate_existing".into()),
            )
        } else {
            ("converted".to_string(), true, None)
        };
        add(
            &mut items,
            Item {
                id,
                key,
                kind: "dns".into(),
                name: tr("item.dns"),
                state: state.clone(),
                base_state: state,
                selected,
                resolution: None,
                active_resolution: None,
                requires_decision: false,
                decisions: vec![],
                active_choices: vec![],
                reason,
                depends_on: vec![],
                dependents: vec![],
                origin: "settings".into(),
                source_ref: loaded.head.label.clone(),
                summary: json!({"keys": dns_keys}),
                diagnostics: diags,
            },
            &mut limit_exceeded,
        );
    }

    // Enhancements: reviewed by default, never imported automatically.
    for e in &loaded.enhancements {
        let key = format!("enh:{}", e.stable);
        add(
            &mut items,
            Item {
                id: item_id(&key),
                key,
                kind: "enhancement".into(),
                name: e.name.clone(),
                state: "skipped".into(),
                base_state: "skipped".into(),
                selected: false,
                resolution: None,
                active_resolution: None,
                requires_decision: false,
                decisions: vec![],
                active_choices: vec![],
                reason: Some("enhancement_not_imported".into()),
                depends_on: vec![],
                dependents: vec![],
                origin: "enhancement".into(),
                source_ref: e.source_ref.clone(),
                summary: json!({"kind": e.kind, "size": e.size}),
                diagnostics: vec![diagnostic(
                    "enhancement_not_imported",
                    &e.source_ref,
                    Severity::Warning,
                    false,
                    false,
                )],
            },
            &mut limit_exceeded,
        );
    }

    if loaded.head.tun_detected {
        let key = "tun".to_string();
        add(
            &mut items,
            Item {
                id: item_id(&key),
                key,
                kind: "tun".into(),
                name: tr("item.tun"),
                state: "skipped".into(),
                base_state: "skipped".into(),
                selected: false,
                resolution: None,
                active_resolution: None,
                requires_decision: false,
                decisions: vec![],
                active_choices: vec![],
                reason: Some("tun_not_migrated".into()),
                depends_on: vec![],
                dependents: vec![],
                origin: "settings".into(),
                source_ref: loaded.head.label.clone(),
                summary: json!({}),
                diagnostics: vec![diagnostic(
                    "tun_not_migrated",
                    &loaded.head.label,
                    Severity::Warning,
                    false,
                    false,
                )],
            },
            &mut limit_exceeded,
        );
    }

    if limit_exceeded {
        plan.warnings.push("item_limit_exceeded".into());
    }
    // Skipped duplicates alone still leave nothing to import; surface that as an empty plan.
    let has_selected = items.iter().any(|i| i.selected);
    if !has_selected {
        plan.warnings.push("plan_empty".into());
    }
    plan.items = items;
    plan.digest = compute_digest(&plan);
    plan.ready = compute_ready(&plan);
    plan
}

pub(crate) fn set_selection(
    plan: &mut Plan,
    ids: Option<&[String]>,
    all_scope: Option<&str>,
    selected: bool,
) -> Result<Vec<String>, String> {
    // Validate and mutate a copy so a rejected multi-id selection leaves the live plan,
    // digest and ready flag byte-for-byte unchanged.
    let mut next = plan.clone();
    let mut touched: Vec<String> = Vec::new();
    if let Some(scope) = all_scope {
        for i in &mut next.items {
            let in_scope = match scope {
                "all" => i.kind == "profile" || i.kind == "prefs" || i.kind == "dns",
                "selectable" => i.kind == "profile" || i.kind == "prefs" || i.kind == "dns",
                "review" => i.requires_decision && (i.kind == "profile"),
                _ => return Err("select_scope_invalid".into()),
            };
            if !in_scope {
                continue;
            }
            if !selected && i.kind != "profile" && i.kind != "prefs" && i.kind != "dns" {
                continue;
            }
            if selected && (i.state == "blocked" || i.state == "skipped") {
                continue;
            }
            if selected && i.resolution.as_deref() == Some("skip") {
                continue;
            }
            if i.selected != selected {
                i.selected = selected;
                touched.push(i.id.clone());
            }
        }
    } else if let Some(ids) = ids {
        for i in &mut next.items {
            if !ids.iter().any(|x| x == &i.id) {
                continue;
            }
            if i.kind == "group" || i.kind == "rule" {
                return Err("child_not_selectable".into());
            }
            if selected && (i.state == "blocked" || i.state == "skipped") {
                return Err("item_not_selectable".into());
            }
            if selected && i.resolution.as_deref() == Some("skip") {
                return Err("item_skipped".into());
            }
            if i.selected != selected {
                i.selected = selected;
                touched.push(i.id.clone());
            }
        }
    } else {
        return Err("select_payload_invalid".into());
    }
    recompute(&mut next);
    *plan = next;
    Ok(touched)
}

pub(crate) fn resolve(plan: &mut Plan, item_id: &str, value: &str) -> Result<(), String> {
    if ![
        "replace",
        "keep_both",
        "skip",
        "use_imported",
        "keep_existing",
        "activate",
        "inactive",
    ]
    .contains(&value)
    {
        return Err("resolution_invalid".into());
    }
    let mut chosen_active = false;
    let mut active_idxs: Vec<usize> = Vec::new();
    {
        let item = plan
            .items
            .iter_mut()
            .find(|i| i.id == item_id)
            .ok_or("item_not_found")?;
        if item.kind != "profile" {
            return Err("item_not_resolvable".into());
        }
        if ["replace", "keep_both", "skip"].contains(&value) {
            if !item.decisions.iter().any(|d| d == value) {
                return Err("resolution_not_allowed".into());
            }
            item.resolution = Some(value.to_string());
            if value == "skip" {
                item.selected = false;
            } else {
                item.selected = true;
                item.state = item.base_state.clone();
            }
        } else {
            if !item.active_choices.iter().any(|d| d == value) {
                return Err("resolution_not_allowed".into());
            }
            item.active_resolution = Some(value.to_string());
            if ["use_imported", "activate"].contains(&value) {
                chosen_active = true;
                if !item.selected {
                    item.selected = true;
                }
                if item.state == "skipped" {
                    item.state = item.base_state.clone();
                }
            }
        }
        let _ = item;
    }
    if chosen_active {
        for (i, it) in plan.items.iter_mut().enumerate() {
            if it.kind == "profile"
                && it.id != item_id
                && it.selected
                && it.active_resolution.is_none()
                && !it.active_choices.is_empty()
            {
                let inactive = if it.active_choices.iter().any(|c| c == "keep_existing") {
                    "keep_existing"
                } else {
                    "inactive"
                };
                it.active_resolution = Some(inactive.to_string());
                active_idxs.push(i);
            } else if it.kind == "profile"
                && it.id != item_id
                && matches!(
                    it.active_resolution.as_deref(),
                    Some("use_imported") | Some("activate")
                )
            {
                let inactive = if it.active_choices.iter().any(|c| c == "keep_existing") {
                    "keep_existing"
                } else {
                    "inactive"
                };
                it.active_resolution = Some(inactive.to_string());
                active_idxs.push(i);
            }
        }
    }
    recompute(plan);
    Ok(())
}

fn candidate_by_stable<'a>(loaded: &'a Loaded, stable: &str) -> Option<&'a Candidate> {
    loaded.candidates.iter().find(|c| c.stable == stable)
}

fn effective_active(item: &Item, c: &Candidate) -> bool {
    match item.active_resolution.as_deref() {
        Some("use_imported") | Some("activate") => true,
        Some("keep_existing") | Some("inactive") => false,
        _ => c.active,
    }
}

pub(crate) struct ApplyOutcome {
    pub doc: TargetDoc,
    pub imported: usize,
    pub active_set: Option<String>,
    pub dedupe: Vec<DedupeEntry>,
}

/// Deterministically transform the target document. All validation happens before return.
pub(crate) fn apply_doc(
    plan: &Plan,
    target: &TargetDoc,
    loaded: &Loaded,
    dedupe: &[DedupeEntry],
    now: u64,
) -> Result<ApplyOutcome, String> {
    if plan.stale {
        return Err("plan_stale".into());
    }
    if !plan.ready {
        return Err("plan_not_ready".into());
    }
    let mut doc = target.clone();
    if doc.preferences.is_null() {
        doc.preferences = json!({});
    }
    let mut ops: Vec<(Option<usize>, Value)> = Vec::new();
    let mut new_dedupe: Vec<DedupeEntry> = dedupe.to_vec();
    let mut imported = 0usize;
    let mut active_set: Option<String> = None;
    let mut active_count = 0usize;
    let mut used_indices: Vec<usize> = Vec::new();

    for item in &plan.items {
        if item.kind != "profile"
            || !item.selected
            || item.state == "blocked"
            || item.state == "skipped"
        {
            continue;
        }
        let stable = item.key.strip_prefix("profile:").ok_or("plan_invalid")?;
        let c = candidate_by_stable(loaded, stable).ok_or("plan_invalid")?;
        if c.invalid.is_some() {
            return Err("plan_not_ready".into());
        }
        if item.requires_decision {
            return Err("plan_not_ready".into());
        }
        let active = effective_active(item, c);
        if active {
            active_count += 1;
            active_set = Some(c.name.clone());
        }
        let mut p = Map::new();
        p.insert("name".into(), json!(c.name));
        p.insert("config".into(), json!(c.config));
        if let Some(l) = &c.link {
            p.insert("link".into(), json!(l));
        }
        if let Some(iv) = c.interval {
            p.insert("interval".into(), json!(iv));
        }
        p.insert("active".into(), json!(active));
        p.insert("routes".into(), json!({}));
        p.insert("choices".into(), json!({}));
        let val = Value::Object(p);
        let resolution = item.resolution.as_deref();
        let mut replaced_index: Option<usize> = None;
        if resolution == Some("replace") {
            let prev_sem = new_dedupe
                .iter()
                .find(|d| d.stable == c.stable)
                .map(|d| d.semantic.clone());
            if let Some(prev) = prev_sem {
                replaced_index =
                    doc.profiles.iter().enumerate().position(|(i, x)| {
                        !used_indices.contains(&i) && profile_semantic(x) == prev
                    });
            }
            if replaced_index.is_none() {
                replaced_index = doc.profiles.iter().enumerate().position(|(i, x)| {
                    !used_indices.contains(&i)
                        && x.get("name").and_then(Value::as_str) == Some(c.name.as_str())
                });
            }
        }
        if let Some(idx) = replaced_index {
            used_indices.push(idx);
        }
        ops.push((replaced_index, val));
        let sem = candidate_semantic(c);
        new_dedupe.retain(|d| d.stable != c.stable);
        new_dedupe.push(DedupeEntry {
            stable: c.stable.clone(),
            semantic: sem,
            name: c.name.clone(),
            target_hash: String::new(),
            at: now,
        });
        imported += 1;
    }
    if active_count > 1 {
        return Err("multiple_active".into());
    }
    let any_active = active_count > 0;

    let mut profiles = doc.profiles.clone();
    if any_active {
        for p in &mut profiles {
            if let Some(o) = p.as_object_mut() {
                o.insert("active".into(), json!(false));
            }
        }
    }
    for (idx, val) in ops {
        match idx {
            Some(i) if i < profiles.len() => profiles[i] = val,
            _ => profiles.push(val),
        }
    }
    doc.profiles = profiles;

    // Preferences merge (whitelisted keys only).
    for item in &plan.items {
        if item.kind == "prefs"
            && item.selected
            && item.state != "blocked"
            && let Some(cand) = &loaded.prefs
        {
            if !doc.preferences.is_object() {
                doc.preferences = json!({});
            }
            if let Some(o) = doc.preferences.as_object_mut() {
                for (k, v) in filter_prefs(cand) {
                    o.insert(k, v);
                }
            }
        }
    }
    if plan
        .items
        .iter()
        .any(|i| i.kind == "dns" && i.selected && i.state != "blocked")
        && let Some(d) = &loaded.dns
    {
        doc.dns = d.clone();
    }
    doc.revision = doc.revision.saturating_add(1);
    let new_hash = doc_hash(&doc);
    for d in &mut new_dedupe {
        if d.target_hash.is_empty() {
            d.target_hash = new_hash.clone();
        }
    }
    Ok(ApplyOutcome {
        doc,
        imported,
        active_set,
        dedupe: new_dedupe,
    })
}
/// Build an export bundle (Lite v1 shape) from the target document.
pub(crate) fn export_bundle(doc: &TargetDoc, links: bool, now: u64) -> Value {
    let mut prefs: crate::preferences::Preferences =
        crate::features::common::from_json_value(&Value::Object(filter_prefs(&doc.preferences)))
            .unwrap_or_default();
    prefs.vault = None;
    prefs.startup_running = false;
    prefs.startup_tun = false;
    prefs.startup_proxy = false;
    #[cfg(unix)]
    {
        prefs.previous_vault = None;
    }
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    {
        prefs.tun_authorized = false;
    }
    // Device/runtime fields that are not part of the whitelist return to defaults.
    let prefs_val = serde_json::to_value(prefs).unwrap_or_else(|_| json!({}));
    let dns = crate::features::common::from_json_value::<crate::dns::Settings>(&doc.dns)
        .ok()
        .filter(|d| d.validate().is_ok())
        .and_then(|d| serde_json::to_value(d).ok())
        .unwrap_or_else(|| {
            serde_json::to_value(crate::dns::Settings::default()).unwrap_or(json!({}))
        });
    let profiles: Vec<Value> = doc
        .profiles
        .iter()
        .map(|p| {
            let mut m = Map::new();
            for key in ["name", "config", "interval", "active"] {
                if let Some(v) = p.get(key) {
                    m.insert(key.to_string(), v.clone());
                }
            }
            if links && let Some(v) = p.get("link") {
                m.insert("link".into(), v.clone());
            }
            m.insert(
                "routes".into(),
                p.get("routes").cloned().unwrap_or_else(|| json!({})),
            );
            m.insert(
                "choices".into(),
                p.get("choices").cloned().unwrap_or_else(|| json!({})),
            );
            Value::Object(m)
        })
        .collect();
    json!({ "format": BUNDLE_FORMAT, "version": BUNDLE_VERSION, "created": now, "prefs": prefs_val, "dns": dns, "profiles": profiles })
}
