use super::*;

// Windows unit tests use the same app-private file adapter as Android. Each
// child starts with empty platform and key caches, as a real cold start would.
#[cfg(windows)]
#[test]
fn android_vault_cold_start_and_storage_failure() {
    use crate::{preferences::Change, subscriptions::vault};
    const STAGE: &str = "CLASHLITE_VAULT_FIXTURE_STAGE";
    const RULE: &str = "https://example.invalid/synthetic-rule";
    const URL: &str = "https://example.invalid/synthetic-profile";
    let Ok(stage) = std::env::var(STAGE) else {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("files.json");
        let run = |stage: &str| {
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "service::tests::android_vault_cold_start_and_storage_failure",
                    "--nocapture",
                ])
                .env(STAGE, stage)
                .current_dir(root.path())
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{stage}: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"));
        };
        run("enable");
        let protected = std::fs::read_to_string(&path).unwrap();
        assert!(protected.contains("vault:v1:") && !protected.contains(RULE));
        let folder = root.path().join("vault");
        let aside = root.path().join("offline");
        std::fs::rename(&folder, &aside).unwrap();
        run("missing");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), protected);
        std::fs::rename(&aside, &folder).unwrap();
        run("disable");
        let plain = std::fs::read_to_string(&path).unwrap();
        assert!(!plain.contains("vault:v1:") && plain.contains(RULE));
        run("reenable");
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1);
        run("reopen");
        return;
    };
    let root = std::env::current_dir().unwrap();
    assert!(root.starts_with(std::env::temp_dir()));
    let path = root.join("files.json");
    vault::set_android_dir(&root);
    let (mut files, error) = load_files(&path);
    assert!(error.is_none());
    if stage == "missing" {
        assert_eq!(
            vault::unlock(&mut files),
            Err(t().subscription.unlock_failed_android)
        );
        assert_eq!(
            vault::unlock_on_startup(&mut files),
            Err(t().service.links_locked_android)
        );
        assert!(vault::is_locked(&files));
        assert!(files.profiles.link(1).is_none());
        return;
    }
    vault::unlock_on_startup(&mut files).unwrap();
    if stage == "enable" {
        let yaml = root.join("fixture.yaml");
        std::fs::write(&yaml, "proxies: []").unwrap();
        files.profiles.migrate(&yaml);
        let mut data = serde_json::to_value(&files.profiles).unwrap();
        data["items"][0]["source"] = serde_json::json!({"Remote": URL});
        data["items"][0]["routes"][":rule-sets"] = serde_json::json!([
            {"name":"synthetic","url": RULE, "behavior":"domain","format":"text"}
        ]);
        files.profiles = serde_json::from_value(data).unwrap();
    }
    assert_eq!(files.profiles.link(1).as_deref(), Some(URL));
    assert!(
        serde_json::to_string(&files.profiles)
            .unwrap()
            .contains(RULE)
    );
    match stage.as_str() {
        "enable" | "reenable" => {
            let id = vault::create(files.prefs.previous_vault).unwrap();
            files.prefs.apply(Change::Vault(Some(id)));
        }
        "disable" => files.prefs.apply(Change::Vault(None)),
        "reopen" => {
            assert!(files.prefs.vault.is_some());
            return;
        }
        _ => panic!("invalid fixture stage"),
    }
    persist(&path, &files).unwrap();
}

#[test]
fn dashboard_edits_and_reset_survive_reopen_without_changing_minimal_home() {
    use crate::preferences::{Change, Dashboard};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("files.json");
    use crate::platform::android::{minimal_home, set_minimal_home};
    assert!(!minimal_home(dir.path()));
    set_minimal_home(dir.path(), true).unwrap();
    let mut files = Files::default();
    files.prefs.apply(Change::Accent(Some(0xff69b4)));
    let mut edited = Dashboard::default();
    edited.sites = !edited.sites;
    edited.traffic = !edited.traffic;
    for layout in [edited, Dashboard::default()] {
        files.prefs.apply(Change::Dashboard(layout));
        persist(&path, &files).unwrap();
        assert_eq!(saved_prefs(dir.path()).unwrap().dashboard, layout);
        let (reopened, error) = load_files(&path);
        assert!(error.is_none());
        assert_eq!(reopened.prefs.dashboard, layout);
        assert_eq!(reopened.prefs.accent, Some(0xff69b4));
        assert!(minimal_home(dir.path()));
        files = reopened;
    }
    set_minimal_home(dir.path(), false).unwrap();
    assert!(!minimal_home(dir.path()));
    set_minimal_home(dir.path(), false).unwrap();
    assert_eq!(saved_prefs(dir.path()).unwrap().accent, Some(0xff69b4));
}

#[test]
fn startup_checkpoint_survives_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("files.json");
    for mode in [Mode::Local, Mode::System, Mode::Tun, Mode::Both] {
        let mut files = Files::default();
        files.prefs.startup_running = false;
        files.prefs.startup_proxy = false;
        let mut view = Status::idle(&files);
        checkpoint_startup(&path, &mut files, &mut view, true, mode, false);
        let (saved, error) = load_files(&path);
        assert!(error.is_none() && !view.save_failed);
        assert!(saved.prefs.startup_running);
        assert_eq!(saved.prefs.startup_proxy, mode.system());
        assert_eq!(saved.prefs.startup_tun, mode.tun());
    }
}

#[test]
fn startup_checkpoint_preserves_explicit_and_temporary_choices() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("files.json");
    let mut files = Files::default();
    files.prefs.startup_proxy = false;
    let mut view = Status::idle(&files);
    checkpoint_startup(&path, &mut files, &mut view, true, Mode::System, true);
    assert!(!files.prefs.startup_proxy);
    files.prefs.startup_proxy = true;
    files.prefs.startup_tun = true;
    checkpoint_startup(&path, &mut files, &mut view, true, Mode::Local, false);
    assert!(files.prefs.startup_proxy && files.prefs.startup_tun);
    files.prefs.startup_running = false;
    view.save_failed = true;
    checkpoint_startup(&path, &mut files, &mut view, false, Mode::Local, false);
    assert!(!view.save_failed && !load_files(&path).0.prefs.startup_running);
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
#[ignore = "requires ordinary pinned Concord; simulates a refused TUN grant on loopback"]
fn refused_tun_restores_local_core() {
    let dir = tempfile::tempdir().unwrap();
    let mut files = Files {
        exe: std::env::var_os("CLASHLITE_TEST_EXE").unwrap().into(),
        yaml: dir.path().join("local.yaml"),
        ..Default::default()
    };
    verify_core(&files.exe).unwrap();
    let port = std::net::TcpListener::bind(("127.0.0.1", 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    std::fs::write(
        &files.yaml,
        format!("mixed-port: {port}\nmode: direct\nrules: ['MATCH,DIRECT']\n"),
    )
    .unwrap();
    let mut session = Session::new(dir.path());
    let mut core = Some(Core::start(&files, dir.path()).unwrap());
    let before = core.as_ref().unwrap().controller.secret.clone();
    assert!(
        switch_tun_network(
            &mut session,
            &mut core,
            &mut files,
            dir.path(),
            Mode::Tun,
            None
        )
        .is_err()
    );
    assert_eq!(before, core.as_ref().unwrap().controller.secret);
    let grant = Grant::unprivileged(files.exe.clone());
    assert!(
        switch_tun_network(
            &mut session,
            &mut core,
            &mut files,
            dir.path(),
            Mode::Tun,
            Some(grant)
        )
        .is_err()
    );
    assert!(files.tun_grant.is_none());
    assert_eq!(session.mode, Mode::Local);
    let restored = core.unwrap();
    assert!(!restored.privileged_session());
    assert_eq!(restored.http_port, Some(port));
    let config = restored.controller.call("GET", "/configs", None).unwrap();
    assert_eq!(config["tun"]["enable"], false);
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "requires pinned Concord and CAP_NET_ADMIN in a disposable network namespace (unshare -Urn)"]
fn granted_tun_switches_on_and_off() {
    let device = || {
        std::fs::read_to_string("/proc/self/net/dev")
            .unwrap()
            .contains("ClashLite:")
    };
    let dir = tempfile::tempdir().unwrap();
    let mut files = Files {
        exe: std::env::var_os("CLASHLITE_TEST_EXE").unwrap().into(),
        yaml: dir.path().join("local.yaml"),
        ..Default::default()
    };
    let port = std::net::TcpListener::bind(("127.0.0.1", 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    std::fs::write(
        &files.yaml,
        format!("mixed-port: {port}\nmode: direct\nrules: ['MATCH,DIRECT']\n"),
    )
    .unwrap();
    let mut session = Session::new(dir.path());
    let mut core = Some(Core::start(&files, dir.path()).unwrap());
    assert!(!core.as_ref().unwrap().privileged_session());
    let grant = Grant::unprivileged(files.exe.clone());
    switch_tun_network(
        &mut session,
        &mut core,
        &mut files,
        dir.path(),
        Mode::Tun,
        Some(grant),
    )
    .unwrap();
    assert_eq!(session.mode, Mode::Tun);
    assert!(core.as_ref().unwrap().privileged_session());
    assert!(device());
    switch_tun_network(
        &mut session,
        &mut core,
        &mut files,
        dir.path(),
        Mode::Local,
        None,
    )
    .unwrap();
    assert_eq!(session.mode, Mode::Local);
    assert!(!device());
    assert_eq!(core.as_ref().unwrap().http_port, Some(port));
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn tun_intent_survives_quit_and_is_independent_of_proxy() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("files.json");
    let mut files = Files::default();
    assert!(!files.prefs.tun_authorized);
    for (mode, tun_change) in [
        (Mode::Tun, true),
        (Mode::Both, false),
        (Mode::System, true),
        (Mode::Local, false),
    ] {
        remember_tun_network(&mut files.prefs, mode, tun_change);
        persist(&path, &files).unwrap();
        files = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert!(files.prefs.tun_authorized);
        assert_eq!(files.prefs.startup_tun, mode.tun());
        assert_eq!(files.prefs.startup_proxy, mode.system());
        assert!(files.tun_grant.is_none());
    }
}

#[test]
fn both_probe_types_share_the_same_busy_state() {
    let mut view = Status::default();
    assert!(!view.testing());
    view.delay_group = Some(crate::proxy::GLOBAL.into());
    assert!(view.testing());
    view.delay_group = None;
    view.delay_node = None;
    view.bandwidth.running = true;
    assert!(view.testing());
    view.bandwidth.running = false;
    assert!(!view.testing());
}

#[test]
fn failed_start_never_applies_network_request() {
    let s = &t().service;
    for (profile, reasons) in [
        ("", vec![s.no_profile]),
        ("missing.yaml", vec![s.profile_missing]),
        ("test.yaml", vec![s.core_missing, s.core_unreadable]),
    ] {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("test.yaml"), "rules: ['MATCH,DIRECT']").unwrap();
        let mut files = Files::default();
        files.prefs.auto_update_check = false;
        files.prefs.startup_proxy = false;
        files.prefs.startup_running = false;
        if !profile.is_empty() {
            files.yaml = dir.path().join(profile);
        }
        persist(&dir.path().join("files.json"), &files).unwrap();
        let (tx, rx) = mpsc::channel();
        let (done, wait) = mpsc::channel();
        let svc = serve(
            dir.path().into(),
            dir.path().join("missing.exe"),
            move |s| tx.send(s).unwrap(),
            |_| {},
            |_| {},
            |_| {},
            move || done.send(()).unwrap(),
        );
        let recv = || rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(recv().phase, Phase::Idle);
        for msg in [
            Message::Network(Mode::System),
            Message::Network(Mode::Tun),
            Message::Run(Action::Start),
        ] {
            svc.send(msg).unwrap();
            let mut status = recv();
            if status.phase == Phase::Starting {
                status = recv();
            }
            assert_eq!(status.phase, Phase::Idle);
            let error = status.error.unwrap();
            assert!(reasons.iter().any(|r| error.contains(r)), "{error}");
            assert_eq!(status.network, Mode::Local);
            assert!(status.network_error.is_none());
            assert!(
                !status.prefs.startup_running
                    && !status.prefs.startup_proxy
                    && !status.prefs.startup_tun
            );
        }
        svc.send(Message::Quit).unwrap();
        wait.recv_timeout(Duration::from_secs(5)).unwrap();
    }
}

#[test]
#[ignore = "requires packaged Concord"]
fn live_backup_and_restore() {
    use std::num::NonZeroU16;
    let finish = |rx: &mpsc::Receiver<Status>| loop {
        let s = rx.recv_timeout(Duration::from_secs(30)).unwrap();
        if let (false, Some(result)) = (s.library.busy, s.library.result.clone()) {
            // Leave nothing queued, so the next call sees only newer results.
            while rx.try_recv().is_ok() {}
            return (s, result);
        }
    };
    let start = |dir: &Path| {
        let mut files = Files::default();
        files.prefs.startup_proxy = false;
        files.prefs.startup_running = false;
        files.prefs.auto_update_check = false;
        persist(&dir.join("files.json"), &files).unwrap();
        let (tx, rx) = mpsc::channel();
        let svc = serve(
            dir.into(),
            std::env::var_os("CLASHLITE_TEST_EXE").unwrap().into(),
            move |s| tx.send(s).unwrap(),
            |_| {},
            |_| {},
            |_| {},
            || {},
        );
        (svc, rx)
    };
    let old = tempfile::tempdir().unwrap();
    let yaml = old.path().join("mine.yaml");
    std::fs::write(&yaml, "mode: rule\nrules: ['MATCH,DIRECT']\n").unwrap();
    let (svc, rx) = start(old.path());
    svc.send(Message::Pick(yaml)).unwrap();
    assert!(finish(&rx).1.is_ok());
    svc.send(Message::Set(Change::MixedPort(NonZeroU16::new(7999))))
        .unwrap();
    while rx
        .recv_timeout(Duration::from_secs(10))
        .unwrap()
        .prefs
        .mixed_port
        .is_none()
    {}
    let bundle = old.path().join("backup.json");
    svc.send(Message::Backup {
        path: bundle.clone(),
        links: false,
    })
    .unwrap();
    assert_eq!(finish(&rx).1, Ok(t().service.exported(1)));
    svc.send(Message::Quit).unwrap();

    let new = tempfile::tempdir().unwrap();
    let (svc, rx) = start(new.path());
    svc.send(Message::Restore(new.path().join("missing.json")))
        .unwrap();
    assert!(finish(&rx).1.is_err());
    svc.send(Message::Restore(bundle)).unwrap();
    let (status, result) = finish(&rx);
    assert_eq!(result, Ok(t().service.restored(1)));
    assert_eq!(status.library.cards.len(), 1);
    assert!(!status.prefs.startup_running);
    assert_eq!(status.phase, Phase::Idle);
    svc.send(Message::Quit).unwrap();
    let (saved, _) = load_files(&new.path().join("files.json"));
    assert_eq!(saved.prefs.mixed_port, NonZeroU16::new(7999));
    assert!(saved.yaml.starts_with(new.path().join("profiles")));
}
#[test]
#[ignore = "requires packaged Concord"]
fn live_session_restore() {
    use crate::proxy::Request;
    let dir = tempfile::tempdir().unwrap();
    let yaml = dir.path().join("test.yaml");
    let port = std::net::TcpListener::bind(("127.0.0.1", 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    std::fs::write(&yaml,format!("mixed-port: {port}\nproxy-groups:\n  - {{name: Pick, type: select, proxies: [DIRECT, REJECT]}}\nrules: ['MATCH,Pick']\n")).unwrap();
    let path = dir.path().join("files.json");
    let mut files = Files {
        yaml,
        ..Default::default()
    };
    files.prefs.startup_proxy = false;
    files.prefs.auto_update_check = false;
    persist(&path, &files).unwrap();
    for round in 0..4 {
        let (tx, rx) = mpsc::channel();
        let (gt, gr) = mpsc::channel();
        let (done, wait) = mpsc::channel();
        let svc = serve(
            dir.path().into(),
            std::env::var_os("CLASHLITE_TEST_EXE").unwrap().into(),
            move |s| tx.send(s).unwrap(),
            move |g| gt.send(g).unwrap(),
            |_| {},
            |_| {},
            move || done.send(()).unwrap(),
        );
        let recv = || rx.recv_timeout(Duration::from_secs(15)).unwrap();
        let request = |req| {
            svc.send(Message::Proxy(req)).unwrap();
            gr.recv_timeout(Duration::from_secs(8)).unwrap().unwrap()
        };
        let initial = recv();
        assert_eq!(initial.prefs.startup_running, round != 2);
        svc.send(Message::Run(Action::Startup)).unwrap();
        if round == 2 {
            svc.send(Message::Set(Change::Fallback(false))).unwrap();
            assert_eq!(recv().phase, Phase::Idle);
            svc.send(Message::Run(Action::Start)).unwrap();
        }
        assert_eq!(recv().phase, Phase::Starting);
        let started = recv();
        assert_eq!(started.phase, Phase::Running, "{:?}", started.error);
        assert_eq!(started.network, Mode::Local);
        if round == 0 {
            request(Request::Select("Pick".into(), "REJECT".into()));
            request(Request::Mode(crate::proxy::ProxyMode::Global));
        } else {
            assert_eq!(started.mode, crate::proxy::ProxyMode::Global);
            let snap = request(Request::Refresh);
            assert_eq!(
                snap.groups.iter().find(|g| g.name == "Pick").unwrap().now,
                "REJECT"
            );
        }
        if round == 1 {
            svc.send(Message::Run(Action::Stop)).unwrap();
        }
        svc.send(Message::Quit).unwrap();
        wait.recv_timeout(Duration::from_secs(10)).unwrap();
    }
}

#[test]
fn restart_reason_covers_every_core_setting() {
    let old = Files::default();
    let changed = |edit: &dyn Fn(&mut Files)| {
        let mut next = old.clone();
        edit(&mut next);
        next
    };
    assert_eq!(restart_reason(&old, &old, false), None);
    let startup = changed(&|f| f.prefs.startup_proxy = !f.prefs.startup_proxy);
    assert_eq!(restart_reason(&old, &startup, false), None);
    let port = changed(&|f| f.prefs.mixed_port = std::num::NonZeroU16::new(7999));
    assert_eq!(
        restart_reason(&old, &port, false),
        Some(t().service.restart.port)
    );
    assert_eq!(
        restart_reason(&old, &port, true),
        Some(t().service.restart.subscription)
    );
    let lan = changed(&|f| f.prefs.allow_lan = true);
    assert_eq!(
        restart_reason(&old, &lan, false),
        Some(t().service.restart.lan)
    );
    let secure = changed(&|f| f.prefs.secure_dns = true);
    assert_eq!(
        restart_reason(&old, &secure, false),
        Some(t().service.restart.dns)
    );
    let unused = changed(&|f| f.dns.nameserver = vec!["223.5.5.5".into()]);
    assert_eq!(restart_reason(&old, &unused, false), None);
    let dns = changed(&|f| f.dns.custom = true);
    assert_eq!(
        restart_reason(&old, &dns, false),
        Some(t().service.restart.dns)
    );
    let fake = changed(&|f| {
        f.dns.custom = true;
        f.dns.fake_ip = true;
    });
    assert_eq!(
        restart_reason(&dns, &fake, false).is_some(),
        crate::dns::FAKE_IP_SUPPORTED
    );
    let yaml = changed(&|f| f.yaml = "/profiles/next.yaml".into());
    assert_eq!(
        restart_reason(&old, &yaml, true),
        Some(t().service.restart.subscription)
    );
}

#[test]
fn unreadable_settings_are_kept_aside() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("files.json");
    let (files, error) = load_files(&path);
    assert!(error.is_none());
    assert_eq!(files.prefs, Preferences::default());

    std::fs::write(&path, br#"{"yaml":"local.yaml","prefs":{"page":"Futu"#).unwrap();
    let (files, error) = load_files(&path);
    assert_eq!(files.prefs, Preferences::default());
    assert!(error.unwrap().contains("files.broken-"));
    assert!(!path.exists());
    let kept: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(kept.len(), 1);
    assert!(kept[0].starts_with("files.broken-"));
    assert_eq!(
        std::fs::read(dir.path().join(&kept[0])).unwrap(),
        br#"{"yaml":"local.yaml","prefs":{"page":"Futu"#
    );
}

#[test]
fn stale_delay_results_are_discarded_after_kernel_switch() {
    let epoch1 = CoreEpoch::default().next();
    let epoch2 = epoch1.next();
    let (tx, rx) = mpsc::channel();
    let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let mut slot = Some(DelayTask {
        epoch: epoch1,
        rx,
        cancel: cancel.clone(),
        probed: Default::default(),
    });
    tx.send(DelayUpdate::Done(Err("old-kernel-error".into())))
        .unwrap();
    // Kernel switched to the next epoch before the old delay worker completed.
    assert!(poll_delay_task(&mut slot, epoch2).is_none());
    assert!(slot.is_none());
    assert!(cancel.load(std::sync::atomic::Ordering::Relaxed));

    // Same-epoch incremental node progress and completion are delivered cleanly.
    let (tx, rx) = mpsc::channel();
    let mut snap = crate::proxy::Snapshot::default();
    snap.nodes.insert(
        "HK-01".into(),
        crate::proxy::Node {
            kind: "Trojan".into(),
            delay: None,
            udp: true,
        },
    );
    let mut slot = Some(DelayTask {
        epoch: epoch2,
        rx,
        cancel: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
        probed: Default::default(),
    });
    tx.send(DelayUpdate::Node {
        name: "HK-01".into(),
        delay: 88,
    })
    .unwrap();
    match poll_delay_task(&mut slot, epoch2) {
        Some(DelayPoll::Progress(updates)) => {
            let updated = merge_delays(snap, updates).unwrap();
            assert_eq!(updated.nodes["HK-01"].delay, Some(88));
        }
        _ => panic!("expected incremental node delay progress"),
    }
    assert!(slot.is_some());

    tx.send(DelayUpdate::Done(Ok(()))).unwrap();
    assert!(matches!(
        poll_delay_task(&mut slot, epoch2),
        Some(DelayPoll::Done(Ok(()), _))
    ));
    assert!(slot.is_none());
}

#[test]
fn delay_progress_changes_only_measured_nodes_in_the_current_group_view() {
    use crate::proxy::{Group, Node, Snapshot};
    let mut active = Snapshot {
        groups: vec![Group {
            name: "Auto".into(),
            now: "new".into(),
            fixed: true,
            members: vec!["new".into(), "other".into()],
            ..Default::default()
        }],
        mode: crate::proxy::ProxyMode::Global,
        ..Default::default()
    };
    active.fixed_targets.insert("Auto".into(), "new".into());
    active.nodes.insert(
        "new".into(),
        Node {
            delay: Some(41),
            ..Default::default()
        },
    );
    active.nodes.insert("other".into(), Node::default());
    let updated = merge_delays(active, vec![("removed".into(), 14), ("other".into(), 0)]).unwrap();
    assert_eq!(updated.groups[0].now, "new");
    assert_eq!(updated.fixed_targets["Auto"], "new");
    assert_eq!(updated.mode, crate::proxy::ProxyMode::Global);
    assert_eq!(updated.nodes["new"].delay, Some(41));
    assert_eq!(updated.nodes["other"].delay, Some(0));
    assert!(!updated.nodes.contains_key("removed"));
    assert!(merge_delays(updated, vec![("removed".into(), 50), ("new".into(), 41)]).is_none());
}

#[test]
fn cancel_delay_keeps_sibling_replies() {
    let mut tasks = CoreTasks::default();
    let epoch = tasks.epoch;
    // Providers and connection fetching share the epoch with the delay task.
    let (provider_tx, provider_rx) = mpsc::channel();
    tasks.providers = Some((epoch, provider_rx));
    let (fetch_tx, fetch_rx) = mpsc::channel();
    tasks.fetching = Some((epoch, fetch_rx));
    // Delay progress before cancellation is delivered.
    let (delay_tx, delay_rx) = mpsc::channel();
    let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    tasks.delay = Some(DelayTask {
        epoch,
        rx: delay_rx,
        cancel: cancel.clone(),
        probed: Default::default(),
    });
    delay_tx
        .send(DelayUpdate::Node {
            name: "HK-01".into(),
            delay: 88,
        })
        .unwrap();
    assert!(matches!(
        poll_delay_task(&mut tasks.delay, tasks.epoch),
        Some(DelayPoll::Progress(_))
    ));
    // Cancel, then repeat it: the delay slot is gone, siblings stay current.
    let mut view = Status {
        delay_group: Some("group".into()),
        ..Status::default()
    };
    assert!(tasks.cancel_active_delay(&mut view));
    assert!(!tasks.cancel_active_delay(&mut view));
    assert!(view.delay_group.is_none());
    assert!(tasks.delay.is_none());
    assert!(cancel.load(std::sync::atomic::Ordering::Relaxed));
    provider_tx
        .send(Ok(crate::proxy::Snapshot::default()))
        .unwrap();
    assert!(matches!(
        take_current(&mut tasks.providers, tasks.epoch),
        Some(Some(Ok(_)))
    ));
    fetch_tx.send((7, Ok(Vec::new()))).unwrap();
    assert!(matches!(
        take_current(&mut tasks.fetching, tasks.epoch),
        Some(Some((7, Ok(_))))
    ));
    // A late delay reply has no slot to land in and cannot revive the task.
    assert!(delay_tx.send(DelayUpdate::Done(Ok(()))).is_err());
}

#[test]
fn select_during_delay_probe_preserves_spinners_and_selection() {
    let mut tasks = CoreTasks::default();
    let epoch = tasks.epoch;
    let (tx, rx) = mpsc::channel();
    let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let mut active = crate::proxy::Snapshot::default();
    active.groups.push(crate::proxy::Group {
        name: "Auto".into(),
        kind: "Selector".into(),
        now: "A".into(),
        fixed: false,
        members: vec!["A".into(), "B".into(), "C".into()],
    });
    for (name, delay) in [("A", Some(42)), ("B", None), ("C", None)] {
        active.nodes.insert(
            name.into(),
            crate::proxy::Node {
                kind: "Trojan".into(),
                delay,
                udp: true,
            },
        );
    }
    tasks.delay = Some(DelayTask {
        epoch,
        rx,
        cancel,
        probed: active
            .nodes
            .iter()
            .map(|(name, node)| (name.clone(), node.delay))
            .collect(),
    });

    // Simulate a concurrent Select returning the new node with stale pre-probe delays.
    let mut fresh = crate::proxy::Snapshot {
        mode: crate::proxy::ProxyMode::Global,
        ..Default::default()
    };
    fresh.groups.push(crate::proxy::Group {
        name: "Auto".into(),
        kind: "Selector".into(),
        now: "B".into(),
        fixed: true,
        members: vec!["A".into(), "B".into(), "C".into()],
    });
    for (name, delay) in [("A", Some(999)), ("B", Some(888)), ("C", Some(777))] {
        fresh.nodes.insert(
            name.into(),
            crate::proxy::Node {
                kind: "Trojan".into(),
                delay,
                udp: true,
            },
        );
    }
    let merged = merge_delay_snapshot(&tasks.delay, epoch, fresh);
    assert_eq!(merged.mode, crate::proxy::ProxyMode::Global);
    assert_eq!(merged.groups[0].now, "B");
    assert!(merged.groups[0].fixed);
    assert_eq!(merged.nodes["A"].delay, Some(42));
    assert_eq!(merged.nodes["B"].delay, None);
    assert_eq!(merged.nodes["C"].delay, None);

    // Subsequent delay progress must keep the new selection/mode and pending spinners.
    tx.send(DelayUpdate::Node {
        name: "B".into(),
        delay: 55,
    })
    .unwrap();
    let Some(DelayPoll::Progress(updates)) = poll_delay_task(&mut tasks.delay, epoch) else {
        panic!("expected delay progress");
    };
    let next = merge_delays(merged, updates).unwrap();
    assert_eq!(next.mode, crate::proxy::ProxyMode::Global);
    assert_eq!(next.groups[0].now, "B");
    assert!(next.groups[0].fixed);
    assert_eq!(next.nodes["A"].delay, Some(42));
    assert_eq!(next.nodes["B"].delay, Some(55));
    assert_eq!(next.nodes["C"].delay, None);

    // Provider and stale-epoch snapshots pass through without overwriting probe state.
    let providers = crate::proxy::Snapshot {
        providers: Some(Vec::new()),
        ..Default::default()
    };
    assert!(
        merge_delay_snapshot(&tasks.delay, epoch, providers)
            .providers
            .is_some()
    );
    let stale_fresh = crate::proxy::Snapshot {
        mode: crate::proxy::ProxyMode::Direct,
        ..Default::default()
    };
    assert_eq!(
        merge_delay_snapshot(&tasks.delay, epoch.next(), stale_fresh).mode,
        crate::proxy::ProxyMode::Direct
    );
    // A later refresh keeps measured values but accepts changes to group
    // membership. In particular it must not resurrect a removed node.
    let mut refreshed = next;
    refreshed.nodes.remove("A");
    refreshed.groups[0].members.retain(|name| name != "A");
    refreshed.nodes.get_mut("B").unwrap().delay = Some(888);
    refreshed.nodes.get_mut("C").unwrap().delay = Some(777);
    let latest = merge_delay_snapshot(&tasks.delay, epoch, refreshed);
    assert_eq!(latest.groups[0].now, "B");
    assert!(!latest.nodes.contains_key("A"));
    assert_eq!(latest.nodes["B"].delay, Some(55));
    assert_eq!(latest.nodes["C"].delay, None);
}

#[test]
fn retire_drops_old_replies_and_worker_exit_is_reported() {
    let mut tasks = CoreTasks::default();
    let (_tx, rx) = mpsc::channel();
    let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    tasks.delay = Some(DelayTask {
        epoch: tasks.epoch,
        rx,
        cancel: cancel.clone(),
        probed: Default::default(),
    });
    let (provider_tx, provider_rx) = mpsc::channel();
    tasks.providers = Some((tasks.epoch, provider_rx));
    tasks.retire();
    assert!(tasks.delay.is_none() && tasks.providers.is_none());
    assert!(cancel.load(std::sync::atomic::Ordering::Relaxed));
    // A reply stamped with the retired epoch is dropped, never delivered.
    let retired = CoreEpoch::default();
    let current = retired.next();
    let (tx, rx) = mpsc::channel();
    let mut slot: Option<(CoreEpoch, mpsc::Receiver<crate::proxy::Reply>)> = Some((retired, rx));
    tx.send(Ok(crate::proxy::Snapshot::default())).unwrap();
    assert!(take_current(&mut slot, current).is_none());
    assert!(slot.is_none());
    assert!(
        provider_tx
            .send(Ok(crate::proxy::Snapshot::default()))
            .is_err()
    );
    drop(tx);
    // Worker exited without replying.
    let (tx, rx) = mpsc::channel();
    let mut slot: Option<(CoreEpoch, mpsc::Receiver<crate::proxy::Reply>)> = Some((current, rx));
    drop(tx);
    assert!(matches!(take_current(&mut slot, current), Some(None)));
    let (tx, rx) = mpsc::channel();
    let mut delay = Some(DelayTask {
        epoch: current,
        rx,
        cancel: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
        probed: Default::default(),
    });
    drop(tx);
    assert!(matches!(
        poll_delay_task(&mut delay, current),
        Some(DelayPoll::Done(Err(_), _))
    ));
}

#[test]
fn deterministic_event_sequence_never_delivers_retired_results() {
    // A fixed-seed LCG interleaves delay/provider/fetch starts and
    // completions, same-epoch delay cancels (twice each time), kernel
    // retires, and late or duplicate replies. Senders are driven by hand
    // over real channels, so every step is reproducible offline.
    let mut tasks = CoreTasks::default();
    let mut view = Status::default();
    let mut rng = 0x9e37_79b9_7f4a_7c15u64;
    let mut seq = 0u64;
    let mut pending_delay: Option<u64> = None;
    let mut pending_provider: Option<u64> = None;
    let mut pending_fetch: Option<(u64, u64)> = None;
    let mut delay_tx: Option<mpsc::Sender<DelayUpdate>> = None;
    let mut provider_tx: Option<mpsc::Sender<crate::proxy::Reply>> = None;
    let mut fetch_tx: Option<mpsc::Sender<crate::connections::Response>> = None;
    let mut stale_delay_tx: Option<mpsc::Sender<DelayUpdate>> = None;
    let mut stale_provider_tx: Option<mpsc::Sender<crate::proxy::Reply>> = None;
    let mut stale_fetch_tx: Option<mpsc::Sender<crate::connections::Response>> = None;
    let mut delay_cancel: Option<std::sync::Arc<std::sync::atomic::AtomicBool>> = None;
    let mut delivered_ids: Vec<u64> = Vec::new();
    let mut retired_ids: Vec<u64> = Vec::new();
    let mut starts_delay = 0u64;
    let mut starts_provider = 0u64;
    let mut starts_fetch = 0u64;
    let mut delay_done = 0u64;
    let mut delivered_provider = 0u64;
    let mut delivered_fetch = 0u64;
    let mut duplicate_cancels = 0u64;
    let mut sibling_preserving_cancels = 0u64;
    let mut retires = 0u64;
    let mut late_attempts = 0u64;
    let mut stale_replies_dropped = 0u64;

    for step in 0..800u32 {
        rng = rng
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        let op = (rng >> 33) % 8;
        match op {
            0 => {
                if pending_delay.is_none() {
                    seq += 1;
                    let id = seq;
                    let (tx, rx) = mpsc::channel();
                    let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
                    tasks.delay = Some(DelayTask {
                        epoch: tasks.epoch,
                        rx,
                        cancel: cancel.clone(),
                        probed: Default::default(),
                    });
                    delay_tx = Some(tx);
                    delay_cancel = Some(cancel);
                    pending_delay = Some(id);
                    view.delay_group = Some("group".into());
                    starts_delay += 1;
                }
            }
            1 => {
                let siblings_before = (
                    pending_provider,
                    pending_fetch,
                    tasks.providers.is_some(),
                    tasks.fetching.is_some(),
                );
                let had_delay = pending_delay;
                let first = tasks.cancel_active_delay(&mut view);
                if let Some(id) = had_delay {
                    assert!(first, "step {step}: first cancel of a live delay");
                    assert!(
                        delay_cancel
                            .as_ref()
                            .is_some_and(|flag| flag.load(std::sync::atomic::Ordering::Relaxed)),
                        "step {step}: cancel flag set"
                    );
                    if pending_provider.is_some() || pending_fetch.is_some() {
                        sibling_preserving_cancels += 1;
                    }
                    retired_ids.push(id);
                    stale_delay_tx = delay_tx.take();
                    if let Some(tx) = &stale_delay_tx {
                        assert!(
                            tx.send(DelayUpdate::Done(Err("late".into()))).is_err(),
                            "step {step}: late delay reply has no receiver"
                        );
                        late_attempts += 1;
                    }
                    pending_delay = None;
                } else {
                    assert!(!first, "step {step}: cancel with no delay is a no-op");
                }
                // Cancelling the delay must not disturb sibling queries.
                assert_eq!(
                    (
                        pending_provider,
                        pending_fetch,
                        tasks.providers.is_some(),
                        tasks.fetching.is_some(),
                    ),
                    siblings_before,
                    "step {step}: cancel keeps provider and fetch queries"
                );
                assert!(tasks.delay.is_none(), "step {step}: delay slot gone");
                // Duplicate cancel is idempotent.
                assert!(!tasks.cancel_active_delay(&mut view), "step {step}");
                duplicate_cancels += 1;
                assert!(
                    view.delay_group.is_none() && view.delay_node.is_none(),
                    "step {step}: delay markers stay cleared"
                );
                assert_eq!(
                    (
                        pending_provider,
                        pending_fetch,
                        tasks.providers.is_some(),
                        tasks.fetching.is_some(),
                    ),
                    siblings_before,
                    "step {step}: duplicate cancel changes nothing"
                );
            }
            2 => {
                if pending_provider.is_none() {
                    seq += 1;
                    let id = seq;
                    let (tx, rx) = mpsc::channel();
                    tasks.providers = Some((tasks.epoch, rx));
                    provider_tx = Some(tx);
                    pending_provider = Some(id);
                    starts_provider += 1;
                }
            }
            3 => match pending_provider {
                Some(id) => {
                    let expected = format!("provider-{id}");
                    provider_tx
                        .as_ref()
                        .unwrap()
                        .send(Err(expected.clone()))
                        .unwrap();
                    match take_current(&mut tasks.providers, tasks.epoch) {
                        Some(Some(Err(message))) => {
                            assert_eq!(message, expected, "step {step}");
                            assert!(
                                !retired_ids.contains(&id),
                                "step {step}: retired provider reply delivered"
                            );
                            delivered_ids.push(id);
                        }
                        _ => panic!("step {step}: expected provider reply"),
                    }
                    pending_provider = None;
                    delivered_provider += 1;
                    stale_provider_tx = provider_tx.take();
                    if let Some(tx) = &stale_provider_tx {
                        assert!(
                            tx.send(Err("duplicate".into())).is_err(),
                            "step {step}: duplicate completion has no receiver"
                        );
                        late_attempts += 1;
                    }
                    assert!(
                        take_current(&mut tasks.providers, tasks.epoch).is_none(),
                        "step {step}: duplicate completion is not redelivered"
                    );
                }
                None => {
                    if let Some(tx) = &stale_provider_tx {
                        assert!(tx.send(Err("late".into())).is_err(), "step {step}");
                        late_attempts += 1;
                    }
                    assert!(
                        take_current(&mut tasks.providers, tasks.epoch).is_none(),
                        "step {step}"
                    );
                }
            },
            4 => {
                if pending_fetch.is_none() {
                    seq += 1;
                    let id = seq;
                    let token = 1_000_000 + id;
                    let (tx, rx) = mpsc::channel();
                    tasks.fetching = Some((tasks.epoch, rx));
                    fetch_tx = Some(tx);
                    pending_fetch = Some((id, token));
                    starts_fetch += 1;
                }
            }
            5 => match pending_fetch {
                Some((id, token)) => {
                    fetch_tx
                        .as_ref()
                        .unwrap()
                        .send((token, Ok(Vec::new())))
                        .unwrap();
                    match take_current(&mut tasks.fetching, tasks.epoch) {
                        Some(Some((reply_token, Ok(_)))) => {
                            assert_eq!(reply_token, token, "step {step}");
                            assert!(
                                !retired_ids.contains(&id),
                                "step {step}: retired fetch reply delivered"
                            );
                            delivered_ids.push(id);
                        }
                        _ => panic!("step {step}: expected fetch reply"),
                    }
                    pending_fetch = None;
                    delivered_fetch += 1;
                    stale_fetch_tx = fetch_tx.take();
                    if let Some(tx) = &stale_fetch_tx {
                        assert!(
                            tx.send((token, Ok(Vec::new()))).is_err(),
                            "step {step}: duplicate fetch completion has no receiver"
                        );
                        late_attempts += 1;
                    }
                    assert!(
                        take_current(&mut tasks.fetching, tasks.epoch).is_none(),
                        "step {step}: duplicate fetch completion is not redelivered"
                    );
                }
                None => {
                    if let Some(tx) = &stale_fetch_tx {
                        assert!(tx.send((0, Ok(Vec::new()))).is_err(), "step {step}");
                        late_attempts += 1;
                    }
                    assert!(
                        take_current(&mut tasks.fetching, tasks.epoch).is_none(),
                        "step {step}"
                    );
                }
            },
            6 => match pending_delay {
                Some(id) => {
                    if rng.is_multiple_of(2) {
                        delay_tx
                            .as_ref()
                            .unwrap()
                            .send(DelayUpdate::Node {
                                name: "N".into(),
                                delay: id,
                            })
                            .unwrap();
                        match poll_delay_task(&mut tasks.delay, tasks.epoch) {
                            Some(DelayPoll::Progress(updates)) => {
                                assert_eq!(updates, vec![("N".into(), id)], "step {step}");
                                // Progress may legitimately repeat for one
                                // id before a later cancel/retire, so only
                                // the at-this-step check applies here; the
                                // final retired-id sweep covers completions.
                                assert!(
                                    !retired_ids.contains(&id),
                                    "step {step}: retired delay progress delivered"
                                );
                            }
                            _ => panic!("step {step}: expected delay progress"),
                        }
                    } else {
                        let expected = format!("delay-{id}");
                        delay_tx
                            .as_ref()
                            .unwrap()
                            .send(DelayUpdate::Done(Err(expected.clone())))
                            .unwrap();
                        match poll_delay_task(&mut tasks.delay, tasks.epoch) {
                            Some(DelayPoll::Done(Err(message), _)) => {
                                assert_eq!(message, expected, "step {step}");
                                assert!(
                                    !retired_ids.contains(&id),
                                    "step {step}: retired delay reply delivered"
                                );
                                delivered_ids.push(id);
                            }
                            _ => panic!("step {step}: expected delay completion"),
                        }
                        pending_delay = None;
                        delay_done += 1;
                        view.delay_group = None;
                        view.delay_node = None;
                        stale_delay_tx = delay_tx.take();
                        if let Some(tx) = &stale_delay_tx {
                            assert!(
                                tx.send(DelayUpdate::Done(Ok(()))).is_err(),
                                "step {step}: duplicate delay completion has no receiver"
                            );
                            late_attempts += 1;
                        }
                        assert!(
                            poll_delay_task(&mut tasks.delay, tasks.epoch).is_none(),
                            "step {step}: duplicate delay completion is not redelivered"
                        );
                    }
                }
                None => {
                    if let Some(tx) = &stale_delay_tx {
                        assert!(tx.send(DelayUpdate::Done(Ok(()))).is_err(), "step {step}");
                        late_attempts += 1;
                    }
                    assert!(
                        poll_delay_task(&mut tasks.delay, tasks.epoch).is_none(),
                        "step {step}"
                    );
                }
            },
            _ => {
                // Retire the kernel: every pending id becomes undeliverable.
                let old_epoch = tasks.epoch;
                if let Some(id) = pending_delay {
                    retired_ids.push(id);
                }
                if let Some(id) = pending_provider {
                    retired_ids.push(id);
                }
                if let Some((id, _)) = pending_fetch {
                    retired_ids.push(id);
                }
                let had_delay = pending_delay.is_some();
                let cancel_flag = delay_cancel.clone();
                tasks.retire();
                retires += 1;
                assert_eq!(tasks.epoch, old_epoch.next(), "step {step}");
                assert!(
                    tasks.delay.is_none() && tasks.providers.is_none() && tasks.fetching.is_none(),
                    "step {step}: retire clears every slot"
                );
                if had_delay {
                    assert!(
                        cancel_flag
                            .is_some_and(|flag| flag.load(std::sync::atomic::Ordering::Relaxed)),
                        "step {step}: retire cancels the delay worker"
                    );
                }
                view.delay_group = None;
                view.delay_node = None;
                stale_delay_tx = delay_tx.take();
                stale_provider_tx = provider_tx.take();
                stale_fetch_tx = fetch_tx.take();
                pending_delay = None;
                pending_provider = None;
                pending_fetch = None;
                // Late replies from the retired senders have no receiver.
                if let Some(tx) = &stale_delay_tx {
                    assert!(
                        tx.send(DelayUpdate::Done(Ok(()))).is_err(),
                        "step {step}: retired delay reply undeliverable"
                    );
                    late_attempts += 1;
                }
                if let Some(tx) = &stale_provider_tx {
                    assert!(
                        tx.send(Err("retired".into())).is_err(),
                        "step {step}: retired provider reply undeliverable"
                    );
                    late_attempts += 1;
                }
                if let Some(tx) = &stale_fetch_tx {
                    assert!(
                        tx.send((0, Ok(Vec::new()))).is_err(),
                        "step {step}: retired fetch reply undeliverable"
                    );
                    late_attempts += 1;
                }
                // Replies still stamped with the retired epoch are dropped
                // by the epoch check itself, even with a live receiver.
                let (tx, rx) = mpsc::channel();
                tx.send(Err("retired-provider".to_string())).unwrap();
                let mut stale_slot: Option<(CoreEpoch, mpsc::Receiver<crate::proxy::Reply>)> =
                    Some((old_epoch, rx));
                assert!(
                    take_current(&mut stale_slot, tasks.epoch).is_none() && stale_slot.is_none(),
                    "step {step}: retired provider reply dropped"
                );
                stale_replies_dropped += 1;
                let (tx, rx) = mpsc::channel();
                tx.send((9_999_999, Ok(Vec::new()))).unwrap();
                let mut stale_slot: Option<(
                    CoreEpoch,
                    mpsc::Receiver<crate::connections::Response>,
                )> = Some((old_epoch, rx));
                assert!(
                    take_current(&mut stale_slot, tasks.epoch).is_none() && stale_slot.is_none(),
                    "step {step}: retired fetch reply dropped"
                );
                stale_replies_dropped += 1;
                let (tx, rx) = mpsc::channel();
                tx.send(DelayUpdate::Done(Err("retired-delay".into())))
                    .unwrap();
                let stale_cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
                let mut stale_delay = Some(DelayTask {
                    epoch: old_epoch,
                    rx,
                    cancel: stale_cancel.clone(),
                    probed: Default::default(),
                });
                assert!(
                    poll_delay_task(&mut stale_delay, tasks.epoch).is_none()
                        && stale_delay.is_none(),
                    "step {step}: retired delay reply dropped"
                );
                assert!(
                    stale_cancel.load(std::sync::atomic::Ordering::Relaxed),
                    "step {step}: stale delay worker cancelled"
                );
                stale_replies_dropped += 1;
            }
        }
        // Slot presence mirrors the model, and every live slot carries the
        // current epoch.
        assert_eq!(
            tasks.delay.is_some(),
            pending_delay.is_some(),
            "step {step}"
        );
        assert_eq!(
            tasks.providers.is_some(),
            pending_provider.is_some(),
            "step {step}"
        );
        assert_eq!(
            tasks.fetching.is_some(),
            pending_fetch.is_some(),
            "step {step}"
        );
        if let Some(task) = &tasks.delay {
            assert_eq!(task.epoch, tasks.epoch, "step {step}");
        }
        if let Some((epoch, _)) = &tasks.providers {
            assert_eq!(*epoch, tasks.epoch, "step {step}");
        }
        if let Some((epoch, _)) = &tasks.fetching {
            assert_eq!(*epoch, tasks.epoch, "step {step}");
        }
    }

    assert!(
        delivered_ids.iter().all(|id| !retired_ids.contains(id)),
        "a retired or cancelled id was delivered"
    );
    assert!(starts_delay >= 20, "delay starts: {starts_delay}");
    assert!(starts_provider >= 20, "provider starts: {starts_provider}");
    assert!(starts_fetch >= 20, "fetch starts: {starts_fetch}");
    assert!(delay_done >= 10, "delay completions: {delay_done}");
    assert!(
        delivered_provider >= 10,
        "provider deliveries: {delivered_provider}"
    );
    assert!(delivered_fetch >= 10, "fetch deliveries: {delivered_fetch}");
    assert!(
        sibling_preserving_cancels >= 10,
        "cancels beside live siblings: {sibling_preserving_cancels}"
    );
    assert!(
        duplicate_cancels >= 30,
        "duplicate cancels: {duplicate_cancels}"
    );
    assert!(retires >= 30, "retires: {retires}");
    assert!(
        late_attempts >= 50,
        "late/duplicate attempts: {late_attempts}"
    );
    assert!(
        stale_replies_dropped >= 90,
        "stale-epoch replies dropped: {stale_replies_dropped}"
    );
}

#[test]
fn old_settings_keep_only_yaml() {
    let files: Files = serde_json::from_str(r#"{"exe":"other.exe","yaml":"local.yaml"}"#).unwrap();
    assert!(files.exe.as_os_str().is_empty());
    assert_eq!(files.yaml, Path::new("local.yaml"));
    assert!(serde_json::to_value(&files).unwrap().get("exe").is_none());
    assert_eq!(files.prefs, Preferences::default());
    assert!(serde_json::from_str::<Message>(r#"{"Pick":[true,"other.exe"]}"#).is_err());
}

#[test]
fn upgrade_from_026_retains_subscriptions_and_new_choices() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("files.json");
    let local = dir.path().join("local.yaml");
    let cached = dir.path().join("snapshot.yaml");
    for file in [&local, &cached] {
        std::fs::write(file, "rules: ['MATCH,DIRECT']").unwrap();
    }
    // v0.2.6 predates per-profile choices and startup_running/startup_tun.
    let old = serde_json::json!({
        "yaml": cached,
        "profiles": {"active": 2, "items": [
            {"id":1,"name":"local","source":{"Local":local},"path":local,"updated":0,"nodes":1},
            {"id":2,"name":"remote","source":{"Remote":"https://example.invalid/sub"},
            "path":cached,"updated":crate::subscriptions::now(),"interval":60,"nodes":99,
            "routes":{"demo.exe":"DIRECT"}}
        ]},
        "prefs":{"dark":true,"page":"Files","mixed_port":8888,"fallback":true,
            "startup_proxy":false,"auto_update_check":false}
    });
    std::fs::write(&path, old.to_string()).unwrap();
    let (tx, rx) = mpsc::channel();
    let (done, wait) = mpsc::channel();
    let svc = serve(
        dir.path().into(),
        dir.path().join("missing.exe"),
        move |s| tx.send(s).unwrap(),
        |_| {},
        |_| {},
        |_| {},
        move || done.send(()).unwrap(),
    );
    let status = rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(status.yaml, "remote");
    assert_eq!(status.library.cards.len(), 2);
    assert!(status.library.cards[1].active);
    assert_eq!(status.library.cards[1].interval, Some(60));
    assert_eq!(status.library.cards[1].routes.apps["demo.exe"], "DIRECT");
    assert!(status.prefs.startup_running && !status.prefs.startup_tun);
    assert_eq!(status.prefs.mixed_port.unwrap().get(), 8888);
    svc.send(Message::Set(Change::Theme(Some(false)))).unwrap();
    svc.send(Message::Quit).unwrap();
    wait.recv_timeout(Duration::from_secs(5)).unwrap();
    let mut files: Files = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(files.yaml, cached);
    assert!(
        files
            .profiles
            .remember(crate::proxy::Request::Select("Pick".into(), "A".into()))
    );
    persist(&path, &files).unwrap();
    let saved: serde_json::Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    let items = &saved["profiles"]["items"];
    assert_eq!(items[1]["choices"]["pinned"]["Pick"], "A");
    for i in 0..2 {
        if cfg!(windows) && i == 1 {
            assert!(
                items[i]["source"]["Remote"]
                    .as_str()
                    .unwrap()
                    .starts_with("dpapi:v1:")
            );
            assert_eq!(
                files.profiles.link(2).as_deref(),
                Some("https://example.invalid/sub")
            );
        } else {
            assert_eq!(items[i]["source"], old["profiles"]["items"][i]["source"]);
        }
        assert_eq!(items[i]["path"], old["profiles"]["items"][i]["path"]);
    }
}

#[test]
fn settings_survive_service_restart() {
    let dir = tempfile::tempdir().unwrap();
    let open = || {
        let (tx, rx) = mpsc::channel();
        let service = start(
            dir.path().into(),
            move |s| tx.send(s).unwrap(),
            |_| {},
            |_| {},
            |_| {},
            || {},
        );
        (service, rx)
    };
    let (tx, rx) = open();
    let mut expected = rx.recv().unwrap().prefs;
    for change in [
        Change::Theme(Some(true)),
        Change::Open(crate::preferences::Page::Files),
        Change::MixedPort(std::num::NonZeroU16::new(8001)),
        Change::Fallback(false),
        Change::StartupProxy(false),
        Change::AutoUpdateCheck(false),
        Change::SettingsCards(true),
        Change::SettingsOpen(1 << 3),
    ] {
        expected.apply(change);
        tx.send(Message::Set(change)).unwrap();
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(2)).unwrap().prefs,
            expected
        );
    }
    tx.send(Message::Quit).unwrap();
    let (tx, rx) = open();
    assert_eq!(rx.recv().unwrap().prefs, expected);
    tx.send(Message::Quit).unwrap();
}
#[test]
fn reset_clears_choices_and_custom_dns() {
    let dir = tempfile::tempdir().unwrap();
    let (tx, rx) = mpsc::channel();
    let service = start(
        dir.path().into(),
        move |s| tx.send(s).unwrap(),
        |_| {},
        |_| {},
        |_| {},
        || {},
    );
    let next = || rx.recv_timeout(Duration::from_secs(2)).unwrap();
    let initial = next().prefs;
    for change in [
        Change::Theme(Some(true)),
        Change::SilentStart(true),
        Change::Ipv6(false),
        Change::SettingsCards(true),
        Change::SettingsOpen(1 << 4),
    ] {
        service.send(Message::Set(change)).unwrap();
        next();
    }
    let dns = crate::dns::Settings {
        custom: true,
        nameserver: vec!["192.0.2.53".into()],
        ..Default::default()
    };
    service.send(Message::Dns(dns.clone())).unwrap();
    assert_eq!(next().dns, dns);
    assert!(saved_prefs(dir.path()).unwrap().silent_start);
    service.send(Message::Set(Change::Reset)).unwrap();
    let reset = next();
    assert_eq!(reset.prefs, initial);
    assert_eq!(reset.dns, crate::dns::Settings::default());
    assert_eq!(saved_prefs(dir.path()).unwrap(), initial);
    service.send(Message::Quit).unwrap();
}
#[test]
fn dns_mode_applies_secure_flag_and_payload_atomically() {
    let dir = tempfile::tempdir().unwrap();
    let (tx, rx) = mpsc::channel();
    let service = start(
        dir.path().into(),
        move |s| tx.send(s).unwrap(),
        |_| {},
        |_| {},
        |_| {},
        || {},
    );
    let next = || rx.recv_timeout(Duration::from_secs(2)).unwrap();
    next();
    let payload = crate::dns::Settings {
        custom: true,
        nameserver: vec!["192.0.2.53".into()],
        ..Default::default()
    };
    service
        .send(Message::DnsMode(true, {
            let mut kept = payload.clone();
            kept.custom = false;
            kept
        }))
        .unwrap();
    let encrypted = next();
    assert!(encrypted.prefs.secure_dns);
    assert!(!encrypted.dns.custom);
    assert_eq!(encrypted.dns.nameserver, payload.nameserver);
    service
        .send(Message::DnsMode(false, payload.clone()))
        .unwrap();
    let custom = next();
    assert!(!custom.prefs.secure_dns);
    assert_eq!(custom.dns, payload);
    let invalid = crate::dns::Settings {
        custom: true,
        nameserver: vec!["not a server".into()],
        ..Default::default()
    };
    service.send(Message::DnsMode(true, invalid)).unwrap();
    let rejected = next();
    assert_eq!(rejected.dns, payload);
    assert!(!rejected.prefs.secure_dns);
    service.send(Message::Quit).unwrap();
}
#[test]
fn mobile_dns_mode_rechecks_the_queue_and_preserves_state_after_failed_write() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("files.json");
    let (tx, rx) = mpsc::channel();
    let service = start(
        dir.path().into(),
        move |s| tx.send(s).unwrap(),
        |_| {},
        |_| {},
        |_| {},
        || {},
    );
    let next = || rx.recv_timeout(Duration::from_secs(5)).unwrap();
    let form = next();
    let before = form.dns.revision(form.prefs.secure_dns);
    let edit = || Message::MobileDnsMode(before, !form.prefs.secure_dns, form.dns.clone());
    service.send(edit()).unwrap();
    let saved = next();
    assert_eq!(saved.prefs.secure_dns, !form.prefs.secure_dns);
    assert_eq!(saved.dns, form.dns);
    let after = saved.dns.revision(saved.prefs.secure_dns);
    assert_ne!(before, after);
    let custom = crate::dns::Settings {
        custom: true,
        nameserver: vec!["192.0.2.53".into()],
        ..Default::default()
    };
    service
        .send(Message::MobileDnsMode(before, false, custom.clone()))
        .unwrap();
    let stale = next();
    assert_eq!(stale.notice_success, Some(false));
    assert_eq!(stale.prefs.secure_dns, saved.prefs.secure_dns);
    assert_eq!(stale.dns, form.dns);
    let previous = std::fs::read(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    std::fs::create_dir(&path).unwrap();
    service
        .send(Message::MobileDnsMode(after, false, custom.clone()))
        .unwrap();
    let failed = next();
    assert!(failed.save_failed);
    assert_eq!(failed.dns, saved.dns);
    assert_eq!(failed.prefs.secure_dns, saved.prefs.secure_dns);
    std::fs::remove_dir(&path).unwrap();
    std::fs::write(&path, previous).unwrap();
    service
        .send(Message::MobileDnsMode(after, false, custom.clone()))
        .unwrap();
    let retried = next();
    assert!(!retried.save_failed && !retried.prefs.secure_dns);
    assert_eq!(retried.dns, custom);
    let restored = load_files(&path).0;
    assert!(!restored.prefs.secure_dns);
    assert_eq!(restored.dns, custom);
    service.send(Message::Quit).unwrap();
}
#[test]
fn bypass_list_is_validated_and_kept_across_restarts() {
    let dir = tempfile::tempdir().unwrap();
    let launch = || {
        let (tx, rx) = mpsc::channel();
        let service = start(
            dir.path().into(),
            move |s| tx.send(s).unwrap(),
            |_| {},
            |_| {},
            |_| {},
            || {},
        );
        (service, rx)
    };
    let until = |rx: &mpsc::Receiver<Status>, ok: &dyn Fn(&Status) -> bool| loop {
        let s = rx.recv_timeout(Duration::from_secs(2)).unwrap();
        if ok(&s) {
            break s;
        }
    };
    let (service, rx) = launch();
    let list = vec!["*.corp.example".to_string(), "10.0.0.0/8".to_string()];
    service.send(Message::Bypass(list.clone())).unwrap();
    let saved = until(&rx, &|s| !s.bypass.is_empty());
    assert_eq!(saved.bypass, list);
    assert_eq!(saved.network_error, None);
    service.send(Message::Bypass(vec!["a'b".into()])).unwrap();
    let rejected = until(&rx, &|s| s.network_error.is_some());
    assert_eq!(rejected.bypass, list);
    assert_eq!(
        rejected.network_error.as_deref(),
        Some(t().settings.network.bypass_invalid)
    );
    service.send(Message::Quit).unwrap();
    drop(rx);
    let (service, rx) = launch();
    assert_eq!(
        rx.recv_timeout(Duration::from_secs(2)).unwrap().bypass,
        list
    );
    service.send(Message::Quit).unwrap();
}
#[test]
fn reject_missing_and_replaced_core() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("concord");
    assert_eq!(verify_core(&path), Err(t().service.core_missing));
    std::fs::write(&path, b"unexpected executable").unwrap();
    assert_eq!(verify_core(&path), Err(t().service.core_mismatch));
}

#[test]
#[ignore = "requires the packaged core"]
fn live_port_change_and_rollback() {
    use std::net::{TcpListener, TcpStream};
    use std::num::NonZeroU16;
    let dir = tempfile::tempdir().unwrap();
    let bind = || TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let busy = bind();
    let old = bind();
    let new = bind();
    let port = |s: &TcpListener| s.local_addr().unwrap().port();
    let first = port(&old);
    let second = port(&new);
    let files = Files {
        yaml: dir.path().join("test.yaml"),
        prefs: Preferences {
            mixed_port: NonZeroU16::new(first),
            startup_proxy: false,
            fallback: false,
            ..Default::default()
        },
        ..Default::default()
    };
    std::fs::write(&files.yaml, "mode: direct\nrules: ['MATCH,DIRECT']\n").unwrap();
    let path = dir.path().join("files.json");
    persist(&path, &files).unwrap();
    let (tx, rx) = mpsc::channel();
    let (done, wait) = mpsc::channel();
    let service = serve(
        dir.path().into(),
        std::env::var_os("CLASHLITE_TEST_EXE").unwrap().into(),
        move |s| {
            let _ = tx.send(s);
        },
        |_| {},
        |_| {},
        |_| {},
        move || done.send(()).unwrap(),
    );
    let recv = || rx.recv_timeout(Duration::from_secs(25)).unwrap();
    let change = |msg| {
        service.send(msg).unwrap();
        while recv().phase != Phase::Starting {}
        let result = recv();
        assert_eq!(result.phase, Phase::Running, "{:?}", result.error);
        result
    };
    assert_eq!(recv().phase, Phase::Idle);
    drop(old);
    let started = change(Message::Run(Action::Startup));
    assert_eq!(started.network, Mode::Local);
    assert!(started.network_error.is_none());
    assert!(started.endpoint.ends_with(&format!(":{first}")));
    drop(new);
    let updated = change(Message::Set(Change::MixedPort(NonZeroU16::new(second))));
    assert!(updated.endpoint.ends_with(&format!(":{second}")));
    assert!(TcpStream::connect(("127.0.0.1", second)).is_ok());
    let restored = change(Message::Set(Change::MixedPort(NonZeroU16::new(port(
        &busy,
    )))));
    assert!(restored.error.is_some());
    assert_eq!(updated.endpoint, restored.endpoint);
    let saved: Files = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    assert_eq!(saved.prefs, updated.prefs);
    service.send(Message::Quit).unwrap();
    wait.recv_timeout(Duration::from_secs(5)).unwrap();
}

#[test]
#[ignore = "requires the packaged core"]
fn live_route_restart_and_quit() {
    use std::net::{TcpListener, TcpStream};
    let dir = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let files = Files {
        yaml: dir.path().join("sample.yaml"),
        prefs: Preferences {
            startup_proxy: false,
            auto_update_check: false,
            mixed_port: std::num::NonZeroU16::new(port),
            fallback: false,
            ..Default::default()
        },
        ..Default::default()
    };
    let yaml = "mode: rule\nrules: ['MATCH,DIRECT']\n";
    std::fs::write(&files.yaml, yaml).unwrap();
    let path = dir.path().join("files.json");
    persist(&path, &files).unwrap();
    let (tx, rx) = mpsc::channel();
    let (done, wait) = mpsc::channel();
    let svc = serve(
        dir.path().into(),
        std::env::var_os("CLASHLITE_TEST_EXE").unwrap().into(),
        move |s| {
            let _ = tx.send(s);
        },
        |_| {},
        |_| {},
        |_| {},
        move || done.send(()).unwrap(),
    );
    let recv = || rx.recv_timeout(Duration::from_secs(20)).unwrap();
    assert_eq!(recv().phase, Phase::Idle);
    drop(listener);
    svc.send(Message::Run(Action::Start)).unwrap();
    assert_eq!(recv().phase, Phase::Starting);
    let started = recv();
    assert_eq!(started.phase, Phase::Running, "{:?}", started.error);
    svc.send(Message::Subscription(Operation::Route {
        id: 1,
        process: "demo.exe".into(),
        target: Some("DIRECT".into()),
    }))
    .unwrap();
    let until = std::time::Instant::now() + Duration::from_secs(30);
    let mut restarting = false;
    loop {
        let status = rx
            .recv_timeout(until.saturating_duration_since(std::time::Instant::now()))
            .unwrap();
        restarting |= status.phase == Phase::Starting;
        if let Some(result) = status.library.result {
            result.unwrap();
            assert!(restarting);
            assert_eq!(status.phase, Phase::Running);
            assert_eq!(status.mode, started.mode);
            assert_eq!(status.network, Mode::Local);
            assert_eq!(status.http_port, Some(port));
            break;
        }
    }
    let saved: Files = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    assert_eq!(saved.profiles.routes().unwrap().apps["demo.exe"], "DIRECT");
    assert_eq!(std::fs::read_to_string(files.yaml).unwrap(), yaml);
    assert!(TcpStream::connect(("127.0.0.1", port)).is_ok());
    svc.send(Message::Quit).unwrap();
    wait.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(TcpStream::connect(("127.0.0.1", port)).is_err());
}

#[test]
#[ignore = "requires the packaged core"]
fn packaged_core_matches_pin() {
    let path = PathBuf::from(std::env::var_os("CLASHLITE_TEST_EXE").unwrap());
    verify_core(&path).unwrap();
    let status = Status::idle(&Files {
        exe: path,
        ..Default::default()
    });
    assert!(status.available);
    assert_eq!(status.version, env!("CONCORD_VERSION"));
}

#[test]
#[ignore = "requires packaged Concord; kills only the core started in its own temporary folder"]
fn live_crashed_core_restarts() {
    check_core_crash(true, false);
}

#[test]
#[ignore = "requires packaged Concord; exercises the full 1, 5, 15 second backoff"]
fn live_restart_limit_and_manual_retry() {
    check_core_crash(true, true);
}

#[test]
#[ignore = "requires packaged Concord; kills only the temporary test core"]
fn live_crashed_core_respects_disabled_restart() {
    check_core_crash(false, false);
}

fn check_core_crash(auto_restart: bool, exhaust: bool) {
    use std::net::{TcpListener, TcpStream};
    let dir = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let files = Files {
        yaml: dir.path().join("sample.yaml"),
        prefs: Preferences {
            startup_proxy: false,
            auto_restart,
            geo_days: 0,
            auto_update_check: false,
            mixed_port: std::num::NonZeroU16::new(port),
            fallback: false,
            ..Default::default()
        },
        ..Default::default()
    };
    std::fs::write(&files.yaml, "mode: rule\nrules: ['MATCH,DIRECT']\n").unwrap();
    persist(&dir.path().join("files.json"), &files).unwrap();
    let (tx, rx) = mpsc::channel();
    let (done, wait) = mpsc::channel();
    let svc = serve(
        dir.path().into(),
        std::env::var_os("CLASHLITE_TEST_EXE").unwrap().into(),
        move |s| {
            let _ = tx.send(s);
        },
        |_| {},
        |_| {},
        |_| {},
        move || done.send(()).unwrap(),
    );
    let recv = || rx.recv_timeout(Duration::from_secs(20)).unwrap();
    assert_eq!(recv().phase, Phase::Idle);
    drop(listener);
    svc.send(Message::Run(Action::Start)).unwrap();
    let mut status = recv();
    while status.phase != Phase::Running {
        status = recv();
    }
    // Embedded macOS sessions don't expose the working directory in argv.
    svc.send(Message::CrashTestCore).unwrap();
    if !auto_restart {
        while recv().phase != Phase::Idle {}
        // Watch past the first retry deadline without relying on a new status event.
        let end = std::time::Instant::now() + Duration::from_secs(3);
        while let Ok(s) = rx.recv_timeout(end.saturating_duration_since(std::time::Instant::now()))
        {
            assert_eq!(s.phase, Phase::Idle);
        }
        assert!(TcpStream::connect(("127.0.0.1", port)).is_err());
        svc.send(Message::Quit).unwrap();
        wait.recv_timeout(Duration::from_secs(5)).unwrap();
        return;
    }
    let until = std::time::Instant::now() + Duration::from_secs(30);
    let (mut noticed, mut restarted) = (false, false);
    while std::time::Instant::now() < until {
        let s = recv();
        noticed |= s.phase == Phase::Idle && s.error.is_some();
        if noticed && s.phase == Phase::Running {
            assert_eq!(s.http_port, Some(port));
            restarted = true;
            break;
        }
    }
    assert!(noticed && restarted);
    if exhaust {
        for attempt in 2..=4 {
            svc.send(Message::CrashTestCore).unwrap();
            let mut idle = recv();
            while idle.phase != Phase::Idle {
                idle = recv();
            }
            assert_eq!(idle.restart_exhausted, attempt == 4);
            if idle.restart_exhausted {
                assert_eq!(idle.error.as_deref(), Some(t().service.restart_exhausted));
                svc.send(Message::Run(Action::Start)).unwrap();
            }
            let mut running = recv();
            while running.phase != Phase::Running {
                running = recv();
            }
            assert!(!running.restart_exhausted);
            assert_eq!(running.http_port, Some(port));
        }
    }
    assert!(TcpStream::connect(("127.0.0.1", port)).is_ok());
    svc.send(Message::Quit).unwrap();
    wait.recv_timeout(Duration::from_secs(5)).unwrap();
}

#[test]
fn startup_logs_include_version_mode_profile_and_endpoints_without_secrets() {
    let entries = format_startup_logs(
        "v0.1.1+3",
        "rule",
        Some("Demo"),
        "127.0.0.1:7897",
        "127.0.0.1:9090".parse().unwrap(),
        false,
    );
    assert_eq!(entries.len(), 3);
    assert_eq!(entries[0].level, crate::logs::Level::Info);
    assert!(entries[0].text.contains("Concord v0.1.1+3 started"));
    assert!(entries[0].text.contains("mode=rule"));
    assert!(entries[0].text.contains("profile=Demo"));
    assert!(entries[0].text.contains("tun=off"));
    assert_eq!(entries[1].level, crate::logs::Level::Info);
    assert!(entries[1].text.contains("127.0.0.1:7897"));
    assert!(entries[1].text.contains("api=127.0.0.1:9090"));
    assert_eq!(entries[2].level, crate::logs::Level::Debug);
}

#[test]
fn a_removed_card_is_put_back_through_the_service_and_keeps_its_files() {
    use crate::subscriptions::Source;
    let dir = tempfile::tempdir().unwrap();
    let cache = dir.path().join("profiles");
    std::fs::create_dir_all(&cache).unwrap();
    for (id, body) in [(1u64, "rules: ['MATCH,DIRECT']\n"), (2, "mode: direct\n")] {
        std::fs::write(cache.join(format!("profile-{id}.yaml")), body).unwrap();
    }
    let card = |id: u64, name: &str| {
        let path = cache.join(format!("profile-{id}.yaml"));
        serde_json::json!({
            "id": id,
            "name": name,
            "source": serde_json::to_value(Source::Local(path.clone())).unwrap(),
            "path": path,
            "updated": 1,
        })
    };
    let mut files = Files::default();
    files.prefs.auto_update_check = false;
    files.prefs.startup_proxy = false;
    files.prefs.startup_running = false;
    let mut value = serde_json::to_value(&files).unwrap();
    value["profiles"] =
        serde_json::json!({ "items": [card(1, "one"), card(2, "two")], "active": 1 });
    std::fs::write(dir.path().join("files.json"), value.to_string()).unwrap();
    let (tx, rx) = mpsc::channel();
    let (done, wait) = mpsc::channel();
    let svc = serve(
        dir.path().into(),
        dir.path().join("missing.exe"),
        move |s| tx.send(s).unwrap(),
        |_| {},
        |_| {},
        |_| {},
        move || done.send(()).unwrap(),
    );
    let first = rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(first.library.cards.len(), 2);
    assert!(first.library.removed.is_none());
    // Waits for the operation to finish and leaves nothing queued for the next one.
    let settled = |rx: &mpsc::Receiver<Status>| loop {
        let s = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        if let (false, Some(result)) = (s.library.busy, s.library.result.clone()) {
            while rx.try_recv().is_ok() {}
            break (s, result);
        }
    };
    let names = |s: &Status| {
        s.library
            .cards
            .iter()
            .map(|c| (c.name.clone(), c.active))
            .collect::<Vec<_>>()
    };
    let kept = cache.join("profile-1.yaml");

    svc.send(Message::Subscription(Operation::Remove(1)))
        .unwrap();
    let (s, result) = settled(&rx);
    assert!(result.is_ok(), "{result:?}");
    assert_eq!(names(&s), [("two".to_owned(), true)]);
    assert_eq!(s.library.removed.as_deref(), Some("one"));
    let original_ticket = s.library.removal_ticket.unwrap();
    // The cache outlives the removal while it can be undone.
    assert!(kept.is_file());

    // The loop answers `ReadHistory` itself and reads a version on a thread.
    fn until<T>(rx: &async_channel::Receiver<T>) -> T {
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        loop {
            match rx.try_recv() {
                Ok(value) => break value,
                Err(async_channel::TryRecvError::Empty) => {
                    assert!(std::time::Instant::now() < deadline, "no reply");
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(async_channel::TryRecvError::Closed) => panic!("reply dropped"),
            }
        }
    }
    let (htx, hrx) = async_channel::bounded(1);
    svc.send(Message::ReadHistory(2, htx)).unwrap();
    assert!(until(&hrx).is_empty());
    let (vtx, vrx) = async_channel::bounded(1);
    svc.send(Message::ReadVersion {
        id: 2,
        version: "0".repeat(64),
        tx: vtx,
    })
    .unwrap();
    assert!(until(&vrx).is_err());

    svc.send(Message::Subscription(Operation::UndoRemove(
        s.library.removal_ticket.unwrap(),
    )))
    .unwrap();
    let (s, result) = settled(&rx);
    assert!(result.is_ok(), "{result:?}");
    assert_eq!(
        names(&s),
        [("one".to_owned(), true), ("two".to_owned(), false)]
    );
    assert!(s.library.removed.is_none());
    assert_eq!(s.yaml, "one");

    // Nothing is left to put back.
    svc.send(Message::Subscription(Operation::UndoRemove(
        original_ticket,
    )))
    .unwrap();
    let (s, result) = settled(&rx);
    assert_eq!(result.unwrap_err(), t().subscription.nothing_to_undo);
    assert_eq!(names(&s).len(), 2);

    // Closing the strip ends the undo and deletes the kept files.
    svc.send(Message::Subscription(Operation::Remove(1)))
        .unwrap();
    let (s, result) = settled(&rx);
    assert!(result.is_ok());
    assert_eq!(s.library.removed.as_deref(), Some("one"));
    assert!(kept.is_file());
    let again = s.library.removal_ticket.unwrap();
    assert_ne!(original_ticket, again);
    svc.send(Message::DismissRemoval(original_ticket)).unwrap();
    svc.send(Message::Subscription(Operation::UndoRemove(
        original_ticket,
    )))
    .unwrap();
    let (s, result) = settled(&rx);
    assert_eq!(result.unwrap_err(), t().subscription.nothing_to_undo);
    assert_eq!(s.library.removal_ticket, Some(again));
    assert!(kept.is_file());

    // A directory in place of the saved catalog deterministically refuses
    // the atomic replace, even on hosts that ignore read-only file attributes.
    let path = dir.path().join("files.json");
    let previous = dir.path().join("saved.json");
    std::fs::rename(&path, &previous).unwrap();
    std::fs::create_dir(&path).unwrap();
    svc.send(Message::DismissRemoval(again)).unwrap();
    let failed = rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(failed.save_failed);
    assert_eq!(failed.library.removal_ticket, Some(again));
    assert_eq!(failed.library.removed.as_deref(), Some("one"));
    assert!(kept.is_file());
    std::fs::remove_dir(&path).unwrap();
    std::fs::rename(&previous, &path).unwrap();
    svc.send(Message::DismissRemoval(again)).unwrap();
    let s = rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(s.library.removed.is_none());
    assert!(s.library.removal_ticket.is_none());
    assert!(!s.save_failed);
    assert!(!kept.exists());
    svc.send(Message::Quit).unwrap();
    wait.recv_timeout(Duration::from_secs(5)).unwrap();
    let saved: Files =
        serde_json::from_slice(&std::fs::read(dir.path().join("files.json")).unwrap()).unwrap();
    assert!(saved.profiles.removed_card().is_none());
}

/// An undo whose card cannot be read back answers with the reason and nothing else: the
/// strip, the card's cache and its kept versions all stay until the strip is closed.
#[test]
fn an_undo_that_cannot_read_the_card_back_deletes_nothing() {
    use crate::subscriptions::Source;
    let dir = tempfile::tempdir().unwrap();
    let cache = dir.path().join("profiles");
    std::fs::create_dir_all(&cache).unwrap();
    for (id, body) in [(1u64, "rules: ['MATCH,DIRECT']\n"), (2, "mode: direct\n")] {
        std::fs::write(cache.join(format!("profile-{id}.yaml")), body).unwrap();
    }
    let card = |id: u64, name: &str| {
        let path = cache.join(format!("profile-{id}.yaml"));
        serde_json::json!({
            "id": id,
            "name": name,
            "source": serde_json::to_value(Source::Local(path.clone())).unwrap(),
            "path": path,
            "updated": 1,
        })
    };
    let mut files = Files::default();
    files.prefs.auto_update_check = false;
    files.prefs.startup_proxy = false;
    files.prefs.startup_running = false;
    let mut value = serde_json::to_value(&files).unwrap();
    value["profiles"] =
        serde_json::json!({ "items": [card(1, "one"), card(2, "two")], "active": 1 });
    std::fs::write(dir.path().join("files.json"), value.to_string()).unwrap();
    let (tx, rx) = mpsc::channel();
    let (done, wait) = mpsc::channel();
    let svc = serve(
        dir.path().into(),
        dir.path().join("missing.exe"),
        move |s| tx.send(s).unwrap(),
        |_| {},
        |_| {},
        |_| {},
        move || done.send(()).unwrap(),
    );
    let first = rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(first.library.cards.len(), 2);
    let settled = |rx: &mpsc::Receiver<Status>| loop {
        let s = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        if let (false, Some(result)) = (s.library.busy, s.library.result.clone()) {
            while rx.try_recv().is_ok() {}
            break (s, result);
        }
    };
    let enabled = |s: &Status| {
        s.library
            .cards
            .iter()
            .filter(|c| c.active)
            .map(|c| c.name.clone())
            .collect::<Vec<_>>()
    };

    svc.send(Message::Subscription(Operation::Remove(1)))
        .unwrap();
    let (s, result) = settled(&rx);
    assert!(result.is_ok(), "{result:?}");
    assert_eq!(enabled(&s), ["two"]);
    assert_eq!(s.library.removed.as_deref(), Some("one"));
    let kept = cache.join("profile-1.yaml");
    let versions = dir.path().join("history").join("1");
    std::fs::create_dir_all(&versions).unwrap();
    std::fs::write(versions.join("kept.yaml"), "rules: ['MATCH,DIRECT']\n").unwrap();
    // Something outside the app spoiled the cache while the strip was showing.
    std::fs::write(&kept, [0xff, 0xfe, 0xfd]).unwrap();

    svc.send(Message::Subscription(Operation::UndoRemove(
        s.library.removal_ticket.unwrap(),
    )))
    .unwrap();
    let (s, result) = settled(&rx);
    assert_eq!(result.unwrap_err(), t().subscription.utf8);
    assert_eq!(enabled(&s), ["two"]);
    assert_eq!(s.library.removed.as_deref(), Some("one"));
    assert!(kept.is_file());
    assert!(versions.join("kept.yaml").is_file());

    // Closing the strip is the one deliberate end, and it still cleans up.
    svc.send(Message::DismissRemoval(s.library.removal_ticket.unwrap()))
        .unwrap();
    let s = rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(s.library.removed.is_none());
    assert!(s.library.removal_ticket.is_none());
    assert!(!s.save_failed);
    assert!(!kept.exists());
    assert!(!versions.exists());
    svc.send(Message::Quit).unwrap();
    wait.recv_timeout(Duration::from_secs(5)).unwrap();
}

#[test]
fn hidden_log_follow_uses_warning_and_visible_uses_debug() {
    assert_eq!(log_follow_level(true), crate::logs::Level::Debug);
    assert_eq!(log_follow_level(false), crate::logs::Level::Warning);
}
