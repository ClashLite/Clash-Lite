//! macOS split between a background control process and short-lived windows.
//!
//! The process that owns the service keeps the kernel, proxy and tray alive.
//! Windows talk to it through a private, per-user Unix socket in the data
//! directory. The wire format is an implementation detail of this module.

use crate::preferences::Page;
use crate::service::Message;
use std::{
    collections::HashMap,
    ffi::OsStr,
    io::{BufRead, BufReader, Write},
    os::unix::net::{UnixListener, UnixStream},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicU64, Ordering},
        mpsc::Sender,
    },
    time::{Duration, Instant},
};

type Writer = Arc<Mutex<UnixStream>>;

static CONNECTIONS: OnceLock<Mutex<Vec<(u64, Writer)>>> = OnceLock::new();
static NEXT_CONNECTION: AtomicU64 = AtomicU64::new(1);
static SERVICE_TX: OnceLock<Sender<Message>> = OnceLock::new();

fn connections() -> &'static Mutex<Vec<(u64, Writer)>> {
    CONNECTIONS.get_or_init(|| Mutex::new(Vec::new()))
}

pub fn is_agent_process() -> bool {
    std::env::var_os("CLASH_LITE_ROLE").is_some_and(|role| role == "agent")
}

pub fn is_helper_process() -> bool {
    std::env::var_os("CLASH_LITE_ROLE").is_some_and(|role| role == "helper")
}

pub fn agent_available(dir: &Path) -> bool {
    UnixStream::connect(socket_path(dir)).is_ok()
}

/// Asks a running agent for `dir` to stop cleanly via its local IPC socket
/// and waits briefly for it to shut down. Used by `cargo dev` on exit so the
/// dev tray agent does not stay behind after a dev session ends.
pub fn request_agent_quit(dir: &Path) -> bool {
    let path = socket_path(dir);
    let Ok(mut stream) = UnixStream::connect(&path) else {
        return false;
    };
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
    let Ok(mut line) = serde_json::to_vec(&ClientOut::Message {
        message: &Message::Quit,
    }) else {
        return false;
    };
    line.push(b'\n');
    if stream.write_all(&line).is_err() || stream.flush().is_err() {
        return false;
    }
    drop(stream);
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        if UnixStream::connect(&path).is_err() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    true
}

pub fn helper_dir(dir: &Path) -> PathBuf {
    dir.join("lite-ui")
}

pub fn agent_dir(dir: &Path) -> PathBuf {
    dir.join("lite-agent")
}

fn socket_path(dir: &Path) -> PathBuf {
    agent_dir(dir).join("agent.sock")
}

fn env_page() -> Option<Page> {
    std::env::var("CLASH_LITE_PAGE")
        .ok()
        .and_then(|value| serde_json::from_value(serde_json::Value::String(value)).ok())
}

fn env_checks() -> bool {
    std::env::var_os("CLASH_LITE_CHECKS").is_some_and(|value| value == "1")
}

pub fn initial_page() -> Option<Page> {
    env_page()
}

pub fn initial_checks() -> bool {
    env_checks()
}

fn encode_line<T: serde::Serialize, R>(
    value: &T,
    f: impl FnOnce(&[u8]) -> R,
) -> serde_json::Result<R> {
    thread_local! {
        static BUF: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
    }
    BUF.with_borrow_mut(|buf| {
        buf.clear();
        let out = match serde_json::to_writer(&mut *buf, value) {
            Ok(()) => {
                buf.push(b'\n');
                Ok(f(buf))
            }
            Err(err) => Err(err),
        };
        // Snapshots routinely cross 64 KiB on a busy profile. Shrinking on
        // every such write forces the next one to grow the same buffer again.
        if buf.capacity() > 1024 * 1024 {
            buf.clear();
            buf.shrink_to(16 * 1024);
        }
        out
    })
}

fn write_line<T: serde::Serialize>(writer: &Writer, value: &T) -> std::io::Result<()> {
    encode_line(value, |bytes| {
        let mut stream = writer.lock().unwrap_or_else(|e| e.into_inner());
        stream.write_all(bytes)?;
        stream.flush()
    })
    .map_err(std::io::Error::other)?
}

const MALLOC_SPACE_EFFICIENT: &str = "MallocSpaceEfficient";
pub(crate) const AGENT_MALLOC_MARKER: &str = "CLASH_LITE_AGENT_MALLOC";
const AGENT_MAX_MAGAZINES_MARKER: &str = "CLASH_LITE_AGENT_MAX_MAGAZINES";

/// Injects space-efficient libmalloc mode for the agent unless the user set
/// it (including `0`); the marker records that this program injected it.
fn inject_agent_malloc(command: &mut Command, inherited: Option<&OsStr>) {
    if inherited.is_none() {
        command
            .env(MALLOC_SPACE_EFFICIENT, "1")
            .env(AGENT_MALLOC_MARKER, "1");
    }
}

/// Removes space-efficient mode and its marker only when the marker shows
/// this program injected them, leaving any user-set value untouched.
pub(crate) fn remove_injected_agent_malloc(command: &mut Command, marker: Option<&OsStr>) {
    if marker == Some(OsStr::new("1")) {
        command
            .env_remove(MALLOC_SPACE_EFFICIENT)
            .env_remove(AGENT_MALLOC_MARKER);
    }
}

fn spawn_process(executable: PathBuf, dir: &Path, role: &str, page: Option<Page>, checks: bool) {
    let mut command = Command::new(executable);
    command
        .env("CLASH_LITE_ROLE", role)
        .env("CLASH_LITE_DATA_DIR", dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if role == "agent" {
        // Keep libmalloc to a single magazine in the low-concurrency tray agent
        // so Apple Silicon 16 KiB pages are not fragmented across per-CPU caches.
        // Override any inherited `MallocMaxMagazines=2` from the app bundle's
        // `LSEnvironment` so the agent stays on a single magazine.
        command
            .env("MallocMaxMagazines", "1")
            .env(AGENT_MAX_MAGAZINES_MARKER, "1");
        inject_agent_malloc(
            &mut command,
            std::env::var_os(MALLOC_SPACE_EFFICIENT).as_deref(),
        );
    } else if role == "helper" {
        remove_injected_agent_malloc(
            &mut command,
            std::env::var_os(AGENT_MALLOC_MARKER).as_deref(),
        );
        // The agent overrides the app bundle's two-magazine setting for
        // itself. Restore two for the UI helper it launches, unless the value
        // was set outside our agent marker.
        if helper_needs_two_magazines(
            std::env::var_os("MallocMaxMagazines").as_deref(),
            std::env::var_os(AGENT_MAX_MAGAZINES_MARKER).as_deref(),
        ) {
            // Cap the UI helper to two libmalloc magazines so heap bursts return
            // pages faster without stalling concurrent UI/IPC threads.
            command.env("MallocMaxMagazines", "2");
        }
        command.env_remove(AGENT_MAX_MAGAZINES_MARKER);
    }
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

fn helper_needs_two_magazines(inherited: Option<&OsStr>, agent_marker: Option<&OsStr>) -> bool {
    inherited.is_none() || agent_marker == Some(OsStr::new("1"))
}

/// Returns the sibling standalone agent executable when packaged beside the UI binary.
pub fn standalone_agent_exe() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let candidate = exe.parent()?.join("clashlite-agent");
    candidate.is_file().then_some(candidate)
}

fn helper_exe() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let candidate = exe.parent()?.join("clashlite");
    if candidate.is_file() {
        Some(candidate)
    } else {
        Some(exe)
    }
}

pub fn spawn_agent(dir: &Path) {
    let exe = standalone_agent_exe().or_else(|| std::env::current_exe().ok());
    if let Some(exe) = exe {
        spawn_process(exe, dir, "agent", None, false);
    }
}

fn spawn_helper(dir: &Path, page: Option<Page>, checks: bool) {
    if let Some(exe) = helper_exe() {
        spawn_process(exe, dir, "helper", page, checks);
    }
}

/// Follows the selection from the first visible group down to the server that carries traffic.
pub(crate) fn exit_node(
    snapshot: &crate::proxy::Snapshot,
    mode: crate::proxy::ProxyMode,
) -> Option<(Vec<String>, String)> {
    let first = snapshot.groups.iter().find(|g| g.shown(mode))?;
    let mut path = vec![first.name.clone()];
    let mut now = first.now.clone();
    while let Some(next) = snapshot.groups.iter().find(|g| g.name == now) {
        if path.len() > 8 || path.contains(&next.name) {
            break;
        }
        path.push(next.name.clone());
        now = next.now.clone();
    }
    (!now.is_empty()).then_some((path, now))
}

pub fn start_agent_server(dir: PathBuf, tx: Sender<Message>) {
    use std::os::unix::fs::PermissionsExt;
    let _ = SERVICE_TX.set(tx);
    let path = socket_path(&dir);
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
        let _ = std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700));
    }
    let _ = std::fs::remove_file(&path);
    let listener = match UnixListener::bind(&path) {
        Ok(listener) => listener,
        Err(_) => return,
    };
    let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    crate::platform::spawn_compact("agent-ipc-accept", 256 * 1024, move || {
        accept_in_threads(listener, move |stream| serve_connection(&dir, stream));
    });
}

fn accept_in_threads(listener: UnixListener, handle: impl Fn(UnixStream) + Send + Sync + 'static) {
    let handle = Arc::new(handle);
    for stream in listener.incoming().flatten() {
        let handle = Arc::clone(&handle);
        crate::platform::spawn_compact("agent-ipc-read", 512 * 1024, move || handle(stream));
    }
}

fn remove_connection(id: u64) {
    let mut list = connections().lock().unwrap_or_else(|e| e.into_inner());
    list.retain(|(connection, _)| *connection != id);
    if list.is_empty() {
        drop(list);
        crate::session::set_remote_visibility(false, None);
        crate::session::poke();
    }
}

fn serve_connection(_dir: &Path, stream: UnixStream) {
    let id = NEXT_CONNECTION.fetch_add(1, Ordering::Relaxed);
    let Ok(writer_stream) = stream.try_clone() else {
        return;
    };
    let writer: Writer = Arc::new(Mutex::new(writer_stream));
    connections()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push((id, Arc::clone(&writer)));
    crate::session::poke();

    let write_stream = Arc::clone(&writer);
    crate::platform::spawn_compact("agent-ipc-write", 512 * 1024, move || {
        send_channels(&write_stream);
        remove_connection(id);
    });

    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    loop {
        line.clear();
        match reader.read_line(&mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Ok(req) = serde_json::from_str::<ClientReq>(trimmed) {
            handle_client_message(req, &writer);
        }
        if line.capacity() > 64 * 1024 {
            line.clear();
            line.shrink_to(16 * 1024);
        }
    }
    remove_connection(id);
}

#[derive(serde::Serialize)]
struct Envelope<'a, T: serde::Serialize> {
    op: &'a str,
    rev: u64,
    data: &'a T,
}

/// Agent-to-window messages without a payload channel. `Reply` borrows the
/// service result so sending never builds an intermediate `Value` tree.
#[derive(serde::Serialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum WireOut<'a, T: serde::Serialize> {
    Reply { id: u64, value: &'a T },
    Show { page: Option<Page>, checks: bool },
    Close,
}

/// Window-to-agent requests, borrowed so `client_write` can stream them
/// straight to the socket with no intermediate `Value`.
#[derive(serde::Serialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum ClientOut<'a> {
    Hello,
    Message {
        message: &'a Message,
    },
    Visible {
        visible: bool,
        page: Page,
    },
    Clear,
    ReadLink {
        id: u64,
        flow: u64,
    },
    RenderConfig {
        id: u64,
    },
    ReadHistory {
        id: u64,
        profile: u64,
    },
    ReadVersion {
        id: u64,
        profile: u64,
        version: &'a str,
    },
}

/// Window-to-agent requests parsed directly from the wire line. Unknown
/// ops map to `Unknown` and are ignored, as an unrecognised `op` was before.
#[derive(serde::Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
// Consumed once by value per line; boxing `Message` would add a heap
// allocation to every client request instead.
#[allow(clippy::large_enum_variant)]
enum ClientReq {
    Hello,
    Message {
        message: Message,
    },
    Visible {
        #[serde(default)]
        visible: bool,
        #[serde(default)]
        page: Option<Page>,
    },
    Clear,
    ReadLink {
        id: u64,
        flow: u64,
    },
    RenderConfig {
        id: u64,
    },
    ReadHistory {
        id: u64,
        profile: u64,
    },
    ReadVersion {
        id: u64,
        profile: u64,
        version: String,
    },
    #[serde(other)]
    Unknown,
}

fn send_channel<T: serde::Serialize>(
    writer: &Writer,
    op: &str,
    rev: crate::session::ChannelRev,
    data: &T,
) -> bool {
    write_line(
        writer,
        &Envelope {
            op,
            rev: rev.as_u64(),
            data,
        },
    )
    .is_ok()
}

/// Streams changed session channels to one attached window. A fresh
/// connection starts from `never_sent`, so it receives a full first sync;
/// after that only channels whose revision moved are sent. Flows and logs
/// wait until the window actually shows their page — the pending revision
/// then flushes the latest snapshot on arrival.
fn send_channels(writer: &Writer) {
    let mut sent = crate::session::ChannelRevs::never_sent();
    loop {
        let revs = crate::session::channel_revisions();
        let (visible, page) = crate::session::remote_visible_page();
        if revs.status != sent.status {
            let data = crate::session::status_channel();
            if !send_channel(writer, "ch_status", revs.status, &data) {
                return;
            }
            sent.status = revs.status;
        }
        if revs.rate != sent.rate {
            let data = crate::session::rate_channel();
            if !send_channel(writer, "ch_rate", revs.rate, &data) {
                return;
            }
            sent.rate = revs.rate;
        }
        if revs.groups != sent.groups {
            let data = crate::session::groups_channel();
            if !send_channel(writer, "ch_groups", revs.groups, &data) {
                return;
            }
            sent.groups = revs.groups;
        }
        if revs.providers != sent.providers {
            let data = crate::session::providers_channel();
            if !send_channel(writer, "ch_providers", revs.providers, &data) {
                return;
            }
            sent.providers = revs.providers;
        }
        if revs.rules != sent.rules {
            let data = crate::session::rules_channel();
            if !send_channel(writer, "ch_rules", revs.rules, &data) {
                return;
            }
            sent.rules = revs.rules;
        }
        if revs.logs != sent.logs && visible && matches!(page, Page::Logs | Page::Test) {
            let data = crate::session::logs_channel();
            if !send_channel(writer, "ch_logs", revs.logs, &data) {
                return;
            }
            sent.logs = revs.logs;
        }
        if revs.flows != sent.flows && visible && page == Page::Links {
            let data = crate::session::flows_channel();
            if !send_channel(writer, "ch_flows", revs.flows, &data) {
                return;
            }
            sent.flows = revs.flows;
        }
        if revs.features != sent.features {
            let data = crate::session::features_channel();
            if !send_channel(writer, "ch_features", revs.features, &data) {
                return;
            }
            sent.features = revs.features;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}

fn send_reply<T: serde::Serialize>(writer: &Writer, id: u64, value: &T) {
    let _ = write_line(writer, &WireOut::Reply { id, value });
}

fn handle_client_message(req: ClientReq, writer: &Writer) {
    match req {
        ClientReq::Message { message } => {
            if let Some(tx) = SERVICE_TX.get() {
                let _ = tx.send(message);
            }
        }
        ClientReq::Visible { visible, page } => {
            crate::session::set_remote_visibility(visible, page);
        }
        ClientReq::Clear => {
            crate::session::clear();
            crate::session::poke();
        }
        ClientReq::ReadLink { id, flow } => {
            let (reply, response) = async_channel::bounded(1);
            let Some(tx) = SERVICE_TX.get() else {
                return;
            };
            if tx.send(Message::ReadLink(flow, reply)).is_err() {
                return;
            }
            let writer = Arc::clone(writer);
            crate::platform::spawn_compact("agent-ipc-reply", 256 * 1024, move || {
                if let Ok(result) = response.recv_blocking() {
                    send_reply(&writer, id, &result);
                }
            });
        }
        ClientReq::RenderConfig { id } => {
            let (reply, response) = async_channel::bounded(1);
            let Some(tx) = SERVICE_TX.get() else {
                return;
            };
            if tx.send(Message::RenderConfig(reply)).is_err() {
                return;
            }
            let writer = Arc::clone(writer);
            crate::platform::spawn_compact("agent-ipc-reply", 256 * 1024, move || {
                if let Ok(result) = response.recv_blocking() {
                    send_reply(&writer, id, &result);
                }
            });
        }
        ClientReq::ReadHistory { id, profile } => {
            let (reply, response) = async_channel::bounded(1);
            let Some(tx) = SERVICE_TX.get() else {
                return;
            };
            if tx.send(Message::ReadHistory(profile, reply)).is_err() {
                return;
            }
            let writer = Arc::clone(writer);
            crate::platform::spawn_compact("agent-ipc-reply", 256 * 1024, move || {
                if let Ok(result) = response.recv_blocking() {
                    send_reply(&writer, id, &result);
                }
            });
        }
        ClientReq::ReadVersion {
            id,
            profile,
            version,
        } => {
            let (reply, response) = async_channel::bounded(1);
            let Some(tx) = SERVICE_TX.get() else {
                return;
            };
            if tx
                .send(Message::ReadVersion {
                    id: profile,
                    version,
                    tx: reply,
                })
                .is_err()
            {
                return;
            }
            let writer = Arc::clone(writer);
            crate::platform::spawn_compact("agent-ipc-reply", 256 * 1024, move || {
                if let Ok(result) = response.recv_blocking() {
                    send_reply(&writer, id, &result);
                }
            });
        }
        ClientReq::Hello | ClientReq::Unknown => {}
    }
}

/// Asks every attached helper window process to exit cleanly.
pub fn close_helpers() {
    let message: WireOut<'static, ()> = WireOut::Close;
    let list = connections().lock().unwrap_or_else(|e| e.into_inner());
    for (_, writer) in list.iter() {
        let _ = write_line(writer, &message);
    }
}

/// Shows an existing window at the requested page. Only when no helper is
/// attached does the agent launch one.
pub(crate) fn show_helper(page: Option<Page>, checks: bool) {
    let message: WireOut<'static, ()> = WireOut::Show { page, checks };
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

// ---------------------------------------------------------------------------
// Window-side client
// ---------------------------------------------------------------------------

enum Pending {
    Link(async_channel::Sender<Option<String>>),
    Render(async_channel::Sender<Result<String, String>>),
    History(async_channel::Sender<Vec<crate::subscriptions::Version>>),
    Version(async_channel::Sender<Result<String, String>>),
}

static CLIENT: OnceLock<Mutex<UnixStream>> = OnceLock::new();
static PENDING: OnceLock<Mutex<HashMap<u64, Pending>>> = OnceLock::new();
static NEXT_REQUEST: AtomicU64 = AtomicU64::new(1);

fn pending() -> &'static Mutex<HashMap<u64, Pending>> {
    PENDING.get_or_init(|| Mutex::new(HashMap::new()))
}

fn client_write<T: serde::Serialize>(value: &T) {
    let Some(client) = CLIENT.get() else {
        return;
    };
    let _ = encode_line(value, |bytes| {
        let mut stream = client.lock().unwrap_or_else(|e| e.into_inner());
        let _ = stream.write_all(bytes);
        let _ = stream.flush();
    });
}

fn next_request() -> u64 {
    NEXT_REQUEST.fetch_add(1, Ordering::Relaxed)
}

pub(crate) fn client_message(message: Message) {
    match message {
        Message::ReadLink(flow, reply) => {
            let id = next_request();
            pending()
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(id, Pending::Link(reply));
            client_write(&ClientOut::ReadLink { id, flow });
        }
        Message::RenderConfig(reply) => {
            let id = next_request();
            pending()
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(id, Pending::Render(reply));
            client_write(&ClientOut::RenderConfig { id });
        }
        Message::ReadHistory(profile, reply) => {
            let id = next_request();
            pending()
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(id, Pending::History(reply));
            client_write(&ClientOut::ReadHistory { id, profile });
        }
        Message::ReadVersion {
            id: profile,
            version,
            tx: reply,
        } => {
            let id = next_request();
            pending()
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(id, Pending::Version(reply));
            client_write(&ClientOut::ReadVersion {
                id,
                profile,
                version: &version,
            });
        }
        message => {
            client_write(&ClientOut::Message { message: &message });
        }
    }
}

pub(crate) fn client_clear_logs() {
    client_write(&ClientOut::Clear);
}

pub fn client_visible(visible: bool, page: Page) {
    client_write(&ClientOut::Visible { visible, page });
}

// `rev` is carried for wire debugging and future gap detection; the
// single writer thread per connection already orders delivery.
#[derive(serde::Deserialize)]
#[serde(tag = "op")]
#[allow(dead_code)]
enum WireIn {
    #[serde(rename = "ch_status")]
    Status {
        rev: u64,
        data: Box<crate::session::StatusMsg>,
    },
    #[serde(rename = "ch_rate")]
    Rate {
        rev: u64,
        data: crate::session::RateMsg,
    },
    #[serde(rename = "ch_groups")]
    Groups {
        rev: u64,
        data: crate::session::GroupsMsg,
    },
    #[serde(rename = "ch_providers")]
    Providers {
        rev: u64,
        data: crate::session::ProvidersMsg,
    },
    #[serde(rename = "ch_rules")]
    Rules {
        rev: u64,
        data: crate::session::RulesMsg,
    },
    #[serde(rename = "ch_logs")]
    Logs {
        rev: u64,
        data: crate::session::LogsMsg,
    },
    #[serde(rename = "ch_flows")]
    Flows {
        rev: u64,
        data: crate::session::FlowsMsg,
    },
    #[serde(rename = "ch_features")]
    Features {
        rev: u64,
        data: crate::session::FeaturesMsg,
    },
    #[serde(rename = "reply")]
    Reply { id: u64, value: serde_json::Value },
    #[serde(rename = "show")]
    Show { page: Option<Page>, checks: bool },
    #[serde(rename = "close")]
    Close,
    #[serde(other)]
    Unknown,
}

fn handle_server_message(line: &str) {
    let Ok(message) = serde_json::from_str::<WireIn>(line) else {
        return;
    };
    match message {
        WireIn::Status { data, .. } => crate::session::apply_remote_status(*data),
        WireIn::Rate { data, .. } => crate::session::apply_remote_rate(data),
        WireIn::Groups { data, .. } => crate::session::apply_remote_groups(data),
        WireIn::Providers { data, .. } => crate::session::apply_remote_providers(data),
        WireIn::Rules { data, .. } => crate::session::apply_remote_rules(data),
        WireIn::Logs { data, .. } => crate::session::apply_remote_logs(data),
        WireIn::Flows { data, .. } => crate::session::apply_remote_flows(data),
        WireIn::Features { data, .. } => crate::session::apply_remote_features(data),
        WireIn::Reply { id, value } => {
            let Some(pending_request) = pending()
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&id)
            else {
                return;
            };
            match pending_request {
                Pending::Link(sender) => {
                    if let Ok(result) = clashlite_common::from_json_value::<Option<String>>(&value)
                    {
                        let _ = sender.try_send(result);
                    }
                }
                Pending::Render(sender) => {
                    if let Ok(result) =
                        clashlite_common::from_json_value::<Result<String, String>>(&value)
                    {
                        let _ = sender.try_send(result);
                    }
                }
                Pending::History(sender) => {
                    if let Ok(result) = clashlite_common::from_json_value::<
                        Vec<crate::subscriptions::Version>,
                    >(&value)
                    {
                        let _ = sender.try_send(result);
                    }
                }
                Pending::Version(sender) => {
                    if let Ok(result) =
                        clashlite_common::from_json_value::<Result<String, String>>(&value)
                    {
                        let _ = sender.try_send(result);
                    }
                }
            }
        }
        WireIn::Show { page, checks } => {
            if checks {
                crate::session::request_checks();
            }
            if let Some(page) = page {
                crate::session::show_page(page);
            } else {
                crate::session::ask_show();
            }
        }
        WireIn::Close => crate::session::request_local_quit(),
        WireIn::Unknown => {}
    }
}

/// Connects this window process to an agent, launching it on first use.
pub fn connect(dir: &Path) -> Result<(), String> {
    let path = socket_path(dir);
    let mut spawned = false;
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        match UnixStream::connect(&path) {
            Ok(stream) => {
                let writer = stream.try_clone().map_err(|error| error.to_string())?;
                let _ = CLIENT.set(Mutex::new(writer));
                crate::platform::spawn_compact("agent-ipc-client", 512 * 1024, move || {
                    let mut reader = BufReader::new(stream);
                    let mut line = String::new();
                    loop {
                        line.clear();
                        match reader.read_line(&mut line) {
                            Ok(0) | Err(_) => break,
                            Ok(_) => {}
                        }
                        let trimmed = line.trim();
                        if !trimmed.is_empty() {
                            handle_server_message(trimmed);
                        }
                        if line.capacity() > 64 * 1024 {
                            line.clear();
                            line.shrink_to(16 * 1024);
                        }
                    }
                    // The agent closed its side or exited: do not leave a zombie window.
                    crate::session::request_local_quit();
                });
                client_write(&ClientOut::Hello);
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

    fn explicit_env<'a>(command: &'a Command, name: &str) -> Option<Option<&'a OsStr>> {
        command
            .get_envs()
            .find(|(key, _)| *key == OsStr::new(name))
            .map(|(_, value)| value)
    }

    #[test]
    fn agent_malloc_injected_only_when_space_efficient_unset() {
        for (inherited, injected) in [
            (None, true),
            (Some("0"), false),
            (Some("1"), false),
            (Some(""), false),
        ] {
            let mut command = Command::new("agent");
            inject_agent_malloc(&mut command, inherited.map(OsStr::new));
            let expected = injected.then_some(Some(OsStr::new("1")));
            assert_eq!(
                explicit_env(&command, MALLOC_SPACE_EFFICIENT),
                expected,
                "inherited={inherited:?}"
            );
            assert_eq!(
                explicit_env(&command, AGENT_MALLOC_MARKER),
                expected,
                "inherited={inherited:?}"
            );
        }
    }

    #[test]
    fn injected_agent_malloc_removed_for_helper_only_when_marked() {
        for (marker, removed) in [(Some("1"), true), (Some("0"), false), (None, false)] {
            let mut command = Command::new("helper");
            remove_injected_agent_malloc(&mut command, marker.map(OsStr::new));
            let expected = removed.then_some(None);
            assert_eq!(
                explicit_env(&command, MALLOC_SPACE_EFFICIENT),
                expected,
                "marker={marker:?}"
            );
            assert_eq!(
                explicit_env(&command, AGENT_MALLOC_MARKER),
                expected,
                "marker={marker:?}"
            );
        }
    }

    #[test]
    fn helper_restores_two_magazines_after_the_agent_override() {
        for (inherited, marker, expected) in [
            (Some("1"), Some("1"), true),
            (Some("1"), None, false),
            (Some("3"), Some("1"), true),
            (None, None, true),
            (Some("2"), None, false),
        ] {
            assert_eq!(
                helper_needs_two_magazines(inherited.map(OsStr::new), marker.map(OsStr::new)),
                expected,
                "inherited={inherited:?} marker={marker:?}"
            );
        }
    }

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

    /// P2 guardrail: typical agent IPC payloads round-trip through the
    /// exact wire shapes production uses (status envelope -> JSON line ->
    /// `WireIn`; `{"op": "message", ..}` -> `Message`). Allocation/time
    /// deltas are printed as the baseline for zero-intermediate-`Value`
    /// work; exact per-call figures need `--test-threads=1` because the
    /// counting allocator is process-wide. No socket or service thread is
    /// started and session state is only read (`rate_channel` snapshot).
    #[test]
    fn wire_codec_alloc_baseline() {
        let status_msg = crate::session::status_channel();
        let status_value = serde_json::to_value(&status_msg).expect("status payload");
        let rate_msg = crate::session::rate_channel();
        let rate_value = serde_json::to_value(&rate_msg).expect("rate payload");
        let status_line = serde_json::to_string(&Envelope {
            op: "ch_status",
            rev: 7,
            data: &status_msg,
        })
        .expect("status envelope");
        let bypass = vec!["10.0.0.0/24".to_owned(), "198.51.100.1".to_owned()];
        let control = Message::Bypass(bypass.clone());
        let decode_control = |line: &str| -> ClientReq {
            serde_json::from_str::<ClientReq>(line).expect("control message")
        };

        match serde_json::from_str::<WireIn>(&status_line) {
            Ok(WireIn::Status { rev, data }) => {
                assert_eq!(rev, 7);
                assert_eq!(
                    serde_json::to_value(&data).expect("decoded status payload"),
                    status_value
                );
            }
            _ => panic!("expected ch_status wire variant"),
        }
        let line = serde_json::to_string(&Envelope {
            op: "ch_rate",
            rev: 9,
            data: &rate_msg,
        })
        .expect("rate envelope");
        match serde_json::from_str::<WireIn>(&line) {
            Ok(WireIn::Rate { rev, data }) => {
                assert_eq!(rev, 9);
                assert_eq!(
                    serde_json::to_value(&data).expect("decoded rate payload"),
                    rate_value
                );
            }
            _ => panic!("expected ch_rate wire variant"),
        }
        let line = serde_json::to_string(&ClientOut::Message { message: &control })
            .expect("message envelope");
        match decode_control(&line) {
            ClientReq::Message {
                message: Message::Bypass(values),
            } => assert_eq!(values, bypass),
            _ => panic!("expected Bypass control message"),
        }
        let line = serde_json::to_string(&ClientOut::Message {
            message: &Message::Quit,
        })
        .expect("quit envelope");
        assert!(matches!(
            decode_control(&line),
            ClientReq::Message {
                message: Message::Quit
            }
        ));
        let line = serde_json::to_string(&ClientOut::Visible {
            visible: true,
            page: Page::Links,
        })
        .expect("visible envelope");
        assert!(matches!(
            decode_control(&line),
            ClientReq::Visible {
                visible: true,
                page: Some(Page::Links)
            }
        ));
        assert!(matches!(
            decode_control(r#"{"op":"bogus"}"#),
            ClientReq::Unknown
        ));
        let reply: Option<String> = Some("done".to_owned());
        let line = serde_json::to_string(&WireOut::Reply {
            id: 3,
            value: &reply,
        })
        .expect("reply");
        assert_eq!(line, r#"{"op":"reply","id":3,"value":"done"}"#);
        match serde_json::from_str::<WireIn>(&line) {
            Ok(WireIn::Reply { id, value }) => {
                assert_eq!(id, 3);
                assert_eq!(value, "done");
            }
            _ => panic!("expected reply wire variant"),
        }
        let line: String = serde_json::to_string(&WireOut::<()>::Show {
            page: None,
            checks: true,
        })
        .expect("show envelope");
        assert_eq!(line, r#"{"op":"show","page":null,"checks":true}"#);

        const CALLS: u64 = 200;
        // Reused buffer mirrors `write_line`/`client_write` streaming to a
        // socket: no fresh `String`/`Value` per call in the measured loop.
        let mut buf: Vec<u8> = Vec::with_capacity(8192);
        let (allocs0, reallocs0, bytes0) = crate::session::alloc_probe::alloc_snapshot();
        let start = std::time::Instant::now();
        let mut sink = 0usize;
        for _ in 0..CALLS {
            buf.clear();
            serde_json::to_writer(
                &mut buf,
                &Envelope {
                    op: "ch_rate",
                    rev: 9,
                    data: &rate_msg,
                },
            )
            .expect("rate envelope");
            sink = sink.wrapping_add(buf.len());
            let decoded = serde_json::from_slice::<WireIn>(&buf).expect("rate wire");
            assert!(matches!(decoded, WireIn::Rate { rev: 9, .. }));
            buf.clear();
            serde_json::to_writer(&mut buf, &ClientOut::Message { message: &control })
                .expect("message envelope");
            sink = sink.wrapping_add(buf.len());
            let decoded = serde_json::from_slice::<ClientReq>(&buf).expect("control wire");
            assert!(matches!(
                decoded,
                ClientReq::Message {
                    message: Message::Bypass(_)
                }
            ));
        }
        let elapsed_ms = start.elapsed().as_millis();
        let (allocs1, reallocs1, bytes1) = crate::session::alloc_probe::alloc_snapshot();
        let (allocs, reallocs, bytes) = (allocs1 - allocs0, reallocs1 - reallocs0, bytes1 - bytes0);
        eprintln!(
            "mac_lite_wire_codec_baseline: calls={CALLS} allocs_per_call={:.2} \
             reallocs_per_call={:.2} bytes_per_call={:.1} ms={elapsed_ms} sink={sink}",
            allocs as f64 / CALLS as f64,
            reallocs as f64 / CALLS as f64,
            bytes as f64 / CALLS as f64,
        );
        // Pre-P2 baseline (intermediate `Value` trees + `to_string`):
        // 30.00 allocs/call, 4222 B/call. Deserialising the owned payloads
        // still allocates, but streaming borrowed messages must stay well
        // under the old cost.
        assert!(
            allocs < CALLS * 15,
            "expected under 15 allocs/call, got {allocs} for {CALLS} calls"
        );
        assert!(
            bytes < CALLS * 2500,
            "expected under 2500 bytes/call, got {bytes} for {CALLS} calls"
        );
    }

    #[test]
    fn request_agent_quit_sends_quit_and_handles_missing_socket() {
        let dir = tempfile::tempdir().expect("tempdir");
        assert!(!request_agent_quit(dir.path()));

        let sock_dir = agent_dir(dir.path());
        std::fs::create_dir_all(&sock_dir).expect("sock dir");
        let sock = socket_path(dir.path());
        let listener = UnixListener::bind(&sock).expect("bind test socket");
        let sock_cleanup = sock.clone();
        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().expect("accept");
            let mut reader = BufReader::new(stream);
            let mut line = String::new();
            reader.read_line(&mut line).expect("read line");
            drop(listener);
            let _ = std::fs::remove_file(sock_cleanup);
            line
        });

        assert!(request_agent_quit(dir.path()));
        let received = server.join().expect("server thread");
        assert!(matches!(
            serde_json::from_str::<ClientReq>(received.trim()).expect("decode"),
            ClientReq::Message {
                message: Message::Quit
            }
        ));
    }
}
