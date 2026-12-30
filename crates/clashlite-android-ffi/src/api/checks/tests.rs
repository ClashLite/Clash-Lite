use super::*;

#[test]
fn fixed_targets_only_and_repeated_cancel_cannot_revive_results() {
    let mut run = Run::default();
    assert!(run.begin(&[0]).is_err());
    run.sync(Some("local".into()));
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
    run.sync(Some("proxy".into()));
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
