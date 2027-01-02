use super::*;
use std::cell::RefCell;
struct Fake(RefCell<Settings>, RefCell<Vec<bool>>, bool);
impl Fake {
    fn write(&self, value: &Settings) -> Result<()> {
        self.replace(value, value)
    }
}
impl Backend for Fake {
    fn read(&self) -> Result<Settings> {
        Ok(self.0.borrow().clone())
    }
    fn replace(&self, _old: &Settings, value: &Settings) -> Result<()> {
        self.0.replace(value.clone());
        Ok(())
    }
    fn tun(&self, enable: bool) -> Result<()> {
        self.1.borrow_mut().push(enable);
        if enable && self.2 {
            Err("test")
        } else {
            Ok(())
        }
    }
    fn elevated(&self) -> bool {
        true
    }
}
/// A desktop that keeps its own exception list next to the proxy.
struct Listed(Fake, RefCell<Exceptions>, bool);
impl Backend for Listed {
    fn read(&self) -> Result<Settings> {
        self.0.read()
    }
    fn replace(&self, old: &Settings, value: &Settings) -> Result<()> {
        self.0.replace(old, value)
    }
    fn tun(&self, enable: bool) -> Result<()> {
        self.0.tun(enable)
    }
    fn elevated(&self) -> bool {
        true
    }
    fn exceptions(&self) -> Result<Option<Exceptions>> {
        Ok(Some(self.1.borrow().clone()))
    }
    fn set_exceptions(&self, value: &Exceptions) -> Result<()> {
        if self.2 {
            return Err("test");
        }
        self.1.replace(value.clone());
        Ok(())
    }
}
fn direct() -> Settings {
    Settings {
        #[cfg(target_os = "macos")]
        services: None,
        #[cfg(target_os = "linux")]
        gnome: None,
        #[cfg(target_os = "linux")]
        kde: None,
        flags: 1,
        server: vec![],
        bypass: vec![],
    }
}
#[cfg(any(windows, target_os = "linux"))]
#[test]
fn diagnostic_proxy_requires_a_matching_active_session() {
    let state = Settings::local(12345);
    for (mode, port, owner) in [
        (Mode::System, Some(12345), ProxyOwner::Ours),
        (Mode::System, Some(12346), ProxyOwner::External),
        (Mode::System, None, ProxyOwner::External),
        (Mode::Local, Some(12345), ProxyOwner::External),
    ] {
        let proxy = state.diagnostic_status(mode, port);
        assert_eq!(proxy.owner, owner);
        assert!(proxy.endpoints.is_empty());
    }
    let mut disabled = state;
    disabled.flags = 1;
    assert!(!disabled.diagnostic_status(Mode::System, Some(12345)).active);
    disabled.flags = 9;
    assert!(!disabled.diagnostic_status(Mode::Local, None).active);
    disabled.flags = 5;
    assert_eq!(
        disabled.diagnostic_status(Mode::System, Some(12345)).owner,
        ProxyOwner::External
    );
}

#[test]
fn controlled_constructors_are_consistent_and_keep_new_json_format() {
    let cases = [
        (
            SystemProxy::none(),
            r#"{"active":false,"managed_by_us":false,"owner":"None","endpoints":[],"automatic":false,"incomplete":false}"#,
        ),
        (
            SystemProxy::ours(vec!["127.0.0.1:7890".into()], false),
            r#"{"active":true,"managed_by_us":true,"owner":"Ours","endpoints":["127.0.0.1:7890"],"automatic":false,"incomplete":false}"#,
        ),
        (
            SystemProxy::ours(vec!["127.0.0.1:7890".into()], true),
            r#"{"active":true,"managed_by_us":true,"owner":"Ours","endpoints":["127.0.0.1:7890"],"automatic":false,"incomplete":true}"#,
        ),
        (
            SystemProxy::external(vec!["10.0.0.1:8080".into()], true, false),
            r#"{"active":true,"managed_by_us":false,"owner":"External","endpoints":["10.0.0.1:8080"],"automatic":true,"incomplete":false}"#,
        ),
        (
            SystemProxy::unknown(true, vec!["127.0.0.1:7890".into()], false, true),
            r#"{"active":true,"managed_by_us":false,"owner":"Unknown","endpoints":["127.0.0.1:7890"],"automatic":false,"incomplete":true}"#,
        ),
        (
            SystemProxy::unknown(false, Vec::new(), false, false),
            r#"{"active":false,"managed_by_us":false,"owner":"Unknown","endpoints":[],"automatic":false,"incomplete":false}"#,
        ),
    ];
    for (proxy, json) in cases {
        assert!(proxy.is_consistent(), "{proxy:?}");
        assert_eq!(serde_json::to_string(&proxy).unwrap(), json);
        assert_eq!(serde_json::from_str::<SystemProxy>(json).unwrap(), proxy);
    }
    assert_eq!(SystemProxy::none(), SystemProxy::default());
}

#[test]
fn contradictory_hand_built_states_are_detected() {
    let endpoint = || vec!["127.0.0.1:7890".to_string()];
    let cases = [
        // Ours but neither active nor managed.
        SystemProxy {
            owner: ProxyOwner::Ours,
            ..Default::default()
        },
        // Ours claimed without `managed_by_us` (pre-constructor fixtures).
        SystemProxy {
            active: true,
            owner: ProxyOwner::Ours,
            endpoints: endpoint(),
            ..Default::default()
        },
        // Managed without claiming Ours.
        SystemProxy {
            active: true,
            managed_by_us: true,
            owner: ProxyOwner::External,
            ..Default::default()
        },
        // Active but owner says None.
        SystemProxy {
            active: true,
            ..Default::default()
        },
        // Inactive external proxy.
        SystemProxy {
            owner: ProxyOwner::External,
            ..Default::default()
        },
        // Automatic mode implies active.
        SystemProxy {
            owner: ProxyOwner::External,
            automatic: true,
            ..Default::default()
        },
        // Our takeover is manual, never automatic.
        SystemProxy {
            active: true,
            managed_by_us: true,
            owner: ProxyOwner::Ours,
            automatic: true,
            ..Default::default()
        },
        // Incomplete entry and listed endpoints imply active.
        SystemProxy {
            owner: ProxyOwner::Unknown,
            incomplete: true,
            ..Default::default()
        },
        SystemProxy {
            endpoints: endpoint(),
            ..Default::default()
        },
    ];
    for proxy in cases {
        assert!(!proxy.is_consistent(), "{proxy:?}");
    }
}

#[test]
fn old_json_missing_owner_or_fields_still_deserializes() {
    // Empty object: every field keeps its default.
    assert_eq!(
        serde_json::from_str::<SystemProxy>("{}").unwrap(),
        SystemProxy::none()
    );
    // Pre-owner format: known fields survive; the missing owner defaults
    // to None, which `is_consistent` flags instead of silently trusting.
    let legacy = serde_json::from_str::<SystemProxy>(
        r#"{"active":true,"managed_by_us":true,"endpoints":["127.0.0.1:7890"]}"#,
    )
    .unwrap();
    assert!(legacy.active && legacy.managed_by_us);
    assert_eq!(legacy.owner, ProxyOwner::None);
    assert_eq!(legacy.endpoints, ["127.0.0.1:7890"]);
    assert!(!legacy.automatic && !legacy.incomplete);
    assert!(!legacy.is_consistent());
    // Partial new format upgrades to exactly the new serialized form.
    let partial = serde_json::from_str::<SystemProxy>(
        r#"{"active":true,"owner":"Ours","managed_by_us":true,"endpoints":["127.0.0.1:7890"]}"#,
    )
    .unwrap();
    assert_eq!(
        partial,
        SystemProxy::ours(vec!["127.0.0.1:7890".into()], false)
    );
    assert!(partial.is_consistent());
    assert_eq!(
        serde_json::to_string(&partial).unwrap(),
        r#"{"active":true,"managed_by_us":true,"owner":"Ours","endpoints":["127.0.0.1:7890"],"automatic":false,"incomplete":false}"#
    );
    let external = serde_json::from_str::<SystemProxy>(
        r#"{"active":true,"owner":"External","automatic":true}"#,
    )
    .unwrap();
    assert_eq!(external, SystemProxy::external(Vec::new(), true, false));
    assert!(external.is_consistent());
    let unknown = serde_json::from_str::<SystemProxy>(r#"{"owner":"Unknown"}"#).unwrap();
    assert_eq!(
        unknown,
        SystemProxy::unknown(false, Vec::new(), false, false)
    );
    assert!(unknown.is_consistent());
}

fn hosts(list: &[&str]) -> Vec<String> {
    list.iter().map(|h| h.to_string()).collect()
}
#[test]
fn bypass_input_splits_dedupes_and_rejects_unsafe_text() {
    assert_eq!(parse_bypass(" \n"), Ok(vec![]));
    assert_eq!(
        parse_bypass("*.corp.example, 192.168.*;10.0.0.0/8\t[fd00::1]  *.CORP.example"),
        Ok(hosts(&[
            "*.corp.example",
            "192.168.*",
            "10.0.0.0/8",
            "[fd00::1]"
        ]))
    );
    for bad in ["a'b", "<local>", "a\"b", "host@x", &"a".repeat(254)] {
        assert!(parse_bypass(bad).is_err(), "{bad}");
    }
    let many: Vec<_> = (0..65).map(|i| format!("h{i}")).collect();
    assert!(parse_bypass(&many.join(",")).is_err());
    assert_eq!(parse_bypass(&many[..64].join(",")).map(|l| l.len()), Ok(64));
}
#[test]
fn desktop_exceptions_append_only_missing_hosts() {
    let extra = hosts(&["*.corp", "10.*"]);
    for empty in ["@as []", "[]"] {
        assert_eq!(
            Exceptions::Gnome(empty.into()).with_extra(&extra),
            Some(Exceptions::Gnome("['*.corp', '10.*']".into()))
        );
    }
    assert_eq!(
        Exceptions::Gnome("['localhost', '10.*']".into()).with_extra(&extra),
        Some(Exceptions::Gnome("['localhost', '10.*', '*.corp']".into()))
    );
    assert_eq!(
        Exceptions::Gnome("['*.corp', '10.*']".into()).with_extra(&extra),
        None
    );
    assert_eq!(Exceptions::Gnome("garbage".into()).with_extra(&extra), None);
    assert_eq!(
        Exceptions::Kde(None).with_extra(&extra),
        Some(Exceptions::Kde(Some("*.corp,10.*".into())))
    );
    assert_eq!(
        Exceptions::Kde(Some("localhost, 10.*".into())).with_extra(&extra),
        Some(Exceptions::Kde(Some("localhost, 10.*,*.corp".into())))
    );
}
#[test]
fn older_backups_without_bypass_still_load() {
    let old = serde_json::json!({"before": direct(), "port": 7890});
    let backup: Backup = serde_json::from_value(old).unwrap();
    assert!(backup.extra.is_empty() && backup.exceptions.is_none());
    let text = serde_json::to_string(&backup).unwrap();
    assert!(!text.contains("extra") && !text.contains("exceptions"));
}
#[test]
fn bypass_extends_and_restores_the_desktop_list() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Session::new(dir.path());
    s.bypass = hosts(&["*.corp"]);
    let original = Exceptions::Kde(Some("localhost".into()));
    let b = Listed(
        Fake(RefCell::new(direct()), Default::default(), false),
        RefCell::new(original.clone()),
        false,
    );
    s.switch(&b, Mode::System, Some(7891)).unwrap();
    assert_eq!(
        *b.1.borrow(),
        Exceptions::Kde(Some("localhost,*.corp".into()))
    );
    assert!(b.read().unwrap().matches_with(7891, &s.bypass));
    s.switch(&b, Mode::Local, None).unwrap();
    assert_eq!(*b.1.borrow(), original);
    assert_eq!(b.read().unwrap(), direct());

    // An edit made while we owned the proxy is the user's and stays.
    s.switch(&b, Mode::System, Some(7891)).unwrap();
    let edited = Exceptions::Kde(Some("localhost,*.corp,*.lan".into()));
    b.1.replace(edited.clone());
    s.switch(&b, Mode::Local, None).unwrap();
    assert_eq!(*b.1.borrow(), edited);
}
#[test]
fn bypass_write_failure_hands_the_proxy_back() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Session::new(dir.path());
    s.bypass = hosts(&["*.corp"]);
    let original = Exceptions::Gnome("@as []".into());
    let b = Listed(
        Fake(RefCell::new(direct()), Default::default(), false),
        RefCell::new(original.clone()),
        true,
    );
    assert_eq!(
        s.switch(&b, Mode::System, Some(7891)),
        Err(crate::i18n::t().network.bypass_failed)
    );
    assert_eq!(s.mode, Mode::Local);
    assert_eq!(b.read().unwrap(), direct());
    assert_eq!(*b.1.borrow(), original);
}
#[test]
fn changing_bypass_retakes_an_owned_proxy() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Session::new(dir.path());
    let b = Listed(
        Fake(RefCell::new(direct()), Default::default(), false),
        RefCell::new(Exceptions::Kde(None)),
        false,
    );
    s.change_bypass(&b, Some(7891), hosts(&["*.a"])).unwrap();
    assert_eq!(*b.1.borrow(), Exceptions::Kde(None));
    s.switch(&b, Mode::System, Some(7891)).unwrap();
    assert_eq!(*b.1.borrow(), Exceptions::Kde(Some("*.a".into())));
    s.change_bypass(&b, Some(7891), hosts(&["*.b"])).unwrap();
    assert_eq!(s.mode, Mode::System);
    assert_eq!(*b.1.borrow(), Exceptions::Kde(Some("*.b".into())));
    assert!(b.read().unwrap().matches_with(7891, &s.bypass));
    s.change_bypass(&b, Some(7891), vec![]).unwrap();
    assert_eq!(*b.1.borrow(), Exceptions::Kde(None));
    assert_eq!(b.read().unwrap(), Settings::local(7891));
    s.switch(&b, Mode::Local, None).unwrap();
    assert_eq!(b.read().unwrap(), direct());
}
#[test]
fn windows_bypass_lives_in_the_owned_value() {
    let extra = hosts(&["*.corp", "10.*"]);
    let ours = Settings::local_with(7891, &extra);
    assert!(ours.matches_with(7891, &extra));
    if cfg!(windows) {
        assert_eq!(
            String::from_utf16(&ours.bypass).unwrap(),
            "localhost;127.*;[::1];*.corp;10.*;<local>"
        );
        assert!(!ours.matches_local(7891));
        let mut redundant = Settings::local(7891);
        redundant.bypass = "localhost;127.*;[::1];127.0.0.1;<local>"
            .encode_utf16()
            .collect();
        assert!(redundant.matches_local(7891));
        assert!(!redundant.matches_with(7891, &extra));
    } else {
        assert_eq!(ours, Settings::local(7891));
    }
}
#[cfg(target_os = "macos")]
#[test]
fn mac_service_backup_recovery() {
    // Read the system schema, but direct every write at the fake backend.
    assert!(macos::read().unwrap().services.is_some());
    let dir = tempfile::tempdir().unwrap();
    let before = Settings {
        flags: 1,
        server: vec![],
        bypass: vec![],
        services: Some(macos::Services::from([
            (
                "wifi".into(),
                serde_json::json!({"active":true,"HTTPProxy":"previous"}),
            ),
            (
                "ethernet".into(),
                serde_json::json!({"active":true,"HTTPSEnable":0}),
            ),
        ])),
    };
    let b = Fake(RefCell::new(before.clone()), Default::default(), false);
    let port = std::net::TcpListener::bind(("127.0.0.1", 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let mut s = Session::new(dir.path());
    s.switch(&b, Mode::System, Some(port)).unwrap();
    s.switch(&b, Mode::Local, None).unwrap();
    assert_eq!(b.read().unwrap(), before);
    s.switch(&b, Mode::System, Some(port)).unwrap();
    b.0.borrow_mut()
        .services
        .as_mut()
        .unwrap()
        .get_mut("wifi")
        .unwrap()["HTTPProxy"] = serde_json::json!("external");
    let mut cold = Session::new(dir.path());
    assert_eq!(cold.recover_orphan(&b), Err(externally_changed()));
    let after = b.read().unwrap().services.unwrap();
    assert_eq!(after["wifi"]["HTTPProxy"], "external");
    assert_eq!(after["ethernet"], before.services.unwrap()["ethernet"]);
    assert!(!cold.pending());
}

#[test]
fn write_counts_skip_noop_and_denied_authorization_rollbacks() {
    struct CountingBackend {
        state: RefCell<Settings>,
        writes: RefCell<usize>,
        fail_write: RefCell<Option<&'static str>>,
    }
    impl Backend for CountingBackend {
        fn read(&self) -> Result<Settings> {
            Ok(self.state.borrow().clone())
        }
        fn replace(&self, _old: &Settings, value: &Settings) -> Result<()> {
            *self.writes.borrow_mut() += 1;
            if let Some(err) = *self.fail_write.borrow() {
                return Err(err);
            }
            self.state.replace(value.clone());
            Ok(())
        }
        fn tun(&self, _enable: bool) -> Result<()> {
            Ok(())
        }
        fn elevated(&self) -> bool {
            true
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let before = Settings {
        #[cfg(target_os = "macos")]
        services: Some(macos::Services::from([(
            "wifi".into(),
            serde_json::json!({"active":true,"HTTPEnable":0}),
        )])),
        #[cfg(target_os = "linux")]
        gnome: None,
        #[cfg(target_os = "linux")]
        kde: None,
        flags: 1,
        server: vec![],
        bypass: vec![],
    };
    let b = CountingBackend {
        state: RefCell::new(before.clone()),
        writes: RefCell::new(0),
        fail_write: RefCell::new(Some("denied")),
    };
    let mut s = Session::new(dir.path());

    // Denied write: exactly 1 replace attempt, 0 rollback writes, original kept.
    assert_eq!(s.switch(&b, Mode::System, Some(17891)), Err("denied"));
    assert_eq!(*b.writes.borrow(), 1);
    assert_eq!(s.mode, Mode::Local);
    assert!(!s.pending());
    assert_eq!(b.read().unwrap(), before);

    // Toggle on/off three times: exactly 1 write per transition (6 total).
    *b.fail_write.borrow_mut() = None;
    *b.writes.borrow_mut() = 0;
    for _ in 0..3 {
        s.switch(&b, Mode::System, Some(17891)).unwrap();
        s.switch(&b, Mode::Local, None).unwrap();
    }
    assert_eq!(*b.writes.borrow(), 6);
    assert_eq!(b.read().unwrap(), before);

    // No-op restore when external app already overwrote settings: 0 writes.
    s.switch(&b, Mode::System, Some(17891)).unwrap();
    *b.writes.borrow_mut() = 0;
    #[cfg(target_os = "macos")]
    let mut external = before.clone();
    #[cfg(not(target_os = "macos"))]
    let external;
    #[cfg(target_os = "macos")]
    {
        external.services.as_mut().unwrap().get_mut("wifi").unwrap()["HTTPEnable"] =
            serde_json::json!(1);
        external.services.as_mut().unwrap().get_mut("wifi").unwrap()["HTTPProxy"] =
            serde_json::json!("127.0.0.1");
        external.services.as_mut().unwrap().get_mut("wifi").unwrap()["HTTPPort"] =
            serde_json::json!(9999);
        external.services.as_mut().unwrap().get_mut("wifi").unwrap()["HTTPSEnable"] =
            serde_json::json!(1);
        external.services.as_mut().unwrap().get_mut("wifi").unwrap()["HTTPSProxy"] =
            serde_json::json!("127.0.0.1");
        external.services.as_mut().unwrap().get_mut("wifi").unwrap()["HTTPSPort"] =
            serde_json::json!(9999);
    }
    #[cfg(not(target_os = "macos"))]
    {
        external = Settings::local(9999);
    }
    b.state.replace(external.clone());
    assert_eq!(s.switch(&b, Mode::Local, None), Err(externally_changed()));
    assert_eq!(*b.writes.borrow(), 0);
    assert_eq!(b.read().unwrap(), external);
}

#[test]
fn shutdown_requires_a_readable_backup_before_stopping_the_listener() {
    let dir = tempfile::tempdir().unwrap();
    let mut session = Session::new(dir.path());
    assert_eq!(session.prepare_shutdown(None), Ok(None));
    session.mode = Mode::System;
    std::fs::write(session.path(), b"{").unwrap();
    assert_eq!(session.prepare_shutdown(None), Err(io()));
    assert_eq!(session.mode, Mode::System);
    assert_eq!(std::fs::read(session.path()).unwrap(), b"{");
}
#[test]
fn failed_core_releases_only_a_session_owned_tunnel_once() {
    let dir = tempfile::tempdir().unwrap();
    let mut session = Session::new(dir.path());
    let mut releases = 0;
    session.mode = Mode::Tun;
    for _ in 0..2 {
        assert_eq!(
            session.core_failed_with(false, None, || {
                releases += 1;
                Ok(())
            }),
            None
        );
        assert_eq!(session.mode, Mode::Local);
    }
    assert_eq!(releases, 1);

    // A dead desktop engine needs no controller RPC. Android's service
    // owns its own interface and failures must reach the status snapshot.
    session.mode = Mode::Tun;
    assert_eq!(
        session.core_failed_with(true, None, || Err("release")),
        Some("release")
    );
    assert_eq!(session.mode, Mode::Local);
    #[cfg(not(target_os = "android"))]
    {
        session.mode = Mode::Tun;
        assert_eq!(session.core_failed(false, None), None);
        assert_eq!(session.mode, Mode::Local);
    }
}
#[test]
fn tun_only_shutdown_attempts_release_before_core_teardown() {
    let dir = tempfile::tempdir().unwrap();
    let mut session = Session::new(dir.path());
    session.mode = Mode::Tun;
    // Without a controller the attempt must return a warning, not silently skip TUN.
    assert_eq!(
        session.prepare_shutdown(None),
        Ok(Some(crate::i18n::t().network.not_running))
    );
}
#[test]
fn saved_modes_restore_then_release() {
    for mode in [Mode::Local, Mode::System, Mode::Tun, Mode::Both] {
        if mode.tun() && !tun_supported() {
            continue;
        }
        let dir = tempfile::tempdir().unwrap();
        let mut session = Session::new(dir.path());
        let before = Settings {
            #[cfg(target_os = "macos")]
            services: None,
            #[cfg(target_os = "linux")]
            gnome: None,
            #[cfg(target_os = "linux")]
            kde: None,
            flags: 1,
            server: vec![],
            bypass: vec![],
        };
        let backend = Fake(RefCell::new(before.clone()), Default::default(), false);
        let prefs = crate::preferences::Preferences {
            startup_proxy: mode.system(),
            startup_tun: mode.tun(),
            ..Default::default()
        };
        let loaded: crate::preferences::Preferences =
            serde_json::from_slice(&serde_json::to_vec(&prefs).unwrap()).unwrap();
        session
            .restore_mode(
                &backend,
                Some(17891),
                Mode::Local
                    .with_system(loaded.startup_proxy)
                    .with_tun(loaded.startup_tun),
            )
            .unwrap();
        assert_eq!(session.mode, mode);
        session.switch(&backend, Mode::Local, None).unwrap();
        assert_eq!(backend.read().unwrap(), before);
        assert_eq!(
            backend.1.borrow().as_slice(),
            if mode.tun() { &[true, false][..] } else { &[] }
        );
    }
}
#[cfg(windows)]
#[test]
fn windows_editions_respect_live_peers_and_retire_orphans() {
    let root = tempfile::tempdir().unwrap();
    let installed = root.path().join("app.clashlite.desktop/core");
    let dev = root.path().join(crate::DEV_DIR);
    for (here, peer) in [(&installed, &dev), (&dev, &installed)] {
        std::fs::create_dir_all(peer).unwrap();
        let s = Session::new(here);
        let mut other = Session::new(peer);
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let b = Fake(RefCell::new(direct()), Default::default(), false);
        other.enable_proxy(&b, port).unwrap();
        s.recover_peer(&b, root.path(), |_| false).unwrap();
        assert!(other.path().exists());
        assert_eq!(b.read().unwrap(), Settings::local(port));
        drop(listener);
        Session::new(root.path())
            .recover_peer(&b, root.path(), |_| true)
            .unwrap();
        assert!(other.path().exists());
        s.recover_peer(&b, root.path(), |_| true).unwrap();
        assert_eq!(b.read().unwrap(), direct());
        assert!(!other.path().exists());

        other = Session::new(peer);
        other.enable_proxy(&b, port).unwrap();
        let external = Settings {
            flags: 5,
            ..direct()
        };
        b.write(&external).unwrap();
        s.recover_peer(&b, root.path(), |_| true).unwrap();
        assert_eq!(b.read().unwrap(), external);
        assert!(!other.path().exists());
    }
}

#[cfg(windows)]
#[test]
fn windows_lock_releases_after_owner_exits() {
    let root = tempfile::tempdir().unwrap();
    let owner = windows::proxy_lock(root.path()).unwrap();
    let contender = std::fs::File::open(root.path().join("app.clashlite.proxy.lock")).unwrap();
    assert!(matches!(
        contender.try_lock(),
        Err(std::fs::TryLockError::WouldBlock)
    ));
    drop(owner);
    contender.try_lock().unwrap();
}

#[cfg(windows)]
#[test]
fn windows_shared_slot_blocks_nested_manual_takeover() {
    struct Shared<'a>(&'a Path, Fake);
    impl Backend for Shared<'_> {
        fn proxy_lock(&self) -> Result<Option<std::fs::File>> {
            windows::proxy_lock(self.0).map(Some)
        }
        fn read(&self) -> Result<Settings> {
            self.1.read()
        }
        fn replace(&self, old: &Settings, new: &Settings) -> Result<()> {
            self.1.replace(old, new)
        }
        fn elevated(&self) -> bool {
            false
        }
        fn tun(&self, _: bool) -> Result<()> {
            unreachable!()
        }
    }
    let root = tempfile::tempdir().unwrap();
    let peer = tempfile::tempdir().unwrap();
    let b = Shared(
        root.path(),
        Fake(RefCell::new(direct()), Default::default(), false),
    );
    let mut one = Session::new(root.path());
    let mut two = Session::new(peer.path());
    let first = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let second = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let p = first.local_addr().unwrap().port();
    let q = second.local_addr().unwrap().port();
    one.switch(&b, Mode::System, Some(p)).unwrap();
    assert!(two.switch(&b, Mode::System, Some(q)).is_err());
    assert!(!two.path().exists());
    assert_eq!(b.read().unwrap(), Settings::local(p));
    one.switch(&b, Mode::Local, None).unwrap();
    assert_eq!(b.read().unwrap(), direct());
    let pac = Settings {
        flags: 5,
        ..direct()
    };
    b.1.write(&pac).unwrap();
    assert!(two.switch(&b, Mode::System, Some(q)).is_err());
    assert_eq!(b.read().unwrap(), pac);
}

#[cfg(windows)]
#[test]
fn windows_stale_proxy_is_not_reinstalled() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Session::new(dir.path());
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let old = Settings::local(listener.local_addr().unwrap().port());
    let b = Fake(RefCell::new(old.clone()), Default::default(), false);
    let port = if old == Settings::local(17890) {
        17891
    } else {
        17890
    };
    assert!(s.auto_proxy(&b, Some(port)).is_err());
    assert_eq!(b.read().unwrap(), old);
    drop(listener);
    // Without a snapshot, even a dead loopback proxy can belong to another client.
    assert!(s.auto_proxy(&b, Some(port)).is_err());
    assert_eq!(b.read().unwrap(), old);
    let mut pac = old.clone();
    pac.flags |= 4;
    assert!(pac.local_endpoint().is_none());
    let mut external = old.clone();
    external.bypass.clear();
    assert!(external.local_endpoint().is_none());
    // Simulate a legacy snapshot created by a build allowing nested proxies.
    s.enable_proxy(&b, port).unwrap();
    s.switch(&b, Mode::Local, None).unwrap();
    assert_eq!(b.read().unwrap().flags, 1);
    assert!(!s.pending());
}

#[test]
fn automatic_proxy_preserves_existing_owners() {
    let dir = tempfile::tempdir().unwrap();
    let mut session = Session::new(dir.path());
    for flags in [3, 5, 11, 13, 1, 9] {
        let before = Settings {
            #[cfg(target_os = "macos")]
            services: None,
            #[cfg(target_os = "linux")]
            gnome: None,
            #[cfg(target_os = "linux")]
            kde: None,
            flags,
            server: vec![65],
            bypass: vec![],
        };
        let b = Fake(RefCell::new(before.clone()), Default::default(), false);
        let result = session.auto_proxy(&b, Some(17890));
        if flags == 1 || flags == 9 {
            assert!(result.is_ok());
            assert_eq!(b.read().unwrap(), Settings::local(17890));
            session.switch(&b, Mode::Local, None).unwrap();
        } else {
            assert!(result.is_err());
        }
        assert_eq!(b.read().unwrap(), before);
        assert!(!session.path().exists());
    }
}
#[test]
fn protected_failure_keeps_owned_proxy_until_explicit_release() {
    let dir = tempfile::tempdir().unwrap();
    let old = Settings {
        #[cfg(target_os = "macos")]
        services: None,
        #[cfg(target_os = "linux")]
        gnome: None,
        #[cfg(target_os = "linux")]
        kde: None,
        flags: 1,
        server: vec![],
        bypass: vec![],
    };
    let b = Fake(RefCell::new(old.clone()), Default::default(), true);
    let mut s = Session::new(dir.path());
    let addr = std::net::TcpListener::bind(("127.0.0.1", 0))
        .unwrap()
        .local_addr()
        .unwrap();
    s.switch(&b, Mode::System, Some(addr.port())).unwrap();
    assert!(s.core_failed(true, None).is_some());
    s.reserve_failed_port().unwrap();
    assert!(std::net::TcpListener::bind(addr).is_err());
    #[cfg(windows)]
    {
        let competing =
            socket2::Socket::new(socket2::Domain::IPV4, socket2::Type::STREAM, None).unwrap();
        competing.set_reuse_address(true).unwrap();
        assert!(competing.bind(&addr.into()).is_err());
    }
    assert!(
        std::net::TcpStream::connect_timeout(&addr, std::time::Duration::from_millis(200)).is_err()
    );
    s.preparing_restart();
    let other = std::net::TcpListener::bind(addr).unwrap();
    assert!(s.reserve_failed_port().is_err());
    drop(other);
    s.reserve_failed_port().unwrap();
    assert_eq!(b.read().unwrap(), Settings::local(addr.port()));
    assert!(s.mode.system() && s.path().exists());
    s.switch(&b, Mode::Local, None).unwrap();
    assert_eq!(b.read().unwrap(), old);
}
#[test]
fn failed_restart_retains_reused_proxy() {
    let dir = tempfile::tempdir().unwrap();
    let other = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = other.local_addr().unwrap().port();
    let mut s = Session::new(dir.path());
    let b = Fake(RefCell::new(Settings::local(1)), Default::default(), true);
    s.switch(&b, Mode::System, Some(port)).unwrap();
    let backup = serde_json::from_slice(&std::fs::read(s.path()).unwrap()).unwrap();
    assert_eq!(
        s.restore_after_failure(&b, &backup),
        Err(externally_changed())
    );
    assert_eq!(b.read().unwrap(), Settings::local(port));
    assert_eq!(s.mode, Mode::Local);
    assert!(!s.pending());
}
#[cfg(target_os = "macos")]
#[test]
fn listener_reservation_rebinds_time_wait_without_stealing_live_port() {
    use std::net::{TcpListener, TcpStream};
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let addr = listener.local_addr().unwrap();
    let client = TcpStream::connect(addr).unwrap();
    let (server, _) = listener.accept().unwrap();
    drop(listener);
    drop(server);
    std::thread::sleep(std::time::Duration::from_millis(100));
    drop(client);
    std::thread::sleep(std::time::Duration::from_millis(100));
    let plain = socket2::Socket::new(socket2::Domain::IPV4, socket2::Type::STREAM, None).unwrap();
    assert!(
        plain.bind(&addr.into()).is_err(),
        "setup must leave TIME_WAIT"
    );
    drop(plain);
    let probe = TcpStream::connect_timeout(&addr, std::time::Duration::from_millis(120));
    assert!(
        matches!(probe, Err(ref e) if e.kind() == std::io::ErrorKind::ConnectionRefused),
        "TIME_WAIT must refuse a connection: {probe:?}"
    );
    let held = reserve_local_listener(addr.port()).expect("our TIME_WAIT port is reusable");
    assert!(
        TcpListener::bind(addr).is_err(),
        "reservation must block a live competing bind"
    );
    drop(held);
}
#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
#[test]
fn guard_retries_transient_errors_without_overwriting_a_new_session() {
    struct Transient(Fake, std::cell::Cell<bool>);
    impl Backend for Transient {
        fn read(&self) -> Result<Settings> {
            self.0.read()
        }
        fn replace(&self, old: &Settings, value: &Settings) -> Result<()> {
            if self.1.replace(false) {
                return Err(io());
            }
            self.0.replace(old, value)
        }
        fn tun(&self, on: bool) -> Result<()> {
            self.0.tun(on)
        }
        fn elevated(&self) -> bool {
            true
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let mut guard = Session::new(dir.path());
    let b = Transient(
        Fake(RefCell::new(direct()), Default::default(), false),
        false.into(),
    );
    let port = std::net::TcpListener::bind(("127.0.0.1", 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    Session::new(dir.path())
        .switch(&b, Mode::System, Some(port))
        .unwrap();
    let data = std::fs::read(guard.path()).unwrap();
    let backup = || serde_json::from_slice(&data).unwrap();
    std::fs::write(guard.path(), b"new snapshot").unwrap();
    guard.recover_guard(&b, &data, backup());
    assert_eq!(b.read().unwrap(), Settings::local(port));
    std::fs::write(guard.path(), &data).unwrap();
    b.1.set(true);
    guard.recover_guard(&b, &data, backup());
    assert_eq!(b.read().unwrap(), direct());
    assert!(!guard.pending());
}

#[test]
fn system_restore_and_external_owner() {
    let dir = tempfile::tempdir().unwrap();
    let old = Settings {
        #[cfg(target_os = "macos")]
        services: None,
        #[cfg(target_os = "linux")]
        gnome: None,
        #[cfg(target_os = "linux")]
        kde: None,
        flags: 13,
        server: vec![65],
        bypass: vec![66],
    };
    let b = Fake(RefCell::new(old.clone()), Default::default(), true);
    let port = std::net::TcpListener::bind(("127.0.0.1", 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let mut s = Session::new(dir.path());
    s.switch(&b, Mode::System, Some(port)).unwrap();
    assert_eq!(b.read().unwrap(), Settings::local(port));
    let mut cold = Session::new(dir.path());
    assert!(cold.pending());
    cold.recover_orphan(&b).unwrap();
    assert!(!cold.pending());
    cold.recover_orphan(&b).unwrap();
    assert_eq!(b.read().unwrap(), old);
    cold.switch(&b, Mode::System, Some(port)).unwrap();
    b.write(&Settings::local(8888)).unwrap();
    assert_eq!(
        cold.switch(&b, Mode::Local, None),
        Err(externally_changed())
    );
    assert_eq!(b.read().unwrap(), Settings::local(8888));
    assert!(!cold.pending());
}
#[test]
fn startup_retires_foreign_or_reused_endpoint() {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let previous_listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let ours = Settings::local(port);
    let old = Settings::local(previous_listener.local_addr().unwrap().port());
    for current in [
        old.clone(),
        Settings::local(9999),
        Settings {
            flags: 11,
            ..ours.clone()
        },
        Settings {
            bypass: vec![],
            ..ours.clone()
        },
    ] {
        let dir = tempfile::tempdir().unwrap();
        let b = Fake(RefCell::new(old.clone()), Default::default(), true);
        Session::new(dir.path()).enable_proxy(&b, port).unwrap();
        b.write(&current).unwrap();
        let mut cold = Session::new(dir.path());
        cold.recover_orphan(&b).unwrap();
        assert_eq!(b.read().unwrap(), current);
        assert!(!cold.pending());
    }
    // The settings are still ours and a listener answers on our old port.
    // That may be the old core; keep the backup instead of forgetting how
    // to restore the system proxy.
    let dir = tempfile::tempdir().unwrap();
    let b = Fake(RefCell::new(old.clone()), Default::default(), true);
    Session::new(dir.path()).enable_proxy(&b, port).unwrap();
    b.write(&ours).unwrap();
    let backup_path = Session::new(dir.path()).path();
    let saved = std::fs::read(&backup_path).unwrap();
    let mut cold = Session::new(dir.path());
    assert_eq!(
        cold.recover_orphan(&b),
        Err(crate::i18n::t().network.recovery_port_busy)
    );
    assert!(cold.pending());
    assert_eq!(std::fs::read(&backup_path).unwrap(), saved);
    drop(listener);
    cold.recover_orphan(&b).unwrap();
    assert_eq!(b.read().unwrap(), old);
    assert!(!cold.pending());
}
#[test]
fn redundant_loopback_entry_does_not_strand_proxy() {
    for cold in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        // Keep the previous proxy live for both normal and orphan recovery.
        let previous = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let old = Settings::local(previous.local_addr().unwrap().port());
        let port = std::net::TcpListener::bind(("127.0.0.1", 0))
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let b = Fake(RefCell::new(old.clone()), Default::default(), false);
        let mut s = Session::new(dir.path());
        s.switch(&b, Mode::System, Some(port)).unwrap();
        b.0.borrow_mut().bypass = "localhost;127.*;[::1];127.0.0.1;<local>"
            .encode_utf16()
            .collect();
        if cold {
            Session::new(dir.path()).recover_orphan(&b).unwrap();
        } else {
            s.switch(&b, Mode::Local, None).unwrap();
        }
        assert_eq!(b.read().unwrap(), old);
        assert!(!s.path().exists());
    }
}
#[test]
fn preserve_new_bypass_or_proxy_and_refuse_self_backup() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Session::new(dir.path());
    let mut existing = Settings::local(7891);
    existing.bypass = "localhost;127.*;[::1];127.0.0.1;<local>"
        .encode_utf16()
        .collect();
    let b = Fake(RefCell::new(existing.clone()), Default::default(), false);
    assert!(s.enable_proxy(&b, 7891).is_err());
    assert!(!s.path().exists());
    for new_value in [
        Settings {
            bypass: "localhost;corp.example;<local>".encode_utf16().collect(),
            ..Settings::local(7892)
        },
        Settings {
            flags: 11,
            ..Settings::local(7892)
        },
        Settings::local(9000),
    ] {
        b.write(&existing).unwrap();
        s.enable_proxy(&b, 7892).unwrap();
        b.write(&new_value).unwrap();
        assert_eq!(s.switch(&b, Mode::Local, None), Err(externally_changed()));
        assert_eq!(b.read().unwrap(), new_value);
    }
}

#[test]
fn invalid_snapshot_never_changes_proxy() {
    let dir = tempfile::tempdir().unwrap();
    let mut cold = Session::new(dir.path());
    let current = Settings::local(7891);
    let b = Fake(RefCell::new(current.clone()), Default::default(), true);
    std::fs::write(cold.path(), b"{").unwrap();
    assert_eq!(cold.recover_orphan(&b), Err(io()));
    assert!(cold.pending());
    assert_eq!(b.read().unwrap(), current);
}
#[test]
fn restart_leaves_new_external_proxy_alone() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Session::new(dir.path());
    let b = Fake(
        RefCell::new(Settings::local(8888)),
        Default::default(),
        true,
    );
    s.switch(&b, Mode::System, Some(7891)).unwrap();
    s.switch(&b, Mode::Local, None).unwrap();
    b.write(&Settings::local(9000)).unwrap();
    assert_eq!(
        s.switch(&b, Mode::System, Some(7892)),
        Err(externally_changed())
    );
    assert_eq!(b.read().unwrap(), Settings::local(9000));
}
#[cfg(any(windows, target_os = "macos"))]
#[test]
fn limited_login_keeps_system_proxy_when_tun_needs_admin() {
    struct Limited(Fake);
    impl Backend for Limited {
        fn read(&self) -> Result<Settings> {
            self.0.read()
        }
        fn replace(&self, old: &Settings, value: &Settings) -> Result<()> {
            self.0.replace(old, value)
        }
        fn tun(&self, _: bool) -> Result<()> {
            panic!("must not start a driver without elevation")
        }
        fn elevated(&self) -> bool {
            false
        }
    }
    let old = Settings {
        #[cfg(target_os = "macos")]
        services: None,
        flags: 1,
        server: vec![],
        bypass: vec![],
    };
    let b = Limited(Fake(RefCell::new(old.clone()), Default::default(), false));
    for desired in [Mode::Tun, Mode::Both] {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Session::new(dir.path());
        let error = s.restore_mode(&b, Some(17891), desired).unwrap_err();
        assert_eq!(
            error,
            if cfg!(any(target_os = "macos", target_os = "linux")) {
                crate::i18n::t().network.tun_authorize
            } else {
                crate::i18n::t().network.tun_admin
            }
        );
        assert_eq!(s.mode, desired.with_tun(false));
        if desired.system() {
            assert_eq!(b.read().unwrap(), Settings::local(17891));
        }
        s.switch(&b, Mode::Local, None).unwrap();
        assert_eq!(b.read().unwrap(), old);
        assert!(!s.path().exists());
    }
}
#[cfg(windows)]
#[test]
#[ignore = "requires the built Windows desktop executable"]
fn live_guard_launch_and_host_loss() {
    // Use a legacy backup. The temporary endpoint is never set as the Windows proxy.
    let dir = tempfile::tempdir().unwrap();
    let path = Session::new(dir.path()).path();
    let before = windows::read().unwrap();
    let held = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = held.local_addr().unwrap().port();
    assert!(!before.matches_local(port));
    let data = serde_json::json!({"before": before, "port": port});
    std::fs::write(&path, serde_json::to_vec(&data).unwrap()).unwrap();
    let mut guard = Guard::start(dir.path()).unwrap();
    assert!(!guard.exited());
    drop(held);
    drop(guard); // Pipe EOF, as on host loss.
    assert!(!path.exists());
    assert!(windows::read().unwrap() == before);
}

#[cfg(windows)]
#[test]
fn external_proxy_changes_release_only_our_session() {
    for external in [
        Settings {
            flags: 1,
            ..Settings::local(7890)
        },
        Settings::local(9000),
        Settings::local_with(7890, &["other.example".into()]),
        Settings {
            flags: 7, // Another client enabled a PAC on the same endpoint.
            ..Settings::local(7890)
        },
        Settings {
            flags: 5,
            ..Settings::local(7890)
        },
    ] {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Session::new(dir.path());
        let before = Settings {
            flags: 1,
            server: vec![],
            bypass: vec![],
        };
        let b = Fake(RefCell::new(before), Default::default(), false);
        s.switch(&b, Mode::Both, Some(7890)).unwrap();
        assert_eq!(s.reconcile_windows(&b, 7890), Ok(false));
        assert!(s.path().exists());
        b.0.replace(external.clone());
        assert_eq!(s.reconcile_windows(&b, 7890), Ok(true));
        assert_eq!(s.mode, Mode::Tun);
        assert!(!s.path().exists());
        assert_eq!(b.read().unwrap(), external);
        s.switch(&b, Mode::Local, None).unwrap();
        assert_eq!(b.read().unwrap(), external);
    }
}
#[cfg(windows)]
#[test]
fn independent_network_controls() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Session::new(dir.path());
    let old = Settings {
        flags: 13,
        server: vec![65],
        bypass: vec![66],
    };
    let b = Fake(RefCell::new(old.clone()), Default::default(), false);
    for mode in [
        Mode::System,
        Mode::Both,
        Mode::Tun,
        Mode::Both,
        Mode::System,
        Mode::Both,
        Mode::Local,
    ] {
        s.switch(&b, mode, Some(7891)).unwrap();
        assert_eq!(s.mode, mode);
        assert_eq!(
            b.read().unwrap(),
            if mode.system() {
                Settings::local(7891)
            } else {
                old.clone()
            }
        );
    }
    assert_eq!(*b.1.borrow(), [true, false, true, false]);
    let fail = Fake(RefCell::new(old.clone()), Default::default(), true);
    assert!(s.switch(&fail, Mode::Both, Some(7891)).is_err());
    assert_eq!(s.mode, Mode::Local);
    assert_eq!(fail.read().unwrap(), old);
    s.switch(&fail, Mode::System, Some(7891)).unwrap();
    assert!(s.switch(&fail, Mode::Both, Some(7891)).is_err());
    assert_eq!(s.mode, Mode::System);
    s.switch(&fail, Mode::Local, None).unwrap();
}
#[cfg(any(windows, target_os = "macos"))]
#[test]
fn tun_failure_disables_driver() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Session::new(dir.path());
    let b = Fake(
        RefCell::new(Settings::local(8888)),
        Default::default(),
        true,
    );
    assert!(s.switch(&b, Mode::Tun, None).is_err());
    assert_eq!(s.mode, Mode::Local);
    assert_eq!(*b.1.borrow(), [true, false]);
}

#[cfg(target_os = "macos")]
#[test]
fn macos_reconcile_relinquishes_only_when_all_services_changed() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Session::new(dir.path());
    let before = Settings {
        flags: 1,
        server: vec![],
        bypass: vec![],
        services: Some(std::collections::BTreeMap::from([
            ("wifi".into(), serde_json::json!({"active": true})),
            ("wired".into(), serde_json::json!({"active": true})),
        ])),
    };
    let b = Fake(RefCell::new(before.clone()), Default::default(), false);
    s.switch(&b, Mode::System, Some(7891)).unwrap();
    assert_eq!(s.reconcile_macos(&b, 7891), Ok(false));
    assert!(s.mode.system());

    // Transient empty snapshot (e.g. sleep/wake) must not drop ownership.
    let taken = b.read().unwrap();
    b.write(&Settings {
        flags: 1,
        server: vec![],
        bypass: vec![],
        services: Some(Default::default()),
    })
    .unwrap();
    assert_eq!(s.reconcile_macos(&b, 7891), Ok(false));
    assert!(s.mode.system());

    // Partial change: one service still points at us -> keep ownership.
    let mut partial = taken;
    partial.services.as_mut().unwrap().insert(
        "wifi".into(),
        serde_json::json!({"active": true, "HTTPEnable": 0, "HTTPSEnable": 0}),
    );
    b.write(&partial).unwrap();
    assert_eq!(s.reconcile_macos(&b, 7891), Ok(false));
    assert!(s.mode.system());

    // Both services moved away -> relinquish without overwriting external state.
    let external = Settings {
        flags: 3,
        server: vec![],
        bypass: vec![],
        services: Some(std::collections::BTreeMap::from([
            (
                "wifi".into(),
                serde_json::json!({"active": true, "HTTPEnable": 1, "HTTPProxy": "127.0.0.1", "HTTPPort": 9999}),
            ),
            ("wired".into(), serde_json::json!({"active": true})),
        ])),
    };
    b.write(&external).unwrap();
    assert_eq!(s.reconcile_macos(&b, 7891), Ok(true));
    assert!(!s.mode.system());
    assert!(!s.pending());
    assert_eq!(b.read().unwrap(), external);
}
