//! macOS split between a background control process and short-lived windows.
//!
//! The process that owns the service keeps the kernel, proxy and tray alive.
//! Windows talk to it through a private, per-user Unix socket in the data
//! directory. The wire format is an implementation detail of this module.

use crate::preferences::Page;
use crate::service::Message;
use std::{
    collections::HashMap,
    io::{BufRead, BufReader, Write},
    os::unix::net::{UnixListener, UnixStream},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::Sender,
    },
    time::{Duration, Instant},
};

type Writer = Arc<Mutex<UnixStream>>;

static CONNECTIONS: OnceLock<Mutex<Vec<(u64, Writer)>>> = OnceLock::new();
static NEXT_CONNECTION: AtomicU64 = AtomicU64::new(1);
static HELPER_CONNECTED: AtomicBool = AtomicBool::new(false);
static SERVICE_TX: OnceLock<Sender<Message>> = OnceLock::new();

fn connections() -> &'static Mutex<Vec<(u64, Writer)>> {
    CONNECTIONS.get_or_init(|| Mutex::new(Vec::new()))
}

pub(crate) fn is_agent_process() -> bool {
    std::env::var_os("CLASH_LITE_ROLE").is_some_and(|role| role == "agent")
}

pub(crate) fn is_helper_process() -> bool {
    std::env::var_os("CLASH_LITE_ROLE").is_some_and(|role| role == "helper")
}

pub(crate) fn agent_available(dir: &Path) -> bool {
    UnixStream::connect(socket_path(dir)).is_ok()
}

pub(crate) fn helper_dir(dir: &Path) -> PathBuf {
    dir.join("lite-ui")
}

pub(crate) fn agent_dir(dir: &Path) -> PathBuf {
    dir.join("lite-agent")
}

fn socket_path(dir: &Path) -> PathBuf {
    agent_dir(dir).join("agent.sock")
}

pub(crate) fn helper_connected() -> bool {
    HELPER_CONNECTED.load(Ordering::Acquire)
}

fn env_page() -> Option<Page> {
    std::env::var("CLASH_LITE_PAGE")
        .ok()
        .and_then(|value| serde_json::from_value(serde_json::Value::String(value)).ok())
}

fn env_checks() -> bool {
    std::env::var_os("CLASH_LITE_CHECKS").is_some_and(|value| value == "1")
}

pub(crate) fn initial_page() -> Option<Page> {
    env_page()
}

pub(crate) fn initial_checks() -> bool {
    env_checks()
}

fn write_line(writer: &Writer, value: &serde_json::Value) -> std::io::Result<()> {
    let mut stream = writer.lock().unwrap_or_else(|e| e.into_inner());
    serde_json::to_writer(&mut *stream, value).map_err(std::io::Error::other)?;
    stream.write_all(b"\n")?;
    stream.flush()
}

fn spawn_process(dir: &Path, role: &str, page: Option<Page>, checks: bool) {
    let Ok(executable) = std::env::current_exe() else {
        return;
    };
    let mut command = Command::new(executable);
    command
        .env("CLASH_LITE_ROLE", role)
        .env("CLASH_LITE_DATA_DIR", dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if let Some(page) = page
        && let Ok(value) = serde_json::to_value(page)
        && let Some(page) = value.as_str()
    {
        command.env("CLASH_LITE_PAGE", page);
    }
    if checks {
        command.env("CLASH_LITE_CHECKS", "1");
    }
    let _ = command.spawn();
}

pub(crate) fn spawn_agent(dir: &Path) {
    spawn_process(dir, "agent", None, false);
}

fn spawn_helper(dir: &Path, page: Option<Page>, checks: bool) {
    spawn_process(dir, "helper", page, checks);
}

pub(crate) fn start_agent_server(dir: PathBuf, tx: Sender<Message>) {
    let _ = SERVICE_TX.set(tx);
    let path = socket_path(&dir);
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::remove_file(&path);
    let listener = match UnixListener::bind(&path) {
        Ok(listener) => listener,
        Err(_) => return,
    };
    std::thread::spawn(move || {
        accept_in_threads(listener, move |stream| serve_connection(&dir, stream));
    });
}

fn accept_in_threads(listener: UnixListener, handle: impl Fn(UnixStream) + Send + Sync + 'static) {
    let handle = Arc::new(handle);
    for stream in listener.incoming().flatten() {
        let handle = Arc::clone(&handle);
        std::thread::spawn(move || handle(stream));
    }
}

fn remove_connection(id: u64) {
    let mut list = connections().lock().unwrap_or_else(|e| e.into_inner());
    list.retain(|(connection, _)| *connection != id);
    if list.is_empty() {
        HELPER_CONNECTED.store(false, Ordering::Release);
        drop(list);
        crate::session::set_remote_visibility(false, None);
        crate::session::poke();
    }
}

fn serve_connection(dir: &Path, stream: UnixStream) {
    let id = NEXT_CONNECTION.fetch_add(1, Ordering::Relaxed);
    let Ok(writer_stream) = stream.try_clone() else {
        return;
    };
    let writer: Writer = Arc::new(Mutex::new(writer_stream));
    connections()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push((id, Arc::clone(&writer)));
    HELPER_CONNECTED.store(true, Ordering::Release);
    crate::session::poke();

    let write_stream = Arc::clone(&writer);
    std::thread::spawn(move || {
        let mut last = u64::MAX;
        loop {
            let revision = crate::session::remote_revision();
            if revision != last {
                last = revision;
                let state = crate::session::remote_snapshot_for_send();
                let message = serde_json::json!({"op": "state", "state": state});
                if write_line(&write_stream, &message).is_err() {
                    break;
                }
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        remove_connection(id);
    });

    let reader = BufReader::new(stream);
    for line in reader.lines().map_while(Result::ok) {
        if line.trim().is_empty() {
            continue;
        }
        let Ok(value) = serde_json::from_str::<serde_json::Value>(&line) else {
            continue;
        };
        handle_client_message(dir, &value, &writer);
    }
    remove_connection(id);
}

fn send_reply(writer: &Writer, id: u64, value: serde_json::Value) {
    let _ = write_line(
        writer,
        &serde_json::json!({"op": "reply", "id": id, "value": value}),
    );
}

fn handle_client_message(dir: &Path, value: &serde_json::Value, writer: &Writer) {
    let Some(op) = value.get("op").and_then(|v| v.as_str()) else {
        return;
    };
    match op {
        "message" => {
            if let Some(message) = value.get("message")
                && let Ok(message) = serde_json::from_value::<Message>(message.clone())
                && let Some(tx) = SERVICE_TX.get()
            {
                let _ = tx.send(message);
            }
        }
        "visible" => {
            let visible = value
                .get("visible")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let page = value
                .get("page")
                .and_then(|page| serde_json::from_value::<Page>(page.clone()).ok());
            crate::session::set_remote_visibility(visible, page);
        }
        "clear" => {
            crate::session::clear();
            crate::session::poke();
        }
        "read_link" => {
            let Some(id) = value.get("id").and_then(|v| v.as_u64()) else {
                return;
            };
            let Some(flow) = value.get("flow").and_then(|v| v.as_u64()) else {
                return;
            };
            let (reply, response) = async_channel::bounded(1);
            let Some(tx) = SERVICE_TX.get() else {
                return;
            };
            if tx.send(Message::ReadLink(flow, reply)).is_err() {
                return;
            }
            let writer = Arc::clone(writer);
            std::thread::spawn(move || {
                if let Ok(result) = response.recv_blocking() {
                    send_reply(&writer, id, serde_json::json!(result));
                }
            });
        }
        "render_config" => {
            let Some(id) = value.get("id").and_then(|v| v.as_u64()) else {
                return;
            };
            let (reply, response) = async_channel::bounded(1);
            let Some(tx) = SERVICE_TX.get() else {
                return;
            };
            if tx.send(Message::RenderConfig(reply)).is_err() {
                return;
            }
            let writer = Arc::clone(writer);
            std::thread::spawn(move || {
                if let Ok(result) = response.recv_blocking() {
                    send_reply(&writer, id, serde_json::json!(result));
                }
            });
        }
        _ => {
            let _ = dir;
        }
    }
}

/// Shows an existing window at the requested page. Only when no helper is
/// attached does the agent launch one.
pub(crate) fn show_helper(page: Option<Page>, checks: bool) {
    let message = serde_json::json!({
        "op": "show",
        "page": page,
        "checks": checks,
    });
    let list = connections().lock().unwrap_or_else(|e| e.into_inner());
    let mut sent = false;
    for (_, writer) in list.iter() {
        if write_line(writer, &message).is_ok() {
            sent = true;
        }
    }
    drop(list);
    if !sent {
        spawn_helper(&crate::session::data_dir(), page, checks);
    }
}

pub(crate) fn close_helper() {
    let list = connections().lock().unwrap_or_else(|e| e.into_inner());
    for (_, writer) in list.iter() {
        let _ = write_line(writer, &serde_json::json!({"op": "close"}));
    }
}

pub(crate) fn toggle_helper() {
    if helper_connected() {
        close_helper();
    } else {
        show_helper(None, false);
    }
}

// ---------------------------------------------------------------------------
// Window-side client
// ---------------------------------------------------------------------------

enum Pending {
    Link(async_channel::Sender<Option<String>>),
    Render(async_channel::Sender<Result<String, &'static str>>),
}

static CLIENT: OnceLock<Mutex<UnixStream>> = OnceLock::new();
static PENDING: OnceLock<Mutex<HashMap<u64, Pending>>> = OnceLock::new();
static NEXT_REQUEST: AtomicU64 = AtomicU64::new(1);

fn pending() -> &'static Mutex<HashMap<u64, Pending>> {
    PENDING.get_or_init(|| Mutex::new(HashMap::new()))
}

fn client_write(value: &serde_json::Value) {
    let Some(client) = CLIENT.get() else {
        return;
    };
    let mut stream = client.lock().unwrap_or_else(|e| e.into_inner());
    if serde_json::to_writer(&mut *stream, value).is_ok() {
        let _ = stream.write_all(b"\n");
        let _ = stream.flush();
    }
}

fn next_request() -> u64 {
    NEXT_REQUEST.fetch_add(1, Ordering::Relaxed)
}

fn intern_client_text(text: String) -> &'static str {
    static TEXTS: OnceLock<Mutex<HashMap<String, &'static str>>> = OnceLock::new();
    let texts = TEXTS.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(value) = texts.lock().unwrap_or_else(|e| e.into_inner()).get(&text) {
        return value;
    }
    let value: &'static str = Box::leak(text.clone().into_boxed_str());
    texts
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(text, value);
    value
}

pub(crate) fn client_message(message: Message) {
    match message {
        Message::ReadLink(flow, reply) => {
            let id = next_request();
            pending()
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(id, Pending::Link(reply));
            client_write(&serde_json::json!({"op": "read_link", "id": id, "flow": flow}));
        }
        Message::RenderConfig(reply) => {
            let id = next_request();
            pending()
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(id, Pending::Render(reply));
            client_write(&serde_json::json!({"op": "render_config", "id": id}));
        }
        message => {
            if let Ok(message) = serde_json::to_value(message) {
                client_write(&serde_json::json!({"op": "message", "message": message}));
            }
        }
    }
}

pub(crate) fn client_clear_logs() {
    client_write(&serde_json::json!({"op": "clear"}));
}

pub(crate) fn client_visible(visible: bool, page: Page) {
    client_write(&serde_json::json!({"op": "visible", "visible": visible, "page": page}));
}

fn handle_server_message(value: serde_json::Value) {
    match value.get("op").and_then(|v| v.as_str()) {
        Some("state") => {
            if let Some(state) = value.get("state") {
                crate::session::apply_remote_snapshot(state.clone());
            }
        }
        Some("reply") => {
            let Some(id) = value.get("id").and_then(|v| v.as_u64()) else {
                return;
            };
            let Some(pending_request) = pending()
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&id)
            else {
                return;
            };
            let reply = value
                .get("value")
                .cloned()
                .unwrap_or(serde_json::Value::Null);
            match pending_request {
                Pending::Link(sender) => {
                    if let Ok(result) = serde_json::from_value::<Option<String>>(reply) {
                        let _ = sender.try_send(result);
                    }
                }
                Pending::Render(sender) => {
                    if let Ok(result) = serde_json::from_value::<Result<String, String>>(reply) {
                        let result = result.map_err(intern_client_text);
                        let _ = sender.try_send(result);
                    }
                }
            }
        }
        Some("show") => {
            if value
                .get("checks")
                .and_then(|v| v.as_bool())
                .unwrap_or(false)
            {
                crate::session::request_checks();
            }
            if let Some(page) = value
                .get("page")
                .and_then(|page| serde_json::from_value::<Option<Page>>(page.clone()).ok())
                .flatten()
            {
                crate::session::show_page(page);
            } else {
                crate::session::ask_show();
            }
        }
        Some("close") => crate::session::request_local_quit(),
        _ => {}
    }
}

/// Connects this window process to an agent, launching it on first use.
pub(crate) fn connect(dir: &Path) -> Result<(), String> {
    let path = socket_path(dir);
    let mut spawned = false;
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        match UnixStream::connect(&path) {
            Ok(stream) => {
                let writer = stream.try_clone().map_err(|error| error.to_string())?;
                let _ = CLIENT.set(Mutex::new(writer));
                std::thread::spawn(move || {
                    let reader = BufReader::new(stream);
                    for line in reader.lines().map_while(Result::ok) {
                        if line.trim().is_empty() {
                            continue;
                        }
                        if let Ok(value) = serde_json::from_str::<serde_json::Value>(&line) {
                            handle_server_message(value);
                        }
                    }
                });
                client_write(&serde_json::json!({"op": "hello"}));
                return Ok(());
            }
            Err(_) if !spawned => {
                spawned = true;
                spawn_agent(dir);
            }
            Err(_) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(error) => return Err(error.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    #[test]
    fn accepts_second_client_while_first_is_open() {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "clash-lite-ipc-test-{}-{unique}.sock",
            std::process::id()
        ));
        let listener = UnixListener::bind(&path).expect("bind test listener");
        std::thread::spawn(move || {
            accept_in_threads(listener, |stream| {
                let Ok(mut reader) = stream.try_clone().map(BufReader::new) else {
                    return;
                };
                let mut line = String::new();
                if reader.read_line(&mut line).is_ok_and(|read| read > 0) {
                    let _ = (&stream).write_all(line.as_bytes());
                }
            });
        });

        // Keep the first accepted connection alive without sending anything.
        // The accept loop must still hand the second client to its own thread.
        let first = UnixStream::connect(&path).expect("first client");
        let mut second = UnixStream::connect(&path).expect("second client");
        second
            .set_read_timeout(Some(Duration::from_secs(2)))
            .expect("read timeout");
        second.write_all(b"ping\n").expect("write second client");
        let mut reply = [0u8; 5];
        second
            .read_exact(&mut reply)
            .expect("second client should not wait for the first");
        assert_eq!(&reply, b"ping\n");
        drop(first);
        let _ = std::fs::remove_file(&path);
    }
}
