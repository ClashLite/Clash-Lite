use super::*;
use std::borrow::Cow;

pub(in crate::ui) fn node_columns(width: f32) -> usize {
    ((width - 26. + 8.) / 180.).floor().max(1.) as usize
}

/// Number of collapsed node rows that fit inside the viewport without vertical scrolling.
/// Reserving chrome (scroll padding, keycaps, toolbar, region bar, expand button, footer)
/// keeps the default view on one page until the user expands all nodes.
pub(in crate::ui) fn node_rows(body_height: f32) -> usize {
    const CHROME: f32 = 292.;
    const ROW_PITCH: f32 = 70.;
    ((body_height - CHROME + 8.) / ROW_PITCH).floor().max(2.) as usize
}
// Measured nodes first by delay, then timeouts, then untested. Ties keep profile order.
fn sort_members(members: &mut [&String], nodes: &BTreeMap<String, Node>, by_delay: bool) {
    if by_delay {
        // Cached keys: one map lookup per member instead of one per comparison.
        // sort_by_cached_key is stable, so equal keys keep profile order.
        members.sort_by_cached_key(|n| match nodes.get(n.as_str()).and_then(|v| v.delay) {
            Some(t) if t > 0 => (0, t),
            Some(_) => (1, 0),
            None => (2, 0),
        });
    }
}

/// Lowercase a query once for a whole member scan; borrows when it is already
/// lowercase ASCII (the shape callers pass after trimming) instead of allocating.
fn lower_query(query: &str) -> Cow<'_, str> {
    if query.is_ascii() && !query.bytes().any(|b| b.is_ascii_uppercase()) {
        Cow::Borrowed(query)
    } else if query.is_ascii() {
        Cow::Owned(query.to_ascii_lowercase())
    } else {
        Cow::Owned(query.to_lowercase())
    }
}

/// Case-insensitive substring test for an already-lowercased needle. ASCII text
/// matches byte-wise with no allocation; anything else falls back to a Unicode
/// lowercase of the haystack only (the needle is reused across members).
fn contains_lowered(haystack: &str, needle_lower: &str) -> bool {
    if needle_lower.is_empty() {
        return true;
    }
    if haystack.is_ascii() && needle_lower.is_ascii() {
        let h = haystack.as_bytes();
        let n = needle_lower.as_bytes();
        n.len() <= h.len()
            && h.windows(n.len())
                .any(|w| w.iter().zip(n).all(|(a, b)| a.eq_ignore_ascii_case(b)))
    } else {
        haystack.to_lowercase().contains(needle_lower)
    }
}

pub(super) fn matches_query_lowered(name: &str, meta: Option<&Node>, needle_lower: &str) -> bool {
    contains_lowered(name, needle_lower)
        || meta.is_some_and(|v| contains_lowered(&v.kind, needle_lower))
}
pub(super) fn group_regions(
    g: &Group,
    nodes: &BTreeMap<String, Node>,
) -> (usize, Vec<(String, usize)>) {
    let mut counts = HashMap::<Cow<'static, str>, usize>::with_capacity(g.members.len().min(64));
    for name in &g.members {
        let kind = nodes.get(name.as_str()).map(|v| v.kind.as_str());
        if let Some(code) = clashlite::regions::node_region_cow(name, kind) {
            *counts.entry(code).or_default() += 1;
        }
    }
    let servers: usize = counts.values().sum();
    let mut regions: Vec<(String, usize)> = Vec::with_capacity(counts.len());
    regions.extend(
        counts
            .into_iter()
            .map(|(code, count)| (code.into_owned(), count)),
    );
    // Most nodes first; names that give no region go last. Equal counts keep
    // region-code order, matching the previous BTreeMap ordering.
    regions.sort_by(|a, b| {
        a.0.is_empty()
            .cmp(&b.0.is_empty())
            .then_with(|| b.1.cmp(&a.1))
            .then_with(|| a.0.cmp(&b.0))
    });
    (servers, regions)
}
#[cfg(test)]
pub(super) fn matches_query(name: &str, meta: Option<&Node>, query: &str) -> bool {
    // ASCII queries match without allocating; non-ASCII queries are lowercased
    // once here (loop callers use lower_query + matches_query_lowered instead).
    if query.is_ascii() && name.is_ascii() && meta.is_none_or(|v| v.kind.is_ascii()) {
        return matches_query_lowered(name, meta, query);
    }
    let lowered = lower_query(query);
    matches_query_lowered(name, meta, &lowered)
}
/// Pre-lowercased search text for one node: exactly the strings
/// [`matches_query_lowered`] tests (name and kind), lowercased once when the
/// index is built instead of once per member per keystroke.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct NodeSearchText {
    pub(super) name_lower: String,
    pub(super) kind_lower: String,
}

/// Cache of lowercased search texts keyed by the snapshot they were built
/// from, aligned position-for-position with one group's members (each
/// board owns a fixed group, like `RegionsCache` in the parent module).
/// Only a [`std::sync::Weak`] is kept, so an old snapshot is never pinned
/// in memory between searches: the next snapshot rebuilds the texts on
/// first use. Alignment means a search scans the cached texts by index
/// with no per-member map lookup and no per-member lowercasing.
#[derive(Default)]
pub(super) struct SearchIndexCache {
    snapshot: std::sync::Weak<Snapshot>,
    group_name: String,
    texts: Vec<NodeSearchText>,
}

impl SearchIndexCache {
    pub(super) fn texts(&mut self, snapshot: &Arc<Snapshot>, group: &Group) -> &[NodeSearchText] {
        let key = Arc::downgrade(snapshot);
        if !self.snapshot.ptr_eq(&key) || self.group_name != group.name {
            self.texts = group
                .members
                .iter()
                .map(|name| NodeSearchText {
                    name_lower: name.to_lowercase(),
                    kind_lower: snapshot
                        .nodes
                        .get(name.as_str())
                        .map(|node| node.kind.to_lowercase())
                        .unwrap_or_default(),
                })
                .collect();
            self.group_name = group.name.clone();
            self.snapshot = key;
        }
        &self.texts
    }
}

/// Query test against a cached lowercased text when one is supplied for
/// this member. Without one (uncached scan, or a texts slice that does not
/// align with the group) it falls back to [`matches_query_lowered`], so
/// results match the uncached scan exactly: for non-empty needles
/// `lowered.contains(needle)` is the same test as
/// `contains_lowered(original, needle)`, ASCII and Unicode alike. A member
/// with no snapshot entry caches an empty kind, matching the
/// no-metadata case of the uncached test.
fn matches_query_indexed(
    name: &str,
    meta: Option<&Node>,
    needle_lower: &str,
    entry: Option<&NodeSearchText>,
) -> bool {
    if let Some(entry) = entry {
        return entry.name_lower.contains(needle_lower) || entry.kind_lower.contains(needle_lower);
    }
    matches_query_lowered(name, meta, needle_lower)
}

/// Uncached scan, kept as the test oracle for [`filtered_members_indexed`]
/// (production boards always go through the cache).
#[cfg(test)]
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
    filtered_members_inner(
        g, nodes, None, global_q, group_q, hide, favorites, region, by_delay,
    )
}

/// [`filtered_members`] reusing cached search texts from
/// [`SearchIndexCache::texts`] for this group and snapshot, aligned with
/// `g.members`. Output is identical to the uncached scan; only the
/// per-member lowercasing (and its allocations) is avoided. A texts slice
/// that does not align with the group falls back to the uncached test.
#[allow(clippy::too_many_arguments)]
pub(super) fn filtered_members_indexed<'a>(
    g: &'a Group,
    nodes: &BTreeMap<String, Node>,
    texts: &[NodeSearchText],
    global_q: &str,
    group_q: &str,
    hide: bool,
    favorites: Option<&std::collections::BTreeSet<String>>,
    region: Option<&str>,
    by_delay: bool,
) -> Vec<&'a String> {
    filtered_members_inner(
        g,
        nodes,
        Some(texts),
        global_q,
        group_q,
        hide,
        favorites,
        region,
        by_delay,
    )
}

#[allow(clippy::too_many_arguments)]
fn filtered_members_inner<'a>(
    g: &'a Group,
    nodes: &BTreeMap<String, Node>,
    texts: Option<&[NodeSearchText]>,
    global_q: &str,
    group_q: &str,
    hide: bool,
    favorites: Option<&std::collections::BTreeSet<String>>,
    region: Option<&str>,
    by_delay: bool,
) -> Vec<&'a String> {
    // Lowercase each query once per scan, never per member.
    let global_lower = lower_query(global_q);
    let group_lower = lower_query(group_q);
    let group_matches_global = global_lower.is_empty() || contains_lowered(&g.name, &global_lower);
    // Cached texts only apply when they align with this group's members.
    let texts = texts.filter(|texts| texts.len() == g.members.len());
    let mut members: Vec<&String> = Vec::with_capacity(g.members.len());
    for (pos, n) in g.members.iter().enumerate() {
        let meta = nodes.get(n.as_str());
        if hide && meta.and_then(|v| v.delay) == Some(0) {
            continue;
        }
        if favorites.is_some_and(|favs| !favs.contains(n.as_str())) {
            continue;
        }
        if let Some(r) = region
            && clashlite::regions::node_region_cow(n, meta.map(|v| v.kind.as_str())).as_deref()
                != Some(r)
        {
            continue;
        }
        let entry = texts.map(|texts| &texts[pos]);
        if !group_matches_global && !matches_query_indexed(n, meta, &global_lower, entry) {
            continue;
        }
        if !group_lower.is_empty() && !matches_query_indexed(n, meta, &group_lower, entry) {
            continue;
        }
        members.push(n);
    }
    sort_members(&mut members, nodes, by_delay);
    members
}
/// Name-to-position index for nested-group walks. The first group wins on a
/// duplicate name, matching the previous linear `find` order. Build it once
/// per render and reuse it for every group header instead of rescanning.
pub(super) fn group_index(groups: &[Group]) -> HashMap<String, usize> {
    let mut index = HashMap::with_capacity(groups.len());
    for (i, g) in groups.iter().enumerate() {
        index.entry(g.name.clone()).or_insert(i);
    }
    index
}

/// Follows nested proxy groups (e.g. Selector -> URLTest -> leaf node) to surface
/// the active node's latency on the collapsed group header.
pub(super) fn effective_delay(
    g: &Group,
    groups: &[Group],
    nodes: &BTreeMap<String, Node>,
) -> Option<u64> {
    // A walk crosses at most 8 hops, so for a handful of groups a linear scan
    // beats hashing every name; larger lists go through a one-off index.
    if groups.len() <= 16 {
        effective_delay_follow(g, groups, nodes, None)
    } else {
        let index = group_index(groups);
        effective_delay_follow(g, groups, nodes, Some(&index))
    }
}

/// [`effective_delay`] with a prebuilt [`group_index`] reused across headers.
pub(super) fn effective_delay_indexed(
    g: &Group,
    groups: &[Group],
    index: &HashMap<String, usize>,
    nodes: &BTreeMap<String, Node>,
) -> Option<u64> {
    effective_delay_follow(g, groups, nodes, Some(index))
}

fn effective_delay_follow<'a>(
    g: &'a Group,
    groups: &'a [Group],
    nodes: &BTreeMap<String, Node>,
    index: Option<&HashMap<String, usize>>,
) -> Option<u64> {
    let mut current = g.now.as_str();
    let mut depth = 0;
    while !current.is_empty() && depth < 8 {
        if let Some(delay) = nodes.get(current).and_then(|v| v.delay) {
            return Some(delay);
        }
        let sub = match index {
            Some(index) => index.get(current).map(|&i| &groups[i]),
            None => groups.iter().find(|other| other.name == current),
        };
        let Some(sub) = sub else {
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
fn node_rows_fits_single_viewport() {
    assert_eq!(node_rows(400.), 2);
    assert_eq!(node_rows(500.), 3);
    assert_eq!(node_rows(600.), 4);
    assert_eq!(node_rows(660.), 5);
    assert_eq!(node_rows(730.), 6);
    assert_eq!(node_rows(860.), 8);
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

#[test]
fn thousand_nodes_filter_region_sort_and_nested_delay() {
    use std::time::Instant;

    // Deterministic synthetic snapshot: 1,200 leaf nodes plus nested groups.
    // Every fifth slot cycles HK/JP/SG/US/DE, every tenth slot starting at 9
    // is an unknown-region "Premium" node instead (all DE slots in that lane).
    let region_codes = ["HK", "JP", "SG", "US", "DE"];
    let kinds = ["Shadowsocks", "Vmess", "Trojan", "Hysteria2"];
    let delay_of = |i: usize| -> Option<u64> {
        if i.is_multiple_of(97) {
            Some(0)
        } else if i % 89 == 1 {
            None
        } else {
            Some(((i * 37) % 500 + 1) as u64)
        }
    };
    let name_of = |i: usize| -> String {
        if i % 10 == 9 {
            format!("Premium-{i:04}")
        } else {
            format!("{}-{i:04}", region_codes[i % 5])
        }
    };
    let total_start = Instant::now();
    let mut nodes: BTreeMap<String, Node> = BTreeMap::new();
    let mut members: Vec<String> = Vec::with_capacity(1201);
    for i in 0..1200 {
        nodes.insert(
            name_of(i),
            Node {
                kind: kinds[i % 4].into(),
                udp: true,
                delay: delay_of(i),
            },
        );
        members.push(name_of(i));
    }
    members.push("Auto".into());
    let auto = Group {
        name: "Auto".into(),
        kind: "URLTest".into(),
        now: name_of(7),
        fixed: false,
        members,
    };
    let root = Group {
        name: "Root".into(),
        kind: "Selector".into(),
        now: "Auto".into(),
        fixed: false,
        members: vec!["Auto".into(), name_of(0)],
    };
    // Enough filler groups that nested walks take the indexed path (>16 groups).
    let mut all_groups: Vec<Group> = vec![root.clone(), auto.clone()];
    for i in 0..20 {
        all_groups.push(Group {
            name: format!("Filler{i}"),
            kind: "Selector".into(),
            now: name_of(1),
            fixed: false,
            members: Vec::new(),
        });
    }
    let favorites: std::collections::BTreeSet<String> = (0..1200)
        .filter(|&i: &usize| i.is_multiple_of(10))
        .map(name_of)
        .collect();
    fn names_of<'a>(v: &[&'a String]) -> Vec<&'a str> {
        v.iter().map(|s| s.as_str()).collect()
    }

    // Nested delay through Root -> Auto -> leaf, linear and indexed paths agree.
    let t = Instant::now();
    assert_eq!(delay_of(7), Some(260));
    assert_eq!(effective_delay(&root, &all_groups, &nodes), Some(260));
    let index = group_index(&all_groups);
    assert_eq!(
        effective_delay_indexed(&root, &all_groups, &index, &nodes),
        Some(260)
    );
    eprintln!("nested effective_delay (22 groups): {:?}", t.elapsed());

    // Region census: HK/JP/SG/US keep 240 each (the Premium lane eats DE
    // slots), DE and the unknown lane keep 120 each, unknown sorts last.
    let t = Instant::now();
    let (servers, regions) = group_regions(&auto, &nodes);
    assert_eq!(servers, 1200);
    assert_eq!(
        regions,
        [
            ("HK".to_owned(), 240),
            ("JP".to_owned(), 240),
            ("SG".to_owned(), 240),
            ("US".to_owned(), 240),
            ("DE".to_owned(), 120),
            (String::new(), 120),
        ]
    );
    eprintln!("group_regions over 1200 nodes: {:?}", t.elapsed());

    // Unfiltered: every member passes, profile order preserved.
    let t = Instant::now();
    let all = filtered_members(&auto, &nodes, "", "", false, None, None, false);
    assert_eq!(all.len(), 1201);
    assert_eq!(all[0].as_str(), name_of(0));
    assert_eq!(all[1200].as_str(), "Auto");

    // Hiding timeouts drops exactly the delay == 0 lane (i % 97 == 0).
    let hidden = filtered_members(&auto, &nodes, "", "", true, None, None, false);
    assert_eq!(hidden.len(), 1201 - 13);
    assert!(
        !hidden
            .iter()
            .any(|n| nodes.get(n.as_str()).and_then(|v| v.delay) == Some(0))
    );

    // Favorites lane: i % 10 == 0.
    let favs = filtered_members(&auto, &nodes, "", "", false, Some(&favorites), None, false);
    assert_eq!(favs.len(), 120);
    assert!(favs.iter().all(|n| favorites.contains(n.as_str())));

    // Region lanes, including the empty (unknown-region) code.
    let hk = filtered_members(&auto, &nodes, "", "", false, None, Some("HK"), false);
    assert_eq!(hk.len(), 240);
    assert!(hk.iter().all(|n| n.starts_with("HK-")));
    let unknown = filtered_members(&auto, &nodes, "", "", false, None, Some(""), false);
    assert_eq!(unknown.len(), 120);
    assert!(unknown.iter().all(|n| n.starts_with("Premium-")));

    // Keyword search hits kind text (Vmess lane) and name text alike.
    let by_kind = filtered_members(&auto, &nodes, "", "vmess", false, None, None, false);
    assert_eq!(by_kind.len(), 300);
    assert!(by_kind.iter().all(|n| nodes[n.as_str()].kind == "Vmess"));
    let sg01_owned: Vec<String> = (0..1200)
        .map(name_of)
        .filter(|n| n.to_lowercase().contains("sg-01"))
        .collect();
    let expected_sg01: Vec<&str> = sg01_owned.iter().map(|s| s.as_str()).collect();
    let by_name = filtered_members(&auto, &nodes, "", "SG-01", false, None, None, false);
    assert_eq!(names_of(&by_name), expected_sg01);
    assert!(!expected_sg01.is_empty());

    // A global query matching the group name admits every member; one matching
    // neither the group nor any member empties the group.
    assert_eq!(
        filtered_members(&auto, &nodes, "aut", "", false, None, None, false).len(),
        1201
    );
    assert!(
        filtered_members(&auto, &nodes, "zz-no-match", "", false, None, None, false).is_empty()
    );
    eprintln!(
        "filtered_members lanes (plain/hide/fav/region/search): {:?}",
        t.elapsed()
    );

    // Delay sort: measured ascending, then timeouts, then untested (missing
    // "Auto" counts as untested); equal keys keep profile order. The oracle
    // below is rebuilt from the construction parameters, not the impl.
    let t = Instant::now();
    let sorted = filtered_members(&auto, &nodes, "", "", false, None, None, true);
    let mut oracle: Vec<usize> = (0..1200).collect();
    let bucket = |i: usize| match delay_of(i) {
        Some(d) if d > 0 => (0, d),
        Some(_) => (1, 0),
        None => (2, 0),
    };
    oracle.sort_by_key(|&i| (bucket(i), i));
    let expected: Vec<String> = oracle
        .iter()
        .map(|&i| name_of(i))
        .chain(["Auto".to_owned()])
        .collect();
    assert_eq!(
        names_of(&sorted),
        expected.iter().map(|s| s.as_str()).collect::<Vec<_>>()
    );
    // Spot-check the seams between buckets.
    let measured = oracle
        .iter()
        .filter(|&&i| delay_of(i).is_some_and(|d| d > 0))
        .count();
    assert_eq!(sorted[measured].as_str(), name_of(0)); // first timeout (delay 0)
    assert_eq!(sorted[measured + 13].as_str(), name_of(1)); // first untested
    eprintln!("delay-sorted filtered_members: {:?}", t.elapsed());

    // Non-ASCII names keep Unicode-lowercase search semantics.
    assert!(matches_query("ÄBC-01", None, "äbc"));
    assert!(matches_query("SG-01", None, "sg"));

    eprintln!("thousand-node synthetic total: {:?}", total_start.elapsed());
}

#[test]
fn search_index_cache_hits_same_snapshot_and_invalidates_on_new_snapshot() {
    let mk = |kind: &str, delay: Option<u64>| Node {
        kind: kind.into(),
        delay,
        ..Default::default()
    };
    let snapshot = Arc::new(Snapshot {
        nodes: [
            ("HK-香港01", mk("Shadowsocks", Some(120))),
            ("SG-01", mk("Vmess", Some(45))),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v))
        .collect(),
        ..Default::default()
    });
    let group = Group {
        name: "Auto".into(),
        kind: "URLTest".into(),
        now: "SG-01".into(),
        members: ["HK-香港01", "SG-01", "Auto"].map(str::to_owned).into(),
        ..Default::default()
    };
    let mut cache = SearchIndexCache::default();
    let texts = cache.texts(&snapshot, &group).to_vec();
    assert_eq!(texts.len(), group.members.len());
    assert_eq!(texts[0].name_lower, "hk-香港01");
    assert_eq!(texts[0].kind_lower, "shadowsocks");
    assert_eq!(texts[1].kind_lower, "vmess");
    // The nested-group member has no snapshot entry: empty kind, name kept.
    assert_eq!(texts[2].name_lower, "auto");
    assert_eq!(texts[2].kind_lower, "");

    // Same snapshot (even through another Arc clone) is a hit: the cached
    // slice keeps its allocation instead of being rebuilt.
    let first_texts = texts.to_vec();
    let cached_ptr = cache.texts(&snapshot, &group).as_ptr();
    let same = Arc::clone(&snapshot);
    assert_eq!(cache.texts(&same, &group), first_texts.as_slice());
    assert_eq!(cache.texts(&same, &group).as_ptr(), cached_ptr);

    // A new snapshot allocation invalidates: kind changes are picked up.
    let mut updated = Arc::clone(&snapshot);
    Arc::make_mut(&mut updated)
        .nodes
        .insert("SG-01".into(), mk("Trojan", Some(45)));
    let texts = cache.texts(&updated, &group).to_vec();
    assert_eq!(texts[1].kind_lower, "trojan");
    assert_eq!(texts[0].kind_lower, "shadowsocks");

    // A different group on the same snapshot also rebuilds (aligned texts).
    let other = Group {
        name: "Other".into(),
        members: vec!["SG-01".into()],
        ..Default::default()
    };
    let texts = cache.texts(&updated, &other).to_vec();
    assert_eq!(texts.len(), 1);
    assert_eq!(texts[0].kind_lower, "trojan");
}

#[test]
fn search_index_matches_uncached_filtering_across_queries_regions_and_sort() {
    let mk = |kind: &str, delay: Option<u64>| Node {
        kind: kind.into(),
        delay,
        ..Default::default()
    };
    let snapshot = Arc::new(Snapshot {
        nodes: [
            ("HK-香港01", mk("Shadowsocks", Some(120))),
            ("HK-02", mk("Shadowsocks", Some(0))),
            ("SG-01", mk("Vmess", Some(45))),
            ("JP-01", mk("Trojan", Some(80))),
            ("US-01", mk("Shadowsocks", None)),
            ("Premium 01", mk("Shadowsocks", Some(10))),
            ("ÄBC-01", mk("Hysteria2", Some(0))),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v))
        .collect(),
        ..Default::default()
    });
    // "Auto" intentionally has no snapshot entry (nested group member).
    let group = Group {
        name: "Auto".into(),
        kind: "URLTest".into(),
        now: "SG-01".into(),
        members: [
            "HK-香港01",
            "HK-02",
            "SG-01",
            "JP-01",
            "US-01",
            "Premium 01",
            "ÄBC-01",
            "Auto",
        ]
        .map(str::to_owned)
        .into(),
        ..Default::default()
    };
    fn names(v: Vec<&String>) -> Vec<&str> {
        v.iter().map(|s| s.as_str()).collect()
    }
    let favs: std::collections::BTreeSet<String> =
        ["SG-01", "JP-01", "HK-香港01"].map(str::to_owned).into();
    let empty_favs = std::collections::BTreeSet::new();
    let mut cache = SearchIndexCache::default();
    let cached_ptr = cache.texts(&snapshot, &group).as_ptr();
    let queries = [
        ("", ""),
        ("", "香港"),
        ("", "hk"),
        ("", "HK"),
        ("", "vmess"),
        ("", "VMESS"),
        ("", "äbc"),
        ("", "ÄBC"),
        ("", "shadow"),
        ("", "auto"),
        ("aut", "sg"),
        ("zz", ""),
    ];
    for (global_q, group_q) in queries {
        for hide in [false, true] {
            for region in [None, Some("HK"), Some("SG"), Some("")] {
                for by_delay in [false, true] {
                    for favorites in [None, Some(&favs), Some(&empty_favs)] {
                        let expected = names(filtered_members(
                            &group,
                            &snapshot.nodes,
                            global_q,
                            group_q,
                            hide,
                            favorites,
                            region,
                            by_delay,
                        ));
                        let texts = cache.texts(&snapshot, &group);
                        let got = names(filtered_members_indexed(
                            &group,
                            &snapshot.nodes,
                            texts,
                            global_q,
                            group_q,
                            hide,
                            favorites,
                            region,
                            by_delay,
                        ));
                        assert_eq!(
                            got,
                            expected,
                            "cached != uncached for global={global_q:?} group={group_q:?} \
                             hide={hide} region={region:?} by_delay={by_delay} \
                             favorites={}",
                            favorites.is_some()
                        );
                    }
                }
            }
        }
    }
    // One snapshot, one group: every scan above reused the single build
    // (the cached slice allocation never changed).
    assert_eq!(cache.texts(&snapshot, &group).as_ptr(), cached_ptr);
    // A misaligned texts slice falls back to the uncached result.
    let short = cache.texts(&snapshot, &group)[..2].to_vec();
    assert_eq!(
        names(filtered_members_indexed(
            &group,
            &snapshot.nodes,
            &short,
            "",
            "sg",
            false,
            None,
            None,
            false
        )),
        names(filtered_members(
            &group,
            &snapshot.nodes,
            "",
            "sg",
            false,
            None,
            None,
            false
        ))
    );
}
