//! Region recognition copied from the bundled region keywords so the backend
//! resolves the same region codes as the existing proxy page. Kept in sync by
//! the module tests against the shared keyword lists; this module cannot edit
//! or import the UI-owned implementation directly.
use std::sync::OnceLock;

/// `(ISO code, keywords)` from `assets/regions.txt`, mainland China last.
fn regions() -> &'static [(String, Vec<String>)] {
    static REGIONS: OnceLock<Vec<(String, Vec<String>)>> = OnceLock::new();
    REGIONS.get_or_init(|| {
        include_str!("../../../assets/regions.txt")
            .lines()
            .filter(|line| !line.starts_with('#'))
            .filter_map(|line| line.split_once(':'))
            .map(|(code, words)| {
                let words = words.split(',').map(|word| word.trim().to_lowercase());
                (
                    code.trim().to_owned(),
                    words.filter(|word| !word.is_empty()).collect(),
                )
            })
            .collect()
    })
}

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

/// ISO code of the first region a node name mentions, empty when unknown, and
/// `None` when the kind denotes a group or built-in rather than a server.
pub(crate) fn node_region(name: &str, kind: Option<&str>) -> Option<String> {
    if kind.is_none_or(|k| NOT_SERVERS.contains(&k)) {
        return None;
    }
    Some(region(name).unwrap_or_default())
}

pub(crate) fn is_known_region_code(code: &str) -> bool {
    regions().iter().any(|(c, _)| c == code)
}

fn region(name: &str) -> Option<String> {
    let chars: Vec<char> = name.chars().collect();
    if let Some(pair) = chars
        .windows(2)
        .find(|pair| indicator(pair[0]) && indicator(pair[1]))
    {
        return Some(pair.iter().map(|&c| letter(c)).collect());
    }
    let lower = name.to_lowercase();
    let (mainland, others) = regions().split_last()?;
    let first = |list: &[(String, Vec<String>)]| {
        list.iter()
            .flat_map(|(code, words)| words.iter().map(move |word| (code, word)))
            .filter_map(|(code, word)| find(&lower, word).map(|at| (at, word.len(), code)))
            .min_by_key(|&(at, len, _)| (at, std::cmp::Reverse(len)))
            .map(|(_, _, code)| code.clone())
    };
    first(others).or_else(|| first(std::slice::from_ref(mainland)))
}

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
    fn region_names_match_bundled_keywords() {
        for (name, code) in [
            ("香港 01", "HK"),
            ("香港02", "HK"),
            ("日本01", "JP"),
            ("[SS] Hong Kong 03", "HK"),
            ("中国香港 01", "HK"),
            ("China → Japan", "JP"),
            ("UK London", "GB"),
            ("🇰🇷 Seoul", "KR"),
        ] {
            assert_eq!(region(name).as_deref(), Some(code), "{name}");
        }
        assert_eq!(region("香港剩余流量").as_deref(), Some("HK"));
        for name in ["Premium 01", "PUSH relay", "Auto"] {
            assert_eq!(region(name), None, "{name}");
        }
        assert_eq!(
            node_region("香港 01", Some("Shadowsocks")).as_deref(),
            Some("HK")
        );
        assert_eq!(
            node_region("Premium 01", Some("Vmess")).as_deref(),
            Some("")
        );
        assert_eq!(node_region("香港 01", Some("Selector")), None);
        assert!(is_known_region_code("HK"));
        assert!(!is_known_region_code("XX"));
    }
}
