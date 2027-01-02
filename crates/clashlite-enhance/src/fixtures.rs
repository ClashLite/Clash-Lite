use super::{js, merge};
use serde_json::Value;
use std::time::{Duration, Instant};

fn fixture(name: &str) -> Value {
    let text = match name {
        "merge" => include_str!("../../../tests/fixtures/enhance/merge-golden.json"),
        "script" => include_str!("../../../tests/fixtures/enhance/script-golden.json"),
        _ => panic!("unknown fixture"),
    };
    serde_json::from_str(text).expect("golden fixture JSON")
}

#[test]
fn golden_merge_matches_expected_tree() {
    let case = fixture("merge");
    let issues = merge::validate_definition(&case["definition"], 1);
    assert!(issues.is_empty(), "{issues:?}");
    let output = merge::apply(&case["input"], &case["definition"]).expect("merge apply");
    assert_eq!(output, case["expected"]);
}

#[test]
fn direct_yaml_override_prepends_rules_and_merges_fields() {
    let input = serde_json::json!({
        "mode": "rule",
        "rules": ["MATCH,DIRECT"]
    });
    let def = serde_json::json!({
        "prepend-rules": ["DOMAIN-SUFFIX,example.com,DIRECT"],
        "dns": {"enable": true}
    });
    let issues = merge::validate_definition(&def, 1);
    assert!(issues.is_empty(), "{issues:?}");
    let output = merge::apply(&input, &def).expect("direct yaml apply");
    assert_eq!(
        output["rules"],
        serde_json::json!(["DOMAIN-SUFFIX,example.com,DIRECT", "MATCH,DIRECT"])
    );
    assert_eq!(output["dns"]["enable"], serde_json::json!(true));
}

#[test]
fn golden_script_matches_expected_tree() {
    let case = fixture("script");
    let issues = js::validate_definition(&case["definition"], 1);
    assert!(issues.is_empty(), "{issues:?}");
    let output = js::execute(
        case["definition"]["source"].as_str().unwrap(),
        &case["input"],
        Instant::now() + Duration::from_secs(2),
        4 * 1024 * 1024,
        1024 * 1024,
    )
    .expect("script execute");
    assert_eq!(output.value, case["expected"]);
}
