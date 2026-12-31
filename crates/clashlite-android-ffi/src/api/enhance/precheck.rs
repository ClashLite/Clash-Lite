//! One request scoped to the visible subscription library. Results contain
//! counts and fixed outcomes. No definitions, source paths or execution text.
use super::{Message, Result, Status, original};
use clashlite::{features::enhance::review, session};
use serde_json::{Value, json};
use std::{
    sync::{Mutex, atomic::Ordering},
    time::{Duration, Instant},
};

struct Job {
    library: u64,
    revision: u64,
    started: Instant,
    total: usize,
    reader: review::Handle,
    rows: Option<Vec<Value>>,
}

struct Store {
    ticket: u64,
    job: Option<Job>,
}
static STORE: Mutex<Store> = Mutex::new(Store {
    ticket: 0,
    job: None,
});

pub(crate) fn release() {
    STORE.lock().unwrap_or_else(|e| e.into_inner()).job = None;
}

pub(super) fn close(ticket: u64) {
    let mut store = STORE.lock().unwrap_or_else(|e| e.into_inner());
    if store.ticket == ticket {
        store.job = None;
    }
}

pub(super) fn start(status: &Status, library: u64, revision: u64) -> Result<Value> {
    let mut store = STORE.lock().map_err(|_| "storage")?;
    if !session::VISIBLE.load(Ordering::Acquire) {
        return Err("stale");
    }
    let total = status.library.cards.iter().filter(|c| original(c)).count();
    if total == 0 {
        return Err("profile");
    }
    let (request, reader) = review::request(revision);
    store.ticket = store.ticket.wrapping_add(1).max(1);
    store.job = Some(Job {
        library,
        revision,
        started: Instant::now(),
        total,
        reader,
        rows: None,
    });
    session::send(Message::PrecheckExtensions(request));
    Ok(json!({"ticket":store.ticket,"count":total}))
}

pub(super) fn page(
    status: &Status,
    library: u64,
    revision: u64,
    ticket: u64,
    offset: usize,
) -> Result<Value> {
    let mut store = STORE.lock().map_err(|_| "storage")?;
    if ticket != store.ticket {
        return Err("stale");
    }
    let job = store.job.as_mut().ok_or("stale")?;
    if job.library != library
        || revision != job.revision
        || !session::VISIBLE.load(Ordering::Acquire)
    {
        store.job = None;
        return Err("stale");
    }
    if job.started.elapsed() > Duration::from_secs(600) {
        store.job = None;
        return Err("check_timeout");
    }
    if offset >= job.total {
        return Err("invalid");
    }
    if job.rows.is_none() {
        match job.reader.result.try_recv() {
            Ok(rows) if rows.len() == job.total => {
                let mut report = Vec::with_capacity(job.total);
                for (row, card) in rows
                    .iter()
                    .zip(status.library.cards.iter().filter(|c| original(c)))
                {
                    if row["profile_id"] != format!("native-{}", card.id) {
                        return Err("stale");
                    }
                    report.push(entry(row, card.id));
                }
                job.rows = Some(report);
            }
            Err(async_channel::TryRecvError::Empty) => {
                return Ok(json!({"busy":true,
                "done":job.reader.done().min(job.total),"count":job.total}));
            }
            _ => return Err("stale"),
        }
    }
    let rows = job.rows.as_ref().ok_or("stale")?;
    let mut answer = super::report_page(rows, offset, Value::clone);
    answer["failed"] = rows
        .iter()
        .filter(|row| row["status"] == "failed")
        .count()
        .into();
    Ok(answer)
}

fn entry(row: &Value, id: u64) -> Value {
    let status = match row["status"].as_str() {
        Some("ok") => "ok",
        Some("skipped") => "skipped",
        Some("no_match") => "no_match",
        _ => "failed",
    };
    let reason = match row["reason"].as_str() {
        Some("invalid_candidate") => "source",
        Some("enhance.chain.timeout" | "enhance.script.timeout") => "timeout",
        Some(s) if s.starts_with("enhance.script.") => "script",
        _ => "",
    };
    json!({"id":id.to_string(),"status":status,"reason":reason,
        "added":row["added"].as_u64(),"changed":row["changed"].as_u64(),"removed":row["removed"].as_u64(),
        "steps":row["item_count"].as_u64()})
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn report_never_forwards_free_form_diagnostics() {
        let row = entry(
            &json!({"status":"failed","reason":"enhance.script.hidden","message":"raw",
            "changed":"hidden","definition":"secret","path":"/internal"}),
            42,
        );
        assert_eq!(row["reason"], "script");
        assert_eq!(row["status"], "failed");
        for secret in ["raw", "hidden", "internal", "secret"] {
            assert!(!row.to_string().contains(secret));
        }
    }
}
