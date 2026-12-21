//! Scenario tests for the profiles feature (S01–S07).  Almost all transports,
//! clock and system apply are deterministic adapters; one S01 case exercises
//! the real curl transport against a synthetic loopback server.
use super::transfer::{HttpRequest, HttpResponse};
use super::*;
use crate::features::common::{FeatureCommand, RequestEnvelope};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;

static TEST_LOCK: Mutex<()> = Mutex::new(());
fn guard() -> MutexGuard<'static, ()> {
    TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

struct MockClock {
    now: AtomicU64,
    sleeps: Mutex<Vec<u64>>,
}
impl MockClock {
    fn new(now: u64) -> Arc<Self> {
        Arc::new(Self {
            now: AtomicU64::new(now),
            sleeps: Mutex::new(Vec::new()),
        })
    }
    fn advance(&self, ms: u64) {
        self.now.fetch_add(ms, Ordering::SeqCst);
    }
    fn slept(&self) -> Vec<u64> {
        self.sleeps.lock().unwrap().clone()
    }
}
impl Clock for MockClock {
    fn now_ms(&self) -> u64 {
        self.now.load(Ordering::SeqCst)
    }
    fn sleep(&self, ms: u64, cancel: &AtomicBool) -> bool {
        if cancel.load(Ordering::SeqCst) {
            return false;
        }
        self.sleeps.lock().unwrap().push(ms);
        self.now.fetch_add(ms, Ordering::SeqCst);
        true
    }
}

type Handler =
    dyn Fn(&HttpRequest, &AtomicBool) -> Result<HttpResponse, TransferError> + Send + Sync;
struct FakeTransport {
    handler: Box<Handler>,
    requests: Mutex<Vec<HttpRequest>>,
}
impl Transport for FakeTransport {
    fn send(
        &self,
        request: &HttpRequest,
        cancel: &AtomicBool,
    ) -> Result<HttpResponse, TransferError> {
        self.requests.lock().unwrap().push(request.clone());
        (self.handler)(request, cancel)
    }
}
fn fake<F>(handler: F) -> Arc<FakeTransport>
where
    F: Fn(&HttpRequest, &AtomicBool) -> Result<HttpResponse, TransferError> + Send + Sync + 'static,
{
    Arc::new(FakeTransport {
        handler: Box::new(handler),
        requests: Mutex::new(Vec::new()),
    })
}
impl FakeTransport {
    fn requests(&self) -> Vec<HttpRequest> {
        self.requests.lock().unwrap().clone()
    }
    fn count(&self) -> usize {
        self.requests.lock().unwrap().len()
    }
}
fn resp(status: u16, headers: &[(&str, &str)], body: impl Into<Vec<u8>>) -> HttpResponse {
    HttpResponse {
        status,
        headers: headers
            .iter()
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .collect(),
        body: body.into(),
    }
}
fn yaml_v1() -> String {
    "mixed-port: 7890\nallow-lan: false\nproxies:\n  - name: HK A\n    type: ss\n    server: a.example\n    port: 443\n    cipher: aes-128-gcm\n    password: TOPSECRET_PASSWORD_123\nrules:\n  - MATCH,DIRECT\n".to_string()
}
fn yaml_seed(seed: usize) -> String {
    format!(
        "mixed-port: {}\nproxies:\n  - name: Node {}\n    type: ss\n    server: a.example\n    port: 443\n    cipher: aes-128-gcm\n    password: secret-{}\nrules:\n  - MATCH,DIRECT\n",
        7890 + seed,
        seed,
        seed
    )
}
fn local_yaml() -> String {
    "mixed-port: 7890\nproxies:\n  - name: Local Node\n    type: ss\n    server: a.example\n    port: 443\n    cipher: aes-128-gcm\nrules:\n  - MATCH,DIRECT\n".to_string()
}

fn init_at(dir: &Path, transport: Arc<dyn Transport>, clock: Arc<MockClock>) {
    FAIL_STATE_WRITE.store(false, Ordering::SeqCst);
    FAIL_BLOB_WRITE.store(false, Ordering::SeqCst);
    FAIL_BLOB_RENAME.store(false, Ordering::SeqCst);
    super::init_for_test(dir, transport, clock);
    set_apply_adapter(Arc::new(AcceptApply));
}
static REQ_SEQ: AtomicU64 = AtomicU64::new(1);
fn request(action: &str, id: Option<&str>, payload: Value) -> FeatureReply {
    let n = REQ_SEQ.fetch_add(1, Ordering::SeqCst);
    let envelope = RequestEnvelope::new(format!("req-{n}"), id.map(str::to_string), 0);
    handle(FeatureCommand::new("profiles", action, envelope, payload))
}
fn call(action: &str, id: Option<&str>, payload: Value) -> FeatureReply {
    request(action, id, payload)
}
fn ok(action: &str, id: Option<&str>, payload: Value) -> Value {
    let reply = request(action, id, payload);
    assert!(
        reply.ok,
        "{action} failed: {:?}",
        reply
            .diagnostics
            .iter()
            .map(|d| (&d.code, &d.message))
            .collect::<Vec<_>>()
    );
    reply.data
}
fn snapshot() -> Value {
    ok("snapshot", None, json!({}))
}
fn select(id: &str) {
    ok("select", Some(id), json!({"id": id}));
}
fn record_of(snapshot: &Value, id: &str) -> Value {
    snapshot["records"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == id)
        .cloned()
        .expect("record in snapshot")
}
fn task_of(snapshot: &Value, task_id: &str) -> Option<Value> {
    snapshot["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["id"] == task_id)
        .cloned()
}
fn wait_terminal(task_id: &str) -> Value {
    for _ in 0..3000 {
        let s = snapshot();
        if let Some(t) = task_of(&s, task_id)
            && matches!(t["phase"].as_str(), Some("done" | "failed" | "cancelled"))
        {
            return t;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("task {task_id} did not finish");
}
fn import_local(name: &str, content: &str) -> String {
    let v = ok(
        "import",
        None,
        json!({"source":"content","name":name,"content":content}),
    );
    v["id"].as_str().expect("imported id").to_string()
}
fn import_url(name: &str, url: &str, fetch: bool) -> (String, Option<String>) {
    let v = ok(
        "import",
        None,
        json!({"source":"url","name":name,"url":url,"fetch":fetch}),
    );
    (
        v["id"].as_str().unwrap().to_string(),
        v["task_id"].as_str().map(str::to_string),
    )
}
fn start_update(id: &str) -> String {
    let v = ok("update", Some(id), json!({}));
    v["task_id"].as_str().expect("task id").to_string()
}
fn header_value(headers: &[(String, String)], name: &str) -> Option<String> {
    headers
        .iter()
        .find(|(n, _)| n.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.clone())
}
fn snapshot_text() -> String {
    serde_json::to_string(&snapshot()).unwrap()
}

// S01 ----------------------------------------------------------------------
#[test]
fn s01_user_agent_auth_persistence_masking_and_restart() {
    let _g = guard();
    let tmp = tempfile::tempdir().unwrap();
    let clock = MockClock::new(1_700_000_000_000);
    let transport =
        fake(|_req, _| Ok(resp(200, &[("ETag", "\"etag-1\"")], yaml_v1().into_bytes())));
    init_at(tmp.path(), transport.clone(), clock.clone());
    let url = "http://127.0.0.1:41001/sub.yaml";
    let payload = json!({"source":"url","name":"Loopback","url":url,"fetch":true,
        "settings":{"user_agent":"TestAgent/1.0","auth_header":"Authorization: Bearer TOP_SECRET_AUTH_991","timeout_secs":12,"proxy":"direct"}});
    let imported = ok("import", None, payload);
    let id = imported["id"].as_str().unwrap().to_string();
    let task_id = imported["task_id"].as_str().unwrap().to_string();
    assert_eq!(wait_terminal(&task_id)["phase"], "done");
    let reqs = transport.requests();
    assert_eq!(reqs.len(), 1);
    assert_eq!(reqs[0].url, url);
    assert_eq!(
        header_value(&reqs[0].headers, "user-agent").as_deref(),
        Some("TestAgent/1.0")
    );
    assert_eq!(
        header_value(&reqs[0].headers, "authorization").as_deref(),
        Some("Bearer TOP_SECRET_AUTH_991")
    );
    assert!(
        (11..=12).contains(&reqs[0].timeout_secs),
        "configured timeout was not applied: {}",
        reqs[0].timeout_secs
    );
    let snap = snapshot();
    let rec = record_of(&snap, &id);
    assert_eq!(rec["phase"], "done");
    assert_eq!(rec["settings"]["timeout_secs"], 12);
    assert_eq!(rec["settings"]["proxy"], "direct");
    assert_eq!(rec["has_link"], true);
    let raw_snapshot = serde_json::to_string(&snap).unwrap();
    assert!(
        !raw_snapshot.contains("TOPSECRET_PASSWORD_123"),
        "masked snapshot leaked a password"
    );
    assert!(
        !raw_snapshot.contains("TOP_SECRET_AUTH_991"),
        "masked snapshot leaked an auth header"
    );
    assert!(
        !raw_snapshot.contains("127.0.0.1:41001"),
        "masked snapshot leaked a subscription URL"
    );
    select(&id);
    let s = snapshot();
    assert!(
        s["detail"]["raw_text"]
            .as_str()
            .unwrap()
            .contains("<redacted>")
    );
    assert!(s["detail"]["has_content"].as_bool().unwrap());
    ok("reveal", Some(&id), json!({"field":"text"}));
    assert!(
        snapshot()["detail"]["raw_text"]
            .as_str()
            .unwrap()
            .contains("TOPSECRET_PASSWORD_123")
    );
    ok("conceal", Some(&id), json!({"field":"text"}));
    assert!(!snapshot_text().contains("TOPSECRET_PASSWORD_123"));
    ok("reveal", Some(&id), json!({"field":"link"}));
    assert_eq!(snapshot()["detail"]["link"], url);
    ok("conceal", Some(&id), json!({"field":"link"}));
    assert!(
        snapshot()["detail"]
            .get("link")
            .map(|v| v.is_null())
            .unwrap_or(true)
    );
    ok("reveal", Some(&id), json!({"field":"auth"}));
    assert_eq!(
        snapshot()["detail"]["auth_header"],
        "Authorization: Bearer TOP_SECRET_AUTH_991"
    );
    ok("conceal", Some(&id), json!({"field":"auth"}));
    assert!(!snapshot_text().contains("TOP_SECRET_AUTH_991"));
    let bad = call(
        "set_settings",
        Some(&id),
        json!({"user_agent":"bad\nagent"}),
    );
    assert!(!bad.ok);
    assert_eq!(bad.diagnostics[0].code, "settings.user_agent");
    let bad = call(
        "set_settings",
        Some(&id),
        json!({"auth_header":"X-Bad: line1\nline2"}),
    );
    assert!(!bad.ok);
    assert_eq!(bad.diagnostics[0].code, "settings.auth_header");
    ok(
        "set_settings",
        Some(&id),
        json!({"user_agent":"", "auth_header":""}),
    );
    let tid = start_update(&id);
    assert_eq!(wait_terminal(&tid)["phase"], "done");
    let reqs = transport.requests();
    assert_eq!(
        header_value(&reqs[1].headers, "user-agent").as_deref(),
        Some(core::DEFAULT_UA)
    );
    assert!(
        header_value(&reqs[1].headers, "authorization").is_none(),
        "cleared auth sent anyway"
    );
    ok(
        "set_settings",
        Some(&id),
        json!({"user_agent":"Persisted/3.0","timeout_secs":33}),
    );
    // Restart: filters, UA and timeout survive; selection falls back to the first record.
    super::init_for_test(tmp.path(), transport.clone(), clock.clone());
    set_apply_adapter(Arc::new(AcceptApply));
    let s = snapshot();
    assert_eq!(s["records"].as_array().unwrap().len(), 1);
    assert_eq!(
        record_of(&s, &id)["settings"]["user_agent"],
        "Persisted/3.0"
    );
    assert_eq!(s["detail"]["timeout_secs"], 33);
    let tid = start_update(&id);
    assert_eq!(wait_terminal(&tid)["phase"], "done");
    let reqs = transport.requests();
    assert_eq!(
        header_value(&reqs.last().unwrap().headers, "user-agent").as_deref(),
        Some("Persisted/3.0")
    );
    assert!(
        (32..=33).contains(&reqs.last().unwrap().timeout_secs),
        "persisted timeout was not applied: {}",
        reqs.last().unwrap().timeout_secs
    );
    let persisted =
        fs::read_to_string(tmp.path().join("feature-profiles").join("state.json")).unwrap();
    assert!(!persisted.contains("TOPSECRET_PASSWORD_123"));
    assert!(!persisted.contains("TOP_SECRET_AUTH_991"));
    assert!(!persisted.contains("127.0.0.1:41001"));
}

#[test]
fn s01_cross_origin_redirect_drops_authorization_and_redirects_are_bounded() {
    let _g = guard();
    let transport = fake(|req, _| {
        if req.url == "http://127.0.0.1:41001/a" {
            Ok(resp(
                302,
                &[("Location", "http://127.0.0.1:41002/b")],
                Vec::new(),
            ))
        } else {
            Ok(resp(200, &[], b"rules: []\n".to_vec()))
        }
    });
    let cancel = AtomicBool::new(false);
    let fetched = transfer::fetch_with_redirects(
        transport.as_ref(),
        "http://127.0.0.1:41001/a",
        &core::DownloadSettings::default(),
        None,
        Some("Authorization: Bearer CROSS_ORIGIN_SECRET"),
        &[],
        &cancel,
    )
    .unwrap();
    assert_eq!(fetched.status, 200);
    let reqs = transport.requests();
    assert_eq!(reqs.len(), 2);
    assert_eq!(
        header_value(&reqs[0].headers, "authorization").as_deref(),
        Some("Bearer CROSS_ORIGIN_SECRET")
    );
    assert!(
        header_value(&reqs[1].headers, "authorization").is_none(),
        "authorization crossed origin boundary"
    );
    assert_eq!(reqs[1].url, "http://127.0.0.1:41002/b");
    let looping = fake(|_req, _| Ok(resp(302, &[("Location", "/again")], Vec::new())));
    let err = transfer::fetch_with_redirects(
        looping.as_ref(),
        "http://127.0.0.1:41001/loop",
        &core::DownloadSettings::default(),
        None,
        None,
        &[],
        &cancel,
    )
    .unwrap_err();
    assert_eq!(err, TransferError::TooManyRedirects);
    assert_eq!(looping.count(), 6);
    assert_eq!(err.kind(), "too_many_redirects");
}

type Queued = Arc<Mutex<VecDeque<Result<HttpResponse, TransferError>>>>;
fn queued(items: Vec<Result<HttpResponse, TransferError>>) -> (Arc<FakeTransport>, Queued) {
    let q: Queued = Arc::new(Mutex::new(VecDeque::from(items)));
    let q2 = q.clone();
    let t = fake(move |_, _| {
        q2.lock()
            .unwrap()
            .pop_front()
            .unwrap_or(Err(TransferError::Timeout))
    });
    (t, q)
}

/// The production transfer path (curl through stdin config, headers and body
/// files) is also exercised once against a synthetic loopback port. It must
/// send configured headers and return the bounded body from that port.
#[test]
fn s01_real_curl_loopback_transport_uses_headers_and_returns_body() {
    let _g = guard();
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let addr = listener.local_addr().unwrap();
    let body = local_yaml();
    let expected = body.clone();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut request = Vec::new();
        let mut buf = [0u8; 1024];
        while !request.windows(4).any(|w| w == b"\r\n\r\n") {
            let n = stream.read(&mut buf).unwrap();
            assert!(n > 0, "client closed before headers were complete");
            request.extend_from_slice(&buf[..n]);
        }
        let head = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/yaml; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\nETag: \"loop-1\"\r\n\r\n",
            body.len()
        );
        stream.write_all(head.as_bytes()).unwrap();
        stream.write_all(body.as_bytes()).unwrap();
        stream.flush().unwrap();
        String::from_utf8_lossy(&request).to_string()
    });
    let settings = core::DownloadSettings {
        user_agent: Some("Loop Agent/1.0".into()),
        proxy: core::ProxyMode::Direct,
        timeout_secs: 5,
        ..core::DownloadSettings::default()
    };
    let url = format!("http://{addr}/synthetic.yaml");
    let fetched = transfer::fetch_with_redirects(
        &transfer::CurlTransport,
        &url,
        &settings,
        None,
        Some("Authorization: Bearer loop-secret"),
        &[],
        &AtomicBool::new(false),
    )
    .expect("real curl loopback fetch");
    assert_eq!(fetched.status, 200);
    assert_eq!(fetched.body, expected.as_bytes());
    assert_eq!(
        fetched
            .headers
            .iter()
            .find(|(n, _)| n == "etag")
            .map(|(_, v)| v.as_str()),
        Some("\"loop-1\"")
    );
    let request = server.join().unwrap().to_ascii_lowercase();
    assert!(
        request.starts_with("get /synthetic.yaml http/1.1"),
        "unexpected request line: {request}"
    );
    assert!(
        request.contains("\r\nuser-agent: loop agent/1.0\r\n"),
        "configured UA missing"
    );
    assert!(
        request.contains("\r\nauthorization: bearer loop-secret\r\n"),
        "configured auth missing"
    );
}

// Fixture smoke: the checked-in synthetic YAML must stay valid and importable.
#[test]
fn fixture_smoke_yaml_imports_into_four_valid_views() {
    let _g = guard();
    let raw = include_str!("../../../tests/fixtures/profiles/smoke.yaml");
    let preview = core::preview(raw, None, false);
    assert!(
        preview.valid,
        "smoke fixture must validate: {:?}",
        preview
            .diagnostics
            .iter()
            .map(|d| &d.code)
            .collect::<Vec<_>>()
    );
    assert!(preview.enhanced_yaml.contains("合成节点甲"));
    assert!(preview.final_yaml.contains("MATCH,DIRECT"));
    assert!(!preview.diff.is_empty());
    let tmp = tempfile::tempdir().unwrap();
    let transport = fake(|_, _| Err(TransferError::Unavailable));
    let clock = MockClock::new(1_700_100_000_000);
    init_at(tmp.path(), transport, clock);
    let id = import_local("smoke fixture", raw);
    let rec = record_of(&snapshot(), &id);
    assert_eq!(rec["digest"], preview.digest);
    assert_eq!(rec["revision"], 1);
}

// S02 ----------------------------------------------------------------------
#[test]
fn s02_retry_after_backoff_and_terminal_failure_are_bounded() {
    let _g = guard();
    assert_eq!(retry_delay_ms(1, None), 200);
    assert_eq!(retry_delay_ms(2, None), 400);
    assert_eq!(retry_delay_ms(20, None), 30_000);
    assert_eq!(retry_delay_ms(1, Some(7_500)), 7_500);
    assert_eq!(retry_delay_ms(1, Some(999_999_999)), 86_400_000);
    let tmp = tempfile::tempdir().unwrap();
    let clock = MockClock::new(1_700_000_000_000);
    let (transport, q) = queued(vec![
        Ok(resp(429, &[("Retry-After", "2")], b"slow down".to_vec())),
        Ok(resp(200, &[], yaml_v1().into_bytes())),
    ]);
    init_at(tmp.path(), transport.clone(), clock.clone());
    let (id, task_id) = import_url("Retry", "http://127.0.0.1:41002/r.yaml", true);
    let task_id = task_id.unwrap();
    assert_eq!(wait_terminal(&task_id)["phase"], "done");
    assert_eq!(transport.count(), 2);
    assert_eq!(clock.slept(), vec![2_000]);
    let s = snapshot();
    assert_eq!(record_of(&s, &id)["phase"], "done");
    assert_eq!(record_of(&s, &id)["attempts"], 2);
    assert!(
        s["last_error"].is_null(),
        "successful retry left last_error: {}",
        s["last_error"]
    );
    // A 429 without Retry-After falls back to capped exponential backoff.
    q.lock()
        .unwrap()
        .push_back(Ok(resp(429, &[], b"again".to_vec())));
    q.lock()
        .unwrap()
        .push_back(Ok(resp(200, &[], yaml_v1().into_bytes())));
    let tid = start_update(&id);
    assert_eq!(wait_terminal(&tid)["phase"], "done");
    assert_eq!(clock.slept(), vec![2_000, 200]);
    // Three 500 answers exhaust the default max_attempts=3: 200ms then 400ms.
    for _ in 0..3 {
        q.lock()
            .unwrap()
            .push_back(Ok(resp(500, &[], b"oops".to_vec())));
    }
    let before = transport.count();
    let tid = start_update(&id);
    let t = wait_terminal(&tid);
    assert_eq!(t["phase"], "failed");
    assert_eq!(t["error"], "http.server");
    assert_eq!(t["attempt"], 3);
    assert_eq!(t["max_attempts"], 3);
    assert_eq!(transport.count(), before + 3);
    assert_eq!(clock.slept(), vec![2_000, 200, 200, 400]);
    let s = snapshot();
    let rec = record_of(&s, &id);
    assert_eq!(rec["phase"], "failed");
    assert_eq!(rec["failure"], "http.server");
    assert_eq!(rec["attempts"], 3);
    assert_eq!(s["last_error"]["code"], "http.server");
}

#[test]
fn s02_error_classification_preserves_previous_digest() {
    let _g = guard();
    let tmp = tempfile::tempdir().unwrap();
    let clock = MockClock::new(1_700_000_000_000);
    let (transport, q) = queued(vec![Ok(resp(
        200,
        &[("ETag", "\"orig\"")],
        yaml_v1().into_bytes(),
    ))]);
    init_at(tmp.path(), transport.clone(), clock.clone());
    let (id, task_id) = import_url("Classify", "http://127.0.0.1:41003/c.yaml", true);
    assert_eq!(wait_terminal(&task_id.unwrap())["phase"], "done");
    let base = snapshot();
    let base_digest = record_of(&base, &id)["digest"].clone();
    let base_rev = record_of(&base, &id)["revision"].clone();
    let base_hist = record_of(&base, &id)["history"].as_array().unwrap().len();
    // 401 is not retried and needs the user to fix credentials.
    q.lock()
        .unwrap()
        .push_back(Ok(resp(401, &[], b"unauthorized".to_vec())));
    let before = transport.count();
    let tid = start_update(&id);
    let t = wait_terminal(&tid);
    assert_eq!(t["phase"], "failed");
    assert_eq!(t["error"], "auth.rejected");
    assert_eq!(transport.count(), before + 1, "401 must not be retried");
    let s = snapshot();
    let rec = record_of(&s, &id);
    assert_eq!(rec["failure"], "auth.rejected");
    assert_eq!(rec["needs_user"], true);
    assert_eq!(rec["settings"]["auth_invalid"], true);
    assert_eq!(rec["digest"], base_digest);
    assert_eq!(rec["revision"], base_rev);
    // HTTP 404 is also a non-retried classification.
    q.lock()
        .unwrap()
        .push_back(Ok(resp(404, &[], b"missing".to_vec())));
    let before = transport.count();
    let tid = start_update(&id);
    assert_eq!(wait_terminal(&tid)["error"], "http.client");
    assert_eq!(transport.count(), before + 1);
    sleep_ms(10);
    // Malformed / unusable bodies fail validation without touching current content.
    let cases: Vec<(Vec<u8>, &str)> = vec![
        (
            b"<html><body>login page</body></html>".to_vec(),
            "content.html",
        ),
        (Vec::new(), "content.empty"),
        (vec![0x1f, 0x8b, 0x08, 0x00], "content.truncated"),
        (vec![b'a'; core::MAX_BODY + 1], "content.too_large"),
    ];
    for (body, expected) in cases {
        q.lock().unwrap().push_back(Ok(resp(200, &[], body)));
        let before = transport.count();
        let tid = start_update(&id);
        let t = wait_terminal(&tid);
        assert_eq!(t["phase"], "failed", "expected failure {expected}");
        assert_eq!(t["error"], expected);
        let s = snapshot();
        let rec = record_of(&s, &id);
        assert_eq!(rec["failure"], expected);
        assert_eq!(
            rec["digest"], base_digest,
            "content changed after {expected}"
        );
        assert_eq!(rec["revision"], base_rev);
        assert_eq!(rec["history"].as_array().unwrap().len(), base_hist);
        assert!(transport.count() > before);
    }
    select(&id);
    ok("reveal", Some(&id), json!({"field":"text"}));
    let s = snapshot();
    assert!(s["detail"]["raw_text"].as_str().unwrap().contains("HK A"));
    // A retryable timeout eventually succeeds and leaves the old digest identical.
    q.lock().unwrap().push_back(Err(TransferError::Timeout));
    q.lock()
        .unwrap()
        .push_back(Ok(resp(200, &[], yaml_v1().into_bytes())));
    let tid = start_update(&id);
    assert_eq!(wait_terminal(&tid)["phase"], "done");
    let s = snapshot();
    assert_eq!(record_of(&s, &id)["digest"], base_digest);
    assert!(clock.slept().contains(&200));
}

#[test]
fn s02_conditional_304_updates_validators_but_not_content() {
    let _g = guard();
    let tmp = tempfile::tempdir().unwrap();
    let clock = MockClock::new(1_700_000_000_000);
    let lm = "Wed, 21 Oct 2015 07:28:00 GMT";
    let (transport, q) = queued(vec![
        Ok(resp(
            200,
            &[
                ("ETag", "\"v1\""),
                ("Last-Modified", lm),
                (
                    "Subscription-Userinfo",
                    "upload=100; download=200; total=1000; expire=2000000000",
                ),
            ],
            yaml_v1().into_bytes(),
        )),
        Ok(resp(
            304,
            &[
                ("ETag", "\"v2\""),
                ("Last-Modified", lm),
                (
                    "Subscription-Userinfo",
                    "upload=150; download=250; total=2000; expire=2000000000",
                ),
            ],
            Vec::new(),
        )),
    ]);
    init_at(tmp.path(), transport.clone(), clock.clone());
    let (id, task_id) = import_url("Conditional", "http://127.0.0.1:41004/cond.yaml", true);
    assert_eq!(wait_terminal(&task_id.unwrap())["phase"], "done");
    let req0 = transport.requests()[0].clone();
    assert!(header_value(&req0.headers, "if-none-match").is_none());
    let s = snapshot();
    assert_eq!(record_of(&s, &id)["usage"]["total"], 1000);
    let base_digest = record_of(&s, &id)["digest"].clone();
    let base_rev = record_of(&s, &id)["revision"].clone();
    let tid = start_update(&id);
    assert_eq!(wait_terminal(&tid)["phase"], "done");
    let reqs = transport.requests();
    assert_eq!(reqs.len(), 2);
    assert_eq!(
        header_value(&reqs[1].headers, "if-none-match").as_deref(),
        Some("\"v1\"")
    );
    assert_eq!(
        header_value(&reqs[1].headers, "if-modified-since").as_deref(),
        Some(lm)
    );
    let s = snapshot();
    let rec = record_of(&s, &id);
    assert_eq!(rec["digest"], base_digest);
    assert_eq!(rec["revision"], base_rev);
    assert_eq!(rec["history"].as_array().unwrap().len(), 1);
    assert_eq!(rec["usage"]["total"], 2000);
    assert_eq!(rec["last_success_at"], clock.now_ms());
    {
        let rt = lock_runtime();
        let rec = rt.state.record(&id).unwrap();
        assert_eq!(rec.cache.etag.as_deref(), Some("\"v2\""));
    }
    // Clearing validators via set_link means a 304 is no longer acceptable.
    ok(
        "set_link",
        Some(&id),
        json!({"link":"http://127.0.0.1:41004/cond.yaml"}),
    );
    q.lock().unwrap().push_back(Ok(resp(304, &[], Vec::new())));
    let tid = start_update(&id);
    let t = wait_terminal(&tid);
    assert_eq!(t["phase"], "failed");
    assert_eq!(t["error"], "http.unexpected_not_modified");
    assert_eq!(
        snapshot()["records"].as_array().unwrap()[0]["digest"],
        base_digest
    );
}

fn sleep_ms(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}

// S03 ----------------------------------------------------------------------
fn wait_until(what: &str, cond: impl Fn() -> bool) {
    for _ in 0..3000 {
        if cond() {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("timed out waiting for {what}");
}
fn wait_batch(batch_id: &str) -> Value {
    for _ in 0..3000 {
        let s = snapshot();
        if let Some(b) = s["batches"]
            .as_array()
            .unwrap()
            .iter()
            .find(|b| b["id"] == batch_id)
            && b["finished"] == true
        {
            return b.clone();
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("batch {batch_id} did not finish");
}

#[test]
fn s03_bounded_batch_concurrency_and_summary() {
    let _g = guard();
    let tmp = tempfile::tempdir().unwrap();
    let clock = MockClock::new(1_700_000_000_000);
    let active = Arc::new(AtomicUsize::new(0));
    let peak = Arc::new(AtomicUsize::new(0));
    let (a1, p1) = (active.clone(), peak.clone());
    let transport = fake(move |req, _| {
        let now = a1.fetch_add(1, Ordering::SeqCst) + 1;
        p1.fetch_max(now, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(25));
        a1.fetch_sub(1, Ordering::SeqCst);
        let n: usize = req
            .url
            .rsplit('/')
            .next()
            .unwrap()
            .trim_end_matches(".yaml")
            .trim_start_matches('p')
            .parse()
            .unwrap_or(0);
        Ok(resp(200, &[], yaml_seed(n).into_bytes()))
    });
    init_at(tmp.path(), transport.clone(), clock.clone());
    ok("set_global_settings", None, json!({"max_concurrency":2}));
    let mut ids = Vec::new();
    for i in 0..12 {
        let (id, _) = import_url(
            &format!("P{i}"),
            &format!("http://127.0.0.1:41005/p{i}.yaml"),
            false,
        );
        ids.push(id);
    }
    let started = ok("update_batch", None, json!({"ids": ids}));
    let batch_id = started["batch_id"].as_str().expect("batch id").to_string();
    assert_eq!(started["task_ids"].as_array().unwrap().len(), 12);
    assert!(started["merged"].as_array().unwrap().is_empty());
    let batch = wait_batch(&batch_id);
    assert_eq!(batch["total"], 12);
    assert_eq!(batch["success"], 12);
    assert_eq!(batch["failed"], 0);
    assert_eq!(batch["cancelled"], 0);
    assert_eq!(batch["running"], 0);
    assert_eq!(batch["finished"], true);
    assert_eq!(
        peak.load(Ordering::SeqCst),
        2,
        "concurrency cap was not used but not exceeded"
    );
    let s = snapshot();
    let recs = s["records"].as_array().unwrap();
    let mut digests = std::collections::HashSet::new();
    for (i, id) in ids.iter().enumerate() {
        let r = record_of(&s, id);
        assert_eq!(r["phase"], "done");
        let expected = core::preview(&yaml_seed(i), None, false).digest;
        assert_eq!(r["digest"].as_str().unwrap(), expected);
        assert!(digests.insert(expected));
        assert_eq!(r["revision"], 1);
    }
    assert_eq!(recs.len(), 12);
    // A reminder that the cap survives snapshot and is persisted, not a UI-only setting.
    assert_eq!(s["settings"]["max_concurrency"], 2);
}

struct Gate {
    open: Mutex<bool>,
    cv: Condvar,
}
impl Gate {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            open: Mutex::new(true),
            cv: Condvar::new(),
        })
    }
    fn set(&self, value: bool) {
        *self.open.lock().unwrap() = value;
        self.cv.notify_all();
    }
    fn wait(&self) {
        let mut g = self.open.lock().unwrap();
        while !*g {
            g = self.cv.wait(g).unwrap();
        }
    }
}

#[test]
fn s03_manual_scheduled_merge_and_cancel_running_and_queued() {
    let _g = guard();
    let tmp = tempfile::tempdir().unwrap();
    let clock = MockClock::new(1_700_000_000_000);
    let gate = Gate::new();
    let g = gate.clone();
    let transport = fake(move |req, _| {
        g.wait();
        let name = req
            .url
            .rsplit('/')
            .next()
            .unwrap_or("")
            .trim_end_matches(".yaml")
            .to_string();
        let seed = match name.as_str() {
            "a" => 1,
            "b" => 2,
            _ => 3,
        };
        Ok(resp(200, &[], yaml_seed(seed).into_bytes()))
    });
    init_at(tmp.path(), transport.clone(), clock.clone());
    ok("set_global_settings", None, json!({"max_concurrency": 1}));
    let (a, _) = import_url("A", "http://127.0.0.1:41006/a.yaml", false);
    let (b, _) = import_url("B", "http://127.0.0.1:41006/b.yaml", false);
    // Scheduled run holds the only slot behind the gate.
    gate.set(false);
    ok(
        "set_schedule",
        Some(&a),
        json!({"auto_update": true, "interval_minutes": 1}),
    );
    clock.advance(60_000);
    let tick = ok("tick", None, json!({}));
    assert!(tick["started"].as_u64().unwrap() >= 1);
    wait_until("first scheduled request", || transport.count() == 1);
    let first_task_id = snapshot()["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["record_id"] == a.as_str())
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    // A manual click while the scheduled request is in flight merges, not duplicates.
    let repeated = ok("update", Some(&a), json!({}));
    assert_eq!(repeated["merged"], true);
    assert_eq!(repeated["task_id"], first_task_id);
    let before_tick = snapshot()["tasks"].as_array().unwrap().len();
    ok("tick", None, json!({}));
    let after_tick = snapshot();
    assert_eq!(after_tick["tasks"].as_array().unwrap().len(), before_tick);
    assert_eq!(
        after_tick["tasks"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|t| t["record_id"] == a.as_str())
            .count(),
        1
    );
    // A batch merges A and queues B behind the single concurrency slot.
    let batch_started = ok("update_batch", None, json!({"ids":[a, b]}));
    assert_eq!(batch_started["merged"][0]["id"], a);
    assert_eq!(batch_started["merged"][0]["task_id"], first_task_id);
    assert_eq!(batch_started["task_ids"].as_array().unwrap().len(), 1);
    let batch_id = batch_started["batch_id"].as_str().unwrap().to_string();
    let b_task = batch_started["task_ids"][0].as_str().unwrap().to_string();
    let s = snapshot();
    assert_eq!(task_of(&s, &b_task).unwrap()["phase"], "waiting");
    assert_eq!(transport.count(), 1, "queued task must not bypass cap");
    // Cancel the queued task: it must never be sent.
    let cancelled = ok("cancel", None, json!({"task_id": b_task}));
    assert_eq!(cancelled["count"], 1);
    assert_eq!(wait_terminal(&b_task)["phase"], "cancelled");
    gate.set(true);
    assert_eq!(wait_terminal(&first_task_id)["phase"], "done");
    sleep_ms(30);
    assert_eq!(
        transport.count(),
        1,
        "cancelled queued task was sent after slot freed"
    );
    let s = snapshot();
    assert_eq!(record_of(&s, &a)["phase"], "done");
    assert!(record_of(&s, &b)["digest"].is_null());
    let batch = wait_batch(&batch_id);
    assert_eq!(batch["total"], 1);
    assert_eq!(batch["cancelled"], 1);
    assert_eq!(batch["success"], 0);
    assert_eq!(batch["failed"], 0);
    // Cancel an in-flight request: response is ignored and no content is committed.
    gate.set(false);
    let (c, _) = import_url("C", "http://127.0.0.1:41006/c.yaml", false);
    let c_task = start_update(&c);
    wait_until("third request", || transport.count() == 2);
    let before_cancel = snapshot()["tasks"].as_array().unwrap().len();
    let cancelled = ok("cancel", Some(&c), json!({}));
    assert_eq!(cancelled["cancelled"][0], c_task);
    assert_eq!(wait_terminal(&c_task)["phase"], "cancelled");
    gate.set(true);
    sleep_ms(30);
    let s = snapshot();
    let rc = record_of(&s, &c);
    assert!(rc["digest"].is_null(), "cancelled response was committed");
    assert_eq!(task_of(&s, &c_task).unwrap()["phase"], "cancelled");
    assert_eq!(transport.count(), 2);
    assert_eq!(s["tasks"].as_array().unwrap().len(), before_cancel);
}

// S04 ----------------------------------------------------------------------
type ApplyCall = (String, Option<String>, Option<String>);
#[derive(Default)]
struct RecordingApply {
    calls: Mutex<Vec<ApplyCall>>,
    reject: AtomicBool,
}
impl RecordingApply {
    fn list(&self) -> Vec<ApplyCall> {
        self.calls.lock().unwrap().clone()
    }
}
impl ApplyAdapter for RecordingApply {
    fn apply(&self, id: &str, digest: Option<&str>, previous: Option<&str>) -> Result<(), String> {
        self.calls.lock().unwrap().push((
            id.to_string(),
            digest.map(str::to_string),
            previous.map(str::to_string),
        ));
        if self.reject.load(Ordering::SeqCst) {
            Err("simulated apply rejection".into())
        } else {
            Ok(())
        }
    }
}
fn pv(yaml: &str) -> String {
    core::preview(yaml, None, false).digest
}

fn gated_queue(
    gate: Arc<Gate>,
    items: Vec<Result<HttpResponse, TransferError>>,
) -> (Arc<FakeTransport>, Queued) {
    let q: Queued = Arc::new(Mutex::new(VecDeque::from(items)));
    let q2 = q.clone();
    let transport = fake(move |_, _| {
        gate.wait();
        q2.lock()
            .unwrap()
            .pop_front()
            .unwrap_or(Err(TransferError::Timeout))
    });
    (transport, q)
}

#[test]
fn s04_apply_validation_and_non_active_updates_are_transactional() {
    let _g = guard();
    let tmp = tempfile::tempdir().unwrap();
    let clock = MockClock::new(1_700_000_000_000);
    let (transport, q) = queued(vec![Ok(resp(200, &[], yaml_seed(1).into_bytes()))]);
    init_at(tmp.path(), transport.clone(), clock.clone());
    let rec = Arc::new(RecordingApply::default());
    set_apply_adapter(rec.clone());
    let (r1, t) = import_url("R1", "http://127.0.0.1:41007/r1.yaml", true);
    assert_eq!(wait_terminal(&t.unwrap())["phase"], "done");
    let d1 = pv(&yaml_seed(1));
    assert_eq!(record_of(&snapshot(), &r1)["digest"], d1);
    assert!(
        rec.list().is_empty(),
        "import must not apply an inactive profile"
    );
    ok("activate", Some(&r1), json!({}));
    assert_eq!(rec.list(), vec![(r1.clone(), Some(d1.clone()), None)]);
    assert_eq!(snapshot()["active"], r1);
    let d2 = pv(&yaml_seed(2));
    q.lock()
        .unwrap()
        .push_back(Ok(resp(200, &[], yaml_seed(2).into_bytes())));
    let t = start_update(&r1);
    assert_eq!(wait_terminal(&t)["phase"], "done");
    assert_eq!(
        rec.list().last().unwrap(),
        &(r1.clone(), Some(d2.clone()), Some(d1.clone()))
    );
    let s = snapshot();
    assert_eq!(record_of(&s, &r1)["digest"], d2);
    assert_eq!(record_of(&s, &r1)["revision"], 2);
    // Invalid YAML never replaces the committed content and is not applied.
    q.lock().unwrap().push_back(Ok(resp(
        200,
        &[],
        b"mixed-port: [1, 2\nproxies:\n  - bad".to_vec(),
    )));
    let t = start_update(&r1);
    let failed = wait_terminal(&t);
    assert_eq!(failed["phase"], "failed");
    assert!(failed["error"].as_str().is_some_and(|e| !e.is_empty()));
    assert!(
        rec.list().len() == 2,
        "invalid content reached apply: {:?}",
        rec.list()
    );
    let s = snapshot();
    assert_eq!(record_of(&s, &r1)["digest"], d2);
    assert_eq!(record_of(&s, &r1)["revision"], 2);
    assert_eq!(record_of(&s, &r1)["needs_user"], true);
    // Identical content is a successful no-op and does not bump revision or apply.
    q.lock()
        .unwrap()
        .push_back(Ok(resp(200, &[], yaml_seed(2).into_bytes())));
    let t = start_update(&r1);
    assert_eq!(wait_terminal(&t)["phase"], "done");
    assert_eq!(record_of(&snapshot(), &r1)["revision"], 2);
    assert!(rec.list().len() == 2);
    // A non-active record may download new content but is never applied implicitly.
    let d3 = pv(&yaml_seed(3));
    let (r2, nothing) = import_url("R2", "http://127.0.0.1:41007/r2.yaml", false);
    assert!(nothing.is_none());
    q.lock()
        .unwrap()
        .push_back(Ok(resp(200, &[], yaml_seed(3).into_bytes())));
    let t = start_update(&r2);
    assert_eq!(wait_terminal(&t)["phase"], "done");
    assert_eq!(record_of(&snapshot(), &r2)["digest"], d3);
    let d4 = pv(&yaml_seed(4));
    q.lock()
        .unwrap()
        .push_back(Ok(resp(200, &[], yaml_seed(4).into_bytes())));
    let t = start_update(&r2);
    assert_eq!(wait_terminal(&t)["phase"], "done");
    assert_eq!(record_of(&snapshot(), &r2)["digest"], d4);
    assert!(rec.list().len() == 2, "non-active update was applied");
    assert_eq!(snapshot()["active"], r1);
    // Activating R2 passes the previously active digest for rollback-aware apply.
    ok("activate", Some(&r2), json!({}));
    assert_eq!(
        rec.list().last().unwrap(),
        &(r2.clone(), Some(d4.clone()), Some(d2))
    );
    // If app-level apply rejects a new digest, old content and revision stay put.
    rec.reject.store(true, Ordering::SeqCst);
    let d5 = pv(&yaml_seed(5));
    q.lock()
        .unwrap()
        .push_back(Ok(resp(200, &[], yaml_seed(5).into_bytes())));
    let t = start_update(&r2);
    let failed = wait_terminal(&t);
    assert_eq!(failed["phase"], "failed");
    assert_eq!(failed["error"], "apply.failed");
    let s = snapshot();
    assert_eq!(record_of(&s, &r2)["digest"], d4);
    assert_eq!(record_of(&s, &r2)["revision"], 2);
    assert_eq!(s["active"], r2);
    assert_eq!(rec.list().len(), 4);
    rec.reject.store(false, Ordering::SeqCst);
    q.lock()
        .unwrap()
        .push_back(Ok(resp(200, &[], yaml_seed(5).into_bytes())));
    let t = start_update(&r2);
    assert_eq!(wait_terminal(&t)["phase"], "done");
    let s = snapshot();
    assert_eq!(record_of(&s, &r2)["digest"], d5);
    assert_eq!(record_of(&s, &r2)["revision"], 3);
    assert_eq!(rec.list().len(), 5);
    assert_eq!(rec.list().last().unwrap(), &(r2, Some(d5), Some(d4)));
}

#[test]
fn s04_persistence_failures_never_overwrite_committed_content() {
    let _g = guard();
    let tmp = tempfile::tempdir().unwrap();
    let clock = MockClock::new(1_700_000_000_000);
    let gate = Gate::new();
    let (transport, q) = gated_queue(
        gate.clone(),
        vec![Ok(resp(200, &[], yaml_seed(1).into_bytes()))],
    );
    init_at(tmp.path(), transport.clone(), clock.clone());
    let (id, t) = import_url("Persist", "http://127.0.0.1:41008/p.yaml", true);
    assert_eq!(wait_terminal(&t.unwrap())["phase"], "done");
    let d1 = pv(&yaml_seed(1));
    let d2 = pv(&yaml_seed(2));
    // Blob write failure: retried with the same capped backoff, then terminal.
    FAIL_BLOB_WRITE.store(true, Ordering::SeqCst);
    for _ in 0..3 {
        q.lock()
            .unwrap()
            .push_back(Ok(resp(200, &[], yaml_seed(2).into_bytes())));
    }
    let t = start_update(&id);
    let failed = wait_terminal(&t);
    assert_eq!(failed["phase"], "failed");
    assert_eq!(failed["error"], "persist.failed");
    assert_eq!(clock.slept(), vec![200, 400]);
    let s = snapshot();
    assert_eq!(record_of(&s, &id)["digest"], d1);
    assert_eq!(record_of(&s, &id)["revision"], 1);
    FAIL_BLOB_WRITE.store(false, Ordering::SeqCst);
    q.lock()
        .unwrap()
        .push_back(Ok(resp(200, &[], yaml_seed(2).into_bytes())));
    let t = start_update(&id);
    assert_eq!(wait_terminal(&t)["phase"], "done");
    assert_eq!(record_of(&snapshot(), &id)["digest"], d2);
    // State-file failure after a successful download must not change the snapshot.
    gate.set(false);
    q.lock()
        .unwrap()
        .push_back(Ok(resp(200, &[], yaml_seed(3).into_bytes())));
    let t = start_update(&id);
    let before_gate = transport.count();
    wait_until("third request on the gate", || {
        transport.count() == before_gate + 1
    });
    FAIL_STATE_WRITE.store(true, Ordering::SeqCst);
    gate.set(true);
    let failed = wait_terminal(&t);
    assert_eq!(failed["phase"], "failed");
    assert_eq!(failed["error"], "persist.failed");
    let s = snapshot();
    assert_eq!(record_of(&s, &id)["digest"], d2);
    assert_eq!(record_of(&s, &id)["revision"], 2);
    let state_path = tmp.path().join("feature-profiles").join("state.json");
    let persisted: Value = serde_json::from_str(&fs::read_to_string(&state_path).unwrap()).unwrap();
    let prec = persisted["records"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == id.as_str())
        .unwrap();
    assert_eq!(prec["current_digest"], d2);
    assert_eq!(prec["revision"], 2);
    // Restart reloads the last committed content, not the uncommitted download.
    init_at(tmp.path(), transport.clone(), clock.clone());
    let s = snapshot();
    assert_eq!(record_of(&s, &id)["digest"], d2);
    assert_eq!(record_of(&s, &id)["revision"], 2);
    let detail = &s["detail"];
    assert_eq!(detail["id"], id);
    assert!(detail["raw_text"].as_str().unwrap().contains("Node 2"));
    assert!(!detail["raw_text"].as_str().unwrap().contains("Node 3"));
}

#[test]
fn s04_active_delete_requires_replacement_and_failure_compensates_apply() {
    let _g = guard();
    let tmp = tempfile::tempdir().unwrap();
    let clock = MockClock::new(1_700_000_000_000);
    let (transport, _q) = queued(Vec::new());
    init_at(tmp.path(), transport, clock.clone());
    let a = import_local("DeleteA", &yaml_seed(11));
    let b = import_local("DeleteB", &yaml_seed(12));
    let (da, db) = (pv(&yaml_seed(11)), pv(&yaml_seed(12)));
    let rec = Arc::new(RecordingApply::default());
    set_apply_adapter(rec.clone());
    ok("activate", Some(&a), json!({}));
    assert_eq!(rec.list(), vec![(a.clone(), Some(da.clone()), None)]);
    let no_choice = call("delete", Some(&a), json!({}));
    assert!(!no_choice.ok);
    assert_eq!(no_choice.diagnostics[0].code, "delete.choose_replacement");
    assert_eq!(snapshot()["active"], a);
    rec.reject.store(true, Ordering::SeqCst);
    let rejected = call("delete", Some(&a), json!({"replacement": b}));
    assert!(!rejected.ok);
    assert_eq!(rejected.diagnostics[0].code, "apply.failed");
    assert_eq!(snapshot()["records"].as_array().unwrap().len(), 2);
    assert_eq!(snapshot()["active"], a);
    rec.reject.store(false, Ordering::SeqCst);
    let removed = ok("delete", Some(&a), json!({"replacement": b}));
    assert_eq!(removed["was_active"], true);
    assert_eq!(removed["active"], b);
    let s = snapshot();
    assert_eq!(s["records"].as_array().unwrap().len(), 1);
    assert_eq!(s["active"], b);
    assert_eq!(
        rec.list().last().unwrap(),
        &(b.clone(), Some(db.clone()), Some(da.clone()))
    );
    // A failed commit after a successful apply must compensate the apply call.
    let calls_before = rec.list().len();
    FAIL_STATE_WRITE.store(true, Ordering::SeqCst);
    let failed = call("delete", Some(&b), json!({"replacement": null}));
    assert!(!failed.ok);
    assert_eq!(failed.diagnostics[0].code, "persist.failed");
    let s = snapshot();
    assert_eq!(s["records"].as_array().unwrap().len(), 1);
    assert_eq!(s["active"], b);
    let calls = rec.list();
    assert_eq!(calls.len(), calls_before + 2);
    assert_eq!(
        calls[calls.len() - 2],
        ("".to_string(), None, Some(db.clone()))
    );
    assert_eq!(calls[calls.len() - 1], (b.clone(), Some(db.clone()), None));
    FAIL_STATE_WRITE.store(false, Ordering::SeqCst);
    // State on disk never observed the failed delete.
    init_at(
        tmp.path(),
        fake(|_, _| Err(TransferError::Unavailable)),
        clock,
    );
    let s = snapshot();
    assert_eq!(s["active"], b);
    assert_eq!(s["records"].as_array().unwrap().len(), 1);
    set_apply_adapter(rec.clone());
    // Deleting the last active record explicitly with replacement:null clears active.
    let removed = ok("delete", Some(&b), json!({"replacement": null}));
    assert_eq!(removed["active"], Value::Null);
    let s = snapshot();
    assert!(s["records"].as_array().unwrap().is_empty());
    assert!(s["active"].is_null());
    assert!(s["detail"].is_null());
    assert_eq!(
        rec.list().last().unwrap(),
        &("".to_string(), None, Some(db))
    );
}

// S05 ----------------------------------------------------------------------
fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        out.push(TABLE[(b0 >> 2) as usize] as char);
        out.push(TABLE[(((b0 & 3) << 4) | (b1 >> 4)) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[(((b1 & 15) << 2) | (b2 >> 6)) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(b2 & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}

#[test]
fn s05_four_sources_normalization_names_copy_and_invalid_inputs() {
    let _g = guard();
    let tmp = tempfile::tempdir().unwrap();
    let clock = MockClock::new(1_700_100_000_000);
    let transport = fake(|_, _| {
        Ok(resp(
            200,
            &[("ETag", "\"s05-remote\"")],
            yaml_v1().into_bytes(),
        ))
    });
    init_at(tmp.path(), transport.clone(), clock.clone());

    // BOM + CRLF are normalized before hashing and never leak into the canonical text.
    let bom_crlf = format!("\u{feff}{}", local_yaml().replace('\n', "\r\n"));
    let v = ok(
        "import",
        None,
        json!({"source":"content","name":"BOM 配置","content":bom_crlf}),
    );
    let bom_id = v["id"].as_str().unwrap().to_string();
    select(&bom_id);
    let s = snapshot();
    assert_eq!(s["detail"]["origin"], "manual");
    assert_eq!(s["detail"]["raw_text"], local_yaml());
    assert!(!s["detail"]["raw_text"].as_str().unwrap().contains('\r'));
    assert_eq!(s["detail"]["preview"]["digest"], pv(&local_yaml()));

    // 128-character Chinese names are accepted; 129 characters are rejected with a stable code.
    let long_name = "订阅".repeat(64);
    assert_eq!(long_name.chars().count(), 128);
    let long_id = import_local(&long_name, &yaml_seed(31));
    assert_eq!(record_of(&snapshot(), &long_id)["name"], long_name);
    let too_long = "长".repeat(129);
    let rejected = call(
        "import",
        None,
        json!({"source":"content","name":too_long,"content":local_yaml()}),
    );
    assert!(!rejected.ok);
    assert_eq!(rejected.diagnostics[0].code, "import.name");

    // Equal display names may point at different subscriptions; links stay hidden until revealed.
    let (a, task) = import_url("同名不同链接", "http://127.0.0.1:42001/a.yaml", false);
    assert!(task.is_none());
    let (b, _) = import_url("同名不同链接", "http://127.0.0.1:42002/b.yaml", false);
    assert_ne!(a, b);
    assert_eq!(record_of(&snapshot(), &a)["name"], "同名不同链接");
    assert_eq!(record_of(&snapshot(), &b)["name"], "同名不同链接");
    select(&a);
    ok("reveal", Some(&a), json!({"field":"link"}));
    assert_eq!(
        snapshot()["detail"]["link"],
        "http://127.0.0.1:42001/a.yaml"
    );
    select(&b);
    assert!(
        snapshot()["detail"]
            .get("link")
            .map(|v| v.is_null())
            .unwrap_or(true)
    );
    assert!(!snapshot_text().contains("42001"));
    ok("reveal", Some(&b), json!({"field":"link"}));
    assert_eq!(
        snapshot()["detail"]["link"],
        "http://127.0.0.1:42002/b.yaml"
    );

    // Base64 is classified as local content and produces the same normalized preview.
    let encoded = base64_encode(local_yaml().as_bytes());
    let v = ok(
        "import",
        None,
        json!({"source":"base64","name":"Base64 配置","content":encoded}),
    );
    let b64_id = v["id"].as_str().unwrap().to_string();
    select(&b64_id);
    let s = snapshot();
    assert_eq!(s["detail"]["origin"], "local");
    assert_eq!(s["detail"]["raw_text"], local_yaml());
    assert_eq!(s["detail"]["preview"]["digest"], pv(&local_yaml()));

    // A share-link list is converted by the existing 02->03 link adapter and stored locally.
    let share = "trojan://share-pass@tj.example:443?sni=s.example#Share Node";
    let converted =
        crate::subscriptions::links::convert(share).expect("share link fixture converts");
    let v = ok(
        "import",
        None,
        json!({"source":"share","name":"分享链接","content":share}),
    );
    let share_id = v["id"].as_str().unwrap().to_string();
    select(&share_id);
    let s = snapshot();
    assert_eq!(s["detail"]["origin"], "local");
    assert_eq!(s["detail"]["preview"]["valid"], true);
    assert_eq!(s["detail"]["preview"]["digest"], pv(&converted));
    assert_eq!(s["detail"]["preview"]["rule_count"], 1);

    // Invalid inputs are structured errors, never accepted placeholder records.
    let before = snapshot()["records"].as_array().unwrap().len();
    let bad = call(
        "import",
        None,
        json!({"source":"url","name":"bad","url":"ftp://127.0.0.1/x"}),
    );
    assert!(!bad.ok);
    assert_eq!(bad.diagnostics[0].code, "import.url");
    let bad = call(
        "import",
        None,
        json!({"source":"base64","name":"bad","content":"%%%not-base64"}),
    );
    assert!(!bad.ok);
    assert_eq!(bad.diagnostics[0].code, "input.base64");
    let bad = call(
        "import",
        None,
        json!({"source":"share","name":"bad","content":"not a share link"}),
    );
    assert!(!bad.ok);
    assert_eq!(bad.diagnostics[0].code, "input.share");
    let bad = call(
        "import",
        None,
        json!({"source":"content","name":"bad","content":"proxies:\n  - name: [unterminated\n"}),
    );
    assert!(!bad.ok);
    assert_eq!(bad.diagnostics[0].code, "yaml.syntax");
    assert!(
        bad.diagnostics
            .iter()
            .any(|d| d.severity == Severity::Blocking)
    );
    assert_eq!(snapshot()["records"].as_array().unwrap().len(), before);

    // A remote profile is read-only; copying creates an independent local profile with the same content.
    let (rid, task_id) = import_url("远端只读", "http://127.0.0.1:42003/remote.yaml", true);
    let task_id = task_id.expect("fetch task");
    assert_eq!(wait_terminal(&task_id)["phase"], "done");
    let read_only = call("edit_open", Some(&rid), json!({}));
    assert!(!read_only.ok);
    assert_eq!(read_only.diagnostics[0].code, "edit.remote_readonly");
    let remote_digest = record_of(&snapshot(), &rid)["digest"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(remote_digest, pv(&yaml_v1()));
    let copied = ok("copy_local", Some(&rid), json!({"name":"独立本地副本"}));
    let cid = copied["id"].as_str().unwrap().to_string();
    assert_ne!(cid, rid);
    select(&cid);
    let s = snapshot();
    assert_eq!(s["detail"]["origin"], "local");
    assert_eq!(s["detail"]["has_link"], false);
    assert_eq!(s["detail"]["preview"]["digest"], remote_digest);
    assert_eq!(record_of(&s, &rid)["origin"], "remote");
    assert_eq!(record_of(&s, &cid)["revision"], 1);

    // Sensitive text stays masked by default; editing requires an explicit reveal and
    // writing a mask placeholder back is rejected before it can overwrite the secret.
    let locked = call("edit_open", Some(&cid), json!({}));
    assert!(!locked.ok);
    assert_eq!(locked.diagnostics[0].code, "edit.locked");
    ok("reveal", Some(&cid), json!({"field":"text"}));
    assert!(
        snapshot()["detail"]["raw_text"]
            .as_str()
            .unwrap()
            .contains("TOPSECRET_PASSWORD_123")
    );
    let opened = ok("edit_open", Some(&cid), json!({}));
    let opened_text = opened["draft"]["text"].as_str().unwrap().to_string();
    assert!(opened_text.contains("TOPSECRET_PASSWORD_123"));
    let placeholder = opened_text.replace("TOPSECRET_PASSWORD_123", "<redacted>");
    let bad = call("edit_update", Some(&cid), json!({"text":placeholder}));
    assert!(!bad.ok);
    assert_eq!(bad.diagnostics[0].code, "edit.masked_placeholder");
    assert_eq!(record_of(&snapshot(), &cid)["digest"], remote_digest);
}

#[test]
fn s05_editor_undo_redo_conflict_cancel_save_locate_and_restart() {
    let _g = guard();
    let tmp = tempfile::tempdir().unwrap();
    let clock = MockClock::new(1_700_200_000_000);
    let transport = fake(|_, _| Ok(resp(200, &[], yaml_v1().into_bytes())));
    init_at(tmp.path(), transport.clone(), clock.clone());
    let id = import_local("可编辑配置", &local_yaml());
    select(&id);

    let opened = ok("edit_open", Some(&id), json!({}));
    assert_eq!(opened["draft"]["base_revision"], 1);
    assert_eq!(opened["draft"]["dirty"], false);
    let text1 = format!("{}# annotated\n", local_yaml());
    let up1 = ok("edit_update", Some(&id), json!({"text":text1}));
    assert_eq!(up1["valid"], true);
    assert_eq!(up1["draft"]["dirty"], true);
    assert_eq!(up1["draft"]["can_undo"], true);
    let text2 = local_yaml().replace("mixed-port: 7890", "mixed-port: 7891");
    let up2 = ok("edit_update", Some(&id), json!({"text":text2}));
    assert_eq!(up2["draft"]["undo_count"], 2);
    let undo = ok("edit_undo", Some(&id), json!({}));
    assert_eq!(undo["draft"]["text"], text1);
    assert_eq!(undo["draft"]["can_redo"], true);
    let redo = ok("edit_redo", Some(&id), json!({}));
    assert_eq!(redo["draft"]["text"], text2);

    // A stale envelope revision is rejected without touching the draft text.
    let env = RequestEnvelope::new("s05-conflict", Some(id.clone()), 999);
    let mut stale = FeatureCommand::new(
        "profiles",
        "edit_update",
        env,
        json!({"text": "mixed-port: 1\n"}),
    );
    stale.payload = json!({"text": "mixed-port: 1\n"});
    let stale_reply = handle(stale);
    assert!(!stale_reply.ok);
    assert_eq!(stale_reply.diagnostics[0].code, "draft.conflict");
    assert_eq!(snapshot()["detail"]["draft"]["text"], text2);

    // Discard leaves the committed raw content and digest untouched.
    let disc = ok("edit_discard", Some(&id), json!({}));
    assert_eq!(disc["closed"], true);
    assert!(snapshot()["detail"].get("draft").is_none());
    assert_eq!(snapshot()["detail"]["raw_text"], local_yaml());
    assert_eq!(record_of(&snapshot(), &id)["digest"], pv(&local_yaml()));

    // Invalid YAML keeps the draft and exposes a structured line for the editor's locate action.
    ok("edit_open", Some(&id), json!({}));
    let bad_yaml = format!("{}{}", local_yaml(), "  - name: [unterminated\n");
    let invalid = ok("edit_update", Some(&id), json!({"text":bad_yaml}));
    assert_eq!(invalid["valid"], false);
    let diag = invalid["draft"]["preview"]["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["code"] == "yaml.syntax")
        .expect("syntax diagnostic");
    assert!(diag["syntax_line"].as_u64().unwrap() >= 1);
    assert_eq!(
        snapshot()["detail"]["draft"]["preview"]["syntax_line"],
        diag["syntax_line"]
    );
    let save_bad = call("edit_save", Some(&id), json!({}));
    assert!(!save_bad.ok);
    assert_eq!(save_bad.diagnostics[0].code, "yaml.syntax");
    assert_eq!(snapshot()["detail"]["draft"]["text"], bad_yaml);
    assert_eq!(record_of(&snapshot(), &id)["revision"], 1);

    let text3 = local_yaml().replace("mixed-port: 7890", "mixed-port: 7899");
    let valid = ok("edit_update", Some(&id), json!({"text":text3}));
    assert_eq!(valid["valid"], true);
    let saved = ok("edit_save", Some(&id), json!({}));
    assert_eq!(saved["saved"], true);
    assert_eq!(saved["revision"], 2);
    let expected = pv(&text3);
    let s = snapshot();
    assert!(s["detail"].get("draft").is_none());
    assert_eq!(s["detail"]["raw_text"], text3);
    assert_eq!(record_of(&s, &id)["digest"], expected);
    assert_eq!(record_of(&s, &id)["revision"], 2);

    // Restart recovers the saved raw revision; raw digest matches the saved bytes.
    super::init_for_test(
        tmp.path(),
        fake(|_, _| Ok(resp(200, &[], Vec::new()))),
        clock.clone(),
    );
    set_apply_adapter(Arc::new(AcceptApply));
    let s = snapshot();
    assert_eq!(record_of(&s, &id)["digest"], expected);
    assert_eq!(record_of(&s, &id)["revision"], 2);
    select(&id);
    assert_eq!(snapshot()["detail"]["raw_text"], text3);
    assert_eq!(
        snapshot()["detail"]["raw_digest"],
        core::sha256_hex(text3.as_bytes())
    );
}

// S06 ----------------------------------------------------------------------
#[test]
fn s06_large_config_four_views_and_incremental_chinese_edits() {
    let _g = guard();
    let tmp = tempfile::tempdir().unwrap();
    let clock = MockClock::new(1_700_000_000_000);
    init_at(
        tmp.path(),
        fake(|_, _| Err(TransferError::Timeout)),
        clock.clone(),
    );
    let mut big = String::from(
        "mixed-port: 7890\nproxies:\n  - name: 大型节点\n    type: ss\n    server: a.example\n    port: 443\n    cipher: aes-128-gcm\nrules:\n",
    );
    for i in 0..10_000 {
        big.push_str(&format!("  - DOMAIN-SUFFIX,site{i}.example,DIRECT\n"));
    }
    let started = std::time::Instant::now();
    let id = import_local("大型 配置（一万条规则）", &big);
    select(&id);
    let s = snapshot();
    assert_eq!(s["detail"]["preview"]["rule_count"], 10_000);
    assert_eq!(s["detail"]["preview"]["valid"], true);
    let preview = &s["detail"]["preview"];
    for key in ["enhanced_yaml", "final_yaml", "diff"] {
        assert!(
            preview[key].as_str().unwrap().len() > 1000,
            "view {key} is unexpectedly empty"
        );
    }
    assert!(
        preview["enhanced_yaml"]
            .as_str()
            .unwrap()
            .contains("mode: rule")
    );
    assert!(preview["diff"].as_str().unwrap().starts_with("--- raw"));
    assert!(
        s["detail"]["raw_text"]
            .as_str()
            .unwrap()
            .contains("site9999.example")
    );
    assert!(
        preview["final_yaml"]
            .as_str()
            .unwrap()
            .contains("site9999.example")
    );
    let import_elapsed = started.elapsed();
    assert!(
        import_elapsed.as_secs() < 60,
        "large import took too long: {:?}",
        import_elapsed
    );

    // Editing a large document is incremental: the draft revision survives a sequence of
    // continuous Chinese input updates and undo/discard never mutates the saved raw bytes.
    let open_started = std::time::Instant::now();
    ok("edit_open", Some(&id), json!({}));
    let mut draft = big.clone();
    for i in 0..6u32 {
        draft.push_str(&format!("# 中文输入：第{i}轮，节点甲、节点乙、节点丙\r\n"));
        let v = ok("edit_update", Some(&id), json!({"text": draft}));
        assert_eq!(
            v["valid"], true,
            "round {i} diagnostics: {}",
            v["draft"]["preview"]["diagnostics"]
        );
        assert_eq!(v["draft"]["dirty"], true);
    }
    let edit_elapsed = open_started.elapsed();
    let s = snapshot();
    assert_eq!(s["detail"]["preview"]["rule_count"], 10_000);
    assert!(
        !s["detail"]["raw_text"]
            .as_str()
            .unwrap()
            .contains("TOPSECRET")
    );
    assert!(
        s["detail"]["draft"]["text"]
            .as_str()
            .unwrap()
            .contains("第5轮")
    );
    assert!(s["detail"]["draft"]["can_undo"] == true);
    let undo = ok("edit_undo", Some(&id), json!({}));
    assert!(!undo["draft"]["text"].as_str().unwrap().contains("第5轮"));
    let redo = ok("edit_redo", Some(&id), json!({}));
    assert!(redo["draft"]["text"].as_str().unwrap().contains("第5轮"));
    let closed = ok("edit_discard", Some(&id), json!({}));
    assert_eq!(closed["closed"], true);
    let s = snapshot();
    assert_eq!(s["detail"]["raw_text"], big);
    assert_eq!(s["detail"]["preview"]["rule_count"], 10_000);
    assert_eq!(record_of(&s, &id)["revision"], 1);
    eprintln!(
        "s06 timings: import+preview={:?}, six draft updates={:?}",
        import_elapsed, edit_elapsed
    );
}

#[test]
fn s06_cancel_delete_and_restart_clean_temporary_files() {
    let _g = guard();
    let tmp = tempfile::tempdir().unwrap();
    let clock = MockClock::new(1_700_000_000_000);
    let gate = Gate::new();
    gate.set(false);
    let g = gate.clone();
    let transport = fake(move |_, _| {
        g.wait();
        Ok(resp(200, &[], yaml_seed(9).into_bytes()))
    });
    init_at(tmp.path(), transport.clone(), clock.clone());
    let dir = tmp.path().join("feature-profiles");
    // A leftover partial left by a crashed previous process is removed at startup.
    fs::create_dir_all(dir.join("tmp")).unwrap();
    fs::write(dir.join("tmp/leftover.part"), b"incomplete").unwrap();
    super::init_for_test(tmp.path(), transport.clone(), clock.clone());
    set_apply_adapter(Arc::new(AcceptApply));
    assert_eq!(fs::read_dir(dir.join("tmp")).unwrap().count(), 0);

    // Cancelling a running download leaves no temporary artifact or active record-task slot.
    let (id, _) = import_url("Cancel-clean", "http://127.0.0.1:41006/cancel.yaml", false);
    let tid = start_update(&id);
    wait_until("download reached transport", || transport.count() == 1);
    ok("cancel", Some(&id), json!({}));
    assert_eq!(wait_terminal(&tid)["phase"], "cancelled");
    let s = snapshot();
    assert_eq!(record_of(&s, &id)["has_active_task"], false);
    assert_eq!(record_of(&s, &id)["digest"], Value::Null);
    assert_eq!(fs::read_dir(dir.join("tmp")).unwrap().count(), 0);
    gate.set(true);
    sleep_ms(20);
    assert_eq!(
        record_of(&snapshot(), &id)["digest"],
        Value::Null,
        "cancelled worker committed content"
    );

    // A local draft and its blobs disappear with an explicit delete.
    let local = import_local("待删配置", &local_yaml());
    select(&local);
    ok("edit_open", Some(&local), json!({}));
    ok(
        "edit_update",
        Some(&local),
        json!({"text": format!("{}\n# 未保存\n", local_yaml())}),
    );
    assert!(dir.join("blobs").join(&local).exists());
    let deleted = ok("delete", Some(&local), json!({"replacement": null}));
    assert_eq!(deleted["id"], local.as_str());
    assert!(
        !dir.join("blobs").join(&local).exists(),
        "deleted blobs were left behind"
    );
    assert_eq!(fs::read_dir(dir.join("tmp")).unwrap().count(), 0);
    assert!(snapshot()["detail"].get("draft").is_none());
    // State survives restart without the deleted record or any leftover draft content.
    super::init_for_test(tmp.path(), transport.clone(), clock.clone());
    set_apply_adapter(Arc::new(AcceptApply));
    let s = snapshot();
    assert!(
        s["records"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["id"] != local.as_str())
    );
    assert!(!serde_json::to_string(&s).unwrap().contains("未保存"));
    assert_eq!(fs::read_dir(dir.join("tmp")).unwrap().count(), 0);
}

// S07 ----------------------------------------------------------------------
#[test]
fn s07_override_rebuild_changes_final_digest_but_keeps_raw_cache_and_304() {
    let _g = guard();
    let tmp = tempfile::tempdir().unwrap();
    let clock = MockClock::new(1_700_000_000_000);
    let (transport, q) = queued(vec![Ok(resp(
        200,
        &[("ETag", "\"v1\"")],
        yaml_v1().into_bytes(),
    ))]);
    init_at(tmp.path(), transport.clone(), clock.clone());
    let (id, task) = import_url("Override target", "http://127.0.0.1:41007/o.yaml", true);
    assert_eq!(wait_terminal(task.as_ref().unwrap())["phase"], "done");
    select(&id);
    let before = snapshot();
    let raw_before = before["detail"]["raw_text"].clone();
    let raw_digest_before = before["detail"]["raw_digest"].clone();
    let d0 = record_of(&before, &id)["digest"]
        .as_str()
        .unwrap()
        .to_string();
    let rev0 = record_of(&before, &id)["revision"].as_u64().unwrap();
    let cached_raw_before = {
        lock_runtime()
            .state
            .record(&id)
            .unwrap()
            .cache
            .raw_digest
            .clone()
    };
    assert_eq!(cached_raw_before.as_deref(), raw_digest_before.as_str());

    // Invalid overlays do not change persisted settings or cached records.
    let bad = call(
        "set_global_settings",
        None,
        json!({"override_yaml": "rules: [unterminated"}),
    );
    assert!(!bad.ok);
    assert!(
        bad.diagnostics.iter().any(|d| d.code == "override.syntax"),
        "invalid overlay was not diagnosed: {:?}",
        bad.diagnostics.iter().map(|d| &d.code).collect::<Vec<_>>()
    );
    assert!(
        bad.diagnostics
            .iter()
            .any(|d| d.severity == crate::features::common::Severity::Blocking)
    );
    assert_eq!(snapshot()["settings"]["has_override"], false);

    let overlay = "rules:\n  - MATCH,REJECT\n";
    let applied = ok(
        "set_global_settings",
        None,
        json!({"override_yaml": overlay}),
    );
    assert_eq!(applied["rebuilt"], 1);
    let s = snapshot();
    let rec = record_of(&s, &id);
    let d1 = rec["digest"].as_str().unwrap().to_string();
    assert_ne!(d1, d0, "override must change the final digest");
    assert_eq!(rec["revision"], rev0 + 1);
    assert_eq!(rec["history"].as_array().unwrap().len(), 2);
    assert_eq!(
        s["detail"]["raw_digest"], raw_digest_before,
        "raw document changed by overlay"
    );
    assert_eq!(s["detail"]["raw_text"], raw_before);
    assert!(
        s["detail"]["preview"]["final_yaml"]
            .as_str()
            .unwrap()
            .contains("MATCH,REJECT")
    );
    assert!(
        s["detail"]["preview"]["enhanced_yaml"]
            .as_str()
            .unwrap()
            .contains("proxies:")
    );
    let state = lock_runtime();
    let r = state.state.record(&id).unwrap();
    assert_eq!(
        r.cache.etag.as_deref(),
        Some("\"v1\""),
        "validators must survive overlay rebuild"
    );
    assert_eq!(r.cache.raw_digest, cached_raw_before);
    drop(state);

    // A conditional 304 after the overlay rebuild is still about the unchanged raw resource.
    q.lock().unwrap().push_back(Ok(resp(304, &[], Vec::new())));
    let tid = start_update(&id);
    assert_eq!(wait_terminal(&tid)["phase"], "done");
    let s = snapshot();
    let rec = record_of(&s, &id);
    assert_eq!(rec["digest"], d1.as_str());
    assert_eq!(rec["revision"], rev0 + 1);
    assert_eq!(s["detail"]["raw_digest"], raw_digest_before);
    assert_eq!(transport.count(), 2);

    // Clearing overlay rebuilds the original final digest as a new local revision.
    let cleared = ok("set_global_settings", None, json!({"override_yaml": null}));
    assert_eq!(cleared["rebuilt"], 1);
    let s = snapshot();
    assert_eq!(record_of(&s, &id)["digest"], d0.as_str());
    assert_eq!(record_of(&s, &id)["revision"], rev0 + 2);
    assert_eq!(s["detail"]["raw_digest"], raw_digest_before);
    assert_eq!(s["settings"]["has_override"], false);
}

#[test]
fn s07_override_rebuild_applies_active_record_and_restores_on_rejection() {
    let _g = guard();
    let tmp = tempfile::tempdir().unwrap();
    let clock = MockClock::new(1_700_050_000_000);
    let transport = fake(|_, _| Ok(resp(200, &[], yaml_v1().into_bytes())));
    init_at(tmp.path(), transport.clone(), clock.clone());
    let rec = Arc::new(RecordingApply::default());
    set_apply_adapter(rec.clone());
    let (id, task) = import_url(
        "Active override target",
        "http://127.0.0.1:41009/active.yaml",
        true,
    );
    assert_eq!(wait_terminal(task.as_ref().unwrap())["phase"], "done");
    select(&id);
    ok("activate", Some(&id), json!({}));
    let before = snapshot();
    let d0 = record_of(&before, &id)["digest"]
        .as_str()
        .unwrap()
        .to_string();
    let rev0 = record_of(&before, &id)["revision"].as_u64().unwrap();
    let overlay = "rules:\n  - MATCH,REJECT\n";
    let d1 = core::preview(&yaml_v1(), Some(overlay), false).digest;
    assert_ne!(d1, d0);
    assert_eq!(rec.list().len(), 1);

    // A host rejection of the rebuilt active final restores the prior digest,
    // revision, settings and active selection; no half-applied state is saved.
    rec.reject.store(true, Ordering::SeqCst);
    let rejected = call(
        "set_global_settings",
        None,
        json!({"override_yaml": overlay}),
    );
    assert!(!rejected.ok);
    assert_eq!(rejected.diagnostics[0].code, "apply.failed");
    assert_eq!(
        rec.list().last().unwrap(),
        &(id.clone(), Some(d1.clone()), Some(d0.clone()))
    );
    let rolled_back = snapshot();
    assert_eq!(record_of(&rolled_back, &id)["digest"], d0.as_str());
    assert_eq!(record_of(&rolled_back, &id)["revision"], rev0);
    assert_eq!(rolled_back["settings"]["has_override"], false);
    assert_eq!(rolled_back["active"], id.as_str());
    assert_eq!(
        lock_runtime()
            .state
            .record(&id)
            .unwrap()
            .current_digest
            .as_deref(),
        Some(d0.as_str())
    );

    rec.reject.store(false, Ordering::SeqCst);
    let applied = ok(
        "set_global_settings",
        None,
        json!({"override_yaml": overlay}),
    );
    assert_eq!(applied["rebuilt"], 1);
    let s = snapshot();
    assert_eq!(record_of(&s, &id)["digest"], d1.as_str());
    assert_eq!(record_of(&s, &id)["revision"], rev0 + 1);
    assert_eq!(s["settings"]["has_override"], true);
    assert_eq!(
        rec.list().last().unwrap(),
        &(id.clone(), Some(d1.clone()), Some(d0.clone()))
    );

    // Clearing the overlay also re-applies the restored final to the host.
    let cleared = ok("set_global_settings", None, json!({"override_yaml": null}));
    assert_eq!(cleared["rebuilt"], 1);
    let s = snapshot();
    assert_eq!(record_of(&s, &id)["digest"], d0.as_str());
    assert_eq!(record_of(&s, &id)["revision"], rev0 + 2);
    assert_eq!(
        rec.list().last().unwrap(),
        &(id.clone(), Some(d0.clone()), Some(d1.clone()))
    );
}

#[test]
fn s07_migration_locked_link_and_snapshot_never_autoupdate() {
    let _g = guard();
    let tmp = tempfile::tempdir().unwrap();
    let clock = MockClock::new(1_700_000_000_000);
    let transport = fake(|_, _| Ok(resp(200, &[], local_yaml().into_bytes())));
    init_at(tmp.path(), transport.clone(), clock.clone());
    let (source, _) = import_url("Sealed source", "http://127.0.0.1:41008/source.yaml", false);
    let sealed = lock_runtime()
        .state
        .record(&source)
        .unwrap()
        .link
        .clone()
        .expect("sealed link");
    assert!(core::looks_sealed(&sealed), "URL was not sealed at rest");

    let before = snapshot()["records"].as_array().unwrap().len();
    let plaintext = call(
        "import",
        None,
        json!({"source":"migration","name":"拒绝明文","link":"http://127.0.0.1:41008/plain.yaml"}),
    );
    assert!(!plaintext.ok);
    assert_eq!(plaintext.diagnostics[0].code, "link.plaintext_refused");
    assert_eq!(snapshot()["records"].as_array().unwrap().len(), before);

    // Migration accepts its already-sealed protected link and a payload, but never enables schedules.
    let migrated = ok(
        "import",
        None,
        json!({"source":"migration","name":"迁移锁链配置","link":sealed,"content":yaml_v1(),"auto_update":true}),
    );
    let mid = migrated["id"].as_str().unwrap();
    let s = snapshot();
    let rec = record_of(&s, mid);
    assert_eq!(rec["origin"], "migration");
    assert_eq!(rec["link_locked"], true);
    assert_eq!(rec["has_link"], true);
    assert_eq!(rec["auto_update"], false);
    assert_eq!(
        rec["digest"],
        core::preview(&yaml_v1(), None, false).digest.as_str()
    );

    let refused = call(
        "set_link",
        Some(mid),
        json!({"link":"http://127.0.0.1:41008/new.yaml"}),
    );
    assert!(!refused.ok);
    assert_eq!(refused.diagnostics[0].code, "link.plaintext_refused");
    assert_eq!(
        lock_runtime().state.record(mid).unwrap().link.as_deref(),
        Some(sealed.as_str())
    );
    let other = core::seal("http://127.0.0.1:41008/other.yaml").unwrap();
    let locked = call("set_link", Some(mid), json!({"link": other}));
    assert!(!locked.ok);
    assert_eq!(locked.diagnostics[0].code, "link.locked");
    let cleared = call("set_link", Some(mid), json!({"link": null}));
    assert!(!cleared.ok);
    assert_eq!(cleared.diagnostics[0].code, "link.locked");
    assert_eq!(
        lock_runtime().state.record(mid).unwrap().link.as_deref(),
        Some(sealed.as_str())
    );

    // Migration without a link is allowed (the user may author one later) and starts unscheduled.
    let bare = ok(
        "import",
        None,
        json!({"source":"migration","name":"无链接迁移","content":local_yaml()}),
    );
    let bid = bare["id"].as_str().unwrap();
    let s = snapshot();
    assert_eq!(record_of(&s, bid)["has_link"], false);
    assert_eq!(record_of(&s, bid)["link_locked"], false);
    assert_eq!(record_of(&s, bid)["auto_update"], false);

    // Snapshot records are untrusted data: links and auto_update must be ignored.
    let packed = json!({"records":[
        {"name":"快照甲","content":yaml_v1(),"auto_update":true,"link":"http://127.0.0.1:41008/snap.yaml"},
        {"name":"快照乙","raw":local_yaml(),"auto_update":true}
    ]}).to_string();
    let imported = ok(
        "import",
        None,
        json!({"source":"snapshot","name":"快照包","content":packed}),
    );
    assert_eq!(imported["auto_update_disabled"], true);
    let ids = imported["imported"].as_array().unwrap();
    assert_eq!(ids.len(), 2);
    for id in ids {
        let s = snapshot();
        let rec = record_of(&s, id.as_str().unwrap());
        assert_eq!(rec["origin"], "snapshot");
        assert_eq!(rec["auto_update"], false);
        assert_eq!(rec["has_link"], false);
        assert_eq!(rec["next_attempt_at"], Value::Null);
    }
    let count_before = transport.count();
    clock.advance(2_000_000);
    let ticked = ok("tick", None, json!({}));
    assert_eq!(ticked["started"], 0);
    sleep_ms(30);
    assert_eq!(
        transport.count(),
        count_before,
        "snapshot/migration records started network work"
    );
    let invalid = call(
        "import",
        None,
        json!({"source":"snapshot","name":"坏快照","content":"{not-json"}),
    );
    assert!(!invalid.ok);
    assert_eq!(invalid.diagnostics[0].code, "input.snapshot");
}

#[test]
fn s04_production_default_apply_is_unavailable_and_does_not_activate() {
    let _g = guard();
    assert_eq!(apply_failure_code(APPLY_UNAVAILABLE), APPLY_UNAVAILABLE);
    assert_eq!(
        default_apply_adapter().apply("p1", None, None).unwrap_err(),
        APPLY_UNAVAILABLE
    );
    // Runtime::default is the production starting point: it must never accept.
    assert_eq!(
        Runtime::default()
            .apply
            .apply("p1", None, None)
            .unwrap_err(),
        APPLY_UNAVAILABLE
    );

    let tmp = tempfile::tempdir().unwrap();
    let clock = MockClock::new(1_700_000_000_000);
    // Lock in the production adapter for this runtime instead of the test AcceptApply.
    set_apply_adapter(Arc::new(UnavailableApply));
    super::init_for_test(
        tmp.path(),
        fake(|_, _| Err(TransferError::Timeout)),
        clock.clone(),
    );
    let id = import_local("无应用桥接的配置", &local_yaml());
    select(&id);
    let before = snapshot();
    let disk_before = fs::read(state_path(&feature_dir(tmp.path()))).expect("persisted state");
    let digest_before = record_of(&before, &id)["digest"].clone();
    let revision_before = record_of(&before, &id)["revision"].clone();

    let reply = call("activate", Some(&id), json!({}));
    assert!(
        !reply.ok,
        "missing host apply bridge must not report success"
    );
    assert_eq!(reply.diagnostics[0].code, APPLY_UNAVAILABLE);
    assert_eq!(reply.diagnostics[0].message, tr("err.apply.unavailable"));
    assert_eq!(reply.diagnostics[0].message, err_text(APPLY_UNAVAILABLE));
    let after = snapshot();
    assert_eq!(after["active"], Value::Null);
    assert_eq!(record_of(&after, &id)["digest"], digest_before);
    assert_eq!(record_of(&after, &id)["revision"], revision_before);
    assert_eq!(after["active"], before["active"]);
    assert_eq!(
        fs::read(state_path(&feature_dir(tmp.path()))).expect("persisted state"),
        disk_before,
        "a rejected activation must not rewrite persisted state"
    );
    set_apply_adapter(Arc::new(AcceptApply));
}

#[test]
fn s04_active_update_with_unavailable_apply_keeps_prior_digest() {
    let _g = guard();
    let tmp = tempfile::tempdir().unwrap();
    let clock = MockClock::new(1_700_000_000_000);
    let (transport, _q) = queued(vec![
        Ok(resp(200, &[], yaml_v1().into_bytes())),
        Ok(resp(200, &[], local_yaml().into_bytes())),
    ]);
    init_at(tmp.path(), transport.clone(), clock.clone());
    let (id, task) = import_url(
        "更新前生效配置",
        "http://127.0.0.1:40001/unavailable.yaml",
        true,
    );
    assert_eq!(wait_terminal(task.as_ref().unwrap())["phase"], "done");
    select(&id);
    ok("activate", Some(&id), json!({}));
    let d0 = record_of(&snapshot(), &id)["digest"]
        .as_str()
        .unwrap()
        .to_string();
    let d1 = pv(&local_yaml());
    assert_ne!(d0, d1);

    // Simulate the host bridge disappearing: a background update must not mark
    // the new digest done or leave the active config on stale bookkeeping.
    set_apply_adapter(Arc::new(UnavailableApply));
    let tid = start_update(&id);
    let finished = wait_terminal(&tid);
    assert_eq!(finished["phase"], "failed");
    assert_eq!(finished["error"], APPLY_UNAVAILABLE);
    let s = snapshot();
    assert_eq!(record_of(&s, &id)["digest"], d0.as_str());
    assert_eq!(record_of(&s, &id)["revision"], 1);
    assert_eq!(record_of(&s, &id)["phase"], "failed");
    assert_eq!(s["active"], id.as_str());
    assert_eq!(transport.count(), 2);
    assert_eq!(
        lock_runtime()
            .state
            .record(&id)
            .unwrap()
            .current_digest
            .as_deref(),
        Some(d0.as_str())
    );
    set_apply_adapter(Arc::new(AcceptApply));
}

#[test]
fn native_publication_checks_revision_and_blob() {
    let _lock = guard();
    let tmp = tempfile::tempdir().unwrap();
    init_at(
        tmp.path(),
        fake(|_, _| Err(TransferError::Timeout)),
        MockClock::new(1700000000000),
    );
    let id = import_local("fixture", &local_yaml());
    let row = record_of(&snapshot(), &id);
    let mut cmd = FeatureCommand::new(
        "profiles",
        "activate",
        RequestEnvelope::new(
            "publish",
            Some(id.clone()),
            row["revision"].as_u64().unwrap(),
        ),
        json!({"digest":row["digest"]}),
    );
    assert!(publication(&cmd).is_some());
    cmd.envelope.base_revision += 1;
    assert!(publication(&cmd).is_none());
    cmd.envelope.base_revision -= 1;
    fs::write(
        blob_path(
            &feature_dir(tmp.path()),
            &id,
            row["digest"].as_str().unwrap(),
        ),
        "different",
    )
    .unwrap();
    assert!(publication(&cmd).is_none());
}

#[test]
fn host_active_sync_survives_restart_and_rejects_unknown_ids() {
    let _lock = guard();
    let tmp = tempfile::tempdir().unwrap();
    let clock = MockClock::new(1_700_000_000_000);
    let transport = fake(|_, _| Err(TransferError::Timeout));
    init_at(tmp.path(), transport.clone(), clock.clone());
    let id = import_local("桥接生效配置", &local_yaml());

    assert!(sync_host_active(Some("missing")).is_err());
    assert!(snapshot()["active"].is_null());
    sync_host_active(Some(&id)).unwrap();
    assert_eq!(snapshot()["active"], id);
    assert_eq!(record_of(&snapshot(), &id)["digest"], pv(&local_yaml()));

    // A fresh module instance reads the same directory: active must survive.
    super::init_for_test(tmp.path(), transport.clone(), clock.clone());
    set_apply_adapter(Arc::new(AcceptApply));
    assert_eq!(snapshot()["active"], id);
    assert_eq!(record_of(&snapshot(), &id)["digest"], pv(&local_yaml()));

    sync_host_active(None).unwrap();
    assert!(snapshot()["active"].is_null());
    super::init_for_test(tmp.path(), transport, clock);
    set_apply_adapter(Arc::new(AcceptApply));
    assert!(snapshot()["active"].is_null());
}

#[test]
fn host_apply_bridge_receives_committed_digest_and_previous() {
    let _lock = guard();
    let tmp = tempfile::tempdir().unwrap();
    init_at(
        tmp.path(),
        fake(|_, _| Err(TransferError::Timeout)),
        MockClock::new(1_700_000_000_000),
    );
    let id = import_local("桥接应用配置", &local_yaml());
    let calls = Arc::new(Mutex::new(Vec::new()));
    let sink = calls.clone();
    install_apply_bridge(Arc::new(move |profile, digest, previous| {
        sink.lock().unwrap().push((
            profile.to_string(),
            digest.map(str::to_string),
            previous.map(str::to_string),
        ));
        Ok(())
    }));

    ok("activate", Some(&id), json!({}));
    assert_eq!(snapshot()["active"], id);
    assert_eq!(
        calls.lock().unwrap().as_slice(),
        &[(id.clone(), Some(pv(&local_yaml())), None)]
    );
    assert!(host_active().as_deref() == Some(id.as_str()));
}

#[test]
fn host_apply_bridge_installed_before_init_is_not_replaced_by_the_fallback() {
    let _lock = guard();
    FAIL_STATE_WRITE.store(false, Ordering::SeqCst);
    FAIL_BLOB_WRITE.store(false, Ordering::SeqCst);
    FAIL_BLOB_RENAME.store(false, Ordering::SeqCst);
    let tmp = tempfile::tempdir().unwrap();
    let calls = Arc::new(Mutex::new(Vec::new()));
    let sink = calls.clone();
    install_apply_bridge(Arc::new(move |profile, digest, previous| {
        sink.lock().unwrap().push((
            profile.to_string(),
            digest.map(str::to_string),
            previous.map(str::to_string),
        ));
        Ok(())
    }));
    let transport = fake(|_, _| Err(TransferError::Timeout));
    super::init_for_test(tmp.path(), transport, MockClock::new(1_700_000_000_000));

    let id = import_local("启动前安装桥接", &local_yaml());
    ok("activate", Some(&id), json!({}));
    assert_eq!(
        calls.lock().unwrap().as_slice(),
        &[(id, Some(pv(&local_yaml())), None)]
    );
}

#[test]
fn override_rebuild_commit_failure_restores_kernel_before_memory_changes() {
    let _lock = guard();
    let tmp = tempfile::tempdir().unwrap();
    init_at(
        tmp.path(),
        fake(|_, _| Err(TransferError::Timeout)),
        MockClock::new(1_700_000_000_000),
    );
    let rec = Arc::new(RecordingApply::default());
    set_apply_adapter(rec.clone());
    let id = import_local("覆写回滚", &local_yaml());
    ok("activate", Some(&id), json!({}));
    let old = pv(&local_yaml());
    let overlay = "mixed-port: 7891\n";
    let new = core::preview(&local_yaml(), Some(overlay), false).digest;
    assert_ne!(old, new);
    rec.calls.lock().unwrap().clear();

    FAIL_STATE_WRITE.store(true, Ordering::SeqCst);
    let reply = request(
        "set_global_settings",
        None,
        json!({"override_yaml": overlay}),
    );
    FAIL_STATE_WRITE.store(false, Ordering::SeqCst);
    assert!(!reply.ok);
    assert_eq!(reply.diagnostics[0].code, "persist.failed");
    let after = snapshot();
    assert!(after["settings"]["override_yaml"].is_null());
    assert_eq!(record_of(&after, &id)["digest"], old.as_str());
    assert_eq!(record_of(&after, &id)["revision"], 1);
    assert_eq!(after["active"], id.as_str());
    assert_eq!(
        rec.list(),
        vec![
            (id.clone(), Some(new.clone()), Some(old.clone())),
            (id, Some(old), Some(new)),
        ]
    );
}

#[test]
fn override_rebuild_blob_failure_changes_nothing_and_never_applies() {
    let _lock = guard();
    let tmp = tempfile::tempdir().unwrap();
    init_at(
        tmp.path(),
        fake(|_, _| Err(TransferError::Timeout)),
        MockClock::new(1_700_000_000_000),
    );
    let rec = Arc::new(RecordingApply::default());
    set_apply_adapter(rec.clone());
    let id = import_local("覆写写入失败", &local_yaml());
    ok("activate", Some(&id), json!({}));
    rec.calls.lock().unwrap().clear();
    let before = snapshot();
    FAIL_BLOB_WRITE.store(true, Ordering::SeqCst);
    let reply = request(
        "set_global_settings",
        None,
        json!({"override_yaml": "mixed-port: 7891\n"}),
    );
    FAIL_BLOB_WRITE.store(false, Ordering::SeqCst);
    assert!(!reply.ok);
    assert!(rec.list().is_empty());
    let after = snapshot();
    assert_eq!(after["settings"], before["settings"]);
    assert_eq!(after["records"], before["records"]);
    assert_eq!(record_of(&after, &id)["digest"], pv(&local_yaml()));
}

#[test]
fn rollback_rebuilds_archived_raw_with_current_override_after_restart() {
    let _g = guard();
    let tmp = tempfile::tempdir().unwrap();
    let clock = MockClock::new(1_700_300_000_000);
    init_at(
        tmp.path(),
        fake(|_, _| Err(TransferError::Timeout)),
        clock.clone(),
    );
    let raw1 = local_yaml();
    let raw2 = local_yaml().replace("Local Node", "Edited Node");
    let raw1_sha = core::sha256_hex(raw1.as_bytes());
    let raw2_sha = core::sha256_hex(raw2.as_bytes());
    let overlay1 = "mixed-port: 7991\n";
    let overlay2 = "mixed-port: 7992\n";
    let d1_1 = core::preview(&raw1, Some(overlay1), false).digest;
    let d2_1 = core::preview(&raw2, Some(overlay1), false).digest;
    let d2_2 = core::preview(&raw2, Some(overlay2), false).digest;
    let d1_2 = core::preview(&raw1, Some(overlay2), false).digest;
    assert_ne!(d1_1, d2_1);
    assert_ne!(
        d2_1, d2_2,
        "archived final must not be reused under a new override"
    );

    let id = import_local("raw 历史", &raw1);
    select(&id);
    ok("activate", Some(&id), json!({}));
    assert_eq!(
        ok(
            "set_global_settings",
            None,
            json!({"override_yaml": overlay1})
        )["rebuilt"],
        1
    );
    assert_eq!(record_of(&snapshot(), &id)["digest"], d1_1.as_str());
    ok("edit_open", Some(&id), json!({}));
    ok("edit_update", Some(&id), json!({"text": raw2}));
    assert_eq!(ok("edit_save", Some(&id), json!({}))["revision"], 3);
    assert_eq!(
        ok(
            "set_global_settings",
            None,
            json!({"override_yaml": overlay2})
        )["rebuilt"],
        1
    );
    let before = snapshot();
    let rec = record_of(&before, &id);
    assert_eq!(rec["digest"], d2_2.as_str());
    assert_eq!(rec["revision"], 4);
    let history = rec["history"].as_array().unwrap();
    let raws: Vec<_> = history
        .iter()
        .map(|h| h["raw_digest"].as_str().unwrap())
        .collect();
    assert_eq!(
        raws,
        vec![
            raw1_sha.as_str(),
            raw1_sha.as_str(),
            raw2_sha.as_str(),
            raw2_sha.as_str()
        ]
    );

    // The oldest entry's final was derived without the current override. Rollback
    // must reapply the current override to its raw bytes instead.
    let rolled = ok("rollback", Some(&id), json!({"revision": 1}));
    assert_eq!(rolled["digest"], d1_2.as_str());
    assert_eq!(rolled["revision"], 5);
    assert_eq!(rolled["changed"], true);
    let s = snapshot();
    assert_eq!(record_of(&s, &id)["digest"], d1_2.as_str());
    assert_eq!(s["detail"]["raw_text"], raw1);
    assert_eq!(s["detail"]["raw_digest"], raw1_sha.as_str());
    let expected = core::preview(&raw1, Some(overlay2), false);
    assert_eq!(s["detail"]["preview"]["final_yaml"], expected.final_yaml);
    assert!(
        s["detail"]["preview"]["final_yaml"]
            .as_str()
            .unwrap()
            .contains("7992")
    );
    assert!(
        !s["detail"]["preview"]["final_yaml"]
            .as_str()
            .unwrap()
            .contains("7991")
    );

    // Archived raw blobs survive restart; rolling forward to raw2 uses it rather
    // than the old final archived with revision 3.
    init_at(tmp.path(), fake(|_, _| Err(TransferError::Timeout)), clock);
    let again = ok("rollback", Some(&id), json!({"revision": 3}));
    assert_eq!(again["digest"], d2_2.as_str());
    assert_eq!(again["revision"], 6);
    let s = snapshot();
    assert_eq!(record_of(&s, &id)["digest"], d2_2.as_str());
    assert_eq!(s["detail"]["raw_text"], raw2);
    assert_eq!(s["detail"]["raw_digest"], raw2_sha.as_str());
}

#[test]
fn rollback_accepts_legacy_history_without_raw_digest() {
    let _g = guard();
    let tmp = tempfile::tempdir().unwrap();
    let clock = MockClock::new(1_700_300_100_000);
    init_at(
        tmp.path(),
        fake(|_, _| Err(TransferError::Timeout)),
        clock.clone(),
    );
    let raw1 = local_yaml();
    let raw2 = local_yaml().replace("Local Node", "Legacy Edited Node");
    let id = import_local("旧历史", &raw1);
    let d1 = pv(&raw1);
    let d2 = pv(&raw2);
    ok("edit_open", Some(&id), json!({}));
    ok("edit_update", Some(&id), json!({"text": raw2.clone()}));
    ok("edit_save", Some(&id), json!({}));
    assert_eq!(record_of(&snapshot(), &id)["digest"], d2.as_str());

    // Emulate a state file from before HistEntry learned about raw blobs.
    let state_file = tmp.path().join("feature-profiles").join("state.json");
    let mut stored: Value =
        serde_json::from_str(&fs::read_to_string(&state_file).unwrap()).unwrap();
    for rec in stored["records"].as_array_mut().unwrap() {
        for entry in rec["history"].as_array_mut().unwrap() {
            entry.as_object_mut().unwrap().remove("raw_digest");
        }
    }
    fs::write(&state_file, serde_json::to_vec_pretty(&stored).unwrap()).unwrap();
    let root = tmp.path().join("feature-profiles");
    let raw_blob = blob_path(
        &root,
        &id,
        &raw_blob_name(&core::sha256_hex(raw1.as_bytes())),
    );
    fs::remove_file(raw_blob).unwrap();

    init_at(tmp.path(), fake(|_, _| Err(TransferError::Timeout)), clock);
    let legacy_final = fs::read_to_string(blob_path(&root, &id, &d1)).unwrap();
    let rolled = ok("rollback", Some(&id), json!({"revision": 1}));
    assert_eq!(rolled["digest"], pv(&legacy_final));
    assert_eq!(rolled["revision"], 3);
    assert_eq!(snapshot()["detail"]["raw_text"], legacy_final);
}

#[test]
fn rollback_write_and_commit_failures_restore_kernel_and_metadata() {
    let _g = guard();
    let tmp = tempfile::tempdir().unwrap();
    let clock = MockClock::new(1_700_300_200_000);
    init_at(tmp.path(), fake(|_, _| Err(TransferError::Timeout)), clock);
    let rec = Arc::new(RecordingApply::default());
    set_apply_adapter(rec.clone());
    let raw1 = local_yaml();
    let raw2 = local_yaml().replace("Local Node", "Failure Target");
    let d1 = pv(&raw1);
    let d2 = pv(&raw2);
    let id = import_local("回滚失败", &raw1);
    select(&id);
    ok("activate", Some(&id), json!({}));
    ok("edit_open", Some(&id), json!({}));
    ok("edit_update", Some(&id), json!({"text": raw2.clone()}));
    ok("edit_save", Some(&id), json!({}));
    assert_eq!(
        rec.list().last().unwrap(),
        &(id.clone(), Some(d2.clone()), Some(d1.clone()))
    );
    rec.calls.lock().unwrap().clear();

    // A blob write failure happens before apply, so the running digest is never
    // switched and no compensating call is necessary.
    FAIL_BLOB_WRITE.store(true, Ordering::SeqCst);
    let failed = call("rollback", Some(&id), json!({"revision": 1}));
    FAIL_BLOB_WRITE.store(false, Ordering::SeqCst);
    assert!(!failed.ok);
    assert_eq!(failed.diagnostics[0].code, "persist.failed");
    let s = snapshot();
    let current = record_of(&s, &id);
    assert_eq!(current["digest"], d2.as_str());
    assert_eq!(current["revision"], 2);
    assert_eq!(current["history"].as_array().unwrap().len(), 2);
    assert_eq!(s["detail"]["raw_text"], raw2);
    assert!(
        rec.list().is_empty(),
        "a failed blob write reached apply: {:?}",
        rec.list()
    );

    // A state commit failure after apply must re-apply the previous digest; both
    // the in-memory snapshot and the persisted state remain at revision 2.
    FAIL_STATE_WRITE.store(true, Ordering::SeqCst);
    let failed = call("rollback", Some(&id), json!({"revision": 1}));
    FAIL_STATE_WRITE.store(false, Ordering::SeqCst);
    assert!(!failed.ok);
    assert_eq!(failed.diagnostics[0].code, "persist.failed");
    assert_eq!(
        rec.list(),
        vec![
            (id.clone(), Some(d1.clone()), Some(d2.clone())),
            (id.clone(), Some(d2.clone()), Some(d1.clone())),
        ]
    );
    let s = snapshot();
    let current = record_of(&s, &id);
    assert_eq!(current["digest"], d2.as_str());
    assert_eq!(current["revision"], 2);
    assert_eq!(current["history"].as_array().unwrap().len(), 2);
    assert_eq!(s["active"], id.as_str());
    assert_eq!(s["detail"]["raw_text"], raw2);
    let state_file = tmp.path().join("feature-profiles").join("state.json");
    let stored: Value = serde_json::from_str(&fs::read_to_string(&state_file).unwrap()).unwrap();
    let persisted = stored["records"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == id.as_str())
        .unwrap();
    assert_eq!(persisted["current_digest"], d2.as_str());
    assert_eq!(persisted["revision"], 2);
    assert_eq!(persisted["history"].as_array().unwrap().len(), 2);

    // Retrying after the injected faults heal is an ordinary successful rollback.
    let rolled = ok("rollback", Some(&id), json!({"revision": 1}));
    assert_eq!(rolled["digest"], d1.as_str());
    assert_eq!(rolled["revision"], 3);
    assert_eq!(
        rec.list().last().unwrap(),
        &(id.clone(), Some(d1.clone()), Some(d2.clone()))
    );
    let s = snapshot();
    assert_eq!(record_of(&s, &id)["digest"], d1.as_str());
    assert_eq!(s["detail"]["raw_text"], raw1);
}

#[test]
fn delete_can_be_undone_and_restores_blobs_and_record() {
    let _g = guard();
    let tmp = tempfile::tempdir().unwrap();
    let clock = MockClock::new(1_700_400_000_000);
    init_at(tmp.path(), fake(|_, _| Err(TransferError::Timeout)), clock);
    let raw = local_yaml();
    let id = import_local("Undoable", &raw);
    select(&id);
    let expected_digest = record_of(&snapshot(), &id)["digest"]
        .as_str()
        .unwrap()
        .to_owned();
    ok("delete", Some(&id), json!({}));
    assert!(snapshot()["records"].as_array().unwrap().is_empty());
    assert_eq!(snapshot()["undo_delete"]["id"], id.as_str());
    assert_eq!(snapshot()["undo_delete"]["name"], "Undoable");

    let restored = ok("undo_delete", None, json!({}));
    assert_eq!(restored["id"], id.as_str());
    assert_eq!(restored["restored"], true);
    let s = snapshot();
    assert!(s["undo_delete"].is_null());
    assert_eq!(record_of(&s, &id)["digest"], expected_digest.as_str());
    assert_eq!(s["detail"]["raw_text"], raw);

    // Second undo fails cleanly because the entry was consumed.
    let again = call("undo_delete", None, json!({}));
    assert!(!again.ok);
    assert_eq!(again.diagnostics[0].code, "delete.nothing_to_undo");
}
