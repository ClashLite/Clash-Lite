use super::*;

fn fixture(remote: bool) -> Card {
    let mut c: Card = serde_json::from_value(json!({
        "id":77,"name":"select","active":true,"remote":remote,"origin":"hidden-url",
        "user_agent":"hidden-agent","timeout_secs":20,"updated":1,"interval":120
    }))
    .unwrap();
    c.routes.patch = Some("rules: [hidden-patch]".into());
    c
}
fn example() -> Options {
    Options {
        name: "  重命名 ".into(),
        via: Some(FetchVia::Proxy),
        link: None,
        agent: Some(" ClashLite/QA ".into()),
        timeout: Some(90),
        include: "香港，USA".into(),
        exclude: "备用\n到期".into(),
        rename: "香港=>HK, USA=>US".into(),
    }
}

#[test]
fn editor_keeps_source_and_schedule_until_explicitly_changed() {
    let c = fixture(true);
    let data = details(&c, 25, 0, 2);
    assert!(!data.to_string().contains("hidden-url"));
    assert!(!data.to_string().contains("hidden-patch"));
    assert_eq!(data["agent"], "hidden-agent");
    let Operation::Edit {
        id,
        source,
        name,
        interval,
        via,
        user_agent,
        timeout_secs,
        transform,
        ..
    } = edit(&c, example()).unwrap()
    else {
        panic!()
    };
    assert_eq!(id, 77);
    assert_eq!(name, "重命名");
    assert!(source.is_none());
    assert_eq!(interval, c.interval);
    assert_eq!(via, FetchVia::Proxy);
    assert_eq!(user_agent.as_deref(), Some("ClashLite/QA"));
    assert_eq!(timeout_secs, Some(90));
    let t = transform.unwrap();
    assert_eq!(t.include, ["香港", "USA"]);
    assert_eq!(t.exclude, ["备用", "到期"]);
    assert_eq!(
        NodeTransform::format_renames(&t.rename),
        "香港=>HK, USA=>US"
    );
    for link in [
        "https://qa.invalid/data#local",
        "https://qa.invalid/data?q=1#Lab Network",
    ] {
        let mut values = example();
        values.link = Some(link.into());
        let Ok(Operation::Edit {
            source: Some(Source::Remote(saved)),
            ..
        }) = edit(&c, values)
        else {
            panic!("expected a valid remote source");
        };
        assert_eq!(saved, link);
    }
}

#[test]
fn rejects_invalid_link_headers_timeout_unknown_transforms_and_stale_edits() {
    let c = fixture(true);
    for link in [
        "file:///private",
        "https://a:b@qa.invalid",
        "https://bad path/",
    ] {
        let mut v = example();
        v.link = Some(link.into());
        assert!(matches!(edit(&c, v), Err("profile_link")));
    }
    let mut v = example();
    v.agent = Some("x\r\ninvalid".into());
    assert!(matches!(edit(&c, v), Err("profile_agent")));
    let mut v = example();
    v.timeout = Some(121);
    assert!(matches!(edit(&c, v), Err("profile_timeout")));
    let mut v = example();
    v.rename = "Japan=>JP,wrong".into();
    assert!(matches!(edit(&c, v), Err("profile_transform")));
    assert!(edit(&fixture(false), example()).is_err());
    assert!(
        operation(
            &c,
            0,
            1,
            2,
            Command::Save {
                revision: 1,
                options: example()
            }
        )
        .is_err()
    );
}

#[test]
fn reorder_boundaries_patch_clear_and_rollback_guards() {
    let c = fixture(false);
    let shift = |index, direction| {
        operation(
            &c,
            index,
            4,
            7,
            Command::Move {
                revision: 7,
                direction,
            },
        )
    };
    assert!(matches!(
        shift(3, Direction::Top),
        Ok(Operation::Reorder { id: 77, to: 0 })
    ));
    assert!(matches!(
        shift(3, Direction::Up),
        Ok(Operation::Reorder { id: 77, to: 2 })
    ));
    assert!(matches!(
        shift(2, Direction::Down),
        Ok(Operation::Reorder { id: 77, to: 3 })
    ));
    assert!(shift(3, Direction::Down).is_err());
    assert!(shift(0, Direction::Top).is_err());
    assert!(shift(0, Direction::Up).is_err());
    let patch = |value: &str, confirmed, revision| {
        operation(
            &c,
            1,
            2,
            7,
            Command::Patch {
                value: value.into(),
                revision,
                confirmed,
            },
        )
    };
    assert!(matches!(
        patch("dns: {enable: true}", true, 7),
        Ok(Operation::Patch { patch: Some(_), .. })
    ));
    assert!(matches!(
        patch("   ", true, 7),
        Ok(Operation::Patch { patch: None, .. })
    ));
    assert!(patch("[]", true, 7).is_err());
    assert!(patch("rules: [", true, 7).is_err());
    assert!(patch("", false, 7).is_err());
    assert!(patch("", true, 8).is_err());
}

#[test]
fn missing_targets_are_paged_and_configuration_is_not_part_of_regular_rows() {
    let mut c = fixture(true);
    c.missing_targets = (0..1200).map(|i| format!("example {i}")).collect();
    let list = profiles::row(&c, None);
    assert_eq!(list["missing"], 1200);
    assert!(!list.to_string().contains("hidden"));
    let mut s = Status::default();
    s.library.cards = vec![c];
    let batch = handle(&s, 1, "77", Command::Missing { offset: 48 }).unwrap();
    assert_eq!(batch["rows"][0], "example 48");
    assert_eq!(
        batch["rows"].as_array().unwrap().len(),
        super::super::PAGE_SIZE
    );
    assert!(handle(&s, 1, "78", Command::Read {}).is_err());
    assert!(serde_json::from_value::<Command>(json!({"action":"qr","link":"custom"})).is_err());
}
