//! macOS split between a background control process and short-lived windows.
//!
//! The process that owns the service keeps the kernel, proxy and tray alive.
//! Windows talk to it through a private, per-user Unix socket in the data
//! directory using the shared `agent_ipc` wire protocol.

use crate::agent_ipc::{self, ClientOut};
use crate::preferences::Page;
use crate::service::Message;
use std::{
    ffi::OsStr,
    io::{BufReader, Write},
    os::unix::net::{UnixListener, UnixStream},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Arc, mpsc::Sender},
    time::{Duration, Instant},
};

pub(crate) use crate::agent_ipc::{client_clear_logs, client_message};
pub use crate::agent_ipc::{client_visible, close_helpers};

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
/// and waits briefly for it to shut down.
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

pub fn initial_page() -> Option<Page> {
    std::env::var("CLASH_LITE_PAGE")
        .ok()
        .and_then(|value| serde_json::from_value(serde_json::Value::String(value)).ok())
}

pub fn initial_checks() -> bool {
    std::env::var_os("CLASH_LITE_CHECKS").is_some_and(|value| value == "1")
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
        if helper_needs_two_magazines(
            std::env::var_os("MallocMaxMagazines").as_deref(),
            std::env::var_os(AGENT_MAX_MAGAZINES_MARKER).as_deref(),
        ) {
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
    agent_ipc::bind_service(tx);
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
        accept_in_threads(listener, move |stream| {
            let Ok(writer) = stream.try_clone() else {
                return;
            };
            agent_ipc::serve_reader(BufReader::new(Box::new(stream)), Box::new(writer));
        });
    });
}

fn accept_in_threads(listener: UnixListener, handle: impl Fn(UnixStream) + Send + Sync + 'static) {
    let handle = Arc::new(handle);
    for stream in listener.incoming().flatten() {
        let handle = Arc::clone(&handle);
        crate::platform::spawn_compact("agent-ipc-read", 512 * 1024, move || handle(stream));
    }
}

pub fn show_helper(page: Option<Page>, checks: bool) {
    if !agent_ipc::broadcast_show(page, checks) {
        spawn_helper(&crate::session::data_dir(), page, checks);
    }
}

/// Connects this window process to an agent, launching it on first use.
pub fn connect(dir: &Path) -> Result<(), String> {
    let path = socket_path(dir);
    let mut spawned = false;
    let mut backoff_ms = 10u64;
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        match UnixStream::connect(&path) {
            Ok(stream) => return agent_ipc::attach_client(Box::new(stream)),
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
    use std::io::{BufRead, Read};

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
        let parsed: serde_json::Value =
            serde_json::from_str(received.trim()).expect("decode quit payload");
        assert_eq!(parsed["op"], "message");
        assert_eq!(parsed["message"], "Quit");
    }
}
