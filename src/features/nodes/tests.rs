//! End-to-end node-module tests. Every test uses a synthetic directory and
//! serializes access because the host owns one process-wide module runtime.
use super::*;
use crate::features::common::{FeatureCommand, FeaturePhase, RequestEnvelope, Severity};
use crate::features::nodes::model::sha256_hex;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

static SERIAL: Mutex<()> = Mutex::new(());
static REQ: AtomicU64 = AtomicU64::new(1);

fn serial() -> std::sync::MutexGuard<'static, ()> {
    SERIAL.lock().unwrap_or_else(|e| e.into_inner())
}
fn req_id() -> String {
    format!("test-req-{}", REQ.fetch_add(1, Ordering::SeqCst))
}
fn fresh(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("cl7-nodes-{}-{}", std::process::id(), name));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}
fn snap() -> Value {
    snapshot()
}
fn rev() -> u64 {
    snap()
        .get("global_revision")
        .and_then(Value::as_u64)
        .unwrap_or(0)
}
fn send_at(
    profile: Option<&str>,
    action: &str,
    base: u64,
    request: &str,
    payload: Value,
) -> FeatureReply {
    handle(FeatureCommand::new(
        "nodes",
        action,
        RequestEnvelope::new(request, profile.map(str::to_owned), base),
        payload,
    ))
}
fn call(profile: Option<&str>, action: &str, payload: Value) -> FeatureReply {
    send_at(profile, action, rev(), &req_id(), payload)
}
fn ok(reply: FeatureReply) -> Value {
    assert!(
        reply.ok,
        "expected ok, diagnostics: {:?}",
        reply.diagnostics
    );
    reply.data
}
fn codes(reply: &FeatureReply) -> Vec<String> {
    reply.diagnostics.iter().map(|d| d.code.clone()).collect()
}
fn profile(s: &Value, id: &str) -> Value {
    s["profiles"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["profile_id"] == id)
        .cloned()
        .expect("profile in snapshot")
}
fn node_id(s: &Value, pid: &str, name: &str) -> String {
    profile(s, pid)["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["name"] == name)
        .and_then(|n| n["node_id"].as_str())
        .unwrap()
        .to_owned()
}
fn proxy(name: &str, server: &str) -> Value {
    json!({"name": name, "type": "ss", "server": server, "port": 8388, "cipher": "aes-128-gcm", "password": format!("pw-{name}")})
}
fn tree(proxies: Vec<Value>) -> Value {
    json!({"proxies": proxies})
}
fn candidate(pid: &str, revision: u64, tree: &Value) -> Value {
    let raw_yaml = serde_yaml::to_string(tree).unwrap();
    json!({"profile_id": pid, "revision": revision, "origin": "profile", "stage": "ready", "raw_yaml": raw_yaml, "tree": tree, "enhanced": true, "network_planned": false})
}
fn preview_and_confirm(pid: &str, intent: &str, payload: Value) -> (FeatureReply, FeatureReply) {
    let base = rev();
    let preview = send_at(
        Some(pid),
        "preview",
        base,
        &req_id(),
        json!({"intent": intent, "payload": payload}),
    );
    if !preview.ok {
        return (
            preview,
            FeatureReply::error(
                RequestEnvelope::new("unused", None, 0),
                "nodes",
                "not_run",
                "not run",
            ),
        );
    }
    let pid_confirm = preview.data["preview_id"].as_str().unwrap().to_owned();
    let digest = preview.data["digest"].as_str().unwrap().to_owned();
    let confirm = send_at(
        Some(pid),
        "confirm",
        base,
        &req_id(),
        json!({"preview_id": pid_confirm, "digest": digest, "profile_id": pid}),
    );
    (preview, confirm)
}
fn compose_direct(pid: &str, candidate_value: Value) -> FeatureReply {
    call(Some(pid), "compose", candidate_value)
}
fn save_group(pid: &str, group: Value) -> FeatureReply {
    call(Some(pid), "group_save", json!({"group": group}))
}
fn select(pid: &str, group: &str, member: &str) -> FeatureReply {
    call(
        Some(pid),
        "selection_save",
        json!({"group": group, "member_id": member}),
    )
}
fn group_json(s: &Value, prof: &str, name: &str) -> Value {
    profile(s, prof)["groups"]
        .as_array()
        .unwrap()
        .iter()
        .find(|g| g["name"] == name)
        .cloned()
        .expect("group in snapshot")
}
fn member_names(g: &Value) -> Vec<String> {
    g["members"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["name"].as_str().unwrap().to_owned())
        .collect()
}
fn contains_secret(v: &Value, needle: &str) -> bool {
    match v {
        Value::String(s) => s.contains(needle),
        Value::Array(a) => a.iter().any(|x| contains_secret(x, needle)),
        Value::Object(m) => m.values().any(|x| contains_secret(x, needle)),
        _ => false,
    }
}

#[test]
fn n01_group_region_exclude_update_restart_and_raw_digest() {
    let _g = serial();
    let dir = fresh("n01");
    init(&dir);
    let t1 = tree(vec![
        proxy("香港01", "hk1.test"),
        proxy("香港02", "hk2.test"),
        proxy("日本01", "jp1.test"),
        proxy("香港剩余流量", "hk3.test"),
    ]);
    let c1 = candidate("p1", 1, &t1);
    let (pv, cf) = preview_and_confirm("p1", "compose", c1);
    assert!(pv.ok);
    assert!(cf.ok);
    assert!(pv.data["summary"].get("tree").is_none());
    assert!(cf.data.get("profile").is_some());
    // Candidate secrets are needed by the confirm hand-off, but never enter snapshots.
    assert!(!contains_secret(&snap(), "pw-香港01"));
    assert_eq!(profile(&snap(), "p1")["node_count"], 4);
    let s1 = profile(&snap(), "p1")["source_digest"].clone();
    let grp = json!({"name": "香港", "type": "select", "sources": [{"kind": "region", "region": "HK"}], "excludes": [{"kind": "keyword", "keyword": "剩余流量"}]});
    let (pvg, cfg) = preview_and_confirm("p1", "group_save", json!({"group": grp}));
    assert!(pvg.ok);
    assert!(cfg.ok, "{:?}", cfg.diagnostics);
    let s = snap();
    let g = group_json(&s, "p1", "香港");
    assert_eq!(member_names(&g), vec!["香港01", "香港02"]);
    assert!(!contains_secret(&s, "pw-"));
    // Update adds one node; the group is re-evaluated, and both source/module progress persists.
    let t2 = tree(vec![
        proxy("香港01", "hk1.test"),
        proxy("香港02", "hk2.test"),
        proxy("香港03", "hk3new.test"),
        proxy("日本01", "jp1.test"),
        proxy("香港剩余流量", "hk3.test"),
    ]);
    let c2 = candidate("p1", 2, &t2);
    ok(compose_direct("p1", c2));
    let before_restart = snap();
    assert_eq!(
        member_names(&group_json(&before_restart, "p1", "香港")),
        vec!["香港01", "香港02", "香港03"]
    );
    assert_ne!(before_restart["profiles"][0]["source_digest"], s1);
    init(&dir);
    let after = snap();
    assert_eq!(profile(&after, "p1")["node_count"], 5);
    assert_eq!(
        member_names(&group_json(&after, "p1", "香港")),
        vec!["香港01", "香港02", "香港03"]
    );
    assert_eq!(
        after["profiles"][0]["source_digest"],
        before_restart["profiles"][0]["source_digest"]
    );
    assert_eq!(after["global_revision"], before_restart["global_revision"]);
}

#[test]
fn n02_cycle_diagnostics_bad_regex_empty_exclude_and_reserved_name() {
    let _g = serial();
    let dir = fresh("n02");
    init(&dir);
    ok(compose_direct(
        "p1",
        candidate("p1", 1, &tree(vec![proxy("A节点", "a.test")])),
    ));
    ok(save_group(
        "p1",
        json!({"name":"A","type":"select","sources":[{"kind":"hand","members":["b:DIRECT"]}]}),
    ));
    ok(save_group(
        "p1",
        json!({"name":"B","type":"select","sources":[{"kind":"hand","members":["g:A"]}]}),
    ));
    ok(save_group(
        "p1",
        json!({"name":"C","type":"select","sources":[{"kind":"hand","members":["g:B"]}]}),
    ));
    let before = snap();
    let cyc = call(
        Some("p1"),
        "group_save",
        json!({"group":{"name":"A","type":"select","sources":[{"kind":"hand","members":["g:C"]}]},"old_name":"A"}),
    );
    assert!(!cyc.ok);
    assert!(
        codes(&cyc).iter().any(|c| c == "group_cycle"),
        "{:?}",
        cyc.diagnostics
    );
    let msg = cyc
        .diagnostics
        .iter()
        .find(|d| d.code == "group_cycle")
        .unwrap()
        .message
        .clone();
    assert!(
        msg.contains("A") && msg.contains("C") && msg.contains("B"),
        "cycle path missing: {msg}"
    );
    assert_eq!(
        profile(&snap(), "p1")["module_revision"],
        profile(&before, "p1")["module_revision"]
    );
    ok(call(
        Some("p1"),
        "group_save",
        json!({"group":{"name":"C","type":"select","sources":[{"kind":"hand","members":["b:DIRECT"]}]},"old_name":"C"}),
    ));
    let empty_re = save_group(
        "p1",
        json!({"name":"R","type":"select","sources":[{"kind":"regex","pattern":""}]}),
    );
    assert!(!empty_re.ok);
    assert!(
        codes(&empty_re).iter().any(|c| c == "regex_empty"),
        "{:?}",
        empty_re.diagnostics
    );
    let bad_re = save_group(
        "p1",
        json!({"name":"R","type":"select","sources":[{"kind":"regex","pattern":"["}]}),
    );
    assert!(!bad_re.ok);
    assert!(
        codes(&bad_re).iter().any(|c| c == "regex_invalid"),
        "{:?}",
        bad_re.diagnostics
    );
    assert!(
        bad_re
            .diagnostics
            .iter()
            .any(|d| d.path.contains("pattern"))
    );
    let all_ex = save_group(
        "p1",
        json!({"name":"E","type":"select","sources":[{"kind":"hand","members":["A节点"]}],"excludes":[{"kind":"regex","pattern":".*"}]}),
    );
    assert!(!all_ex.ok);
    assert!(
        codes(&all_ex)
            .iter()
            .any(|c| c == "group_all_excluded" || c == "group_empty" || c.contains("excluded")),
        "{:?}",
        all_ex.diagnostics
    );
    let reserved = save_group(
        "p1",
        json!({"name":"DIRECT","type":"select","sources":[{"kind":"hand","members":["b:REJECT"]}]}),
    );
    assert!(!reserved.ok);
    assert!(
        codes(&reserved).iter().any(|c| c == "reserved_group_name"),
        "{:?}",
        reserved.diagnostics
    );
}

#[test]
fn n03_profile_isolation_selection_rename_review_and_auto_not_frozen() {
    let _g = serial();
    let dir = fresh("n03");
    init(&dir);
    ok(compose_direct(
        "p1",
        candidate(
            "p1",
            1,
            &tree(vec![
                proxy("同名一", "p1a.test"),
                proxy("同名二", "p1b.test"),
            ]),
        ),
    ));
    ok(compose_direct(
        "p2",
        candidate(
            "p2",
            1,
            &tree(vec![
                proxy("同名一", "p2a.test"),
                proxy("同名二", "p2b.test"),
            ]),
        ),
    ));
    for pid in ["p1", "p2"] {
        ok(save_group(
            pid,
            json!({"name":"手选","type":"select","sources":[{"kind":"hand","members":["同名一","同名二"]}]}),
        ));
    }
    let g1 = group_json(&snap(), "p1", "手选");
    let g2 = group_json(&snap(), "p2", "手选");
    let a1 = g1["members"][0]["member_id"].as_str().unwrap().to_owned();
    let b1 = g1["members"][1]["member_id"].as_str().unwrap().to_owned();
    let a2 = g2["members"][0]["member_id"].as_str().unwrap().to_owned();
    ok(select("p1", "手选", &a1));
    ok(select("p2", "手选", &a2));
    let s = snap();
    assert_eq!(profile(&s, "p1")["selections"]["手选"]["member_id"], a1);
    assert_eq!(profile(&s, "p2")["selections"]["手选"]["member_id"], a2);
    ok(call(
        Some("p2"),
        "profile_select",
        json!({"profile_id":"p2"}),
    ));
    assert_eq!(snap()["active_profile"], "p2");
    ok(call(
        Some("p2"),
        "profile_select",
        json!({"profile_id":"p1"}),
    ));
    assert_eq!(
        profile(&snap(), "p2")["selections"]["手选"]["state"],
        "valid"
    );
    assert_eq!(
        profile(&snap(), "p2")["selections"]["手选"]["member_id"],
        a2
    );
    ok(select("p1", "手选", &b1));
    init(&dir);
    let s = snap();
    assert_eq!(profile(&s, "p1")["selections"]["手选"]["member_id"], b1);
    assert_eq!(profile(&s, "p2")["selections"]["手选"]["member_id"], a2);
    // Rename follows stable identity and keeps the chosen member valid.
    let t = tree(vec![
        proxy("改名一", "p1a.test"),
        proxy("同名二", "p1b.test"),
    ]);
    let mut c = candidate("p1", 2, &t);
    c["renames"] = json!([{"from":"同名一","to":"改名一"}]);
    ok(compose_direct("p1", c));
    let s = snap();
    let g = group_json(&s, "p1", "手选");
    assert_eq!(g["members"][0]["member_id"], a1);
    assert_eq!(g["members"][0]["name"], "改名一");
    assert_eq!(profile(&s, "p1")["selections"]["手选"]["member_id"], b1);
    assert_eq!(profile(&s, "p1")["selections"]["手选"]["state"], "valid");
    // Same name at another endpoint is review-required; automatic group never stores a freeze.
    let auto = json!({"name":"自动","type":"select","sources":[{"kind":"hand","members":["改名一","同名二"]}]});
    ok(save_group("p1", auto));
    assert!(profile(&snap(), "p1")["selections"].get("自动").is_none());
    let t3 = tree(vec![
        proxy("改名一", "p1a-changed.test"),
        proxy("同名二", "p1b.test"),
    ]);
    let mut c3 = candidate("p1", 3, &t3);
    c3["renames"] = json!([]);
    ok(compose_direct("p1", c3));
    let s = snap();
    assert!(
        profile(&s, "p1")["selections"].get("自动").is_none(),
        "auto group must not keep a manual freeze"
    );
    let sel = &profile(&s, "p1")["selections"]["手选"];
    assert!(sel.get("state").is_some());
}

#[test]
fn n04_selection_revision_race_failed_choice_and_delay_lifecycle() {
    let _g = serial();
    let dir = fresh("n04");
    init(&dir);
    ok(compose_direct(
        "p1",
        candidate(
            "p1",
            1,
            &tree(vec![
                proxy("节点A", "a.test"),
                proxy("节点B", "b.test"),
                proxy("节点C", "c.test"),
            ]),
        ),
    ));
    ok(save_group(
        "p1",
        json!({"name":"选择","type":"select","sources":[{"kind":"hand","members":["节点A","节点B","节点C"]}]}),
    ));
    let g = group_json(&snap(), "p1", "选择");
    let ids: Vec<String> = g["members"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["member_id"].as_str().unwrap().to_owned())
        .collect();
    let base = rev();
    let rb = send_at(
        Some("p1"),
        "selection_save",
        base,
        &req_id(),
        json!({"group":"选择","member_id":ids[1]}),
    );
    assert!(rb.ok);
    // A second click based on the same revision is rejected after B committed.
    let ra = send_at(
        Some("p1"),
        "selection_save",
        base,
        &req_id(),
        json!({"group":"选择","member_id":ids[0]}),
    );
    assert!(!ra.ok);
    assert!(
        codes(&ra).iter().any(|c| c == "revision_conflict"),
        "{:?}",
        ra.diagnostics
    );
    assert_eq!(
        profile(&snap(), "p1")["selections"]["选择"]["member_id"],
        ids[1]
    );
    let bad = call(
        Some("p1"),
        "selection_save",
        json!({"group":"选择","member_id":"not-a-member"}),
    );
    assert!(!bad.ok);
    assert!(
        codes(&bad).iter().any(|c| c == "selection_not_member"),
        "{:?}",
        bad.diagnostics
    );
    let rb2 = ok(call(None, "selection_readback", json!({"profile_id":"p1"})));
    assert_eq!(rb2["selections"]["选择"]["member_id"], ids[1]);
    // Delay cancellation and subscription replacement: late probes never write results.
    let s = snap();
    let pid = profile(&s, "p1");
    assert!(pid["delay_batches"].is_array());
    let before = rev();
    let stale_preview = send_at(
        Some("p1"),
        "preview",
        before,
        &req_id(),
        json!({"intent":"compose","payload":candidate("p1", 2, &tree(vec![proxy("节点A", "a.test"), proxy("节点B", "b.test"), proxy("节点C", "c.test")]))}),
    );
    assert!(stale_preview.ok);
    let cancel = call(
        None,
        "cancel",
        json!({"preview_id": stale_preview.data["preview_id"]}),
    );
    assert!(cancel.ok);
    let cf = call(
        Some("p1"),
        "confirm",
        json!({"preview_id": stale_preview.data["preview_id"], "digest": stale_preview.data["digest"], "profile_id":"p1"}),
    );
    assert!(!cf.ok);
    assert!(
        codes(&cf).iter().any(|c| c == "preview_stale"
            || c == "preview_superseded"
            || c == "preview_unknown"
            || c == "preview_not_found"),
        "{:?}",
        cf.diagnostics
    );
    assert_eq!(profile(&snap(), "p1")["node_count"], 3);
}

#[test]
fn n05_local_edit_protocol_switch_validation_bulk_collision_and_rewrite() {
    let _g = serial();
    let dir = fresh("n05");
    init(&dir);
    ok(compose_direct(
        "p1",
        candidate(
            "p1",
            1,
            &tree(vec![
                proxy("订阅甲", "sub-a.test"),
                proxy("订阅乙", "sub-b.test"),
            ]),
        ),
    ));
    let local = json!({"name":"本地一","type":"ss","server":"local.test","port":8388,"cipher":"aes-128-gcm","password":"local-secret"});
    let added = ok(call(Some("p1"), "local_add", json!({"node": local})));
    let lid = added["node_id"].as_str().unwrap().to_owned();
    assert!(!contains_secret(&snap(), "local-secret"));
    // Editing from another profile is rejected without a write.
    let before = snap();
    let wrong = call(
        Some("p1"),
        "local_edit",
        json!({"profile_id":"other","node_id":lid,"patch":{"name":"不应写入"}}),
    );
    assert!(!wrong.ok);
    assert_eq!(snap()["global_revision"], before["global_revision"]);
    // Protocol switch: unknown/incompatible patch key is rejected (no partial write).
    let incompatible = call(
        Some("p1"),
        "local_edit",
        json!({"node_id":lid,"patch":{"type":"vmess","uuid":"12345678-1234-1234-1234-123456789abc","cipher":"aes-128-gcm","udp":true}}),
    );
    assert!(!incompatible.ok);
    assert!(
        codes(&incompatible)
            .iter()
            .any(|c| c == "node_field_incompatible"),
        "{:?}",
        incompatible.diagnostics
    );
    assert_eq!(node_id(&snap(), "p1", "本地一"), lid);
    // Accepted switch carries only compatible fields and reports old-only fields as warnings.
    let switched = call(
        Some("p1"),
        "local_edit",
        json!({"node_id":lid,"patch":{"type":"vmess","uuid":"12345678-1234-1234-1234-123456789abc","cipher":"aes-128-gcm","port":8443}}),
    );
    assert!(switched.ok, "{:?}", switched.diagnostics);
    let s = snap();
    let p = profile(&s, "p1");
    let rec = p["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["node_id"] == lid)
        .unwrap();
    assert_eq!(rec["kind"], "vmess");
    assert!(!contains_secret(&s, "local-secret"));
    assert!(
        rec["fields"]
            .get("uuid")
            .map(|v| v == localnode::MASK)
            .unwrap_or(false)
    );
    // Bulk rename collision must leave all names untouched.
    let col = call(
        Some("p1"),
        "bulk_apply",
        json!({"filter":{"kind":"node_ids","value":[lid]},"op":{"kind":"rename_literal","find":"本地一","replace":"订阅甲"}}),
    );
    assert!(!col.ok);
    assert!(
        codes(&col).iter().any(|c| c == "node_name_duplicate"),
        "{:?}",
        col.diagnostics
    );
    assert_eq!(node_id(&snap(), "p1", "本地一"), lid);
    // A subscription node referenced by a manual group cannot be deleted without replacement.
    ok(save_group(
        "p1",
        json!({"name":"引用组","type":"select","sources":[{"kind":"hand","members":["订阅甲"]}]}),
    ));
    let sub_a = node_id(&snap(), "p1", "订阅甲");
    let sub_b = node_id(&snap(), "p1", "订阅乙");
    let denied = call(Some("p1"), "node_delete", json!({"node_id":sub_a}));
    assert!(!denied.ok);
    assert!(
        codes(&denied).iter().any(|c| c == "node_reference_exists"),
        "{:?}",
        denied.diagnostics
    );
    let replaced = ok(call(
        Some("p1"),
        "node_delete",
        json!({"node_id":sub_a,"replacement_node_id":sub_b}),
    ));
    assert_eq!(replaced["references_rewritten"], 1);
    let s = snap();
    let g = group_json(&s, "p1", "引用组");
    assert_eq!(member_names(&g), vec!["订阅乙"]);
    assert!(
        profile(&s, "p1")["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|n| n["node_id"] == sub_a)
            .unwrap()["deleted"]
            == true
    );
    // Cancelling an edit preview leaves the local node unchanged.
    let base = rev();
    let pv = send_at(
        Some("p1"),
        "preview",
        base,
        &req_id(),
        json!({"intent":"local_edit","payload":{"node_id":lid,"patch":{"name":"不应提交"}}}),
    );
    assert!(pv.ok, "{:?}", pv.diagnostics);
    ok(call(
        None,
        "cancel_preview",
        json!({"preview_id":pv.data["preview_id"]}),
    ));
    let cf = send_at(
        Some("p1"),
        "confirm",
        base,
        &req_id(),
        json!({"preview_id":pv.data["preview_id"],"digest":pv.data["digest"],"profile_id":"p1"}),
    );
    assert!(!cf.ok);
    assert_eq!(node_id(&snap(), "p1", "本地一"), lid);
    // Re-compose (subscription update) preserves the local overlay and local edits.
    ok(compose_direct(
        "p1",
        candidate(
            "p1",
            2,
            &tree(vec![
                proxy("订阅甲", "sub-a.test"),
                proxy("订阅乙", "sub-b.test"),
            ]),
        ),
    ));
    let s = snap();
    assert!(
        profile(&s, "p1")["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|n| n["node_id"] == lid && n["kind"] == "vmess")
    );
    assert_eq!(
        group_json(&s, "p1", "引用组")["members"][0]["member_id"],
        format!("n:{sub_b}")
    );
    init(&dir);
    let s = snap();
    assert!(
        profile(&s, "p1")["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|n| n["node_id"] == lid && n["kind"] == "vmess")
    );
}

#[test]
fn n07_group_families_validation_late_provider_rules_and_restart() {
    let _g = serial();
    let dir = fresh("n07");
    init(&dir);
    let tree_val = tree(vec![proxy("香港01", "hk.test"), proxy("日本01", "jp.test")]);
    ok(compose_direct("p1", candidate("p1", 1, &tree_val)));
    let valid_kinds = [
        json!({"name":"选择组","type":"select","sources":[{"kind":"keyword","keyword":"香港"}],"excludes":[{"kind":"keyword","keyword":"日本"}]}),
        json!({"name":"测速组","type":"url-test","sources":[{"kind":"region","region":"HK"}],"url":"https://example.test/ping","interval":300,"tolerance":50}),
        json!({"name":"回退组","type":"fallback","sources":[{"kind":"regex","pattern":"香港"}],"url":"http://127.0.0.1:8080/ping","interval":600}),
        json!({"name":"均衡组","type":"load-balance","sources":[{"kind":"keyword","keyword":"0"}],"url":"https://example.test/ping","interval":300,"strategy":"consistent-hashing"}),
    ];
    for g in valid_kinds.clone() {
        let r = save_group("p1", g);
        assert!(r.ok, "{:?}", r.diagnostics);
    }
    let s = snap();
    let p = profile(&s, "p1");
    let groups = p["groups"].as_array().unwrap();
    for g in groups {
        assert!(
            g["invalid"]
                .as_array()
                .map(|a| a.is_empty())
                .unwrap_or(false)
                || g["invalid"].is_null(),
            "invalid group: {g}"
        );
    }
    // Provider group depends on provider status that can arrive later; explicit bad parameters deactivate it visibly.
    let late = save_group(
        "p1",
        json!({"name":"机场晚到","type":"select","sources":[{"kind":"providers","names":["晚到机场"]}]}),
    );
    assert!(late.ok, "{:?}", late.diagnostics);
    let g = group_json(&snap(), "p1", "机场晚到");
    assert!(g["members"].as_array().unwrap().is_empty());
    assert!(g.get("empty_reason").is_some() && !g["empty_reason"].is_null());
    let bad_params = [
        json!({"name":"坏类型","type":"wrong","sources":[{"kind":"hand","members":["b:DIRECT"]}]}),
        json!({"name":"坏间隔","type":"url-test","sources":[{"kind":"hand","members":["b:DIRECT"]}],"interval":1,"url":"https://example.test/x"}),
        json!({"name":"坏策略","type":"load-balance","sources":[{"kind":"hand","members":["b:DIRECT"]}],"interval":300,"url":"https://example.test/x","strategy":"nope"}),
        json!({"name":"坏字段","type":"select","sources":[{"kind":"hand","members":["b:DIRECT"]}],"unknown_number":7}),
    ];
    for g in bad_params {
        let r = save_group("p1", g.clone());
        assert!(!r.ok, "expected rejected: {g}");
    }
    // Rules referencing groups survive validation/reorder; unknown references are rejected without wiping old rules.
    let rule_good = json!({"rules":[{"type":"DOMAIN-SUFFIX","value":"example.test","target":"选择组"},{"type":"MATCH","target":"DIRECT"}]});
    let r = call(Some("p1"), "rules_save", rule_good);
    if r.ok {
        assert!(
            !profile(&snap(), "p1")["rules"]
                .as_array()
                .unwrap()
                .is_empty()
        );
    } else {
        assert!(r.diagnostics.iter().all(|d| d.severity == Severity::Error));
    }
    let bad_rule = call(
        Some("p1"),
        "rules_save",
        json!({"rules":[{"type":"MATCH","target":"不存在的组"}]}),
    );
    assert!(!bad_rule.ok, "unknown rule target must be rejected");
    // Deleting a group still referenced by a group is blocked.
    ok(save_group(
        "p1",
        json!({"name":"上层组","type":"select","sources":[{"kind":"hand","members":["g:选择组"]}]}),
    ));
    let del = call(Some("p1"), "group_delete", json!({"name":"选择组"}));
    assert!(!del.ok);
    assert!(
        codes(&del).iter().any(|c| c == "group_in_use"
            || c == "group_referenced"
            || c == "group_reference_exists"),
        "{:?}",
        del.diagnostics
    );
    init(&dir);
    let persisted = snap();
    let names: Vec<String> = profile(&persisted, "p1")["groups"]
        .as_array()
        .unwrap()
        .iter()
        .map(|g| g["name"].as_str().unwrap().to_owned())
        .collect();
    assert!(names.contains(&"选择组".to_owned()) && names.contains(&"机场晚到".to_owned()));
}

#[test]
fn envelope_unknown_action_bad_revision_and_persistence_boundaries() {
    let _g = serial();
    let dir = fresh("edges");
    init(&dir);
    let wrong_module = handle(FeatureCommand::new(
        "other",
        "snapshot",
        RequestEnvelope::new(req_id(), None, 0),
        json!({}),
    ));
    assert!(!wrong_module.ok);
    let before = snap();
    let unknown = call(None, "surely_unknown", json!({}));
    assert!(!unknown.ok);
    assert!(
        codes(&unknown).iter().any(|c| c == "unknown_action"),
        "{:?}",
        unknown.diagnostics
    );
    assert_eq!(snap()["global_revision"], before["global_revision"]);
    let stale = send_at(
        None,
        "group_save",
        rev().saturating_sub(1),
        &req_id(),
        json!({"group":{"name":"G","type":"select","sources":[{"kind":"hand","members":["b:DIRECT"]}]}}),
    );
    if rev() > 0 {
        assert!(!stale.ok);
        assert!(
            codes(&stale).iter().any(|c| c == "revision_conflict"),
            "{:?}",
            stale.diagnostics
        );
    }
    let mut env = RequestEnvelope::new(req_id(), None, rev());
    env.cancelled = true;
    env.phase = FeaturePhase::Cancelled;
    let cancelled = handle(FeatureCommand::new(
        "nodes",
        "group_save",
        env,
        json!({"group":{"name":"G","type":"select","sources":[{"kind":"hand","members":["b:DIRECT"]}]}}),
    ));
    assert!(!cancelled.ok);
    assert!(
        codes(&cancelled).iter().any(|c| c == "request_cancelled"),
        "{:?}",
        cancelled.diagnostics
    );
    // A corrupted store is reported, not silently replaced on refresh.
    std::fs::write(dir.join("nodes_store.json"), b"{not valid json").unwrap();
    init(&dir);
    let broken = snap();
    assert!(
        broken["load_error"].as_str().is_some(),
        "expected load_error: {broken}"
    );
}

#[test]
fn snapshots_show_only_masked_fields_and_safe_diagnostics() {
    let _g = serial();
    let dir = fresh("mask");
    init(&dir);
    let secret = "SYNTHETIC-UNIQUE-TOP-SECRET-9381";
    let node = json!({"name":"秘密节点","type":"trojan","server":"secret.test","port":443,"password":secret,"sni":"example.test","skip-cert-verify":true});
    let t = json!({"proxies":[node]});
    let c = candidate("p1", 1, &t);
    let r = compose_direct("p1", c);
    assert!(r.ok, "{:?}", r.diagnostics);
    let s = snap();
    let txt = serde_json::to_string(&s).unwrap();
    assert!(!txt.contains(secret), "secret leaked into snapshot");
    assert!(profile(&s, "p1")["nodes"][0]["fields"]["password"] == localnode::MASK);
    let ps = send_at(
        Some("p1"),
        "preview",
        rev(),
        &req_id(),
        json!({"intent":"local_add","payload":{"node":{"name":"新秘密","type":"trojan","server":"x.test","port":443,"password":secret}}}),
    );
    assert!(ps.ok);
    assert!(!serde_json::to_string(&ps).unwrap().contains(secret));
    let all = serde_json::to_string(&snap()).unwrap();
    assert!(!all.contains(secret));
    assert!(ps.diagnostics.iter().all(|d| d.redacted));
}

#[test]
fn group_operations_are_atomic_on_validation_failure() {
    let _g = serial();
    let dir = fresh("atomic");
    init(&dir);
    ok(compose_direct(
        "p1",
        candidate("p1", 1, &tree(vec![proxy("甲", "a.test")])),
    ));
    let before = snap();
    let r = save_group(
        "p1",
        json!({"name":"坏","type":"url-test","sources":[{"kind":"hand","members":["b:NOPE"]}],"interval":1}),
    );
    assert!(!r.ok);
    assert_eq!(
        profile(&snap(), "p1")["groups"].as_array().unwrap().len(),
        0
    );
    assert_eq!(snap()["global_revision"], before["global_revision"]);
    let l = call(
        Some("p1"),
        "local_add",
        json!({"node":{"name":"DIRECT","type":"ss","server":"x.test","port":1,"cipher":"aes-128-gcm","password":"x"}}),
    );
    assert!(!l.ok);
    assert_eq!(profile(&snap(), "p1")["node_count"], 1);
}

struct TestProbe;
impl runtime::DelayProbe for TestProbe {
    fn probe(&self, node: &Value, _timeout: std::time::Duration) -> runtime::ProbeOutcome {
        match node.get("server").and_then(Value::as_str).unwrap_or("") {
            "slow.test" => {
                std::thread::sleep(std::time::Duration::from_millis(90));
                runtime::ProbeOutcome::Measured(42)
            }
            "fail.test" => runtime::ProbeOutcome::Failed,
            _ => runtime::ProbeOutcome::Measured(17),
        }
    }
}

#[test]
fn n04_delay_results_cancel_restart_and_stale_revision_are_isolated() {
    let _g = serial();
    let dir = fresh("delay");
    init(&dir);
    ok(compose_direct(
        "p1",
        candidate(
            "p1",
            1,
            &tree(vec![
                proxy("快节点", "fast.test"),
                proxy("慢节点", "slow.test"),
                proxy("坏节点", "fail.test"),
            ]),
        ),
    ));
    runtime::set_probe_override(Some(std::sync::Arc::new(TestProbe)));
    let ids = vec![
        node_id(&snap(), "p1", "快节点"),
        node_id(&snap(), "p1", "慢节点"),
        node_id(&snap(), "p1", "坏节点"),
    ];
    let started = call(
        Some("p1"),
        "delay_start",
        json!({"node_ids": ids, "timeout_ms": 1000}),
    );
    assert!(started.ok, "{:?}", started.diagnostics);
    let batch_id = started.data["batch_id"].as_str().unwrap().to_owned();
    let mut s = snap();
    for _ in 0..250 {
        s = snap();
        if profile(&s, "p1")["delay_results_count"].as_u64() == Some(3) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let p = profile(&s, "p1");
    assert_eq!(p["delay_results_count"], 3, "{p}");
    let found = |name: &str| {
        p["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|n| n["name"] == name)
            .unwrap()["delay"]
            .clone()
    };
    assert_eq!(found("快节点")["delay_ms"], 17);
    assert_eq!(found("快节点")["status"], "measured");
    assert_eq!(found("慢节点")["delay_ms"], 42);
    assert_eq!(found("坏节点")["status"], "failed");
    assert!(
        p["delay_batches"]
            .as_array()
            .unwrap()
            .iter()
            .any(|b| b["batch_id"] == batch_id.as_str()
                && b["status"] == "completed"
                && b["valid"] == true)
    );
    let measured_at = found("快节点")["measured_at"].clone();
    let slow_measured_at = found("慢节点")["measured_at"].clone();
    // Cancelling a second batch prevents late probes from overwriting committed
    // results. Only the slow probe is scheduled so the cancel is issued before
    // its result can arrive, while the 90ms result still lands during the wait.
    let slow_id = node_id(&snap(), "p1", "慢节点");
    let second = call(
        Some("p1"),
        "delay_start",
        json!({"node_ids": [slow_id], "timeout_ms": 1000}),
    );
    assert!(second.ok);
    let bid2 = second.data["batch_id"].as_str().unwrap().to_owned();
    let cancelled = call(None, "delay_cancel", json!({"batch_id": bid2}));
    assert!(cancelled.ok, "{:?}", cancelled.diagnostics);
    std::thread::sleep(std::time::Duration::from_millis(220));
    let s2 = snap();
    let p2 = profile(&s2, "p1");
    let after = p2["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["name"] == "慢节点")
        .unwrap()["delay"]
        .clone();
    assert_eq!(after["measured_at"], slow_measured_at);
    let after_fast = p2["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["name"] == "快节点")
        .unwrap()["delay"]
        .clone();
    assert_eq!(after_fast["measured_at"], measured_at);
    assert!(
        p2["delay_batches"]
            .as_array()
            .unwrap()
            .iter()
            .any(|b| b["batch_id"] == bid2.as_str() && b["status"] == "cancelled")
    );
    // Replacing the subscription revision invalidates an in-flight batch; late probes are dropped.
    assert!(
        call(
            Some("p1"),
            "delay_start",
            json!({"node_ids": ids, "timeout_ms": 1000})
        )
        .ok
    );
    let mut c2 = candidate(
        "p1",
        2,
        &tree(vec![
            proxy("快节点", "fast.test"),
            proxy("慢节点", "slow.test"),
            proxy("坏节点", "fail.test"),
        ]),
    );
    c2["raw_yaml"] = Value::String(
        serde_yaml::to_string(&tree(vec![
            proxy("快节点", "fast.test"),
            proxy("慢节点", "slow.test"),
            proxy("坏节点", "fail.test"),
        ]))
        .unwrap(),
    );
    let r = compose_direct("p1", c2);
    assert!(r.ok, "{:?}", r.diagnostics);
    std::thread::sleep(std::time::Duration::from_millis(220));
    let final_snap = snap();
    assert_eq!(profile(&final_snap, "p1")["delay_results_count"], 0);
    runtime::set_probe_override(None);
}

struct N06Metrics {
    count: usize,
    compose_ms: u128,
    group_ms: u128,
    snapshot_ms: u128,
    filter_us: u128,
    visible_cards: usize,
    clicks_ms: u128,
    feedback_ms: Vec<f64>,
}

/// Shared N06 workload: the default test owns all functional assertions. The
/// ignored gate below reruns the same workload to record wall-clock feedback.
fn run_n06_large_profile_scenario() -> N06Metrics {
    use std::time::Instant;
    let dir = fresh("perf");
    init(&dir);
    let count = 5000usize;
    let many: Vec<Value> = (0..count)
        .map(|i| {
            json!({
                "name": format!("香港{:05}", i), "type": "ss", "server": format!("hk{:05}.test", i),
                "port": 8388, "cipher": "aes-128-gcm", "password": format!("pw-{i}")
            })
        })
        .collect();
    let t = tree(many);
    let t0 = Instant::now();
    let r = compose_direct("p1", candidate("p1", 1, &t));
    let compose_ms = t0.elapsed().as_millis();
    assert!(r.ok, "{:?}", r.diagnostics);
    let t1 = Instant::now();
    let g = ok(save_group(
        "p1",
        json!({"name":"香港大组","type":"select","sources":[{"kind":"region","region":"HK"}],"excludes":[{"kind":"keyword","keyword":"香港04999"}]}),
    ));
    let group_ms = t1.elapsed().as_millis();
    assert_eq!(g["group"], "香港大组");
    let t2 = Instant::now();
    let s = snapshot();
    let p = profile(&s, "p1");
    let visible_filter_started = Instant::now();
    let filtered: Vec<&Value> = p["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|n| {
            n["active"] == true
                && n["region"] == "HK"
                && !n["name"].as_str().unwrap_or("").contains("香港04999")
        })
        .take(80)
        .collect();
    let filter_us = visible_filter_started.elapsed().as_micros();
    let snapshot_ms = t2.elapsed().as_millis();
    assert_eq!(p["node_count"], count);
    assert_eq!(filtered.len(), 80);
    let visible_cards = filtered.len();
    let group = group_json(&s, "p1", "香港大组");
    assert_eq!(group["members"].as_array().unwrap().len(), count - 1);
    let names: Vec<String> = p["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n["name"].as_str().unwrap_or("").to_owned())
        .collect();
    for (i, name) in names.iter().enumerate().take(count) {
        assert_eq!(name, &format!("香港{:05}", i));
    }
    // Twenty alternating clicks are each read back against the committed selection.
    let g0 = group["members"][0]["member_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let g1 = group["members"][1]["member_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let g0_name = group["members"][0]["name"].as_str().unwrap().to_owned();
    let g1_name = group["members"][1]["name"].as_str().unwrap().to_owned();
    let main_before = std::fs::read(dir.join("nodes_store.json")).unwrap();
    let mut feedback_ms = Vec::with_capacity(20);
    let click_started = Instant::now();
    let mut last_want = String::new();
    // Measure backend request feedback against a known base revision. Calling
    // the snapshot helper to discover the revision is a separate UI read and
    // must not be charged to the click acknowledgement.
    let mut click_revision = rev();
    for i in 0..20 {
        let (want, want_name) = if i % 2 == 0 {
            (&g1, &g1_name)
        } else {
            (&g0, &g0_name)
        };
        let started = Instant::now();
        let reply = send_at(
            Some("p1"),
            "selection_save",
            click_revision,
            &req_id(),
            json!({"group":"香港大组","member_id":want}),
        );
        feedback_ms.push(started.elapsed().as_secs_f64() * 1000.0);
        assert_eq!(ok(reply)["saved"], true);
        click_revision += 1;
        assert_eq!(rev(), click_revision);
        let rb = ok(send_at(
            None,
            "selection_readback",
            click_revision,
            &req_id(),
            json!({"profile_id":"p1"}),
        ));
        assert_eq!(rb["selections"]["香港大组"]["member_id"], want.as_str());
        // The saved member must also be the first generated candidate in
        // the live composed tree, not just the selection map/overlay.
        let live_first = runtime()
            .as_mut()
            .unwrap()
            .composed_group_first_for_test("p1", "香港大组");
        assert_eq!(
            live_first.as_deref(),
            Some(want_name.as_str()),
            "click round {i}"
        );
        last_want = want.clone();
    }
    let clicks_ms = click_started.elapsed().as_millis();
    // The full node store must not be rewritten by selection clicks.
    assert_eq!(
        main_before,
        std::fs::read(dir.join("nodes_store.json")).unwrap()
    );
    assert!(dir.join("nodes_selections.json").is_file());
    // Export inputs (tree + YAML + digest) are refreshed and stay consistent.
    let exported = runtime()
        .as_mut()
        .unwrap()
        .composed_export_for_test("p1")
        .unwrap();
    let yaml = exported["yaml"].as_str().unwrap();
    assert_eq!(
        sha256_hex(yaml.as_bytes()),
        exported["digest"].as_str().unwrap()
    );
    let parsed: Value = serde_yaml::from_str(yaml).unwrap();
    assert_eq!(
        parsed["proxy-groups"]
            .as_array()
            .unwrap()
            .iter()
            .find(|g| g["name"] == "香港大组")
            .unwrap()["proxies"][0],
        g0_name.as_str()
    );
    // A new process/runtime reconstructs the last clicked selection AND
    // re-renders derived output from that selection (not the prior store tree).
    init(&dir);
    let restarted = snap();
    assert_eq!(profile(&restarted, "p1")["node_count"], count);
    assert_eq!(
        profile(&restarted, "p1")["selections"]["香港大组"]["member_id"],
        last_want.as_str()
    );
    let restored_first = runtime()
        .as_mut()
        .unwrap()
        .composed_group_first_for_test("p1", "香港大组");
    assert_eq!(
        restored_first.as_deref(),
        Some(g0_name.as_str()),
        "restart must observe the last clicked selection"
    );
    let restored_export = runtime()
        .as_mut()
        .unwrap()
        .composed_export_for_test("p1")
        .unwrap();
    // Note: last click (i=19) is g0, so the expected first member is g0_name.
    assert_eq!(
        sha256_hex(restored_export["yaml"].as_str().unwrap().as_bytes()),
        profile(&restarted, "p1")["composed_digest"]
            .as_str()
            .unwrap()
    );
    N06Metrics {
        count,
        compose_ms,
        group_ms,
        snapshot_ms,
        filter_us,
        visible_cards,
        clicks_ms,
        feedback_ms,
    }
}

#[test]
fn n06_large_profile_snapshot_filter_and_twenty_selection_roundtrips() {
    let _g = serial();
    let metrics = run_n06_large_profile_scenario();
    assert_eq!(metrics.count, 5000);
    assert_eq!(metrics.visible_cards, 80);
    assert_eq!(metrics.feedback_ms.len(), 20);
}

#[test]
#[ignore = "performance gate: run explicitly on a quiet machine; wall-clock fsync latency is environment dependent"]
fn n06_performance_gate_selection_feedback_p95() {
    let _g = serial();
    let metrics = run_n06_large_profile_scenario();
    let mut sorted = metrics.feedback_ms.clone();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let p50 = sorted[9];
    let p95 = sorted[18];
    let max = sorted[19];
    eprintln!(
        "N06_PERF nodes={} compose_ms={} group_save_ms={} snapshot_ms={} filter_us={} visible_cards={} click_roundtrips=20 clicks_ms={} feedback_p50_ms={p50:.3} feedback_p95_ms={p95:.3} feedback_max_ms={max:.3} samples={:?}",
        metrics.count,
        metrics.compose_ms,
        metrics.group_ms,
        metrics.snapshot_ms,
        metrics.filter_us,
        metrics.visible_cards,
        metrics.clicks_ms,
        metrics.feedback_ms
    );
    assert!(
        p95 <= 100.0,
        "selection feedback p95 {p95:.2}ms exceeds 100ms; samples={:?}",
        metrics.feedback_ms
    );
    assert!(
        metrics.compose_ms < 60_000,
        "compose too slow: {}ms",
        metrics.compose_ms
    );
    assert!(
        metrics.snapshot_ms < 10_000,
        "snapshot too slow: {}ms",
        metrics.snapshot_ms
    );
}

#[test]
fn selection_overlay_failure_is_atomic_and_stale_or_corrupt_state_is_rejected() {
    let _g = serial();
    let dir = fresh("selection-overlay-boundary");
    init(&dir);
    let t = tree(vec![proxy("甲", "a.test"), proxy("乙", "b.test")]);
    assert!(compose_direct("p1", candidate("p1", 1, &t)).ok);
    assert!(
        save_group(
            "p1",
            json!({"name":"手选","type":"select","sources":[{"kind":"hand","members":["甲","乙"]}]})
        )
        .ok
    );
    let a_id = node_id(&snap(), "p1", "甲");
    let b_id = node_id(&snap(), "p1", "乙");
    let a_ref = format!("n:{a_id}");
    let b_ref = format!("n:{b_id}");
    assert_eq!(ok(select("p1", "手选", &a_ref))["saved"], true);
    let overlay_path = dir.join("nodes_selections.json");
    let good_overlay = std::fs::read(&overlay_path).unwrap();
    // Block the atomic replace of the overlay with a directory at its target.
    std::fs::remove_file(&overlay_path).unwrap();
    std::fs::create_dir(&overlay_path).unwrap();
    let before_rev = rev();
    let failed = select("p1", "手选", &b_ref);
    assert!(!failed.ok);
    assert_eq!(codes(&failed), vec!["store_io".to_owned()]);
    assert_eq!(rev(), before_rev);
    let rb = ok(call(None, "selection_readback", json!({"profile_id":"p1"})));
    assert_eq!(rb["selections"]["手选"]["member_id"], a_ref.as_str());
    // No torn temporary file is left and the prior durable overlay is intact.
    let leftovers: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().contains(".tmp-"))
        .collect();
    assert!(leftovers.is_empty());
    std::fs::remove_dir(&overlay_path).unwrap();
    std::fs::write(&overlay_path, &good_overlay).unwrap();
    // An old base revision is rejected without changing selection or revision.
    let stale = send_at(
        Some("p1"),
        "selection_save",
        before_rev.saturating_sub(1),
        &req_id(),
        json!({"group":"手选","member_id":b_ref}),
    );
    assert!(!stale.ok);
    assert_eq!(codes(&stale), vec!["revision_conflict".to_owned()]);
    init(&dir);
    let s = snap();
    assert_eq!(
        profile(&s, "p1")["selections"]["手选"]["member_id"],
        a_ref.as_str()
    );
    // A malformed overlay fails closed instead of silently discarding selections.
    std::fs::write(&overlay_path, b"{broken").unwrap();
    init(&dir);
    assert_eq!(snapshot()["load_error"], "store_corrupt");
    let rejected = call(None, "snapshot", json!({}));
    assert!(!rejected.ok);
    assert_eq!(codes(&rejected), vec!["store_corrupt".to_owned()]);
}

#[test]
fn synthetic_fixtures_drive_compose_group_and_mask_smoke() {
    let _g = serial();
    let dir = fresh("fixtures");
    init(&dir);
    let candidate: Value = serde_json::from_str(include_str!(
        "../../../tests/fixtures/nodes/compose-smoke.json"
    ))
    .unwrap();
    let group_payload: Value = serde_json::from_str(include_str!(
        "../../../tests/fixtures/nodes/group-smoke.json"
    ))
    .unwrap();
    let local_payload: Value = serde_json::from_str(include_str!(
        "../../../tests/fixtures/nodes/local-node-smoke.json"
    ))
    .unwrap();
    let (pv, cf) = preview_and_confirm("smoke", "compose", candidate);
    assert!(pv.ok, "{:?}", pv.diagnostics);
    assert!(cf.ok, "{:?}", cf.diagnostics);
    let (gpv, gcf) = preview_and_confirm("smoke", "group_save", group_payload);
    assert!(gpv.ok, "{:?}", gpv.diagnostics);
    assert!(gcf.ok, "{:?}", gcf.diagnostics);
    let s = snap();
    assert_eq!(
        member_names(&group_json(&s, "smoke", "香港")),
        vec!["香港01", "香港02"]
    );
    assert!(!contains_secret(&s, "synthetic-smoke-secret"));
    // Local fixture points at loopback only; it is stored masked and never dialed here.
    let added = call(Some("smoke"), "local_add", local_payload);
    assert!(added.ok, "{:?}", added.diagnostics);
    let s = snap();
    assert!(!contains_secret(&s, "synthetic-local-secret"));
    assert_eq!(profile(&s, "smoke")["local"]["added"], 1);
}

#[test]
fn selection_fast_path_refreshes_export_compose_and_restart() {
    let _g = serial();
    let dir = fresh("selection-derived-output");
    init(&dir);
    let t1 = tree(vec![
        proxy("甲", "a.test"),
        proxy("乙", "b.test"),
        proxy("丙", "c.test"),
    ]);
    assert!(compose_direct("p1", candidate("p1", 1, &t1)).ok);
    assert!(save_group("p1", json!({"name":"切换","type":"select","sources":[{"kind":"hand","members":["甲","乙","丙"]}]})).ok);
    let s = snap();
    let a_id = node_id(&s, "p1", "甲");
    let b_id = node_id(&s, "p1", "乙");
    let c_id = node_id(&s, "p1", "丙");
    assert_eq!(
        runtime()
            .as_mut()
            .unwrap()
            .composed_group_first_for_test("p1", "切换")
            .as_deref(),
        Some("甲")
    );
    let first_in_export = |dir: &std::path::Path| -> String {
        let _ = dir;
        let out = runtime()
            .as_mut()
            .unwrap()
            .composed_export_for_test("p1")
            .unwrap();
        let yaml = out["yaml"].as_str().unwrap();
        assert_eq!(sha256_hex(yaml.as_bytes()), out["digest"].as_str().unwrap());
        let parsed_tree = &out["tree"]["proxy-groups"];
        let parsed_yaml: Value = serde_yaml::from_str(yaml).unwrap();
        let pick = |root: &Value| {
            root.as_array()
                .unwrap()
                .iter()
                .find(|g| g["name"] == "切换")
                .unwrap()["proxies"][0]
                .as_str()
                .unwrap()
                .to_owned()
        };
        let from_tree = pick(parsed_tree);
        assert_eq!(
            pick(&parsed_yaml["proxy-groups"]),
            from_tree,
            "tree and YAML export must agree"
        );
        from_tree
    };
    assert_eq!(first_in_export(&dir), "甲");
    ok(select("p1", "切换", &format!("n:{b_id}")));
    assert_eq!(
        first_in_export(&dir),
        "乙",
        "live export must use the newly selected member"
    );
    let s = snap();
    let p = profile(&s, "p1");
    assert_eq!(
        p["selections"]["切换"]["member_id"],
        format!("n:{b_id}").as_str()
    );
    // Restart consumes only the compact selection overlay and must reconstruct
    // the same rendered group order, not reuse the old base tree.
    init(&dir);
    let restarted = snap();
    assert_eq!(
        profile(&restarted, "p1")["selections"]["切换"]["member_id"],
        format!("n:{b_id}").as_str()
    );
    assert_eq!(
        runtime()
            .as_mut()
            .unwrap()
            .composed_group_first_for_test("p1", "切换")
            .as_deref(),
        Some("乙")
    );
    assert_eq!(first_in_export(&dir), "乙");
    assert_eq!(
        sha256_hex(
            runtime()
                .as_mut()
                .unwrap()
                .composed_export_for_test("p1")
                .unwrap()["yaml"]
                .as_str()
                .unwrap()
                .as_bytes()
        ),
        profile(&restarted, "p1")["composed_digest"]
            .as_str()
            .unwrap()
    );
    // A later source compose must preserve and render the chosen member, then
    // another quick click after compose must survive a final restart.
    let t2 = tree(vec![
        proxy("甲", "a.test"),
        proxy("乙", "b.test"),
        proxy("丙", "c.test"),
        proxy("丁", "d.test"),
    ]);
    let r = compose_direct("p1", candidate("p1", 2, &t2));
    assert!(r.ok, "{:?}", r.diagnostics);
    let after_compose = snap();
    assert_eq!(profile(&after_compose, "p1")["node_count"], 4);
    assert_eq!(
        profile(&after_compose, "p1")["selections"]["切换"]["member_id"],
        format!("n:{b_id}").as_str()
    );
    assert_eq!(first_in_export(&dir), "乙");
    ok(select("p1", "切换", &format!("n:{c_id}")));
    assert_eq!(first_in_export(&dir), "丙");
    init(&dir);
    let final_snap = snap();
    assert_eq!(profile(&final_snap, "p1")["node_count"], 4);
    assert_eq!(
        profile(&final_snap, "p1")["selections"]["切换"]["member_id"],
        format!("n:{c_id}").as_str()
    );
    assert_eq!(first_in_export(&dir), "丙");
    let _ = a_id;
}

#[test]
fn composed_candidate_raw_yaml_tracks_recomputed_tree_and_can_be_reapplied() {
    let _g = serial();
    let dir = fresh("composed-candidate-consistency");
    init(&dir);
    let source = tree(vec![proxy("重放甲", "replay-a.test")]);
    let first = ok(compose_direct("p1", candidate("p1", 1, &source)));
    let returned = first["candidate"].clone();
    let returned_tree = returned["tree"].clone();
    assert!(
        returned_tree.get("proxy-groups").is_some(),
        "compose must materialize proxy-groups in the recomputed tree"
    );
    let raw = returned["raw_yaml"]
        .as_str()
        .expect("candidate raw_yaml string");
    assert_eq!(
        raw,
        first["composed_yaml"].as_str().unwrap(),
        "candidate YAML must be the recomputed YAML"
    );
    let parsed: Value = serde_yaml::from_str(raw).expect("candidate raw_yaml must parse");
    for key in ["proxies", "proxy-groups", "proxy-providers", "rules"] {
        assert_eq!(
            parsed.get(key),
            returned_tree.get(key),
            "candidate raw_yaml/tree mismatch at {key}"
        );
    }
    let second = compose_direct("p1", returned);
    assert!(
        second.ok,
        "returned candidate must be accepted again: {:?}",
        second.diagnostics
    );
    let second_tree = second.data["candidate"]["tree"].clone();
    let second_raw = second.data["candidate"]["raw_yaml"].as_str().unwrap();
    let second_parsed: Value = serde_yaml::from_str(second_raw).unwrap();
    for key in ["proxies", "proxy-groups", "proxy-providers", "rules"] {
        assert_eq!(
            second_parsed.get(key),
            second_tree.get(key),
            "reapplied output mismatch at {key}"
        );
    }
}

#[test]
fn catalog_snapshot_roundtrips_through_node_editor() {
    let _guard = serial();
    let temp = tempfile::tempdir().unwrap();
    init(temp.path());
    let mut files = crate::core::Files {
        yaml: temp.path().join("fixture.yaml"),
        ..Default::default()
    };
    std::fs::write(
        &files.yaml,
        serde_yaml::to_string(&tree(vec![proxy("fixture", "127.0.0.1")])).unwrap(),
    )
    .unwrap();
    files.profiles.migrate(&files.yaml);
    let cmd = FeatureCommand::new(
        "nodes",
        "load_native",
        RequestEnvelope::new(req_id(), None, rev()),
        json!({"id":1}),
    );
    ok(super::load_native(cmd, &files));
    let id = snap()["active_profile"].as_str().unwrap().to_owned();
    let mut cmd = FeatureCommand::new(
        "nodes",
        "activate",
        RequestEnvelope::new(req_id(), Some(id), rev()),
        json!({}),
    );
    let result = super::publication(&cmd).unwrap();
    assert!(result.yaml.contains("fixture"));
    cmd.envelope.base_revision += 1;
    assert!(super::publication(&cmd).is_none());
}

#[test]
fn custom_blank_adds_first_node_and_survives_restart() {
    let _guard = serial();
    let temp = tempfile::tempdir().unwrap();
    init(temp.path());
    let files = crate::core::Files::default();
    let create = |name: &str| {
        super::load_native(
            FeatureCommand::new(
                "nodes",
                "load_native",
                RequestEnvelope::new(req_id(), None, rev()),
                json!({"name":name,"id":null}),
            ),
            &files,
        )
    };
    assert!(!create("  ").ok);
    ok(create("Private"));
    let id = snap()["active_profile"].as_str().unwrap().to_owned();
    assert_eq!(profile(&snap(), &id)["node_count"], 0);
    assert!(!create(" Private ").ok);
    assert_eq!(snap()["profiles"].as_array().unwrap().len(), 1);
    assert!(
        super::publication(&FeatureCommand::new(
            "nodes",
            "activate",
            RequestEnvelope::new(req_id(), Some(id.clone()), rev()),
            json!({})
        ))
        .is_none()
    );
    let (_, confirmed) =
        preview_and_confirm(&id, "local_add", json!({"node":proxy("first","127.0.0.1")}));
    ok(confirmed);
    init(temp.path());
    let draft = super::publication(&FeatureCommand::new(
        "nodes",
        "activate",
        RequestEnvelope::new(req_id(), Some(id), rev()),
        json!({}),
    ))
    .unwrap();
    assert_eq!(draft.name, "Private");
    let yaml: Value = serde_yaml::from_str(&draft.yaml).unwrap();
    assert_eq!(yaml["proxies"][0]["name"], "first");
    assert_eq!(yaml["proxy-groups"][0]["include-all"], true);
    assert_eq!(yaml["rules"][0], "MATCH,PROXY");
    assert!(files.profiles.cards().is_empty());
}

#[test]
fn custom_copy_uses_requested_inactive_snapshot_and_keeps_providers() {
    let _guard = serial();
    let temp = tempfile::tempdir().unwrap();
    init(temp.path());
    let mut files = crate::core::Files {
        yaml: temp.path().join("active.yaml"),
        ..Default::default()
    };
    std::fs::write(&files.yaml, "proxies: []").unwrap();
    files.profiles.migrate(&files.yaml);
    let path = temp.path().join("other.yaml");
    let data = json!({"proxies":[proxy("other","127.0.0.1")],"proxy-providers":{"pool":{"type":"file","path":"fixture.yaml"}},"proxy-groups":[{"name":"choose","type":"select","use":["pool"]}],"rules":["MATCH,choose"]});
    let raw = serde_yaml::to_string(&data).unwrap();
    std::fs::write(&path, &raw).unwrap();
    let mut catalog = serde_json::to_value(&files.profiles).unwrap();
    let mut other = catalog["items"][0].clone();
    other["id"] = json!(2);
    other["path"] = json!(path);
    catalog["items"].as_array_mut().unwrap().push(other);
    files.profiles = serde_json::from_value(catalog).unwrap();
    let create = |id: u64, name: &str| {
        super::load_native(
            FeatureCommand::new(
                "nodes",
                "load_native",
                RequestEnvelope::new(req_id(), None, rev()),
                json!({"name":name,"id":id}),
            ),
            &files,
        )
    };
    assert!(!create(99, "Independent").ok);
    ok(create(2, "Independent"));
    let first = snap()["active_profile"].clone();
    assert!(!create(2, "Independent").ok);
    ok(create(2, "Independent 2"));
    let second = snap()["active_profile"].clone();
    assert_ne!(first, second);
    assert_eq!(snap()["profiles"].as_array().unwrap().len(), 2);
    let draft = super::publication(&FeatureCommand::new(
        "nodes",
        "activate",
        RequestEnvelope::new(req_id(), Some(second.as_str().unwrap().into()), rev()),
        json!({}),
    ))
    .unwrap();
    let yaml: Value = serde_yaml::from_str(&draft.yaml).unwrap();
    assert_eq!(yaml["proxies"][0]["name"], "other");
    assert_eq!(yaml["proxy-providers"], data["proxy-providers"]);
    assert_eq!(yaml["proxy-groups"][0]["use"], json!(["pool"]));
    assert_eq!(files.profiles.current(), files.yaml);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), raw);
}

#[test]
fn phase2_structured_edit_masks_and_rule_references() {
    let _guard = serial();
    let dir = fresh("phase2-edit");
    init(&dir);
    let base = tree(vec![
        proxy("订阅甲", "sub-a.test"),
        proxy("订阅乙", "sub-b.test"),
    ]);
    ok(send_at(
        Some("p1"),
        "compose",
        rev(),
        &req_id(),
        candidate("p1", 1, &base),
    ));
    let (pv, cf) = preview_and_confirm(
        "p1",
        "local_add",
        json!({"node": {
            "name": "本地甲", "type": "ss", "server": "127.0.0.1", "port": 8388,
            "cipher": "aes-128-gcm", "password": "local-secret"
        }}),
    );
    assert!(pv.ok);
    ok(cf);
    let local_id = node_id(&snap(), "p1", "本地甲");
    // The mask shown by the editor is never accepted as a real secret.
    let masked = call(
        Some("p1"),
        "local_edit",
        json!({"node_id": local_id, "patch": {"password": "••••••••"}}),
    );
    assert!(!masked.ok);
    assert!(codes(&masked).iter().any(|c| c == "node_field_masked"));
    // Empty secret keeps the stored value while other fields update.
    let blank = call(
        Some("p1"),
        "local_edit",
        json!({"node_id": local_id, "patch": {"name": "本地乙", "password": ""}}),
    );
    ok(blank);
    assert_eq!(snap()["active_profile"], "p1");
    assert!(
        profile(&snap(), "p1")["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|n| n["name"] == "本地乙" && n["fields"]["password"] == "••••••••")
    );
    // Rules and hand sources both keep the edited node reachable; deleting it
    // without a replacement must fail without touching either the graph or the
    // rule list.
    ok(save_group(
        "p1",
        json!({"name": "手选组", "type": "select", "sources": [{"kind": "hand", "members": ["本地乙", "订阅甲"]}]}),
    ));
    ok(call(
        Some("p1"),
        "rules_save",
        json!({"rules": [{"kind": "DOMAIN-SUFFIX", "value": "example.test", "target": "本地乙"}, {"kind": "MATCH", "target": "DIRECT"}]}),
    ));
    let denied = call(Some("p1"), "node_delete", json!({"node_id": local_id}));
    assert!(!denied.ok);
    assert!(codes(&denied).iter().any(|c| c == "node_reference_exists"));
    assert!(
        snap()["profiles"][0]["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|n| n["name"] == "本地乙")
    );
    assert!(
        profile(&snap(), "p1")["rules"][0]["target"]
            .as_str()
            .unwrap()
            .starts_with("n:local:")
    );
    assert_eq!(node_id(&snap(), "p1", "本地乙"), local_id);
    // A replacement rewrites both kinds of reference atomically.
    let sub_b = node_id(&snap(), "p1", "订阅乙");
    let removed = call(
        Some("p1"),
        "node_delete",
        json!({"node_id": local_id, "replacement_node_id": sub_b}),
    );
    assert!(removed.ok, "{:?}", removed.diagnostics);
    let s = snap();
    assert_eq!(
        profile(&s, "p1")["rules"][0]["target"],
        format!("n:{sub_b}")
    );
    assert_eq!(
        member_names(&group_json(&s, "p1", "手选组")),
        vec!["订阅乙", "订阅甲"]
    );
    // Renaming a group updates rule targets, and the result survives restart.
    ok(save_group(
        "p1",
        json!({"name": "目标组", "type": "select", "sources": [{"kind": "hand", "members": ["订阅甲"]}]}),
    ));
    ok(call(
        Some("p1"),
        "rules_save",
        json!({"rules": [{"kind": "MATCH", "target": "目标组"}]}),
    ));
    let renamed = call(
        Some("p1"),
        "group_save",
        json!({
            "old_name": "目标组",
            "group": {"name": "新目标组", "type": "select", "sources": [{"kind": "hand", "members": ["订阅甲"]}]}
        }),
    );
    ok(renamed);
    init(&dir);
    assert_eq!(profile(&snap(), "p1")["rules"][0]["target"], "g:新目标组");
}

#[test]
fn phase2_auto_groups_reject_manual_selection_for_all_kinds() {
    let _guard = serial();
    let dir = fresh("phase2-auto");
    init(&dir);
    let base = tree(vec![
        proxy("订阅甲", "sub-a.test"),
        proxy("订阅乙", "sub-b.test"),
    ]);
    ok(send_at(
        Some("p1"),
        "compose",
        rev(),
        &req_id(),
        candidate("p1", 1, &base),
    ));
    let node_a = node_id(&snap(), "p1", "订阅甲");
    for (kind, extra) in [
        (
            "url-test",
            json!({"url": "https://example.test/ping", "interval": 300}),
        ),
        (
            "fallback",
            json!({"url": "https://example.test/ping", "interval": 300}),
        ),
        (
            "load-balance",
            json!({"url": "https://example.test/ping", "interval": 300, "strategy": "round-robin"}),
        ),
    ] {
        let mut g = json!({"name": format!("自动-{kind}"), "type": kind, "sources": [{"kind": "hand", "members": ["订阅甲", "订阅乙"]}]});
        for (k, v) in extra.as_object().unwrap() {
            g[k] = v.clone();
        }
        let saved = save_group("p1", g);
        assert!(saved.ok, "{kind}: {:?}", saved.diagnostics);
        let chosen = select("p1", &format!("自动-{kind}"), &format!("n:{node_a}"));
        assert!(!chosen.ok, "{kind} must reject a manual member");
        assert!(codes(&chosen).iter().any(|c| c == "selection_auto_group"));
        // The rejection leaves a non-select group without any selected record;
        // the kernel evaluates its members from the sources alone.
        let g = group_json(&snap(), "p1", &format!("自动-{kind}"));
        assert!(g.get("selected").is_none_or(Value::is_null));
    }
    // Manual selection still works for a real select group.
    ok(save_group(
        "p1",
        json!({"name": "手选组", "type": "select", "sources": [{"kind": "hand", "members": ["订阅甲", "订阅乙"]}]}),
    ));
    ok(select("p1", "手选组", &format!("n:{node_a}")));
}

#[test]
fn phase2_load_native_and_source_refresh_binding() {
    let _guard = serial();
    let temp = tempfile::tempdir().unwrap();
    init(temp.path());
    let mut files = crate::core::Files {
        yaml: temp.path().join("active.yaml"),
        ..Default::default()
    };
    let initial = serde_yaml::to_string(&tree(vec![proxy("甲", "a.test")])).unwrap();
    std::fs::write(&files.yaml, &initial).unwrap();
    files.profiles.migrate(&files.yaml);
    let created = super::load_native(
        FeatureCommand::new(
            "nodes",
            "load_native",
            RequestEnvelope::new(req_id(), None, rev()),
            json!({"id": 1, "name": "订阅副本", "source_id": "sub-remote", "source_revision": 10}),
        ),
        &files,
    );
    ok(created);
    let s = snap();
    let pid = s["active_profile"].as_str().unwrap().to_owned();
    let binding = profile(&s, &pid)["source_binding"].clone();
    assert_eq!(binding["source_id"], "sub-remote");
    assert_eq!(binding["source_revision"], 10);
    let next_tree = tree(vec![proxy("乙", "b.test"), proxy("丙", "c.test")]);
    let next_yaml = serde_yaml::to_string(&next_tree).unwrap();
    let next_digest = sha256_hex(next_yaml.as_bytes());
    let report = super::refresh_source("sub-remote", 11, &next_digest, &next_yaml);
    assert_eq!(report.status, "updated", "{:?}", report);
    assert!(report.ok);
    let s = snap();
    assert!(!node_id(&s, &pid, "乙").is_empty());
    assert_eq!(profile(&s, &pid)["source_binding"]["source_revision"], 11);
    assert_eq!(
        profile(&s, &pid)["source_binding"]["source_digest"],
        next_digest
    );
    // An older revision is reported as stale and never rewinds the profile.
    let old_report =
        super::refresh_source("sub-remote", 9, &sha256_hex(initial.as_bytes()), &initial);
    assert_eq!(old_report.status, "stale");
    assert_eq!(old_report.profiles[0].status, "stale");
    assert_eq!(
        profile(&snap(), &pid)["source_binding"]["source_revision"],
        11
    );
    // Publication result is visible on the active profile snapshot.
    let draft = super::publication(&FeatureCommand::new(
        "nodes",
        "activate",
        RequestEnvelope::new(req_id(), Some(pid.clone()), rev()),
        json!({}),
    ))
    .unwrap();
    assert!(super::record_publication(
        &pid,
        &draft.digest,
        Err("kernel busy".into())
    ));
    let s = snap();
    assert_eq!(s["publish"]["ok"], false);
    assert_eq!(s["publish"]["error"], "kernel busy");
    assert!(super::record_publication(&pid, &draft.digest, Ok(())));
    assert_eq!(snap()["publish"]["ok"], true);
    init(temp.path());
    assert_eq!(
        profile(&snap(), &pid)["source_binding"]["source_revision"],
        11
    );
}

#[test]
#[ignore = "requires packaged Concord; local fixture in a temporary directory"]
fn custom_profile_concord_publish() {
    let _guard = serial();
    let temp = tempfile::tempdir().unwrap();
    init(temp.path());
    let exe = PathBuf::from(std::env::var_os("CLASHLITE_TEST_EXE").unwrap());
    let files = crate::core::Files::default();
    ok(super::load_native(
        FeatureCommand::new(
            "nodes",
            "load_native",
            RequestEnvelope::new(req_id(), None, rev()),
            json!({"name":"Local fixture"}),
        ),
        &files,
    ));
    let id = snap()["active_profile"].as_str().unwrap().to_owned();
    let (_, confirmed) = preview_and_confirm(
        &id,
        "local_add",
        json!({"node":proxy("fixture","127.0.0.1")}),
    );
    ok(confirmed);
    init(temp.path());
    let draft = super::publication(&FeatureCommand::new(
        "nodes",
        "activate",
        RequestEnvelope::new(req_id(), Some(id), rev()),
        json!({}),
    ))
    .unwrap();
    let catalog = files
        .profiles
        .publish_draft(draft, temp.path(), &exe)
        .unwrap();
    let cards = catalog.cards();
    assert_eq!(cards.len(), 1);
    assert_eq!(cards[0].name, "Local fixture");
    assert_eq!(cards[0].nodes, Some(1));
    assert!(cards[0].active);
}

#[test]
fn phase3_rule_set_subscription_node_group_duplicate_and_delete_undo() {
    let _guard = serial();
    let dir = fresh("phase3-nodes");
    init(&dir);
    let base = tree(vec![
        proxy("订阅甲", "sub-a.test"),
        proxy("订阅乙", "sub-b.test"),
    ]);
    ok(send_at(
        Some("p1"),
        "compose",
        rev(),
        &req_id(),
        candidate("p1", 1, &base),
    ));

    // 1. RULE-SET is accepted as a structured local rule and composed verbatim.
    let saved_rules = call(
        Some("p1"),
        "rules_save",
        json!({
            "rules": [
                {"kind": "RULE-SET", "value": "private_lan", "target": "DIRECT"},
                {"kind": "DOMAIN-SUFFIX", "value": "example.test", "target": "订阅甲"},
                {"kind": "MATCH", "target": "DIRECT"}
            ]
        }),
    );
    ok(saved_rules);
    let p_rules = profile(&snap(), "p1")["rules"].as_array().unwrap().clone();
    assert_eq!(p_rules.len(), 3);
    assert_eq!(p_rules[0]["kind"], "RULE-SET");
    assert_eq!(p_rules[0]["value"], "private_lan");
    let bad_ruleset = call(
        Some("p1"),
        "rules_save",
        json!({"rules": [{"kind": "RULE-SET", "value": "bad name!", "target": "DIRECT"}]}),
    );
    assert!(!bad_ruleset.ok);

    // 2. Duplicating a subscription node creates an independent local node.
    let sub_a_id = node_id(&snap(), "p1", "订阅甲");
    let dup_sub = call(Some("p1"), "local_duplicate", json!({"node_id": sub_a_id}));
    ok(dup_sub);
    let dup_id = node_id(&snap(), "p1", "订阅甲 (copy)");
    assert!(
        profile(&snap(), "p1")["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|n| n["node_id"] == dup_id && n["origin"] == "local")
    );

    // 3. Local node deletion can be undone immediately, restoring node and references.
    ok(save_group(
        "p1",
        json!({"name": "测试组", "type": "select", "sources": [{"kind": "hand", "members": ["订阅甲 (copy)", "订阅乙"]}]}),
    ));
    let sub_b_id = node_id(&snap(), "p1", "订阅乙");
    ok(call(
        Some("p1"),
        "node_delete",
        json!({"node_id": dup_id, "replacement_node_id": sub_b_id}),
    ));
    assert_eq!(snap()["undo_delete"]["kind"], "node");
    assert_eq!(snap()["undo_delete"]["label"], "订阅甲 (copy)");
    assert!(
        !profile(&snap(), "p1")["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|n| n["node_id"] == dup_id)
    );
    ok(call(Some("p1"), "undo_delete", json!({})));
    assert!(snap()["undo_delete"].is_null());
    assert!(
        profile(&snap(), "p1")["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|n| n["node_id"] == dup_id)
    );
    assert_eq!(
        member_names(&group_json(&snap(), "p1", "测试组")),
        vec!["订阅甲 (copy)", "订阅乙"]
    );

    // 4. Duplicating a group creates an independent copy, and deleting a group can be undone.
    let dup_group = call(Some("p1"), "group_duplicate", json!({"name": "测试组"}));
    ok(dup_group);
    assert!(
        profile(&snap(), "p1")["groups"]
            .as_array()
            .unwrap()
            .iter()
            .any(|g| g["name"] == "测试组 (copy)")
    );
    ok(call(
        Some("p1"),
        "group_delete",
        json!({"name": "测试组 (copy)"}),
    ));
    assert_eq!(snap()["undo_delete"]["kind"], "group");
    assert_eq!(snap()["undo_delete"]["label"], "测试组 (copy)");
    assert!(
        !profile(&snap(), "p1")["groups"]
            .as_array()
            .unwrap()
            .iter()
            .any(|g| g["name"] == "测试组 (copy)")
    );
    ok(call(Some("p1"), "undo_delete", json!({})));
    assert!(
        profile(&snap(), "p1")["groups"]
            .as_array()
            .unwrap()
            .iter()
            .any(|g| g["name"] == "测试组 (copy)")
    );

    // 5. Optional protocol fields echo back and survive edit.
    let added = call(
        Some("p1"),
        "local_add",
        json!({
            "node": {
                "name": "VMess扩展",
                "type": "vmess",
                "server": "vmess.example.test",
                "port": 443,
                "uuid": "11111111-1111-1111-1111-111111111111",
                "alterId": 0,
                "cipher": "auto",
                "network": "ws",
                "tls": true,
                "servername": "sni.example.test"
            }
        }),
    );
    ok(added);
    let vm_node = profile(&snap(), "p1")["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["name"] == "VMess扩展")
        .cloned()
        .unwrap();
    assert_eq!(vm_node["fields"]["network"], "ws");
    assert_eq!(vm_node["fields"]["tls"], true);
    assert_eq!(vm_node["fields"]["servername"], "sni.example.test");
    assert_eq!(vm_node["fields"]["cipher"], "auto");
}
