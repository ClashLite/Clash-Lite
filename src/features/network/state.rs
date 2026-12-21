//! Persistent editing/apply state for the network feature. The UI never
//! writes this file; only handle() does, after atomic persistence succeeds.
use super::model::{
    Capabilities, Inherited, diff, digest, field_paths, inherited_from_candidate, recommended,
};
use super::plan::blank_candidate;
#[cfg(test)]
use super::runtime::HostSim;
use super::validate::{classify, is_valid, validate};
use crate::features::common::{
    Diagnostic, FeatureCommand, FeaturePhase, FeatureReply, RequestEnvelope,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, VecDeque};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub(super) const SCHEMA: u32 = 1;
pub(super) const PREVIEW_TTL_MS: i64 = 300_000;
pub(super) const DEFAULT_PROFILE: &str = "default";
const MEMO_LIMIT: usize = 64;
#[cfg(test)]
pub(super) const SIM_INTERFACES: [&str; 2] = ["sim-eth0", "sim-wlan0"];

#[cfg(test)]
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub(super) struct SimState {
    #[serde(default)]
    pub permission_denied: bool,
    #[serde(default)]
    pub failure_after: Option<usize>,
    #[serde(default)]
    pub rollback_failure: bool,
    #[serde(default)]
    pub crash_after: Option<usize>,
    #[serde(default)]
    pub removed_interfaces: Vec<String>,
    #[serde(default)]
    pub clock_offset_ms: i64,
}

fn setting_at<'a>(settings: &'a Value, path: &str) -> Option<&'a Value> {
    let mut cur = settings;
    for part in path.split('.') {
        cur = cur.get(part)?;
    }
    Some(cur)
}

pub(super) fn explicit_from_settings(settings: &Value) -> Map<String, Value> {
    let mut out = Map::new();
    for (key, section) in field_paths() {
        let path = if key == "ipv6" {
            "ipv6".to_owned()
        } else {
            format!("{section}.{key}")
        };
        if let Some(v) = setting_at(settings, &path) {
            out.insert(path, v.clone());
        }
    }
    out
}

/// Record only values whose leaf actually changed. This is supplied by the
/// backend's own diff, not guessed from whether a value matches a default.
pub(super) fn mark_changed(
    before: &Value,
    after: &Value,
    mut explicit: Map<String, Value>,
) -> Map<String, Value> {
    for (key, section) in field_paths() {
        let path = if key == "ipv6" {
            "ipv6".to_owned()
        } else {
            format!("{section}.{key}")
        };
        let old = setting_at(before, &path);
        let new = setting_at(after, &path);
        if old != new {
            match new {
                Some(v) => {
                    explicit.insert(path, v.clone());
                }
                None => {
                    explicit.remove(&path);
                }
            }
        }
    }
    explicit
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub(super) struct ViewState {
    #[serde(default)]
    pub policy_query: String,
    #[serde(default)]
    pub focus_path: Option<String>,
    // Presentation-only state lives with the profile so a host-triggered
    // repaint keeps sections folded and never alters the draft or revision.
    #[serde(default)]
    pub provenance_open: bool,
    /// Optional technical detail rows stay folded so raw field paths and
    /// backend codes are available for support without dominating the form.
    #[serde(default)]
    pub provenance_details: bool,
    #[serde(default)]
    pub diagnostics_details: bool,
    #[serde(default)]
    pub sim_open: bool,
    #[serde(default)]
    pub migrate_open: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Preview {
    pub digest: String,
    pub plan_digest: String,
    pub settings_digest: String,
    pub base_revision: u64,
    pub candidate_revision: u64,
    pub created_ms: i64,
    pub expires_ms: i64,
    pub plan: Value,
    /// Host-supplied proof of a completed compatibility-finalize gate. It is
    /// never produced by this module; apply refuses a preview without it.
    #[serde(default)]
    pub authorization: Option<ApplyAuthorization>,
}

/// The confirmed host tree is projected to the only subtrees this module
/// simulates writing. Root compatibility secrets/listeners are never retained.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct AdoptedTree {
    pub dns: Value,
    pub tun: Value,
    pub ipv6: Value,
    pub confirmed_state_revision: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct ApplyAuthorization {
    pub tree_digest: String,
    pub compat_digest: String,
    pub compat_state_revision: u64,
    pub compat_expires_at: i64,
    /// Present only after a successful confirm payload has been adopted.
    #[serde(default)]
    pub adopted: Option<AdoptedTree>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct AppliedRecord {
    pub settings: Value,
    pub digest: String,
    pub plan_digest: String,
    pub applied_at_ms: i64,
    pub candidate_revision: u64,
    /// Sanitized confirmed tree actually used for the simulated host writes.
    #[serde(default)]
    pub enforced: Option<Value>,
    #[serde(default)]
    pub enforced_tree_digest: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Profile {
    pub candidate: Value,
    pub inherited: Inherited,
    pub draft: Value,
    pub saved: Option<Value>,
    pub source: String,
    pub saved_source: String,
    pub revision: u64,
    pub diagnostics: Vec<Diagnostic>,
    pub preview: Option<Preview>,
    pub applied: Option<AppliedRecord>,
    pub view: ViewState,
    /// Explicitness is recorded at edit time, never inferred by comparing a
    /// value with a default. A present field may legitimately equal the default.
    #[serde(default)]
    pub explicit: Map<String, Value>,
    #[serde(default)]
    pub saved_explicit: Map<String, Value>,
    /// Kept separately so selecting Recommended/Inherit never destroys a
    /// pending or saved custom preference for returning to Custom.
    #[serde(default)]
    pub custom_draft: Option<Value>,
    #[serde(default)]
    pub custom_explicit: Map<String, Value>,
    #[serde(default)]
    pub provenance_v2: bool,
    /// Last host-saved DNS document handed over by integration. Keeping it
    /// separate from user edits lets unchanged Apply return it byte-for-byte.
    #[serde(default)]
    pub host_settings: Option<Value>,
    #[serde(default)]
    pub host_baseline: Option<Value>,
}

impl Profile {
    pub(super) fn bump(&mut self) {
        self.revision = self.revision.saturating_add(1);
        self.preview = None;
    }
    pub(super) fn saved_or_default(&self, caps: &Capabilities) -> Value {
        self.saved.clone().unwrap_or_else(|| recommended(caps))
    }
    pub(super) fn candidate_revision(&self) -> u64 {
        self.candidate
            .get("revision")
            .and_then(Value::as_u64)
            .unwrap_or(0)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Feedback {
    pub action: String,
    pub request_id: String,
    pub ok: bool,
    pub phase: FeaturePhase,
    pub diagnostics: Vec<Diagnostic>,
    pub code: Option<String>,
    pub at_ms: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct LastFailure {
    pub action: String,
    pub payload: Value,
    pub request_id: String,
    pub code: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Memo {
    pub action: String,
    pub ok: bool,
    pub code: String,
    pub message: String,
    pub retryable: bool,
    pub needs_user: bool,
    pub phase: FeaturePhase,
    #[serde(default)]
    pub data: Value,
    #[serde(default)]
    pub payload_digest: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Persisted {
    #[serde(default)]
    pub schema: u32,
    #[serde(default)]
    pub active: String,
    #[serde(default)]
    pub profiles: BTreeMap<String, Profile>,
    #[cfg(test)]
    #[serde(default)]
    pub host: HostSim,
    #[cfg(test)]
    #[serde(default)]
    pub sim: SimState,
    #[serde(default)]
    pub memo: BTreeMap<String, Memo>,
    #[serde(default)]
    pub memo_order: VecDeque<String>,
    #[serde(default)]
    pub last_failure: Option<LastFailure>,
    #[serde(default)]
    pub feedback: Option<Feedback>,
    #[serde(default)]
    pub notices: Vec<String>,
}

pub(super) struct Backend {
    pub dir: PathBuf,
    pub state: Persisted,
    pub transient_notices: Vec<String>,
}

#[cfg(test)]
impl SimState {
    pub(super) fn take_faults(&mut self) -> super::runtime::Faults {
        let f = super::runtime::Faults {
            permission_denied: self.permission_denied,
            failure_after: self.failure_after.take(),
            rollback_failure: self.rollback_failure,
            crash_after: self.crash_after.take(),
        };
        self.permission_denied = false;
        self.rollback_failure = false;
        f
    }
}

#[cfg(test)]
pub(super) fn sim_known_interfaces(removed: &[String]) -> Vec<String> {
    SIM_INTERFACES
        .iter()
        .filter(|s| !removed.iter().any(|r| r == *s))
        .map(|s| (*s).to_owned())
        .collect()
}
#[cfg(test)]
pub(super) fn caps_for(sim: &SimState) -> Capabilities {
    Capabilities::probe(sim_known_interfaces(&sim.removed_interfaces))
}

/// Resolve inherit placeholders using the confirmed candidate layer. This is
/// the only settings shape sent to validation or planning.
pub(super) fn concretize(profile: &Profile, settings: &Value) -> Value {
    let mut c = settings.clone();
    if let Some(dns) = c.get_mut("dns").and_then(Value::as_object_mut) {
        let base_mode = profile
            .inherited
            .dns
            .get("enhanced_mode")
            .and_then(Value::as_str);
        if dns.get("enhanced_mode").and_then(Value::as_str) == Some("inherit") {
            let mode = match base_mode {
                Some("fake-ip") => "fake-ip",
                _ => "redir-host",
            };
            dns.insert("enhanced_mode".into(), Value::String(mode.into()));
        }
    }
    if c.get("ipv6").map(Value::is_null).unwrap_or(true) {
        c["ipv6"] = Value::Bool(profile.inherited.ipv6.unwrap_or(true));
    }
    c
}

pub(super) fn validate_with_caps(profile: &Profile, caps: &Capabilities) -> Vec<Diagnostic> {
    validate(&concretize(profile, &profile.draft), caps)
}

/// Settings reconstructed from the confirmed inherited layer, over the
/// recommended values for fields that are not inheritable.
pub(super) fn settings_from_inherited(profile: &Profile, caps: &Capabilities) -> Value {
    let mut s = recommended(caps);
    for (key, value) in &profile.inherited.dns {
        if key == "policy" {
            s["dns"]["policy"] = value.clone();
            continue;
        }
        if key == "fallback_filter" {
            s["dns"]["fallback_filter"] = value.clone();
            continue;
        }
        if key == "ipv6" {
            continue;
        }
        s["dns"][key] = value.clone();
    }
    if let Some(ipv6) = profile.inherited.ipv6 {
        s["ipv6"] = Value::Bool(ipv6);
    }
    s
}

pub(super) fn new_profile(candidate: Value, inherited: Inherited, caps: &Capabilities) -> Profile {
    let draft = recommended(caps);
    let mut p = Profile {
        candidate,
        inherited,
        draft,
        saved: None,
        source: "recommended".into(),
        saved_source: "recommended".into(),
        revision: 0,
        diagnostics: Vec::new(),
        preview: None,
        applied: None,
        view: ViewState::default(),
        explicit: Map::new(),
        saved_explicit: Map::new(),
        custom_draft: None,
        custom_explicit: Map::new(),
        provenance_v2: true,
        host_settings: None,
        host_baseline: None,
    };
    p.diagnostics = validate_with_caps(&p, caps);
    p
}

fn fresh_persisted(caps: &Capabilities) -> Persisted {
    let mut profiles = BTreeMap::new();
    profiles.insert(
        DEFAULT_PROFILE.to_owned(),
        new_profile(blank_candidate(DEFAULT_PROFILE), Inherited::default(), caps),
    );
    Persisted {
        schema: SCHEMA,
        active: DEFAULT_PROFILE.into(),
        profiles,
        #[cfg(test)]
        host: HostSim::default(),
        #[cfg(test)]
        sim: SimState::default(),
        memo: BTreeMap::new(),
        memo_order: VecDeque::new(),
        last_failure: None,
        feedback: None,
        notices: Vec::new(),
    }
}

impl Backend {
    pub fn load(dir: &Path) -> Self {
        let _ = fs::create_dir_all(dir);
        let file = dir.join("network.json");
        let mut startup: Vec<String> = Vec::new();
        #[cfg(test)]
        let caps_default =
            Capabilities::probe(SIM_INTERFACES.iter().map(|s| (*s).to_owned()).collect());
        #[cfg(not(test))]
        let caps_default = Capabilities::probe_os();
        let mut state = match fs::read(&file) {
            Ok(bytes) => match serde_json::from_slice::<Persisted>(&bytes) {
                Ok(mut s) if s.schema == SCHEMA => {
                    if s.active.is_empty() {
                        s.active = DEFAULT_PROFILE.into();
                    }
                    s
                }
                Ok(_) => {
                    let _ = fs::copy(&file, dir.join("network.corrupt.bak"));
                    startup.push("state.version_reset".into());
                    fresh_persisted(&caps_default)
                }
                Err(_) => {
                    let _ = fs::copy(&file, dir.join("network.corrupt.bak"));
                    startup.push("state.corrupt_reset".into());
                    fresh_persisted(&caps_default)
                }
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => fresh_persisted(&caps_default),
            Err(_) => {
                startup.push("state.read_failed".into());
                fresh_persisted(&caps_default)
            }
        };
        if state.profiles.is_empty() {
            state.profiles.insert(
                DEFAULT_PROFILE.to_owned(),
                new_profile(
                    blank_candidate(DEFAULT_PROFILE),
                    Inherited::default(),
                    &caps_default,
                ),
            );
        }
        if !state.profiles.contains_key(&state.active) {
            state.active = if state.profiles.contains_key(DEFAULT_PROFILE) {
                DEFAULT_PROFILE.into()
            } else {
                state
                    .profiles
                    .keys()
                    .next()
                    .cloned()
                    .unwrap_or_else(|| DEFAULT_PROFILE.into())
            };
            startup.push("state.profile_reset".into());
        }
        if state.memo_order.len() > MEMO_LIMIT * 2 {
            state.memo_order.clear();
            state.memo.clear();
        }
        // One-way migration of schema-1 profiles written before explicit
        // provenance existed. Legacy custom values are all retained as
        // explicit (including values that happen to equal a default).
        #[cfg(test)]
        let caps_migration = caps_for(&state.sim);
        #[cfg(not(test))]
        let caps_migration = Capabilities::probe_os();
        for profile in state.profiles.values_mut() {
            if profile.provenance_v2 {
                continue;
            }
            if profile.source == "custom" {
                profile.explicit = explicit_from_settings(&profile.draft);
            }
            if profile.saved_source == "custom" {
                profile.saved_explicit =
                    explicit_from_settings(profile.saved.as_ref().unwrap_or(&profile.draft));
            }
            if profile.source == "custom" {
                profile.custom_draft = Some(profile.draft.clone());
                profile.custom_explicit = profile.explicit.clone();
            } else if profile.custom_draft.is_none()
                && profile.saved_source == "custom"
                && let Some(saved) = &profile.saved
            {
                profile.custom_draft = Some(saved.clone());
                profile.custom_explicit = profile.saved_explicit.clone();
            }
            if profile.custom_draft.is_none() {
                profile.custom_draft = Some(recommended(&caps_migration));
            }
            profile.provenance_v2 = true;
        }

        let mut backend = Backend {
            dir: dir.to_path_buf(),
            state,
            transient_notices: Vec::new(),
        };
        for notice in startup {
            backend.push_notice(&notice);
        }
        // Rehydrate diagnostics against current capabilities, not saved text.
        backend.refresh_all_diagnostics();
        #[cfg(test)]
        {
            let rec = backend.state.host.recover_pending();
            if rec.restored > 0 {
                backend.push_notice("host.recovered_on_startup");
            }
            if !rec.conflicts.is_empty() {
                backend.active_mut().applied = None;
                backend.push_notice("host.external_preserved");
            }
            if backend.interface_degraded().is_none() {
                let rec = backend.state.host.reconcile_owned();
                if rec.reapplied > 0 {
                    backend.push_notice("host.reapplied_on_startup");
                }
                if !rec.conflicts.is_empty() {
                    backend.active_mut().applied = None;
                    backend.push_notice("host.external_preserved");
                }
            }
        }
        if backend.persist().is_err() {
            backend.transient_notices.push("state.write_failed".into());
        }
        backend
    }

    pub(super) fn caps(&self) -> Capabilities {
        #[cfg(test)]
        {
            caps_for(&self.state.sim)
        }
        #[cfg(not(test))]
        {
            Capabilities::probe_os()
        }
    }
    /// Baseline document reconstructed from the host-saved DNS settings.
    /// A valid advanced document is authoritative for its own fields; typed
    /// fields are synced into it exactly like ordinary DNS edits do. When no
    /// advanced document exists, typed custom DNS is laid over recommended
    /// TUN defaults instead of being replaced by them.
    pub(super) fn sync_host_baseline(&mut self, raw: Value, settings: &crate::dns::Settings) {
        let caps = self.caps();
        let custom = settings.custom;
        let doc = if custom {
            let mut fixed = settings.clone();
            let valid_advanced = fixed.advanced.as_ref().is_some_and(|adv| {
                adv.get("dns").is_some_and(Value::is_object)
                    && adv.get("tun").is_some_and(Value::is_object)
            });
            if valid_advanced {
                fixed.sync_advanced();
            }
            let had_advanced = valid_advanced;
            let mut doc = match fixed.advanced.filter(|adv| {
                adv.get("dns").is_some_and(Value::is_object)
                    && adv.get("tun").is_some_and(Value::is_object)
            }) {
                Some(adv) => adv,
                None => recommended(&caps),
            };
            if !had_advanced {
                let d = doc["dns"].as_object_mut().expect("recommended dns");
                d.insert("nameserver".into(), json!(fixed.nameserver));
                d.insert("fallback".into(), json!(fixed.fallback));
                d.insert(
                    "policy".into(),
                    Value::Array(
                        fixed
                            .policy
                            .iter()
                            .map(|(pattern, servers)| json!({"pattern": pattern, "servers": servers}))
                            .collect(),
                    ),
                );
                d.insert(
                    "enhanced_mode".into(),
                    if fixed.fake_ip {
                        "fake-ip"
                    } else {
                        "redir-host"
                    }
                    .into(),
                );
            }
            doc
        } else {
            recommended(&caps)
        };
        let explicit = explicit_from_settings(&doc);
        let pid = self.state.active.clone();
        let p = self.state.profiles.get_mut(&pid).expect("active profile");
        p.host_settings = Some(raw);
        p.host_baseline = custom.then(|| doc.clone());
        p.draft = doc.clone();
        p.saved = custom.then(|| doc.clone());
        p.source = if custom { "custom" } else { "recommended" }.into();
        p.saved_source = p.source.clone();
        p.explicit = explicit.clone();
        p.saved_explicit = explicit.clone();
        p.custom_draft = custom.then(|| doc.clone());
        p.custom_explicit = explicit;
        p.bump();
        p.diagnostics = validate_with_caps(p, &caps);
    }

    pub(super) fn active(&self) -> &Profile {
        self.state
            .profiles
            .get(&self.state.active)
            .expect("active profile always exists")
    }
    pub(super) fn active_mut(&mut self) -> &mut Profile {
        self.state
            .profiles
            .get_mut(&self.state.active)
            .expect("active profile always exists")
    }
    pub(super) fn now_ms(&self) -> i64 {
        let base = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        #[cfg(test)]
        {
            base.saturating_add(self.state.sim.clock_offset_ms).max(0)
        }
        #[cfg(not(test))]
        {
            base.max(0)
        }
    }
    pub(super) fn push_notice(&mut self, code: &str) {
        if !self.state.notices.iter().any(|n| n == code) {
            self.state.notices.push(code.to_owned());
            let len = self.state.notices.len();
            if len > 12 {
                self.state.notices.drain(0..len - 12);
            }
        }
    }
    #[cfg(test)]
    pub(super) fn interface_degraded(&self) -> Option<String> {
        let applied = self.active().applied.as_ref()?;
        let host_settings = applied.enforced.as_ref().unwrap_or(&applied.settings);
        let iface = host_settings.pointer("/tun/interface")?.as_str()?;
        if iface == "auto" {
            return None;
        }
        if self.state.sim.removed_interfaces.iter().any(|r| r == iface) {
            Some(iface.to_owned())
        } else {
            None
        }
    }
    pub(super) fn refresh_diags(&mut self) {
        let caps = self.caps();
        let diags = validate_with_caps(self.active(), &caps);
        self.active_mut().diagnostics = diags;
    }
    pub(super) fn refresh_all_diagnostics(&mut self) {
        let caps = self.caps();
        for p in self.state.profiles.values_mut() {
            p.diagnostics = validate_with_caps(p, &caps);
        }
    }
    pub(super) fn persist(&self) -> Result<(), &'static str> {
        let bytes = serde_json::to_vec(self.state_ref()).map_err(|_| "state.write_failed")?;
        let tmp = self
            .dir
            .join(format!("network.json.tmp-{}", std::process::id()));
        let target = self.dir.join("network.json");
        let write = || -> std::io::Result<()> {
            let mut f = fs::File::create(&tmp)?;
            f.write_all(&bytes)?;
            f.sync_all()?;
            fs::rename(&tmp, &target)?;
            Ok(())
        };
        match write() {
            Ok(()) => Ok(()),
            Err(_) => {
                let _ = fs::remove_file(&tmp);
                Err("state.write_failed")
            }
        }
    }
    fn state_ref(&self) -> &Persisted {
        &self.state
    }

    pub(super) fn reply_ok(
        &self,
        env_in: &RequestEnvelope,
        mut data: Value,
        diag: Vec<Diagnostic>,
        digest: Option<String>,
    ) -> FeatureReply {
        let mut env = env_in.clone();
        env.profile_id = Some(self.state.active.clone());
        env.phase = FeaturePhase::Done;
        if let Some(o) = data.as_object_mut() {
            o.insert("revision".into(), json!(self.active().revision));
        }
        let mut r = FeatureReply::ok(env, "network", data);
        r.diagnostics = diag;
        r.digest = digest;
        r
    }
    pub(super) fn reply_fail(
        &self,
        env_in: &RequestEnvelope,
        code: &str,
        message: &str,
        details: (bool, bool, Vec<Diagnostic>, FeaturePhase),
    ) -> FeatureReply {
        let (retryable, needs_user, extra, phase) = details;
        let mut env = env_in.clone();
        env.profile_id = Some(self.state.active.clone());
        env.phase = phase;
        let mut r = FeatureReply::error(env, "network", code, message);
        if let Some(first) = r.diagnostics.first_mut() {
            first.retryable = retryable;
            first.needs_user = needs_user;
        }
        r.diagnostics.extend(extra);
        r.data = json!({"revision": self.active().revision, "code": code});
        r
    }

    fn replay(
        &self,
        env: &RequestEnvelope,
        action: &str,
        payload: &Value,
        m: &Memo,
    ) -> FeatureReply {
        if m.action != action || m.payload_digest != digest(payload) {
            let r = self.reply_fail(
                env,
                "request_id_conflict",
                "This request_id was already used for another action.",
                (false, true, Vec::new(), FeaturePhase::Failed),
            );
            return r;
        }
        if m.ok {
            let mut r = self.reply_ok(env, Value::Null, Vec::new(), None);
            r.data = if m.data.is_object() {
                m.data.clone()
            } else {
                json!({"duplicate": true, "idempotent_replay": true})
            };
            r
        } else {
            self.reply_fail(
                env,
                &m.code,
                &m.message,
                (m.retryable, m.needs_user, Vec::new(), m.phase),
            )
        }
    }
    fn remember(&mut self, request_id: &str, action: &str, payload: &Value, reply: &FeatureReply) {
        let (code, message, retryable, needs_user) = if reply.ok {
            (String::new(), String::new(), false, false)
        } else {
            let d = reply.diagnostics.first();
            (
                d.map(|x| x.code.clone()).unwrap_or_else(|| "error".into()),
                d.map(|x| x.message.clone()).unwrap_or_default(),
                d.is_some_and(|x| x.retryable),
                d.is_some_and(|x| x.needs_user),
            )
        };
        self.state.memo.insert(
            request_id.to_owned(),
            Memo {
                action: action.to_owned(),
                ok: reply.ok,
                code,
                message,
                retryable,
                needs_user,
                phase: reply.envelope.phase,
                data: Value::Null,
                payload_digest: digest(payload),
            },
        );
        self.state
            .memo
            .get_mut(request_id)
            .expect("memo just inserted")
            .data = reply.data.clone();
        if !self.state.memo_order.iter().any(|x| x == request_id) {
            self.state.memo_order.push_back(request_id.to_owned());
        }
        while self.state.memo_order.len() > MEMO_LIMIT {
            if let Some(old) = self.state.memo_order.pop_front() {
                self.state.memo.remove(&old);
            }
        }
    }

    pub fn dispatch(&mut self, cmd: FeatureCommand) -> FeatureReply {
        let env = cmd.envelope.clone();
        let action = cmd.action.clone();
        if cmd.module != "network" {
            let mut e = env.clone();
            e.phase = FeaturePhase::Failed;
            return FeatureReply::error(e, "network", "unknown_module", "Unknown feature module.");
        }
        if env.request_id.trim().is_empty() {
            let mut e = env.clone();
            e.phase = FeaturePhase::Failed;
            return FeatureReply::error(
                e,
                "network",
                "invalid_request",
                "A non-empty request_id is required.",
            );
        }
        if action == "query" || action == "snapshot" {
            let mut e = env.clone();
            e.phase = FeaturePhase::Done;
            e.profile_id = Some(self.state.active.clone());
            return FeatureReply::ok(e, "network", self.snapshot_json());
        }
        if action == "plan" {
            return self.act_plan(&env, &cmd.payload);
        }
        if env.cancelled {
            return self.reply_fail(
                &env,
                "request.cancelled",
                "The request was already cancelled.",
                (false, false, Vec::new(), FeaturePhase::Cancelled),
            );
        }
        if let Some(m) = self.state.memo.get(&env.request_id).cloned() {
            return self.replay(&env, &action, &cmd.payload, &m);
        }
        let before = self.state.clone();
        let reply = self.execute(&action, &env, &cmd.payload);
        let code = if reply.ok {
            None
        } else {
            reply.diagnostics.first().map(|d| d.code.clone())
        };
        self.state.feedback = Some(Feedback {
            action: action.clone(),
            request_id: env.request_id.clone(),
            ok: reply.ok,
            phase: reply.envelope.phase,
            diagnostics: reply.diagnostics.clone(),
            code,
            at_ms: self.now_ms(),
        });
        self.remember(&env.request_id, &action, &cmd.payload, &reply);
        if let Err(code) = self.persist() {
            self.state = before;
            self.transient_notices.push(code.to_owned());
            return self.reply_fail(
                &env,
                "state.write_failed",
                "The change could not be saved; the previous state was kept.",
                (true, false, Vec::new(), FeaturePhase::Failed),
            );
        }
        self.transient_notices.clear();
        reply
    }

    pub(super) fn field_provenance(&self, p: &Profile, caps: &Capabilities) -> Value {
        let recommended_v = recommended(caps);
        let inherited_v = settings_from_inherited(p, caps);
        let mut out = Map::new();
        for (key, section) in field_paths() {
            let path = if key == "ipv6" {
                "ipv6".to_owned()
            } else {
                format!("{section}.{key}")
            };
            let get = |v: &Value| -> Option<Value> {
                let mut cur = v;
                for part in path.split('.') {
                    cur = cur.get(part)?;
                }
                Some(cur.clone())
            };
            let Some(actual) = get(&p.draft) else {
                out.insert(path, json!("unset"));
                continue;
            };
            let label = if p.explicit.contains_key(&path) {
                "explicit"
            } else if p.source == "inherit" && get(&inherited_v) == Some(actual.clone()) {
                "inherited"
            } else if get(&recommended_v) == Some(actual.clone()) {
                "recommended"
            } else {
                "custom"
            };
            out.insert(path, json!(label));
        }
        Value::Object(out)
    }

    pub fn snapshot_json(&self) -> Value {
        let p = self.active();
        let caps = self.caps();
        let now = self.now_ms();
        let saved = p.saved_or_default(&caps);
        let is_dirty = p.draft != saved;
        let concrete = concretize(p, &p.draft);
        let settings_digest = digest(&concrete);
        let diagnostics_valid = is_valid(&p.diagnostics);
        let preview = p.preview.as_ref().map(|pv| {
            let expired = now >= pv.expires_ms;
            let matches = pv.base_revision == p.revision && pv.settings_digest == settings_digest && pv.candidate_revision == p.candidate_revision() && !is_dirty;
            json!({
                "digest": pv.digest, "plan_digest": pv.plan_digest, "settings_digest": pv.settings_digest,
                "base_revision": pv.base_revision, "candidate_revision": pv.candidate_revision,
                "created_ms": pv.created_ms, "expires_ms": pv.expires_ms,
                "expires_in_ms": (pv.expires_ms - now).max(0), "expired": expired,
                "valid": matches && !expired, "matches_current": matches,
                "authorized": pv.authorization.is_some(),
                "adopted": pv.authorization.as_ref().is_some_and(|a| a.adopted.is_some()),
                "authorization": pv.authorization.as_ref().map(|a| json!({
                    "compat_digest": a.compat_digest, "state_revision": a.compat_state_revision,
                    "tree_digest": a.tree_digest, "expires_at": a.compat_expires_at,
                    "adopted": a.adopted.is_some(),
                    "valid": matches && !expired && a.compat_expires_at > now && a.adopted.is_some(),
                })),
            })
        });
        let preview_valid = preview
            .as_ref()
            .and_then(|v| v.get("valid"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let preview_expired = preview
            .as_ref()
            .and_then(|v| v.get("expired"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        #[cfg(test)]
        let host_pending = self.state.host.pending_recovery();
        #[cfg(not(test))]
        let host_pending = false;
        #[cfg(test)]
        let degraded = self.interface_degraded();
        #[cfg(not(test))]
        let degraded: Option<String> = None;
        let applied = p.applied.as_ref().map(|a| {
            json!({
                "digest": a.digest, "plan_digest": a.plan_digest, "applied_at_ms": a.applied_at_ms,
                "candidate_revision": a.candidate_revision, "tree_digest": a.enforced_tree_digest,
                "enforced_settings": a.enforced,
            })
        });
        let diff_saved = diff(&saved, &p.draft);
        let diff_applied = p.applied.as_ref().map(|a| diff(&a.settings, &p.draft));
        let diff_preview = p.preview.as_ref().map(|_| diff(&saved, &concrete));
        let can_save = diagnostics_valid && (is_dirty || p.saved.is_none());
        let can_preview = diagnostics_valid && !is_dirty;
        let preview_bound = p.preview.as_ref().is_some_and(|pv| {
            pv.authorization
                .as_ref()
                .is_some_and(|a| a.compat_expires_at > now)
        });
        let preview_authorized = p.preview.as_ref().is_some_and(|pv| {
            pv.authorization
                .as_ref()
                .is_some_and(|a| a.compat_expires_at > now && a.adopted.is_some())
        });
        // Production Apply is delivered to the service as a saved DNS intent
        // (native_settings -> Message::Dns); it never reaches the simulated
        // host takeover, so simulation-only authorization must not gate it.
        let can_apply = preview_valid
            && (preview_authorized || !cfg!(test))
            && !host_pending
            && degraded.is_none()
            && !is_dirty
            && diagnostics_valid;
        #[cfg(test)]
        let host_owned = self.state.host.is_owning();
        #[cfg(not(test))]
        let host_owned = false;
        let last_failure = self
            .state
            .last_failure
            .as_ref()
            .map(|f| json!({"action": f.action, "code": f.code, "retryable": true}));
        let profiles: Vec<Value> = self.state.profiles.iter().map(|(id, pr)| json!({"id": id, "revision": pr.revision, "active": id == &self.state.active})).collect();
        let candidate_meta = json!({
            "profile_id": p.candidate.get("profile_id"), "revision": p.candidate_revision(),
            "origin": p.candidate.get("origin"), "enhanced": p.candidate.get("enhanced"),
            "network_planned": p.candidate.get("network_planned"), "stage": p.candidate.get("stage"),
        });
        let mut notices = self.state.notices.clone();
        for n in &self.transient_notices {
            if !notices.contains(n) {
                notices.push(n.clone());
            }
        }
        let mut can = json!({
            "save": can_save, "preview": can_preview, "apply": can_apply, "discard": is_dirty,
            "reset": p.draft != recommended(&caps), "release": host_owned && !host_pending,
            "recover": host_pending, "retry": last_failure.is_some(), "cancel": p.preview.is_some(),
            "edit": true, "view": true,
        });
        if let Some(o) = can.as_object_mut() {
            o.insert(
                "save_reason".into(),
                json!(if can_save {
                    ""
                } else if is_dirty {
                    "validation.failed"
                } else {
                    "no_changes"
                }),
            );
            o.insert(
                "preview_reason".into(),
                json!(if can_preview {
                    ""
                } else if diagnostics_valid {
                    "draft.unsaved"
                } else {
                    "validation.failed"
                }),
            );
            o.insert(
                "apply_reason".into(),
                json!(if can_apply {
                    ""
                } else if host_pending {
                    "host.recovery_required"
                } else if degraded.is_some() {
                    "host.interface_unavailable"
                } else if preview_expired {
                    "preview.expired"
                } else if p.preview.is_none() {
                    "preview.missing"
                } else if cfg!(test) && !preview_bound {
                    "compat.authorization_required"
                } else if cfg!(test) && !preview_authorized {
                    "compat.adoption_required"
                } else {
                    "preview.stale"
                }),
            );
        }
        #[cfg(test)]
        let host_json = json!({
            "mode": "simulated", "takeover": "simulated",
            "owning": host_owned, "owned_count": self.state.host.owned.len(),
            "pending_recovery": host_pending, "pending_count": self.state.host.pending.len(),
            "degraded": degraded, "owned_conflicts": self.state.host.owned_conflicts(),
        });
        #[cfg(not(test))]
        let host_json = json!({
            "mode": "native", "takeover": "native",
            "owning": false, "owned_count": 0,
            "pending_recovery": false, "pending_count": 0,
            "degraded": Value::Null, "owned_conflicts": [],
        });
        #[cfg(test)]
        let sim_json = json!({
            "permission_denied": self.state.sim.permission_denied,
            "failure_after": self.state.sim.failure_after, "rollback_failure": self.state.sim.rollback_failure,
            "crash_after": self.state.sim.crash_after, "removed_interfaces": self.state.sim.removed_interfaces,
            "clock_offset_ms": self.state.sim.clock_offset_ms,
        });
        #[cfg(not(test))]
        let sim_json = Value::Null;
        json!({
            "schema": SCHEMA,
            "initialized": true,
            "platform": caps,
            "profile": {"id": self.state.active, "revision": p.revision, "candidate_revision": p.candidate_revision(), "profiles": profiles},
            "candidate": candidate_meta,
            "source": p.source,
            "sources": ["recommended", "inherit", "custom"],
            "draft": p.draft,
            "saved": saved,
            "has_saved": p.saved.is_some(),
            "applied_settings": p.applied.as_ref().map(|a| a.settings.clone()),
            "applied_tree": p.applied.as_ref().and_then(|a| a.enforced.as_ref()),
            "diagnostics": p.diagnostics,
            "diagnostics_summary": classify(&p.diagnostics),
            "valid": diagnostics_valid,
            "provenance": self.field_provenance(p, &caps),
            "is_dirty": is_dirty,
            "preview": preview,
            "preview_valid": preview_valid,
            "preview_expired": preview_expired,
            "diff_saved": diff_saved,
            "diff_applied": diff_applied,
            "diff_preview": diff_preview,
            "applied": applied,
            "host": host_json,
            "sim": sim_json,
            "view": p.view,
            "can": can,
            "last_failure": last_failure,
            "feedback": self.state.feedback,
            "notices": notices,
            "now_ms": now,
            "ttl_ms": PREVIEW_TTL_MS,
        })
    }
}

/// UI before service init has no persisted state yet; return an empty read-only
/// descriptor instead of inventing defaults outside init.
pub fn uninitialized_snapshot() -> Value {
    json!({"schema": SCHEMA, "initialized": false, "host": {"mode": "simulated", "takeover": "simulated"}})
}

pub(super) fn candidate_parts(candidate: &Value) -> Result<(String, u64, Inherited), &'static str> {
    let obj = candidate.as_object().ok_or("candidate.invalid")?;
    let pid = obj
        .get("profile_id")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty() && s.len() <= 128)
        .ok_or("candidate.profile_invalid")?;
    let rev = obj
        .get("revision")
        .and_then(Value::as_u64)
        .ok_or("candidate.revision_invalid")?;
    if let Some(v) = obj.get("raw_yaml")
        && !v.is_string()
    {
        return Err("candidate.invalid");
    }
    if let Some(v) = obj.get("enhanced")
        && !v.is_boolean()
    {
        return Err("candidate.invalid");
    }
    if let Some(v) = obj.get("network_planned")
        && !v.is_boolean()
    {
        return Err("candidate.invalid");
    }
    if let Some(v) = obj.get("origin")
        && !v.is_string()
    {
        return Err("candidate.invalid");
    }
    if let Some(v) = obj.get("stage")
        && !v.is_string()
    {
        return Err("candidate.invalid");
    }
    let inherited = inherited_from_candidate(candidate)?;
    Ok((pid.to_owned(), rev, inherited))
}
