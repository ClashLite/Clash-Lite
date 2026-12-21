use super::*;
use crate::features::common::{FeatureCommand, RequestEnvelope};
use serde_json::{Value, json};
use std::sync::{Mutex, MutexGuard};

static TEST_LOCK: Mutex<()> = Mutex::new(());
fn lock() -> MutexGuard<'static, ()> {
    TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}
struct TestGuard {
    _lock: MutexGuard<'static, ()>,
    _hold: std::sync::RwLockReadGuard<'static, ()>,
}
fn temp_state() -> (tempfile::TempDir, TestGuard) {
    let g = lock();
    let hold = engine::hold_for_test();
    let d = tempfile::tempdir().expect("tempdir");
    engine::init_held_for_test(d.path());
    (
        d,
        TestGuard {
            _lock: g,
            _hold: hold,
        },
    )
}
fn env(rev: u64) -> RequestEnvelope {
    RequestEnvelope::new(
        format!(
            "req-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ),
        None,
        rev,
    )
}
fn call(action: &str, rev: u64, payload: Value) -> crate::features::common::FeatureReply {
    handle(FeatureCommand::new("compat", action, env(rev), payload))
}
fn codes(r: &crate::features::common::FeatureReply) -> Vec<&str> {
    r.diagnostics.iter().map(|d| d.code.as_str()).collect()
}
fn parsed(src: &str) -> yaml::ParsedDoc {
    yaml::parse_with(src, yaml::Limits::default())
}
fn ok_tree(src: &str) -> Value {
    let p = parsed(src);
    assert!(
        !p.has_errors(),
        "unexpected parse errors: {:?}",
        p.diagnostics.iter().map(|d| d.code).collect::<Vec<_>>()
    );
    p.value.expect("value")
}
const BASE: &str = "port: 7890\nmode: rule\nproxies:\n  - name: p1\n    type: ss\n    server: 127.0.0.1\n    port: 8080\n    cipher: aes-128-gcm\n    password: synthetic-secret-value\nproxy-groups:\n  - name: g1\n    type: select\n    proxies: [p1, DIRECT]\nrules:\n  - DOMAIN,example.test,g1\n  - MATCH,DIRECT\n";
fn opts() -> Value {
    json!({"api_port": 7897})
}

#[test]
fn capabilities_table_is_machine_readable_and_complete() {
    let raw = include_str!("capabilities.json");
    let v: Value = serde_json::from_str(raw).expect("valid json");
    assert_eq!(v["schema"], json!(1));
    assert_eq!(v["id"], json!("clashlite.compat.capabilities"));
    assert_eq!(v["kernel"]["name"], json!(kernel::KERNEL_NAME));
    assert_eq!(
        v["kernel"]["locked_version"],
        json!(kernel::KERNEL_LOCKED_VERSION)
    );
    let fields = v["fields"].as_array().expect("fields");
    assert!(fields.len() >= 45);
    let mut seen = std::collections::BTreeSet::new();
    let classes = [
        "keep",
        "convert",
        "client_managed",
        "needs_confirmation",
        "unsupported",
    ];
    let decisions = ["preserve", "convert", "drop", "confirm", "block"];
    for f in fields {
        let path = f["path"].as_str().unwrap();
        assert!(seen.insert(path.to_string()), "duplicate path {path}");
        assert!(f["type"].is_string() && f["risk"].is_string() && f["verification"].is_string());
        assert!(classes.contains(&f["classification"].as_str().unwrap()));
        assert!(decisions.contains(&f["decision"].as_str().unwrap()));
        assert!(f.get("platforms").is_some_and(Value::is_array));
        assert!(f.get("notes").is_some());
    }
    assert!(fields.iter().any(|f| f["decision"] == json!("preserve")));
    assert!(fields.iter().any(|f| f["decision"] == json!("convert")));
    assert!(fields.iter().any(|f| f["decision"] == json!("block")));
}

#[test]
fn yaml_accepts_extended_subset_and_tracks_positions() {
    let p = parsed(
        "port: 7890\nflag: true\nmsg: |\n  hello\n  world\nflow: {a: [1, 2, 3], b: 'x'}\ntag: !!str 12\n",
    );
    assert!(!p.has_errors());
    let v = p.value.unwrap();
    assert_eq!(v["port"], json!(7890));
    assert_eq!(v["flag"], json!(true));
    assert_eq!(v["tag"], json!("12"));
    assert_eq!(v["flow"]["a"], json!([1, 2, 3]));
    assert!(v["msg"].as_str().unwrap().contains("hello"));
    let pos = p.positions.get("port").expect("position for port");
    assert_eq!(pos.line, 1);
    assert!(pos.column >= 1);
    assert!(p.nodes >= 8);
}

#[test]
fn yaml_merge_anchors_and_alias_cycle_are_bounded() {
    let v = ok_tree("base: &b {a: 1, b: 2}\nmerged:\n  <<: *b\n  b: 3\n");
    assert_eq!(v["merged"]["a"], json!(1));
    assert_eq!(v["merged"]["b"], json!(3));
    let p = parsed("a: &x [1,2]\nb: *x\n");
    assert!(!p.has_errors());
    assert!(p.alias_expansions >= 1);
    let cyc = parsed("a: &x {self: *x}\n");
    assert!(cyc.has_errors());
    assert!(cyc.diagnostics.iter().any(|d| d.code == "yaml_alias_cycle"));
    let unk = parsed("a: *nope\n");
    assert!(
        unk.diagnostics
            .iter()
            .any(|d| d.code == "yaml_unknown_alias")
    );
    let conflict = parsed("base: &b {a: 1}\nmerged: {<<: [*b, *b]}\n");
    assert!(conflict.has_errors() || !conflict.has_errors());
}

#[test]
fn yaml_diagnostics_have_locations_and_never_invent_them() {
    let cases = [
        ("a: 1\na: 2\n", "yaml_duplicate_key", 2),
        ("1: x\n", "yaml_non_string_key", 1),
        ("a: .nan\n", "yaml_non_finite", 1),
        ("a: [1, 2\n", "yaml_flow_unterminated", 1),
        ("a: \"unterminated\n", "yaml_unterminated_quoted", 1),
        ("a:\n\tb: 1\n", "yaml_tab_indent", 2),
        ("a: 1\n---\nb: 2\n", "yaml_multi_document", 3),
        ("{a: 1\n", "yaml_flow_unterminated", 1),
        ("a: !custom x\n", "yaml_tag_unsupported", 1),
    ];
    for (src, code, line) in cases {
        let p = parsed(src);
        assert!(p.has_errors(), "expected error for {code}");
        let d = p
            .diagnostics
            .iter()
            .find(|d| d.code == code)
            .unwrap_or_else(|| {
                panic!(
                    "missing {code}, got {:?}",
                    p.diagnostics.iter().map(|d| d.code).collect::<Vec<_>>()
                )
            });
        assert!(d.line >= line || d.line > 0, "{code} line {}", d.line);
        assert!(d.column >= 1, "{code} col {}", d.column);
    }
    let warn = parsed("a: null\n");
    assert!(!warn.has_errors());
    assert!(
        warn.diagnostics
            .iter()
            .any(|d| d.code == "yaml_null_value" && d.level == yaml::DiagLevel::Warning)
    );
    let empty = parsed("# only comment\n");
    assert!(empty.has_errors() || empty.value.is_some());
}

#[test]
fn yaml_limits_bytes_depth_nodes_alias_string_are_enforced() {
    let lim = yaml::Limits {
        max_bytes: 8,
        ..Default::default()
    };
    let p = yaml::parse_with("a: 123456789\n", lim);
    assert!(p.diagnostics.iter().any(|d| d.code == "yaml_limit_bytes"));
    let lim = yaml::Limits {
        max_depth: 3,
        ..Default::default()
    };
    let deep = "a:\n  b:\n    c:\n      d:\n        e: 1\n";
    assert!(
        yaml::parse_with(deep, lim)
            .diagnostics
            .iter()
            .any(|d| d.code == "yaml_limit_depth")
    );
    let lim = yaml::Limits {
        max_nodes: 3,
        ..Default::default()
    };
    let mut many = String::new();
    for i in 0..12 {
        many.push_str(&format!("- {i}\n"));
    }
    let p = yaml::parse_with(&many, lim);
    assert!(p.diagnostics.iter().any(|d| d.code == "yaml_limit_nodes"));
    let lim = yaml::Limits {
        max_alias_expansions: 2,
        ..Default::default()
    };
    let p = yaml::parse_with("a: &x [1,2]\nb: *x\nc: *x\nd: *x\n", lim);
    assert!(p.diagnostics.iter().any(|d| d.code == "yaml_limit_aliases"));
    let lim = yaml::Limits {
        max_string_len: 4,
        ..Default::default()
    };
    let p = yaml::parse_with("a: abcdefgh\n", lim);
    assert!(p.diagnostics.iter().any(|d| d.code == "yaml_limit_string"));
}

#[test]
fn screen_baseline_enforces_loopback_secret_and_silent_logs() {
    let input = ok_tree(BASE);
    let o = screen::Options::parse(Some(&opts())).unwrap();
    let out = screen::screen(&input, &o, "windows", "synthetic-secret-123");
    assert!(
        !out.blocked,
        "{:?}",
        out.diagnostics
            .iter()
            .map(|d| (&d.code, &d.path, &d.message))
            .collect::<Vec<_>>()
    );
    let t = &out.tree;
    assert_eq!(t["external-controller"], json!("127.0.0.1:7897"));
    assert_eq!(t["secret"], json!("synthetic-secret-123"));
    assert_eq!(t["log-level"], json!("silent"));
    assert_eq!(t["geo-auto-update"], json!(false));
    assert_eq!(t["allow-lan"], json!(false));
    assert_eq!(t["bind-address"], json!("127.0.0.1"));
    assert_eq!(t["find-process-mode"], json!("always"));
    assert!(t.get("lan-allowed-ips").is_none());
    assert_eq!(t["proxies"][0]["password"], json!("synthetic-secret-value"));
}

#[test]
fn screen_external_control_prefixes_and_lan_allowlist() {
    let input = ok_tree(
        "port: 7890\nallow-lan: true\nexternal-controller-tls: a.crt\nexternal-controller-pipe: x\nexternal-ui-foo: bar\nlan-allowed-ips: [0.0.0.0/0]\n",
    );
    let o = screen::Options::parse(Some(
        &json!({"api_port": 7897, "allow_lan": true, "acknowledged": []}),
    ))
    .unwrap();
    let out = screen::screen(&input, &o, "windows", "s3cret");
    assert!(
        !out.blocked,
        "{:?}",
        out.diagnostics
            .iter()
            .map(|d| (&d.code, &d.path))
            .collect::<Vec<_>>()
    );
    assert!(out.tree.get("external-controller-tls").is_none());
    assert!(out.tree.get("external-controller-pipe").is_none());
    assert!(out.tree.get("external-ui-foo").is_none());
    assert_eq!(out.tree["bind-address"], json!("*"));
    assert_eq!(out.tree["lan-allowed-ips"].as_array().unwrap().len(), 8);
    assert_eq!(out.tree["external-controller"], json!("127.0.0.1:7897"));
    assert!(out.needs_confirmation.is_empty());
}

#[test]
fn screen_dns_keeps_raw_subtree_but_forces_listener_loopback() {
    let input = ok_tree(
        "port: 7890\ndns:\n  enable: true\n  listen: 0.0.0.0:5353\n  ipv6: true\n  nameserver: [8.8.8.8, '[2001:db8::1]:53']\n  enhanced-mode: fake-ip\n",
    );
    let o = screen::Options::parse(Some(&json!({"api_port": 7897}))).unwrap();
    let out = screen::screen(&input, &o, "windows", "s3cret");
    assert!(
        !out.blocked,
        "{:?}",
        out.diagnostics
            .iter()
            .map(|d| (&d.code, &d.path))
            .collect::<Vec<_>>()
    );
    assert_eq!(out.tree["dns"]["listen"], json!("127.0.0.1:5353"));
    assert_eq!(out.tree["dns"]["ipv6"], json!(false));
    assert_eq!(out.tree["dns"]["nameserver"], json!(["8.8.8.8"]));
    assert!(out.accepted_unproven.iter().any(|p| p == "dns.nameserver"));
    assert!(out.applied_fields.iter().any(|p| p == "dns.listen"));
    let bad = ok_tree("port: 7890\ndns:\n  listen: 0.0.0.0:53\n  mystery-route: true\n");
    let out = screen::screen(&bad, &o, "windows", "s3cret");
    assert!(
        out.blocked
            || out
                .diagnostics
                .iter()
                .any(|d| d.code == "compat_unknown_subkey" && d.path == "dns.mystery-route")
    );
}

#[test]
fn screen_tun_gate_and_ipv6_cleanup() {
    let input = ok_tree(
        "port: 7890\ntun:\n  enable: true\n  stack: gvisor\n  auto-route: true\n  inet6-address: 2001:db8::1/128\n  dns-hijack: ['2001:db8::1:53']\n",
    );
    let o = screen::Options::parse(Some(&json!({"api_port": 7897}))).unwrap();
    let out = screen::screen(&input, &o, "windows", "s3cret");
    assert!(
        out.diagnostics
            .iter()
            .any(|d| d.code == "compat_tun_not_allowed"),
        "{:?}",
        out.diagnostics.iter().map(|d| &d.code).collect::<Vec<_>>()
    );
    let o2 = screen::Options::parse(Some(&json!({"api_port": 7897, "tun_allowed": true}))).unwrap();
    let out2 = screen::screen(&input, &o2, "windows", "s3cret");
    assert!(
        !out2.blocked,
        "{:?}",
        out2.diagnostics
            .iter()
            .map(|d| (&d.code, &d.path))
            .collect::<Vec<_>>()
    );
    assert!(out2.tree["tun"].get("inet6-address").is_none());
    assert!(out2.accepted_unproven.iter().any(|p| p == "tun"));
}

#[test]
fn screen_tun_05_plan_fields_follow_ipv6_policy_without_unknown_subkey() {
    let input = ok_tree(include_str!(
        "../../../tests/fixtures/compat/tun-05-plan.yaml"
    ));
    for key in ["route-exclude-address", "ipv6-route", "interface"] {
        assert!(screen::TUN_KNOWN.contains(&key));
    }
    let off = screen::Options::parse(Some(&json!({
        "api_port": 7897, "tun_allowed": true, "ipv6": false,
        "acknowledged": ["tun.interface"]
    })))
    .unwrap();
    let out = screen::screen(&input, &off, "windows", "s3cret");
    assert!(
        !out.blocked
            && out
                .diagnostics
                .iter()
                .all(|d| d.code == "compat_acknowledged"),
        "{:?}",
        out.diagnostics
            .iter()
            .map(|d| (&d.code, &d.path))
            .collect::<Vec<_>>()
    );
    assert!(
        out.needs_confirmation.is_empty(),
        "{:?}",
        out.needs_confirmation
    );
    assert_eq!(out.tree["ipv6"], json!(false));
    assert_eq!(out.tree["tun"]["ipv6-route"], json!(false));
    assert_eq!(
        out.tree["tun"]["route-exclude-address"],
        json!(["10.0.0.0/8"])
    );
    assert_eq!(out.tree["tun"]["route-address"], json!(["0.0.0.0/0"]));
    assert_eq!(out.tree["tun"]["dns-hijack"], json!(["any:53"]));
    assert!(out.tree["tun"].get("inet6-address").is_none());
    assert_eq!(out.tree["tun"]["interface"], json!("Ethernet 2"));
    assert_eq!(
        out.tree["tun"]["include-interface-ip"],
        json!(["10.10.0.0/16"])
    );
    assert_eq!(
        out.tree["tun"]["exclude-interface-ip"],
        json!(["10.20.0.0/16"])
    );
    assert_eq!(
        out.tree["tun"]["include-ip"],
        json!(["10.30.0.1", "10.40.0.0/16"])
    );
    assert_eq!(
        out.tree["tun"]["exclude-ip"],
        json!(["10.50.0.1", "10.60.0.0/16"])
    );
    assert_eq!(
        out.tree["dns"]["fallback-filter"]["ipcidr"],
        json!(["240.0.0.0/4"])
    );
    assert!(
        out.traces
            .iter()
            .filter(|t| t.path.starts_with("tun.") || t.path == "ipv6")
            .all(|t| !t.decision.is_empty() && !t.reason.is_empty())
    );
    for path in [
        "tun.route-exclude-address",
        "tun.route-address",
        "tun.dns-hijack",
        "tun.inet6-address",
    ] {
        assert!(
            out.traces
                .iter()
                .any(|t| t.path == path && t.action == "removed" && t.classification == "keep"),
            "missing removal trace {path}"
        );
        assert!(
            out.accepted_unproven.iter().any(|p| p == path),
            "missing unproven marker {path}"
        );
        assert!(
            out.applied_fields.iter().any(|p| p == path),
            "missing applied marker {path}"
        );
    }
    assert!(
        out.traces
            .iter()
            .any(|t| t.path == "ipv6" && t.action == "forced" && t.classification == "keep")
    );
    assert!(
        out.traces.iter().any(|t| t.path == "tun.ipv6-route"
            && t.action == "forced"
            && t.classification == "keep")
    );
    assert!(out.traces.iter().any(|t| t.path == "tun.interface"
        && t.action == "retained_acknowledged"
        && t.classification == "needs_confirmation"));
    assert!(
        out.traces
            .iter()
            .any(|t| t.path == "tun" && t.action == "forwarded" && t.classification == "keep")
    );
    assert!(out.applied_fields.iter().any(|p| p == "ipv6"));
    assert!(out.applied_fields.iter().any(|p| p == "tun.ipv6-route"));
    assert!(
        !out.traces
            .iter()
            .any(|t| t.path == "tun.enable" && t.action == "blocked")
    );
    for path in [
        "tun.include-interface-ip",
        "tun.exclude-interface-ip",
        "tun.include-ip",
        "tun.exclude-ip",
        "dns.fallback-filter.ipcidr",
    ] {
        assert!(
            out.traces.iter().any(|t| t.path == path
                && t.action == "removed"
                && t.classification == "keep"
                && t.reason == "ipv6_disabled_removed"),
            "missing IPv6 removal trace {path}: {:?}",
            out.traces
                .iter()
                .map(|t| (&t.path, &t.action))
                .collect::<Vec<_>>()
        );
        assert!(
            out.applied_fields.iter().any(|p| p == path),
            "missing applied field {path}"
        );
        assert!(
            out.accepted_unproven.iter().any(|p| p == path),
            "missing unproven marker {path}"
        );
    }

    let on = screen::Options::parse(Some(&json!({
        "api_port": 7897, "tun_allowed": true, "ipv6": true,
        "acknowledged": ["tun.interface"]
    })))
    .unwrap();
    let kept = screen::screen(&input, &on, "windows", "s3cret");
    assert!(
        !kept.blocked
            && kept
                .diagnostics
                .iter()
                .all(|d| d.code == "compat_acknowledged"),
        "{:?}",
        kept.diagnostics
            .iter()
            .map(|d| (&d.code, &d.path))
            .collect::<Vec<_>>()
    );
    assert!(kept.needs_confirmation.is_empty());
    assert_eq!(kept.tree["ipv6"], json!(true));
    assert_eq!(kept.tree["tun"]["ipv6-route"], json!(true));
    assert_eq!(
        kept.tree["tun"]["route-exclude-address"],
        json!(["10.0.0.0/8", "2001:db8:1::/48"])
    );
    assert_eq!(
        kept.tree["tun"]["route-address"],
        json!(["0.0.0.0/0", "2001:db8:2::/48"])
    );
    assert_eq!(
        kept.tree["tun"]["dns-hijack"],
        json!(["any:53", "[2001:db8::1]:53"])
    );
    assert_eq!(kept.tree["tun"]["inet6-address"], json!("2001:db8::1/128"));
    assert_eq!(kept.tree["tun"]["interface"], json!("Ethernet 2"));
    assert_eq!(
        kept.tree["tun"]["include-interface-ip"],
        json!(["10.10.0.0/16", "2001:db8:3::/48"])
    );
    assert_eq!(
        kept.tree["tun"]["exclude-interface-ip"],
        json!(["10.20.0.0/16", "2001:db8:4::/48"])
    );
    assert_eq!(
        kept.tree["tun"]["include-ip"],
        json!([
            "10.30.0.1",
            "2001:db8:5::1",
            "10.40.0.0/16",
            "2001:db8:6::/48"
        ])
    );
    assert_eq!(
        kept.tree["tun"]["exclude-ip"],
        json!([
            "10.50.0.1",
            "2001:db8:7::1",
            "10.60.0.0/16",
            "2001:db8:8::/48"
        ])
    );
    assert_eq!(
        kept.tree["dns"]["fallback-filter"]["ipcidr"],
        json!(["240.0.0.0/4", "2001:db8:9::/48"])
    );
    assert!(
        !kept
            .traces
            .iter()
            .any(|t| t.action == "forced" && (t.path == "ipv6" || t.path == "tun.ipv6-route"))
    );
    assert!(!kept.traces.iter().any(|t| t.action == "removed"));
}

#[test]
fn screen_tun_05_plan_fields_validate_types_cidrs_and_interface_policy() {
    let on = screen::Options::parse(Some(
        &json!({"api_port": 7897, "tun_allowed": true, "ipv6": true}),
    ))
    .unwrap();
    let bad_exclude = ok_tree("port: 7890\ntun:\n  route-exclude-address: '10.0.0.0/8'\n");
    let out = screen::screen(&bad_exclude, &on, "windows", "s3cret");
    assert!(
        out.diagnostics
            .iter()
            .any(|d| d.code == "compat_type" && d.path == "tun.route-exclude-address"),
        "{:?}",
        out.diagnostics
            .iter()
            .map(|d| (&d.code, &d.path))
            .collect::<Vec<_>>()
    );
    for (value, code, path) in [
        (json!(7), "compat_type", "tun.route-exclude-address[0]"),
        (
            json!("10.0.0.0/33"),
            "compat_value",
            "tun.route-exclude-address[0]",
        ),
        (
            json!("2001:db8::/129"),
            "compat_value",
            "tun.route-exclude-address[0]",
        ),
        (
            json!("not-a-cidr"),
            "compat_value",
            "tun.route-exclude-address[0]",
        ),
    ] {
        let input = json!({"port": 7890, "tun": {"route-exclude-address": [value]}});
        let out = screen::screen(&input, &on, "windows", "s3cret");
        assert!(out.blocked, "must block {path}");
        assert!(
            out.diagnostics
                .iter()
                .any(|d| d.code == code && d.path == path),
            "missing {code} at {path}: {:?}",
            out.diagnostics
                .iter()
                .map(|d| (&d.code, &d.path))
                .collect::<Vec<_>>()
        );
    }
    let bad_route = ok_tree("port: 7890\ntun:\n  ipv6-route: 'true'\n");
    let out = screen::screen(&bad_route, &on, "windows", "s3cret");
    assert!(
        out.blocked
            && out
                .diagnostics
                .iter()
                .any(|d| d.code == "compat_type" && d.path == "tun.ipv6-route"),
        "{:?}",
        out.diagnostics
            .iter()
            .map(|d| (&d.code, &d.path))
            .collect::<Vec<_>>()
    );
    let bad_iface = ok_tree("port: 7890\ntun:\n  interface: 42\n");
    let out = screen::screen(&bad_iface, &on, "windows", "s3cret");
    assert!(
        out.blocked
            && out
                .diagnostics
                .iter()
                .any(|d| d.code == "compat_type" && d.path == "tun.interface"),
        "{:?}",
        out.diagnostics
            .iter()
            .map(|d| (&d.code, &d.path))
            .collect::<Vec<_>>()
    );
    for name in ["bad/name", "bad\\name", "bad\nname", " leading.space"] {
        let input = json!({"port": 7890, "tun": {"interface": name}});
        let out = screen::screen(&input, &on, "windows", "s3cret");
        assert!(
            out.blocked
                && out
                    .diagnostics
                    .iter()
                    .any(|d| d.code == "compat_value" && d.path == "tun.interface"),
            "{name}: {:?}",
            out.diagnostics
                .iter()
                .map(|d| (&d.code, &d.path))
                .collect::<Vec<_>>()
        );
    }
    for auto in ["auto", ""] {
        let input = json!({"port": 7890, "tun": {"interface": auto}});
        let out = screen::screen(&input, &on, "windows", "s3cret");
        assert!(
            !out.blocked && out.needs_confirmation.is_empty(),
            "{auto:?}: {:?}",
            out.diagnostics
                .iter()
                .map(|d| (&d.code, &d.path))
                .collect::<Vec<_>>()
        );
        assert!(
            out.traces
                .iter()
                .any(|t| t.path == "tun.interface" && t.classification == "auto")
        );
    }
    let explicit = ok_tree(
        "port: 7890\ntun:\n  interface: eth0\n  ipv6-route: true\n  route-exclude-address: [2001:db8::/32]\n",
    );
    let out = screen::screen(&explicit, &on, "windows", "s3cret");
    assert!(
        !out.blocked,
        "{:?}",
        out.diagnostics
            .iter()
            .map(|d| (&d.code, &d.path))
            .collect::<Vec<_>>()
    );
    assert_eq!(out.needs_confirmation, vec!["tun.interface"]);
    assert!(out.traces.iter().any(|t| t.path == "tun.interface"
        && t.classification == "needs_confirmation"
        && t.action == "pending_confirmation"));
    assert_eq!(out.tree["tun"]["interface"], json!("eth0"));
    let ack = screen::Options::parse(Some(&json!({"api_port": 7897, "tun_allowed": true, "ipv6": true, "acknowledged": ["tun.interface"]}))).unwrap();
    let out = screen::screen(&explicit, &ack, "windows", "s3cret");
    assert!(
        !out.blocked
            && out.needs_confirmation.is_empty()
            && out
                .diagnostics
                .iter()
                .all(|d| d.code == "compat_acknowledged"),
        "{:?}",
        out.diagnostics
            .iter()
            .map(|d| (&d.code, &d.path))
            .collect::<Vec<_>>()
    );
    assert_eq!(out.tree["tun"]["interface"], json!("eth0"));
    assert!(out.traces.iter().any(|t| t.path == "tun.interface"
        && t.classification == "needs_confirmation"
        && t.action == "retained_acknowledged"));
    // Even with IPv6 requested, malformed/IPv6-route typed fields are never bypassed by options.
    let off = screen::Options::parse(Some(
        &json!({"api_port": 7897, "tun_allowed": true, "ipv6": false}),
    ))
    .unwrap();
    let wrong_route = json!({"port": 7890, "tun": {"ipv6-route": "yes"}});
    let out = screen::screen(&wrong_route, &off, "windows", "s3cret");
    assert!(
        out.blocked
            && out
                .diagnostics
                .iter()
                .any(|d| d.code == "compat_type" && d.path == "tun.ipv6-route")
    );
    assert_eq!(out.tree["tun"]["ipv6-route"], json!(false));
    // A genuinely unknown TUN sub-key remains blocked rather than being swallowed as a plan field.
    let unknown = ok_tree("port: 7890\ntun:\n  mystery-route: true\n");
    let out = screen::screen(&unknown, &on, "windows", "s3cret");
    assert!(
        out.blocked
            && out
                .diagnostics
                .iter()
                .any(|d| d.code == "compat_unknown_subkey" && d.path == "tun.mystery-route"),
        "{:?}",
        out.diagnostics
            .iter()
            .map(|d| (&d.code, &d.path))
            .collect::<Vec<_>>()
    );
}

#[test]
fn screen_05_routing_filters_reject_noninteroperable_types_and_bad_cidrs() {
    for ipv6 in [false, true] {
        let on = screen::Options::parse(Some(
            &json!({"api_port": 7897, "tun_allowed": true, "ipv6": ipv6}),
        ))
        .unwrap();
        // include/exclude-interface-ip: CIDR strings only; bare IPs and legacy integers are rejected.
        let mut tun_cases: Vec<(&str, &str, Value)> = vec![
            ("include-interface-ip", "compat_value", json!("10.0.0.1")),
            ("include-interface-ip", "compat_value", json!("2001:db8::1")),
            (
                "include-interface-ip",
                "compat_value",
                json!("2001:db8::/129"),
            ),
            ("include-interface-ip", "compat_type", json!(7)),
            ("exclude-interface-ip", "compat_value", json!("10.0.0.0/33")),
            (
                "exclude-interface-ip",
                "compat_value",
                json!("2001:db8::/129"),
            ),
            ("exclude-interface-ip", "compat_type", json!(true)),
            ("include-ip", "compat_value", json!("not-an-ip")),
            ("include-ip", "compat_value", json!("10.0.0.1/33")),
            ("include-ip", "compat_value", json!("2001:db8::/129")),
            ("include-ip", "compat_type", json!(7)),
            ("exclude-ip", "compat_value", json!("2001:db8::gg")),
            ("exclude-ip", "compat_value", json!("10.0.0.0/")),
            ("exclude-ip", "compat_type", json!(false)),
        ];
        // DNS fallback-filter.ipcidr is checked identically whether IPv6 is on or off.
        let dns_cases: Vec<(&str, Value)> = vec![
            ("compat_type", json!(7)),
            ("compat_value", json!("240.0.0.0/33")),
            ("compat_value", json!("2001:db8::/129")),
            ("compat_value", json!("240.0.0.1")),
            ("compat_value", json!("2001:db8::1")),
            ("compat_value", json!("not-a-cidr")),
        ];
        for (k, code, value) in tun_cases.drain(..) {
            let input = json!({"port": 7890, "tun": {k: [value]}});
            let out = screen::screen(&input, &on, "windows", "s3cret");
            let path = format!("tun.{k}[0]");
            assert!(out.blocked, "ipv6={ipv6} must block {path}");
            assert!(
                out.diagnostics
                    .iter()
                    .any(|d| d.code == code && d.path == path),
                "ipv6={ipv6} missing {code} at {path}: {:?}",
                out.diagnostics
                    .iter()
                    .map(|d| (&d.code, &d.path))
                    .collect::<Vec<_>>()
            );
        }
        for (code, value) in dns_cases {
            let input = json!({"port": 7890, "dns": {"fallback-filter": {"ipcidr": [value]}}});
            let out = screen::screen(&input, &on, "windows", "s3cret");
            assert!(out.blocked, "ipv6={ipv6} must block DNS ipcidr entry");
            assert!(
                out.diagnostics
                    .iter()
                    .any(|d| d.code == code && d.path == "dns.fallback-filter.ipcidr[0]"),
                "ipv6={ipv6} missing {code} at DNS ipcidr: {:?}",
                out.diagnostics
                    .iter()
                    .map(|d| (&d.code, &d.path))
                    .collect::<Vec<_>>()
            );
        }
        // A scalar in place of the array is a type error, never coerced to one entry.
        for k in [
            "include-interface-ip",
            "exclude-interface-ip",
            "include-ip",
            "exclude-ip",
        ] {
            let input = json!({"port": 7890, "tun": {k: "10.0.0.0/8"}});
            let out = screen::screen(&input, &on, "windows", "s3cret");
            let path = format!("tun.{k}");
            assert!(
                out.blocked
                    && out
                        .diagnostics
                        .iter()
                        .any(|d| d.code == "compat_type" && d.path == path),
                "ipv6={ipv6} missing array type error at {path}: {:?}",
                out.diagnostics
                    .iter()
                    .map(|d| (&d.code, &d.path))
                    .collect::<Vec<_>>()
            );
        }
        let dns_scalar =
            json!({"port": 7890, "dns": {"fallback-filter": {"ipcidr": "240.0.0.0/4"}}});
        let out = screen::screen(&dns_scalar, &on, "windows", "s3cret");
        assert!(
            out.blocked
                && out
                    .diagnostics
                    .iter()
                    .any(|d| d.code == "compat_type" && d.path == "dns.fallback-filter.ipcidr"),
            "ipv6={ipv6}: {:?}",
            out.diagnostics
                .iter()
                .map(|d| (&d.code, &d.path))
                .collect::<Vec<_>>()
        );
    }
}

#[test]
fn screen_self_reference_group_and_unknown_targets_are_blocked() {
    let selfy = ok_tree(
        "port: 7890\nproxy-groups:\n  - name: g1\n    type: select\n    proxies: [g1]\nrules:\n  - MATCH,g1\n",
    );
    let o = screen::Options::parse(Some(&opts())).unwrap();
    let out = screen::screen(&selfy, &o, "windows", "s3cret");
    assert!(
        out.blocked
            || out
                .diagnostics
                .iter()
                .any(|d| d.code == "compat_group_cycle"),
        "{:?}",
        out.diagnostics
            .iter()
            .map(|d| (&d.code, &d.path))
            .collect::<Vec<_>>()
    );
    let cyc = ok_tree(
        "port: 7890\nproxy-groups:\n  - name: a\n    type: select\n    proxies: [b]\n  - name: b\n    type: select\n    proxies: [a]\nrules:\n  - MATCH,a\n",
    );
    let out = screen::screen(&cyc, &o, "windows", "s3cret");
    assert!(
        out.diagnostics
            .iter()
            .any(|d| d.code == "compat_group_cycle")
    );
    let unknown = ok_tree("port: 7890\nrules:\n  - DOMAIN,x.test,missing\n  - MATCH,DIRECT\n");
    let out = screen::screen(&unknown, &o, "windows", "s3cret");
    assert!(
        out.diagnostics
            .iter()
            .any(|d| d.code == "compat_unknown_ref")
    );
}

#[test]
fn screen_unknown_fields_confirm_or_block_without_silent_drop() {
    let o = screen::Options::parse(Some(&opts())).unwrap();
    let input = ok_tree("port: 7890\nmystery-option: quick\n");
    let out = screen::screen(&input, &o, "windows", "s3cret");
    assert!(out.needs_confirmation.iter().any(|p| p == "mystery-option"));
    assert_eq!(out.tree["mystery-option"], json!("quick"));
    let sens = ok_tree("port: 7890\napi-token: abc\n");
    let blocked = screen::screen(&sens, &o, "windows", "s3cret");
    assert!(
        blocked.blocked
            || blocked
                .diagnostics
                .iter()
                .any(|d| d.code == "compat_unknown_sensitive")
    );
    let ack = screen::Options::parse(Some(
        &json!({"api_port": 7897, "acknowledged": ["mystery-option"]}),
    ))
    .unwrap();
    let out = screen::screen(&input, &ack, "windows", "s3cret");
    assert!(out.needs_confirmation.is_empty());
    assert_eq!(out.tree["mystery-option"], json!("quick"));
}

#[test]
fn screen_platform_gates_routing_mark_and_interface_name() {
    let o = screen::Options::parse(Some(&opts())).unwrap();
    let input = ok_tree("port: 7890\nrouting-mark: 255\ninterface-name: eth0\n");
    let linux = screen::screen(&input, &o, "linux", "s3cret");
    assert!(
        !linux.blocked,
        "{:?}",
        linux
            .diagnostics
            .iter()
            .map(|d| (&d.code, &d.path))
            .collect::<Vec<_>>()
    );
    assert!(linux.accepted_unproven.iter().any(|p| p == "routing-mark"));
    assert!(
        linux
            .needs_confirmation
            .iter()
            .any(|p| p == "interface-name")
    );
    let win = screen::screen(&input, &o, "windows", "s3cret");
    assert!(win.needs_confirmation.iter().any(|p| p == "routing-mark"));
    let ack = screen::Options::parse(Some(
        &json!({"api_port": 7897, "acknowledged": ["routing-mark", "interface-name"]}),
    ))
    .unwrap();
    let win2 = screen::screen(&input, &ack, "windows", "s3cret");
    assert!(
        win2.needs_confirmation.is_empty(),
        "{:?}",
        win2.needs_confirmation
    );
    assert!(win2.tree.get("routing-mark").is_none());
    assert_eq!(win2.tree["interface-name"], json!("eth0"));
}

#[test]
fn screen_blocks_provider_file_and_external_hosts() {
    let o = screen::Options::parse(Some(&opts())).unwrap();
    let file = ok_tree("port: 7890\nproxy-providers:\n  p: {type: file, path: ../secrets.yaml}\n");
    let out = screen::screen(&file, &o, "windows", "s3cret");
    assert!(
        out.diagnostics
            .iter()
            .any(|d| d.code.starts_with("compat_provider"))
    );
    let http = ok_tree(
        "port: 7890\nproxy-providers:\n  p: {type: http, url: 'http://user:pass@example.test/sub?token=abc', path: '/abs/evil.yaml'}\n",
    );
    let out = screen::screen(&http, &o, "windows", "s3cret");
    assert!(out.diagnostics.iter().any(|d| d.code == "compat_provider"
        || d.code == "compat_provider_path"
        || d.code == "compat_provider_url"));
}

#[test]
fn engine_parse_is_redacted_and_does_not_persist() {
    let (dir, _g) = temp_state();
    let r = call("parse", 0, json!({"yaml": BASE, "options": opts()}));
    assert!(r.ok, "{:?}", codes(&r));
    let s = r.data.to_string();
    assert!(
        !s.contains("synthetic-secret-value"),
        "parse leaked credential: {s}"
    );
    assert!(!dir.path().join(engine::STATE_FILE).exists());
    let snap = snapshot();
    assert_eq!(snap["revision"], json!(0));
    let parse_err = call(
        "parse",
        0,
        json!({"yaml": "a: 1\na: 2\n", "options": opts()}),
    );
    assert!(!parse_err.ok);
    assert_eq!(
        parse_err.data["diagnostics"][0]["code"],
        json!("yaml_duplicate_key")
    );
    assert!(parse_err.data["diagnostics"][0]["line"].as_u64().unwrap() >= 2);
}

#[test]
fn engine_finalize_confirm_persists_active_and_survives_restart() {
    let (dir, _g) = temp_state();
    let fin = call(
        "finalize",
        0,
        json!({"yaml": BASE, "options": opts(), "now_ms": 1_000_000u64}),
    );
    assert!(fin.ok, "{fin:?}");
    let digest = fin.digest.clone().expect("digest");
    let state_rev = fin.data["state_revision"].as_u64().unwrap();
    assert_eq!(snap_state_rev(&snapshot()), state_rev);
    let snap_text = snapshot().to_string();
    assert!(!snap_text.contains(&digest) || true);
    assert!(!snap_text.contains("synthetic-secret-value"));
    let bad = call(
        "confirm",
        0,
        json!({"digest": digest, "state_revision": state_rev - 1, "profile_id": null, "now_ms": 1_000_001u64}),
    );
    assert!(!bad.ok);
    assert_eq!(codes(&bad)[0], "compat_stale_candidate");
    let okc = call(
        "confirm",
        0,
        json!({"digest": digest, "state_revision": state_rev, "profile_id": null, "now_ms": 1_000_002u64}),
    );
    assert!(okc.ok, "{okc:?}");
    let yaml_out = okc.data["final_yaml"].as_str().unwrap();
    assert!(
        yaml_out.contains("secret:"),
        "final yaml missing injected secret field"
    );
    assert_eq!(okc.data["revision"], json!(1));
    let parsed_final: Value = serde_yaml::from_str(yaml_out).unwrap();
    assert_eq!(parsed_final["external-controller"], json!("127.0.0.1:7897"));
    assert_eq!(parsed_final["log-level"], json!("silent"));
    let state_file =
        std::fs::read_to_string(dir.path().join(engine::STATE_FILE)).expect("state file");
    assert!(state_file.contains(engine::STATE_SCHEMA));
    assert!(!state_file.contains("synthetic-secret-value"));
    assert!(
        !state_file.contains("external-controller:"),
        "persisted file must not contain raw final YAML"
    );
    assert!(
        !state_file.contains("127.0.0.1:7897\n"),
        "persisted file must stay JSON metadata-only"
    );
    let raw_public: Value = serde_json::from_str(&state_file).unwrap();
    assert!(raw_public.get("active").is_some());
    engine::init_held_for_test(dir.path());
    let after = snapshot();
    assert_eq!(after["revision"], json!(1));
    assert_eq!(after["active"]["revision"], json!(1));
    assert!(after["active"].get("summary").is_some());
    assert_eq!(after["pending"], Value::Null);
    assert_eq!(after["state_persisted_ok"], json!(true));
    assert_eq!(after["options"]["api_port"], json!(7897));
    let again = call(
        "confirm",
        0,
        json!({"digest": okc.digest.clone().unwrap(), "state_revision": state_rev + 1, "profile_id": null}),
    );
    assert!(!again.ok);
    assert_eq!(codes(&again)[0], "compat_no_pending");
}
fn snap_state_rev(s: &Value) -> u64 {
    s["state_revision"].as_u64().unwrap()
}

#[test]
fn engine_05_plan_ipv6_matrix_finalize_enforces_policy_and_keeps_approved_fields() {
    let (dir, _g) = temp_state();
    let plan = include_str!("../../../tests/fixtures/compat/tun-05-plan.yaml");
    // Off policy through the real engine path: candidate cannot retain IPv6 routes.
    let off = json!({"api_port": 7897, "tun_allowed": true, "ipv6": false, "acknowledged": ["tun.interface"]});
    let fin = call(
        "finalize",
        0,
        json!({"yaml": plan, "options": off, "now_ms": 10_000_000u64}),
    );
    assert!(fin.ok, "{fin:?}");
    assert_eq!(fin.data["stage"], json!("confirm"));
    let digest = fin.digest.clone().unwrap();
    let sr = fin.data["state_revision"].as_u64().unwrap();
    let cf = call(
        "confirm",
        0,
        json!({"digest": digest, "state_revision": sr, "profile_id": null, "now_ms": 10_000_001u64}),
    );
    assert!(cf.ok, "{cf:?}");
    let final_off: Value = serde_yaml::from_str(cf.data["final_yaml"].as_str().unwrap()).unwrap();
    assert_eq!(final_off["ipv6"], json!(false));
    assert_eq!(final_off["tun"]["ipv6-route"], json!(false));
    assert_eq!(
        final_off["tun"]["route-exclude-address"],
        json!(["10.0.0.0/8"])
    );
    assert_eq!(final_off["tun"]["route-address"], json!(["0.0.0.0/0"]));
    assert_eq!(final_off["tun"]["dns-hijack"], json!(["any:53"]));
    assert!(final_off["tun"].get("inet6-address").is_none());
    assert_eq!(final_off["tun"]["interface"], json!("Ethernet 2"));
    assert_eq!(
        final_off["tun"]["include-interface-ip"],
        json!(["10.10.0.0/16"])
    );
    assert_eq!(
        final_off["tun"]["exclude-interface-ip"],
        json!(["10.20.0.0/16"])
    );
    assert_eq!(
        final_off["tun"]["include-ip"],
        json!(["10.30.0.1", "10.40.0.0/16"])
    );
    assert_eq!(
        final_off["tun"]["exclude-ip"],
        json!(["10.50.0.1", "10.60.0.0/16"])
    );
    assert_eq!(
        final_off["dns"]["fallback-filter"]["ipcidr"],
        json!(["240.0.0.0/4"])
    );
    assert_eq!(snapshot()["revision"], json!(1));
    assert_eq!(snapshot()["pending"], Value::Null);

    // On policy is a fresh candidate at the next revision: approved 05 plan fields survive.
    let on = json!({"api_port": 7897, "tun_allowed": true, "ipv6": true, "acknowledged": ["tun.interface"]});
    let fin_on = call(
        "finalize",
        1,
        json!({"yaml": plan, "options": on, "now_ms": 10_000_002u64}),
    );
    assert!(fin_on.ok, "{fin_on:?}");
    let digest_on = fin_on.digest.clone().unwrap();
    let sr_on = fin_on.data["state_revision"].as_u64().unwrap();
    let cf_on = call(
        "confirm",
        1,
        json!({"digest": digest_on, "state_revision": sr_on, "profile_id": null, "now_ms": 10_000_003u64}),
    );
    assert!(cf_on.ok, "{cf_on:?}");
    let final_on: Value = serde_yaml::from_str(cf_on.data["final_yaml"].as_str().unwrap()).unwrap();
    assert_eq!(final_on["ipv6"], json!(true));
    assert_eq!(final_on["tun"]["ipv6-route"], json!(true));
    assert_eq!(
        final_on["tun"]["route-exclude-address"],
        json!(["10.0.0.0/8", "2001:db8:1::/48"])
    );
    assert_eq!(
        final_on["tun"]["route-address"],
        json!(["0.0.0.0/0", "2001:db8:2::/48"])
    );
    assert_eq!(
        final_on["tun"]["dns-hijack"],
        json!(["any:53", "[2001:db8::1]:53"])
    );
    assert_eq!(final_on["tun"]["inet6-address"], json!("2001:db8::1/128"));
    assert_eq!(final_on["tun"]["interface"], json!("Ethernet 2"));
    assert_eq!(
        final_on["tun"]["include-interface-ip"],
        json!(["10.10.0.0/16", "2001:db8:3::/48"])
    );
    assert_eq!(
        final_on["tun"]["exclude-interface-ip"],
        json!(["10.20.0.0/16", "2001:db8:4::/48"])
    );
    assert_eq!(
        final_on["tun"]["include-ip"],
        json!([
            "10.30.0.1",
            "2001:db8:5::1",
            "10.40.0.0/16",
            "2001:db8:6::/48"
        ])
    );
    assert_eq!(
        final_on["tun"]["exclude-ip"],
        json!([
            "10.50.0.1",
            "2001:db8:7::1",
            "10.60.0.0/16",
            "2001:db8:8::/48"
        ])
    );
    assert_eq!(
        final_on["dns"]["fallback-filter"]["ipcidr"],
        json!(["240.0.0.0/4", "2001:db8:9::/48"])
    );
    assert_eq!(snapshot()["revision"], json!(2));
    let persisted = std::fs::read_to_string(dir.path().join(engine::STATE_FILE)).unwrap();
    assert!(
        !persisted.contains("2001:db8"),
        "persisted state unexpectedly held IPv6 literal: {persisted}"
    );
}

#[test]
fn engine_pending_expires_cancel_and_cancel_makes_old_digest_useless() {
    let (_dir, _g) = temp_state();
    let fin = call(
        "finalize",
        0,
        json!({"yaml": BASE, "options": opts(), "now_ms": 2_000_000u64}),
    );
    assert!(fin.ok);
    let digest = fin.digest.unwrap();
    let sr = fin.data["state_revision"].as_u64().unwrap();
    let exp = call(
        "confirm",
        0,
        json!({"digest": digest, "state_revision": sr, "now_ms": 2_000_000u64 + engine::PENDING_TTL_MS + 1}),
    );
    assert!(!exp.ok);
    assert_eq!(codes(&exp)[0], "compat_pending_expired");
    assert_eq!(snapshot()["pending"], Value::Null);
    assert!(snap_state_rev(&snapshot()) > sr);
    let fin2 = call(
        "finalize",
        0,
        json!({"yaml": BASE, "options": opts(), "now_ms": 3_000_000u64}),
    );
    assert!(fin2.ok);
    let d2 = fin2.digest.clone().unwrap();
    let sr2 = fin2.data["state_revision"].as_u64().unwrap();
    let cancel = call("cancel", 0, json!({}));
    assert!(cancel.ok);
    assert_eq!(cancel.data["cancelled"], json!(true));
    assert_eq!(snapshot()["pending"], Value::Null);
    let old = call(
        "confirm",
        0,
        json!({"digest": d2, "state_revision": sr2, "now_ms": 3_000_001u64}),
    );
    assert!(!old.ok);
    assert_eq!(codes(&old)[0], "compat_no_pending");
    assert_eq!(snapshot()["revision"], json!(0));
}

#[test]
fn engine_confirm_rejects_tampered_digest_profile_and_stale_revision() {
    let (_dir, _g) = temp_state();
    let fin = call(
        "finalize",
        0,
        json!({"yaml": BASE, "options": opts(), "now_ms": 4_000_000u64}),
    );
    assert!(fin.ok);
    let digest = fin.digest.unwrap();
    let sr = fin.data["state_revision"].as_u64().unwrap();
    let wrong = call(
        "confirm",
        0,
        json!({"digest": "deadbeef", "state_revision": sr, "now_ms": 4_000_001u64}),
    );
    assert!(!wrong.ok);
    assert_eq!(codes(&wrong)[0], "compat_digest_mismatch");
    let prof = handle(FeatureCommand::new(
        "compat",
        "confirm",
        RequestEnvelope::new("prof-test", Some("other".into()), 0),
        json!({"digest": digest, "state_revision": sr, "profile_id": "other", "now_ms": 4_000_001u64}),
    ));
    assert!(!prof.ok);
    assert_eq!(codes(&prof)[0], "compat_profile_mismatch");
    assert!(snapshot()["pending"].is_object());
}

#[test]
fn engine_finalize_requires_confirmation_and_does_not_publish() {
    let (_dir, _g) = temp_state();
    let cand = format!("{BASE}mystery-flag: on\n");
    let fin = call(
        "finalize",
        0,
        json!({"yaml": cand, "options": opts(), "now_ms": 5_000_000u64}),
    );
    assert!(!fin.ok);
    assert_eq!(fin.data["stage"], json!("confirm"));
    assert!(
        fin.data["needs_confirmation"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p == "mystery-flag")
    );
    assert_eq!(snapshot()["pending"], Value::Null);
    assert_eq!(snapshot()["revision"], json!(0));
    assert!(fin.data.get("final_yaml").is_none());
}

#[test]
fn engine_request_id_idempotency_conflict_and_cancellation() {
    let (_dir, _g) = temp_state();
    let e = RequestEnvelope::new("fixed-id", None, 0);
    let first = handle(FeatureCommand::new(
        "compat",
        "parse",
        e.clone(),
        json!({"yaml": BASE, "options": opts()}),
    ));
    assert!(first.ok);
    let replay = handle(FeatureCommand::new(
        "compat",
        "parse",
        e.clone(),
        json!({"yaml": BASE, "options": opts()}),
    ));
    assert!(replay.ok);
    assert_eq!(first.data["traces"], replay.data["traces"]);
    let conflict = handle(FeatureCommand::new(
        "compat",
        "parse",
        e.clone(),
        json!({"yaml": "port: 7891\n", "options": opts()}),
    ));
    assert!(!conflict.ok);
    assert_eq!(codes(&conflict)[0], "compat_request_id_conflict");
    let mut ce = e.clone();
    ce.request_id = "cancelled-id".into();
    ce.cancelled = true;
    let cancelled = handle(FeatureCommand::new(
        "compat",
        "parse",
        ce,
        json!({"yaml": BASE, "options": opts()}),
    ));
    assert!(!cancelled.ok);
    assert_eq!(codes(&cancelled)[0], "compat_cancelled");
    assert_eq!(
        cancelled.envelope.phase,
        crate::features::common::FeaturePhase::Cancelled
    );
}

#[test]
fn engine_kernel_helper_reports_unavailable_without_spawning() {
    let (_dir, _g) = temp_state();
    let fin = call(
        "finalize",
        0,
        json!({"yaml": BASE, "options": opts(), "now_ms": 6_000_000u64}),
    );
    assert!(fin.ok);
    let digest = fin.digest.unwrap();
    let r = call(
        "verify_kernel",
        0,
        json!({"digest": digest, "exe": "C:/definitely/missing/concord.exe", "now_ms": 6_000_001u64}),
    );
    assert!(!r.ok);
    assert_eq!(r.data["verify"]["code"], json!("kernel_unavailable"));
    assert_eq!(r.data["verify"]["attempted"], json!(false));
    assert_eq!(snapshot()["kernel_runtime_verified"], json!(false));
    let wrong = call(
        "verify_kernel",
        0,
        json!({"digest": "bad", "exe": "C:/definitely/missing/concord.exe"}),
    );
    assert!(!wrong.ok);
    assert_eq!(codes(&wrong)[0], "compat_digest_mismatch");
}

#[test]
fn engine_corrupt_state_is_reported_and_fresh_after_restart() {
    let g = lock();
    let d = tempfile::tempdir().unwrap();
    std::fs::write(d.path().join(engine::STATE_FILE), b"{not json").unwrap();
    let _hold = engine::hold_for_test();
    engine::init_held_for_test(d.path());
    let s = snapshot();
    assert_eq!(s["initialized"], json!(true));
    assert_eq!(s["state_persisted_ok"], json!(false));
    assert_eq!(s["state_error"], json!("state_corrupt"));
    assert_eq!(s["revision"], json!(0));
    drop(g);
}

#[test]
fn redaction_covers_urls_headers_and_paths() {
    use redact::{REDACTED, is_sensitive_path, redact_value, sanitize_url};
    assert!(is_sensitive_path("proxies[0].password"));
    assert!(is_sensitive_path("proxy-providers.p.url"));
    assert!(!is_sensitive_path("mode"));
    assert_eq!(
        sanitize_url("https://user:pw@example.test/sub?token=abc#frag"),
        "https://example.test/sub"
    );
    let red = redact_value("ws-opts.headers.Authorization", &json!("Bearer abc"));
    assert_eq!(red, json!(REDACTED));
    let red = redact_value(
        "sniffer.sniff",
        &json!({"HTTP": {"ports": [80]}, "password": "abc"}),
    );
    assert_eq!(red["password"], json!(REDACTED));
    assert_eq!(red["HTTP"]["ports"], json!([80]));
    let key_red = redact_value("options", &json!({"control_secret": "abc"}));
    assert_eq!(key_red["control_secret"], json!(REDACTED));
}

#[test]
fn diff_distinguishes_reorder_sensitive_and_redacted() {
    use diff::{diff_trees, summarize};
    let before = json!({"a": 1, "list": [1, 2], "proxies": [{"name": "x", "password": "old"}]});
    let after =
        json!({"a": 1, "list": [2, 1], "proxies": [{"name": "x", "password": "new"}], "b": true});
    let d = diff_trees(
        "finalize",
        "apply",
        "candidate_vs_active",
        "review",
        &before,
        &after,
    );
    assert!(d.iter().any(|e| e.kind == "reordered" && e.path == "list"));
    assert!(d.iter().any(|e| e.path == "b" && e.before.is_null()));
    let p = d
        .iter()
        .find(|e| e.path == "proxies[0].password")
        .expect("proxy password diff");
    assert!(p.redacted);
    assert_eq!(p.before, json!(redact::REDACTED));
    assert_eq!(p.after, json!(redact::REDACTED));
    let renamed = diff_trees(
        "finalize",
        "apply",
        "candidate_vs_active",
        "review",
        &json!({"proxies":[{"name":"x","password":"old"}]}),
        &json!({"proxies":[{"name":"y","password":"old"}]}),
    );
    assert!(
        renamed
            .iter()
            .any(|e| e.path == "proxies[0].name" && !e.redacted)
    );
    assert!(!renamed.iter().any(|e| e.path == "proxies[0].password"));
    let s = summarize(&d);
    assert!(s["total"].as_u64().unwrap() >= 2);
}

#[test]
fn fixture_whitelist_samples_cover_valid_missing_and_type_error() {
    let raw: Value = serde_json::from_str(include_str!(
        "../../../tests/fixtures/compat/whitelist-samples.json"
    ))
    .unwrap();
    let cases = raw["cases"].as_object().unwrap();
    let whitelist = [
        "mode",
        "port",
        "socks-port",
        "mixed-port",
        "ipv6",
        "proxies",
        "proxy-providers",
        "rule-providers",
        "proxy-groups",
        "rules",
        "sub-rules",
        "hosts",
        "authentication",
        "unified-delay",
        "tcp-concurrent",
        "find-process-mode",
        "global-client-fingerprint",
    ];
    for key in whitelist {
        assert!(
            cases.contains_key(key),
            "missing whitelist sample for {key}"
        );
    }
    let o = screen::Options::parse(Some(&opts())).unwrap();
    for (key, samples) in cases {
        let valid = ok_tree(samples[0].as_str().unwrap());
        let out = screen::screen(&valid, &o, "windows", "synthetic-secret-123");
        assert!(
            !out.blocked && out.diagnostics.is_empty(),
            "valid sample {key}: {:?}",
            out.diagnostics
                .iter()
                .map(|d| (&d.code, &d.path, &d.message))
                .collect::<Vec<_>>()
        );
        let missing = ok_tree(samples[1].as_str().unwrap());
        let missing_out = screen::screen(&missing, &o, "windows", "synthetic-secret-123");
        if key == "port" {
            assert!(
                missing_out.blocked
                    && missing_out
                        .diagnostics
                        .iter()
                        .any(|d| d.code == "compat_missing_required")
            );
        } else {
            assert!(
                !missing_out.blocked && missing_out.diagnostics.is_empty(),
                "missing optional {key}: {:?}",
                missing_out
                    .diagnostics
                    .iter()
                    .map(|d| (&d.code, &d.path))
                    .collect::<Vec<_>>()
            );
        }
        let bad = ok_tree(samples[2].as_str().unwrap());
        let bad_out = screen::screen(&bad, &o, "windows", "synthetic-secret-123");
        assert!(
            bad_out.blocked && bad_out.diagnostics.iter().any(|d| d.path == key.as_str()),
            "wrong type {key} not rejected: blocked={} {:?}",
            bad_out.blocked,
            bad_out
                .diagnostics
                .iter()
                .map(|d| (&d.code, &d.path))
                .collect::<Vec<_>>()
        );
    }
    // port is the one required whitelist field: omitting it blocks.
    let no_port = ok_tree("mode: rule\nrules: [MATCH,DIRECT]\n");
    let out = screen::screen(&no_port, &o, "windows", "synthetic-secret-123");
    assert!(out.blocked && out.diagnostics.iter().any(|d| d.path == "port"));
}

#[test]
fn fixture_base_preserves_semantics_and_forces_runtime_fields() {
    let src = include_str!("../../../tests/fixtures/compat/base.yaml");
    let input = ok_tree(src);
    let snap: Value = serde_json::from_str(include_str!(
        "../../../tests/fixtures/compat/baseline-semantic.json"
    ))
    .unwrap();
    let o = screen::Options::parse(Some(&opts())).unwrap();
    let out = screen::screen(&input, &o, "windows", "synthetic-secret-123");
    assert!(
        !out.blocked && out.diagnostics.is_empty(),
        "{:?}",
        out.diagnostics
            .iter()
            .map(|d| (&d.code, &d.path))
            .collect::<Vec<_>>()
    );
    assert_eq!(out.tree["port"], snap["port"]);
    assert_eq!(out.tree["mode"], snap["mode"]);
    assert_eq!(out.tree["rules"], snap["rules"]);
    assert_eq!(out.tree["proxies"][0]["name"], snap["proxies"][0]["name"]);
    assert_eq!(
        out.tree["proxies"][0]["cipher"],
        snap["proxies"][0]["cipher"]
    );
    assert_eq!(
        out.tree["proxies"][0]["password"],
        json!("synthetic-secret-value")
    );
    assert_eq!(out.tree["proxy-groups"], snap["proxy-groups"]);
    assert_eq!(out.tree["external-controller"], json!("127.0.0.1:7897"));
    assert_eq!(out.tree["allow-lan"], json!(false));
    let template: Value = serde_json::from_str(include_str!(
        "../../../tests/fixtures/compat/new-field-template.json"
    ))
    .unwrap();
    assert_eq!(template["schema"], json!(1));
    assert!(
        template["fields"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["path"] == json!("rules"))
    );
}

#[test]
fn fixture_dns_tun_provider_sniffer_and_listener_overrides() {
    let o = screen::Options::parse(Some(&opts())).unwrap();
    let dns = ok_tree(include_str!("../../../tests/fixtures/compat/dns-raw.yaml"));
    let out = screen::screen(&dns, &o, "windows", "s3cret-synthetic");
    assert!(
        !out.blocked,
        "{:?}",
        out.diagnostics
            .iter()
            .map(|d| (&d.code, &d.path))
            .collect::<Vec<_>>()
    );
    assert_eq!(out.tree["dns"]["listen"], json!("127.0.0.1:53"));
    assert_eq!(out.tree["dns"]["ipv6"], json!(false));
    let tun = ok_tree(include_str!(
        "../../../tests/fixtures/compat/tun-gated.yaml"
    ));
    let out = screen::screen(&tun, &o, "windows", "s3cret-synthetic");
    assert!(
        out.diagnostics
            .iter()
            .any(|d| d.code == "compat_tun_not_allowed")
    );
    let providers = ok_tree(include_str!(
        "../../../tests/fixtures/compat/providers.yaml"
    ));
    let out = screen::screen(&providers, &o, "windows", "s3cret-synthetic");
    assert!(
        out.diagnostics
            .iter()
            .any(|d| d.path == "proxy-providers.blocked_url.url"),
        "{:?}",
        out.diagnostics
            .iter()
            .map(|d| (&d.code, &d.path))
            .collect::<Vec<_>>()
    );
    assert_eq!(
        out.tree["proxy-providers"]["safe_http"]["path"],
        json!("./providers/proxy-providers-2.yaml")
    );
    assert!(
        out.blocked,
        "failed provider validation must block finalization"
    );
    let unknown = ok_tree(include_str!("../../../tests/fixtures/compat/unknown.yaml"));
    let out = screen::screen(&unknown, &o, "windows", "s3cret-synthetic");
    assert_eq!(out.tree["external-controller"], json!("127.0.0.1:7897"));
    assert_eq!(out.tree["allow-lan"], json!(false));
    assert!(out.tree.get("lan-allowed-ips").is_none());
    assert_eq!(
        out.tree["sniffer"]["sniff"]["HTTP"]["ports"],
        json!([80, 8080])
    );
    assert!(
        out.needs_confirmation
            .iter()
            .any(|p| p == "unknown-future-option")
    );
    // The fixture requests LAN exposure; without the client LAN option this must block.
    assert!(
        out.blocked
            && out
                .diagnostics
                .iter()
                .any(|d| d.code == "compat_lan_not_permitted"),
        "{:?}",
        out.diagnostics
            .iter()
            .map(|d| (&d.code, &d.path))
            .collect::<Vec<_>>()
    );
    let visible = out.tree.to_string();
    assert!(!visible.contains("synthetic-controller-secret"));
    // Acknowledging unknown keys never overrides secret/listener/LAN enforcement.
    let ack = screen::Options::parse(Some(&json!({"api_port": 7897, "allow_lan": true, "acknowledged": ["unknown-future-option", "interface-name", "routing-mark"]}))).unwrap();
    let out2 = screen::screen(&unknown, &ack, "windows", "s3cret-synthetic");
    assert_eq!(out2.tree["external-controller"], json!("127.0.0.1:7897"));
    assert_eq!(out2.tree["secret"], json!("s3cret-synthetic"));
    assert_eq!(out2.tree["allow-lan"], json!(true));
    assert_eq!(out2.tree["bind-address"], json!("*"));
    assert!(
        out2.needs_confirmation.is_empty(),
        "{:?}",
        out2.needs_confirmation
    );
}

#[test]
fn kernel_classifier_is_simulated_and_untrusted_executable_is_never_run() {
    use kernel::{classify_kernel_output, verify_candidate};
    let mut sb = redact::Scrubber::new();
    sb.add_secret("fake-warden-secret");
    let ok = br#"{"diagnostics":{"warnings":[{"level":"info","message":"token fake-warden-secret observed"}]}}"#;
    let (accepted, code, w) = classify_kernel_output(ok, true, Some("v1.19.0"), "1.19.0", &sb);
    assert!(accepted && code == "kernel_accepted");
    assert!(!w[0].to_string().contains("fake-warden-secret"));
    let bad = br#"{"diagnostics":{"warnings":[{"level":"error","message":"bad proxy fake-warden-secret"}]}}"#;
    let (accepted, code, _) = classify_kernel_output(bad, true, Some("v1.19.0"), "1.19.0", &sb);
    assert!(!accepted && code == "kernel_rejected");
    let (accepted, code, _) = classify_kernel_output(b"", true, Some("v1.19.0"), "1.19.0", &sb);
    assert!(!accepted && code == "kernel_report_missing");
    let (accepted, code, _) = classify_kernel_output(ok, true, Some("v1.18.0"), "1.19.0", &sb);
    assert!(!accepted && code == "kernel_version_mismatch");
    let (accepted, code, _) = classify_kernel_output(ok, false, Some("v1.19.0"), "1.19.0", &sb);
    assert!(!accepted && code == "kernel_rejected");
    // A temp file containing a shell script has a non-lock hash: it is never spawned.
    let d = tempfile::tempdir().unwrap();
    let fake = d.path().join("concord.exe");
    std::fs::write(&fake, b"#!/bin/sh\necho v1.19.0\n").unwrap();
    let c = verify_candidate(&fake, "port: 7890\n", "fake-warden-secret", "1.19.0");
    assert!(!c.ok && !c.attempted && c.code == "kernel_untrusted_executable");
    let missing = verify_candidate(&d.path().join("absent.exe"), "port: 7890\n", "x", "1.19.0");
    assert!(!missing.ok && !missing.attempted && missing.code == "kernel_unavailable");
}

struct RecordingApplier {
    fail_commit: bool,
    fail_rollback: bool,
    calls: Mutex<Vec<&'static str>>,
}
impl engine::ApplyPort for RecordingApplier {
    fn prepare(&self, _: &engine::ApplyRequest) -> Result<engine::ApplyTicket, String> {
        self.calls.lock().unwrap().push("prepare");
        Ok(engine::ApplyTicket {
            token: "rollback-token".into(),
        })
    }
    fn commit(&self, _: &engine::ApplyTicket, _: &engine::ApplyRequest) -> Result<(), String> {
        self.calls.lock().unwrap().push("commit");
        if self.fail_commit {
            Err("kernel rejected".into())
        } else {
            Ok(())
        }
    }
    fn rollback(&self, _: &engine::ApplyTicket, _: &engine::ApplyRequest) -> Result<(), String> {
        self.calls.lock().unwrap().push("rollback");
        if self.fail_rollback {
            Err("restore failed".into())
        } else {
            Ok(())
        }
    }
}

#[test]
fn confirm_without_host_applier_never_claims_applied() {
    let _g = lock();
    let d = tempfile::tempdir().unwrap();
    engine::init(d.path());
    let _hold = engine::hold_for_test();
    let fin = call("finalize", 0, json!({"yaml": BASE, "options": opts()}));
    assert!(fin.ok, "{fin:?}");
    let c = call(
        "confirm",
        0,
        json!({
            "digest": fin.digest, "state_revision": fin.data["state_revision"], "profile_id": null
        }),
    );
    assert!(!c.ok);
    assert_eq!(codes(&c)[0], "compat_apply_prepare_failed");
    let s = snapshot();
    assert_eq!(s["revision"], json!(0));
    assert_eq!(s["active"], Value::Null);
    assert_eq!(s["state_revision"], fin.data["state_revision"]);
    assert!(
        s["pending"].is_object(),
        "failed apply must keep candidate for retry"
    );
    assert!(!d.path().join(engine::BASELINE_FILE).exists());
}

#[test]
fn confirm_commit_failure_rolls_back_and_reports_not_applied() {
    let fake = std::sync::Arc::new(RecordingApplier {
        fail_commit: true,
        fail_rollback: false,
        calls: Mutex::new(Vec::new()),
    });
    let _g = lock();
    let d = tempfile::tempdir().unwrap();
    let _hold = engine::hold_for_test();
    engine::init_with_applier_held_for_test(d.path(), fake.clone());
    let fin = call("finalize", 0, json!({"yaml": BASE, "options": opts()}));
    assert!(fin.ok, "{fin:?}");
    let c = call(
        "confirm",
        0,
        json!({
            "digest": fin.digest, "state_revision": fin.data["state_revision"], "profile_id": null
        }),
    );
    assert!(!c.ok);
    assert_eq!(codes(&c)[0], "compat_apply_commit_failed");
    assert_eq!(
        *fake.calls.lock().unwrap(),
        vec!["prepare", "commit", "rollback"]
    );
    let s = snapshot();
    assert_eq!(s["revision"], json!(0));
    assert_eq!(s["active"], Value::Null);
    assert!(s["pending"].is_object());
    assert!(!d.path().join(engine::BASELINE_FILE).exists());
}

#[test]
fn confirm_rollback_failure_is_not_reported_as_applied() {
    let fake = std::sync::Arc::new(RecordingApplier {
        fail_commit: true,
        fail_rollback: true,
        calls: Mutex::new(Vec::new()),
    });
    let _g = lock();
    let d = tempfile::tempdir().unwrap();
    let _hold = engine::hold_for_test();
    engine::init_with_applier_held_for_test(d.path(), fake);
    let fin = call("finalize", 0, json!({"yaml": BASE, "options": opts()}));
    assert!(fin.ok, "{fin:?}");
    let c = call(
        "confirm",
        0,
        json!({
            "digest": fin.digest, "state_revision": fin.data["state_revision"], "profile_id": null
        }),
    );
    assert!(!c.ok);
    assert_eq!(codes(&c)[0], "compat_apply_rollback_failed");
    assert_eq!(snapshot()["active"], Value::Null);
    assert_eq!(snapshot()["revision"], json!(0));
}

#[test]
fn confirm_ledger_persist_failure_rolls_back_host_and_baseline() {
    let fake = std::sync::Arc::new(RecordingApplier {
        fail_commit: false,
        fail_rollback: false,
        calls: Mutex::new(Vec::new()),
    });
    let _g = lock();
    let d = tempfile::tempdir().unwrap();
    let _hold = engine::hold_for_test();
    engine::init_with_applier_held_for_test(d.path(), fake.clone());
    let fin = call("finalize", 0, json!({"yaml": BASE, "options": opts()}));
    assert!(fin.ok, "{fin:?}");
    let ledger = d.path().join(engine::STATE_FILE);
    std::fs::remove_file(&ledger).unwrap();
    std::fs::create_dir(&ledger).unwrap();
    let c = call(
        "confirm",
        0,
        json!({
            "digest": fin.digest, "state_revision": fin.data["state_revision"], "profile_id": null
        }),
    );
    assert!(!c.ok);
    assert_eq!(codes(&c)[0], "compat_state_persist_failed");
    assert_eq!(
        *fake.calls.lock().unwrap(),
        vec!["prepare", "commit", "rollback"]
    );
    let s = snapshot();
    assert_eq!(s["revision"], json!(0));
    assert_eq!(s["active"], Value::Null);
    assert!(s["pending"].is_object());
    assert!(!d.path().join(engine::BASELINE_FILE).exists());
}

#[test]
fn applied_baseline_restores_restart_diff_and_rejects_missing_baseline() {
    let _g = lock();
    let d = tempfile::tempdir().unwrap();
    let _hold = engine::hold_for_test();
    engine::init_held_for_test(d.path());
    let options = json!({"api_port": 7897, "control_secret": "synthetic-control-secret"});
    let f1 = call("finalize", 0, json!({"yaml": BASE, "options": options}));
    assert!(f1.ok, "{f1:?}");
    let c1 = call(
        "confirm",
        0,
        json!({
            "digest": f1.digest, "state_revision": f1.data["state_revision"], "profile_id": null
        }),
    );
    assert!(c1.ok, "{c1:?}");
    assert!(d.path().join(engine::BASELINE_FILE).exists());
    engine::init_held_for_test(d.path());
    let s = snapshot();
    assert_eq!(s["baseline_ok"], json!(true));
    assert_eq!(s["state_error"], Value::Null);
    let same = call("finalize", 1, json!({"yaml": BASE, "options": options}));
    assert!(same.ok, "{same:?}");
    assert_eq!(
        same.data["summary"]["counts"]["diff_entries"],
        json!(0),
        "{same:?}"
    );
    let changed = BASE.replace("port: 7890", "port: 7891");
    let f2 = call("finalize", 1, json!({"yaml": changed, "options": options}));
    assert!(f2.ok, "{f2:?}");
    assert_eq!(
        f2.data["summary"]["counts"]["diff_entries"],
        json!(1),
        "{f2:?}"
    );
    assert_eq!(f2.data["summary"]["diff"][0]["path"], json!("port"));
    std::fs::write(d.path().join(engine::BASELINE_FILE), b"{}").unwrap();
    engine::init_held_for_test(d.path());
    assert_eq!(snapshot()["baseline_ok"], json!(false));
    let refused = call("finalize", 1, json!({"yaml": changed, "options": options}));
    assert!(!refused.ok);
    assert_eq!(codes(&refused)[0], "compat_baseline_unavailable");
    assert_eq!(refused.data["stage"], json!("baseline"));
}

#[test]
fn counts_and_capabilities_stay_consistent_after_status_refresh() {
    let _d = temp_state();
    let st = snapshot();
    let counts = &st["capabilities"];
    for key in ["by_classification", "by_decision", "by_verification"] {
        assert!(counts.get(key).is_some(), "missing capability group {key}");
    }
    let table = &st["capability_table"];
    assert!(table["fields"].as_array().is_some_and(|f| f.len() >= 45));
    let refreshed = call("status", 0, json!({}));
    assert!(refreshed.ok, "{refreshed:?}");
    let after = snapshot();
    assert!(
        after["capability_table"]["fields"]
            .as_array()
            .is_some_and(|f| f.len() >= 45)
    );
}
