use super::*;

fn snapshot() -> Value {
    json!({"revision":7,"source_path":"hidden","source":{"label":"hidden","paths":["hidden"]},
        "has_prefs":true,"has_dns":false,"webdav":{"password":"hidden"},
        "profiles":[{"name":"first","stable":"hidden-1","origin":"hidden","config":"hidden","valid":true,"has_link":true},
            {"name":"second","stable":"hidden-2","valid":true,"has_link":true},{"name":"skip","stable":"hidden-3","valid":false}],
        "plan":{"token":18,"selected_candidates":["hidden-2"],"active_candidate":"hidden-2","include_dns":false,
            "include_prefs":true,"summary":{"profiles":1,"duplicate_names":0,"same_name":1,"names":["hidden"],"prefs_changed_keys":["key"]}},
        "undo":{"id":11,"created":1,"summary":{"hidden":"hidden"}}})
}

#[test]
fn mobile_projection_excludes_paths_stable_keys_credentials_and_raw_source() {
    let mut snap = snapshot();
    let panel = view(&snap, 0);
    assert!(!panel.to_string().contains("hidden"));
    assert_eq!(panel["plan"]["links"], 1);
    assert_eq!(panel["plan"]["preferences"], 1);
    assert_eq!(panel["undo"]["id"], 11);
    snap["profiles"] = json!(
        (0..200)
            .map(|_| json!({"name":"a".repeat(4000),"valid":true}))
            .collect::<Vec<_>>()
    );
    let result = view(&snap, 48);
    assert_eq!(result["count"], 200);
    assert_eq!(result["rows"][0]["index"], 48);
    assert!(result.to_string().len() < super::super::LIMIT);
    let _ = execute(Command::Status { offset: 0 }, &Status::default());
}
#[test]
fn selected_values_and_undo_are_checked_against_exact_preview() {
    let s = snapshot();
    let status = Status {
        phase: super::super::Phase::Idle,
        ..Default::default()
    };
    let select = |selected, active| Command::Preview {
        revision: 7,
        selected,
        active,
        prefs: true,
        dns: false,
    };
    for cmd in [
        select(vec![], None),
        select(vec![0, 0], None),
        select(vec![2], None),
        select(vec![0], Some(1)),
        select(vec![7], None),
    ] {
        assert!(prepare(cmd, &s, &status).is_err());
    }
    let preview = prepare(select(vec![1], Some(1)), &s, &status).unwrap();
    let apply = |revision, token, confirmed| Command::Apply {
        revision,
        token,
        confirmed,
    };
    let accepted = prepare(apply(7, 18, true), &s, &status).unwrap();
    for field in [
        "include_prefs",
        "include_dns",
        "active_candidate",
        "selected_candidates",
    ] {
        assert_eq!(preview.payload[field], accepted.payload[field]);
    }
    assert_eq!(accepted.payload["active_candidate"], "hidden-2");
    assert_eq!(accepted.payload["selected_candidates"], json!(["hidden-2"]));
    for cmd in [
        apply(7, 18, false),
        apply(7, 19, true),
        apply(8, 18, true),
        Command::Undo {
            revision: 7,
            id: 12,
            confirmed: true,
        },
        Command::Discard {
            revision: 7,
            id: 11,
            confirmed: false,
        },
    ] {
        assert!(prepare(cmd, &s, &status).is_err());
    }
    assert!(
        prepare(
            Command::Undo {
                revision: 7,
                id: 11,
                confirmed: true
            },
            &s,
            &status
        )
        .is_ok()
    );
    assert!(serde_json::from_value::<Command>(json!({"action":"scan","path":"/private"})).is_err());
    assert!(
        serde_json::from_value::<Command>(
            json!({"action":"apply","revision":7,"token":18,"confirmed":true,"selected":[0]})
        )
        .is_err()
    );
    let running = Status {
        phase: super::super::Phase::Running,
        ..Default::default()
    };
    assert_eq!(
        prepare(apply(7, 18, true), &s, &running).unwrap_err(),
        "archive_running"
    );
    let mut duplicate = s.clone();
    duplicate["plan"]["summary"]["duplicate_names"] = 1.into();
    assert_eq!(
        prepare(apply(7, 18, true), &duplicate, &status).unwrap_err(),
        "migration_duplicate"
    );
}
