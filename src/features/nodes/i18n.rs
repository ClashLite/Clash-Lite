//! Module-owned bilingual strings. Locale JSON trees are flattened; missing keys
//! in the active language fall back to English. Keys are never user data.
use std::collections::BTreeMap;
use std::sync::OnceLock;

const EN: &str = include_str!("../../../locales/features/nodes/en.json");
const ZH: &str = include_str!("../../../locales/features/nodes/zh-CN.json");

type Table = BTreeMap<String, String>;

fn flatten(prefix: &str, value: &serde_json::Value, out: &mut Table) {
    match value {
        serde_json::Value::Object(map) => {
            for (key, item) in map {
                let next = if prefix.is_empty() {
                    key.clone()
                } else {
                    format!("{prefix}.{key}")
                };
                flatten(&next, item, out);
            }
        }
        serde_json::Value::String(text) => {
            out.insert(prefix.to_owned(), text.clone());
        }
        other => {
            out.insert(prefix.to_owned(), other.to_string());
        }
    }
}

fn parse(source: &str) -> Table {
    let mut table = Table::new();
    if let Ok(value) = serde_json::from_str::<serde_json::Value>(source) {
        flatten("", &value, &mut table);
    }
    table
}

fn tables() -> &'static (Table, Table) {
    static TABLES: OnceLock<(Table, Table)> = OnceLock::new();
    TABLES.get_or_init(|| (parse(EN), parse(ZH)))
}

/// Look up a translated string for the active interface language.
pub(crate) fn text(key: &str) -> String {
    let (en, zh) = tables();
    let chosen = if crate::i18n::current_tag().starts_with("zh") {
        zh
    } else {
        en
    };
    chosen
        .get(key)
        .or_else(|| en.get(key))
        .cloned()
        .unwrap_or_else(|| key.to_owned())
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
        let (en, zh) = tables();
        let en_keys: Vec<_> = en.keys().collect();
        let zh_keys: Vec<_> = zh.keys().collect();
        assert_eq!(en_keys, zh_keys);
        assert!(!en.is_empty());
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
