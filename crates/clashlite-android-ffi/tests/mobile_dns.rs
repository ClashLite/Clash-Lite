//! Only loopback sockets and synthetic .test domains. Observe queries at
//! independent resolvers as well as the HTTP tunnel selected by Concord.
mod common;
use clashlite::session;
use common::{LocalService, call, config, listener, round_trip, serve, until};
use serde_json::{Value, json};
#[path = "common/streams.rs"]
mod streams;
use std::sync::atomic::Ordering;
use streams::{Resolver, domain};

#[test]
#[ignore = "requires CLASHLITE_TEST_EXE from scripts/concord.lock"]
fn mobile_dns() {
    let dir = tempfile::tempdir().unwrap();
    let (a, b, origin, remote) = (listener(), listener(), listener(), listener());
    let port = listener().local_addr().unwrap().port();
    let [primary, backup, proxy, direct, split] =
        ["main", "fallback", "proxy", "direct", "policy"].map(|label| Resolver::open(label, &[]));
    let _service = LocalService::start(dir.path(), port);
    until("initial", |s| s["phase"] == "idle");
    session::VISIBLE.store(true, Ordering::Release);
    let yaml=config("Proxy",&a,&b)
        .replacen("server: 127.0.0.1","server: gateway.qa.test",1)
        .replace("  - MATCH,Proxy", "  - NETWORK,udp,DIRECT\n  - DOMAIN-SUFFIX,direct.test,DIRECT\n  - DOMAIN-SUFFIX,policy.test,DIRECT\n  - IP-CIDR,127.0.0.0/8,Proxy\n  - MATCH,REJECT");
    call(json!({"op":"import","text":format!("http://{}/qa-source",remote.local_addr().unwrap())}));
    serve(&remote, &yaml, 100);
    until("test source", |s| s["count"] == 1 && s["busy"] == false);
    let form = call(json!({"op":"dns"}));
    let mut request = json!({"op":"preview_dns","revision":form["revision"],"custom":true,"secure":false,
        "nameserver":primary.address,"fallback":backup.address,"policy":format!("+.policy.test={}",split.address),
        "fake_ip":true,"fake_ip_filter":"+.direct.test, +.policy.test",
        "advanced":{"bootstrap":primary.address,"proxy":proxy.address,"direct":direct.address,
            "respect_rules":false,"fake_range":"198.19.0.1/16","geoip":false,"country":"CN",
            "domains":"+.fallback.test","cidr":""}});
    let view = call(request.clone());
    assert_eq!(view["mode"], "fake-ip");
    assert_eq!(view["follow"], true);
    assert!(!view.to_string().contains("127.0.0.1"));
    assert_eq!(form, call(json!({"op":"dns"})));
    request["op"] = "save_dns".into();
    call(request.clone());
    until("saved advanced DNS", |s| {
        s["custom_dns"] == true && s["busy"] == false
    });
    assert_eq!(call(json!({"op":"dns"}))["advanced"], request["advanced"]);
    call(json!({"op":"refresh"}));
    until("core accepts DNS", |s| {
        s["phase"] == "running" && s["node"] == "qa-a"
    });
    round_trip(port, &origin, &a, 102);
    assert!(proxy.saw("gateway.qa.test"));
    domain(port, "site.direct.test", &origin, None, 103);
    assert!(direct.saw("site.direct.test"));
    domain(port, "site.policy.test", &origin, None, 104);
    assert!(split.saw("site.policy.test"));
    assert!(!direct.saw("site.policy.test"));
    domain(port, "site.main.test", &origin, Some(&a), 105);
    assert!(primary.saw("site.main.test"));
    domain(port, "site.fallback.test", &origin, Some(&a), 106);
    assert!(backup.saw("site.fallback.test"));
    for host in [
        "gateway.qa.test",
        "site.direct.test",
        "site.policy.test",
        "site.fallback.test",
    ] {
        assert!(!primary.saw(host), "{host} reached the default resolver");
    }
    // Switch from Fake-IP to real addresses with rule-aware upstreams. An
    // outdated form must not put the old resolver back over the new one.
    request["revision"] = call(json!({"op":"dns"}))["revision"].clone();
    request["advanced"]["respect_rules"] = true.into();
    request["fake_ip"] = false.into();
    let mut preview = request.clone();
    preview["op"] = "preview_dns".into();
    let view = call(preview);
    assert_eq!(view["mode"], "redir-host");
    assert_eq!(view["respect"], true);
    assert_eq!(view["filter"], 0);
    call(request.clone());
    until("hot switch DNS", |s| {
        s["phase"] == "running"
            && !s["busy"].as_bool().unwrap()
            && call(json!({"op":"dns"}))["advanced"]["respect_rules"] == true
    });
    let stale: Value =
        serde_json::from_str(&clashlite_android_ffi::api::exchange(&request.to_string())).unwrap();
    assert_eq!(stale["failure"], "dns_stale");
    domain(port, "edited.main.test", &origin, Some(&a), 107);
    assert!(primary.saw("edited.main.test"));
    domain(port, "edited.policy.test", &origin, None, 108);
    assert!(split.saw("edited.policy.test"));
    call(json!({"op":"stop_core"}));
    until("stopped", |s| s["phase"] == "idle");
    let custom = call(json!({"op":"dns"}));
    for (secure, label) in [(true, "encrypted"), (false, "follow")] {
        let form = call(json!({"op":"dns"}));
        let command = json!({"op":"save_dns","revision":form["revision"],"custom":false,
            "secure":secure,"nameserver":"ignored draft","fallback":"","policy":"incomplete"});
        call(command);
        until(label, |s| {
            s["custom_dns"] == false && s["secure_dns"] == secure
        });
        let now = call(json!({"op":"dns"}));
        assert_ne!(now["revision"], form["revision"]);
        for field in [
            "advanced",
            "nameserver",
            "fallback",
            "fake_ip_filter",
            "policy",
        ] {
            assert_eq!(now[field], custom[field], "{field} after {label}");
        }
    }
    request["revision"] = call(json!({"op":"dns"}))["revision"].clone();
    call(request);
    until("restored custom with preset off", |s| {
        s["custom_dns"] == true && s["secure_dns"] == false
    });
    assert_eq!(call(json!({"op":"dns"})), custom);
    let saved: Value =
        serde_json::from_slice(&std::fs::read(dir.path().join("files.json")).unwrap()).unwrap();
    assert_eq!(
        saved["dns"]["advanced"]["dns"]["direct_nameserver"][0],
        direct.address
    );
    assert_eq!(
        saved["dns"]["advanced"]["dns"]["fake_ip_range"],
        "198.19.0.1/16"
    );
}
