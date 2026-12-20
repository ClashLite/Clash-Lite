//! Module-owned bilingual strings. The shared generator only reads top-level locales.
//! Keeping the include here makes onboarding self-contained and avoids shared-file changes.
use serde_json::Value;
use std::sync::OnceLock;

static EN: OnceLock<Value> = OnceLock::new();
static ZH: OnceLock<Value> = OnceLock::new();

fn document(tag: &str) -> &'static Value {
    if tag.starts_with("zh") {
        ZH.get_or_init(|| {
            serde_json::from_str(include_str!(
                "../../../../locales/features/onboarding/zh-CN.json"
            ))
            .expect("onboarding zh-CN locale")
        })
    } else {
        EN.get_or_init(|| {
            serde_json::from_str(include_str!(
                "../../../../locales/features/onboarding/en.json"
            ))
            .expect("onboarding en locale")
        })
    }
}

/// Look up a nested localized string. Unknown keys stay visible to catch missing copy in tests.
pub(crate) fn lookup(tag: &str, key: &str) -> String {
    let mut cursor = document(tag);
    for part in key.split('.') {
        match cursor.get(part) {
            Some(next) => cursor = next,
            None => return key.to_owned(),
        }
    }
    cursor
        .as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| key.to_owned())
}

pub(crate) fn tr(key: &str) -> String {
    lookup(crate::i18n::current_tag(), key)
}

pub(crate) fn trf(key: &str, args: &[(&str, &str)]) -> String {
    let mut s = tr(key);
    for (name, value) in args {
        s = s.replace(&format!("{{{name}}}"), value);
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    fn leaves(value: &Value, prefix: &str, out: &mut std::collections::BTreeMap<String, String>) {
        if let Some(obj) = value.as_object() {
            for (k, v) in obj {
                leaves(v, &format!("{prefix}.{k}"), out);
            }
        } else if let Some(s) = value.as_str() {
            out.insert(prefix.to_owned(), s.to_owned());
        }
    }
    fn all(tag: &str) -> std::collections::BTreeMap<String, String> {
        let mut out = std::collections::BTreeMap::new();
        leaves(document(tag), "", &mut out);
        out
    }
    #[test]
    fn locales_have_identical_keys_and_placeholders() {
        let en = all("en");
        let zh = all("zh-CN");
        assert_eq!(en.keys().collect::<Vec<_>>(), zh.keys().collect::<Vec<_>>());
        for (key, english) in &en {
            let chinese = zh.get(key).unwrap();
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
