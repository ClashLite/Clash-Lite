//! CPUI proxy groups page: static counterpart of NSH
//! `ui/pages/groups.rs` (+ `model.rs`, `node_card.rs`, `region_bar.rs`).
//! Group keycaps, per-group board with search / region / favorite / sort /
//! hide-timeout filters, card grid and full-width list views (virtualized
//! with `ui.list` when expanded), single-node and whole-group delay tests,
//! context menus, node detail dialog and the providers card. View mode
//! persists through `Change::NodeListView`, mirroring NSH.

use crate::ui_cpui::components as c;
use crate::ui_cpui::pages::home::{
    flag_emoji, latency_color, node_flag, node_region_code, without_flag,
};
use crate::ui_cpui::theme::Palette;
use crate::ui_cpui::{CpuiApp, toast::ToastLevel};
use crate::ui_shared::tokens;
use clashlite::preferences::{Change, Page};
use clashlite::proxy::{Group, Node, ProxyMode, Request, Snapshot};
use clashlite::service::{Message, Phase, Status};
use cpui::{
    Color, CursorIcon, FillRule, LineCap, Path, Rect, Response, Sizing, StrokeStyle, Style, Ui,
};
use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

// ---------------------------------------------------------------------------
// Page-local state (per-group maps, like the NSH signals).
// ---------------------------------------------------------------------------

#[derive(Default)]
struct GroupsState {
    queries: HashMap<String, String>,
    regions: HashMap<String, String>,
    sort_delay: HashSet<String>,
    hide_timeouts: HashSet<String>,
    only_favorites: HashSet<String>,
    expanded: HashSet<String>,
    detail: Option<(String, String)>,
    list_override: Option<bool>,
    region_panel_open: bool,
    region_query: String,
}

thread_local! {
    static GROUPS: RefCell<GroupsState> = RefCell::new(GroupsState::default());
}

fn with_groups<R>(f: impl FnOnce(&mut GroupsState) -> R) -> R {
    GROUPS.with(|state| f(&mut state.borrow_mut()))
}

#[cfg(test)]
fn reset_for_test() {
    with_groups(|s| *s = GroupsState::default());
}

fn toggle_set(set: &mut HashSet<String>, key: &str) {
    if !set.remove(key) {
        set.insert(key.to_owned());
    }
}

// ---------------------------------------------------------------------------
// Model helpers (ported from groups/model.rs).
// ---------------------------------------------------------------------------

fn node_columns(width: f32) -> usize {
    ((width - 26.0 + 8.0) / 180.0).floor().max(1.0) as usize
}

fn node_rows(body_height: f32) -> usize {
    const CHROME: f32 = 292.0;
    const ROW_PITCH: f32 = 70.0;
    ((body_height - CHROME + 8.0) / ROW_PITCH).floor().max(2.0) as usize
}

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

fn matches_query(name: &str, meta: Option<&Node>, query_lower: &str) -> bool {
    contains_lowered(name, query_lower)
        || meta.is_some_and(|v| contains_lowered(&v.kind, query_lower))
}

fn group_regions(g: &Group, nodes: &BTreeMap<String, Node>) -> Vec<(String, usize)> {
    let mut counts: HashMap<String, usize> = HashMap::new();
    for name in &g.members {
        let kind = nodes.get(name.as_str()).map(|v| v.kind.as_str());
        if let Some(code) = clashlite::regions::node_region_cow(name, kind) {
            *counts.entry(code.into_owned()).or_default() += 1;
        }
    }
    let mut regions: Vec<(String, usize)> = counts.into_iter().collect();
    regions.sort_by(|a, b| {
        a.0.is_empty()
            .cmp(&b.0.is_empty())
            .then_with(|| b.1.cmp(&a.1))
            .then_with(|| a.0.cmp(&b.0))
    });
    regions
}

#[allow(clippy::too_many_arguments)]
fn filtered_members<'a>(
    g: &'a Group,
    nodes: &BTreeMap<String, Node>,
    group_q: &str,
    hide: bool,
    favorites: Option<&std::collections::BTreeSet<String>>,
    region: Option<&str>,
    by_delay: bool,
) -> Vec<&'a String> {
    let group_lower = group_q.to_lowercase();
    let mut members: Vec<&String> = Vec::with_capacity(g.members.len());
    for n in &g.members {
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
        if !matches_query(n, meta, &group_lower) {
            continue;
        }
        members.push(n);
    }
    if by_delay {
        members.sort_by_cached_key(|n| match nodes.get(n.as_str()).and_then(|v| v.delay) {
            Some(t) if t > 0 => (0, t),
            Some(_) => (1, 0),
            None => (2, 0),
        });
    }
    members
}

/// Synthetic all-nodes group (no snapshot slot), in node-map key order.
fn synthetic_all_group(snapshot: &Snapshot, all_name: &str, all_kind: &str) -> Group {
    Group {
        name: all_name.to_owned(),
        kind: all_kind.to_owned(),
        members: snapshot.nodes.keys().cloned().collect(),
        ..Default::default()
    }
}

/// Global-mode board group: the GLOBAL group when present, else the first
/// group, else the synthetic all-nodes group. Real groups stay borrowed from
/// the snapshot (like NSH `GroupSource::Indexed`); only the synthetic
/// fallback is owned, so no member list is deep-copied.
fn global_group<'a>(
    snapshot: &'a Snapshot,
    all_name: &str,
    all_kind: &str,
) -> Option<Cow<'a, Group>> {
    snapshot
        .groups
        .iter()
        .find(|g| g.name == clashlite::proxy::GLOBAL)
        .map(Cow::Borrowed)
        .or_else(|| snapshot.groups.first().map(Cow::Borrowed))
        .or_else(|| {
            (!snapshot.nodes.is_empty())
                .then(|| Cow::Owned(synthetic_all_group(snapshot, all_name, all_kind)))
        })
}

/// Rule-mode groups in snapshot order (`shown(Rule)`), borrowed from the
/// snapshot; the synthetic all-nodes group is appended only when no group is
/// shown but nodes exist.
fn visible_groups<'a>(
    snapshot: &'a Snapshot,
    all_name: &str,
    all_kind: &str,
) -> Vec<Cow<'a, Group>> {
    let mut sources: Vec<Cow<'a, Group>> = snapshot
        .groups
        .iter()
        .filter(|g| g.shown(ProxyMode::Rule))
        .map(Cow::Borrowed)
        .collect();
    if sources.is_empty() && !snapshot.nodes.is_empty() {
        sources.push(Cow::Owned(synthetic_all_group(
            snapshot, all_name, all_kind,
        )));
    }
    sources
}

fn effective_delay(g: &Group, groups: &[Group], nodes: &BTreeMap<String, Node>) -> Option<u64> {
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

fn group_kind_label(kind: &str) -> String {
    let gt = &clashlite::i18n::t().groups;
    match kind {
        "Selector" => gt.kind_selector.to_owned(),
        "URLTest" => gt.kind_url_test.to_owned(),
        "Fallback" => gt.kind_fallback.to_owned(),
        "LoadBalance" => gt.kind_load_balance.to_owned(),
        other => other.to_owned(),
    }
}

fn format_delay(ms: Option<u64>) -> String {
    match ms {
        None => "—".into(),
        Some(0) => clashlite::i18n::t().groups.timeout.into(),
        Some(v) => format!("{v} ms"),
    }
}

fn delay_color(pal: &Palette, ms: Option<u64>) -> Color {
    match ms {
        Some(0) => pal.muted,
        Some(v) => latency_color(pal, v),
        None => pal.muted,
    }
}

fn is_probe_pending(busy: bool, group_testing: bool, delay: Option<u64>) -> bool {
    busy || (group_testing && delay.is_none())
}

fn chain_names(s: &Status) -> HashSet<String> {
    s.library
        .cards
        .iter()
        .find(|v| v.active)
        .map(|p| p.routes.chains.iter().map(|ch| ch.name.clone()).collect())
        .unwrap_or_default()
}

fn custom_group_names(s: &Status) -> HashSet<String> {
    s.library
        .cards
        .iter()
        .find(|v| v.active)
        .map(|p| p.routes.groups.iter().map(|g| g.name.clone()).collect())
        .unwrap_or_default()
}

// ---------------------------------------------------------------------------
// Region helpers (ported from ui/regions.rs + groups/region_bar.rs).
// ---------------------------------------------------------------------------

const PREFERRED_REGIONS: &[&str] = &["HK", "SG", "JP", "US", "TW", "KR", "GB", "DE", "CA", "AU"];
const FLAG_W: f32 = 16.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Continent {
    Asia,
    Europe,
    Americas,
    Oceania,
    Africa,
    Other,
}

impl Continent {
    const ALL: [Self; 6] = [
        Self::Asia,
        Self::Europe,
        Self::Americas,
        Self::Oceania,
        Self::Africa,
        Self::Other,
    ];

    fn label(self) -> &'static str {
        let g = &clashlite::i18n::t().groups;
        match self {
            Self::Asia => g.continent_asia,
            Self::Europe => g.continent_europe,
            Self::Americas => g.continent_americas,
            Self::Oceania => g.continent_oceania,
            Self::Africa => g.continent_africa,
            Self::Other => g.continent_other,
        }
    }

    fn parse(raw: &str) -> Self {
        match raw {
            "asia" => Self::Asia,
            "europe" => Self::Europe,
            "americas" => Self::Americas,
            "oceania" => Self::Oceania,
            "africa" => Self::Africa,
            _ => Self::Other,
        }
    }
}

struct CountryMeta {
    continent: Continent,
    en: String,
    zh: String,
}

fn country_meta(code: &str) -> Option<&'static CountryMeta> {
    static TABLE: std::sync::LazyLock<HashMap<String, CountryMeta>> =
        std::sync::LazyLock::new(|| {
            let raw: HashMap<String, [String; 3]> =
                serde_json::from_str(include_str!("../../../assets/flags/meta.json"))
                    .unwrap_or_default();
            raw.into_iter()
                .map(|(code, [cont, en, zh])| {
                    (
                        code.to_ascii_uppercase(),
                        CountryMeta {
                            continent: Continent::parse(&cont),
                            en,
                            zh,
                        },
                    )
                })
                .collect()
        });
    if code.is_empty() {
        return None;
    }
    TABLE.get(&code.to_ascii_uppercase())
}

fn region_continent(code: &str) -> Continent {
    country_meta(code).map_or(Continent::Other, |m| m.continent)
}

fn is_zh_locale() -> bool {
    clashlite::i18n::t().language.name.contains("中文") // l10n: data
}

fn region_display_name(code: &str) -> String {
    if code.is_empty() {
        return clashlite::i18n::t().groups.region_labels.other.to_owned();
    }
    if let Some(meta) = country_meta(code) {
        if is_zh_locale() && !meta.zh.is_empty() {
            return meta.zh.clone();
        }
        if !meta.en.is_empty() {
            return meta.en.clone();
        }
    }
    region_pill_label(code)
}

fn region_short_label(code: &str) -> String {
    if code.is_empty() {
        return clashlite::i18n::t().groups.region_labels.other.to_owned();
    }
    if is_zh_locale() {
        region_display_name(code)
    } else {
        region_pill_label(code)
    }
}

fn region_matches_query(code: &str, query_lower: &str) -> bool {
    if query_lower.is_empty() {
        return true;
    }
    if code.is_empty() {
        return clashlite::i18n::t()
            .groups
            .region_labels
            .other
            .to_lowercase()
            .contains(query_lower)
            || clashlite::i18n::t()
                .groups
                .continent_other
                .to_lowercase()
                .contains(query_lower)
            || "other".contains(query_lower);
    }
    if code.to_ascii_lowercase().contains(query_lower) {
        return true;
    }
    if region_pill_label(code).to_lowercase().contains(query_lower) {
        return true;
    }
    if let Some(meta) = country_meta(code) {
        if !meta.en.is_empty() && meta.en.to_lowercase().contains(query_lower) {
            return true;
        }
        if !meta.zh.is_empty() && meta.zh.to_lowercase().contains(query_lower) {
            return true;
        }
    }
    false
}

fn region_pill_label(code: &str) -> String {
    let labels = &clashlite::i18n::t().groups.region_labels;
    let name = match code {
        "" => labels.other,
        "HK" => labels.hk,
        "TW" => labels.tw,
        "JP" => labels.jp,
        "SG" => labels.sg,
        "US" => labels.us,
        "KR" => labels.kr,
        "GB" => labels.gb,
        "DE" => labels.de,
        "FR" => labels.fr,
        "NL" => labels.nl,
        "AU" => labels.au,
        "CA" => labels.ca,
        "IN" => labels.in_,
        "RU" => labels.ru,
        "TR" => labels.tr,
        "AR" => labels.ar,
        "BR" => labels.br,
        "MY" => labels.my,
        "TH" => labels.th,
        "VN" => labels.vn,
        "PH" => labels.ph,
        "ID" => labels.id,
        "CH" => labels.ch,
        "SE" => labels.se,
        "IT" => labels.it,
        "ES" => labels.es,
        "PL" => labels.pl,
        "IE" => labels.ie,
        "AE" => labels.ae,
        _ => return code.to_owned(),
    };
    name.to_owned()
}

fn ordered_regions(regions: &[(String, usize)]) -> Vec<String> {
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

fn estimate_text_width(label: &str, font_size: f32) -> f32 {
    let mut w = 0.0_f32;
    for ch in label.chars() {
        w += if ch > '\u{2E7F}' {
            font_size * 1.05
        } else if ch.is_ascii_uppercase() || ch.is_ascii_digit() {
            font_size * 0.65
        } else if ch.is_ascii_lowercase() {
            font_size * 0.56
        } else {
            font_size * 0.36
        };
    }
    w
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ShortcutLayout {
    visible: Vec<String>,
    show_more: bool,
}

fn compute_shortcut_layout(
    ordered: &[String],
    selected: Option<&str>,
    available_w: f32,
    all_label: &str,
    more_label: &str,
    label_fn: impl Fn(&str) -> String,
) -> ShortcutLayout {
    const BTN_GAP: f32 = 4.0;
    const MIN_MORE_GAP: f32 = 10.0;
    const ALL_PAD_X: f32 = 10.0;
    const REGION_PAD_X: f32 = 8.0;
    const FLAG_GAP: f32 = 5.0;
    const MORE_CHROME_W: f32 = 8.0 + 14.0 + 5.0 + 4.0 + 12.0 + 8.0;
    if ordered.is_empty() {
        return ShortcutLayout {
            visible: Vec::new(),
            show_more: false,
        };
    }
    let all_w = ALL_PAD_X * 2.0 + estimate_text_width(all_label, tokens::TEXT_SMALL);
    let widths: Vec<f32> = ordered
        .iter()
        .map(|code| {
            REGION_PAD_X * 2.0
                + FLAG_W
                + FLAG_GAP
                + estimate_text_width(&label_fn(code), tokens::TEXT_SMALL)
        })
        .collect();
    let total_all_fit = all_w + widths.iter().sum::<f32>() + BTN_GAP * ordered.len() as f32;
    if available_w > 0.0 && total_all_fit <= available_w {
        return ShortcutLayout {
            visible: ordered.to_vec(),
            show_more: false,
        };
    }
    let more_w = MORE_CHROME_W + estimate_text_width(more_label, tokens::TEXT_SMALL);
    let budget = (available_w - more_w - MIN_MORE_GAP).max(all_w);
    let mut visible = Vec::new();
    let mut used = all_w;
    for (code, &w) in ordered.iter().zip(&widths) {
        if used + BTN_GAP + w <= budget {
            used += BTN_GAP + w;
            visible.push(code.clone());
        } else {
            break;
        }
    }
    if let Some(sel) = selected
        && !visible.iter().any(|c| c == sel)
        && let Some(pos) = ordered.iter().position(|c| c == sel)
    {
        let sel_w = widths[pos];
        while let Some(last) = visible.last() {
            if used + BTN_GAP + sel_w <= budget {
                break;
            }
            if let Some(last_pos) = ordered.iter().position(|c| c == last) {
                used -= BTN_GAP + widths[last_pos];
            }
            visible.pop();
        }
        if used + BTN_GAP + sel_w <= budget
            || visible.is_empty() && all_w + BTN_GAP + sel_w <= available_w - more_w
        {
            visible.push(sel.to_owned());
        }
    }
    ShortcutLayout {
        visible,
        show_more: true,
    }
}

fn grouped_filtered_regions(ordered: &[String], query: &str) -> Vec<(Continent, Vec<String>)> {
    let query_lower = query.trim().to_lowercase();
    let mut buckets: Vec<(Continent, Vec<String>)> = Continent::ALL
        .into_iter()
        .map(|c| (c, Vec::new()))
        .collect();
    for code in ordered {
        if !region_matches_query(code, &query_lower) {
            continue;
        }
        let cont = region_continent(code);
        if let Some((_, list)) = buckets.iter_mut().find(|(c, _)| *c == cont) {
            list.push(code.clone());
        }
    }
    buckets.retain(|(_, list)| !list.is_empty());
    buckets
}

// ---------------------------------------------------------------------------
// Entry point
// ---------------------------------------------------------------------------

pub fn render(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette) {
    let s: Arc<Status> = app.status.clone();
    let strings = clashlite::i18n::t();
    let running = s.phase == Phase::Running;
    let snapshot: Arc<Snapshot> = clashlite::session::groups().unwrap_or_default();
    let mode = if running { s.mode } else { snapshot.mode };

    if s.yaml.is_empty() {
        ui.row()
            .w(Sizing::FILL)
            .h(c::PAGE_HEADER_H)
            .items_center()
            .children(|ui| {
                c::page_title(ui, pal, strings.groups.title);
            });
        no_subscription(ui, app, pal);
        return;
    }

    // Header row: title + custom chains/groups entry buttons.
    let chains = chain_names(&s);
    let custom_groups = custom_group_names(&s);
    let chains_label = if chains.is_empty() {
        strings.custom.chains_title.to_owned()
    } else {
        format!("{} {}", strings.custom.chains_title, chains.len())
    };
    let groups_label = if custom_groups.is_empty() {
        strings.custom.groups_title.to_owned()
    } else {
        format!("{} {}", strings.custom.groups_title, custom_groups.len())
    };
    // Header row: title + custom chains/groups entry buttons.
    ui.row()
        .w(Sizing::FILL)
        .min_h(c::PAGE_HEADER_H)
        .gap(8.0)
        .items_center()
        .flex_wrap()
        .children(|ui| {
            c::page_title(ui, pal, strings.groups.title);
            ui.spacer();
            // NSH `header_tool_button(LINK/LAYERS)` = `chip_action` pills.
            if header_pill(
                ui,
                app,
                pal,
                &chains_label,
                "link",
                include_str!("../../../assets/ui/link.svg"),
            ) {
                app.drafts.open_dialog("custom");
            }
            if header_pill(
                ui,
                app,
                pal,
                &groups_label,
                "layers",
                include_str!("../../../assets/ui/layers.svg"),
            ) {
                app.drafts.open_dialog("custom");
            }
            let mut mode_idx = clashlite::proxy::ProxyMode::ALL
                .iter()
                .position(|m| *m == mode)
                .unwrap_or(0);
            // NSH `mode_tabs_reactive`: route / earth / arrow-right at 32px.
            let mode_items: [(&str, Option<(&str, &str)>); 3] = [
                (
                    ProxyMode::Rule.label(),
                    Some(("route", include_str!("../../../assets/ui/route.svg"))),
                ),
                (
                    ProxyMode::Global.label(),
                    Some(("earth", include_str!("../../../assets/ui/earth.svg"))),
                ),
                (
                    ProxyMode::Direct.label(),
                    Some((
                        "arrow-right",
                        include_str!("../../../assets/ui/arrow-right.svg"),
                    )),
                ),
            ];
            if c::segmented_bar_icons(
                ui,
                pal,
                &mut app.assets,
                strings.mode.title,
                &mut mode_idx,
                &mode_items,
                32.0,
            ) && running
                && let Some(next) = clashlite::proxy::ProxyMode::ALL.get(mode_idx)
            {
                clashlite::session::send(Message::Proxy(Request::Mode(*next)));
            }
        });

    if mode == ProxyMode::Direct {
        direct_mode_view(ui, pal, running);
        if with_groups(|state| state.detail.is_some()) {
            detail_dialog(ui, app, pal, &s, &snapshot, running);
        }
        return;
    }

    if let Some(e) = clashlite::session::error() {
        let stale = clashlite::session::groups_stale();
        let banner = if stale { strings.groups.stale(e) } else { e };
        let bg = pal.danger.alpha(0.12);
        ui.container(
            Style::row()
                .w(Sizing::FILL)
                .gap(12.0)
                .items_center()
                .p(10.0)
                .rounded(tokens::CONTROL_RADIUS)
                .bg(bg),
        )
        .children(|ui| {
            ui.container(Style::column().fill()).children(|ui| {
                ui.text(banner)
                    .text_size(tokens::TEXT_SMALL)
                    .text_color(pal.danger);
            });
            if stale && c::compact(ui, strings.common.refresh, true) {
                clashlite::session::send(Message::Proxy(Request::Refresh));
            }
        });
    }

    if mode == ProxyMode::Global {
        let global = global_group(&snapshot, strings.groups.all_nodes, strings.groups.all_kind);
        match global {
            Some(group) => group_board(ui, app, pal, &group, &snapshot, &s, running),
            None => {
                c::card(ui, pal, |ui| {
                    ui.text(strings.groups.none.to_owned())
                        .text_size(tokens::TEXT_SMALL)
                        .text_color(pal.muted);
                });
            }
        }
        if running {
            providers_card(ui, pal);
        }
        detail_dialog(ui, app, pal, &s, &snapshot, running);
        return;
    }

    // Rule mode: keycap row + board for the selected group. Groups borrow
    // the snapshot; only a synthetic all-nodes fallback is owned.
    let sources = visible_groups(&snapshot, strings.groups.all_nodes, strings.groups.all_kind);
    if sources.is_empty() {
        c::card(ui, pal, |ui| {
            ui.text(strings.groups.none.to_owned())
                .text_size(tokens::TEXT_SMALL)
                .text_color(pal.muted);
        });
        if running {
            providers_card(ui, pal);
        }
        detail_dialog(ui, app, pal, &s, &snapshot, running);
        return;
    }
    let picked = app.drafts.selected_group.clone();
    let active_idx = sources.iter().position(|g| g.name == picked).unwrap_or(0);

    let fixed_caps = sources.len() > 5;
    let mut caps_style = Style::row().w(Sizing::FILL).gap(8.0);
    if fixed_caps {
        caps_style = caps_style.flex_wrap();
    }
    ui.container(caps_style).children(|ui| {
        for (idx, group) in sources.iter().enumerate() {
            group_keycap(
                ui,
                app,
                pal,
                group,
                idx,
                idx == active_idx,
                &snapshot,
                &s,
                &custom_groups,
                running,
                fixed_caps,
            );
        }
    });

    group_board(ui, app, pal, &sources[active_idx], &snapshot, &s, running);
    if running {
        providers_card(ui, pal);
    }
    detail_dialog(ui, app, pal, &s, &snapshot, running);
}

fn cubic(p0: (f32, f32), p1: (f32, f32), p2: (f32, f32), p3: (f32, f32), t: f32) -> (f32, f32) {
    let u = 1.0 - t;
    let a = u * u * u;
    let b = 3.0 * u * u * t;
    let c = 3.0 * u * t * t;
    let d = t * t * t;
    (
        a * p0.0 + b * p1.0 + c * p2.0 + d * p3.0,
        a * p0.1 + b * p1.1 + c * p2.1 + d * p3.1,
    )
}

fn no_subscription(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette) {
    let strings = clashlite::i18n::t();
    // NSH `no_subscription`: centered world dot-map (384×192) with dashed
    // flight trail + paper plane, title, accent import button with chevron.
    let (dots, trail, plane_c, fold, light) = if pal.dark {
        (
            Color::hex(0x424d5e),
            Color::hex(0x739ac6),
            Color::hex(0x499fff),
            Color::hex(0x2371c6),
            Color::hex(0xc6e2ff),
        )
    } else {
        (
            Color::hex(0xc7d2df),
            Color::hex(0x7d9fc8),
            Color::hex(0x2286f3),
            Color::hex(0x084aa9),
            Color::hex(0x89c3ff),
        )
    };
    let surface = pal.backdrop;
    ui.container(
        Style::column()
            .w(Sizing::FILL)
            .items_center()
            .pt(72.0)
            .pb(48.0),
    )
    .children(|ui| {
        ui.canvas(384.0, 192.0).paint(move |p| {
            let (w, h) = p.size();
            if w <= 0.0 || h <= 0.0 {
                return;
            }
            for (row, line) in super::home::WORLD_MASK.iter().enumerate() {
                let y = row as f32 * 4.0 + 2.0;
                for (col, byte) in line.bytes().enumerate() {
                    if byte == b'#' {
                        let x = col as f32 * 4.0 + 2.0;
                        p.rounded(Rect::new(x - 1.15, y - 1.15, 2.3, 2.3), 1.15, dots);
                    }
                }
            }
            // Dashed trail (NSH `world_empty_map_svg` path), sampled.
            let segs = [
                ((74.0, 104.0), (105.0, 78.0), (169.0, 74.0), (172.0, 106.0)),
                (
                    (172.0, 106.0),
                    (175.0, 137.0),
                    (122.0, 129.0),
                    (145.0, 97.0),
                ),
                ((145.0, 97.0), (168.0, 65.0), (222.0, 64.0), (237.0, 70.0)),
            ];
            let mut prev: Option<(f32, f32)> = None;
            let mut idx = 0usize;
            for (p0, p1, p2, p3) in segs {
                for i in 0..=24 {
                    let pt = cubic(p0, p1, p2, p3, i as f32 / 24.0);
                    if let Some(pr) = prev
                        && idx % 2 == 0
                    {
                        p.line(pr, pt, 1.55, trail);
                    }
                    prev = Some(pt);
                    idx += 1;
                }
            }
            p.rounded(Rect::new(70.0, 100.0, 8.0, 8.0), 4.0, trail);
            p.rounded(Rect::new(72.0, 102.0, 4.0, 4.0), 2.0, trail);
            // Paper plane (NSH `world_empty_plane_svg` polygons).
            let polys: [(&[(f32, f32)], Color); 5] = [
                (
                    &[
                        (224.0, 61.0),
                        (277.0, 43.0),
                        (256.0, 94.0),
                        (245.0, 78.0),
                        (235.0, 85.0),
                        (236.0, 71.0),
                    ],
                    plane_c,
                ),
                (
                    &[(224.0, 61.0), (277.0, 43.0), (256.0, 94.0), (240.0, 74.0)],
                    plane_c,
                ),
                (&[(224.0, 61.0), (277.0, 43.0), (237.0, 71.0)], light),
                (
                    &[(237.0, 71.0), (277.0, 43.0), (244.0, 76.0), (235.0, 85.0)],
                    fold,
                ),
                (&[(235.0, 85.0), (244.0, 76.0), (247.0, 80.0)], plane_c),
            ];
            for (pts, color) in polys {
                let mut path = Path::new();
                if let Some(&(x0, y0)) = pts.first() {
                    path.move_to(x0, y0);
                    for &(x, y) in &pts[1..] {
                        path.line_to(x, y);
                    }
                    path.close();
                }
                p.fill_path(&path, FillRule::NonZero, color);
                if pts.len() == 6 {
                    p.stroke_path(&path, StrokeStyle::new(5.0), surface);
                }
            }
        });
        ui.text(strings.groups.empty_title.to_owned())
            .text_size(tokens::TEXT_TITLE)
            .font_semibold()
            .text_color(pal.ink);
        let mut clicked = false;
        c::hover_look(
            ui.container(
                Style::row()
                    .mt(4.0)
                    .px(12.0)
                    .py(8.0)
                    .gap(4.0)
                    .rounded(tokens::CONTROL_RADIUS)
                    .items_center()
                    .justify_center(),
            ),
            pal.accent.alpha(16.0 / 255.0),
            Some(tokens::PRESSED_OPACITY),
        )
        .children(|ui| {
            ui.text(strings.common.import_subscription.to_owned())
                .text_size(tokens::TEXT_BODY)
                .font_medium()
                .text_color(pal.accent);
            if let Some(bitmap) = app.assets.bitmap(
                "chevron-right",
                include_str!("../../../assets/ui/chevron-right.svg"),
                30,
                Some(pal.accent),
            ) {
                ui.image(&bitmap).size(15.0, 15.0).alt("›".to_owned());
            }
            clicked = c::overlay_click(ui, strings.common.import_subscription, true);
        });
        if clicked {
            app.navigate(Page::Files);
        }
    });
}

fn direct_mode_view(ui: &mut Ui<'_>, pal: &Palette, running: bool) {
    let gt = &clashlite::i18n::t().groups;
    ui.container(
        Style::column()
            .w(Sizing::FILL)
            .items_center()
            .pt(88.0)
            .pb(64.0)
            .gap(8.0),
    )
    .children(|ui| {
        ui.text(gt.direct_heading.to_owned())
            .text_size(tokens::TEXT_PAGE)
            .font_medium()
            .text_color(pal.ink);
        ui.text(gt.direct_desc.to_owned())
            .text_size(tokens::TEXT_BODY)
            .text_color(pal.muted);
        if c::action(ui, gt.switch_to_rule, running) {
            clashlite::session::send(Message::Proxy(Request::Mode(ProxyMode::Rule)));
        }
    });
}

fn providers_card(ui: &mut Ui<'_>, pal: &Palette) {
    use clashlite::proxy::ProviderKind;
    let gt = &clashlite::i18n::t().groups;
    let view = clashlite::session::provider_view();
    let Some(list) = view.rows else {
        return;
    };
    if list.is_empty() {
        return;
    }
    let busy = view.progress.busy;
    c::card(ui, pal, |ui| {
        ui.row().gap(8.0).items_center().children(|ui| {
            ui.text(gt.providers.to_owned())
                .text_size(tokens::TEXT_TITLE)
                .font_semibold()
                .text_color(pal.ink);
            ui.spacer();
            if c::compact(ui, gt.reload, busy.is_none()) {
                clashlite::session::reload_providers();
            }
        });
        for p in list.iter() {
            let kind = match p.kind {
                ProviderKind::Proxy => gt.proxy_provider,
                ProviderKind::Rule => gt.rule_provider,
            };
            let count = match p.kind {
                ProviderKind::Proxy => gt.node_count(p.count),
                ProviderKind::Rule => gt.rule_count(p.count),
            };
            let updated = if p.updated.is_empty() {
                gt.not_downloaded.to_owned()
            } else {
                gt.updated(&p.updated)
            };
            let updating = busy
                .as_ref()
                .is_some_and(|(k, n)| *k == p.kind && n == &p.name);
            let remote = p.vehicle == "HTTP";
            let (kind_enum, name) = (p.kind, p.name.clone());
            c::divider(ui, pal);
            ui.row().gap(12.0).items_center().py(4.0).children(|ui| {
                ui.text(kind.to_owned())
                    .text_size(tokens::TEXT_SMALL)
                    .text_color(pal.muted);
                ui.text(p.name.clone())
                    .text_size(tokens::TEXT_BODY)
                    .text_color(pal.ink);
                ui.spacer();
                ui.text(format!("{count}  ·  {updated}"))
                    .text_size(tokens::TEXT_SMALL)
                    .text_color(pal.muted);
                if remote {
                    let label = if updating {
                        "…"
                    } else {
                        clashlite::i18n::t().common.update
                    };
                    if c::compact(ui, label, busy.is_none()) {
                        clashlite::session::update_provider(kind_enum, name.clone());
                    }
                }
            });
        }
    });
}

// ---------------------------------------------------------------------------
// Group keycaps
// ---------------------------------------------------------------------------

const ICON_LAYOUT_GRID: &str = r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect width="7" height="7" x="3" y="3" rx="1"/><rect width="7" height="7" x="14" y="3" rx="1"/><rect width="7" height="7" x="14" y="14" rx="1"/><rect width="7" height="7" x="3" y="14" rx="1"/></svg>"#;
const ICON_LAYOUT_LIST: &str = r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><line x1="8" x2="21" y1="6" y2="6"/><line x1="8" x2="21" y1="12" y2="12"/><line x1="8" x2="21" y1="18" y2="18"/><line x1="3" x2="3.01" y1="6" y2="6"/><line x1="3" x2="3.01" y1="12" y2="12"/><line x1="3" x2="3.01" y1="18" y2="18"/></svg>"#;
const ICON_STAR: &str = include_str!("../../../assets/ui/star.svg");
const ICON_STAR_FILLED: &str = include_str!("../../../assets/ui/star-filled.svg");
const ICON_SORT: &str = include_str!("../../../assets/ui/arrow-up-down.svg");
const ICON_EYE: &str = include_str!("../../../assets/ui/eye.svg");
const ICON_EYE_OFF: &str = include_str!("../../../assets/ui/eye-off.svg");
const ICON_ZAP: &str = include_str!("../../../assets/ui/zap.svg");

fn keycap_icon(g: &Group) -> &'static str {
    match g.kind.as_str() {
        "URLTest" => return include_str!("../../../assets/ui/auto-gauge.svg"),
        "LoadBalance" => return include_str!("../../../assets/ui/sliders-horizontal.svg"),
        "Fallback" => return include_str!("../../../assets/ui/route.svg"),
        _ => {}
    }
    let lower = g.name.to_lowercase();
    const MEDIA_WORDS: &[&str] = &["流媒体", "media", "stream"]; // l10n: data
    const GLOBAL_WORDS: &[&str] = &["全球", "global", "other"]; // l10n: data
    const AUTO_WORDS: &[&str] = &["自动", "auto"]; // l10n: data
    if MEDIA_WORDS.iter().any(|w| lower.contains(w)) {
        return include_str!("../../../assets/ui/media-play.svg");
    }
    if GLOBAL_WORDS.iter().any(|w| lower.contains(w)) {
        return include_str!("../../../assets/ui/earth.svg");
    }
    if AUTO_WORDS.iter().any(|w| lower.contains(w)) {
        return include_str!("../../../assets/ui/auto-gauge.svg");
    }
    include_str!("../../../assets/ui/select-cursor.svg")
}

/// 999px pill header button with a leading SVG icon (NSH `chip_action`:
/// 28px tall, 12px side padding, `control` fill, 1px `edge` border, 14px
/// icon, TEXT_SMALL Medium muted label), for chains / custom groups.
fn header_pill(
    ui: &mut Ui<'_>,
    app: &mut CpuiApp,
    pal: &Palette,
    label: &str,
    key: &str,
    svg: &str,
) -> bool {
    let bitmap = app.assets.bitmap(key, svg, 28, Some(pal.muted));
    let mut clicked = false;
    c::hover_fill_look(
        ui.container(
            Style::row()
                .h(28.0)
                .px(12.0)
                .gap(4.0)
                .rounded(tokens::PILL_RADIUS)
                .bg(pal.control)
                .border(1.0, pal.edge)
                .items_center()
                .justify_center(),
        ),
        pal,
    )
    .children(|ui| {
        if let Some(bitmap) = &bitmap {
            ui.image(bitmap).size(14.0, 14.0).alt(label.to_owned());
        }
        ui.text(label.to_owned())
            .text_size(tokens::TEXT_SMALL)
            .font_medium()
            .text_color(pal.muted);
        clicked = c::overlay_click(ui, label, true);
    });
    clicked
}

/// Icon-only SVG button (NSH toolset buttons); `boxed` adds the bordered
/// square chrome the proxy toolbar uses, node-card favorites stay bare.
#[allow(clippy::too_many_arguments)]
fn svg_icon_button(
    ui: &mut Ui<'_>,
    app: &mut CpuiApp,
    pal: &Palette,
    key: &str,
    svg: &str,
    label: &str,
    enabled: bool,
    selected: bool,
    accent_idle: bool,
    boxed: bool,
) -> bool {
    let tint = if selected || accent_idle {
        pal.accent
    } else {
        pal.muted
    };
    let Some(bitmap) = app.assets.bitmap(key, svg, 32, Some(tint)) else {
        return false;
    };
    let mut button = ui
        .button(label.to_owned())
        .small()
        .icon(&bitmap)
        .icon_only()
        .disabled(!enabled)
        .aria_label(label.to_owned())
        .tooltip(label.to_owned());
    button = if boxed {
        button.outline()
    } else {
        button.ghost()
    };
    let r = button.response();
    c::pointer_cursor(ui, &r, enabled);
    r.clicked()
}

/// Transparent button covering its (relative) parent container; returns the
/// click. Used for whole-row/card click targets over styled content.
fn overlay_click(ui: &mut Ui<'_>, label: &str, enabled: bool) -> bool {
    c::overlay_click(ui, label, enabled)
}

#[allow(clippy::too_many_arguments)]
fn group_keycap(
    ui: &mut Ui<'_>,
    app: &mut CpuiApp,
    pal: &Palette,
    g: &Group,
    idx: usize,
    chosen: bool,
    snapshot: &Arc<Snapshot>,
    s: &Arc<Status>,
    custom_groups: &HashSet<String>,
    running: bool,
    fixed_w: bool,
) {
    let gt = &clashlite::i18n::t().groups;
    let has_members = !g.members.is_empty();
    let can_test = running && has_members && g.kind != gt.all_kind;
    let current_delay = effective_delay(g, &snapshot.groups, &snapshot.nodes);
    let tip = if g.now.is_empty() {
        format!(
            "{} · {}",
            group_kind_label(&g.kind),
            gt.node_count(g.members.len())
        )
    } else if let Some(delay) = current_delay {
        format!(
            "{} {} ({}) · {}",
            gt.current_node,
            without_flag(&g.now),
            format_delay(Some(delay)),
            gt.node_count(g.members.len())
        )
    } else {
        format!(
            "{} {} · {}",
            gt.current_node,
            without_flag(&g.now),
            gt.node_count(g.members.len())
        )
    };
    // NSH keycap tones: stamp (chosen) / rim (unchosen) micro-indicator.
    // `pal.edge` is near-invisible in dark mode, so pin the exact NSH
    // 11x2 top-left dash colors: 0x84bdfd/0x1c67ca chosen, 0x464d59/0xd7dce4 idle.
    let stamp = Color::hex(if pal.dark { 0x84bdfd } else { 0x1c67ca });
    let rim = Color::hex(if pal.dark { 0x464d59 } else { 0xd7dce4 });
    let tint = if chosen { pal.accent } else { pal.muted };
    let icon = app.assets.bitmap(&g.name, keycap_icon(g), 32, Some(tint));
    let cap = Style::row()
        .gap(8.0)
        .items_center()
        .justify_center()
        .rounded(tokens::SUBCARD_RADIUS)
        .bg(if chosen {
            pal.selected_fill
        } else {
            pal.surface
        })
        .border(1.0, if chosen { pal.selected_edge } else { pal.edge });
    let cap = if fixed_w {
        cap.w(150.0).h(38.0)
    } else {
        cap.w_fill().min_w(0.0).h(38.0)
    };
    let mut response = None;
    // NSH keycap: unchosen caps hover with `hover_fill`; the chosen cap
    // keeps its selected fill (hover only fades via the pressed look).
    let container = ui.container(cap);
    let container = if chosen {
        container
    } else {
        c::hover_fill_look(container, pal)
    };
    container.children(|ui| {
        // NSH keycap top-left micro indicator dash.
        ui.container(
            Style::default()
                .absolute()
                .left(9.0)
                .top(7.0)
                .w(11.0)
                .h(2.0)
                .rounded(3.0)
                .bg(if chosen { stamp } else { rim }),
        )
        .children(|_| {});
        if let Some(bitmap) = &icon {
            ui.image(bitmap).size(16.0, 16.0).alt(g.name.clone());
        }
        {
            // NSH keycap label is Medium in both states (chosen MEDIUM,
            // idle `weight_medium()`).
            ui.text(g.name.clone())
                .text_size(tokens::TEXT_BODY)
                .text_color(if chosen { pal.accent } else { pal.ink })
                .font_medium();
        }
        let resp = c::overlay_response(ui, &g.name, true, Some(tip.clone()));
        response = Some(resp);
    });
    let response = response.expect("keycap overlay button");
    if response.clicked() {
        app.drafts.selected_group = g.name.clone();
    }
    let _ = idx;
    // Context menu: test / unpin / copy current / custom entries.
    let is_custom = custom_groups.contains(&g.name);
    let can_custom = !s.library.busy;
    let test_id = g.name.clone();
    let unpin_id = g.name.clone();
    let copy_now = g.now.clone();
    let has_now = !g.now.is_empty();
    let testing = s.testing();
    ui.context_menu(&response).children(|ui| {
        if ui
            .menu_item(gt.test_delay)
            .disabled(!(can_test && !testing))
            .clicked()
        {
            clashlite::session::send(Message::Proxy(Request::Delay(test_id.clone())));
        }
        if g.fixed && running && ui.menu_item(gt.unpin).clicked() {
            clashlite::session::send(Message::Proxy(Request::Unpin(unpin_id.clone())));
        }
        ui.menu_separator();
        if has_now && ui.menu_item(gt.copy_current_node).clicked() {
            ui.copy_text(copy_now.clone());
            app.notify(ToastLevel::Info, gt.copied.to_owned());
        }
        if ui
            .menu_item(clashlite::i18n::t().custom.new_group)
            .disabled(!can_custom)
            .clicked()
        {
            app.drafts.open_dialog("custom");
        }
        if ui
            .menu_item(clashlite::i18n::t().custom.new_chain)
            .disabled(!can_custom)
            .clicked()
        {
            app.drafts.open_dialog("custom");
        }
        if is_custom
            && ui
                .menu_item(clashlite::i18n::t().common.edit)
                .disabled(!can_custom)
                .clicked()
        {
            app.drafts.open_dialog("custom");
        }
    });
}

// ---------------------------------------------------------------------------
// Group board
// ---------------------------------------------------------------------------

fn group_board(
    ui: &mut Ui<'_>,
    app: &mut CpuiApp,
    pal: &Palette,
    group: &Group,
    snapshot: &Arc<Snapshot>,
    s: &Arc<Status>,
    running: bool,
) {
    let gt = &clashlite::i18n::t().groups;
    let g_name = group.name.clone();
    let has_members = !group.members.is_empty();
    let can_test = running && has_members && group.kind != gt.all_kind;
    let list_view = with_groups(|state| state.list_override).unwrap_or(s.prefs.node_list_view);
    let (query, by_delay, hide, only_fav, region_sel, expanded) = with_groups(|state| {
        (
            state.queries.get(&g_name).cloned().unwrap_or_default(),
            state.sort_delay.contains(&g_name),
            state.hide_timeouts.contains(&g_name),
            state.only_favorites.contains(&g_name),
            state.regions.get(&g_name).cloned(),
            state.expanded.contains(&g_name),
        )
    });
    let group_q = query.trim().to_lowercase();

    // --- Toolbar -----------------------------------------------------------
    ui.row()
        .w(Sizing::FILL)
        .gap(12.0)
        .items_center()
        .children(|ui| {
            let mut q = query.clone();
            let search_changed = {
                // NSH search box: 32px framed surface row, search glyph
                // inside the left border, unframed input filling the rest.
                let mut changed = false;
                let search_icon = app.assets.bitmap(
                    "search",
                    include_str!("../../../assets/ui/search.svg"),
                    30,
                    Some(pal.muted),
                );
                ui.container(
                    Style::row()
                        .w((content_width(ui, app) - 280.0).max(180.0))
                        .h(32.0)
                        .px(12.0)
                        .gap(8.0)
                        .items_center()
                        .rounded(tokens::CONTROL_RADIUS)
                        .bg(pal.surface)
                        .border(1.0, pal.edge),
                )
                .children(|ui| {
                    if let Some(bitmap) = &search_icon {
                        ui.image(bitmap).size(15.0, 15.0).alt("🔍".to_owned());
                    }
                    changed = ui
                        .text_input(&mut q)
                        .placeholder(gt.search_nodes_proto.to_owned())
                        .w(Sizing::FILL)
                        .unframed()
                        .changed();
                });
                changed
            };
            if search_changed {
                with_groups(|state| {
                    if q.trim().is_empty() {
                        state.queries.remove(&g_name);
                    } else {
                        state.queries.insert(g_name.clone(), q.clone());
                    }
                });
            }
            if !q.is_empty() {
                let r = ui
                    .button("✕".to_owned())
                    .ghost()
                    .small()
                    .aria_label(clashlite::i18n::t().common.clear.to_owned())
                    .response();
                c::pointer_cursor(ui, &r, true);
                if r.clicked() {
                    with_groups(|state| {
                        state.queries.remove(&g_name);
                    });
                }
            }
            if group.fixed && running && c::compact(ui, gt.unpin, true) {
                clashlite::session::send(Message::Proxy(Request::Unpin(g_name.clone())));
            }
            // Favorite-only toggle.
            if svg_icon_button(
                ui,
                app,
                pal,
                if only_fav { "star-filled" } else { "star" },
                if only_fav {
                    ICON_STAR_FILLED
                } else {
                    ICON_STAR
                },
                gt.only_favorites,
                true,
                only_fav,
                false,
                true,
            ) {
                with_groups(|state| toggle_set(&mut state.only_favorites, &g_name));
            }
            // Sort toggle.
            if svg_icon_button(
                ui,
                app,
                pal,
                "arrow-up-down",
                ICON_SORT,
                if by_delay {
                    gt.sort_default
                } else {
                    gt.sort_delay
                },
                true,
                by_delay,
                false,
                true,
            ) {
                with_groups(|state| toggle_set(&mut state.sort_delay, &g_name));
            }
            // Hide-timeouts toggle.
            if svg_icon_button(
                ui,
                app,
                pal,
                if hide { "eye" } else { "eye-off" },
                if hide { ICON_EYE } else { ICON_EYE_OFF },
                if hide {
                    gt.show_timeouts
                } else {
                    gt.hide_timeouts
                },
                true,
                hide,
                false,
                true,
            ) {
                with_groups(|state| toggle_set(&mut state.hide_timeouts, &g_name));
            }
            // Card/list view toggle.
            if svg_icon_button(
                ui,
                app,
                pal,
                if list_view {
                    "layout-grid"
                } else {
                    "layout-list"
                },
                if list_view {
                    ICON_LAYOUT_GRID
                } else {
                    ICON_LAYOUT_LIST
                },
                if list_view {
                    gt.view_cards
                } else {
                    gt.view_list
                },
                true,
                list_view,
                false,
                true,
            ) {
                let next = !list_view;
                with_groups(|state| state.list_override = Some(next));
                clashlite::session::send(Message::Set(Change::NodeListView(next)));
            }
            // Separator + whole-group delay test (NSH: 1px, 18px tall divider).
            ui.container(Style::column().w(1.0).h(18.0).bg(pal.edge))
                .children(|_| {});
            let testing_this = s.delay_group.as_deref() == Some(g_name.as_str());
            let any_testing = s.delay_group.is_some() || s.delay_node.is_some();
            if testing_this {
                if c::icon_button(ui, pal, "✕", gt.cancel_delay, true, true) {
                    clashlite::session::send(Message::Proxy(Request::CancelDelay));
                }
            } else if svg_icon_button(
                ui,
                app,
                pal,
                "zap",
                ICON_ZAP,
                gt.test_delay,
                can_test && !any_testing,
                false,
                true,
                true,
            ) {
                clashlite::session::send(Message::Proxy(Request::Delay(g_name.clone())));
            }
        });

    // --- Body --------------------------------------------------------------
    let regions = group_regions(group, &snapshot.nodes);
    let region_valid = region_sel
        .clone()
        .filter(|r| regions.iter().any(|(code, _)| code == r));
    let members = filtered_members(
        group,
        &snapshot.nodes,
        &group_q,
        hide,
        only_fav.then_some(&s.favorites),
        region_valid.as_deref(),
        by_delay,
    );
    let total_filtered = members.len();
    let any_filter = !group_q.is_empty() || hide || only_fav || region_valid.is_some();

    if regions.len() > 1 {
        region_bar(ui, app, pal, &g_name, &regions, region_valid.as_deref());
    }

    let (win_w, win_h) = ui.window_size();
    let content_w = content_width(ui, app);
    let _ = win_w;
    let cols = if list_view {
        1
    } else {
        node_columns(content_w)
    };
    let rows = node_rows(win_h);
    let page_limit = if list_view {
        (rows.max(2) * 3 / 2).max(4)
    } else {
        cols * rows.max(2)
    };
    let more = members.len() > page_limit;
    // A lone row (fewer members than natural columns) spans the full width:
    // effective columns clamp to the member count so no empty slots remain.
    let fit_cols = if list_view || members.is_empty() {
        cols
    } else {
        cols.min(members.len())
    };
    let chains: Arc<HashSet<String>> = Arc::new(chain_names(s));

    if members.is_empty() {
        ui.container(
            Style::column()
                .w(Sizing::FILL)
                .items_center()
                .py(36.0)
                .gap(12.0),
        )
        .children(|ui| {
            ui.text(if any_filter { gt.no_match } else { gt.no_nodes }.to_owned())
                .text_size(tokens::TEXT_SMALL)
                .text_color(pal.muted);
            if any_filter && c::compact(ui, gt.clear_filters, true) {
                clear_filters(&g_name);
            }
        });
    } else if expanded {
        // NSH expanded view uses `ListViewport::Parent`: rows flow into the
        // outer page scroll, so expanding never shrinks the visible area
        // into a cramped inner box. Render directly into this column;
        // only huge groups (>120 rows) fall back to a virtualized list,
        // and then in a generous box taller than the collapsed page.
        let group_selectable = snapshot
            .groups
            .iter()
            .any(|g| g.name == g_name && g.selectable());
        let ctx = NodeCtx {
            group_name: g_name.clone(),
            group_now: group.now.clone(),
            group_fixed: group.fixed,
            group_selectable,
            snapshot: snapshot.clone(),
            status: s.clone(),
            chains: chains.clone(),
        };
        let row_count = members.len().div_ceil(fit_cols);
        if row_count > 120 {
            // `members` already borrows the group member names; slice it
            // directly instead of cloning every name for the virtual list.
            let list_height = (win_h - 320.0).clamp(560.0, 1200.0);
            let app_ref: &mut CpuiApp = app;
            ui.list(row_count)
                .estimated_row_height(if list_view { 48.0 } else { 68.0 })
                .h(list_height)
                .show(|ui, row| {
                    let start = row * fit_cols;
                    let Some(chunk) = members.get(start..(start + fit_cols).min(members.len()))
                    else {
                        return;
                    };
                    if list_view {
                        let n = &chunk[0];
                        ui.container(Style::column().w(Sizing::FILL).pb(6.0))
                            .children(|ui| {
                                node_row(ui, app_ref, pal, &ctx, n, running);
                            });
                    } else {
                        ui.row().w(Sizing::FILL).gap(8.0).pb(8.0).children(|ui| {
                            for n in chunk {
                                ui.container(Style::column().fill().min_w(0.0)).children(|ui| {
                                    node_card(ui, app_ref, pal, &ctx, n, running);
                                });
                            }
                            for _ in chunk.len()..fit_cols {
                                ui.container(Style::column().fill().min_w(0.0)).children(|_| {});
                            }
                        });
                    }
                });
        } else if list_view {
            ui.column().w(Sizing::FILL).gap(6.0).children(|ui| {
                for n in members.iter() {
                    node_row(ui, app, pal, &ctx, n, running);
                }
            });
        } else {
            let mut at = 0;
            while at < members.len() {
                let chunk = &members[at..(at + fit_cols).min(members.len())];
                ui.row().w(Sizing::FILL).gap(8.0).pb(8.0).children(|ui| {
                    for n in chunk {
                        ui.container(Style::column().fill().min_w(0.0)).children(|ui| {
                            node_card(ui, app, pal, &ctx, n, running);
                        });
                    }
                    for _ in chunk.len()..fit_cols {
                        ui.container(Style::column().fill().min_w(0.0)).children(|_| {});
                    }
                });
                at += fit_cols;
            }
        }
    } else if list_view {
        let group_selectable = snapshot
            .groups
            .iter()
            .any(|g| g.name == g_name && g.selectable());
        ui.column().w(Sizing::FILL).gap(6.0).children(|ui| {
            let ctx = NodeCtx {
                group_name: g_name.clone(),
                group_now: group.now.clone(),
                group_fixed: group.fixed,
                group_selectable,
                snapshot: snapshot.clone(),
                status: s.clone(),
                chains: chains.clone(),
            };
            for n in members.iter().take(page_limit) {
                node_row(ui, app, pal, &ctx, n, running);
            }
        });
    } else {
        let group_selectable = snapshot
            .groups
            .iter()
            .any(|g| g.name == g_name && g.selectable());
        let ctx = NodeCtx {
            group_name: g_name.clone(),
            group_now: group.now.clone(),
            group_fixed: group.fixed,
            group_selectable,
            snapshot: snapshot.clone(),
            status: s.clone(),
            chains: chains.clone(),
        };
        let mut at = 0;
        while at < members.len().min(page_limit) {
            let chunk = &members[at..(at + cols).min(members.len().min(page_limit))];
            ui.row().w(Sizing::FILL).gap(8.0).children(|ui| {
                for n in chunk {
                    ui.container(Style::column().fill().min_w(0.0)).children(|ui| {
                        node_card(ui, app, pal, &ctx, n, running);
                    });
                }
                // Single-row grids fill the width (no trailing empty slots);
                // multi-row grids keep column alignment with fillers.
                let fill_to = if members.len().min(page_limit) <= cols {
                    chunk.len()
                } else {
                    cols
                };
                for _ in chunk.len()..fill_to {
                    ui.container(Style::column().fill()).children(|_| {});
                }
            });
            at += cols;
        }
    }

    if more {
        let label = if expanded { gt.collapse } else { gt.expand };
        if expand_toggle_button(ui, pal, label) {
            with_groups(|state| toggle_set(&mut state.expanded, &g_name));
        }
    }

    // Footer: current node chip (click clears filters) + ratio.
    c::divider(ui, pal);
    ui.row()
        .w(Sizing::FILL)
        .gap(8.0)
        .items_center()
        .children(|ui| {
            if !group.now.is_empty() {
                ui.text(gt.current_node.to_owned())
                    .text_size(tokens::TEXT_SMALL)
                    .text_color(pal.muted);
                let flag = node_flag(
                    &group.now,
                    snapshot.nodes.get(&group.now).map(|v| v.kind.as_str()),
                );
                let shown = if flag.is_some() {
                    without_flag(&group.now).to_owned()
                } else {
                    group.now.clone()
                };
                // NSH footer chip: 26px, 6px radius, selected fill, no
                // border, accent Medium label (flag emoji separate).
                ui.container(
                    Style::row()
                        .h(26.0)
                        .px(8.0)
                        .gap(4.0)
                        .items_center()
                        .rounded(tokens::CHIP_RADIUS)
                        .bg(pal.selected_fill),
                )
                .children(|ui| {
                    if let Some(flag) = &flag {
                        ui.text(flag.clone()).text_size(tokens::TEXT_SMALL);
                    }
                    ui.text(shown.clone())
                        .text_size(tokens::TEXT_SMALL)
                        .text_color(pal.accent)
                        .font_medium();
                    if overlay_click(
                        ui,
                        &format!("{} {}", gt.current_node, without_flag(&group.now)),
                        true,
                    ) {
                        clear_filters(&g_name);
                    }
                });
            }
            ui.spacer();
            ui.text(gt.nodes_ratio(total_filtered, group.members.len()))
                .text_size(tokens::TEXT_SMALL)
                .text_color(pal.muted);
        });
}

fn content_width(ui: &Ui<'_>, app: &CpuiApp) -> f32 {
    let (win_w, _) = ui.window_size();
    let sidebar_w = if app.sidebar_collapsed || win_w < tokens::NARROW_WINDOW {
        tokens::SIDEBAR_COLLAPSED_WIDTH
    } else {
        tokens::SIDEBAR_WIDTH
    };
    // Shell content is capped at CONTENT_MAX_WIDTH inside 20px side padding
    // (`shell.rs` uses `px(20.0)`), so subtract 40px to avoid right-edge clipping.
    (win_w - sidebar_w - 40.0).clamp(200.0, tokens::CONTENT_MAX_WIDTH)
}

/// Show-all / collapse toggle for the node grid matching NSH's comfortable button.
fn expand_toggle_button(ui: &mut Ui<'_>, pal: &Palette, label: &str) -> bool {
    let mut clicked = false;
    c::hover_fill_look(
        ui.container(
            Style::row()
                .h(36.0)
                .px(22.0)
                .items_center()
                .justify_center()
                .rounded(tokens::CONTROL_RADIUS)
                .bg(pal.control)
                .border(1.0, pal.edge),
        ),
        pal,
    )
    .children(|ui| {
        ui.text(label.to_owned())
            .text_size(tokens::TEXT_SMALL)
            .font_medium()
            .text_color(pal.ink);
        let resp = c::overlay_response(ui, label, true, None);
        if resp.hovered() {
            ui.set_cursor(CursorIcon::Pointer);
        }
        clicked = resp.clicked();
    });
    clicked
}

fn clear_filters(group_name: &str) {
    with_groups(|state| {
        state.queries.remove(group_name);
        state.regions.remove(group_name);
        state.hide_timeouts.remove(group_name);
        state.only_favorites.remove(group_name);
    });
}

// ---------------------------------------------------------------------------
// Region shortcut bar + "more regions" panel
// ---------------------------------------------------------------------------

fn region_chip_label(code: &str) -> String {
    format!("{} {}", flag_emoji(code), region_short_label(code))
}

/// Plain region chip (NSH region bar): selected gets the pale selected fill
/// with accent Medium text and no border; unselected is bare muted text.
fn region_chip(ui: &mut Ui<'_>, pal: &Palette, label: &str, selected: bool) -> bool {
    let transparent = Color::hex(0x000000).alpha(0.0);
    let mut clicked = false;
    let container = ui.container(
        Style::row()
            .h(26.0)
            .px(10.0)
            .items_center()
            .rounded(tokens::CONTROL_RADIUS)
            .bg(if selected {
                pal.selected_fill
            } else {
                transparent
            }),
    );
    let container = if selected {
        container
    } else {
        c::hover_fill_look(container, pal)
    };
    container.children(|ui| {
        if selected {
            ui.text(label.to_owned())
                .text_size(tokens::TEXT_SMALL)
                .text_color(pal.accent)
                .font_medium();
        } else {
            ui.text(label.to_owned())
                .text_size(tokens::TEXT_SMALL)
                .text_color(pal.muted);
        }
        clicked = overlay_click(ui, label, true);
    });
    clicked
}

fn region_bar(
    ui: &mut Ui<'_>,
    app: &mut CpuiApp,
    pal: &Palette,
    group_name: &str,
    regions: &[(String, usize)],
    selected: Option<&str>,
) {
    let gt = &clashlite::i18n::t().groups;
    let ordered = ordered_regions(regions);
    let avail = content_width(ui, app);
    let layout = compute_shortcut_layout(
        &ordered,
        selected,
        avail,
        gt.all_regions,
        gt.more_regions,
        region_short_label,
    );
    ui.row().gap(4.0).items_center().flex_wrap().children(|ui| {
        if region_chip(ui, pal, gt.all_regions, selected.is_none()) {
            with_groups(|state| {
                state.regions.remove(group_name);
                state.region_panel_open = false;
            });
        }
        for code in &layout.visible {
            let active = selected == Some(code.as_str());
            let label = region_chip_label(code);
            if region_chip(ui, pal, &label, active) {
                with_groups(|state| {
                    if active {
                        state.regions.remove(group_name);
                    } else {
                        state.regions.insert(group_name.to_owned(), code.clone());
                    }
                    state.region_panel_open = false;
                });
            }
        }
        if layout.show_more {
            let open = with_groups(|state| state.region_panel_open);
            let r = ui
                .button(gt.more_regions.to_owned())
                .ghost()
                .small()
                .aria_label(gt.more_regions.to_owned())
                .response();
            c::pointer_cursor(ui, &r, true);
            if r.clicked() {
                with_groups(|state| state.region_panel_open = !state.region_panel_open);
            }
            let _ = open;
        }
    });

    let panel_open = with_groups(|state| state.region_panel_open);
    if panel_open && layout.show_more {
        region_panel(ui, pal, group_name, &ordered, selected);
    }
    let _ = app;
}

fn region_panel(
    ui: &mut Ui<'_>,
    pal: &Palette,
    group_name: &str,
    ordered: &[String],
    selected: Option<&str>,
) {
    let gt = &clashlite::i18n::t().groups;
    c::card_tinted(ui, pal, pal.surface_alt, pal.edge, |ui| {
        let mut query = with_groups(|state| state.region_query.clone());
        if c::search_field(ui, pal, &mut query, gt.search_regions) {
            with_groups(|state| state.region_query = query.clone());
        }
        let groups = grouped_filtered_regions(ordered, &query);
        if groups.is_empty() {
            ui.text(gt.no_region_match.to_owned())
                .text_size(tokens::TEXT_SMALL)
                .text_color(pal.muted);
        }
        for (continent, codes) in groups {
            ui.text(continent.label().to_owned())
                .text_size(tokens::TEXT_CAPTION)
                .font_semibold()
                .text_color(pal.muted);
            ui.row().gap(4.0).flex_wrap().items_center().children(|ui| {
                for code in &codes {
                    let active = selected == Some(code.as_str());
                    let label = format!("{} {}", flag_emoji(code), region_display_name(code));
                    if c::filter_chip(ui, pal, &label, active, true) {
                        with_groups(|state| {
                            if active {
                                state.regions.remove(group_name);
                            } else {
                                state.regions.insert(group_name.to_owned(), code.clone());
                            }
                            state.region_panel_open = false;
                            state.region_query.clear();
                        });
                    }
                }
            });
        }
    });
}

// ---------------------------------------------------------------------------
// Node card / row, delay badge, context menu, detail dialog
// ---------------------------------------------------------------------------

struct NodeCtx {
    group_name: String,
    group_now: String,
    group_fixed: bool,
    group_selectable: bool,
    snapshot: Arc<Snapshot>,
    status: Arc<Status>,
    chains: Arc<HashSet<String>>,
}

fn node_meta(ctx: &NodeCtx, name: &str) -> (bool, String, bool) {
    match ctx.snapshot.nodes.get(name) {
        Some(meta) => (true, meta.kind.clone(), meta.udp),
        None => (false, name.to_owned(), false),
    }
}

fn node_card(
    ui: &mut Ui<'_>,
    app: &mut CpuiApp,
    pal: &Palette,
    ctx: &NodeCtx,
    n: &str,
    running: bool,
) {
    let (_, kind, udp) = node_meta(ctx, n);
    let selected = ctx.group_now == n;
    let enabled = running && ctx.group_selectable;
    let flag = node_flag(n, ctx.snapshot.nodes.get(n).map(|v| v.kind.as_str()));
    let shown = if flag.is_some() { without_flag(n) } else { n };
    let is_chain = ctx.chains.contains(n);
    let bg = if selected {
        pal.selected_fill
    } else {
        pal.surface_alt
    };
    let border = if selected {
        pal.selected_edge
    } else {
        pal.edge
    };

    let mut name_response = None;
    // NSH node card: hover_fill, or the selected fill when already chosen.
    let container = ui.container(
        Style::row()
            .w(Sizing::FILL)
            .min_w(0.0)
            .h(60.0)
            .rounded(tokens::SUBCARD_RADIUS)
            .bg(bg)
            .border(1.0, border)
            .items_center()
            .overflow_hidden(),
    );
    let container = if enabled {
        if selected {
            c::hover_look(container, pal.selected_fill, Some(tokens::PRESSED_OPACITY))
        } else {
            c::hover_fill_look(container, pal)
        }
    } else {
        container
    };
    container.children(|ui| {
        // NSH selected card: 3px accent bar inside the card's left edge.
        if selected {
            ui.container(
                Style::default()
                    .w(3.0)
                    .h(30.0)
                    .ml(3.0)
                    .rounded(tokens::PILL_RADIUS)
                    .bg(pal.accent),
            )
            .children(|_| {});
        }
        ui.container(
            Style::column()
                .fill()
                .min_w(0.0)
                .h(Sizing::FILL)
                .justify_center()
                .px(12.0)
                .gap(4.0),
        )
        .children(|ui| {
            // Top: check / flag / name (select target) + star pinned top-right.
            ui.row()
                .w(Sizing::FILL)
                .min_w(0.0)
                .gap(6.0)
                .items_center()
                .children(|ui| {
                    ui.row()
                        .fill()
                        .min_w(0.0)
                        .gap(4.0)
                        .items_center()
                        .overflow_hidden()
                        .children(|ui| {
                            if selected {
                                selected_mark(ui, app, pal, ctx.group_fixed);
                            }
                            if let Some(flag) = &flag {
                                ui.text(flag.clone()).text_size(tokens::TEXT_BODY);
                            }
                            ui.text(shown.to_owned())
                                .text_size(tokens::TEXT_SMALL)
                                .text_color(pal.ink)
                                .font_bold()
                                .truncate();
                            let resp = c::overlay_response(ui, shown, enabled, None);
                            if resp.clicked() && enabled {
                                clashlite::session::send(Message::Proxy(Request::Select(
                                    ctx.group_name.clone(),
                                    n.to_owned(),
                                )));
                            }
                            name_response = Some(resp);
                        });
                    fav_button(ui, app, pal, ctx, n);
                });
            // Bottom (NSH node card): meta row with 6px gaps flexes against
            // delay badge, leaving full width for protocol tags.
            ui.row()
                .w(Sizing::FILL)
                .gap(8.0)
                .items_center()
                .children(|ui| {
                    ui.row().gap(6.0).items_center().children(|ui| {
                        ui.text(kind.clone())
                            .text_size(tokens::TEXT_CAPTION)
                            .text_color(pal.muted);
                        if is_chain {
                            c::tag(ui, pal, clashlite::i18n::t().custom.chain_tag, pal.accent);
                        }
                        if udp {
                            ui.text("UDP".to_owned())
                                .text_size(tokens::TEXT_CAPTION)
                                .text_color(pal.muted);
                        } else if is_chain {
                            ui.text(clashlite::i18n::t().custom.chain_no_udp.to_owned())
                                .text_size(tokens::TEXT_CAPTION)
                                .text_color(pal.muted);
                        }
                    });
                    ui.spacer();
                    delay_badge(ui, pal, ctx, n, running);
                });
        });
    });
    if let Some(resp) = &name_response {
        node_context_menu(ui, app, pal, resp, ctx, n, running, enabled, selected);
    }
}

fn node_row(
    ui: &mut Ui<'_>,
    app: &mut CpuiApp,
    pal: &Palette,
    ctx: &NodeCtx,
    n: &str,
    running: bool,
) {
    let (_, kind, udp) = node_meta(ctx, n);
    let selected = ctx.group_now == n;
    let enabled = running && ctx.group_selectable;
    let flag = node_flag(n, ctx.snapshot.nodes.get(n).map(|v| v.kind.as_str()));
    let shown = if flag.is_some() { without_flag(n) } else { n };
    let is_chain = ctx.chains.contains(n);
    let bg = if selected {
        pal.selected_fill
    } else {
        pal.surface_alt
    };
    let border = if selected {
        pal.selected_edge
    } else {
        pal.edge
    };

    let mut name_response = None;
    // NSH node row: hover_fill, or the selected fill when already chosen.
    let container = ui.container(
        Style::row()
            .w(Sizing::FILL)
            .min_w(0.0)
            .h(42.0)
            .rounded(tokens::CONTROL_RADIUS)
            .bg(bg)
            .border(1.0, border)
            .items_center()
            .overflow_hidden(),
    );
    let container = if enabled {
        if selected {
            c::hover_look(container, pal.selected_fill, Some(tokens::PRESSED_OPACITY))
        } else {
            c::hover_fill_look(container, pal)
        }
    } else {
        container
    };
    container.children(|ui| {
        // NSH selected row: thin accent bar inside the tile's left edge.
        if selected {
            ui.container(
                Style::default()
                    .w(3.0)
                    .h(22.0)
                    .ml(3.0)
                    .rounded(tokens::PILL_RADIUS)
                    .bg(pal.accent),
            )
            .children(|_| {});
        }
        ui.row()
            .fill()
            .min_w(0.0)
            .items_center()
            .px(12.0)
            .gap(10.0)
            .children(|ui| {
                ui.row()
                    .fill()
                    .min_w(0.0)
                    .gap(8.0)
                    .items_center()
                    .overflow_hidden()
                    .children(|ui| {
                        if selected {
                            selected_mark(ui, app, pal, ctx.group_fixed);
                        }
                        if let Some(flag) = &flag {
                            ui.text(flag.clone()).text_size(tokens::TEXT_BODY);
                        }
                        ui.text(shown.to_owned())
                            .text_size(tokens::TEXT_SMALL)
                            .text_color(pal.ink)
                            .font_bold()
                            .truncate();
                        let resp = c::overlay_response(ui, shown, enabled, None);
                        if resp.clicked() && enabled {
                            clashlite::session::send(Message::Proxy(Request::Select(
                                ctx.group_name.clone(),
                                n.to_owned(),
                            )));
                        }
                        name_response = Some(resp);
                    });
                // NSH list row meta group: 8px gaps inside the group, the
                // outer row's 10px gaps separate it from favorite/badge.
                ui.row().gap(8.0).items_center().children(|ui| {
                    ui.text(kind.clone())
                        .text_size(tokens::TEXT_CAPTION)
                        .text_color(pal.muted);
                    if is_chain {
                        c::tag(ui, pal, clashlite::i18n::t().custom.chain_tag, pal.accent);
                    }
                    if udp {
                        ui.text("UDP".to_owned())
                            .text_size(tokens::TEXT_CAPTION)
                            .text_color(pal.muted);
                    } else if is_chain {
                        ui.text(clashlite::i18n::t().custom.chain_no_udp.to_owned())
                            .text_size(tokens::TEXT_CAPTION)
                            .text_color(pal.muted);
                    }
                });
                fav_button(ui, app, pal, ctx, n);
                delay_badge(ui, pal, ctx, n, running);
            });
    });
    if let Some(resp) = &name_response {
        node_context_menu(ui, app, pal, resp, ctx, n, running, enabled, selected);
    }
}

/// Selected-node mark: 13px SVG check (selectable group) or pin (fixed
/// group) in accent, matching NSH `node_card`.
fn selected_mark(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette, fixed: bool) {
    let (key, svg) = if fixed {
        ("pin", include_str!("../../../assets/ui/pin.svg"))
    } else {
        ("check", include_str!("../../../assets/ui/check.svg"))
    };
    match app.assets.bitmap(key, svg, 26, Some(pal.accent)) {
        Some(bitmap) => {
            ui.image(&bitmap).size(13.0, 13.0).alt(key.to_owned());
        }
        None => {
            ui.text(if fixed { "📌" } else { "✓" }.to_owned())
                .text_size(tokens::TEXT_SMALL)
                .text_color(pal.accent);
        }
    }
}

fn fav_button(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette, ctx: &NodeCtx, n: &str) {
    let gt = &clashlite::i18n::t().groups;
    let is_fav = ctx.status.favorites.contains(n);
    // Pinned 22×22 box with a 14px star so favorites align in one column
    // across cards and list rows (NSH `FAV_BUTTON_WIDTH`).
    let tint = if is_fav { pal.accent } else { pal.muted };
    let bitmap = app.assets.bitmap(
        if is_fav { "star-filled" } else { "star" },
        if is_fav { ICON_STAR_FILLED } else { ICON_STAR },
        28,
        Some(tint),
    );
    let mut clicked = false;
    // NSH `icon_button` favorite: selected (filled star) carries the
    // selected fill + edge; idle is bare until hover_fill on hover.
    let mut fav_style = Style::row()
        .w(22.0)
        .h(22.0)
        .items_center()
        .justify_center()
        .rounded(tokens::CHIP_RADIUS);
    if is_fav {
        fav_style = fav_style
            .bg(pal.selected_fill)
            .border(1.0, pal.selected_edge);
    }
    let container = ui.container(fav_style);
    let container = if is_fav {
        c::hover_look(container, pal.selected_fill, Some(tokens::PRESSED_OPACITY))
    } else {
        c::hover_fill_look(container, pal)
    };
    container.children(|ui| {
        if let Some(bitmap) = &bitmap {
            ui.image(bitmap)
                .size(14.0, 14.0)
                .alt(gt.favorite_toggle.to_owned());
        }
        clicked = overlay_click(ui, gt.favorite_toggle, true);
    });
    if clicked {
        clashlite::session::send(Message::Proxy(Request::ToggleFavorite(n.to_owned())));
    }
}

fn delay_badge(ui: &mut Ui<'_>, pal: &Palette, ctx: &NodeCtx, n: &str, running: bool) {
    let gt = &clashlite::i18n::t().groups;
    let s = &ctx.status;
    let group_testing = s.delay_group.as_deref() == Some(ctx.group_name.as_str());
    let busy = s.delay_node.as_deref() == Some(n);
    let any_testing = s.delay_group.is_some() || s.delay_node.is_some();
    let ms = ctx.snapshot.nodes.get(n).and_then(|v| v.delay);
    let pending = is_probe_pending(busy, group_testing, ms);
    let can_probe = running && !any_testing;
    let color = delay_color(pal, ms);
    // NSH delay badge (`DELAY_BADGE_WIDTH` 72 + 6px padding in every state,
    // hover paints ink at 18/255 alpha): fixed width keeps the sibling
    // favorite star in one column, including while testing.
    let container = ui.container(
        Style::row()
            .w(72.0)
            .items_center()
            .justify_end()
            .px(6.0)
            .h(22.0)
            .rounded(tokens::CHIP_RADIUS),
    );
    let container = if can_probe && !pending {
        c::hover_look(
            container,
            pal.ink.alpha(18.0 / 255.0),
            Some(tokens::PRESSED_OPACITY),
        )
    } else {
        container
    };
    container.children(|ui| {
        if pending {
            // 12px accent spinner (NSH LOADER `animate_spin`): keep the
            // frame loop alive while probing, then draw a rotating 270°
            // round-cap arc on a 12x12 canvas instead of 'testing' text.
            ui.request_repaint();
            let accent = pal.accent;
            let elapsed_ms = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() % 1000)
                .unwrap_or(0) as f32;
            let phase = elapsed_ms * (std::f32::consts::TAU / 1000.0);
            let start = phase - std::f32::consts::FRAC_PI_2;
            ui.canvas(12.0, 12.0).paint(move |p| {
                let (cx, cy, r) = (6.0_f32, 6.0_f32, 4.2_f32);
                let span = std::f32::consts::TAU * 0.75;
                let steps = 24;
                let mut path = Path::new();
                for i in 0..=steps {
                    let a = start + span * i as f32 / steps as f32;
                    let (sin, cos) = a.sin_cos();
                    let (x, y) = (cx + r * cos, cy + r * sin);
                    if i == 0 {
                        path.move_to(x, y);
                    } else {
                        path.line_to(x, y);
                    }
                }
                p.stroke_path(&path, StrokeStyle::new(1.6).cap(LineCap::Round), accent);
            });
        } else {
            ui.text(format_delay(ms))
                .text_size(tokens::TEXT_CAPTION)
                .text_color(color)
                .font_medium()
                .tabular_nums(true);
        }
        if overlay_click(ui, gt.test_delay, can_probe && !pending) {
            clashlite::session::send(Message::Proxy(Request::NodeDelay(n.to_owned())));
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn node_context_menu(
    ui: &mut Ui<'_>,
    app: &mut CpuiApp,
    _pal: &Palette,
    target: &Response,
    ctx: &NodeCtx,
    n: &str,
    running: bool,
    enabled: bool,
    selected: bool,
) {
    let gt = &clashlite::i18n::t().groups;
    let can_test = running && !ctx.status.testing();
    let can_custom = !ctx.status.library.busy;
    let group_name = ctx.group_name.clone();
    let node_name = n.to_owned();
    ui.context_menu(target).children(|ui| {
        if ui
            .menu_item(gt.select_node)
            .disabled(!(enabled && !selected))
            .clicked()
        {
            clashlite::session::send(Message::Proxy(Request::Select(
                group_name.clone(),
                node_name.clone(),
            )));
        }
        if ui.menu_item(gt.test_delay).disabled(!can_test).clicked() {
            clashlite::session::send(Message::Proxy(Request::NodeDelay(node_name.clone())));
        }
        if ui.menu_item(gt.favorite_toggle).clicked() {
            clashlite::session::send(Message::Proxy(Request::ToggleFavorite(node_name.clone())));
        }
        ui.menu_separator();
        if ui.menu_item(gt.copy_node_name).clicked() {
            ui.copy_text(node_name.clone());
            app.notify(ToastLevel::Info, gt.copied.to_owned());
        }
        if ui.menu_item(gt.node_details).clicked() {
            with_groups(|state| {
                state.detail = Some((group_name.clone(), node_name.clone()));
            });
        }
        ui.menu_separator();
        if ui
            .menu_item(clashlite::i18n::t().custom.new_group)
            .disabled(!can_custom)
            .clicked()
        {
            app.drafts.open_dialog("custom");
        }
    });
}

fn detail_dialog(
    ui: &mut Ui<'_>,
    app: &mut CpuiApp,
    pal: &Palette,
    s: &Status,
    snapshot: &Arc<Snapshot>,
    running: bool,
) {
    let Some((group_name, node_name)) = with_groups(|state| state.detail.clone()) else {
        return;
    };
    let gt = &clashlite::i18n::t().groups;
    let meta = snapshot.nodes.get(&node_name);
    let group = snapshot.groups.iter().find(|g| g.name == group_name);
    let selected = group.is_some_and(|g| g.now == node_name);
    let flag = node_flag(&node_name, meta.map(|v| v.kind.as_str()));
    let shown = if flag.is_some() {
        without_flag(&node_name).to_owned()
    } else {
        node_name.clone()
    };
    let region_code = node_region_code(&node_name, meta.map(|v| v.kind.as_str()))
        .filter(|c| !c.is_empty())
        .unwrap_or_else(|| "—".into());
    let protocol = meta.map_or("—", |v| v.kind.as_str()).to_owned();
    let udp = if meta.is_some_and(|v| v.udp) {
        clashlite::i18n::t().common.on.to_owned()
    } else {
        clashlite::i18n::t().common.off.to_owned()
    };
    let delay = match meta.and_then(|v| v.delay) {
        None => gt.untested.to_owned(),
        other => format_delay(other),
    };
    let state_text = if selected {
        gt.detail_active
    } else {
        gt.detail_idle
    };
    let any_testing = s.delay_group.is_some() || s.delay_node.is_some();
    let can_test = running && !any_testing;

    c::overlay_panel(ui, pal, 440.0, |ui| {
        c::card_title(ui, pal, &shown);
        c::b4_info_row(ui, pal, gt.detail_group, &group_name);
        c::b4_info_row(ui, pal, gt.detail_protocol, &protocol);
        c::b4_info_row(ui, pal, gt.detail_udp, &udp);
        c::b4_info_row(ui, pal, gt.detail_region, &region_code);
        c::b4_info_row(ui, pal, gt.detail_delay, &delay);
        c::b4_info_row(ui, pal, gt.detail_selected, state_text);
        c::dialog_footer(ui, pal, |ui| {
            if c::compact(ui, gt.copy_node_name, true) {
                ui.copy_text(node_name.clone());
                app.notify(ToastLevel::Info, gt.copied.to_owned());
            }
            if c::compact(ui, gt.test_delay, can_test) {
                clashlite::session::send(Message::Proxy(Request::NodeDelay(node_name.clone())));
            }
            if c::primary_action(ui, clashlite::i18n::t().common.close, true) {
                with_groups(|state| state.detail = None);
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use clashlite::preferences::Preferences;
    use cpui_test::{Harness, Role};

    fn node(kind: &str, delay: Option<u64>) -> Node {
        Node {
            kind: kind.into(),
            udp: true,
            delay,
        }
    }

    fn snap_with_many() -> Snapshot {
        let mut nodes = BTreeMap::new();
        let mut members = Vec::new();
        for i in 0..50 {
            let name = format!("🇭🇰 HK node {i:02}");
            members.push(name.clone());
            let delay = match i % 3 {
                0 => Some(42),
                1 => Some(180),
                _ => Some(0),
            };
            nodes.insert(name, node("Shadowsocks", delay));
        }
        // A US node for region filtering.
        nodes.insert("US 01".into(), node("Vmess", Some(320)));
        members.push("US 01".into());
        Snapshot {
            groups: vec![
                Group {
                    name: "Proxy".into(),
                    kind: "Selector".into(),
                    now: "🇭🇰 HK node 00".into(),
                    members: members.clone(),
                    ..Default::default()
                },
                Group {
                    name: "Auto".into(),
                    kind: "URLTest".into(),
                    now: "US 01".into(),
                    members: vec!["US 01".into()],
                    ..Default::default()
                },
            ],
            nodes,
            mode: ProxyMode::Rule,
            ..Snapshot::default()
        }
    }

    fn app_with_running() -> CpuiApp {
        let prefs = Preferences {
            page: Page::Proxy,
            node_list_view: false,
            ..Preferences::default()
        };
        let mut s = Status {
            phase: Phase::Running,
            yaml: "test.yaml".into(),
            available: true,
            version: "test".into(),
            mode: ProxyMode::Rule,
            ..Status::default()
        };
        s.prefs = prefs;
        CpuiApp::for_test_with_status(Arc::new(s))
    }

    #[test]
    fn model_helpers_match_nsh() {
        assert_eq!(node_columns(520.0), 2);
        assert_eq!(node_columns(750.0), 4);
        assert_eq!(node_columns(1330.0), 7);
        assert!(is_probe_pending(false, true, None));
        assert!(!is_probe_pending(false, true, Some(42)));
        assert!(is_probe_pending(true, false, Some(42)));
        let ordered = ordered_regions(&[
            ("US".into(), 3),
            ("HK".into(), 9),
            ("ZZ".into(), 1),
            ("".into(), 2),
        ]);
        assert_eq!(ordered, ["HK", "US", "ZZ", ""]);
        let layout = compute_shortcut_layout(
            &["HK".into(), "SG".into(), "US".into()],
            None,
            1000.0,
            "All",
            "More",
            |c| c.to_owned(),
        );
        assert!(!layout.show_more);
        assert_eq!(layout.visible.len(), 3);
        let narrow = compute_shortcut_layout(
            &["HK".into(), "SG".into(), "US".into(), "JP".into()],
            Some("JP"),
            200.0,
            "All",
            "More",
            |c| c.to_owned(),
        );
        assert!(narrow.show_more);
        assert!(narrow.visible.iter().any(|c| c == "JP"));
    }

    #[test]
    fn borrowed_group_views_preserve_selection_and_fallbacks() {
        fn group(name: &str, members: &[&str]) -> Group {
            Group {
                name: name.into(),
                kind: "Selector".into(),
                members: members.iter().map(|m| (*m).to_string()).collect(),
                ..Default::default()
            }
        }
        fn nodes(names: &[&str]) -> BTreeMap<String, Node> {
            names
                .iter()
                .map(|n| (n.to_string(), node("Shadowsocks", Some(1))))
                .collect()
        }
        fn member_names(g: &Group) -> Vec<&str> {
            g.members.iter().map(String::as_str).collect()
        }

        let snap = Snapshot {
            groups: vec![
                group("Proxy", &["b", "a"]),
                group(clashlite::proxy::GLOBAL, &["a"]),
                group("Auto", &["a"]),
            ],
            nodes: nodes(&["a", "b"]),
            ..Snapshot::default()
        };
        // Global mode prefers GLOBAL and borrows it instead of cloning members.
        let global = global_group(&snap, "All", "AllKind").unwrap();
        assert!(matches!(&global, Cow::Borrowed(g) if std::ptr::eq(*g, &snap.groups[1])));
        // Rule mode hides GLOBAL, keeps snapshot order, and borrows each group.
        let visible = visible_groups(&snap, "All", "AllKind");
        let names: Vec<&str> = visible.iter().map(|g| g.name.as_str()).collect();
        assert_eq!(names, ["Proxy", "Auto"]);
        assert!(matches!(&visible[0], Cow::Borrowed(g) if std::ptr::eq(*g, &snap.groups[0])));
        assert!(matches!(&visible[1], Cow::Borrowed(g) if std::ptr::eq(*g, &snap.groups[2])));
        // Without GLOBAL, global mode falls back to the first group (borrowed).
        let no_global = Snapshot {
            groups: vec![group("Proxy", &["a"])],
            nodes: nodes(&["a"]),
            ..Snapshot::default()
        };
        let global = global_group(&no_global, "All", "AllKind").unwrap();
        assert!(matches!(&global, Cow::Borrowed(g) if std::ptr::eq(*g, &no_global.groups[0])));
        // With no groups, both modes fall back to the owned synthetic group
        // whose members are the node keys in map order.
        let bare = Snapshot {
            groups: vec![],
            nodes: nodes(&["b", "a"]),
            ..Snapshot::default()
        };
        let global = global_group(&bare, "All", "AllKind").unwrap();
        assert!(matches!(&global, Cow::Owned(g) if g.name == "All"
                && g.kind == "AllKind"
                && member_names(g) == ["a", "b"]));
        let visible = visible_groups(&bare, "All", "AllKind");
        assert_eq!(visible.len(), 1);
        assert!(matches!(&visible[0], Cow::Owned(g) if member_names(g) == ["a", "b"]));
        // Empty snapshot yields no group in either mode.
        let empty = Snapshot::default();
        assert!(global_group(&empty, "All", "AllKind").is_none());
        assert!(visible_groups(&empty, "All", "AllKind").is_empty());
    }

    #[test]
    fn groups_virtualized_list_view_renders_first_rows() {
        reset_for_test();
        let mut nodes = BTreeMap::new();
        let mut members = Vec::new();
        for i in 0..130 {
            let name = format!("node {i:03}");
            members.push(name.clone());
            nodes.insert(name, node("Shadowsocks", Some(42)));
        }
        clashlite::session::note_groups(Ok(Snapshot {
            groups: vec![Group {
                name: "Proxy".into(),
                kind: "Selector".into(),
                members,
                ..Default::default()
            }],
            nodes,
            ..Snapshot::default()
        }));
        let mut harness = Harness::new(app_with_running());
        harness.resize(1200, 900);
        let gt = &clashlite::i18n::t().groups;
        harness.click(Role::Button, gt.view_list);
        harness.frame();
        harness.click(Role::Button, gt.expand);
        harness.frame();
        assert!(harness.find(Role::Button, "node 000").is_some());
        assert!(harness.find(Role::Button, gt.collapse).is_some());
    }

    #[test]
    fn groups_card_list_views_and_filters() {
        reset_for_test();
        clashlite::session::note_groups(Ok(snap_with_many()));
        let mut harness = Harness::new(app_with_running());
        harness.resize(1200, 900);
        let strings = clashlite::i18n::t();
        let gt = &strings.groups;
        // Keycaps + first node card (HK node 00 is the current selection).
        assert!(harness.find(Role::Button, "Proxy").is_some());
        assert!(harness.find(Role::Button, "Auto").is_some());
        assert!(harness.find(Role::Button, "HK node 00").is_some());
        // Collapsed card grid: expand button present (51 members > page limit).
        assert!(harness.find(Role::Button, gt.expand).is_some());
        // Switch to list view via the toolbar layout toggle.
        harness.click(Role::Button, gt.view_list);
        harness.frame();
        assert!(harness.find(Role::Button, "HK node 00").is_some());
        assert!(harness.find(Role::Button, gt.view_cards).is_some());
        // Back to cards.
        harness.click(Role::Button, gt.view_cards);
        harness.frame();
        // Expand all → virtualized list renders the first rows.
        harness.click(Role::Button, gt.expand);
        harness.frame();
        assert!(harness.find(Role::Button, "HK node 00").is_some());
        assert!(harness.find(Role::Button, gt.collapse).is_some());
        // Region filter: HK chip exists; clicking it keeps HK nodes.
        let hk_chip = format!(
            "🇭🇰 {}",
            crate::ui_cpui::pages::groups::region_short_label("HK")
        );
        assert!(harness.find(Role::Button, &hk_chip).is_some());
        harness.click(Role::Button, &hk_chip);
        harness.frame();
        assert!(harness.find(Role::Button, "HK node 00").is_some());
        // Switch groups via keycap.
        harness.click(Role::Button, "Auto");
        harness.frame();
        assert!(harness.find(Role::Button, "US 01").is_some());
    }

    #[test]
    fn groups_search_filters_nodes() {
        reset_for_test();
        clashlite::session::note_groups(Ok(snap_with_many()));
        let mut harness = Harness::new(app_with_running());
        harness.resize(1200, 900);
        let search_center = harness.all(Role::TextInput)[0].center();
        harness.click_at(search_center);
        harness.type_text("node 49");
        harness.frame();
        assert!(harness.find(Role::Button, "HK node 49").is_some());
        assert!(harness.find(Role::Button, "HK node 00").is_none());
    }

    #[test]
    fn groups_context_menu_copy_and_detail() {
        reset_for_test();
        clashlite::session::note_groups(Ok(snap_with_many()));
        let mut harness = Harness::new(app_with_running());
        harness.resize(1200, 900);
        let gt = &clashlite::i18n::t().groups;
        harness.secondary_click(Role::Button, "HK node 01");
        harness.frame();
        let copy_item = harness.find(Role::MenuItem, gt.copy_node_name);
        assert!(
            copy_item.is_some(),
            "copy menu item should appear: {:?}",
            harness
                .all(Role::MenuItem)
                .iter()
                .filter_map(|e| e.name().map(str::to_owned))
                .collect::<Vec<_>>()
        );
        harness.click(Role::MenuItem, gt.copy_node_name);
        harness.frame();
        assert!(harness.app.toasts.iter().any(|t| t.message == gt.copied));
        // Detail dialog via context menu.
        harness.secondary_click(Role::Button, "HK node 01");
        harness.frame();
        harness.click(Role::MenuItem, gt.node_details);
        harness.frame();
        assert!(harness.find(Role::Label, gt.detail_group).is_some());
        assert!(harness.find(Role::Label, gt.detail_protocol).is_some());
    }
}
