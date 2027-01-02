//! Windows/Linux split between a background control process and the
//! short-lived UI process, mirroring `mac_lite` on macOS.
//!
//! The process that owns the service (`clashlite-agent`) keeps the kernel,
//! system proxy/TUN, service loop and the unified native tray alive. The UI
//! process (`clashlite`) attaches as a client, so exiting the UI never stops
//! the core.
//!
//! Transports: Linux reuses a private Unix domain socket inside the data
//! directory (same line protocol as `mac_lite`). Windows uses an
//! authenticated loopback TCP endpoint (`127.0.0.1:0`); the chosen port and a
//! 256-bit random token are written to a file inside the agent directory and
//! the client must present the token as its first line. No unsafe Win32 pipe
//! FFI is involved, and the TCP path is unit-testable on any host.

use crate::preferences::Page;
use crate::service::Message;
use std::{
    collections::HashMap,
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicU64, Ordering},
        mpsc::Sender,
    },
    time::{Duration, Instant},
};

/// A framed byte stream both transports share. `try_clone_box` mirrors
/// `try_clone` on the concrete socket types so one clone can be the writer
/// while the original is read.
trait StreamIo: Read + Write + Send {
    fn try_clone_box(&self) -> std::io::Result<Box<dyn StreamIo>>;
}

impl StreamIo for std::net::TcpStream {
    fn try_clone_box(&self) -> std::io::Result<Box<dyn StreamIo>> {
        Ok(Box::new(self.try_clone()?))
    }
}

#[cfg(unix)]
impl StreamIo for std::os::unix::net::UnixStream {
    fn try_clone_box(&self) -> std::io::Result<Box<dyn StreamIo>> {
        Ok(Box::new(self.try_clone()?))
    }
}

type Writer = Arc<Mutex<Box<dyn StreamIo>>>;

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

/// Private per-user directory holding the lock, endpoint and token files.
pub fn agent_dir(dir: &Path) -> PathBuf {
    dir.join("agent")
}

/// Lock directory for the short-lived UI (helper) process.
pub fn helper_dir(dir: &Path) -> PathBuf {
    dir.join("agent-ui")
}

pub fn endpoint_path(dir: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        agent_dir(dir).join("endpoint.json")
    }
    #[cfg(not(windows))]
    {
        agent_dir(dir).join("agent.sock")
    }
}

pub fn token_path(dir: &Path) -> PathBuf {
    agent_dir(dir).join("token")
}

/// Loopback TCP endpoint advertised to the UI process on Windows.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Endpoint {
    pub port: u16,
    pub token: String,
}

fn write_endpoint(dir: &Path, endpoint: &Endpoint) -> std::io::Result<()> {
    let root = agent_dir(dir);
    std::fs::create_dir_all(&root)?;
    std::fs::write(token_path(dir), &endpoint.token)?;
    let json = serde_json::to_vec(endpoint).map_err(std::io::Error::other)?;
    std::fs::write(endpoint_path(dir), json)
}

fn read_endpoint(dir: &Path) -> Option<Endpoint> {
    let raw = std::fs::read(endpoint_path(dir)).ok()?;
    serde_json::from_slice(&raw).ok()
}

/// 256 bits of OS randomness as hex. Falls back to a time/pid mix only if
/// the OS RNG is unavailable, which keeps startup from ever hard-failing.
fn random_token() -> String {
    let mut bytes = [0u8; 32];
    if getrandom::fill(&mut bytes).is_err() {
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
            ^ u128::from(std::process::id()) << 64;
        for (index, byte) in bytes.iter_mut().enumerate() {
            *byte = ((seed >> (index % 16 * 8)) & 0xff) as u8 ^ (index as u8).wrapping_mul(31);
        }
    }
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[derive(serde::Serialize, serde::Deserialize)]
struct AuthLine<'a> {
    op: &'static str,
    token: &'a str,
}

/// Validates the mandatory first line on the TCP transport: `{"op":"auth",
/// "token":"<hex>"}`. Anything else (or a wrong token) rejects the client.
fn authenticate(reader: &mut impl BufRead, expected: &str) -> bool {
    let mut line = String::new();
    loop {
        line.clear();
        match reader.read_line(&mut line) {
            Ok(0) | Err(_) => return false,
            Ok(_) if line.trim().is_empty() => continue,
            Ok(_) => break,
        }
    }
    match serde_json::from_str::<AuthRequest>(line.trim()) {
        Ok(request) => request.token == expected,
        Err(_) => false,
    }
}

#[derive(serde::Deserialize)]
struct AuthRequest {
    #[allow(dead_code)]
    op: String,
    token: String,
}

fn auth_line(token: &str) -> String {
    serde_json::to_string(&AuthLine { op: "auth", token }).unwrap_or_default()
}

/// Connects to the agent endpoint, presenting the token first on TCP
/// transports. Unix-socket authorization is the socket file permissions.
fn connect_authenticated(dir: &Path) -> std::io::Result<Box<dyn StreamIo>> {
    #[cfg(windows)]
    {
        let endpoint = read_endpoint(dir)
            .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "no endpoint"))?;
        let mut stream = std::net::TcpStream::connect(("127.0.0.1", endpoint.port))?;
        stream.write_all(auth_line(&endpoint.token).as_bytes())?;
        stream.write_all(b"\n")?;
        stream.flush()?;
        Ok(Box::new(stream))
    }
    #[cfg(all(unix, not(windows)))]
    {
        Ok(Box::new(std::os::unix::net::UnixStream::connect(
            endpoint_path(dir),
        )?))
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = dir;
        Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "no agent transport",
        ))
    }
}

/// Whether an agent for `dir` is accepting authenticated connections.
pub fn agent_available(dir: &Path) -> bool {
    connect_authenticated(dir).is_ok()
}

/// Asks a running agent to stop cleanly and waits briefly for its endpoint
/// to disappear.
pub fn request_agent_quit(dir: &Path) -> bool {
    let Ok(mut stream) = connect_authenticated(dir) else {
        return false;
    };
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
        if !agent_available(dir) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    true
}

fn env_page() -> Option<Page> {
    std::env::var("CLASH_LITE_PAGE")
        .ok()
        .and_then(|value| serde_json::from_value(serde_json::Value::String(value)).ok())
}

pub fn initial_page() -> Option<Page> {
    env_page()
}

pub fn initial_checks() -> bool {
    std::env::var_os("CLASH_LITE_CHECKS").is_some_and(|value| value == "1")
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

const EXE_SUFFIX: &str = if cfg!(windows) { ".exe" } else { "" };

fn sibling_exe(name: &str) -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let candidate = exe.parent()?.join(format!("{name}{EXE_SUFFIX}"));
    candidate.is_file().then_some(candidate)
}

/// Returns the sibling standalone agent executable when packaged beside the
/// UI binary.
pub fn standalone_agent_exe() -> Option<PathBuf> {
    sibling_exe("clashlite-agent")
}

fn spawn_detached(executable: &Path, dir: &Path, role: &str, args: &[std::ffi::OsString]) {
    let mut command = Command::new(executable);
    command
        .env("CLASH_LITE_ROLE", role)
        .env("CLASH_LITE_DATA_DIR", dir)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW so the UI/agent never flashes a console.
        command.creation_flags(0x0800_0000);
    }
    let _ = command.spawn();
}

fn spawn_with_exe(executable: &Path, dir: &Path) -> bool {
    if !executable.is_file() {
        return false;
    }
    spawn_detached(
        executable,
        dir,
        "agent",
        &[
            std::ffi::OsString::from("--data-dir"),
            dir.as_os_str().to_owned(),
        ],
    );
    true
}

/// Spawns the sibling `clashlite-agent` (`.exe` on Windows) detached.
/// Returns `false` cleanly when the binary is not packaged beside this
/// executable (e.g. dev `cargo run --bin clashlite`).
pub fn spawn_agent(dir: &Path) -> bool {
    let Some(exe) = standalone_agent_exe() else {
        return false;
    };
    spawn_with_exe(&exe, dir)
}

/// Spawns the sibling `clashlite` UI process attached as a client to the
/// running agent: `--data-dir <dir>` plus optional `--page <id>`. The saved
/// `ui_backend` preference is resolved by the UI process itself. Returns
/// `false` when no sibling UI binary exists.
pub fn spawn_ui(dir: &Path, page: Option<Page>) -> bool {
    let Some(exe) = sibling_exe("clashlite") else {
        return false;
    };
    let mut args = vec![
        std::ffi::OsString::from("--data-dir"),
        dir.as_os_str().to_owned(),
    ];
    if let Some(page) = page
        && let Ok(value) = serde_json::to_value(page)
        && let Some(page_id) = value.as_str()
    {
        args.push(std::ffi::OsString::from("--page"));
        args.push(std::ffi::OsString::from(page_id));
    }
    // The UI process also honours the env page (parity with macOS helpers).
    let mut command = Command::new(&exe);
    command
        .env("CLASH_LITE_ROLE", "helper")
        .env("CLASH_LITE_DATA_DIR", dir)
        .args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    command.spawn().is_ok()
}

/// Whether any UI process is currently attached to this agent.
pub fn has_client() -> bool {
    !connections()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .is_empty()
}

pub fn start_agent_server(dir: PathBuf, tx: Sender<Message>) {
    let _ = SERVICE_TX.set(tx);
    let root = agent_dir(&dir);
    let _ = std::fs::create_dir_all(&root);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700));
    }
    #[cfg(windows)]
    start_tcp_server(&dir);
    #[cfg(all(unix, not(windows)))]
    start_unix_server(&dir);
    #[cfg(not(any(windows, unix)))]
    let _ = &dir;
}

#[cfg(windows)]
fn start_tcp_server(dir: &Path) {
    let listener = match std::net::TcpListener::bind(("127.0.0.1", 0)) {
        Ok(listener) => listener,
        Err(_) => return,
    };
    let port = listener.local_addr().map(|addr| addr.port()).unwrap_or(0);
    if port == 0 {
        return;
    }
    let token = random_token();
    let endpoint = Endpoint { port, token };
    if write_endpoint(dir, &endpoint).is_err() {
        return;
    }
    crate::platform::spawn_compact("agent-ipc-accept", 256 * 1024, move || {
        for stream in listener.incoming().flatten() {
            let token = endpoint.token.clone();
            crate::platform::spawn_compact("agent-ipc-read", 512 * 1024, move || {
                serve_connection(Box::new(stream), Some(token));
            });
        }
    });
}

#[cfg(all(unix, not(windows)))]
fn start_unix_server(dir: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let path = endpoint_path(dir);
    let _ = std::fs::remove_file(&path);
    let listener = match std::os::unix::net::UnixListener::bind(&path) {
        Ok(listener) => listener,
        Err(_) => return,
    };
    let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    crate::platform::spawn_compact("agent-ipc-accept", 256 * 1024, move || {
        for stream in listener.incoming().flatten() {
            crate::platform::spawn_compact("agent-ipc-read", 512 * 1024, move || {
                serve_connection(Box::new(stream), None);
            });
        }
    });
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

fn serve_connection(stream: Box<dyn StreamIo>, expected_token: Option<String>) {
    let id = NEXT_CONNECTION.fetch_add(1, Ordering::Relaxed);
    let writer_stream = match stream.try_clone_box() {
        Ok(writer) => writer,
        Err(_) => return,
    };
    let mut reader = BufReader::new(stream);
    if let Some(expected) = &expected_token
        && !authenticate(&mut reader, expected)
    {
        return;
    }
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
/// wait until the window actually shows their page.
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

/// Asks every attached UI process to exit cleanly (the agent keeps running).
pub fn close_helpers() {
    let message: WireOut<'static, ()> = WireOut::Close;
    let list = connections().lock().unwrap_or_else(|e| e.into_inner());
    for (_, writer) in list.iter() {
        let _ = write_line(writer, &message);
    }
}

/// Shows the attached UI at the requested page. Only when no UI process is
/// attached does the agent spawn one.
pub fn show_helper(page: Option<Page>, checks: bool) {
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
        let _ = spawn_ui(&crate::session::data_dir(), page);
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

static CLIENT: OnceLock<Mutex<Box<dyn StreamIo>>> = OnceLock::new();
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

/// Connects this UI process to an agent, launching it on first use.
pub fn connect(dir: &Path) -> Result<(), String> {
    let mut spawned = false;
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        match connect_authenticated(dir) {
            Ok(stream) => {
                let writer = stream.try_clone_box().map_err(|error| error.to_string())?;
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
                    // The agent closed its side or exited: do not leave a
                    // zombie window process behind.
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

    #[test]
    fn agent_paths_live_under_agent_dir() {
        let dir = Path::new("/data");
        assert_eq!(agent_dir(dir), Path::new("/data/agent"));
        assert!(endpoint_path(dir).starts_with(agent_dir(dir)));
        assert!(token_path(dir).starts_with(agent_dir(dir)));
        assert!(helper_dir(dir).starts_with(dir));
        assert_ne!(helper_dir(dir), agent_dir(dir));
    }

    #[test]
    fn tokens_are_256bit_hex_and_vary() {
        let first = random_token();
        let second = random_token();
        assert_eq!(first.len(), 64);
        assert!(first.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(first, second);
    }

    #[test]
    fn endpoint_file_roundtrips_port_and_token() {
        let dir = tempfile::tempdir().expect("tempdir");
        let endpoint = Endpoint {
            port: 49152,
            token: "ab".repeat(32),
        };
        write_endpoint(dir.path(), &endpoint).expect("write endpoint");
        assert_eq!(read_endpoint(dir.path()), Some(endpoint));
        assert!(token_path(dir.path()).is_file());
    }

    #[test]
    fn auth_rejects_wrong_token_and_accepts_correct_one() {
        let token = random_token();
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("bind");
        let addr = listener.local_addr().expect("addr");
        let server_token = token.clone();
        let server = std::thread::spawn(move || {
            let mut verdicts = Vec::new();
            for _ in 0..2 {
                let (stream, _) = listener.accept().expect("accept");
                let mut reader = BufReader::new(stream);
                verdicts.push(authenticate(&mut reader, &server_token));
            }
            verdicts
        });

        let mut wrong = std::net::TcpStream::connect(addr).expect("connect wrong");
        wrong
            .write_all(format!("{}\n", auth_line("00".repeat(32).as_str())).as_bytes())
            .expect("write wrong");
        let mut right = std::net::TcpStream::connect(addr).expect("connect right");
        right
            .write_all(format!("{}\n", auth_line(&token)).as_bytes())
            .expect("write right");

        assert_eq!(server.join().expect("server"), vec![false, true]);
    }

    #[test]
    fn serve_connection_drops_unauthenticated_client() {
        let token = random_token();
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("bind");
        let addr = listener.local_addr().expect("addr");
        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().expect("accept");
            serve_connection(Box::new(stream), Some(token));
        });

        let mut client = std::net::TcpStream::connect(addr).expect("connect");
        client
            .set_read_timeout(Some(Duration::from_secs(5)))
            .expect("timeout");
        client
            .write_all(format!("{}\n", auth_line("ff".repeat(32).as_str())).as_bytes())
            .expect("write");
        let mut buf = [0u8; 1];
        // The server must close the connection without serving channels.
        assert_eq!(client.read(&mut buf).expect("read"), 0);
        server.join().expect("server thread");
    }

    #[test]
    fn spawn_agent_is_false_without_sibling_binary() {
        let dir = tempfile::tempdir().expect("tempdir");
        let missing = dir.path().join("clashlite-agent");
        assert!(!spawn_with_exe(&missing, dir.path()));
        // In the lib test harness there is no packaged sibling agent.
        if standalone_agent_exe().is_none() {
            assert!(!spawn_agent(dir.path()));
        }
        assert!(!agent_available(dir.path()));
    }

    #[test]
    fn wire_shapes_match_mac_lite_contract() {
        // Authenticated TCP still speaks the mac_lite line protocol.
        let line = serde_json::to_string(&ClientOut::Message {
            message: &Message::Quit,
        })
        .expect("quit envelope");
        assert!(matches!(
            serde_json::from_str::<ClientReq>(&line).expect("decode"),
            ClientReq::Message {
                message: Message::Quit
            }
        ));
        let line = serde_json::to_string(&WireOut::<()>::Close).expect("close envelope");
        assert_eq!(line, r#"{"op":"close"}"#);
        assert!(matches!(
            serde_json::from_str::<WireIn>(&line).expect("decode"),
            WireIn::Close
        ));
        let auth = auth_line("tok");
        let parsed: AuthRequest = serde_json::from_str(&auth).expect("auth");
        assert_eq!(parsed.token, "tok");
    }

    #[test]
    fn toggle_lite_close_routes_to_local_quit() {
        // The agent expresses "exit the UI only" as WireOut::Close; the
        // client maps it to a local quit and never to Message::Quit, so the
        // service (and core) in the agent process keeps running.
        assert!(matches!(
            serde_json::from_str::<WireIn>(r#"{"op":"close"}"#).expect("decode"),
            WireIn::Close
        ));
        let quit = serde_json::to_string(&ClientOut::Message {
            message: &Message::Quit,
        })
        .expect("quit");
        assert!(matches!(
            serde_json::from_str::<ClientReq>(&quit).expect("decode"),
            ClientReq::Message {
                message: Message::Quit
            }
        ));
    }
}
