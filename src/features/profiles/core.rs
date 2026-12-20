//! Data model, content validation, masking and canonical previews for profiles.
use crate::features::common::{Diagnostic, Severity};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

pub(crate) const MAX_BODY: usize = 8 * 1024 * 1024;
pub(crate) const MAX_REDIRECTS: usize = 5;
pub(crate) const DEFAULT_TIMEOUT: u32 = 25;
pub(crate) const MIN_TIMEOUT: u32 = 1;
pub(crate) const MAX_TIMEOUT: u32 = 300;
pub(crate) const MIN_INTERVAL: u32 = 1;
pub(crate) const MAX_INTERVAL: u32 = 10080;
pub(crate) const MASK: &str = "<redacted>";
pub(crate) const DEFAULT_UA: &str = concat!(
    "mihomo (Clash.Meta compatible) Clash-Lite/",
    env!("CARGO_PKG_VERSION"),
    " Concord"
);

pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    let out = h.finalize();
    let mut s = String::with_capacity(64);
    use std::fmt::Write;
    for b in out {
        let _ = write!(s, "{b:02x}");
    }
    s
}

/// Return a visitor-facing error diagnostic without echoing configuration text.
pub(crate) fn diag(code: &str, path: &str, severity: Severity, message: &str) -> Diagnostic {
    Diagnostic::new(code, path, severity, message)
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ProxyMode {
    #[default]
    Auto,
    Direct,
    CurrentProxy,
}
impl ProxyMode {
    pub(crate) fn as_str(&self) -> &'static str {
        match self {
            ProxyMode::Auto => "auto",
            ProxyMode::Direct => "direct",
            ProxyMode::CurrentProxy => "current",
        }
    }
    pub(crate) fn parse(s: &str) -> Option<Self> {
        match s {
            "auto" => Some(ProxyMode::Auto),
            "direct" => Some(ProxyMode::Direct),
            "current" => Some(ProxyMode::CurrentProxy),
            _ => None,
        }
    }
}

#[cfg(all(test, not(windows)))]
mod secret_tests {
    use super::{seal, unseal};

    #[test]
    fn test_build_ephemeral_secrets_roundtrip_without_plaintext_tokens() {
        let secret = "https://example.invalid/sub?token=ephemeral-secret-value";
        let token = seal(secret).expect("test keyring seals");
        assert!(token.starts_with("vault:v1:"));
        assert!(!token.contains("ephemeral-secret-value"));
        assert_eq!(unseal(&token).expect("test keyring unseals"), secret);
        assert_eq!(unseal("dpapi:v1:00"), Err("secrets.unsupported".into()));
    }
}

#[cfg(all(test, target_os = "linux"))]
mod linux_secret_tests {
    use super::linux_secret::{seal_with_program, unseal_with_program};
    use std::ffi::OsStr;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT: AtomicU64 = AtomicU64::new(1);

    struct FakeTool {
        dir: PathBuf,
        path: PathBuf,
    }

    impl FakeTool {
        fn new(body: &str) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "profiles-secret-tool-test-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&dir).expect("create fake tool dir");
            let path = dir.join("secret-tool");
            fs::write(&path, body).expect("write fake tool");
            let mut permissions = fs::metadata(&path)
                .expect("fake tool metadata")
                .permissions();
            permissions.set_mode(0o755);
            fs::set_permissions(&path, permissions).expect("make fake tool executable");
            Self { dir, path }
        }
    }

    impl Drop for FakeTool {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }

    const STORE_LOOKUP: &str = r#"#!/bin/sh
state=${0%/*}
printf '%s\n' "$*" >> "$state/argv.log"
if [ "$1" = "store" ]; then
  cat > "$state/secret"
  exit 0
fi
if [ "$1" = "lookup" ]; then
  if [ -f "$state/secret" ]; then cat "$state/secret"; exit 0; fi
  exit 1
fi
exit 2
"#;

    #[test]
    fn linux_secret_tool_roundtrip_keeps_secret_out_of_argv() {
        let tool = FakeTool::new(STORE_LOOKUP);
        let secret = "https://example.invalid/sub?token=linux-secret-value";
        let token = seal_with_program(tool.path.as_os_str(), secret).expect("fake keyring stores");
        assert!(token.starts_with("vault:v1:"));
        assert_eq!(token.len(), "vault:v1:".len() + 32);
        assert!(!token.contains("linux-secret-value"));
        let stored = fs::read_to_string(tool.dir.join("secret")).expect("stored secret");
        assert_eq!(stored, secret);
        let argv = fs::read_to_string(tool.dir.join("argv.log")).expect("tool argv log");
        assert!(argv.contains(
            "store --label=Clash Lite application app.clashlite.desktop.profiles key-id "
        ));
        assert!(argv.contains("lookup application app.clashlite.desktop.profiles key-id "));
        assert!(!argv.contains("linux-secret-value"));
        assert_eq!(
            unseal_with_program(tool.path.as_os_str(), &token).expect("fake keyring reads"),
            secret
        );
        let argv = fs::read_to_string(tool.dir.join("argv.log")).expect("tool argv log");
        assert!(!argv.contains("linux-secret-value"));
    }

    #[test]
    fn linux_secret_tool_failures_are_explicit_and_bounded() {
        let tool = FakeTool::new(STORE_LOOKUP);
        assert_eq!(
            seal_with_program(OsStr::new("/nonexistent/profiles-secret-tool"), "x"),
            Err("secrets.unavailable".into())
        );
        assert_eq!(
            unseal_with_program(tool.path.as_os_str(), "dpapi:v1:00"),
            Err("secrets.unsupported".into())
        );
        assert_eq!(
            unseal_with_program(tool.path.as_os_str(), "vault:v1:short"),
            Err("secrets.invalid".into())
        );
        assert_eq!(
            unseal_with_program(
                tool.path.as_os_str(),
                &format!("vault:v1:{}", "a".repeat(32))
            ),
            Err("secrets.unlock_failed".into())
        );
        let oversized = "x".repeat(64 * 1024 + 1);
        assert_eq!(
            seal_with_program(tool.path.as_os_str(), &oversized),
            Err("secrets.too_large".into())
        );
        let failing = FakeTool::new("#!/bin/sh\nexit 1\n");
        assert_eq!(
            seal_with_program(failing.path.as_os_str(), "x"),
            Err("secrets.protect_failed".into())
        );
    }
}

#[derive(Clone, Serialize, Deserialize, Debug, PartialEq, Eq)]
pub(crate) struct DownloadSettings {
    #[serde(default)]
    pub user_agent: Option<String>,
    #[serde(default)]
    pub proxy: ProxyMode,
    #[serde(default = "default_timeout")]
    pub timeout_secs: u32,
    /// Sealed auth header value. None means no header.
    #[serde(default)]
    pub auth_header: Option<String>,
    #[serde(default)]
    pub auth_invalid: bool,
}
fn default_timeout() -> u32 {
    DEFAULT_TIMEOUT
}
impl Default for DownloadSettings {
    fn default() -> Self {
        Self {
            user_agent: None,
            proxy: ProxyMode::Auto,
            timeout_secs: DEFAULT_TIMEOUT,
            auth_header: None,
            auth_invalid: false,
        }
    }
}

#[derive(Clone, Serialize, Deserialize, Debug, Default)]
pub(crate) struct CacheValidators {
    #[serde(default)]
    pub etag: Option<String>,
    #[serde(default)]
    pub last_modified: Option<String>,
    #[serde(default)]
    pub usage: Option<UsageInfo>,
    #[serde(default)]
    pub override_sha: Option<String>,
    #[serde(default)]
    pub fetch_fingerprint: Option<String>,
    /// SHA-256 of the normalized raw document the cached final config was built from.
    #[serde(default)]
    pub raw_digest: Option<String>,
}

#[derive(Clone, Serialize, Deserialize, Debug, Default, PartialEq, Eq)]
pub(crate) struct UsageInfo {
    #[serde(default)]
    pub upload: u64,
    #[serde(default)]
    pub download: u64,
    #[serde(default)]
    pub total: u64,
    #[serde(default)]
    pub expire: Option<u64>,
}
/// A validated content revision. Content bytes live in blobs, never in the metadata file.
#[derive(Clone, Serialize, Deserialize, Debug, PartialEq, Eq)]
pub(crate) struct HistEntry {
    pub digest: String,
    pub revision: u64,
    pub saved_at: u64,
}

#[derive(Clone, Serialize, Deserialize, Debug)]
pub(crate) struct Record {
    pub id: String,
    pub name: String,
    /// remote | local | snapshot | manual | migration
    pub origin: String,
    /// Sealed (dpapi:v1:...) or an imported legacy sealed value; None for local content.
    #[serde(default)]
    pub link: Option<String>,
    #[serde(default)]
    pub link_locked: bool,
    #[serde(default)]
    pub current_digest: Option<String>,
    #[serde(default)]
    pub revision: u64,
    pub created_at: u64,
    pub updated_at: u64,
    #[serde(default)]
    pub last_success_at: Option<u64>,
    #[serde(default)]
    pub last_attempt_at: Option<u64>,
    #[serde(default)]
    pub next_attempt_at: Option<u64>,
    #[serde(default)]
    pub failure: Option<String>,
    #[serde(default)]
    pub retryable: bool,
    #[serde(default)]
    pub needs_user: bool,
    #[serde(default)]
    pub attempts: u32,
    #[serde(default = "default_auto")]
    pub auto_update: bool,
    #[serde(default = "default_interval")]
    pub interval_minutes: u32,
    #[serde(default)]
    pub settings: DownloadSettings,
    #[serde(default)]
    pub cache: CacheValidators,
    #[serde(default)]
    pub history: Vec<HistEntry>,
    #[serde(default)]
    pub phase: String,
    #[serde(default)]
    pub title_hint: Option<String>,
}
fn default_auto() -> bool {
    false
}
fn default_interval() -> u32 {
    60
}

#[derive(Clone, Serialize, Deserialize, Debug)]
pub(crate) struct GlobalSettings {
    /// Optional config override authored by the user/module 04; treated as public config data.
    #[serde(default)]
    pub override_yaml: Option<String>,
    /// Local listening endpoint of the running proxy, used by ProxyMode::CurrentProxy.
    #[serde(default)]
    pub current_proxy: Option<String>,
    #[serde(default = "default_max_concurrency")]
    pub max_concurrency: u32,
    #[serde(default = "default_max_attempts")]
    pub max_attempts: u32,
}
fn default_max_concurrency() -> u32 {
    4
}
fn default_max_attempts() -> u32 {
    3
}
impl Default for GlobalSettings {
    fn default() -> Self {
        Self {
            override_yaml: None,
            current_proxy: None,
            max_concurrency: default_max_concurrency(),
            max_attempts: default_max_attempts(),
        }
    }
}

#[derive(Clone, Serialize, Deserialize, Debug)]
pub(crate) struct ShellState {
    pub version: u32,
    pub next_id: u64,
    pub active: Option<String>,
    pub records: Vec<Record>,
    #[serde(default)]
    pub settings: GlobalSettings,
}
impl Default for ShellState {
    fn default() -> Self {
        Self {
            version: 1,
            next_id: 0,
            active: None,
            records: Vec::new(),
            settings: GlobalSettings::default(),
        }
    }
}
impl ShellState {
    pub(crate) fn record(&self, id: &str) -> Option<&Record> {
        self.records.iter().find(|r| r.id == id)
    }
    pub(crate) fn record_mut(&mut self, id: &str) -> Option<&mut Record> {
        self.records.iter_mut().find(|r| r.id == id)
    }
}

// ---------------------------------------------------------------------------
// Secret sealing. Windows uses the same DPAPI scheme as legacy subscriptions.
// Linux stores the secret in the desktop keyring through `secret-tool`, with the
// secret only on stdin and a random key id on argv. Other Unix targets refuse
// sensitive persistence rather than pretending to protect it. Tests on non-Windows
// hosts use an in-process keyring so they never depend on a desktop key service.
// ---------------------------------------------------------------------------
#[cfg(windows)]
pub(crate) fn seal(secret: &str) -> Result<String, String> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData,
    };
    let input = CRYPT_INTEGER_BLOB {
        cbData: secret
            .len()
            .try_into()
            .map_err(|_| "secrets.too_large".to_string())?,
        pbData: secret.as_ptr().cast_mut(),
    };
    let mut out = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: null_mut(),
    };
    // SAFETY: DPAPI reads the input synchronously and returns LocalAlloc memory we free below.
    let ok = unsafe {
        CryptProtectData(
            &input,
            null(),
            null(),
            null(),
            null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out,
        )
    };
    if ok == 0 || out.pbData.is_null() {
        return Err("secrets.protect_failed".into());
    }
    let bytes = unsafe { std::slice::from_raw_parts(out.pbData, out.cbData as usize) }.to_vec();
    unsafe {
        LocalFree(out.pbData.cast());
    }
    let mut v = String::from("dpapi:v1:");
    use std::fmt::Write;
    for b in bytes {
        let _ = write!(v, "{b:02x}");
    }
    Ok(v)
}

#[cfg(windows)]
pub(crate) fn unseal(sealed: &str) -> Result<String, String> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptUnprotectData,
    };
    let data = sealed
        .strip_prefix("dpapi:v1:")
        .ok_or_else(|| "secrets.unsupported".to_string())?;
    if data.len() > 262144 || !data.is_ascii() || data.len() % 2 != 0 {
        return Err("secrets.invalid".into());
    }
    let mut bytes = Vec::with_capacity(data.len() / 2);
    for i in (0..data.len()).step_by(2) {
        bytes.push(
            u8::from_str_radix(&data[i..i + 2], 16).map_err(|_| "secrets.invalid".to_string())?,
        );
    }
    let input = CRYPT_INTEGER_BLOB {
        cbData: bytes
            .len()
            .try_into()
            .map_err(|_| "secrets.invalid".to_string())?,
        pbData: bytes.as_ptr().cast_mut(),
    };
    let mut out = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: null_mut(),
    };
    let ok = unsafe {
        CryptUnprotectData(
            &input,
            null_mut(),
            null(),
            null(),
            null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out,
        )
    };
    if ok == 0 || out.pbData.is_null() {
        return Err("secrets.unlock_failed".into());
    }
    let plain = unsafe { std::slice::from_raw_parts(out.pbData, out.cbData as usize) }.to_vec();
    unsafe {
        LocalFree(out.pbData.cast());
    }
    String::from_utf8(plain).map_err(|_| "secrets.invalid".into())
}

#[cfg(all(not(test), target_os = "linux"))]
pub(crate) fn seal(secret: &str) -> Result<String, String> {
    linux_secret::seal_with_program(std::ffi::OsStr::new("secret-tool"), secret)
}
#[cfg(all(not(test), target_os = "linux"))]
pub(crate) fn unseal(sealed: &str) -> Result<String, String> {
    linux_secret::unseal_with_program(std::ffi::OsStr::new("secret-tool"), sealed)
}

#[cfg(all(not(windows), not(target_os = "linux")))]
pub(crate) fn seal(_secret: &str) -> Result<String, String> {
    Err("secrets.unavailable".into())
}
#[cfg(all(not(windows), not(target_os = "linux")))]
pub(crate) fn unseal(_sealed: &str) -> Result<String, String> {
    Err("secrets.unavailable".into())
}

// Hermetic tests cannot reach a desktop keyring on WSL/CI. This backend lives
// only in the test build; production Linux always calls secret-tool above.
#[cfg(all(test, not(windows)))]
mod ephemeral_test_secrets {
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Mutex, OnceLock};

    const PREFIX: &str = "vault:v1:";
    const MAX_SECRET_BYTES: usize = 64 * 1024;
    static NEXT: AtomicU64 = AtomicU64::new(1);

    fn store() -> &'static Mutex<HashMap<String, String>> {
        static STORE: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();
        STORE.get_or_init(|| Mutex::new(HashMap::new()))
    }

    pub(super) fn seal(secret: &str) -> Result<String, String> {
        if secret.len() > MAX_SECRET_BYTES {
            return Err("secrets.too_large".into());
        }
        let id = format!("{:032x}", NEXT.fetch_add(1, Ordering::Relaxed));
        store()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(id.clone(), secret.to_string());
        Ok(format!("{PREFIX}{id}"))
    }

    pub(super) fn unseal(sealed: &str) -> Result<String, String> {
        let id = sealed
            .strip_prefix(PREFIX)
            .ok_or_else(|| "secrets.unsupported".to_string())?;
        store()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(id)
            .cloned()
            .ok_or_else(|| "secrets.unlock_failed".to_string())
    }
}

#[cfg(all(test, not(windows)))]
pub(crate) fn seal(secret: &str) -> Result<String, String> {
    ephemeral_test_secrets::seal(secret)
}
#[cfg(all(test, not(windows)))]
pub(crate) fn unseal(sealed: &str) -> Result<String, String> {
    ephemeral_test_secrets::unseal(sealed)
}

#[cfg(target_os = "linux")]
mod linux_secret {
    use std::ffi::OsStr;
    use std::io::{Read, Write};
    use std::process::{Command, Stdio};
    use std::thread;
    use std::time::{Duration, Instant};

    const SERVICE: &str = "app.clashlite.desktop.profiles";
    const PREFIX: &str = "vault:v1:";
    const MAX_SECRET_BYTES: usize = 64 * 1024;
    const TOOL_TIMEOUT: Duration = Duration::from_secs(12);

    fn random_id() -> Result<String, String> {
        let mut bytes = [0u8; 16];
        getrandom::fill(&mut bytes).map_err(|_| "secrets.protect_failed".to_string())?;
        let mut id = String::with_capacity(32);
        for byte in bytes {
            use std::fmt::Write as _;
            let _ = write!(&mut id, "{byte:02x}");
        }
        Ok(id)
    }

    fn id_from_token(sealed: &str) -> Result<&str, String> {
        let id = sealed
            .strip_prefix(PREFIX)
            .ok_or_else(|| "secrets.unsupported".to_string())?;
        let valid = id.len() == 32
            && id
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
        if !valid {
            return Err("secrets.invalid".into());
        }
        Ok(id)
    }

    // The secret is written only to the child's stdin. argv carries the service
    // attributes and a random lookup id, which is safe to expose in a process list.
    fn run_tool(
        program: &OsStr,
        store: bool,
        id: &str,
        input: Option<&[u8]>,
    ) -> Result<Vec<u8>, String> {
        let mut command = Command::new(program);
        if store {
            command.arg("store").arg("--label=Clash Lite").args([
                "application",
                SERVICE,
                "key-id",
                id,
            ]);
        } else {
            command
                .arg("lookup")
                .args(["application", SERVICE, "key-id", id]);
        }
        command
            .stdin(if input.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(if input.is_some() {
                Stdio::null()
            } else {
                Stdio::piped()
            })
            .stderr(Stdio::null());
        let mut child = command
            .spawn()
            .map_err(|_| "secrets.unavailable".to_string())?;
        let writer = if let Some(bytes) = input {
            let mut pipe = child
                .stdin
                .take()
                .ok_or_else(|| "secrets.protect_failed".to_string())?;
            let data = bytes.to_vec();
            Some(thread::spawn(move || {
                let result = pipe.write_all(&data);
                let _ = pipe.flush();
                result
            }))
        } else {
            None
        };
        let reader = if input.is_none() {
            let mut pipe = child
                .stdout
                .take()
                .ok_or_else(|| "secrets.unlock_failed".to_string())?;
            Some(thread::spawn(move || {
                let mut output = Vec::new();
                pipe.by_ref()
                    .take(MAX_SECRET_BYTES as u64 + 1)
                    .read_to_end(&mut output)?;
                Ok::<Vec<u8>, std::io::Error>(output)
            }))
        } else {
            None
        };
        let started = Instant::now();
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) => {
                    if started.elapsed() >= TOOL_TIMEOUT {
                        let _ = child.kill();
                        let _ = child.wait();
                        return Err("secrets.unavailable".into());
                    }
                    thread::sleep(Duration::from_millis(15));
                }
                Err(_) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err("secrets.unavailable".into());
                }
            }
        };
        let read_result = reader.map(|handle| handle.join());
        let write_result = writer.map(|handle| handle.join());
        let output = match read_result {
            Some(Ok(Ok(bytes))) => Some(bytes),
            Some(_) => return Err("secrets.unlock_failed".into()),
            None => None,
        };
        if output
            .as_ref()
            .is_some_and(|bytes| bytes.len() > MAX_SECRET_BYTES)
        {
            return Err("secrets.too_large".into());
        }
        if !status.success() {
            return Err(if input.is_some() {
                "secrets.protect_failed"
            } else {
                "secrets.unlock_failed"
            }
            .into());
        }
        if write_result.is_some_and(|result| !matches!(result, Ok(Ok(())))) {
            return Err("secrets.protect_failed".into());
        }
        Ok(output.unwrap_or_default())
    }

    fn lookup(program: &OsStr, id: &str) -> Result<String, String> {
        let raw = run_tool(program, false, id, None)?;
        let mut text = String::from_utf8(raw).map_err(|_| "secrets.invalid".to_string())?;
        while text.ends_with('\n') || text.ends_with('\r') {
            text.pop();
        }
        Ok(text)
    }

    pub(super) fn seal_with_program(program: &OsStr, secret: &str) -> Result<String, String> {
        if secret.len() > MAX_SECRET_BYTES {
            return Err("secrets.too_large".into());
        }
        let id = random_id()?;
        run_tool(program, true, &id, Some(secret.as_bytes()))?;
        // Some keyring implementations return success without storing the item.
        let readback = lookup(program, &id).map_err(|_| "secrets.protect_failed".to_string())?;
        if readback != secret {
            return Err("secrets.protect_failed".into());
        }
        Ok(format!("{PREFIX}{id}"))
    }

    pub(super) fn unseal_with_program(program: &OsStr, sealed: &str) -> Result<String, String> {
        let id = id_from_token(sealed)?;
        lookup(program, id)
    }
}

pub(crate) fn looks_sealed(s: &str) -> bool {
    s.starts_with("dpapi:") || s.starts_with("vault:")
}

// ---------------------------------------------------------------------------
// Content decoding, validation and previews.
// ---------------------------------------------------------------------------
pub(crate) fn decode_body(bytes: &[u8]) -> Result<String, Diagnostic> {
    if bytes.is_empty() {
        return Err(diag(
            "content.empty",
            "$",
            Severity::Blocking,
            &crate::features::profiles::tr("diag.empty"),
        ));
    }
    if bytes.len() > MAX_BODY {
        return Err(diag(
            "content.too_large",
            "$",
            Severity::Blocking,
            &crate::features::profiles::tr("diag.too_large"),
        ));
    }
    // A gzip transport body is expanded before character decoding. The cap is
    // checked on both the compressed input (above) and the expanded output.
    let gunzipped;
    let bytes = if bytes.starts_with(&[0x1f, 0x8b]) {
        gunzipped = super::gzip::decode_gzip(bytes, MAX_BODY).map_err(|e| {
            diag(
                e.code(),
                "$",
                Severity::Blocking,
                &crate::features::profiles::tr(&format!(
                    "diag.{}",
                    e.code().trim_start_matches("content.")
                )),
            )
        })?;
        gunzipped.as_slice()
    } else {
        bytes
    };
    let decoded = if bytes.starts_with(&[0xFF, 0xFE]) {
        if bytes.len() % 2 != 0 {
            return Err(diag(
                "content.encoding",
                "$",
                Severity::Blocking,
                &crate::features::profiles::tr("diag.encoding"),
            ));
        }
        let units: Vec<u16> = bytes[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .collect();
        String::from_utf16(&units).map_err(|_| {
            diag(
                "content.encoding",
                "$",
                Severity::Blocking,
                &crate::features::profiles::tr("diag.encoding"),
            )
        })?
    } else if bytes.starts_with(&[0xFE, 0xFF]) {
        if bytes.len() % 2 != 0 {
            return Err(diag(
                "content.encoding",
                "$",
                Severity::Blocking,
                &crate::features::profiles::tr("diag.encoding"),
            ));
        }
        let units: Vec<u16> = bytes[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_be_bytes(*c))
            .collect();
        String::from_utf16(&units).map_err(|_| {
            diag(
                "content.encoding",
                "$",
                Severity::Blocking,
                &crate::features::profiles::tr("diag.encoding"),
            )
        })?
    } else {
        let body = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
        String::from_utf8(body.to_vec()).map_err(|_| {
            diag(
                "content.encoding",
                "$",
                Severity::Blocking,
                &crate::features::profiles::tr("diag.encoding"),
            )
        })?
    };
    let normalized = decoded.replace("\r\n", "\n").replace('\r', "\n");
    if normalized.trim().is_empty() {
        return Err(diag(
            "content.empty",
            "$",
            Severity::Blocking,
            &crate::features::profiles::tr("diag.empty"),
        ));
    }
    if looks_like_html(&normalized) {
        return Err(diag(
            "content.html",
            "$",
            Severity::Blocking,
            &crate::features::profiles::tr("diag.html"),
        ));
    }
    Ok(normalized)
}

pub(crate) fn looks_like_html(body: &str) -> bool {
    let head: String = body
        .trim_start_matches('\u{feff}')
        .trim_start()
        .chars()
        .take(64)
        .collect::<String>()
        .to_ascii_lowercase();
    head.starts_with("<!doctype html") || head.starts_with("<html") || head.starts_with("<head")
}

#[derive(Clone, Debug)]
pub(crate) struct Preview {
    pub diagnostics: Vec<Diagnostic>,
    pub valid: bool,
    /// One-based source line for a YAML syntax error, when the parser provided one.
    pub syntax_line: Option<u32>,
    pub tree: Value,
    pub enhanced_yaml: String,
    pub final_yaml: String,
    pub diff: String,
    pub digest: String,
}

fn sensitive_key(key: &str) -> bool {
    let k = key
        .trim()
        .trim_matches(|c| c == '"' || c == '\'')
        .to_ascii_lowercase();
    if k.is_empty() {
        return false;
    }
    [
        "password",
        "passwd",
        "uuid",
        "secret",
        "token",
        "private-key",
        "private_key",
        "pre-shared-key",
        "psk",
        "username",
        "auth",
        "authorization",
        "url",
    ]
    .iter()
    .any(|w| k.contains(w))
}

/// Default preview masking. It is line based and deliberately over-approximates so
/// provider URLs and every credential-shaped scalar get hidden in snapshots.
pub(crate) fn mask_yaml(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for line in text.lines() {
        let trimmed = line.trim_start();
        let dash = trimmed.starts_with("- ");
        let body = if dash { &trimmed[2..] } else { trimmed };
        let indent_len = line.len() - trimmed.len();
        let mut masked = false;
        if let Some(colon) = body.find(':') {
            let key = &body[..colon];
            if sensitive_key(key) {
                let rest = &body[colon + 1..];
                if !rest.trim().is_empty() {
                    let value = rest.trim();
                    if value == MASK || value == "{}" || value == "[]" {
                        out.push_str(line);
                    } else {
                        out.push_str(&line[..indent_len]);
                        if dash {
                            out.push_str("- ");
                        }
                        out.push_str(key);
                        out.push_str(": ");
                        out.push_str(MASK);
                    }
                    masked = true;
                }
            }
        }
        if !masked {
            if body.contains("://") && body.contains('@') {
                out.push_str(&line[..indent_len]);
                out.push_str(MASK);
            } else {
                out.push_str(line);
            }
        }
        out.push('\n');
    }
    if !text.ends_with('\n') {
        out.pop();
    }
    out
}

pub(crate) fn contains_mask(text: &str) -> bool {
    text.contains(MASK)
}

fn simple_mapping_key(line: &str) -> Option<String> {
    let colon = line.find(':')?;
    let key = line[..colon].trim();
    if key.is_empty() || key.starts_with('{') || key.starts_with('[') || key.starts_with('-') {
        return None;
    }
    let key = key.trim_matches(|c| c == '"' || c == '\'').to_string();
    if key.is_empty() { None } else { Some(key) }
}

/// Check duplicate keys within one block mapping or one list-item mapping. Sibling list
/// items (for example two proxies both called by "name" fields) are distinct mappings.
fn duplicate_key_diagnostics(text: &str) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    let mut blocks: Vec<(usize, Vec<String>)> = Vec::new();
    let mut block_scalar: Option<usize> = None;
    for line in text.lines() {
        if line.trim().is_empty() {
            continue;
        }
        let indent = line.len() - line.trim_start().len();
        if let Some(base) = block_scalar {
            if indent > base {
                continue;
            }
            block_scalar = None;
        }
        let trimmed = line.trim_start();
        if trimmed.starts_with('#') || trimmed == "---" || trimmed == "..." {
            continue;
        }
        let (content, content_indent) = if trimmed == "-" || trimmed.starts_with("- ") {
            let after = trimmed[1..].trim_start();
            (after, indent + 1 + (trimmed[1..].len() - after.len()))
        } else {
            (trimmed, indent)
        };
        while blocks
            .last()
            .map(|(i, _)| *i >= content_indent)
            .unwrap_or(false)
        {
            blocks.pop();
        }
        let Some(key) = simple_mapping_key(content) else {
            continue;
        };
        let duplicate = match blocks.last_mut() {
            Some((i, names)) if *i == content_indent => {
                if names.contains(&key) {
                    true
                } else {
                    names.push(key.clone());
                    false
                }
            }
            _ => {
                blocks.push((content_indent, vec![key.clone()]));
                false
            }
        };
        if duplicate {
            out.push(diag(
                "yaml.duplicate_key",
                &key,
                Severity::Blocking,
                &crate::features::profiles::tr_args("diag.duplicate", &[("key", key.clone())]),
            ));
        }
        if let Some(colon) = content.find(':') {
            let tail = content[colon + 1..].trim_start();
            if tail == "|" || tail.starts_with("| ") || tail == ">" || tail.starts_with("> ") {
                block_scalar = Some(content_indent);
            }
        }
    }
    out
}

fn yaml_to_json(v: &serde_yaml::Value) -> Value {
    serde_json::to_value(v).unwrap_or(Value::Null)
}

fn shape_diagnostics(root: &serde_yaml::Value) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    let serde_yaml::Value::Mapping(map) = root else {
        out.push(diag(
            "config.root_type",
            "$",
            Severity::Blocking,
            &crate::features::profiles::tr("diag.root_not_map"),
        ));
        return out;
    };
    let get = |key: &str| map.get(serde_yaml::Value::String(key.to_string()));
    let mut proxy_names: Vec<String> = Vec::new();
    match get("proxies") {
        Some(serde_yaml::Value::Sequence(items)) => {
            for (i, item) in items.iter().enumerate() {
                let serde_yaml::Value::Mapping(m) = item else {
                    out.push(diag(
                        "config.proxy_type",
                        &format!("proxies[{i}]"),
                        Severity::Error,
                        &crate::features::profiles::tr("diag.proxy_not_map"),
                    ));
                    continue;
                };
                let name = m.get("name").and_then(|v| v.as_str());
                let kind = m.get("type").and_then(|v| v.as_str());
                if name.is_none() {
                    out.push(diag(
                        "config.proxy_name",
                        &format!("proxies[{i}].name"),
                        Severity::Error,
                        &crate::features::profiles::tr("diag.proxy_missing_name"),
                    ));
                }
                if kind.is_none() {
                    out.push(diag(
                        "config.proxy_kind",
                        &format!("proxies[{i}].type"),
                        Severity::Error,
                        &crate::features::profiles::tr("diag.proxy_missing_type"),
                    ));
                }
                if let Some(n) = name {
                    if n.trim().is_empty() || n.chars().any(|c| c.is_control()) {
                        out.push(diag(
                            "config.proxy_name",
                            &format!("proxies[{i}].name"),
                            Severity::Error,
                            &crate::features::profiles::tr("diag.proxy_bad_name"),
                        ));
                    } else if proxy_names.contains(&n.to_string()) {
                        out.push(diag(
                            "config.proxy_duplicate",
                            &format!("proxies[{i}].name"),
                            Severity::Error,
                            &crate::features::profiles::tr_args(
                                "diag.duplicate",
                                &[("key", n.to_string())],
                            ),
                        ));
                    } else {
                        proxy_names.push(n.to_string());
                    }
                }
            }
        }
        Some(_) => out.push(diag(
            "config.proxies_type",
            "proxies",
            Severity::Error,
            &crate::features::profiles::tr("diag.proxies_not_list"),
        )),
        None => out.push(diag(
            "config.no_proxies",
            "proxies",
            Severity::Warning,
            &crate::features::profiles::tr("diag.no_proxies"),
        )),
    }
    if let Some(rules) = get("rules") {
        match rules {
            serde_yaml::Value::Sequence(items) => {
                for (i, item) in items.iter().enumerate() {
                    if !item.is_string()
                        || item.as_str().map(|s| s.trim().is_empty()).unwrap_or(true)
                    {
                        out.push(diag(
                            "config.rule_type",
                            &format!("rules[{i}]"),
                            Severity::Error,
                            &crate::features::profiles::tr("diag.rule_not_string"),
                        ));
                    }
                }
            }
            _ => out.push(diag(
                "config.rules_type",
                "rules",
                Severity::Error,
                &crate::features::profiles::tr("diag.rules_not_list"),
            )),
        }
    }
    if let Some(groups) = get("proxy-groups") {
        match groups {
            serde_yaml::Value::Sequence(items) => {
                let mut names: Vec<String> = Vec::new();
                for (i, item) in items.iter().enumerate() {
                    let serde_yaml::Value::Mapping(m) = item else {
                        out.push(diag(
                            "config.group_type",
                            &format!("proxy-groups[{i}]"),
                            Severity::Error,
                            &crate::features::profiles::tr("diag.group_not_map"),
                        ));
                        continue;
                    };
                    match m.get("name").and_then(|v| v.as_str()) {
                        Some(n) if !n.trim().is_empty() => {
                            if names.iter().any(|x| x == n) {
                                out.push(diag(
                                    "config.group_duplicate",
                                    &format!("proxy-groups[{i}].name"),
                                    Severity::Error,
                                    &crate::features::profiles::tr_args(
                                        "diag.duplicate",
                                        &[("key", n.to_string())],
                                    ),
                                ));
                            } else {
                                names.push(n.to_string());
                            }
                        }
                        _ => out.push(diag(
                            "config.group_name",
                            &format!("proxy-groups[{i}].name"),
                            Severity::Error,
                            &crate::features::profiles::tr("diag.group_name"),
                        )),
                    }
                    if m.get("type").and_then(|v| v.as_str()).is_none() {
                        out.push(diag(
                            "config.group_kind",
                            &format!("proxy-groups[{i}].type"),
                            Severity::Error,
                            &crate::features::profiles::tr("diag.group_type"),
                        ));
                    }
                    if let Some(p) = m.get("proxies") {
                        if let serde_yaml::Value::Sequence(seq) = p {
                            for (j, n) in seq.iter().enumerate() {
                                if n.as_str().is_none() {
                                    out.push(diag(
                                        "config.group_proxy",
                                        &format!("proxy-groups[{i}].proxies[{j}]"),
                                        Severity::Error,
                                        &crate::features::profiles::tr("diag.group_proxy"),
                                    ));
                                }
                            }
                        } else {
                            out.push(diag(
                                "config.group_proxy",
                                &format!("proxy-groups[{i}].proxies"),
                                Severity::Error,
                                &crate::features::profiles::tr("diag.group_proxy"),
                            ));
                        }
                    }
                }
            }
            _ => out.push(diag(
                "config.groups_type",
                "proxy-groups",
                Severity::Error,
                &crate::features::profiles::tr("diag.groups_not_list"),
            )),
        }
    }
    out
}

fn apply_override(tree: &mut serde_yaml::Value, override_yaml: &str) -> Result<bool, Diagnostic> {
    if override_yaml.trim().is_empty() {
        return Ok(false);
    }
    let ov: serde_yaml::Value = serde_yaml::from_str(override_yaml).map_err(|_| {
        diag(
            "override.syntax",
            "override",
            Severity::Blocking,
            &crate::features::profiles::tr("diag.override_bad"),
        )
    })?;
    let serde_yaml::Value::Mapping(om) = ov else {
        return Err(diag(
            "override.root_type",
            "override",
            Severity::Blocking,
            &crate::features::profiles::tr("diag.override_bad"),
        ));
    };
    let serde_yaml::Value::Mapping(tm) = tree else {
        return Ok(false);
    };
    let mut changed = false;
    for (k, v) in om {
        let key = k.as_str().unwrap_or_default().to_string();
        let is_list = key == "rules" || key == "proxies" || key == "proxy-groups";
        if is_list {
            if let serde_yaml::Value::Sequence(add) = v {
                match tm.get_mut(&k) {
                    Some(serde_yaml::Value::Sequence(existing)) => {
                        for item in add {
                            if !existing.contains(&item) {
                                existing.push(item);
                                changed = true;
                            }
                        }
                    }
                    _ => {
                        tm.insert(k, serde_yaml::Value::Sequence(add));
                        changed = true;
                    }
                }
            } else {
                return Err(diag(
                    "override.kind",
                    "override",
                    Severity::Blocking,
                    &crate::features::profiles::tr("diag.override_bad"),
                ));
            }
        } else if tm.get(&k) != Some(&v) {
            tm.insert(k, v);
            changed = true;
        }
    }
    Ok(changed)
}

fn unified_diff(a: &str, b: &str) -> String {
    if a == b {
        return String::new();
    }
    let al: Vec<&str> = a.lines().collect();
    let bl: Vec<&str> = b.lines().collect();
    let mut p = 0;
    while p < al.len() && p < bl.len() && al[p] == bl[p] {
        p += 1;
    }
    let mut s = 0;
    while s < al.len() - p && s < bl.len() - p && al[al.len() - 1 - s] == bl[bl.len() - 1 - s] {
        s += 1;
    }
    let mut out = String::new();
    out.push_str("--- raw\n+++ final\n");
    out.push_str(&format!(
        "@@ -{},{} +{},{} @@\n",
        p + 1,
        al.len() - p - s,
        p + 1,
        bl.len() - p - s
    ));
    for l in &al[p..al.len() - s] {
        out.push('-');
        out.push_str(l);
        out.push('\n');
    }
    for l in &bl[p..bl.len() - s] {
        out.push('+');
        out.push_str(l);
        out.push('\n');
    }
    if out.len() > 2 * MAX_BODY {
        out.truncate(2 * MAX_BODY);
        out.push_str("\n[truncated]\n");
    }
    out
}

/// Validate a raw YAML document and compute the canonical, enhanced and final views.
pub(crate) fn preview(raw: &str, override_yaml: Option<&str>, masked_source: bool) -> Preview {
    let mut diagnostics = Vec::new();
    if masked_source && contains_mask(raw) {
        diagnostics.push(diag(
            "draft.masked_placeholder",
            "$",
            Severity::Blocking,
            &crate::features::profiles::tr("diag.masked_placeholder"),
        ));
    }
    let clean = raw.trim_start_matches('\u{feff}');
    if clean.trim().is_empty() {
        diagnostics.push(diag(
            "content.empty",
            "$",
            Severity::Blocking,
            &crate::features::profiles::tr("diag.empty"),
        ));
        return Preview {
            diagnostics,
            valid: false,
            syntax_line: None,
            tree: Value::Null,
            enhanced_yaml: String::new(),
            final_yaml: String::new(),
            diff: String::new(),
            digest: String::new(),
        };
    }
    if looks_like_html(clean) {
        diagnostics.push(diag(
            "content.html",
            "$",
            Severity::Blocking,
            &crate::features::profiles::tr("diag.html"),
        ));
    }
    diagnostics.extend(duplicate_key_diagnostics(clean));
    let parsed: Result<serde_yaml::Value, serde_yaml::Error> = serde_yaml::from_str(clean);
    let tree_yaml = match parsed {
        Ok(v) => v,
        Err(e) => {
            // Never echo parser text: it may include a credential from the document.
            let (line, col) = e
                .location()
                .map(|l| (l.line() + 1, l.column() + 1))
                .unwrap_or((1, 1));
            diagnostics.push(diag(
                "yaml.syntax",
                "$",
                Severity::Blocking,
                &crate::features::profiles::tr_args(
                    "diag.yaml_syntax",
                    &[("line", line.to_string()), ("column", col.to_string())],
                ),
            ));
            return Preview {
                diagnostics,
                valid: false,
                syntax_line: Some(line as u32),
                tree: Value::Null,
                enhanced_yaml: String::new(),
                final_yaml: String::new(),
                diff: String::new(),
                digest: sha256_hex(clean.as_bytes()),
            };
        }
    };
    diagnostics.extend(shape_diagnostics(&tree_yaml));
    let mut enhanced = tree_yaml.clone();
    if let serde_yaml::Value::Mapping(m) = &mut enhanced
        && !m.contains_key("mode")
    {
        m.insert(
            serde_yaml::Value::String("mode".into()),
            serde_yaml::Value::String("rule".into()),
        );
    }
    let enhanced_yaml = serde_yaml::to_string(&enhanced).unwrap_or_else(|_| clean.to_string());
    let mut final_tree = enhanced.clone();
    if let Err(d) = apply_override(&mut final_tree, override_yaml.unwrap_or("")) {
        diagnostics.push(d);
    }
    let final_yaml = serde_yaml::to_string(&final_tree).unwrap_or_else(|_| enhanced_yaml.clone());
    let diff = unified_diff(clean, &final_yaml);
    let valid = !diagnostics
        .iter()
        .any(|d| matches!(d.severity, Severity::Error | Severity::Blocking));
    Preview {
        diagnostics,
        valid,
        syntax_line: None,
        tree: yaml_to_json(&enhanced),
        enhanced_yaml,
        final_yaml: final_yaml.clone(),
        diff,
        digest: sha256_hex(final_yaml.as_bytes()),
    }
}

pub(crate) fn summary_json(r: &Record) -> Value {
    json!({
        "id": r.id, "name": r.name, "origin": r.origin, "revision": r.revision,
        "phase": r.phase, "failure": r.failure, "retryable": r.retryable, "needs_user": r.needs_user,
        "attempts": r.attempts, "auto_update": r.auto_update, "interval_minutes": r.interval_minutes,
        "next_attempt_at": r.next_attempt_at, "last_attempt_at": r.last_attempt_at, "last_success_at": r.last_success_at,
        "updated_at": r.updated_at, "digest": r.current_digest, "title_hint": r.title_hint,
        "link_locked": r.link_locked, "has_link": r.link.is_some(),
        "settings": {
            "user_agent": r.settings.user_agent, "proxy": r.settings.proxy.as_str(), "timeout_secs": r.settings.timeout_secs,
            "has_auth": r.settings.auth_header.is_some(), "auth_invalid": r.settings.auth_invalid,
        },
        "usage": r.cache.usage, "history": r.history.iter().map(|h| json!({"digest":h.digest,"revision":h.revision,"saved_at":h.saved_at})).collect::<Vec<_>>(),
    })
}
