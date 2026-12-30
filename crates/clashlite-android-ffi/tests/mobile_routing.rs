//! Exercise the commands used by Rules, Connections and the rule tester
//! against the same service. Only synthetic HTTP peers and loopback DNS.
#[path = "mobile_routing/apps.rs"]
mod apps;
mod common;
#[path = "mobile_routing/edits.rs"]
mod edits;
#[path = "common/streams.rs"]
mod streams;
use clashlite::session;
use common::{LocalService, call, config, listener, round_trip, serve, until};
use serde_json::{Value, json};
use std::{
    io::{ErrorKind, Read, Write},
    net::TcpListener,
    sync::atomic::Ordering,
};
use streams::{Resolver, domain};

const CN: &str = "dev-matrix.baidu.com";
const GLOBAL: &str = "dev-matrix.github.com";

struct Matrix {
    id: String,
    port: u16,
    a: TcpListener,
    b: TcpListener,
    origin: TcpListener,
}

fn reject(p: Value, why: &str) {
    assert_ne!(p["op"], "connect");
    let v: Value =
        serde_json::from_str(&clashlite_android_ffi::api::exchange(&p.to_string())).unwrap();
    assert_eq!(v["failure"], why, "{}: {v}", p["op"]);
}

// Mirror the mobile read path. A mutation must never reach this retry loop.
fn read_policy(packet: Value) -> Value {
    assert!(
        matches!(
            packet["op"].as_str(),
            Some("profile_rules" | "rules" | "targets" | "smart_target" | "rule_for_connection")
        ) || (packet["op"] == "overlay" && packet["command"]["action"] == "match")
    );
    let mut value = call(packet.clone());
    if value["rules_pending"] == true {
        assert!(value.get("hit").is_none() && value.get("rows").is_none());
        let rev = value["revision"].as_u64().unwrap();
        until("source rules available", |s| {
            s["rules_rev"].as_u64().unwrap() > rev
        });
        value = call(packet);
        assert_ne!(value["rules_pending"], true);
    }
    value
}

impl Matrix {
    fn profile(&self, search: &str, changed: bool) -> Value {
        read_policy(
            json!({"op":"profile_rules","id":self.id,"category":0,"changed":changed,"search":search,"offset":0}),
        )
    }

    fn options(&self) -> Value {
        read_policy(json!({"op":"rules","id":self.id}))
    }

    fn preview(&self, input: &str) -> Value {
        read_policy(json!({"op":"overlay","id":self.id,"command":{"action":"match","input":input}}))
    }

    fn check_smart_targets(&self) {
        let rules = self.options();
        let version = &rules["version"];
        assert_eq!(
            rules["smart_defaults"],
            json!({
                "preset":"mainland","target":"","dns":false,"auto":true,"apps":true,"prefer":true
            })
        );
        assert!(rules["smart"].is_null());
        assert_eq!(rules["smart_cached"], false);
        let lookup = |target: &str| {
            json!({"op":"smart_target", "id":self.id,
            "version":version,"target":target})
        };
        session::release_ui_caches();
        assert_eq!(read_policy(lookup("Proxy"))["group"], true);
        assert_eq!(read_policy(lookup("qa-a"))["group"], false);
        let mut stale = lookup("Proxy");
        stale["version"] = json!(version.as_u64().unwrap().wrapping_add(1));
        reject(stale, "stale");
        for target in [
            "",
            "gone",
            "DIRECT",
            "PASS",
            "REJECT",
            "REJECT-DROP",
            "REJECT-TINYGIF",
        ] {
            let status = read_policy(lookup(target));
            assert_eq!(status.get("group"), Some(&Value::Null));
            reject(
                json!({"op":"smart","id":self.id,"version":version,"settings":{
                    "preset":"mainland","target":target,"dns":false,"auto":false,"prefer":true,"apps":false
                }}),
                "smart_target_missing",
            );
        }
        assert_eq!(self.options(), rules);
    }

    fn preset(&self, preset: Option<&str>, prefer: bool) {
        self.preset_exit(preset, prefer, "qa-a");
    }

    fn preset_exit(&self, preset: Option<&str>, prefer: bool, target: &str) {
        let value = preset.map(|name| json!({"preset":name,"target":target,"dns":false,"auto":false,"prefer":prefer,"apps":false}));
        let settings = json!(value);
        call(json!({"op":"smart","id":self.id,"version":common::revision(),"settings":settings}));
        until("smart saved", |s| {
            s["phase"] == "running" && s["busy"] == false && self.options()["smart"] == settings
        });
        assert_eq!(self.preview(CN)["dynamic"], preset.is_some());
    }

    fn check_exit_switch(&self) {
        let select = |node: &str| {
            until("group available", |s| {
                s["groups_ready"] == true && s["busy"] == false
            });
            call(json!({"op":"select","id":self.id,"group":"Proxy","node":node}));
            until("group switched", |s| {
                s["node"] == node && s["busy"] == false
            });
        };
        // The same change should only affect the preset bound to the live group.
        select("qa-b");
        self.pair(136, None, Some(&self.a));
        self.preset_exit(Some("mainland"), true, "Proxy");
        self.pair(138, None, Some(&self.b));
        select("qa-a");
        self.pair(140, None, Some(&self.a));
    }

    fn retarget(&self, target: Option<&str>) {
        let rules = self.profile(CN, false);
        assert_eq!(rules["count"], 1);
        assert_eq!(rules["rows"][0]["original"], "qa-b");
        let mut request = json!({"op":"retarget","id":self.id,"slot":rules["rows"][0]["slot"],"target":target,
            "version":rules["version"],"revision":rules["revision"]});
        let version = request["version"].take();
        request["version"] = json!(version.as_u64().unwrap().wrapping_add(1));
        reject(request.clone(), "stale");
        request["version"] = version;
        call(request.clone());
        let changed = usize::from(target.is_some());
        until("retarget saved", |s| {
            s["phase"] == "running"
                && s["busy"] == false
                && self.profile(CN, true)["count"] == changed
        });
        reject(request, "stale");
        assert_eq!(self.preview(CN)["target"], target.unwrap_or("qa-b"));
    }

    fn site(&self, host: &str, target: Option<&str>) {
        call(
            json!({"op":"route","id":self.id,"version":common::revision(),"app":false,"value":host,"target":target}),
        );
        until("site saved", |s| {
            if s["phase"] != "running" || s["busy"] != false {
                return false;
            }
            let p = call(
                json!({"op":"overrides","id":self.id,"app":false,"search":host.to_uppercase(),"offset":0}),
            );
            if let Some(target) = target {
                p["rows"] == json!([[host, target]])
            } else {
                p["count"] == 0
            }
        });
        if let Some(target) = target {
            let p = self.preview(host);
            assert_eq!(p["source"], "site");
            assert_eq!(p["target"], target);
        }
    }

    fn pair(&self, marker: u8, cn: Option<&TcpListener>, global: Option<&TcpListener>) {
        domain(self.port, CN, &self.origin, cn, marker);
        domain(self.port, GLOBAL, &self.origin, global, marker + 1);
    }

    fn flows(&self, previous_core: u64) {
        let (mut direct, mut server) = domain(self.port, CN, &self.origin, None, 125);
        let (mut proxy, mut peer) = domain(self.port, GLOBAL, &self.origin, Some(&self.a), 126);
        call(json!({"op":"open","page":"Links"}));
        let query = |route: usize, host: &str| {
            call(json!({"op":"connections","route":route,"search":host,"offset":0}))
        };
        until("both streams", |_| query(0, "dev-matrix.")["count"] == 2);
        let current = call(json!({"op":"status"}));
        assert_eq!(current["active"], self.id);
        assert_ne!(current["core_generation"], previous_core);
        assert_ne!(previous_core, 0);
        // The old UI only confirmed the profile. It must never close the replacement core.
        reject(
            json!({"op":"close_all","profile":self.id,"confirmed":true}),
            "invalid",
        );
        let list = query(1, &GLOBAL.to_uppercase());
        assert_eq!(list["count"], 1);
        let proxied = &list["rows"][0];
        assert!(proxied["chain"].as_str().unwrap().contains("qa-a"));
        let local = query(2, CN);
        assert_eq!(local["count"], 1);
        assert_eq!(local["rows"][0]["chain"], "DIRECT");
        assert_eq!(query(2, GLOBAL)["count"], 0);
        assert_eq!(query(1, CN)["count"], 0);
        let id = &local["rows"][0]["id"];
        assert_eq!(local["active"], self.id);
        assert_eq!(local["core_generation"], current["core_generation"]);
        assert_eq!(list["core_generation"], local["core_generation"]);
        let core = local["core_generation"].as_u64().unwrap();
        let profile = self.id.parse::<u64>().unwrap();
        let edit =
            json!({"op":"rule_for_connection","profile":self.id,"core_generation":core,"id":id});
        let close =
            json!({"op":"close_connection","profile":self.id,"core_generation":core,"id":id});
        let all =
            json!({"op":"close_all","profile":self.id,"core_generation":core,"confirmed":true});
        let freeze = json!({"op":"pause_connections","profile":self.id,"core_generation":core,"paused":true});
        let resume = json!({"op":"pause_connections","profile":self.id,"core_generation":core,"paused":false});
        for request in [&edit, &close, &all, &freeze] {
            let mut stale = request.clone();
            stale["core_generation"] = previous_core.into();
            reject(stale, "connection_stale");
            let mut other = request.clone();
            other["profile"] = profile.wrapping_add(1).to_string().into();
            reject(other, "connection_stale");
        }

        assert_eq!(call(freeze.clone())["paused"], true);
        assert!(session::PAUSED.load(Ordering::Relaxed));
        let frozen = query(2, CN);
        let held = &frozen["rows"][0];
        for key in ["host", "network", "source", "start", "rule", "chain"] {
            assert!(held[key].as_str().is_some_and(|v| !v.is_empty()), "{key}");
        }
        let before = held["down"].as_u64().unwrap();

        // Simulate commands already queued when the core or profile changed.
        use clashlite::service::Message;
        for (owner, generation) in [(profile, previous_core), (profile.wrapping_add(1), core)] {
            for target in [None, Some(id.as_str().unwrap().to_owned())] {
                session::send(Message::ProfileCloseConnections {
                    profile: owner,
                    core_generation: generation,
                    id: target,
                });
            }
        }
        let (tx, rx) = async_channel::bounded(1);
        session::send(Message::ReadLink(profile, tx));
        until("stale disconnects drained", |_| rx.try_recv().is_ok());
        direct.write_all(&[120; 16]).unwrap();
        let mut echo = [0; 16];
        server.read_exact(&mut echo).unwrap();
        assert_eq!(echo, [120; 16]);
        server.write_all(&[121; 16]).unwrap();
        direct.read_exact(&mut echo).unwrap();
        assert_eq!(echo, [121; 16]);
        assert_eq!(query(0, "dev-matrix.")["count"], 2);
        eprintln!("old confirmations kept both replacement streams alive");
        // A late controller reply during pause must not replace the filtered rows.
        session::note_flows((0, Ok(Vec::new())));
        let ordered = |order: usize, descending: bool| {
            call(json!({
            "op":"connections","search":"DEV-MATRIX.","order":order,"descending":descending,"offset":0}))
        };
        for order in 1..=4 {
            let high = ordered(order, true);
            let low = ordered(order, false);
            assert_eq!(high["count"], 2);
            assert_eq!(high["rows"][0]["id"], low["rows"][1]["id"]);
            assert_eq!(high["rows"][1]["id"], low["rows"][0]["id"]);
        }
        assert_eq!(query(2, CN)["rows"], frozen["rows"]);
        assert_eq!(call(resume.clone())["paused"], false);
        assert!(!session::PAUSED.load(Ordering::Relaxed));
        until("resumed direct bytes", |_| {
            query(2, CN)["rows"][0]["down"]
                .as_u64()
                .is_some_and(|v| v > before)
        });
        eprintln!("four orders and two directions read frozen data, resume observed new bytes");
        let action = read_policy(edit.clone());
        assert_eq!(action["site"], CN);
        assert_eq!(action["version"], common::revision());
        assert!(action["app"].is_null());
        let mut unconfirmed = all.clone();
        unconfirmed["confirmed"] = false.into();
        reject(unconfirmed, "invalid");
        call(close.clone());
        until("only one left", |_| {
            query(0, "dev-matrix.")["count"] == 1 && query(0, CN)["count"] == 0
        });
        fn closed(result: std::io::Result<usize>) -> bool {
            match result {
                Ok(0) => true,
                Err(err) => matches!(
                    err.kind(),
                    ErrorKind::ConnectionReset
                        | ErrorKind::ConnectionAborted
                        | ErrorKind::BrokenPipe
                ),
                _ => false,
            }
        }
        assert!(closed(direct.read(&mut [0; 1])));
        reject(close, "invalid");
        reject(edit, "invalid");
        let mut proof = [0; 32];
        proxy.write_all(&[127; 32]).unwrap();
        peer.read_exact(&mut proof).unwrap();
        assert_eq!(proof, [127; 32]);
        peer.write_all(&[128; 32]).unwrap();
        proxy.read_exact(&mut proof).unwrap();
        assert_eq!(proof, [128; 32]);
        call(all);
        until("all streams closed", |_| {
            query(0, "dev-matrix.")["count"] == 0
        });
        assert!(closed(proxy.read(&mut [0; 1])));
        call(freeze.clone());
        call(json!({"op":"open","page":"Rules"}));
        assert!(!session::PAUSED.load(Ordering::Relaxed));
        reject(freeze, "connection_stale");
    }
}

#[test]
#[ignore = "requires CLASHLITE_TEST_EXE from scripts/concord.lock"]
fn mobile_routing() {
    let temp = tempfile::tempdir().unwrap();
    let (a, b, origin, feed) = (listener(), listener(), listener(), listener());
    let dns = Resolver::open("local", &[CN, GLOBAL]);
    let port = listener().local_addr().unwrap().port();
    // A hosts entry overrides the name before rule matching and hits the
    // preset's loopback CIDR exception. Let the private resolver answer at dial time.
    let yaml=config("Proxy",&a,&b).replace("  - MATCH,Proxy",&format!(
        "  - DOMAIN,{CN},qa-b\n  - DOMAIN,{GLOBAL},qa-b\n  - DOMAIN,fixture.qa.test,DIRECT\n  - MATCH,Proxy"
    ));
    let _service = LocalService::start(temp.path(), port);
    until("empty", |s| s["phase"] == "idle");
    session::VISIBLE.store(true, Ordering::Release);
    call(
        json!({"op":"save_dns","custom":true,"nameserver":dns.address,"fallback":"","fake_ip":false}),
    );
    until("loopback DNS", |s| {
        s["custom_dns"] == true && s["busy"] == false
    });
    call(json!({"op":"import","text":format!("http://{}/qa-source",feed.local_addr().unwrap())}));
    serve(&feed, &yaml, 101);
    let status = until("imported", |s| s["count"] == 1 && s["busy"] == false);
    let id = status["active"].as_str().unwrap().to_owned();
    let m = Matrix {
        id,
        port,
        a,
        b,
        origin,
    };
    // Enter Connections first. A cold read must trigger the service even if
    // Rules has never been shown, including after trimming page-only caches.
    call(json!({"op":"open","page":"Links"}));
    session::release_ui_caches();
    let pending = call(json!({"op":"overlay","id":m.id,"command":{"action":"match","input":CN}}));
    assert_eq!(pending["rules_pending"], true);
    assert!(pending.get("hit").is_none());
    until("cold read on Links", |s| {
        s["rules_rev"].as_u64() > pending["revision"].as_u64()
    });
    assert_eq!(m.preview(CN)["target"], "qa-b");
    session::release_ui_caches();
    let choices = read_policy(json!({"op":"targets","id":m.id,"search":"QA-","offset":0}));
    assert_eq!(choices["count"], 2);
    call(json!({"op":"open","page":"Rules"}));
    until("offline profile rules", |_| {
        m.profile("", false)["count"] == 4
    });
    assert_eq!(call(json!({"op":"status"}))["groups_ready"], false);
    reject(
        json!({"op":"overlay","id":m.id,"command":{
            "action":"candidates","version":common::revision(),"scope":"hop",
            "search":"","exclude":"","offset":0
        }}),
        "offline",
    );
    m.check_smart_targets();
    m.check_apps();
    let missing = json!({"op":"refresh_smart","id":m.id,"version":common::revision()});
    reject(missing, "stale");
    reject(
        json!({"op":"route","id":m.id,"version":common::revision(),"app":false,"value":"! @","target":"qa-a"}),
        "invalid_domain",
    );
    call(json!({"op":"refresh"}));
    until("running", |s| {
        s["phase"] == "running" && s["groups_ready"] == true && s["node"] == "qa-a"
    });
    // The second and following hops must be TCP proxies, never virtual policies.
    let hops = call(json!({"op":"overlay","id":m.id,"command":{
        "action":"candidates","version":common::revision(),"scope":"hop",
        "search":"","exclude":"","offset":0
    }}));
    assert_eq!(hops["rows"], json!(["qa-a", "qa-b"]));
    for scope in ["entry", "members"] {
        let choices = call(json!({"op":"overlay","id":m.id,"command":{
            "action":"candidates","version":common::revision(),"scope":scope,
            "search":"","exclude":"","offset":0
        }}));
        let rows = choices["rows"].as_array().unwrap();
        assert!(rows.iter().any(|n| n == "Proxy"));
        assert!(!rows.iter().any(|n| n == "COMPATIBLE" || n == "PASS-RULE"));
        assert_eq!(rows.iter().any(|n| n == "DIRECT"), scope == "members");
    }
    let targets = read_policy(json!({"op":"targets","id":m.id,"search":"QA-","offset":0}));
    assert_eq!(targets["count"], 2);
    assert_eq!(call(json!({"op":"dns"}))["nameserver"], dns.address);
    round_trip(port, &m.origin, &m.a, 109);
    domain(port, "fixture.qa.test", &m.origin, None, 124);
    assert!(dns.saw("fixture.qa.test"));
    m.pair(110, Some(&m.b), Some(&m.b));
    m.retarget(Some("DIRECT"));
    m.pair(112, None, Some(&m.b));
    m.retarget(None);
    m.preset(Some("mainland"), false);
    m.pair(114, Some(&m.b), Some(&m.b));
    let previous_core = call(json!({"op":"status"}))["core_generation"]
        .as_u64()
        .unwrap();
    m.preset(Some("mainland"), true);
    m.pair(116, None, Some(&m.a));
    m.flows(previous_core);
    m.check_exit_switch();
    m.preset(Some("overseas"), true);
    m.pair(118, Some(&m.a), None);
    m.site(CN, Some("qa-b"));
    m.pair(120, Some(&m.b), None);
    m.site(CN, None);
    m.pair(122, Some(&m.a), None);
    m.preset(None, false);
    m.pair(129, Some(&m.b), Some(&m.b));
    m.run_edits();
    call(json!({"op":"stop_core"}));
    until("idle", |s| s["phase"] == "idle");
    assert!(m.options()["smart"].is_null());
    m.check_inactive();
}
