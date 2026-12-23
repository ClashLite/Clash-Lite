//! Interface strings. Each language is one file in `locales/`, checked and
//! turned into the typed [`Strings`] at build time.

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::sync::atomic::{AtomicUsize, Ordering};

include!(concat!(env!("OUT_DIR"), "/strings.rs"));

static CURRENT: AtomicUsize = AtomicUsize::new(usize::MAX);

/// The strings of the current language.
pub fn t() -> &'static Strings {
    LOCALES[current()].1
}

/// The service can report a conflict in the language active before a locale switch.
pub(crate) fn proxy_conflict(message: &str) -> bool {
    LOCALES.iter().any(|(_, tr)| {
        [
            tr.network.existing,
            tr.network.address_taken,
            tr.proxy_settings.macos_existing,
            tr.proxy_settings.gnome_existing,
            tr.proxy_settings.kde_existing,
        ]
        .contains(&message)
    })
}

pub(crate) fn current_tag() -> &'static str {
    LOCALES[current()].0
}

impl FeatureTable {
    fn entry_at(&self, offset: u32) -> (&'static str, &'static str, &'static str) {
        let rest = &self.blob[offset as usize..];
        let mut parts = rest.split('\x1f');
        let k = parts.next().unwrap_or("");
        let en = parts.next().unwrap_or("");
        let zh = parts.next().unwrap_or("");
        (k, en, zh)
    }

    #[cfg(test)]
    pub(crate) fn is_empty(&self) -> bool {
        self.offsets.is_empty()
    }

    #[cfg(test)]
    pub(crate) fn iter(&self) -> impl Iterator<Item = (&'static str, &'static str, &'static str)> {
        let this = *self;
        this.offsets.iter().map(move |&off| this.entry_at(off))
    }
}

pub(crate) fn feature_lookup(table: FeatureTable, tag: &str, key: &str) -> Option<&'static str> {
    let idx = table
        .offsets
        .binary_search_by(|&off| table.entry_at(off).0.cmp(key))
        .ok()?;
    let (_, en, zh) = table.entry_at(table.offsets[idx]);
    Some(if tag.starts_with("zh") { zh } else { en })
}

pub(crate) fn feature_tr(table: FeatureTable, key: &str) -> Option<&'static str> {
    feature_lookup(table, current_tag(), key)
}

pub(crate) fn feature_format(template: &str, args: &[(&str, &str)]) -> String {
    let mut out = template.to_owned();
    for (name, value) in args {
        out = out.replace(&format!("{{{name}}}"), value);
    }
    out
}

fn current() -> usize {
    match CURRENT.load(Ordering::Relaxed) {
        usize::MAX => index(FALLBACK).unwrap_or(0),
        i => i,
    }
}

fn index(tag: &str) -> Option<usize> {
    LOCALES.iter().position(|(t, _)| *t == tag)
}

/// Every available language as `(tag, own name)`.
pub fn languages() -> impl Iterator<Item = (&'static str, &'static str)> {
    LOCALES.iter().map(|(tag, s)| (*tag, s.language.name))
}

/// Languages named by the POSIX locale variables, most preferred first.
pub fn environment() -> Vec<String> {
    ["LANGUAGE", "LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .filter_map(|v| std::env::var(v).ok())
        .flat_map(|v| v.split(':').map(str::to_owned).collect::<Vec<_>>())
        .filter(|v| !v.is_empty() && v != "C" && v != "POSIX" && !v.starts_with("C."))
        .collect()
}

/// Picks the language for the user's choice and the system's preferred
/// languages (most preferred first). Returns whether it changed.
pub fn apply<'a>(choice: Language, system: impl IntoIterator<Item = &'a str>) -> bool {
    // Tests run in parallel and compare against `t()`, so the language stays fixed.
    if cfg!(test) {
        return false;
    }
    let i = resolve(choice, system);
    CURRENT.swap(i, Ordering::Relaxed) != i
}

fn resolve<'a>(choice: Language, system: impl IntoIterator<Item = &'a str>) -> usize {
    match choice.0 {
        Some(tag) => index(tag),
        None => system.into_iter().find_map(matching),
    }
    .or_else(|| index(FALLBACK))
    .unwrap_or(0)
}

/// The best available language for one system tag: the exact tag, then the
/// same language with its usual script (`zh-Hans-CN` is `zh-CN`), then the
/// language alone.
fn matching(system: &str) -> Option<usize> {
    let system = system.replace('_', "-");
    let mut parts = system.split('-');
    let language = parts.next()?.to_ascii_lowercase();
    let rest: Vec<_> = parts.collect();
    // An explicit script takes precedence over the region (e.g. zh-Hans-TW).
    let traditional = rest
        .iter()
        .find_map(|p| {
            if p.eq_ignore_ascii_case("hans") {
                Some(false)
            } else if p.eq_ignore_ascii_case("hant") {
                Some(true)
            } else {
                None
            }
        })
        .unwrap_or_else(|| {
            rest.iter()
                .any(|p| ["tw", "hk", "mo"].iter().any(|r| p.eq_ignore_ascii_case(r)))
        });
    let candidates = LOCALES.iter().enumerate().filter(|(_, (tag, _))| {
        tag.split('-')
            .next()
            .is_some_and(|l| l.eq_ignore_ascii_case(&language))
    });
    let mut first = None;
    for (i, (tag, _)) in candidates {
        if tag.eq_ignore_ascii_case(&system) {
            return Some(i);
        }
        let tag_traditional = ["TW", "HK", "MO", "Hant"]
            .iter()
            .any(|r| tag.split('-').skip(1).any(|p| p.eq_ignore_ascii_case(r)));
        if language == "zh" && tag_traditional != traditional {
            continue;
        }
        first.get_or_insert(i);
    }
    first
}

/// Fills `{name}` placeholders. `{{` and `}}` are literal braces.
fn render(template: &str, args: &[(&str, &dyn std::fmt::Display)]) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(template.len() + 16);
    let mut rest = template;
    while let Some(i) = rest.find(['{', '}']) {
        out.push_str(&rest[..i]);
        let tail = &rest[i..];
        if tail.starts_with("{{") || tail.starts_with("}}") {
            out.push_str(&tail[..1]);
            rest = &tail[2..];
        } else if let Some(end) = tail.find('}').filter(|_| tail.starts_with('{')) {
            let name = &tail[1..end];
            if let Some((_, value)) = args.iter().find(|(n, _)| *n == name) {
                let _ = write!(out, "{value}");
            }
            rest = &tail[end + 1..];
        } else {
            out.push_str(&tail[..1]);
            rest = &tail[1..];
        }
    }
    out.push_str(rest);
    out
}

/// The user's language choice; the default follows the system.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Language(Option<&'static str>);

impl Language {
    pub const SYSTEM: Self = Self(None);
    pub fn fixed(tag: &str) -> Self {
        Self(index(tag).map(|i| LOCALES[i].0))
    }
    pub fn tag(self) -> Option<&'static str> {
        self.0
    }
}

impl Serialize for Language {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        self.0.serialize(s)
    }
}

// A language removed in a later version falls back to following the system.
impl<'de> Deserialize<'de> for Language {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Ok(Option::<String>::deserialize(d)?
            .map(|tag| Self::fixed(&tag))
            .unwrap_or_default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placeholders_are_filled_once_and_braces_escape() {
        assert_eq!(
            render("{a} / {b} {{a}} {a}", &[("a", &"{b}"), ("b", &2)]),
            "{b} / 2 {a} {b}"
        );
        assert_eq!(render("no args }", &[]), "no args }");
    }

    #[test]
    fn system_languages_resolve_to_the_closest_locale() {
        let pick = |tags: &[&str]| LOCALES[resolve(Language::SYSTEM, tags.iter().copied())].0;
        assert_eq!(pick(&["zh-Hans-CN", "en-US"]), "zh-CN");
        assert_eq!(pick(&["zh-Hans-TW", "en"]), "zh-CN");
        assert_eq!(pick(&["zh-Hant-CN", "en"]), "en");
        assert_eq!(pick(&["zh_CN.UTF-8"]), "zh-CN");
        assert_eq!(pick(&["en-GB"]), "en");
        assert_eq!(pick(&["fr-FR", "zh-CN"]), "zh-CN");
        assert_eq!(pick(&["fr-FR"]), FALLBACK);
        // Traditional Chinese is not offered, so it falls through.
        assert_eq!(pick(&["zh-TW"]), FALLBACK);
        assert_eq!(
            LOCALES[resolve(Language::fixed("zh-CN"), ["en-US"])].0,
            "zh-CN"
        );
        assert_eq!(
            LOCALES[resolve(Language::fixed("xx"), ["zh-CN"])].0,
            "zh-CN"
        );
    }

    #[test]
    fn language_choice_round_trips_and_forgets_unknown_tags() {
        let json = serde_json::to_string(&Language::fixed("en")).unwrap();
        assert_eq!(json, "\"en\"");
        assert_eq!(
            serde_json::from_str::<Language>(&json).unwrap(),
            Language::fixed("en")
        );
        assert_eq!(
            serde_json::from_str::<Language>("\"xx\"").unwrap(),
            Language::SYSTEM
        );
        assert_eq!(
            serde_json::from_str::<Language>("null").unwrap(),
            Language::SYSTEM
        );
    }

    #[test]
    fn every_language_names_itself() {
        assert!(languages().all(|(_, name)| !name.is_empty()));
        assert!(languages().any(|(tag, _)| tag == BASE));
    }

    // Lines that parse or match third-party data, not UI text, end with `// l10n: data`.
    #[test]
    fn interface_text_lives_in_locales() {
        let mut found = Vec::new();
        scan_dir(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
            &mut found,
        );
        assert!(
            found.is_empty(),
            "move these strings to locales/: {found:#?}"
        );
    }

    fn scan_dir(dir: &std::path::Path, found: &mut Vec<String>) {
        let mut entries: Vec<_> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        entries.sort();
        for path in entries {
            if path.is_dir() {
                scan_dir(&path, found);
            } else if path.extension().is_some_and(|e| e == "rs")
                && path.file_name().is_some_and(|n| n != "tests.rs")
            {
                let text = std::fs::read_to_string(&path).unwrap();
                for (n, line) in production_lines(&text) {
                    found.push(format!("{}:{}: {}", path.display(), n, line.trim()));
                }
            }
        }
    }

    // Skips items marked `#[test]` or `#[cfg(test)]` by counting braces.
    fn production_lines(text: &str) -> Vec<(usize, &str)> {
        let han = |c: char| matches!(c, '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}');
        let mut out = Vec::new();
        let mut skipping = false;
        let mut depth = 0i64;
        let mut opened = false;
        for (index, line) in text.lines().enumerate() {
            let code = line.trim();
            if !skipping && (code.starts_with("#[test]") || code.starts_with("#[cfg(test)]")) {
                skipping = true;
                depth = 0;
                opened = false;
                continue;
            }
            if skipping {
                depth += line.matches('{').count() as i64 - line.matches('}').count() as i64;
                opened |= line.contains('{');
                if (opened && depth <= 0) || (!opened && code.ends_with(';')) {
                    skipping = false;
                }
                continue;
            }
            if code.starts_with("//") || code.ends_with("// l10n: data") {
                continue;
            }
            if line.chars().any(han) {
                out.push((index + 1, line));
            }
        }
        out
    }

    #[test]
    fn guard_skips_tests_and_comments() {
        let src = "fn a() {}\n// 注释\n#[cfg(test)]\nmod t {\n    fn b() { \"中\"; }\n}\n#[test]\nfn c() {\n    \"文\";\n}\nconst X: &str = \"字\"; // l10n: data\nfn d() { \"漏\" }\n";
        let lines: Vec<_> = production_lines(src).into_iter().map(|(n, _)| n).collect();
        assert_eq!(lines, [12]);
    }
}
