use super::*;

#[test]
fn fixed_targets_only_and_repeated_cancel_cannot_revive_results() {
    let mut run = Run::default();
    assert!(run.begin(&[0]).is_err());
    run.sync(Some("local".into()), SiteRoute::Auto);
    for ids in [&[][..], &[1, 1], &[COUNT], &[usize::MAX]] {
        assert!(run.begin(ids).is_err());
    }
    let tok = run.begin(&[1, 2]).unwrap();
    run.complete(&tok, 1, json!({"ms":123}));
    run.stop();
    assert!(tok.load(Ordering::Relaxed));
    run.complete(&tok, 2, json!({"ms":321}));
    assert!(run.rows[2].is_null());
    assert_eq!(run.rows[1]["ms"], 123);
    assert!(run.begin(&[1]).is_err());
    run.workers = 0;
    let next = run.begin(&[2]).unwrap();
    run.sync(Some("proxy".into()), SiteRoute::Auto);
    assert!(next.load(Ordering::Relaxed));
    run.complete(&next, 2, json!({"ms":1}));
    assert!(run.rows.iter().all(Value::is_null));
    assert_eq!(
        run.view(Some(Route::Local), false)["rows"]
            .as_array()
            .unwrap()
            .len(),
        10
    );
    release();
}

#[test]
fn site_rows_expose_only_their_fixed_host_for_offline_marks() {
    let view = Run::default().view(Some(Route::Local), false);
    for (row, (name, host)) in view["rows"].as_array().unwrap().iter().zip(SITES) {
        assert_eq!(row["name"], name);
        assert_eq!(row["host"], host);
        assert!(row["result"].is_null());
    }
}

#[test]
fn checks_accept_only_built_in_routes_and_no_user_supplied_port() {
    use crate::api::Call;
    let accepts = |value| serde_json::from_value::<Call>(value).is_ok();
    assert!(accepts(json!({"op":"checks","network":1})));
    for mode in ["auto", "direct", "proxy"] {
        assert!(accepts(json!({"op":"checks","network":1,"route":mode})));
        assert!(accepts(json!({"op":"run_checks","network":1,"route":mode,
            "expect_proxy":true,"indices":[1]})));
    }
    for invalid in ["", "DIRECT", "127.0.0.1", "other"] {
        assert!(!accepts(
            json!({"op":"run_checks","network":1,"route":invalid,"indices":[0]})
        ));
    }
    assert!(!accepts(
        json!({"op":"run_checks","network":1,"route":"proxy","port":3333,"indices":[0]})
    ));
}

#[test]
fn site_path_is_explicit_and_does_not_change_the_media_proxy() {
    use SiteRoute::*;
    let mut s = Status {
        phase: Phase::Running,
        http_port: Some(7890),
        ..Default::default()
    };
    let local = Route::Local;
    let core = Route::Proxy(7890);
    let pick = |s: &Status, choice, expected| {
        checked_route(s, 1, choice, &[1], expected).map(|(_, r, m)| (r, m))
    };
    assert_eq!(pick(&s, Auto, Some(false)), Ok((local, Some(core))));
    assert_eq!(pick(&s, Proxy, Some(true)), Ok((core, Some(core))));
    assert_eq!(pick(&s, Auto, Some(true)), Err("stale"));
    s.network = clashlite::network::Mode::Tun;
    assert_eq!(pick(&s, Auto, Some(true)), Ok((core, Some(core))));
    assert_eq!(pick(&s, Auto, Some(false)), Err("stale"));
    assert_eq!(pick(&s, Direct, Some(false)), Ok((local, Some(core))));
    let (_, _, media) = checked_route(&s, 1, Direct, &[SITES.len()], Some(false)).unwrap();
    assert_eq!(media, Some(core));
    s.http_port = Some(0);
    for choice in [Auto, Direct, Proxy] {
        assert_eq!(pick(&s, choice, None), Err("offline"));
    }
}

#[test]
fn no_route_when_offline_or_recovering_and_no_implicit_direct_on_proxy_loss() {
    let mut s = Status {
        phase: Phase::Running,
        http_port: Some(7890),
        ..Default::default()
    };
    for choice in [SiteRoute::Auto, SiteRoute::Direct, SiteRoute::Proxy] {
        assert_eq!(checked_route(&s, 0, choice, &[1], None), Err("offline"));
        for blocked in [
            Status {
                recovery: true,
                ..s.clone()
            },
            Status {
                proxy_authorizing: true,
                ..s.clone()
            },
            Status {
                tun_authorizing: true,
                ..s.clone()
            },
        ] {
            assert_eq!(
                checked_route(&blocked, 1, choice, &[1], None),
                Err("offline")
            );
        }
    }
    for (phase, port) in [
        (Phase::Idle, Some(7890)),
        (Phase::Running, None),
        (Phase::Running, Some(0)),
    ] {
        s.phase = phase;
        s.http_port = port;
        assert_eq!(
            checked_route(&s, 1, SiteRoute::Proxy, &[0], None),
            Err("offline")
        );
        assert_eq!(
            checked_route(&s, 1, SiteRoute::Auto, &[SITES.len()], None),
            Err("offline")
        );
        assert_eq!(
            checked_route(&s, 1, SiteRoute::Direct, &[1], None)
                .unwrap()
                .1,
            Route::Local
        );
    }
}

#[test]
fn swapping_site_routes_discards_late_site_results_but_preserves_media() {
    let mut run = Run::default();
    let key = Some("same".to_owned());
    let media = SITES.len();
    run.sync(key.clone(), SiteRoute::Auto);
    let token = run.begin(&[0, 1]).unwrap();
    run.complete(&token, 0, json!({"ms":11}));
    run.rows[media] = json!({"ms":22});
    run.sync(key.clone(), SiteRoute::Auto);
    assert_eq!(run.rows[0]["ms"], 11);
    run.sync(key.clone(), SiteRoute::Proxy);
    assert!(token.load(Ordering::Acquire));
    run.complete(&token, 1, json!({"ms":33}));
    assert!(run.rows[..media].iter().all(Value::is_null));
    assert_eq!(run.rows[media]["ms"], 22);
    assert_eq!(run.view(Some(Route::Proxy(7890)), true)["route"], "proxy");
    run.workers = 0;
    let token = run.begin(&[media]).unwrap();
    run.sync(key, SiteRoute::Direct);
    assert!(run.pending[media]);
    run.complete(&token, media, json!({"ms":44}));
    assert_eq!(run.rows[media]["ms"], 44);
    assert_eq!(run.view(Some(Route::Local), true)["route"], "direct");
}

#[test]
fn changing_route_never_falls_back_to_direct_while_taking_over() {
    let mut s = Status {
        phase: Phase::Idle,
        ..Default::default()
    };
    assert_eq!(current(&s, 0).1, None);
    assert_eq!(current(&s, 1).1, Some(Route::Local));
    s.tun_authorizing = true;
    assert_eq!(current(&s, 1).1, None);
    s.tun_authorizing = false;
    s.network = clashlite::network::Mode::Tun;
    assert_eq!(current(&s, 1).1, None);
    s.phase = Phase::Running;
    s.http_port = Some(9876);
    assert_eq!(current(&s, 1).1, Some(Route::Proxy(9876)));
    assert_ne!(current(&s, 1).0, current(&s, 2).0);
    s.recovery = true;
    assert_eq!(current(&s, 1).1, None);
}

#[test]
fn bandwidth_requires_a_reviewed_current_group_and_a_selectable_target_for_auto() {
    let mut s = Status {
        phase: Phase::Running,
        ..Default::default()
    };
    let mut snap = Snapshot::default();
    snap.groups.push(Group {
        name: "A".into(),
        kind: "LoadBalance".into(),
        members: vec!["one".into(), "two".into()],
        ..Default::default()
    });
    let key = Review::new(&s, &snap.groups[0], &snap).key();
    assert!(valid(&s, Some(&snap), "A", false, true, &key).is_ok());
    assert_eq!(
        valid(&s, Some(&snap), "A", false, false, &key),
        Err("invalid")
    );
    assert_eq!(
        valid(&s, Some(&snap), "A", true, true, &key),
        Err("invalid")
    );
    snap.groups[0].members[0] = "replacement".into();
    assert_eq!(valid(&s, Some(&snap), "A", false, true, &key), Err("stale"));
    snap.groups[0].kind = "Selector".into();
    let next = Review::new(&s, &snap.groups[0], &snap).key();
    assert!(valid(&s, Some(&snap), "A", true, true, &next).is_ok());
    s.delay_node = Some("two".into());
    assert_eq!(valid(&s, Some(&snap), "A", false, true, &next), Err("busy"));
    s.delay_node = None;
    s.phase = Phase::Idle;
    assert_eq!(
        valid(&s, Some(&snap), "A", false, true, &next),
        Err("offline")
    );
}
#[test]
fn bandwidth_confirmation_cannot_follow_a_different_same_label_profile() {
    let mut status = Status {
        phase: Phase::Running,
        yaml: "same".into(),
        started_at: 10,
        ..Default::default()
    };
    status.library.cards = serde_json::from_value(json!([
        {"id":8,"name":"same","origin":"first","active":true,"remote":true,"updated":77},
        {"id":9,"name":"same","origin":"second","active":false,"remote":true,"updated":77}
    ]))
    .unwrap();
    let mut snap = Snapshot::default();
    snap.groups.push(Group {
        name: "Proxy".into(),
        kind: "Fallback".into(),
        members: vec!["a".into(), "b".into()],
        now: "b".into(),
        fixed: true,
    });
    snap.fixed_targets.insert("Proxy".into(), "a".into());
    let key = Review::new(&status, &snap.groups[0], &snap).key();
    let validate = |s: &Status, snapshot: &Snapshot| {
        valid(s, Some(snapshot), "Proxy", true, true, &key).map(|_| ())
    };
    assert_eq!(validate(&status, &snap), Ok(()));
    status.library.cards[1].updated += 1;
    assert_eq!(validate(&status, &snap), Ok(()));
    status.library.cards[1].updated -= 1;
    status.library.cards[0].active = false;
    status.library.cards[1].active = true;
    assert_eq!(validate(&status, &snap), Err("stale"));
    status.library.cards[0].active = true;
    status.library.cards[1].active = false;
    status.library.cards[0].updated += 1;
    assert_eq!(validate(&status, &snap), Err("stale"));
    status.library.cards[0].updated -= 1;
    status.mode = clashlite::proxy::ProxyMode::Global;
    assert_eq!(validate(&status, &snap), Err("stale"));
    status.mode = clashlite::proxy::ProxyMode::Rule;
    assert_eq!(validate(&status, &snap), Ok(()));
    status.core_generation += 1;
    assert_eq!(validate(&status, &snap), Err("stale"));
    status.core_generation -= 1;
    status.recovery = true;
    assert_eq!(validate(&status, &snap), Err("offline"));
    status.recovery = false;
    snap.fixed_targets.insert("Proxy".into(), "b".into());
    assert_eq!(validate(&status, &snap), Err("stale"));
}
