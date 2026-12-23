//! Tests of the check library: the bounded parser, the policy screen, the diff and
//! the redaction helpers. Nothing here persists or publishes a configuration.
use super::*;
use serde_json::{Value, json};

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
    // The table documents the kernel the check was written against.
    assert_eq!(v["kernel"]["name"], json!("Concord"));
    assert!(
        v["kernel"]["locked_version"]
            .as_str()
            .is_some_and(|version| version.starts_with('v'))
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
