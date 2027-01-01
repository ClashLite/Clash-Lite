//! Shared presentation rules for the DNS/TUN interface picker.

/// Keep exact device identifiers for submission, including a saved name that
/// disappeared after a network change. Validation remains with the service.
pub fn interface_options(
    names: &[String],
    query: &str,
    current: &str,
    auto_label: &str,
) -> Vec<String> {
    let query = query.trim();
    let needle = query.to_lowercase();
    let mut seen = std::collections::HashSet::new();
    let mut options = Vec::new();
    for name in std::iter::once("auto")
        .chain(names.iter().map(String::as_str))
        .chain([current])
    {
        if name.trim().is_empty() || !seen.insert(name) {
            continue;
        }
        if needle.is_empty()
            || name.to_lowercase().contains(&needle)
            || (name == "auto" && auto_label.to_lowercase().contains(&needle))
        {
            options.push(name.to_owned());
        }
    }
    if !query.is_empty() && !seen.contains(query) && !query.eq_ignore_ascii_case(auto_label) {
        options.push(query.to_owned());
    }
    options
}

use serde_json::{Value, json};

/// Send only leaves this render actually changed. The backend applies the
/// patch to its latest draft, so fast keystrokes from an older snapshot cannot
/// overwrite fields edited in another section.
pub fn diff_leaves(base: &Value, next: &Value, path: &mut Vec<String>, out: &mut Vec<Value>) {
    if let (Some(a), Some(b)) = (base.as_object(), next.as_object()) {
        for (key, old) in a {
            if let Some(new) = b.get(key) {
                path.push(key.clone());
                diff_leaves(old, new, path, out);
                path.pop();
            }
        }
        for (key, new) in b {
            if !a.contains_key(key) {
                path.push(key.clone());
                out.push(json!({"path": path, "value": new, "base": Value::Null}));
                path.pop();
            }
        }
    } else if base != next {
        // The backend compares this value with its latest draft, so a patch
        // rendered from an older snapshot cannot silently replace newer data.
        out.push(json!({"path": path, "value": next, "base": base}));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picker_keeps_unique_exact_names_and_offline_selection() {
        let names = ["", "auto", "en0", "Wi-Fi 2", "en0", " "].map(String::from);
        assert_eq!(
            interface_options(&names, "", "en9", "Automatic"),
            ["auto", "en0", "Wi-Fi 2", "en9"]
        );
        assert_eq!(
            interface_options(&names, " wi ", "en9", "Automatic"),
            ["Wi-Fi 2", "wi"]
        );
        assert_eq!(
            interface_options(&[], "Automatic", "", "Automatic"),
            ["auto"]
        );
        assert_eq!(
            interface_options(&[], " eth0 ", "auto", "Automatic"),
            ["eth0"]
        );
    }

    #[test]
    fn picker_keeps_all_results_beyond_the_visible_rows() {
        let mut names: Vec<_> = (0..64).map(|i| format!("utun{i}")).collect();
        let long = "a".repeat(64);
        names.push(long.clone());
        assert_eq!(interface_options(&names, "", "auto", "Automatic").len(), 66);
        assert_eq!(interface_options(&names, &long, &long, "Automatic"), [long]);
    }
}
