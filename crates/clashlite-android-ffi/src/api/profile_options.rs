//! Android editor adapter. All writes become the same catalog operations as the
//! desktop editor. No link, patch or request header is added to the list page.
use super::{Message, Operation, Result, Status, card, send};
use crate::profiles;
use clashlite::{
    routing::{NodeTransform, validate_patch},
    subscriptions::{Card, FetchVia, Source, sanitize_timeout, sanitize_user_agent},
};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Direction {
    Top,
    Up,
    Down,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Options {
    name: String,
    via: Option<FetchVia>,
    link: Option<String>,
    agent: Option<String>,
    timeout: Option<u32>,
    include: String,
    exclude: String,
    rename: String,
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Command {
    Read {},
    ReadPatch {},
    Qr {},
    Missing {
        offset: usize,
    },
    Save {
        revision: u64,
        options: Options,
    },
    Patch {
        revision: u64,
        value: String,
        confirmed: bool,
    },
    Move {
        revision: u64,
        direction: Direction,
    },
}

fn details(c: &Card, revision: u64, position: usize, count: usize) -> Value {
    let t = &c.routes.transform;
    let mut out = json!({
        "revision":revision, "index":position,"count":count,"name":c.name,"remote":c.remote,
        "include":NodeTransform::format_keywords(&t.include), "exclude":NodeTransform::format_keywords(&t.exclude),
        "rename":NodeTransform::format_renames(&t.rename), "patched":c.routes.patch.is_some(),
    });
    if c.remote {
        out["via"] = json!(c.via);
        out["agent"] = json!(c.user_agent);
        out["timeout"] = json!(c.timeout_secs);
    }
    out
}

fn edit(c: &Card, values: Options) -> Result<Operation> {
    if c.remote != values.via.is_some()
        || (!c.remote
            && (values.link.is_some() || values.agent.is_some() || values.timeout.is_some()))
    {
        return Err("profile");
    }
    let link = values.link.unwrap_or_default();
    let source = if link.trim().is_empty() {
        None
    } else {
        Some(
            Source::Remote(link.trim().into())
                .validate()
                .map_err(|_| "profile_link")?,
        )
    };
    let rename = NodeTransform::parse_renames(&values.rename);
    let parts = values
        .rename
        .split([',', '，', '\n'])
        .filter(|p| !p.trim().is_empty())
        .count();
    if parts != rename.len() {
        return Err("profile_transform");
    }
    let transform = NodeTransform {
        include: NodeTransform::parse_keywords(&values.include),
        exclude: NodeTransform::parse_keywords(&values.exclude),
        rename,
    };
    Ok(Operation::Edit {
        id: c.id,
        name: profiles::copy_name(&values.name)?,
        interval: c.interval,
        source,
        via: values.via.unwrap_or_default(),
        user_agent: sanitize_user_agent(values.agent).map_err(|_| "profile_agent")?,
        timeout_secs: sanitize_timeout(values.timeout).map_err(|_| "profile_timeout")?,
        transform: Some(transform),
    })
}

fn operation(
    c: &Card,
    pos: usize,
    count: usize,
    version: u64,
    command: Command,
) -> Result<Operation> {
    match command {
        Command::Save { revision, options } if revision == version => edit(c, options),
        Command::Move {
            revision,
            direction,
        } if revision == version => {
            let to = match direction {
                Direction::Top if pos > 0 => 0,
                Direction::Up if pos > 0 => pos - 1,
                Direction::Down if pos + 1 < count => pos + 1,
                _ => return Err("invalid"),
            };
            Ok(Operation::Reorder { id: c.id, to })
        }
        Command::Patch {
            revision,
            value,
            confirmed: true,
        } if revision == version => {
            validate_patch(&value).map_err(|_| "profile_patch")?;
            Ok(Operation::Patch {
                id: c.id,
                patch: (!value.trim().is_empty()).then_some(value),
            })
        }
        _ => Err("profile"),
    }
}

pub(super) fn handle(s: &Status, version: u64, id: &str, command: Command) -> Result<Value> {
    let c = card(s, id)?;
    let pos = s
        .library
        .cards
        .iter()
        .position(|row| row.id == c.id)
        .ok_or("profile")?;
    let count = s.library.cards.len();
    match command {
        Command::Read {} => Ok(details(c, version, pos, count)),
        Command::ReadPatch {} => Ok(json!({"revision":version,"value":c.routes.patch})),
        Command::Missing { offset } => Ok(super::page(c.missing_targets.iter(), offset)),
        Command::Qr {} if c.remote => {
            let link = profiles::query(|tx| Message::ReadLink(c.id, tx))?.ok_or("profile")?;
            let rows = clashlite::qr::encode_grid(&link).map_err(|_| "profile_qr")?;
            Ok(json!({"rows":rows}))
        }
        _ if s.library.busy => Err("busy"),
        write => Ok(send(Message::MobileCatalog(
            version,
            operation(c, pos, count, version, write)?,
        ))),
    }
}

#[cfg(test)]
mod tests;
