//! Flags for proxy nodes, drawn from the shared region matcher.

pub(super) use clashlite::regions::node_region;

pub(super) const GLOBE: &str = "🌐";

/// The flag for a server named `name`, a globe when its region is unknown, and
/// `None` for groups and built-ins such as DIRECT.
pub(super) fn node_flag(name: &str, kind: Option<&str>) -> Option<String> {
    node_region(name, kind).map(|code| region_flag(&code))
}

/// The flag for a code from [`node_region`], a globe for an unknown region.
pub(super) fn region_flag(code: &str) -> String {
    if code.is_empty() {
        GLOBE.to_owned()
    } else {
        flag(code.to_owned())
    }
}

/// Compact display label for a region filter pill (Chinese names for `zh-CN`,
/// ISO codes for English).
pub(super) fn region_pill_label(code: &str) -> String {
    let zh = clashlite::i18n::t().groups.all_regions == "全部";
    if code.is_empty() {
        return if zh { "其他" } else { "Other" }.to_owned();
    }
    if zh {
        match code {
            "HK" => return "香港".into(),
            "TW" => return "台湾".into(),
            "JP" => return "日本".into(),
            "SG" => return "新加坡".into(),
            "US" => return "美国".into(),
            "KR" => return "韩国".into(),
            "GB" => return "英国".into(),
            "DE" => return "德国".into(),
            "FR" => return "法国".into(),
            "NL" => return "荷兰".into(),
            "AU" => return "澳大利亚".into(),
            "CA" => return "加拿大".into(),
            "IN" => return "印度".into(),
            "RU" => return "俄罗斯".into(),
            "TR" => return "土耳其".into(),
            "AR" => return "阿根廷".into(),
            "BR" => return "巴西".into(),
            "MY" => return "马来西亚".into(),
            "TH" => return "泰国".into(),
            "VN" => return "越南".into(),
            "PH" => return "菲律宾".into(),
            "ID" => return "印尼".into(),
            "CH" => return "瑞士".into(),
            "SE" => return "瑞典".into(),
            "IT" => return "意大利".into(),
            "ES" => return "西班牙".into(),
            "PL" => return "波兰".into(),
            "IE" => return "爱尔兰".into(),
            "AE" => return "阿联酋".into(),
            _ => {}
        }
    }
    code.to_owned()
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
