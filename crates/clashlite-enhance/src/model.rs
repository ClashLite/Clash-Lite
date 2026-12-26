//! Data model, versioned definitions and canonical digests for enhance items.
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub(crate) const MODULE: &str = "enhance";
pub(crate) const STATE_VERSION: u32 = 1;
pub(crate) const FORMAT_VERSION: u32 = 1;
pub(crate) const MAX_ITEMS: usize = 64;
pub(crate) const MAX_HISTORY_PER_ITEM: usize = 10;
pub(crate) const MAX_NAME_CHARS: usize = 120;
pub(crate) const MAX_SCRIPT_BYTES: usize = 256 * 1024;
pub(crate) const MAX_DEFINITION_BYTES: usize = 1024 * 1024;
pub(crate) const MAX_TREE_BYTES: usize = 16 * 1024 * 1024;
pub(crate) const DEFAULT_SCRIPT_MS: u64 = 1000;
pub(crate) const DEFAULT_CHAIN_MS: u64 = 5000;
pub(crate) const DEFAULT_HEAP_BYTES: usize = 64 * 1024 * 1024;
pub(crate) const DEFAULT_OUTPUT_BYTES: usize = 8 * 1024 * 1024;
pub(crate) const MIN_SCRIPT_MS: u64 = 10;
pub(crate) const MIN_HEAP_BYTES: usize = 1024 * 1024;
pub(crate) const MIN_OUTPUT_BYTES: usize = 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Kind {
    Merge,
    Script,
    Nodes,
}

impl Kind {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Kind::Merge => "merge",
            Kind::Script => "script",
            Kind::Nodes => "nodes",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ScopeKind {
    Global,
    Profile,
}

impl ScopeKind {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            ScopeKind::Global => "global",
            ScopeKind::Profile => "profile",
        }
    }
}

fn default_version() -> u32 {
    FORMAT_VERSION
}

/// Saved revision snapshot for per-item version history and restore-as-draft.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct HistoryEntry {
    #[serde(default)]
    pub rev: u64,
    #[serde(default)]
    pub ts: u64,
    #[serde(default)]
    pub name: String,
    #[serde(default = "default_kind")]
    pub kind: Kind,
    #[serde(default = "default_scope")]
    pub scope: ScopeKind,
    #[serde(default)]
    pub profile_id: Option<String>,
    #[serde(default)]
    pub definition: Value,
    #[serde(default)]
    pub digest: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Item {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default = "default_scope")]
    pub scope: ScopeKind,
    #[serde(default)]
    pub profile_id: Option<String>,
    #[serde(default = "default_kind")]
    pub kind: Kind,
    #[serde(default = "default_version")]
    pub format_version: u32,
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub trusted_digest: Option<String>,
    #[serde(default = "default_source")]
    pub source: String,
    #[serde(default)]
    pub definition: Value,
    #[serde(default)]
    pub digest: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub history: Vec<HistoryEntry>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_digest: Option<String>,
}

fn default_scope() -> ScopeKind {
    ScopeKind::Global
}
fn default_kind() -> Kind {
    Kind::Merge
}
fn default_source() -> String {
    "manual".to_owned()
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct StoredState {
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(default = "default_next")]
    pub next_id: u64,
    #[serde(default)]
    pub items: Vec<Item>,
    #[serde(default = "default_revision")]
    pub revision: u64,
}

fn default_next() -> u64 {
    1
}

fn default_revision() -> u64 {
    1
}

impl Default for StoredState {
    fn default() -> Self {
        Self {
            version: STATE_VERSION,
            next_id: 1,
            items: Vec::new(),
            revision: 1,
        }
    }
}

impl Item {
    pub(crate) fn is_trusted(&self) -> bool {
        !self.digest.is_empty() && self.trusted_digest.as_deref() == Some(self.digest.as_str())
    }

    pub(crate) fn refresh_digest(&mut self) {
        if self.scope == ScopeKind::Global {
            self.profile_id = None;
        }
        self.digest = item_digest(self);
        if self.trusted_digest.as_deref() != Some(self.digest.as_str()) {
            self.trusted_digest = None;
        }
        if !self.is_trusted() {
            self.enabled = false;
        }
    }

    pub(crate) fn push_history(&mut self, rev: u64, ts: u64) {
        let entry = HistoryEntry {
            rev,
            ts,
            name: self.name.clone(),
            kind: self.kind,
            scope: self.scope,
            profile_id: self.profile_id.clone(),
            definition: self.definition.clone(),
            digest: self.digest.clone(),
        };
        if self
            .history
            .first()
            .is_some_and(|h| h.digest == entry.digest && h.name == entry.name)
        {
            return;
        }
        self.history.insert(0, entry);
        self.history.truncate(MAX_HISTORY_PER_ITEM);
    }

    pub(crate) fn snapshot_json(&self, order: usize) -> Value {
        json!({
            "id": self.id,
            "name": self.name,
            "scope": self.scope,
            "profile_id": self.profile_id,
            "kind": self.kind,
            "format_version": self.format_version,
            "enabled": self.enabled,
            "trusted": self.is_trusted(),
            "digest": self.digest,
            "source": self.source,
            "definition": self.definition,
            "order": order,
            "history": self.history,
            "source_url": self.source_url,
            "source_digest": self.source_digest,
        })
    }

    pub(crate) fn applies_to(&self, profile_id: &str) -> bool {
        self.scope == ScopeKind::Global
            || (self.scope == ScopeKind::Profile && self.profile_id.as_deref() == Some(profile_id))
    }
}

/// A diagnostic produced before the common envelope is created. Messages are
/// fixed English fallbacks; the interface translates the stable code instead.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Issue {
    pub code: String,
    pub path: String,
    pub message: String,
    pub retryable: bool,
    pub needs_user: bool,
    /// A real script line when the error came from the interpreter, never a
    /// fabricated config line number.
    pub line: Option<u32>,
}

impl Issue {
    pub(crate) fn new(
        code: impl Into<String>,
        path: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            code: code.into(),
            path: path.into(),
            message: message.into(),
            retryable: false,
            needs_user: false,
            line: None,
        }
    }

    pub(crate) fn with_line(mut self, line: Option<u32>) -> Self {
        self.line = line;
        self
    }

    pub(crate) fn retryable(mut self) -> Self {
        self.retryable = true;
        self
    }

    pub(crate) fn needs_user(mut self) -> Self {
        self.needs_user = true;
        self
    }
}

pub(crate) fn issue_code(key: &str) -> String {
    // Keys are English identifiers and never contain user data.
    format!("enhance.{key}")
}

/// JSON pointer for a structured path. Slash and tilde inside object keys are
/// escaped so a node name like a/b cannot be confused with a descendant.
pub(crate) fn pointer(segments: &[Value]) -> String {
    let mut out = String::new();
    for segment in segments {
        out.push('/');
        match segment {
            Value::String(text) => out.push_str(&text.replace('~', "~0").replace('/', "~1")),
            Value::Number(number) => out.push_str(&number.to_string()),
            _ => out.push('?'),
        }
    }
    if out.is_empty() { "/".to_owned() } else { out }
}

pub(crate) fn canonical_json(value: &Value) -> String {
    let mut out = String::new();
    push_canonical(value, &mut out);
    out
}

fn push_canonical(value: &Value, out: &mut String) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(true) => out.push_str("true"),
        Value::Bool(false) => out.push_str("false"),
        Value::Number(number) => out.push_str(&number.to_string()),
        Value::String(text) => {
            out.push_str(&serde_json::to_string(text).unwrap_or_else(|_| "\"\"".to_owned()));
        }
        Value::Array(items) => {
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                push_canonical(item, out);
            }
            out.push(']');
        }
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort_unstable();
            out.push('{');
            for (index, key) in keys.into_iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                out.push_str(&serde_json::to_string(key).unwrap_or_else(|_| "\"\"".to_owned()));
                out.push(':');
                push_canonical(&map[key], out);
            }
            out.push('}');
        }
    }
}

pub(crate) use clashlite_common::sha256_hex;

pub(crate) fn item_digest(item: &Item) -> String {
    let mut payload = String::from("clashlite-enhance-item-v1\n");
    payload.push_str(item.kind.as_str());
    payload.push('\n');
    payload.push_str(&item.format_version.to_string());
    payload.push('\n');
    payload.push_str(item.scope.as_str());
    payload.push('\n');
    payload.push_str(item.profile_id.as_deref().unwrap_or(""));
    payload.push('\n');
    payload.push_str(&canonical_json(&item.definition));
    sha256_hex(payload.as_bytes())
}

pub(crate) fn tree_digest(tree: &Value) -> String {
    sha256_hex(canonical_json(tree).as_bytes())
}

pub(crate) fn chain_digest(chain: &[Item]) -> String {
    let mut payload = String::from("clashlite-enhance-chain-v1\n");
    for item in chain {
        payload.push_str(&item.id);
        payload.push(' ');
        payload.push_str(&item.digest);
        payload.push('\n');
    }
    sha256_hex(payload.as_bytes())
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub(crate) struct Limits {
    pub script_ms: u64,
    pub chain_ms: u64,
    pub heap_bytes: usize,
    pub output_bytes: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            script_ms: DEFAULT_SCRIPT_MS,
            chain_ms: DEFAULT_CHAIN_MS,
            heap_bytes: DEFAULT_HEAP_BYTES,
            output_bytes: DEFAULT_OUTPUT_BYTES,
        }
    }
}

impl Limits {
    /// Callers may lower budgets for a preview, never raise them above defaults.
    pub(crate) fn from_payload(payload: &Value) -> Self {
        let mut limits = Self::default();
        let Some(requested) = payload.get("limits").and_then(Value::as_object) else {
            return limits;
        };
        if let Some(value) = requested.get("script_ms").and_then(Value::as_u64) {
            limits.script_ms = value.clamp(MIN_SCRIPT_MS, DEFAULT_SCRIPT_MS);
        }
        if let Some(value) = requested.get("chain_ms").and_then(Value::as_u64) {
            limits.chain_ms = value.clamp(MIN_SCRIPT_MS, DEFAULT_CHAIN_MS);
        }
        if let Some(value) = requested.get("heap_bytes").and_then(Value::as_u64) {
            limits.heap_bytes = (value as usize).clamp(MIN_HEAP_BYTES, DEFAULT_HEAP_BYTES);
        }
        if let Some(value) = requested.get("output_bytes").and_then(Value::as_u64) {
            limits.output_bytes = (value as usize).clamp(MIN_OUTPUT_BYTES, DEFAULT_OUTPUT_BYTES);
        }
        limits.chain_ms = limits.chain_ms.max(limits.script_ms);
        limits
    }

    pub(crate) fn snapshot_json(&self) -> Value {
        json!({
            "script_ms": self.script_ms,
            "chain_ms": self.chain_ms,
            "heap_bytes": self.heap_bytes,
            "output_bytes": self.output_bytes,
        })
    }
}

pub(crate) fn validate_item(item: &Item) -> Vec<Issue> {
    let mut issues = Vec::new();
    let name = item.name.trim();
    if name.is_empty() {
        issues.push(Issue::new(
            issue_code("issue.name.empty"),
            "/name",
            "A name is required.",
        ));
    } else if item.name.chars().count() > MAX_NAME_CHARS {
        issues.push(Issue::new(
            issue_code("issue.name.too_long"),
            "/name",
            "The name is too long.",
        ));
    } else if item.name.chars().any(|c| c.is_control() && c != ' ') {
        issues.push(Issue::new(
            issue_code("issue.name.control"),
            "/name",
            "The name contains control characters.",
        ));
    }
    if item.format_version != FORMAT_VERSION {
        issues.push(Issue::new(
            issue_code("issue.format.unsupported"),
            "/format_version",
            "The enhancement format version is not supported.",
        ));
        return issues;
    }
    if item.scope == ScopeKind::Profile {
        match item.profile_id.as_deref() {
            Some(id)
                if !id.trim().is_empty()
                    && id.len() <= 256
                    && !id.chars().any(char::is_control) => {}
            _ => issues.push(Issue::new(
                issue_code("issue.scope.profile_missing"),
                "/profile_id",
                "A subscription ID is required for a subscription-scoped enhancement.",
            )),
        }
    }
    if item.source.len() > 128 || item.source.chars().any(char::is_control) {
        issues.push(Issue::new(
            issue_code("issue.source.invalid"),
            "/source",
            "The source label is invalid.",
        ));
    }
    if canonical_json(&item.definition).len() > MAX_DEFINITION_BYTES {
        issues.push(Issue::new(
            issue_code("issue.definition.too_large"),
            "/definition",
            "The definition is too large.",
        ));
    }
    match item.kind {
        Kind::Merge => issues.extend(super::merge::validate_definition(
            &item.definition,
            item.format_version,
        )),
        Kind::Nodes => issues.extend(super::nodes::validate_definition(
            &item.definition,
            item.format_version,
        )),
        Kind::Script => issues.extend(super::js::validate_definition(
            &item.definition,
            item.format_version,
        )),
    }
    issues
}

/// The standard cross-module candidate. Unknown keys are retained untouched.
#[derive(Clone, Debug)]
pub(crate) struct Candidate {
    pub value: Value,
    pub tree: Value,
    pub profile_id: String,
    pub revision: u64,
}

impl Candidate {
    pub(crate) fn parse(payload: &Value) -> Result<Self, Issue> {
        let Some(object) = payload.as_object() else {
            return Err(Issue::new(
                issue_code("candidate.invalid"),
                "/",
                "The candidate must be a JSON object.",
            ));
        };
        let profile_id = object
            .get("profile_id")
            .and_then(Value::as_str)
            .filter(|id| !id.trim().is_empty())
            .ok_or_else(|| {
                Issue::new(
                    issue_code("candidate.profile_missing"),
                    "/profile_id",
                    "A subscription ID is required.",
                )
            })?
            .to_owned();
        let revision = object
            .get("revision")
            .and_then(Value::as_u64)
            .ok_or_else(|| {
                Issue::new(
                    issue_code("candidate.revision_missing"),
                    "/revision",
                    "A revision number is required.",
                )
            })?;
        if object
            .get("enhanced")
            .and_then(Value::as_bool)
            .unwrap_or(false)
        {
            return Err(Issue::new(
                issue_code("candidate.already_enhanced"),
                "/enhanced",
                "This candidate was already enhanced; applying the chain again is not allowed.",
            ));
        }
        let origin = object
            .get("origin")
            .and_then(Value::as_str)
            .unwrap_or("manual");
        if !matches!(origin, "profile" | "migration" | "manual") {
            return Err(Issue::new(
                issue_code("candidate.origin_unknown"),
                "/origin",
                "The candidate origin is not supported.",
            ));
        }
        if let Some(enhanced) = object.get("enhanced")
            && !enhanced.is_boolean()
        {
            return Err(Issue::new(
                issue_code("candidate.invalid"),
                "/enhanced",
                "The enhanced marker must be a boolean.",
            ));
        }
        if let Some(stage) = object.get("stage")
            && !stage.is_string()
        {
            return Err(Issue::new(
                issue_code("candidate.invalid"),
                "/stage",
                "The stage must be a string.",
            ));
        }
        if let Some(raw) = object.get("raw_yaml")
            && !raw.is_string()
        {
            return Err(Issue::new(
                issue_code("candidate.invalid"),
                "/raw_yaml",
                "The raw YAML field must be a string.",
            ));
        }
        let tree = object
            .get("tree")
            .filter(|value| value.is_object())
            .cloned()
            .ok_or_else(|| {
                Issue::new(
                    issue_code("candidate.tree_missing"),
                    "/tree",
                    "The candidate tree must be an object.",
                )
            })?;
        if canonical_json(&tree).len() > MAX_TREE_BYTES {
            return Err(Issue::new(
                issue_code("candidate.too_large"),
                "/tree",
                "The candidate tree exceeds the size limit.",
            ));
        }
        let value = payload.clone();
        Ok(Self {
            value,
            tree,
            profile_id,
            revision,
        })
    }

    pub(crate) fn with_tree(&self, tree: Value) -> Value {
        let mut out = self.value.clone();
        out["tree"] = tree;
        out["enhanced"] = Value::Bool(true);
        out["stage"] = Value::String("enhanced".to_owned());
        // A tree transformed by an enhancement no longer has the upstream
        // serialization that `raw_yaml` used to describe. Keeping the old
        // bytes would make the host apply either stale or inconsistent data.
        // The host serializes `tree` again from this canonical candidate.
        if let Some(object) = out.as_object_mut() {
            object.remove("raw_yaml");
        }
        out["revision"] = Value::from(self.revision.saturating_add(1));
        out["base_revision"] = Value::from(self.revision);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transformed_candidate_drops_yaml_from_the_previous_tree() {
        let payload = json!({
            "profile_id": "fixture-profile",
            "revision": 7,
            "enhanced": false,
            "raw_yaml": "proxies: []\nvalue: old",
            "tree": {"proxies": [], "value": "old"}
        });
        let candidate = Candidate::parse(&payload).expect("valid candidate");
        let output = candidate.with_tree(json!({"proxies": [], "value": "new"}));
        assert!(output.get("raw_yaml").is_none());
        assert_eq!(output["tree"]["value"], "new");
        assert_eq!(output["revision"], 8);
        assert_eq!(output["base_revision"], 7);
        assert_eq!(output["enhanced"], true);
        assert_eq!(output["stage"], "enhanced");
        assert_eq!(output["profile_id"], "fixture-profile");
    }
}
