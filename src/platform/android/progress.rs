//! Foreground snapshots of Android transfers. The existing HTTP bridge streams
//! into private files, so sampling needs no JNI callbacks or always-on timer.
use serde::Serialize;
use std::{
    io::Read,
    path::{Path, PathBuf},
    sync::Mutex,
};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    GeoSite,
    GeoIp,
    Profile,
    Smart,
    Migration,
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct Progress {
    kind: Kind,
    done: u64,
    total: Option<u64>,
}

struct Transfer {
    kind: Kind,
    body: PathBuf,
    headers: PathBuf,
    limit: u64,
    total: Option<u64>,
}

static ACTIVE: Mutex<Vec<Transfer>> = Mutex::new(Vec::new());
static MIGRATION: Mutex<Option<Progress>> = Mutex::new(None);

pub(crate) struct Watch(PathBuf);

impl Drop for Watch {
    fn drop(&mut self) {
        ACTIVE.lock().unwrap().retain(|item| item.body != self.0);
    }
}

pub(crate) fn watch(kind: Kind, body: &Path, headers: &Path, limit: usize) -> Watch {
    ACTIVE.lock().unwrap().push(Transfer {
        kind,
        body: body.into(),
        headers: headers.into(),
        limit: limit as u64,
        total: None,
    });
    Watch(body.into())
}

// Content-Length is not comparable to an uncompressed stream. Avoid exposing
// any of the subscription response headers, URL or file names over Binder.
fn content_length(headers: &Path, limit: u64) -> Option<u64> {
    let mut data = Vec::new();
    std::fs::File::open(headers)
        .ok()?
        .take(16 * 1024 + 1)
        .read_to_end(&mut data)
        .ok()?;
    if data.len() > 16 * 1024 || !data.ends_with(b"\r\n") {
        return None;
    }
    let mut length = None;
    for line in std::str::from_utf8(&data).ok()?.lines().skip(1) {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        let value = value.trim();
        if name.eq_ignore_ascii_case("transfer-encoding")
            || (name.eq_ignore_ascii_case("content-encoding")
                && !value.eq_ignore_ascii_case("identity"))
        {
            return None;
        }
        if name.eq_ignore_ascii_case("content-length") {
            if length.is_some() {
                return None;
            }
            length = Some(value.parse::<u64>().ok()?);
        }
    }
    length.filter(|n| *n > 0 && *n <= limit)
}

pub fn current(geo: bool, catalog: bool) -> Option<Progress> {
    let mut transfers = ACTIVE.lock().unwrap();
    let item = transfers.iter_mut().rev().find(|item| match item.kind {
        Kind::GeoSite | Kind::GeoIp => geo,
        _ => catalog,
    })?;
    let done = item.body.metadata().ok()?.len();
    if item.total.is_none() {
        item.total = content_length(&item.headers, item.limit);
    }
    Some(Progress {
        kind: item.kind,
        done,
        total: item.total.filter(|n| done <= *n),
    })
}

pub fn migration() -> Option<Progress> {
    *MIGRATION.lock().unwrap()
}

pub(crate) struct Migration;

impl Migration {
    pub(crate) fn start(count: usize) -> Self {
        // Validate each profile, stage each history, then commit the catalog.
        *MIGRATION.lock().unwrap() = Some(Progress {
            kind: Kind::Migration,
            done: 0,
            total: Some(2 * count as u64 + 1),
        });
        Self
    }

    pub(crate) fn advance() {
        if let Some(progress) = MIGRATION.lock().unwrap().as_mut() {
            progress.done += 1;
        }
    }
}

impl Drop for Migration {
    fn drop(&mut self) {
        *MIGRATION.lock().unwrap() = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migration_counts_validation_and_history_then_clears_on_exit() {
        {
            let _job = Migration::start(2);
            assert_eq!(migration().unwrap().total, Some(5));
            for done in 1..=4 {
                Migration::advance();
                assert_eq!(migration().unwrap().done, done);
            }
        }
        assert!(migration().is_none());
    }

    #[test]
    fn private_snapshot_tracks_bytes_and_releases_on_drop() {
        let dir = tempfile::tempdir().unwrap();
        let body = dir.path().join("private");
        let headers = dir.path().join("headers");
        std::fs::write(&body, b"1234").unwrap();
        std::fs::write(
            &headers,
            b"HTTP/1.1 200\r\ncOntent-Length: 10\r\nX-Secret: private\r\n",
        )
        .unwrap();
        let guard = watch(Kind::GeoSite, &body, &headers, 10);
        let snapshot = serde_json::to_value(current(true, false)).unwrap();
        assert_eq!(
            snapshot,
            serde_json::json!({"kind":"geo_site","done":4,"total":10})
        );
        assert!(current(false, true).is_none());
        drop(guard);
        assert!(current(true, false).is_none());
    }

    #[test]
    fn unknown_encoded_oversize_or_conflicting_lengths_have_no_percentage() {
        let headers = tempfile::NamedTempFile::new().unwrap();
        for field in [
            "",
            "Transfer-Encoding: chunked\r\nContent-Length: 2",
            "Content-Encoding: gzip\r\nContent-Length: 2",
            "Content-Length: 0",
            "Content-Length: 2\r\nContent-Length: 3",
            "Content-Length: 11",
        ] {
            std::fs::write(headers.path(), format!("HTTP/1.1 200\r\n{field}\r\n")).unwrap();
            assert_eq!(content_length(headers.path(), 10), None);
        }
    }
}
