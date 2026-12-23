//! Flags for proxy nodes, read from the names subscriptions give them.

/// `(ISO code, keywords)` from `assets/regions.txt`, mainland China last.
fn regions() -> &'static [(String, Vec<String>)] {
    static REGIONS: std::sync::OnceLock<Vec<(String, Vec<String>)>> = std::sync::OnceLock::new();
    REGIONS.get_or_init(|| {
        include_str!("../../assets/regions.txt")
            .lines()
            .filter(|l| !l.starts_with('#'))
            .filter_map(|l| l.split_once(':'))
            .map(|(code, words)| {
                let words = words.split(',').map(|w| w.trim().to_lowercase());
                (
                    code.trim().to_owned(),
                    words.filter(|w| !w.is_empty()).collect(),
                )
            })
            .collect()
    })
}

/// Kinds the core gives groups and built-ins rather than servers.
const NOT_SERVERS: &[&str] = &[
    "Selector",
    "URLTest",
    "Fallback",
    "LoadBalance",
    "Relay",
    "Direct",
    "Reject",
    "RejectDrop",
    "Pass",
    "Compatible",
    "Dns",
];

pub(super) const GLOBE: &str = "🌐";

/// The flag for a server named `name`, a globe when its region is unknown, and
/// `None` for groups and built-ins such as DIRECT.
pub(super) fn node_flag(name: &str, kind: Option<&str>) -> Option<String> {
    node_region(name, kind).map(|code| region_flag(&code))
}

/// The ISO code of a server's region, empty when the name gives none, and `None`
/// for groups and built-ins.
pub(crate) fn node_region(name: &str, kind: Option<&str>) -> Option<String> {
    if kind.is_none_or(|k| NOT_SERVERS.contains(&k)) {
        return None;
    }
    Some(region(name).unwrap_or_default())
}

pub(crate) fn is_known_region_code(code: &str) -> bool {
    regions().iter().any(|(c, _)| c == code)
}

/// The flag for a code from [`node_region`], a globe for an unknown region.
pub(super) fn region_flag(code: &str) -> String {
    if code.is_empty() {
        GLOBE.to_owned()
    } else {
        flag(code.to_owned())
    }
}

/// The flag for an ISO 3166 code such as `US`.
pub(super) fn country_flag(code: &str) -> Option<String> {
    (code.len() == 2 && code.bytes().all(|b| b.is_ascii_uppercase())).then(|| flag(code.to_owned()))
}

/// `name` without a leading flag, which the card draws in the bundled font.
pub(super) fn without_flag(name: &str) -> &str {
    let mut chars = name.chars();
    match (chars.next(), chars.next()) {
        (Some(a), Some(b)) if indicator(a) && indicator(b) => chars.as_str().trim_start(),
        _ => name,
    }
}

/// The ISO 3166 code of the region `name` mentions first.
pub(crate) fn region(name: &str) -> Option<String> {
    let chars: Vec<char> = name.chars().collect();
    if let Some(pair) = chars
        .windows(2)
        .find(|p| indicator(p[0]) && indicator(p[1]))
    {
        return Some(pair.iter().map(|&c| letter(c)).collect());
    }
    let lower = name.to_lowercase();
    let (mainland, others) = regions().split_last()?;
    let first = |regions: &[(String, Vec<String>)]| {
        regions
            .iter()
            .flat_map(|(code, words)| words.iter().map(move |w| (code, w)))
            .filter_map(|(code, word)| find(&lower, word).map(|at| (at, word.len(), code)))
            .min_by_key(|&(at, len, _)| (at, std::cmp::Reverse(len)))
            .map(|(_, _, code)| code.clone())
    };
    first(others).or_else(|| first(std::slice::from_ref(mainland)))
}

/// Byte offset of `word` in `name`; Latin words only at word edges.
fn find(name: &str, word: &str) -> Option<usize> {
    if !word.is_ascii() {
        return name.find(word);
    }
    let bytes = name.as_bytes();
    name.match_indices(word).map(|(at, _)| at).find(|&at| {
        let end = at + word.len();
        let edge = |i: Option<&u8>| i.is_none_or(|b| !b.is_ascii_alphabetic());
        edge(at.checked_sub(1).and_then(|i| bytes.get(i))) && edge(bytes.get(end))
    })
}

fn flag(code: String) -> String {
    code.chars()
        .map(|c| char::from_u32(0x1F1E6 + (c as u32 - 'A' as u32)).unwrap_or(c))
        .collect()
}

fn indicator(c: char) -> bool {
    ('\u{1F1E6}'..='\u{1F1FF}').contains(&c)
}

fn letter(c: char) -> char {
    char::from_u32('A' as u32 + (c as u32 - 0x1F1E6)).unwrap_or('?')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_map_to_regions() {
        for (name, code) in [
            ("香港 01", "HK"),
            ("HK01 IPLC", "HK"),
            ("[SS] Hong Kong 03", "HK"),
            ("日本 东京", "JP"),
            ("JP-Osaka", "JP"),
            ("狮城 2x", "SG"),
            ("美国 洛杉矶", "US"),
            ("US|Los Angeles", "US"),
            ("台湾 01", "TW"),
            ("印度尼西亚 01", "ID"),
            ("印度 孟买", "IN"),
            ("中国香港 01", "HK"),
            ("China → Japan", "JP"),
            ("回国 上海", "CN"),
            ("南京 01", "CN"),
            ("廣州中轉 → 高雄", "TW"),
            ("Nanjing → HKG", "HK"),
            ("名古屋 02", "JP"),
            ("Busan-03", "KR"),
            ("新加坡 → LAX", "SG"),
            ("LAX01", "US"),
            ("San Francisco 1x", "US"),
            ("溫哥華 04", "CA"),
            ("São Paulo", "BR"),
            ("UK London", "GB"),
            ("🇰🇷 Seoul", "KR"),
            ("Node 🇩🇪", "DE"),
        ] {
            assert_eq!(region(name).as_deref(), Some(code), "{name}");
        }
    }

    #[test]
    fn words_inside_others_are_not_regions() {
        for name in [
            "PUSH relay",
            "Premium 01",
            "Best node",
            "Trojan",
            "Auto",
            "Relax 01",
        ] {
            assert_eq!(region(name), None, "{name}");
        }
    }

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
        assert_eq!(regions().last().map(|r| r.0.as_str()), Some("CN"));
        for (code, words) in regions() {
            assert_eq!(code.len(), 2, "{code}");
            assert!(!words.is_empty(), "{code}");
            let flag = flag(code.clone());
            assert!(kept.contains(&flag), "{code}: {flag} is not in emoji.txt");
        }
        assert!(kept.contains(GLOBE));
    }
}
