//! Local document operations shared by the desktop editor and the Android adapter.
//! The catalog still owns validation, atomic replacement and edit history.
use super::{Result, file_hash, read_snapshot};
use crate::i18n::t;
use std::path::Path;

pub const MAX_BYTES: usize = super::MAX as usize;

/// Hash the original bytes, before normalising line endings for either editor.
pub fn open(path: &Path) -> Result<(String, String, bool)> {
    let raw = read_snapshot(path)?;
    let crlf = raw.contains("\r\n");
    let hash = file_hash(&raw);
    Ok((
        hash,
        if crlf { raw.replace("\r\n", "\n") } else { raw },
        crlf,
    ))
}

pub fn restore_newlines(text: String, crlf: bool) -> String {
    if crlf {
        text.replace("\r\n", "\n").replace('\n', "\r\n")
    } else {
        text
    }
}

/// Differences listed before the rest is only counted.
const COMPARE_SHOWN: usize = 200;

/// Where an open document differs from the file it came from, one line each, with
/// secrets left out by the diff. `Err` when either side is not a YAML document.
pub fn compare_lines(source: &Path, draft: &str) -> Result<Vec<String>> {
    use crate::features::compat::yaml::{self, Limits};
    let disk = read_snapshot(source)?;
    let parse = |text: &str| yaml::parse_with(text, Limits::default()).value;
    let (Some(before), Some(after)) = (parse(&disk), parse(draft)) else {
        return Err(t().files.editor.compare_unreadable);
    };
    let diffs = crate::features::compat::diff::diff_trees(
        "edit",
        "compare",
        "source_changed",
        "review",
        &before,
        &after,
    );
    let shown = |v: &serde_json::Value| {
        let text = match v {
            serde_json::Value::String(s) => s.clone(),
            serde_json::Value::Null => "—".into(),
            other => serde_json::to_string(other).unwrap_or_default(),
        };
        text.chars().take(120).collect::<String>()
    };
    let mut lines: Vec<String> = diffs
        .iter()
        .take(COMPARE_SHOWN)
        .map(|d| format!("{}  {} → {}", d.path, shown(&d.before), shown(&d.after)))
        .collect();
    if diffs.len() > COMPARE_SHOWN {
        lines.push(t().files.editor.compare_more(diffs.len() - COMPARE_SHOWN));
    }
    Ok(lines)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn document_round_trip_preserves_hash_and_newlines() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("sample.yaml");
        for end in ["\r\n", "\n"] {
            let source = format!("# 切换🌎{end}mode: rule{end}");
            std::fs::write(&file, &source).unwrap();
            let (hash, text, crlf) = open(&file).unwrap();
            assert_eq!(hash, file_hash(&source));
            assert_eq!(text, "# 切换🌎\nmode: rule\n");
            assert_eq!(restore_newlines(text, crlf), source);
        }
    }

    #[test]
    fn document_diff_hides_values_and_limits_large_changes() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("test.yaml");
        std::fs::write(&file, "mode: rule\npassword: QA_OLD_SECRET\n").unwrap();
        let draft = "mode: global\npassword: QA_NEW_SECRET\n";
        let lines = compare_lines(&file, draft).unwrap().join(" ");
        assert!(lines.contains("global") && lines.contains("rule"));
        assert!(!lines.contains("QA_"));
        assert!(compare_lines(&file, "bad: [").is_err());
        let many = (0..250)
            .map(|n| format!("item{n}: {n}\n"))
            .collect::<String>();
        assert_eq!(
            compare_lines(&file, &many).unwrap().len(),
            COMPARE_SHOWN + 1
        );
    }
}
