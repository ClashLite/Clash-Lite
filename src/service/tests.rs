use super::*;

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
    let (tx, rx) = mpsc::channel();
    let mut slot = Some((1u64, rx));
    tx.send(Err("old-kernel-error".into())).unwrap();
    // Kernel switched to epoch 2 before the old delay worker completed.
    assert_eq!(take_completed_delay(&mut slot, 2), None);
    assert!(slot.is_none());

    // Same-epoch result is delivered cleanly.
    let (tx, rx) = mpsc::channel();
    let mut slot = Some((2u64, rx));
    tx.send(Ok(())).unwrap();
    assert_eq!(take_completed_delay(&mut slot, 2), Some(Ok(())));
    assert!(slot.is_none());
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
