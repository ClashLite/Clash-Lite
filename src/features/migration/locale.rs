//! Build-time-compiled bilingual strings for the migration module.
use crate::i18n::{feature_locales::MIGRATION, feature_tr};

pub(crate) fn tr_static(key: &'static str) -> &'static str {
    feature_tr(MIGRATION, key).unwrap_or(key)
}

pub(crate) fn tr(key: &str) -> String {
    feature_tr(MIGRATION, key).unwrap_or(key).to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locales_have_the_same_keys() {
        assert!(!MIGRATION.is_empty());
        for (key, en, zh) in MIGRATION.iter() {
            assert!(!en.is_empty(), "{key}");
            assert!(!zh.is_empty(), "{key}");
        }
        assert!(tr("notice.plan_ready") != "notice.plan_ready");
    }
}
