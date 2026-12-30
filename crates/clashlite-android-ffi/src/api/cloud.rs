//! Explicit WebDAV controls for the secure settings sheet. Credentials are
//! write-only. File bodies and general feature dispatch stay in the service.
use super::{Message, Result, Status, page, send};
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
    Save {
        revision: u64,
        endpoint: String,
        username: String,
        password: Option<String>,
        remote: String,
        keep: u32,
    },
    Test {
        revision: u64,
    },
    List {
        revision: u64,
    },
    Forget {
        revision: u64,
        confirmed: bool,
    },
    Clear {
        revision: u64,
        confirmed: bool,
    },
    Upload {
        revision: u64,
        confirmed: bool,
        links: bool,
    },
}

fn view(s: &Value, offset: usize) -> Value {
    let cfg = &s["webdav"];
    let versions = s["webdav_versions"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let mut response = page(versions.iter(), offset);
    for key in ["revision", "busy", "error", "notice", "webdav_saved_rev"] {
        response[key] = s[key].clone();
    }
    if cfg.is_object() {
        response["config"] = json!({"endpoint":cfg["endpoint"],"username":cfg["username"],"remote":cfg["remote"],
            "keep":cfg["keep"],"has_password":cfg["has_password"]});
    }
    response
}

fn prepare(command: Command, s: &Value, updating: bool) -> Result<FeatureCommand> {
    if s["busy"] == true {
        return Err("busy");
    }
    let (action, revision, mut payload) = match command {
        Command::Save {
            revision,
            endpoint,
            username,
            password,
            remote,
            keep,
        } => {
            if !(1..=50).contains(&keep)
                || endpoint.len() > 2048
                || username.len() > 512
                || username.contains(':')
                || remote.len() > 1024
                || password.as_ref().is_some_and(|p| p.len() > 4096)
                || [endpoint.as_str(), username.as_str(), remote.as_str()]
                    .iter()
                    .any(|v| v.chars().any(char::is_control))
            {
                return Err("invalid");
            }
            (
                "webdav_save",
                revision,
                json!({"endpoint":endpoint,"username":username,"password":password,"remote":remote,"keep":keep}),
            )
        }
        Command::Test { revision } => ("webdav_test", revision, json!({})),
        Command::List { revision } => ("webdav_list", revision, json!({})),
        Command::Forget {
            revision,
            confirmed: true,
        } => ("webdav_forget_password", revision, json!({})),
        Command::Clear {
            revision,
            confirmed: true,
        } => ("webdav_clear", revision, json!({})),
        Command::Upload {
            revision,
            confirmed: true,
            links,
        } => {
            if updating {
                return Err("busy");
            }
            ("webdav_upload", revision, json!({"include_links":links}))
        }
        _ => return Err("invalid"),
    };
    if s["revision"].as_u64() != Some(revision) {
        return Err("archive_expired");
    }
    payload["mobile_revision"] = revision.into();
    Ok(FeatureCommand::new(
        "migration",
        action,
        RequestEnvelope::new(format!("android-cloud-{revision}"), None, revision),
        payload,
    ))
}

pub(super) fn execute(command: Command, status: &Status) -> Result<Value> {
    let snap = migration::snapshot();
    if snap["initialized"] != true {
        return Err("busy");
    }
    if let Command::Status { offset } = command {
        return Ok(view(&snap, offset));
    }
    Ok(send(Message::Feature(prepare(
        command,
        &snap,
        status.library.busy,
    )?)))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cloud_view_is_paged_and_excludes_credentials_and_desktop_state() {
        let versions: Vec<_> = (0..120)
            .map(|i| json!({"name":format!("version{i}")}))
            .collect();
        let snap = json!({"initialized":true,"webdav":{"has_password":true,"endpoint":"https://example.invalid",
            "password":"fixture-sensitive"},"profiles":[{"config":"fixture-sensitive"}],"source_path":"fixture-sensitive","webdav_versions":versions});
        let result = view(&snap, 48);
        assert_eq!(result["count"], 120);
        assert_eq!(result["rows"][0]["name"], "version48");
        assert_eq!(result["config"]["has_password"], true);
        assert!(!result.to_string().contains("fixture-sensitive"));
        let _ = execute(Command::Status { offset: 0 }, &Status::default());
    }
    #[test]
    fn webdav_api_has_no_arbitrary_command_or_unconfirmed_upload() {
        let s = json!({"revision":7});
        let parse = |a: &str| serde_json::from_str::<Command>(a);
        assert!(parse(r#"{"action":"webdav_restore","name":"other"}"#).is_err());
        assert!(parse(r#"{"action":"list","revision":7,"password":"private"}"#).is_err());
        for a in ["forget", "clear", "upload"] {
            let mut cmd = json!({"action":a,"revision":7,"confirmed":false});
            if a == "upload" {
                cmd["links"] = true.into();
            }
            assert_eq!(
                prepare(serde_json::from_value(cmd.clone()).unwrap(), &s, false).unwrap_err(),
                "invalid"
            );
            cmd["confirmed"] = true.into();
            let ok = prepare(serde_json::from_value(cmd).unwrap(), &s, false).unwrap();
            assert_eq!(ok.module, "migration");
            assert_eq!(ok.payload["mobile_revision"], 7);
        }
        assert_eq!(
            prepare(Command::Test { revision: 6 }, &s, false).unwrap_err(),
            "archive_expired"
        );
        assert_eq!(
            prepare(
                Command::Upload {
                    revision: 7,
                    confirmed: true,
                    links: false
                },
                &s,
                true
            )
            .unwrap_err(),
            "busy"
        );
    }
}
