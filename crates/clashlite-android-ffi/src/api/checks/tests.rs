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
    let key = selection_key(&s, &snap.groups[0]);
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
    let next = selection_key(&s, &snap.groups[0]);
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
