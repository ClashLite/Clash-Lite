//! Privileged Windows TUN helper client/server over authenticated loopback TCP.
//!
//! Keeps the main desktop process (`clashlite`) and background agent
//! (`clashlite-agent`) running unprivileged while delegating TUN core launch
//! and network restoration to a separately installed Windows Service
//! (`ClashLiteTunHelper`) speaking a versioned protocol (`HELPER_PROTO_VERSION`).
//!
//! The transport, authentication, version negotiation and disconnect-recovery
//! state machine are platform-neutral so they run under unit tests on every OS.

use clashlite_common::helper_proto::{
    HELPER_PROTO_VERSION, HelperAuth, HelperEndpoint, HelperRequest, HelperResponse, HelperStatus,
    MAX_FRAME_BYTES, TunLaunchSpec, constant_time_eq, decode_frame, encode_frame,
};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// Windows service name for the privileged TUN helper.
pub const SERVICE_NAME: &str = "ClashLiteTunHelper";

/// Endpoint descriptor file inside the helper runtime directory.
pub const ENDPOINT_FILE: &str = "helper-endpoint.json";

const IO_TIMEOUT: Duration = Duration::from_secs(5);

/// Backend hook implemented by the privileged TUN helper process (and mocked in tests).
pub trait TunBackend: Send + Sync + 'static {
    fn start_tun(&self, spec: TunLaunchSpec) -> Result<(), String>;
    fn stop_tun(&self, epoch: u64) -> Result<(), String>;
    fn restore_network(&self) -> Result<(), String>;
    fn status(&self) -> HelperStatus;
}

/// Generates a 256-bit hex session token.
fn random_token() -> std::io::Result<String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|_| std::io::Error::other("rng_failed"))?;
    Ok(clashlite_common::hex_encode(&bytes))
}

/// Default directory where the Windows helper advertises its endpoint descriptor.
pub fn default_helper_dir() -> PathBuf {
    #[cfg(windows)]
    {
        if let Some(base) = std::env::var_os("ProgramData") {
            return PathBuf::from(base).join("ClashLite").join("helper");
        }
    }
    dirs::data_local_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("ClashLite")
        .join("helper")
}

pub fn endpoint_path(dir: &Path) -> PathBuf {
    dir.join(ENDPOINT_FILE)
}

pub fn read_endpoint(dir: &Path) -> Option<HelperEndpoint> {
    let bytes = std::fs::read(endpoint_path(dir)).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn write_endpoint(dir: &Path, endpoint: &HelperEndpoint) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let path = endpoint_path(dir);
    let tmp = dir.join(format!("{ENDPOINT_FILE}.tmp"));
    let data = serde_json::to_vec(endpoint).map_err(std::io::Error::other)?;
    std::fs::write(&tmp, data)?;
    std::fs::rename(tmp, path)
}

/// Authenticated loopback TCP server run inside the privileged helper service.
pub struct HelperServer {
    endpoint: HelperEndpoint,
    dir: PathBuf,
    stop: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl HelperServer {
    /// Starts listening on `127.0.0.1:0` and publishes `helper-endpoint.json` in `dir`.
    pub fn start(dir: PathBuf, backend: Arc<dyn TunBackend>) -> std::io::Result<Self> {
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        listener.set_nonblocking(true)?;
        let port = listener.local_addr()?.port();
        let token = random_token()?;
        let endpoint = HelperEndpoint {
            port,
            token: token.clone(),
            protocol: HELPER_PROTO_VERSION,
        };
        write_endpoint(&dir, &endpoint)?;

        let stop = Arc::new(AtomicBool::new(false));
        let stop_flag = Arc::clone(&stop);
        let handle = std::thread::Builder::new()
            .name("tun-helper-server".into())
            .spawn(move || {
                while !stop_flag.load(Ordering::Relaxed) {
                    match listener.accept() {
                        Ok((stream, _)) => {
                            let b = Arc::clone(&backend);
                            let expected = token.clone();
                            let _ = std::thread::Builder::new()
                                .name("tun-helper-conn".into())
                                .spawn(move || handle_connection(stream, &expected, b.as_ref()));
                        }
                        Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                            std::thread::sleep(Duration::from_millis(15));
                        }
                        Err(_) => break,
                    }
                }
            })?;

        Ok(Self {
            endpoint,
            dir,
            stop,
            handle: Some(handle),
        })
    }

    pub fn endpoint(&self) -> &HelperEndpoint {
        &self.endpoint
    }

    pub fn shutdown(mut self) {
        self.stop_inner();
    }

    fn stop_inner(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
        let _ = std::fs::remove_file(endpoint_path(&self.dir));
    }
}

impl Drop for HelperServer {
    fn drop(&mut self) {
        self.stop_inner();
    }
}

fn read_bounded_line(reader: &mut impl BufRead) -> std::io::Result<Option<Vec<u8>>> {
    let mut buf = Vec::new();
    let mut limited = reader.take((MAX_FRAME_BYTES + 1) as u64);
    let n = limited.read_until(b'\n', &mut buf)?;
    if n == 0 {
        return Ok(None);
    }
    if buf.len() > MAX_FRAME_BYTES {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "frame_too_large",
        ));
    }
    Ok(Some(buf))
}

fn write_response(stream: &mut TcpStream, resp: &HelperResponse) -> std::io::Result<()> {
    let frame =
        encode_frame(resp).map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    stream.write_all(&frame)?;
    stream.flush()
}

fn handle_connection(mut stream: TcpStream, expected_token: &str, backend: &dyn TunBackend) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(IO_TIMEOUT));
    let _ = stream.set_write_timeout(Some(IO_TIMEOUT));
    let Ok(read_half) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(read_half);

    let Ok(Some(auth_line)) = read_bounded_line(&mut reader) else {
        return;
    };
    let Ok(auth) = decode_frame::<HelperAuth>(&auth_line) else {
        let _ = write_response(
            &mut stream,
            &HelperResponse::err("invalid_auth", "malformed auth frame"),
        );
        return;
    };
    if !constant_time_eq(auth.token.as_bytes(), expected_token.as_bytes()) {
        let _ = write_response(
            &mut stream,
            &HelperResponse::err("unauthorized", "invalid helper session token"),
        );
        return;
    }
    if auth.protocol != HELPER_PROTO_VERSION {
        let _ = write_response(
            &mut stream,
            &HelperResponse::protocol_mismatch(HELPER_PROTO_VERSION, auth.protocol),
        );
        return;
    }
    if write_response(&mut stream, &HelperResponse::Ok).is_err() {
        return;
    }

    let mut started_epoch: Option<u64> = None;
    loop {
        let line = match read_bounded_line(&mut reader) {
            Ok(Some(line)) => line,
            Ok(None) => break,
            Err(err) if err.kind() == std::io::ErrorKind::InvalidData => {
                let _ = write_response(
                    &mut stream,
                    &HelperResponse::err("frame_too_large", "request exceeds frame limit"),
                );
                break;
            }
            Err(_) => break,
        };
        let req = match decode_frame::<HelperRequest>(&line) {
            Ok(req) => req,
            Err(_) => {
                let _ = write_response(
                    &mut stream,
                    &HelperResponse::err("invalid_request", "malformed request frame"),
                );
                continue;
            }
        };
        let resp = match req {
            HelperRequest::Ping => {
                let st = backend.status();
                HelperResponse::Pong {
                    protocol: st.protocol,
                    helper_version: st.helper_version,
                    tun_active: st.tun_active,
                }
            }
            HelperRequest::Status => HelperResponse::Status(backend.status()),
            HelperRequest::StartTun(spec) => {
                let epoch = spec.epoch;
                match backend.start_tun(spec) {
                    Ok(()) => {
                        started_epoch = Some(epoch);
                        HelperResponse::Ok
                    }
                    Err(msg) => HelperResponse::err("start_failed", msg),
                }
            }
            HelperRequest::StopTun { epoch } => match backend.stop_tun(epoch) {
                Ok(()) => {
                    if started_epoch == Some(epoch) {
                        started_epoch = None;
                    }
                    HelperResponse::Ok
                }
                Err(msg) => HelperResponse::err("stop_failed", msg),
            },
            HelperRequest::RestoreNetwork => match backend.restore_network() {
                Ok(()) => HelperResponse::Ok,
                Err(msg) => HelperResponse::err("restore_failed", msg),
            },
        };
        if write_response(&mut stream, &resp).is_err() {
            break;
        }
    }

    // If the controlling client died while a TUN session was active, roll back
    // the core and restore network routes/DNS automatically.
    if let Some(epoch) = started_epoch {
        let _ = backend.stop_tun(epoch);
        let _ = backend.restore_network();
    }
}

/// Client connection to the privileged TUN helper service.
pub struct HelperClient {
    stream: TcpStream,
    reader: BufReader<TcpStream>,
}

impl HelperClient {
    pub fn connect_dir(dir: &Path) -> Result<Self, String> {
        let ep = read_endpoint(dir).ok_or_else(|| "helper_not_running".to_owned())?;
        Self::connect(&ep)
    }

    pub fn connect(endpoint: &HelperEndpoint) -> Result<Self, String> {
        Self::connect_with_protocol(endpoint, HELPER_PROTO_VERSION)
    }

    pub fn connect_with_protocol(endpoint: &HelperEndpoint, protocol: u32) -> Result<Self, String> {
        let addr = SocketAddr::from(([127, 0, 0, 1], endpoint.port));
        let mut stream =
            TcpStream::connect_timeout(&addr, IO_TIMEOUT).map_err(|e| format!("connect: {e}"))?;
        let _ = stream.set_read_timeout(Some(IO_TIMEOUT));
        let _ = stream.set_write_timeout(Some(IO_TIMEOUT));
        let read_half = stream
            .try_clone()
            .map_err(|e| format!("clone_stream: {e}"))?;
        let mut reader = BufReader::new(read_half);

        let auth = HelperAuth {
            token: endpoint.token.clone(),
            protocol,
        };
        let frame = encode_frame(&auth).map_err(str::to_owned)?;
        stream
            .write_all(&frame)
            .and_then(|()| stream.flush())
            .map_err(|e| format!("write_auth: {e}"))?;

        let line = read_bounded_line(&mut reader)
            .map_err(|e| format!("read_auth: {e}"))?
            .ok_or_else(|| "auth_eof".to_owned())?;
        let resp: HelperResponse = decode_frame(&line).map_err(str::to_owned)?;
        match resp {
            HelperResponse::Ok => Ok(Self { stream, reader }),
            HelperResponse::Err { code, message } => Err(format!("{code}: {message}")),
            other => Err(format!("unexpected_auth_response: {other:?}")),
        }
    }

    pub fn request(&mut self, req: &HelperRequest) -> Result<HelperResponse, String> {
        let frame = encode_frame(req).map_err(str::to_owned)?;
        self.stream
            .write_all(&frame)
            .and_then(|()| self.stream.flush())
            .map_err(|e| format!("write_req: {e}"))?;
        let line = read_bounded_line(&mut self.reader)
            .map_err(|e| format!("read_resp: {e}"))?
            .ok_or_else(|| "resp_eof".to_owned())?;
        decode_frame(&line).map_err(str::to_owned)
    }

    pub fn ping(&mut self) -> Result<HelperResponse, String> {
        self.request(&HelperRequest::Ping)
    }

    pub fn status(&mut self) -> Result<HelperStatus, String> {
        match self.request(&HelperRequest::Status)? {
            HelperResponse::Status(st) => Ok(st),
            HelperResponse::Err { code, message } => Err(format!("{code}: {message}")),
            other => Err(format!("unexpected_status_response: {other:?}")),
        }
    }

    pub fn start_tun(&mut self, spec: TunLaunchSpec) -> Result<(), String> {
        match self.request(&HelperRequest::StartTun(spec))? {
            HelperResponse::Ok => Ok(()),
            HelperResponse::Err { code, message } => Err(format!("{code}: {message}")),
            other => Err(format!("unexpected_start_response: {other:?}")),
        }
    }

    pub fn stop_tun(&mut self, epoch: u64) -> Result<(), String> {
        match self.request(&HelperRequest::StopTun { epoch })? {
            HelperResponse::Ok => Ok(()),
            HelperResponse::Err { code, message } => Err(format!("{code}: {message}")),
            other => Err(format!("unexpected_stop_response: {other:?}")),
        }
    }

    pub fn restore_network(&mut self) -> Result<(), String> {
        match self.request(&HelperRequest::RestoreNetwork)? {
            HelperResponse::Ok => Ok(()),
            HelperResponse::Err { code, message } => Err(format!("{code}: {message}")),
            other => Err(format!("unexpected_restore_response: {other:?}")),
        }
    }
}

/// Checks whether a compatible privileged helper is currently reachable.
pub fn helper_available_in(dir: &Path) -> bool {
    let Ok(mut client) = HelperClient::connect_dir(dir) else {
        return false;
    };
    matches!(
        client.ping(),
        Ok(HelperResponse::Pong { protocol, .. }) if protocol == HELPER_PROTO_VERSION
    )
}

/// Checks the default helper runtime directory for a compatible helper service.
pub fn helper_available() -> bool {
    helper_available_in(&default_helper_dir())
}

/// Builds the one-time elevated PowerShell command that registers and starts
/// the Windows TUN helper service (`ClashLiteTunHelper`).
pub fn install_service_script(helper_exe: &Path) -> String {
    let quoted = helper_exe.to_string_lossy().replace('\'', "''");
    format!(
        "$ErrorActionPreference = 'Stop'; \
         $bin = '\"{quoted}\" --tun-helper'; \
         if (Get-Service -Name '{SERVICE_NAME}' -ErrorAction SilentlyContinue) {{ \
             Stop-Service -Name '{SERVICE_NAME}' -Force -ErrorAction SilentlyContinue; \
             sc.exe config '{SERVICE_NAME}' binPath= $bin start= demand | Out-Null \
         }} else {{ \
             sc.exe create '{SERVICE_NAME}' binPath= $bin start= demand DisplayName= 'Clash Lite TUN Helper' | Out-Null \
         }}; \
         Start-Service -Name '{SERVICE_NAME}'"
    )
}

/// Builds the one-time elevated PowerShell command that removes the helper service.
pub fn uninstall_service_script() -> String {
    format!(
        "$ErrorActionPreference = 'SilentlyContinue'; \
         Stop-Service -Name '{SERVICE_NAME}' -Force; \
         sc.exe delete '{SERVICE_NAME}' | Out-Null"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[derive(Default)]
    struct MockBackend {
        active_epoch: Mutex<Option<u64>>,
        restored_count: Mutex<u32>,
    }

    impl TunBackend for MockBackend {
        fn start_tun(&self, spec: TunLaunchSpec) -> Result<(), String> {
            *self.active_epoch.lock().unwrap() = Some(spec.epoch);
            Ok(())
        }

        fn stop_tun(&self, epoch: u64) -> Result<(), String> {
            let mut guard = self.active_epoch.lock().unwrap();
            if *guard == Some(epoch) {
                *guard = None;
            }
            Ok(())
        }

        fn restore_network(&self) -> Result<(), String> {
            *self.restored_count.lock().unwrap() += 1;
            Ok(())
        }

        fn status(&self) -> HelperStatus {
            let epoch = *self.active_epoch.lock().unwrap();
            HelperStatus {
                protocol: HELPER_PROTO_VERSION,
                helper_version: env!("CARGO_PKG_VERSION").to_owned(),
                tun_active: epoch.is_some(),
                active_epoch: epoch,
            }
        }
    }

    #[test]
    fn authenticated_loopback_lifecycle_and_availability() {
        let dir = tempfile::tempdir().unwrap();
        let backend = Arc::new(MockBackend::default());
        let server = HelperServer::start(dir.path().to_path_buf(), backend.clone()).unwrap();

        assert!(helper_available_in(dir.path()));

        let mut client = HelperClient::connect_dir(dir.path()).unwrap();
        let st = client.status().unwrap();
        assert!(!st.tun_active);
        assert_eq!(st.protocol, HELPER_PROTO_VERSION);

        client
            .start_tun(TunLaunchSpec {
                core_exe: PathBuf::from("concord.exe"),
                work_dir: dir.path().to_path_buf(),
                config_path: dir.path().join("config.yaml"),
                epoch: 42,
            })
            .unwrap();
        assert_eq!(client.status().unwrap().active_epoch, Some(42));

        client.stop_tun(42).unwrap();
        assert!(!client.status().unwrap().tun_active);

        client.restore_network().unwrap();
        assert_eq!(*backend.restored_count.lock().unwrap(), 1);

        drop(client);
        server.shutdown();
        assert!(!helper_available_in(dir.path()));
    }

    #[test]
    fn rejects_forged_token_and_protocol_mismatch() {
        let dir = tempfile::tempdir().unwrap();
        let backend = Arc::new(MockBackend::default());
        let server = HelperServer::start(dir.path().to_path_buf(), backend).unwrap();

        let mut bad_token = server.endpoint().clone();
        bad_token.token = "0".repeat(64);
        let err = HelperClient::connect(&bad_token).err().unwrap();
        assert!(err.contains("unauthorized"), "unexpected err: {err}");

        let err = HelperClient::connect_with_protocol(server.endpoint(), HELPER_PROTO_VERSION + 1)
            .err()
            .unwrap();
        assert!(err.contains("protocol_mismatch"), "unexpected err: {err}");

        server.shutdown();
    }

    #[test]
    fn client_disconnect_while_tun_active_triggers_automatic_rollback() {
        let dir = tempfile::tempdir().unwrap();
        let backend = Arc::new(MockBackend::default());
        let server = HelperServer::start(dir.path().to_path_buf(), backend.clone()).unwrap();

        {
            let mut client = HelperClient::connect_dir(dir.path()).unwrap();
            client
                .start_tun(TunLaunchSpec {
                    core_exe: PathBuf::from("concord.exe"),
                    work_dir: dir.path().to_path_buf(),
                    config_path: dir.path().join("config.yaml"),
                    epoch: 9,
                })
                .unwrap();
            assert_eq!(*backend.active_epoch.lock().unwrap(), Some(9));
            // Drop client without StopTun to simulate main process crash.
        }

        // Wait briefly for server connection thread to observe EOF and roll back.
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        while std::time::Instant::now() < deadline {
            if backend.active_epoch.lock().unwrap().is_none()
                && *backend.restored_count.lock().unwrap() >= 1
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(15));
        }
        assert_eq!(*backend.active_epoch.lock().unwrap(), None);
        assert!(*backend.restored_count.lock().unwrap() >= 1);

        server.shutdown();
    }

    #[test]
    fn service_scripts_quote_executable_path_and_service_name() {
        let script = install_service_script(Path::new(r"C:\Program Files\Clash's\clashlite.exe"));
        assert!(script.contains(SERVICE_NAME));
        assert!(script.contains("--tun-helper"));
        assert!(script.contains("Clash''s"));

        let uninst = uninstall_service_script();
        assert!(uninst.contains(SERVICE_NAME));
        assert!(uninst.contains("sc.exe delete"));
    }
}
