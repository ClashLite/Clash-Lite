//! Shared log display order, level selection and pause snapshot.
use super::{Entry, LOG_PAGE, LogRow, matching_rows};
use std::{collections::VecDeque, sync::Arc};

#[derive(Clone, Default, PartialEq)]
pub struct Snapshot {
    pub events: Arc<VecDeque<LogRow>>,
    pub core: Arc<VecDeque<Entry>>,
    // Newest sequence number per source. The offset identifies an entry
    // even when new messages rotate the ring while the view is paused.
    pub heads: [u64; 2],
}

pub type Row<'a> = (u64, &'a str, &'a str);

impl Snapshot {
    pub fn unchanged(&self, other: &Self) -> bool {
        self.heads == other.heads
            && Arc::ptr_eq(&self.events, &other.events)
            && Arc::ptr_eq(&self.core, &other.core)
    }
    pub fn rows(&self, core: bool, ascending: bool) -> Box<dyn Iterator<Item = Row<'_>> + '_> {
        if core {
            Box::new(
                ordered(&self.core, ascending).map(|e| (e.time, e.level.badge(), e.text.as_str())),
            )
        } else {
            Box::new(
                ordered(&self.events, ascending).map(|(ts, l, m)| (*ts, l.as_str(), m.as_str())),
            )
        }
    }
}

pub const CORE_LEVELS: [&str; 4] = ["DEBUG", "INFO", "WARN", "ERROR"];
pub const DEFAULT_CORE_LEVELS: u8 = 0b1110;
pub const ALL_CORE_LEVELS: u8 = 0b1111;

pub fn core_level_bit(level: &str) -> u8 {
    match level {
        "DEBUG" => 1 << 0,
        "INFO" => 1 << 1,
        "WARN" => 1 << 2,
        "ERROR" => 1 << 3,
        _ => 0,
    }
}

pub fn ordered<T>(entries: &VecDeque<T>, ascending: bool) -> Box<dyn Iterator<Item = &T> + '_> {
    if ascending {
        Box::new(entries.iter().rev())
    } else {
        Box::new(entries.iter())
    }
}
pub fn visible_rows_mask<'a>(
    entries: impl IntoIterator<Item = (u64, &'a str, &'a str)>,
    mask: u8,
    query: &str,
    limit: usize,
) -> (usize, Vec<LogRow>) {
    let capacity = limit.min(LOG_PAGE);
    let mut rows = Vec::with_capacity(capacity);
    let mut total = 0;
    for (time, entry_level, msg) in matching_mask(entries, mask, query) {
        total += 1;
        if rows.len() < limit {
            rows.push((time, entry_level.to_owned(), msg.to_owned()));
        }
    }
    (total, rows)
}

pub fn repeat_runs(rows: &[LogRow]) -> Vec<std::ops::Range<usize>> {
    repeated_by(rows, |a, b| a.1 == b.1 && a.2 == b.2)
}

pub fn repeated_by<T>(rows: &[T], equal: impl Fn(&T, &T) -> bool) -> Vec<std::ops::Range<usize>> {
    if rows.is_empty() {
        return Vec::new();
    }
    let mut runs = Vec::new();
    let mut start = 0;
    for i in 1..rows.len() {
        if !equal(&rows[i], &rows[start]) {
            runs.push(start..i);
            start = i;
        }
    }
    runs.push(start..rows.len());
    runs
}

pub fn count_levels<'a>(entries: impl IntoIterator<Item = &'a str>, levels: &[&str]) -> Vec<usize> {
    let mut counts = vec![0usize; levels.len()];
    for entry_level in entries {
        counts[0] += 1;
        for (idx, &lvl) in levels.iter().enumerate().skip(1) {
            if entry_level == lvl {
                counts[idx] += 1;
                break;
            }
        }
    }
    counts
}

pub fn matching_mask<'a>(
    entries: impl IntoIterator<Item = Row<'a>>,
    mask: u8,
    query: &str,
) -> impl Iterator<Item = Row<'a>> {
    matching_rows(entries, None, query)
        .filter(move |(_, level, _)| mask & core_level_bit(level) != 0)
}
