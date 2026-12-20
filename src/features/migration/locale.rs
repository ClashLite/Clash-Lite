//! Build-time-compiled bilingual strings for the migration module.
use crate::features::common::{Diagnostic, Severity};
use crate::i18n::{feature_format, feature_locales::MIGRATION, feature_tr};

pub(crate) fn current_locale() -> &'static str {
    crate::i18n::current_tag()
}

pub(crate) fn tr(key: &str) -> String {
    feature_tr(MIGRATION, key).unwrap_or(key).to_owned()
}

pub(crate) fn tr_args(key: &str, args: &[(&str, &str)]) -> String {
    feature_format(feature_tr(MIGRATION, key).unwrap_or(key), args)
}

pub(crate) fn diag(code: &str, path: &str, severity: Severity) -> Diagnostic {
    Diagnostic::new(code, path, severity, tr(&format!("diag.{code}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locales_have_the_same_keys_and_resolve_args() {
        assert!(!MIGRATION.is_empty());
        for (key, en, zh) in MIGRATION.iter() {
            assert!(!en.is_empty(), "{key}");
            assert!(!zh.is_empty(), "{key}");
        }
        let s = tr_args("item.groups", &[("n", "3")]);
        assert!(s.contains('3'), "{s}");
    }
}
