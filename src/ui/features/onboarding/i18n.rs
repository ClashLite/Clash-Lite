//! Build-time-compiled bilingual strings for onboarding.
use clashlite::i18n::{feature_format, feature_locales::ONBOARDING, feature_lookup};

/// Look up a nested localized string. Unknown keys stay visible to catch missing copy in tests.
pub(crate) fn lookup(tag: &str, key: &str) -> String {
    feature_lookup(ONBOARDING, tag, key)
        .unwrap_or(key)
        .to_owned()
}

pub(crate) fn tr(key: &str) -> String {
    lookup(clashlite::i18n::current_tag(), key)
}

pub(crate) fn trf(key: &str, args: &[(&str, &str)]) -> String {
    feature_format(
        feature_lookup(ONBOARDING, clashlite::i18n::current_tag(), key).unwrap_or(key),
        args,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locales_have_identical_keys_and_placeholders() {
        assert!(!ONBOARDING.is_empty());
        for (key, english, chinese) in ONBOARDING.iter() {
            assert!(!english.trim().is_empty(), "empty en string: {key}");
            assert!(!chinese.trim().is_empty(), "empty zh string: {key}");
            let placeholders = |s: &str| {
                let mut v: Vec<String> = s
                    .split('{')
                    .skip(1)
                    .filter_map(|p| p.split('}').next().map(str::to_owned))
                    .collect();
                v.sort();
                v
            };
            assert_eq!(
                placeholders(english),
                placeholders(chinese),
                "placeholder mismatch for {key}"
            );
        }
    }
    #[test]
    fn nested_lookup_and_format_work() {
        assert_eq!(lookup("en", "welcome.start"), "Get started");
        assert_eq!(lookup("zh-CN", "welcome.start"), "开始设置");
        assert!(lookup("en", "missing.key").contains("missing.key"));
        let s = lookup("en", "step")
            .replace("{current}", "2")
            .replace("{total}", "5");
        assert!(s.contains("2") && s.contains("5"));
    }
}
