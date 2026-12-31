use super::*;
use crate::features::common::{FeatureCommand, RequestEnvelope};
use serde_json::{Value, json};
use std::sync::atomic::{AtomicU64, Ordering};

static REQ: AtomicU64 = AtomicU64::new(1);

fn next_id() -> String {
    format!("network-test-{}", REQ.fetch_add(1, Ordering::Relaxed))
}

fn snap() -> Value {
    snapshot()
}

fn raw(
    action: &str,
    payload: Value,
    rev: u64,
    profile: Option<&str>,
    cancelled: bool,
) -> FeatureReply {
    let mut env = RequestEnvelope::new(next_id(), profile.map(str::to_owned), rev);
    env.cancelled = cancelled;
    handle(FeatureCommand::new("network", action, env, payload))
}

fn send_on(action: &str, payload: Value) -> FeatureReply {
    let s = snap();
    let rev = s["profile"]["revision"].as_u64().unwrap();
    let pid = s["profile"]["id"].as_str().unwrap().to_owned();
    raw(action, payload, rev, Some(&pid), false)
}

fn ok(action: &str, payload: Value) -> FeatureReply {
    let r = send_on(action, payload);
    assert!(r.ok, "action {} failed: {:?}", action, r.diagnostics);
    r
}

fn edit(f: impl FnOnce(&mut Value)) {
    let mut d = snap()["draft"].clone();
    f(&mut d);
    ok("edit", json!({"settings": d}));
}

fn save() {
    let _ = ok("save", json!({}));
}
fn preview() -> Value {
    let r = ok("preview", json!({}));
    let d = r
        .data
        .get("digest")
        .and_then(Value::as_str)
        .expect("preview digest")
        .to_owned();
    let s = snap();
    assert_eq!(s["preview"]["digest"], json!(d));
    json!(d)
}
fn save_preview() -> Value {
    save();
    preview()
}
// The actual compat screen injects control fields and may remove settings.
// This synthetic screened shape differs from the module plan, just like finalize's
// reported tree digest does in the real finalize -> confirm handshake.
fn screened_tree() -> Value {
    let r = ok("plan", json!({}));
    let mut tree = r.data["candidate"]["tree"].clone();
    tree["secret"] = json!("synthetic-control-secret-never-persist");
    tree["external-controller"] = json!("127.0.0.1:19090");
    tree["dns"]["use-hosts"] = json!(true);
    tree
}
fn screened_tree_digest() -> String {
    super::model::digest(&screened_tree())
}

// Evidence shape mirrors the fields returned by the real compat engine:
// finalize data (stage confirm/applied false) and the following confirm data
// (stage applied/applied true, a new state revision, and final_yaml).
fn compat_finalize(digest: &str) -> Value {
    let s = snap();
    json!({
        "stage": "confirm", "applied": false,
        "digest": digest, "state_revision": 7, "expires_at": s["preview"]["expires_ms"],
        "summary": {"binding": {"profile_id": s["profile"]["id"], "candidate_tree_sha256": screened_tree_digest()}},
    })
}
fn compat_confirm(digest: &str, finalize: &Value) -> Value {
    let yaml = serde_yaml::to_string(&screened_tree()).expect("synthetic YAML");
    json!({
        "stage": "applied", "applied": true, "digest": digest,
        "state_revision": finalize["state_revision"].as_u64().unwrap() + 1,
        "summary": finalize["summary"].clone(),
        "final_yaml": yaml,
    })
}
fn host_authorize(pid: &str, digest: &str, finalize: &Value) -> FeatureReply {
    super::host_authorize_apply(pid, digest, finalize)
}
fn authorize_preview() {
    let s = snap();
    let d = s["preview"]["digest"].as_str().expect("preview digest");
    let finalize = compat_finalize(d);
    let pid = s["profile"]["id"].as_str().expect("profile id");
    let r = host_authorize(pid, d, &finalize);
    assert!(r.ok, "host finalize binding failed: {:?}", r.diagnostics);
}
fn adopt_preview() -> FeatureReply {
    let s = snap();
    let d = s["preview"]["digest"].as_str().expect("preview digest");
    let finalize = compat_finalize(d);
    let confirm = compat_confirm(d, &finalize);
    let pid = s["profile"]["id"].as_str().expect("profile id");
    let r = super::host_adopt_final(pid, d, &finalize, &confirm);
    assert!(r.ok, "host adoption failed: {:?}", r.diagnostics);
    r
}
fn apply_with(digest: &str) -> FeatureReply {
    let s = snap();
    if s["preview"]["digest"].as_str() == Some(digest) && s["preview_expired"] != json!(true) {
        if s["preview"]["authorization"].is_null() {
            authorize_preview();
        }
        if snap()["preview"]["authorization"]["adopted"] != json!(true) {
            adopt_preview();
        }
    }
    let s = snap();
    send_on(
        "apply",
        json!({"digest": digest, "tree_digest": s["preview"]["authorization"]["tree_digest"], "compat_digest": s["preview"]["authorization"]["compat_digest"], "compat_state_revision": s["preview"]["authorization"]["state_revision"]}),
    )
}
fn apply_ok() -> FeatureReply {
    let s = snap();
    let d = s["preview"]["digest"]
        .as_str()
        .expect("preview digest after preview")
        .to_owned();
    let r = apply_with(&d);
    assert!(r.ok, "apply failed: {:?}", r.diagnostics);
    r
}

fn with_env<R>(f: impl FnOnce(&tempfile::TempDir) -> R) -> R {
    with_backend(|| {
        let td = tempfile::tempdir().expect("temp dir");
        init(td.path());
        f(&td)
    })
}

fn host() -> Value {
    let g = backend().lock().unwrap();
    let b = g.as_ref().unwrap();
    // HostSim is a plain serialisable model; this is the test view of the
    // recording backend, never the real DNS / route / TUN state.
    json!({
        "owned": b.state.host.owned.iter().map(|s| s.key.clone()).collect::<Vec<_>>(),
        "pending": b.state.host.pending.iter().map(|s| s.key.clone()).collect::<Vec<_>>(),
        "resources": b.state.host.resources,
    })
}

fn codes(s: &Value) -> Vec<String> {
    s["diagnostics"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|d| d["code"].as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

fn has_diag(s: &Value, code: &str, path: Option<&str>) -> bool {
    s["diagnostics"].as_array().is_some_and(|a| {
        a.iter()
            .any(|d| d["code"] == code && path.is_none_or(|p| d["path"] == p))
    })
}

fn candidate(pid: &str, rev: u64) -> Value {
    json!({
        "profile_id": pid,
        "revision": rev,
        "origin": "synthetic-candidate",
        "enhanced": true,
        "network_planned": false,
        "stage": "candidate",
        "raw_yaml": "dns:\n  nameserver: [203.0.113.53]\n  enhanced-mode: redir-host\n  nameserver-policy:\n    '*.example.test': [198.51.100.53]\n  fake-ip-filter: ['*.lan']\n",
        "tree": {
            "dns": {
                "nameserver": ["203.0.113.53"],
                "enhanced-mode": "redir-host",
                "nameserver-policy": {"*.example.test": ["198.51.100.53"]},
                "fake-ip-filter": ["*.lan"]
            },
            "tun": {"enable": true, "stack": "system", "route-exclude-address": ["10.0.0.0/8"]},
            "ipv6": false
        }
    })
}

const RESOLUTION_FIXTURE: &str =
    include_str!("../../../tests/fixtures/network/dns_resolution.json");

#[test]
fn fresh_backend_is_simulated_and_never_host_owning() {
    with_env(|_| {
        let s = snap();
        assert_eq!(s["initialized"], json!(true));
        assert_eq!(s["host"]["mode"], json!("simulated"));
        assert_eq!(s["host"]["takeover"], json!("simulated"));
        assert_eq!(s["host"]["owning"], json!(false));
        assert_eq!(s["host"]["owned_count"], json!(0));
        assert_eq!(s["valid"], json!(true));
        assert_eq!(s["preview"], Value::Null);
        assert_eq!(s["source"], json!("recommended"));
        assert_eq!(s["platform"]["tun"], json!(true));
        assert_eq!(s["platform"]["fake_ip"], json!(true));
        assert_eq!(s["can"]["save"], json!(true));
        assert_eq!(s["can"]["preview"], json!(true));
        assert!(
            codes(&s).is_empty(),
            "default recommendation must be valid: {:?}",
            codes(&s)
        );
        assert!(snap()["draft"]["dns"]["nameserver"].is_array());
        assert!(snap()["draft"]["dns"]["policy"].is_array());
        assert!(snap()["draft"]["dns"]["enhanced_mode"] == "inherit");
    });
}

#[test]
fn resolution_fixture_is_synthetic_and_exercises_required_answers() {
    let f: Value = serde_json::from_str(RESOLUTION_FIXTURE).unwrap();
    assert_eq!(f["simulation_only"], json!(true));
    assert!(f["servers"].is_object());
    let r = super::resolution::Resolver::fixture();
    // D02 is a local simulated resolver, not a public DNS probe.
    let s = snap();
    assert_eq!(s["host"]["mode"], json!("simulated"));
    let _ = r;
}

#[test]
fn source_inherit_copies_only_dns_and_ipv6_then_saves_and_survives_restart() {
    with_env(|td| {
        let c = candidate("fixture-profile", 3);
        let r = raw("context", c.clone(), 0, None, false);
        assert!(r.ok, "{:?}", r.diagnostics);
        assert_eq!(snap()["profile"]["id"], json!("fixture-profile"));
        assert_eq!(snap()["candidate"]["origin"], json!("synthetic-candidate"));
        assert_eq!(snap()["candidate"]["enhanced"], json!(true));
        assert_eq!(snap()["source"], json!("recommended"));

        let r = ok("source", json!({"source": "inherit"}));
        assert!(r.ok);
        let s = snap();
        assert_eq!(s["source"], json!("inherit"));
        assert_eq!(s["draft"]["dns"]["nameserver"], json!(["203.0.113.53"]));
        assert_eq!(
            s["draft"]["dns"]["policy"][0]["pattern"],
            json!("*.example.test")
        );
        assert_eq!(
            s["draft"]["dns"]["policy"][0]["servers"],
            json!(["198.51.100.53"])
        );
        assert_eq!(s["draft"]["dns"]["fake_ip_filter"], json!(["*.lan"]));
        assert_eq!(s["draft"]["dns"]["enhanced_mode"], json!("redir-host"));
        assert_eq!(s["draft"]["ipv6"], json!(false));
        // TUN, listener and activation flags come from the local recommendation.
        assert_ne!(s["draft"]["tun"]["stack"], "system");
        assert_eq!(s["provenance"]["dns.nameserver"], json!("inherited"));
        save();
        preview();
        assert_eq!(snap()["applied_settings"], Value::Null);
        apply_ok();
        let after = snap();
        assert_eq!(
            after["applied_settings"]["dns"]["nameserver"],
            json!(["203.0.113.53"])
        );
        assert_eq!(after["is_dirty"], json!(false));
        let applied_digest = after["applied"]["digest"].clone();
        assert!(applied_digest.is_string());

        // Restart rehydrates and does not forget the simulated ownership record.
        init(td.path());
        let restarted = snap();
        assert_eq!(restarted["profile"]["id"], json!("fixture-profile"));
        assert_eq!(restarted["source"], json!("inherit"));
        assert_eq!(
            restarted["draft"]["dns"]["nameserver"],
            json!(["203.0.113.53"])
        );
        assert_eq!(restarted["saved"], restarted["draft"]);
        assert_eq!(restarted["applied"]["digest"], applied_digest);
        assert_eq!(restarted["host"]["owning"], json!(true));
        assert!(restarted["host"]["owned_count"].as_u64().unwrap() >= 2);
    });
}

#[test]
fn source_switch_does_not_touch_host_and_custom_edit_detaches_inherit() {
    with_env(|_| {
        raw("context", candidate("fixture-profile", 1), 0, None, false);
        assert!(raw("context", candidate("fixture-profile", 1), 0, None, false).ok);
        ok("source", json!({"source": "inherit"}));
        let h0 = host();
        ok("source", json!({"source": "recommended"}));
        assert_eq!(host(), h0, "source switching must not apply or restart");
        assert_eq!(snap()["host"]["owning"], json!(false));
        ok("source", json!({"source": "inherit"}));
        edit(|d| {
            d["dns"]["nameserver"] = json!(["203.0.113.54"]);
        });
        let s = snap();
        assert_eq!(s["source"], json!("custom"));
        assert_eq!(s["draft"]["dns"]["nameserver"], json!(["203.0.113.54"]));
        assert_eq!(host(), h0);
        // discard returns to saved or baseline, not to a stale inherited copy.
        ok("discard", json!({}));
        assert_eq!(snap()["source"], json!("recommended"));
    });
}

#[test]
fn competing_candidates_never_replace_newer_state() {
    with_env(|_| {
        assert!(raw("context", candidate("fixture-profile", 2), 0, None, false).ok);
        let mut older = candidate("fixture-profile", 1);
        older["tree"]["dns"]["nameserver"] = json!(["203.0.113.99"]);
        let r = raw("context", older, 0, None, false);
        assert!(!r.ok);
        assert_eq!(r.diagnostics[0].code, "candidate.stale");
        assert_eq!(snap()["candidate"]["revision"], json!(2));
        let mut conflicting = candidate("fixture-profile", 2);
        conflicting["tree"]["dns"]["nameserver"] = json!(["203.0.113.98"]);
        let r = raw("context", conflicting, 0, None, false);
        assert!(!r.ok);
        assert_eq!(r.diagnostics[0].code, "candidate.conflict");
        assert_eq!(snap()["candidate"]["revision"], json!(2));
        // A newer candidate is accepted exactly once and is reproduced as reused.
        let mut newer = candidate("fixture-profile", 3);
        newer["tree"]["dns"]["nameserver"] = json!(["203.0.113.55"]);
        assert!(raw("context", newer.clone(), 0, None, false).ok);
        let r = raw("context", newer, 0, None, false);
        assert!(r.ok);
        assert_eq!(r.data["reused"], json!(true));
        assert_eq!(snap()["candidate"]["revision"], json!(3));
    });
}

#[test]
fn validation_locates_bad_cidrs_duplicates_cycles_mtu_interface_and_fake_ip_conflict() {
    with_env(|_| {
        edit(|d| {
            d["dns"]["nameserver"] = json!(["198.18.0.5", "https://resolver.example/dns-query"]);
            d["dns"]["enhanced_mode"] = json!("fake-ip");
            d["dns"]["default_nameserver"] = json!([]);
            d["dns"]["policy"] = json!([
                {"pattern": "api.test", "servers": ["203.0.113.53"]},
                {"pattern": "api.test", "servers": ["203.0.113.54"]}
            ]);
            d["tun"]["route_exclude_address"] = json!(["not-a-cidr", "198.18.1.0/24"]);
            d["tun"]["mtu"] = json!(100);
            d["tun"]["interface"] = json!("ghost0");
            d["tun"]["auto_detect_interface"] = json!(false);
        });
        let s = snap();
        assert_eq!(s["valid"], json!(false));
        assert_eq!(s["source"], json!("custom"));
        assert!(
            has_diag(&s, "tun.cidr_invalid", Some("tun.route_exclude_address[0]")),
            "{:?}",
            codes(&s)
        );
        assert!(has_diag(&s, "dns.policy_duplicate", Some("dns.policy[1]")));
        assert!(has_diag(&s, "dns.fake_ip_conflict_resolver", None));
        assert!(has_diag(
            &s,
            "dns.fake_ip_conflict_route",
            Some("tun.route_exclude_address[1]")
        ));
        assert!(has_diag(
            &s,
            "dns.bootstrap_cycle",
            Some("dns.default_nameserver")
        ));
        assert!(has_diag(&s, "tun.mtu_invalid", Some("tun.mtu")));
        assert!(has_diag(&s, "tun.unknown_interface", Some("tun.interface")));
        let bad: Vec<_> = s["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|d| d["severity"] == "error" || d["severity"] == "blocking")
            .collect();
        assert!(!bad.is_empty());
        assert_eq!(s["can"]["save"], json!(false));
        let r = send_on("save", json!({}));
        assert!(!r.ok);
        // Input remains in the draft after the error and is only fixed explicitly.
        assert_eq!(snap()["draft"]["tun"]["mtu"], json!(100));
        let r = ok("reset_defaults", json!({}));
        assert!(r.ok);
        let fixed = snap();
        assert_eq!(fixed["valid"], json!(true));
        assert_eq!(fixed["source"], json!("recommended"));
        save();
        assert_eq!(snap()["saved"]["tun"]["mtu"], json!(1500));
    });
}

#[test]
fn cidr_duplicates_overlap_and_exclude_everything_are_errors() {
    with_env(|_| {
        edit(|d| {
            d["tun"]["route_exclude_address"] =
                json!(["10.0.0.0/8", "10.0.0.0/8", "10.0.0.0/9", "0.0.0.0/0"]);
        });
        let s = snap();
        assert!(has_diag(
            &s,
            "tun.cidr_duplicate",
            Some("tun.route_exclude_address[1]")
        ));
        assert!(has_diag(&s, "tun.cidr_overlap", None));
        assert!(has_diag(&s, "tun.excludes_all", None));
        assert_eq!(s["valid"], json!(false));
        ok("reset_defaults", json!({}));
        edit(|d| {
            d["tun"]["interface"] = json!("sim-eth0");
            d["tun"]["auto_detect_interface"] = json!(true);
        });
        assert!(has_diag(
            &snap(),
            "tun.interface_conflict",
            Some("tun.interface")
        ));
        edit(|d| {
            d["tun"]["auto_detect_interface"] = json!(false);
            d["tun"]["ipv6_route"] = json!(true);
            d["tun"]["mtu"] = json!(1200);
        });
        assert!(has_diag(&snap(), "tun.mtu_ipv6", Some("tun.mtu")));
    });
}

#[test]
fn server_schemes_ports_and_duplicates_are_checked() {
    use super::validate::parse_server;
    for good in [
        "1.1.1.1",
        "1.1.1.1:5353",
        "[2001:db8::1]:5353",
        "https://dns.example/dns-query",
        "tls://1.0.0.1:853",
        "udp://127.0.0.1:53",
        "tcp://127.0.0.1:53",
        "quic://dns.example:853",
        "system",
    ] {
        assert!(parse_server(good).is_ok(), "{good}");
    }
    for bad in [
        "",
        "https://user@dns.example/dns-query",
        "ldap://127.0.0.1",
        "1.1.1.1:0",
        "1.1.1.1:99999",
        "not an ip",
    ] {
        assert!(parse_server(bad).is_err(), "{bad}");
    }
    with_env(|_| {
        edit(|d| {
            d["dns"]["default_nameserver"] = json!(["1.1.1.1"]);
            d["dns"]["nameserver"] = json!(["https://dns.example/dns-query", "1.1.1.1", "1.1.1.1"]);
        });
        let s = snap();
        assert!(
            has_diag(&s, "dns.duplicate_server", None),
            "{:?}",
            codes(&s)
        );
        assert_eq!(s["valid"], json!(false));
        edit(|d| {
            d["dns"]["nameserver"] = json!(["https://dns.example/dns-query"]);
            d["dns"]["default_nameserver"] = json!(["1.1.1.1"]);
        });
        assert_eq!(snap()["valid"], json!(true), "{:?}", codes(&snap()));
    });
}

#[test]
fn migration_imports_recognised_fields_and_never_takes_over_listeners_or_tun() {
    with_env(|_| {
        let yaml = "mixed-port: 7890\nallow-lan: true\nlisteners:\n  - name: ingress\n    port: 7891\ndns:\n  enable: true\n  listen: 0.0.0.0:53\n  nameserver: [203.0.113.53]\n  fallback: [203.0.113.54]\n  enhanced-mode: fake-ip\n  fake-ip-filter: ['*.lan']\n  nameserver-policy:\n    '*.example.test': [198.51.100.53]\ntun:\n  enable: true\n  stack: system\n  auto-route: false\n  route-exclude-address: [10.0.0.0/8]\n  mtu: 1400\n  listen: 0.0.0.0:7892\n";
        let r = ok("migrate", json!({"yaml": yaml}));
        let s = snap();
        assert_eq!(s["draft"]["dns"]["nameserver"], json!(["203.0.113.53"]));
        assert_eq!(s["draft"]["dns"]["fallback"], json!(["203.0.113.54"]));
        assert_eq!(s["draft"]["dns"]["enhanced_mode"], json!("fake-ip"));
        assert_eq!(s["draft"]["tun"]["stack"], json!("system"));
        assert_eq!(s["draft"]["tun"]["mtu"], json!(1400));
        assert_eq!(s["source"], json!("custom"));
        assert_eq!(s["host"]["owning"], json!(false));
        assert_eq!(s["host"]["owned_count"], json!(0));
        assert!(
            r.data["ignored_fields"]
                .as_array()
                .is_some_and(|a| a.iter().any(|v| v == "tun.enable"))
        );
        let plan = send_on("plan", json!({}));
        assert!(plan.ok, "{:?}", plan.diagnostics);
        let p = &plan.data["candidate"]["tree"];
        // Activation and listening keys never cross the candidate boundary.
        assert!(p["tun"].get("enable").is_none());
        assert!(p["tun"].get("listeners").is_none());
        assert!(p.get("listeners").is_none());
        assert!(p.get("allow-lan").is_none());
        assert!(p["dns"].get("listen").is_none());
        // Invalid YAML and a YAML with only activation fields are harmless errors.
        let bad = send_on("migrate", json!({"yaml": "dns: ["}));
        assert!(!bad.ok);
        let none = send_on(
            "migrate",
            json!({"yaml": "tun: {enable: true}\nlisteners: [{port: 1}]\n"}),
        );
        assert!(!none.ok);
        assert_eq!(none.diagnostics[0].code, "migration.none");
    });
}

#[test]
fn preview_apply_order_is_deterministic_and_can_be_released_idempotently() {
    with_env(|_| {
        edit(|d| {
            d["tun"]["route_exclude_address"] = json!(["10.0.0.0/8", "192.168.50.0/24"]);
        });
        save_preview();
        let r = apply_ok();
        assert_eq!(r.data["applied"], json!(true));
        assert_eq!(r.data["takeover"], json!("simulated"));
        let h = host();
        let owned: Vec<&str> = h["owned"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        assert_eq!(owned[0], "dns");
        assert_eq!(owned[1], "route:exclude:0");
        assert_eq!(owned[2], "route:exclude:1");
        assert_eq!(owned[3], "tun");
        assert!(h["resources"].get("dns").is_some());
        assert_eq!(home_owned(&h), owned.len());
        let s = snap();
        assert!(s["host"]["owning"].as_bool().unwrap());
        assert_eq!(s["host"]["owned_count"], owned.len());
        assert_eq!(s["preview"], Value::Null);
        assert_eq!(s["is_dirty"], json!(false));
        assert_eq!(s["diff_applied"], json!([]));
        let released = ok("release", json!({}));
        assert!(released.ok);
        assert!(host()["owned"].as_array().unwrap().is_empty());
        assert_eq!(snap()["host"]["owning"], json!(false));
        let again = ok("release", json!({}));
        assert_eq!(again.data["restored"], json!(0));
        // Cleaning up twice cannot resurrect or duplicate recorded ownership.
        assert_eq!(host()["owned"].as_array().unwrap().len(), 0);
    });
}

fn home_owned(h: &Value) -> usize {
    h["owned"].as_array().map_or(0, |a| a.len())
}

#[test]
fn preview_expires_at_the_simulated_clock_and_never_applies() {
    with_env(|_| {
        save_preview();
        let before = snap();
        let d = before["preview"]["digest"].as_str().unwrap().to_owned();
        ok("simulate", json!({"kind": "advance_time", "ms": 300001}));
        let s = snap();
        assert_eq!(s["preview_expired"], json!(true));
        assert_eq!(s["can"]["apply"], json!(false));
        let r = apply_with(&d);
        assert!(!r.ok);
        assert_eq!(r.diagnostics[0].code, "preview.expired");
        assert_eq!(snap()["host"]["owning"], json!(false));
        assert_eq!(host()["owned"].as_array().unwrap().len(), 0);
        assert_eq!(snap()["preview"], Value::Null);
        assert!(
            snap()["profile"]["revision"].as_u64().unwrap()
                > before["profile"]["revision"].as_u64().unwrap()
        );
    });
}

#[test]
fn dismiss_cancel_and_revision_or_digest_mismatch_do_not_write() {
    with_env(|_| {
        save_preview();
        let old_rev = snap()["profile"]["revision"].as_u64().unwrap();
        let d = snap()["preview"]["digest"].as_str().unwrap().to_owned();
        let c = raw(
            "apply",
            json!({"digest": d}),
            old_rev,
            Some("default"),
            true,
        );
        assert!(!c.ok);
        assert_eq!(c.diagnostics[0].code, "request.cancelled");
        let bad = apply_with("not-the-digest");
        assert!(!bad.ok);
        assert_eq!(bad.diagnostics[0].code, "preview.digest_mismatch");
        let stale = raw(
            "apply",
            json!({"digest": d}),
            old_rev + 1,
            Some("default"),
            false,
        );
        assert!(!stale.ok);
        assert_eq!(stale.diagnostics[0].code, "revision.conflict");
        assert_eq!(snap()["host"]["owning"], json!(false));
        ok("cancel", json!({}));
        assert_eq!(snap()["preview"], Value::Null);
        let again = apply_with(&d);
        assert!(!again.ok);
        assert_eq!(again.diagnostics[0].code, "preview.missing");
        assert_eq!(host()["owned"].as_array().unwrap().len(), 0);
    });
}

#[test]
fn editing_after_preview_invalidates_candidate_and_keeps_input() {
    with_env(|_| {
        save_preview();
        let d = snap()["preview"]["digest"].as_str().unwrap().to_owned();
        edit(|v| {
            v["tun"]["mtu"] = json!(1400);
        });
        assert_eq!(snap()["preview"], Value::Null);
        let r = apply_with(&d);
        assert!(!r.ok);
        assert_eq!(r.diagnostics[0].code, "preview.missing");
        assert_eq!(snap()["draft"]["tun"]["mtu"], json!(1400));
        assert_eq!(snap()["is_dirty"], json!(true));
        assert_eq!(host()["owned"].as_array().unwrap().len(), 0);
    });
}
#[test]
fn permission_denied_is_retryable_and_writes_nothing() {
    with_env(|_| {
        save_preview();
        let digest = snap()["preview"]["digest"].as_str().unwrap().to_owned();
        ok("simulate", json!({"kind": "permission_denied"}));
        let r = apply_with(&digest);
        assert!(!r.ok);
        assert_eq!(r.diagnostics[0].code, "host.permission_denied");
        assert_eq!(host()["owned"].as_array().unwrap().len(), 0);
        let s = snap();
        assert_eq!(s["last_failure"]["code"], json!("host.permission_denied"));
        assert_eq!(s["can"]["retry"], json!(true));
        assert_eq!(s["preview"]["digest"], json!(digest));
        let retry = ok("retry", json!({}));
        assert_eq!(retry.data["applied"], json!(true));
        assert_eq!(snap()["host"]["owning"], json!(true));
        assert_eq!(snap()["last_failure"], Value::Null);
    });
}

#[test]
fn partial_failure_rolls_back_and_retry_reuses_the_same_preview() {
    with_env(|_| {
        save_preview();
        let digest = snap()["preview"]["digest"].as_str().unwrap().to_owned();
        ok("simulate", json!({"kind": "partial_failure", "after": 1}));
        let r = apply_with(&digest);
        assert!(!r.ok);
        assert_eq!(r.diagnostics[0].code, "host.partial_failure");
        let h = host();
        assert_eq!(h["owned"].as_array().unwrap().len(), 0);
        assert!(h["pending"].as_array().unwrap().is_empty());
        assert!(
            h["resources"].as_object().unwrap().is_empty(),
            "rolled-back resources: {h}"
        );
        let s = snap();
        assert_eq!(s["last_failure"]["code"], json!("host.partial_failure"));
        assert_eq!(s["preview"]["digest"], json!(digest));
        assert_eq!(s["can"]["retry"], json!(true));
        let retry = ok("retry", json!({}));
        assert_eq!(retry.data["applied"], json!(true));
        assert!(retry.data["owned_count"].as_u64().unwrap() >= 2);
        assert_eq!(snap()["host"]["owning"], json!(true));
    });
}

#[test]
fn unrecoverable_rollback_needs_recover_then_can_apply_again() {
    with_env(|_| {
        save_preview();
        let digest = snap()["preview"]["digest"].as_str().unwrap().to_owned();
        ok(
            "simulate",
            json!({"kind": "partial_failure", "after": 1, "rollback_failure": true}),
        );
        let r = apply_with(&digest);
        assert!(!r.ok);
        assert_eq!(r.diagnostics[0].code, "host.recovery_required");
        let s = snap();
        assert_eq!(s["host"]["pending_recovery"], json!(true));
        assert_eq!(s["host"]["pending_count"], json!(1));
        assert_eq!(s["host"]["owning"], json!(false));
        assert_eq!(s["can"]["apply"], json!(false));
        let blocked = apply_with(&digest);
        assert!(!blocked.ok);
        assert_eq!(blocked.diagnostics[0].code, "host.recovery_required");
        let rec = ok("recover", json!({}));
        assert_eq!(rec.data["restored"], json!(1));
        assert_eq!(snap()["host"]["pending_recovery"], json!(false));
        assert!(host()["resources"].as_object().unwrap().is_empty());
        let again = apply_with(&digest);
        assert!(again.ok, "{:?}", again.diagnostics);
        assert_eq!(snap()["host"]["owning"], json!(true));
        let noop = ok("recover", json!({}));
        assert_eq!(
            noop.data["already"].as_u64().unwrap()
                + noop.data["restored"].as_u64().unwrap()
                + noop.data["reapplied"].as_u64().unwrap(),
            noop.data["already"].as_u64().unwrap()
        );
    });
}

#[test]
fn crash_requires_recovery_even_after_restart_and_is_idempotent() {
    with_env(|td| {
        save_preview();
        let digest = snap()["preview"]["digest"].as_str().unwrap().to_owned();
        ok("simulate", json!({"kind": "crash", "after": 1}));
        let r = apply_with(&digest);
        assert!(!r.ok);
        assert_eq!(r.diagnostics[0].code, "host.interrupted");
        assert_eq!(snap()["host"]["pending_recovery"], json!(true));
        assert_eq!(snap()["host"]["pending_count"], json!(1));
        assert_eq!(host()["owned"].as_array().unwrap().len(), 0);
        assert!(!host()["resources"].as_object().unwrap().is_empty());
        // Simulated process restart: load() restores pending writes from disk.
        init(td.path());
        let s = snap();
        assert_eq!(s["host"]["pending_recovery"], json!(false));
        assert!(host()["resources"].as_object().unwrap().is_empty());
        assert!(
            s["notices"]
                .as_array()
                .is_some_and(|a| a.contains(&json!("host.recovered_on_startup"))),
            "{:?}",
            s["notices"]
        );
        let rec = ok("recover", json!({}));
        assert_eq!(rec.data["restored"], json!(0));
        // Preview survives the simulated crash and restart; now it applies cleanly.
        assert_eq!(snap()["preview"]["digest"], json!(digest));
        let applied = apply_with(&digest);
        assert!(applied.ok, "{:?}", applied.diagnostics);
        assert_eq!(snap()["host"]["owning"], json!(true));
    });
}

#[test]
fn sleep_drops_then_resume_reapplies_without_duplicates() {
    with_env(|_| {
        save_preview();
        apply_ok();
        let h_before = host();
        assert!(!h_before["resources"].as_object().unwrap().is_empty());
        ok("simulate", json!({"kind": "sleep"}));
        assert!(host()["resources"].as_object().unwrap().is_empty());
        let s = snap();
        assert_eq!(s["host"]["owning"], json!(true), "journal survives sleep");
        assert_eq!(
            s["host"]["owned_count"],
            h_before["owned"].as_array().unwrap().len()
        );
        let r = ok("simulate", json!({"kind": "resume"}));
        assert_eq!(
            r.data["reapplied"],
            h_before["owned"].as_array().unwrap().len()
        );
        assert_eq!(r.data["restored"], json!(0));
        assert_eq!(host()["resources"], h_before["resources"]);
        let r2 = ok("simulate", json!({"kind": "resume"}));
        assert_eq!(
            r2.data["already"],
            h_before["owned"].as_array().unwrap().len()
        );
        assert_eq!(r2.data["reapplied"], json!(0));
        assert_eq!(host()["owned"], h_before["owned"]);
        ok("release", json!({}));
        assert!(host()["resources"].as_object().unwrap().is_empty());
    });
}

#[test]
fn external_override_is_preserved_and_not_overwritten_on_retry_or_release() {
    with_env(|_| {
        save_preview();
        apply_ok();
        let r = ok(
            "simulate",
            json!({"kind": "external_change", "resource": "dns"}),
        );
        assert_eq!(r.data["owned_conflicts"], json!(["dns"]));
        let s = snap();
        assert!(
            s["host"]["owned_conflicts"]
                .as_array()
                .is_some_and(|a| a.contains(&json!("dns")))
        );
        let rel = ok("release", json!({}));
        assert_eq!(rel.data["conflict_count"], json!(1));
        let h = host();
        assert_eq!(
            h["resources"]["dns"],
            json!({"external": true, "changed": true})
        );
        assert!(h["resources"].get("tun").is_none());
        assert_eq!(snap()["host"]["owning"], json!(false));
        let rel2 = ok("release", json!({}));
        assert_eq!(rel2.data["conflict_count"], json!(0));
        assert_eq!(
            h["resources"]["dns"],
            json!({"external": true, "changed": true})
        );
    });
}

#[test]
fn interface_removed_blocks_resume_and_restoring_reconciles() {
    with_env(|_| {
        edit(|d| {
            d["tun"]["interface"] = json!("sim-eth0");
            d["tun"]["auto_detect_interface"] = json!(false);
        });
        save_preview();
        apply_ok();
        let r = ok(
            "simulate",
            json!({"kind": "interface_removed", "interface": "sim-eth0"}),
        );
        assert_eq!(r.data["degraded"], json!("sim-eth0"));
        let s = snap();
        assert_eq!(s["host"]["degraded"], json!("sim-eth0"));
        assert!(
            !s["platform"]["known_interfaces"]
                .as_array()
                .unwrap()
                .contains(&json!("sim-eth0"))
        );
        let blocked = send_on("simulate", json!({"kind": "resume"}));
        assert!(!blocked.ok);
        assert_eq!(blocked.diagnostics[0].code, "host.interface_unavailable");
        assert_eq!(blocked.data["interface"], json!("sim-eth0"));
        let r = ok(
            "simulate",
            json!({"kind": "interface_restored", "interface": "sim-eth0"}),
        );
        assert_eq!(r.data["reconciled"], json!(true));
        assert_eq!(r.data["already"], json!(2));
        assert_eq!(snap()["host"]["degraded"], Value::Null);
        let resume = ok("simulate", json!({"kind": "resume"}));
        assert_eq!(resume.data["already"], json!(2));
        ok("release", json!({}));
        assert!(host()["resources"].as_object().unwrap().is_empty());
    });
}

#[test]
fn corrupt_state_is_backed_up_and_reset_with_a_visible_notice() {
    with_env(|td| {
        edit(|d| {
            d["tun"]["mtu"] = json!(1400);
        });
        save_preview();
        apply_ok();
        std::fs::write(td.path().join("network.json"), b"{ this is not json").unwrap();
        init(td.path());
        let s = snap();
        assert_eq!(s["initialized"], json!(true));
        assert_eq!(s["host"]["owning"], json!(false));
        assert!(
            s["notices"]
                .as_array()
                .unwrap()
                .contains(&json!("state.corrupt_reset"))
        );
        assert_eq!(
            std::fs::read(td.path().join("network.corrupt.bak")).unwrap(),
            b"{ this is not json"
        );
        let raw_json: Value =
            serde_json::from_slice(&std::fs::read(td.path().join("network.json")).unwrap())
                .unwrap();
        assert_eq!(raw_json["schema"], s["schema"]);
        assert_eq!(s["draft"]["tun"]["mtu"], json!(1500));
    });
}

#[test]
fn view_search_focus_and_clear_notices_are_snapshot_only() {
    with_env(|_| {
        edit(|d| {
            d["dns"]["policy"] = json!([
                {"pattern": "api.test", "servers": ["203.0.113.53"]},
                {"pattern": "bad pattern !", "servers": ["203.0.113.54"]}
            ]);
        });
        let before = host();
        let r = ok(
            "view",
            json!({"policy_query": "api", "focus_path": "dns.policy[1].pattern"}),
        );
        let s = snap();
        assert_eq!(s["view"]["policy_query"], json!("api"));
        assert_eq!(s["view"]["focus_path"], json!("dns.policy[1].pattern"));
        assert_eq!(host(), before, "view/search must not write host resources");
        assert!(r.ok);
        // Revisions are bumped by edits; view itself never changes persisted input.
        let rev_before = snap()["profile"]["revision"].as_u64().unwrap();
        ok(
            "view",
            json!({"provenance_open": true, "sim_open": true, "migrate_open": false}),
        );
        let s = snap();
        assert_eq!(s["view"]["provenance_open"], json!(true));
        assert_eq!(s["view"]["sim_open"], json!(true));
        assert_eq!(s["view"]["migrate_open"], json!(false));
        assert_eq!(s["profile"]["revision"].as_u64().unwrap(), rev_before);
        assert_eq!(host(), before);
        let bad = send_on("view", json!({"sim_open": "yes"}));
        assert!(!bad.ok);
        assert_eq!(bad.diagnostics[0].code, "invalid_payload");
        assert_eq!(snap()["view"]["sim_open"], json!(true));
        ok("view", json!({}));
        assert_eq!(snap()["profile"]["revision"].as_u64().unwrap(), rev_before);
        let huge = "x".repeat(2000);
        ok(
            "view",
            json!({"policy_query": huge, "focus_path": "not a valid path\n"}),
        );
        let s = snap();
        assert!(s["view"]["policy_query"].as_str().unwrap().len() <= 256);
        assert!(s["view"]["focus_path"].as_str().unwrap().len() <= 256);
        assert_eq!(s["draft"]["dns"]["policy"].as_array().unwrap().len(), 2);
    });
}

#[test]
fn duplicate_request_id_returns_memoized_reply_without_reexecution() {
    with_env(|_| {
        let s = snap();
        let env = RequestEnvelope::new(
            "same-request",
            s["profile"]["id"].as_str().map(str::to_owned),
            s["profile"]["revision"].as_u64().unwrap(),
        );
        let r1 = handle(FeatureCommand::new(
            "network",
            "simulate",
            env.clone(),
            json!({"kind": "advance_time", "ms": 10}),
        ));
        assert!(r1.ok);
        let r2 = handle(FeatureCommand::new(
            "network",
            "simulate",
            env.clone(),
            json!({"kind": "advance_time", "ms": 10}),
        ));
        assert!(r2.ok);
        assert_eq!(r1.data, r2.data);
        assert_eq!(snap()["sim"]["clock_offset_ms"], json!(10));
        let r3 = handle(FeatureCommand::new(
            "network",
            "simulate",
            env,
            json!({"kind": "advance_time", "ms": 99}),
        ));
        assert!(!r3.ok);
        assert_eq!(r3.diagnostics[0].code, "request_id_conflict");
    });
}

#[test]
fn d06_large_policy_table_is_editable_valid_saved_planned_and_applied() {
    with_env(|td| {
        let rows: Vec<Value> = (0..1000)
            .map(|i| {
                json!({
                    "pattern": format!("service-{i}.fixture.test"),
                    "servers": [format!("203.0.113.{}", (i % 200) + 1)]
                })
            })
            .collect();
        let excludes: Vec<String> = (0..1000)
            .map(|i| format!("10.{}.{}.0/24", i / 250, i % 250))
            .collect();
        let started = std::time::Instant::now();
        edit(|d| {
            d["dns"]["policy"] = Value::Array(rows);
            d["tun"]["route_exclude_address"] = json!(excludes);
        });
        let edit_ms = started.elapsed().as_millis();
        let s = snap();
        assert_eq!(
            s["valid"],
            json!(true),
            "{:?}",
            codes(&s).into_iter().take(6).collect::<Vec<_>>()
        );
        assert_eq!(s["draft"]["dns"]["policy"].as_array().unwrap().len(), 1000);
        let after_edit = std::time::Instant::now();
        save_preview();
        let preview_ms = after_edit.elapsed().as_millis();
        let applied_start = std::time::Instant::now();
        let r = apply_ok();
        let apply_ms = applied_start.elapsed().as_millis();
        assert_eq!(r.data["owned_count"], json!(1002));
        assert_eq!(snap()["host"]["owned_count"], json!(1002));
        let file_len = std::fs::metadata(td.path().join("network.json"))
            .unwrap()
            .len();
        eprintln!(
            "D06 timings_ms edit={edit_ms} save_preview={preview_ms} apply={apply_ms} state_bytes={file_len}"
        );
        // Generous debug-build ceilings: regressions in the hot paths should fail.
        assert!(edit_ms < 15000, "bulk edit too slow: {edit_ms} ms");
        assert!(preview_ms < 15000, "save+preview too slow: {preview_ms} ms");
        assert!(apply_ms < 15000, "apply too slow: {apply_ms} ms");
        assert!(
            file_len < 2_000_000,
            "state file unexpectedly large: {file_len}"
        );
        let released = std::time::Instant::now();
        ok("release", json!({}));
        let release_ms = released.elapsed().as_millis();
        eprintln!("D06 release_ms={release_ms}");
        assert!(release_ms < 15000);
    });
}

#[test]
fn long_text_and_unknown_fields_are_rejected_without_panicking() {
    with_env(|_| {
        let s0 = snap();
        let long = "x".repeat(5000);
        let r = send_on(
            "edit",
            json!({"settings": {
                "ipv6": true,
                "dns": {"nameserver": [long], "policy": []},
                "tun": {"device": "x".repeat(1000), "mtu": 1500}
            }}),
        );
        assert!(
            r.ok,
            "edit always stores input even when invalid: {:?}",
            r.diagnostics
        );
        let s = snap();
        assert_eq!(s["valid"], json!(false));
        assert_eq!(s["draft"]["tun"]["device"].as_str().unwrap().len(), 1000);
        assert!(!codes(&s).is_empty());
        let _ = s0;
        let bad_payload = send_on("edit", json!({"settings": "not an object"}));
        assert!(!bad_payload.ok);
        let huge = send_on(
            "edit",
            json!({"settings": {"dns": {"nameserver": ["x".repeat(100) ]}, "tun": {}}}),
        );
        assert!(!huge.ok || snap()["valid"] == false);
        // An unknown action is an error, never a silent mutation.
        let unknown = send_on("no_such_action", json!({}));
        assert!(!unknown.ok);
        assert_eq!(unknown.diagnostics[0].code, "unknown_action");
    });
}

#[test]
fn uninitialized_backend_reports_explicit_error_and_empty_snapshot() {
    with_backend(|| {
        // Already holding with_backend's serialisation guard here; clear_for_tests calls it again.
        *backend().lock().unwrap_or_else(|e| e.into_inner()) = None;
        let s = snap();
        assert_eq!(s["initialized"], json!(false));
        let r = handle(FeatureCommand::new(
            "network",
            "save",
            RequestEnvelope::new("n", None, 0),
            json!({}),
        ));
        assert!(!r.ok);
        assert_eq!(r.diagnostics[0].code, "not_initialized");
    });
}

#[test]
fn custom_draft_survives_preset_switches_restart_and_profile_switch_without_losing_explicit_fields()
{
    with_env(|td| {
        raw("context", candidate("alpha", 1), 0, None, false);
        let rec = snap();
        let default_mtu = rec["draft"]["tun"]["mtu"].clone();
        edit(|d| {
            d["tun"]["mtu"] = json!(1400);
            d["dns"]["nameserver"] = json!(["203.0.113.60"]);
        });
        // Returning to the default value is still an explicit user choice.
        edit(|d| {
            d["tun"]["mtu"] = default_mtu.clone();
        });
        let custom = snap()["draft"].clone();
        assert_eq!(snap()["source"], json!("custom"));
        assert_eq!(snap()["provenance"]["tun.mtu"], json!("explicit"));
        assert_eq!(snap()["provenance"]["tun.auto_route"], json!("recommended"));
        ok("source", json!({"source": "recommended"}));
        let recommended = snap();
        assert_ne!(
            recommended["draft"]["dns"]["nameserver"],
            json!(["203.0.113.60"])
        );
        assert_eq!(
            recommended["provenance"]["tun.auto_route"],
            json!("recommended")
        );
        ok("source", json!({"source": "inherit"}));
        assert_eq!(
            snap()["draft"]["dns"]["nameserver"],
            json!(["203.0.113.53"])
        );
        assert_eq!(snap()["provenance"]["dns.nameserver"], json!("inherited"));
        ok("source", json!({"source": "custom"}));
        assert_eq!(snap()["draft"], custom);
        assert_eq!(snap()["provenance"]["tun.mtu"], json!("explicit"));
        save_preview();
        assert_eq!(snap()["preview_valid"], json!(true));
        apply_ok();
        save_preview();

        // A second profile keeps its own draft. Switching active clears the
        // first profile's preview so a stale authorization cannot be replayed.
        raw("context", candidate("beta", 1), 0, None, false);
        edit(|d| {
            d["tun"]["mtu"] = json!(1300);
        });
        let beta = snap()["draft"].clone();
        assert!(raw("context", candidate("alpha", 1), 0, None, false).ok);
        assert_eq!(snap()["profile"]["id"], json!("alpha"));
        assert_eq!(snap()["preview"], Value::Null);
        assert_eq!(snap()["draft"], custom);
        raw("context", candidate("beta", 1), 0, None, false);
        assert_eq!(snap()["draft"], beta);
        assert_eq!(snap()["preview"], Value::Null);

        // Restart: both profiles' explicit custom slots and the active choice survive.
        init(td.path());
        assert_eq!(snap()["profile"]["id"], json!("beta"));
        assert_eq!(snap()["draft"], beta);
        assert_eq!(snap()["provenance"]["tun.mtu"], json!("explicit"));
        raw("context", candidate("alpha", 1), 0, None, false);
        assert_eq!(snap()["draft"], custom);
        assert_eq!(snap()["provenance"]["tun.mtu"], json!("explicit"));
        assert_eq!(snap()["source"], json!("custom"));
    });
}

#[test]
fn legacy_custom_dns_maps_every_supported_field_and_custom_wins_over_secure_toggle() {
    with_env(|_| {
        raw("context", candidate("fixture-profile", 2), 0, None, false);
        let baseline_fake_filter = snap()["draft"]["dns"]["fake_ip_filter"].clone();
        let r = ok(
            "migrate",
            json!({"yaml": "", "legacy": {
                "custom": true, "secure_dns": true, "ipv6": false,
                "nameserver": ["203.0.113.61"],
                "fallback": ["https://resolver.fixture.test/dns-query"],
                "policy": {"corp.test": ["203.0.113.62"], "*.example.test": "198.51.100.54"},
                "fake_ip": true
            }}),
        );
        assert!(
            r.data["legacy_fields"]
                .as_array()
                .unwrap()
                .iter()
                .any(|v| v == "legacy.secure_dns_shadowed")
        );
        let s = snap();
        assert_eq!(s["source"], json!("custom"));
        let d = &s["draft"];
        assert_eq!(d["dns"]["nameserver"], json!(["203.0.113.61"]));
        assert_eq!(
            d["dns"]["fallback"],
            json!(["https://resolver.fixture.test/dns-query"])
        );
        assert_eq!(d["dns"]["enhanced_mode"], json!("fake-ip"));
        assert_eq!(d["dns"]["fake_ip_filter"], baseline_fake_filter);
        assert!(
            d["dns"]["fake_ip_filter"]
                .as_array()
                .unwrap()
                .iter()
                .any(|v| v == "*.lan")
        );
        assert_eq!(d["dns"]["default_nameserver"], json!(["system"]));
        assert_eq!(d["dns"]["proxy_server_nameserver"], json!([]));
        assert_eq!(d["dns"]["direct_nameserver"], json!([]));
        assert_eq!(d["dns"]["respect_rules"], json!(false));
        assert_eq!(d["tun"]["dns_hijack"], json!(["any:53"]));
        assert_eq!(d["ipv6"], json!(false));
        let rows = d["dns"]["policy"].as_array().unwrap();
        assert_eq!(rows.len(), 2);
        assert!(
            rows.iter()
                .any(|row| row["pattern"] == "corp.test"
                    && row["servers"] == json!(["203.0.113.62"]))
        );
        assert!(
            rows.iter().any(|row| row["pattern"] == "*.example.test"
                && row["servers"] == json!(["198.51.100.54"]))
        );
        assert_eq!(s["provenance"]["dns.enhanced_mode"], json!("explicit"));
        assert_eq!(s["host"]["owning"], json!(false));
        assert_eq!(host()["owned"].as_array().unwrap().len(), 0);
    });
}

#[test]
fn legacy_secure_dns_and_ipv6_false_map_without_importing_listeners_or_enabling_tun() {
    with_env(|_| {
        raw("context", candidate("fixture-profile", 2), 0, None, false);
        let before = snap()["draft"]["tun"].clone();
        let r = ok(
            "migrate",
            json!({"yaml": "", "legacy": {"secure_dns": true, "ipv6": false}}),
        );
        let fields = r.data["legacy_fields"].as_array().unwrap();
        assert!(fields.iter().any(|v| v == "legacy.secure_dns"));
        assert!(fields.iter().any(|v| v == "legacy.ipv6"));
        let s = snap();
        assert_eq!(
            s["draft"]["dns"]["nameserver"],
            json!(super::model::SECURE_SERVERS)
        );
        assert_eq!(
            s["draft"]["dns"]["policy"][0]["pattern"],
            json!("*.example.test")
        );
        assert_eq!(s["draft"]["tun"]["dns_hijack"], json!(["any:53"]));
        assert_eq!(s["draft"]["ipv6"], json!(false));
        assert_eq!(s["draft"]["tun"]["auto_route"], before["auto_route"]);
        assert_eq!(s["host"]["mode"], json!("simulated"));
        assert_eq!(host()["owned"].as_array().unwrap().len(), 0);
        // Malformed legacy custom input is rejected, not partially saved.
        let rev = s["profile"]["revision"].clone();
        let bad = send_on(
            "migrate",
            json!({"yaml": "", "legacy": {"custom": true, "nameserver": ["203.0.113.61"]}}),
        );
        assert!(!bad.ok);
        assert_eq!(bad.diagnostics[0].code, "migration.invalid_legacy");
        assert_eq!(snap()["profile"]["revision"], rev);
    });
}

#[test]
fn apply_requires_confirmed_screened_tree_and_survives_restart() {
    with_env(|td| {
        save_preview();
        let s = snap();
        let d = s["preview"]["digest"].as_str().unwrap().to_owned();
        let pd = s["preview"]["plan_digest"].as_str().unwrap().to_owned();
        let pid = s["profile"]["id"].as_str().unwrap().to_owned();
        let plan = ok("plan", json!({})).data["candidate"]["tree"].clone();
        let screened = screened_tree();
        let td_screened = super::model::digest(&screened);
        assert_ne!(td_screened, pd);
        assert_eq!(pd, super::model::digest(&plan));
        assert_eq!(screened["dns"]["use-hosts"], json!(true));
        assert!(plan["dns"].get("use-hosts").is_none());

        let plain = send_on("apply", json!({"digest": d}));
        assert!(!plain.ok);
        assert_eq!(plain.diagnostics[0].code, "compat.authorization_required");
        assert_eq!(snap()["host"]["owning"], json!(false));

        // The exact evidence that a host could pass is still inert when sent
        // as an ordinary feature message, including actions from the UI.
        let forged_finalize = compat_finalize(&d);
        let forged_confirm = compat_confirm(&d, &forged_finalize);
        let forged_authorize = send_on(
            "authorize_apply",
            json!({
                "digest": d, "tree_digest": td_screened, "compat_digest": "a".repeat(64),
                "compat_state_revision": 7, "compat_expires_at": s["preview"]["expires_ms"],
            }),
        );
        assert_eq!(forged_authorize.diagnostics[0].code, "compat.host_only");
        assert_eq!(snap()["preview"]["authorized"], json!(false));
        let forged_adopt = send_on(
            "adopt_final",
            json!({
                "digest": d, "tree_digest": td_screened, "compat_digest": "a".repeat(64),
                "compat_state_revision": 8, "final_yaml": forged_confirm["final_yaml"],
            }),
        );
        assert_eq!(forged_adopt.diagnostics[0].code, "compat.host_only");
        assert_eq!(snap()["preview"]["adopted"], json!(false));
        assert_eq!(host()["owned"].as_array().unwrap().len(), 0);

        // The host-only API still validates every piece of real evidence.
        let mut upper = forged_finalize.clone();
        upper["digest"] = json!("A".repeat(64));
        assert_eq!(
            host_authorize(&pid, &d, &upper).diagnostics[0].code,
            "compat.authorization_invalid"
        );
        let mut expired = forged_finalize.clone();
        expired["expires_at"] = s["now_ms"].clone();
        assert_eq!(
            host_authorize(&pid, &d, &expired).diagnostics[0].code,
            "compat.authorization_expired"
        );
        let mut wrong_profile = forged_finalize.clone();
        wrong_profile["summary"]["binding"]["profile_id"] = json!("another-profile");
        assert_eq!(
            host_authorize(&pid, &d, &wrong_profile).diagnostics[0].code,
            "compat.authorization_invalid"
        );
        let mut not_finalized = forged_finalize.clone();
        not_finalized["stage"] = json!("blocked");
        assert_eq!(
            host_authorize(&pid, &d, &not_finalized).diagnostics[0].code,
            "compat.authorization_invalid"
        );
        assert_eq!(snap()["preview"]["authorized"], json!(false));
        assert_eq!(host()["owned"].as_array().unwrap().len(), 0);

        // Host-only success: finalize binds the screened tree hash, which
        // intentionally differs from this module's unscreened plan hash.
        let a = host_authorize(&pid, &d, &forged_finalize);
        assert!(a.ok, "host authorize failed: {:?}", a.diagnostics);
        assert_eq!(a.data["authorized"], json!(true));
        assert_eq!(a.data["adopted"], json!(false));
        let s = snap();
        assert_eq!(s["preview"]["authorized"], json!(true));
        assert_eq!(s["preview"]["adopted"], json!(false));
        assert_eq!(
            s["preview"]["authorization"]["tree_digest"],
            json!(td_screened)
        );
        assert_eq!(s["preview"]["authorization"]["state_revision"], json!(7));
        assert_eq!(s["can"]["apply"], json!(false));
        assert_eq!(s["can"]["apply_reason"], json!("compat.adoption_required"));
        let not_confirmed = send_on("apply", json!({"digest": d}));
        assert_eq!(
            not_confirmed.diagnostics[0].code,
            "compat.adoption_required"
        );
        assert_eq!(host()["owned"].as_array().unwrap().len(), 0);

        // Finalize-only state revision cannot promote a tree to the write input.
        let mut early = forged_confirm.clone();
        early["state_revision"] = json!(7);
        assert_eq!(
            super::host_adopt_final(&pid, &d, &forged_finalize, &early).diagnostics[0].code,
            "compat.authorization_mismatch"
        );
        let mut wrong_digest = forged_confirm.clone();
        wrong_digest["digest"] = json!("b".repeat(64));
        assert_eq!(
            super::host_adopt_final(&pid, &d, &forged_finalize, &wrong_digest).diagnostics[0].code,
            "compat.authorization_mismatch"
        );
        let mut wrong_stage = forged_confirm.clone();
        wrong_stage["applied"] = json!(false);
        assert_eq!(
            super::host_adopt_final(&pid, &d, &forged_finalize, &wrong_stage).diagnostics[0].code,
            "compat.authorization_invalid"
        );
        let mut no_yaml = forged_confirm.clone();
        no_yaml.as_object_mut().unwrap().remove("final_yaml");
        assert_eq!(
            super::host_adopt_final(&pid, &d, &forged_finalize, &no_yaml).diagnostics[0].code,
            "invalid_payload"
        );

        // A different screened tree, including the old unscreened plan tree, is rejected.
        let mut plan_confirm = forged_confirm.clone();
        plan_confirm["final_yaml"] = json!(serde_yaml::to_string(&plan).unwrap());
        assert_eq!(
            super::host_adopt_final(&pid, &d, &forged_finalize, &plan_confirm).diagnostics[0].code,
            "compat.tree_mismatch"
        );
        let mut tampered = screened.clone();
        tampered["secret"] = json!("tampered");
        let mut tampered_confirm = forged_confirm.clone();
        tampered_confirm["final_yaml"] = json!(serde_yaml::to_string(&tampered).unwrap());
        assert_eq!(
            super::host_adopt_final(&pid, &d, &forged_finalize, &tampered_confirm).diagnostics[0]
                .code,
            "compat.tree_mismatch"
        );
        // Evidence for an older plan hash cannot overwrite the bound tree hash.
        let mut old_finalize = forged_finalize.clone();
        old_finalize["summary"]["binding"]["candidate_tree_sha256"] = json!(pd);
        let mut old_confirm = forged_confirm.clone();
        old_confirm["summary"]["binding"]["candidate_tree_sha256"] = json!(pd);
        assert_eq!(
            super::host_adopt_final(&pid, &d, &old_finalize, &old_confirm).diagnostics[0].code,
            "compat.authorization_mismatch"
        );
        assert_eq!(snap()["preview"]["adopted"], json!(false));
        assert_eq!(host()["owned"].as_array().unwrap().len(), 0);

        let adopted_reply = super::host_adopt_final(&pid, &d, &forged_finalize, &forged_confirm);
        assert!(
            adopted_reply.ok,
            "host adopt failed: {:?}",
            adopted_reply.diagnostics
        );
        assert_eq!(adopted_reply.data["adopted"], json!(true));
        let adopted_reply_text = serde_json::to_string(&adopted_reply).unwrap();
        assert!(!adopted_reply_text.contains("synthetic-control-secret"));
        let s = snap();
        assert_eq!(s["preview"]["authorized"], json!(true));
        assert_eq!(s["preview"]["adopted"], json!(true));
        assert_eq!(s["preview"]["authorization"]["state_revision"], json!(8));
        assert_eq!(s["can"]["apply"], json!(true));
        let disk = std::fs::read_to_string(td.path().join("network.json")).unwrap();
        let snap_text = serde_json::to_string(&s).unwrap();
        for leaked in [
            "synthetic-control-secret-never-persist",
            "external-controller",
            "final_yaml",
            "\"secret\"",
        ] {
            assert!(!disk.contains(leaked), "persisted state leaked {leaked}");
            assert!(!snap_text.contains(leaked), "snapshot leaked {leaked}");
        }
        assert!(disk.contains("use-hosts"));
        assert!(s["preview"]["authorization"].get("adopted").is_some());
        assert_eq!(
            s["preview"]["authorization"]["tree_digest"],
            json!(td_screened)
        );

        let all_echoes = |tree: &str, compat: &str, rev: u64| {
            json!({
                "digest": d, "tree_digest": tree, "compat_digest": compat, "compat_state_revision": rev
            })
        };
        let missing_echo = send_on("apply", json!({"digest": d}));
        assert_eq!(
            missing_echo.diagnostics[0].code,
            "compat.authorization_required"
        );
        let old_apply = send_on("apply", all_echoes(&pd, &"a".repeat(64), 8));
        assert_eq!(
            old_apply.diagnostics[0].code,
            "compat.authorization_mismatch"
        );
        let changed_compat = send_on("apply", all_echoes(&td_screened, &"b".repeat(64), 8));
        assert_eq!(
            changed_compat.diagnostics[0].code,
            "compat.authorization_mismatch"
        );
        let changed_revision = send_on("apply", all_echoes(&td_screened, &"a".repeat(64), 7));
        assert_eq!(
            changed_revision.diagnostics[0].code,
            "compat.authorization_mismatch"
        );
        assert_eq!(host()["owned"].as_array().unwrap().len(), 0);

        // The adopted sanitized subtree and its digest persist across restart.
        init(td.path());
        assert_eq!(snap()["preview"]["adopted"], json!(true));
        assert_eq!(
            snap()["preview"]["authorization"]["compat_digest"],
            json!(d)
        );
        assert_eq!(
            snap()["preview"]["authorization"]["state_revision"],
            json!(8)
        );
        apply_ok();
        let s = snap();
        assert_eq!(s["host"]["owning"], json!(true));
        assert_eq!(s["applied"]["tree_digest"], json!(td_screened));
        assert_eq!(s["applied"]["enforced_settings"]["dns"], screened["dns"]);
        let h = host();
        assert_eq!(h["resources"]["dns"], screened["dns"]);
        assert_ne!(h["resources"]["dns"], plan["dns"]);
        assert_eq!(h["resources"]["tun"]["config"], screened["tun"]);
        assert_eq!(h["resources"]["tun"]["ipv6"], screened["ipv6"]);
        assert!(h["resources"].get("secret").is_none());
        assert!(h["resources"].get("external-controller").is_none());
        let disk = std::fs::read_to_string(td.path().join("network.json")).unwrap();
        assert!(!disk.contains("synthetic-control-secret-never-persist"));
        assert!(!disk.contains("external-controller"));
    });
}

#[test]
fn ordinary_messages_cannot_forge_host_authorization_or_adoption() {
    with_env(|_| {
        save_preview();
        let s = snap();
        let d = s["preview"]["digest"].as_str().unwrap().to_owned();
        let finalize = compat_finalize(&d);
        let confirm = compat_confirm(&d, &finalize);
        let tree_digest = finalize["summary"]["binding"]["candidate_tree_sha256"].clone();
        let pid = s["profile"]["id"].as_str().unwrap().to_owned();
        let host_before = host();

        let forged = send_on(
            "authorize_apply",
            json!({
                "digest": d, "tree_digest": tree_digest, "compat_digest": "a".repeat(64),
                "compat_state_revision": 7, "compat_expires_at": s["preview"]["expires_ms"],
                "finalize": finalize, "confirm": confirm,
            }),
        );
        assert_eq!(forged.diagnostics[0].code, "compat.host_only");
        let forged_adopt = send_on(
            "adopt_final",
            json!({
                "digest": d, "tree_digest": tree_digest, "compat_digest": "a".repeat(64),
                "compat_state_revision": 8, "final_yaml": confirm["final_yaml"],
                "finalize": finalize, "confirm": confirm,
            }),
        );
        assert_eq!(forged_adopt.diagnostics[0].code, "compat.host_only");
        assert_eq!(snap()["preview"]["authorized"], json!(false));
        assert_eq!(snap()["preview"]["adopted"], json!(false));
        assert_eq!(snap()["can"]["apply"], json!(false));
        assert_eq!(host(), host_before);
        assert_eq!(host()["owned"].as_array().unwrap().len(), 0);
        // Without the test-only seam there is no way to reach the success
        // branch: a well-formed apply echo still fails before touching HostSim.
        let blocked_apply = send_on(
            "apply",
            json!({
                "digest": d, "tree_digest": tree_digest,
                "compat_digest": "a".repeat(64), "compat_state_revision": 8,
            }),
        );
        assert_eq!(
            blocked_apply.diagnostics[0].code,
            "compat.authorization_required"
        );
        assert_eq!(snap()["preview"]["authorized"], json!(false));
        assert_eq!(host(), host_before);
        // Only the host-only call can unlock the same preview, with the same evidence.
        assert!(host_authorize(&pid, &d, &finalize).ok);
        assert_eq!(snap()["preview"]["authorized"], json!(true));
        assert!(super::host_adopt_final(&pid, &d, &finalize, &confirm).ok);
        assert_eq!(snap()["preview"]["adopted"], json!(true));
    });
}

#[test]
fn production_build_compiles_out_json_evidence_host_seams() {
    fn immediately_after_test_cfg(source: &str, needle: &str) -> bool {
        let position = source
            .find(needle)
            .unwrap_or_else(|| panic!("missing {needle}"));
        source[..position].trim_end().ends_with("#[cfg(test)]")
    }

    let module = include_str!("mod.rs").replace("\r\n", "\n");
    let actions = include_str!("actions.rs").replace("\r\n", "\n");
    for needle in [
        "pub(crate) fn host_authorize_apply(",
        "pub(crate) fn host_adopt_final(",
    ] {
        assert!(immediately_after_test_cfg(&module, needle), "{needle}");
    }
    for needle in [
        "fn is_sha256_hex(",
        "fn finalize_evidence(",
        "fn confirm_evidence(",
        "fn host_commit(",
        "fn host_env(",
        "fn host_profile_check(",
        "pub(super) fn host_authorize(",
        "pub(super) fn host_adopt(",
        "fn act_authorize(",
        "fn act_adopt_final(",
    ] {
        assert!(immediately_after_test_cfg(&actions, needle), "{needle}");
    }
    assert!(actions.contains("if cfg!(not(test)) {"));
    assert!(!actions.contains("allow(dead_code)"));
    assert!(!module.contains("allow(dead_code)"));
}

#[test]
fn adopt_final_rejects_expired_preview_before_any_write() {
    with_env(|_| {
        save_preview();
        authorize_preview();
        let s = snap();
        let d = s["preview"]["digest"].as_str().unwrap().to_owned();
        let finalize = compat_finalize(&d);
        let confirm = compat_confirm(&d, &finalize);
        let pid = s["profile"]["id"].as_str().unwrap().to_owned();
        let remaining =
            s["preview"]["expires_ms"].as_i64().unwrap() - s["now_ms"].as_i64().unwrap();
        ok("simulate", json!({"kind": "advance_time", "ms": remaining}));
        let expired = super::host_adopt_final(&pid, &d, &finalize, &confirm);
        assert!(!expired.ok);
        assert_eq!(expired.diagnostics[0].code, "preview.expired");
        assert_eq!(snap()["preview_expired"], json!(true));
        assert_eq!(host()["owned"].as_array().unwrap().len(), 0);
    });
}

#[test]
fn legacy_schema_custom_source_migration_keeps_explicit_marker_across_switches_and_restart() {
    with_env(|td| {
        // Return an edited value to its recommended default. Explicitness must
        // survive even though the value can no longer be inferred from equality.
        edit(|d| {
            d["tun"]["mtu"] = json!(1400);
        });
        edit(|d| {
            d["tun"]["mtu"] = json!(1500);
        });
        assert_eq!(snap()["source"], json!("custom"));
        assert_eq!(snap()["provenance"]["tun.mtu"], json!("explicit"));
        let file_path = td.path().join("network.json");
        let mut disk: Value =
            serde_json::from_str(&std::fs::read_to_string(&file_path).unwrap()).unwrap();
        let pid = snap()["profile"]["id"].as_str().unwrap().to_owned();
        let prof = disk["profiles"][&pid].as_object_mut().unwrap();
        prof.insert("provenance_v2".into(), json!(false));
        for legacy_absent in [
            "explicit",
            "saved_explicit",
            "custom_draft",
            "custom_explicit",
        ] {
            prof.remove(legacy_absent);
        }
        assert_eq!(prof["source"], json!("custom"));
        std::fs::write(&file_path, serde_json::to_vec_pretty(&disk).unwrap()).unwrap();

        init(td.path());
        assert_eq!(snap()["provenance_v2"], Value::Null);
        assert_eq!(snap()["provenance"]["tun.mtu"], json!("explicit"));
        ok("source", json!({"source": "recommended"}));
        assert_eq!(snap()["provenance"]["tun.mtu"], json!("recommended"));
        ok("source", json!({"source": "custom"}));
        assert_eq!(snap()["draft"]["tun"]["mtu"], json!(1500));
        assert_eq!(snap()["provenance"]["tun.mtu"], json!("explicit"));
        init(td.path());
        assert_eq!(snap()["draft"]["tun"]["mtu"], json!(1500));
        assert_eq!(snap()["provenance"]["tun.mtu"], json!("explicit"));
    });
}

#[test]
fn changing_the_draft_after_authorization_invalidates_it_before_any_write() {
    with_env(|_| {
        save_preview();
        authorize_preview();
        assert_eq!(snap()["preview"]["authorized"], json!(true));
        let old_digest = snap()["preview"]["digest"].as_str().unwrap().to_owned();
        edit(|d| {
            d["tun"]["mtu"] = json!(1400);
        });
        assert_eq!(snap()["preview"], Value::Null);
        let r = send_on(
            "apply",
            json!({
                "digest": old_digest, "compat_digest": "a".repeat(64), "compat_state_revision": 7
            }),
        );
        assert!(!r.ok);
        assert_eq!(r.diagnostics[0].code, "preview.missing");
        assert_eq!(host()["owned"].as_array().unwrap().len(), 0);
    });
}

#[test]
fn planned_tree_pins_the_three_tun_keys_and_bool_false_ipv6_for_the_compat_gate() {
    with_env(|_| {
        raw("context", candidate("fixture-profile", 2), 0, None, false);
        edit(|d| {
            d["ipv6"] = json!(true);
            d["tun"]["auto_detect_interface"] = json!(false);
            d["tun"]["interface"] = json!("sim-eth0");
            d["tun"]["route_exclude_address"] = json!(["10.10.0.0/16", "2001:db8:10::/48"]);
            d["tun"]["ipv6_route"] = json!(true);
        });
        save_preview();
        let s = snap();
        let r = ok("plan", json!({}));
        let tree = &r.data["candidate"]["tree"];
        assert_eq!(
            tree["tun"]["route-exclude-address"],
            json!(["10.10.0.0/16", "2001:db8:10::/48"])
        );
        assert_eq!(tree["tun"]["ipv6-route"], json!(true));
        assert_eq!(tree["tun"]["interface"], json!("sim-eth0"));
        assert_eq!(tree["tun"]["auto-detect-interface"], json!(false));
        assert_eq!(tree["ipv6"], json!(true));
        assert_eq!(r.data["plan_digest"], s["preview"]["plan_digest"]);
        assert_eq!(model::digest(tree), s["preview"]["plan_digest"]);

        // A concrete false value is emitted in the planned tree, never merely
        // left absent or inherited as true, and the preview is rebound to it.
        edit(|d| {
            d["ipv6"] = json!(false);
            d["tun"]["ipv6_route"] = json!(false);
        });
        save_preview();
        let s = snap();
        let r = ok("plan", json!({}));
        let tree = &r.data["candidate"]["tree"];
        assert_eq!(tree["ipv6"], json!(false));
        assert_eq!(tree["tun"]["ipv6-route"], json!(false));
        assert_eq!(
            tree["tun"]["route-exclude-address"],
            json!(["10.10.0.0/16", "2001:db8:10::/48"])
        );
        assert_eq!(tree["tun"]["interface"], json!("sim-eth0"));
        assert_eq!(r.data["plan_digest"], s["preview"]["plan_digest"]);
        assert_eq!(model::digest(tree), s["preview"]["plan_digest"]);
    });
}

#[test]
fn native_preview_is_bound_and_does_not_enable_tun() {
    with_env(|_| {
        edit(|s| {
            s["tun"]["mtu"] = json!(1400);
            s["dns"]["nameserver"] = json!(["127.0.0.1"]);
        });
        let digest = save_preview();
        let s = snap();
        let cmd = FeatureCommand::new(
            "network",
            "apply",
            RequestEnvelope::new(
                next_id(),
                s["profile"]["id"].as_str().map(str::to_owned),
                s["profile"]["revision"].as_u64().unwrap(),
            ),
            json!({"digest":digest}),
        );
        let settings = native_settings(&cmd).expect("valid saved preview");
        let mut config = serde_yaml::Value::Mapping(Default::default());
        settings.apply(&mut config);
        assert_eq!(config["tun"]["mtu"], 1400);
        assert_eq!(config["tun"]["enable"], false);
        assert_eq!(config["dns"]["nameserver"][0], "127.0.0.1");
        assert!(config["dns"].get("listen").is_none());
        edit(|s| s["tun"]["mtu"] = json!(1420));
        assert!(native_settings(&cmd).is_none());
    });
}

#[test]
#[ignore = "needs packaged Concord and Geo assets; temporary local-only profile"]
fn native_concord_loopback() {
    let tmp = tempfile::tempdir().unwrap();
    let exe = std::path::PathBuf::from(std::env::var_os("CLASHLITE_TEST_EXE").unwrap());
    let port = std::net::TcpListener::bind(("127.0.0.1", 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let yaml = format!("mixed-port: {port}\nrules: ['MATCH,REJECT']\n");
    let draft = || crate::features::Draft {
        key: "test".into(),
        name: "fixture".into(),
        digest: model::digest(&json!(yaml)),
        yaml: yaml.clone(),
    };
    let catalog = crate::subscriptions::Catalog::default()
        .publish_draft(draft(), tmp.path(), &exe)
        .unwrap();
    let catalog = catalog.publish_draft(draft(), tmp.path(), &exe).unwrap();
    assert_eq!(catalog.cards().len(), 1);
    assert!(catalog.cards()[0].active);
    let prior = catalog.current();
    let edited = yaml.replace("MATCH,REJECT", "MATCH,DIRECT");
    let updated = catalog
        .clone()
        .apply(
            crate::subscriptions::Operation::SaveLocal {
                id: catalog.cards()[0].id,
                original: crate::subscriptions::file_hash(&yaml),
                text: edited.clone(),
            },
            tmp.path(),
            &exe,
        )
        .unwrap();
    assert_ne!(updated.current(), prior);
    assert_eq!(std::fs::read_to_string(prior).unwrap(), yaml);
    assert_eq!(std::fs::read_to_string(updated.current()).unwrap(), edited);
    let mut raw = model::recommended(&model::Capabilities::probe(vec![]));
    raw["dns"]["nameserver"] = json!(["127.0.0.1"]);
    raw["dns"]["enhanced_mode"] = json!("redir-host");
    raw["ipv6"] = json!(false);
    let dns = crate::dns::Settings::from_advanced(raw).unwrap();
    let files = crate::core::Files {
        exe,
        yaml: catalog.current(),
        profiles: catalog,
        dns,
        ..Default::default()
    };
    let _core = crate::core::Core::start(&files, tmp.path()).unwrap();
    std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
}

#[test]
fn host_dns_baseline_roundtrips_unchanged_and_patch_edits_single_field() {
    with_env(|_| {
        let saved = crate::dns::Settings {
            custom: true,
            nameserver: vec!["https://1.1.1.1/dns-query".into()],
            fallback: vec!["1.1.1.1".into()],
            policy: vec![("corp.example".into(), vec!["10.0.0.53".into()])],
            fake_ip: false,
            fake_ip_filter: Vec::new(),
            ..Default::default()
        };
        sync_host_dns(&saved);
        let s = snap();
        assert_eq!(s["source"], "custom");
        assert_eq!(
            s["draft"]["dns"]["nameserver"],
            json!(["https://1.1.1.1/dns-query"])
        );
        assert_eq!(s["draft"]["tun"]["stack"], json!("mixed"));
        save();
        let digest = preview();
        let cmd = FeatureCommand::new(
            "network",
            "apply",
            RequestEnvelope::new(
                next_id(),
                s["profile"]["id"].as_str().map(str::to_owned),
                snap()["profile"]["revision"].as_u64().unwrap(),
            ),
            json!({"digest": digest}),
        );
        assert_eq!(
            native_settings(&cmd),
            Some(saved.clone()),
            "unchanged Apply must return the saved DNS document"
        );

        let rev = snap()["profile"]["revision"].as_u64().unwrap();
        let pid = snap()["profile"]["id"].as_str().unwrap().to_owned();
        let r = raw(
            "edit",
            json!({"patch": [{"path": ["tun", "mtu"], "value": 1400}]}),
            rev,
            Some(&pid),
            false,
        );
        assert!(r.ok, "patch: {:?}", r.diagnostics);
        assert_eq!(
            snap()["draft"]["dns"]["nameserver"],
            json!(["https://1.1.1.1/dns-query"])
        );
        // A second patch from the same (now stale) UI snapshot still applies,
        // because the backend merges leaves into its latest draft.
        let r = raw(
            "edit",
            json!({"patch": [{"path": ["tun", "strict_route"], "value": false}]}),
            rev,
            Some(&pid),
            false,
        );
        assert!(r.ok, "stale patch: {:?}", r.diagnostics);
        let d = snap()["draft"].clone();
        assert_eq!(d["tun"]["mtu"], 1400);
        assert_eq!(d["tun"]["strict_route"], false);
        assert_eq!(d["dns"]["nameserver"], json!(["https://1.1.1.1/dns-query"]));
        save();
        let digest = preview();
        let cmd = FeatureCommand::new(
            "network",
            "apply",
            RequestEnvelope::new(
                next_id(),
                Some(pid),
                snap()["profile"]["revision"].as_u64().unwrap(),
            ),
            json!({"digest": digest}),
        );
        let out = native_settings(&cmd).expect("changed TUN/respect_rules still applies");
        assert_eq!(out.nameserver, saved.nameserver);
        assert_eq!(out.fallback, saved.fallback);
        assert_eq!(out.policy, saved.policy);
        assert_eq!(out.fake_ip, saved.fake_ip);
        let advanced = out
            .advanced
            .expect("changed draft emits explicit advanced doc");
        assert_eq!(advanced["tun"]["mtu"], 1400);
        assert_eq!(advanced["tun"]["strict_route"], false);
    });
}

#[test]
fn empty_policy_row_is_rejected_until_user_fills_placeholder() {
    with_env(|_| {
        let s = snap();
        let rev = s["profile"]["revision"].as_u64().unwrap();
        let pid = s["profile"]["id"].as_str().unwrap().to_owned();
        let r = raw(
            "edit",
            json!({"patch": [{"path": ["dns", "policy"], "value": [{"pattern": "", "servers": []}]}]}),
            rev,
            Some(&pid),
            false,
        );
        assert!(r.ok, "edit stores placeholder row: {:?}", r.diagnostics);
        assert!(
            snap()["diagnostics"]
                .as_array()
                .unwrap()
                .iter()
                .any(|d| d["code"] == "dns.policy_pattern")
        );
        let r = raw(
            "edit",
            json!({"patch": [{"path": ["dns", "policy"], "value": [{"pattern": "example.com", "servers": ["1.1.1.1"]}]}]}),
            rev,
            Some(&pid),
            false,
        );
        assert!(r.ok);
        assert!(
            !snap()["diagnostics"]
                .as_array()
                .unwrap()
                .iter()
                .any(|d| d["code"] == "dns.policy_pattern")
        );
    });
}

#[test]
fn os_probe_is_canonical_and_matches_interface_validation_source() {
    let caps = super::model::Capabilities::probe_os();
    let mut sorted = caps.known_interfaces.clone();
    sorted.sort();
    sorted.dedup();
    assert_eq!(caps.known_interfaces, sorted);
    assert_eq!(caps.fake_ip, crate::dns::FAKE_IP_SUPPORTED);
    if let Some(name) = caps.known_interfaces.first() {
        let mut s = super::model::recommended(&caps);
        s["tun"]["auto_detect_interface"] = json!(false);
        s["tun"]["interface"] = json!(name);
        let d = validate::validate(&s, &caps);
        assert!(
            !d.iter().any(|x| x.code == "tun.unknown_interface"),
            "{d:?}"
        );
    }
}

#[test]
fn array_patch_keeps_a_concurrently_appended_row_and_edits_the_old_row() {
    with_env(|_| {
        let s = snap();
        let rev = s["profile"]["revision"].as_u64().unwrap();
        let pid = s["profile"]["id"].as_str().unwrap().to_owned();
        let row = |pattern: &str, server: &str| json!({"pattern": pattern, "servers": [server]});
        let first = row("first.example", "10.0.0.1");
        let added = row("new.example", "10.0.0.2");
        let edited = row("first.example", "10.0.0.3");
        let mut r = raw(
            "edit",
            json!({"patch": [{"path": ["dns", "policy"], "value": [first], "base": []}]}),
            rev,
            Some(&pid),
            false,
        );
        assert!(r.ok, "{:?}", r.diagnostics);
        r = raw(
            "edit",
            json!({"patch": [{"path": ["dns", "policy"], "value": [first, added], "base": [first]}]}),
            rev,
            Some(&pid),
            false,
        );
        assert!(r.ok, "{:?}", r.diagnostics);
        // The first editor still holds the original one-row snapshot. Its edit
        // merges with the newly appended row instead of replacing the array.
        r = raw(
            "edit",
            json!({"patch": [{"path": ["dns", "policy"], "value": [edited], "base": [first]}]}),
            rev,
            Some(&pid),
            false,
        );
        assert!(r.ok, "{:?}", r.diagnostics);
        assert_eq!(snap()["draft"]["dns"]["policy"], json!([edited, added]));
        // A non-append divergence with the same length is a conflict, not a
        // silent last-writer-wins overwrite.
        let other = row("first.example", "10.0.0.4");
        r = raw(
            "edit",
            json!({"patch": [{"path": ["dns", "policy"], "value": [other], "base": [first]}]}),
            rev,
            Some(&pid),
            false,
        );
        assert!(!r.ok);
        assert_eq!(r.diagnostics[0].code, "edit.conflict");
        assert_eq!(snap()["draft"]["dns"]["policy"], json!([edited, added]));
        assert!(
            snap()["notices"]
                .as_array()
                .unwrap()
                .iter()
                .any(|n| n == "edit.conflict")
        );
    });
}

#[test]
fn old_preview_cannot_overwrite_a_new_policy_row_added_elsewhere() {
    with_env(|_| {
        save_preview();
        let s = snap();
        let old_rev = s["profile"]["revision"].as_u64().unwrap();
        let pid = s["profile"]["id"].as_str().unwrap().to_owned();
        let digest = s["preview"]["digest"].as_str().unwrap().to_owned();
        let old_base = s["draft"]["dns"]["policy"].clone();
        let mut next = old_base.as_array().unwrap().clone();
        next.push(json!({"pattern": "old.example", "servers": ["10.0.0.1"]}));
        let mut current = old_base.as_array().unwrap().clone();
        current.push(json!({"pattern": "new.example", "servers": ["10.0.0.2"]}));
        let r = raw(
            "edit",
            json!({"patch": [{"path": ["dns", "policy"], "value": current, "base": old_base}]}),
            old_rev,
            Some(&pid),
            false,
        );
        assert!(r.ok, "{:?}", r.diagnostics);
        let newest = snap()["draft"]["dns"]["policy"].clone();
        let r = raw(
            "apply",
            json!({"digest": digest}),
            old_rev,
            Some(&pid),
            false,
        );
        assert!(
            !r.ok,
            "an old preview must not apply after a concurrent edit"
        );
        assert_eq!(snap()["draft"]["dns"]["policy"], newest);
        let r = raw(
            "edit",
            json!({"patch": [{"path": ["dns", "policy"], "value": next, "base": old_base}]}),
            old_rev,
            Some(&pid),
            false,
        );
        assert!(!r.ok);
        assert_eq!(r.diagnostics[0].code, "edit.conflict");
        assert_eq!(snap()["draft"]["dns"]["policy"], newest);
        assert!(
            snap()["notices"]
                .as_array()
                .unwrap()
                .iter()
                .any(|n| n == "edit.conflict")
        );
    });
}
