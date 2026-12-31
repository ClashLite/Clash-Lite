use super::*;
use clashlite::subscriptions::{Card, Operation};
use edit::{Issue, prepare};

#[test]
fn an_edit_waiting_for_a_live_node_list_is_not_offline() {
    let mut status = Status {
        phase: Phase::Running,
        ..Default::default()
    };
    assert_eq!(missing_groups(&status), "busy");
    status.phase = Phase::Starting;
    assert_eq!(missing_groups(&status), "busy");
    status.phase = Phase::Idle;
    assert_eq!(missing_groups(&status), "offline");
}

fn card_with_overlays() -> Card {
    serde_json::from_value(json!({"id":22,"active":true,"remote":true,"name":"QA","origin":"hidden","updated":10,"routes":{
        ":groups":[{"name":"Picker","kind":"select","members":["A","B"]}],
        ":chains":[{"name":"Relay","hops":["Picker","B"]}],
        ":custom":[{"kind":"DOMAIN","value":"one.test","target":"Picker"}],
        ":rule-sets":[{"name":"Demo","behavior":"domain","format":"text","url":"https://example.test/list?token=hidden"}]
    }})).unwrap()
}

fn change(card: &Card, json: Value) -> std::result::Result<Card, Issue> {
    let mut snapshot = Snapshot::default();
    for n in ["A", "B"] {
        snapshot.nodes.insert(n.into(), Default::default());
    }
    let op = prepare(card, serde_json::from_value(json).unwrap(), Some(&snapshot))?;
    let Operation::Custom {
        id,
        rules,
        rule_sets,
        groups,
        chains,
    } = op
    else {
        panic!()
    };
    assert_eq!(id, 22);
    let mut next = card.clone();
    next.routes.custom = rules;
    next.routes.groups = groups;
    next.routes.rule_sets = rule_sets;
    next.routes.chains = chains;
    Ok(next)
}
fn refused(card: &Card, json: Value) -> Issue {
    change(card, json).err().expect("must reject")
}

#[test]
fn original_indices_unchanged_when_filtered_or_paged_and_no_credentials_in_lists() {
    let mut card = card_with_overlays();
    for i in 0..1200 {
        card.routes.groups.push(routing::Group {
            name: format!("node {i}"),
            ..card.routes.groups[0].clone()
        });
    }
    let page = list(&card.routes, Section::Group, 1190, "node");
    assert_eq!(page["count"], 1200);
    assert_eq!(page["total"], 1201);
    assert_eq!(page["rows"][0]["index"], 1191);
    assert!(page.to_string().len() < crate::api::LIMIT);
    let sets = list(&card.routes, Section::Set, 0, "");
    assert!(!sets.to_string().contains("hidden"));
    assert!(
        read(&card.routes, Section::Set, 0)
            .unwrap()
            .to_string()
            .contains("token=hidden")
    );
    assert_eq!(
        read(&card.routes, Section::Group, usize::MAX).err(),
        Some("stale")
    );
    let mut status = Status::default();
    assert_eq!(check_version(&status, 3, 2), Err("stale"));
    status.library.busy = true;
    assert_eq!(check_version(&status, 2, 2), Err("busy"));
}

#[test]
fn chain_listing_shows_endpoints_and_keeps_intermediate_hops_in_the_editor() {
    let mut card = card_with_overlays();
    card.routes.chains[0].hops.insert(1, "middle".into());
    let page = list(&card.routes, Section::Chain, 0, "middle");
    assert_eq!(
        page["rows"][0],
        json!({"index":0, "name":"Relay", "size":3, "entry":"Picker", "exit":"B"})
    );
    let editor = read(&card.routes, Section::Chain, 0).unwrap();
    assert_eq!(editor["value"]["hops"], json!(["Picker", "middle", "B"]));
}

fn nested_overlays() -> Card {
    let mut card = card_with_overlays();
    // Picker -> Relay -> OnlyRelay -> Outer. Partial still has B.
    for (name, members) in [
        ("OnlyRelay", vec!["Relay"]),
        ("Outer", vec!["OnlyRelay"]),
        ("Partial", vec!["Relay", "OnlyRelay", "B"]),
    ] {
        card.routes.groups.push(
            serde_json::from_value(json!({"name":name,"kind":"select","members":members})).unwrap(),
        );
    }
    for name in ["Relay", "OnlyRelay", "Outer", "Partial"] {
        card.routes.custom.push(
            serde_json::from_value(
                json!({"kind":"DOMAIN","value":format!("{name}.test"),"target":name}),
            )
            .unwrap(),
        );
    }
    card
}

#[test]
fn deleting_entry_removes_transitive_references_and_keeps_partial_groups() {
    let tree = nested_overlays();
    let view = read(&tree.routes, Section::Group, 0).unwrap();
    assert_eq!(
        view["impact"],
        json!({"rules":4,"groups":3,"chains":1,"blocked":false})
    );
    assert!(view["value"].get("impact").is_none());
    let delete = json!({"edit":"delete","section":"group","index":0});
    let next = change(&tree, delete).unwrap();
    assert_eq!(next.routes.custom.len(), 1);
    assert_eq!(next.routes.custom[0].target, "Partial");
    assert!(next.routes.chains.is_empty());
    assert_eq!(next.routes.groups.len(), 1);
    assert_eq!(next.routes.groups[0].name, "Partial");
    assert_eq!(next.routes.groups[0].members, ["B"]);
    assert_eq!(tree.routes.groups.len(), 4);
    assert_eq!(tree.routes.custom.len(), 5);
}

#[test]
fn deleting_entry_rejects_external_routes_to_any_indirectly_removed_name() {
    let delete = json!({"edit":"delete","section":"group","index":0});
    for target in ["Relay", "OnlyRelay", "Outer"] {
        let mut tree = nested_overlays();
        tree.routes.sites.insert("keep.test".into(), target.into());
        let view = read(&tree.routes, Section::Group, 0).unwrap();
        assert_eq!(view["impact"]["blocked"], true);
        assert_eq!(refused(&tree, delete.clone()), Issue::Code("overlay_used"));
        assert_eq!(tree.routes.sites["keep.test"], target);
    }
}

#[test]
fn rename_reorders_deletes_and_protected_targets_are_transactional() {
    let p = card_with_overlays();
    let renamed=change(&p,json!({"edit":"group","index":0,"value":{"name":"New","members":["B","A"],"kind":"url-test","interval":300}})).unwrap();
    assert_eq!(renamed.routes.custom[0].target, "New");
    assert_eq!(renamed.routes.chains[0].hops[0], "New");
    assert_eq!(renamed.routes.rule_sets, p.routes.rule_sets);
    assert_eq!(p.routes.custom[0].target, "Picker");
    let next = change(
        &renamed,
        json!({"edit":"group","value":{"name":"Other","members":["B"],"kind":"select"}}),
    )
    .unwrap();
    let moved = change(
        &next,
        json!({"edit":"move","section":"group","index":1,"to":0}),
    )
    .unwrap();
    assert_eq!(moved.routes.groups[0].name, "Other");
    let delete = json!({"edit":"delete","section":"group","index":1});
    let removed = change(&moved, delete.clone()).unwrap();
    assert!(removed.routes.chains.is_empty() && removed.routes.custom.is_empty());
    let mut guarded = moved;
    guarded
        .routes
        .sites
        .insert("keep.test".into(), "New".into());
    assert_eq!(refused(&guarded, delete), Issue::Code("overlay_used"));
    assert_eq!(guarded.routes.chains.len(), 1);
    assert_eq!(
        refused(
            &guarded,
            json!({"edit":"move","section":"group","index":0,"to":27})
        ),
        Issue::Code("stale")
    );
    assert!(matches!(
        refused(
            &guarded,
            json!({"edit":"chain","value":{"name":"Back","hops":["A","A"]}})
        ),
        Issue::Message(_)
    ));
    assert!(matches!(
        refused(
            &guarded,
            json!({"edit":"group","index":1,"value":{"name":"New","kind":"select","members":["Relay"]}})
        ),
        Issue::Message(_)
    ));
}

#[test]
fn provider_removal_uses_the_custom_set_index_without_exposing_its_url() {
    use clashlite::proxy::{Provider, ProviderKind};
    let mut p = card_with_overlays();
    let mut other = p.routes.rule_sets[0].clone();
    other.name = "Other".into();
    p.routes.rule_sets.insert(0, other);
    let source = |name: &str, kind| Provider {
        name: name.into(),
        kind,
        vehicle: "HTTP".into(),
        count: 0,
        updated: String::new(),
    };
    let providers = [
        source("Demo", ProviderKind::Proxy),
        source("demo", ProviderKind::Rule),
        source("from-yaml", ProviderKind::Rule),
        source("Demo", ProviderKind::Rule),
    ];
    let page = super::super::provider_page(&providers, 0, &p.routes);
    assert!(!page.to_string().contains("hidden"));
    for i in 0..3 {
        assert!(page["rows"][i]["set_index"].is_null());
    }
    let row = &page["rows"][3];
    assert_eq!(row["set_index"], 1);
    assert_eq!(row["in_use"], false);
    let delete = json!({"edit":"delete","section":"set","index":row["set_index"]});
    let after = change(&p, delete.clone()).unwrap();
    assert_eq!(after.routes.rule_sets.len(), 1);
    assert_eq!(after.routes.rule_sets[0].name, "Other");
    assert_eq!(after.routes.custom, p.routes.custom);
    assert_eq!(after.routes.groups, p.routes.groups);
    assert_eq!(refused(&after, delete.clone()), Issue::Code("stale"));
    let referenced = change(&p, json!({"edit":"append","input":"RULE-SET,Demo,DIRECT"})).unwrap();
    let page = super::super::provider_page(&providers, 3, &referenced.routes);
    assert_eq!(page["rows"][0]["in_use"], true);
    assert_eq!(refused(&referenced, delete), Issue::Code("overlay_used"));
}

#[test]
fn provider_validation_atomic_batch_and_static_match_priority() {
    let p = card_with_overlays();
    assert_eq!(
        refused(
            &p,
            json!({"edit":"append","input":"#abc\nDOMAIN,a.test,REJECT\nIP-CIDR,a\n"})
        ),
        Issue::Line(3)
    );
    let mut next=change(&p,json!({"edit":"append","input":"RULE-SET,Demo,DIRECT\nIP-CIDR,10.0.0.0/8,REJECT,no-resolve"})).unwrap();
    assert_eq!(next.routes.custom.len(), 3);
    assert_eq!(
        refused(&next, json!({"edit":"delete","section":"set","index":0})),
        Issue::Code("overlay_used")
    );
    assert_eq!(
        refused(
            &next,
            json!({"edit":"set","value":{"name":"Bad","behavior":"classical","format":"mrs","url":"https://example.test/bad"}})
        ),
        Issue::Code("overlay_set")
    );
    next=change(&next,json!({"edit":"set","index":0,"value":{"name":"Renamed","behavior":"domain","format":"text","url":"https://example.test/list"}})).unwrap();
    assert_eq!(next.routes.custom[1].value, "Renamed");
    assert_eq!(matched(&next.routes, &[], "one.test")["source"], "custom");
    next.routes.sites.insert("one.test".into(), "DIRECT".into());
    assert_eq!(matched(&next.routes, &[], "one.test")["source"], "site");
    let hit = matched(&next.routes, &[], "10.1.1.1");
    assert_eq!(hit["target"], "REJECT");
    assert_eq!(hit["dynamic"], true);
    let rule = routing::Rule {
        index: 1,
        line: "MATCH,Relay".into(),
        category: 0,
        scope: String::new(),
    };
    assert_eq!(
        matched(&next.routes, &[rule], "two.test")["target"],
        "Relay"
    );
}

#[test]
fn candidates_and_ipc_follow_desktop_hop_restrictions() {
    let p = card_with_overlays();
    let mut snapshot = Snapshot::default();
    for n in ["A", "B", "DIRECT", "GLOBAL", "Relay", "Relay #1"] {
        snapshot.nodes.insert(n.into(), Default::default());
    }
    let options = |scope, exclude: &str| {
        candidates(&p.routes, &snapshot, scope, exclude, "", 0)["rows"].clone()
    };
    assert_eq!(options(Scope::Hop, ""), json!(["A", "B"]));
    assert_eq!(options(Scope::Entry, "Relay"), json!(["Picker", "A", "B"]));
    assert_eq!(
        options(Scope::Members, "Picker"),
        json!(["Relay", "DIRECT", "REJECT", "A", "B"])
    );
    let mut payload = json!({"op":"overlay","id":"22","command":{"action":"apply","version":0,"change":{"edit":"chain","value":{"name":"New","hops":["Picker","B"]}}}});
    assert!(serde_json::from_value::<super::super::Call>(payload.clone()).is_ok());
    payload["command"]["change"]["raw"] = json!("not permitted");
    assert!(serde_json::from_value::<super::super::Call>(payload).is_err());
}
