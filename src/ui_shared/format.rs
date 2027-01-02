//! Shared formatting, chain-parsing, path-parsing, and diagnostics helpers
//! used by both desktop frontends (`src/ui/` and `src/ui_cpui/`).

use serde_json::Value;

pub fn bytes(n: u64) -> String {
    match n {
        0..=1023 => format!("{n} B"),
        1024..=1048575 => format!("{:.1} KiB", n as f64 / 1024.),
        1048576..=1073741823 => format!("{:.1} MiB", n as f64 / 1048576.),
        _ => format!("{:.2} GiB", n as f64 / 1073741824.),
    }
}

pub(crate) fn split_bytes(n: u64) -> (String, String) {
    let formatted = bytes(n);
    match formatted.split_once(' ') {
        Some((num, unit)) => (num.to_owned(), unit.to_owned()),
        None => (formatted, String::new()),
    }
}

pub(crate) fn age(time: u64) -> String {
    let f = &clashlite::i18n::t().files;
    if time == 0 {
        return f.never_updated.into();
    }
    match clashlite::subscriptions::now().saturating_sub(time) {
        0..60 => f.just_updated.into(),
        v @ 60..3600 => f.minutes_ago(v / 60),
        v @ 3600..86400 => f.hours_ago(v / 3600),
        v => f.days_ago(v / 86400),
    }
}

pub(crate) fn compact_rate_parts(value: u64) -> (String, &'static str) {
    const KIB: f64 = 1024.;
    const MIB: f64 = 1024. * 1024.;
    const GIB: f64 = 1024. * 1024. * 1024.;
    if value < 1024 {
        (value.to_string(), "B/s")
    } else if value < 1024 * 1024 {
        (format!("{:.0}", value as f64 / KIB), "KiB/s")
    } else if value < 1024 * 1024 * 1024 {
        let m = value as f64 / MIB;
        if m >= 100. {
            (format!("{m:.0}"), "MiB/s")
        } else {
            (format!("{m:.1}"), "MiB/s")
        }
    } else {
        let g = value as f64 / GIB;
        if g >= 10. {
            (format!("{g:.0}"), "GiB/s")
        } else {
            (format!("{g:.1}"), "GiB/s")
        }
    }
}

/// Shortens long filesystem paths in the middle while preserving leading and
/// trailing segments.
pub(crate) fn middle_ellipsis(path: &str, max_chars: usize) -> String {
    let total = path.chars().count();
    if max_chars < 8 || total <= max_chars {
        return path.to_owned();
    }
    let sep = if path.contains('\\') && !path.contains('/') {
        '\\'
    } else {
        '/'
    };
    let parts: Vec<&str> = path.split(sep).collect();
    if parts.len() >= 4 {
        let sep_str = sep.to_string();
        let lead_count = if parts[0].is_empty() { 3 } else { 2 }.min(parts.len() - 2);
        let tail_count = 2.min(parts.len() - lead_count);
        let head = parts[..lead_count].join(&sep_str);
        let tail = parts[parts.len() - tail_count..].join(&sep_str);
        let candidate = format!("{head}{sep}…{sep}{tail}");
        if candidate.chars().count() <= max_chars {
            return candidate;
        }
        let tail1 = parts[parts.len() - 1];
        let compact = format!("{head}{sep}…{sep}{tail1}");
        if compact.chars().count() <= max_chars {
            return compact;
        }
        let head1_count = if parts[0].is_empty() { 2 } else { 1 };
        let head1 = parts[..head1_count].join(&sep_str);
        let minimal = format!("{head1}{sep}…{sep}{tail1}");
        if minimal.chars().count() <= max_chars {
            return minimal;
        }
    }
    let budget = max_chars.saturating_sub(1);
    let head_len = budget / 2;
    let tail_len = budget - head_len;
    let head: String = path.chars().take(head_len).collect();
    let tail: String = path
        .chars()
        .rev()
        .take(tail_len)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    format!("{head}…{tail}")
}

/// Parsed representation of one node inside the visual proxy chain.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ChainNode {
    Local,
    Group(String),
    Exit {
        name: String,
        region: Option<String>,
    },
    Direct,
    Reject(String),
    Collapsed {
        count: usize,
        hidden: Vec<String>,
    },
}

fn is_direct_chain(chain: &str) -> bool {
    chain
        .rsplit(" → ")
        .next()
        .map_or(chain, str::trim)
        .trim_matches(|c| c == ' ' || c == '\t')
        .eq_ignore_ascii_case("DIRECT")
}

pub(crate) fn parse_chain_hops(chain: &str) -> Vec<ChainNode> {
    let trimmed = chain.trim();
    if trimmed.is_empty() {
        return vec![ChainNode::Local];
    }
    if is_direct_chain(trimmed) {
        return vec![ChainNode::Local, ChainNode::Direct];
    }
    let hops: Vec<&str> = trimmed
        .split(" → ")
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if hops.is_empty() {
        return vec![ChainNode::Local];
    }
    let mut nodes = Vec::with_capacity(hops.len() + 1);
    nodes.push(ChainNode::Local);
    let last_idx = hops.len() - 1;
    for (idx, hop) in hops.into_iter().enumerate() {
        if idx == last_idx {
            if hop.eq_ignore_ascii_case("DIRECT") {
                nodes.push(ChainNode::Direct);
            } else if hop.eq_ignore_ascii_case("REJECT") {
                nodes.push(ChainNode::Reject(hop.to_owned()));
            } else {
                nodes.push(ChainNode::Exit {
                    name: hop.to_owned(),
                    region: clashlite::regions::region(hop),
                });
            }
        } else {
            nodes.push(ChainNode::Group(hop.to_owned()));
        }
    }
    nodes
}

pub(crate) fn collapse_chain_nodes(nodes: &[ChainNode], expanded: bool) -> Vec<ChainNode> {
    if expanded || nodes.len() <= 4 {
        return nodes.to_vec();
    }
    let hidden: Vec<String> = nodes[2..nodes.len() - 1]
        .iter()
        .map(|n| match n {
            ChainNode::Group(name) | ChainNode::Reject(name) | ChainNode::Exit { name, .. } => {
                name.clone()
            }
            ChainNode::Local => clashlite::i18n::t().links.local_device.to_owned(),
            ChainNode::Direct => clashlite::i18n::t().links.direct.to_owned(),
            ChainNode::Collapsed { .. } => String::new(),
        })
        .filter(|s| !s.is_empty())
        .collect();
    if hidden.is_empty() {
        return nodes.to_vec();
    }
    vec![
        nodes[0].clone(),
        nodes[1].clone(),
        ChainNode::Collapsed {
            count: hidden.len(),
            hidden,
        },
        nodes[nodes.len() - 1].clone(),
    ]
}

pub(crate) fn chain_node_label(node: &ChainNode) -> String {
    let l = &clashlite::i18n::t().links;
    match node {
        ChainNode::Local => l.local_device.to_owned(),
        ChainNode::Direct => l.direct.to_owned(),
        ChainNode::Group(name) | ChainNode::Reject(name) | ChainNode::Exit { name, .. } => {
            name.clone()
        }
        ChainNode::Collapsed { .. } => String::new(),
    }
}

/// Formats a path string like `log-level` or `proxies[0].name` into typed JSON segments.
pub(crate) fn parse_path_text(raw: &str) -> Result<Vec<Value>, String> {
    let trimmed = raw.trim().trim_start_matches('/').trim();
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }
    if trimmed.starts_with('[')
        && let Ok(Value::Array(arr)) = serde_json::from_str::<Value>(trimmed)
        && arr.iter().all(|v| v.is_string() || v.as_u64().is_some())
    {
        return Ok(arr);
    }
    let mut segs = Vec::new();
    let sep = if trimmed.contains('/') && !trimmed.contains('.') {
        '/'
    } else {
        '.'
    };
    for part in trimmed.split(sep) {
        let p = part.trim();
        if p.is_empty() {
            continue;
        }
        let mut rest = p;
        while let Some(open) = rest.find('[') {
            let head = &rest[..open];
            if !head.is_empty() {
                segs.push(Value::String(head.to_owned()));
            }
            let after = &rest[open + 1..];
            let Some(close) = after.find(']') else {
                return Err("Unclosed bracket in path".into());
            };
            let idx_str = after[..close].trim();
            let idx: u64 = idx_str
                .parse()
                .map_err(|_| format!("Invalid array index: {idx_str}"))?;
            segs.push(Value::Number(idx.into()));
            rest = &after[close + 1..];
        }
        if !rest.is_empty() {
            if rest.bytes().all(|b| b.is_ascii_digit())
                && let Ok(idx) = rest.parse::<u64>()
                && !trimmed.starts_with(rest)
            {
                segs.push(Value::Number(idx.into()));
            } else {
                segs.push(Value::String(rest.to_owned()));
            }
        }
    }
    Ok(segs)
}

pub(crate) fn format_path_json(path: &Value) -> String {
    let Some(arr) = path.as_array() else {
        return String::new();
    };
    let mut out = String::new();
    for seg in arr {
        match seg {
            Value::String(k) => {
                if !out.is_empty() {
                    out.push('.');
                }
                out.push_str(k);
            }
            Value::Number(n) => {
                out.push('[');
                out.push_str(&n.to_string());
                out.push(']');
            }
            _ => {}
        }
    }
    out
}

pub(crate) fn open_diagnostics() -> bool {
    let dir = clashlite::session::data_dir();
    let Ok(mut tmp) = tempfile::NamedTempFile::new_in(&dir) else {
        return false;
    };
    use std::io::Write;
    let path = dir.join("webrtc-check.html");
    if tmp
        .write_all(include_bytes!("../../assets/webrtc-check.html"))
        .is_err()
        || tmp.persist(&path).is_err()
    {
        return false;
    }
    let opener = if cfg!(windows) {
        "explorer.exe"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    std::process::Command::new(opener).arg(path).spawn().is_ok()
}
