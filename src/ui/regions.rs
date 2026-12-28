//! Flags and metadata for proxy nodes, drawn from the shared region matcher.

use std::collections::HashMap;
use std::sync::OnceLock;

pub(super) use clashlite::regions::node_region;

pub(super) const GLOBE: &str = "🌐";

/// Geographic group order shown inside the Proxy Groups "More regions" popover.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Continent {
    Asia,
    Europe,
    Americas,
    Oceania,
    Africa,
    Other,
}

impl Continent {
    pub(super) const ALL: [Self; 6] = [
        Self::Asia,
        Self::Europe,
        Self::Americas,
        Self::Oceania,
        Self::Africa,
        Self::Other,
    ];

    pub(super) fn label(self) -> &'static str {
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

pub(super) struct CountryMeta {
    pub(super) continent: Continent,
    pub(super) en: String,
    pub(super) zh: String,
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

pub(super) fn country_meta(code: &str) -> Option<&'static CountryMeta> {
    if code.is_empty() {
        return None;
    }
    meta_table().get(&code.to_ascii_uppercase())
}

pub(super) fn region_continent(code: &str) -> Continent {
    country_meta(code).map_or(Continent::Other, |m| m.continent)
}

fn is_zh_locale() -> bool {
    clashlite::i18n::t().language.name.contains("中文") // l10n: data
}

/// Full display name for a region code used in the "More regions" popover
/// (localized Chinese in `zh-*` locales, English elsewhere).
pub(super) fn region_display_name(code: &str) -> String {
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
pub(super) fn region_short_label(code: &str) -> String {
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
pub(super) fn region_matches_query(code: &str, query_lower: &str) -> bool {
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
pub(super) fn node_flag(name: &str, kind: Option<&str>) -> Option<String> {
    node_region(name, kind).map(|code| region_flag(&code))
}

/// The flag for a code from [`node_region`], a globe for an unknown region.
pub(super) fn region_flag(code: &str) -> String {
    if code.is_empty() {
        GLOBE.to_owned()
    } else if code.eq_ignore_ascii_case("TW") {
        // Display Taiwan nodes with the China flag while keeping region code `TW`.
        flag("CN".to_owned())
    } else {
        flag(code.to_owned())
    }
}

/// Compact display label for a region filter pill. Each language decides how
/// much of the name to spell out (`groups.region_labels`): `zh-CN` writes the
/// region, the others keep the ISO code.
pub(super) fn region_pill_label(code: &str) -> String {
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
pub(super) fn country_flag(code: &str) -> Option<String> {
    (code.len() == 2 && code.bytes().all(|b| b.is_ascii_uppercase())).then(|| flag(code.to_owned()))
}

/// `name` without a leading flag, which the card draws in the bundled font.
pub(super) fn without_flag(name: &str) -> &str {
    let flag = |c: char| ('\u{1F1E6}'..='\u{1F1FF}').contains(&c);
    let mut chars = name.chars();
    match (chars.next(), chars.next()) {
        (Some(a), Some(b)) if flag(a) && flag(b) => chars.as_str().trim_start(),
        _ => name,
    }
}

fn flag(code: String) -> String {
    code.chars()
        .map(|c| char::from_u32(0x1F1E6 + (c as u32 - 'A' as u32)).unwrap_or(c))
        .collect()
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
        assert_eq!(region_flag("TW"), "🇨🇳");
        assert_eq!(
            node_flag("台湾 01", Some("Shadowsocks")).as_deref(),
            Some("🇨🇳")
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
