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
