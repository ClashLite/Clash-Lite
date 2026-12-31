//! Narrow projection of the desktop migration workflow. The UI selects indices
//! in one revision. It cannot send profile contents, arbitrary paths, or raw
//! feature messages. Restore always uses the selection from the confirmed plan.
use super::{Message, Result, Status, archives, projected_page, send};
use clashlite::features::{
    common::{FeatureCommand, RequestEnvelope},
    migration,
};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Command {
    Status {
        offset: usize,
    },
    Preview {
        revision: u64,
        selected: Vec<usize>,
        active: Option<usize>,
        prefs: bool,
        dns: bool,
    },
    Apply {
        revision: u64,
        token: u64,
        confirmed: bool,
    },
    Undo {
        revision: u64,
        id: u64,
        confirmed: bool,
    },
    Discard {
        revision: u64,
        id: u64,
        confirmed: bool,
    },
    Clear {
        revision: u64,
    },
}

fn candidates(s: &Value) -> &[Value] {
    s["profiles"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
}

fn view(s: &Value, offset: usize) -> Value {
    let mut out = projected_page(candidates(s).iter().enumerate(), offset, |(index, p)| {
        let name: String = p["name"].as_str().unwrap_or("").chars().take(96).collect();
        json!({"index":index,"name":name,"valid":p["valid"],"link":p["has_link"],"active":p["active"]})
    });
    for field in [
        "revision",
        "valid_count",
        "invalid_count",
        "has_prefs",
        "has_dns",
        "notice",
        "error",
    ] {
        out[field] = s[field].clone();
    }
    out["busy"] = json!(s["busy"] == true || s["applying"] == true);
    out["loaded"] = s["source"].is_object().into();
    if s["plan"].is_object() {
        let plan = &s["plan"];
        let summary = &plan["summary"];
        let mut detail =
            json!({"token":plan["token"],"prefs":plan["include_prefs"],"dns":plan["include_dns"]});
        for field in [
            "profiles",
            "active_conflict",
            "duplicate_names",
            "same_name",
            "skipped_invalid",
            "dns_changed",
        ] {
            detail[field] = summary[field].clone();
        }
        detail["preferences"] = summary["prefs_changed_keys"]
            .as_array()
            .map_or(0, Vec::len)
            .into();
        let selection = plan["selected_candidates"].as_array();
        detail["links"] = candidates(s)
            .iter()
            .filter(|c| {
                c["valid"] == true
                    && c["has_link"] == true
                    && selection.is_none_or(|list| list.contains(&c["stable"]))
            })
            .count()
            .into();
        out["plan"] = detail;
    }
    if s["undo"].is_object() {
        let undo = &s["undo"];
        out["undo"] =
            json!({"id":undo["id"],"created":undo["created"],"interrupted":undo["interrupted"]});
    }
    out
}

fn prepare(cmd: Command, s: &Value, status: &Status) -> Result<FeatureCommand> {
    if s["busy"] == true || s["applying"] == true {
        return Err("busy");
    }
    if !matches!(cmd, Command::Clear { .. }) {
        archives::idle(status)?
    }
    let (action, revision, mut args) = match cmd {
        Command::Preview {
            revision,
            selected,
            active,
            prefs,
            dns,
        } => {
            if selected.is_empty()
                || active.is_some_and(|i| !selected.contains(&i))
                || (prefs && s["has_prefs"] != true)
                || (dns && s["has_dns"] != true)
            {
                return Err("invalid");
            }
            let mut ids = std::collections::BTreeSet::new();
            let mut chosen = "";
            for index in selected {
                let row = candidates(s)
                    .get(index)
                    .filter(|p| p["valid"] == true)
                    .ok_or("invalid")?;
                let id = row["stable"]
                    .as_str()
                    .filter(|id| !id.is_empty())
                    .ok_or("invalid")?;
                if !ids.insert(id) {
                    return Err("invalid");
                }
                if Some(index) == active {
                    chosen = id;
                }
            }
            (
                "preview_native",
                revision,
                json!({"selected_candidates":ids,"active_candidate":chosen,
                "include_prefs":prefs,"include_dns":dns}),
            )
        }
        Command::Apply {
            revision,
            token,
            confirmed: true,
        } if token > 0 && s["plan"]["token"] == token => {
            let plan = &s["plan"];
            if plan["summary"]["duplicate_names"].as_u64() != Some(0) {
                return Err("migration_duplicate");
            }
            (
                "apply_native",
                revision,
                json!({"token":token,"selected_candidates":plan["selected_candidates"],
                "active_candidate":plan["active_candidate"],"include_prefs":plan["include_prefs"],"include_dns":plan["include_dns"]}),
            )
        }
        Command::Undo {
            revision,
            id,
            confirmed: true,
        } if id > 0 && s["undo"]["id"] == id => ("undo_native", revision, json!({"id":id})),
        Command::Discard {
            revision,
            id,
            confirmed: true,
        } if id > 0 && s["undo"]["id"] == id => ("discard_undo", revision, json!({"id":id})),
        Command::Clear { revision } => ("clear", revision, json!({})),
        _ => return Err("archive_expired"),
    };
    if s["revision"].as_u64() != Some(revision) {
        return Err("archive_expired");
    }
    args["mobile_revision"] = revision.into();
    Ok(FeatureCommand::new(
        "migration",
        action,
        RequestEnvelope::new(format!("android-transfer-{revision}"), None, revision),
        args,
    ))
}

#[cfg(target_os = "android")]
pub(super) fn scan(s: &Status, path: &std::path::Path) -> Result<Value> {
    archives::idle(s)?;
    let snap = migration::snapshot();
    if snap["busy"] == true || snap["applying"] == true {
        return Err("busy");
    }
    let revision = snap["revision"].as_u64().ok_or("busy")?;
    let loaded = migration::native::scan_picked(path, revision)?;
    Ok(view(&loaded, 0))
}

pub(super) fn execute(command: Command, status: &Status) -> Result<Value> {
    let snap = migration::snapshot();
    if snap["initialized"] != true {
        return Err("busy");
    }
    if let Command::Status { offset } = command {
        return Ok(view(&snap, offset));
    }
    Ok(send(Message::Feature(prepare(command, &snap, status)?)))
}

#[cfg(test)]
mod tests;
