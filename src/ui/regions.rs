//! Flags for proxy nodes, read from the names subscriptions give them.

/// Region keywords as written in node names. CJK names match anywhere; Latin ones
/// match whole words, so a code next to digits ("HK01") counts but "PUSH" is not US.
/// Two-letter codes that are also common words (IN, IT, ID, NO, AT, BE, IS, ES) are
/// left out; their full names still match.
const REGIONS: &[(&str, &[&str])] = &[
    ("HK", &["香港", "hk", "hkg", "hong kong", "hongkong"]),
    (
        "TW",
        &[
            "台湾", "臺灣", "台灣", "台北", "臺北", "新北", "彰化", "tw", "twn", "taiwan", "taipei",
        ],
    ),
    ("MO", &["澳门", "澳門", "mo", "macau", "macao"]),
    (
        "JP",
        &[
            "日本", "东京", "東京", "大阪", "埼玉", "jp", "jpn", "japan", "tokyo", "osaka",
        ],
    ),
    (
        "KR",
        &[
            "韩国", "韓國", "南韩", "首尔", "首爾", "春川", "kr", "kor", "korea", "seoul",
        ],
    ),
    ("KP", &["朝鲜", "north korea"]),
    ("SG", &["新加坡", "狮城", "獅城", "sg", "sgp", "singapore"]),
    (
        "US",
        &[
            "美国",
            "美國",
            "洛杉矶",
            "洛杉磯",
            "圣何塞",
            "聖何塞",
            "硅谷",
            "西雅图",
            "纽约",
            "紐約",
            "芝加哥",
            "达拉斯",
            "凤凰城",
            "波特兰",
            "阿什本",
            "迈阿密",
            "us",
            "usa",
            "united states",
            "america",
            "los angeles",
            "san jose",
            "silicon valley",
            "seattle",
            "new york",
            "chicago",
            "dallas",
            "phoenix",
            "portland",
            "ashburn",
            "miami",
        ],
    ),
    (
        "GB",
        &[
            "英国",
            "英國",
            "伦敦",
            "倫敦",
            "uk",
            "gb",
            "united kingdom",
            "britain",
            "london",
        ],
    ),
    (
        "DE",
        &["德国", "德國", "法兰克福", "de", "germany", "frankfurt"],
    ),
    (
        "FR",
        &[
            "法国",
            "法國",
            "巴黎",
            "马赛",
            "fr",
            "france",
            "paris",
            "marseille",
        ],
    ),
    (
        "NL",
        &[
            "荷兰",
            "荷蘭",
            "阿姆斯特丹",
            "nl",
            "netherlands",
            "holland",
            "amsterdam",
        ],
    ),
    (
        "CA",
        &[
            "加拿大",
            "多伦多",
            "温哥华",
            "蒙特利尔",
            "ca",
            "canada",
            "toronto",
            "vancouver",
            "montreal",
        ],
    ),
    (
        "AU",
        &[
            "澳大利亚",
            "澳洲",
            "悉尼",
            "墨尔本",
            "au",
            "australia",
            "sydney",
            "melbourne",
        ],
    ),
    ("NZ", &["新西兰", "紐西蘭", "nz", "new zealand"]),
    (
        "RU",
        &[
            "俄罗斯",
            "俄羅斯",
            "莫斯科",
            "伯力",
            "新西伯利亚",
            "ru",
            "russia",
            "moscow",
        ],
    ),
    ("IN", &["印度", "孟买", "india", "mumbai"]),
    (
        "ID",
        &["印度尼西亚", "印尼", "雅加达", "indonesia", "jakarta"],
    ),
    (
        "TR",
        &[
            "土耳其",
            "伊斯坦布尔",
            "tr",
            "turkey",
            "turkiye",
            "istanbul",
        ],
    ),
    ("BR", &["巴西", "圣保罗", "br", "brazil", "sao paulo"]),
    ("AR", &["阿根廷", "ar", "argentina"]),
    ("CL", &["智利", "cl", "chile"]),
    ("CO", &["哥伦比亚", "colombia"]),
    ("PE", &["秘鲁", "peru"]),
    ("MX", &["墨西哥", "mx", "mexico"]),
    (
        "MY",
        &["马来西亚", "馬來西亞", "吉隆坡", "malaysia", "kuala lumpur"],
    ),
    ("TH", &["泰国", "泰國", "曼谷", "th", "thailand", "bangkok"]),
    ("VN", &["越南", "胡志明", "河内", "vn", "vietnam", "hanoi"]),
    (
        "PH",
        &["菲律宾", "菲律賓", "马尼拉", "ph", "philippines", "manila"],
    ),
    ("KH", &["柬埔寨", "金边", "kh", "cambodia"]),
    ("LA", &["老挝", "laos"]),
    ("MM", &["缅甸", "myanmar"]),
    ("BD", &["孟加拉", "bangladesh"]),
    ("NP", &["尼泊尔", "nepal"]),
    ("LK", &["斯里兰卡", "sri lanka"]),
    ("PK", &["巴基斯坦", "pk", "pakistan"]),
    ("MN", &["蒙古", "mongolia"]),
    ("KZ", &["哈萨克斯坦", "kz", "kazakhstan"]),
    ("IT", &["意大利", "義大利", "米兰", "italy", "milan"]),
    ("ES", &["西班牙", "马德里", "spain", "madrid"]),
    ("PT", &["葡萄牙", "pt", "portugal"]),
    ("CH", &["瑞士", "苏黎世", "ch", "switzerland", "zurich"]),
    ("AT", &["奥地利", "austria", "vienna"]),
    ("BE", &["比利时", "belgium", "brussels"]),
    ("LU", &["卢森堡", "lu", "luxembourg"]),
    ("IE", &["爱尔兰", "都柏林", "ie", "ireland", "dublin"]),
    ("IS", &["冰岛", "iceland"]),
    ("SE", &["瑞典", "斯德哥尔摩", "se", "sweden", "stockholm"]),
    ("NO", &["挪威", "norway", "oslo"]),
    ("FI", &["芬兰", "fi", "finland", "helsinki"]),
    ("DK", &["丹麦", "dk", "denmark", "copenhagen"]),
    ("PL", &["波兰", "华沙", "pl", "poland", "warsaw"]),
    ("CZ", &["捷克", "布拉格", "cz", "czech", "prague"]),
    ("HU", &["匈牙利", "hu", "hungary", "budapest"]),
    ("RO", &["罗马尼亚", "ro", "romania", "bucharest"]),
    ("BG", &["保加利亚", "bg", "bulgaria", "sofia"]),
    ("GR", &["希腊", "gr", "greece", "athens"]),
    ("RS", &["塞尔维亚", "serbia", "belgrade"]),
    ("HR", &["克罗地亚", "croatia"]),
    ("EE", &["爱沙尼亚", "ee", "estonia"]),
    ("LV", &["拉脱维亚", "lv", "latvia"]),
    ("LT", &["立陶宛", "lt", "lithuania"]),
    ("UA", &["乌克兰", "基辅", "ua", "ukraine", "kyiv", "kiev"]),
    ("MD", &["摩尔多瓦", "moldova"]),
    ("GE", &["格鲁吉亚", "georgia"]),
    ("AM", &["亚美尼亚", "armenia"]),
    ("AZ", &["阿塞拜疆", "azerbaijan"]),
    ("IL", &["以色列", "il", "israel", "tel aviv"]),
    ("AE", &["阿联酋", "迪拜", "ae", "uae", "emirates", "dubai"]),
    ("SA", &["沙特", "saudi"]),
    ("QA", &["卡塔尔", "qatar"]),
    ("KW", &["科威特", "kuwait"]),
    ("BH", &["巴林", "bahrain"]),
    ("OM", &["阿曼", "oman"]),
    ("JO", &["约旦", "jordan"]),
    ("IR", &["伊朗", "iran"]),
    ("IQ", &["伊拉克", "iraq"]),
    ("EG", &["埃及", "eg", "egypt", "cairo"]),
    ("MA", &["摩洛哥", "morocco"]),
    ("NG", &["尼日利亚", "ng", "nigeria", "lagos"]),
    ("KE", &["肯尼亚", "kenya", "nairobi"]),
    ("ZA", &["南非", "za", "south africa", "johannesburg"]),
];

/// Mainland China last: "中国香港" and "China → HK" relays are the other region.
const MAINLAND: (&str, &[&str]) = (
    "CN",
    &[
        "中国", "中國", "回国", "北京", "上海", "广州", "深圳", "杭州", "cn", "china", "beijing",
        "shanghai",
    ],
);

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
    if kind.is_none_or(|k| NOT_SERVERS.contains(&k)) {
        return None;
    }
    Some(region(name).map_or_else(|| GLOBE.to_owned(), flag))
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
fn region(name: &str) -> Option<String> {
    let chars: Vec<char> = name.chars().collect();
    if let Some(pair) = chars
        .windows(2)
        .find(|p| indicator(p[0]) && indicator(p[1]))
    {
        return Some(pair.iter().map(|&c| letter(c)).collect());
    }
    let lower = name.to_lowercase();
    let first = |regions: &[(&str, &[&str])]| {
        regions
            .iter()
            .flat_map(|(code, words)| words.iter().map(move |w| (*code, *w)))
            .filter_map(|(code, word)| find(&lower, word).map(|at| (at, word.len(), code)))
            .min_by_key(|&(at, len, _)| (at, std::cmp::Reverse(len)))
            .map(|(_, _, code)| code.to_owned())
    };
    first(REGIONS).or_else(|| first(&[MAINLAND]))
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
            ("UK London", "GB"),
            ("🇰🇷 Seoul", "KR"),
            ("Node 🇩🇪", "DE"),
        ] {
            assert_eq!(region(name).as_deref(), Some(code), "{name}");
        }
    }

    #[test]
    fn words_inside_others_are_not_regions() {
        for name in ["PUSH relay", "Premium 01", "Best node", "Trojan", "Auto"] {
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
        let codes = REGIONS.iter().chain([&MAINLAND]).map(|(code, _)| *code);
        for code in codes {
            let flag = flag(code.to_owned());
            assert!(kept.contains(&flag), "{code}: {flag} is not in emoji.txt");
        }
        assert!(kept.contains(GLOBE));
    }
}
