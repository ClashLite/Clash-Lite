use super::*;

#[test]
fn review_snapshot_fixture_decodes_for_the_ui() {
    let fixture = include_str!("../../../../tests/fixtures/onboarding/snapshot-review.json");
    let snapshot: Snapshot =
        serde_json::from_str(fixture).expect("fixture must follow the snapshot contract");
    assert_eq!(snapshot.stage, Stage::Review);
    assert_eq!(snapshot.schema, 1);
    assert_eq!(snapshot.candidate_revision, Some(7));
    assert!(snapshot.snapshot_only);
    let review = snapshot.review.expect("review view");
    assert!(review.ready && review.blockers.is_empty() && review.warnings.len() == 1);
    assert_eq!(review.digest.len(), 64);
    assert_eq!(snapshot.choices.len(), 2);
}

#[test]
fn input_limits_match_backend_contract() {
    assert!(input_problem("   ").is_some());
    assert!(input_problem(&"x".repeat(8193)).is_some());
    assert!(input_problem(&format!("a{}\0b", "x")).is_some());
    assert!(input_problem("  C:\\synthetic-fixture.json  ").is_none());
}

/// Reproduces the workbench boundary: `studio()` rebuilds the dynamic region that
/// calls `panel()`, disposing everything created under the previous region. The
/// first stage must not capture signals owned by that disposable region.
#[component]
fn OnboardingSignalOwnerProbe() -> impl IntoElement {
    let generation = signal(0u8);
    view()
        .flex_col()
        .child(
            action("rerender onboarding", true, move || {
                generation.set(generation.get_untracked().wrapping_add(1));
            })
            .test_id("onboarding-test-rerender"),
        )
        .child(dynamic(move || {
            let _ = generation.get();
            panel()
        }))
}

#[test]
fn view_state_survives_the_disposable_panel_owner() {
    let _guard = crate::features::onboarding::engine_tests::lock();
    test_clear_inbox();
    let dir = tempfile::tempdir().unwrap();
    crate::features::onboarding::set_observer(None);
    crate::features::onboarding::init(dir.path());
    assert_eq!(
        snapshot_now().expect("initial snapshot").stage,
        Stage::Welcome
    );

    let config = nsh_engine::EngineConfig {
        ui_sets: vec![crate::ui::widget_registry()],
        ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<OnboardingSignalOwnerProbe>())
    };
    let mut app = nsh_testing::Headless::start(config).unwrap();
    app.wait_for("id:onboarding-begin").unwrap();
    app.press("id:onboarding-begin").unwrap();
    let begin = test_take_inbox()
        .into_iter()
        .find(|cmd| cmd.action == "begin")
        .expect("the begin button emits one backend command");
    let reply = crate::features::onboarding::handle(begin);
    assert!(reply.ok, "begin failed: {:?}", reply.diagnostics);
    assert_eq!(snapshot_now().unwrap().stage, Stage::Source);

    // This replaces the dynamic region that first called panel(). Before the
    // detached owner fix, source_view read a disposed signal here and panicked.
    app.press("id:onboarding-test-rerender").unwrap();
    app.wait_for("id:onboarding-source").unwrap();

    // State writes and reads after the owner replacement must drive the view.
    app.press("id:onboarding-source-kind-generic_yaml").unwrap();
    app.wait_for("id:onboarding-source-input").unwrap();
    app.type_text("id:onboarding-source-input", "synthetic-onboarding.yaml")
        .unwrap();
    app.wait_for("text:synthetic-onboarding.yaml").unwrap();

    // A second replacement proves the state is not merely alive for one cycle.
    app.press("id:onboarding-test-rerender").unwrap();
    app.wait_for("id:onboarding-source-input").unwrap();
    app.wait_for("text:synthetic-onboarding.yaml").unwrap();
}
