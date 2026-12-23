use super::{js, merge, nodes};
use serde_json::Value;
use std::time::{Duration, Instant};

fn fixture(name: &str) -> Value {
    let text = match name {
        "merge" => include_str!("../../../tests/fixtures/enhance/merge-golden.json"),
        "nodes" => include_str!("../../../tests/fixtures/enhance/nodes-golden.json"),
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
fn golden_nodes_matches_expected_tree() {
    let case = fixture("nodes");
    let issues = nodes::validate_definition(&case["definition"], 1);
    assert!(issues.is_empty(), "{issues:?}");
    let output = nodes::apply(&case["input"], &case["definition"]).expect("nodes apply");
    assert_eq!(output, case["expected"]);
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
