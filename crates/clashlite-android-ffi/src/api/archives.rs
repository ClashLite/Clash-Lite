//! One private transfer at a time. The user confirms the exact Bundle we
//! inspected, never a path that can change after the preview.
use super::{Result, Status};
use clashlite::backup::{Bundle, mobile};
use serde_json::{Value, json};

enum Pending {
    Download,
    Failed(String),
    Restore {
        version: u64,
        bundle: Box<Bundle>,
    },
    #[cfg(target_os = "android")]
    Export(mobile::Staged),
}

#[derive(Default)]
struct Store {
    token: u64,
    pending: Option<Pending>,
}

impl Store {
    fn set(&mut self, item: Pending) -> u64 {
        self.token = self.token.wrapping_add(1).max(1);
        self.pending = Some(item);
        self.token
    }
    fn inspect(&mut self, version: u64, bundle: Bundle) -> Value {
        let (created, profiles, links) = mobile::summary(&bundle);
        let token = self.set(Pending::Restore {
            version,
            bundle: Box::new(bundle),
        });
        json!({"token":token,"created":created,"profiles":profiles,"links":links})
    }
    fn finish(&mut self, token: u64, version: u64, result: std::result::Result<Bundle, String>) {
        if token == self.token && matches!(self.pending, Some(Pending::Download)) {
            self.pending = Some(match result {
                Ok(bundle) => Pending::Restore {
                    version,
                    bundle: Box::new(bundle),
                },
                Err(issue) => Pending::Failed(issue),
            });
        }
    }
    fn progress(&self, token: u64) -> Result<Value> {
        if self.token != token {
            return Err("archive_expired");
        }
        match &self.pending {
            Some(Pending::Download) => Ok(json!({"busy":true})),
            Some(Pending::Failed(issue)) => Ok(json!({"issue":issue})),
            Some(Pending::Restore { bundle, .. }) => {
                let (created, profiles, links) = mobile::summary(bundle);
                Ok(json!({"created":created,"profiles":profiles,"links":links,"token":token}))
            }
            _ => Err("archive_expired"),
        }
    }
    fn take(&mut self, token: u64, version: u64, confirmed: bool) -> Result<Box<Bundle>> {
        if !confirmed {
            return Err("invalid");
        }
        if token != self.token {
            return Err("archive_expired");
        }
        match self.pending.take() {
            Some(Pending::Restore { version: v, bundle }) if v == version => Ok(bundle),
            _ => Err("archive_expired"),
        }
    }
    fn discard(&mut self, token: u64) {
        if token == self.token {
            self.pending = None;
        }
    }
}

pub(super) fn idle(s: &Status) -> Result<()> {
    if s.library.busy {
        return Err("busy");
    }
    if s.mobile_port_locked() {
        return Err("archive_running");
    }
    Ok(())
}

#[cfg(target_os = "android")]
mod device {
    use super::{Pending, Result, Status, Store, Value, idle, json, mobile};
    use crate::api::send;
    use clashlite::{service::Message, session};
    use std::sync::Mutex;
    static STORE: Mutex<Store> = Mutex::new(Store {
        token: 0,
        pending: None,
    });

    pub(crate) fn release() {
        STORE.lock().expect("archive").pending = None;
    }
    pub(crate) fn cancel(token: u64) {
        STORE.lock().expect("archive").discard(token);
    }
    fn active() -> Result<std::sync::MutexGuard<'static, Store>> {
        let store = STORE.lock().expect("archive");
        if !session::VISIBLE.load(std::sync::atomic::Ordering::Acquire) {
            return Err("empty");
        }
        Ok(store)
    }

    pub(crate) fn download(
        status: &Status,
        version: u64,
        revision: u64,
        name: String,
    ) -> Result<Value> {
        idle(status)?;
        let read = match clashlite::features::migration::native::mobile_download(revision, name) {
            Ok(read) => read,
            Err(issue) => return Ok(json!({"issue":issue})),
        };
        let token = {
            let mut store = active()?;
            if store.pending.is_some() {
                return Err("busy");
            }
            store.set(Pending::Download)
        };
        std::thread::spawn(move || {
            let result = read();
            if let Ok(mut store) = active() {
                store.finish(token, version, result);
            }
        });
        Ok(json!({"token":token,"busy":true}))
    }
    pub(crate) fn progress(token: u64) -> Result<Value> {
        active()?.progress(token)
    }

    pub(crate) fn export(status: &Status, links: bool) -> Result<Value> {
        if status.library.busy {
            return Err("busy");
        }
        let result =
            crate::profiles::query_with_timeout(|tx| Message::StageBackup { links, tx }, 15)?;
        let staged = match result {
            Ok(item) => item,
            Err(message) => return Ok(json!({"issue":message})),
        };
        let name = staged
            .file
            .path()
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or("storage")?;
        let mut result = json!({"file":name,"profiles":staged.count,"links":staged.links,"skipped":staged.skipped});
        let mut store = active()?;
        result["token"] = store.set(Pending::Export(staged)).into();
        if let Some(Pending::Export(item)) = &store.pending {
            result["size"] = item
                .file
                .as_file()
                .metadata()
                .map_err(|_| "storage")?
                .len()
                .into();
        }
        Ok(result)
    }

    pub(crate) fn preview(status: &Status, version: u64, path: &std::path::Path) -> Result<Value> {
        idle(status)?;
        let bundle = match mobile::preview(path) {
            Ok(bundle) => bundle,
            Err(message) => return Ok(json!({"issue":message})),
        };
        Ok(active()?.inspect(version, bundle))
    }
    pub(crate) fn restore(
        status: &Status,
        version: u64,
        token: u64,
        confirmed: bool,
    ) -> Result<Value> {
        idle(status)?;
        let bundle = active()?.take(token, version, confirmed)?;
        Ok(send(Message::RestoreBundle(bundle)))
    }
}
#[cfg(target_os = "android")]
pub(crate) use device::*;

#[cfg(test)]
mod tests {
    use super::*;
    use clashlite::service::Phase;
    fn bundle() -> Bundle {
        clashlite::backup::from_slice(br#"{"format":"clash-lite-backup","version":1,"profiles":[{"name":"hidden","config":"sensitive","link":"https://secret.invalid/key"}]}"#).unwrap()
    }
    #[test]
    fn preview_contains_counts_only_and_requires_one_confirmation() {
        let mut store = Store::default();
        let summary = store.inspect(5, bundle());
        assert_eq!(summary["links"], 1);
        assert_eq!(summary["profiles"], 1);
        assert_eq!(summary.as_object().unwrap().len(), 4);
        for text in ["hidden", "secret", "sensitive"] {
            assert!(!summary.to_string().contains(text));
        }
        let token = summary["token"].as_u64().unwrap();
        assert!(store.take(token, 5, false).is_err());
        assert_eq!(
            store.take(token, 5, true).unwrap().profiles[0].name,
            "hidden"
        );
        assert!(store.take(token, 5, true).is_err());
    }
    #[test]
    fn stale_or_cancelled_preview_cannot_replace_a_later_selection() {
        let mut store = Store::default();
        let first = store.inspect(7, bundle())["token"].as_u64().unwrap();
        let second = store.inspect(7, bundle())["token"].as_u64().unwrap();
        store.discard(first);
        assert!(store.take(first, 7, true).is_err());
        assert!(store.take(second, 7, true).is_ok());
        let expired = store.inspect(7, bundle())["token"].as_u64().unwrap();
        assert!(store.take(expired, 8, true).is_err());
        let cancelled = store.inspect(8, bundle())["token"].as_u64().unwrap();
        store.discard(cancelled);
        assert!(store.take(cancelled, 8, true).is_err());
    }
    #[test]
    fn completed_remote_read_cannot_replace_cancelled_or_newer_preview() {
        let mut s = Store::default();
        let token = s.set(Pending::Download);
        assert_eq!(s.progress(token).unwrap()["busy"], true);
        s.discard(token);
        s.finish(token, 5, Ok(bundle()));
        assert!(s.progress(token).is_err());
        let second = s.set(Pending::Download);
        s.finish(token, 5, Ok(bundle()));
        assert_eq!(s.progress(second).unwrap()["busy"], true);
        s.finish(second, 5, Err("rejected".to_owned()));
        assert_eq!(s.progress(second).unwrap()["issue"], "rejected");
        assert!(s.take(second, 5, true).is_err());
        let final_id = s.set(Pending::Download);
        s.finish(final_id, 5, Ok(bundle()));
        let preview = s.progress(final_id).unwrap();
        assert_eq!(preview["profiles"], 1);
        assert!(!preview.to_string().contains("secret"));
        assert!(s.take(final_id, 5, true).is_ok());
    }
    #[test]
    fn restore_never_changes_port_or_dns_while_core_is_running() {
        let mut status = Status {
            phase: Phase::Idle,
            ..Default::default()
        };
        assert!(idle(&status).is_ok());
        status.tun_authorizing = true;
        assert_eq!(idle(&status), Err("archive_running"));
        status.tun_authorizing = false;
        status.phase = Phase::Running;
        assert_eq!(idle(&status), Err("archive_running"));
    }
}
