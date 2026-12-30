//! A diagnostic belongs to one foreground visit and one reviewed network path.
//! A poll never performs I/O and consumes the final result exactly once.
use super::{Message, Page, Result, Status, checks};
use clashlite::{
    diagnose::{
        self, Check, Level,
        mobile::{Job, Owner},
    },
    session,
};
use serde_json::{Value, json};
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, Receiver, TryRecvError},
    },
    time::{Duration, Instant},
};

struct Pending {
    id: u64,
    network: u64,
    owner: Owner,
    key: Option<String>,
    start: Instant,
    cancel: Arc<AtomicBool>,
    rows: Receiver<Vec<Check>>,
}

impl Pending {
    fn valid(&self, s: &Status, network: u64) -> bool {
        self.network == network
            && self.start.elapsed() < Duration::from_secs(20)
            && session::mobile_page_visible(Page::Test)
            && Owner::current(s).as_ref() == Some(&self.owner)
            && self.key == checks::current(s, network).0
    }
    fn progress(&self) -> Value {
        json!({"ticket":self.id,"busy":true})
    }
}

impl Drop for Pending {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}

static ACTIVE: Mutex<Option<Pending>> = Mutex::new(None);

pub(super) fn begin(s: &Status, network: u64, core_generation: u64) -> Result<Value> {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let mut slot = ACTIVE.lock().expect("diagnosis");
    if s.core_generation != core_generation || !session::mobile_page_visible(Page::Test) {
        return Err("stale");
    }
    let owner = Owner::current(s).ok_or("busy")?;
    if slot.as_ref().is_some_and(|p| p.valid(s, network)) {
        return Err("busy");
    }
    let (reply, rows) = mpsc::sync_channel(1);
    let pending = Pending {
        id: NEXT.fetch_add(1, Ordering::Relaxed),
        network,
        owner: owner.clone(),
        key: checks::current(s, network).0,
        start: Instant::now(),
        cancel: Arc::default(),
        rows,
    };
    let job = Job {
        owner,
        online: network != 0,
        cancelled: pending.cancel.clone(),
        reply,
    };
    let response = pending.progress();
    *slot = Some(pending);
    drop(slot);
    session::send(Message::MobileDiagnosis(job));
    Ok(response)
}

pub(super) fn read(s: &Status, network: u64, ticket: u64) -> Result<Value> {
    let mut slot = ACTIVE.lock().expect("diagnosis");
    let current = slot.as_ref().filter(|p| p.id == ticket).ok_or("stale")?;
    if !current.valid(s, network) {
        *slot = None;
        return Err("stale");
    }
    let result = current.rows.try_recv();
    if matches!(result, Err(TryRecvError::Empty)) {
        return Ok(current.progress());
    }
    *slot = None;
    drop(slot);
    let checks = result.map_err(|_| "stale")?;
    let report = diagnose::report(
        &checks,
        clashlite::DISPLAY_VERSION,
        clashlite::subscriptions::now(),
    );
    let rows = checks
        .into_iter()
        .map(|c| {
            let level = match c.level {
                Level::Pass => "pass",
                Level::Warn => "warn",
                Level::Fail => "fail",
                Level::Skipped => "skipped",
            };
            json!({"name":c.name,"level":level,"detail":c.detail})
        })
        .collect::<Vec<_>>();
    Ok(json!({"ticket":ticket,"busy":false,"rows":rows,"report":report}))
}

pub(super) fn cancel(ticket: u64) {
    let mut slot = ACTIVE.lock().expect("diagnosis");
    if slot.as_ref().is_some_and(|p| p.id == ticket) {
        *slot = None;
    }
}

pub(crate) fn release() {
    *ACTIVE.lock().expect("diagnosis") = None;
}
