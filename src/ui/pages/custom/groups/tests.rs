use super::*;
use clashlite::proxy::{Node, Snapshot};

fn sample_snapshot() -> Snapshot {
    let mut nodes = std::collections::BTreeMap::new();
    for (name, kind) in [
        ("HK01-Mieru", "Mieru"),
        ("🇭🇰 HK02-Mieru", "Mieru"),
        ("JP01-Mieru", "Mieru"),
        ("SG01-Mieru", "Mieru"),
        ("US01-Trojan", "Trojan"),
        ("AutoSelect", "URLTest"),
        ("DIRECT", "Direct"),
        ("REJECT", "Reject"),
    ] {
        nodes.insert(
            name.to_owned(),
            Node {
                kind: kind.to_owned(),
                udp: true,
                delay: None,
            },
        );
    }
    Snapshot {
        nodes,
        groups: vec![clashlite::proxy::Group {
            name: "AutoSelect".into(),
            kind: "URLTest".into(),
            now: "HK01-Mieru".into(),
            fixed: false,
            members: vec!["HK01-Mieru".into()],
        }],
        ..Default::default()
    }
}

fn sample_lists() -> Lists {
    Lists {
        id: 1,
        version: 0,
        rules: vec![clashlite::routing::Custom {
            kind: "DOMAIN-SUFFIX".into(),
            value: "example.com".into(),
            target: "AsiaBest".into(),
        }],
        rule_sets: Vec::new(),
        groups: vec![
            Group {
                name: "AsiaBest".into(),
                kind: "fallback".into(),
                members: vec!["HK01-Mieru".into(), "SG01-Mieru".into()],
                url: String::new(),
                interval: 300,
            },
            Group {
                name: "Parent".into(),
                kind: "select".into(),
                members: vec!["AsiaBest".into()],
                url: String::new(),
                interval: 300,
            },
        ],
        chains: vec![clashlite::routing::Chain {
            name: "SG-Relay".into(),
            hops: vec!["HK01-Mieru".into(), "SG01-Mieru".into()],
        }],
    }
}

#[test]
fn candidates_classify_dedup_search_and_batch_toggle_preserve_other_members() {
    let snap = sample_snapshot();
    let lists = sample_lists();
    let cands = build_candidates(&snap, &lists, "NewGroup", None);
    assert!(
        cands
            .iter()
            .any(|c| c.name == "HK01-Mieru" && c.kind == MemberKind::Node)
    );
    assert!(
        cands
            .iter()
            .any(|c| c.name == "🇭🇰 HK02-Mieru" && c.display_name == "HK02-Mieru")
    );
    assert!(
        cands
            .iter()
            .any(|c| c.name == "AutoSelect" && c.kind == MemberKind::Group)
    );
    assert!(
        cands
            .iter()
            .any(|c| c.name == "SG-Relay" && c.kind == MemberKind::Chain)
    );
    assert!(
        cands
            .iter()
            .any(|c| c.name == "DIRECT" && c.kind == MemberKind::Builtin)
    );

    // Search by Chinese, English, and ISO code.
    let hk_zh = filter_candidates(&cands, 0, "香港");
    let hk_en = filter_candidates(&cands, 0, "hong kong");
    let hk_code = filter_candidates(&cands, 0, "hk");
    assert_eq!(hk_zh.len(), 2);
    assert_eq!(hk_en.len(), 2);
    assert_eq!(hk_code.len(), 2);

    // Batch select-all only touches filtered results and keeps existing JP01-Mieru.
    let selected = vec!["JP01-Mieru".to_owned()];
    let hk_names: Vec<&str> = hk_code.iter().map(|&i| cands[i].name.as_str()).collect();
    let added = toggle_all_filtered(&selected, &hk_names);
    assert_eq!(added.len(), 3);
    assert_eq!(added[0], "JP01-Mieru");
    let removed = toggle_all_filtered(&added, &hk_names);
    assert_eq!(removed, vec!["JP01-Mieru".to_owned()]);
}

#[test]
fn validation_catches_conflicts_cycles_urls_and_intervals() {
    let snap = sample_snapshot();
    let lists = sample_lists();

    assert_eq!(
        validate_group_draft(
            "   ",
            "select",
            &["HK01-Mieru".into()],
            "",
            "300",
            &lists,
            None,
            &snap
        ),
        Err(GroupValidationError::NameEmpty)
    );
    assert_eq!(
        validate_group_draft(
            "AsiaBest",
            "select",
            &["HK01-Mieru".into()],
            "",
            "300",
            &lists,
            None,
            &snap
        ),
        Err(GroupValidationError::NameConflict)
    );
    assert_eq!(
        validate_group_draft("Ok", "select", &[], "", "300", &lists, None, &snap),
        Err(GroupValidationError::MembersEmpty)
    );
    // Editing AsiaBest and pointing it at Parent creates a cycle (Parent -> AsiaBest -> Parent).
    assert_eq!(
        validate_group_draft(
            "AsiaBest",
            "fallback",
            &["Parent".into()],
            "",
            "300",
            &lists,
            Some(0),
            &snap
        ),
        Err(GroupValidationError::Cycle)
    );
    assert_eq!(
        validate_group_draft(
            "Ok",
            "url-test",
            &["HK01-Mieru".into()],
            "ftp://bad",
            "300",
            &lists,
            None,
            &snap
        ),
        Err(GroupValidationError::UrlInvalid)
    );
    assert_eq!(
        validate_group_draft(
            "Ok",
            "url-test",
            &["HK01-Mieru".into()],
            "",
            "10",
            &lists,
            None,
            &snap
        ),
        Err(GroupValidationError::IntervalInvalid)
    );
    let ok = validate_group_draft(
        " MyGroup ",
        "fallback",
        &["HK01-Mieru".into(), "SG01-Mieru".into()],
        "",
        "300",
        &lists,
        None,
        &snap,
    )
    .expect("valid group");
    assert_eq!(ok.name, "MyGroup");
    assert_eq!(ok.kind, "fallback");
    assert_eq!(ok.members, vec!["HK01-Mieru", "SG01-Mieru"]);
}

#[test]
fn reorder_and_references_work_accurately() {
    let items = vec!["A".to_owned(), "B".to_owned(), "C".to_owned()];
    assert_eq!(
        reorder_selected(&items, 0, 2),
        Some(vec!["B".to_owned(), "C".to_owned(), "A".to_owned()])
    );
    assert_eq!(compute_drag_target(0, 90., 3), 2);
    assert_eq!(
        drag_sibling_offset(
            1,
            DragState {
                from: 0,
                target: 2,
                delta_y: 88.
            }
        ),
        -SELECTED_ROW_H
    );

    let lists = sample_lists();
    let refs = lists.removal("AsiaBest").references;
    assert_eq!(
        refs,
        clashlite::routing::editor::References {
            rules: 1,
            groups: 1,
            chains: 0
        }
    );
}

#[test]
fn empty_state_art_renders_in_light_and_dark() {
    let dark_art = layers_art_drawing(1.0, 0x2186f6, 0x38c99b, true);
    let light_art = layers_art_drawing(1.0, 0x1689fa, 0x11956c, false);
    assert!(!dark_art.ops.is_empty());
    assert!(!light_art.ops.is_empty());
}

#[test]
fn candidates_scale_to_5000_nodes() {
    let mut nodes = std::collections::BTreeMap::new();
    for i in 0..5000usize {
        let prefix = match i % 5 {
            0 => "HK",
            1 => "JP",
            2 => "SG",
            3 => "US",
            _ => "DE",
        };
        nodes.insert(
            format!("{prefix}-{i:04}"),
            Node {
                kind: "Mieru".into(),
                udp: true,
                delay: Some(40),
            },
        );
    }
    let snap = Snapshot {
        nodes,
        ..Default::default()
    };
    let lists = sample_lists();
    let cands = build_candidates(&snap, &lists, "Bench", None);
    assert!(cands.len() >= 5000);
    let hk = filter_candidates(&cands, 1, "香港");
    assert_eq!(hk.len(), 1000);
    let hk_names: Vec<&str> = hk.iter().map(|&idx| cands[idx].name.as_str()).collect();
    let selected = toggle_all_filtered(&["JP-0001".to_owned()], &hk_names);
    assert_eq!(selected.len(), 1001);
    let cleared = toggle_all_filtered(&selected, &hk_names);
    assert_eq!(cleared, vec!["JP-0001".to_owned()]);
}
