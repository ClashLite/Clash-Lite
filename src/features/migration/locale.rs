//! Module-owned bilingual strings. Locale files live under locales/features/migration.
use crate::features::common::{Diagnostic, Severity};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::LazyLock;

const EN: &str = include_str!("../../../locales/features/migration/en.json");
const ZH: &str = include_str!("../../../locales/features/migration/zh-CN.json");

fn parse(text: &str) -> HashMap<String, String> {
    serde_json::from_str::<HashMap<String, Value>>(text)
        .map(|m| {
            m.into_iter()
                .filter_map(|(k, v)| v.as_str().map(|s| (k, s.to_string())))
                .collect()
        })
        .unwrap_or_default()
}

static MAP_EN: LazyLock<HashMap<String, String>> = LazyLock::new(|| parse(EN));
static MAP_ZH: LazyLock<HashMap<String, String>> = LazyLock::new(|| parse(ZH));

fn zh() -> bool {
    crate::i18n::current_tag().starts_with("zh")
}

pub(crate) fn current_locale() -> &'static str {
    crate::i18n::current_tag()
}

pub(crate) fn tr(key: &str) -> String {
    let map = if zh() { &*MAP_ZH } else { &*MAP_EN };
    if let Some(v) = map.get(key) {
        return v.clone();
    }
    if let Some(v) = MAP_EN.get(key) {
        return v.clone();
    }
    key.to_string()
}

pub(crate) fn tr_args(key: &str, args: &[(&str, &str)]) -> String {
    let mut out = tr(key);
    for (name, value) in args {
        let pat = format!("{{{name}}}");
        out = out.replace(&pat, value);
    }
    out
}

pub(crate) fn diag(code: &str, path: &str, severity: Severity) -> Diagnostic {
    Diagnostic::new(code, path, severity, tr(&format!("diag.{code}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locales_have_the_same_keys_and_resolve_args() {
        let en: HashMap<String, Value> = serde_json::from_str(EN).unwrap();
        let zh: HashMap<String, Value> = serde_json::from_str(ZH).unwrap();
        let mut en_keys: Vec<_> = en.keys().cloned().collect();
        let mut zh_keys: Vec<_> = zh.keys().cloned().collect();
        en_keys.sort();
        zh_keys.sort();
        assert_eq!(en_keys, zh_keys);
        for key in &en_keys {
            assert!(!en[key].as_str().unwrap_or("").is_empty(), "{key}");
        }
        let s = tr_args("item.groups", &[("n", "3")]);
        assert!(s.contains('3'), "{s}");
    }
}
