//! Read-only configuration check for the moments a user decides whether to trust a
//! configuration: a subscription card, the editor, an import preview and diagnostics.
//! Nothing here is stored or applied. The check reports what the app would run, what it
//! takes over from the profile and what the packaged kernel says about the result; saving
//! and enabling stay with the native catalog.
use super::diff::{DiffEntry, diff_trees, summarize};
use super::redact::Scrubber;
use super::screen::{self, CompatDiag, FieldTrace, Options};
use super::yaml::{self, DiagLevel, Limits, ParseDiag};
use crate::features::common::{Diagnostic, FeatureReply, Severity, hex_encode, sha256_hex};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

/// How far the check got. A `Parse` report has no tree to show.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    Parse,
    Screen,
}

/// What this machine's settings take over in a profile. Read from the live settings so
/// a conflict can name the setting that resolves it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostPolicy {
    /// `false` blocks IPv6 connections and AAAA lookups whatever the profile says.
    pub ipv6: bool,
}

/// The packaged kernel's verdict on the configuration rendered the way this app runs it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "state", content = "detail")]
pub enum KernelVerdict {
    /// No usable kernel, or the source did not parse. Never a pass.
    NotRun,
    Passed,
    Failed(String),
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct CheckReport {
    pub stage: Stage,
    /// Format errors and fields this client refuses. No acknowledgement bypasses them.
    pub blocked: bool,
    /// Paths of risky changes the user may accept one by one.
    pub needs_confirmation: Vec<String>,
    pub diagnostics: Vec<Diagnostic>,
    /// Digest of what decides the verdict: the scrubbed source, the policy and the
    /// acknowledged paths. Binds a confirmation to exactly this content.
    pub digest: String,
    /// The configuration as written, secrets scrubbed.
    pub original: Value,
    /// The configuration this client would run, secrets scrubbed.
    pub enforced: Value,
    pub traces: Vec<FieldTrace>,
    pub counts: Value,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct CheckOutcome {
    pub report: CheckReport,
    /// Changes between the source and what the client runs, in the diff summary shape.
    pub diff: Value,
    /// The same changes field by field, so the window can name what is taken over.
    pub changes: Vec<DiffEntry>,
    pub kernel: KernelVerdict,
}

pub fn host_platform() -> &'static str {
    if cfg!(target_os = "windows") {
        "windows"
    } else if cfg!(target_os = "macos") {
        "macos"
    } else if cfg!(target_os = "android") {
        "android"
    } else {
        "linux"
    }
}

fn random_secret() -> String {
    let mut buf = [0u8; 32];
    if getrandom::fill(&mut buf).is_err() {
        // Only when the OS generator is unavailable: time, pid and an address.
        let seed = format!(
            "{}:{}:{:p}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0),
            std::process::id(),
            &buf
        );
        return sha256_hex(seed.as_bytes());
    }
    hex_encode(&buf)
}

fn yaml_diag_to_common(d: &ParseDiag) -> Diagnostic {
    let severity = match d.level {
        DiagLevel::Error => Severity::Error,
        DiagLevel::Warning => Severity::Warning,
        DiagLevel::Info => Severity::Info,
    };
    // A diagnostic without a field path still points somewhere: its position.
    let path = if d.path.is_empty() || d.path == "$" {
        format!("yaml[{}:{}]", d.line, d.column)
    } else {
        d.path.clone()
    };
    Diagnostic {
        code: d.code.to_string(),
        path,
        severity,
        message: format!("line {}, column {}: {}", d.line, d.column, d.message),
        retryable: false,
        needs_user: false,
        redacted: true,
    }
}

fn compat_diag_to_common(c: &CompatDiag) -> Diagnostic {
    let severity = match c.severity.as_str() {
        "error" => Severity::Error,
        "warning" => Severity::Warning,
        _ => Severity::Info,
    };
    Diagnostic {
        code: c.code.clone(),
        path: c.path.clone(),
        severity,
        message: c.message.clone(),
        retryable: c.retryable,
        needs_user: c.needs_user,
        redacted: true,
    }
}

/// Only the keys the app runs, prepared the way the app prepares them. Everything else is
/// the app's own setting, so it is shown as taken over rather than graded against a policy
/// the app never asks the profile for.
fn kept(tree: &Value) -> Value {
    const PORTS: [&str; 3] = ["mixed-port", "port", "socks-port"];
    let port_of =
        |map: &serde_json::Map<String, Value>, key: &str| map.get(key).and_then(Value::as_u64);
    let mut map: serde_json::Map<String, Value> = tree
        .as_object()
        .map(|map| {
            map.iter()
                .filter(|(key, _)| crate::core::PROFILE_KEYS.contains(&key.as_str()))
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect()
        })
        .unwrap_or_default();
    // The app listens on its own default when the profile names no usable port and
    // ignores a port of 0.
    if !PORTS
        .iter()
        .any(|key| port_of(&map, key).is_some_and(|p| p > 0))
    {
        map.insert("port".into(), crate::core::DEFAULT_PORT.into());
    }
    for key in PORTS {
        if port_of(&map, key) == Some(0) {
            map.remove(key);
        }
    }
    Value::Object(map)
}

/// A control port the app could use right now. The real one is chosen when the service
/// starts, so the check only needs one that cannot collide with the profile's listeners.
fn free_control_port() -> u16 {
    std::net::TcpListener::bind(("127.0.0.1", 0))
        .ok()
        .and_then(|listener| listener.local_addr().ok())
        .map(|address| address.port())
        .unwrap_or(crate::core::DEFAULT_PORT + 1)
}

/// Parses the whole document and screens the part the app would run. Acknowledged paths
/// stop being reported as needing confirmation; errors stay errors whatever is acknowledged.
pub fn check(yaml: &str, policy: &HostPolicy, acknowledged: &[String]) -> CheckReport {
    let parsed = yaml::parse_with(yaml, Limits::default());
    let common: Vec<Diagnostic> = parsed.diagnostics.iter().map(yaml_diag_to_common).collect();
    let counts = json!({
        "bytes": yaml.len(),
        "nodes": parsed.nodes,
        "alias_expansions": parsed.alias_expansions,
        "documents": parsed.documents,
        "diagnostics": parsed.diagnostics.len(),
        "errors": parsed.diagnostics.iter().filter(|d| d.level == DiagLevel::Error).count(),
        "warnings": parsed.diagnostics.iter().filter(|d| d.level == DiagLevel::Warning).count(),
    });
    let blocked = |diagnostics: Vec<Diagnostic>| CheckReport {
        stage: Stage::Parse,
        blocked: true,
        needs_confirmation: Vec::new(),
        // Without a tree the source text itself identifies the checked content.
        digest: sha256_hex(yaml.as_bytes()),
        diagnostics,
        original: Value::Null,
        enforced: Value::Null,
        traces: Vec::new(),
        counts: counts.clone(),
    };
    if parsed.has_errors() {
        return blocked(common);
    }
    let tree = parsed.value.clone().unwrap_or_else(|| json!({}));
    if !tree.is_object() {
        let mut diagnostics = common;
        diagnostics.push(Diagnostic::new(
            "compat_not_mapping",
            "$",
            Severity::Error,
            "the configuration must be a mapping at the top level",
        ));
        return blocked(diagnostics);
    }
    // The client injects its own control secret, so the candidate's is only scrubbed.
    let secret = random_secret();
    let options = Options {
        ipv6: policy.ipv6,
        // The app owns listening, TUN and the controller; the profile's values are dropped.
        api_port: free_control_port(),
        allow_lan: true,
        tun_allowed: true,
        control_secret: String::new(),
        reserved_ports: Vec::new(),
        acknowledged: acknowledged.to_vec(),
    };
    let screened = screen::screen(&kept(&tree), &options, host_platform(), &secret);
    let mut scrubber = Scrubber::new();
    scrubber.add_secret(&secret);
    scrubber.collect_from(&tree);
    let enforced = scrubber.scrub_value(&screened.tree);
    let original = scrubber.scrub_value(&tree);
    let mut diagnostics = common;
    diagnostics.extend(screened.diagnostics.iter().map(compat_diag_to_common));
    // The app does not need an HTTP `port`: it listens on its mixed port when the profile
    // names none, so that screen error describes the retired workbench, not this app.
    diagnostics.retain(|d| !(d.code == "compat_missing_required" && d.path == "port"));
    for d in &mut diagnostics {
        d.path = scrubber.scrub_text(&d.path);
        d.message = scrubber.scrub_text(&d.message);
    }
    let mut acknowledged_sorted = acknowledged.to_vec();
    acknowledged_sorted.sort();
    CheckReport {
        stage: Stage::Screen,
        blocked: diagnostics
            .iter()
            .any(|d| matches!(d.severity, Severity::Error | Severity::Blocking)),
        needs_confirmation: screened.needs_confirmation.clone(),
        diagnostics,
        // The enforced tree carries a controller port chosen for this run, so the digest
        // binds the confirmation to what actually decides the verdict: the source as
        // written, the policy and what the user acknowledged.
        digest: sha256_hex(
            json!({
                "source": original,
                "ipv6": policy.ipv6,
                "acknowledged": acknowledged_sorted,
            })
            .to_string()
            .as_bytes(),
        ),
        original,
        enforced,
        traces: screened.traces,
        counts,
    }
}

/// The full result for one candidate. `kernel` comes from the app's own rendering
/// pipeline; a source that did not parse is never sent to the kernel.
pub fn check_with_kernel(
    yaml: &str,
    policy: &HostPolicy,
    acknowledged: &[String],
    kernel: impl FnOnce() -> Result<(), String>,
) -> CheckOutcome {
    let report = check(yaml, policy, acknowledged);
    let kernel = if report.stage == Stage::Screen {
        match kernel() {
            Ok(()) => KernelVerdict::Passed,
            Err(e) => KernelVerdict::Failed(e),
        }
    } else {
        KernelVerdict::NotRun
    };
    let changes = diff_trees(
        "screen",
        "enforce",
        "client_policy",
        "modify",
        &report.original,
        &report.enforced,
    );
    let diff = summarize(&changes);
    CheckOutcome {
        report,
        diff,
        changes,
        kernel,
    }
}

/// Aggregates `capabilities.json` so a report can say what this client supports. It
/// describes support, never that a given configuration was tested.
#[cfg(test)]
pub fn capabilities() -> Value {
    let table: Value =
        serde_json::from_str(include_str!("capabilities.json")).unwrap_or(Value::Null);
    let fields = table
        .get("fields")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let tally = |key: &str| {
        let mut counts = serde_json::Map::new();
        for f in &fields {
            if let Some(c) = f.get(key).and_then(Value::as_str) {
                let n = counts.get(c).and_then(Value::as_u64).unwrap_or(0) + 1;
                counts.insert(c.to_string(), json!(n));
            }
        }
        Value::Object(counts)
    };
    json!({
        "id": table.get("id").cloned().unwrap_or(Value::Null),
        "version": table.get("version").cloned().unwrap_or(Value::Null),
        "kernel": table.get("kernel").cloned().unwrap_or(Value::Null),
        "fields": fields.len(),
        "by_classification": tally("classification"),
        "by_decision": tally("decision"),
        "by_verification": tally("verification"),
    })
}

/// True when nothing blocks and the kernel accepted what the app would run.
pub fn usable(outcome: &CheckOutcome) -> bool {
    !outcome.report.blocked && outcome.kernel == KernelVerdict::Passed
}

/// Plain-text report with no secrets, ready to copy. Field values are limited to the
/// change summary, which is already redacted.
pub fn redacted_report(outcome: &CheckOutcome) -> String {
    let mut lines = Vec::new();
    lines.push(format!(
        "stage: {}\nverdict: {}",
        outcome.report.stage.to_ascii_lowercase(),
        if outcome.report.blocked {
            "blocked"
        } else if outcome.report.needs_confirmation.is_empty() {
            "passed"
        } else {
            "needs_confirmation"
        }
    ));
    lines.push(format!("digest: {}", outcome.report.digest));
    for d in &outcome.report.diagnostics {
        lines.push(format!(
            "{:?} {} {}: {}",
            d.severity, d.code, d.path, d.message
        ));
    }
    lines.push(format!(
        "needs_confirmation: {}",
        if outcome.report.needs_confirmation.is_empty() {
            "none".to_owned()
        } else {
            outcome.report.needs_confirmation.join(", ")
        }
    ));
    lines.push(format!("changes: {}", outcome.diff));
    let paths: Vec<&str> = outcome.changes.iter().map(|c| c.path.as_str()).collect();
    lines.push(format!("changed_paths: {}", paths.join(", ")));
    lines.push(match &outcome.kernel {
        KernelVerdict::NotRun => "kernel: not_verified".to_owned(),
        KernelVerdict::Passed => "kernel: verified".to_owned(),
        KernelVerdict::Failed(e) => format!("kernel: failed {e}"),
    });
    lines.join("\n")
}

impl Stage {
    pub fn to_ascii_lowercase(self) -> &'static str {
        match self {
            Self::Parse => "parse",
            Self::Screen => "screen",
        }
    }
}

/// Results of the most recent checks, by request id. Kept per request so two checks
/// running close together (two cards, or the editor and a card) never read each other's
/// answer, and so an old reply can never overwrite a newer one.
static RESULTS: Mutex<VecDeque<(String, CheckOutcome)>> = Mutex::new(VecDeque::new());
const RESULTS_KEPT: usize = 8;

/// A read-only in-process check returns directly to the requesting editor.
/// No access to the command envelope, kernel path or host policy crosses Binder.
pub struct LocalRequest {
    command: crate::features::common::FeatureCommand,
    reply: LocalReply,
}

pub struct LocalReport {
    pub outcome: CheckOutcome,
    /// Includes the unredacted source and routing. Never sent to the UI.
    pub fingerprint: String,
}

pub(crate) struct LocalReply {
    expected: Option<String>,
    tx: async_channel::Sender<LocalReport>,
}

impl LocalRequest {
    pub fn prepare(
        id: u64,
        draft: Option<String>,
        acknowledged: &[String],
        expected: Option<String>,
    ) -> (Self, async_channel::Receiver<LocalReport>) {
        use crate::features::common::{FeatureCommand, RequestEnvelope};
        let (tx, rx) = async_channel::bounded(1);
        let mut payload = json!({"id":id, "acknowledged":acknowledged});
        if let Some(yaml) = draft {
            payload["yaml"] = Value::String(yaml);
        }
        let command = FeatureCommand::new(
            "config_check",
            "check",
            RequestEnvelope::new("local-check", None, 0),
            payload,
        );
        (
            Self {
                command,
                reply: LocalReply { expected, tx },
            },
            rx,
        )
    }
    pub(crate) fn split(self) -> (crate::features::common::FeatureCommand, LocalReply) {
        (self.command, self.reply)
    }
}

impl LocalReply {
    pub(crate) fn finish(self, payload: &Value) {
        if self.tx.is_closed() {
            return;
        }
        let Some(yaml) = payload.get("yaml").and_then(Value::as_str) else {
            return;
        };
        // Redaction makes the public report digest insensitive to a changed
        // password. Bind acknowledgements to the private, exact candidate too.
        let fingerprint = sha256_hex(
            json!([
                sha256_hex(yaml.as_bytes()),
                &payload["policy"],
                &payload["routes"]
            ])
            .to_string()
            .as_bytes(),
        );
        if self
            .expected
            .is_some_and(|expected| expected != fingerprint)
        {
            return;
        }
        let outcome = run_candidate(payload, yaml);
        let _ = self.tx.try_send(LocalReport {
            outcome,
            fingerprint,
        });
    }
}

fn run_candidate(payload: &Value, yaml: &str) -> CheckOutcome {
    let policy: HostPolicy = crate::features::common::from_json_value(&payload["policy"])
        .unwrap_or(HostPolicy { ipv6: true });
    let acknowledged: Vec<String> = payload
        .get("acknowledged")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    check_with_kernel(yaml, &policy, &acknowledged, || {
        // The service only names the kernel after verifying it is the packaged one.
        match (
            payload.get("exe").and_then(Value::as_str),
            payload.get("dir").and_then(Value::as_str),
        ) {
            (Some(exe), Some(dir)) if !exe.is_empty() => {
                let routes: crate::routing::Routes =
                    crate::features::common::from_json_value(&payload["routes"])
                        .unwrap_or_default();
                crate::core::inspect(
                    std::path::Path::new(exe),
                    std::path::Path::new(dir),
                    yaml,
                    &routes,
                )
                .map(|_| ())
                .map_err(|e| e.to_owned())
            }
            _ => Err("kernel_unavailable".into()),
        }
    })
}

/// Service entry: runs the whole check off the service loop. The payload carries what
/// only the service knows: the source text, the policy and where the kernel lives.
pub(crate) fn handle(command: crate::features::common::FeatureCommand) -> FeatureReply {
    use crate::features::common::{FeaturePhase, RequestEnvelope};
    let mut envelope: RequestEnvelope = command.envelope.clone();
    let payload = &command.payload;
    let id = command.envelope.request_id.clone();
    let fail = |code: &str| {
        let mut failed = envelope.clone();
        failed.phase = FeaturePhase::Failed;
        FeatureReply::error(failed, "config_check", code, code)
    };
    let Some(yaml) = payload.get("yaml").and_then(Value::as_str) else {
        return fail("check_target_missing");
    };
    let outcome = run_candidate(payload, yaml);
    let mut results = RESULTS.lock().unwrap_or_else(|e| e.into_inner());
    if results.len() >= RESULTS_KEPT {
        results.pop_front();
    }
    results.push_back((id.clone(), outcome.clone()));
    drop(results);
    envelope.phase = FeaturePhase::Done;
    FeatureReply::ok(
        envelope,
        "config_check",
        json!({ "request_id": id, "outcome": outcome }),
    )
}

#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
pub(crate) fn store_remote(request_id: String, outcome: CheckOutcome) {
    let mut results = RESULTS.lock().unwrap_or_else(|e| e.into_inner());
    if results.iter().any(|(id, _)| id == &request_id) {
        return;
    }
    if results.len() >= RESULTS_KEPT {
        results.pop_front();
    }
    results.push_back((request_id, outcome));
}

/// The result of one request, if it has arrived.
pub fn take(request_id: &str) -> Option<CheckOutcome> {
    let mut results = RESULTS.lock().unwrap_or_else(|e| e.into_inner());
    let index = results.iter().position(|(id, _)| id == request_id)?;
    Some(results.remove(index)?.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn policy() -> HostPolicy {
        HostPolicy { ipv6: true }
    }

    #[test]
    fn broken_yaml_is_blocked_at_parse_with_a_position() {
        let outcome = check_with_kernel("proxies: [\n  {name: a\n", &policy(), &[], || {
            panic!("a source that did not parse is never sent to the kernel")
        });
        let report = &outcome.report;
        assert_eq!(report.stage, Stage::Parse);
        assert!(report.blocked);
        assert!(report.original.is_null());
        assert_eq!(outcome.kernel, KernelVerdict::NotRun);
        assert!(
            report
                .diagnostics
                .iter()
                .any(|d| d.severity == Severity::Error && d.message.contains("line ")),
            "{:?}",
            report.diagnostics
        );
        assert!(!usable(&outcome));
    }

    #[test]
    fn non_mapping_top_level_is_blocked_at_parse() {
        let outcome = check_with_kernel("- a\n- b\n", &policy(), &[], || Ok(()));
        assert_eq!(outcome.report.stage, Stage::Parse);
        assert!(outcome.report.blocked);
        assert_eq!(outcome.kernel, KernelVerdict::NotRun);
    }

    #[test]
    fn the_app_listens_on_its_default_port_when_the_profile_names_none() {
        let outcome = check_with_kernel(
            "mode: rule\nport: 0\nrules: ['MATCH,DIRECT']\n",
            &policy(),
            &[],
            || Ok(()),
        );
        assert!(!outcome.report.blocked, "{:?}", outcome.report.diagnostics);
        assert_eq!(outcome.report.enforced["port"], crate::core::DEFAULT_PORT);
        let own = check_with_kernel(
            "mode: rule\nmixed-port: 7899\nrules: ['MATCH,DIRECT']\n",
            &policy(),
            &[],
            || Ok(()),
        );
        assert_eq!(own.report.enforced["mixed-port"], 7899);
        let broken = check_with_kernel(
            "mode: rule\nmixed-port: 70000\nrules: ['MATCH,DIRECT']\n",
            &policy(),
            &[],
            || Ok(()),
        );
        assert!(
            broken.report.blocked,
            "a port the app cannot bind is reported"
        );
    }

    #[test]
    fn fields_the_app_owns_are_reported_as_taken_over_not_as_errors() {
        // TUN, LAN and the controller are the app's own settings; none of this blocks.
        let yaml = "mode: rule\nallow-lan: true\ntun: {enable: true}\nexternal-controller: 0.0.0.0:9090\nsecret: hunter2\ndns: {enable: true}\nrules: ['MATCH,DIRECT']\n";
        let outcome = check_with_kernel(yaml, &policy(), &[], || Ok(()));
        assert_eq!(outcome.report.stage, Stage::Screen);
        assert!(!outcome.report.blocked, "{:?}", outcome.report.diagnostics);
        assert!(usable(&outcome));
        // The candidate secret never reaches anything the window can show or copy.
        let shown = serde_json::to_string(&outcome.report.enforced).unwrap();
        assert!(
            shown.contains("127.0.0.1"),
            "controller is forced to loopback"
        );
        assert!(!shown.contains("hunter2"));
        assert!(
            !serde_json::to_string(&outcome.report.original)
                .unwrap()
                .contains("hunter2")
        );
        assert!(!redacted_report(&outcome).contains("hunter2"));
        let changed: Vec<&str> = outcome.changes.iter().map(|c| c.path.as_str()).collect();
        assert!(
            changed.contains(&"tun") && changed.contains(&"dns"),
            "{changed:?}"
        );
    }

    #[test]
    fn the_digest_ignores_the_run_specific_control_port() {
        let yaml = "mode: rule\nrules: ['MATCH,DIRECT']\n";
        assert_eq!(
            check(yaml, &policy(), &[]).digest,
            check(yaml, &policy(), &[]).digest
        );
        // Different source, policy or acknowledgement is a different confirmation.
        assert_ne!(
            check(yaml, &policy(), &[]).digest,
            check("mode: global\nrules: ['MATCH,DIRECT']\n", &policy(), &[]).digest
        );
        assert_ne!(
            check(yaml, &policy(), &[]).digest,
            check(yaml, &HostPolicy { ipv6: false }, &[]).digest
        );
        assert_ne!(
            check(yaml, &policy(), &[]).digest,
            check(yaml, &policy(), &["tun.enable".into()]).digest
        );
    }

    #[test]
    fn an_acknowledged_path_stops_asking_and_no_acknowledgement_unblocks_an_error() {
        // A group bound to one interface is allowed, but only once the user has said so,
        // and only for exactly the content that was checked.
        let yaml = "mode: rule\nproxy-groups: [{name: g, type: select, proxies: [DIRECT], interface-name: en0}]\nrules: ['MATCH,DIRECT']\n";
        let path = "proxy-groups[0].interface-name";
        let asked = check(yaml, &policy(), &[]);
        assert!(!asked.blocked);
        assert_eq!(asked.needs_confirmation, [path]);
        let agreed = check(yaml, &policy(), &[path.into()]);
        assert!(
            agreed.needs_confirmation.is_empty(),
            "{:?}",
            agreed.diagnostics
        );
        assert_ne!(asked.digest, agreed.digest);
        // Acknowledging what nothing asked for changes nothing the report says.
        let plain = "mode: rule\nrules: ['MATCH,DIRECT']\n";
        let untouched = check(plain, &policy(), &[]);
        let extra = check(plain, &policy(), &[path.into()]);
        assert!(extra.needs_confirmation.is_empty());
        assert_eq!(extra.diagnostics, untouched.diagnostics);
        // An error stays an error whatever is acknowledged, so it is never offered above.
        let broken = format!("mixed-port: 70000\n{yaml}");
        let refused = check(&broken, &policy(), &[path.into()]);
        assert!(refused.blocked, "{:?}", refused.diagnostics);
    }

    #[test]
    fn ipv6_policy_removes_ipv6_from_what_the_app_runs() {
        let yaml = "mode: rule\nipv6: true\nrules: ['MATCH,DIRECT']\n";
        let on = check(yaml, &policy(), &[]);
        let off = check(yaml, &HostPolicy { ipv6: false }, &[]);
        assert_eq!(on.enforced["ipv6"], true);
        assert_ne!(off.enforced["ipv6"], true);
        assert!(!off.blocked);
    }

    #[test]
    fn kernel_verdicts_are_kept_apart() {
        let yaml = "mode: rule\nrules: ['MATCH,DIRECT']\n";
        let passed = check_with_kernel(yaml, &policy(), &[], || Ok(()));
        assert_eq!(passed.kernel, KernelVerdict::Passed);
        assert!(usable(&passed));
        let failed = check_with_kernel(yaml, &policy(), &[], || Err("rejected".into()));
        assert_eq!(failed.kernel, KernelVerdict::Failed("rejected".into()));
        assert!(!usable(&failed));
        assert!(redacted_report(&failed).contains("kernel: failed rejected"));
        let mut runs = 0;
        check_with_kernel("proxies: [\n", &policy(), &[], || {
            runs += 1;
            Ok(())
        });
        assert_eq!(runs, 0);
    }

    #[test]
    fn private_acknowledgement_matches_exact_input_and_host_policy_only() {
        let payload = json!({
            "yaml":"mode: rule\nsecret: qa-one\nrules: ['MATCH,DIRECT']",
            "policy":{"ipv6":false}, "routes":{}, "exe":"", "dir":""
        });
        let send = |value: &Value, expected: Option<String>| {
            let (local, rx) = LocalRequest::prepare(7, None, &[], expected);
            let (_, reply) = local.split();
            reply.finish(value);
            rx.try_recv().ok()
        };
        let first = send(&payload, None).unwrap();
        let token = first.fingerprint;
        assert!(send(&payload, Some(token.clone())).is_some());
        let mut accepted = payload.clone();
        accepted["acknowledged"] = json!(["proxy-groups[1].interface-name"]);
        assert!(send(&accepted, Some(token.clone())).is_some());
        for (field, change) in [
            (
                "yaml",
                json!("mode: rule\nsecret: qa-two\nrules: ['MATCH,DIRECT']"),
            ),
            ("policy", json!({"ipv6":true})),
            ("routes", json!({"enabled":true})),
        ] {
            let mut replaced = payload.clone();
            replaced[field] = change;
            assert!(send(&replaced, Some(token.clone())).is_none());
        }
        assert!(take("local-check").is_none());
    }

    #[test]
    fn results_are_kept_per_request_and_bounded() {
        let yaml = "mode: rule\nrules: ['MATCH,DIRECT']\n";
        let command = |id: &str| {
            crate::features::common::FeatureCommand::new(
                "config_check",
                "run",
                crate::features::common::RequestEnvelope::new(id, None, 0),
                json!({ "yaml": yaml, "policy": policy() }),
            )
        };
        assert!(handle(command("card-b")).ok);
        assert!(handle(command("card-a")).ok);
        // A and B never read each other's answer, and each is delivered once.
        assert!(take("card-a").is_some());
        assert!(take("card-a").is_none());
        assert!(take("card-b").is_some());
        for n in 0..RESULTS_KEPT + 2 {
            handle(command(&format!("r{n}")));
        }
        assert!(take("r0").is_none(), "oldest results fall off");
        assert!(take(&format!("r{}", RESULTS_KEPT + 1)).is_some());
        let missing = crate::features::common::FeatureCommand::new(
            "config_check",
            "run",
            crate::features::common::RequestEnvelope::new("x", None, 0),
            json!({}),
        );
        assert!(!handle(missing).ok);
    }

    #[test]
    fn capabilities_count_fields_without_claiming_a_test() {
        let caps = capabilities();
        assert!(caps["fields"].as_u64().unwrap() > 0);
        assert!(caps.get("by_classification").is_some_and(Value::is_object));
        assert!(caps.get("kernel").is_some());
    }
}
