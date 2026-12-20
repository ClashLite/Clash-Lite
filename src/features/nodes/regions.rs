//! Reuses Clash Lite's bundled region matcher (`crate::ui::regions`).
#[cfg(test)]
use crate::ui::regions::region;
pub(crate) use crate::ui::regions::{is_known_region_code, node_region};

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
