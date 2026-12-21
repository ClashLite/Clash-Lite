//! Service-loop adapter for the compatibility workbench. The module never writes the live
//! configuration itself: each call reserves a service-owned rollback snapshot and waits for
//! the service to publish and adopt a local profile draft. Calls run on the feature worker,
//! so the synchronous channel wait does not block the service loop that answers it.
use super::engine::{ApplyPort, ApplyRequest, ApplyTicket};
use crate::service::{HostJobKind, Message, dispatch_host_job};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use std::time::{SystemTime, UNIX_EPOCH};

static HOST: OnceLock<Mutex<Option<mpsc::Sender<Message>>>> = OnceLock::new();
static NEXT_TOKEN: AtomicU64 = AtomicU64::new(1);

pub(crate) fn install(tx: mpsc::Sender<Message>) {
    let slot = HOST.get_or_init(|| Mutex::new(None));
    *slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(tx);
}

pub(crate) fn installed_applier() -> Option<Arc<dyn ApplyPort>> {
    let tx = HOST.get()?.lock().ok()?.clone()?;
    Some(Arc::new(ServiceApplier { tx }))
}

struct ServiceApplier {
    tx: mpsc::Sender<Message>,
}

fn next_token() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let sequence = NEXT_TOKEN.fetch_add(1, Ordering::Relaxed);
    format!("compat-{}-{nanos:x}-{sequence:x}", std::process::id())
}

impl ApplyPort for ServiceApplier {
    fn prepare(&self, request: &ApplyRequest) -> Result<ApplyTicket, String> {
        let token = next_token();
        dispatch_host_job(
            &self.tx,
            HostJobKind::CompatPrepare {
                token: token.clone(),
                profile_id: request.profile_id.clone(),
                digest: request.digest.clone(),
            },
            None,
        )?;
        Ok(ApplyTicket { token })
    }

    fn commit(&self, ticket: &ApplyTicket, request: &ApplyRequest) -> Result<(), String> {
        dispatch_host_job(
            &self.tx,
            HostJobKind::CompatCommit {
                token: ticket.token.clone(),
                profile_id: request.profile_id.clone(),
                digest: request.digest.clone(),
                yaml: request.final_yaml.clone(),
            },
            None,
        )
    }

    fn rollback(&self, ticket: &ApplyTicket, _request: &ApplyRequest) -> Result<(), String> {
        dispatch_host_job(
            &self.tx,
            HostJobKind::CompatRollback {
                token: ticket.token.clone(),
            },
            None,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn service_applier_keeps_the_ticket_and_final_yaml_on_the_host_channel() {
        let (tx, rx) = mpsc::channel();
        let applier = ServiceApplier { tx };
        let request = ApplyRequest {
            profile_id: None,
            digest: "candidate-digest".into(),
            final_yaml: "mode: direct\nsecret: synthetic-value\n".into(),
        };
        let expected_yaml = request.final_yaml.clone();
        let worker = std::thread::spawn(move || {
            let ticket = applier.prepare(&request)?;
            applier.commit(&ticket, &request)?;
            applier.rollback(&ticket, &request)
        });
        let Message::Host(prepare) = rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap()
        else {
            panic!("expected prepare host job");
        };
        let token = match prepare.kind {
            HostJobKind::CompatPrepare {
                token,
                profile_id,
                digest,
            } => {
                assert_eq!(profile_id, None);
                assert_eq!(digest, "candidate-digest");
                assert!(token.starts_with("compat-"));
                assert!(!token.contains("synthetic-value"));
                token
            }
            _ => panic!("expected prepare host job"),
        };
        prepare.ack.send(Ok(())).unwrap();
        let Message::Host(commit) = rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap()
        else {
            panic!("expected commit host job");
        };
        match commit.kind {
            HostJobKind::CompatCommit {
                token: committed,
                digest,
                yaml,
                profile_id,
            } => {
                assert_eq!(committed, token);
                assert_eq!(digest, "candidate-digest");
                assert_eq!(profile_id, None);
                assert_eq!(yaml, expected_yaml);
            }
            _ => panic!("expected commit host job"),
        }
        commit.ack.send(Ok(())).unwrap();
        let Message::Host(rollback) = rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap()
        else {
            panic!("expected rollback host job");
        };
        match rollback.kind {
            HostJobKind::CompatRollback { token: rolled } => assert_eq!(rolled, token),
            _ => panic!("expected rollback host job"),
        }
        rollback.ack.send(Ok(())).unwrap();
        worker.join().unwrap().unwrap();
    }
}
