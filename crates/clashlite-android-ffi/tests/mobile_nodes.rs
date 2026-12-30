//! Run the same edit commands as the Android UI against a private catalog,
//! synthetic data and a locked Concord. No TUN and no remote requests.
mod common;
use clashlite::session;
use clashlite_android_ffi::api;
use common::{LocalService, call, config, listener, round_trip, until};
use serde_json::{Value, json};
use std::{
    sync::atomic::Ordering,
    thread,
    time::{Duration, Instant},
};

struct Editor {
    lease: Value,
    overview: Value,
}

fn checked(value: Value) -> Value {
    assert!(value["failure"].is_null(), "{value}");
    value
}
fn private(value: &Value) {
    let text = value.to_string();
    for key in [
        "qa-private",
        "qa-pass",
        "qa-login",
        "raw_yaml",
        "digest",
        "preview_id",
        "subscription_url",
        "12345678-1234-1234-1234-123456789abc",
    ] {
        assert!(!text.contains(key), "private field in response: {key}");
    }
    assert!(text.len() < 65536);
}

impl Editor {
    fn open() -> Self {
        let lease = call(json!({"op":"node_editor","command":{"action":"open"}}))["editor"].clone();
        assert!(lease.is_number());
        let mut editor = Self {
            lease,
            overview: Value::Null,
        };
        editor.reload();
        editor
    }
    fn ask(&self, command: Value) -> Value {
        let request = json!({"op":"node_editor","editor":self.lease,"profile":self.overview["profile"],
            "revision":self.overview["revision"],"command":command});
        // Match DraftWorkspace.send when the previous editor is still closing.
        // Only an explicit read retry may be repeated. Never replay an edit.
        let packet = request.to_string();
        for attempt in 1..=20 {
            let answer: Value = serde_json::from_str(&api::exchange(&packet)).unwrap();
            private(&answer);
            if answer["retry"] != true {
                return answer;
            }
            assert_eq!(request["command"]["action"], "panel");
            assert_eq!(answer, json!({"retry":true}));
            assert!(
                attempt < 20,
                "editor stayed busy for the whole retry window"
            );
            eprintln!("panel busy, retry {attempt}");
            thread::sleep(Duration::from_millis(100));
        }
        unreachable!()
    }
    fn panel(&self, view: &str) -> Value {
        checked(self.ask(json!({"action":"panel","view":view})))
    }
    fn reload(&mut self) {
        self.overview = self.panel("profiles");
    }
    fn send(&self, cmd: Value) -> Value {
        let started = self.ask(cmd);
        if started["ticket"].is_null() {
            return started;
        }
        let start = Instant::now();
        loop {
            let result = self.ask(json!({"action":"poll","ticket":started["ticket"]}));
            if result["busy"] != true {
                return result;
            }
            assert!(start.elapsed() < Duration::from_secs(30));
            thread::sleep(Duration::from_millis(10));
        }
    }
    fn act(&mut self, cmd: Value) -> Value {
        let data = checked(self.send(cmd));
        if data["preview"].is_number() {
            assert!(data["intent"].is_string());
        }
        assert_eq!(data["done"], true, "{data}");
        self.reload();
        data
    }
    fn change(&mut self, change: Value) -> Value {
        let preview = self.act(json!({"action":"preview","change":change}));
        assert!(preview["preview"].is_number());
        self.act(json!({"action":"confirm","ticket":preview["preview"],"confirmed":true}));
        preview
    }
    fn reject(&self, cmd: Value) {
        let result = self.send(cmd);
        assert!(
            result["failure"].is_string(),
            "expected rejection: {result}"
        );
    }
    fn node(&self, name: &str) -> Value {
        self.panel("nodes")["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|n| n["name"] == name)
            .unwrap_or_else(|| panic!("node {name} missing"))
            .clone()
    }
}

#[test]
#[ignore = "requires CLASHLITE_TEST_EXE from scripts/concord.lock"]
fn mobile_nodes() {
    let temp = tempfile::tempdir().unwrap();
    let (a, b, direct, probe) = (listener(), listener(), listener(), listener());
    let port = listener().local_addr().unwrap().port();
    let _svc = LocalService::start(temp.path(), port);
    until("initial", |s| s["phase"] == "idle" && s["count"] == 0);
    session::VISIBLE.store(true, Ordering::Release);
    call(json!({"op":"open","page":"Files"}));
    call(json!({"op":"import","text":config("Proxy",&a,&b)}));
    let original =
        until("local profile", |s| s["count"] == 1 && s["busy"] == false)["active"].clone();
    call(json!({"op":"refresh"}));
    until("running", |s| {
        s["phase"] == "running" && s["node"] == "qa-a"
    });
    round_trip(port, &direct, &a, 95);
    let e = Editor::open();
    assert_eq!(e.overview["count"], 0);
    checked(e.ask(json!({"action":"close"})));
    let old = e;
    let mut e = Editor::open();
    checked(old.ask(json!({"action":"close"})));
    old.reject(json!({"action":"panel","view":"profiles"}));
    e.reload();
    assert_eq!(e.overview["protocols"].as_array().unwrap().len(), 15);
    assert_eq!(e.overview["group_kinds"].as_array().unwrap().len(), 4);
    assert_eq!(e.overview["rules"].as_array().unwrap().len(), 12);
    e.reject(json!({"action":"import","source":"0","name":"missing"}));
    e.reject(json!({"action":"import","name":"invalid","raw_yaml":"qa-private"}));
    e.act(json!({"action":"import","source":original,"name":"local draft"}));
    let draft = e.overview["profile"].clone();
    assert_eq!(e.overview["node_count"], 2);
    e.reject(json!({"action":"activate","confirmed":false}));
    e.reject(json!({"action":"preview","change":{"kind":"bulk","filter":"node_ids","ids":[],"operation":"disable"}}));
    e.reject(json!({"action":"preview","change":{"kind":"bulk","filter":"regex","query":"","operation":"delete"}}));
    e.reject(json!({"action":"stop_probe","batch":"missing"}));
    e.reject(json!({"action":"probe","ids":[]}));
    e.reject(json!({"action":"probe","group":"Proxy","ids":[]}));
    e.reject(json!({"action":"probe","timeout":49}));
    let id = e.node("qa-b")["id"].clone();
    let edit = json!({"kind":"node","id":id,"name":"qa-test","protocol":"http","fields":{"port":b.local_addr().unwrap().port()}});
    let preview = e.act(json!({"action":"preview","change":edit}))["preview"].clone();
    assert!(preview.is_number());
    e.reject(json!({"action":"confirm","ticket":0,"confirmed":true}));
    e.reject(json!({"action":"confirm","ticket":preview,"confirmed":false}));
    assert_eq!(e.node("qa-b")["id"], id);
    e.act(json!({"action":"cancel","ticket":preview}));
    e.reject(json!({"action":"confirm","ticket":preview,"confirmed":true}));
    e.reject(json!({"action":"preview","change":{"kind":"node","protocol":"http","name":"qa-bad","fields":{"server":"127.0.0.1","port":65536}}}));
    let old = Editor {
        lease: e.lease.clone(),
        overview: e.overview.clone(),
    };
    e.change(edit);
    assert_eq!(e.node("qa-test")["id"], id);
    old.reject(json!({"action":"undo"}));
    old.reject(json!({"action":"panel","view":"nodes"}));
    let bulk=e.change(json!({"kind":"bulk","filter":"keyword","query":"qa-test","operation":"rename_literal","find":"test","value":"renamed"}));
    assert_eq!(bulk["changed"], 1);
    assert_eq!(e.node("qa-renamed")["id"], id);
    e.change(json!({"kind":"transition","id":id,"state":"reset"}));
    assert_eq!(e.node("qa-b")["id"], id);
    eprintln!("preview, cancellation, rename, bulk and stale guards ok");

    e.change(json!({"kind":"node","name":"qa-probe","protocol":"http","fields":{"server":"127.0.0.1","port":probe.local_addr().unwrap().port(),"username":"qa-login","password":"qa-pass"}}));
    let pid = e.node("qa-probe")["id"].clone();
    let details = || json!({"action":"panel","view":"node","key":pid});
    let view = checked(e.ask(details()));
    assert_eq!(view["set"].as_array().unwrap().len(), 2);
    assert!(view["fields"]["password"].is_null());
    e.change(json!({"kind":"node","id":pid,"name":"qa-probe","protocol":"http","fields":{"username":"","password":"","tls":false}}));
    assert_eq!(checked(e.ask(details()))["set"], view["set"]);
    e.act(json!({"action":"probe","ids":[pid],"timeout":1200}));
    let since = Instant::now();
    loop {
        let row = e.node("qa-probe");
        if row["delay"].is_number() {
            break;
        }
        assert!(since.elapsed() < Duration::from_secs(5), "probe: {row}");
        thread::sleep(Duration::from_millis(30));
    }
    drop(common::receive(&probe));
    e.change(json!({"kind":"duplicate","id":pid}));
    assert_eq!(e.overview["node_count"], 4);
    e.change(json!({"kind":"transition","id":pid,"state":"disable"}));
    assert_eq!(e.node("qa-probe")["disabled"], true);
    e.change(json!({"kind":"transition","id":pid,"state":"enable"}));
    e.change(json!({"kind":"delete","id":pid}));
    assert!(e.overview["undo"].is_string());
    e.act(json!({"action":"undo"}));
    assert_eq!(e.node("qa-probe")["active"], true);
    eprintln!("secret projection, TCP probe, duplicate, disable, delete and undo ok");

    let hand = json!({"name":"qa-choice","type":"select","sources":[{"kind":"hand","members":["qa-b","qa-a","DIRECT"]}]});
    e.change(json!({"kind":"group","group":hand}));
    let group = checked(e.ask(json!({"action":"panel","view":"group","key":"qa-choice"})));
    assert_eq!(group["group"]["sources"], hand["sources"]);
    let members = checked(e.ask(json!({"action":"panel","view":"members","key":"qa-choice"})));
    let member = members["rows"][0]["id"].clone();
    assert_eq!(members["rows"][0]["name"], "qa-b");
    e.act(json!({"action":"choose","group":"qa-choice","member":member}));
    assert_eq!(
        checked(e.ask(json!({"action":"panel","view":"members","key":"qa-choice"})))["selected"],
        member
    );
    e.act(json!({"action":"choose","group":"qa-choice"}));
    e.change(json!({"kind":"group_duplicate","name":"qa-choice"}));
    let duplicate = e.panel("groups")["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|g| g["name"] != "qa-choice" && g["name"] != "Proxy")
        .unwrap()["name"]
        .clone();
    e.change(json!({"kind":"group_delete","name":duplicate}));
    let rule = json!({"kind":"IP-CIDR","value":"127.0.0.1/32","target":"qa-choice"});
    e.reject(json!({"action":"preview","change":{"kind":"rule","rule":{"kind":"IP-CIDR","value":"999.1.1.1/24","target":"qa-choice"}}}));
    e.change(json!({"kind":"rule","rule":rule}));
    e.reject(json!({"action":"preview","change":{"kind":"group_delete","name":"qa-choice"}}));
    e.reject(json!({"action":"preview","change":{"kind":"delete","id":id}}));
    e.change(
        json!({"kind":"rule","rule":{"kind":"DOMAIN","value":"qa.invalid","target":"DIRECT"}}),
    );
    e.change(json!({"kind":"rule_move","index":1,"up":true}));
    assert_eq!(e.panel("rules")["rows"][0]["kind"], "DOMAIN");
    e.change(json!({"kind":"rule_delete","index":0}));
    assert_eq!(e.panel("rules")["rows"][0]["target"], "qa-choice");
    e.change(json!({"kind":"rule","index":0,"rule":rule}));
    eprintln!("group references, selections, local rules and move ok");

    e.act(json!({"action":"import","name":"second draft"}));
    assert_ne!(e.overview["profile"], draft);
    assert_eq!(e.overview["node_count"], 0);
    e.reject(json!({"action":"activate","confirmed":true}));
    e.act(json!({"action":"select","target":draft}));
    assert_eq!(e.overview["profile"], draft);
    assert_eq!(call(json!({"op":"status"}))["active"], original);
    assert_eq!(call(json!({"op":"status"}))["count"], 1);
    round_trip(port, &direct, &a, 96);
    let preview=e.act(json!({"action":"preview","change":{"kind":"group_duplicate","name":"qa-choice"}}))["preview"].clone();
    call(json!({"op":"open","page":"Home"}));
    e.reject(json!({"action":"confirm","ticket":preview,"confirmed":true}));
    call(json!({"op":"open","page":"Proxy"}));
    let previous = e;
    let mut e = Editor::open();
    previous.reject(json!({"action":"confirm","ticket":preview,"confirmed":true}));
    checked(previous.ask(json!({"action":"close"})));
    e.reject(json!({"action":"confirm","ticket":preview,"confirmed":true}));
    assert_eq!(e.overview["profile"], draft);
    e.reload();
    assert_eq!(e.overview["profile"], draft);
    assert_eq!(
        e.ask(json!({"action":"activate","confirmed":true}))["publishing"],
        true
    );
    until("new independent draft", |s| {
        s["count"] == 2 && s["active"] != original && s["busy"] == false && s["phase"] == "running"
    });
    round_trip(port, &direct, &b, 97);
    let c = listener();
    let copy = call(json!({"op":"status"}))["active"].clone();
    e.change(json!({"kind":"node","name":"qa-c","protocol":"http","fields":{"server":"127.0.0.1","port":c.local_addr().unwrap().port()}}));
    e.change(
        json!({"kind":"rule","rule":{"kind":"DOMAIN","value":"unused.invalid","target":"qa-b"}}),
    );
    let rid = e.node("qa-c")["id"].clone();
    let deletion = json!({"kind":"delete","id":id,"replacement":rid});
    let pending = e.act(json!({"action":"preview","change":deletion}));
    assert!(pending["references_rewritten"].as_u64().unwrap() >= 2);
    e.act(json!({"action":"cancel","ticket":pending["preview"]}));
    assert_eq!(e.panel("rules")["rows"][1]["target"], "qa-b");
    round_trip(port, &direct, &b, 99);
    e.change(deletion);
    assert_eq!(e.panel("rules")["rows"][1]["target"], "qa-c");
    let group = checked(e.ask(json!({"action":"panel","view":"members","key":"qa-choice"})));
    assert_eq!(group["rows"][0]["name"], "qa-c");
    for (i, exit) in [(100, &c), (101, &b)] {
        if i == 101 {
            e.act(json!({"action":"undo"}));
            assert_eq!(e.panel("rules")["rows"][1]["target"], "qa-b");
        }
        let before = call(json!({"op":"status"}))["results"].clone();
        assert_eq!(
            e.ask(json!({"action":"activate","confirmed":true}))["publishing"],
            true
        );
        until("same copy, fresh contents", |s| {
            s["results"] != before
                && s["active"] == copy
                && s["count"] == 2
                && s["busy"] == false
                && s["phase"] == "running"
        });
        round_trip(port, &direct, exit, i);
    }
    call(json!({"op":"select_profile","id":original}));
    until("original unchanged", |s| {
        s["active"] == original && s["busy"] == false && s["phase"] == "running"
    });
    round_trip(port, &direct, &a, 98);
    e.reload();
    checked(e.ask(json!({"action":"close"})));
    e.reject(json!({"action":"panel","view":"profiles"}));
    call(json!({"op":"stop_core"}));
    until("stopped", |s| s["phase"] == "idle");
    let mut e = Editor::open();
    fields_and_rules(&mut e);
    pages(&mut e);
    checked(e.ask(json!({"action":"close"})));
}

// Saving these exercises field conversion and reference checks, not any
// protocol's handshake. Nothing in this draft will be sent to the core.
fn fields_and_rules(e: &mut Editor) {
    e.act(json!({"action":"import","name":"schema matrix"}));
    let kinds = e.overview["protocols"].as_array().unwrap().clone();
    for kind in &kinds {
        let specs = checked(e.ask(json!({"action":"fields","protocol":kind})));
        let fields = specs["fields"].as_array().unwrap();
        let mut values = json!({});
        for spec in fields {
            let key = spec["key"].as_str().unwrap();
            assert!(spec["label"].as_str().is_some_and(|s| !s.is_empty()));
            let value = match key {
                "server" => json!("127.0.0.1"),
                "port" => json!(4040),
                "password" | "auth-str" | "psk" | "private-key" => json!("qa-private"),
                "username" => json!("qa-login"),
                "uuid" => json!("12345678-1234-1234-1234-123456789abc"),
                _ if spec["input"] == "select" && spec["required"] == true => {
                    spec["options"][0].clone()
                }
                _ => continue,
            };
            values[key] = value;
        }
        let name = format!("test-{}", kind.as_str().unwrap());
        let op = json!({"kind":"node","protocol":kind,"name":name,"fields":values});
        e.change(op);
        let row = e.node(&name);
        let detail = checked(e.ask(json!({"action":"panel","view":"node","key":row["id"]})));
        assert_eq!(detail["kind"], *kind);
        for spec in fields.iter().filter(|f| f["secret"] == true) {
            assert!(
                detail["fields"]
                    .get(spec["key"].as_str().unwrap())
                    .is_none()
            );
        }
    }
    assert_eq!(e.overview["node_count"], 15);
    let switch = e.node("test-ss")["id"].clone();
    let switched=e.change(json!({"kind":"node","protocol":"vmess","name":"test-switch","id":switch,"fields":{"uuid":"12345678-1234-1234-1234-123456789abc","port":8388}}));
    assert!(switched["warnings"].as_u64().unwrap() > 0);
    assert_eq!(e.node("test-switch")["kind"], "vmess");
    for kind in ["select", "url-test", "fallback", "load-balance"] {
        let name = format!("group-{kind}");
        let mut group = json!({"name":name,"type":kind,"sources":[{"kind":"keyword","keyword":"test-"}],"excludes":[{"kind":"regex","pattern":"^test-direct$"}]});
        if kind != "select" {
            group["url"] = json!("http://127.0.0.1:4000/check");
            group["interval"] = json!(120);
        }
        if kind == "url-test" {
            group["tolerance"] = json!(100);
        }
        if kind == "load-balance" {
            group["strategy"] = json!("consistent-hashing");
        }
        e.change(json!({"kind":"group","group":group}));
        let selected = checked(e.ask(json!({"action":"panel","view":"members","key":name})));
        assert_eq!(selected["count"], 14);
        e.change(json!({"kind":"group","original":name,"group":group}));
    }
    for (kind, value) in [
        ("DOMAIN", "qa.invalid"),
        ("DOMAIN-SUFFIX", "invalid"),
        ("DOMAIN-KEYWORD", "qa"),
        ("IP-CIDR", "127.0.0.0/8"),
        ("IP-CIDR6", "::1/128"),
        ("GEOIP", "CN"),
        ("RULE-SET", "qa-set"),
        ("PROCESS-NAME", "app.clashlite.qa.alpha"),
        ("DST-PORT", "80/443"),
        ("SRC-PORT", "1010"),
        ("AND", "((DOMAIN,qa.invalid),(DST-PORT,443))"),
        ("MATCH", ""),
    ] {
        e.change(json!({"kind":"rule","rule":{"kind":kind,"value":value,"target":"group-select"}}));
    }
    assert_eq!(e.panel("rules")["count"], 12);
    eprintln!("15 protocol drafts, protocol switching, 4 group kinds and 12 rule forms ok");
}

fn pages(e: &mut Editor) {
    // Over the Binder budget. Import through a synthetic subscription,
    // then request twenty nodes at a time via the mobile command surface.
    let server = listener();
    let mut tree = "proxies:\n".to_owned();
    for n in 0..1200 {
        tree.push_str(&format!(
            "  - {{name: qa-paged-{n:04}, type: http, server: 127.0.0.1, port: 4889}}\n"
        ));
    }
    tree.push_str("proxy-groups:\n  - {name: Main, type: select, include-all: true}\nrules:\n  - MATCH,Main\n");
    let url = format!("http://{}/qa-source", server.local_addr().unwrap());
    call(json!({"op":"import","text":url}));
    common::serve(&server, &tree, 22);
    until("paged subscription", |s| {
        s["count"] == 3 && s["busy"] == false
    });
    let other = &call(json!({"op":"profiles","offset":0}))["rows"][2]["id"];
    e.act(json!({"action":"import","source":other,"name":"paged draft"}));
    assert_eq!(e.overview["node_count"], 1200);
    let mut ids = std::collections::HashSet::new();
    for offset in (0..1200).step_by(20) {
        let rows = checked(e.ask(json!({"action":"panel","view":"nodes","offset":offset})));
        assert_eq!(rows["count"], 1200);
        let rows = rows["rows"].as_array().unwrap();
        assert_eq!(rows.len(), 20);
        for row in rows {
            assert!(ids.insert(row["id"].clone()));
        }
    }
    let result = checked(e.ask(json!({"action":"panel","view":"nodes","query":"PAGED-119"})));
    assert_eq!(result["count"], 10);
    assert_eq!(ids.len(), 1200);
    eprintln!("1200 nodes in 60 unique pages, search ok");
}
