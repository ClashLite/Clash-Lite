use super::*;
use crate::{proxy::Snapshot, routing::Routes};

fn group(name: &str, members: &[&str]) -> Group {
    Group {
        name: name.into(),
        kind: "select".into(),
        members: members.iter().map(|s| s.to_string()).collect(),
        url: String::new(),
        interval: 300,
    }
}
fn chain(name: &str, hops: &[&str]) -> Chain {
    Chain {
        name: name.into(),
        hops: hops.iter().map(|s| s.to_string()).collect(),
    }
}

#[test]
fn deep_cross_references_and_renames_do_not_recurse() {
    let snapshot = Snapshot::default();
    let mut groups: Vec<_> = (0..1500)
        .map(|i| group(&i.to_string(), &[&(i + 1).to_string()]))
        .collect();
    groups.push(group("1500", &["exit"]));
    let chains = [chain("relay", &["0", "exit"])];
    let lists = Definitions {
        groups: &groups,
        chains: &chains,
    };
    let draft = |member: &str| {
        validate_group_draft(
            "new",
            "select",
            &[member.into()],
            "",
            "300",
            &lists,
            Some(1500),
            &snapshot,
        )
    };
    assert_eq!(draft("relay"), Err(GroupValidationError::Cycle));
    assert_eq!(draft("1500"), Err(GroupValidationError::SelfReference));
    assert!(draft("exit").is_ok());
    assert_eq!(
        validate_chain_draft(
            "relay",
            &["0".into(), "1500".into()],
            &lists,
            Some(0),
            &snapshot
        ),
        Err(ChainValidationError::NonConcreteHop(1))
    );
}

#[test]
fn both_editors_rewrite_the_same_references_and_respect_external_rules() {
    let mut routes = Routes::default();
    routes.groups.push(group("picker", &["old", "exit"]));
    routes.chains.push(chain("relay", &["old", "exit"]));
    routes.custom.push(Custom {
        kind: "DOMAIN".into(),
        value: "example.test".into(),
        target: "old".into(),
    });
    assert!(!routes.has_external_reference("old"));
    routes
        .apps
        .insert("app.clashlite.qa.alpha".into(), "old".into());
    assert!(routes.has_external_reference("old"));
    rename_references(
        &mut routes.custom,
        &mut routes.groups,
        &mut routes.chains,
        "old",
        "new",
    );
    assert_eq!(routes.groups[0].members, ["new", "exit"]);
    assert_eq!(routes.chains[0].hops, ["new", "exit"]);
    assert_eq!(routes.custom[0].target, "new");
    assert_eq!(routes.apps["app.clashlite.qa.alpha"], "old");
    let plan = Removal::plan("new", &routes.custom, &routes.groups, &routes.chains);
    assert!(!plan.blocked_by(&routes));
    plan.apply(&mut routes.custom, &mut routes.groups, &mut routes.chains);
    assert!(routes.chains.is_empty() && routes.custom.is_empty());
    assert_eq!(routes.groups[0].members, ["exit"]);
}

#[test]
fn virtual_policies_are_not_servers_even_in_an_old_draft() {
    let lists = Definitions {
        groups: &[],
        chains: &[],
    };
    let mut snapshot = Snapshot::default();
    for (name, kind) in [
        ("COMPATIBLE", "Compatible"),
        ("PASS-RULE", "PassRule"),
        ("entry", "Http"),
    ] {
        snapshot.nodes.insert(
            name.into(),
            crate::proxy::Node {
                kind: kind.into(),
                ..Default::default()
            },
        );
    }
    assert_eq!(chain_candidates(&snapshot, &[], &[], "").0, ["entry"]);
    for reserved in ["COMPATIBLE", "PASS-RULE"] {
        for (i, hops) in [
            [reserved.into(), "entry".into()],
            ["entry".into(), reserved.into()],
        ]
        .iter()
        .enumerate()
        {
            assert_eq!(
                validate_chain_draft("relay", hops, &lists, None, &snapshot),
                Err(ChainValidationError::NonConcreteHop(i))
            );
        }
        assert!(
            validate_group_draft(
                "set",
                "select",
                &[reserved.into()],
                "",
                "300",
                &lists,
                None,
                &snapshot
            )
            .is_err()
        );
    }
    assert!(
        validate_group_draft(
            "set",
            "select",
            &["DIRECT".into(), "REJECT".into()],
            "",
            "300",
            &lists,
            None,
            &snapshot
        )
        .is_ok()
    );
    // A real subscription can supply a server with the same label.
    for entry in snapshot.nodes.values_mut() {
        entry.kind = "Http".into();
    }
    assert_eq!(
        chain_candidates(&snapshot, &[], &[], "").0,
        ["COMPATIBLE", "PASS-RULE", "entry"]
    );
    assert!(
        validate_chain_draft(
            "relay",
            &["COMPATIBLE".into(), "PASS-RULE".into()],
            &lists,
            None,
            &snapshot
        )
        .is_ok()
    );
}

#[test]
fn generated_hops_are_not_servers_and_missing_targets_include_real_hops() {
    let mut snapshot = Snapshot::default();
    for name in [
        "relay", "relay #1", "exit", "DIRECT", "REJECT", "PASS", "entry", "GLOBAL",
    ] {
        snapshot.nodes.insert(name.into(), Default::default());
    }
    let mut routes = Routes::default();
    routes.chains.push(chain("relay", &["entry", "gone"]));
    routes.sites.insert("example.test".into(), "relay".into());
    let (nodes, entries) = chain_candidates(&snapshot, &[], &routes.chains, "");
    assert_eq!(nodes, ["entry", "exit"]);
    assert_eq!(entries, ["relay"]);
    assert!(
        chain_candidates(&snapshot, &[], &routes.chains, "relay")
            .1
            .is_empty()
    );
    assert_eq!(
        routes.missing_targets("proxies: [{ name: entry }]"),
        ["gone"]
    );
    let mut missing = vec!["entry".into(), "relay".into()];
    routes.retain_missing(&mut missing);
    assert_eq!(missing, ["entry"]);
}
