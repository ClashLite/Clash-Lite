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

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Command {
    Status {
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

pub(super) fn handle(
    status: &Status,
    profile: Option<&str>,
    revision: Option<u64>,
    command: Command,
) -> Result<Value> {
    let original = |c: &clashlite::subscriptions::Card| {
        !c.draft
            .as_ref()
            .is_some_and(|(key, _)| key.starts_with("enhanced:"))
    };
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
