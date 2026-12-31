//! Regression for editing a copy of a subscription in the mobile node editor.
use clashlite_nodes::{
    compose::{apply_candidate, rebuild_after_edit},
    localnode::{
        bulk_apply, delete_node_with_replacement, edit_node_with_warnings, normalize_rules,
        rules_referencing_node, transition_node,
    },
    model::{ModuleState, Profile},
};
use serde_json::json;

fn draft() -> Profile {
    let payload = json!({
        "profile_id":"copy","name":"copy","stage":"custom","origin":"manual","revision":1,
        "tree":{
            "proxies":[
                {"name":"A","type":"http","server":"127.0.0.1","port":19281},
                {"name":"B","type":"http","server":"127.0.0.1","port":19282},
                {"name":"C","type":"http","server":"127.0.0.1","port":19283}
            ],
            "proxy-groups":[{"name":"Proxy","type":"select","proxies":["A","B"]}],
            "rules":["DOMAIN,one.test,Proxy","DOMAIN,two.test,B","DOMAIN,B,A",
                "IP-CIDR,192.0.2.0/24, B ,no-resolve","AND,((NETWORK,TCP),(DST-PORT,443)),B",
                "SUB-RULES,local,A","FINAL,REJECT"],
            "sub-rules":{"local":["RULE-SET,B,B,no-resolve","DOMAIN-KEYWORD,B,DIRECT"]},
        }
    });
    apply_candidate(&ModuleState::default(), &payload)
        .unwrap()
        .profile
}

fn id(p: &Profile, name: &str) -> String {
    p.nodes
        .values()
        .find(|n| n.name == name)
        .unwrap()
        .node_id
        .clone()
}

fn rebuild(p: &mut Profile) {
    rebuild_after_edit(p, &Default::default()).unwrap();
}

#[test]
fn replacement_reaches_source_rules_without_editing_conditions_or_the_origin() {
    let mut p = draft();
    let source = p.source_tree.clone();
    p.local_rules = normalize_rules(
        &p,
        &json!([{"kind":"DOMAIN","value":"new.test","target":"B"}]),
    )
    .unwrap();
    let (a, b) = (id(&p, "A"), id(&p, "B"));
    assert_eq!(rules_referencing_node(&p, &b), 5);
    assert!(delete_node_with_replacement(&mut p, &b, None).is_err());
    assert_eq!(
        delete_node_with_replacement(&mut p, &b, Some(&a)).unwrap(),
        5
    );
    rebuild(&mut p);
    assert_eq!(
        p.composed_tree["rules"],
        json!([
            "DOMAIN,one.test,Proxy",
            "DOMAIN,two.test,A",
            "DOMAIN,B,A",
            "IP-CIDR,192.0.2.0/24, A ,no-resolve",
            "AND,((NETWORK,TCP),(DST-PORT,443)),A",
            "SUB-RULES,local,A",
            "DOMAIN,new.test,A",
            "FINAL,REJECT"
        ])
    );
    assert_eq!(
        p.composed_tree["sub-rules"]["local"],
        json!(["RULE-SET,B,A,no-resolve", "DOMAIN-KEYWORD,B,DIRECT"])
    );
    assert_eq!(p.composed_tree["proxy-groups"][0]["proxies"], json!(["A"]));
    assert_eq!(p.source_tree, source);
}

#[test]
fn missing_replacement_is_refused_for_source_only_references() {
    let mut p = draft();
    let b = id(&p, "B");
    assert!(delete_node_with_replacement(&mut p, &b, None).is_err());
    assert!(p.nodes[&b].active());
    let disable = json!({"node_id":b,"transition":"disable"});
    assert!(
        transition_node(&mut p, &disable)
            .and_then(|_| rebuild_after_edit(&mut p, &Default::default()).map(drop))
            .is_err()
    );
}

#[test]
fn bulk_replacement_tracks_renames_and_a_second_delete_across_reload() {
    let mut p = draft();
    let (a, b, c) = (id(&p, "A"), id(&p, "B"), id(&p, "C"));
    let change = json!({"filter":{"kind":"node_ids","value":[b]},"op":{"kind":"delete"},"replacement_node_id":c});
    let report = bulk_apply(&mut p, &change).unwrap();
    assert_eq!(report.references_rewritten, 4);
    rebuild(&mut p);
    assert_eq!(p.composed_tree["rules"][1], "DOMAIN,two.test,C");
    let mut p: Profile = serde_json::from_value(serde_json::to_value(&p).unwrap()).unwrap();
    edit_node_with_warnings(&mut p, &json!({"node_id":c,"patch":{"name":"New C"}})).unwrap();
    rebuild(&mut p);
    assert_eq!(p.composed_tree["rules"][1], "DOMAIN,two.test,New C");
    delete_node_with_replacement(&mut p, &c, Some(&a)).unwrap();
    rebuild(&mut p);
    assert_eq!(p.composed_tree["rules"][1], "DOMAIN,two.test,A");
    transition_node(&mut p, &json!({"node_id":b,"transition":"restore"})).unwrap();
    rebuild(&mut p);
    assert_eq!(p.composed_tree["rules"][1], "DOMAIN,two.test,B");
}

#[test]
fn local_rules_precede_both_fallback_aliases_without_overriding_specific_source_rules() {
    let mut p = draft();
    p.local_rules = normalize_rules(
        &p,
        &json!([{"kind":"DOMAIN","value":"one.test","target":"B"}]),
    )
    .unwrap();
    for fallback in ["FINAL,REJECT", " match ,REJECT", "MATCH,REJECT"] {
        p.source_tree["rules"] = json!(["DOMAIN,one.test,A", fallback]);
        rebuild(&mut p);
        assert_eq!(
            p.composed_tree["rules"],
            json!(["DOMAIN,one.test,A", "DOMAIN,one.test,B", fallback])
        );
    }
}

#[test]
fn replacing_a_subscribed_member_keeps_groups_usable_and_deduplicated() {
    let mut p = draft();
    p.source_tree["proxy-groups"]
        .as_array_mut()
        .unwrap()
        .push(json!({"name":"Solo","type":"select","proxies":["B"]}));
    let (a, b, c) = (id(&p, "A"), id(&p, "B"), id(&p, "C"));
    delete_node_with_replacement(&mut p, &b, Some(&a)).unwrap();
    rebuild(&mut p);
    for i in 0..2 {
        assert_eq!(p.composed_tree["proxy-groups"][i]["proxies"], json!(["A"]));
    }
    delete_node_with_replacement(&mut p, &a, Some(&c)).unwrap();
    rebuild(&mut p);
    for i in 0..2 {
        assert_eq!(p.composed_tree["proxy-groups"][i]["proxies"], json!(["C"]));
    }
}

#[test]
fn group_only_replacement_remains_linked_after_another_replacement() {
    let mut p = draft();
    p.source_tree["proxy-groups"] = json!([{"name":"Solo","type":"select","proxies":["B"]}]);
    p.source_tree["rules"] = json!(["MATCH,Solo"]);
    p.source_tree.as_object_mut().unwrap().remove("sub-rules");
    let (a, b, c) = (id(&p, "A"), id(&p, "B"), id(&p, "C"));
    delete_node_with_replacement(&mut p, &b, Some(&a)).unwrap();
    rebuild(&mut p);
    assert_eq!(p.composed_tree["proxy-groups"][0]["proxies"], json!(["A"]));
    delete_node_with_replacement(&mut p, &a, Some(&c)).unwrap();
    rebuild(&mut p);
    assert_eq!(p.composed_tree["proxy-groups"][0]["proxies"], json!(["C"]));
}

#[test]
fn legacy_draft_with_dangling_rule_can_restore_the_original_node() {
    let mut p = draft();
    let b = id(&p, "B");
    p.local.deleted.insert(b.clone());
    p.nodes.get_mut(&b).unwrap().deleted = true;
    let mut raw = serde_json::to_value(p).unwrap();
    raw["local"]
        .as_object_mut()
        .unwrap()
        .remove("source_replacements");
    let mut p: Profile = serde_json::from_value(raw).unwrap();
    transition_node(&mut p, &json!({"node_id":b,"transition":"restore"})).unwrap();
    rebuild(&mut p);
    assert_eq!(p.composed_tree["rules"][1], "DOMAIN,two.test,B");
}

#[test]
fn new_fallback_replaces_the_original_once() {
    let mut p = draft();
    p.local_rules = normalize_rules(
        &p,
        &json!([
        {"kind":"DOMAIN","value":"elsewhere.test","target":"B"},
        {"kind":"MATCH","target":"A"}]),
    )
    .unwrap();
    rebuild(&mut p);
    assert_eq!(p.composed_tree["rules"].as_array().unwrap().len(), 8);
    assert_eq!(p.composed_tree["rules"][7], "MATCH,A");
    assert!(
        normalize_rules(
            &p,
            &json!([
        {"kind":"MATCH","target":"A"},{"kind":"DOMAIN","value":"later.test","target":"B"}])
        )
        .is_err()
    );
}

#[test]
fn payloads_flags_and_subrule_names_are_never_treated_as_policy_names() {
    let mut p = draft();
    p.source_tree["rules"] = json!([
        "SUB-RULE,((NETWORK,TCP)),B",
        "DOMAIN-KEYWORD,B,DIRECT",
        "SUB-RULES,B,A",
        "RULE-SET,B,B,src,no-resolve",
        "FINAL,B"
    ]);
    let b = id(&p, "B");
    edit_node_with_warnings(&mut p, &json!({"node_id":b,"patch":{"name":"QA 新加坡"}})).unwrap();
    rebuild(&mut p);
    assert_eq!(
        p.composed_tree["rules"],
        json!([
            "SUB-RULE,((NETWORK,TCP)),B",
            "DOMAIN-KEYWORD,B,DIRECT",
            "SUB-RULES,B,A",
            "RULE-SET,B,QA 新加坡,src,no-resolve",
            "FINAL,QA 新加坡"
        ])
    );
    assert_eq!(
        p.composed_tree["sub-rules"]["local"][0],
        "RULE-SET,B,QA 新加坡,no-resolve"
    );
}

#[test]
fn cannot_retarget_a_batch_to_a_node_that_will_be_deleted() {
    let mut p = draft();
    p.source_tree["rules"] = json!(["MATCH,DIRECT"]);
    p.source_tree.as_object_mut().unwrap().remove("sub-rules");
    let ids = p.nodes.keys().cloned().collect::<Vec<_>>();
    let change = json!({"filter":{"kind":"all"},"op":{"kind":"delete"},"replacement_node_id":ids.last().unwrap()});
    assert!(bulk_apply(&mut p, &change).is_err());
    assert!(p.nodes.values().all(|n| n.active()));
}

#[test]
fn refresh_updates_the_conditions_but_keeps_the_explicit_target_by_id() {
    let mut p = draft();
    let (a, b) = (id(&p, "A"), id(&p, "B"));
    delete_node_with_replacement(&mut p, &b, Some(&a)).unwrap();
    rebuild(&mut p);
    let mut tree = p.source_tree.clone();
    tree["rules"][1] = json!("DOMAIN,new-two.test,B");
    let mut state = ModuleState::default();
    state.profiles.insert(p.profile_id.clone(), p);
    let payload = json!({"profile_id":"copy","name":"copy","stage":"custom","origin":"manual","revision":2,"tree":tree});
    let mut p = apply_candidate(&state, &payload).unwrap().profile;
    assert_eq!(p.composed_tree["rules"][1], "DOMAIN,new-two.test,A");
    let restore = json!({"filter":{"kind":"node_ids","value":[b]},"op":{"kind":"restore"}});
    bulk_apply(&mut p, &restore).unwrap();
    rebuild(&mut p);
    assert_eq!(p.composed_tree["rules"][1], "DOMAIN,new-two.test,B");
}

#[test]
fn mismatched_subrule_target_between_source_and_tree_is_rejected() {
    let p = draft();
    let mut tree = p.source_tree.clone();
    tree["sub-rules"]["local"][0] = json!("RULE-SET,B,A,no-resolve");
    let payload = json!({"profile_id":"copy","name":"copy","stage":"custom","origin":"manual","revision":1,
        "tree":tree,"raw_yaml":serde_yaml::to_string(&p.source_tree).unwrap()});
    assert!(apply_candidate(&ModuleState::default(), &payload).is_err());
}

#[test]
fn removing_the_last_static_member_cannot_publish_an_empty_group() {
    let mut p = draft();
    p.source_tree["rules"] = json!(["MATCH,Solo"]);
    p.source_tree.as_object_mut().unwrap().remove("sub-rules");
    p.source_tree["proxy-groups"] = json!([{"name":"Solo","type":"select","proxies":["B"]}]);
    let b = id(&p, "B");
    let r = delete_node_with_replacement(&mut p, &b, None)
        .and_then(|_| rebuild_after_edit(&mut p, &Default::default()).map(drop));
    assert!(r.is_err());
}

#[test]
fn provider_or_include_all_group_can_lose_its_last_static_member() {
    for dynamic in [
        json!({"use":["providers"]}),
        json!({"include-all":true}),
        json!({"include-all-proxies":true}),
    ] {
        let mut p = draft();
        p.source_tree["rules"] = json!(["MATCH,Solo"]);
        p.source_tree.as_object_mut().unwrap().remove("sub-rules");
        let mut g = json!({"name":"Solo","type":"select","proxies":["B"]});
        g.as_object_mut()
            .unwrap()
            .extend(dynamic.as_object().unwrap().clone());
        p.source_tree["proxy-groups"] = json!([g]);
        let b = id(&p, "B");
        delete_node_with_replacement(&mut p, &b, None).unwrap();
        rebuild(&mut p);
        assert_eq!(p.composed_tree["proxy-groups"][0]["proxies"], json!([]));
    }
}
