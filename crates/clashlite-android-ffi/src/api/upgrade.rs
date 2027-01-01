//! Release-only actions. The UI never provides file paths, hashes or download
//! URLs. The same update manager owns the channel, resume data and verification.
use super::{Message, Result, Status, send};
use clashlite::{
    preferences::{Change, UpdateChannel, UpdateMirror},
    updater::{Action, State},
};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Command {
    Foreground {},
    Check {},
    Dismiss {},
    Details {},
    Notes { version: String },
    Download { version: String },
    Cancel {},
    Install { version: String, confirmed: bool },
    Auto { enabled: bool },
    Channel { preview: bool },
    Mirror { id: String },
    Mirrors {},
}

pub(super) fn state(s: &Status) -> Value {
    let preview = s.prefs.update_channel == UpdateChannel::Beta;
    let mut view = json!({
        "auto":s.prefs.auto_update_check,
        "preview":preview,
        "toStable":!preview && clashlite::updater::is_preview_build(),
        "mirror":s.prefs.update_mirror.id(),
        "prompt":s.update_prompt||s.update_confirm
    });
    let status = match s.update.as_ref() {
        State::Idle => "idle",
        State::Checking => "checking",
        State::Current => "current",
        State::Empty => "empty",
        State::Missing(version) => {
            view["version"] = version.clone().into();
            "missing"
        }
        State::Failed(reason) => {
            view["message"] = reason.chars().take(512).collect::<String>().into();
            "failed"
        }
        State::Verifying(version) => {
            view["version"] = version.clone().into();
            "verifying"
        }
        State::Available(pkg) | State::Ready(pkg) | State::Downloading { package: pkg, .. } => {
            view["version"] = pkg.version.clone().into();
            view["size"] = pkg.size.into();
            match s.update.as_ref() {
                State::Downloading {
                    received,
                    speed,
                    retries,
                    ..
                } => {
                    view["received"] = (*received).into();
                    view["speed"] = (*speed).into();
                    view["retries"] = (*retries).into();
                    "downloading"
                }
                State::Ready(_) => "ready",
                _ => "available",
            }
        }
    };
    view["status"] = status.into();
    view
}

fn request(s: &Status, command: Command) -> Result<Message> {
    let curr = s.update.as_ref();
    let working = matches!(
        curr,
        State::Checking | State::Downloading { .. } | State::Verifying(_)
    );
    Ok(match command {
        Command::Check {} if !working => Message::Update(Action::Check),
        Command::Foreground {} if s.prefs.auto_update_check => Message::Update(Action::Foreground),
        Command::Details {} => Message::Update(Action::Details),
        Command::Dismiss {} => Message::Update(Action::Dismiss),
        Command::Cancel {} if working => Message::Update(Action::Cancel),
        Command::Download { version } if matches!(curr,State::Available(pkg) if pkg.version==version && pkg.installer) => {
            Message::Update(Action::Download)
        }
        Command::Auto { enabled } => Message::Set(Change::AutoUpdateCheck(enabled)),
        Command::Channel { preview } => Message::Set(Change::UpdateChannel(if preview {
            UpdateChannel::Beta
        } else {
            UpdateChannel::Stable
        })),
        Command::Mirror { id } if !working => {
            let selected = UpdateMirror::ALL
                .into_iter()
                .find(|m| m.id() == id)
                .ok_or("invalid")?;
            Message::Set(Change::UpdateMirror(selected))
        }
        _ => return Err(if working { "busy" } else { "invalid" }),
    })
}

pub(super) fn handle(s: &Status, cmd: Command) -> Result<Value> {
    if !clashlite::IS_RELEASE {
        return Err("invalid");
    }
    match cmd {
        Command::Mirrors {} => {
            Ok(json!({"rows":UpdateMirror::ALL.map(|m|json!({"id":m.id(),"host":m.host()}))}))
        }
        Command::Notes { version } => match s.update.as_ref() {
            State::Available(pkg) | State::Downloading { package: pkg, .. } | State::Ready(pkg)
                if pkg.version == version =>
            {
                // Never allow long release notes to overflow a Binder response.
                let text: String = pkg.notes.chars().take(8000).collect();
                Ok(json!({"truncated":text.len()!=pkg.notes.len(),"notes":text}))
            }
            _ => Err("invalid"),
        },
        Command::Install { version, confirmed } => {
            if !confirmed
                || !matches!(s.update.as_ref(),State::Ready(pkg) if pkg.version==version && pkg.installer)
            {
                return Err("invalid");
            }
            #[cfg(target_os = "android")]
            if let State::Ready(pkg) = s.update.as_ref() {
                let dir = clashlite::platform::android::data_dir().ok_or("storage")?;
                let file = pkg
                    .verified_android_file(dir)
                    .map_err(|_| "update_invalid")?;
                return Ok(json!({"file":file,"version":pkg.version}));
            }
            Err("invalid")
        }
        Command::Foreground {} if !s.prefs.auto_update_check => Ok(json!({})),
        action => Ok(send(request(s, action)?)),
    }
}
#[cfg(test)]
mod tests;
