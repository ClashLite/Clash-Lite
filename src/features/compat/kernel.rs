//! Optional helper that plugs a packaged Concord binary into the compatibility report.
//! The caller owns process/port policy; this helper only runs the short-lived
//! config check (-t) in an isolated temporary directory and never starts a kernel.
use super::redact::{Scrubber, last_resort_scrub};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const VERSION_TIMEOUT: Duration = Duration::from_secs(3);
const CHECK_TIMEOUT: Duration = Duration::from_secs(15);

struct BoundedOutput {
    stdout: Vec<u8>,
    stderr: Vec<u8>,
    success: bool,
    timed_out: bool,
}

/// Run a short-lived helper with concurrent pipe drains and a wall-clock limit.
/// The child is killed and reaped before returning; readers are joined so no pipe handles leak.
fn run_bounded(mut command: Command, timeout: Duration) -> Result<BoundedOutput, String> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn().map_err(|_| "spawn_failed".to_string())?;
    let mut stdout = child.stdout.take().ok_or_else(|| "no_stdout".to_string())?;
    let mut stderr = child.stderr.take().ok_or_else(|| "no_stderr".to_string())?;
    let out_reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stdout.read_to_end(&mut buf);
        buf
    });
    let err_reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stderr.read_to_end(&mut buf);
        buf
    });
    let started = Instant::now();
    let mut timed_out = false;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if started.elapsed() >= timeout => {
                timed_out = true;
                let _ = child.kill();
                break child.wait().ok();
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(15)),
            Err(_) => {
                let _ = child.kill();
                break child.wait().ok();
            }
        }
    };
    let stdout = out_reader.join().unwrap_or_default();
    let stderr = err_reader.join().unwrap_or_default();
    match status {
        Some(status) => Ok(BoundedOutput {
            stdout,
            stderr,
            success: status.success() && !timed_out,
            timed_out,
        }),
        None => Err("wait_failed".into()),
    }
}

pub const KERNEL_NAME: &str = "Concord";
pub const KERNEL_LOCKED_VERSION: &str = "v0.1.0+3";
/// SHA-256 values published in scripts/concord.lock. The helper never executes
/// a path merely because the UI or an action payload named it: only a packaged
/// locked artifact is allowed across the process boundary.
const LOCKED_SHA256: [&str; 6] = [
    "80e886673a92ea166bdbc051e588ea3227217ca4557d0fa80c7cd10379750613",
    "f3657035e4c0342a0e29c26c74149dca94a3f0b8df9bd9f17848c91003ec1043",
    "b0262ae8cb566a271b1ba92932c41fe6aed8799af6a22471bd5d47bb41a922a6",
    "5adf269199faeab00b57c66a20c6298527698713043d36d578834fae277b5221",
    "6ddccdbb94b4fb5de537ea2f649142a4fca306826711729fd099ef42cbb94d42",
    "37e26a3c11c7ab8f7a0696561b5fca315f954bd4b8595209df9173caf75c740b",
];

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct KernelCheck {
    pub attempted: bool,
    pub ok: bool,
    pub executable: String,
    pub executable_sha256: Option<String>,
    pub version: Option<String>,
    pub warnings: Vec<Value>,
    pub code: String,
    pub detail: String,
}

fn scrub_diag(diag: &Value, scrubber: &Scrubber) -> Value {
    scrubber.scrub_value(diag)
}

/// Classify `concord -t` output without touching a process. Kept separate so
/// report parsing and failure precedence can be tested without a real kernel.
pub(super) fn classify_kernel_output(
    stdout: &[u8],
    exit_success: bool,
    version: Option<&str>,
    expected_version: &str,
    scrubber: &Scrubber,
) -> (bool, &'static str, Vec<Value>) {
    let report: Option<Value> = serde_json::from_slice(stdout).ok();
    let mut warnings: Vec<Value> = Vec::new();
    if let Some(rep) = &report
        && let Some(list) = rep
            .pointer("/diagnostics/warnings")
            .and_then(Value::as_array)
    {
        warnings = list.iter().map(|d| scrub_diag(d, scrubber)).collect();
    }
    let version_matches =
        expected_version.is_empty() || version.is_some_and(|v| v.contains(expected_version));
    let hard_error = warnings.iter().any(|w| {
        w.get("level")
            .and_then(Value::as_str)
            .is_some_and(|l| l != "info")
    });
    let (ok, code) = if !exit_success || hard_error {
        (false, "kernel_rejected")
    } else if report.is_none() {
        (false, "kernel_report_missing")
    } else if !version_matches {
        (false, "kernel_version_mismatch")
    } else {
        (true, "kernel_accepted")
    };
    (ok, code, warnings)
}

// Runs the kernel config check on a synthetic candidate. It never starts a
// long-lived kernel, never opens a port and never writes logs to disk.
pub fn verify_candidate(
    exe: &Path,
    yaml: &str,
    secret: &str,
    expected_version: &str,
) -> KernelCheck {
    let mut scrubber = Scrubber::new();
    if !secret.is_empty() {
        scrubber.add_secret(secret);
    }
    let exe_name = exe
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("kernel")
        .to_string();
    let mut check = KernelCheck {
        attempted: false,
        ok: false,
        executable: exe_name,
        executable_sha256: None,
        version: None,
        warnings: Vec::new(),
        code: "kernel_not_checked".into(),
        detail: String::new(),
    };
    let bytes = match std::fs::read(exe) {
        Ok(b) => b,
        Err(_) => {
            check.code = "kernel_unavailable".into();
            check.detail = "kernel executable could not be read".into();
            return check;
        }
    };
    let hash = super::engine::sha256_hex(&bytes);
    check.executable_sha256 = Some(hash.clone());
    if !LOCKED_SHA256.contains(&hash.as_str()) {
        check.code = "kernel_untrusted_executable".into();
        check.detail = "executable hash is not a Concord build listed in scripts/concord.lock; nothing was executed".into();
        return check;
    }
    let mut version_cmd = Command::new(exe);
    version_cmd.arg("-v").stderr(Stdio::null());
    if let Ok(v) = run_bounded(version_cmd, VERSION_TIMEOUT)
        && !v.timed_out
    {
        let raw = String::from_utf8_lossy(&v.stdout).trim().to_string();
        check.version = Some(scrubber.scrub_text(&raw));
    }
    let dir = match tempfile::Builder::new()
        .prefix("clashlite-compat-check-")
        .tempdir()
    {
        Ok(d) => d,
        Err(_) => {
            check.code = "kernel_temp_unavailable".into();
            check.detail = "temporary directory could not be created".into();
            return check;
        }
    };
    let cfg = dir.path().join("candidate.yaml");
    if std::fs::write(&cfg, yaml.as_bytes()).is_err() {
        check.code = "kernel_temp_unavailable".into();
        check.detail = "candidate could not be staged for the kernel check".into();
        return check;
    }
    check.attempted = true;
    let mut check_cmd = Command::new(exe);
    check_cmd
        .arg("-t")
        .arg("-c")
        .arg(&cfg)
        .current_dir(dir.path());
    let output = run_bounded(check_cmd, CHECK_TIMEOUT);
    let _ = std::fs::remove_file(&cfg);
    let out = match output {
        Ok(o) => o,
        Err(_) => {
            check.code = "kernel_spawn_failed".into();
            check.detail = "kernel check process could not be started".into();
            return check;
        }
    };
    if out.timed_out {
        check.code = "kernel_timeout".into();
        check.detail = "kernel -t exceeded the bounded check time and was terminated; no acceptance was inferred".into();
        return check;
    }
    let (ok, code, warnings) = classify_kernel_output(
        &out.stdout,
        out.success,
        check.version.as_deref(),
        expected_version,
        &scrubber,
    );
    check.ok = ok;
    check.code = code.into();
    check.detail = match code {
        "kernel_rejected" => "kernel rejected the candidate configuration".into(),
        "kernel_report_missing" => "kernel check produced no parseable diagnostics report".into(),
        "kernel_version_mismatch" => {
            "kernel version does not match the locked compatibility table".into()
        }
        "kernel_timeout" => {
            "kernel -t timed out and was terminated; runtime behaviour is unproven".into()
        }
        _ => "kernel -t accepted the candidate; runtime behaviour remains unproven".into(),
    };
    check.warnings = warnings;
    if !out.success {
        let stderr = String::from_utf8_lossy(&out.stderr);
        let scrubbed = last_resort_scrub(
            stderr.trim(),
            if secret.is_empty() {
                None
            } else {
                Some(secret)
            },
        );
        if !scrubbed.is_empty() && check.detail.len() < 400 {
            check.detail = format!(
                "{}: {}",
                check.detail,
                scrubber.scrub_text(&scrubbed.chars().take(240).collect::<String>())
            );
        }
    }
    check
}
