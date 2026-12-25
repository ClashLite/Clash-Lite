//! Source configuration conversion into Clash Lite's native `backup::Bundle`.
use crate::backup::Bundle;
use crate::core::Files;
use crate::features::common::from_json_value;
use crate::preferences::Preferences;
use crate::subscriptions::Exported;
use serde_json::{Map, Value, json};
use std::collections::HashSet;

use super::super::model::sanitize_name;
use super::super::source::{self, Loaded};
use super::{NATIVE, NativeSelection};

const PREF_KEYS: &[&str] = &[
    "dashboard",
    "dark",
    "page",
    "mixed_port",
    "fallback",
    "fail_closed",
    "secure_dns",
    "auto_update_check",
    "update_channel",
    "core_log",
    "probe_target",
    "language",
    "global_shortcuts",
    "auto_restart",
    "silent_start",
    "keep_in_dock",
    "ipv6",
];

/// The usable profiles of the loaded source as `(stable id, name, configuration)`,
/// for read-only checks before a preview is confirmed.
pub(crate) fn loaded_profiles() -> Vec<(String, String, String)> {
    let guard = NATIVE.lock().unwrap_or_else(|e| e.into_inner());
    guard
        .as_ref()
        .and_then(|s| s.loaded.as_ref())
        .map(|loaded| {
            loaded
                .candidates
                .iter()
                .filter(|c| c.invalid.is_none() && !c.config.trim().is_empty())
                .map(|c| (c.stable.clone(), c.name.clone(), c.config.clone()))
                .collect()
        })
        .unwrap_or_default()
}

fn filter_prefs(v: &Value) -> Map<String, Value> {
    let mut out = Map::new();
    if let Some(obj) = v.as_object() {
        for &k in PREF_KEYS {
            if let Some(val) = obj.get(k) {
                out.insert(k.to_owned(), val.clone());
            }
        }
    }
    out
}

pub(super) struct Converted {
    pub(super) bundle: Bundle,
    pub(super) summary: Value,
}

fn prefs_from_source(loaded: &Loaded, current: &Files) -> Result<Option<Preferences>, String> {
    let Some(raw) = loaded.prefs.as_ref() else {
        return Ok(None);
    };
    if raw.is_null() {
        return Ok(None);
    }
    let Some(obj) = raw.as_object() else {
        return Err("prefs_invalid".into());
    };
    if obj.is_empty() {
        return Ok(None);
    }
    let filtered = filter_prefs(raw);
    if filtered.is_empty() {
        // Valid source with only machine-specific or non-importable keys.
        return Ok(None);
    }
    // Start from the target's choices so preferences outside the safe import
    // subset are preserved instead of being reset by serde defaults.
    let mut merged =
        serde_json::to_value(current.prefs.chosen()).map_err(|_| "prefs_invalid".to_string())?;
    let Some(base) = merged.as_object_mut() else {
        return Err("prefs_invalid".into());
    };
    for (key, value) in filtered {
        base.insert(key, value);
    }
    from_json_value::<Preferences>(&merged)
        .map(Some)
        .map_err(|_| "prefs_invalid".into())
}

fn dns_from_source(loaded: &Loaded) -> Result<Option<crate::dns::Settings>, String> {
    let Some(raw) = loaded.dns.as_ref() else {
        return Ok(None);
    };
    if raw.is_null() {
        return Ok(None);
    }
    let Some(obj) = raw.as_object() else {
        return Err("dns_invalid".into());
    };
    if obj.is_empty() {
        return Ok(None);
    }
    const KEYS: [&str; 6] = [
        "custom",
        "nameserver",
        "fallback",
        "policy",
        "fake_ip",
        "advanced",
    ];
    if obj.keys().any(|key| !KEYS.contains(&key.as_str())) {
        return Err("dns_invalid".into());
    }
    let settings =
        from_json_value::<crate::dns::Settings>(raw).map_err(|_| "dns_invalid".to_string())?;
    // `Settings::validate` skips value checks while custom DNS is off, but an imported
    // bundle must still reject malformed server addresses instead of failing later when
    // the user enables custom DNS and reuses the stored section.
    let has_values = !settings.nameserver.is_empty()
        || !settings.fallback.is_empty()
        || !settings.policy.is_empty()
        || settings.advanced.is_some();
    if settings.custom || has_values {
        let mut check = settings.clone();
        check.custom = true;
        if check.nameserver.is_empty() {
            check.nameserver.push("223.5.5.5".to_owned());
        }
        check.validate().map_err(|_| "dns_invalid".to_string())?;
    }
    Ok(Some(settings))
}

fn preference_diff(source: &Preferences, current: &Preferences) -> Vec<String> {
    let source = serde_json::to_value(source.chosen()).unwrap_or(Value::Null);
    let current = serde_json::to_value(current.chosen()).unwrap_or(Value::Null);
    PREF_KEYS
        .iter()
        .filter(|key| source.get(**key) != current.get(**key))
        .map(|key| (*key).to_owned())
        .collect()
}

pub(super) fn convert_loaded(
    loaded: &Loaded,
    current: &Files,
    include_prefs: bool,
    include_dns: bool,
    selection: &NativeSelection,
) -> Result<Converted, String> {
    let included_set: Option<HashSet<&str>> = selection
        .included
        .as_ref()
        .map(|list| list.iter().map(String::as_str).collect());
    let mut valid_selected: Vec<(&source::Candidate, String)> = Vec::new();
    let mut skipped_by_user = 0usize;
    for c in &loaded.candidates {
        if c.invalid.is_some() || c.config.trim().is_empty() {
            continue;
        }
        let Some(name) = sanitize_name(&c.name) else {
            continue;
        };
        if let Some(set) = included_set.as_ref()
            && !set.contains(c.stable.as_str())
        {
            skipped_by_user += 1;
            continue;
        }
        valid_selected.push((c, name));
    }

    // One target can only have one active profile. When the caller did not pass
    // an explicit `active_candidate`, refuse to silently pick the first enabled
    // source profile; otherwise honor the user's explicit choice (`""` = none).
    let chosen_active: Option<&str> = match selection.active_choice.as_deref() {
        Some("") => Some(""),
        Some(choice) => {
            if valid_selected.iter().any(|(c, _)| c.stable == choice) {
                Some(choice)
            } else {
                return Err("invalid_active_choice".into());
            }
        }
        None => {
            let enabled = valid_selected.iter().filter(|(c, _)| c.active).count();
            if enabled > 1 {
                return Err("multiple_active".into());
            }
            None
        }
    };

    let mut profiles = Vec::new();
    let mut active_claimed = false;
    for (c, name) in valid_selected {
        let active = match chosen_active {
            Some("") => false,
            Some(choice) => c.stable == choice,
            None => {
                let take = c.active && !active_claimed;
                if take {
                    active_claimed = true;
                }
                take
            }
        };
        profiles.push(Exported {
            name,
            link: c.link.clone(),
            interval: c.interval,
            via: crate::subscriptions::FetchVia::Auto,
            user_agent: None,
            timeout_secs: None,
            routes: Default::default(),
            choices: Default::default(),
            active,
            config: c.config.clone(),
        });
    }
    let source_prefs = if include_prefs {
        prefs_from_source(loaded, current)?
    } else {
        None
    };
    let source_dns = if include_dns {
        dns_from_source(loaded)?
    } else {
        None
    };
    let prefs_changed = source_prefs
        .as_ref()
        .map(|p| preference_diff(p, &current.prefs))
        .unwrap_or_default();
    let dns_changed = source_dns.as_ref().is_some_and(|d| d != &current.dns);
    let prefs = source_prefs.unwrap_or_else(|| current.prefs.chosen());
    let dns = source_dns.unwrap_or_else(|| current.dns.clone());
    let skipped_invalid = loaded
        .candidates
        .iter()
        .filter(|c| c.invalid.is_some() || c.config.trim().is_empty())
        .count();
    if profiles.is_empty() && prefs_changed.is_empty() && !dns_changed {
        if skipped_invalid > 0 && skipped_by_user == 0 {
            return Err("config_invalid".into());
        }
        let supplied = include_prefs
            && loaded
                .prefs
                .as_ref()
                .is_some_and(|v| !filter_prefs(v).is_empty())
            || include_dns
                && loaded
                    .dns
                    .as_ref()
                    .is_some_and(|v| v.as_object().is_some_and(|o| !o.is_empty()));
        return Err(if supplied {
            "no_changes"
        } else {
            "nothing_selected"
        }
        .into());
    }
    let current_cards = current.profiles.cards();
    let current_names: HashSet<&str> = current_cards.iter().map(|c| c.name.as_str()).collect();
    let current_active = current_cards.iter().any(|c| c.active);
    let mut seen = HashSet::new();
    let mut duplicate_names = 0usize;
    let mut same_name = 0usize;
    let mut active_profiles = 0usize;
    for profile in &profiles {
        if !seen.insert(profile.name.as_str()) {
            duplicate_names += 1;
        }
        if current_names.contains(profile.name.as_str()) {
            same_name += 1;
        }
        if profile.active {
            active_profiles += 1;
        }
    }
    let summary = json!({
        "profiles": profiles.len(),
        "active_profiles": active_profiles,
        "skipped_invalid": skipped_invalid,
        "skipped_by_user": skipped_by_user,
        "names": profiles.iter().take(20).map(|p| p.name.clone()).collect::<Vec<_>>(),
        "same_name": same_name,
        "duplicate_names": duplicate_names,
        "active_conflict": current_active && active_profiles > 0,
        "prefs_changed_keys": prefs_changed,
        "dns_changed": dns_changed,
    });
    Ok(Converted {
        bundle: Bundle::from_parts(prefs, dns, profiles),
        summary,
    })
}

/// Converts a scanned external source directly into Clash Lite's native `backup::Bundle`.
#[cfg(test)]
pub(crate) fn loaded_to_bundle(
    loaded: &Loaded,
    current: &Files,
    include_prefs: bool,
    include_dns: bool,
) -> Result<Bundle, String> {
    convert_loaded(
        loaded,
        current,
        include_prefs,
        include_dns,
        &NativeSelection::default(),
    )
    .map(|c| c.bundle)
}

#[cfg(test)]
pub(crate) fn build_native_bundle(
    current: &Files,
    include_prefs: bool,
    include_dns: bool,
) -> Result<Bundle, String> {
    let guard = NATIVE.lock().unwrap_or_else(|e| e.into_inner());
    let s = guard
        .as_ref()
        .ok_or_else(|| "not_initialized".to_string())?;
    let loaded = s.loaded.as_ref().ok_or_else(|| "no_source".to_string())?;
    loaded_to_bundle(loaded, current, include_prefs, include_dns)
}
