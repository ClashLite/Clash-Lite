//! A log page and its next pages use the same immutable service buffers. The
//! previous frame covers the race between a poll and the user's pause gesture.
use super::{Result, projected_page};
use clashlite::{
    logs::{
        self,
        view::{self, ALL_CORE_LEVELS, CORE_LEVELS, Row, Snapshot},
    },
    service::Status,
    session,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Mutex;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Query {
    core: bool,
    mask: u8,
    search: String,
    ascending: bool,
    collapse: bool,
}

#[derive(Default)]
struct Frames {
    serial: u64,
    active: Option<Snapshot>,
    previous: Option<(u64, Snapshot)>,
}

impl Frames {
    fn remember(&mut self, next: Snapshot) -> u64 {
        if self
            .active
            .as_ref()
            .is_some_and(|last| last.unchanged(&next))
        {
            return self.serial;
        }
        self.previous = self.active.take().map(|s| (self.serial, s));
        self.serial = self.serial.wrapping_add(1).max(1);
        self.active = Some(next);
        self.serial
    }
    fn get(&self, id: u64) -> Option<Snapshot> {
        if self.serial == id {
            return self.active.clone();
        }
        self.previous
            .as_ref()
            .filter(|(n, _)| *n == id)
            .map(|(_, s)| s.clone())
    }
    fn release(&mut self) {
        self.active = None;
        self.previous = None;
    }
}

static FRAMES: Mutex<Frames> = Mutex::new(Frames {
    serial: 0,
    active: None,
    previous: None,
});
pub(crate) fn release() {
    FRAMES.lock().expect("timeline").release();
}

fn snapshot(frame: Option<u64>) -> Result<(u64, Snapshot)> {
    let mut frames = FRAMES.lock().expect("timeline");
    #[cfg(target_os = "android")]
    if !session::VISIBLE.load(std::sync::atomic::Ordering::Acquire) {
        return Err("empty");
    }
    let id = frame.unwrap_or_else(|| frames.remember(session::log_snapshot()));
    frames.get(id).map(|data| (id, data)).ok_or("log_expired")
}

impl Query {
    fn rows<'a>(&self, data: &'a Snapshot) -> Result<Vec<Row<'a>>> {
        if self.mask & !ALL_CORE_LEVELS != 0 {
            return Err("invalid");
        }
        let search = self.search.trim().to_lowercase();
        Ok(view::matching_mask(data.rows(self.core, self.ascending), self.mask, &search).collect())
    }
    fn page(&self, frame: u64, data: &Snapshot, offset: usize) -> Result<Value> {
        let rows = self.rows(data)?;
        let groups = if self.collapse {
            view::repeated_by(&rows, |a, b| a.1 == b.1 && a.2 == b.2)
        } else {
            (0..rows.len()).map(|n| n..(n + 1)).collect()
        };
        let mut result = projected_page(groups.into_iter(), offset, |range| {
            let (time, level, text) = rows[range.start];
            let mut chars = text.chars();
            let mut message: String = chars.by_ref().take(600).collect();
            if chars.next().is_some() {
                message.push('…');
            }
            json!({"time":time,"level":level,"message":message,"index":range.start,"repeat":range.len()})
        });
        let levels = [
            "",
            CORE_LEVELS[0],
            CORE_LEVELS[1],
            CORE_LEVELS[2],
            CORE_LEVELS[3],
        ];
        result["levels"] = json!(view::count_levels(
            data.rows(self.core, false).map(|(_, l, _)| l),
            &levels
        ));
        result["total"] = rows.len().into();
        result["frame"] = frame.into();
        Ok(result)
    }
    fn report(&self, status: &Status, data: &Snapshot) -> Result<Value> {
        // Never substitute display text or the user's search query into a report.
        let rows = self.rows(data)?;
        let entries = rows
            .iter()
            .map(|&(time, level, message)| (time, level, message, self.core));
        Ok(json!({"text":logs::diagnostic(status,entries),"count":rows.len()}))
    }
}

pub(super) fn page(query: Query, frame: Option<u64>, offset: usize) -> Result<Value> {
    if frame.is_none() && offset != 0 {
        return Err("invalid");
    }
    let (serial, data) = snapshot(frame)?;
    query.page(serial, &data, offset)
}
pub(super) fn report(status: &Status, query: Query, frame: u64) -> Result<Value> {
    let (_, data) = snapshot(Some(frame))?;
    query.report(status, &data)
}
// A source export uses all entries in the selected buffer, even when the
// screen currently shows no matches. Do not forward the search text or mask.
fn source_report(status: &Status, data: &Snapshot, core: bool, ascending: bool) -> Value {
    let rows = data
        .rows(core, ascending)
        .map(|(time, level, message)| (time, level, message, core));
    let count = if core {
        data.core.len()
    } else {
        data.events.len()
    };
    json!({"text":logs::diagnostic(status,rows),"count":count})
}

pub(super) fn source(status: &Status, core: bool, ascending: bool, frame: u64) -> Result<Value> {
    let (_, data) = snapshot(Some(frame))?;
    Ok(source_report(status, &data, core, ascending))
}

pub(super) fn line(query: Query, frame: u64, index: usize) -> Result<Value> {
    let (_, data) = snapshot(Some(frame))?;
    let rows = query.rows(&data)?;
    let row = rows.get(index).ok_or("invalid")?;
    Ok(json!({"text":logs::export([*row])}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use logs::{Entry, Level};
    use std::sync::Arc;
    fn query() -> Query {
        Query {
            core: false,
            mask: ALL_CORE_LEVELS,
            search: String::new(),
            ascending: false,
            collapse: true,
        }
    }
    #[test]
    fn paused_both_sources_are_frozen_and_old_handles_never_read_new_data() {
        let mut data = Snapshot::default();
        Arc::make_mut(&mut data.events).push_back((10, "ERROR".into(), "blocked".into()));
        let mut frames = Frames::default();
        let first = frames.remember(data.clone());
        assert_eq!(first, frames.remember(data.clone()));
        for n in 0..60 {
            Arc::make_mut(&mut data.events).push_front((
                20 + n,
                "INFO".into(),
                format!("update {n}"),
            ));
        }
        let second = frames.remember(data.clone());
        assert_ne!(first, second);
        let frozen = frames.get(first).unwrap();
        assert_eq!(query().page(first, &frozen, 0).unwrap()["total"], 1);
        let page = query().page(second, &data, 0).unwrap();
        assert_eq!(page["rows"].as_array().unwrap().len(), 48);
        assert_eq!(page["levels"], json!([61, 0, 60, 0, 1]));
        assert_eq!(
            query().page(second, &data, 48).unwrap()["rows"][0]["time"],
            31
        );
        frames.release();
        assert!(frames.get(first).is_none() && frames.get(second).is_none());
        assert_ne!(frames.remember(data), second);
    }

    #[test]
    fn core_multiselect_counts_collapse_and_filtered_export_never_copy_raw_input() {
        let mut data = Snapshot::default();
        let secret = "token-123 https://private.example/path 192.0.2.42 节点名";
        for (time, level) in [
            Level::Debug,
            Level::Info,
            Level::Warning,
            Level::Warning,
            Level::Error,
        ]
        .into_iter()
        .enumerate()
        {
            Arc::make_mut(&mut data.core).push_front(Entry {
                time: time as u64,
                level,
                text: secret.to_owned(),
            });
        }
        let mut q = Query {
            core: true,
            mask: 12,
            search: "TOKEN-123".to_owned(),
            ..query()
        };
        let page = q.page(3, &data, 0).unwrap();
        assert_eq!(page["levels"], json!([5, 1, 1, 2, 1]));
        assert_eq!(page["count"], 2);
        assert_eq!(page["total"], 3);
        assert_eq!(page["rows"][1]["repeat"], 2);
        q.ascending = true;
        let report = q.report(&Status::default(), &data).unwrap();
        let text = report["text"].as_str().unwrap();
        assert!(text.contains("2 core WARN other\n3 core WARN other\n4 core ERROR other"));
        for s in secret.split_whitespace() {
            assert!(!text.contains(s));
        }
        assert!(!text.contains("INFO"));
        Arc::make_mut(&mut data.events).push_back((50, "INFO".into(), secret.into()));
        let app = source_report(&Status::default(), &data, false, false);
        let core = source_report(&Status::default(), &data, true, true);
        assert_eq!(app["count"], 1);
        assert_eq!(core["count"], 5);
        let app_text = app["text"].as_str().unwrap();
        let core_text = core["text"].as_str().unwrap();
        assert!(app_text.contains("50 app INFO other") && !app_text.contains(" core "));
        assert!(core_text.contains("0 core DEBUG other\n1 core INFO other"));
        assert!(core_text.contains("2 core WARN other\n3 core WARN other\n4 core ERROR other"));
        assert!(!core_text.contains(" app "));
        for part in secret.split_whitespace() {
            assert!(!app_text.contains(part) && !core_text.contains(part));
        }
        q.collapse = false;
        assert_eq!(q.page(3, &data, 0).unwrap()["count"], 3);
        q.mask = 16;
        assert_eq!(q.page(3, &data, 0), Err("invalid"));
    }

    #[test]
    fn maximum_core_report_and_long_log_pages_fit_binder() {
        let mut data = Snapshot::default();
        for time in 0..1000 {
            Arc::make_mut(&mut data.core).push_back(Entry {
                time,
                level: Level::Error,
                text: "中".repeat(4096),
            });
        }
        let q = Query {
            core: true,
            collapse: false,
            ..query()
        };
        let page = q.page(5, &data, 0).unwrap();
        assert!(page.to_string().len() < crate::api::LIMIT);
        assert!(page["rows"].as_array().unwrap().len() < 48);
        assert_eq!(page["count"], 1000);
        let report = q.report(&Status::default(), &data).unwrap();
        assert!(report.to_string().len() < crate::api::LIMIT);
        assert_eq!(report["count"], 1000);
        let all = source_report(&Status::default(), &data, true, false);
        assert_eq!(all["count"], 1000);
        assert!(all.to_string().len() < crate::api::LIMIT);
    }
}
