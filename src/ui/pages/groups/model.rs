use super::*;

pub(in crate::ui) fn node_columns(width: f32) -> usize {
    ((width - 26. + 8.) / 180.).floor().max(1.) as usize
}
// Measured nodes first by delay, then timeouts, then untested. Ties keep profile order.
fn sort_members(members: &mut [&String], nodes: &BTreeMap<String, Node>, by_delay: bool) {
    if by_delay {
        members.sort_by_key(|n| match nodes.get(n.as_str()).and_then(|v| v.delay) {
            Some(t) if t > 0 => (0, t),
            Some(_) => (1, 0),
            None => (2, 0),
        });
    }
}
pub(super) fn group_regions(
    g: &Group,
    nodes: &BTreeMap<String, Node>,
) -> (usize, Vec<(String, usize)>) {
    let mut counts = BTreeMap::<String, usize>::new();
    for name in &g.members {
        let kind = nodes.get(name.as_str()).map(|v| v.kind.as_str());
        if let Some(code) = node_region(name, kind) {
            *counts.entry(code).or_default() += 1;
        }
    }
    let servers: usize = counts.values().sum();
    let mut regions: Vec<_> = counts.into_iter().collect();
    // Most nodes first; names that give no region go last.
    regions.sort_by_key(|(code, n)| (code.is_empty(), std::cmp::Reverse(*n)));
    (servers, regions)
}
pub(super) fn matches_query(name: &str, meta: Option<&Node>, query: &str) -> bool {
    name.to_lowercase().contains(query)
        || meta.is_some_and(|v| v.kind.to_lowercase().contains(query))
}
#[allow(clippy::too_many_arguments)]
pub(super) fn filtered_members<'a>(
    g: &'a Group,
    nodes: &BTreeMap<String, Node>,
    global_q: &str,
    group_q: &str,
    hide: bool,
    favorites: Option<&std::collections::BTreeSet<String>>,
    region: Option<&str>,
    by_delay: bool,
) -> Vec<&'a String> {
    let group_matches_global = global_q.is_empty() || g.name.to_lowercase().contains(global_q);
    let mut members: Vec<_> = g
        .members
        .iter()
        .filter(|n| {
            let meta = nodes.get(n.as_str());
            (group_matches_global || matches_query(n, meta, global_q))
                && (group_q.is_empty() || matches_query(n, meta, group_q))
                && !(hide && meta.and_then(|v| v.delay) == Some(0))
                && favorites.is_none_or(|favs| favs.contains(n.as_str()))
                && region.is_none_or(|r| {
                    node_region(n, meta.map(|v| v.kind.as_str())).as_deref() == Some(r)
                })
        })
        .collect();
    sort_members(&mut members, nodes, by_delay);
    members
}
/// Follows nested proxy groups (e.g. Selector -> URLTest -> leaf node) to surface
/// the active node's latency on the collapsed group header.
pub(super) fn effective_delay(
    g: &Group,
    groups: &[Group],
    nodes: &BTreeMap<String, Node>,
) -> Option<u64> {
    let mut current = g.now.as_str();
    let mut depth = 0;
    while !current.is_empty() && depth < 8 {
        if let Some(delay) = nodes.get(current).and_then(|v| v.delay) {
            return Some(delay);
        }
        let Some(sub) = groups.iter().find(|other| other.name == current) else {
            break;
        };
        if sub.now == current {
            break;
        }
        current = sub.now.as_str();
        depth += 1;
    }
    None
}
pub(super) fn group_kind_label(kind: &str) -> String {
    let gt = &t().groups;
    match kind {
        "Selector" => gt.kind_selector.to_owned(),
        "URLTest" => gt.kind_url_test.to_owned(),
        "Fallback" => gt.kind_fallback.to_owned(),
        "LoadBalance" => gt.kind_load_balance.to_owned(),
        other => other.to_owned(),
    }
}
pub(super) fn format_delay(ms: Option<u64>) -> String {
    match ms {
        None => "—".into(),
        Some(0) => t().probes.timeout.into(),
        Some(v) => format!("{v} ms"),
    }
}

#[test]
fn compact_rows() {
    assert_eq!([520., 750., 1330.].map(node_columns), [2, 4, 7]);
}

#[test]
fn delay_order_puts_timeouts_and_untested_last() {
    let node = |delay| Node {
        delay,
        ..Default::default()
    };
    let nodes: BTreeMap<String, _> = [
        ("a", node(None)),
        ("b", node(Some(0))),
        ("c", node(Some(300))),
        ("D", node(Some(80))),
        ("e", node(Some(300))),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v))
    .collect();
    let names: Vec<String> = ["a", "b", "c", "D", "e"].map(str::to_owned).into();
    let mut members: Vec<&String> = names.iter().collect();
    sort_members(&mut members, &nodes, true);
    assert_eq!(members, ["D", "c", "e", "b", "a"]);
}

#[test]
fn group_filter_and_effective_delay_resolve_nested_groups() {
    let mk = |delay| Node {
        kind: "Shadowsocks".into(),
        udp: true,
        delay,
    };
    let nodes: BTreeMap<String, _> = [
        ("HK-01", mk(Some(120))),
        ("HK-02", mk(Some(0))),
        ("SG-01", mk(Some(45))),
        ("JP-01", mk(Some(80))),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v))
    .collect();
    let auto = Group {
        name: "Auto".into(),
        kind: "URLTest".into(),
        now: "SG-01".into(),
        fixed: false,
        members: ["HK-01", "HK-02", "SG-01", "JP-01"]
            .map(str::to_owned)
            .into(),
    };
    let root = Group {
        name: "HENET".into(),
        kind: "Selector".into(),
        now: "Auto".into(),
        fixed: false,
        members: ["Auto", "HK-01"].map(str::to_owned).into(),
    };
    let all_groups = [root.clone(), auto.clone()];
    assert_eq!(effective_delay(&root, &all_groups, &nodes), Some(45));

    let (servers, regions) = group_regions(&auto, &nodes);
    assert_eq!(servers, 4);
    assert_eq!(regions.len(), 3);
    assert_eq!(regions[0], ("HK".into(), 2));

    let visible = filtered_members(&auto, &nodes, "", "", true, None, None, true);
    assert_eq!(visible, ["SG-01", "JP-01", "HK-01"]);

    let hk_live = filtered_members(&auto, &nodes, "", "", true, None, Some("HK"), false);
    assert_eq!(hk_live, ["HK-01"]);

    let searched = filtered_members(&auto, &nodes, "", "sg", false, None, None, false);
    assert_eq!(searched, ["SG-01"]);
}

#[test]
fn node_columns_boundaries_across_widths() {
    // Each extra column starts at 180*k + 18; just below a step keeps the lower count.
    for (width, expected) in [
        (0., 1),
        (100., 1),
        (197., 1),
        (198., 1),
        (377., 1),
        (377.9, 1),
        (378., 2),
        (520., 2),
        (557., 2),
        (558., 3),
        (640., 3),
        (737., 3),
        (738., 4),
        (750., 4),
        (859., 4),
        (860., 4),
        (917., 4),
        (918., 5),
        (1097., 5),
        (1098., 6),
        (1100., 6),
        (1277., 6),
        (1278., 7),
        (1330., 7),
        (2000., 11),
    ] {
        assert_eq!(node_columns(width), expected, "width {width}");
    }
}

#[test]
fn sort_members_without_delay_keeps_order_and_missing_nodes_sort_last() {
    let mk = |delay| Node {
        delay,
        ..Default::default()
    };
    let nodes: BTreeMap<String, _> = [
        ("timeout", mk(Some(0))),
        ("slow", mk(Some(300))),
        ("fast", mk(Some(10))),
        ("untested", mk(None)),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v))
    .collect();
    let names: Vec<String> = ["slow", "fast", "timeout", "untested"]
        .map(str::to_owned)
        .into();
    let mut members: Vec<&String> = names.iter().collect();
    sort_members(&mut members, &nodes, false);
    assert_eq!(members, names.iter().collect::<Vec<_>>().as_slice());

    // A member absent from the node map counts as untested; equal buckets keep input order.
    let names: Vec<String> = ["missing", "timeout", "slow", "fast", "untested"]
        .map(str::to_owned)
        .into();
    let mut members: Vec<&String> = names.iter().collect();
    sort_members(&mut members, &nodes, true);
    assert_eq!(members, ["fast", "slow", "timeout", "missing", "untested"]);
    sort_members(&mut members, &nodes, true);
    assert_eq!(members, ["fast", "slow", "timeout", "missing", "untested"]);
}

#[test]
fn matches_query_covers_name_kind_and_missing_meta() {
    let meta = Node {
        kind: "Shadowsocks".into(),
        ..Default::default()
    };
    assert!(matches_query("SG-01", Some(&meta), "sg"));
    assert!(matches_query("SG-01", Some(&meta), "shadow"));
    assert!(!matches_query("SG-01", Some(&meta), "vmess"));
    assert!(matches_query("SG-01", None, "sg"));
    assert!(!matches_query("SG-01", None, "shadow"));
    assert!(matches_query("SG-01", None, ""));
}

#[test]
fn filtered_members_combines_region_query_hide_and_favorites() {
    let mk = |kind: &str, delay: Option<u64>| Node {
        kind: kind.into(),
        delay,
        ..Default::default()
    };
    let nodes: BTreeMap<String, _> = [
        ("HK-01", mk("Shadowsocks", Some(120))),
        ("HK-02", mk("Shadowsocks", Some(0))),
        ("SG-01", mk("Shadowsocks", Some(45))),
        ("JP-01", mk("Vmess", Some(80))),
        ("US-01", mk("Shadowsocks", None)),
        ("Premium 01", mk("Shadowsocks", Some(10))),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v))
    .collect();
    let auto = Group {
        name: "Auto".into(),
        kind: "URLTest".into(),
        now: "SG-01".into(),
        fixed: false,
        members: ["HK-01", "HK-02", "SG-01", "JP-01", "US-01", "Premium 01"]
            .map(str::to_owned)
            .into(),
    };
    fn names(v: Vec<&String>) -> Vec<&str> {
        v.iter().map(|s| s.as_str()).collect()
    }

    // Region and hide-timeout intersect: the timed-out HK node drops out only when hiding.
    assert_eq!(
        names(filtered_members(
            &auto,
            &nodes,
            "",
            "",
            true,
            None,
            Some("HK"),
            false
        )),
        ["HK-01"]
    );
    assert_eq!(
        names(filtered_members(
            &auto,
            &nodes,
            "",
            "",
            false,
            None,
            Some("HK"),
            false
        )),
        ["HK-01", "HK-02"]
    );
    // Region intersected with the per-group query.
    assert_eq!(
        names(filtered_members(
            &auto,
            &nodes,
            "",
            "hk-01",
            false,
            None,
            Some("HK"),
            false
        )),
        ["HK-01"]
    );
    assert_eq!(
        names(filtered_members(
            &auto,
            &nodes,
            "",
            "hk-01",
            false,
            None,
            Some("SG"),
            false
        )),
        Vec::<&str>::new()
    );
    // The empty region code matches servers whose name gives no region.
    assert_eq!(
        names(filtered_members(
            &auto,
            &nodes,
            "",
            "",
            false,
            None,
            Some(""),
            false
        )),
        ["Premium 01"]
    );
    // Kind text participates in both the global and per-group queries.
    assert_eq!(
        names(filtered_members(
            &auto, &nodes, "vmess", "", false, None, None, false
        )),
        ["JP-01"]
    );
    assert_eq!(
        names(filtered_members(
            &auto, &nodes, "", "vmess", false, None, None, false
        )),
        ["JP-01"]
    );
    // A global query matching the group name admits every member to the global
    // check, but the per-group query still applies.
    assert_eq!(
        names(filtered_members(
            &auto, &nodes, "aut", "sg", false, None, None, false
        )),
        ["SG-01"]
    );
    assert_eq!(
        names(filtered_members(
            &auto, &nodes, "aut", "", true, None, None, true
        )),
        ["Premium 01", "SG-01", "JP-01", "HK-01", "US-01"]
    );
    // A global query matching neither the group nor any member empties the group.
    assert_eq!(
        names(filtered_members(
            &auto, &nodes, "zz", "", false, None, None, false
        )),
        Vec::<&str>::new()
    );
    // Favorites intersect with the other filters; an empty set admits nothing.
    let favs: std::collections::BTreeSet<String> =
        ["SG-01", "JP-01", "HK-01"].map(str::to_owned).into();
    assert_eq!(
        names(filtered_members(
            &auto,
            &nodes,
            "",
            "",
            true,
            Some(&favs),
            None,
            false
        )),
        ["HK-01", "SG-01", "JP-01"]
    );
    let no_favs = std::collections::BTreeSet::new();
    assert_eq!(
        names(filtered_members(
            &auto,
            &nodes,
            "",
            "",
            false,
            Some(&no_favs),
            None,
            false
        )),
        Vec::<&str>::new()
    );
}

#[test]
fn group_regions_counts_unknown_region_last_and_skips_nested_groups() {
    let mk = |kind: &str| Node {
        kind: kind.into(),
        ..Default::default()
    };
    let nodes: BTreeMap<String, _> = [
        ("HK-01", mk("Shadowsocks")),
        ("HK-02", mk("Shadowsocks")),
        ("JP-01", mk("Shadowsocks")),
        ("SG-01", mk("Shadowsocks")),
        ("Premium 01", mk("Shadowsocks")),
        ("Premium 02", mk("Shadowsocks")),
        ("AutoSub", mk("Selector")),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v))
    .collect();
    let g = Group {
        name: "Auto".into(),
        kind: "URLTest".into(),
        now: String::new(),
        fixed: false,
        members: [
            "HK-01",
            "HK-02",
            "JP-01",
            "SG-01",
            "Premium 01",
            "Premium 02",
            "AutoSub",
            "Ghost",
        ]
        .map(str::to_owned)
        .into(),
    };
    let (servers, regions) = group_regions(&g, &nodes);
    assert_eq!(servers, 6);
    // Counts descend, the empty code stays last even with the joint-highest count,
    // and equal counts keep region-code order.
    assert_eq!(
        regions,
        [
            ("HK".to_owned(), 2),
            ("JP".to_owned(), 1),
            ("SG".to_owned(), 1),
            (String::new(), 2),
        ]
    );
}

#[test]
fn effective_delay_follows_nested_groups_and_stops_at_cycles_and_depth_limit() {
    let node = |delay: Option<u64>| Node {
        kind: "Shadowsocks".into(),
        delay,
        ..Default::default()
    };
    let group = |name: &str, now: &str| Group {
        name: name.into(),
        kind: "Selector".into(),
        now: now.into(),
        fixed: false,
        members: Vec::new(),
    };
    let leaf = group("Leaf", "node-a");
    let mut nodes: BTreeMap<String, _> = [("node-a".to_owned(), node(Some(77)))].into();
    // Three levels of nesting resolve to the leaf delay, and a timeout still surfaces.
    let mid2 = group("Mid2", "Leaf");
    let mid1 = group("Mid1", "Mid2");
    let root = group("Root", "Mid1");
    let chain = [root.clone(), mid1, mid2, leaf.clone()];
    assert_eq!(effective_delay(&root, &chain, &nodes), Some(77));
    nodes.insert("node-a".into(), node(Some(0)));
    assert_eq!(effective_delay(&root, &chain, &nodes), Some(0));
    nodes.insert("node-a".into(), node(None));

    // Self-loop, mutual cycle, unknown target and empty selection all end with no delay.
    let selfish = group("Loop", "Loop");
    assert_eq!(
        effective_delay(&selfish, std::slice::from_ref(&selfish), &nodes),
        None
    );
    let a = group("A", "B");
    let b = group("B", "A");
    assert_eq!(effective_delay(&a, &[a.clone(), b], &nodes), None);
    let ghost = group("Root", "ghost");
    assert_eq!(
        effective_delay(&ghost, std::slice::from_ref(&ghost), &nodes),
        None
    );
    let empty = group("Root", "");
    assert_eq!(
        effective_delay(&empty, std::slice::from_ref(&empty), &nodes),
        None
    );

    // A chain longer than the follow limit reports no delay instead of the leaf value.
    let mut deep: Vec<Group> = (0..10)
        .map(|i| group(&format!("G{i}"), &format!("G{}", i + 1)))
        .collect();
    deep.push(group("G10", "node-a"));
    nodes.insert("node-a".into(), node(Some(42)));
    assert_eq!(effective_delay(&deep[0], &deep, &nodes), None);
    // The same leaf reached within the limit still resolves.
    let short = [group("H0", "H1"), group("H1", "H2"), group("H2", "node-a")];
    assert_eq!(effective_delay(&short[0], &short, &nodes), Some(42));
}

#[test]
fn delay_text_and_group_kind_label_boundaries() {
    assert_eq!(format_delay(None), "—");
    assert_eq!(format_delay(Some(0)), t().probes.timeout);
    assert_ne!(format_delay(Some(0)), "0 ms");
    for (ms, expected) in [
        (1, "1 ms"),
        (999, "999 ms"),
        (1000, "1000 ms"),
        (u64::MAX, "18446744073709551615 ms"),
    ] {
        assert_eq!(format_delay(Some(ms)), expected, "delay {ms}");
    }

    let gt = &t().groups;
    assert_eq!(group_kind_label("Selector"), gt.kind_selector);
    assert_eq!(group_kind_label("URLTest"), gt.kind_url_test);
    assert_eq!(group_kind_label("Fallback"), gt.kind_fallback);
    assert_eq!(group_kind_label("LoadBalance"), gt.kind_load_balance);
    // Unknown kinds, the empty kind and differently-cased names pass through unchanged.
    assert_eq!(group_kind_label("Relay"), "Relay");
    assert_eq!(group_kind_label(""), "");
    assert_eq!(group_kind_label("selector"), "selector");
}
