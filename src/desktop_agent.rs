//! Windows/Linux split between a background control process and the
//! short-lived UI process, sharing the `agent_ipc` wire protocol with
//! `mac_lite`.
//!
//! Transports: Linux reuses a private Unix domain socket inside the data
//! directory. Windows uses an authenticated loopback TCP endpoint
//! (`127.0.0.1:0`) paired with a 256-bit random token written to the agent
//! directory.

use crate::agent_ipc::{self, ClientOut, StreamIo};
use crate::preferences::Page;
use crate::service::Message;
use std::{
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc::Sender,
    time::{Duration, Instant},
};

#[cfg(any(windows, target_os = "linux"))]
pub(crate) use crate::agent_ipc::{client_clear_logs, client_message};
pub use crate::agent_ipc::{client_visible, close_helpers, has_client};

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
/// the OS RNG is unavailable.
fn random_token() -> String {
    let mut bytes = [0u8; 32];
    if getrandom::fill(&mut bytes).is_err() {
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
            ^ u128::from(std::process::id());
        for (idx, slot) in bytes.iter_mut().enumerate() {
            *slot = ((seed >> ((idx % 16) * 8)) as u8).wrapping_add(idx as u8);
        }
    }
    clashlite_common::hex_encode(&bytes)
}

#[derive(serde::Serialize, serde::Deserialize)]
struct AuthLine<'a> {
    op: &'static str,
    token: &'a str,
}

/// Validates the mandatory first line on the TCP transport: `{"op":"auth",
/// "token":"<hex>"}`.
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

/// Connects to the agent endpoint, presenting the token first on TCP transports.
fn connect_authenticated(dir: &Path) -> std::io::Result<Box<dyn StreamIo>> {
    #[cfg(windows)]
    {
        let endpoint = read_endpoint(dir)
            .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "no endpoint"))?;
        let mut stream = std::net::TcpStream::connect(("127.0.0.1", endpoint.port))?;
        let _ = stream.set_nodelay(true);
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

pub fn agent_available(dir: &Path) -> bool {
    connect_authenticated(dir).is_ok()
}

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

pub fn initial_page() -> Option<Page> {
    std::env::var("CLASH_LITE_PAGE")
        .ok()
        .and_then(|value| serde_json::from_value(serde_json::Value::String(value)).ok())
}

pub fn initial_checks() -> bool {
    std::env::var_os("CLASH_LITE_CHECKS").is_some_and(|value| value == "1")
}

const EXE_SUFFIX: &str = if cfg!(windows) { ".exe" } else { "" };

fn sibling_exe(name: &str) -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let candidate = exe.parent()?.join(format!("{name}{EXE_SUFFIX}"));
    candidate.is_file().then_some(candidate)
}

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

pub fn spawn_agent(dir: &Path) -> bool {
    let Some(exe) = standalone_agent_exe() else {
        return false;
    };
    spawn_with_exe(&exe, dir)
}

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

pub fn start_agent_server(dir: PathBuf, tx: Sender<Message>) {
    agent_ipc::bind_service(tx);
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
            let _ = stream.set_nodelay(true);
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

fn serve_connection(stream: Box<dyn StreamIo>, expected_token: Option<String>) {
    let Ok(writer_stream) = stream.try_clone_box() else {
        return;
    };
    let mut reader = BufReader::new(stream);
    if let Some(expected) = &expected_token
        && !authenticate(&mut reader, expected)
    {
        return;
    }
    agent_ipc::serve_reader(reader, writer_stream);
}

pub fn show_helper(page: Option<Page>, checks: bool) {
    if !agent_ipc::broadcast_show(page, checks) {
        let _ = spawn_ui(&crate::session::data_dir(), page);
    }
}

/// Connects this UI process to an agent, launching it on first use.
pub fn connect(dir: &Path) -> Result<(), String> {
    let mut spawned = false;
    let mut backoff_ms = 10u64;
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        match connect_authenticated(dir) {
            Ok(stream) => return agent_ipc::attach_client(stream),
            Err(_) if !spawned => {
                spawned = true;
                spawn_agent(dir);
            }
            Err(_) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(backoff_ms));
                backoff_ms = (backoff_ms * 2).min(50);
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
    fn agent_paths_live_under_agent_dir() {
        let root = Path::new("/tmp/clashlite-test");
        assert_eq!(agent_dir(root), root.join("agent"));
        assert_eq!(helper_dir(root), root.join("agent-ui"));
        assert_eq!(token_path(root), root.join("agent").join("token"));
        assert!(endpoint_path(root).starts_with(agent_dir(root)));
    }

    #[test]
    fn tokens_are_256bit_hex_and_vary() {
        let a = random_token();
        let b = random_token();
        assert_eq!(a.len(), 64);
        assert!(a.bytes().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(a, b);
    }

    #[test]
    fn endpoint_file_roundtrips_port_and_token() {
        let dir = tempfile::tempdir().expect("tempdir");
        let ep = Endpoint {
            port: 49152,
            token: random_token(),
        };
        write_endpoint(dir.path(), &ep).expect("write endpoint");
        assert_eq!(read_endpoint(dir.path()).as_ref(), Some(&ep));
        assert_eq!(
            std::fs::read_to_string(token_path(dir.path())).expect("read token"),
            ep.token
        );
    }

    #[test]
    fn auth_rejects_wrong_token_and_accepts_correct_one() {
        let expected = random_token();
        let good = format!("{}\n", auth_line(&expected));
        assert!(authenticate(
            &mut BufReader::new(good.as_bytes()),
            &expected
        ));

        let bad = format!("{}\n", auth_line("00".repeat(32).as_str()));
        assert!(!authenticate(
            &mut BufReader::new(bad.as_bytes()),
            &expected
        ));
        assert!(!authenticate(
            &mut BufReader::new(&b"not json\n"[..]),
            &expected
        ));
        assert!(!authenticate(&mut BufReader::new(&b""[..]), &expected));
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
        assert_eq!(client.read(&mut buf).expect("read"), 0);
        server.join().expect("server thread");
    }

    #[test]
    fn spawn_agent_is_false_without_sibling_binary() {
        let dir = tempfile::tempdir().expect("tempdir");
        let missing = dir.path().join("clashlite-agent");
        assert!(!spawn_with_exe(&missing, dir.path()));
        if standalone_agent_exe().is_none() {
            assert!(!spawn_agent(dir.path()));
        }
        assert!(!agent_available(dir.path()));
    }
}
