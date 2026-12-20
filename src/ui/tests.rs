use super::*;
#[component]
fn Preview() -> impl IntoElement {
    preview_shell(Inputs::new())
}

#[component]
fn LivePreview() -> impl IntoElement {
    let i = Inputs::new();
    let wake = session::take_wake();
    spawn(async move {
        while wake.recv().await.is_ok() {
            if session::take_home_sample() {
                i.home_tick.set(i.home_tick.get_untracked().wrapping_add(1));
            }
        }
    });
    preview_shell(i)
}

fn preview_shell(i: Inputs) -> impl IntoElement {
    let visible = signal(true);
    let page = signal(Page::Files);
    let rev = signal(0);
    let collapsed = signal(false);
    shell(visible, page, rev, collapsed, i)
}

#[component]
fn LoadingPreview() -> impl IntoElement {
    let busy = signal(false);
    view()
        .child(dynamic(move || {
            task_action("测试延迟", true, busy.get(), false, move || {
                busy.set(true)
            })
        }))
        .child(action("完成", true, move || busy.set(false)))
}

#[test]
fn the_app_draws_the_title_bar() {
    let attrs = main_window_attributes();
    assert_eq!(attrs.close_on_press, Some(false));
    assert_eq!(
        attrs.min_size,
        Some(Some(nsh_core::Size::new(
            px(MIN_WINDOW_WIDTH),
            px(MIN_WINDOW_HEIGHT),
        )))
    );
    let bar = attrs.title_bar.expect("title bar options");
    assert_eq!(bar.style, TitleBarStyle::Hidden);
    assert_eq!(bar.height, Some(px(TITLE_BAR_HEIGHT)));
    #[cfg(target_os = "macos")]
    assert_eq!(
        bar.controls_offset,
        Some(nsh_core::Point::new(
            px(MAC_TRAFFIC_LIGHTS_X),
            px(MAC_TRAFFIC_LIGHTS_Y),
        ))
    );
    #[cfg(not(target_os = "macos"))]
    assert_eq!(bar.controls, TitleBarControls::App);
}

#[component]
fn ProxyStatusPreview() -> impl IntoElement {
    view()
        .gap_2()
        .child(system_proxy_status(
            Some(&crate::network::SystemProxy {
                active: true,
                managed_by_us: false,
                owner: crate::network::ProxyOwner::External,
                endpoints: vec!["127.0.0.1:7893".into()],
                automatic: false,
                incomplete: false,
            }),
            false,
        ))
        .child(system_proxy_status(
            Some(&crate::network::SystemProxy {
                active: true,
                managed_by_us: false,
                owner: crate::network::ProxyOwner::Unknown,
                endpoints: vec!["127.0.0.1:7894".into()],
                automatic: false,
                incomplete: false,
            }),
            true,
        ))
}

#[test]
fn external_proxy_status_is_visible() {
    let config = nsh_engine::EngineConfig {
        ui_sets: vec![widget_registry()],
        ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<ProxyStatusPreview>())
    };
    let mut app = nsh_testing::Headless::start(config).unwrap();
    app.wait_for(t().system_proxy.external_app).unwrap();
    app.wait_for(&t().system_proxy.current("127.0.0.1:7893"))
        .unwrap();
    app.wait_for(t().system_proxy.owner_unknown).unwrap();
    app.wait_for(
        &t().system_proxy
            .owner_unknown_detail(t().system_proxy.current("127.0.0.1:7894")),
    )
    .unwrap();
}

#[test]
fn loading_button_blocks_reentry_and_recovers() {
    let config = nsh_engine::EngineConfig {
        ui_sets: vec![widget_registry()],
        ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<LoadingPreview>())
    };
    let mut app = nsh_testing::Headless::start(config).unwrap();
    app.wait_for("测试延迟").unwrap();
    app.press("测试延迟").unwrap();
    app.wait_for("id:task-spinner").unwrap();
    assert!(app.press("id:task-spinner").is_err());
    app.press("完成").unwrap();
    app.wait_for_gone("id:task-spinner", std::time::Duration::from_secs(2))
        .unwrap();
    app.press("测试延迟").unwrap();
}

#[test]
fn edit_local_and_navigate() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("demo.yaml");
    std::fs::write(&path, "rules:\n  - MATCH,DIRECT\n").unwrap();
    session::install(dir.path().to_owned(), true, true);
    let mut state = session::status().as_ref().clone();
    state.phase = Phase::Running;
    state.prefs.fail_closed = true;
    state.yaml = "demo.yaml".into();
    state.library.cards.push(crate::subscriptions::Card {
        draft: None,
        id: 1,
        name: "demo".into(),
        origin: "demo.yaml".into(),
        local: Some(path.clone()),
        active: true,
        updated: 0,
        remote: false,
        nodes: None,
        usage: None,
        routes: Default::default(),
        interval: None,
    });
    session::note_status(state);
    let config = nsh_engine::EngineConfig {
        ui_sets: vec![widget_registry()],
        ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<LivePreview>())
    };
    let mut app = nsh_testing::Headless::start(config).unwrap();
    app.set_viewport(nsh_core::Size::new(px(1100.), px(720.)))
        .unwrap();
    app.wait_for("id:content-title-bar").unwrap();
    app.wait_for("Clash Lite").unwrap();
    app.press(t().nav.collapse).unwrap();
    app.wait_for(t().nav.expand).unwrap();
    app.press(t().nav.expand).unwrap();
    app.wait_for(t().nav.collapse).unwrap();
    // Wait for the 180ms sidebar expand glide to finish so the opaque pane no longer covers Home.
    app.wait_until(
        "sidebar expand to settle",
        std::time::Duration::from_secs(2),
        |screen| {
            screen
                .layout("id:content-pane")
                .ok()
                .flatten()
                .is_some_and(|l| l.bounds.origin.x.0 >= SIDEBAR_WIDTH - 1.)
        },
    )
    .unwrap();
    let tr = t();
    app.wait_for(tr.files.edit_file).unwrap();
    let saved = session::status().as_ref().clone();
    session::note_status(crate::service::Status {
        phase: Phase::Idle,
        available: true,
        ..Default::default()
    });
    app.press(tr.pages.home).unwrap();
    app.wait_for(tr.home.hint_empty).unwrap();
    app.press(tr.common.import_subscription).unwrap();
    app.wait_for(tr.files.local_file).unwrap();
    session::note_status(saved);
    session::note_flows((
        0,
        Ok((0..5000)
            .map(|n| crate::connections::Flow {
                id: n.to_string(),
                host: format!("row-{n}.test"),
                down: n,
                ..Default::default()
            })
            .collect()),
    ));
    app.press(tr.pages.home).unwrap();
    app.press(tr.pages.files).unwrap();
    app.wait_for(tr.files.edit_file).unwrap();
    app.press(tr.files.edit_file).unwrap();
    app.wait_for(tr.files.editor.save).unwrap();
    app.press(tr.common.cancel).unwrap();
    app.wait_for(tr.files.edit_file).unwrap();
    std::fs::remove_file(&path).unwrap();
    app.press(tr.files.edit_file).unwrap();
    app.wait_for(tr.subscription.io).unwrap();
    std::fs::write(&path, "rules:\r\n  - MATCH,DIRECT\r\n").unwrap();
    app.press(tr.files.edit_file).unwrap();
    app.wait_for(tr.files.editor.save).unwrap();
    app.press(tr.common.cancel).unwrap();
    let p = &tr.pages;
    for (page, expected) in [
        (p.home, tr.dashboard.traffic),
        (p.proxy, tr.groups.test_delay),
        (p.links, tr.links.pause),
        (p.rules, tr.rules.title),
        (p.logs, tr.logs.clear),
        (p.test, tr.probes.sites),
        (p.settings, tr.settings.network.title),
        (p.files, tr.files.edit_file),
    ] {
        if page == p.home || page == p.settings {
            app.set_viewport(nsh_core::Size::new(px(1450.), px(840.)))
                .unwrap();
        } else if page == p.proxy {
            app.set_viewport(nsh_core::Size::new(px(980.), px(650.)))
                .unwrap();
        }
        app.press(page).unwrap();
        app.wait_for(expected).unwrap();
        if page == p.home {
            let bounds = app
                .screen()
                .layout("id:home-scroll")
                .unwrap()
                .unwrap()
                .bounds;
            assert!((bounds.origin.x.0 + bounds.size.width.0 - 1450.).abs() <= 1.);
        }
        if page == p.test {
            app.wait_for("x.com").unwrap();
            assert!(!app.shows("Wikipedia"));
            app.set_viewport(nsh_core::Size::new(px(1450.), px(840.)))
                .unwrap();
            let bounds = |app: &nsh_testing::Headless, label: &str| {
                app.screen().layout(label).unwrap().unwrap().bounds
            };
            assert!(bounds(&app, tr.probes.scope).size.width.0 < CONTENT_MAX_WIDTH);
            let first = bounds(&app, "id:site-tile-0").size.width.0;
            assert!(first <= 281.);
            for tile in ["id:site-tile-1", "id:site-tile-7"] {
                assert!((bounds(&app, tile).size.width.0 - first).abs() <= 1.);
            }
            app.press(tr.probes.tab_speed).unwrap();
            app.wait_for(tr.probes.local_title).unwrap();
            let speed = bounds(&app, tr.probes.speed_title);
            let local = bounds(&app, tr.probes.local_title);
            assert!(local.origin.x > speed.origin.x);
        }
        if page == p.settings {
            assert!(app.shows(tr.language.title));
            assert!(app.shows(tr.settings.about.license));
            assert!(!app.shows(tr.settings.system.login));
            assert!(!app.shows(tr.settings.system.fail_closed));
            app.press(tr.settings.startup.title).unwrap();
            app.wait_for(tr.settings.system.login).unwrap();
            let bounds = |label: &str| app.screen().layout(label).unwrap().unwrap().bounds;
            let card = bounds("id:settings-section-card");
            let divider = bounds("id:settings-header-divider");
            assert!((divider.size.width.0 - (card.size.width.0 - 2.)).abs() <= 1.);
            assert!((divider.origin.x.0 - card.origin.x.0 - 1.).abs() <= 1.);
            app.press(tr.settings.security.title).unwrap();
            app.wait_for(tr.settings.system.fail_closed).unwrap();
            if crate::network::supported() {
                app.press(tr.settings.system.fail_closed).unwrap();
                app.wait_for(tr.settings.system.fail_closed_disable)
                    .unwrap();
                app.press(tr.common.cancel).unwrap();
                app.wait_for_gone(
                    tr.settings.system.fail_closed_disable,
                    std::time::Duration::from_secs(2),
                )
                .unwrap();
                assert!(session::status().prefs.fail_closed);
                app.press(tr.settings.system.fail_closed).unwrap();
                app.wait_for(tr.settings.system.fail_closed_disable)
                    .unwrap();
                app.press(tr.settings.system.fail_closed_disable).unwrap();
            }
        }
        if page == p.home {
            session::set_page(Page::Home);
            session::VISIBLE.store(true, std::sync::atomic::Ordering::Relaxed);
            let _ = session::take_shell_change();
            let mut sample = session::status().as_ref().clone();
            for n in 1..=2 {
                let down = n * 101;
                sample.samples.push_back((down, 0));
                sample.rate = Some(crate::core::Rate { down, up: 0 });
                session::note_status(sample.clone());
                app.wait_for(&tr.dashboard.samples(n as usize)).unwrap();
                app.wait_for(&dashboard::rate(down)).unwrap();
                assert!(!session::take_shell_change());
            }
            sample.network_error = Some("offline".into());
            session::note_status(sample.clone());
            assert!(session::take_shell_change());
            sample.network_error = None;
            session::note_status(sample);
            session::VISIBLE.store(false, std::sync::atomic::Ordering::Relaxed);
            assert!(!app.shows("重启"));
            app.press(tr.shell.edit_cards).unwrap();
            app.wait_for(tr.dashboard.customize).unwrap();
            app.press(&format!("id:card-options >> {}", tr.dashboard.protection))
                .unwrap();
            app.wait_for_gone("id:home-protection", std::time::Duration::from_secs(2))
                .unwrap();
            app.press(tr.common.close).unwrap();
            app.wait_for_gone(tr.dashboard.customize, std::time::Duration::from_secs(2))
                .unwrap();
            app.wait_for(tr.common.system_proxy).unwrap();
        }
        if page == p.links {
            app.wait_for("row-0.test").unwrap();
            // macOS can retain row zero as a measurement row in the test tree.
            // At this viewport the compact rows are 54 points tall.
            assert!(!app.shows("row-62.test"));
            app.scroll("text:row-0.test", px(3200.)).unwrap();
            app.wait_for("row-62.test").unwrap();
            app.wait_for_gone("text:row-3.test", std::time::Duration::from_secs(5))
                .unwrap();
            app.press(tr.links.down).unwrap();
            app.wait_for("row-4999.test").unwrap();
            app.press(tr.links.pause).unwrap();
            app.wait_for(tr.links.resume).unwrap();
            session::note_flows((0, Ok(Vec::new())));
            assert_eq!(session::flows().0.len(), 5000);
            app.press(tr.links.resume).unwrap();
            app.wait_for(tr.links.pause).unwrap();
        }
        if page == p.proxy {
            app.press(tr.groups.test_delay).unwrap();
        }
        if page == p.logs {
            app.press("ERROR").unwrap();
            app.wait_for(tr.common.no_records).unwrap();
            app.press(tr.common.all).unwrap();
        }
        if page == p.rules {
            let scroll = app
                .screen()
                .layout("id:rules-scroll")
                .unwrap()
                .unwrap()
                .bounds;
            assert!((scroll.origin.x.0 + scroll.size.width.0 - 980.).abs() <= 1.);
            assert!(!app.shows("指定网站节点"));
            let profile = dir.path().join("targets.yaml");
            std::fs::write(&profile,"proxy-groups: [{name: 测试组, type: select, proxies: [DIRECT]}]\nrules: ['MATCH,测试组']\n").unwrap();
            session::note_groups(crate::proxy::read_profile(&profile, true));
            app.press("id:add-route").unwrap();
            let r = &tr.rules;
            let combobox = format!("role:combobox[{}]", r.target);
            app.wait_for(r.editor_title).unwrap();
            app.wait_for("id:modal-backdrop").unwrap();
            assert!(!app.shows("GitHub"));
            app.press(&combobox).unwrap();
            app.press("role:option[测试组]").unwrap();
            app.wait_for("测试组").unwrap();
            app.press(tr.common.close).unwrap();
            app.press(r.retarget).unwrap();
            app.wait_for(r.retarget_title).unwrap();
            app.wait_for("id:modal-backdrop").unwrap();
            app.press(&combobox).unwrap();
            app.press(&format!("role:option[{}]", r.direct)).unwrap();
            app.wait_for(r.retarget_title).unwrap();
            app.press_at("id:modal-backdrop", nsh_core::Point::new(px(5.), px(5.)))
                .unwrap();
            app.wait_for_gone(r.retarget_title, std::time::Duration::from_secs(2))
                .unwrap();
        }
    }
    let (tx, rx) = std::sync::mpsc::channel();
    session::bind_commands(tx);
    let commands: Vec<_> = rx.try_iter().collect();
    assert!(commands.iter().any(|m| matches!(
        m, Message::Set(Change::Dashboard(layout)) if !layout.protection
    )));
    assert_eq!(
        commands
            .iter()
            .filter(|m| matches!(m, Message::Set(Change::FailClosed(false))))
            .count(),
        usize::from(crate::network::supported())
    );
    assert!(commands.into_iter().any(
        |m| matches!(m,Message::Proxy(crate::proxy::Request::Delay(ref g)) if g==crate::proxy::GLOBAL)
    ));
    let ed = &tr.files.editor;
    app.press(tr.files.edit_file).unwrap();
    app.wait_for(ed.save).unwrap();
    app.wait_for("text:2").unwrap();
    app.press(ed.fold_all).unwrap();
    app.wait_for_gone("text:2", std::time::Duration::from_secs(2))
        .unwrap();
    app.press(ed.unfold_all).unwrap();
    app.wait_for("text:2").unwrap();
    app.type_text("id:document-text", "new-").unwrap();
    app.press(ed.fold_all).unwrap();
    app.press(ed.save).unwrap();
    let Some(Operation::SaveLocal { id, original, text }) =
        rx.try_iter().find_map(|msg| match msg {
            Message::Subscription(op) => Some(op),
            _ => None,
        })
    else {
        panic!("missing save request")
    };
    assert_eq!(id, 1);
    use crate::updater::{Action, State};
    let pkg: crate::updater::Package = serde_json::from_value(serde_json::json!({
      "version":"9.0.0","size":1024,"notes":"测试版本\n".repeat(80),"installer":true,"tag":"v9.0.0","sha256":""
    }))
    .unwrap();
    let mut state = session::status().as_ref().clone();
    state.update_prompt = true;
    state.update = Box::new(State::Downloading {
        package: pkg.clone(),
        received: 512,
        retries: 0,
        speed: None,
        port: None,
    });
    drop(app);
    let preview = || {
        nsh_testing::Headless::start(nsh_engine::EngineConfig {
            ui_sets: vec![widget_registry()],
            ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<Preview>())
        })
        .unwrap()
    };
    let button = |app: &nsh_testing::Headless, label: &str| {
        let layout = app.screen().layout(label).unwrap().unwrap();
        assert!(!layout.clipped && !layout.hidden, "{label}: {layout:?}");
        assert!(layout.bounds.origin.y.0 + layout.bounds.size.height.0 <= MIN_WINDOW_HEIGHT);
        layout.bounds
    };
    let mut available = state.clone();
    available.update = Box::new(State::Available(pkg.clone()));
    session::note_status(available);
    let mut app = preview();
    app.set_viewport(nsh_core::Size::new(
        px(MIN_WINDOW_WIDTH),
        px(MIN_WINDOW_HEIGHT),
    ))
    .unwrap();
    app.wait_for(tr.update.download).unwrap();
    let download = button(&app, tr.update.download);
    app.scroll("id:update-details", px(820.)).unwrap();
    assert_eq!(download, button(&app, tr.update.download));
    drop(app);
    session::note_status(state.clone());
    let mut app = preview();
    app.set_viewport(nsh_core::Size::new(
        px(MIN_WINDOW_WIDTH),
        px(MIN_WINDOW_HEIGHT),
    ))
    .unwrap();
    app.wait_for(tr.update.background).unwrap();
    let cancel = button(&app, tr.update.cancel_download);
    let background = button(&app, tr.update.background);
    app.scroll("id:update-details", px(820.)).unwrap();
    assert_eq!(cancel, button(&app, tr.update.cancel_download));
    assert_eq!(background, button(&app, tr.update.background));
    app.press(tr.update.background).unwrap();
    assert!(
        rx.try_iter()
            .any(|m| matches!(m, Message::Update(Action::Dismiss)))
    );
    state.update_prompt = false;
    state.update_confirm = true;
    state.update = Box::new(State::Ready(pkg));
    session::note_status(state);
    drop(app);
    let mut app = preview();
    app.wait_for(tr.common.confirm).unwrap();
    assert!(!app.shows(tr.update.background));
    app.press(tr.common.cancel).unwrap();
    assert!(
        rx.try_iter()
            .any(|m| matches!(m, Message::Update(Action::Dismiss)))
    );
    drop(app);
    session::note_status(Default::default());
    assert_eq!(text, "new-rules:\r\n  - MATCH,DIRECT\r\n");
    assert_eq!(
        original,
        crate::subscriptions::file_hash("rules:\r\n  - MATCH,DIRECT\r\n")
    );
}
#[test]
fn history_bars_skip_empty_days_and_scale_to_peak() {
    let plot = history_plot(&[(1, 0, 0), (2, 100, 50), (3, 0, 25)], 1, 2, 3);
    assert_eq!(plot.matches("<rect").count(), 3);
    assert!(plot.contains(r#"y="5.0" width="70.0" height="90.0""#));
}

#[cfg(target_os = "macos")]
#[test]
fn macos_dock_policy_hides_on_close_by_default_and_respects_toggle() {
    assert!(!crate::preferences::Preferences::default().keep_in_dock);
    assert!(should_show_in_dock(true, false));
    assert!(should_show_in_dock(true, true));
    assert!(!should_show_in_dock(false, false));
    assert!(should_show_in_dock(false, true));
}

#[cfg(target_os = "macos")]
#[component]
fn SettingsPreview() -> impl IntoElement {
    let i = Inputs::new();
    let visible = signal(true);
    let page = signal(Page::Settings);
    let rev = signal(0);
    let collapsed = signal(false);
    shell(visible, page, rev, collapsed, i)
}

#[cfg(target_os = "macos")]
#[test]
fn macos_settings_shows_dock_toggle_on_default_general_tab() {
    let config = nsh_engine::EngineConfig {
        ui_sets: vec![widget_registry()],
        ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<SettingsPreview>())
    };
    let mut app = nsh_testing::Headless::start(config).unwrap();
    app.wait_for(t().settings.basic.dock_icon).unwrap();
}

#[test]
fn welcome_is_transient_and_not_a_navigation_destination() {
    assert_eq!(pages().len(), 8);
    assert!(!pages().iter().any(|(page, _)| *page == Page::Welcome));
    assert_eq!(
        serde_json::from_str::<Page>(r#""Studio""#).unwrap(),
        Page::Home
    );
    assert!(serde_json::to_string(&Page::Welcome).is_err());
}

#[component]
fn WelcomePreview() -> impl IntoElement {
    shell(
        signal(true),
        signal(Page::Welcome),
        signal(0),
        signal(false),
        Inputs::new(),
    )
}

#[test]
fn isolated_welcome_opens_native_library_and_settings() {
    session::note_status(Default::default());
    let _guard = crate::features::onboarding::engine_tests::lock();
    let dir = tempfile::tempdir().unwrap();
    crate::features::onboarding::set_observer(None);
    crate::features::onboarding::init(dir.path());
    let config = nsh_engine::EngineConfig {
        viewport: nsh_core::Size::new(px(1100.), px(780.)),
        ui_sets: vec![widget_registry()],
        ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<WelcomePreview>())
    };
    let mut app = nsh_testing::Headless::start(config).unwrap();
    app.wait_for("id:onboarding-begin").unwrap();
    app.wait_for_gone(t().pages.settings, std::time::Duration::from_secs(1))
        .unwrap();
    app.press(t().pages.files).unwrap();
    app.wait_for(t().studio.profiles).unwrap();
    app.wait_for(t().studio.enhance).unwrap();
    app.press(t().pages.settings).unwrap();
    app.wait_for(t().studio.network).unwrap();
    app.wait_for(t().studio.migration).unwrap();
    app.press(t().studio.onboarding).unwrap();
    app.wait_for("id:onboarding-begin").unwrap();
    app.press(t().pages.home).unwrap();
    app.wait_for_gone("id:onboarding-begin", std::time::Duration::from_secs(2))
        .unwrap();
}
