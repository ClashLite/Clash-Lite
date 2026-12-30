use super::*;
use clashlite::proxy::{Group as ProxyGroup, Node, Snapshot};
use clashlite::routing::{Custom, Group as CustomGroup};

fn sample_lists() -> Lists {
    Lists {
        id: 1,
        version: 0,
        rules: vec![Custom {
            kind: "DOMAIN".into(),
            value: "example.com".into(),
            target: "Tokyo".into(),
        }],
        rule_sets: vec![],
        groups: vec![CustomGroup {
            name: "MyGroup".into(),
            kind: "select".into(),
            members: vec!["HK-01".into(), "Tokyo".into()],
            url: String::new(),
            interval: 300,
        }],
        chains: vec![
            Chain {
                name: "Tokyo".into(),
                hops: vec!["Auto".into(), "SG-01".into(), "JP-02".into()],
            },
            Chain {
                name: "US-Exit".into(),
                hops: vec!["HK-01".into(), "US-01".into()],
            },
        ],
    }
}

fn sample_snapshot() -> Snapshot {
    let mut nodes = std::collections::BTreeMap::new();
    for name in ["HK-01", "SG-01", "JP-02", "US-01", "TW-01"] {
        nodes.insert(
            name.to_owned(),
            Node {
                kind: "Shadowsocks".into(),
                udp: true,
                delay: Some(80),
            },
        );
    }
    Snapshot {
        groups: vec![ProxyGroup {
            name: "Auto".into(),
            kind: "URLTest".into(),
            now: "SG-01".into(),
            fixed: false,
            members: vec!["HK-01".into(), "SG-01".into(), "JP-02".into()],
        }],
        nodes,
        ..Default::default()
    }
}

#[test]
fn validation_catches_name_hops_duplicates_groups_and_cycles() {
    let lists = sample_lists();
    let snap = sample_snapshot();

    assert_eq!(
        validate_chain_draft("", &["HK-01".into(), "JP-02".into()], &lists, None, &snap),
        Err(ChainValidationError::NameEmpty)
    );
    assert_eq!(
        validate_chain_draft(
            "Tokyo",
            &["HK-01".into(), "JP-02".into()],
            &lists,
            None,
            &snap
        ),
        Err(ChainValidationError::NameConflict)
    );
    assert_eq!(
        validate_chain_draft(
            "HK-01",
            &["SG-01".into(), "JP-02".into()],
            &lists,
            None,
            &snap
        ),
        Err(ChainValidationError::NameConflict)
    );
    assert_eq!(
        validate_chain_draft(
            "Auto",
            &["SG-01".into(), "JP-02".into()],
            &lists,
            None,
            &snap
        ),
        Err(ChainValidationError::NameConflict)
    );
    // Editing an existing chain may keep its own name.
    assert!(
        validate_chain_draft(
            "Tokyo",
            &["Auto".into(), "SG-01".into(), "JP-02".into()],
            &lists,
            Some(0),
            &snap
        )
        .is_ok()
    );
    // Empty slot, duplicate hop, non-concrete later hop.
    assert_eq!(
        validate_chain_draft("New", &["Auto".into(), "".into()], &lists, None, &snap),
        Err(ChainValidationError::EmptyHop(1))
    );
    assert_eq!(
        validate_chain_draft(
            "New",
            &["HK-01".into(), "HK-01".into()],
            &lists,
            None,
            &snap
        ),
        Err(ChainValidationError::DuplicateHop(1))
    );
    assert_eq!(
        validate_chain_draft("New", &["HK-01".into(), "Auto".into()], &lists, None, &snap),
        Err(ChainValidationError::NonConcreteHop(1))
    );
    // Cycle: editing Tokyo so its entry is MyGroup, which already contains Tokyo.
    assert_eq!(
        validate_chain_draft(
            "Tokyo",
            &["MyGroup".into(), "JP-02".into()],
            &lists,
            Some(0),
            &snap
        ),
        Err(ChainValidationError::Cycle(0))
    );
    // Too many hops (> 8).
    let nine: Vec<String> = (0..9).map(|i| format!("N{i}")).collect();
    assert_eq!(
        validate_chain_draft("TooLong", &nine, &lists, None, &snap),
        Err(ChainValidationError::TooManyHops)
    );
}

#[test]
fn copy_name_and_reference_counts_are_accurate() {
    let lists = sample_lists();
    let mut existing = HashSet::new();
    existing.insert("Tokyo".into());
    let first = suggest_copy_name("Tokyo", &existing, "副本");
    assert_eq!(first, "Tokyo 副本");
    existing.insert(first);
    let second = suggest_copy_name("Tokyo", &existing, "副本");
    assert_eq!(second, "Tokyo 副本 2");

    let refs = lists.removal("Tokyo").references;
    assert_eq!(refs.rules, 1);
    assert_eq!(refs.groups, 1);
    assert_eq!(refs.chains, 0);
    assert!(refs.any());
}

#[test]
fn drag_reorder_and_sibling_offsets_keep_entry_and_exit_fixed() {
    let hops: Vec<String> = ["Auto", "SG-01", "TW-01", "HK-01", "JP-02"]
        .into_iter()
        .map(str::to_owned)
        .collect();
    assert_eq!(
        reorder_transit_hops(&hops, 1, 3),
        Some(
            ["Auto", "TW-01", "HK-01", "SG-01", "JP-02"]
                .into_iter()
                .map(str::to_owned)
                .collect()
        )
    );
    // Cannot drag entry (0) or exit (len-1).
    assert_eq!(reorder_transit_hops(&hops, 0, 2), None);
    assert_eq!(reorder_transit_hops(&hops, 2, 4), None);
    assert_eq!(compute_drag_target(1, 999., hops.len()), 3);
    assert_eq!(compute_drag_target(3, -999., hops.len()), 1);

    let drag = DragState {
        from: 1,
        target: 3,
        delta_y: HOP_ROW_H * 2.,
    };
    assert_eq!(drag_sibling_offset(1, drag), HOP_ROW_H * 2.);
    assert_eq!(drag_sibling_offset(2, drag), -HOP_ROW_H);
    assert_eq!(drag_sibling_offset(3, drag), -HOP_ROW_H);
    assert_eq!(drag_sibling_offset(0, drag), 0.);
    assert_eq!(drag_sibling_offset(4, drag), 0.);
}

#[test]
fn route_animation_timeline_and_drawing_are_well_formed() {
    let start = route_frame(0.0);
    assert_eq!(start.ring_alpha, 0.0);
    assert_eq!(start.arc_progress, 0.0);
    assert_eq!(start.pin_alpha, 0.0);

    let mid = route_frame(0.5);
    assert!(mid.ring_alpha > 0.99);
    assert!(mid.arc_progress > 0.0 && mid.arc_progress < 1.0);
    assert!(mid.plane_alpha > 0.5);
    assert!(mid.plane_u > 0.1 && mid.plane_u < PLANE_REST_U);

    let end = route_frame(1.0);
    assert_eq!(end.ring_alpha, 1.0);
    assert_eq!(end.arc_progress, 1.0);
    assert!((end.plane_u - PLANE_REST_U).abs() < 0.001);
    assert_eq!(end.pin_alpha, 1.0);
    assert_eq!(end.ripple_alpha, 0.0);

    let drawing = route_drawing(1.0, 0x53a6ff, 0x38c99b, 0x1d1f23);
    assert!(!drawing.ops.is_empty());
}
