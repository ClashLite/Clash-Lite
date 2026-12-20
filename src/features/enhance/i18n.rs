//! Runtime translations for the enhance module. The shared build only compiles
//! locales/*.json, so this module loads its own two resource files synchronously.
use std::collections::HashMap;
use std::sync::OnceLock;

static ENGLISH: OnceLock<HashMap<String, String>> = OnceLock::new();
static CHINESE: OnceLock<HashMap<String, String>> = OnceLock::new();

fn parse(file: &str) -> HashMap<String, String> {
    let value: serde_json::Value = serde_json::from_str(file).unwrap_or(serde_json::Value::Null);
    value
        .as_object()
        .map(|map| {
            map.iter()
                .filter_map(|(key, value)| {
                    value.as_str().map(|text| (key.clone(), text.to_owned()))
                })
                .collect()
        })
        .unwrap_or_default()
}

fn english() -> &'static HashMap<String, String> {
    ENGLISH.get_or_init(|| parse(include_str!("../../../locales/features/enhance/en.json")))
}

fn chinese() -> &'static HashMap<String, String> {
    CHINESE.get_or_init(|| parse(include_str!("../../../locales/features/enhance/zh-CN.json")))
}

fn lookup<'a>(key: &str) -> Option<&'a str> {
    let table = if crate::i18n::current_tag() == "zh-CN" {
        chinese()
    } else {
        english()
    };
    table.get(key).map(String::as_str)
}

/// Uses the current interface language, falling back to English for a missing key.
pub(crate) fn tr(key: &str) -> &'static str {
    if let Some(text) = lookup(key) {
        return text;
    }
    english().get(key).map(String::as_str).unwrap_or("")
}
#[cfg(test)]
mod tests {
    #[test]
    fn translations_have_the_same_keys_and_placeholders() {
        let en: serde_json::Value =
            serde_json::from_str(include_str!("../../../locales/features/enhance/en.json"))
                .unwrap();
        let zh: serde_json::Value =
            serde_json::from_str(include_str!("../../../locales/features/enhance/zh-CN.json"))
                .unwrap();
        let en = en.as_object().unwrap();
        let zh = zh.as_object().unwrap();
        assert_eq!(en.len(), zh.len());
        for (key, value) in en {
            let other = zh
                .get(key)
                .unwrap_or_else(|| panic!("missing zh-CN key {key}"));
            assert!(
                other.as_str().is_some(),
                "translation {key} must be a string"
            );
            let mut a: Vec<_> = placeholder_names(value.as_str().unwrap());
            let mut b: Vec<_> = placeholder_names(other.as_str().unwrap());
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
