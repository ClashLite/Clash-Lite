//! Shared helpers for custom proxy groups and proxy chains across both
//! desktop frontends (`ui` and `ui_cpui`).

use std::collections::HashSet;

/// Returns `true` when `name` is an auto-generated intermediate hop clone
/// (`"<chain> #N"`) synthesized for one of the known `chain_names`.
pub fn is_generated_chain_hop<'a>(
    name: &str,
    mut chain_names: impl Iterator<Item = &'a str>,
) -> bool {
    chain_names.any(|ch| {
        name.strip_prefix(ch)
            .and_then(|rest| rest.strip_prefix(" #"))
            .is_some_and(|idx| !idx.is_empty() && idx.bytes().all(|b| b.is_ascii_digit()))
    })
}

/// Generates a non-conflicting copy name such as `"Tokyo Copy"` or `"Tokyo Copy 2"`.
pub fn suggest_copy_name(base: &str, existing: &HashSet<String>, suffix: &str) -> String {
    let trimmed = base.trim();
    let candidate = format!("{trimmed} {suffix}");
    if !existing.contains(&candidate) {
        return candidate;
    }
    for n in 2..=999 {
        let numbered = format!("{trimmed} {suffix} {n}");
        if !existing.contains(&numbered) {
            return numbered;
        }
    }
    candidate
}
