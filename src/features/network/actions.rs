//! Actions accepted by the network feature. This module mutates only the
//! module-owned state and the pure in-memory HostSim recording model.
use super::model::{Source, digest, fallback_filter_from_tree, policy_from_tree};
use super::plan::plan_candidate;
#[cfg(test)]
use super::runtime::{ApplyFailure, host_steps};
#[cfg(test)]
use super::state::{
    AdoptedTree, AppliedRecord, ApplyAuthorization, Feedback, LastFailure, Persisted,
    SIM_INTERFACES,
};
use super::state::{
    Backend, PREVIEW_TTL_MS, Preview, candidate_parts, concretize, mark_changed, new_profile,
    settings_from_inherited, validate_with_caps,
};
use super::validate::is_valid;
use crate::features::common::Severity;
use crate::features::common::{Diagnostic, FeaturePhase, FeatureReply, RequestEnvelope};
use serde_json::{Value, json};
#[cfg(test)]
use std::sync::atomic::{AtomicU64, Ordering};

const YAML_LIMIT: usize = 2_000_000;
const TEXT_LIMIT: usize = 200;

fn preview_digest(
    profile_id: &str,
    base_revision: u64,
    candidate_revision: u64,
    settings_digest: &str,
    plan_digest: &str,
) -> String {
    digest(&json!({
        "profile_id": profile_id, "base_revision": base_revision,
        "candidate_revision": candidate_revision,
        "settings_digest": settings_digest, "plan_digest": plan_digest,
    }))
}

fn legacy_policy_rows(value: Option<&Value>) -> Option<Vec<Value>> {
    let value = value?;
    let mut out = Vec::new();
    if let Some(map) = value.as_object() {
        for (pattern, servers) in map {
            let values: Vec<Value> = match servers {
                Value::String(s) => vec![json!(s)],
                Value::Array(a) => a.clone(),
                _ => return None,
            };
            out.push(json!({"pattern": pattern, "servers": values}));
        }
        return Some(out);
    }
    let items = value.as_array()?;
    for item in items {
        if let Some(pair) = item.as_array() {
            let pattern = pair.first()?.as_str()?;
            let values: Vec<Value> = match pair.get(1)? {
                Value::String(s) => vec![json!(s)],
                Value::Array(a) => a.clone(),
                _ => return None,
            };
            out.push(json!({"pattern": pattern, "servers": values}));
        } else {
            let pattern = item.get("pattern")?.as_str()?;
            let values: Vec<Value> = match item.get("servers")? {
                Value::String(s) => vec![json!(s)],
                Value::Array(a) => a.clone(),
                _ => return None,
            };
            out.push(json!({"pattern": pattern, "servers": values}));
        }
    }
    Some(out)
}

fn hostname_resolver(server: &str) -> bool {
    let Some((_, rest)) = server.split_once("://") else {
        return false;
    };
    let authority = rest.split('/').next().unwrap_or("");
    let host = authority.rsplit('@').next().unwrap_or(authority);
    let host = if host.starts_with('[') {
        host.trim_start_matches('[').split(']').next().unwrap_or("")
    } else {
        host.split(':').next().unwrap_or("")
    };
    !host.is_empty() && host.parse::<std::net::IpAddr>().is_err()
}

fn warning(code: &str, message: &str) -> Diagnostic {
    Diagnostic::new(code, "", Severity::Warning, message)
}

#[cfg(test)]
fn is_sha256_hex(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// The caller is a host adapter holding a real compat FeatureReply. Only a
/// successful finalize data payload of the documented shape is evidence.
#[cfg(test)]
fn finalize_evidence(finalize: &Value, profile_id: &str) -> Option<(String, String, u64, i64)> {
    if finalize.get("stage").and_then(Value::as_str) != Some("confirm")
        || finalize.get("applied").and_then(Value::as_bool) != Some(false)
    {
        return None;
    }
    let digest = finalize
        .get("digest")
        .and_then(Value::as_str)
        .filter(|s| is_sha256_hex(s))?;
    let binding = finalize.pointer("/summary/binding")?;
    if binding.get("profile_id").and_then(Value::as_str) != Some(profile_id) {
        return None;
    }
    let tree_digest = binding
        .get("candidate_tree_sha256")
        .and_then(Value::as_str)
        .filter(|s| is_sha256_hex(s))?;
    let state_revision = finalize
        .get("state_revision")
        .and_then(Value::as_u64)
        .filter(|v| *v > 0)?;
    let expires_at = finalize.get("expires_at").and_then(Value::as_i64)?;
    Some((
        tree_digest.to_owned(),
        digest.to_owned(),
        state_revision,
        expires_at,
    ))
}

/// Confirm must echo the finalize digest and advance the compat state
/// revision by exactly one. Its summary still carries the frozen finalize
/// binding, which must name the same profile and screened tree.
#[cfg(test)]
fn confirm_evidence(
    confirm: &Value,
    profile_id: &str,
    digest: &str,
    finalize_revision: u64,
    tree_digest: &str,
) -> Result<u64, &'static str> {
    if confirm.get("stage").and_then(Value::as_str) != Some("applied")
        || confirm.get("applied").and_then(Value::as_bool) != Some(true)
    {
        return Err("compat.authorization_invalid");
    }
    if confirm.get("digest").and_then(Value::as_str) != Some(digest) {
        return Err("compat.authorization_mismatch");
    }
    let binding = confirm
        .pointer("/summary/binding")
        .ok_or("compat.authorization_invalid")?;
    if binding.get("profile_id").and_then(Value::as_str) != Some(profile_id)
        || binding.get("candidate_tree_sha256").and_then(Value::as_str) != Some(tree_digest)
    {
        return Err("compat.authorization_invalid");
    }
    let revision = confirm
        .get("state_revision")
        .and_then(Value::as_u64)
        .ok_or("compat.authorization_invalid")?;
    if revision
        != finalize_revision
            .checked_add(1)
            .ok_or("compat.authorization_invalid")?
    {
        return Err("compat.authorization_mismatch");
    }
    Ok(revision)
}

impl Backend {
    fn bump_and_refresh(&mut self) {
        let caps = self.caps();
        let p = self.active_mut();
        p.bump();
        p.diagnostics = validate_with_caps(p, &caps);
    }

    fn validation_failure(&self, env: &RequestEnvelope) -> FeatureReply {
        self.reply_fail(
            env,
            "validation.failed",
            "Fix the highlighted fields.",
            (
                false,
                false,
                self.active().diagnostics.clone(),
                FeaturePhase::Validate,
            ),
        )
    }

    #[cfg(test)]
    fn remember_failure(&mut self, payload: &Value, env: &RequestEnvelope, code: &str) {
        self.state.last_failure = Some(LastFailure {
            action: "apply".into(),
            payload: payload.clone(),
            request_id: env.request_id.clone(),
            code: code.into(),
        });
    }

    pub(super) fn execute(
        &mut self,
        action: &str,
        env: &RequestEnvelope,
        payload: &Value,
    ) -> FeatureReply {
        if action != "context" {
            if let Some(pid) = env.profile_id.as_deref()
                && pid != self.state.active
            {
                return self.reply_fail(
                    env,
                    "profile.mismatch",
                    "The request targets a profile that is not active.",
                    (false, true, Vec::new(), FeaturePhase::Failed),
                );
            }
            // These commands act on the latest backend draft/state and carry
            // no stale preview binding. Newer UI edits may have advanced the
            // revision before an older-render Save/Preview click is dequeued.
            let latest_state_only = matches!(
                action,
                "view" | "edit" | "save" | "preview" | "source" | "reset" | "discard" | "cancel"
            );
            if !latest_state_only && env.base_revision != self.active().revision {
                return self.reply_fail(
                    env,
                    "revision.conflict",
                    "The settings changed since this request was prepared; reload the snapshot.",
                    (false, true, Vec::new(), FeaturePhase::Failed),
                );
            }
        }
        match action {
            "context" => self.act_context(env, payload),
            "edit" => self.act_edit(env, payload),
            "source" => self.act_source(env, payload),
            "save" => self.act_save(env),
            "discard" => self.act_discard(env),
            "reset_defaults" => self.act_reset(env),
            "preview" => self.act_preview(env),
            "apply" => self.act_apply(env, payload),
            // Compatibility evidence is accepted only through the host-only
            // crate API. An ordinary feature message, including one produced
            // by the UI, must never be able to authorize its own preview.
            "authorize_apply" | "adopt_final" => self.reply_fail(
                env,
                "compat.host_only",
                "Compatibility authorization must be supplied by the host adapter.",
                (false, true, Vec::new(), FeaturePhase::Failed),
            ),
            "cancel" => self.act_cancel(env),
            "retry" => self.act_retry(env),
            "view" => self.act_view(env, payload),
            "migrate" => self.act_migrate(env, payload),
            #[cfg(test)]
            "simulate" => self.act_simulate(env, payload),
            #[cfg(test)]
            "release" => self.act_release(env),
            #[cfg(test)]
            "recover" => self.act_recover(env),
            _ => self.reply_fail(
                env,
                "unknown_action",
                "Unknown network action.",
                (false, false, Vec::new(), FeaturePhase::Failed),
            ),
        }
    }

    pub(super) fn act_plan(&self, env: &RequestEnvelope, payload: &Value) -> FeatureReply {
        let candidate = match payload.get("candidate") {
            Some(c) => c.clone(),
            None => self.active().candidate.clone(),
        };
        let (pid, cand_rev, inherited) = match candidate_parts(&candidate) {
            Ok(v) => v,
            Err(code) => {
                return self.reply_fail(
                    env,
                    code,
                    "Invalid candidate.",
                    (false, true, Vec::new(), FeaturePhase::Validate),
                );
            }
        };
        let settings = match payload.get("settings") {
            Some(s) => s.clone(),
            None => self.active().draft.clone(),
        };
        let temp = super::state::Profile {
            candidate: candidate.clone(),
            inherited,
            draft: settings.clone(),
            saved: None,
            source: "custom".into(),
            saved_source: "custom".into(),
            revision: 0,
            diagnostics: Vec::new(),
            preview: None,
            applied: None,
            view: Default::default(),
            explicit: Default::default(),
            saved_explicit: Default::default(),
            custom_draft: Some(settings.clone()),
            custom_explicit: Default::default(),
            provenance_v2: true,
            host_settings: None,
            host_baseline: None,
        };
        let concrete = concretize(&temp, &settings);
        let caps = self.caps();
        let diags = super::validate::validate(&concrete, &caps);
        if !is_valid(&diags) {
            let mut r = self.reply_fail(
                env,
                "validation.failed",
                "Fix the highlighted fields.",
                (false, false, diags.clone(), FeaturePhase::Validate),
            );
            if let Some(o) = r.data.as_object_mut() {
                o.insert("diagnostics".into(), json!(diags));
            }
            return r;
        }
        let (plan, plan_digest) = match plan_candidate(&candidate, &concrete) {
            Ok(v) => v,
            Err(_) => {
                return self.reply_fail(
                    env,
                    "plan.failed",
                    "The candidate could not be planned.",
                    (false, false, Vec::new(), FeaturePhase::Failed),
                );
            }
        };
        let settings_digest = digest(&concrete);
        let combined = preview_digest(
            &pid,
            env.base_revision,
            cand_rev,
            &settings_digest,
            &plan_digest,
        );
        let mut out_env = env.clone();
        out_env.phase = FeaturePhase::Done;
        out_env.profile_id = Some(pid);
        let mut r = FeatureReply::ok(
            out_env,
            "network",
            json!({
                "candidate": plan, "digest": combined, "plan_digest": plan_digest,
                "settings_digest": settings_digest, "diagnostics": diags,
            }),
        );
        r.digest = Some(combined);
        r.diagnostics = diags;
        r
    }

    fn act_context(&mut self, env: &RequestEnvelope, payload: &Value) -> FeatureReply {
        if payload.get("candidate").is_none() && payload.get("tree").is_none() {
            let Some(raw) = payload.get("files_dns") else {
                return self.reply_fail(
                    env,
                    "invalid_payload",
                    "A candidate is required.",
                    (false, false, Vec::new(), FeaturePhase::Failed),
                );
            };
            let Ok(settings) = clashlite_common::from_json_value::<crate::dns::Settings>(raw)
            else {
                return self.reply_fail(
                    env,
                    "invalid_payload",
                    "files_dns is not a DNS settings document.",
                    (false, false, Vec::new(), FeaturePhase::Failed),
                );
            };
            self.sync_host_baseline(raw.clone(), &settings);
            return self.reply_ok(
                env,
                json!({"synced": true, "revision": self.active().revision}),
                self.active().diagnostics.clone(),
                None,
            );
        }
        let candidate = match payload.get("candidate") {
            Some(c) => c.clone(),
            None if payload.get("tree").is_some() => payload.clone(),
            None => {
                return self.reply_fail(
                    env,
                    "invalid_payload",
                    "A candidate is required.",
                    (false, false, Vec::new(), FeaturePhase::Failed),
                );
            }
        };
        let (pid, rev, inherited) = match candidate_parts(&candidate) {
            Ok(v) => v,
            Err(code) => {
                return self.reply_fail(
                    env,
                    code,
                    "Invalid candidate.",
                    (false, true, Vec::new(), FeaturePhase::Failed),
                );
            }
        };
        if let Some(ep) = env.profile_id.as_deref()
            && ep != pid
        {
            return self.reply_fail(
                env,
                "profile.mismatch",
                "The candidate belongs to another profile.",
                (false, true, Vec::new(), FeaturePhase::Failed),
            );
        }
        let caps = self.caps();
        if let Some(existing) = self.state.profiles.get(&pid) {
            let existing_rev = existing.candidate_revision();
            if rev < existing_rev {
                return self.reply_fail(
                    env,
                    "candidate.stale",
                    "A newer candidate is already installed for this profile.",
                    (false, true, Vec::new(), FeaturePhase::Failed),
                );
            }
            if rev == existing_rev
                && digest(
                    &existing
                        .candidate
                        .get("tree")
                        .cloned()
                        .unwrap_or(Value::Null),
                ) != digest(&candidate.get("tree").cloned().unwrap_or(Value::Null))
            {
                return self.reply_fail(
                    env,
                    "candidate.conflict",
                    "Two different candidates claim the same revision; the installed one was kept.",
                    (false, true, Vec::new(), FeaturePhase::Failed),
                );
            }
            if existing.candidate == candidate {
                let switched = self.state.active != pid;
                if switched {
                    // A preview belongs to the profile that was active when it
                    // was made. Leaving it behind would let an old authorization
                    // be replayed after a later switch back.
                    if let Some(old) = self.state.profiles.get_mut(&self.state.active) {
                        old.preview = None;
                    }
                }
                self.state.active = pid.clone();
                self.refresh_all_diagnostics();
                return self.reply_ok(env, json!({"switched": switched, "reused": true, "candidate_revision": existing_rev}), Vec::new(), None);
            }
            let mut inherit_draft = false;
            {
                let p = self.state.profiles.get_mut(&pid).expect("existing profile");
                p.candidate = candidate.clone();
                p.inherited = inherited;
                if p.source == "inherit" {
                    inherit_draft = true;
                    p.draft = settings_from_inherited(p, &caps);
                }
                p.bump();
                p.diagnostics = validate_with_caps(p, &caps);
            }
            let _ = inherit_draft;
            if self.state.active != pid
                && let Some(old) = self.state.profiles.get_mut(&self.state.active)
            {
                old.preview = None;
            }
            self.state.active = pid.clone();
            self.refresh_all_diagnostics();
            return self.reply_ok(env, json!({"switched": true, "reused": true, "candidate_revision": rev, "candidate_updated": true}), Vec::new(), None);
        }
        if self.state.active != pid
            && let Some(old) = self.state.profiles.get_mut(&self.state.active)
        {
            old.preview = None;
        }
        let p = new_profile(candidate, inherited, &caps);
        self.state.profiles.insert(pid.clone(), p);
        self.state.active = pid.clone();
        self.refresh_all_diagnostics();
        self.reply_ok(
            env,
            json!({"switched": true, "reused": false, "candidate_revision": rev}),
            Vec::new(),
            None,
        )
    }

    fn act_edit(&mut self, env: &RequestEnvelope, payload: &Value) -> FeatureReply {
        let settings = if let Some(patches) = payload.get("patch") {
            let mut draft = self.active().draft.clone();
            if let Err(conflict_path) = apply_patches(&mut draft, patches) {
                if let Some(path) = conflict_path {
                    // Never overwrite a concurrently changed value or array
                    // suffix. The persisted draft stays byte-for-byte intact.
                    // A conflict is a user-visible recovery notice; successful
                    // host persistence clears transient notices, so keep this
                    // in the bounded notice ring instead.
                    self.push_notice("edit.conflict");
                    let d = Diagnostic::new(
                        "edit.conflict",
                        &path,
                        Severity::Error,
                        "This field changed after the edit started; reload before trying again.",
                    );
                    return self.reply_fail(
                        env,
                        "edit.conflict",
                        "This field changed after the edit started; reload before trying again.",
                        (false, true, vec![d], FeaturePhase::Failed),
                    );
                }
                return self.reply_fail(
                    env,
                    "invalid_payload",
                    "Each patch needs a dns/tun/ipv6 path and a value.",
                    (false, false, Vec::new(), FeaturePhase::Failed),
                );
            }
            draft
        } else {
            match payload.get("settings") {
                Some(s)
                    if s.is_object()
                        && s.get("dns").is_some_and(Value::is_object)
                        && s.get("tun").is_some_and(Value::is_object) =>
                {
                    s.clone()
                }
                _ => {
                    return self.reply_fail(
                        env,
                        "invalid_payload",
                        "A settings object with dns and tun objects is required.",
                        (false, false, Vec::new(), FeaturePhase::Failed),
                    );
                }
            }
        };
        if settings == self.active().draft {
            return self.reply_ok(
                env,
                json!({"changed": false}),
                self.active().diagnostics.clone(),
                None,
            );
        }
        let caps = self.caps();
        let old = self.active().clone();
        let prior = if old.source == "custom" {
            old.explicit.clone()
        } else {
            serde_json::Map::new()
        };
        let explicit = mark_changed(&old.draft, &settings, prior);
        self.state.notices.retain(|n| n != "edit.conflict");
        let p = self.active_mut();
        p.draft = settings;
        p.source = "custom".into();
        p.explicit = explicit.clone();
        p.custom_draft = Some(p.draft.clone());
        p.custom_explicit = explicit;
        p.bump();
        p.diagnostics = validate_with_caps(p, &caps);
        let diags = p.diagnostics.clone();
        self.reply_ok(env, json!({"changed": true}), diags, None)
    }

    fn act_source(&mut self, env: &RequestEnvelope, payload: &Value) -> FeatureReply {
        let Some(src) = payload
            .get("source")
            .and_then(Value::as_str)
            .and_then(Source::parse)
        else {
            return self.reply_fail(
                env,
                "invalid_payload",
                "source must be recommended, inherit or custom.",
                (false, false, Vec::new(), FeaturePhase::Failed),
            );
        };
        let caps = self.caps();
        let current = self.active().clone();
        let label = src.as_str();
        if current.source == label {
            return self.reply_ok(
                env,
                json!({"changed": false, "source": label}),
                current.diagnostics.clone(),
                None,
            );
        }
        let new_draft = match src {
            Source::Recommended => super::model::recommended(&caps),
            Source::Inherit => settings_from_inherited(&current, &caps),
            Source::Custom => current
                .custom_draft
                .clone()
                .unwrap_or_else(|| current.draft.clone()),
        };
        let mut extra = Vec::new();
        if matches!(src, Source::Inherit)
            && current.inherited.dns.is_empty()
            && current.inherited.ipv6.is_none()
        {
            extra.push(warning(
                "dns.inherit_empty",
                "The candidate exposes no inheritable DNS or IPv6 settings.",
            ));
        }
        let p = self.active_mut();
        p.draft = new_draft;
        p.source = label.to_owned();
        if src == Source::Custom {
            p.explicit = current.custom_explicit.clone();
            p.custom_draft = Some(p.draft.clone());
        } else {
            p.explicit.clear();
            // Retain the custom draft byte-for-byte while previewing a preset.
            // A profile that never edited before still gets a durable slot so
            // a restart cannot erase its eventual custom preference.
            if p.custom_draft.is_none() {
                p.custom_draft = Some(super::model::recommended(&caps));
            }
        }
        p.bump();
        p.diagnostics = validate_with_caps(p, &caps);
        let mut diags = p.diagnostics.clone();
        diags.extend(extra);
        self.reply_ok(env, json!({"changed": true, "source": label}), diags, None)
    }

    fn act_save(&mut self, env: &RequestEnvelope) -> FeatureReply {
        self.refresh_diags();
        if !is_valid(&self.active().diagnostics) {
            return self.validation_failure(env);
        }
        if self.active().saved.as_ref() == Some(&self.active().draft) {
            self.active_mut().saved_source = self.active().source.clone();
            self.active_mut().saved_explicit = self.active().explicit.clone();
            return self.reply_ok(
                env,
                json!({"saved": true, "changed": false}),
                self.active().diagnostics.clone(),
                None,
            );
        }
        let draft = self.active().draft.clone();
        let source = self.active().source.clone();
        let explicit = self.active().explicit.clone();
        let p = self.active_mut();
        p.saved = Some(draft);
        p.saved_source = source;
        p.saved_explicit = explicit;
        p.bump();
        let diags = p.diagnostics.clone();
        self.reply_ok(env, json!({"saved": true, "changed": true}), diags, None)
    }

    fn act_discard(&mut self, env: &RequestEnvelope) -> FeatureReply {
        let caps = self.caps();
        let p = self.active().clone();
        let saved = p.saved_or_default(&caps);
        if p.draft == saved && p.source == p.saved_source {
            return self.reply_ok(env, json!({"discarded": false}), p.diagnostics, None);
        }
        let p = self.active_mut();
        p.draft = saved;
        p.source = p.saved_source.clone();
        p.explicit = p.saved_explicit.clone();
        if p.source == "custom" {
            p.custom_draft = Some(p.draft.clone());
            p.custom_explicit = p.explicit.clone();
        }
        p.bump();
        p.diagnostics = validate_with_caps(p, &caps);
        let diags = p.diagnostics.clone();
        self.reply_ok(env, json!({"discarded": true}), diags, None)
    }

    fn act_reset(&mut self, env: &RequestEnvelope) -> FeatureReply {
        let caps = self.caps();
        let new = super::model::recommended(&caps);
        if self.active().draft == new && self.active().source == "recommended" {
            return self.reply_ok(
                env,
                json!({"reset": false}),
                self.active().diagnostics.clone(),
                None,
            );
        }
        let p = self.active_mut();
        p.draft = new;
        p.source = "recommended".into();
        p.explicit.clear();
        if p.custom_draft.is_none() {
            p.custom_draft = Some(super::model::recommended(&caps));
        }
        p.bump();
        p.diagnostics = validate_with_caps(p, &caps);
        let diags = p.diagnostics.clone();
        self.reply_ok(env, json!({"reset": true}), diags, None)
    }

    fn act_preview(&mut self, env: &RequestEnvelope) -> FeatureReply {
        self.refresh_diags();
        if !is_valid(&self.active().diagnostics) {
            return self.validation_failure(env);
        }
        let caps = self.caps();
        let p = self.active().clone();
        if p.draft != p.saved_or_default(&caps) {
            return self.reply_fail(
                env,
                "draft.unsaved",
                "Save the draft before planning it.",
                (false, false, Vec::new(), FeaturePhase::Failed),
            );
        }
        let concrete = concretize(&p, &p.draft);
        let (plan, plan_digest) = match plan_candidate(&p.candidate, &concrete) {
            Ok(v) => v,
            Err(_) => {
                return self.reply_fail(
                    env,
                    "plan.failed",
                    "The settings could not be planned.",
                    (false, false, Vec::new(), FeaturePhase::Failed),
                );
            }
        };
        let settings_digest = digest(&concrete);
        let cand_rev = p.candidate_revision();
        let combined = preview_digest(
            &self.state.active,
            p.revision,
            cand_rev,
            &settings_digest,
            &plan_digest,
        );
        let now = self.now_ms();
        let preview = Preview {
            digest: combined.clone(),
            plan_digest: plan_digest.clone(),
            settings_digest: settings_digest.clone(),
            base_revision: p.revision,
            candidate_revision: cand_rev,
            created_ms: now,
            expires_ms: now.saturating_add(PREVIEW_TTL_MS),
            plan: plan.clone(),
            authorization: None,
        };
        self.active_mut().preview = Some(preview.clone());
        let mut diags = p.diagnostics.clone();
        diags.extend(vec![warning(
            "preview.ready",
            "Preview prepared. Applying updates the local service configuration.",
        )]);
        self.reply_ok(
            env,
            json!({
                "digest": combined, "plan_digest": plan_digest, "settings_digest": settings_digest,
                "expires_ms": preview.expires_ms, "expires_in_ms": PREVIEW_TTL_MS,
                "candidate": plan,
            }),
            diags,
            Some(combined),
        )
    }

    #[cfg(test)]
    fn host_commit(
        &mut self,
        before: Persisted,
        action: &str,
        env: &RequestEnvelope,
        reply: FeatureReply,
    ) -> FeatureReply {
        let code = if reply.ok {
            None
        } else {
            reply.diagnostics.first().map(|d| d.code.clone())
        };
        self.state.feedback = Some(Feedback {
            action: action.to_owned(),
            request_id: env.request_id.clone(),
            ok: reply.ok,
            phase: reply.envelope.phase,
            diagnostics: reply.diagnostics.clone(),
            code,
            at_ms: self.now_ms(),
        });
        // Deliberately do not add host evidence to the ordinary request memo:
        // a replay through FeatureCommand must never acquire host authority.
        if let Err(code) = self.persist() {
            self.state = before;
            self.transient_notices.push(code.to_owned());
            return self.reply_fail(
                env,
                "state.write_failed",
                "The change could not be saved; the previous state was kept.",
                (true, false, Vec::new(), FeaturePhase::Failed),
            );
        }
        self.transient_notices.clear();
        reply
    }

    #[cfg(test)]
    fn host_env(&self, profile_id: &str) -> RequestEnvelope {
        static HOST_REQ: AtomicU64 = AtomicU64::new(1);
        RequestEnvelope::new(
            format!("host-network-{}", HOST_REQ.fetch_add(1, Ordering::Relaxed)),
            Some(profile_id.to_owned()),
            self.active().revision,
        )
    }

    #[cfg(test)]
    fn host_profile_check(&self, env: &RequestEnvelope, profile_id: &str) -> Option<FeatureReply> {
        (profile_id.is_empty() || profile_id != self.state.active).then(|| {
            self.reply_fail(
                env,
                "profile.mismatch",
                "The host evidence targets a profile that is not active.",
                (false, true, Vec::new(), FeaturePhase::Failed),
            )
        })
    }

    /// Test-only validation seam for a successful compat finalize reply's
    /// data. JSON alone is forgeable; this is compiled out of production.
    #[cfg(test)]
    pub(super) fn host_authorize(
        &mut self,
        profile_id: &str,
        preview_digest: &str,
        finalize: &Value,
    ) -> FeatureReply {
        let env = self.host_env(profile_id);
        if let Some(r) = self.host_profile_check(&env, profile_id) {
            return r;
        }
        let Some((tree_digest, compat_digest, state_revision, expires_at)) =
            finalize_evidence(finalize, profile_id)
        else {
            return self.reply_fail(
                &env,
                "compat.authorization_invalid",
                "A successful compat finalize result for this profile is required.",
                (false, true, Vec::new(), FeaturePhase::Failed),
            );
        };
        let payload = json!({
            "digest": preview_digest, "tree_digest": tree_digest, "compat_digest": compat_digest,
            "compat_state_revision": state_revision, "compat_expires_at": expires_at,
        });
        let before = self.state.clone();
        let reply = self.act_authorize(&env, &payload);
        self.host_commit(before, "authorize_apply", &env, reply)
    }

    /// Test-only validation seam for finalize data followed by the exact data
    /// from a successful compat confirm. The confirmed YAML is parsed, its
    /// screened tree is checked against the finalize binding, and only the
    /// DNS/TUN/IPv6 projection is retained. YAML and root secrets never enter
    /// persisted state, replies, notices or the snapshot.
    #[cfg(test)]
    pub(super) fn host_adopt(
        &mut self,
        profile_id: &str,
        preview_digest: &str,
        finalize: &Value,
        confirm: &Value,
    ) -> FeatureReply {
        let env = self.host_env(profile_id);
        if let Some(r) = self.host_profile_check(&env, profile_id) {
            return r;
        }
        let Some((tree_digest, compat_digest, state_revision, _expires_at)) =
            finalize_evidence(finalize, profile_id)
        else {
            return self.reply_fail(
                &env,
                "compat.authorization_invalid",
                "A successful compat finalize result for this profile is required.",
                (false, true, Vec::new(), FeaturePhase::Failed),
            );
        };
        let confirm_revision = match confirm_evidence(
            confirm,
            profile_id,
            &compat_digest,
            state_revision,
            &tree_digest,
        ) {
            Ok(v) => v,
            Err(code) => {
                return self.reply_fail(
                    &env,
                    code,
                    "The compat confirm result does not match the finalized candidate.",
                    (false, true, Vec::new(), FeaturePhase::Failed),
                );
            }
        };
        let payload = json!({
            "digest": preview_digest, "tree_digest": tree_digest, "compat_digest": compat_digest,
            "compat_state_revision": confirm_revision,
            "final_yaml": confirm.get("final_yaml").cloned().unwrap_or(Value::Null),
        });
        let before = self.state.clone();
        let reply = self.act_adopt_final(&env, &payload);
        self.host_commit(before, "adopt_final", &env, reply)
    }

    /// Bind the host's successful compat finalize to this immutable preview.
    /// This module never calls the compat kernel; it only checks the evidence
    /// passed back from the host and fails closed if it no longer matches.
    #[cfg(test)]
    fn act_authorize(&mut self, env: &RequestEnvelope, payload: &Value) -> FeatureReply {
        let p = self.active().clone();
        let Some(pv) = p.preview.clone() else {
            return self.reply_fail(
                env,
                "preview.missing",
                "Prepare a preview before authorizing it.",
                (false, false, Vec::new(), FeaturePhase::Failed),
            );
        };
        let Some(supplied_digest) = payload.get("digest").and_then(Value::as_str) else {
            return self.reply_fail(
                env,
                "invalid_payload",
                "digest is required.",
                (false, false, Vec::new(), FeaturePhase::Failed),
            );
        };
        if supplied_digest != pv.digest {
            return self.reply_fail(
                env,
                "preview.digest_mismatch",
                "The authorization targets another preview.",
                (false, true, Vec::new(), FeaturePhase::Failed),
            );
        }
        let now = self.now_ms();
        if now >= pv.expires_ms
            || pv.base_revision != p.revision
            || pv.candidate_revision != p.candidate_revision()
        {
            return self.reply_fail(
                env,
                "preview.expired",
                "The preview expired or changed; prepare a new one.",
                (false, true, Vec::new(), FeaturePhase::Failed),
            );
        }
        let caps = self.caps();
        if p.draft != p.saved_or_default(&caps) || !is_valid(&p.diagnostics) {
            return self.reply_fail(
                env,
                "preview.stale",
                "Save the current draft and prepare a preview again.",
                (false, true, Vec::new(), FeaturePhase::Failed),
            );
        }
        let concrete = concretize(&p, &p.draft);
        let current = match plan_candidate(&p.candidate, &concrete) {
            Ok((_, pd)) => preview_digest(
                &self.state.active,
                p.revision,
                p.candidate_revision(),
                &digest(&concrete),
                &pd,
            ),
            Err(_) => String::new(),
        };
        let tree_now = current == pv.digest && pv.plan_digest == digest(&pv.plan["tree"]);
        if !tree_now {
            return self.reply_fail(
                env,
                "preview.stale",
                "The planned tree changed; prepare a new preview.",
                (false, true, Vec::new(), FeaturePhase::Failed),
            );
        }
        let hex_ok = |s: Option<&Value>| {
            s.and_then(Value::as_str).is_some_and(|x| {
                x.len() == 64
                    && x.bytes()
                        .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
            })
        };
        let Some(tree_digest) = payload.get("tree_digest").and_then(Value::as_str) else {
            return self.reply_fail(
                env,
                "compat.authorization_invalid",
                "tree_digest is required.",
                (false, false, Vec::new(), FeaturePhase::Failed),
            );
        };
        if !hex_ok(payload.get("tree_digest")) || !hex_ok(payload.get("compat_digest")) {
            return self.reply_fail(
                env,
                "compat.authorization_invalid",
                "The authorization digests must be lowercase SHA-256 hex.",
                (false, false, Vec::new(), FeaturePhase::Failed),
            );
        }
        let Some(state_revision) = payload
            .get("compat_state_revision")
            .and_then(Value::as_u64)
            .filter(|v| *v > 0)
        else {
            return self.reply_fail(
                env,
                "compat.authorization_invalid",
                "compat_state_revision must be positive.",
                (false, false, Vec::new(), FeaturePhase::Failed),
            );
        };
        let Some(expires_at) = payload
            .get("compat_expires_at")
            .and_then(Value::as_i64)
            .filter(|v| *v > now)
        else {
            return self.reply_fail(
                env,
                "compat.authorization_expired",
                "The compatibility candidate is expired; finalize it again.",
                (false, true, Vec::new(), FeaturePhase::Failed),
            );
        };
        // Finalize screens the candidate and therefore hashes a different tree
        // than this module's unscreened plan. Bind that exact reported hash here;
        // actual writes are unlocked only by adopting the confirmed YAML below.
        let authorization = ApplyAuthorization {
            tree_digest: tree_digest.to_owned(),
            compat_digest: payload["compat_digest"].as_str().unwrap_or("").to_owned(),
            compat_state_revision: state_revision,
            compat_expires_at: expires_at,
            adopted: None,
        };
        if let Some(slot) = self.active_mut().preview.as_mut() {
            slot.authorization = Some(authorization.clone());
        }
        let mut out = self.reply_ok(env, json!({"authorized": true, "finalize_bound": true, "adopted": false, "digest": pv.digest, "tree_digest": tree_digest, "compat_digest": authorization.compat_digest, "compat_state_revision": state_revision}), Vec::new(), None);
        if let Some(o) = out.data.as_object_mut() {
            o.insert("authorization_revision".into(), json!(p.revision));
        }
        out
    }

    /// Adopt the confirmed compatibility YAML only after proving that its
    /// screened tree is the tree finalize bound. Only the DNS/TUN/IPv6 subtrees
    /// used by the simulated host are retained; the YAML and root secrets are not.
    #[cfg(test)]
    fn act_adopt_final(&mut self, env: &RequestEnvelope, payload: &Value) -> FeatureReply {
        let p = self.active().clone();
        let Some(pv) = p.preview.clone() else {
            return self.reply_fail(
                env,
                "preview.missing",
                "Prepare a preview before adopting a confirmed tree.",
                (false, false, Vec::new(), FeaturePhase::Failed),
            );
        };
        let supplied_digest = payload.get("digest").and_then(Value::as_str).unwrap_or("");
        if supplied_digest.is_empty() {
            return self.reply_fail(
                env,
                "preview.digest_missing",
                "The preview digest is required.",
                (false, false, Vec::new(), FeaturePhase::Failed),
            );
        }
        if supplied_digest != pv.digest {
            return self.reply_fail(
                env,
                "preview.digest_mismatch",
                "The adoption targets another preview.",
                (false, true, Vec::new(), FeaturePhase::Failed),
            );
        }
        let now = self.now_ms();
        if now >= pv.expires_ms
            || pv.base_revision != p.revision
            || pv.candidate_revision != p.candidate_revision()
        {
            return self.reply_fail(
                env,
                "preview.expired",
                "The preview expired or changed; prepare a new one.",
                (false, true, Vec::new(), FeaturePhase::Failed),
            );
        }
        let Some(mut auth) = pv.authorization.clone() else {
            return self.reply_fail(
                env,
                "compat.authorization_required",
                "Finalize and bind the compatibility candidate before adopting its confirmed tree.",
                (false, true, Vec::new(), FeaturePhase::Failed),
            );
        };
        if auth.compat_expires_at <= now {
            return self.reply_fail(
                env,
                "compat.authorization_expired",
                "The compatibility candidate expired; finalize it again.",
                (false, true, Vec::new(), FeaturePhase::Failed),
            );
        }
        let echo_digest = payload.get("compat_digest").and_then(Value::as_str);
        let echo_tree = payload.get("tree_digest").and_then(Value::as_str);
        let echo_revision = payload.get("compat_state_revision").and_then(Value::as_u64);
        if echo_digest.is_none() || echo_tree.is_none() || echo_revision.is_none() {
            return self.reply_fail(
                env,
                "compat.authorization_required",
                "Adoption must echo the compatibility digest, tree digest and state revision.",
                (false, true, Vec::new(), FeaturePhase::Failed),
            );
        }
        if echo_digest != Some(auth.compat_digest.as_str())
            || echo_tree != Some(auth.tree_digest.as_str())
        {
            return self.reply_fail(
                env,
                "compat.authorization_mismatch",
                "The compatibility evidence differs from the finalized candidate.",
                (false, true, Vec::new(), FeaturePhase::Failed),
            );
        }
        let caps = self.caps();
        if p.draft != p.saved_or_default(&caps) || !is_valid(&p.diagnostics) {
            return self.reply_fail(
                env,
                "preview.stale",
                "Save the current draft and prepare a preview again.",
                (false, true, Vec::new(), FeaturePhase::Failed),
            );
        }
        let concrete = concretize(&p, &p.draft);
        let current = match plan_candidate(&p.candidate, &concrete) {
            Ok((_, pd)) => preview_digest(
                &self.state.active,
                p.revision,
                p.candidate_revision(),
                &digest(&concrete),
                &pd,
            ),
            Err(_) => String::new(),
        };
        if current != pv.digest || pv.plan_digest != digest(&pv.plan["tree"]) {
            return self.reply_fail(
                env,
                "preview.stale",
                "The planned tree changed; prepare a new preview.",
                (false, true, Vec::new(), FeaturePhase::Failed),
            );
        }
        if auth.adopted.is_some() {
            if echo_revision != Some(auth.compat_state_revision) {
                return self.reply_fail(
                    env,
                    "compat.authorization_mismatch",
                    "The confirmed tree was already adopted at another revision.",
                    (false, true, Vec::new(), FeaturePhase::Failed),
                );
            }
            return self.reply_ok(env, json!({"adopted": true, "already_adopted": true, "digest": pv.digest, "tree_digest": auth.tree_digest, "compat_digest": auth.compat_digest, "compat_state_revision": auth.compat_state_revision}), Vec::new(), None);
        }
        // A successful compat confirm increments the state revision once. This
        // prevents promoting an unchecked/finalize-only tree to the write input.
        if echo_revision != auth.compat_state_revision.checked_add(1) {
            return self.reply_fail(
                env,
                "compat.authorization_mismatch",
                "The confirmed state revision must follow the finalized revision.",
                (false, true, Vec::new(), FeaturePhase::Failed),
            );
        }
        let confirm_revision = echo_revision.unwrap_or(0);
        let Some(yaml) = payload.get("final_yaml").and_then(Value::as_str) else {
            return self.reply_fail(
                env,
                "invalid_payload",
                "final_yaml from the confirmed compatibility result is required.",
                (false, false, Vec::new(), FeaturePhase::Failed),
            );
        };
        if yaml.len() > YAML_LIMIT {
            return self.reply_fail(
                env,
                "compat.final_yaml_invalid",
                "The confirmed YAML exceeds the size limit.",
                (false, false, Vec::new(), FeaturePhase::Failed),
            );
        }
        let tree: Value = match serde_yaml::from_str(yaml) {
            Ok(v) => v,
            Err(_) => {
                return self.reply_fail(
                    env,
                    "compat.final_yaml_invalid",
                    "The confirmed YAML could not be parsed.",
                    (false, false, Vec::new(), FeaturePhase::Failed),
                );
            }
        };
        let Some(root) = tree.as_object() else {
            return self.reply_fail(
                env,
                "compat.final_yaml_invalid",
                "The confirmed YAML must be a mapping.",
                (false, false, Vec::new(), FeaturePhase::Failed),
            );
        };
        let (Some(dns), Some(tun), Some(ipv6)) = (
            root.get("dns").filter(|v| v.is_object()),
            root.get("tun").filter(|v| v.is_object()),
            root.get("ipv6").filter(|v| v.is_boolean()),
        ) else {
            return self.reply_fail(
                env,
                "compat.final_yaml_invalid",
                "The confirmed tree needs dns/tun mappings and an IPv6 boolean.",
                (false, false, Vec::new(), FeaturePhase::Failed),
            );
        };
        if digest(&tree) != auth.tree_digest {
            return self.reply_fail(
                env,
                "compat.tree_mismatch",
                "The confirmed tree does not match the finalized tree digest.",
                (false, true, Vec::new(), FeaturePhase::Failed),
            );
        }
        let projection = json!({"dns": dns, "tun": tun, "ipv6": ipv6});
        if host_steps(&json!({"tree": projection})).map_or(true, |s| s.is_empty()) {
            return self.reply_fail(
                env,
                "compat.final_yaml_invalid",
                "The confirmed tree has no usable host settings.",
                (false, false, Vec::new(), FeaturePhase::Failed),
            );
        }
        auth.adopted = Some(AdoptedTree {
            dns: dns.clone(),
            tun: tun.clone(),
            ipv6: ipv6.clone(),
            confirmed_state_revision: confirm_revision,
        });
        auth.compat_state_revision = confirm_revision;
        if let Some(slot) = self.active_mut().preview.as_mut() {
            slot.authorization = Some(auth.clone());
        }
        self.reply_ok(env, json!({"adopted": true, "already_adopted": false, "digest": pv.digest, "tree_digest": auth.tree_digest, "compat_digest": auth.compat_digest, "compat_state_revision": confirm_revision}), Vec::new(), None)
    }

    fn act_apply(&mut self, env: &RequestEnvelope, payload: &Value) -> FeatureReply {
        // There is deliberately no production adapter that can turn external
        // JSON into an apply capability. Reject even a manually crafted state
        // file that contains a prior test authorization; this build only has a
        // simulated recorder, never permission to write real DNS/TUN settings.
        if cfg!(not(test)) {
            let _ = payload;
            return self.reply_fail(
                env,
                "compat.host_only",
                "Applying network settings is unavailable: no production host adapter is wired. No settings were changed.",
                (false, true, Vec::new(), FeaturePhase::Failed),
            );
        }
        #[cfg(test)]
        {
            self.act_apply_sim(env, payload)
        }
        #[cfg(not(test))]
        {
            unreachable!()
        }
    }

    #[cfg(test)]
    fn act_apply_sim(&mut self, env: &RequestEnvelope, payload: &Value) -> FeatureReply {
        let p = self.active().clone();
        let Some(pv) = p.preview.clone() else {
            return self.reply_fail(
                env,
                "preview.missing",
                "Prepare a preview before applying.",
                (false, false, Vec::new(), FeaturePhase::Failed),
            );
        };
        let provided = payload.get("digest").and_then(Value::as_str).unwrap_or("");
        if provided.is_empty() {
            return self.reply_fail(
                env,
                "preview.digest_missing",
                "The preview digest is required.",
                (false, false, Vec::new(), FeaturePhase::Failed),
            );
        }
        if provided != pv.digest {
            return self.reply_fail(
                env,
                "preview.digest_mismatch",
                "The confirmation does not match the prepared preview.",
                (false, true, Vec::new(), FeaturePhase::Failed),
            );
        }
        let stale =
            |this: &mut Self, env: &RequestEnvelope, code: &str, msg: &str| -> FeatureReply {
                let had = this.active().preview.is_some();
                if had {
                    this.bump_and_refresh();
                }
                this.reply_fail(
                    env,
                    code,
                    msg,
                    (false, true, Vec::new(), FeaturePhase::Failed),
                )
            };
        if self.now_ms() >= pv.expires_ms {
            return stale(
                self,
                env,
                "preview.expired",
                "The preview expired; prepare a new one.",
            );
        }
        let Some(auth) = pv.authorization.clone() else {
            return self.reply_fail(
                env,
                "compat.authorization_required",
                "Finalize the compatibility candidate and authorize this preview before applying.",
                (false, true, Vec::new(), FeaturePhase::Failed),
            );
        };
        let Some(adopted) = auth.adopted.clone() else {
            return self.reply_fail(env, "compat.adoption_required", "Confirm the compatibility candidate, then adopt its actual screened tree before applying.", (false, true, Vec::new(), FeaturePhase::Failed));
        };
        let echo_digest = payload
            .get("compat_digest")
            .and_then(Value::as_str)
            .unwrap_or("");
        let echo_tree = payload
            .get("tree_digest")
            .and_then(Value::as_str)
            .unwrap_or("");
        let echo_revision = payload.get("compat_state_revision").and_then(Value::as_u64);
        if echo_digest.is_empty() || echo_tree.is_empty() || echo_revision.is_none() {
            return self.reply_fail(env, "compat.authorization_required", "Apply must echo the compatibility digest, adopted tree digest and confirmed state revision.", (false, true, Vec::new(), FeaturePhase::Failed));
        }
        if echo_digest != auth.compat_digest
            || echo_revision != Some(auth.compat_state_revision)
            || echo_tree != auth.tree_digest
            || adopted.confirmed_state_revision != auth.compat_state_revision
        {
            return self.reply_fail(
                env,
                "compat.authorization_mismatch",
                "The adopted tree evidence changed; review and authorize again.",
                (false, true, Vec::new(), FeaturePhase::Failed),
            );
        }
        if auth.compat_expires_at <= self.now_ms() {
            return self.reply_fail(
                env,
                "compat.authorization_expired",
                "The compatibility authorization no longer covers this preview; finalize it again.",
                (false, true, Vec::new(), FeaturePhase::Failed),
            );
        }
        let now = self.now_ms();
        if pv.base_revision != p.revision {
            return stale(
                self,
                env,
                "preview.stale",
                "The preview is older than the current settings.",
            );
        }
        if p.draft != p.saved_or_default(&self.caps()) {
            return stale(
                self,
                env,
                "draft.unsaved",
                "The draft has unsaved changes; save before previewing again.",
            );
        }
        let caps = self.caps();
        let concrete = concretize(&p, &p.draft);
        let diags = super::validate::validate(&concrete, &caps);
        if !is_valid(&diags) {
            self.active_mut().preview = None;
            self.active_mut().bump();
            return self.reply_fail(
                env,
                "validation.failed",
                "Fix the highlighted fields.",
                (false, false, diags, FeaturePhase::Validate),
            );
        }
        let (plan, plan_digest) = match plan_candidate(&p.candidate, &concrete) {
            Ok(v) => v,
            Err(_) => {
                return stale(
                    self,
                    env,
                    "preview.stale",
                    "The plan changed; prepare a new preview.",
                );
            }
        };
        let settings_digest = digest(&concrete);
        let current = preview_digest(
            &self.state.active,
            p.revision,
            p.candidate_revision(),
            &settings_digest,
            &plan_digest,
        );
        if current != pv.digest
            || plan_digest != pv.plan_digest
            || settings_digest != pv.settings_digest
            || pv.candidate_revision != p.candidate_revision()
        {
            return stale(
                self,
                env,
                "preview.stale",
                "The plan changed; prepare a new preview.",
            );
        }
        if let Some(iface) = self.interface_degraded() {
            let mut r = self.reply_fail(
                env,
                "host.interface_unavailable",
                "The selected interface is not available in the simulated host.",
                (false, true, Vec::new(), FeaturePhase::Failed),
            );
            if let Some(o) = r.data.as_object_mut() {
                o.insert("interface".into(), json!(iface));
            }
            return r;
        }
        if self.state.host.pending_recovery() {
            return self.reply_fail(
                env,
                "host.recovery_required",
                "Recover the previous simulated apply before starting another one.",
                (false, true, Vec::new(), FeaturePhase::Failed),
            );
        }
        let faults = self.state.sim.take_faults();
        if faults.permission_denied {
            self.remember_failure(payload, env, "host.permission_denied");
            return self.reply_fail(
                env,
                "host.permission_denied",
                "The simulated host denied permission. No values were written.",
                (true, false, Vec::new(), FeaturePhase::Failed),
            );
        }
        // Use the screened tree from the confirmed compat result. The unscreened
        // plan remains useful for preview/diff identity only and never becomes
        // the simulated host write input.
        let enforced = json!({"dns": adopted.dns, "tun": adopted.tun, "ipv6": adopted.ipv6});
        let steps = match host_steps(&json!({"tree": enforced})) {
            Ok(s) if !s.is_empty() => s,
            _ => {
                return self.reply_fail(
                    env,
                    "plan.failed",
                    "The confirmed tree contains no host steps.",
                    (false, false, Vec::new(), FeaturePhase::Failed),
                );
            }
        };
        match self.state.host.apply_owned(steps, &faults) {
            Ok(owned) => {
                let new_rev = plan.get("revision").and_then(Value::as_u64).unwrap_or(p.candidate_revision().saturating_add(1));
                let a = self.active_mut();
                a.applied = Some(AppliedRecord {
                    settings: p.draft.clone(), digest: pv.digest.clone(), plan_digest: pv.plan_digest.clone(),
                    applied_at_ms: now, candidate_revision: new_rev,
                    enforced: Some(enforced), enforced_tree_digest: Some(auth.tree_digest.clone()),
                });
                a.bump();
                let owned_count = owned.len();
                self.state.last_failure = None;
                self.reply_ok(env, json!({
                    "applied": true, "compute_only": true, "takeover": "simulated",
                    "candidate_revision": new_rev, "owned_count": owned_count,
                    "digest": pv.digest, "plan_digest": pv.plan_digest,
                    "tree_digest": auth.tree_digest, "enforced_from_confirmed_tree": true,
                }), Vec::new(), Some(pv.digest.clone()))
            }
            Err(ApplyFailure::PermissionDenied) => {
                self.remember_failure(payload, env, "host.permission_denied");
                self.reply_fail(env, "host.permission_denied", "The simulated host denied permission. No values were written.", (true, false, Vec::new(), FeaturePhase::Failed))
            }
            Err(ApplyFailure::ExternalConflict(_)) => self.reply_fail(env, "host.external_conflict", "A recorded value was changed outside this module and is preserved. Release or reconcile before applying.", (false, true, Vec::new(), FeaturePhase::Failed)),
            Err(ApplyFailure::Partial { rolled_back: true, .. }) => {
                self.remember_failure(payload, env, "host.partial_failure");
                self.reply_fail(env, "host.partial_failure", "The simulated apply failed part-way; the previous recorded values were restored. Retry uses the same preview.", (true, false, Vec::new(), FeaturePhase::Failed))
            }
            Err(ApplyFailure::Partial { rolled_back: false, .. }) => self.reply_fail(env, "host.recovery_required", "The simulated apply failed and could not finish rolling back. Recover before continuing.", (false, true, Vec::new(), FeaturePhase::Failed)),
            Err(ApplyFailure::Interrupted { .. }) => self.reply_fail(env, "host.interrupted", "The simulated apply was interrupted. Recover before continuing.", (false, true, Vec::new(), FeaturePhase::Failed)),
            Err(ApplyFailure::NoSteps) => self.reply_fail(env, "plan.failed", "The plan contains no host steps.", (false, false, Vec::new(), FeaturePhase::Failed)),
        }
    }

    fn act_cancel(&mut self, env: &RequestEnvelope) -> FeatureReply {
        if self.active().preview.is_some() {
            self.bump_and_refresh();
            self.reply_ok(env, json!({"cancelled": true}), Vec::new(), None)
        } else {
            self.reply_ok(
                env,
                json!({"cancelled": false, "reason": "preview.missing"}),
                Vec::new(),
                None,
            )
        }
    }

    fn act_retry(&mut self, env: &RequestEnvelope) -> FeatureReply {
        let Some(f) = self.state.last_failure.clone() else {
            return self.reply_fail(
                env,
                "retry.nothing",
                "There is no failed apply to retry.",
                (false, false, Vec::new(), FeaturePhase::Failed),
            );
        };
        if f.action != "apply" {
            return self.reply_fail(
                env,
                "retry.nothing",
                "There is no failed apply to retry.",
                (false, false, Vec::new(), FeaturePhase::Failed),
            );
        }
        self.act_apply(env, &f.payload)
    }

    fn act_view(&mut self, env: &RequestEnvelope, payload: &Value) -> FeatureReply {
        let mut view = self.active().view.clone();
        if let Some(q) = payload.get("policy_query") {
            view.policy_query = if q.is_null() {
                String::new()
            } else if let Some(s) = q.as_str() {
                s.chars().take(TEXT_LIMIT).collect()
            } else {
                return self.reply_fail(
                    env,
                    "invalid_payload",
                    "policy_query must be a string.",
                    (false, false, Vec::new(), FeaturePhase::Failed),
                );
            };
        }
        if let Some(f) = payload.get("focus_path") {
            view.focus_path = if f.is_null() {
                None
            } else if let Some(s) = f.as_str() {
                Some(s.chars().take(TEXT_LIMIT).collect())
            } else {
                return self.reply_fail(
                    env,
                    "invalid_payload",
                    "focus_path must be a string or null.",
                    (false, false, Vec::new(), FeaturePhase::Failed),
                );
            };
        }
        for (key, slot) in [
            ("provenance_open", &mut view.provenance_open),
            ("provenance_details", &mut view.provenance_details),
            ("diagnostics_details", &mut view.diagnostics_details),
            ("sim_open", &mut view.sim_open),
            ("migrate_open", &mut view.migrate_open),
        ] {
            if let Some(v) = payload.get(key) {
                let Some(open) = v.as_bool() else {
                    return self.reply_fail(
                        env,
                        "invalid_payload",
                        "view flags must be booleans.",
                        (false, false, Vec::new(), FeaturePhase::Failed),
                    );
                };
                *slot = open;
            }
        }
        if payload.get("clear_notices").and_then(Value::as_bool) == Some(true) {
            self.state.notices.clear();
        }
        let data = json!({"policy_query": view.policy_query, "focus_path": view.focus_path,
            "provenance_open": view.provenance_open, "provenance_details": view.provenance_details,
            "diagnostics_details": view.diagnostics_details,
            "sim_open": view.sim_open, "migrate_open": view.migrate_open});
        self.active_mut().view = view;
        self.reply_ok(env, data, Vec::new(), None)
    }

    #[cfg(test)]
    fn act_simulate(&mut self, env: &RequestEnvelope, payload: &Value) -> FeatureReply {
        let kind = payload.get("kind").and_then(Value::as_str).unwrap_or("");
        match kind {
            "permission_denied" => {
                self.state.sim.permission_denied = true;
                self.reply_ok(
                    env,
                    json!({"simulated": true, "kind": kind}),
                    Vec::new(),
                    None,
                )
            }
            "partial_failure" => {
                let Some(after) = payload.get("after").and_then(Value::as_u64) else {
                    return self.reply_fail(
                        env,
                        "invalid_payload",
                        "after must be a non-negative integer.",
                        (false, false, Vec::new(), FeaturePhase::Failed),
                    );
                };
                self.state.sim.failure_after = Some(after as usize);
                self.state.sim.rollback_failure = payload
                    .get("rollback_failure")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                self.reply_ok(
                    env,
                    json!({"simulated": true, "kind": kind, "after": after}),
                    Vec::new(),
                    None,
                )
            }
            "crash" => {
                let Some(after) = payload.get("after").and_then(Value::as_u64) else {
                    return self.reply_fail(
                        env,
                        "invalid_payload",
                        "after must be a non-negative integer.",
                        (false, false, Vec::new(), FeaturePhase::Failed),
                    );
                };
                self.state.sim.crash_after = Some(after as usize);
                self.reply_ok(
                    env,
                    json!({"simulated": true, "kind": kind, "after": after}),
                    Vec::new(),
                    None,
                )
            }
            "advance_time" => {
                let Some(ms) = payload.get("ms").and_then(Value::as_i64) else {
                    return self.reply_fail(
                        env,
                        "invalid_payload",
                        "ms must be an integer.",
                        (false, false, Vec::new(), FeaturePhase::Failed),
                    );
                };
                self.state.sim.clock_offset_ms = self.state.sim.clock_offset_ms.saturating_add(ms);
                let now = self.now_ms();
                self.reply_ok(
                    env,
                    json!({"simulated": true, "kind": kind, "now_ms": now}),
                    Vec::new(),
                    None,
                )
            }
            "external_change" => {
                let Some(key) = payload.get("resource").and_then(Value::as_str) else {
                    return self.reply_fail(
                        env,
                        "invalid_payload",
                        "resource is required.",
                        (false, false, Vec::new(), FeaturePhase::Failed),
                    );
                };
                if !(key == "dns" || key == "tun" || key.starts_with("route:exclude:")) {
                    return self.reply_fail(
                        env,
                        "invalid_payload",
                        "Unknown host resource.",
                        (false, false, Vec::new(), FeaturePhase::Failed),
                    );
                }
                self.state.host.external_change(key);
                let conflicts = self.state.host.owned_conflicts();
                self.reply_ok(env, json!({"simulated": true, "kind": kind, "resource": key, "owned_conflicts": conflicts}), Vec::new(), None)
            }
            "sleep" => {
                self.state.host.lose_owned_on_sleep();
                self.reply_ok(env, json!({"simulated": true, "kind": kind, "owned_count": self.state.host.owned.len(), "requires_reconcile": true}), Vec::new(), None)
            }
            "resume" => {
                if let Some(iface) = self.interface_degraded() {
                    let mut r = self.reply_fail(
                        env,
                        "host.interface_unavailable",
                        "The selected interface is not available; restore it before reconciling.",
                        (false, true, Vec::new(), FeaturePhase::Failed),
                    );
                    if let Some(o) = r.data.as_object_mut() {
                        o.insert("interface".into(), json!(iface));
                    }
                    return r;
                }
                let report = self.state.host.reconcile_owned();
                let mut extras = Vec::new();
                if !report.conflicts.is_empty() {
                    self.active_mut().applied = None;
                    self.push_notice("host.external_preserved");
                    extras.push(warning(
                        "host.external_preserved",
                        "An externally changed value was preserved and ownership was released.",
                    ));
                }
                self.reply_ok(env, json!({"simulated": true, "kind": kind, "restored": report.restored, "reapplied": report.reapplied, "already": report.already, "conflict_count": report.conflicts.len()}), extras, None)
            }
            "interface_removed" => {
                let Some(name) = payload.get("interface").and_then(Value::as_str) else {
                    return self.reply_fail(
                        env,
                        "invalid_payload",
                        "interface is required.",
                        (false, false, Vec::new(), FeaturePhase::Failed),
                    );
                };
                if !SIM_INTERFACES.contains(&name) {
                    return self.reply_fail(
                        env,
                        "invalid_payload",
                        "Unknown simulated interface.",
                        (false, false, Vec::new(), FeaturePhase::Failed),
                    );
                }
                if !self.state.sim.removed_interfaces.iter().any(|r| r == name) {
                    self.state.sim.removed_interfaces.push(name.to_owned());
                }
                self.refresh_all_diagnostics();
                self.reply_ok(env, json!({"simulated": true, "kind": kind, "interface": name, "degraded": self.interface_degraded()}), Vec::new(), None)
            }
            "interface_restored" => {
                let Some(name) = payload.get("interface").and_then(Value::as_str) else {
                    return self.reply_fail(
                        env,
                        "invalid_payload",
                        "interface is required.",
                        (false, false, Vec::new(), FeaturePhase::Failed),
                    );
                };
                if !SIM_INTERFACES.contains(&name) {
                    return self.reply_fail(
                        env,
                        "invalid_payload",
                        "Unknown simulated interface.",
                        (false, false, Vec::new(), FeaturePhase::Failed),
                    );
                }
                self.state.sim.removed_interfaces.retain(|r| r != name);
                self.refresh_all_diagnostics();
                if self.state.host.pending_recovery() {
                    return self.reply_ok(env, json!({"simulated": true, "kind": kind, "interface": name, "reconciled": false, "requires_recovery": true}), Vec::new(), None);
                }
                if self.interface_degraded().is_some() {
                    return self.reply_ok(env, json!({"simulated": true, "kind": kind, "interface": name, "reconciled": false, "degraded": self.interface_degraded()}), Vec::new(), None);
                }
                let report = self.state.host.reconcile_owned();
                let mut extras = Vec::new();
                if !report.conflicts.is_empty() {
                    self.active_mut().applied = None;
                    self.push_notice("host.external_preserved");
                    extras.push(warning(
                        "host.external_preserved",
                        "An externally changed value was preserved and ownership was released.",
                    ));
                }
                self.reply_ok(env, json!({"simulated": true, "kind": kind, "interface": name, "reconciled": true, "restored": report.restored, "reapplied": report.reapplied, "already": report.already, "conflict_count": report.conflicts.len()}), extras, None)
            }
            "clear_faults" => {
                self.state.sim.permission_denied = false;
                self.state.sim.failure_after = None;
                self.state.sim.rollback_failure = false;
                self.state.sim.crash_after = None;
                self.reply_ok(
                    env,
                    json!({"simulated": true, "kind": kind}),
                    Vec::new(),
                    None,
                )
            }
            _ => self.reply_fail(
                env,
                "invalid_payload",
                "Unknown simulate kind.",
                (false, false, Vec::new(), FeaturePhase::Failed),
            ),
        }
    }

    #[cfg(test)]
    fn act_release(&mut self, env: &RequestEnvelope) -> FeatureReply {
        if self.state.host.pending_recovery() {
            return self.reply_fail(
                env,
                "host.recovery_required",
                "Recover the pending simulated apply before releasing.",
                (false, true, Vec::new(), FeaturePhase::Failed),
            );
        }
        let report = self.state.host.release();
        self.active_mut().applied = None;
        self.state.last_failure = None;
        let mut extras = Vec::new();
        if !report.conflicts.is_empty() {
            self.push_notice("host.external_preserved");
            extras.push(warning(
                "host.external_preserved",
                "An externally changed value was preserved.",
            ));
        }
        self.reply_ok(env, json!({"released": true, "restored": report.restored, "conflict_count": report.conflicts.len(), "owning": self.state.host.is_owning()}), extras, None)
    }

    #[cfg(test)]
    fn act_recover(&mut self, env: &RequestEnvelope) -> FeatureReply {
        let report = if self.state.host.pending_recovery() {
            self.state.host.recover_pending()
        } else {
            if let Some(iface) = self.interface_degraded() {
                let mut r = self.reply_fail(
                    env,
                    "host.interface_unavailable",
                    "The selected interface is not available; restore it before reconciling.",
                    (false, true, Vec::new(), FeaturePhase::Failed),
                );
                if let Some(o) = r.data.as_object_mut() {
                    o.insert("interface".into(), json!(iface));
                }
                return r;
            }
            self.state.host.reconcile_owned()
        };
        let mut extras = Vec::new();
        if !report.conflicts.is_empty() {
            self.active_mut().applied = None;
            self.push_notice("host.external_preserved");
            extras.push(warning(
                "host.external_preserved",
                "An externally changed value was preserved and ownership was released.",
            ));
        }
        self.reply_ok(env, json!({"recovered": true, "restored": report.restored, "reapplied": report.reapplied, "already": report.already, "conflict_count": report.conflicts.len(), "pending_recovery": self.state.host.pending_recovery()}), extras, None)
    }

    fn act_migrate(&mut self, env: &RequestEnvelope, payload: &Value) -> FeatureReply {
        let yaml = payload
            .get("yaml")
            .or_else(|| payload.get("raw_yaml"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let legacy = payload.get("legacy");
        if yaml.is_empty() && legacy.is_none() {
            return self.reply_fail(
                env,
                "migration.empty",
                "Paste a subscription YAML document or provide legacy DNS preferences.",
                (false, false, Vec::new(), FeaturePhase::Failed),
            );
        }
        if yaml.len() > YAML_LIMIT {
            return self.reply_fail(
                env,
                "migration.too_large",
                "The YAML document is too large to import.",
                (false, false, Vec::new(), FeaturePhase::Failed),
            );
        }
        let yaml_source = if yaml.is_empty() { "{}" } else { yaml };
        let parsed: Value = match serde_yaml::from_str(yaml_source) {
            Ok(v) => v,
            Err(_) => {
                return self.reply_fail(
                    env,
                    "migration.invalid_yaml",
                    "The text is not valid YAML.",
                    (false, false, Vec::new(), FeaturePhase::Failed),
                );
            }
        };
        let Some(root) = parsed.as_object() else {
            return self.reply_fail(
                env,
                "migration.unsupported_shape",
                "The YAML root must be a mapping.",
                (false, false, Vec::new(), FeaturePhase::Failed),
            );
        };
        let caps_early = self.caps();
        let mut draft = if yaml.is_empty() && legacy.is_some() {
            settings_from_inherited(self.active(), &caps_early)
        } else {
            self.active().draft.clone()
        };
        let mut touched = false;
        let mut migrated_legacy: Vec<&str> = Vec::new();
        let mut ignored: Vec<String> = Vec::new();
        let mut add_ignored = |name: String| {
            if !ignored.contains(&name) {
                ignored.push(name);
            }
        };
        if let Some(listeners) = root.get("listeners")
            && !listeners.is_null()
        {
            add_ignored("listeners".into());
        }
        if let Some(listener) = root.get("listener")
            && !listener.is_null()
        {
            add_ignored("listener".into());
        }
        for key in [
            "allow-lan",
            "port",
            "socks-port",
            "mixed-port",
            "redir-port",
            "tproxy-port",
            "external-controller",
        ] {
            if root.contains_key(key) {
                add_ignored(key.into());
            }
        }
        if let Some(dns_v) = root.get("dns") {
            let Some(dobj) = dns_v.as_object() else {
                return self.reply_fail(
                    env,
                    "migration.unsupported_shape",
                    "dns must be a mapping.",
                    (false, false, Vec::new(), FeaturePhase::Failed),
                );
            };
            for (k, v) in dobj {
                match k.as_str() {
                    "nameserver" => {
                        draft["dns"]["nameserver"] = v.clone();
                        touched = true;
                    }
                    "fallback" => {
                        draft["dns"]["fallback"] = v.clone();
                        touched = true;
                    }
                    "enhanced-mode" => {
                        draft["dns"]["enhanced_mode"] = v.clone();
                        touched = true;
                    }
                    "fake-ip-range" => {
                        draft["dns"]["fake_ip_range"] = v.clone();
                        touched = true;
                    }
                    "fake-ip-filter" => {
                        draft["dns"]["fake_ip_filter"] = v.clone();
                        touched = true;
                    }
                    "default-nameserver" => {
                        draft["dns"]["default_nameserver"] = v.clone();
                        touched = true;
                    }
                    "proxy-server-nameserver" => {
                        draft["dns"]["proxy_server_nameserver"] = v.clone();
                        touched = true;
                    }
                    "direct-nameserver" => {
                        draft["dns"]["direct_nameserver"] = v.clone();
                        touched = true;
                    }
                    "respect-rules" => {
                        draft["dns"]["respect_rules"] = v.clone();
                        touched = true;
                    }
                    "nameserver-policy" => {
                        match policy_from_tree(v) {
                            Some(rows) => {
                                draft["dns"]["policy"] = rows;
                                touched = true;
                            }
                            None => return self.reply_fail(
                                env,
                                "migration.unsupported_shape",
                                "nameserver-policy must be a mapping with list or string values.",
                                (false, false, Vec::new(), FeaturePhase::Failed),
                            ),
                        }
                    }
                    "fallback-filter" => match fallback_filter_from_tree(v) {
                        Some(ff) => {
                            draft["dns"]["fallback_filter"] = ff;
                            touched = true;
                        }
                        None => {
                            return self.reply_fail(
                                env,
                                "migration.unsupported_shape",
                                "fallback-filter must be a mapping.",
                                (false, false, Vec::new(), FeaturePhase::Failed),
                            );
                        }
                    },
                    "ipv6" => match v.as_bool() {
                        Some(b) => {
                            draft["ipv6"] = Value::Bool(b);
                            touched = true;
                        }
                        None => {
                            return self.reply_fail(
                                env,
                                "migration.unsupported_shape",
                                "dns.ipv6 must be a boolean.",
                                (false, false, Vec::new(), FeaturePhase::Failed),
                            );
                        }
                    },
                    "listen" | "listen-port" | "enable" => add_ignored(format!("dns.{k}")),
                    _ => add_ignored(format!("dns.{k}")),
                }
            }
        }
        if let Some(tun_v) = root.get("tun") {
            let Some(tobj) = tun_v.as_object() else {
                return self.reply_fail(
                    env,
                    "migration.unsupported_shape",
                    "tun must be a mapping.",
                    (false, false, Vec::new(), FeaturePhase::Failed),
                );
            };
            for (k, v) in tobj {
                match k.as_str() {
                    "enable" | "listeners" | "listener" => add_ignored(format!("tun.{k}")),
                    "stack" => {
                        draft["tun"]["stack"] = v.clone();
                        touched = true;
                    }
                    "auto-route" => {
                        draft["tun"]["auto_route"] = v.clone();
                        touched = true;
                    }
                    "auto-detect-interface" => {
                        draft["tun"]["auto_detect_interface"] = v.clone();
                        touched = true;
                    }
                    "strict-route" => {
                        draft["tun"]["strict_route"] = v.clone();
                        touched = true;
                    }
                    "dns-hijack" => {
                        draft["tun"]["dns_hijack"] = v.clone();
                        touched = true;
                    }
                    "route-exclude-address" => {
                        draft["tun"]["route_exclude_address"] = v.clone();
                        touched = true;
                    }
                    "mtu" => {
                        draft["tun"]["mtu"] = v.clone();
                        touched = true;
                    }
                    "interface" => {
                        draft["tun"]["interface"] = v.clone();
                        touched = true;
                    }
                    "ipv6-route" => {
                        draft["tun"]["ipv6_route"] = v.clone();
                        touched = true;
                    }
                    "device" => {
                        draft["tun"]["device"] = v.clone();
                        touched = true;
                    }
                    _ => add_ignored(format!("tun.{k}")),
                }
            }
        }
        if let Some(v) = root.get("ipv6") {
            match v.as_bool() {
                Some(b) => {
                    draft["ipv6"] = Value::Bool(b);
                    touched = true;
                }
                None => {
                    return self.reply_fail(
                        env,
                        "migration.unsupported_shape",
                        "ipv6 must be a boolean.",
                        (false, false, Vec::new(), FeaturePhase::Failed),
                    );
                }
            }
        }
        if let Some(leg) = legacy {
            let Some(obj) = leg.as_object() else {
                return self.reply_fail(
                    env,
                    "migration.unsupported_shape",
                    "legacy must be a mapping.",
                    (false, false, Vec::new(), FeaturePhase::Failed),
                );
            };
            let custom = obj.get("custom").and_then(Value::as_bool).unwrap_or(false);
            let secure = obj
                .get("secure_dns")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let old_dns = super::model::recommended(&caps_early)["dns"].clone();
            if custom {
                let Some(names) = obj.get("nameserver").and_then(Value::as_array) else {
                    return self.reply_fail(
                        env,
                        "migration.invalid_legacy",
                        "legacy.custom requires nameserver and fallback lists.",
                        (false, false, Vec::new(), FeaturePhase::Failed),
                    );
                };
                let Some(fallback) = obj.get("fallback").and_then(Value::as_array) else {
                    return self.reply_fail(
                        env,
                        "migration.invalid_legacy",
                        "legacy.custom requires nameserver and fallback lists.",
                        (false, false, Vec::new(), FeaturePhase::Failed),
                    );
                };
                let fake = obj.get("fake_ip").and_then(Value::as_bool).unwrap_or(false);
                // Legacy dns.apply replaced the whole dns mapping. Profile split-DNS rows that were not overridden stayed; rows named by the user replaced them in place.
                let inherited_rows = draft["dns"]["policy"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default();
                let Some(user_rows) = legacy_policy_rows(obj.get("policy")) else {
                    return self.reply_fail(
                        env,
                        "migration.invalid_legacy",
                        "legacy.policy must contain pattern/server pairs.",
                        (false, false, Vec::new(), FeaturePhase::Failed),
                    );
                };
                let mut rows = inherited_rows;
                for row in user_rows {
                    let pattern = row["pattern"].clone();
                    if let Some(i) = rows.iter().position(|r| r["pattern"] == pattern) {
                        rows[i] = row;
                    } else {
                        rows.push(row);
                    }
                }
                let needs_bootstrap = [names.clone(), fallback.clone()]
                    .iter()
                    .flatten()
                    .chain(
                        rows.iter()
                            .flat_map(|r| r["servers"].as_array().into_iter().flatten()),
                    )
                    .any(|v| v.as_str().is_some_and(hostname_resolver));
                draft["dns"]["nameserver"] = Value::Array(names.clone());
                draft["dns"]["fallback"] = Value::Array(fallback.clone());
                draft["dns"]["policy"] = Value::Array(rows);
                draft["dns"]["enhanced_mode"] = json!(if fake { "fake-ip" } else { "redir-host" });
                draft["dns"]["fake_ip_range"] = old_dns["fake_ip_range"].clone();
                draft["dns"]["fake_ip_filter"] = if fake {
                    old_dns["fake_ip_filter"].clone()
                } else {
                    json!([])
                };
                draft["dns"]["default_nameserver"] = if needs_bootstrap {
                    json!(["system"])
                } else {
                    json!([])
                };
                draft["dns"]["proxy_server_nameserver"] = json!([]);
                draft["dns"]["direct_nameserver"] = json!([]);
                draft["dns"]["respect_rules"] = json!(false);
                draft["dns"]["fallback_filter"] = old_dns["fallback_filter"].clone();
                draft["tun"]["dns_hijack"] = json!(["any:53"]);
                touched = true;
                migrated_legacy.push("legacy.custom");
                if secure {
                    migrated_legacy.push("legacy.secure_dns_shadowed");
                }
            } else if secure {
                // core::prepare replaced the resolvers and kept the profile's other DNS fields. No listener or TUN enable is imported.
                draft["dns"]["nameserver"] = json!(super::model::SECURE_SERVERS);
                draft["tun"]["dns_hijack"] = json!(["any:53"]);
                touched = true;
                migrated_legacy.push("legacy.secure_dns");
            }
            if obj.get("ipv6").and_then(Value::as_bool) == Some(false) {
                draft["ipv6"] = json!(false);
                touched = true;
                migrated_legacy.push("legacy.ipv6");
            }
        }
        if !touched {
            return self.reply_fail(
                env,
                "migration.none",
                "No DNS, TUN or IPv6 settings were found.",
                (false, false, Vec::new(), FeaturePhase::Failed),
            );
        }
        let caps = self.caps();
        let old = self.active().clone();
        let prior = if old.source == "custom" {
            old.explicit.clone()
        } else {
            serde_json::Map::new()
        };
        let explicit = mark_changed(&old.draft, &draft, prior);
        let p = self.active_mut();
        p.draft = draft;
        p.source = "custom".into();
        p.explicit = explicit.clone();
        p.custom_draft = Some(p.draft.clone());
        p.custom_explicit = explicit;
        p.bump();
        p.diagnostics = validate_with_caps(p, &caps);
        let diags = p.diagnostics.clone();
        ignored.sort_unstable();
        self.reply_ok(env, json!({"imported": true, "ignored_fields": ignored, "legacy_fields": migrated_legacy, "takeover": "simulated", "diagnostics": diags}), diags, None)
    }
}

/// Merge patches against the latest draft. UI edits carry the leaf/array
/// value they started from (`base`). An append-only external array change is
/// preserved when the local edit kept the original length (for example
/// editing one policy row while another window appended a row). Every other
/// overlap is reported as a conflict instead of guessing which side wins.
/// `Err(Some(path))` is a conflict; `Err(None)` is a malformed payload.
fn apply_patches(draft: &mut Value, patches: &Value) -> Result<(), Option<String>> {
    let Some(list) = patches.as_array() else {
        return Err(None);
    };
    if list.is_empty() {
        return Err(None);
    }
    for patch in list {
        let Some(path) = patch.get("path").and_then(Value::as_array) else {
            return Err(None);
        };
        let Some(first) = path.first().and_then(Value::as_str) else {
            return Err(None);
        };
        if !matches!(first, "dns" | "tun" | "ipv6") || path.iter().any(|p| !p.is_string()) {
            return Err(None);
        }
        let Some(value) = patch.get("value") else {
            return Err(None);
        };
        let Some(last) = path.last().and_then(Value::as_str) else {
            return Err(None);
        };
        let Some(parent_path) = path.get(..path.len() - 1) else {
            return Err(None);
        };
        let mut parent = &mut *draft;
        for part in parent_path {
            let Some(obj) = parent.as_object_mut() else {
                return Err(None);
            };
            let Some(next) = obj.get_mut(part.as_str().unwrap()) else {
                return Err(None);
            };
            parent = next;
        }
        if value.is_object() {
            // Whole-section replacement is not a leaf patch.
            return Err(None);
        }
        let current = parent.get(last).cloned().unwrap_or(Value::Null);
        let next = if let Some(base) = patch.get("base") {
            match merge_patch_value(base, &current, value) {
                Some(v) => v,
                None => {
                    return Err(Some(
                        path.iter()
                            .filter_map(Value::as_str)
                            .collect::<Vec<_>>()
                            .join("."),
                    ));
                }
            }
        } else {
            // Older callers without a base keep the additive leaf behavior.
            value.clone()
        };
        if next.is_object() {
            return Err(None);
        }
        let Some(obj) = parent.as_object_mut() else {
            return Err(None);
        };
        obj.insert(last.to_owned(), next);
    }
    Ok(())
}

fn merge_patch_value(base: &Value, current: &Value, next: &Value) -> Option<Value> {
    if current == base {
        return Some(next.clone());
    }
    // Both editors already agree, including a retried edit whose next value
    // was already merged into the latest draft.
    if current == next {
        return Some(current.clone());
    }
    if let (Value::Array(b), Value::Array(c), Value::Array(n)) = (base, current, next)
        && c.len() > b.len()
        && c.starts_with(b)
        && n.len() == b.len()
    {
        // The local edit only changed rows it loaded while another editor
        // appended rows at the tail. Keep both edits, in that order.
        let mut merged = n.clone();
        merged.extend_from_slice(&c[b.len()..]);
        return Some(Value::Array(merged));
    }
    None
}
