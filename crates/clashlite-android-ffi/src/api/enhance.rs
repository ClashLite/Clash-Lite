//! The two scopes use the desktop engine. Only a single explicitly opened
//! definition crosses Binder. No generic feature payloads or candidate trees.
use super::{Message, Result, Status, card, send};
use clashlite::features::{
    common::{FeatureCommand, RequestEnvelope},
    enhance,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::atomic::{AtomicU64, Ordering};

mod precheck;
pub(crate) use precheck::release;

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Command {
    Status {
        offset: usize,
    },
    DryRun {
        source: String,
        reviewed: bool,
    },
    Recover {
        confirmed: bool,
    },
    Precheck {
        confirmed: bool,
    },
    PrecheckPage {
        ticket: u64,
        offset: usize,
    },
    ClosePrecheck {
        ticket: u64,
    },
    History {
        id: String,
        index: usize,
    },
    Changes {
        job: u64,
        offset: usize,
    },
    Read {
        id: String,
    },
    Save {
        id: Option<String>,
        name: String,
        kind: String,
        body: String,
    },
    Trust {
        id: String,
        trusted: bool,
        confirmed: bool,
    },
    Enable {
        id: String,
        enabled: bool,
    },
    Move {
        id: String,
        up: bool,
    },
    Duplicate {
        id: String,
    },
    Delete {
        id: String,
        confirmed: bool,
    },
    Restore {
        id: String,
        index: usize,
        confirmed: bool,
    },
    Undo {
        confirmed: bool,
    },
    Preview {},
    Cancel {
        job: u64,
    },
    Confirm {
        job: u64,
        digest: String,
        confirmed: bool,
    },
    Activate {
        digest: String,
        confirmed: bool,
    },
}

fn allowed(item: &Value, scope: Option<&str>) -> bool {
    match scope {
        None => item["scope"] == "global",
        Some(pid) => item["scope"] == "profile" && item["profile_id"] == pid,
    }
}

fn detail(code: &Value) -> &'static str {
    code.as_str().map(enhance::i18n::tr).unwrap_or_default()
}

fn summary(snapshot: &Value, scope: Option<&str>, target: Option<&str>, offset: usize) -> Value {
    let mut answer = super::projected_page(
        snapshot["items"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|i| allowed(i, scope)),
        offset,
        |item| item.clone(),
    );
    for k in ["revision", "storage", "worker", "undo", "event"] {
        answer[k] = snapshot[k].clone();
    }
    if answer["event"].is_object() {
        answer["event"]["message"] = detail(&snapshot["event"]["error"]).into();
    }
    if let Some(target) = target {
        answer["target"] = target.into();
        if snapshot["preview"]["profile_id"] == target {
            answer["preview"] = snapshot["preview"].clone();
            answer["preview"]["message"] = detail(&snapshot["preview"]["error"]).into();
        }
        if snapshot["applied"]["profile_id"] == target {
            answer["approved"] = snapshot["applied"]["tree_digest"].clone();
        }
    }
    answer
}

// Impact rows and change rows have a bounded schema (IDs and counts or
// redacted field names). Keep both secure dialogs to 12 rows per page.
fn report_page(items: &[Value], offset: usize, project: impl Fn(&Value) -> Value) -> Value {
    let rows: Vec<_> = items.iter().skip(offset).take(12).map(project).collect();
    json!({"rows":rows,"count":items.len()})
}

fn changes(
    data: &Value,
    target: Option<&str>,
    version: u64,
    job: u64,
    offset: usize,
) -> Result<Value> {
    let pid = target.ok_or("profile")?;
    if data["preview"]["profile_id"] != pid || data["preview"]["job_id"] != job {
        return Err("stale");
    }
    let diff = enhance::panel_changes(version, pid, job).ok_or("stale")?;
    let entries = diff["entries"].as_array().ok_or("stale")?;
    if offset > 0 && offset >= entries.len() {
        return Err("invalid");
    }
    let mut page = report_page(entries, offset, |e| {
        let path = e["path"].as_str().unwrap_or_default();
        json!({"field":safe_pointer(path),"change":e["change"],"category":e["category"]})
    });
    page["truncated"] = diff["truncated"].clone();
    Ok(page)
}

fn safe_pointer(pointer: &str) -> String {
    let mut path = String::new();
    for segment in pointer.split('/').skip(1).take(7) {
        if let Ok(index) = segment.parse::<u32>() {
            path.push_str(&format!("[{index}]"));
        } else if segment
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        {
            if !path.is_empty() {
                path.push('.');
            }
            path.push_str(segment);
        } else {
            break;
        }
    }
    safe_field(&path)
}

fn safe_field(path: &str) -> String {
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

fn original(c: &clashlite::subscriptions::Card) -> bool {
    !c.draft
        .as_ref()
        .is_some_and(|(key, _)| key.starts_with("enhanced:"))
}

pub(super) fn handle(
    status: &Status,
    library: u64,
    profile: Option<&str>,
    revision: Option<u64>,
    command: Command,
) -> Result<Value> {
    if let Command::ClosePrecheck { ticket } = command {
        precheck::close(ticket);
        return Ok(json!({}));
    }
    let scope = profile.map(|id| card(status, id)).transpose()?;
    if scope.is_some_and(|c| !original(c)) {
        return Err("profile");
    }
    let target = scope.or_else(|| {
        status
            .library
            .cards
            .iter()
            .find(|c| c.active && original(c))
    });
    let pid = target.map(|c| format!("native-{}", c.id));
    let scope = scope.and(pid.as_deref());
    let snapshot = enhance::panel_summary();
    if snapshot["initialized"] != true {
        return Err("busy");
    }
    if let Command::Status { offset } = command {
        let mut data = summary(&snapshot, scope, pid.as_deref(), offset);
        if let Some(c) = target {
            data["target_name"] = c.name.clone().into();
        }
        return Ok(data);
    }
    let version = revision.ok_or("stale")?;
    if snapshot["revision"].as_u64() != Some(version) {
        return Err("stale");
    }
    if status.library.busy && !matches!(command, Command::Cancel { .. }) {
        return Err("busy");
    }
    let action = match command {
        Command::Precheck { confirmed: true } if scope.is_none() && snapshot["storage"] == true => {
            return precheck::start(status, library, version);
        }
        Command::PrecheckPage { ticket, offset } if scope.is_none() => {
            return precheck::page(status, library, version, ticket, offset);
        }
        Command::History { id, index } => {
            entry(&snapshot, scope, &id)?;
            return enhance::history(version, &id, index).ok_or("stale");
        }
        Command::Changes { job, offset } => {
            return changes(&snapshot, pid.as_deref(), version, job, offset);
        }
        Command::Read { id } => {
            let item = entry(&snapshot, scope, &id)?;
            let kind = item["kind"].as_str().ok_or("invalid")?;
            let body = enhance::edit_definition(version, &id, kind).ok_or("stale")?;
            return Ok(json!({"body":body}));
        }
        change => prepare(&snapshot, scope, pid.as_deref(), change)?,
    };
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let request = format!("mobile-{}", NEXT.fetch_add(1, Ordering::Relaxed));
    let env = RequestEnvelope::new(request.clone(), pid, version);
    let activate = action.0 == "activate";
    let _ = send(Message::Feature(FeatureCommand::new(
        "enhance", action.0, env, action.1,
    )));
    Ok(json!({"accepted":true,"request":request,"publishing":activate}))
}

fn entry<'a>(data: &'a Value, scope: Option<&str>, id: &str) -> Result<&'a Value> {
    data["items"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|i| i["id"] == id && allowed(i, scope))
        .ok_or("stale")
}

fn prepare(
    data: &Value,
    scope: Option<&str>,
    target: Option<&str>,
    cmd: Command,
) -> Result<(&'static str, Value)> {
    let get = |id: &str| entry(data, scope, id);
    let preview = &data["preview"];
    let ready =
        |job: u64| target.is_some_and(|v| preview["profile_id"] == v) && preview["job_id"] == job;
    let msg = match cmd {
        Command::DryRun {
            source,
            reviewed: true,
        } if !source.trim().is_empty() && data["storage"] == true => {
            if data["worker"] != true {
                return Err("enhance_worker");
            }
            ("dry_run_script", json!({"reviewed":true,"source":source}))
        }
        Command::Recover { confirmed: true } if scope.is_none() && data["storage"] == false => {
            ("recover", json!({"confirm":true}))
        }
        Command::Save {
            id,
            name,
            kind,
            body,
        } => {
            if let Some(key) = &id {
                get(key)?;
            }
            if name.trim().is_empty() || body.trim().is_empty() {
                return Err("invalid");
            }
            let definition = enhance::parse_definition(&kind, &body).ok_or("enhance_invalid")?;
            (
                "save",
                json!({"item":{"id":id.unwrap_or_default(),"name":name.trim(),"scope":if scope.is_some(){"profile"}else{"global"},
                "profile_id":scope,"kind":kind,"definition":definition,"format_version":1,"source":"manual"}}),
            )
        }
        Command::Trust {
            id,
            trusted,
            confirmed: true,
        } => {
            get(&id)?;
            ("trust", json!({"id":id,"trusted":trusted}))
        }
        Command::Enable { id, enabled } => {
            let item = get(&id)?;
            if enabled && item["trusted"] != true {
                return Err("enhance_trust");
            }
            if enabled && item["kind"] == "script" && data["worker"] != true {
                return Err("enhance_worker");
            }
            ("set_enabled", json!({"id":id,"enabled":enabled}))
        }
        Command::Move { id, up } => {
            get(&id)?;
            ("move", json!({"id":id,"direction":if up{"up"}else{"down"}}))
        }
        Command::Duplicate { id } => {
            get(&id)?;
            ("duplicate", json!({"id":id}))
        }
        Command::Delete {
            id,
            confirmed: true,
        } => {
            get(&id)?;
            ("delete", json!({"id":id}))
        }
        Command::Restore {
            id,
            index,
            confirmed: true,
        } => {
            if index as u64 >= get(&id)?["history_count"].as_u64().unwrap_or(0) {
                return Err("stale");
            }
            ("restore_version", json!({"id":id,"history_index":index}))
        }
        Command::Undo { confirmed: true } if data["undo"] == true => ("undo", json!({})),
        Command::Preview {} => {
            let id = target
                .and_then(|t| t.strip_prefix("native-"))
                .and_then(|s| s.parse::<u64>().ok())
                .ok_or("profile")?;
            ("preview_native", json!({"id":id,"checked_revision":true}))
        }
        Command::Cancel { job } if ready(job) => ("cancel", json!({"job_id":job})),
        Command::Confirm {
            job,
            digest,
            confirmed: true,
        } if ready(job) && preview["status"] == "ready" && preview["tree_digest"] == digest => {
            ("confirm", json!({"job_id":job,"digest":digest}))
        }
        Command::Activate {
            digest,
            confirmed: true,
        } if target.is_some_and(|v| data["applied"]["profile_id"] == v)
            && data["applied"]["tree_digest"] == digest =>
        {
            ("activate", json!({"digest":digest,"profile_id":target}))
        }
        _ => return Err("invalid"),
    };
    Ok(msg)
}

#[cfg(test)]
mod tests;
