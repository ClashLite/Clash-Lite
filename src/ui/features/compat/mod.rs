//! Configuration compatibility workbench panel. Reads only the module snapshot and emits typed intents.
mod view;
use crate::features::compat;
use crate::i18n::{feature_locales::COMPAT, feature_tr};
use nsh_core::prelude::*;
use serde_json::Value;

#[derive(Clone, Copy)]
pub(super) struct Ui {
    pub(super) snap: Signal<Value>,
    pub(super) busy: Signal<bool>,
    pub(super) notice: Signal<String>,
    pub(super) tab: Signal<String>,
    pub(super) cap_search: Signal<String>,
    pub(super) cap_review: Signal<bool>,
    pub(super) yaml: Signal<String>,
    pub(super) api_port: Signal<String>,
    pub(super) allow_lan: Signal<bool>,
    pub(super) ipv6: Signal<bool>,
    pub(super) tun_allowed: Signal<bool>,
    pub(super) secret: Signal<String>,
    pub(super) reserved: Signal<String>,
    pub(super) acknowledged: Signal<String>,
    pub(super) kernel_exe: Signal<String>,
}

#[cfg(test)]
fn lookup(tag: &str, key: &str) -> Option<String> {
    crate::i18n::feature_lookup(COMPAT, tag, key).map(str::to_owned)
}

pub(super) fn l_static(key: &str) -> Option<&'static str> {
    feature_tr(COMPAT, key)
}

pub(super) fn l(key: &str) -> String {
    l_static(key).unwrap_or(key).to_string()
}

pub(super) fn tr_or(prefix: &str, value: &str) -> String {
    let key = format!("{prefix}_{value}");
    l_static(&key).unwrap_or(value).to_string()
}

const REPORT_KEYS: &[&str] = &[
    "schema",
    "module",
    "initialized",
    "platform",
    "revision",
    "state_revision",
    "profile_id",
    "state_persisted_ok",
    "state_error",
    "options",
    "active",
    "pending",
    "last",
    "capabilities",
    "kernel_runtime_verified",
    "baseline_ok",
    "note",
];

/// Redacted report copy: allowlisted top-level snapshot fields only and never any credential-shaped value.
pub(super) fn redacted_report(snap: &Value) -> String {
    let Some(obj) = snap.as_object() else {
        return "{}".to_string();
    };
    let mut out = serde_json::Map::new();
    for key in REPORT_KEYS {
        if let Some(value) = obj.get(*key) {
            if *key == "last" {
                out.insert((*key).to_string(), pick_last(value));
            } else {
                out.insert(
                    (*key).to_string(),
                    crate::features::compat::redact::redact_value(key, value),
                );
            }
        }
    }
    serde_json::to_string_pretty(&Value::Object(out)).unwrap_or_else(|_| "{}".to_string())
}

fn pick_last(last: &Value) -> Value {
    const LAST_KEYS: &[&str] = &[
        "ok",
        "action",
        "stage",
        "code",
        "detail",
        "message",
        "result",
        "summary",
        "counts",
        "capabilities",
        "diagnostics",
        "applied_fields",
        "options",
        "revised_at",
        "expires_at",
        "digest",
        "request_id",
    ];
    let Some(obj) = last.as_object() else {
        return Value::Null;
    };
    let mut out = serde_json::Map::new();
    for key in LAST_KEYS {
        if let Some(value) = obj.get(*key) {
            let clean = crate::features::compat::redact::redact_value(key, value);
            out.insert((*key).to_string(), clean);
        }
    }
    // Engine replies carry report fields under `data`; whitelist that level too so copied
    // reports retain the summary/counts while never copying final config text or arbitrary keys.
    if let Some(data) = obj.get("data").and_then(Value::as_object) {
        const DATA_KEYS: &[&str] = &[
            "stage",
            "summary",
            "counts",
            "needs_confirmation",
            "accepted_unproven",
            "applied_fields",
            "applied",
            "revision",
            "state_revision",
            "expires_at",
            "diff",
            "kernel_verification",
            "diagnostics",
            "blocked",
            "baseline_ok",
        ];
        let mut clean = serde_json::Map::new();
        for key in DATA_KEYS {
            if let Some(value) = data.get(*key) {
                clean.insert(
                    (*key).to_string(),
                    crate::features::compat::redact::redact_value(key, value),
                );
            }
        }
        out.insert("data".to_string(), Value::Object(clean));
    }
    Value::Object(out)
}

pub(crate) fn panel() -> AnyElement {
    let ui = Ui {
        snap: signal(compat::snapshot()),
        busy: signal(false),
        notice: signal(l("status_heading")),
        tab: signal("config".to_string()),
        cap_search: signal(String::new()),
        cap_review: signal(false),
        yaml: signal(crate::session::status().yaml.clone()),
        api_port: signal("7897".to_string()),
        allow_lan: signal(false),
        ipv6: signal(false),
        tun_allowed: signal(false),
        secret: signal(String::new()),
        reserved: signal(String::new()),
        acknowledged: signal(String::new()),
        kernel_exe: signal(String::new()),
    };
    view()
        .child(dynamic(move || view::render(ui)))
        .into_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn locales_are_valid_json_with_matching_keys() {
        assert!(!COMPAT.is_empty());
        for (k, en, zh) in COMPAT.iter() {
            assert!(!en.trim().is_empty(), "empty en {k}");
            assert!(!zh.trim().is_empty(), "missing zh {k}");
        }
    }

    #[test]
    fn report_omits_secret_fields() {
        let snap = json!({"schema":"clashlite.compat.snapshot/1","initialized":true,"options":{"api_port":7897,"control_secret":"SHOULD_NOT_LEAK"},"pending":{"secret":"x"},"last":{"ok":true,"final_yaml":"SHOULD_NOT_LEAK","secret":"SHOULD_NOT_LEAK","control_secret":"SHOULD_NOT_LEAK","summary":{"password":"SHOULD_NOT_LEAK"}},"unrelated":"SHOULD_NOT_LEAK"});
        let report = redacted_report(&snap);
        assert!(!report.contains("SHOULD_NOT_LEAK"), "{report}");
        let parsed: Value = serde_json::from_str(&report).unwrap();
        assert_eq!(parsed["initialized"], json!(true));
        assert!(parsed.get("unrelated").is_none());
        assert_eq!(parsed["last"]["ok"], json!(true));
    }

    #[test]
    fn report_never_contains_secret_bearing_unknown_keys() {
        let snap = json!({"active":{"summary":{"diff":[{"path":"proxies[0].password","before":"<redacted>","after":"<redacted>"}]}}});
        let report = redacted_report(&snap);
        assert!(!report.contains("password\":\""), "{report}");
    }

    #[test]
    fn options_builder_validates_inputs() {
        use super::view::build_options;
        let v = build_options(
            "7897",
            false,
            false,
            false,
            "",
            "9090, 7891",
            "external-controller",
        )
        .unwrap();
        assert_eq!(v["api_port"], json!(7897));
        assert_eq!(v["reserved_ports"], json!([9090, 7891]));
        assert!(v.get("control_secret").is_none());
        assert_eq!(
            build_options("0", false, false, false, "", "", "").unwrap_err(),
            "invalid_options"
        );
        assert_eq!(
            build_options("abc", false, false, false, "", "", "").unwrap_err(),
            "invalid_options"
        );
        assert_eq!(
            build_options("7897", false, false, false, "", "0", "").unwrap_err(),
            "invalid_reserved"
        );
        assert_eq!(
            build_options("7897", false, false, false, "", "x", "").unwrap_err(),
            "invalid_reserved"
        );
        assert_eq!(
            build_options("7897", true, true, true, "s\n", "", "").unwrap_err(),
            "invalid_options"
        );
        assert_eq!(
            build_options("7897", true, true, true, "s", "", &"a".repeat(300)).unwrap_err(),
            "invalid_ack"
        );
        let v = build_options(
            " 7897 ",
            true,
            true,
            true,
            "local-test-secret",
            "",
            "external-controller, external-controller",
        )
        .unwrap();
        assert_eq!(v["control_secret"], json!("local-test-secret"));
        assert_eq!(v["acknowledged"], json!(["external-controller"]));
    }

    #[test]
    fn translations_and_tr_or_fallbacks() {
        assert_eq!(tr_or("decision", "preserve"), l("decision_preserve"));
        assert_eq!(
            lookup("en", "decision_preserve").as_deref(),
            Some("Preserve")
        );
        assert!(lookup("zh-CN", "decision_preserve").is_some_and(|s| s != "Preserve"));
        assert_eq!(
            lookup("en", "title").as_deref(),
            Some("Configuration compatibility")
        );
        assert_eq!(
            lookup("zh-CN", "title").as_deref().map(|s| !s.is_empty()),
            Some(true)
        );
    }

    #[test]
    fn acknowledgement_checklist_comes_from_diagnostics_and_toggles() {
        use view::{ack_candidates, is_ack, toggle_ack};
        let snap = json!({"last":{"data":{
            "diagnostics":[
                {"code":"compat_needs_confirmation","path":"tun.interface"},
                {"code":"compat_needs_confirmation","path":"routing-mark"},
                {"code":"compat_needs_confirmation","path":"tun.interface"},
                {"code":"compat_dropped","path":"ignored"}
            ]
        }}});
        let items = ack_candidates(&snap);
        assert_eq!(items, vec!["tun.interface", "routing-mark"]);
        let one = toggle_ack("", &items[0]);
        assert!(is_ack(&one, "tun.interface"));
        let two = toggle_ack(&one, &items[1]);
        assert!(is_ack(&two, "tun.interface") && is_ack(&two, "routing-mark"));
        let off = toggle_ack(&two, "tun.interface");
        assert!(!is_ack(&off, "tun.interface") && is_ack(&off, "routing-mark"));
    }

    #[test]
    fn copied_report_keeps_last_summary_counts_and_request_but_not_secrets() {
        let snap = json!({
            "initialized": true,
            "capability_table": {"fields":[{"path":"mode"}]},
            "last": {
                "request_id": "r-42", "action": "finalize", "ok": true,
                "data": {
                    "stage": "confirm", "summary": {"counts":{"diff_entries":2}},
                    "counts": {"traces":1}, "needs_confirmation":["tun.interface"],
                    "final_yaml": "SHOULD_NOT_LEAK",
                    "diagnostics":[{"code":"x","message":"safe","password":"SHOULD_NOT_LEAK"}]
                }
            }
        });
        let report = redacted_report(&snap);
        assert!(!report.contains("SHOULD_NOT_LEAK"), "{report}");
        assert!(!report.contains("capability_table"), "{report}");
        let p: Value = serde_json::from_str(&report).unwrap();
        assert_eq!(p["last"]["request_id"], json!("r-42"));
        assert_eq!(
            p["last"]["data"]["summary"]["counts"]["diff_entries"],
            json!(2)
        );
        assert_eq!(
            p["last"]["data"]["needs_confirmation"][0],
            json!("tun.interface")
        );
    }
}
