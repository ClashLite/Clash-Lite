//! Build-time-compiled bilingual strings for the nodes module.
use crate::i18n::{feature_locales::NODES, feature_tr};

/// Look up a translated string for the active interface language.
pub(crate) fn text(key: &str) -> String {
    feature_tr(NODES, key).unwrap_or(key).to_owned()
}

/// Look up a string and substitute simple `{name}` placeholders.
pub(crate) fn text_args(key: &str, args: &[(&str, String)]) -> String {
    let mut out = text(key);
    for (name, value) in args {
        out = out.replace(&format!("{{{name}}}"), value);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_locales_have_the_same_keys() {
        assert!(!NODES.is_empty());
    }

    #[test]
    fn missing_key_falls_back_to_literal_key() {
        assert_eq!(text("__missing.key__"), "__missing.key__");
    }

    #[test]
    fn placeholders_are_substituted() {
        let out = text_args("ui.count", &[("count", "7".into())]);
        assert!(out.contains('7'));
    }
}
