//! Whole-library extension preview. The service lends only paths for its own
//! snapshots. Read them on the feature worker so VPN and stop commands never
//! wait on a script, and never retain the entire collection of parsed trees.
use crate::subscriptions::read_snapshot;
use clashlite_enhance::runtime::{panel_revision, precheck_one};
use serde_json::{Value, json};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};

#[derive(Default)]
struct Progress {
    cancel: AtomicBool,
    done: AtomicUsize,
}

pub struct Request {
    revision: u64,
    progress: Arc<Progress>,
    result: async_channel::Sender<Vec<Value>>,
}

pub struct Handle {
    progress: Arc<Progress>,
    pub result: async_channel::Receiver<Vec<Value>>,
}

impl Handle {
    pub fn done(&self) -> usize {
        self.progress.done.load(Ordering::Acquire)
    }
}
impl Drop for Handle {
    fn drop(&mut self) {
        self.progress.cancel.store(true, Ordering::Release);
    }
}

pub fn request(revision: u64) -> (Request, Handle) {
    let progress = Arc::new(Progress::default());
    let (tx, rx) = async_channel::bounded(1);
    (
        Request {
            revision,
            progress: progress.clone(),
            result: tx,
        },
        Handle {
            progress,
            result: rx,
        },
    )
}

pub(crate) struct Source {
    pub id: u64,
    pub revision: u64,
    pub name: String,
    pub path: PathBuf,
}

impl Source {
    fn inspect(self, cancel: &AtomicBool, include_name: bool) -> Value {
        let id = format!("native-{}", self.id);
        let tree = read_snapshot(&self.path)
            .ok()
            .and_then(|text| serde_yaml::from_str::<Value>(&text).ok())
            .filter(Value::is_object);
        let mut row = match tree {
            Some(tree) => precheck_one(&id, self.revision, tree, cancel),
            None => json!({"profile_id":id,"status":"failed","reason":"invalid_candidate"}),
        };
        if include_name {
            row["name"] = self.name.into();
        }
        row
    }
}

pub(crate) struct Batch {
    sources: Vec<Source>,
    local: Option<Request>,
}
impl Batch {
    pub fn new(sources: Vec<Source>, local: Option<Request>) -> Self {
        Self { sources, local }
    }
    pub(crate) fn run(self) {
        let desktop = Progress::default();
        let (version, progress) = self.local.as_ref().map_or_else(
            || (panel_revision(), &desktop),
            |r| (r.revision, r.progress.as_ref()),
        );
        let invalid = || progress.cancel.load(Ordering::Acquire) || panel_revision() != version;
        let mut rows = Vec::with_capacity(self.sources.len());
        for source in self.sources {
            if invalid() {
                return;
            }
            rows.push(source.inspect(&progress.cancel, self.local.is_none()));
            progress.done.store(rows.len(), Ordering::Release);
        }
        if invalid() {
            return;
        }
        if let Some(local) = self.local {
            let _ = local.result.try_send(rows);
        } else {
            super::set_last_precheck(json!({"results":rows}));
            crate::session::poke();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dropping_the_reader_cancels_even_queued_jobs() {
        let (tx, rx) = request(1);
        assert!(!tx.progress.cancel.load(Ordering::Acquire));
        drop(rx);
        assert!(tx.progress.cancel.load(Ordering::Acquire));
        assert!(tx.result.is_closed());
    }
    #[test]
    fn unreadable_sources_are_visible_failures_without_paths_or_names() {
        let row = Source {
            id: 7,
            revision: 1,
            name: "hidden".into(),
            path: PathBuf::new(),
        }
        .inspect(&AtomicBool::new(false), false);
        assert_eq!(
            row,
            json!({"profile_id":"native-7","status":"failed","reason":"invalid_candidate"})
        );
    }
}
