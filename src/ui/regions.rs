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
