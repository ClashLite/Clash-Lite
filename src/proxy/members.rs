//! Shared node search, latency ordering and region ranking. No layout or paging policy.
use super::{Group, Node, Snapshot};
use regex::RegexBuilder;
use std::{
    borrow::Cow,
    collections::{BTreeMap, HashMap, HashSet},
    sync::Arc,
};

fn compile_filter(pattern: &str) -> Result<regex::Regex, ()> {
    if pattern.trim().is_empty() || pattern.chars().count() > 256 {
        return Err(());
    }
    RegexBuilder::new(pattern)
        .nest_limit(16)
        .size_limit(64 * 1024)
        .build()
        .map_err(|_| ())
}

/// Only the local candidates of an offline include-all group. All groups share
/// one ordered list. Never copy the whole subscription into every group.
#[derive(Clone)]
pub struct LocalGroup {
    names: Arc<[String]>,
    include: String,
    exclude: String,
    exclude_type: String,
}

impl LocalGroup {
    pub(super) fn new(group: &serde_json::Value, names: &Arc<[String]>) -> Self {
        let pattern = |key: &str| group[key].as_str().unwrap_or_default().to_owned();
        Self {
            names: Arc::clone(names),
            include: pattern("filter"),
            exclude: pattern("exclude-filter"),
            exclude_type: pattern("exclude-type"),
        }
    }

    fn matching<'a>(
        &'a self,
        nodes: &'a BTreeMap<String, Node>,
    ) -> impl Iterator<Item = &'a String> {
        // Compile just the requested group's bounded filters. If Concord needs
        // features the local matcher lacks, never show an unfiltered expansion.
        let compile = |text: &str| (!text.is_empty()).then(|| compile_filter(text)).transpose();
        let include = compile(&self.include);
        let exclude = compile(&self.exclude);
        self.names.iter().filter(move |name| {
            let (Ok(include), Ok(exclude)) = (&include, &exclude) else {
                return false;
            };
            include.as_ref().is_none_or(|re| re.is_match(name))
                && !exclude.as_ref().is_some_and(|re| re.is_match(name))
                && (self.exclude_type.is_empty()
                    || !nodes.get(*name).is_some_and(|node| {
                        self.exclude_type
                            .split('|')
                            .any(|t| t.trim().eq_ignore_ascii_case(&node.kind))
                    }))
        })
    }
}

impl Snapshot {
    /// Local-only members, in the same order as the paged preview. Avoid
    /// treating a provider-only alias as a real node or a built-in policy
    /// (e.g. DIRECT) as permission to send a direct request.
    pub fn preview_targets(&self, group: &str) -> Vec<String> {
        let mut seen = HashSet::new();
        let mut shown = self.groups.iter().filter(|g| g.shown(self.mode)).peekable();
        if shown.peek().is_none() && group == crate::i18n::t().groups.all_nodes {
            return self
                .nodes
                .iter()
                .filter(|(_, node)| node.is_endpoint())
                .map(|(name, _)| name.clone())
                .collect();
        }
        let Some(selected) = shown.find(|g| g.name == group) else {
            return vec![];
        };
        self.listed_members(selected)
            .filter(|name| {
                self.nodes.get(*name).is_some_and(Node::is_endpoint) && seen.insert(*name)
            })
            .cloned()
            .collect()
    }

    /// Local lists can store a preference. Live routing still requires Concord's membership check.
    pub fn listed_members<'a>(&'a self, group: &'a Group) -> impl Iterator<Item = &'a String> {
        group.members.iter().chain(
            self.local_groups
                .get(&group.name)
                .into_iter()
                .flat_map(|local| local.matching(&self.nodes)),
        )
    }
}

// Measured nodes first by delay, then timeouts, then untested. Ties keep profile order.
pub fn sort_members(members: &mut [&String], nodes: &BTreeMap<String, Node>, by_delay: bool) {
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
pub fn lower_query(query: &str) -> Cow<'_, str> {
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
pub fn contains_lowered(haystack: &str, needle_lower: &str) -> bool {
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

pub fn matches_query_lowered(name: &str, meta: Option<&Node>, needle_lower: &str) -> bool {
    contains_lowered(name, needle_lower)
        || meta.is_some_and(|v| contains_lowered(&v.kind, needle_lower))
}
pub fn group_regions(g: &Group, nodes: &BTreeMap<String, Node>) -> (usize, Vec<(String, usize)>) {
    let mut counts = HashMap::<Cow<'static, str>, usize>::with_capacity(g.members.len().min(64));
    for name in &g.members {
        let kind = nodes.get(name.as_str()).map(|v| v.kind.as_str());
        if let Some(code) = crate::regions::node_region_cow(name, kind) {
            *counts.entry(code).or_default() += 1;
        }
    }
    ranked_regions(counts)
}

/// Rank only the selectable entries counted by the caller. The mobile picker
/// removes repeated labels and internal policy placeholders before counting.
pub fn ranked_regions(counts: HashMap<Cow<'static, str>, usize>) -> (usize, Vec<(String, usize)>) {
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

/// High-frequency shortcut order. Missing regions are skipped and backfilled
/// from the remaining group regions (preserving node-count stability).
const PREFERRED_REGIONS: &[&str] = &["HK", "SG", "JP", "US", "TW", "KR", "GB", "DE", "CA", "AU"];

/// Orders distinct group region codes deterministically: preferred regions
/// first, then the remaining codes in `group_regions` order (count desc,
/// code asc, unknown `""` last). Never depends on latency or online state.
pub fn ordered_regions(regions: &[(String, usize)]) -> Vec<String> {
    let mut out = Vec::with_capacity(regions.len());
    let mut seen = HashSet::with_capacity(regions.len());
    for &pref in PREFERRED_REGIONS {
        if regions.iter().any(|(c, _)| c == pref) && seen.insert(pref) {
            out.push(pref.to_owned());
        }
    }
    for (code, _) in regions {
        if seen.insert(code.as_str()) {
            out.push(code.clone());
        }
    }
    out
}
