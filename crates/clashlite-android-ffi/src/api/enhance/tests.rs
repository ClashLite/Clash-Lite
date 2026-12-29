use super::*;

fn fixture() -> Value {
    json!({
        "items":[{"id":"a","scope":"global","name":"A","trusted":false},
            {"id":"b","scope":"profile","profile_id":"native-1","name":"B","trusted":true,"history_count":1},
            {"id":"c","scope":"profile","profile_id":"native-2","name":"C"}],
        "revision":3,"storage":true,"worker":true,"undo":true,
        "preview":{"job_id":5,"profile_id":"native-1","status":"ready","tree_digest":"first"},
        "applied":{"profile_id":"native-2","tree_digest":"second"}
    })
}

#[test]
fn status_separates_global_and_individual_scopes_and_never_shows_other_results() {
    let data = fixture();
    let g = summary(&data, None, Some("native-1"), 0);
    assert_eq!(g["count"], 1);
    assert_eq!(g["rows"][0]["id"], "a");
    assert_eq!(g["preview"]["job_id"], 5);
    assert!(g["approved"].is_null());
    let local = summary(&data, Some("native-2"), Some("native-2"), 0);
    assert_eq!(local["rows"][0]["id"], "c");
    assert_eq!(local["approved"], "second");
    assert!(local["preview"].is_null());
}

#[test]
fn edits_cannot_cross_scope_or_reuse_a_different_preview() {
    let data = fixture();
    let scope = Some("native-1");
    let call = |cmd| prepare(&data, scope, scope, cmd);
    for id in ["a", "c", "missing"] {
        assert!(
            call(Command::Delete {
                id: id.into(),
                confirmed: true
            })
            .is_err()
        );
    }
    assert!(
        call(Command::Delete {
            id: "b".into(),
            confirmed: false
        })
        .is_err()
    );
    assert!(
        call(Command::Restore {
            id: "b".into(),
            index: 1,
            confirmed: true
        })
        .is_err()
    );
    assert!(
        call(Command::Trust {
            id: "b".into(),
            trusted: true,
            confirmed: false
        })
        .is_err()
    );
    assert!(
        prepare(
            &data,
            None,
            scope,
            Command::Enable {
                id: "a".into(),
                enabled: true
            }
        )
        .is_err()
    );
    assert!(
        call(Command::Enable {
            id: "b".into(),
            enabled: true
        })
        .is_ok()
    );
    assert!(
        call(Command::Confirm {
            job: 4,
            digest: "first".into(),
            confirmed: true
        })
        .is_err()
    );
    assert!(
        call(Command::Confirm {
            job: 5,
            digest: "first".into(),
            confirmed: true
        })
        .is_ok()
    );
    assert!(
        call(Command::Activate {
            digest: "second".into(),
            confirmed: true
        })
        .is_err()
    );
    assert_eq!(call(Command::Preview {}).unwrap().1["id"], 1);
}

#[test]
fn impact_pagination_and_diff_fields_are_bounded() {
    let data: Vec<_> = (0..25).map(Value::from).collect();
    let middle = report_page(&data, 12, Value::clone);
    assert_eq!(middle["rows"].as_array().unwrap(), &data[12..24]);
    assert_eq!(middle["count"], 25);
    assert_eq!(report_page(&data, 24, Value::clone)["rows"], json!([24]));
    assert_eq!(safe_pointer("/proxies/8/name"), "proxies[8].name");
    assert_eq!(safe_pointer("/hosts/personal.example"), "hosts");
    assert_eq!(
        safe_pointer("/proxy-providers/Private~1id/url"),
        "proxy-providers"
    );
    assert_eq!(safe_pointer("/userToken"), "$");
}

#[test]
fn drafts_use_host_yaml_parser_and_never_take_trust_from_client() {
    let data = fixture();
    let scope = Some("native-1");
    let save = |kind: &str, body: &str| {
        prepare(
            &data,
            scope,
            scope,
            Command::Save {
                id: None,
                name: "test".into(),
                kind: kind.into(),
                body: body.into(),
            },
        )
    };
    let (_, p) = save(
        "merge",
        "format: 1\nops: [{op: merge, path: [], value: {ipv6: true}}]",
    )
    .unwrap();
    assert_eq!(p["item"]["scope"], "profile");
    assert_eq!(p["item"]["profile_id"], "native-1");
    assert_eq!(p["item"]["definition"]["ops"][0]["value"]["ipv6"], true);
    assert!(p["item"]["trusted"].is_null());
    assert!(save("merge", "[bad").is_err());
    assert_eq!(
        save("script", "function main(config) { return config; }")
            .unwrap()
            .1["item"]["definition"]["format"],
        1
    );
    assert!(
        serde_json::from_str::<Command>(
            r#"{"action":"save","kind":"script","name":"x","body":"ok","enabled":true}"#
        )
        .is_err()
    );
}
