//! Build-time-compiled translations for the enhance module.
use crate::i18n::{feature_locales::ENHANCE, feature_tr};

/// Uses the current interface language, falling back to English for a missing key.
pub(crate) fn tr(key: &str) -> &'static str {
    feature_tr(ENHANCE, key).unwrap_or("")
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn translations_have_the_same_keys_and_placeholders() {
        assert!(!ENHANCE.is_empty());
        for (key, en, zh) in ENHANCE.iter() {
            let mut a = placeholder_names(en);
            let mut b = placeholder_names(zh);
            a.sort();
            b.sort();
            assert_eq!(a, b, "placeholders differ for {key}");
        }
    }

    fn placeholder_names(text: &str) -> Vec<String> {
        let mut names = Vec::new();
        let mut rest = text;
        while let Some(index) = rest.find('{') {
            rest = &rest[index + 1..];
            if rest.starts_with('{') {
                rest = &rest[1..];
                continue;
            }
            if let Some(end) = rest.find('}') {
                names.push(rest[..end].to_owned());
                rest = &rest[end + 1..];
            }
        }
        names
    }
}
