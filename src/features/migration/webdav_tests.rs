//! The WebDAV client and the native backup against a synthetic loopback stub. No
//! request leaves the machine and no real credential is used.
use super::WebDavConfig;
use super::native;
use super::webdav::Client;
use crate::features::common::{FeatureCommand, RequestEnvelope, sha256_hex};
use serde_json::json;
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read as _, Write as _};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering as AtomicOrdering};
use std::sync::{Arc, Mutex as TestMutex};
use std::time::Duration;

#[derive(Clone, Copy, PartialEq, Eq)]
enum DavMode {
    Normal,
    Unauthorized,
    Redirect,
    Timeout,
    Disconnect,
    ParentMissing,
    PreconditionOnMove,
    NoMove,
    DigestMismatch,
}

struct DavShared {
    files: BTreeMap<String, Vec<u8>>,
    mode: DavMode,
    requests: Vec<(String, String)>,
}

struct TestDav {
    base: String,
    shared: Arc<TestMutex<DavShared>>,
    stop: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
}

fn dav_name(path: &str) -> String {
    path.trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or("")
        .to_string()
}

impl TestDav {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let addr = listener.local_addr().unwrap();
        let shared = Arc::new(TestMutex::new(DavShared {
            files: BTreeMap::new(),
            mode: DavMode::Normal,
            requests: Vec::new(),
        }));
        let stop = Arc::new(AtomicBool::new(false));
        let s2 = shared.clone();
        let stop2 = stop.clone();
        let handle = std::thread::spawn(move || {
            loop {
                if stop2.load(AtomicOrdering::SeqCst) {
                    break;
                }
                match listener.accept() {
                    Ok((stream, _)) => {
                        let shared = s2.clone();
                        // A timed-out request sleeps in its handler; serving it inline would block later retries.
                        std::thread::spawn(move || {
                            let _ = handle_dav(stream, &shared);
                        });
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(5))
                    }
                    Err(_) => break,
                }
            }
        });
        TestDav {
            base: format!("http://{addr}/dav/"),
            shared,
            stop,
            handle: Some(handle),
        }
    }
    fn set_mode(&self, mode: DavMode) {
        self.shared.lock().unwrap().mode = mode;
    }
    fn file_count(&self) -> usize {
        self.shared.lock().unwrap().files.len()
    }
    fn file_names(&self) -> Vec<String> {
        self.shared.lock().unwrap().files.keys().cloned().collect()
    }
    fn requests(&self) -> Vec<(String, String)> {
        self.shared.lock().unwrap().requests.clone()
    }
}

impl Drop for TestDav {
    fn drop(&mut self) {
        self.stop.store(true, AtomicOrdering::SeqCst);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

fn dav_respond(
    reader: &mut BufReader<TcpStream>,
    status: u16,
    headers: &[(&str, String)],
    body: &[u8],
) -> std::io::Result<()> {
    let reason = match status {
        200 => "OK",
        201 => "Created",
        204 => "No Content",
        207 => "Multi-Status",
        400 => "Bad Request",
        401 => "Unauthorized",
        404 => "Not Found",
        405 => "Method Not Allowed",
        409 => "Conflict",
        412 => "Precondition Failed",
        501 => "Not Implemented",
        _ => "Status",
    };
    let mut out = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Length: {}\r\nConnection: close\r\n",
        body.len()
    );
    for (k, v) in headers {
        out.push_str(k);
        out.push_str(": ");
        out.push_str(v);
        out.push_str("\r\n");
    }
    out.push_str("\r\n");
    let s = reader.get_mut();
    s.write_all(out.as_bytes())?;
    s.write_all(body)?;
    s.flush()
}

fn handle_dav(stream: TcpStream, shared: &TestMutex<DavShared>) -> std::io::Result<()> {
    type DavReply = (u16, Vec<(&'static str, String)>, Vec<u8>);
    // Windows accepted sockets can inherit the listener's nonblocking flag; the handler needs blocking reads.
    stream.set_nonblocking(false)?;
    stream.set_read_timeout(Some(Duration::from_secs(6)))?;
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut line = String::new();
    if reader.read_line(&mut line)? == 0 {
        return Ok(());
    }
    let mut it = line.split_whitespace();
    let method = it.next().unwrap_or("").to_string();
    let target = it.next().unwrap_or("").to_string();
    let mut headers = BTreeMap::new();
    loop {
        let mut h = String::new();
        let n = reader.read_line(&mut h)?;
        if n == 0 || h == "\r\n" || h == "\n" {
            break;
        }
        if let Some((k, v)) = h.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }
    if headers
        .get("expect")
        .map(|v| v.to_ascii_lowercase().contains("100-continue"))
        .unwrap_or(false)
    {
        reader
            .get_mut()
            .write_all(b"HTTP/1.1 100 Continue\r\n\r\n")?;
        reader.get_mut().flush()?;
    }
    let len: usize = headers
        .get("content-length")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let mut body = vec![0u8; len];
    if len > 0 {
        reader.read_exact(&mut body)?;
    }
    let path = target.split('?').next().unwrap_or("").to_string();
    let name = dav_name(&path);
    let mode;
    let reply: Option<DavReply>;
    {
        let mut st = shared.lock().unwrap_or_else(|e| e.into_inner());
        st.requests.push((method.clone(), path.clone()));
        mode = st.mode;
        if mode == DavMode::Timeout {
            drop(st);
            std::thread::sleep(Duration::from_millis(3200));
            return Ok(());
        }
        if mode == DavMode::Disconnect {
            return Ok(());
        }
        if mode == DavMode::Redirect {
            reply = Some((307, vec![("Location", "/elsewhere".into())], vec![]));
        } else if mode == DavMode::Unauthorized
            || !headers
                .get("authorization")
                .is_some_and(|v| v.starts_with("Basic "))
        {
            reply = Some((
                401,
                vec![("WWW-Authenticate", "Basic realm=\"test\"".to_string())],
                b"no".to_vec(),
            ));
        } else if mode == DavMode::ParentMissing {
            reply = Some((409, vec![], b"missing parent".to_vec()));
        } else if method == "MOVE" && mode == DavMode::PreconditionOnMove {
            reply = Some((412, vec![], b"precondition".to_vec()));
        } else if method == "MOVE" && mode == DavMode::NoMove {
            reply = Some((501, vec![], b"no move".to_vec()));
        } else {
            match method.as_str() {
                "PROPFIND" => {
                    let mut entries = String::new();
                    for (k, v) in st.files.iter() {
                        entries.push_str(&format!("<d:response><d:href>/dav/{k}</d:href><d:propstat><d:prop><d:getcontentlength>{}</d:getcontentlength></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>", v.len()));
                    }
                    let xml = format!(
                        "<?xml version=\"1.0\"?><d:multistatus xmlns:d=\"DAV:\">{entries}</d:multistatus>"
                    );
                    reply = Some((
                        207,
                        vec![("Content-Type", "application/xml".to_string())],
                        xml.into_bytes(),
                    ));
                }
                "PUT" => {
                    st.files.insert(name.clone(), body.clone());
                    reply = Some((201, vec![], vec![]));
                }
                "MOVE" => {
                    let dest = headers
                        .get("destination")
                        .map(|d| dav_name(d))
                        .unwrap_or_default();
                    if dest.is_empty() {
                        reply = Some((400, vec![], vec![]));
                    } else if let Some(v) = st.files.remove(&name) {
                        st.files.insert(dest, v);
                        reply = Some((201, vec![], vec![]));
                    } else {
                        reply = Some((404, vec![], vec![]));
                    }
                }
                "GET" => {
                    if let Some(v) = st.files.get(&name) {
                        let mut out = v.clone();
                        if mode == DavMode::DigestMismatch && !out.is_empty() {
                            out[0] ^= 0xFF;
                        }
                        reply = Some((200, vec![], out));
                    } else {
                        reply = Some((404, vec![], vec![]));
                    }
                }
                "DELETE" => {
                    st.files.remove(&name);
                    reply = Some((204, vec![], vec![]));
                }
                _ => {
                    reply = Some((405, vec![], vec![]));
                }
            }
        }
    }
    let (status, hdrs, out) = reply.unwrap_or((405, vec![], vec![]));
    dav_respond(&mut reader, status, &hdrs, &out)
}

/// Backup names carry a prefix of the content digest, as the native upload writes them.
fn backup_name(bytes: &[u8]) -> String {
    format!("clash-lite-1700000000-{}.json", &sha256_hex(bytes)[..16])
}

fn client(dav: &TestDav, keep: u32) -> (tempfile::TempDir, Client) {
    let dir = tempfile::tempdir().unwrap();
    // The stored form is sealed the way the panel seals it; the client unseals it.
    let key = dir.path().join("webdav.key");
    let sealed = super::crypto::protect(b"fixture-secret-pw", &key).unwrap();
    let cfg = WebDavConfig {
        endpoint: dav.base.clone(),
        username: "fixture-user".into(),
        password: Some(sealed),
        remote: String::new(),
        keep,
    };
    let client = Client::from_config(&cfg, &key).unwrap();
    (dir, client)
}

#[test]
fn client_uploads_lists_downloads_and_deletes_against_the_loopback_stub() {
    dav_round_trip(false);
}

#[test]
fn android_transport_dav_round_trip() {
    dav_round_trip(true);
}

fn dav_round_trip(use_android: bool) {
    let dav = TestDav::start();
    let (_key, mut client) = client(&dav, 2);
    client.use_android = use_android;
    client.test().unwrap();
    assert!(
        dav.requests().iter().any(|(m, _)| m == "PROPFIND"),
        "the connection test asks for the directory"
    );
    client.upload(&backup_name(b"alpha"), b"alpha").unwrap();
    client.upload(&backup_name(b"beta"), b"beta").unwrap();
    assert_eq!(
        dav.requests().iter().filter(|(m, _)| m == "MOVE").count(),
        2,
        "every upload finishes through MOVE"
    );
    let listed = client.list().unwrap();
    assert_eq!(listed.len(), 2, "{listed:?}");
    assert_eq!(client.download(&backup_name(b"alpha")).unwrap(), b"alpha");
    assert_eq!(client.download(&backup_name(b"beta")).unwrap(), b"beta");
    client.delete(&backup_name(b"alpha")).unwrap();
    assert_eq!(client.list().unwrap().len(), 1);
    assert_eq!(
        client.download(&backup_name(b"alpha")).unwrap_err(),
        "webdav_status"
    );
    assert!(
        client.upload("not-a-backup.json", b"x").is_err(),
        "only the backup naming scheme is accepted"
    );
}

#[test]
fn client_error_modes_map_to_stable_codes_and_leave_nothing_behind() {
    dav_failures(false);
}

#[test]
fn android_transport_dav_failures() {
    dav_failures(true);
}

fn dav_failures(use_android: bool) {
    let dav = TestDav::start();
    let (_key, mut client) = client(&dav, 5);
    client.use_android = use_android;
    for (mode, expected) in [
        (DavMode::Unauthorized, "webdav_unauthorized"),
        (DavMode::ParentMissing, "webdav_parent_missing"),
        (DavMode::Timeout, "webdav_timeout"),
        (DavMode::Disconnect, "webdav_network"),
    ] {
        dav.set_mode(mode);
        assert_eq!(client.test().unwrap_err(), expected);
        if mode == DavMode::Timeout {
            // The stub sleeps through a timed-out request; let it finish before continuing.
            dav.set_mode(DavMode::Normal);
            std::thread::sleep(Duration::from_millis(500));
        }
    }
    for (mode, expected) in [
        (DavMode::PreconditionOnMove, "webdav_precondition_failed"),
        (DavMode::NoMove, "webdav_move_unsupported"),
        (DavMode::DigestMismatch, "webdav_digest_mismatch"),
    ] {
        dav.set_mode(mode);
        assert_eq!(
            client
                .upload(&backup_name(b"payload"), b"payload")
                .unwrap_err(),
            expected
        );
    }
    // A failed upload must not leave its temporary object behind as if it were a backup.
    assert_eq!(dav.file_count(), 0, "{:?}", dav.file_names());
    dav.set_mode(DavMode::Normal);
    client.test().unwrap();
}

#[test]
fn android_transport_restores_settings_and_rejects_redirects() {
    let dav = TestDav::start();
    let (_key, mut client) = client(&dav, 2);
    client.use_android = true;
    let mut files = crate::core::Files::default();
    files.prefs.accent = Some(0xe91e63);
    let bundle = crate::backup::Bundle::new(&files, false).0;
    let bytes = serde_json::to_vec(&bundle).unwrap();
    let name = backup_name(&bytes);
    client.upload(&name, &bytes).unwrap();
    let downloaded = client.download(&name).unwrap();
    let restored = crate::backup::from_slice(&downloaded).unwrap();
    assert_eq!(
        restored.settings(Default::default()).0.accent,
        Some(0xe91e63)
    );
    dav.set_mode(DavMode::Redirect);
    let before = dav.requests().len();
    assert_eq!(client.test().unwrap_err(), "webdav_status");
    assert_eq!(dav.requests().len(), before + 1);
}

#[test]
fn native_webdav_password_stays_out_of_snapshots_and_plain_files() {
    let _serial = crate::features::migration::test_lock::guard();
    let dir = tempfile::tempdir().unwrap();
    native::init(dir.path());
    let reply = native::handle(FeatureCommand::new(
        "migration",
        "webdav_save",
        RequestEnvelope::new("webdav-save", None, 0),
        json!({
            "endpoint": "http://127.0.0.1:1/dav/",
            "username": "fixture-user",
            "password": "fixture-secret-pw",
            "remote": "",
            "keep": 5,
        }),
    ));
    assert!(reply.ok, "{:?}", reply.diagnostics);
    let snapshot = native::snapshot();
    assert_eq!(snapshot["webdav"]["has_password"], json!(true));
    assert!(!snapshot.to_string().contains("fixture-secret-pw"));
    let root = dir.path().join("migration");
    let mut checked = 0;
    for entry in std::fs::read_dir(&root).unwrap() {
        let path = entry.unwrap().path();
        if path.is_file() {
            checked += 1;
            let text = String::from_utf8_lossy(&std::fs::read(&path).unwrap()).into_owned();
            assert!(!text.contains("fixture-secret-pw"), "{}", path.display());
        }
    }
    assert!(checked >= 2, "the config and its key are both on disk");
    // The endpoint itself is not a secret and is shown so the user can recognise it.
    assert_eq!(
        snapshot["webdav"]["endpoint"],
        json!("http://127.0.0.1:1/dav/")
    );
}

#[test]
fn webdav_password_reuse_requires_the_same_account_and_endpoint() {
    let _serial = super::test_lock::guard();
    let dir = tempfile::tempdir().unwrap();
    native::init(dir.path());
    let save = |endpoint: &str, username: &str, password: Option<&str>| {
        native::handle(FeatureCommand::new(
            "migration", "webdav_save", RequestEnvelope::new("fixture", None, 0),
            json!({"endpoint":endpoint, "username":username, "password":password, "remote":"backup", "keep":2}),
        )).ok
    };
    let url = "https://first.invalid/dav";
    assert!(save(url, "fixture", Some("test-only")));
    assert!(save(&format!("{url}/"), "fixture", None));
    assert!(!save("https://other.invalid/dav", "fixture", None));
    assert!(!save(url, "changed", None));
    assert!(!save("https://first.invalid/dav2", "fixture", None));
    let snap = native::snapshot();
    assert_eq!(snap["webdav"]["username"], "fixture");
    assert_eq!(snap["webdav"]["endpoint"], format!("{url}/"));
    assert!(save(url, "changed", Some("new-fixture")));
}

fn await_dav() -> serde_json::Value {
    for _ in 0..200 {
        let status = native::snapshot();
        if status["busy"] == false {
            return status;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("loopback DAV operation did not complete");
}

#[test]
fn mobile_remote_archive_requires_a_current_server_version_and_a_separate_commit() {
    let _serial = super::test_lock::guard();
    let dir = tempfile::tempdir().unwrap();
    native::init(dir.path());
    let dav = TestDav::start();
    let save = native::handle(FeatureCommand::new(
        "migration",
        "webdav_save",
        RequestEnvelope::new("mobile", None, 0),
        json!({"endpoint":dav.base,"username":"fixture","password":"test-only","remote":"","keep":1}),
    ));
    assert!(save.ok);
    let rev = native::snapshot()["revision"].as_u64().unwrap();
    let mut files = crate::core::Files::default();
    files.prefs.allow_lan = true;
    files.prefs.accent = Some(0x11aadd);
    files.bypass = vec!["example.invalid".to_owned()];
    native::spawn_webdav_upload(files.clone(), false, Some(rev));
    let listing = await_dav();
    assert!(listing["error"].is_null(), "{}", listing["error"]);
    let current = listing["revision"].as_u64().unwrap();
    let name = listing["webdav_versions"][0]["name"].as_str().unwrap();
    let before = dav.requests().len();
    assert!(native::mobile_download(rev, name.to_owned()).is_err());
    assert!(native::mobile_download(current, backup_name(b"not-listed")).is_err());
    native::spawn_webdav_upload(files.clone(), true, Some(rev));
    let after = await_dav();
    assert!(after["error"].is_string());
    assert_eq!(dav.requests().len(), before);
    let read =
        native::mobile_download(after["revision"].as_u64().unwrap(), name.to_owned()).unwrap();
    let preview = read().unwrap();
    assert_eq!(
        preview.settings(Default::default()).0.accent,
        Some(0x11aadd)
    );
    assert!(!preview.settings(Default::default()).0.allow_lan);
    assert!(preview.bypass().is_none());
    assert!(files.prefs.allow_lan);
    assert_eq!(files.bypass.len(), 1);
    assert_eq!(dav.file_count(), 1);
}

#[test]
fn android_download_caps_untrusted_responses_before_deserializing() {
    let dav = TestDav::start();
    let (_key, mut client) = client(&dav, 2);
    client.use_android = true;
    let data = vec![b'a'; 8193];
    let name = backup_name(&data);
    client.upload(&name, &data).unwrap();
    assert_eq!(
        client.download_bounded(&name, 8192).unwrap_err(),
        "bundle_too_large"
    );
    assert_eq!(client.download_bounded(&name, 8193).unwrap(), data);
}
