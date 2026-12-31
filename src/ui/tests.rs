use super::*;

// Shell previews share process-wide status. A mocked service receives Dismiss
// but never publishes the next status, so a later preview could inherit a modal.
pub(super) fn preview_session() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock().unwrap_or_else(|err| err.into_inner())
}

#[component]
fn Preview() -> impl IntoElement {
    preview_shell(Inputs::new())
}

// Headless previews share a process-wide wake channel. Poll the
// home-sample flag without racing the native window's receiver (80 ms,
// like the probe polling in pages::probes). The generation guards against
// pollers left behind by a dropped preview.
static LIVE_PREVIEW_GEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn poll_home_samples(generation: u64, i: Inputs) {
    if LIVE_PREVIEW_GEN.load(std::sync::atomic::Ordering::Relaxed) != generation {
        return;
    }
    if session::take_home_sample() {
        i.home_tick.set(i.home_tick.get_untracked().wrapping_add(1));
    }
    i.owner.run(|| {
        set_timeout(std::time::Duration::from_millis(80), move || {
            poll_home_samples(generation, i);
        })
    });
}

#[component]
fn LivePreview() -> impl IntoElement {
    let i = Inputs::new();
    let generation = LIVE_PREVIEW_GEN.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
    poll_home_samples(generation, i);
    preview_shell(i)
}

fn preview_shell(mut i: Inputs) -> impl IntoElement {
    i.ip.fetch = |route| {
        let ip = match route {
            clashlite::ipinfo::Route::Local => "203.0.113.4",
            clashlite::ipinfo::Route::Proxy(_) => "198.51.100.8",
        };
        Ok(clashlite::ipinfo::IpInfo {
            ip: ip.parse().unwrap(),
            city: "Shanghai".into(),
            country: "CN".into(),
            map_point: None,
            hosting: None,
            mobile: false,
            risk: None,
        })
    };
    let visible = signal(true);
    i.page = signal(Page::Files);
    let page = i.page;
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

#[component]
fn PrimitivePreview() -> impl IntoElement {
    let count = signal(0_i32);
    let selected = signal(false);
    view()
        .flex_col()
        .gap_2()
        .child(
            icon_button(
                PLUS,
                28.,
                16.,
                true,
                selected.get(),
                false,
                "prim-icon-label",
                move || {
                    count.update(|c| *c += 1);
                    selected.update(|s| *s = !*s);
                },
            )
            .test_id("prim-icon"),
        )
        .child(
            icon_button(
                PLUS,
                28.,
                16.,
                false,
                false,
                false,
                "prim-disabled-label",
                move || {
                    count.update(|c| *c += 100);
                },
            )
            .test_id("prim-disabled"),
        )
        .child(
            icon_button(
                PLUS,
                28.,
                16.,
                true,
                false,
                true,
                "prim-busy-label",
                move || {
                    count.update(|c| *c += 1000);
                },
            )
            .test_id("prim-busy"),
        )
        .child(
            filter_chip("chip-a", selected.get(), true, move || {
                count.update(|c| *c += 10);
            })
            .test_id("prim-chip"),
        )
        .child(text(move || format!("count-{}", count.get())))
}

#[test]
fn shared_icon_and_filter_primitives_fire_once_and_respect_states() {
    let _session = preview_session();
    let config = nsh_engine::EngineConfig {
        ui_sets: vec![widget_registry()],
        ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<PrimitivePreview>())
    };
    let mut app = nsh_testing::Headless::start(config).unwrap();
    app.set_viewport(nsh_core::Size::new(px(800.), px(520.)))
        .unwrap();
    app.wait_for("count-0").unwrap();
    // Disabled and busy controls must not fire.
    assert!(app.press("id:prim-disabled").is_err());
    assert!(app.press("id:prim-busy").is_err());
    // Enabled icon button fires and toggles the chip to selected.
    app.press("id:prim-icon").unwrap();
    app.wait_for("count-1").unwrap();
    app.press("id:prim-chip").unwrap();
    app.wait_for("count-11").unwrap();
    // Toggling back through the icon clears selection; chip still fires.
    app.press("id:prim-icon").unwrap();
    app.wait_for("count-12").unwrap();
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

#[test]
fn desktop_brand_sits_in_sidebar_and_collapses_to_logo() {
    let _session = preview_session();
    let config = nsh_engine::EngineConfig {
        ui_sets: vec![widget_registry()],
        ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<Preview>())
    };
    let mut app = nsh_testing::Headless::start(config).unwrap();
    app.set_viewport(nsh_core::Size::new(px(1450.), px(840.)))
        .unwrap();
    app.wait_for("id:sidebar-brand").unwrap();
    app.wait_for("id:brand-logo").unwrap();
    let bar = app
        .screen()
        .layout("id:content-title-bar")
        .unwrap()
        .unwrap();
    let brand = app.screen().layout("id:sidebar-brand").unwrap().unwrap();
    assert!(brand.bounds.origin.y.0 >= bar.bounds.origin.y.0 + bar.bounds.size.height.0 - 1.);
    assert!(app.shows("Clash Lite"));
    let expanded = app.screen().layout("id:brand-logo").unwrap().unwrap();

    app.press("id:sidebar-toggle").unwrap();
    app.wait_for_gone("Clash Lite", std::time::Duration::from_secs(2))
        .unwrap();
    app.wait_for("id:brand-logo").unwrap();
    let collapsed = app.screen().layout("id:brand-logo").unwrap().unwrap();
    assert_eq!(expanded.bounds.origin.x, collapsed.bounds.origin.x);
    assert!(collapsed.bounds.size.width.0 >= 27. && collapsed.bounds.size.height.0 >= 27.);
}

#[component]
fn ProxyStatusPreview() -> impl IntoElement {
    view()
        .gap_2()
        .child(system_proxy_status(
            Some(&clashlite::network::SystemProxy {
                active: true,
                managed_by_us: false,
                owner: clashlite::network::ProxyOwner::External,
                endpoints: vec!["127.0.0.1:7893".into()],
                automatic: false,
                incomplete: false,
            }),
            false,
        ))
        .child(system_proxy_status(
            Some(&clashlite::network::SystemProxy {
                active: true,
                managed_by_us: false,
                owner: clashlite::network::ProxyOwner::Unknown,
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

#[component]
fn LogPreview() -> impl IntoElement {
    let inputs = Inputs::new();
    view()
        .flex_1()
        .child(pages::logs::logs_with(inputs, signal(0)))
}

#[component]
fn FullLogPreview() -> impl IntoElement {
    let inputs = Inputs::new();
    let rev = signal(0);
    view()
        .flex_1()
        .child(
            button()
                .on_press(move || rev.set(rev.get_untracked() + 1))
                .child(text("refresh fixture")),
        )
        .child(pages::logs::logs_with(inputs, rev))
}

#[test]
fn log_append_mount_work() {
    use nsh_core::MountItem;
    let _session = preview_session();
    let entry = |time| clashlite::logs::Entry {
        time,
        level: clashlite::logs::Level::Info,
        text: format!("fixture-{time:04}"),
    };
    for size in [200, 1000] {
        session::clear();
        session::note_core_logs((0..size).map(entry).collect());
        let config = nsh_engine::EngineConfig {
            ui_sets: vec![widget_registry()],
            ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<FullLogPreview>())
        };
        let mut app = nsh_testing::Headless::start(config).unwrap();
        app.wait_for(&entry(size - 1).text).unwrap();
        for _ in 1..size / 200 {
            app.press(t().common.show_more).unwrap();
        }
        app.settle();
        let counts = std::sync::Arc::new(std::sync::Mutex::new([0usize; 8]));
        let observed = counts.clone();
        app.observe(move |_, batch| {
            let mut counts = observed.lock().unwrap();
            counts[0] += 1;
            for op in &batch.items {
                counts[match op {
                    MountItem::Create { .. } => 1,
                    MountItem::Insert { .. } => 2,
                    MountItem::Remove { .. } => 3,
                    MountItem::Delete { .. } => 4,
                    MountItem::Frame { .. } => 5,
                    MountItem::Text { .. } => 6,
                    _ => 7,
                }] += 1;
            }
        });
        for step in 0..=30 {
            let next = size + step;
            session::note_core_logs(vec![entry(next)]);
            let start = std::time::Instant::now();
            app.press("refresh fixture").unwrap();
            app.wait_for(&entry(next).text).unwrap();
            let micros = start.elapsed().as_micros();
            app.settle();
            let ops = std::mem::take(&mut *counts.lock().unwrap());
            let rows = app
                .screen()
                .texts()
                .iter()
                .filter(|s| s.starts_with("fixture-"))
                .count();
            assert!((1..100).contains(&rows), "mounted {rows} of {size}");
            assert!(ops[1] < 100 && ops[4] < 100, "unexpected rebuild: {ops:?}");
            println!(
                "LOG_SAMPLE,{size},{step},{micros},{rows},{},{},{},{},{},{},{},{},{}",
                app.screen().layout_nodes().len(),
                ops[0],
                ops[1],
                ops[2],
                ops[3],
                ops[4],
                ops[5],
                ops[6],
                ops[7]
            );
        }
        app.wheel(
            "id:logs-scroll",
            nsh_core::geometry::point(px(0.), px(100_000.)),
        )
        .unwrap();
        app.wait_for("fixture-0031").unwrap();
        if size == 200 {
            app.press(t().common.show_more).unwrap();
            app.wheel(
                "id:logs-scroll",
                nsh_core::geometry::point(px(0.), px(100_000.)),
            )
            .unwrap();
            app.wait_for("fixture-0000").unwrap();
        }
        app.wheel(
            "id:logs-scroll",
            nsh_core::geometry::point(px(0.), px(-100_000.)),
        )
        .unwrap();
        app.wait_for(&entry(size + 30).text).unwrap();
        app.type_text("id:logs-search", "fixture-0042").unwrap();
        app.wait_for("fixture-0042").unwrap();
        assert!(!app.shows(&entry(size + 30).text));
    }
    session::clear();
}

#[test]
fn identical_log_runs_expand_independently() {
    let _session = preview_session();
    session::clear();
    let entries =
        ["same", "same", "separator", "same", "same", "same"].map(|text| clashlite::logs::Entry {
            time: 42,
            level: clashlite::logs::Level::Info,
            text: text.into(),
        });
    session::note_core_logs(entries.into());
    let config = nsh_engine::EngineConfig {
        ui_sets: vec![widget_registry()],
        ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<LogPreview>())
    };
    let mut app = nsh_testing::Headless::start(config).unwrap();
    app.wait_for("×3").unwrap();
    app.press("×3").unwrap();
    app.settle();
    assert_eq!(app.screen().count("text:same").unwrap(), 4);
    app.press("×2").unwrap();
    app.settle();
    assert_eq!(app.screen().count("text:same").unwrap(), 3);
    session::clear();
}

#[test]
fn android_logs_filter_and_footer_stay_reachable_with_repeats() {
    #[component]
    fn MobileLogs() -> impl IntoElement {
        let i = Inputs::new();
        view()
            .size_full()
            .child(dynamic(move || pages::logs::logs_layout(i, Some(86.))))
    }
    let _guard = preview_session();
    session::clear();
    session::note_core_logs(
        (1..=100)
            .map(|time| clashlite::logs::Entry {
                time,
                level: clashlite::logs::Level::Info,
                text: "synthetic-entry".into(),
            })
            .collect(),
    );
    let config = nsh_engine::EngineConfig {
        ui_sets: vec![widget_registry()],
        ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<MobileLogs>())
    };
    let mut app = nsh_testing::Headless::start(config).unwrap();
    app.set_environment("Android", |env| env.os = nsh_core::platform::Os::Android)
        .unwrap();
    for width in [320., 393.] {
        app.set_viewport(nsh_core::Size::new(px(width), px(800.)))
            .unwrap();
        app.wait_for("×100").unwrap();
        for id in [
            "search",
            "level-trigger",
            "count",
            "order-toggle",
            "pause-btn",
        ] {
            let layout = app
                .screen()
                .layout(&format!("id:logs-{id}"))
                .unwrap()
                .unwrap();
            let b = layout.bounds;
            assert!(
                !layout.hidden
                    && !layout.clipped
                    && b.origin.x.0 >= 0.
                    && b.origin.x.0 + b.size.width.0 <= width
                    && b.origin.y.0 + b.size.height.0 <= 714.,
                "{id}: {b:?}"
            );
        }
    }
    app.press("id:logs-level-trigger").unwrap();
    app.wait_for("id:logs-level-INFO").unwrap();
    app.press("id:logs-level-INFO").unwrap();
    app.wait_for_gone("×100", std::time::Duration::from_secs(1))
        .unwrap();
    if !app.shows("id:logs-level-INFO") {
        app.press("id:logs-level-trigger").unwrap();
    }
    app.press("id:logs-level-INFO").unwrap();
    app.wait_for("×100").unwrap();
    if app.shows("id:logs-level-INFO") {
        app.back().unwrap();
    }
    app.type_text("id:logs-search", "unmatched").unwrap();
    app.wait_for_gone("×100", std::time::Duration::from_secs(1))
        .unwrap();
    session::clear();
}

#[test]
fn log_repeats_expand_and_pause_preserves_the_display() {
    let _session = preview_session();
    session::clear();
    let tr = t();
    let entry = |time, message: &str| clashlite::logs::Entry {
        time,
        level: clashlite::logs::Level::Info,
        text: message.to_owned(),
    };
    session::note_core_logs(vec![entry(10, "repeat"), entry(11, "repeat")]);
    let config = nsh_engine::EngineConfig {
        ui_sets: vec![widget_registry()],
        ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<LogPreview>())
    };
    let mut app = nsh_testing::Headless::start(config).unwrap();
    app.wait_for("id:logs-level-trigger").unwrap();
    // Core logs are selected by default, so repeated core entries show right away.
    assert!(!app.shows(tr.logs.record_level));
    app.wait_for("×2").unwrap();
    app.press("×2").unwrap();
    app.wait_for(&clashlite::traffic::clock(10)).unwrap();
    app.press("id:logs-pause-btn").unwrap();
    app.wait_for(tr.logs.paused).unwrap();
    session::note_core_logs(vec![entry(12, "after pause")]);
    app.press("id:logs-order-toggle").unwrap();
    app.wait_for(tr.logs.oldest).unwrap();
    assert!(!app.shows("after pause"));
    app.press("id:logs-pause-btn").unwrap();
    app.wait_for("after pause").unwrap();
    app.press("id:logs-pause-btn").unwrap();
    app.wait_for(tr.logs.paused).unwrap();
    app.press(tr.logs.clear).unwrap();
    app.wait_for(tr.common.no_records).unwrap();
    app.press(tr.logs.app_events).unwrap();
    app.wait_for(tr.logs.updating).unwrap();
}

pub(super) fn install_demo_session() {
    static INSTALLED: std::sync::Once = std::sync::Once::new();
    INSTALLED.call_once(|| {
        // session::install sets a process-wide OnceLock wake sender, so it
        // can run only once per process. Nextest gives each test its own
        // process; cargo test shares one, so later split tests reuse the
        // first install. The leaked directory keeps the session data dir
        // valid after the first test's own tempdir is dropped.
        let dir = tempfile::tempdir().unwrap();
        session::install(dir.path().to_owned(), true, true);
        std::mem::forget(dir);
    });
}

#[test]
fn session_wake_survives_ui_recreation() {
    install_demo_session();
    drop(session::take_wake());
    let next = session::take_wake();
    assert!(!next.is_closed());
}

/// Starts the live shell on a fresh `demo.yaml` card in `dir`.
/// Returns the app, the card file path, the running status that was
/// installed, and the status captured before it.
fn start_demo_app(
    dir: &std::path::Path,
) -> (
    nsh_testing::Headless,
    std::path::PathBuf,
    clashlite::service::Status,
    std::sync::Arc<clashlite::service::Status>,
) {
    let path = dir.join("demo.yaml");
    std::fs::write(&path, "rules:\n  - MATCH,DIRECT\n").unwrap();
    install_demo_session();
    let initial = session::status();
    let mut state = initial.as_ref().clone();
    state.phase = Phase::Running;
    state.prefs.fail_closed = true;
    state.yaml = "demo.yaml".into();
    // Earlier split tests in a shared cargo-test process leave their card in
    // the status; drop it so this preview shows exactly one demo card.
    state.library.cards.clear();
    state.library.cards.push(clashlite::subscriptions::Card {
        draft: None,
        missing_targets: vec![],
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
        via: Default::default(),
        user_agent: None,
        timeout_secs: None,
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
    let saved = session::status().as_ref().clone();
    (app, path, saved, initial)
}

#[test]
fn shell_sidebar_and_home_status_states() {
    let _session = preview_session();
    let dir = tempfile::tempdir().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    session::bind_commands(tx);
    let (mut app, _path, _saved, initial) = start_demo_app(dir.path());
    let bounds = |app: &nsh_testing::Headless, id: &str| {
        app.screen()
            .layout(&format!("id:{id}"))
            .unwrap()
            .unwrap()
            .bounds
    };
    let sys_b = bounds(&app, "sidebar-system");
    let tun_b = bounds(&app, "sidebar-tun");
    let down_b = bounds(&app, "sidebar-download");
    let up_b = bounds(&app, "sidebar-upload");
    assert_eq!(sys_b.origin.x, tun_b.origin.x);
    assert!(sys_b.origin.y.0 + sys_b.size.height.0 <= tun_b.origin.y.0);
    // Download (left) and upload (right) share a compact bottom row inside the card.
    assert!(tun_b.origin.y.0 + tun_b.size.height.0 <= down_b.origin.y.0);
    assert!((down_b.origin.y.0 - up_b.origin.y.0).abs() <= 1.);
    assert!(down_b.origin.x.0 < up_b.origin.x.0);

    // Expanded status stack and Settings button share exact left/right bounds;
    // the status dot center stays aligned with nav glyphs at x = 33pt.
    let card_expanded = bounds(&app, "sidebar-status-card");
    let settings_expanded = bounds(&app, "nav-settings");
    let dot_expanded = bounds(&app, "sidebar-status-dot");
    assert!((card_expanded.origin.x.0 - settings_expanded.origin.x.0).abs() <= 0.5);
    assert!((card_expanded.size.width.0 - settings_expanded.size.width.0).abs() <= 0.5);
    let dot_cx_expanded = dot_expanded.origin.x.0 + dot_expanded.size.width.0 / 2.;
    assert!((dot_cx_expanded - 33.).abs() <= 1.);
    let card_bottom_expanded = card_expanded.origin.y.0 + card_expanded.size.height.0;

    app.press(t().nav.collapse).unwrap();
    app.wait_for(t().nav.expand).unwrap();
    app.wait_until(
        "sidebar collapse to settle",
        std::time::Duration::from_secs(2),
        |a| {
            let Some(card) = a.layout("id:sidebar-status-card").ok().flatten() else {
                return false;
            };
            let Some(down) = a.layout("id:sidebar-download").ok().flatten() else {
                return false;
            };
            let Some(up) = a.layout("id:sidebar-upload").ok().flatten() else {
                return false;
            };
            let down_cx = down.bounds.origin.x.0 + down.bounds.size.width.0 / 2.;
            let up_cx = up.bounds.origin.x.0 + up.bounds.size.width.0 / 2.;
            card.bounds.size.width.0 <= 44.
                && down.bounds.origin.y.0 + down.bounds.size.height.0 <= up.bounds.origin.y.0
                && (down_cx - 33.).abs() <= 1.
                && (up_cx - 33.).abs() <= 1.
        },
    )
    .unwrap();
    let card_compact = bounds(&app, "sidebar-status-card");
    let settings_compact = bounds(&app, "nav-settings");
    let down_compact = bounds(&app, "sidebar-download");
    let up_compact = bounds(&app, "sidebar-upload");
    assert!((card_compact.origin.x.0 - settings_compact.origin.x.0).abs() <= 0.5);
    assert!((card_compact.size.width.0 - settings_compact.size.width.0).abs() <= 0.5);
    let card_bottom_compact = card_compact.origin.y.0 + card_compact.size.height.0;
    assert!((card_bottom_compact - card_bottom_expanded).abs() <= 1.);
    // Compact mode stacks download above upload, both centered at x = 33pt.
    assert!(down_compact.origin.y.0 + down_compact.size.height.0 <= up_compact.origin.y.0);
    let down_cx = down_compact.origin.x.0 + down_compact.size.width.0 / 2.;
    let up_cx = up_compact.origin.x.0 + up_compact.size.width.0 / 2.;
    assert!(
        (down_cx - 33.).abs() <= 1.,
        "expected sidebar download center near 33, got {down_cx}"
    );
    assert!(
        (up_cx - 33.).abs() <= 1.,
        "expected sidebar upload center near 33, got {up_cx}"
    );

    app.press(t().nav.expand).unwrap();
    app.wait_for(t().nav.collapse).unwrap();
    // Wait for the sidebar expand glide to finish so the opaque pane no longer covers Home.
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
    app.wait_for("id:library-card-menu-1").unwrap();
    let saved = session::status().as_ref().clone();
    session::note_status(clashlite::service::Status {
        phase: Phase::Idle,
        available: true,
        ..Default::default()
    });
    app.press(tr.pages.home).unwrap();
    app.wait_for("id:home-import-jump").unwrap();
    app.wait_for(tr.groups.empty_title).unwrap();
    app.wait_for("203.0.•••.•••").unwrap();
    app.press("id:home-import-jump").unwrap();
    app.wait_for("id:library-new-menu").unwrap();
    let visible = session::VISIBLE.swap(true, std::sync::atomic::Ordering::Relaxed);
    session::note_status(clashlite::service::Status {
        phase: Phase::Idle,
        available: true,
        yaml: "demo.yaml".into(),
        restart_exhausted: true,
        error: Some(tr.service.restart_exhausted.into()),
        ..Default::default()
    });
    session::VISIBLE.store(visible, std::sync::atomic::Ordering::Relaxed);
    assert_eq!(
        session::take_toast().as_deref(),
        Some(tr.service.restart_exhausted)
    );
    app.press(tr.pages.home).unwrap();
    app.wait_for(tr.home.retry_now).unwrap();
    assert!(!app.shows(tr.service.restart_exhausted));
    app.press(tr.home.retry_now).unwrap();
    session::clear(); // The simulated crash adds an event to the shared log.
    app.press(tr.pages.files).unwrap();
    session::note_status(clashlite::service::Status {
        network: clashlite::network::Mode::System,
        http_port: Some(7891),
        ..saved.clone()
    });
    app.press(tr.pages.home).unwrap();
    app.wait_for("198.51.•••.•••").unwrap();
    app.press(tr.pages.files).unwrap();
    session::note_status(saved);
    session::note_flows((
        0,
        Ok((0..5000)
            .map(|n| clashlite::connections::Flow {
                id: n.to_string(),
                host: format!("row-{n}.test"),
                down: n,
                ..Default::default()
            })
            .collect()),
    ));
    app.press(tr.pages.home).unwrap();
    app.wait_for("203.0.•••.•••").unwrap();
    app.press(tr.pages.files).unwrap();
    app.wait_for("id:library-card-menu-1").unwrap();
    let commands: Vec<_> = rx.try_iter().collect();
    assert!(
        commands
            .iter()
            .any(|m| matches!(m, Message::Run(clashlite::service::Action::Start)))
    );
    session::note_status(initial.as_ref().clone());
}

#[test]
fn proxy_conflict_is_a_toast_not_page_content() {
    let _session = preview_session();
    let dir = tempfile::tempdir().unwrap();
    let (mut app, _path, mut state, initial) = start_demo_app(dir.path());
    let message = t().network.existing;
    let visible = session::VISIBLE.swap(true, std::sync::atomic::Ordering::Relaxed);
    state.network_error = Some(message.into());
    session::note_status(state.clone());
    assert_eq!(session::take_toast().as_deref(), Some(message));
    session::note_status(state);
    assert!(session::take_toast().is_none());
    app.press(t().pages.home).unwrap();
    app.wait_for("id:home-service").unwrap();
    assert!(!app.shows(message));
    app.press(t().pages.settings).unwrap();
    app.wait_for(t().settings.tab_about).unwrap();
    assert!(!app.shows(message));
    session::VISIBLE.store(visible, std::sync::atomic::Ordering::Relaxed);
    session::note_status(initial.as_ref().clone());
}

#[test]
fn home_map_uses_proxy_lookup_even_without_a_node_label() {
    let _session = preview_session();
    let dir = tempfile::tempdir().unwrap();
    let (mut app, _path, mut state, initial) = start_demo_app(dir.path());
    state.phase = Phase::Running;
    state.network = clashlite::network::Mode::System;
    state.mode = clashlite::proxy::ProxyMode::Rule;
    state.http_port = Some(7890);
    state.prefs.dashboard.ip = false;
    session::note_status(state.clone());
    app.press(t().pages.home).unwrap();
    app.wait_for("id:home-exit-map").unwrap();
    app.press(t().pages.files).unwrap();
    state.mode = clashlite::proxy::ProxyMode::Direct;
    session::note_status(state);
    app.press(t().pages.home).unwrap();
    app.wait_for("id:home-world-map").unwrap();
    session::note_status(initial.as_ref().clone());
}

#[test]
fn home_map_falls_back_to_selected_node_region_when_takeover_is_off() {
    use clashlite::proxy::{Group, Node, ProxyMode, Snapshot};
    let _session = preview_session();
    let dir = tempfile::tempdir().unwrap();
    let (mut app, _path, mut state, initial) = start_demo_app(dir.path());
    state.phase = Phase::Running;
    state.network = clashlite::network::Mode::default();
    state.mode = ProxyMode::Rule;
    state.http_port = Some(7890);
    state.prefs.dashboard.ip = false;
    let mut snap = Snapshot::default();
    snap.groups.push(Group {
        name: "Proxy".into(),
        kind: "Selector".into(),
        now: "HK03-Mieru".into(),
        members: vec!["HK03-Mieru".into()],
        ..Group::default()
    });
    snap.nodes.insert(
        "HK03-Mieru".into(),
        Node {
            kind: "Mieru".into(),
            delay: Some(384),
            ..Node::default()
        },
    );
    session::note_status(state.clone());
    session::note_groups(Ok(snap));
    app.press(t().pages.home).unwrap();
    app.wait_for("id:home-exit-map").unwrap();

    // Direct mode still shows the plain world map.
    state.mode = ProxyMode::Direct;
    session::note_status(state);
    app.press(t().pages.files).unwrap();
    app.press(t().pages.home).unwrap();
    app.wait_for("id:home-world-map").unwrap();
    session::note_status(initial.as_ref().clone());
}

#[test]
fn history_reply_survives_popup_and_check_update_takes_one_click() {
    let _session = preview_session();
    let dir = tempfile::tempdir().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    session::bind_commands(tx);
    let (mut app, _path, _saved, initial) = start_demo_app(dir.path());
    let tr = t();
    for _ in 0..2 {
        app.wait_for("id:library-card-menu-1").unwrap();
        app.press("id:library-card-menu-1").unwrap();
        app.wait_for(tr.files.history_title).unwrap();
        app.press(tr.files.history_title).unwrap();
        app.wait_for(tr.files.history_loading).unwrap();
        let reply = rx
            .try_iter()
            .find_map(|m| match m {
                Message::ReadHistory(1, tx) => Some(tx),
                _ => None,
            })
            .expect("history requested");
        reply.try_send(vec![]).unwrap();
        app.wait_for(tr.files.history_empty).unwrap();
        app.press(tr.common.close).unwrap();
    }
    app.press(tr.pages.settings).unwrap();
    app.wait_for(tr.settings.tab_about).unwrap();
    app.press(tr.settings.tab_about).unwrap();
    if clashlite::IS_RELEASE {
        app.wait_for("id:about-check-update").unwrap();
        app.press("id:about-check-update").unwrap();
        assert_eq!(
            rx.try_iter()
                .filter(|m| matches!(m, Message::Update(clashlite::updater::Action::Check)))
                .count(),
            1
        );
    } else {
        app.wait_for(tr.update.latest).unwrap();
        app.wait_for("id:about-check-update").unwrap();
        assert!(
            app.screen()
                .layout("id:about-check-update")
                .unwrap()
                .is_some()
        );
        assert!(
            app.press("id:about-check-update").is_err(),
            "development builds render the check button disabled"
        );
        assert_eq!(
            rx.try_iter()
                .filter(|m| matches!(m, Message::Update(clashlite::updater::Action::Check)))
                .count(),
            0,
            "development builds render the check button disabled"
        );
    }
    session::note_status(initial.as_ref().clone());
}

#[test]
fn library_card_menu_copy_edit_and_missing_file() {
    let _session = preview_session();
    let dir = tempfile::tempdir().unwrap();
    let (mut app, path, _saved, initial) = start_demo_app(dir.path());
    let tr = t();
    app.wait_for("id:library-card-menu-1").unwrap();
    app.press("id:library-card-menu-1").unwrap();
    app.wait_for(tr.studio.copy_custom).unwrap();
    app.press(tr.studio.copy_custom).unwrap();
    app.wait_for("id:custom-create").unwrap();
    app.wait_for(tr.studio.copy_custom).unwrap();
    app.press(tr.studio.back).unwrap();
    app.wait_for("id:library-card-menu-1").unwrap();
    app.press("id:library-card-menu-1").unwrap();
    app.wait_for(tr.files.edit_file).unwrap();
    app.press(tr.files.edit_file).unwrap();
    app.wait_for(tr.files.editor.save).unwrap();
    app.press(tr.common.cancel).unwrap();
    app.wait_for("id:library-card-menu-1").unwrap();
    std::fs::remove_file(&path).unwrap();
    app.press("id:library-card-menu-1").unwrap();
    app.wait_for(tr.files.edit_file).unwrap();
    app.press(tr.files.edit_file).unwrap();
    app.wait_for(&toast::clean_toast_text(tr.subscription.io))
        .unwrap();
    std::fs::write(&path, "rules:\r\n  - MATCH,DIRECT\r\n").unwrap();
    app.press("id:library-card-menu-1").unwrap();
    app.wait_for(tr.files.edit_file).unwrap();
    app.press(tr.files.edit_file).unwrap();
    app.wait_for(tr.files.editor.save).unwrap();
    app.press(tr.common.cancel).unwrap();
    session::note_status(initial.as_ref().clone());
}

/// Visits the given pages through the sidebar in the original loop order,
/// running each page's checks. The shared flow snapshot is installed up
/// front, as the original test did before the loop.
fn navigate_demo_pages(mut app: nsh_testing::Headless, dir: &std::path::Path, targets: &[&str]) {
    let tr = t();
    let p = &tr.pages;
    session::note_flows((
        0,
        Ok((0..5000)
            .map(|n| clashlite::connections::Flow {
                id: n.to_string(),
                host: format!("row-{n}.test"),
                down: n,
                ..Default::default()
            })
            .collect()),
    ));
    for (page, expected) in [
        (p.home, tr.dashboard.traffic),
        (p.proxy, tr.groups.title),
        (p.links, tr.links.pause),
        (p.rules, tr.rules.title),
        (p.logs, tr.logs.clear),
        (p.test, tr.probes.sites),
        (p.settings, tr.settings.section_appearance),
        (p.files, "id:library-card-menu-1"),
    ]
    .into_iter()
    .filter(|(page, _)| targets.contains(page))
    {
        if page == p.home || page == p.settings {
            app.set_viewport(nsh_core::Size::new(px(1450.), px(840.)))
                .unwrap();
        } else if page == p.proxy {
            let group_profile = dir.join("groups.yaml");
            std::fs::write(
                &group_profile,
                "proxies:\n  - {name: '🇭🇰 HK-01', type: ss, server: 198.51.100.1, port: 443, cipher: aes-128-gcm, password: p}\n  - {name: '🇸🇬 SG-01', type: ss, server: 198.51.100.2, port: 443, cipher: aes-128-gcm, password: p}\nproxy-groups:\n  - {name: HENET, type: select, proxies: ['🇸🇬 SG-01', '🇭🇰 HK-01']}\n",
            )
            .unwrap();
            let mut snap = clashlite::proxy::read_profile(&group_profile, false).unwrap();
            if let Some(g) = snap.groups.first_mut() {
                g.kind = "Selector".into();
                g.now = "🇸🇬 SG-01".into();
            }
            if let Some(n) = snap.nodes.get_mut("🇭🇰 HK-01") {
                n.delay = Some(0);
            }
            if let Some(n) = snap.nodes.get_mut("🇸🇬 SG-01") {
                n.delay = Some(48);
            }
            session::note_groups(Ok(snap));
            app.set_viewport(nsh_core::Size::new(px(980.), px(650.)))
                .unwrap();
        }
        app.press(page).unwrap();
        app.wait_for(expected).unwrap();
        if page == p.home {
            app.wait_for("id:home-world-map").unwrap();
            app.press("id:home-traffic-title").unwrap();
            app.wait_for(tr.dashboard.history_title).unwrap();
            app.press(tr.studio.back).unwrap();
            app.wait_for(tr.dashboard.traffic).unwrap();
            let bounds = app
                .screen()
                .layout("id:home-scroll")
                .unwrap()
                .unwrap()
                .bounds;
            assert!((bounds.origin.x.0 + bounds.size.width.0 - 1450.).abs() <= 1.);
        }
        if page == p.proxy {
            assert!(!app.shows(tr.studio.nodes));
        }
        if page == p.rules {
            app.press(tr.smart.title).unwrap();
            app.wait_for(tr.smart.off).unwrap();
            app.press(tr.smart.mainland).unwrap();
            app.wait_for(tr.smart.cn_hint).unwrap();
            app.wait_for(tr.smart.missing).unwrap();
            app.press(tr.smart.apps).unwrap();
            app.press(tr.smart.prefer).unwrap();
            app.wait_for(tr.smart.priority).unwrap();
            app.press(tr.smart.dns).unwrap();
            app.press(tr.smart.auto).unwrap();
            app.press(tr.smart.overseas).unwrap();
            app.wait_for(tr.smart.abroad_hint).unwrap();
            app.press(tr.smart.original).unwrap();
            app.wait_for(tr.smart.off).unwrap();
            app.press(tr.custom.rules_title).unwrap();
            app.wait_for(tr.custom.match_title).unwrap();
            app.press(tr.custom.sets_title).unwrap();
            app.press(tr.custom.rules_title).unwrap();
            app.wait_for(tr.custom.match_title).unwrap();
            app.press(tr.rules.title).unwrap();
        }
        if page == p.test {
            app.wait_for("ChatGPT").unwrap();
            app.wait_for("id:probes-strip").unwrap();
            app.wait_for("id:probes-run-all").unwrap();
            assert!(!app.shows("Wikipedia"));
            app.set_viewport(nsh_core::Size::new(px(1450.), px(840.)))
                .unwrap();
            let bounds = |app: &nsh_testing::Headless, label: &str| {
                app.screen().layout(label).unwrap().unwrap().bounds
            };
            let first = bounds(&app, "id:site-tile-0").size.width.0;
            assert!(first <= 281.);
            for tile in ["id:site-tile-1", "id:site-tile-7"] {
                assert!((bounds(&app, tile).size.width.0 - first).abs() <= 1.);
            }
            assert!(!app.shows("id:probes-filter-ok"));
            assert!(!app.shows("id:probes-filter-bad"));
            assert!(!app.shows("正常 0"));
            assert!(!app.shows("异常 0"));
            app.wait_for("id:site-tile-0").unwrap();
            app.press("id:probes-tool-speed").unwrap();
            app.wait_for(tr.probes.speed_quota_hint).unwrap();
            assert!(!app.shows(tr.probes.local_title));
            app.press("id:probes-tool-diagnose").unwrap();
            app.wait_for("id:probes-diagnose-toggle-details").unwrap();
            assert!(!app.shows(tr.probes.local_title));
            app.press("id:probes-diagnose-toggle-details").unwrap();
            app.wait_for(tr.probes.yaml).unwrap();
            app.press("id:probes-tool-privacy").unwrap();
            app.wait_for(tr.probes.privacy_check_label).unwrap();
            assert!(bounds(&app, tr.probes.privacy_check_label).size.width.0 < CONTENT_MAX_WIDTH);
            app.press(p.home).unwrap();
            app.press(tr.dashboard.sites).unwrap();
            app.wait_for(tr.probes.sites).unwrap();
        }
        if page == p.settings {
            app.set_viewport(nsh_core::Size::new(px(1450.), px(840.)))
                .unwrap();
            app.wait_for("id:settings-page-general").unwrap();
            assert!(app.shows(tr.language.title));
            assert!(app.shows(tr.settings.system.login));
            assert!(!app.shows(tr.settings.system.fail_closed));
            let bounds = |app: &nsh_testing::Headless, label: &str| {
                app.screen().layout(label).unwrap().unwrap().bounds
            };
            let settings_scroll = bounds(&app, "id:settings-scroll");
            assert!(
                (settings_scroll.origin.x.0 + settings_scroll.size.width.0 - 1450.).abs() <= 1.
            );
            // Network tab omits System Proxy and TUN toggles (they live on Home and Tray).
            app.press(tr.settings.tab_network).unwrap();
            app.wait_for("id:settings-page-network").unwrap();
            assert!(app.shows(tr.settings.network.port));
            assert!(!app.shows(tr.settings.system.tun));
            // Security & DNS tab hosts Fail Closed with explicit confirmation.
            app.press(tr.settings.tab_security).unwrap();
            app.wait_for("id:settings-page-security").unwrap();
            app.wait_for(tr.settings.system.fail_closed).unwrap();
            if clashlite::network::supported() {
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
            app.press(tr.settings.tab_about).unwrap();
            app.wait_for("id:settings-page-about").unwrap();
            assert!(app.shows(tr.settings.about.license));
        }
        if page == p.home {
            session::set_page(Page::Home);
            session::VISIBLE.store(true, std::sync::atomic::Ordering::Relaxed);
            // The native window handles a pending show request before taking
            // samples. Headless has no window event loop to do this for us.
            let _ = session::take_show();
            let _ = session::take_shell_change();
            let mut sample = session::status().as_ref().clone();
            let amounts = (
                (3_994_320_000u64, 1_718_000_000u64),
                (12_702_000_000u64, 4_059_000_000u64),
            );
            // A summary the service computed lists its days; the default does not.
            sample.traffic = std::sync::Arc::new(clashlite::traffic::Summary {
                today: amounts.0,
                month: amounts.1,
                days: (0..30).map(|day| (day, 0, 0)).collect(),
            });
            let figures = [
                pages::bytes(amounts.0.0),
                pages::bytes(amounts.0.1),
                pages::bytes(amounts.1.0),
                pages::bytes(amounts.1.1),
            ];
            // Include anonymous full-size background children. The Windows
            // workaround kept the frame mounted but replaced such a child.
            let full_size_nodes = |app: &nsh_testing::Headless| {
                let screen = app.screen();
                let frame = screen.layout("id:shell-frame").unwrap().unwrap().bounds;
                screen
                    .layout_nodes()
                    .into_iter()
                    .filter(|node| node.bounds == frame)
                    .map(|node| node.id)
                    .collect::<std::collections::HashSet<_>>()
            };
            let chart_id = |app: &nsh_testing::Headless| {
                let nodes = app.screen().layout_nodes();
                let chart = nodes
                    .iter()
                    .find(|node| node.test_id.as_deref() == Some("home-traffic-chart"))
                    .unwrap();
                nodes
                    .iter()
                    .find(|node| node.parent == chart.id && node.kind == nsh_core::ViewKind::Canvas)
                    .unwrap()
                    .id
            };
            let mounted_chart = chart_id(&app);
            let mounted = full_size_nodes(&app);
            assert!(!mounted.is_empty());
            for n in 1..=2 {
                let down = n * 101;
                std::sync::Arc::make_mut(&mut sample.samples).push_back((down, 0));
                sample.rate = Some(clashlite::core::Rate { down, up: 0 });
                session::note_status(sample.clone());
                let formatted = dashboard::rate(down);
                let (num, unit) = formatted.split_once(' ').unwrap();
                app.wait_for(num).unwrap();
                app.wait_for(unit).unwrap();
                app.wait_for(&figures[0]).unwrap();
                assert!(!session::take_shell_change());
                assert_eq!(full_size_nodes(&app), mounted);
                assert_eq!(chart_id(&app), mounted_chart);
            }
            let bounds = |app: &nsh_testing::Headless, label: &str| {
                app.screen()
                    .layout(label)
                    .unwrap()
                    .unwrap_or_else(|| panic!("missing {label}"))
                    .bounds
            };
            let assert_figures_clear = |app: &nsh_testing::Headless| {
                let rects: Vec<_> = figures.iter().map(|label| bounds(app, label)).collect();
                for (i, a) in rects.iter().enumerate() {
                    for (j, b) in rects.iter().enumerate().skip(i + 1) {
                        let overlap = a.origin.x.0 < b.origin.x.0 + b.size.width.0
                            && b.origin.x.0 < a.origin.x.0 + a.size.width.0
                            && a.origin.y.0 < b.origin.y.0 + b.size.height.0
                            && b.origin.y.0 < a.origin.y.0 + a.size.height.0;
                        assert!(
                            !overlap,
                            "{} overlaps {}: {a:?} {b:?}",
                            figures[i], figures[j]
                        );
                    }
                }
                for [down, up] in rects.as_chunks::<2>().0 {
                    assert!(down.origin.x.0 + down.size.width.0 <= up.origin.x.0);
                }
                assert!(
                    bounds(app, tr.dashboard.live_down).origin.y.0
                        < bounds(app, tr.dashboard.live_up).origin.y.0
                );
            };
            let assert_stacked = |app: &nsh_testing::Headless| {
                let service = bounds(app, "id:home-service");
                let traffic = bounds(app, "id:home-traffic");
                assert!(
                    (service.origin.x.0 - traffic.origin.x.0).abs() <= 1.,
                    "service and traffic share the full width: {service:?} {traffic:?}"
                );
                assert!(
                    (service.size.width.0 - traffic.size.width.0).abs() <= 1.,
                    "service and traffic share the same width: {service:?} {traffic:?}"
                );
                assert!(
                    traffic.origin.y.0 >= service.origin.y.0 + service.size.height.0,
                    "traffic sits below service: {service:?} {traffic:?}"
                );
                for (above, below) in [
                    ("id:home-ip", "id:home-subscription"),
                    ("id:home-groups", "id:home-sites"),
                ] {
                    let a = bounds(app, above);
                    let b = bounds(app, below);
                    assert!(
                        (b.origin.x.0 - a.origin.x.0).abs() <= 1.,
                        "{below} is not in the same column as {above}: {a:?} {b:?}"
                    );
                    let gap = b.origin.y.0 - (a.origin.y.0 + a.size.height.0);
                    assert!(
                        (gap - 16.).abs() <= 1.,
                        "{above} -> {below} leaves {gap} instead of the column gap"
                    );
                }
                let ip = bounds(app, "id:home-ip");
                let groups = bounds(app, "id:home-groups");
                assert!(
                    ip.origin.x.0 < groups.origin.x.0,
                    "ip column sits left of groups column: {ip:?} {groups:?}"
                );
                assert!(
                    app.screen().layout("id:home-protection").unwrap().is_none(),
                    "protection card must be removed"
                );
            };
            assert_stacked(&app);
            assert_figures_clear(&app);
            app.set_viewport(nsh_core::Size::new(px(1195.), px(861.)))
                .unwrap();
            app.wait_until(
                "home service and traffic stay full-width at medium window",
                std::time::Duration::from_secs(2),
                |screen| {
                    let service = screen.layout("id:home-service").ok().flatten();
                    let traffic = screen.layout("id:home-traffic").ok().flatten();
                    matches!(
                        (service, traffic),
                        (Some(s), Some(t))
                            if (s.bounds.origin.x.0 - t.bounds.origin.x.0).abs() <= 1.
                                && t.bounds.origin.y.0 >= s.bounds.origin.y.0 + s.bounds.size.height.0
                    )
                },
            )
            .unwrap();
            assert_figures_clear(&app);
            assert_stacked(&app);
            app.set_viewport(nsh_core::Size::new(px(903.), px(931.)))
                .unwrap();
            app.wait_until(
                "traffic below service in a single column",
                std::time::Duration::from_secs(2),
                |screen| {
                    let service = screen.layout("id:home-service").ok().flatten();
                    let traffic = screen.layout("id:home-traffic").ok().flatten();
                    matches!((service, traffic), (Some(s), Some(t))
                        if t.bounds.origin.y.0 >= s.bounds.origin.y.0 + s.bounds.size.height.0)
                },
            )
            .unwrap();
            assert_figures_clear(&app);
            app.set_viewport(nsh_core::Size::new(px(1450.), px(840.)))
                .unwrap();
            app.wait_until(
                "home returns to the wide layout",
                std::time::Duration::from_secs(2),
                |screen| {
                    let ip = screen.layout("id:home-ip").ok().flatten();
                    let groups = screen.layout("id:home-groups").ok().flatten();
                    matches!(
                        (ip, groups),
                        (Some(l), Some(r)) if l.bounds.origin.x.0 < r.bounds.origin.x.0
                    )
                },
            )
            .unwrap();
            let same = |a: f32, b: f32| (a - b).abs() <= 0.5;
            let with_data = bounds(&app, "id:home-traffic").size.height.0;
            let with_data_chart = bounds(&app, "id:home-traffic-chart");
            let samples = sample.samples.clone();
            let computed = sample.traffic.clone();
            std::sync::Arc::make_mut(&mut sample.samples).clear();
            sample.rate = None;
            session::note_status(sample.clone());
            app.wait_for_gone(&dashboard::rate(202), std::time::Duration::from_secs(2))
                .unwrap();
            // Without samples the chart keeps its grid and its size instead of
            // shrinking around a waiting label, so the card stays put.
            assert!(same(
                bounds(&app, "id:home-traffic").size.height.0,
                with_data
            ));
            let chart = bounds(&app, "id:home-traffic-chart");
            assert!(same(chart.size.height.0, with_data_chart.size.height.0));
            assert!(same(chart.size.width.0, with_data_chart.size.width.0));
            assert_eq!(
                app.screen()
                    .layout_nodes()
                    .into_iter()
                    .filter(|node| {
                        node.text.is_some()
                            && node.bounds.origin.y.0 >= chart.origin.y.0
                            && node.bounds.origin.y.0 < chart.origin.y.0 + chart.size.height.0
                            && node.bounds.origin.x.0 >= chart.origin.x.0
                            && node.bounds.origin.x.0 < chart.origin.x.0 + chart.size.width.0
                    })
                    .count(),
                0,
                "the empty chart carries no label"
            );
            // Totals the service has not computed yet are unknown, not zero.
            sample.traffic = std::sync::Arc::new(Default::default());
            session::note_status(sample.clone());
            app.wait_until(
                "unknown totals read as dashes",
                std::time::Duration::from_secs(2),
                |screen| screen.count("id:home-traffic-summary >> text:—").ok() == Some(4),
            )
            .unwrap();
            assert!(!app.shows(&figures[0]));
            assert!(same(
                bounds(&app, "id:home-traffic").size.height.0,
                with_data
            ));
            sample.traffic = computed;
            sample.samples = samples;
            sample.rate = Some(clashlite::core::Rate { down: 202, up: 0 });
            session::note_status(sample.clone());
            let formatted = dashboard::rate(202);
            let (num, unit) = formatted.split_once(' ').unwrap();
            app.wait_for(num).unwrap();
            app.wait_for(unit).unwrap();
            app.wait_for(&figures[0]).unwrap();
            sample.network_error = Some("offline".into());
            session::note_status(sample.clone());
            assert!(session::take_shell_change());
            sample.network_error = None;
            session::note_status(sample);
            session::VISIBLE.store(false, std::sync::atomic::Ordering::Relaxed);
            assert!(!app.shows("重启"));
            // The default compact switch and the mode pill are on the home card.
            // Judge the style by the controls it actually shows, not by size:
            // the standard switch is a label with a toggle track and no icon,
            // the compact button adds the icon, and the detailed style adds
            // the status line (here the inactive detail) under the name.
            let system_detail: &'static str = if cfg!(target_os = "macos") {
                tr.home.takeover_off
            } else {
                tr.common.off
            };
            let switch_has = |screen: &nsh_testing::Screen| -> (bool, bool) {
                let nodes = screen.layout_nodes();
                let Some(root) = nodes
                    .iter()
                    .find(|n| n.test_id.as_deref() == Some("home-switch-system"))
                else {
                    return (false, false);
                };
                let root_id = root.id;
                let mut has_icon = false;
                let mut has_detail = false;
                for node in &nodes {
                    let mut current = node;
                    let mut inside = false;
                    loop {
                        if current.id == root_id {
                            inside = true;
                            break;
                        }
                        let Some(parent) = nodes.iter().find(|p| p.id == current.parent) else {
                            break;
                        };
                        current = parent;
                    }
                    if !inside {
                        continue;
                    }
                    // The SVG glyph mounts as a canvas; the standard
                    // switch's toggle track is plain views without one.
                    has_icon |= node.kind == nsh_core::ViewKind::Canvas;
                    has_detail |= node
                        .text
                        .as_ref()
                        .is_some_and(|t| t.text.visible_text().trim() == system_detail);
                }
                (has_icon, has_detail)
            };
            assert!(app.screen().layout("id:home-mode-bar").unwrap().is_some());
            assert_eq!(
                switch_has(app.screen()),
                (true, false),
                "default style is the compact button: icon, no status line"
            );
            app.press(tr.shell.edit_cards).unwrap();
            app.wait_for(tr.dashboard.customize).unwrap();
            app.press(&format!("id:card-options >> {}", tr.dashboard.sites))
                .unwrap();
            app.wait_for_gone("id:home-sites", std::time::Duration::from_secs(2))
                .unwrap();
            app.press(tr.dashboard.proxy_switch_standard).unwrap();
            app.wait_until(
                "standard switch style",
                std::time::Duration::from_secs(2),
                |screen| switch_has(screen) == (false, false),
            )
            .unwrap();
            app.press(tr.dashboard.proxy_switch_detailed).unwrap();
            app.wait_until(
                "detailed switch style",
                std::time::Duration::from_secs(2),
                |screen| switch_has(screen) == (true, true),
            )
            .unwrap();
            app.press(tr.dashboard.reset).unwrap();
            app.wait_until(
                "default switch style restored",
                std::time::Duration::from_secs(2),
                |screen| switch_has(screen) == (true, false),
            )
            .unwrap();
            app.press(tr.common.close).unwrap();
            app.wait_for_gone(tr.dashboard.customize, std::time::Duration::from_secs(2))
                .unwrap();
            app.wait_for(tr.common.system_proxy).unwrap();
        }
        if page == p.links {
            app.wait_for("row-0.test").unwrap();
            // macOS can retain row zero as a measurement row in the test tree.
            // At this viewport the compact rows are 64 points tall.
            assert!(!app.shows("row-62.test"));
            app.scroll("text:row-0.test", px(4200.)).unwrap();
            app.wait_for("row-62.test").unwrap();
            app.wait_for_gone("text:row-3.test", std::time::Duration::from_secs(5))
                .unwrap();
            app.press(tr.links.sort_default).unwrap();
            app.wait_for("row-4999.test").unwrap();
            app.press(tr.links.pause).unwrap();
            app.wait_for(tr.links.resume).unwrap();
            session::note_flows((0, Ok(Vec::new())));
            assert_eq!(session::flows().0.len(), 5000);
            app.press(tr.links.resume).unwrap();
            app.wait_for(tr.links.pause).unwrap();
        }
        if page == p.proxy {
            app.wait_for("HENET").unwrap();
            // Subscription URL/file badge and legacy toolbar controls are removed.
            assert!(!app.shows("demo.yaml"));
            assert!(!app.shows(tr.groups.probe_settings));
            // Rule mode shows independent keycaps and immediately opens the active group's board.
            app.wait_for("id:proxy-keycap-0").unwrap();
            app.wait_for("id:proxy-node-search").unwrap();
            app.wait_for("id:proxy-region-bar").unwrap();
            app.wait_for("HK-01").unwrap();
            app.wait_for("SG-01").unwrap();
            app.press("id:proxy-test-delay").unwrap();
            // Per-group hide-timeouts filters out timed-out nodes without hiding the group.
            app.press("id:proxy-filter-hide").unwrap();
            app.wait_for_gone("HK-01", std::time::Duration::from_secs(2))
                .unwrap();
            assert!(app.shows("HENET"));
            assert!(app.shows("SG-01"));
            app.press("id:proxy-filter-hide").unwrap();
            app.wait_for("HK-01").unwrap();
        }
        if page == p.logs {
            let bounds = app
                .screen()
                .layout("id:logs-scroll")
                .unwrap()
                .unwrap()
                .bounds;
            assert!((bounds.origin.x.0 + bounds.size.width.0 - 980.).abs() <= 1.);
            app.press("id:logs-level-trigger").unwrap();
            app.press("ERROR").unwrap();
            app.wait_for(tr.common.no_records).unwrap();
            app.press("id:logs-level-trigger").unwrap();
            app.press(tr.logs.all_levels).unwrap();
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
            let profile = dir.join("targets.yaml");
            std::fs::write(&profile,"proxy-groups: [{name: 测试组, type: select, proxies: [DIRECT]}]\nrules: ['MATCH,测试组']\n").unwrap();
            session::note_groups(clashlite::proxy::read_profile(&profile, true));
            app.press("id:add-route").unwrap();
            let r = &tr.rules;
            let combobox = format!("role:combobox[{}]", r.target);
            app.wait_for(r.editor_title).unwrap();
            app.wait_for("id:modal-backdrop").unwrap();
            assert!(!app.shows("GitHub"));
            app.press(&combobox).unwrap();
            app.press("role:option[测试组]").unwrap();
            app.wait_for_gone("role:option[测试组]", std::time::Duration::from_secs(2))
                .unwrap();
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
}

#[test]
fn home_dashboard_layout_live_rates_and_switch_styles() {
    let _session = preview_session();
    let dir = tempfile::tempdir().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    session::bind_commands(tx);
    let (mut app, _path, _saved, initial) = start_demo_app(dir.path());
    app.wait_for("id:library-card-menu-1").unwrap();
    // A preceding update dialog can leave this flag set in a shared process.
    session::ask_show();
    navigate_demo_pages(app, dir.path(), &[t().pages.home]);
    session::note_status(initial.as_ref().clone());
    let commands: Vec<_> = rx.try_iter().collect();
    assert!(
        commands
            .iter()
            .any(|m| matches!(m, Message::Set(Change::Dashboard(layout)) if !layout.sites))
    );
}

#[test]
fn home_delay_port_copy_and_title_navigation() {
    use clashlite::proxy::{Group, Node, ProxyMode, Snapshot};
    let _session = preview_session();
    let dir = tempfile::tempdir().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    session::bind_commands(tx);
    let (mut app, _path, saved, _initial) = start_demo_app(dir.path());
    app.wait_for("id:library-card-menu-1").unwrap();
    let tr = t();

    // Unavailable port hides copy button.
    let mut s = saved;
    s.phase = Phase::Running;
    s.mode = ProxyMode::Rule;
    s.http_port = None;
    let mut snap = Snapshot::default();
    snap.groups.push(Group {
        name: "Proxy".into(),
        kind: "Selector".into(),
        now: "SG-01".into(),
        members: vec!["SG-01".into(), "JP-01".into()],
        ..Group::default()
    });
    snap.nodes.insert(
        "SG-01".into(),
        Node {
            kind: "Shadowsocks".into(),
            delay: None,
            ..Node::default()
        },
    );
    snap.nodes.insert(
        "JP-01".into(),
        Node {
            kind: "Shadowsocks".into(),
            delay: Some(42),
            ..Node::default()
        },
    );
    session::note_status(s.clone());
    session::note_groups(Ok(snap.clone()));
    app.press(tr.pages.home).unwrap();
    app.wait_for("id:home-service").unwrap();
    app.wait_for("id:home-port-empty").unwrap();
    assert!(!app.shows("id:home-port-copy"));
    app.wait_for(tr.home.click_test_delay).unwrap();

    // Shifted running port is copyable and does not trigger delay test.
    s.http_port = Some(17890);
    if let Some(mut card) = s.library.cards.first().cloned() {
        card.id = 99;
        card.name = "remote-sub".into();
        card.remote = true;
        card.active = true;
        card.updated = 0;
        card.nodes = Some(12);
        s.library.cards.push(card);
    }
    for card in &mut s.library.cards {
        if card.id != 99 {
            card.active = false;
        }
    }
    session::note_status(s.clone());
    session::note_groups(Ok(snap.clone()));
    app.press(tr.pages.files).unwrap();
    app.press(tr.pages.home).unwrap();
    app.wait_for("id:home-port-copy").unwrap();
    app.wait_for("id:home-subscription-refresh").unwrap();
    while rx.try_recv().is_ok() {}
    app.press("id:home-port-copy").unwrap();
    let cmds: Vec<_> = rx.try_iter().collect();
    assert!(
        !cmds.iter().any(|m| matches!(m, Message::Proxy(_))),
        "copying port must not trigger delay test or node switch"
    );

    // Testing state disables duplicate clicks; switching node ignores stale delay_node.
    s.delay_node = Some("SG-01".into());
    session::note_status(s.clone());
    session::note_groups(Ok(snap.clone()));
    app.press(tr.pages.files).unwrap();
    app.press(tr.pages.home).unwrap();
    app.wait_for(tr.home.testing_delay).unwrap();
    snap.groups[0].now = "JP-01".into();
    session::note_groups(Ok(snap.clone()));
    app.press(tr.pages.files).unwrap();
    app.press(tr.pages.home).unwrap();
    app.wait_for("42 ms").unwrap();
    assert!(!app.shows(tr.home.testing_delay));

    // Failed delay (0) shows retryable state.
    s.delay_node = None;
    snap.nodes.get_mut("JP-01").unwrap().delay = Some(0);
    session::note_status(s);
    session::note_groups(Ok(snap));
    app.press(tr.pages.files).unwrap();
    app.press(tr.pages.home).unwrap();
    app.wait_for(tr.home.delay_failed).unwrap();

    // Clicking groups heading navigates to Proxy page.
    app.press("id:home-groups-title").unwrap();
    app.wait_for(tr.groups.title).unwrap();
}

#[test]
fn settings_cards_layout_and_fail_closed_dialog() {
    let _session = preview_session();
    let dir = tempfile::tempdir().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    session::bind_commands(tx);
    let (mut app, _path, _saved, initial) = start_demo_app(dir.path());
    app.wait_for("id:library-card-menu-1").unwrap();
    navigate_demo_pages(app, dir.path(), &[t().pages.settings]);
    session::note_status(initial.as_ref().clone());
    let commands: Vec<_> = rx.try_iter().collect();
    assert_eq!(
        commands
            .iter()
            .filter(|m| matches!(m, Message::Set(Change::FailClosed(false))))
            .count(),
        usize::from(clashlite::network::supported())
    );
}

#[test]
fn settings_groups_are_split_by_one_hairline_and_keep_standard_rows() {
    let _session = preview_session();
    let dir = tempfile::tempdir().unwrap();
    let (tx, _rx) = std::sync::mpsc::channel();
    session::bind_commands(tx);
    let (mut app, _path, _saved, initial) = start_demo_app(dir.path());
    app.wait_for("id:library-card-menu-1").unwrap();
    let tr = t();
    app.set_viewport(nsh_core::Size::new(px(1450.), px(840.)))
        .unwrap();
    app.press(tr.pages.settings).unwrap();
    app.wait_for("id:settings-page-general").unwrap();

    // Top border width, its alpha, then the frame of each group, top to bottom.
    let groups = |app: &nsh_testing::Headless| {
        (0..app.screen().count("id:settings-group").unwrap())
            .map(|index| {
                let selector = format!("id:settings-group >> nth={index}");
                let screen = app.screen();
                let frame = screen.layout(&selector).unwrap().unwrap().bounds;
                let style = screen.view_style(&selector).unwrap().unwrap();
                (
                    style.border_widths[0].0,
                    (style.border_colors[0] & 0xff) as u8,
                    frame.origin.x.0,
                    frame.origin.y.0,
                    frame.size.width.0,
                    frame.size.height.0,
                )
            })
            .collect::<Vec<_>>()
    };
    // Every group after the first carries one faint hairline across both
    // columns, with the same air above and below it.
    let check = |app: &nsh_testing::Headless, page: &str, expected: usize| {
        let is_about = page == "id:settings-page-about";
        let page = app.screen().layout(page).unwrap().unwrap().bounds;
        let groups = groups(app);
        assert_eq!(groups.len(), expected);
        for (index, group) in groups.iter().enumerate() {
            let (border, alpha, x, y, width, _) = *group;
            assert!((x - page.origin.x.0).abs() <= 1., "group {index} at {x}");
            assert!(
                (width - page.size.width.0).abs() <= 1.,
                "group {index} is {width} wide"
            );
            if index == 0 {
                if is_about {
                    assert_eq!(border, 1., "about hero is separated by a hairline");
                    assert_eq!(alpha, 36, "group 0: 14% of the muted colour");
                } else {
                    assert_eq!(border, 0., "the first group needs no hairline");
                }
                continue;
            }
            let (_, _, _, above, _, height) = groups[index - 1];
            assert_eq!(border, 1., "group {index}");
            assert_eq!(alpha, 36, "group {index}: 14% of the muted colour");
            assert!(
                (y - above - height - 16.).abs() <= 1.,
                "group {index} starts {} below the previous one",
                y - above - height
            );
        }
        groups
    };
    let button_row = |app: &nsh_testing::Headless, label: &str| {
        app.screen()
            .layout(&format!("role:button[{label}]"))
            .unwrap()
            .unwrap()
            .bounds
    };

    // Data: the backup group opens with its explanation and standard rows
    // instead of a second copy of its heading.
    app.press(tr.settings.tab_data).unwrap();
    app.wait_for("id:settings-page-data").unwrap();
    let data = check(&app, "id:settings-page-data", 3);
    let headings = app
        .screen()
        .layout_nodes()
        .into_iter()
        .filter(|n| {
            n.text
                .as_ref()
                .is_some_and(|t| t.text.visible_text().trim() == tr.files.backup.title)
        })
        .count();
    assert_eq!(headings, 1);
    let links = button_row(&app, tr.files.backup.links);
    assert!((links.size.height.0 - 44.).abs() <= 1.);
    assert!(links.origin.y.0 >= data[0].3 && links.origin.y.0 < data[0].3 + data[0].5);

    // About: the update group follows the centered hero with a hairline above it.
    app.press(tr.settings.tab_about).unwrap();
    app.wait_for("id:settings-page-about").unwrap();
    let about = check(&app, "id:settings-page-about", 3);
    if clashlite::IS_RELEASE {
        let auto = button_row(&app, tr.update.auto_check);
        assert!((auto.size.height.0 - 44.).abs() <= 1.);
        let mirror = app
            .screen()
            .layout(&format!("text:{}", tr.update.mirror))
            .unwrap()
            .unwrap()
            .bounds;
        assert!(auto.origin.y.0 >= about[0].3);
        assert!(mirror.origin.y.0 + mirror.size.height.0 <= about[0].3 + about[0].5 + 1.);
    } else {
        let latest = app
            .screen()
            .layout(&format!("text:{}", tr.update.latest))
            .unwrap()
            .unwrap()
            .bounds;
        assert!(latest.origin.y.0 >= about[0].3);
        assert!(!app.shows(tr.update.auto_check));
        assert!(!app.shows(tr.update.mirror));
    }

    // Stacked layout keeps a hairline between the groups.
    app.set_viewport(nsh_core::Size::new(px(640.), px(720.)))
        .unwrap();
    app.press(tr.settings.tab_data).unwrap();
    app.wait_for("id:settings-page-data").unwrap();
    check(&app, "id:settings-page-data", 3);
    session::note_status(initial.as_ref().clone());
}

fn menu_demo_card() -> clashlite::subscriptions::Card {
    clashlite::subscriptions::Card {
        draft: None,
        missing_targets: vec![],
        interval: None,
        via: clashlite::subscriptions::FetchVia::Auto,
        user_agent: None,
        timeout_secs: None,
        routes: clashlite::routing::Routes::default(),
        id: 1,
        name: "Demo".into(),
        origin: "https://example.com/sub".into(),
        local: None,
        remote: true,
        active: true,
        updated: 0,
        nodes: Some(4),
        usage: None,
    }
}

#[test]
fn node_and_group_hold_menus_ignore_drag_and_never_switch_on_release() {
    use clashlite::proxy::{Group, Node, ProxyMode, Request, Snapshot};
    use nsh_testing::{TouchAction, TouchPointer};
    let _guard = preview_session();
    install_demo_session();
    let initial = session::status();
    let saved = session::groups();
    let (tx, rx) = std::sync::mpsc::channel();
    session::bind_commands(tx);
    let mut status = clashlite::service::Status {
        phase: Phase::Running,
        mode: ProxyMode::Rule,
        yaml: "fixture.yaml".into(),
        ..Default::default()
    };
    status.library.cards.push(menu_demo_card());
    session::note_status(status);
    let mut snap = Snapshot::default();
    const LONG_NODE: &str =
        "Beta · 测试节点 · 日本东京 · 香港中转 · 专用线路 · IPv6 · 低延迟 · 完整节点名称末尾 2026";
    let names = ["Alpha", LONG_NODE];
    snap.groups.push(Group {
        name: "Region".into(),
        kind: "Selector".into(),
        now: "Alpha".into(),
        fixed: true,
        members: names.iter().map(|name| name.to_string()).collect(),
    });
    for name in names {
        snap.nodes.insert(
            name.to_owned(),
            Node {
                kind: "ss".into(),
                udp: true,
                delay: Some(21),
            },
        );
    }
    session::note_groups(Ok(snap.clone()));
    #[component]
    fn MenuPreview() -> impl IntoElement {
        view()
            .w_full()
            .h_full()
            .child(pages::proxies(Inputs::new(), signal(Page::Proxy)))
    }
    let config = || nsh_engine::EngineConfig {
        viewport: nsh_core::Size::new(px(360.), px(800.)),
        ui_sets: vec![widget_registry()],
        ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<MenuPreview>())
    };
    let gt = &t().groups;
    for (target, action, id) in [
        (LONG_NODE, gt.test_delay, "id:node-menu-test-delay"),
        ("Region", gt.unpin, "id:group-menu-unpin"),
        (LONG_NODE, gt.node_details, "id:node-menu-node-details"),
        ("Region", t().custom.new_chain, "id:group-menu-new-chain"),
        (
            "Region",
            gt.copy_current_node,
            "id:group-menu-copy-current-node",
        ),
        (LONG_NODE, gt.copy_node_name, "id:node-menu-copy-node-name"),
    ] {
        let mut app = nsh_testing::Headless::start(config()).unwrap();
        app.wait_for(target).unwrap();
        let down = || TouchAction::Down {
            target: target.to_owned(),
            position: None,
        };
        let hold = || TouchAction::Pause {
            duration: Some(std::time::Duration::from_millis(510)),
        };
        app.touch(&[TouchPointer::new(
            1,
            vec![
                down(),
                TouchAction::Move {
                    position: nsh_core::Point::new(px(0.), px(-65.)),
                },
                hold(),
                TouchAction::Up,
            ],
        )])
        .unwrap();
        let copy = if target == LONG_NODE {
            gt.copy_node_name
        } else {
            gt.copy_current_node
        };
        assert!(!app.shows(copy));
        app.touch(&[TouchPointer::new(2, vec![down(), hold(), TouchAction::Up])])
            .unwrap();
        app.wait_for(copy).unwrap();
        app.wait(std::time::Duration::from_millis(300)).unwrap();
        assert!(
            !rx.try_iter()
                .any(|m| matches!(m, Message::Proxy(Request::Select(..))))
        );
        app.press(id).unwrap();
        if action == copy {
            app.wait(std::time::Duration::from_millis(90)).unwrap();
            assert_eq!(
                app.screen().clipboard(),
                Some(if target == LONG_NODE {
                    LONG_NODE
                } else {
                    "Alpha"
                })
            );
        } else if action == gt.test_delay {
            assert!(
                rx.try_iter().any(
                    |m| matches!(m, Message::Proxy(Request::NodeDelay(id)) if id == LONG_NODE)
                )
            );
        } else if action == gt.unpin {
            assert!(
                rx.try_iter()
                    .any(|m| matches!(m, Message::Proxy(Request::Unpin(id)) if id == "Region"))
            );
        } else if action == gt.node_details {
            app.wait_for(gt.detail_selected).unwrap();
            let name = app
                .screen()
                .layout("id:node-detail-full-name")
                .unwrap()
                .unwrap()
                .bounds;
            assert!(
                name.size.height.0 > 42. && name.size.width.0 <= 360.,
                "{name:?}"
            );
        } else {
            app.wait_for("id:chain-name-input").unwrap();
        }
    }
    let mut orphan = session::status().as_ref().clone();
    orphan.library.cards.clear();
    session::note_status(orphan);
    session::note_groups(Ok(snap));
    let mut app = nsh_testing::Headless::start(config()).unwrap();
    app.wait_for("Region").unwrap();
    app.long_press("Region").unwrap();
    app.wait_for(gt.copy_current_node).unwrap();
    assert!(app.press("id:group-menu-new-chain").is_err());
    assert!(!app.shows("id:chain-name-input"));
    session::note_status((*initial).clone());
    session::note_groups(Ok(saved.as_deref().cloned().unwrap_or_default()));
}

#[test]
fn proxy_expanded_nodes_virtualize_by_row() {
    let _session = preview_session();
    let dir = tempfile::tempdir().unwrap();
    let (tx, _rx) = std::sync::mpsc::channel();
    session::bind_commands(tx);
    let (mut app, _path, _saved, _initial) = start_demo_app(dir.path());
    let mut snap = clashlite::proxy::Snapshot::default();
    snap.groups.push(clashlite::proxy::Group {
        name: "G1".into(),
        kind: "Selector".into(),
        now: "Node-000".into(),
        fixed: false,
        members: (0..200).map(|n| format!("Node-{n:03}")).collect(),
    });
    for n in 0..200 {
        snap.nodes.insert(
            format!("Node-{n:03}"),
            clashlite::proxy::Node {
                kind: "ss".into(),
                udp: true,
                delay: Some(42),
            },
        );
    }
    session::note_groups(Ok(snap));
    app.set_viewport(nsh_core::Size::new(px(980.), px(650.)))
        .unwrap();
    app.press(t().pages.proxy).unwrap();
    app.wait_for("G1").unwrap();
    app.wait_for("Node-000").unwrap();
    app.wait_for(t().groups.expand).unwrap();
    app.press(t().groups.expand).unwrap();
    app.wait_for(t().groups.collapse).unwrap();
    app.wait_for("Node-000").unwrap();
    // Only rows near the viewport are mounted; far rows appear on scroll.
    assert!(!app.shows("Node-199"));
    app.press(t().groups.collapse).unwrap();
    app.wait_for(t().groups.expand).unwrap();
}

#[test]
fn proxy_layout_toggle_switches_between_cards_and_list() {
    let _session = preview_session();
    let dir = tempfile::tempdir().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    session::bind_commands(tx);
    let (mut app, _path, _saved, _initial) = start_demo_app(dir.path());
    let long_name = "HK-IPLC-01-UltraLongNodeNameForListViewVerification";
    let mut snap = clashlite::proxy::Snapshot::default();
    let mut members = vec![long_name.to_owned()];
    members.extend((1..120).map(|n| format!("Node-{n:03}")));
    snap.groups.push(clashlite::proxy::Group {
        name: "G1".into(),
        kind: "Selector".into(),
        now: long_name.into(),
        fixed: false,
        members,
    });
    for name in &snap.groups[0].members {
        snap.nodes.insert(
            name.clone(),
            clashlite::proxy::Node {
                kind: "Trojan".into(),
                udp: true,
                delay: Some(36),
            },
        );
    }
    session::note_groups(Ok(snap));
    app.set_viewport(nsh_core::Size::new(px(980.), px(650.)))
        .unwrap();
    app.press(t().pages.proxy).unwrap();
    app.wait_for("G1").unwrap();
    app.wait_for("id:proxy-layout-toggle").unwrap();
    while rx.try_recv().is_ok() {}

    app.press("id:proxy-layout-toggle").unwrap();
    app.wait_for(long_name).unwrap();
    assert!(
        std::iter::from_fn(|| rx.try_recv().ok())
            .any(|m| matches!(m, Message::Set(Change::NodeListView(true)))),
        "toggling layout should persist node_list_view=true"
    );

    app.wait_for(t().groups.expand).unwrap();
    app.press(t().groups.expand).unwrap();
    app.wait_for(t().groups.collapse).unwrap();
    assert!(!app.shows("Node-119"));
    app.press(t().groups.collapse).unwrap();
    app.wait_for(t().groups.expand).unwrap();

    app.press("id:proxy-layout-toggle").unwrap();
    assert!(
        std::iter::from_fn(|| rx.try_recv().ok())
            .any(|m| matches!(m, Message::Set(Change::NodeListView(false)))),
        "toggling layout again should persist node_list_view=false"
    );
}

#[test]
fn proxy_links_rules_logs_and_probes_navigation() {
    let _session = preview_session();
    let dir = tempfile::tempdir().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    session::bind_commands(tx);
    let (mut app, _path, _saved, initial) = start_demo_app(dir.path());
    let mut status = session::status().as_ref().clone();
    status.library.cards[0].routes.overrides.push((
        clashlite::routing::Rule {
            scope: String::new(),
            index: 1,
            line: "MATCH,DIRECT".into(),
            category: 0,
        },
        "DIRECT".into(),
    ));
    session::note_status(status);
    app.wait_for("id:library-card-menu-1").unwrap();
    navigate_demo_pages(
        app,
        dir.path(),
        &[
            t().pages.proxy,
            t().pages.links,
            t().pages.rules,
            t().pages.logs,
            t().pages.test,
            t().pages.files,
        ],
    );
    session::note_status(initial.as_ref().clone());
    let commands: Vec<_> = rx.try_iter().collect();
    assert!(commands.into_iter().any(
        |m| matches!(&m, Message::Proxy(clashlite::proxy::Request::Delay(g)) if g == "HENET")
    ));
}

#[test]
fn local_editor_save_and_update_dialogs() {
    let _session = preview_session();
    let dir = tempfile::tempdir().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    session::bind_commands(tx);
    let (mut app, path, _saved, initial) = start_demo_app(dir.path());
    let tr = t();
    std::fs::write(&path, "rules:\r\n  - MATCH,DIRECT\r\n").unwrap();
    app.wait_for("id:library-card-menu-1").unwrap();
    rx.try_iter().for_each(drop);
    let ed = &tr.files.editor;
    app.press("id:library-card-menu-1").unwrap();
    app.wait_for(tr.files.edit_file).unwrap();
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
    use clashlite::updater::{Action, State};
    let pkg: clashlite::updater::Package = serde_json::from_value(serde_json::json!({
      "version":"9.0.0","size":1024,"notes":format!("订阅扩展·测试版本：{}\n{}", "测试更新说明".repeat(30), "测试版本\n".repeat(79)),"installer":true,"tag":"v9.0.0","sha256":""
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
    *available.update = State::Available(pkg.clone());
    // Settings update card: all four action buttons stay on one row.
    let mut card_status = available.clone();
    card_status.update_prompt = false;
    session::note_status(card_status);
    let mut app = preview();
    app.set_viewport(nsh_core::Size::new(px(1200.), px(800.)))
        .unwrap();
    app.press(tr.pages.settings).unwrap();
    app.wait_for(tr.settings.tab_about).unwrap();
    app.press(tr.settings.tab_about).unwrap();
    let anchor = if clashlite::IS_RELEASE {
        tr.update.notes
    } else {
        tr.settings.about.website
    };
    app.wait_for(anchor).unwrap();
    let first = app
        .screen()
        .layout(anchor)
        .unwrap()
        .unwrap()
        .bounds
        .origin
        .y
        .0;
    let labels: &[&str] = if clashlite::IS_RELEASE {
        &[tr.update.notes, tr.update.check]
    } else {
        assert!(!app.shows(tr.update.notes));
        // The hero check button stays visible but disabled in dev builds.
        assert!(app.shows(tr.update.check));
        assert!(app.press("id:about-check-update").is_err());
        &[
            tr.settings.about.website,
            tr.settings.about.source,
            tr.update.releases,
            tr.settings.about.community,
        ]
    };
    let nodes = app.screen().layout_nodes();
    let first_text_y = nodes
        .iter()
        .find(|n| {
            n.text
                .as_ref()
                .is_some_and(|t| t.text.visible_text().trim() == anchor)
        })
        .map(|n| n.bounds.origin.y.0)
        .unwrap_or(first);
    for &label in labels {
        assert!(
            nodes.iter().any(|n| {
                n.text
                    .as_ref()
                    .is_some_and(|t| t.text.visible_text().trim() == label)
                    && (n.bounds.origin.y.0 - first_text_y).abs() <= 2.
            }),
            "{label} is not on the same row"
        );
    }
    drop(app);
    session::note_status(available.clone());
    let mut app = preview();
    app.set_viewport(nsh_core::Size::new(
        px(MIN_WINDOW_WIDTH),
        px(MIN_WINDOW_HEIGHT),
    ))
    .unwrap();
    app.wait_for(tr.update.download).unwrap();
    app.wait_for("id:update-note-0").unwrap();
    app.wait_for("id:update-note-79").unwrap();
    let details = app
        .screen()
        .layout("id:update-details")
        .unwrap()
        .unwrap()
        .bounds;
    assert!(details.size.height.0 < MIN_WINDOW_HEIGHT - 100.);
    let download = button(&app, tr.update.download);
    app.scroll("id:update-details", px(100_000.)).unwrap();
    assert_eq!(download, button(&app, tr.update.download));
    let last = app.screen().layout("id:update-note-79").unwrap().unwrap();
    assert!(!last.clipped && !last.hidden, "{last:?}");
    assert!(last.bounds.origin.y.0 + last.bounds.size.height.0 <= MIN_WINDOW_HEIGHT);
    drop(app);
    // On a tall window the list stays about four notes tall instead of stretching to the modal cap.
    let mut app = preview();
    app.set_viewport(nsh_core::Size::new(px(1200.), px(900.)))
        .unwrap();
    app.wait_for(tr.update.download).unwrap();
    let first = app.screen().layout("id:update-note-0").unwrap().unwrap();
    assert!(!first.clipped && !first.hidden, "{first:?}");
    let tall = app
        .screen()
        .layout("id:update-details")
        .unwrap()
        .unwrap()
        .bounds;
    assert!(tall.size.height.0 <= 296., "{tall:?}");
    let download = app
        .screen()
        .layout(tr.update.download)
        .unwrap()
        .unwrap()
        .bounds;
    app.scroll("id:update-details", px(100_000.)).unwrap();
    let last = app.screen().layout("id:update-note-79").unwrap().unwrap();
    assert!(!last.clipped && !last.hidden, "{last:?}");
    let after = app.screen().layout(tr.update.download).unwrap().unwrap();
    assert!(!after.clipped && !after.hidden, "{after:?}");
    assert_eq!(download, after.bounds);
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
    let note_height = |app: &nsh_testing::Headless| {
        app.screen()
            .layout("id:update-note-0")
            .unwrap()
            .unwrap()
            .bounds
            .size
            .height
            .0
    };
    let collapsed = note_height(&app);
    app.press("id:update-note-0").unwrap();
    assert!(note_height(&app) > collapsed);
    assert_eq!(background, button(&app, tr.update.background));
    app.press("id:update-note-0").unwrap();
    assert_eq!(note_height(&app), collapsed);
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
    session::note_status(initial.as_ref().clone());
    assert_eq!(text, "new-rules:\r\n  - MATCH,DIRECT\r\n");
    assert_eq!(
        original,
        clashlite::subscriptions::file_hash("rules:\r\n  - MATCH,DIRECT\r\n")
    );
}
/// Opens the real update dialog with release notes far taller than the window.
/// Run alone with `cargo test --bin clashlite preview_update_dialog_long_notes -- --ignored`.
#[cfg(target_os = "windows")]
#[test]
#[ignore = "opens a real window for visual inspection"]
fn preview_update_dialog_long_notes() {
    let dir = tempfile::tempdir().unwrap();
    session::install(dir.path().to_owned(), true, true);
    let details = [
        "设置页切换卡片和折叠视图时会记住上次的选择，重新打开窗口后仍然保持，主题和语言变化时也不再重建整个页面。",
        "更新弹窗内的更新说明区域现在单独滚动，标题和底部操作按钮保持固定，内容再多也不会把窗口撑出屏幕。",
        "连接页的汇总条改用默认卡片底色，尚未测得的速率显示为中性占位符，不再出现错误的强调色。",
        "发布说明遵循 1. 2. 3. 编号顺序，每一条同时保留标题和详细说明，适配 Windows、macOS 和 Linux。",
    ];
    let mut notes = String::new();
    for n in 1..=48 {
        if n > 1 {
            notes.push('\n');
        }
        notes.push_str(&format!("{n}. 更新项 {n}：{}", details[n % details.len()]));
    }
    let pkg: clashlite::updater::Package = serde_json::from_value(serde_json::json!({
        "version": "0.6.0",
        "size": 12_345_678,
        "notes": notes,
        "installer": true,
        "tag": "v0.6.0",
        "sha256": ""
    }))
    .unwrap();
    let status = clashlite::service::Status {
        update_prompt: true,
        update: Box::new(clashlite::updater::State::Available(pkg)),
        ..Default::default()
    };
    session::note_status(status);
    nsh_platform_windows::set_ui_sets(vec![widget_registry()]);
    let _ = nsh_platform_windows::run_app(
        nsh_platform_windows::AppSource::Rust(nsh_platform_windows::Root::of::<crate::ui::App>()),
        nsh_platform_windows::AppOptions {
            app_id: "app.clashlite.nsh.preview".into(),
            title: "Clash Lite · 更新弹窗预览".into(),
            size: (MIN_WINDOW_WIDTH as i32, MIN_WINDOW_HEIGHT as i32),
            ..Default::default()
        },
    );
}
#[test]
fn windows_asset_dir_prefers_exe_dir_then_dev_manifest() {
    let dir = tempfile::tempdir().unwrap();
    let exe_dir = dir.path().join("install");
    let dev_dir = dir.path().join("repo");
    let exe_path = exe_dir.join("clashlite.exe");
    std::fs::create_dir_all(&exe_dir).unwrap();
    std::fs::create_dir_all(dev_dir.join("assets/fonts")).unwrap();
    std::fs::write(dev_dir.join("assets/fonts/MiSansVF.ttf"), b"dev-font").unwrap();

    assert_eq!(
        resolve_windows_asset_dir(Some(&exe_path), Some(&dev_dir)),
        Some(dev_dir.join("assets"))
    );
    assert_eq!(resolve_windows_asset_dir(Some(&exe_path), None), None);

    std::fs::create_dir_all(exe_dir.join("assets/fonts")).unwrap();
    std::fs::write(exe_dir.join("assets/fonts/MiSansVF.ttf"), b"pkg-font").unwrap();
    assert_eq!(
        resolve_windows_asset_dir(Some(&exe_path), Some(&dev_dir)),
        Some(exe_dir.join("assets"))
    );

    let without = desktop_widget_registry(None);
    assert_eq!(without.asset_files().count(), 0);
    let assets = exe_dir.join("assets");
    let with = desktop_widget_registry(Some(&assets));
    let fonts: Vec<_> = with.scoped_asset_files().collect();
    assert_eq!(fonts.len(), 1);
    assert_eq!(fonts[0].0, &[nsh_core::platform::Os::Windows]);
    assert_eq!(fonts[0].1.uri, "asset:/fonts/MiSansVF.ttf");
    assert_eq!(fonts[0].1.kind, nsh_core::element::AssetKind::Font);
}

#[test]
fn ui_font_stack_is_fixed_to_misans() {
    let stack = shell::ui_font_stack();
    #[cfg(target_os = "macos")]
    {
        assert_eq!(stack, "system-ui, PingFang SC");
        assert!(stack.starts_with("system-ui"));
    }
    #[cfg(not(target_os = "macos"))]
    {
        assert_eq!(
            stack,
            "MiSans VF, MiSans, Inter, Microsoft YaHei UI, PingFang SC, system-ui"
        );
        assert!(stack.starts_with("MiSans VF,"));
    }
    assert!(!stack.contains("Noto"));
    assert!(!stack.contains("Geist"));
    assert!(!stack.contains("Hiragino"));
}

#[test]
fn login_launch_only_tags_the_exact_registered_command() {
    for exe in [
        r"C:\Program Files\Clash Lite\clashlite.exe",
        r"D:\用户\Clash Lite\clashlite.exe",
    ] {
        let command = format!("\"{exe}\"");
        let tagged = format!("{command} --login");
        assert_eq!(
            login_launch_change(&command, exe),
            LoginLaunchChange::Update(tagged.clone())
        );
        assert_eq!(login_launch_change(&tagged, exe), LoginLaunchChange::Keep);
        for current in [
            exe.to_string(),
            format!("{command} --minimized"),
            format!("{command}  --login"),
            format!("{command} --login --extra"),
            format!("{command} "),
            format!("{tagged} "),
            format!("\"{}\"", exe.to_uppercase()),
            r"C:\Program Files\Other\clashlite.exe".into(),
            String::new(),
        ] {
            assert_eq!(
                login_launch_change(&current, exe),
                LoginLaunchChange::Ignore,
                "must leave foreign Run command untouched: {current}"
            );
        }
    }
}

#[test]
fn login_launch_respects_the_run_value_length_limit() {
    let exe = format!("C:\\{}", "a".repeat(248));
    let command = format!("\"{exe}\"");
    let tagged = format!("{command} --login");
    assert!(command.encode_utf16().count() <= 260);
    assert!(tagged.encode_utf16().count() > 260);
    assert_eq!(
        login_launch_change(&command, &exe),
        LoginLaunchChange::Ignore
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
    assert!(!clashlite::preferences::Preferences::default().keep_in_dock);
    assert!(should_show_in_dock(true, false));
    assert!(should_show_in_dock(true, true));
    assert!(!should_show_in_dock(false, false));
    assert!(should_show_in_dock(false, true));
}

#[cfg(target_os = "macos")]
#[component]
fn SettingsPreview() -> impl IntoElement {
    let mut i = Inputs::new();
    let visible = signal(true);
    i.page = signal(Page::Settings);
    let page = i.page;
    let rev = signal(0);
    let collapsed = signal(false);
    shell(visible, page, rev, collapsed, i)
}

#[cfg(target_os = "macos")]
#[test]
fn macos_settings_shows_dock_toggle_on_default_general_tab() {
    let _session = preview_session();
    let config = nsh_engine::EngineConfig {
        ui_sets: vec![widget_registry()],
        ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<SettingsPreview>())
    };
    let mut app = nsh_testing::Headless::start(config).unwrap();
    app.wait_for(t().settings.basic.dock_icon).unwrap();
}

#[test]
fn legacy_studio_page_falls_back_to_home() {
    assert_eq!(pages().len(), 8);
    assert_eq!(
        serde_json::from_str::<Page>(r#""Studio""#).unwrap(),
        Page::Home
    );
}

#[test]
fn library_and_settings_open_feature_panels() {
    let _session = preview_session();
    let original = session::status();
    let mut state = original.as_ref().clone();
    state.library.cards = vec![clashlite::subscriptions::Card {
        draft: None,
        missing_targets: vec![],
        id: 1,
        name: "demo".into(),
        origin: "demo.yaml".into(),
        local: None,
        active: true,
        updated: 0,
        remote: false,
        nodes: None,
        usage: None,
        routes: Default::default(),
        interval: None,
        via: Default::default(),
        user_agent: None,
        timeout_secs: None,
    }];
    session::note_status(state);
    let config = nsh_engine::EngineConfig {
        viewport: nsh_core::Size::new(px(1100.), px(780.)),
        ui_sets: vec![widget_registry()],
        ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<Preview>())
    };
    let mut app = nsh_testing::Headless::start(config).unwrap();
    app.wait_for("id:library-new-menu").unwrap();
    app.wait_for(t().studio.enhance_global).unwrap();
    app.press(t().studio.enhance_global).unwrap();
    app.wait_for("id:enhance-v4-panel").unwrap();
    app.wait_for("id:enhance-empty-card-3").unwrap();
    assert!(!app.shows("id:enhance-editor"));
    app.press("id:enhance-empty-card-3").unwrap();
    app.wait_for("id:enhance-editor").unwrap();
    app.wait_for("JavaScript").unwrap();
    app.press("id:enhance-editor-back").unwrap();
    app.wait_for("id:enhance-list-view").unwrap();
    app.press("id:enhance-close-btn").unwrap();
    app.wait_for(t().studio.enhance_global).unwrap();
    session::note_status(original.as_ref().clone());
    app.press(t().pages.settings).unwrap();
    app.wait_for("id:settings-search-open").unwrap();
    app.press(t().settings.tab_network).unwrap();
    app.wait_for(t().studio.network).unwrap();
    app.press(t().studio.network).unwrap();
    app.wait_for("id:modal-close").unwrap();
    app.press("id:modal-close").unwrap();
    app.wait_for_gone("id:modal-close", std::time::Duration::from_secs(2))
        .unwrap();
    app.press(t().settings.tab_data).unwrap();
    app.wait_for(t().studio.migration).unwrap();
    app.press(t().studio.migration).unwrap();
    app.wait_for(t().studio.back).unwrap();
    app.press(t().studio.back).unwrap();
    app.wait_for_gone(t().studio.back, std::time::Duration::from_secs(2))
        .unwrap();
    app.wait_for("id:settings-search-open").unwrap();
    app.wait_for(t().pages.settings).unwrap();
}

#[test]
fn enhance_v4_editors_and_narrow_viewport_render_cleanly() {
    let _session = preview_session();
    let original = session::status();
    let mut state = original.as_ref().clone();
    state.library.cards = vec![clashlite::subscriptions::Card {
        draft: None,
        missing_targets: vec![],
        id: 1,
        name: "Work".into(),
        origin: "work.yaml".into(),
        local: None,
        active: true,
        updated: 1,
        remote: false,
        nodes: None,
        usage: None,
        routes: Default::default(),
        interval: None,
        via: Default::default(),
        user_agent: None,
        timeout_secs: None,
    }];
    session::note_status(state);
    let config = nsh_engine::EngineConfig {
        viewport: nsh_core::Size::new(px(740.), px(520.)),
        ui_sets: vec![widget_registry()],
        ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<Preview>())
    };
    let mut app = nsh_testing::Headless::start(config).unwrap();
    app.wait_for(t().studio.enhance_global).unwrap();
    app.press(t().studio.enhance_global).unwrap();
    app.wait_for("id:enhance-v4-panel").unwrap();

    // Rule editor card
    app.press("id:enhance-empty-card-0").unwrap();
    app.wait_for("id:enhance-rule-editor").unwrap();
    app.wait_for("id:enhance-rule-value-input").unwrap();
    app.press("id:enhance-editor-back").unwrap();
    app.wait_for("id:enhance-list-view").unwrap();

    // Nodes editor card
    app.press("id:enhance-empty-card-1").unwrap();
    app.wait_for("id:enhance-nodes-editor").unwrap();
    app.press("id:enhance-editor-back").unwrap();
    app.wait_for("id:enhance-list-view").unwrap();

    // Config override editor card
    app.press("id:enhance-empty-card-2").unwrap();
    app.wait_for("id:enhance-config-editor").unwrap();
    app.wait_for("id:enhance-config-path").unwrap();
    app.press("id:enhance-editor-back").unwrap();
    app.wait_for("id:enhance-list-view").unwrap();

    // Script editor card
    app.press("id:enhance-empty-card-3").unwrap();
    app.wait_for("id:enhance-script-editor").unwrap();
    app.wait_for("id:enhance-editor").unwrap();
    app.press("id:enhance-editor-back").unwrap();
    app.wait_for("id:enhance-list-view").unwrap();

    // Close panel via header close button
    app.press("id:enhance-close-btn").unwrap();
    app.wait_for(t().studio.enhance_global).unwrap();
    session::note_status(original.as_ref().clone());
}

#[test]
fn empty_library_shows_icon_toolbar_and_minimal_empty_state() {
    let _session = preview_session();
    session::note_status(clashlite::service::Status::default());
    let config = nsh_engine::EngineConfig {
        ui_sets: vec![widget_registry()],
        ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<Preview>())
    };
    let mut app = nsh_testing::Headless::start(config).unwrap();
    app.wait_for("id:library-empty").unwrap();
    app.wait_for(t().files.empty).unwrap();
    app.wait_for("id:library-url-input").unwrap();
    app.wait_for("id:library-paste").unwrap();
    app.wait_for("id:library-import").unwrap();
    app.wait_for("id:library-new-menu").unwrap();
    assert!(!app.shows("id:library-onboarding-begin"));
    // Pressing import with an empty input shows the floating warning toast.
    app.press("id:library-import").unwrap();
    let link_required = toast::clean_toast_text(t().files.link_required);
    app.wait_for(&link_required).unwrap();
    // Pressing paste with a link fills the input, clears the warning, and reveals clear.
    app.set_clipboard(Some("https://example.invalid/sub".into()));
    app.press("id:library-paste").unwrap();
    app.wait_for("id:library-clear").unwrap();
    app.wait_for_gone(&link_required, std::time::Duration::from_secs(2))
        .unwrap();
    app.press("id:library-clear").unwrap();
    app.wait_for_gone("id:library-clear", std::time::Duration::from_secs(2))
        .unwrap();
    // Pressing paste with an empty clipboard leaves the input empty.
    app.set_clipboard(None);
    app.press("id:library-paste").unwrap();
    assert!(!app.shows("id:library-clear"));
    // Opening the + menu still exposes local file, QR and custom nodes.
    app.press("id:library-new-menu").unwrap();
    app.wait_for(t().files.local_file).unwrap();
    app.wait_for(t().studio.nodes).unwrap();
}

#[test]
fn empty_proxy_page_hides_controls_and_jumps_to_files() {
    let _session = preview_session();
    let original = session::status();
    session::note_status(clashlite::service::Status {
        phase: Phase::Idle,
        available: true,
        ..Default::default()
    });
    let config = nsh_engine::EngineConfig {
        ui_sets: vec![widget_registry()],
        ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<Preview>())
    };
    let mut app = nsh_testing::Headless::start(config).unwrap();
    app.wait_for(t().pages.proxy).unwrap();
    app.press(t().pages.proxy).unwrap();
    app.wait_for("id:proxy-empty-import").unwrap();
    app.wait_for(t().groups.empty_title).unwrap();
    assert!(!app.shows("id:proxy-chains-btn"));
    assert!(!app.shows("id:proxy-custom-groups-btn"));
    assert!(!app.shows(t().groups.empty));
    app.press("id:proxy-empty-import").unwrap();
    app.wait_for("id:library-new-menu").unwrap();
    session::note_status(original.as_ref().clone());
}

#[test]
fn empty_rules_page_shows_crossroads_and_jumps_to_files() {
    let _session = preview_session();
    let original = session::status();
    session::note_status(clashlite::service::Status {
        phase: Phase::Idle,
        available: true,
        ..Default::default()
    });
    let config = nsh_engine::EngineConfig {
        ui_sets: vec![widget_registry()],
        ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<Preview>())
    };
    let mut app = nsh_testing::Headless::start(config).unwrap();
    app.wait_for(t().pages.rules).unwrap();
    app.press(t().pages.rules).unwrap();
    app.wait_for("id:rules-empty-state").unwrap();
    app.wait_for("id:rules-empty-import").unwrap();
    app.wait_for(t().rules.empty_title).unwrap();
    app.wait_for(t().rules.empty).unwrap();
    assert!(app.screen().layout("id:add-route").unwrap().is_none());
    app.press("id:rules-empty-import").unwrap();
    app.wait_for("id:library-new-menu").unwrap();
    session::note_status(original.as_ref().clone());
}

#[test]
fn proxy_three_modes_keycaps_global_direct_and_state_persistence() {
    let _session = preview_session();
    let dir = tempfile::tempdir().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    session::bind_commands(tx);
    let (mut app, _path, _saved, initial) = start_demo_app(dir.path());
    app.set_viewport(nsh_core::Size::new(px(1100.), px(800.)))
        .unwrap();
    app.wait_for("id:library-card-menu-1").unwrap();

    let group_profile = dir.path().join("three-modes.yaml");
    std::fs::write(
        &group_profile,
        concat!(
            "proxies:\n",
            "  - {name: '🇭🇰 HK-01', type: ss, server: 198.51.100.1, port: 443, cipher: aes-128-gcm, password: p}\n",
            "  - {name: '🇯🇵 JP-01', type: ss, server: 198.51.100.2, port: 443, cipher: aes-128-gcm, password: p}\n",
            "  - {name: '🇸🇬 SG-01', type: ss, server: 198.51.100.3, port: 443, cipher: aes-128-gcm, password: p}\n",
            "proxy-groups:\n",
            "  - {name: 节点选择, type: select, proxies: ['🇭🇰 HK-01', '🇯🇵 JP-01', '🇸🇬 SG-01']}\n",
            "  - {name: 流媒体, type: select, proxies: ['🇯🇵 JP-01', '🇸🇬 SG-01']}\n",
        ),
    )
    .unwrap();
    let mut snap = clashlite::proxy::read_profile(&group_profile, false).unwrap();
    snap.groups.push(clashlite::proxy::Group {
        name: clashlite::proxy::GLOBAL.into(),
        kind: "Selector".into(),
        now: "🇭🇰 HK-01".into(),
        fixed: false,
        members: vec!["🇭🇰 HK-01".into(), "🇯🇵 JP-01".into(), "🇸🇬 SG-01".into()],
    });
    if let Some(n) = snap.nodes.get_mut("🇯🇵 JP-01") {
        n.delay = Some(0);
    }
    if let Some(n) = snap.nodes.get_mut("🇸🇬 SG-01") {
        n.delay = Some(38);
    }
    if let Some(n) = snap.nodes.get_mut("🇭🇰 HK-01") {
        n.delay = Some(22);
    }
    session::note_groups(Ok(snap.clone()));

    let mut running_status = session::status().as_ref().clone();
    running_status.phase = Phase::Running;
    running_status.mode = clashlite::proxy::ProxyMode::Rule;
    session::note_status(running_status.clone());

    let tr = t();
    app.press(tr.pages.proxy).unwrap();
    app.wait_for("id:proxy-keycaps").unwrap();
    app.wait_for("id:proxy-keycap-0").unwrap();
    app.wait_for("id:proxy-keycap-1").unwrap();
    app.wait_for("id:proxy-chains-btn").unwrap();
    app.wait_for("id:proxy-custom-groups-btn").unwrap();

    // Select second group keycap ("流媒体") and enable hide-timeouts (hides timed-out JP-01).
    app.press("id:proxy-keycap-1").unwrap();
    app.wait_for("JP-01").unwrap();
    app.press("id:proxy-filter-hide").unwrap();
    app.wait_for_gone("JP-01", std::time::Duration::from_secs(2))
        .unwrap();
    assert!(app.shows("SG-01"));

    // Switch to Global mode: keycaps disappear completely, board moves directly to top.
    while rx.try_recv().is_ok() {}
    app.press("id:proxy-mode-global").unwrap();
    let msgs: Vec<_> = rx.try_iter().collect();
    assert!(msgs.iter().any(|m| matches!(
        m,
        Message::Proxy(clashlite::proxy::Request::Mode(
            clashlite::proxy::ProxyMode::Global
        ))
    )));
    running_status.mode = clashlite::proxy::ProxyMode::Global;
    session::note_status(running_status.clone());
    app.press(tr.pages.home).unwrap();
    app.wait_for(tr.dashboard.traffic).unwrap();
    app.press(tr.pages.proxy).unwrap();
    app.wait_for(tr.groups.global_title).unwrap();
    app.wait_for("id:proxy-node-search").unwrap();
    app.wait_for("id:proxy-region-bar").unwrap();
    app.wait_for("id:proxy-filter-fav").unwrap();
    app.wait_for("id:proxy-test-delay").unwrap();
    assert!(app.screen().layout("id:proxy-keycaps").unwrap().is_none());
    assert!(app.shows("HK-01"));

    // Switch to Direct mode: tools, keycaps and board hide; direct visual & Rule switch button appear.
    while rx.try_recv().is_ok() {}
    app.press("id:proxy-mode-direct").unwrap();
    let msgs: Vec<_> = rx.try_iter().collect();
    assert!(msgs.iter().any(|m| matches!(
        m,
        Message::Proxy(clashlite::proxy::Request::Mode(
            clashlite::proxy::ProxyMode::Direct
        ))
    )));
    running_status.mode = clashlite::proxy::ProxyMode::Direct;
    session::note_status(running_status.clone());
    app.press(tr.pages.home).unwrap();
    app.wait_for(tr.dashboard.traffic).unwrap();
    app.press(tr.pages.proxy).unwrap();
    app.wait_for("id:proxy-direct-view").unwrap();
    app.wait_for(tr.groups.direct_heading).unwrap();
    assert!(
        app.screen()
            .layout("id:proxy-chains-btn")
            .unwrap()
            .is_none()
    );
    assert!(
        app.screen()
            .layout("id:proxy-custom-groups-btn")
            .unwrap()
            .is_none()
    );
    assert!(app.screen().layout("id:proxy-keycaps").unwrap().is_none());
    assert!(
        app.screen()
            .layout("id:proxy-node-search")
            .unwrap()
            .is_none()
    );

    while rx.try_recv().is_ok() {}
    app.press("id:proxy-direct-to-rule").unwrap();
    let msgs: Vec<_> = rx.try_iter().collect();
    assert!(msgs.iter().any(|m| matches!(
        m,
        Message::Proxy(clashlite::proxy::Request::Mode(
            clashlite::proxy::ProxyMode::Rule
        ))
    )));

    // Switch back to Rule mode: previously chosen group ("流媒体") and hide-timeouts filter persist.
    running_status.mode = clashlite::proxy::ProxyMode::Rule;
    session::note_status(running_status);
    app.press(tr.pages.home).unwrap();
    app.wait_for(tr.dashboard.traffic).unwrap();
    app.press(tr.pages.proxy).unwrap();
    app.wait_for("id:proxy-keycaps").unwrap();
    assert!(app.shows("SG-01"));
    assert!(!app.shows("JP-01"));

    session::note_status(initial.as_ref().clone());
}

#[test]
fn settings_fold_toggle_keeps_other_sections_mounted() {
    let _session = preview_session();
    let config = nsh_engine::EngineConfig {
        ui_sets: vec![widget_registry()],
        ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<Preview>())
    };
    let mut app = nsh_testing::Headless::start(config).unwrap();
    app.set_viewport(nsh_core::Size::new(px(1450.), px(840.)))
        .unwrap();
    app.wait_for("id:content-title-bar").unwrap();
    app.press(t().pages.settings).unwrap();
    app.wait_for("id:settings-page-general").unwrap();
    app.press(t().settings.tab_network).unwrap();
    app.wait_for("id:settings-page-network").unwrap();
    app.press("id:settings-search-open").unwrap();
    app.wait_for("id:settings-search").unwrap();
    app.press("id:settings-search-close").unwrap();
    app.wait_for("id:settings-search-open").unwrap();
    app.wait_for("id:settings-page-network").unwrap();
}

#[test]
fn settings_snapshot_only_marks_changed_sections() {
    let base = clashlite::service::Status::default();
    let a = SettingsSnapshot::from(&base);
    let mut next = base.clone();
    next.prefs.fail_closed = !next.prefs.fail_closed;
    let b = SettingsSnapshot::from(&next);
    assert_eq!(a.dirty(&b), 1 << 3);
    let mut next = base.clone();
    next.prefs.geo_days = if base.prefs.geo_days == 7 { 0 } else { 7 };
    assert_eq!(a.dirty(&SettingsSnapshot::from(&next)), 1 << 5);
    let mut next = base.clone();
    next.prefs.silent_start = !next.prefs.silent_start;
    let b = SettingsSnapshot::from(&next);
    assert_eq!(a.dirty(&b), 1 << 1);
    let mut next = base.clone();
    next.prefs.page = Page::Proxy;
    let b = SettingsSnapshot::from(&next);
    assert_eq!(a.dirty(&b), 1 << 1);
    let mut next = base.clone();
    next.prefs.accent = Some(0x00bcdf);
    let b = SettingsSnapshot::from(&next);
    assert_eq!(a.dirty(&b), (1 << 0) | (1 << 1));
    let mut next = base.clone();
    next.prefs.settings_cards = true;
    next.prefs.settings_open = 0;
    let b = SettingsSnapshot::from(&next);
    assert_eq!(a.dirty(&b), 0);
}

#[test]
fn settings_startup_visual_preferences_and_responsive_layout() {
    let _session = preview_session();
    let saved = session::status().as_ref().clone();
    let (tx, rx) = std::sync::mpsc::channel();
    session::bind_commands(tx);
    let mut initial = clashlite::service::Status::default();
    initial.prefs.silent_start = false;
    initial.prefs.page = Page::Proxy;
    initial.prefs.auto_restart = true;
    session::note_status(initial);

    let config = nsh_engine::EngineConfig {
        ui_sets: vec![widget_registry()],
        ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<Preview>())
    };
    let mut app = nsh_testing::Headless::start(config).unwrap();
    app.set_viewport(nsh_core::Size::new(px(1100.), px(840.)))
        .unwrap();
    app.wait_for("id:content-title-bar").unwrap();
    app.press(t().pages.settings).unwrap();
    app.wait_for("id:settings-page-general").unwrap();
    // Theme visual thumbnails and Startup controls are both rendered on General.
    app.wait_for("id:theme-choice-light").unwrap();
    app.wait_for("id:theme-choice-dark").unwrap();
    app.wait_for("id:theme-choice-system").unwrap();
    assert!(app.shows(t().settings.startup.default_open));
    assert!(app.shows(t().settings.system.auto_restart_hint));

    // Drain navigation messages before checking clicks.
    while rx.try_recv().is_ok() {}

    // The interface font is fixed to MiSans; only the language choice remains.
    let lang = format!("role:combobox[{}]", t().language.title);
    app.wait_for(&lang).unwrap();
    // Verify right-aligned auto-restart toggle sends a single AutoRestart(false).
    app.press(t().settings.system.auto_restart).unwrap();
    let msg = rx.try_recv().expect("AutoRestart(false) sent");
    assert!(matches!(msg, Message::Set(Change::AutoRestart(false))));
    assert!(rx.try_recv().is_err());

    // Check responsive layout from compact to wide viewports without clipping.
    let layout_bounds = |app: &nsh_testing::Headless, id: &str| {
        app.screen()
            .layout(id)
            .unwrap()
            .unwrap_or_else(|| panic!("missing {id}"))
            .bounds
    };
    for width in [640., 740., 860., 1100., 1280., 1536., 1920.] {
        app.set_viewport(nsh_core::Size::new(px(width), px(840.)))
            .unwrap();
        app.wait_for("id:theme-choice-light").unwrap();
        let selector = layout_bounds(&app, &lang);
        assert!(selector.size.width.0 > 70.);
        assert!(
            selector.origin.x.0 >= 0. && selector.origin.x.0 + selector.size.width.0 <= width + 1.
        );
        let light_b = layout_bounds(&app, "id:theme-choice-light");
        let dark_b = layout_bounds(&app, "id:theme-choice-dark");
        assert!(light_b.size.width.0 > 70. && light_b.size.height.0 > 40.);
        assert!(dark_b.size.width.0 > 70. && dark_b.size.height.0 > 40.);
    }
    session::note_status(saved);
}

#[test]
fn settings_theme_switch_keeps_controls_mounted() {
    let _session = preview_session();
    let config = nsh_engine::EngineConfig {
        ui_sets: vec![widget_registry()],
        ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<Preview>())
    };
    let mut app = nsh_testing::Headless::start(config).unwrap();
    app.set_viewport(nsh_core::Size::new(px(1450.), px(840.)))
        .unwrap();
    app.wait_for("id:content-title-bar").unwrap();
    app.press(t().pages.settings).unwrap();
    app.wait_for("id:settings-page-general").unwrap();
    let node_id = |app: &nsh_testing::Headless, text: &str| -> nsh_core::NodeId {
        app.screen()
            .layout_nodes()
            .into_iter()
            .find(|n| {
                n.text
                    .as_ref()
                    .is_some_and(|t| t.text.visible_text().trim() == text)
            })
            .map(|n| n.id)
            .unwrap_or_else(|| panic!("missing text {text}"))
    };
    let startup = node_id(&app, t().settings.startup.title);
    let appearance = node_id(&app, t().settings.section_appearance);
    let light = app
        .screen()
        .view_style("id:content-pane")
        .unwrap()
        .unwrap()
        .background_color;
    app.press(t().settings.basic.dark).unwrap();
    let dark = app
        .screen()
        .view_style("id:content-pane")
        .unwrap()
        .unwrap()
        .background_color;
    assert_ne!(light, dark);
    // Adaptive colors switch natively; the settings tree is not rebuilt.
    assert_eq!(node_id(&app, t().settings.startup.title), startup);
    assert_eq!(node_id(&app, t().settings.section_appearance), appearance);
}

#[component]
fn SettingsRevPreview() -> impl IntoElement {
    let visible = signal(true);
    let rev = signal(0u64);
    let collapsed = signal(false);
    let mut inputs = Inputs::new();
    inputs.page = signal(Page::Settings);
    let page = inputs.page;
    view()
        .flex_1()
        .child(shell(visible, page, rev, collapsed, inputs))
        .child(
            button()
                .test_id("bump-rev")
                .on_press(move || rev.set(rev.get_untracked().wrapping_add(1)))
                .child(text("bump-rev")),
        )
}

#[test]
fn shell_controls_stay_mounted_across_service_revisions() {
    let _session = preview_session();
    let config = nsh_engine::EngineConfig {
        ui_sets: vec![widget_registry()],
        ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<SettingsRevPreview>())
    };
    let mut app = nsh_testing::Headless::start(config).unwrap();
    app.set_viewport(nsh_core::Size::new(px(1450.), px(840.)))
        .unwrap();
    app.wait_for("id:content-title-bar").unwrap();
    app.wait_for("id:sidebar-toggle").unwrap();
    let id_of = |app: &nsh_testing::Headless, id: &str| -> nsh_core::NodeId {
        app.screen()
            .layout_nodes()
            .into_iter()
            .find(|n| n.test_id.as_deref() == Some(id))
            .map(|n| n.id)
            .unwrap_or_else(|| panic!("missing test_id {id}"))
    };
    let text_id = |app: &nsh_testing::Headless, label: &str| -> nsh_core::NodeId {
        app.screen()
            .layout_nodes()
            .into_iter()
            .find(|n| {
                n.text
                    .as_ref()
                    .is_some_and(|t| t.text.visible_text().trim() == label)
            })
            .map(|n| n.id)
            .unwrap_or_else(|| panic!("missing text {label}"))
    };
    let toggle = id_of(&app, "sidebar-toggle");
    let search = id_of(&app, "settings-search-open");
    let sidebar_tun = id_of(&app, "sidebar-tun");
    let sidebar_sys = id_of(&app, "sidebar-system");
    let nav_settings = id_of(&app, "nav-settings");
    let tab_general = text_id(&app, t().settings.tab_general);
    let tab_network = text_id(&app, t().settings.tab_network);

    // Service status ticks bump `rev`; unrelated shell chrome must not remount.
    app.press("id:bump-rev").unwrap();
    app.press("id:bump-rev").unwrap();
    assert_eq!(id_of(&app, "sidebar-toggle"), toggle);
    assert_eq!(id_of(&app, "settings-search-open"), search);
    assert_eq!(id_of(&app, "sidebar-tun"), sidebar_tun);
    assert_eq!(id_of(&app, "sidebar-system"), sidebar_sys);
    assert_eq!(id_of(&app, "nav-settings"), nav_settings);
    assert_eq!(text_id(&app, t().settings.tab_general), tab_general);
    assert_eq!(text_id(&app, t().settings.tab_network), tab_network);

    // Switching Settings tabs updates only the settings body and active pill.
    app.press(t().settings.tab_network).unwrap();
    assert_eq!(id_of(&app, "sidebar-toggle"), toggle);
    assert_eq!(id_of(&app, "sidebar-tun"), sidebar_tun);
    assert_eq!(id_of(&app, "sidebar-system"), sidebar_sys);
    assert_eq!(id_of(&app, "nav-settings"), nav_settings);
}

#[test]
fn sidebar_and_overlay_snapshots_ignore_unrelated_prefs() {
    let base = clashlite::service::Status::default();
    let sidebar_a = SidebarStatusSnapshot::from(&base);
    let overlay_a = UpdateOverlaySnapshot::from(&base);

    let mut prefs_only = base.clone();
    prefs_only.prefs.settings_cards = !prefs_only.prefs.settings_cards;
    prefs_only.prefs.settings_open ^= 1 << 1;
    prefs_only.prefs.global_shortcuts = !prefs_only.prefs.global_shortcuts;
    *prefs_only.update = clashlite::updater::State::Checking;
    assert!(SidebarStatusSnapshot::from(&prefs_only) == sidebar_a);
    assert!(UpdateOverlaySnapshot::from(&prefs_only) == overlay_a);

    let mut net_changed = base.clone();
    net_changed.network = clashlite::network::Mode::Tun;
    assert!(SidebarStatusSnapshot::from(&net_changed) != sidebar_a);

    let mut modal_shown = base.clone();
    modal_shown.update_prompt = true;
    assert!(UpdateOverlaySnapshot::from(&modal_shown) != overlay_a);
}

#[test]
fn settings_card_view_balanced_and_probe_targets_fit() {
    let _session = preview_session();
    let config = nsh_engine::EngineConfig {
        ui_sets: vec![widget_registry()],
        ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<SettingsRevPreview>())
    };
    let mut app = nsh_testing::Headless::start(config).unwrap();
    app.set_viewport(nsh_core::Size::new(px(980.), px(900.)))
        .unwrap();
    app.wait_for("id:content-title-bar").unwrap();
    app.wait_for("id:settings-page-general").unwrap();

    // Settings scroll track must sit flush with the right edge of the window.
    let scroll_bounds = app
        .screen()
        .layout("id:settings-scroll")
        .unwrap()
        .unwrap()
        .bounds;
    assert!((scroll_bounds.origin.x.0 + scroll_bounds.size.width.0 - 980.).abs() <= 1.);

    // Probe target segmented bar must stay inside the Advanced tab content without overflow.
    app.press(t().settings.tab_advanced).unwrap();
    app.wait_for("id:settings-page-advanced").unwrap();
    let adv = app
        .screen()
        .layout("id:settings-page-advanced")
        .unwrap()
        .unwrap();
    let adv_right = adv.bounds.origin.x.0 + adv.bounds.size.width.0;
    for target in clashlite::proxy::ProbeTarget::ALL {
        let label = target.label();
        let node = app
            .screen()
            .layout_nodes()
            .into_iter()
            .find(|n| {
                n.text
                    .as_ref()
                    .is_some_and(|t| t.text.visible_text().trim() == label)
            })
            .unwrap_or_else(|| panic!("missing probe target {label}"));
        let right = node.bounds.origin.x.0 + node.bounds.size.width.0;
        assert!(
            right <= adv_right + 1.,
            "probe target {label} overflows settings right edge: {right} > {adv_right}"
        );
    }
}

#[test]
fn segmented_bar_stays_compact_and_library_cards_equalize_height() {
    let _session = preview_session();
    let initial = session::status();
    let mut state = clashlite::service::Status {
        phase: Phase::Running,
        available: true,
        yaml: "clash.yaml".into(),
        ..Default::default()
    };
    state.library.cards.push(clashlite::subscriptions::Card {
        id: 1,
        name: "clash.yaml".into(),
        origin: "clash.yaml".into(),
        local: None,
        active: true,
        updated: clashlite::subscriptions::now().saturating_sub(3600),
        remote: false,
        nodes: Some(5),
        usage: Some(clashlite::subscriptions::Usage {
            upload: 1024,
            download: 2048,
            total: 10_240,
            expire: None,
        }),
        routes: Default::default(),
        interval: None,
        via: Default::default(),
        user_agent: None,
        timeout_secs: None,
        draft: None,
        missing_targets: Vec::new(),
    });
    state.library.cards.push(clashlite::subscriptions::Card {
        id: 2,
        name: "remote-sub".into(),
        origin: "example.test".into(),
        local: None,
        active: false,
        updated: clashlite::subscriptions::now().saturating_sub(60),
        remote: true,
        nodes: Some(79),
        usage: None,
        routes: Default::default(),
        interval: None,
        via: Default::default(),
        user_agent: None,
        timeout_secs: None,
        draft: None,
        missing_targets: Vec::new(),
    });
    session::note_status(state);

    #[component]
    fn LayoutChecksPreview() -> impl IntoElement {
        let inputs = Inputs::new();
        inputs.profile_cols.set(2);
        let page = inputs.page;
        let selected = signal(None::<features::Tab>);
        view()
            .w_full()
            .gap_4()
            .p_4()
            .child(
                sliding_segmented(
                    "test-compact-seg",
                    vec![
                        SegmentSpec::new("应用事件", true, true, || {}),
                        SegmentSpec::new("内核日志", false, true, || {}),
                    ],
                )
                .test_id("compact-seg"),
            )
            .child(dynamic(move || pages::library::files(inputs, selected)))
            .when(false, move |v| {
                let _ = page;
                v
            })
    }

    let config = nsh_engine::EngineConfig {
        ui_sets: vec![widget_registry()],
        ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<LayoutChecksPreview>())
    };
    let mut app = nsh_testing::Headless::start(config).unwrap();
    app.set_viewport(nsh_core::Size::new(px(1100.), px(800.)))
        .unwrap();
    app.wait_for("id:compact-seg").unwrap();
    app.wait_for("id:library-card-1").unwrap();
    app.wait_for("id:library-card-2").unwrap();

    let seg = app
        .screen()
        .layout("id:compact-seg")
        .unwrap()
        .unwrap()
        .bounds;
    assert!(
        seg.size.width.0 < 240.,
        "segmented bar stretched inside column: width={}",
        seg.size.width.0
    );

    let c1 = app
        .screen()
        .layout("id:library-card-1")
        .unwrap()
        .unwrap()
        .bounds;
    let c2 = app
        .screen()
        .layout("id:library-card-2")
        .unwrap()
        .unwrap()
        .bounds;
    assert!(
        (c1.size.width.0 - c2.size.width.0).abs() <= 1.5,
        "sibling library cards have unequal widths: {} vs {}",
        c1.size.width.0,
        c2.size.width.0
    );
    assert!(
        (c1.size.height.0 - c2.size.height.0).abs() <= 1.5,
        "sibling library cards have unequal heights: {} vs {}",
        c1.size.height.0,
        c2.size.height.0
    );

    // Opening Manage Subscription by clicking card body must display the scrollable form body (never collapsed to 0px).
    app.press("id:library-card-body-2").unwrap();
    app.wait_for("id:library-manage-form").unwrap();
    let form = app
        .screen()
        .layout("id:library-manage-form")
        .unwrap()
        .unwrap()
        .bounds;
    assert!(
        form.size.height.0 > 150.,
        "manage modal form body collapsed: height={}",
        form.size.height.0
    );

    session::note_status(initial.as_ref().clone());
}

#[test]
fn logs_toolbar_combines_source_levels_and_search_on_one_row() {
    let _session = preview_session();

    #[component]
    fn LogsRowPreview() -> impl IntoElement {
        let inputs = Inputs::new();
        view()
            .w_full()
            .h_full()
            .p_4()
            .child(pages::logs::logs_with(inputs, signal(0)))
    }

    let config = nsh_engine::EngineConfig {
        ui_sets: vec![widget_registry()],
        ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<LogsRowPreview>())
    };
    let mut app = nsh_testing::Headless::start(config).unwrap();
    app.set_viewport(nsh_core::Size::new(px(1100.), px(720.)))
        .unwrap();
    app.wait_for("id:logs-pause-btn").unwrap();
    app.wait_for("id:logs-level-trigger").unwrap();
    app.wait_for("id:logs-order-toggle").unwrap();

    let core_tab = app
        .screen()
        .layout(t().logs.core_logs)
        .unwrap()
        .unwrap()
        .bounds;
    let app_tab = app
        .screen()
        .layout(t().logs.app_events)
        .unwrap()
        .unwrap()
        .bounds;
    assert!(
        core_tab.origin.x.0 < app_tab.origin.x.0,
        "core logs tab must appear left of app events tab: core_x={}, app_x={}",
        core_tab.origin.x.0,
        app_tab.origin.x.0,
    );
    let level_btn = app
        .screen()
        .layout("id:logs-level-trigger")
        .unwrap()
        .unwrap()
        .bounds;
    assert!(
        (app_tab.origin.y.0 - level_btn.origin.y.0).abs() <= 10.,
        "logs tab row and level dropdown misaligned: tab_y={}, level_y={}",
        app_tab.origin.y.0,
        level_btn.origin.y.0,
    );
}

#[test]
fn mobile_ip_follows_tun_node_changes_and_rejects_stale_retries() {
    use clashlite::{
        ipinfo::{IpInfo, Route},
        network::Mode,
        proxy::{Group, ProxyMode, Snapshot},
        service::Status,
    };
    use std::sync::atomic::{AtomicUsize, Ordering};
    let _guard = preview_session();
    install_demo_session();
    static REQUESTS: AtomicUsize = AtomicUsize::new(0);
    REQUESTS.store(0, Ordering::SeqCst);

    #[component]
    fn MobileExit() -> impl IntoElement {
        let mut i = Inputs::new();
        let stage = signal(0u8);
        i.ip.fetch = |route| {
            let step = REQUESTS.fetch_add(1, Ordering::SeqCst);
            let body = match (step, route) {
                (0 | 4, Route::Local) => r#"{"ip":"192.0.2.2","risk":{"risk_score":0}}"#,
                (1, Route::Proxy(7891)) => r#"{"ip":"198.51.100.1","risk":{"risk_score":21}}"#,
                (2, Route::Proxy(7891)) => return Err("fixture timeout".into()),
                (3, Route::Proxy(7891)) => r#"{"ip":"203.0.113.7","risk":{"risk_score":77}}"#,
                _ => return Err("unexpected request".into()),
            };
            IpInfo::parse(body).ok_or_else(|| "invalid fixture".into())
        };
        let select = move |n| {
            session::note_groups(Ok(Snapshot {
                groups: vec![Group {
                    name: "Proxy".into(),
                    kind: "Selector".into(),
                    now: if n == 1 { "Node A" } else { "Node B" }.into(),
                    ..Default::default()
                }],
                ..Default::default()
            }));
            stage.set(n);
        };
        view()
            .w_full()
            .h_full()
            .child(crate::ui::components::action("A", true, move || select(1)))
            .child(crate::ui::components::action("B", true, move || select(2)))
            .child(crate::ui::components::action("Off", true, move || {
                stage.set(0)
            }))
            .child(dynamic(move || {
                let mut s = Status {
                    phase: Phase::Idle,
                    mode: ProxyMode::Rule,
                    ..Default::default()
                };
                if stage.get() > 0 {
                    s.phase = Phase::Running;
                    s.network = Mode::Tun;
                    s.http_port = Some(7891);
                }
                dashboard::minimal_region(i, &s)
            }))
    }
    let config = nsh_engine::EngineConfig {
        viewport: nsh_core::Size::new(px(360.), px(800.)),
        ui_sets: vec![widget_registry()],
        ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<MobileExit>())
    };
    let mut app = nsh_testing::Headless::start(config).unwrap();
    app.wait_for("0 / 100").unwrap();
    app.press("A").unwrap();
    app.wait_for("21 / 100").unwrap();
    app.press("B").unwrap();
    app.wait_for("fixture timeout").unwrap();
    app.press("id:mobile-ip-refresh").unwrap();
    app.wait_for("77 / 100").unwrap();
    // Pump NSH after the failed attempt's delay to detect an obsolete retry.
    std::thread::sleep(std::time::Duration::from_millis(2100));
    app.press("id:mobile-ip-mask").unwrap();
    app.wait_for("203.0.113.7").unwrap();
    assert_eq!(REQUESTS.load(Ordering::SeqCst), 4);
    app.press("Off").unwrap();
    app.wait_for("0 / 100").unwrap();
    assert_eq!(REQUESTS.load(Ordering::SeqCst), 5);
    assert!(!app.shows("203.0.113.7"));
}

#[test]
fn home_ip_masks_by_default_and_toggles_visibility() {
    let _session = preview_session();

    #[component]
    fn HomeIpMaskPreview() -> impl IntoElement {
        let mut inputs = Inputs::new();
        inputs.ip.fetch = |_| {
            Ok(clashlite::ipinfo::IpInfo {
                ip: "198.51.100.42".parse().unwrap(),
                city: "Test City".into(),
                country: "SG".into(),
                map_point: None,
                hosting: Some(true),
                mobile: false,
                risk: Some(0),
            })
        };
        let status = clashlite::service::Status {
            phase: clashlite::service::Phase::Idle,
            ..clashlite::service::Status::default()
        };
        view()
            .w_full()
            .h_full()
            .p_4()
            .child(dynamic(move || dashboard::ip(inputs, &status)))
    }

    let config = nsh_engine::EngineConfig {
        ui_sets: vec![widget_registry()],
        ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<HomeIpMaskPreview>())
    };
    let mut app = nsh_testing::Headless::start(config).unwrap();
    app.set_viewport(nsh_core::Size::new(px(640.), px(360.)))
        .unwrap();
    app.wait_for("198.51.•••.•••").unwrap();
    assert!(
        app.screen().layout("198.51.100.42").unwrap().is_none(),
        "full IP must be hidden by default"
    );

    app.press("id:home-ip-mask-toggle").unwrap();
    app.wait_for("198.51.100.42").unwrap();

    app.press("id:home-ip-mask-toggle").unwrap();
    app.wait_for("198.51.•••.•••").unwrap();
}

#[test]
fn settings_global_shortcuts_default_off_and_customizable() {
    use clashlite::preferences::{Change, ShortcutAction, ShortcutBindings, ShortcutKey};
    let _session = preview_session();
    let initial = session::status();
    let mut base = initial.as_ref().clone();
    base.prefs.global_shortcuts = false;
    base.prefs.shortcuts = ShortcutBindings::default();
    session::note_status(base);

    let (tx, rx) = std::sync::mpsc::channel();
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::<Change>::new()));
    let seen_bg = seen.clone();
    session::bind_commands(tx);

    static RX: std::sync::Mutex<Option<std::sync::mpsc::Receiver<Message>>> =
        std::sync::Mutex::new(None);
    static SEEN: std::sync::Mutex<Option<std::sync::Arc<std::sync::Mutex<Vec<Change>>>>> =
        std::sync::Mutex::new(None);
    static LAST_TOAST: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);
    *RX.lock().unwrap() = Some(rx);
    *SEEN.lock().unwrap() = Some(seen_bg);
    *LAST_TOAST.lock().unwrap() = None;

    #[component]
    fn ShortcutsSettingsPreview() -> impl IntoElement {
        let i = Inputs::new();
        let owner = Owner::current();
        effect(move || {
            let (_, msg) = i.toast.get();
            if !msg.is_empty() {
                *LAST_TOAST.lock().unwrap() = Some(msg);
            }
        });
        fn poll(owner: Owner, i: Inputs) {
            let mut changed = false;
            if let Some(rx) = RX.lock().unwrap().as_ref() {
                while let Ok(msg) = rx.try_recv() {
                    if let Message::Set(change) = msg {
                        if let Some(log) = SEEN.lock().unwrap().as_ref() {
                            log.lock().unwrap().push(change);
                        }
                        let mut next = session::status().as_ref().clone();
                        next.prefs.apply(change);
                        session::note_status(next);
                        changed = true;
                    }
                }
            }
            if changed {
                let r = i.settings_section_rev[0];
                r.set(r.get_untracked().wrapping_add(1));
            }
            owner.run(|| {
                set_timeout(std::time::Duration::from_millis(20), move || {
                    poll(owner, i);
                });
            });
        }
        owner.run(|| {
            set_timeout(std::time::Duration::from_millis(20), move || {
                poll(owner, i);
            });
        });
        preview_shell(i)
    }

    let mut config = nsh_engine::EngineConfig {
        viewport: nsh_core::Size::new(px(1100.), px(1120.)),
        ui_sets: vec![widget_registry()],
        ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<ShortcutsSettingsPreview>())
    };
    config.environment.os = nsh_core::platform::Os::Linux;
    config.environment.idiom = nsh_core::platform::Idiom::Desktop;
    let mut app = nsh_testing::Headless::start(config).unwrap();

    let has_id = |app: &nsh_testing::Headless, id: &str| app.screen().layout(id).unwrap().is_some();
    let tr = t();
    app.wait_for(tr.pages.settings).unwrap();
    app.press(tr.pages.settings).unwrap();
    app.wait_for("id:settings-page-general").unwrap();
    app.wait_for(tr.settings.basic.shortcuts).unwrap();
    assert!(
        !has_id(&app, "id:shortcut-input-show"),
        "shortcut assignment rows must stay hidden while global shortcuts are off"
    );

    // Toggle global shortcuts ON -> sends Change::GlobalShortcuts(true) and reveals 4 inputs.
    app.press(tr.settings.basic.shortcuts).unwrap();
    app.wait_for("id:shortcut-input-show").unwrap();
    assert!(has_id(&app, "id:shortcut-input-system"));
    assert!(has_id(&app, "id:shortcut-input-tun"));
    assert!(has_id(&app, "id:shortcut-input-next_mode"));
    assert!(!has_id(&app, "id:shortcuts-reset"));

    let focus_and_key = |app: &mut nsh_testing::Headless,
                         sel: &str,
                         key: &str,
                         ctrl: bool,
                         alt: bool,
                         shift: bool| {
        let target = app.screen().id(sel).unwrap();
        app.press(sel).unwrap();
        app.engine().control().dispatch_event(
            target,
            nsh_core::EventKind::Focus,
            nsh_core::EventPayload::None,
        );
        let mut ev = nsh_core::KeyEvent::default();
        ev.key = key.to_owned().into();
        ev.modifiers = nsh_core::keymap::Modifiers {
            ctrl,
            alt,
            shift,
            cmd: false,
            alt_graph: false,
        };
        app.engine().control().dispatch_event(
            target,
            nsh_core::EventKind::KeyDown,
            nsh_core::EventPayload::Key(ev),
        );
        app.settle();
    };

    // Bare key must be rejected with a modifier toast.
    focus_and_key(&mut app, "id:shortcut-input-show", "c", false, false, false);
    assert_eq!(
        LAST_TOAST.lock().unwrap().as_deref(),
        Some(tr.settings.shortcuts.need_modifier)
    );
    // Equivalent modifier order conflicting with System must be rejected.
    focus_and_key(&mut app, "id:shortcut-input-show", "p", true, true, false);
    assert_eq!(
        LAST_TOAST.lock().unwrap().as_deref(),
        Some(
            tr.settings
                .shortcuts
                .conflict(tr.settings.shortcuts.system)
                .as_str()
        )
    );
    // Valid custom shortcut is accepted and shows reset button.
    focus_and_key(&mut app, "id:shortcut-input-show", "o", true, false, true);
    app.wait_for("id:shortcuts-reset").unwrap();
    // Backspace clears the slot.
    focus_and_key(
        &mut app,
        "id:shortcut-input-show",
        "Backspace",
        false,
        false,
        false,
    );
    app.wait_for(tr.settings.shortcuts.placeholder).unwrap();
    // Clicking reset restores defaults.
    app.press("id:shortcuts-reset").unwrap();
    app.wait_for_gone("id:shortcuts-reset", std::time::Duration::from_secs(2))
        .unwrap();

    // Verify dirty() marks section 0 dirty when shortcut bindings change.
    let s1 = SettingsSnapshot::from(&initial);
    let mut modified = initial.as_ref().clone();
    modified.prefs.shortcuts.set(
        ShortcutAction::Tun,
        ShortcutKey::parse("ctrl+alt+y").unwrap(),
    );
    let s2 = SettingsSnapshot::from(&modified);
    assert_ne!(s1.dirty(&s2) & (1 << 0), 0);

    *RX.lock().unwrap() = None;
    *SEEN.lock().unwrap() = None;
    *LAST_TOAST.lock().unwrap() = None;
    session::note_status(initial.as_ref().clone());
    let commands = seen.lock().unwrap().clone();
    assert!(
        commands
            .iter()
            .any(|c| matches!(c, Change::GlobalShortcuts(true)))
    );
    assert!(commands.iter().any(|c| matches!(
        c,
        Change::Shortcut(ShortcutAction::Show, k) if k.as_str() == "ctrl+shift+o"
    )));
    assert!(commands.iter().any(|c| matches!(
        c,
        Change::Shortcut(ShortcutAction::Show, k) if k.is_empty()
    )));
    assert!(commands.iter().any(|c| matches!(c, Change::ResetShortcuts)));
}

#[test]
fn settings_header_fades_title_while_keeping_tabs_pinned() {
    let _session = preview_session();
    let config = nsh_engine::EngineConfig {
        ui_sets: vec![widget_registry()],
        ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<SettingsRevPreview>())
    };
    let mut app = nsh_testing::Headless::start(config).unwrap();
    app.set_viewport(nsh_core::Size::new(px(1100.), px(560.)))
        .unwrap();
    app.wait_for("id:settings-page-general").unwrap();

    let bounds =
        |app: &nsh_testing::Headless, sel: &str| app.screen().layout(sel).unwrap().unwrap().bounds;
    let opacity = |app: &nsh_testing::Headless, sel: &str| {
        app.screen().view_style(sel).unwrap().unwrap().opacity
    };

    let tabs_start = bounds(&app, t().settings.tab_general);
    let search_start = bounds(&app, "id:settings-search-open");
    assert!((opacity(&app, "id:settings-title") - 1.0).abs() < 0.02);
    assert!(opacity(&app, "id:settings-header-veil") < 0.02);

    // Mid-fade at 16px: title fades roughly halfway, veil ramps in, controls stay pinned.
    app.scroll("id:settings-scroll", px(16.)).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(80));
    let mid_title = opacity(&app, "id:settings-title");
    let mid_veil = opacity(&app, "id:settings-header-veil");
    assert!(
        mid_title > 0.1 && mid_title < 0.9,
        "mid title opacity {mid_title}"
    );
    assert!(
        mid_veil > 0.1 && mid_veil < 0.9,
        "mid veil opacity {mid_veil}"
    );
    let tabs_mid = bounds(&app, t().settings.tab_general);
    let search_mid = bounds(&app, "id:settings-search-open");
    assert!((tabs_mid.origin.y.0 - tabs_start.origin.y.0).abs() <= 0.5);
    assert!((tabs_mid.origin.x.0 - tabs_start.origin.x.0).abs() <= 0.5);
    assert!((search_mid.origin.y.0 - search_start.origin.y.0).abs() <= 0.5);
    assert!((search_mid.origin.x.0 - search_start.origin.x.0).abs() <= 0.5);

    // Past 32px: title is fully hidden while controls remain fixed at the exact same spot.
    app.scroll("id:settings-scroll", px(48.)).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(80));
    assert!(opacity(&app, "id:settings-title") < 0.02);
    assert!((opacity(&app, "id:settings-header-veil") - 1.0).abs() < 0.02);
    let tabs_end = bounds(&app, t().settings.tab_general);
    let search_end = bounds(&app, "id:settings-search-open");
    assert!((tabs_end.origin.y.0 - tabs_start.origin.y.0).abs() <= 0.5);
    assert!((tabs_end.origin.x.0 - tabs_start.origin.x.0).abs() <= 0.5);
    assert!((search_end.origin.y.0 - search_start.origin.y.0).abs() <= 0.5);
    assert!((search_end.origin.x.0 - search_start.origin.x.0).abs() <= 0.5);

    // Scrolling back to top restores the title and clears the veil tail.
    app.scroll("id:settings-scroll", px(-64.)).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(80));
    assert!((opacity(&app, "id:settings-title") - 1.0).abs() < 0.02);
    assert!(opacity(&app, "id:settings-header-veil") < 0.02);

    // Switching tabs from a scrolled position also resets the header back to visible.
    app.scroll("id:settings-scroll", px(64.)).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(80));
    assert!(opacity(&app, "id:settings-title") < 0.02);
    app.press(t().settings.tab_network).unwrap();
    app.wait_for("id:settings-page-network").unwrap();
    assert!((opacity(&app, "id:settings-title") - 1.0).abs() < 0.02);
    assert!(opacity(&app, "id:settings-header-veil") < 0.02);
}

#[component]
fn LibraryToastPreview() -> impl IntoElement {
    let visible = signal(true);
    let rev = signal(0u64);
    let collapsed = signal(false);
    let mut inputs = Inputs::new();
    inputs.page = signal(Page::Files);
    let page = inputs.page;
    shell(visible, page, rev, collapsed, inputs)
}

#[test]
fn library_empty_submit_shows_single_floating_toast_without_shifting_neighbors() {
    let _session = preview_session();
    session::note_status(clashlite::service::Status::default());
    let config = nsh_engine::EngineConfig {
        ui_sets: vec![widget_registry()],
        ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<LibraryToastPreview>())
    };
    let mut app = nsh_testing::Headless::start(config).unwrap();
    app.set_viewport(nsh_core::Size::new(px(1080.), px(720.)))
        .unwrap();
    app.wait_for("id:library-url-input").unwrap();

    let rect = |app: &mut nsh_testing::Headless, sel: &str| {
        app.screen().layout(sel).unwrap().unwrap().bounds
    };
    let import_before = rect(&mut app, "id:library-import");
    let menu_before = rect(&mut app, "id:library-new-menu");

    // Empty submit triggers a single floating warning toast without moving outer buttons.
    app.press("id:library-import").unwrap();
    app.wait_for("id:floating-toast").unwrap();
    let expected = toast::clean_toast_text(t().files.link_required);
    assert!(app.wait_for(&expected).is_ok());

    let import_after = rect(&mut app, "id:library-import");
    let menu_after = rect(&mut app, "id:library-new-menu");
    assert!((import_after.origin.x.0 - import_before.origin.x.0).abs() <= 0.5);
    assert!((import_after.origin.y.0 - import_before.origin.y.0).abs() <= 0.5);
    assert!((menu_after.origin.x.0 - menu_before.origin.x.0).abs() <= 0.5);
    assert!((menu_after.origin.y.0 - menu_before.origin.y.0).abs() <= 0.5);

    // Repeating ten times keeps a single toast and never shifts neighbors.
    for _ in 0..10 {
        app.press("id:library-import").unwrap();
    }
    app.wait_for("id:floating-toast").unwrap();
    let import_repeat = rect(&mut app, "id:library-import");
    assert!((import_repeat.origin.y.0 - import_before.origin.y.0).abs() <= 0.5);
}

#[test]
fn proxy_region_bar_and_more_popover_filter_and_promote_regions() {
    use clashlite::proxy::{Group, Node, ProxyMode, Snapshot};
    use std::collections::BTreeMap;

    let _session = preview_session();
    let (tx, _rx) = std::sync::mpsc::channel();
    session::bind_commands(tx);

    let regions = [
        ("HK", "香港 01"),
        ("SG", "新加坡 01"),
        ("JP", "日本 01"),
        ("US", "美国 01"),
        ("TW", "台湾 01"),
        ("KR", "韩国 01"),
        ("GB", "英国 01"),
        ("DE", "德国 01"),
        ("FR", "法国 01"),
        ("NL", "荷兰 01"),
        ("CA", "加拿大 01"),
        ("AU", "澳大利亚 01"),
        ("BR", "巴西 01"),
        ("AR", "阿根廷 01"),
        ("TH", "泰国 01"),
        ("IN", "印度 01"),
        ("VN", "越南 01"),
        ("ZA", "南非 01"),
    ];
    let mut members = Vec::new();
    let mut nodes = BTreeMap::new();
    for (_code, name) in regions {
        members.push(name.to_owned());
        nodes.insert(
            name.to_owned(),
            Node {
                kind: "Shadowsocks".into(),
                delay: Some(120),
                udp: true,
            },
        );
    }
    let mut snap = Snapshot {
        mode: ProxyMode::Rule,
        groups: vec![Group {
            name: "Proxy".into(),
            kind: "Selector".into(),
            now: "香港 01".into(),
            members,
            fixed: false,
        }],
        nodes,
        ..Default::default()
    };
    snap.groups.shrink_to_fit();

    let mut status = clashlite::service::Status {
        available: true,
        phase: Phase::Running,
        yaml: "demo.yaml".into(),
        mode: ProxyMode::Rule,
        ..Default::default()
    };
    status.prefs.page = Page::Proxy;
    install_demo_session();
    session::note_status(status);
    session::note_groups(Ok(snap));

    let config = nsh_engine::EngineConfig {
        ui_sets: vec![widget_registry()],
        ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<Preview>())
    };
    let mut app = nsh_testing::Headless::start(config).unwrap();
    app.set_viewport(nsh_core::Size::new(px(900.), px(720.)))
        .unwrap();
    app.press(t().pages.proxy).unwrap();
    app.wait_for("id:proxy-region-bar").unwrap();
    app.wait_for("id:proxy-region-all").unwrap();
    app.wait_for("id:proxy-region-chip-hk").unwrap();
    app.wait_for("id:proxy-region-more").unwrap();

    // Open "More regions" popover without pushing node cards downward.
    let node_before = app.screen().layout("新加坡 01").unwrap().unwrap().bounds;
    app.press("id:proxy-region-more").unwrap();
    app.wait_for("id:proxy-region-popover").unwrap();
    app.wait_for("id:proxy-region-search").unwrap();
    let node_after = app.screen().layout("新加坡 01").unwrap().unwrap().bounds;
    assert!((node_before.origin.y.0 - node_after.origin.y.0).abs() <= 0.5);

    // Search by English name and pick a non-shortcut region (South Africa).
    app.type_text("id:proxy-region-search", "south africa")
        .unwrap();
    app.wait_for("id:proxy-region-option-za").unwrap();
    assert!(
        app.screen()
            .layout("id:proxy-region-option-hk")
            .unwrap()
            .is_none()
    );
    app.press("id:proxy-region-option-za").unwrap();
    app.wait_for_gone("id:proxy-region-popover", std::time::Duration::from_secs(2))
        .unwrap();
    // Selected rare region is promoted into the shortcut bar and filters nodes.
    app.wait_for("id:proxy-region-chip-za").unwrap();
    app.wait_for("南非 01").unwrap();
    assert!(!app.shows("新加坡 01"));

    // Resetting back to "All" clears the filter and restores preferred order.
    app.press("id:proxy-region-all").unwrap();
    app.wait_for("新加坡 01").unwrap();

    // Narrow minimum window (740x520): "More regions" stays inside the bar without clipping.
    app.set_viewport(nsh_core::Size::new(px(740.), px(520.)))
        .unwrap();
    app.wait_until(
        "narrow region bar reflow",
        std::time::Duration::from_secs(2),
        |s| {
            let Some(bar) = s.layout("id:proxy-region-bar").ok().flatten() else {
                return false;
            };
            let Some(more) = s.layout("id:proxy-region-more").ok().flatten() else {
                return false;
            };
            more.bounds.origin.x.0 + more.bounds.size.width.0
                <= bar.bounds.origin.x.0 + bar.bounds.size.width.0 + 1.
        },
    )
    .unwrap();
}

#[test]
fn proxy_chains_modal_empty_editor_list_and_validation() {
    let _session = preview_session();
    use clashlite::proxy::{Group, Node, ProxyMode, Snapshot};
    use std::collections::BTreeMap;
    let mut nodes = BTreeMap::new();
    for name in ["HK-01", "SG-01", "JP-02", "US-01"] {
        nodes.insert(
            name.to_owned(),
            Node {
                kind: "Shadowsocks".into(),
                delay: Some(88),
                udp: true,
            },
        );
    }
    let snap = Snapshot {
        mode: ProxyMode::Rule,
        groups: vec![Group {
            name: "Auto".into(),
            kind: "URLTest".into(),
            now: "SG-01".into(),
            members: vec!["HK-01".into(), "SG-01".into(), "JP-02".into()],
            fixed: false,
        }],
        nodes,
        ..Default::default()
    };
    let card = menu_demo_card();
    let mut status = clashlite::service::Status {
        available: true,
        phase: Phase::Running,
        yaml: "demo.yaml".into(),
        mode: ProxyMode::Rule,
        ..Default::default()
    };
    status.library.cards = vec![card];
    status.prefs.page = Page::Proxy;
    install_demo_session();
    session::note_status(status.clone());
    session::note_groups(Ok(snap.clone()));

    let config = nsh_engine::EngineConfig {
        ui_sets: vec![widget_registry()],
        ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<Preview>())
    };
    let mut app = nsh_testing::Headless::start(config).unwrap();
    app.set_viewport(nsh_core::Size::new(px(960.), px(720.)))
        .unwrap();
    app.press(t().pages.proxy).unwrap();
    app.wait_for("id:proxy-chains-btn").unwrap();
    app.press("id:proxy-chains-btn").unwrap();

    // 1. Empty state renders route illustration & primary create button.
    app.wait_for("id:chains-empty-view").unwrap();
    app.wait_for("id:chains-empty-new-btn").unwrap();

    // 2. Switching to editor starts with 2 hop slots (entry + exit).
    app.press("id:chains-empty-new-btn").unwrap();
    app.wait_for("id:chains-editor-view").unwrap();
    app.wait_for("id:chain-hop-row-0").unwrap();
    app.wait_for("id:chain-hop-row-1").unwrap();
    assert!(!app.screen().matches("id:chain-hop-row-2").unwrap());

    // 3. Adding transit inserts rows before exit and caps at 8 hops.
    for next_slot in 2..8 {
        app.press("id:chain-add-transit-btn").unwrap();
        app.wait_for(&format!("id:chain-hop-row-{next_slot}"))
            .unwrap();
    }
    assert!(!app.screen().matches("id:chain-hop-row-8").unwrap());

    // 4. Removing a transit hop collapses the row count.
    app.press("id:chain-hop-remove-1").unwrap();
    app.wait_for_gone("id:chain-hop-row-7", std::time::Duration::from_secs(2))
        .unwrap();

    // 5. Submitting empty name keeps editor open and shows validation error.
    app.press("id:chain-save-btn").unwrap();
    app.wait_for(t().custom.chain_name_empty).unwrap();
    assert!(app.screen().matches("id:chains-editor-view").unwrap());

    // 6. Cancelling a dirty draft triggers inline discard confirmation.
    app.type_text("id:chain-name-input", "Tokyo").unwrap();
    app.press("id:chain-cancel-btn").unwrap();
    app.wait_for("id:chain-discard-confirm-btn").unwrap();
    app.press("id:chain-discard-confirm-btn").unwrap();
    app.wait_for("id:chains-empty-view").unwrap();

    // 7. List view with 2 chains renders cleanly and fits minimum 740x520 viewport.
    let mut with_chains = status;
    with_chains.library.cards[0].routes.chains = vec![
        clashlite::routing::Chain {
            name: "东京出口".into(),
            hops: vec!["Auto".into(), "SG-01".into(), "JP-02".into()],
        },
        clashlite::routing::Chain {
            name: "美国出口".into(),
            hops: vec!["HK-01".into(), "US-01".into()],
        },
    ];
    with_chains.library.cards[0].routes.custom = vec![clashlite::routing::Custom {
        kind: "DOMAIN".into(),
        value: "example.com".into(),
        target: "东京出口".into(),
    }];
    session::note_status(with_chains);
    session::note_groups(Ok(snap));
    drop(app);

    let config2 = nsh_engine::EngineConfig {
        ui_sets: vec![widget_registry()],
        ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<Preview>())
    };
    let mut app = nsh_testing::Headless::start(config2).unwrap();
    app.set_viewport(nsh_core::Size::new(px(960.), px(720.)))
        .unwrap();
    app.press(t().pages.proxy).unwrap();
    app.wait_for("id:proxy-chains-btn").unwrap();
    app.press("id:proxy-chains-btn").unwrap();
    app.wait_for("id:chains-list-view").unwrap();
    app.wait_for("id:chain-row-0").unwrap();
    app.wait_for("id:chain-row-1").unwrap();

    // Clicking a chain row opens the editor with its hops preloaded.
    app.press("id:chain-row-0").unwrap();
    app.wait_for("id:chains-editor-view").unwrap();
    app.wait_for("id:chain-hop-row-0").unwrap();
    app.wait_for("id:chain-hop-row-1").unwrap();
    app.wait_for("id:chain-hop-row-2").unwrap();
    app.press("id:chain-cancel-btn").unwrap();
    app.wait_for("id:chains-list-view").unwrap();

    app.set_viewport(nsh_core::Size::new(px(740.), px(520.)))
        .unwrap();
    app.wait_until(
        "chains modal fits narrow viewport",
        std::time::Duration::from_secs(2),
        |s| {
            let Some(panel) = s.layout("id:chains-modal-panel").ok().flatten() else {
                return false;
            };
            panel.bounds.size.width.0 <= 740. && panel.bounds.size.height.0 <= 520.
        },
    )
    .unwrap();
}

#[test]
#[ignore = "requires CLASHLITE_TEST_EXE pointing to a trusted local Concord with bundled geodata"]
fn live_pause_keeps_forwarding_and_resume_accepts_new_flows() {
    use std::io::{Read, Write};
    use std::net::{Ipv4Addr, TcpListener, TcpStream};
    use std::time::Duration;
    let _guard = preview_session();
    install_demo_session();
    let dir = tempfile::tempdir().unwrap();
    let mut files = clashlite::core::Files::default();
    files.exe = std::env::var_os("CLASHLITE_TEST_EXE").unwrap().into();
    files.yaml = dir.path().join("pause.yaml");
    let local = Ipv4Addr::LOCALHOST;
    let port = TcpListener::bind((local, 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    std::fs::write(
        &files.yaml,
        format!("mixed-port: {port}\nmode: rule\nrules: ['MATCH,DIRECT']\n"),
    )
    .unwrap();
    let core = clashlite::core::Core::start(&files, dir.path()).unwrap();
    let peer = TcpListener::bind((local, 0)).unwrap();
    let addr = peer.local_addr().unwrap();
    let timeout = Duration::from_secs(4);
    let connect = || {
        let mut client = TcpStream::connect((local, core.http_port.unwrap())).unwrap();
        client.set_read_timeout(Some(timeout)).unwrap();
        write!(client, "CONNECT {addr} HTTP/1.1\r\nHost: {addr}\r\n\r\n").unwrap();
        let mut response = [0; 256];
        let n = client.read(&mut response).unwrap();
        assert!(String::from_utf8_lossy(&response[..n]).contains("200"));
        client.write_all(b"hi").unwrap();
        peer.set_nonblocking(true).unwrap();
        let deadline = std::time::Instant::now() + timeout;
        let mut other = loop {
            match peer.accept() {
                Ok((s, _)) => break s,
                Err(e)
                    if e.kind() == std::io::ErrorKind::WouldBlock
                        && std::time::Instant::now() < deadline =>
                {
                    std::thread::sleep(Duration::from_millis(10))
                }
                Err(e) => panic!("local listener: {e}"),
            }
        };
        other.set_nonblocking(false).unwrap();
        other.set_read_timeout(Some(timeout)).unwrap();
        let mut bytes = [0; 2];
        other.read_exact(&mut bytes).unwrap();
        assert_eq!(&bytes, b"hi");
        (client, other)
    };
    let (mut client, mut other) = connect();
    let prior = session::status();
    let mut status = clashlite::service::Status {
        phase: Phase::Running,
        available: true,
        yaml: "pause.yaml".into(),
        ..Default::default()
    };
    status.prefs.page = Page::Links;
    session::note_status(status);
    let fetch = || {
        clashlite::connections::fetch(&core.controller)
            .unwrap()
            .into_iter()
            .filter(|f| f.host == addr.to_string())
            .collect::<Vec<_>>()
    };
    session::note_flows((1, Ok(fetch())));
    assert_eq!(session::flows().0.len(), 1);
    let config = nsh_engine::EngineConfig {
        ui_sets: vec![widget_registry()],
        ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<Preview>())
    };
    let mut app = nsh_testing::Headless::start(config).unwrap();
    app.set_viewport(nsh_core::Size::new(px(1100.), px(760.)))
        .unwrap();
    app.press(t().pages.links).unwrap();
    app.wait_for(t().links.pause).unwrap();
    app.press(t().links.pause).unwrap();
    app.wait_for(t().links.resume).unwrap();
    client.write_all(b"still-open").unwrap();
    let mut bytes = [0; 10];
    other.read_exact(&mut bytes).unwrap();
    assert_eq!(&bytes, b"still-open");
    let _second = connect();
    let fresh = fetch();
    assert_eq!(fresh.len(), 2);
    session::note_flows((2, Ok(fresh)));
    assert_eq!(session::flows().0.len(), 1);
    app.press(t().links.resume).unwrap();
    app.wait_for(t().links.pause).unwrap();
    session::note_flows((3, Ok(fetch())));
    assert_eq!(session::flows().0.len(), 2);
    drop(app);
    session::note_status((*prior).clone());
}

#[test]
fn connections_route_filter_persists_across_refresh_and_resize() {
    let _session = preview_session();
    use clashlite::connections::Flow;
    let mut status = clashlite::service::Status {
        available: true,
        phase: Phase::Running,
        yaml: "demo.yaml".into(),
        ..Default::default()
    };
    status.prefs.page = Page::Links;
    install_demo_session();
    session::note_status(status);
    session::note_flows((
        1,
        Ok(vec![
            Flow {
                id: "1".into(),
                host: "proxy.example.com".into(),
                process: "curl".into(),
                chain: "PROXY → SG02-Mieru".into(),
                rule: "DomainSuffix(example.com)".into(),
                network: "TCP".into(),
                ..Default::default()
            },
            Flow {
                id: "2".into(),
                host: "direct.example.cn".into(),
                process: "app".into(),
                chain: "DIRECT".into(),
                rule: "GeoIP(CN)".into(),
                network: "TCP".into(),
                ..Default::default()
            },
        ]),
    ));

    let config = nsh_engine::EngineConfig {
        ui_sets: vec![widget_registry()],
        ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<Preview>())
    };
    let mut app = nsh_testing::Headless::start(config).unwrap();
    app.set_viewport(nsh_core::Size::new(px(1020.), px(720.)))
        .unwrap();
    app.press(t().pages.links).unwrap();
    app.wait_for("proxy.example.com").unwrap();
    app.wait_for("direct.example.cn").unwrap();

    // Switch to Proxy filter and force a page rebuild via viewport tier change + flow update.
    app.press(t().links.filter_proxy).unwrap();
    app.wait_for_gone("direct.example.cn", std::time::Duration::from_secs(2))
        .unwrap();
    assert!(app.shows("proxy.example.com"));
    app.set_viewport(nsh_core::Size::new(px(800.), px(720.)))
        .unwrap();
    app.wait_for("proxy.example.com").unwrap();
    assert!(!app.shows("direct.example.cn"));

    let (tx, rx) = std::sync::mpsc::channel();
    session::bind_commands(tx);
    let filtered = t().links.count_filtered(1, 2);
    app.wait_for(&filtered).unwrap();
    app.press(t().links.close_all).unwrap();
    app.wait_for(t().links.confirm_close_all).unwrap();
    app.wait_for(&t().links.count(2)).unwrap();
    app.press(t().common.cancel).unwrap();
    app.wait_for_gone(
        t().links.confirm_close_all,
        std::time::Duration::from_secs(2),
    )
    .unwrap();
    assert!(app.shows("proxy.example.com"));
    assert_eq!(session::flows().0.len(), 2);

    app.press(t().links.pause).unwrap();
    app.wait_for(t().links.resume).unwrap();
    session::note_flows((2, Ok(Vec::new())));
    // Restore the shared flag before asserting in case a preview fails.
    let kept = session::flows().0.len();
    app.press(t().links.resume).unwrap();
    app.wait_for(t().links.pause).unwrap();
    assert_eq!(kept, 2);
    assert!(!session::PAUSED.load(std::sync::atomic::Ordering::Relaxed));

    assert!(
        !rx.try_iter()
            .any(|m| matches!(m, Message::CloseConnections(_)))
    );
    app.press(t().links.pause).unwrap();
    app.wait_for(t().links.resume).unwrap();
    app.press(t().links.close_all).unwrap();
    app.wait_for(t().links.confirm_close_all).unwrap();
    app.wait_for(&t().links.count(2)).unwrap();
    app.press(t().links.confirm_close_all).unwrap();
    app.wait_for(t().links.pause).unwrap();
    let commands: Vec<_> = rx
        .try_iter()
        .filter(|m| {
            matches!(
                m,
                Message::CloseConnections(_) | Message::Connections(_) | Message::Network(_)
            )
        })
        .collect();
    assert!(matches!(
        commands.as_slice(),
        [Message::CloseConnections(None), Message::Connections(0)]
    ));

    // Switch to Direct filter and force another rebuild back to wide viewport.
    app.press(t().links.filter_direct).unwrap();
    app.wait_for_gone("proxy.example.com", std::time::Duration::from_secs(2))
        .unwrap();
    assert!(app.shows("direct.example.cn"));
    app.set_viewport(nsh_core::Size::new(px(1080.), px(720.)))
        .unwrap();
    app.wait_for("direct.example.cn").unwrap();
    assert!(!app.shows("proxy.example.com"));
    session::note_flows((3, Ok(Vec::new())));
    assert!(session::flows().0.is_empty());
    app.set_viewport(nsh_core::Size::new(px(800.), px(720.)))
        .unwrap();
    app.wait_for(&t().links.count_filtered(0, 0)).unwrap();
}

#[test]
fn connection_detail_modal_displays_chain_copy_menu_and_narrow_layout() {
    let _session = preview_session();
    use clashlite::connections::Flow;
    let mut status = clashlite::service::Status {
        available: true,
        phase: Phase::Running,
        yaml: "demo.yaml".into(),
        ..Default::default()
    };
    status.prefs.page = Page::Links;
    install_demo_session();
    session::note_status(status);
    let long_path =
        "/Applications/Antigravity.app/Contents/Resources/app/extensions/bin/language_server";
    session::note_flows((
        1,
        Ok(vec![
            Flow {
                id: "flow-1".into(),
                host: "jetski-webchannel.googleapis.com:443".into(),
                ip: "anybc5643d8a639he.bigbigbiggroup.com".into(),
                source: "198.18.0.1:60599".into(),
                inbound: "TUN".into(),
                network: "TCP".into(),
                process: "language_server".into(),
                path: long_path.into(),
                chain: "HENET → RelayA → RelayB → SG02-Mieru".into(),
                rule: "DomainSuffix(googleapis.com)".into(),
                start: "2026-12-26 14:00:54".into(),
                down: 347_136,
                up: 42_598,
                ..Default::default()
            },
            Flow {
                id: "flow-2".into(),
                host: "local.example.cn:80".into(),
                ip: "192.0.2.10".into(),
                source: "127.0.0.1:50000".into(),
                inbound: "HTTP".into(),
                network: "TCP".into(),
                process: "curl".into(),
                chain: "DIRECT".into(),
                rule: "GeoIP(CN)".into(),
                start: "2026-12-26 14:01:00".into(),
                down: 1024,
                up: 512,
                ..Default::default()
            },
        ]),
    ));

    let config = nsh_engine::EngineConfig {
        ui_sets: vec![widget_registry()],
        ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<Preview>())
    };
    let mut app = nsh_testing::Headless::start(config).unwrap();
    app.set_viewport(nsh_core::Size::new(px(1080.), px(760.)))
        .unwrap();
    app.press(t().pages.links).unwrap();
    app.wait_for("jetski-webchannel.googleapis.com").unwrap();

    // Open multi-hop connection detail modal.
    app.press("jetski-webchannel.googleapis.com").unwrap();
    app.wait_for("id:flow-detail-modal").unwrap();
    assert!(app.shows("jetski-webchannel.googleapis.com:443"));
    assert!(app.shows("339.0"));
    assert!(app.shows("41.6"));
    assert!(app.shows("2026-12-26 14:00:54"));
    assert!(app.shows("DomainSuffix(googleapis.com)"));
    assert!(app.shows("198.18.0.1:60599"));
    assert!(app.shows("HENET"));
    assert!(app.shows("SG02-Mieru"));
    assert!(app.shows("+2"));
    assert!(app.screen().matches("id:flow-chain-horizontal").is_ok());

    // Expand collapsed hops -> vertical timeline, then collapse back.
    app.press("id:flow-chain-expand").unwrap();
    app.wait_for("id:flow-chain-vertical").unwrap();
    assert!(app.shows("RelayA"));
    assert!(app.shows("RelayB"));
    app.press("id:flow-chain-collapse").unwrap();
    app.wait_for("id:flow-chain-horizontal").unwrap();

    // Copying path must copy the complete untruncated value.
    app.press("id:flow-copy-path").unwrap();
    app.wait_for(t().links.copied).unwrap();

    // Open New rule menu and confirm both rule items render.
    app.press("id:flow-detail-new-rule").unwrap();
    app.wait_for(t().links.new_rule_domain_title).unwrap();
    assert!(app.shows(t().links.new_rule_process_title));
    assert!(app.shows("jetski-webchannel.googleapis.com"));
    assert!(app.shows("language_server"));

    // Escape closes menu first while keeping detail modal open.
    app.back().unwrap();
    app.wait_for_gone(
        t().links.new_rule_domain_title,
        std::time::Duration::from_secs(2),
    )
    .unwrap();
    assert!(app.screen().matches("id:flow-detail-modal").is_ok());

    // Close modal cleanly via close button.
    app.press("id:flow-detail-close").unwrap();
    app.wait_for_gone("id:flow-detail-modal", std::time::Duration::from_secs(2))
        .unwrap();

    // Reopen direct connection and verify simplified direct chain.
    app.press("local.example.cn").unwrap();
    app.wait_for("id:flow-detail-modal").unwrap();
    assert!(app.shows("local.example.cn:80"));
    assert!(app.shows(t().links.local_device));
    assert!(app.shows(t().links.direct));
    assert!(!app.shows("+2"));
    assert!(app.screen().matches("id:flow-chain-horizontal").is_ok());

    // Narrow viewport switches chain to vertical timeline.
    app.set_viewport(nsh_core::Size::new(px(500.), px(520.)))
        .unwrap();
    app.wait_for("id:flow-chain-vertical").unwrap();
}

#[test]
fn custom_groups_modal_empty_editor_list_and_narrow_layout() {
    let _session = preview_session();
    let mut nodes = std::collections::BTreeMap::new();
    for (name, kind) in [
        ("HK01-Mieru", "Mieru"),
        ("HK02-Mieru", "Mieru"),
        ("JP01-Mieru", "Mieru"),
        ("SG01-Mieru", "Mieru"),
        ("US01-Trojan", "Trojan"),
    ] {
        nodes.insert(
            name.to_owned(),
            clashlite::proxy::Node {
                kind: kind.to_owned(),
                udp: true,
                delay: Some(60),
            },
        );
    }
    let snap = clashlite::proxy::Snapshot {
        groups: vec![clashlite::proxy::Group {
            name: "AutoSelect".into(),
            kind: "URLTest".into(),
            now: "HK01-Mieru".into(),
            fixed: false,
            members: vec!["HK01-Mieru".into(), "SG01-Mieru".into()],
        }],
        nodes,
        ..Default::default()
    };
    let mut card = clashlite::subscriptions::Card {
        draft: None,
        missing_targets: vec![],
        interval: None,
        via: clashlite::subscriptions::FetchVia::Auto,
        user_agent: None,
        timeout_secs: None,
        routes: clashlite::routing::Routes::default(),
        id: 1,
        name: "Demo".into(),
        origin: "https://example.com/sub".into(),
        local: None,
        remote: true,
        active: true,
        updated: 0,
        nodes: Some(5),
        usage: None,
    };
    card.routes.chains.push(clashlite::routing::Chain {
        name: "SG-Relay".into(),
        hops: vec!["HK01-Mieru".into(), "SG01-Mieru".into()],
    });
    let mut status = clashlite::service::Status {
        available: true,
        phase: Phase::Running,
        yaml: "demo.yaml".into(),
        ..Default::default()
    };
    status.library.cards = vec![card.clone()];
    status.prefs.page = Page::Proxy;
    install_demo_session();
    session::note_status(status.clone());
    session::note_groups(Ok(snap.clone()));

    let config = nsh_engine::EngineConfig {
        ui_sets: vec![widget_registry()],
        ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<Preview>())
    };
    let mut app = nsh_testing::Headless::start(config).unwrap();
    app.set_viewport(nsh_core::Size::new(px(960.), px(720.)))
        .unwrap();
    app.press(t().pages.proxy).unwrap();
    app.wait_for("id:proxy-custom-groups-btn").unwrap();
    app.press("id:proxy-custom-groups-btn").unwrap();

    // 1. Empty state has no duplicate heading and opens editor cleanly.
    app.wait_for("id:groups-empty-view").unwrap();
    assert!(app.shows(t().custom.group_empty_title));
    app.press("id:groups-empty-new").unwrap();
    app.wait_for("id:groups-editor-view").unwrap();
    assert!(app.shows(t().custom.group_available));
    assert!(app.shows(t().custom.group_selected));

    // Switch strategy to fallback -> probe settings toggle appears and expands.
    app.press("id:group-strategy-trigger").unwrap();
    app.wait_for("id:group-strategy-option-fallback").unwrap();
    app.press("id:group-strategy-option-fallback").unwrap();
    app.wait_for("id:group-probe-toggle").unwrap();
    app.press("id:group-probe-toggle").unwrap();
    app.wait_for("id:group-probe-drawer").unwrap();

    // Select all filtered results (search "hk" -> 2 HK nodes), keeping others untouched.
    app.type_text("id:group-member-search", "hk").unwrap();
    app.wait_for("id:group-select-all-btn").unwrap();
    app.press("id:group-select-all-btn").unwrap();
    app.wait_for("id:group-selected-row-0").unwrap();
    app.wait_for("id:group-selected-row-1").unwrap();

    // Narrow viewport switches to single-pane toggle and stays inside viewport.
    app.set_viewport(nsh_core::Size::new(px(580.), px(520.)))
        .unwrap();
    app.wait_for("id:group-mobile-pane-toggle").unwrap();
    app.wait_until(
        "groups editor fits narrow viewport",
        std::time::Duration::from_secs(2),
        |s| {
            let Some(panel) = s.layout("id:groups-modal-panel").ok().flatten() else {
                return false;
            };
            panel.bounds.size.width.0 <= 580. && panel.bounds.size.height.0 <= 520.
        },
    )
    .unwrap();
    drop(app);

    // 2. List view with saved groups renders edit/delete and confirmation.
    card.routes.groups.push(clashlite::routing::Group {
        name: "AsiaBest".into(),
        kind: "fallback".into(),
        members: vec![
            "HK01-Mieru".into(),
            "SG01-Mieru".into(),
            "JP01-Mieru".into(),
        ],
        url: String::new(),
        interval: 300,
    });
    card.routes.groups.push(clashlite::routing::Group {
        name: "Streaming".into(),
        kind: "select".into(),
        members: vec!["JP01-Mieru".into(), "SG01-Mieru".into()],
        url: String::new(),
        interval: 300,
    });
    status.library.cards = vec![card];
    session::note_status(status);
    session::note_groups(Ok(snap));

    let config2 = nsh_engine::EngineConfig {
        ui_sets: vec![widget_registry()],
        ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<Preview>())
    };
    let mut app2 = nsh_testing::Headless::start(config2).unwrap();
    app2.set_viewport(nsh_core::Size::new(px(960.), px(720.)))
        .unwrap();
    app2.press(t().pages.proxy).unwrap();
    app2.wait_for("id:proxy-custom-groups-btn").unwrap();
    app2.press("id:proxy-custom-groups-btn").unwrap();
    app2.wait_for("id:groups-list-view").unwrap();
    app2.wait_for("id:group-row-0").unwrap();
    app2.wait_for("id:group-row-1").unwrap();
    app2.press("id:group-delete-0").unwrap();
    app2.wait_for("id:group-delete-confirm-0").unwrap();
    app2.press("id:group-edit-1").unwrap();
    app2.wait_for("id:groups-editor-view").unwrap();
}

#[test]
fn settings_dns_mode_and_editors_open_and_close() {
    let _session = preview_session();
    let dir = tempfile::tempdir().unwrap();
    let (tx, _rx) = std::sync::mpsc::channel();
    session::bind_commands(tx);
    let (mut app, _path, _saved, initial) = start_demo_app(dir.path());
    let tr = t();
    app.wait_for("id:library-card-menu-1").unwrap();
    app.set_viewport(nsh_core::Size::new(px(1100.), px(760.)))
        .unwrap();
    app.press(tr.pages.settings).unwrap();
    app.press(tr.settings.tab_security).unwrap();
    app.wait_for("id:settings-dns-mode-custom").unwrap();
    app.press("id:settings-dns-mode-custom").unwrap();
    app.wait_for("id:settings-dns-policy-open").unwrap();
    app.press("id:settings-dns-policy-open").unwrap();
    app.wait_for("id:dns-policy-add").unwrap();
    app.press("id:dns-policy-add").unwrap();
    app.wait_for("id:dns-policy-pattern").unwrap();
    app.type_text("id:dns-policy-pattern", "+.corp.example")
        .unwrap();
    app.type_text("id:dns-policy-servers", "192.0.2.1").unwrap();
    app.press(tr.settings.dns.policy_batch).unwrap();
    app.wait_for(tr.settings.dns.policy_structured).unwrap();
    app.press(tr.settings.dns.policy_structured).unwrap();
    app.wait_for("id:dns-policy-pattern").unwrap();
    app.press(tr.settings.dns.policy_complete).unwrap();
    app.wait_until(
        "policy modal closes",
        std::time::Duration::from_secs(2),
        |s| s.count("id:dns-policy-add").unwrap_or(1) == 0,
    )
    .unwrap();
    app.press("id:settings-dns-filter-open").unwrap();
    app.wait_for(tr.settings.dns.filter_restore).unwrap();
    app.press(tr.settings.dns.filter_restore).unwrap();
    app.press(tr.settings.dns.policy_complete).unwrap();
    app.wait_until(
        "filter modal closes",
        std::time::Duration::from_secs(2),
        |s| s.count("id:settings-dns-filter-open").unwrap_or(0) == 1,
    )
    .unwrap();
    session::note_status(initial.as_ref().clone());
}

#[test]
fn flow_refresh_preserves_other_visible_rows() {
    use clashlite::connections::Flow;
    #[component]
    fn FlowPreview() -> impl IntoElement {
        let i = Inputs::new();
        view()
            .flex_1()
            .child(
                button()
                    .on_press(move || i.flow_rev.set(i.flow_rev.get_untracked() + 1))
                    .child(text("refresh flows")),
            )
            .child(pages::links(i, signal(Page::Links)))
    }
    let _session = preview_session();
    install_demo_session();
    let old = session::status();
    session::note_status(clashlite::service::Status {
        phase: Phase::Running,
        ..Default::default()
    });
    let flows = |step| {
        (0..1000)
            .map(|index| Flow {
                id: format!("id-{index}"),
                host: if index == 1 {
                    format!("changed-{step}.test")
                } else {
                    format!("host-{index}.test")
                },
                network: "TCP".into(),
                ..Default::default()
            })
            .collect()
    };
    session::note_flows((0, Ok(flows(0))));
    session::note_flows((0, Ok(flows(0))));
    let mut app = nsh_testing::Headless::start(nsh_engine::EngineConfig {
        ui_sets: vec![widget_registry()],
        ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<FlowPreview>())
    })
    .unwrap();
    app.wait_for("host-0.test").unwrap();
    app.settle();
    let unchanged = app.screen().press_target("host-0.test").unwrap().unwrap();
    let creates = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let observed = creates.clone();
    app.observe(move |_, batch| {
        observed.fetch_add(
            batch
                .items
                .iter()
                .filter(|item| matches!(item, nsh_core::MountItem::Create { .. }))
                .count(),
            std::sync::atomic::Ordering::Relaxed,
        );
    });
    for step in 1..=31 {
        session::note_flows((0, Ok(flows(step))));
        let start = std::time::Instant::now();
        app.press("refresh flows").unwrap();
        app.wait_for(&format!("changed-{step}.test")).unwrap();
        println!(
            "FLOW_SAMPLE,{step},{},{}",
            start.elapsed().as_micros(),
            creates.swap(0, std::sync::atomic::Ordering::Relaxed)
        );
    }
    let current = app.screen().press_target("host-0.test").unwrap().unwrap();
    session::note_flows((0, Ok(Vec::new())));
    session::note_status((*old).clone());
    assert_eq!(current, unchanged);
}

#[test]
fn links_ignore_unrelated_shell_updates_but_follow_service_stop() {
    #[component]
    fn LinkShellPreview() -> impl IntoElement {
        let mut i = Inputs::new();
        i.page = signal(Page::Links);
        let rev = signal(0);
        view()
            .flex_1()
            .child(
                button()
                    .on_press(move || rev.set(rev.get_untracked() + 1))
                    .child(text("publish status")),
            )
            .child(shell(signal(true), i.page, rev, signal(false), i))
    }
    let _session = preview_session();
    install_demo_session();
    let old = session::status();
    session::note_status(clashlite::service::Status {
        phase: Phase::Running,
        ..Default::default()
    });
    session::note_flows((
        0,
        Ok(vec![clashlite::connections::Flow {
            id: "one".into(),
            host: "visible.test".into(),
            ..Default::default()
        }]),
    ));
    let mut app = nsh_testing::Headless::start(nsh_engine::EngineConfig {
        ui_sets: vec![widget_registry()],
        ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<LinkShellPreview>())
    })
    .unwrap();
    app.wait_for("visible.test").unwrap();
    let before = app.screen().press_target("visible.test").unwrap().unwrap();
    app.press("publish status").unwrap();
    let after = app.screen().press_target("visible.test").unwrap().unwrap();
    session::note_status(Default::default());
    app.press("publish status").unwrap();
    app.wait_for(t().links.not_running).unwrap();
    session::note_status((*old).clone());
    assert_eq!(before, after);
}
#[test]
fn links_redraw_only_the_changed_sparkline() {
    #[component]
    fn SamplePreview() -> impl IntoElement {
        let i = Inputs::new();
        view()
            .flex_1()
            .child(
                button()
                    .on_press(move || i.sync_link_traffic())
                    .child(text("sample tick")),
            )
            .child(pages::links(i, signal(Page::Links)))
    }
    let _session = preview_session();
    install_demo_session();
    let old = session::status();
    let mut state = clashlite::service::Status {
        phase: Phase::Running,
        samples: std::sync::Arc::new([(0, 0); 45].into()),
        ..Default::default()
    };
    session::note_status(state.clone());
    let mut app = nsh_testing::Headless::start(nsh_engine::EngineConfig {
        ui_sets: vec![widget_registry()],
        ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<SamplePreview>())
    })
    .unwrap();
    app.wait_for("sample tick").unwrap();
    app.settle();
    let draws = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let observed = draws.clone();
    app.observe(move |_, batch| {
        observed.fetch_add(
            batch
                .items
                .iter()
                .filter(|item| matches!(item, nsh_core::MountItem::Canvas { .. }))
                .count(),
            std::sync::atomic::Ordering::Relaxed,
        );
    });
    for _ in 0..30 {
        app.press("sample tick").unwrap();
    }
    assert_eq!(draws.load(std::sync::atomic::Ordering::Relaxed), 0);
    session::set_page(Page::Links);
    session::VISIBLE.store(true, std::sync::atomic::Ordering::Relaxed);
    session::take_home_sample();
    std::sync::Arc::make_mut(&mut state.samples)[20] = (1000, 0);
    session::note_status(state);
    let notified = session::take_home_sample();
    session::VISIBLE.store(false, std::sync::atomic::Ordering::Relaxed);
    app.press("sample tick").unwrap();
    app.settle();
    session::note_status((*old).clone());
    assert_eq!(draws.load(std::sync::atomic::Ordering::Relaxed), 1);
    assert!(notified, "sample history changed at equal current rate");
}

fn mobile_library_state() -> clashlite::service::Status {
    let mut state = clashlite::service::Status {
        available: true,
        phase: Phase::Idle,
        ..Default::default()
    };
    for (id, name, remote) in [(1, "QA-A", true), (2, "QA-B", true), (3, "Local", false)] {
        state.library.cards.push(clashlite::subscriptions::Card {
            id,
            name: name.into(),
            origin: "example.invalid".into(),
            local: None,
            active: id == 1,
            updated: 0,
            remote,
            nodes: Some(2),
            usage: None,
            routes: Default::default(),
            interval: None,
            via: Default::default(),
            user_agent: None,
            timeout_secs: None,
            draft: None,
            missing_targets: Vec::new(),
        });
    }
    state
}

#[test]
fn android_library_card_taps_keep_switch_manage_and_refresh_separate() {
    let _guard = preview_session();
    install_demo_session();
    let initial = session::status();
    let mut state = mobile_library_state();
    state.library.cards[1].name = "长名称测试 · QA Subscription ".repeat(6);
    session::note_status(state);
    let (tx, rx) = std::sync::mpsc::channel();
    session::bind_commands(tx);
    let operations = || {
        rx.try_iter()
            .filter_map(|m| match m {
                Message::Subscription(op) => Some(op),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let _ = operations();

    #[component]
    fn CardPreview() -> impl IntoElement {
        let i = Inputs::new();
        i.profile_cols.set(1);
        let selected = signal(None);
        view().size_full().p_3().child(dynamic(move || {
            pages::library::files_layout(i, selected, true)
        }))
    }

    for width in [320., 393.] {
        let config = nsh_engine::EngineConfig {
            ui_sets: vec![widget_registry()],
            ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<CardPreview>())
        };
        let mut app = nsh_testing::Headless::start(config).unwrap();
        app.set_environment("Android", |env| env.os = nsh_core::platform::Os::Android)
            .unwrap();
        app.set_viewport(nsh_core::Size::new(px(width), px(800.)))
            .unwrap();
        app.wait_for("id:library-card-padding-2").unwrap();
        let bounds = |id: &str| {
            let layout = app
                .screen()
                .layout(&format!("id:library-{id}-2"))
                .unwrap()
                .unwrap();
            assert!(!layout.hidden && !layout.clipped, "{id}");
            layout.bounds
        };
        let card = bounds("card");
        let padding = bounds("card-padding");
        assert!(padding.size.width.0 >= card.size.width.0 - 3.);
        assert!(padding.size.height.0 >= card.size.height.0 - 3.);
        let mut left = card.origin.x.0;
        for id in ["card-title", "update", "card-menu"] {
            let control = bounds(id);
            assert!(
                control.origin.x.0 >= left - 1. && control.size.width.0 >= 28.,
                "{id}: {control:?}"
            );
            left = control.origin.x.0 + control.size.width.0;
        }
        assert!(left <= card.origin.x.0 + card.size.width.0 && left <= width);
        let tap = |app: &mut nsh_testing::Headless, id: &str| {
            let selector = format!("id:{id}");
            if id.contains("padding") {
                app.press_at(&selector, nsh_core::Point::new(px(7.), px(16.)))
                    .unwrap();
            } else {
                app.press(&selector).unwrap();
            }
        };
        for id in [
            "library-card-padding-2",
            "library-card-title-2",
            "library-card-body-2",
        ] {
            tap(&mut app, id);
            assert!(matches!(&*operations(), [Operation::Select(2)]), "{id}");
        }
        tap(&mut app, "library-update-2");
        assert!(matches!(&*operations(), [Operation::Update(2)]));
        tap(&mut app, "library-card-menu-2");
        app.wait_for(t().files.history_title).unwrap();
        assert!(operations().is_empty());
        app.back().unwrap();
        app.wait_for_gone(t().files.history_title, std::time::Duration::from_secs(1))
            .unwrap();
        tap(&mut app, "library-card-padding-1");
        app.wait_for("id:library-manage-form").unwrap();
        assert!(operations().is_empty());
        let form = app
            .screen()
            .layout("id:library-manage-form")
            .unwrap()
            .unwrap()
            .bounds;
        assert!(form.size.height.0 > 100. && form.size.width.0 <= width);
        app.back().unwrap();
        app.wait_for_gone("id:library-manage-form", std::time::Duration::from_secs(1))
            .unwrap();
    }
    session::note_status((*initial).clone());
}

#[test]
fn mobile_library_batch_and_merge_controls_follow_the_catalog() {
    let _guard = preview_session();
    install_demo_session();
    let initial = session::status();
    let mut state = mobile_library_state();
    let original = state.library.cards.clone();
    #[component]
    fn LibraryControlsPreview() -> impl IntoElement {
        let i = Inputs::new();
        let selected = signal(None);
        view()
            .w_full()
            .p_3()
            .gap_2()
            .child(pages::library::header_controls(i, signal(0), selected))
            .child(dynamic(move || pages::library::files(i, selected)))
    }
    let mount = |s: clashlite::service::Status| {
        session::note_status(s);
        let config = nsh_engine::EngineConfig {
            ui_sets: vec![widget_registry()],
            ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<LibraryControlsPreview>())
        };
        let mut app = nsh_testing::Headless::start(config).unwrap();
        app.set_viewport(nsh_core::Size::new(px(360.), px(900.)))
            .unwrap();
        app
    };
    let f = &t().files;
    {
        let mut app = mount(state.clone());
        app.wait_for(f.update_all).unwrap();
        app.wait_for(t().studio.enhance_global).unwrap();
        app.press(f.merge_title).unwrap();
        app.wait_for(&f.merge_selected(0)).unwrap();
        for (name, n) in [("QA-A", 1), ("QA-B", 2)] {
            app.press(&format!("{name} >> nth=0")).unwrap();
            app.wait_for(&f.merge_selected(n)).unwrap();
        }
        app.wait_for(f.merge_duplicates).unwrap();
        app.press(t().common.cancel).unwrap();
        app.wait_for_gone(&f.merge_selected(2), std::time::Duration::from_secs(2))
            .unwrap();
        app.press(f.merge_title).unwrap();
        app.wait_for(&f.merge_selected(0)).unwrap();
        assert!(!app.shows(f.merge_duplicates));
        assert!(session::status().library.cards == original);
    }
    state.library.busy = true;
    state.library.updates = Some(Default::default());
    {
        let mut app = mount(state.clone());
        app.wait_for(f.batch_cancel).unwrap();
        assert!(!app.shows(f.update_all));
    }
    state.library.busy = false;
    state
        .library
        .updates
        .as_mut()
        .unwrap()
        .failed
        .push((2, "fixture".into()));
    {
        let mut app = mount(state.clone());
        app.wait_for(f.batch_retry_failed).unwrap();
        app.wait_for("fixture").unwrap();
    }
    state.library.updates = None;
    state.library.cards.remove(1);
    let mut app = mount(state);
    app.wait_for(f.merge_title).unwrap();
    assert!(!app.shows(f.update_all));
    session::note_status((*initial).clone());
}

#[test]
fn library_redesign_aligns_buttons_and_switches_columns_by_viewport_width() {
    use clashlite::subscriptions::{Card, FetchVia, Usage};
    let _session = preview_session();
    install_demo_session();
    let initial = session::status();
    let now = clashlite::subscriptions::now();
    let gib = 1024_u64 * 1024 * 1024;
    let mut state = initial.as_ref().clone();
    state.phase = Phase::Running;
    state.library.busy = false;
    state.library.refreshing = None;
    state.library.result = None;
    state.library.updates = None;
    state.library.cards = vec![
        Card {
            id: 1,
            name: "Alpine Network".into(),
            draft: None,
            missing_targets: Vec::new(),
            origin: "https://example.invalid/alpine".into(),
            local: None,
            active: true,
            updated: now.saturating_sub(36 * 60),
            remote: true,
            nodes: Some(48),
            usage: Some(Usage {
                upload: 45 * gib,
                download: 80 * gib,
                total: 512 * gib,
                expire: Some(now + 90 * 86_400),
            }),
            routes: Default::default(),
            interval: Some(1440),
            via: FetchVia::Auto,
            user_agent: None,
            timeout_secs: None,
        },
        Card {
            id: 2,
            name: "Pacific Cloud · International Premium Network 备用线路超长名称".into(),
            draft: None,
            missing_targets: Vec::new(),
            origin: "merged.yaml".into(),
            local: None,
            active: false,
            updated: now.saturating_sub(42 * 60),
            remote: false,
            nodes: Some(144),
            usage: None,
            routes: Default::default(),
            interval: None,
            via: FetchVia::Auto,
            user_agent: None,
            timeout_secs: None,
        },
    ];
    session::note_status(state.clone());

    #[component]
    fn LibraryResponsivePreview() -> impl IntoElement {
        let i = Inputs::new();
        let tab = signal(None);
        view()
            .size_full()
            .bg(backdrop())
            .p_5()
            .on_layout(move |frame: &nsh_core::Bounds<nsh_core::Points>| {
                let w = (frame.size.width.0 - 40.).clamp(0., CONTENT_MAX_WIDTH) as usize;
                let cols = pages::profile_columns(w);
                if cols != i.profile_cols.get_untracked() {
                    i.profile_cols.set(cols);
                }
            })
            .child(dynamic(move || {
                let _ = i.profile_cols.get();
                pages::files(i, tab)
            }))
    }

    let config = nsh_engine::EngineConfig {
        ui_sets: vec![widget_registry()],
        ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<LibraryResponsivePreview>())
    };
    let mut app = nsh_testing::Headless::start(config).unwrap();

    for width in [1100., 860.] {
        app.set_viewport(nsh_core::Size::new(px(width), px(760.)))
            .unwrap();
        app.wait_for("id:library-card-1").unwrap();
        app.wait_for("id:library-card-2").unwrap();
        app.settle();

        let c1 = app
            .screen()
            .layout("id:library-card-1")
            .unwrap()
            .unwrap()
            .bounds;
        let c2 = app
            .screen()
            .layout("id:library-card-2")
            .unwrap()
            .unwrap()
            .bounds;
        assert!(
            (c1.origin.y.0 - c2.origin.y.0).abs() <= 1.5,
            "expected 2 columns at width={width}: y1={} y2={}",
            c1.origin.y.0,
            c2.origin.y.0
        );
        assert!(
            (c1.size.width.0 - c2.size.width.0).abs() <= 1.5,
            "unequal sibling card widths at {width}: {} vs {}",
            c1.size.width.0,
            c2.size.width.0
        );
        assert!(
            (c1.size.height.0 - c2.size.height.0).abs() <= 1.5,
            "unequal sibling card heights at {width}: {} vs {}",
            c1.size.height.0,
            c2.size.height.0
        );

        let u1 = app
            .screen()
            .layout("id:library-update-1")
            .unwrap()
            .unwrap()
            .bounds;
        let a1 = app
            .screen()
            .layout("id:library-card-active-1")
            .unwrap()
            .unwrap()
            .bounds;
        let u2 = app
            .screen()
            .layout("id:library-update-2")
            .unwrap()
            .unwrap()
            .bounds;
        let s2 = app
            .screen()
            .layout("id:library-switch-2")
            .unwrap()
            .unwrap()
            .bounds;
        for (label, b) in [("u1", u1), ("a1", a1), ("u2", u2), ("s2", s2)] {
            assert!(
                (b.size.height.0 - 36.).abs() <= 1.5,
                "{label} height expected ~36px at {width}, got {}",
                b.size.height.0
            );
        }
        assert!(
            (u1.size.width.0 - a1.size.width.0).abs() <= 1.5,
            "card 1 action slots unequal at {width}: {} vs {}",
            u1.size.width.0,
            a1.size.width.0
        );
        assert!(
            (u2.size.width.0 - s2.size.width.0).abs() <= 1.5,
            "card 2 action slots unequal at {width}: {} vs {}",
            u2.size.width.0,
            s2.size.width.0
        );
        assert!(
            (u1.origin.y.0 - u2.origin.y.0).abs() <= 1.5,
            "bottom action rows misaligned across siblings at {width}: {} vs {}",
            u1.origin.y.0,
            u2.origin.y.0
        );
    }

    // Narrow viewport (640px) stacks into 1 column cleanly.
    app.set_viewport(nsh_core::Size::new(px(640.), px(760.)))
        .unwrap();
    app.settle();
    let c1 = app
        .screen()
        .layout("id:library-card-1")
        .unwrap()
        .unwrap()
        .bounds;
    let c2 = app
        .screen()
        .layout("id:library-card-2")
        .unwrap()
        .unwrap()
        .bounds;
    assert!(
        c2.origin.y.0 >= c1.origin.y.0 + c1.size.height.0 - 1.5,
        "expected single column at width=640: c1={c1:?} c2={c2:?}"
    );

    session::note_status(initial.as_ref().clone());
}

#[test]
fn library_card_update_switch_failure_and_retry_follow_service_results() {
    use clashlite::subscriptions::{Card, FetchVia};
    let _session = preview_session();
    install_demo_session();
    let initial = session::status();
    let (tx, rx) = std::sync::mpsc::channel();
    session::bind_commands(tx);
    let now = clashlite::subscriptions::now();
    let mut state = initial.as_ref().clone();
    state.phase = Phase::Running;
    state.library.busy = false;
    state.library.refreshing = None;
    state.library.result = None;
    state.library.updates = None;
    state.library.cards = vec![
        Card {
            id: 1,
            name: "Alpine Network".into(),
            draft: None,
            missing_targets: Vec::new(),
            origin: "https://example.invalid/alpine".into(),
            local: None,
            active: true,
            updated: now.saturating_sub(300),
            remote: true,
            nodes: Some(48),
            usage: None,
            routes: Default::default(),
            interval: Some(1440),
            via: FetchVia::Auto,
            user_agent: None,
            timeout_secs: None,
        },
        Card {
            id: 2,
            name: "Pacific Cloud".into(),
            draft: None,
            missing_targets: Vec::new(),
            origin: "https://example.invalid/pacific".into(),
            local: None,
            active: false,
            updated: now.saturating_sub(600),
            remote: true,
            nodes: Some(96),
            usage: None,
            routes: Default::default(),
            interval: None,
            via: FetchVia::Auto,
            user_agent: None,
            timeout_secs: None,
        },
    ];
    session::note_status(state.clone());

    #[component]
    fn LibraryStatePreview() -> impl IntoElement {
        let rev = signal(0_u64);
        let i = Inputs::new();
        let tab = signal(None);
        view()
            .size_full()
            .p_5()
            .child(
                button()
                    .test_id("sync-status")
                    .on_press(move || rev.update(|v| *v += 1))
                    .child(text("sync")),
            )
            .child(dynamic(move || {
                let _ = rev.get();
                let status = session::status();
                i.files.complete(i.url, &status, session::library_results());
                pages::files(i, tab)
            }))
    }

    let config = nsh_engine::EngineConfig {
        ui_sets: vec![widget_registry()],
        ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<LibraryStatePreview>())
    };
    let mut app = nsh_testing::Headless::start(config).unwrap();
    app.set_viewport(nsh_core::Size::new(px(1100.), px(760.)))
        .unwrap();
    app.wait_for("id:library-update-2").unwrap();
    app.wait_for("id:library-switch-2").unwrap();
    app.wait_for("id:library-card-active-1").unwrap();

    let f = &t().files;
    let before_update_bounds = app
        .screen()
        .layout("id:library-update-2")
        .unwrap()
        .unwrap()
        .bounds;

    // 1. Click Update on card 2 -> sends Update(2), shows "更新中" in-place with same size.
    rx.try_iter().for_each(drop);
    app.press("id:library-update-2").unwrap();
    let msgs: Vec<_> = rx.try_iter().collect();
    assert!(
        msgs.iter()
            .any(|m| matches!(m, Message::Subscription(Operation::Update(2)))),
        "expected Operation::Update(2), got {} messages",
        msgs.len()
    );
    state.library.busy = true;
    state.library.refreshing = Some(2);
    session::note_status(state.clone());
    app.press("id:sync-status").unwrap();
    app.wait_for(f.updating).unwrap();
    let during_update_bounds = app
        .screen()
        .layout("id:library-update-2")
        .unwrap()
        .unwrap()
        .bounds;
    assert!(
        (before_update_bounds.size.width.0 - during_update_bounds.size.width.0).abs() <= 1.5
            && (before_update_bounds.size.height.0 - during_update_bounds.size.height.0).abs()
                <= 1.5,
        "update button size shifted while busy"
    );

    // 2. Service reports update failure -> shows inline error + "重试更新" button.
    state.library.busy = false;
    state.library.refreshing = None;
    state.library.result = Some(Err("timeout".into()));
    session::note_status(state.clone());
    app.press("id:sync-status").unwrap();
    app.wait_for("id:library-card-error-2").unwrap();
    app.wait_for(f.retry_update).unwrap();

    // 3. Click Retry -> succeeds, clears error, restores "更新订阅".
    app.press("id:library-update-2").unwrap();
    assert!(matches!(
        rx.try_recv(),
        Ok(Message::Subscription(Operation::Update(2)))
    ));
    state.library.result = Some(Ok("updated".into()));
    session::note_status(state.clone());
    app.press("id:sync-status").unwrap();
    app.wait_for_gone("id:library-card-error-2", std::time::Duration::from_secs(2))
        .unwrap();

    // 4. Click Switch on card 2 -> shows "切换中"; if service fails, card 1 stays active.
    app.press("id:library-switch-2").unwrap();
    assert!(matches!(
        rx.try_recv(),
        Ok(Message::Subscription(Operation::Select(2)))
    ));
    state.library.busy = true;
    session::note_status(state.clone());
    app.press("id:sync-status").unwrap();
    app.wait_for(f.switching).unwrap();

    state.library.busy = false;
    state.library.result = Some(Err("switch failed".into()));
    session::note_status(state.clone());
    app.press("id:sync-status").unwrap();
    app.wait_for("id:library-card-error-2").unwrap();
    app.wait_for("id:library-card-active-1").unwrap();

    // 5. Switch succeeds -> card 2 becomes active ("正在使用"), card 1 gets switch button.
    app.press("id:library-switch-2").unwrap();
    assert!(matches!(
        rx.try_recv(),
        Ok(Message::Subscription(Operation::Select(2)))
    ));
    state.library.cards[0].active = false;
    state.library.cards[1].active = true;
    state.library.result = Some(Ok("switched".into()));
    session::note_status(state.clone());
    app.press("id:sync-status").unwrap();
    app.wait_for("id:library-card-active-2").unwrap();
    app.wait_for("id:library-switch-1").unwrap();

    session::note_status(initial.as_ref().clone());
}
