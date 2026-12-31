//! Small, foreground-scoped façade over the desktop nodes service. Keep
//! previews, digests, raw diagnostics and all stored passwords in :vpn.
use super::{Message, Result, Status, card, session};
use clashlite::features::{
    common::{FeatureCommand, FeatureReply, RequestEnvelope},
    nodes::{self, Pane, localnode},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    sync::{Mutex, atomic::Ordering},
    time::{Duration, Instant},
};

mod change;
use change::Change;

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Command {
    Open,
    Close,
    Poll {
        ticket: u64,
    },
    Panel {
        view: String,
        key: Option<String>,
        #[serde(default)]
        offset: usize,
        #[serde(default)]
        query: String,
    },
    Fields {
        protocol: String,
    },
    Import {
        source: Option<String>,
        name: String,
    },
    Select {
        target: String,
    },
    Preview {
        change: Box<Change>,
    },
    Confirm {
        ticket: u64,
        confirmed: bool,
    },
    Cancel {
        ticket: u64,
    },
    Undo,
    Choose {
        group: String,
        member: Option<String>,
    },
    Probe {
        ids: Option<Vec<String>>,
        group: Option<String>,
        timeout: Option<u64>,
    },
    StopProbe {
        batch: String,
    },
    Activate {
        confirmed: bool,
    },
}

struct Pending {
    ticket: u64,
    start: Instant,
    replies: async_channel::Receiver<FeatureReply>,
}

struct Preview {
    ticket: u64,
    id: String,
    digest: String,
    revision: u64,
    profile: Option<String>,
}

struct Editor {
    sequence: u64,
    lease: Option<u64>,
    pending: Option<Pending>,
    preview: Option<Preview>,
}

static EDITOR: Mutex<Editor> = Mutex::new(Editor {
    sequence: 0,
    lease: None,
    pending: None,
    preview: None,
});

pub(crate) fn release() {
    if let Ok(mut store) = EDITOR.lock() {
        store.close();
    }
}

fn command(
    ticket: u64,
    profile: Option<&str>,
    version: u64,
    action: &str,
    payload: Value,
) -> FeatureCommand {
    FeatureCommand::new(
        "nodes",
        action,
        RequestEnvelope::new(
            format!("mobile-nodes-{ticket}"),
            profile.map(str::to_owned),
            version,
        ),
        payload,
    )
}

fn error(reply: &FeatureReply) -> &'static str {
    let Some(diag) = reply.diagnostics.first() else {
        return "invalid";
    };
    match diag.code.as_str() {
        "store_io" | "store_corrupt" | "storage_error" => "storage",
        "profile_not_found"
        | "profile_changed"
        | "profile_id_mismatch"
        | "preview_stale"
        | "preview_not_found"
        | "revision_conflict"
        | "digest_mismatch"
        | "node_not_found" => "stale",
        "node_reference_exists" | "group_reference_exists" | "group_referenced" => {
            "editor_reference"
        }
        "group_name_duplicate" | "node_name_duplicate" | "node_name_conflict" => "editor_name",
        "bulk_unchanged" | "bulk_no_match" => "editor_empty",
        code if code.starts_with("rule") || code.starts_with("local_rule") => "editor_rule",
        code if code.starts_with("group")
            || code.starts_with("selection")
            || code.starts_with("member") =>
        {
            "editor_group"
        }
        _ => "editor_invalid",
    }
}

impl Editor {
    fn next(&mut self) -> u64 {
        self.sequence = self.sequence.wrapping_add(1).max(1);
        self.sequence
    }
    fn close(&mut self) {
        self.pending = None;
        self.preview = None;
        if self.lease.take().is_some() {
            let (tx, _) = async_channel::bounded(1);
            session::send(Message::NodeEditor(
                command(self.next(), None, 0, "close_editor", json!({})),
                tx,
            ));
        }
    }

    fn poll(&mut self, ticket: u64) -> Result<Value> {
        let pending = self
            .pending
            .as_ref()
            .filter(|job| job.ticket == ticket)
            .ok_or("stale")?;
        let result = pending.replies.try_recv();
        if matches!(result, Err(async_channel::TryRecvError::Empty))
            && pending.start.elapsed() < Duration::from_secs(60)
        {
            return Ok(json!({"busy":true}));
        }
        self.pending = None;
        let reply = result.map_err(|_| "runtime")?;
        if !reply.ok {
            return Err(error(&reply));
        }
        let data = &reply.data;
        let mut result = json!({"done":true});
        if data["preview"] == true {
            let preview = Preview {
                ticket,
                id: data["preview_id"].as_str().ok_or("invalid")?.to_owned(),
                digest: data["digest"].as_str().ok_or("invalid")?.to_owned(),
                revision: reply.envelope.base_revision,
                profile: reply.envelope.profile_id,
            };
            let summary = &data["summary"];
            result["preview"] = ticket.into();
            // The intent is a closed enum at the mobile boundary, never raw input.
            result["intent"] = data["intent"].clone();
            result["warnings"] = data["diagnostics"].as_array().map_or(0, Vec::len).into();
            for field in [
                "matched",
                "changed",
                "affected_groups",
                "affected_rules",
                "references_rewritten",
                "matched_total",
                "rule_count",
            ] {
                let value = &summary[field];
                if let Some(n) = value
                    .as_u64()
                    .or_else(|| value.as_array().map(|a| a.len() as u64))
                {
                    result[field] = n.into();
                }
            }
            self.preview = Some(preview);
        }
        Ok(result)
    }

    fn run(
        &mut self,
        status: &Status,
        profile: Option<&str>,
        version: u64,
        cmd: Command,
    ) -> Result<Value> {
        if self.pending.is_some() {
            return Err("busy");
        }
        if self.preview.is_some()
            && !matches!(cmd, Command::Confirm { .. } | Command::Cancel { .. })
        {
            return Err("busy");
        }
        if nodes::identity()? != (version, profile.map(str::to_owned)) {
            self.preview = None;
            return Err("stale");
        }
        if status.library.busy && matches!(cmd, Command::Import { .. } | Command::Activate { .. }) {
            return Err("busy");
        }
        let ticket = self.next();
        let id = || profile.ok_or("profile");
        let (action, payload) = match cmd {
            Command::Select { target } => ("profile_select", json!({"profile_id":target})),
            Command::Import { source, name } => {
                let source = source
                    .map(|key| card(status, &key).map(|c| c.id))
                    .transpose()?;
                ("load_native", json!({"id":source,"name":name}))
            }
            Command::Preview { change } => ("preview", change.plan(id()?, version)?),
            Command::Confirm { ticket, .. } | Command::Cancel { ticket } => {
                let preview = self
                    .preview
                    .as_ref()
                    .filter(|p| {
                        p.ticket == ticket
                            && p.revision == version
                            && p.profile.as_deref() == profile
                    })
                    .ok_or("stale")?;
                let pair = if matches!(cmd, Command::Confirm { .. }) {
                    if !matches!(
                        cmd,
                        Command::Confirm {
                            confirmed: true,
                            ..
                        }
                    ) {
                        return Err("invalid");
                    }
                    (
                        "confirm",
                        json!({"preview_id":preview.id,"digest":preview.digest,"profile_id":id()?}),
                    )
                } else {
                    ("cancel_preview", json!({"preview_id":preview.id}))
                };
                self.preview = None;
                pair
            }
            Command::Undo => ("undo_delete", json!({"profile_id":id()?})),
            Command::Choose { group, member } => (
                "selection_save",
                json!({"profile_id":id()?,"group":group,"member_id":member,"clear":member.is_none()}),
            ),
            Command::Probe {
                ids,
                group,
                timeout,
            } => {
                if ids
                    .as_ref()
                    .is_some_and(|v| v.is_empty() || group.is_some())
                    || group.as_ref().is_some_and(|s| s.trim().is_empty())
                {
                    return Err("invalid");
                }
                let mut payload = json!({"profile_id":id()?});
                if let Some(ids) = ids {
                    payload["node_ids"] = json!(ids);
                }
                if let Some(group) = group {
                    payload["group"] = group.into();
                }
                if let Some(timeout) = timeout {
                    payload["timeout_ms"] = timeout.into();
                }
                ("delay_start", payload)
            }
            Command::StopProbe { batch } => {
                if nodes::panel(Pane::Profiles, usize::MAX, "")?["batch"]["id"] != batch {
                    return Err("stale");
                }
                ("delay_cancel", json!({"profile_id":id()?,"batch_id":batch}))
            }
            Command::Activate { confirmed: true } => {
                let id = id()?;
                if nodes::panel(Pane::Profiles, usize::MAX, "")?["publishable"] != true {
                    return Err("editor_empty");
                }
                session::send(Message::Feature(command(
                    ticket,
                    Some(id),
                    version,
                    "activate",
                    json!({}),
                )));
                return Ok(json!({"publishing":true}));
            }
            _ => return Err("invalid"),
        };
        let (tx, replies) = async_channel::bounded(1);
        let request = command(ticket, profile, version, action, payload);
        session::send(Message::NodeEditor(request, tx));
        self.pending = Some(Pending {
            ticket,
            start: Instant::now(),
            replies,
        });
        Ok(json!({"ticket":ticket}))
    }
}

fn fields(protocol: &str) -> Result<Value> {
    let specs = localnode::fields_for(protocol).ok_or("invalid")?;
    let fields: Vec<_> = specs
        .iter()
        .map(|s| {
            json!({
                "key":s.key,"label":nodes::i18n::text(s.label_key),"input":s.input,
                "secret":s.secret||s.input=="password"||s.key=="username",
                "required":s.required,"options":s.options,"min":s.min,"max":s.max
            })
        })
        .collect();
    Ok(json!({"fields":fields}))
}

pub(super) fn handle(
    status: &Status,
    lease: Option<u64>,
    profile: Option<&str>,
    revision: Option<u64>,
    cmd: Command,
) -> Result<Value> {
    let mut store = EDITOR.try_lock().map_err(|_| "busy")?;
    // A navigation or ON_STOP can release an editor before Compose disposes
    // its sheet. A late close must never dismiss the next foreground lease.
    if matches!(cmd, Command::Close) {
        if lease.is_some() && store.lease == lease {
            store.close();
        }
        return Ok(json!({}));
    }
    if !session::VISIBLE.load(Ordering::Acquire) {
        return Err("stale");
    }
    if matches!(cmd, Command::Open) {
        store.close();
        let ticket = store.next();
        store.lease = Some(ticket);
        return Ok(json!({"editor":ticket}));
    }
    if lease.is_none() || store.lease != lease {
        return Err("stale");
    }
    match cmd {
        Command::Poll { ticket } => store.poll(ticket),
        Command::Fields { protocol } => fields(&protocol),
        Command::Panel {
            view,
            key,
            offset,
            query,
        } => {
            let key = || key.as_deref().ok_or("invalid");
            let pane = match view.as_str() {
                "profiles" => Pane::Profiles,
                "nodes" => Pane::Nodes,
                "groups" => Pane::Groups,
                "rules" => Pane::Rules,
                "node" => Pane::Node(key()?),
                "members" => Pane::Members(key()?),
                "group" => Pane::Group(key()?),
                _ => return Err("invalid"),
            };
            let data = match nodes::panel(pane, offset, &query) {
                Err("busy") => return Ok(json!({"retry":true})),
                result => result?,
            };
            if view != "profiles"
                && (data["profile"].as_str() != profile || data["revision"].as_u64() != revision)
            {
                return Err("stale");
            }
            Ok(data)
        }
        other => store.run(status, profile, revision.ok_or("stale")?, other),
    }
}
