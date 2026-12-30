//! Region matching for proxy node names, shared by the UI and background.

/// `(ISO code, keywords)` from `assets/regions.txt`, mainland China last.
fn regions() -> &'static [(String, Vec<String>)] {
    static REGIONS: std::sync::OnceLock<Vec<(String, Vec<String>)>> = std::sync::OnceLock::new();
    REGIONS.get_or_init(|| {
        include_str!("../../../assets/regions.txt")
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

/// The ISO code of a server's region, empty when the name gives none, and `None`
/// for groups and built-ins. Borrows from the static keyword table on keyword
/// hits so hot-path callers avoid per-node `String` allocations.
pub fn node_region_cow(name: &str, kind: Option<&str>) -> Option<std::borrow::Cow<'static, str>> {
    if kind.is_none_or(|k| NOT_SERVERS.contains(&k)) {
        return None;
    }
    Some(region_cow(name).unwrap_or(std::borrow::Cow::Borrowed("")))
}

/// The ISO code of a server's region, empty when the name gives none, and `None`
/// for groups and built-ins.
pub fn node_region(name: &str, kind: Option<&str>) -> Option<String> {
    node_region_cow(name, kind).map(std::borrow::Cow::into_owned)
}

/// A complete region query can match an alias. A node name such as "JP 02"
/// must still narrow the results to that node.
pub fn query_region(query: &str) -> Option<&'static str> {
    let query = query.trim().to_lowercase();
    regions()
        .iter()
        .find(|(code, words)| code.eq_ignore_ascii_case(&query) || words.contains(&query))
        .map(|(code, _)| code.as_str())
}

pub fn is_known_region_code(code: &str) -> bool {
    regions().iter().any(|(c, _)| c == code)
}

/// One keyword bound to its region code. `code`/`word` borrow the static
/// [`regions`] table, so the index needs no copies of its own.
struct Entry {
    code: &'static str,
    word: &'static str,
    is_ascii: bool,
}

/// Keywords bucketed by first byte; each bucket longest-word first so the
/// first hit in a bucket is the longest match at that position.
struct RegionIndex {
    others: [Vec<Entry>; 256],
    mainland: [Vec<Entry>; 256],
}

fn buckets(regions: &'static [(String, Vec<String>)]) -> [Vec<Entry>; 256] {
    let mut buckets: [Vec<Entry>; 256] = std::array::from_fn(|_| Vec::new());
    for (code, words) in regions {
        for word in words {
            let Some(&first) = word.as_bytes().first() else {
                continue;
            };
            buckets[first as usize].push(Entry {
                code,
                word,
                is_ascii: word.is_ascii(),
            });
        }
    }
    for bucket in &mut buckets {
        // Stable sort: equal-length words keep `regions.txt` order, matching
        // the linear scan's first-minimum tie-break.
        bucket.sort_by_key(|a| std::cmp::Reverse(a.word.len()));
    }
    buckets
}

fn region_index() -> &'static RegionIndex {
    static INDEX: std::sync::LazyLock<RegionIndex> =
        std::sync::LazyLock::new(|| match regions().split_last() {
            Some((mainland, others)) => RegionIndex {
                others: buckets(others),
                mainland: buckets(std::slice::from_ref(mainland)),
            },
            None => RegionIndex {
                others: std::array::from_fn(|_| Vec::new()),
                mainland: std::array::from_fn(|_| Vec::new()),
            },
        });
    &INDEX
}

/// First code whose keyword matches `lower`, scanning positions in order.
/// Only char boundaries can start a keyword (a keyword's first byte is never
/// a UTF-8 continuation byte), and the earliest position always wins, so the
/// first hit — longest in its bucket, subject to the ASCII edge rule —
/// ends the scan.
#[optimize(speed)]
fn scan(lower: &str, buckets: &[Vec<Entry>; 256]) -> Option<&'static str> {
    let bytes = lower.as_bytes();
    for (at, _) in lower.char_indices() {
        let bucket = &buckets[bytes[at] as usize];
        if bucket.is_empty() {
            continue;
        }
        let before_ok = at == 0 || !bytes[at - 1].is_ascii_alphabetic();
        for entry in bucket {
            if !lower[at..].starts_with(entry.word) {
                continue;
            }
            if entry.is_ascii
                && (!before_ok
                    || bytes
                        .get(at + entry.word.len())
                        .is_some_and(|b| b.is_ascii_alphabetic()))
            {
                continue;
            }
            return Some(entry.code);
        }
    }
    None
}

/// The ISO 3166 code of the region `name` mentions first, borrowing from the
/// static keyword table on non-flag hits.
#[optimize(speed)]
pub fn region_cow(name: &str) -> Option<std::borrow::Cow<'static, str>> {
    let ascii = name.is_ascii();
    if !ascii {
        let mut prev: Option<char> = None;
        for c in name.chars() {
            if indicator(c)
                && let Some(p) = prev.filter(|&p| indicator(p))
            {
                let mut code = String::with_capacity(2);
                code.push(letter(p));
                code.push(letter(c));
                return Some(std::borrow::Cow::Owned(code));
            }
            prev = Some(c);
        }
    }
    let lower: std::borrow::Cow<'_, str> = if ascii && !name.bytes().any(|b| b.is_ascii_uppercase())
    {
        std::borrow::Cow::Borrowed(name)
    } else {
        std::borrow::Cow::Owned(name.to_lowercase())
    };
    let index = region_index();
    scan(&lower, &index.others)
        .or_else(|| scan(&lower, &index.mainland))
        .map(std::borrow::Cow::Borrowed)
}

/// The ISO 3166 code of the region `name` mentions first.
pub fn region(name: &str) -> Option<String> {
    region_cow(name).map(std::borrow::Cow::into_owned)
}

/// Byte offset of `word` in `name`; Latin words only at word edges.
/// Kept for the linear reference implementation in tests.
#[cfg(test)]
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

pub fn region_codes() -> impl Iterator<Item = &'static String> {
    regions().iter().map(|(code, words)| {
        assert!(!words.is_empty(), "{code}");
        code
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_distinguishes_full_aliases_from_node_labels() {
        assert_eq!(query_region("  Hong Kong "), Some("HK"));
        assert_eq!(query_region("日本"), Some("JP"));
        assert_eq!(query_region("Jp"), Some("JP"));
        assert_eq!(query_region("JP 02"), None);
        assert_eq!(query_region(""), None);
    }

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

    /// Original linear implementation: every keyword scanned over the whole
    /// name, winner by earliest offset then longest word.
    fn reference_region(name: &str) -> Option<String> {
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

    #[test]
    fn indexed_matches_linear_reference() {
        let mut names: Vec<String> = [
            "",
            " ",
            "A",
            "01",
            "Unknown 123",
            "Node-999",
            "???",
            // Flags: pairs, lone indicators, flag before/after keywords.
            "🇰🇷 Seoul",
            "Node 🇩🇪",
            "🇭🇰🇹🇼",
            "🇯🇵🇺🇸",
            "x🇬🇧y",
            "🇰 lone",
            "🇰🇷🇯🇵",
            "a🇦🇧🇨",
            "🇦🇧🇨🇩",
            "节点🇸🇬01",
            "🇺🇸🇨🇳",
            "🇰x🇷",
            "🇰🇷",
            "🇰",
            "a🇦🇧b",
            // Mixed CJK/Latin, earliest wins, mainland last.
            "香港 01",
            "HK01 IPLC",
            "[SS] Hong Kong 03",
            "日本 东京",
            "JP-Osaka",
            "狮城 2x",
            "美国 洛杉矶",
            "US|Los Angeles",
            "台湾 01",
            "中国香港 01",
            "香港中国",
            "China → Japan",
            "日本中国",
            "中国日本",
            "回国 上海",
            "南京 01",
            "廣州中轉 → 高雄",
            "Nanjing → HKG",
            "名古屋 02",
            "Busan-03",
            "新加坡 → LAX",
            "LAX01",
            "San Francisco 1x",
            "溫哥華 04",
            "UK London",
            "东京Tokyo",
            "Tokyo東京",
            "LAX洛杉矶",
            "洛杉矶LAX",
            // Same-start longest, and other-region-beats-mainland.
            "印度尼西亚 01",
            "印度 孟买",
            "印度尼西亚印度",
            "印度印度尼西亚",
            "上海中国香港",
            "hongkong",
            "HongKong 向日葵",
            "hong kong",
            "Hong Kongx",
            "HONGKONGS",
            "xhongkong",
            "hongkongx",
            // ASCII edges: digits/punctuation count, letters do not.
            "hk",
            "HK-01",
            "_hk_",
            "9hk9",
            "hk9",
            "9hk",
            "xxhkxx",
            "push",
            "PUSH relay",
            "Premium 01",
            "Best node",
            "Trojan",
            "Auto",
            "Relax 01",
            "us",
            "USa",
            "usa",
            "usUS",
            "Us01",
            "india",
            "INdia",
            "Indonesia",
            "aIn",
            "it01",
            "xitx",
            "Italy",
            "no01",
            "Norway",
            "oslo",
            "NewYork",
            "new york",
            "new zealand",
            "newzealand",
            "south africa",
            "SouthAfrica",
            "sri lanka",
            "SriLanka",
            "united states",
            "UnitedStates",
            "united kingdom",
            "north korea",
            "NorthKorea",
            "south korea",
            "Koreax",
            "xKorea",
            "chinese",
            "back to china",
            "xcnx",
            "cn01",
            // Non-ASCII keywords and case folding.
            "São Paulo",
            "são paulo",
            "SAO PAULO",
            "SãoPaulo",
            "TPE01",
            "tpe",
            "NRT",
            "nrt01",
            "ICN仁川",
            "仁川ICN",
            "YVR温哥华",
            "sjc",
            "SJC01",
            "nyc",
            "NYC-01",
            "HoNg KoNg",
            "İSTANBUL",
            "KR01",
            "ﬀ",
        ]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
        // Every keyword alone, upper-cased, suffixed, hyphen-edged, embedded
        // in Latin letters (edge rule), and repeated.
        for (_, words) in regions() {
            for word in words {
                names.push(word.clone());
                names.push(word.to_uppercase());
                names.push(format!("{word} 01"));
                names.push(format!("LTE-{word}-02"));
                names.push(format!("xx{word}yy"));
                names.push(format!("zz {word}"));
                names.push(format!("{word}-{word}"));
            }
        }
        assert!(names.len() > 100, "{}", names.len());
        for name in &names {
            assert_eq!(region(name), reference_region(name), "{name:?}");
        }
    }

    #[test]
    fn mainland_is_last_fallback() {
        assert_eq!(regions().last().map(|r| r.0.as_str()), Some("CN"));
    }
}
