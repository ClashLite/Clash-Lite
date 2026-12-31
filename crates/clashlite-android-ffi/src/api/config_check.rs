//! Read-only configuration checks. Resolve the profile on the service thread,
//! run the desktop checker on its worker, and return only bounded, typed facts.
//! Raw configuration, tree values and kernel error text never cross Binder.
use super::{Message, Result, Status, card, document};
use clashlite::{
    features::{
        common::Severity,
        compat::check::{self, KernelVerdict, LocalReport, LocalRequest, Stage},
    },
    session,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    sync::{Mutex, atomic::Ordering},
    time::{Duration, Instant},
};

const PAGE: usize = 12;
const MAX_ROWS: usize = 1024;
const TTL: Duration = Duration::from_secs(5 * 60);

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Command {
    Start { draft: Option<u64> },
    Page { ticket: u64, offset: usize },
    Accept { ticket: u64, index: usize },
    Close { ticket: u64 },
}

struct View {
    header: Value,
    rows: Vec<Value>,
    pending: Vec<String>,
    fingerprint: String,
}

// Only schema keys and indices are suitable for a shared diagnostic. A map key
// can itself be a domain, a provider name or even a full subscription address.
pub(super) fn field(path: &str) -> String {
    if let Some(pos) = path.strip_prefix("yaml[").and_then(|s| s.strip_suffix(']'))
        && let Some((line, col)) = pos.split_once(':')
        && let (Ok(line), Ok(col)) = (line.parse::<u32>(), col.parse::<u32>())
    {
        return format!("yaml[{line}:{col}]");
    }
    let mut keys = Vec::new();
    for part in path.trim_start_matches("$.").split('.').take(5) {
        let (key, index) = part.split_once('[').unwrap_or((part, ""));
        if !matches!(
            key,
            "mode"
                | "port"
                | "mixed-port"
                | "socks-port"
                | "redir-port"
                | "tproxy-port"
                | "allow-lan"
                | "bind-address"
                | "interface-name"
                | "routing-mark"
                | "ipv6"
                | "proxies"
                | "proxy-groups"
                | "proxy-providers"
                | "rule-providers"
                | "rules"
                | "sub-rules"
                | "hosts"
                | "find-process-mode"
                | "unified-delay"
                | "tcp-concurrent"
                | "global-client-fingerprint"
                | "authentication"
                | "external-controller"
                | "external-ui"
                | "tun"
                | "dns"
                | "log-level"
                | "sniffer"
                | "secret"
                | "enable"
                | "nameserver"
                | "listen"
                | "type"
                | "name"
                | "url"
                | "path"
                | "server"
                | "use"
                | "filter"
                | "dialer-proxy"
                | "strategy"
                | "interval"
                | "udp"
                | "tls"
                | "skip-cert-verify"
                | "password"
                | "uuid"
                | "cipher"
                | "client-fingerprint"
                | "network"
        ) {
            break;
        }
        let safe = match index.strip_suffix(']').and_then(|n| n.parse::<u32>().ok()) {
            Some(i) => format!("{key}[{i}]"),
            None => key.to_owned(),
        };
        keys.push(safe);
    }
    if keys.is_empty() {
        "$".into()
    } else {
        keys.join(".")
    }
}

fn reason(code: &str) -> &'static str {
    match code {
        "yaml_duplicate_key" => "duplicate",
        "yaml_unknown_alias"
        | "yaml_alias_cycle"
        | "yaml_merge_conflict"
        | "yaml_merge_invalid"
        | "yaml_anchor_name" => "alias",
        "yaml_tab_indent" | "yaml_unexpected_indent" => "indent",
        "yaml_root_not_mapping" | "compat_not_mapping" | "compat_root_type" => "mapping",
        "yaml_multi_document" => "multiple",
        _ if code.starts_with("yaml_limit_") => "limit",
        _ if code.starts_with("yaml_") => "syntax",
        "compat_type" => "type",
        "compat_missing_required" => "required",
        "compat_port_range" | "compat_port_reserved" => "port",
        "compat_unknown_sensitive" | "compat_secret_required" => "sensitive",
        "compat_platform_unsupported" | "compat_unsupported_feature" => "unsupported",
        "compat_acknowledged" => "accepted",
        "compat_lan_not_permitted" => "lan",
        _ => "value",
    }
}
fn location(text: &str) -> Option<(u32, u32)> {
    let (pos, _) = text.strip_prefix("line ")?.split_once(':')?;
    let (line, col) = pos.split_once(", column ")?;
    Some((line.parse().ok()?, col.parse().ok()?))
}

impl View {
    fn new(result: LocalReport) -> Self {
        let LocalReport {
            outcome,
            fingerprint,
        } = result;
        let ok = check::usable(&outcome);
        let report = outcome.report;
        let blocked = report.blocked;
        let pending = report.needs_confirmation;
        let mut rows = Vec::new();
        let mut total = 0usize;
        let mut errors = 0usize;
        let mut warnings = 0usize;
        for (index, path) in pending.iter().enumerate() {
            total += 1;
            if rows.len() < MAX_ROWS {
                rows.push(json!({"kind":"confirm","index":index,"field":field(path)}));
            }
        }
        for d in &report.diagnostics {
            let kind = match d.severity {
                Severity::Blocking | Severity::Error => {
                    errors += 1;
                    "error"
                }
                Severity::Warning => {
                    warnings += 1;
                    "warning"
                }
                Severity::Info => "info",
            };
            if d.code == "compat_needs_confirmation" {
                continue;
            }
            total += 1;
            if rows.len() < MAX_ROWS {
                let pos = location(&d.message);
                rows.push(
                    json!({"kind":kind, "field":field(&d.path),"reason":reason(&d.code),
                    "line":pos.map(|p|p.0),"column":pos.map(|p|p.1)}),
                );
            }
        }
        for change in &outcome.changes {
            total += 1;
            if rows.len() < MAX_ROWS {
                let what = match change.kind.as_str() {
                    "add" | "added" => "added",
                    "remove" | "removed" => "removed",
                    _ => "modified",
                };
                rows.push(json!({"kind":"policy","field":field(&change.path), "reason":what}));
            }
        }
        let kernel = match outcome.kernel {
            KernelVerdict::Passed => "passed",
            KernelVerdict::NotRun => "skipped",
            KernelVerdict::Failed(ref msg) if msg == "kernel_unavailable" => "unavailable",
            KernelVerdict::Failed(_) => "failed",
        };
        let header = json!({
            "syntax":report.stage==Stage::Screen, "blocked":blocked, "kernel":kernel,
            "passed":ok && pending.is_empty(), "pending":pending.len(), "errors":errors,
            "warnings":warnings, "changes":outcome.changes.len(), "total":total, "count":rows.len()
        });
        Self {
            header,
            rows,
            pending,
            fingerprint,
        }
    }
    fn page(&self, offset: usize) -> Result<Value> {
        if offset > self.rows.len() || (offset > 0 && offset == self.rows.len()) {
            return Err("invalid");
        }
        let mut data = self.header.clone();
        data["offset"] = offset.into();
        data["previous"] = offset.saturating_sub(PAGE).into();
        data["rows"] = json!(&self.rows[offset..(offset + PAGE).min(self.rows.len())]);
        Ok(data)
    }
}

#[derive(Clone, Copy)]
struct Target {
    id: u64,
    library: u64,
    ipv6: bool,
    draft: Option<(u64, u64)>,
}
impl Target {
    fn current(&self, id: u64, revision: u64, s: &Status) -> bool {
        if id != self.id || revision != self.library || s.prefs.ipv6 != self.ipv6 {
            return false;
        }
        self.draft
            .is_none_or(|(token, edits)| document::check_edition(id, token) == Ok(edits))
    }
    fn text(&self) -> Result<Option<String>> {
        self.draft
            .map(|(token, edits)| document::check_body(self.id, token, edits))
            .transpose()
    }
}

enum Progress {
    Pending(async_channel::Receiver<LocalReport>),
    Finished(View),
}
struct Job {
    target: Target,
    started: Instant,
    progress: Progress,
    acknowledged: Vec<String>,
}
impl Job {
    fn start(target: Target, acknowledged: Vec<String>, expected: Option<String>) -> Result<Self> {
        let (request, rx) =
            LocalRequest::prepare(target.id, target.text()?, &acknowledged, expected);
        session::send(Message::CheckProfile(request));
        Ok(Self {
            target,
            progress: Progress::Pending(rx),
            started: Instant::now(),
            acknowledged,
        })
    }
    fn page(&mut self, offset: usize) -> Result<Value> {
        if let Progress::Pending(rx) = &self.progress {
            match rx.try_recv() {
                Ok(result) => self.progress = Progress::Finished(View::new(result)),
                Err(async_channel::TryRecvError::Empty)
                    if self.started.elapsed() < Duration::from_secs(50) =>
                {
                    return Ok(json!({"busy":true}));
                }
                Err(async_channel::TryRecvError::Empty) => return Err("check_timeout"),
                Err(async_channel::TryRecvError::Closed) => return Err("check_stale"),
            }
        }
        let Progress::Finished(view) = &self.progress else {
            return Err("check_stale");
        };
        view.page(offset)
    }
    fn accept(&self, index: usize) -> Result<Self> {
        let Progress::Finished(view) = &self.progress else {
            return Err("busy");
        };
        let path = view
            .pending
            .get(index)
            .filter(|_| index < MAX_ROWS)
            .ok_or("invalid")?;
        if view.header["blocked"] == true || self.acknowledged.contains(path) {
            return Err("invalid");
        }
        let mut acknowledged = self.acknowledged.clone();
        acknowledged.push(path.clone());
        Self::start(self.target, acknowledged, Some(view.fingerprint.clone()))
    }
}

struct Store {
    ticket: u64,
    job: Option<Job>,
}
static STORE: Mutex<Store> = Mutex::new(Store {
    ticket: 0,
    job: None,
});
impl Store {
    fn install(&mut self, job: Job) -> Value {
        self.ticket = self.ticket.wrapping_add(1).max(1);
        self.job = Some(job);
        json!({"ticket":self.ticket})
    }
    fn current(&mut self, ticket: u64, id: u64, revision: u64, s: &Status) -> Result<&mut Job> {
        if ticket != self.ticket {
            return Err("check_stale");
        }
        let job = self.job.as_mut().ok_or("check_stale")?;
        if job.started.elapsed() > TTL || !job.target.current(id, revision, s) {
            return Err("check_stale");
        }
        Ok(job)
    }
}

pub(crate) fn release() {
    STORE.lock().unwrap_or_else(|e| e.into_inner()).job = None;
}
pub(super) fn handle(status: &Status, revision: u64, key: &str, command: Command) -> Result<Value> {
    let mut store = STORE.lock().map_err(|_| "storage")?;
    if let Command::Close { ticket } = command {
        if store.ticket == ticket
            && store
                .job
                .as_ref()
                .is_some_and(|j| j.target.id.to_string() == key)
        {
            store.job = None;
        }
        return Ok(json!({}));
    }
    if !session::VISIBLE.load(Ordering::Acquire) {
        return Err("check_stale");
    }
    let id = card(status, key)?.id;
    if status.library.busy {
        return Err("busy");
    }
    match command {
        Command::Start { draft } => {
            let draft = draft
                .map(|t| document::check_edition(id, t).map(|v| (t, v)))
                .transpose()?;
            let target = Target {
                id,
                draft,
                library: revision,
                ipv6: status.prefs.ipv6,
            };
            let job = Job::start(target, Vec::new(), None)?;
            Ok(store.install(job))
        }
        Command::Page { ticket, offset } => {
            store.current(ticket, id, revision, status)?.page(offset)
        }
        Command::Accept { ticket, index } => {
            let job = store.current(ticket, id, revision, status)?.accept(index)?;
            Ok(store.install(job))
        }
        Command::Close { .. } => unreachable!(),
    }
}

#[cfg(test)]
mod tests;
