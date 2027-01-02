//! Shared region metadata, flag helpers, region shortcut layout, and group
//! model utilities used by both the NSH (`src/ui/`) and CPUI (`src/ui_cpui/`)
//! desktop frontends.

use crate::ui_shared::tokens::TEXT_SMALL;
use clashlite::proxy::{Group, Node};
use std::collections::{BTreeMap, HashMap};
use std::sync::OnceLock;

pub(crate) use clashlite::regions::node_region;

pub(crate) const GLOBE: &str = "🌐";
const FLAG_W: f32 = 16.;
const BTN_GAP: f32 = 4.;
const MIN_MORE_GAP: f32 = 10.;
const ALL_PAD_X: f32 = 10.;
const REGION_PAD_X: f32 = 8.;
const FLAG_GAP: f32 = 5.;
const MORE_CHROME_W: f32 = 8. + 14. + 5. + 4. + 12. + 8.;

/// Geographic group order shown inside the Proxy Groups "More regions" popover.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Continent {
    Asia,
    Europe,
    Americas,
    Oceania,
    Africa,
    Other,
}

impl Continent {
    pub(crate) const ALL: [Self; 6] = [
        Self::Asia,
        Self::Europe,
        Self::Americas,
        Self::Oceania,
        Self::Africa,
        Self::Other,
    ];

    pub(crate) fn label(self) -> &'static str {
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

pub(crate) struct CountryMeta {
    pub(crate) continent: Continent,
    pub(crate) en: String,
    pub(crate) zh: String,
}

fn meta_table() -> &'static HashMap<String, CountryMeta> {
    static TABLE: OnceLock<HashMap<String, CountryMeta>> = OnceLock::new();
    TABLE.get_or_init(|| {
        let raw: HashMap<String, [String; 3]> =
            serde_json::from_str(include_str!("../../assets/flags/meta.json")).unwrap_or_default();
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
    })
}

pub(crate) fn country_meta(code: &str) -> Option<&'static CountryMeta> {
    if code.is_empty() {
        return None;
    }
    meta_table().get(&code.to_ascii_uppercase())
}

pub(crate) fn region_continent(code: &str) -> Continent {
    country_meta(code).map_or(Continent::Other, |m| m.continent)
}

fn is_zh_locale() -> bool {
    clashlite::i18n::t().language.name.contains("中文") // l10n: data
}

/// Full display name for a region code used in the "More regions" popover
/// (localized Chinese in `zh-*` locales, English elsewhere).
pub(crate) fn region_display_name(code: &str) -> String {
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

/// Label for the compact shortcut bar: Chinese uses full localized names
/// (covering rare codes too), while non-Chinese locales keep compact ISO codes
/// from `region_labels`.
pub(crate) fn region_short_label(code: &str) -> String {
    if code.is_empty() {
        return clashlite::i18n::t().groups.region_labels.other.to_owned();
    }
    if is_zh_locale() {
        region_display_name(code)
    } else {
        region_pill_label(code)
    }
}

/// Case-insensitive match against ISO code, Chinese name, English name, and
/// localized label so users can search `HK`, `Hong Kong`, or `香港` in any UI language.
pub(crate) fn region_matches_query(code: &str, query_lower: &str) -> bool {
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

/// The flag for a server named `name`, a globe when its region is unknown, and
/// `None` for groups and built-ins such as DIRECT.
pub(crate) fn node_flag(name: &str, kind: Option<&str>) -> Option<String> {
    node_region(name, kind).map(|code| region_flag(&code))
}

/// The flag for a code from [`node_region`], a globe for an unknown region.
pub(crate) fn region_flag(code: &str) -> String {
    if code.is_empty() {
        GLOBE.to_owned()
    } else {
        flag(code.to_owned())
    }
}

/// Compact display label for a region filter pill.
pub(crate) fn region_pill_label(code: &str) -> String {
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

/// The flag for an ISO 3166 code such as `US`.
pub(crate) fn country_flag(code: &str) -> Option<String> {
    (code.len() == 2 && code.bytes().all(|b| b.is_ascii_uppercase())).then(|| flag(code.to_owned()))
}

/// `name` without a leading flag, which the card draws in the bundled font.
pub(crate) fn without_flag(name: &str) -> &str {
    let is_flag = |c: char| ('\u{1F1E6}'..='\u{1F1FF}').contains(&c);
    let mut chars = name.chars();
    match (chars.next(), chars.next()) {
        (Some(a), Some(b)) if is_flag(a) && is_flag(b) => chars.as_str().trim_start(),
        _ => name,
    }
}

fn flag(code: String) -> String {
    code.chars()
        .map(|c| char::from_u32(0x1F1E6 + (c as u32 - 'A' as u32)).unwrap_or(c))
        .collect()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ShortcutLayout {
    pub(crate) visible: Vec<String>,
    pub(crate) show_more: bool,
}

/// Estimates rendered label width in DIPs for `TEXT_SMALL` (12.5pt) so the
/// shortcut bar never clips a button or pushes "More regions" off-screen.
pub(crate) fn estimate_text_width(label: &str, font_size: f32) -> f32 {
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

pub(crate) fn region_button_width(label: &str) -> f32 {
    REGION_PAD_X * 2. + FLAG_W + FLAG_GAP + estimate_text_width(label, TEXT_SMALL)
}

/// Packs shortcut buttons into `available_w` without horizontal scrolling,
/// wrapping, or truncation.
pub(crate) fn compute_shortcut_layout(
    ordered: &[String],
    selected: Option<&str>,
    available_w: f32,
    all_label: &str,
    more_label: &str,
    label_fn: impl Fn(&str) -> String,
) -> ShortcutLayout {
    if ordered.is_empty() {
        return ShortcutLayout {
            visible: Vec::new(),
            show_more: false,
        };
    }
    let all_w = ALL_PAD_X * 2. + estimate_text_width(all_label, TEXT_SMALL);
    let widths: Vec<f32> = ordered
        .iter()
        .map(|code| region_button_width(&label_fn(code)))
        .collect();
    let total_all_fit = all_w + widths.iter().sum::<f32>() + BTN_GAP * (ordered.len() as f32);
    if available_w > 0. && total_all_fit <= available_w {
        return ShortcutLayout {
            visible: ordered.to_vec(),
            show_more: false,
        };
    }

    let more_w = MORE_CHROME_W + estimate_text_width(more_label, TEXT_SMALL);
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

/// Groups matching regions into fixed geographic order, skipping empty groups.
pub(crate) fn grouped_filtered_regions(
    ordered: &[String],
    query: &str,
) -> Vec<(Continent, Vec<String>)> {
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

/// Name-to-position index for nested-group walks.
pub(crate) fn group_index(groups: &[Group]) -> HashMap<String, usize> {
    let mut index = HashMap::with_capacity(groups.len());
    for (i, g) in groups.iter().enumerate() {
        index.entry(g.name.clone()).or_insert(i);
    }
    index
}

/// Follows nested proxy groups (e.g. Selector -> URLTest -> leaf node) to surface
/// the active node's latency on the collapsed group header.
pub(crate) fn effective_delay(
    g: &Group,
    groups: &[Group],
    nodes: &BTreeMap<String, Node>,
) -> Option<u64> {
    if groups.len() <= 16 {
        effective_delay_follow(g, groups, nodes, None)
    } else {
        let index = group_index(groups);
        effective_delay_follow(g, groups, nodes, Some(&index))
    }
}

/// [`effective_delay`] with a prebuilt [`group_index`] reused across headers.
pub(crate) fn effective_delay_indexed(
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

pub(crate) fn group_kind_label(kind: &str) -> String {
    let gt = &clashlite::i18n::t().groups;
    match kind {
        "Selector" => gt.kind_selector.to_owned(),
        "URLTest" => gt.kind_url_test.to_owned(),
        "Fallback" => gt.kind_fallback.to_owned(),
        "LoadBalance" => gt.kind_load_balance.to_owned(),
        other => other.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_servers_get_flags() {
        assert_eq!(
            node_flag("香港 01", Some("Shadowsocks")).as_deref(),
            Some("🇭🇰")
        );
        assert_eq!(
            node_flag("Premium 01", Some("Vmess")).as_deref(),
            Some(GLOBE)
        );
        for kind in [
            None,
            Some("Selector"),
            Some("URLTest"),
            Some("Direct"),
            Some("Reject"),
        ] {
            assert_eq!(node_flag("香港 自动", kind), None);
        }
        assert_eq!(
            node_region("Premium 01", Some("Vmess")).as_deref(),
            Some("")
        );
        assert_eq!(region_flag(""), GLOBE);
        assert_eq!(region_flag("JP"), "🇯🇵");
        assert_eq!(region_flag("TW"), "🇹🇼");
        assert_eq!(
            node_flag("台湾 01", Some("Shadowsocks")).as_deref(),
            Some("🇹🇼")
        );
        assert_eq!(
            node_region("台湾 01", Some("Shadowsocks")).as_deref(),
            Some("TW")
        );
    }

    #[test]
    fn region_pill_labels_follow_the_locale_and_fall_back_to_the_code() {
        let labels = &clashlite::i18n::t().groups.region_labels;
        for (code, name) in [
            ("", labels.other),
            ("HK", labels.hk),
            ("TW", labels.tw),
            ("JP", labels.jp),
            ("SG", labels.sg),
            ("US", labels.us),
            ("KR", labels.kr),
            ("GB", labels.gb),
            ("DE", labels.de),
            ("FR", labels.fr),
            ("NL", labels.nl),
            ("AU", labels.au),
            ("CA", labels.ca),
            ("IN", labels.in_),
            ("RU", labels.ru),
            ("TR", labels.tr),
            ("AR", labels.ar),
            ("BR", labels.br),
            ("MY", labels.my),
            ("TH", labels.th),
            ("VN", labels.vn),
            ("PH", labels.ph),
            ("ID", labels.id),
            ("CH", labels.ch),
            ("SE", labels.se),
            ("IT", labels.it),
            ("ES", labels.es),
            ("PL", labels.pl),
            ("IE", labels.ie),
            ("AE", labels.ae),
        ] {
            assert_eq!(region_pill_label(code), name, "{code}");
        }
        assert_eq!(region_pill_label("ZZ"), "ZZ");
    }

    #[test]
    fn metadata_search_and_continents_cover_regions() {
        assert_eq!(region_continent("HK"), Continent::Asia);
        assert_eq!(region_continent("DE"), Continent::Europe);
        assert_eq!(region_continent("US"), Continent::Americas);
        assert_eq!(region_continent("BR"), Continent::Americas);
        assert_eq!(region_continent("AU"), Continent::Oceania);
        assert_eq!(region_continent("ZA"), Continent::Africa);
        assert_eq!(region_continent(""), Continent::Other);
        assert_eq!(region_continent("ZZ"), Continent::Other);

        assert!(region_matches_query("HK", "hk"));
        assert!(region_matches_query("HK", "hong kong"));
        assert!(region_matches_query("HK", "香港"));
        assert!(region_matches_query("GB", "united kingdom"));
        assert!(region_matches_query("GB", "英国"));
        assert!(!region_matches_query("HK", "japan"));
        assert!(region_matches_query("", "other"));
        for code in clashlite::regions::region_codes() {
            assert!(country_meta(code).is_some(), "missing meta for {code}");
        }
    }

    #[test]
    fn leading_flags_are_drawn_once() {
        assert_eq!(without_flag("🇯🇵 东京 01"), "东京 01");
        assert_eq!(without_flag("东京 🇯🇵"), "东京 🇯🇵");
        assert_eq!(without_flag("🌐 Any"), "🌐 Any");
    }

    #[test]
    fn every_region_flag_is_in_the_bundled_font() {
        let kept = include_str!("../../assets/emoji/emoji.txt");
        for code in clashlite::regions::region_codes() {
            assert_eq!(code.len(), 2, "{code}");
            let flag = flag(code.clone());
            assert!(kept.contains(&flag), "{code}: {flag} is not in emoji.txt");
        }
        assert!(kept.contains(GLOBE));
    }
}
