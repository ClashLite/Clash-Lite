use serde::{Deserialize, Serialize};
#[cfg(windows)]
use std::path::PathBuf;
use std::{fs, io::Read, process::Command};
#[cfg(not(target_os = "android"))]
use std::{io::Write, process::Stdio};

use super::storage::read;
use super::{Result, io};
use crate::i18n::t;

/// Traffic reported by the provider's `subscription-userinfo` header.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Usage {
    pub upload: u64,
    pub download: u64,
    pub total: u64,
    #[serde(default)]
    pub expire: Option<u64>,
}
impl Usage {
    pub(crate) fn parse(header: &str) -> Option<Self> {
        let mut usage = Usage::default();
        let mut seen = false;
        for part in header.split(';') {
            let Some((key, value)) = part.split_once('=') else {
                continue;
            };
            // Some providers send floats or scientific notation.
            let Some(n) = value
                .trim()
                .parse::<f64>()
                .ok()
                .filter(|n| n.is_finite() && *n >= 0.)
                .map(|n| n as u64)
            else {
                continue;
            };
            match key.trim().to_ascii_lowercase().as_str() {
                "upload" => usage.upload = n,
                "download" => usage.download = n,
                "total" => usage.total = n,
                "expire" => usage.expire = (n > 0).then_some(n),
                _ => continue,
            }
            seen = true;
        }
        seen.then_some(usage)
    }
    pub fn used(&self) -> u64 {
        self.upload.saturating_add(self.download)
    }
}

pub(super) struct Fetched {
    pub(super) body: String,
    pub(super) usage: Option<Usage>,
    pub(super) title: Option<String>,
}

pub(crate) fn decode_base64(text: &str) -> Option<Vec<u8>> {
    let text = text.trim();
    let digits = text.trim_end_matches('=');
    let padding = text.len() - digits.len();
    if padding > 2 || (padding != 0 && !text.len().is_multiple_of(4)) {
        return None;
    }
    let mut out = Vec::with_capacity(digits.len() / 4 * 3);
    let (mut acc, mut bits) = (0u32, 0);
    for c in digits.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        };
        acc = (acc << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    // Unpadded feeds are common. A dangling sextet or non-zero unused bits
    // would silently discard data at the end of a partial response.
    (bits < 6 && acc & ((1 << bits) - 1) == 0).then_some(out)
}

fn clean_title(raw: &str) -> Option<String> {
    let title = raw.trim();
    (!title.is_empty() && title.chars().count() <= 64 && !title.chars().any(char::is_control))
        .then(|| title.to_owned())
}

pub(super) fn percent_decode(text: &str) -> Option<Vec<u8>> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return None;
            }
            let hi = (bytes[i + 1] as char).to_digit(16)?;
            let lo = (bytes[i + 2] as char).to_digit(16)?;
            out.push(((hi << 4) | lo) as u8);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    Some(out)
}

fn split_disposition_params(header: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut start = 0;
    let mut in_quotes = false;
    let mut escaped = false;
    for (idx, ch) in header.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if in_quotes && ch == '\\' {
            escaped = true;
            continue;
        }
        if ch == '"' {
            in_quotes = !in_quotes;
        } else if ch == ';' && !in_quotes {
            parts.push(&header[start..idx]);
            start = idx + 1;
        }
    }
    parts.push(&header[start..]);
    parts
}

fn unquote_disposition(value: &str) -> String {
    let trimmed = value.trim();
    let Some(inner) = trimmed.strip_prefix('"').and_then(|s| s.strip_suffix('"')) else {
        return trimmed.to_owned();
    };
    let mut out = String::with_capacity(inner.len());
    let mut escaped = false;
    for ch in inner.chars() {
        if escaped {
            out.push(ch);
            escaped = false;
        } else if ch == '\\' {
            escaped = true;
        } else {
            out.push(ch);
        }
    }
    if escaped {
        out.push('\\');
    }
    out
}

fn strip_profile_ext(name: &str) -> &str {
    let lower = name.to_ascii_lowercase();
    for ext in [".yaml", ".yml", ".json"] {
        if lower.ends_with(ext) {
            return &name[..name.len() - ext.len()];
        }
    }
    name
}

pub(crate) fn profile_title(header: &str) -> Option<String> {
    let header = header.trim();
    let title = match header.strip_prefix("base64:") {
        Some(encoded) => String::from_utf8(decode_base64(encoded)?).ok()?,
        None => header.to_owned(),
    };
    clean_title(&title)
}

pub(crate) fn content_disposition_title(header: &str) -> Option<String> {
    let mut extended = None;
    let mut plain = None;
    for param in split_disposition_params(header).into_iter().skip(1) {
        let Some((key, value)) = param.split_once('=') else {
            continue;
        };
        let key = key.trim().to_ascii_lowercase();
        let value = value.trim();
        if key == "filename*" {
            let mut segs = value.splitn(3, '\'');
            let charset = segs.next().unwrap_or_default().trim();
            let _lang = segs.next()?;
            let encoded = segs.next()?.trim();
            let cs = charset.to_ascii_lowercase();
            if matches!(cs.as_str(), "" | "utf-8" | "utf8" | "us-ascii" | "ascii")
                && let Some(bytes) = percent_decode(encoded)
                && let Ok(decoded) = String::from_utf8(bytes)
            {
                extended = Some(decoded);
            }
        } else if key == "filename" && plain.is_none() {
            plain = Some(unquote_disposition(value));
        }
    }
    let raw = extended.or(plain)?;
    let base = raw.rsplit(['/', '\\']).next().unwrap_or(&raw);
    clean_title(strip_profile_ext(base.trim()))
}

// Keep only the final response's headers, after any redirects.
pub(super) fn response_headers(dump: &str) -> (Option<Usage>, Option<String>) {
    let last = dump
        .split("\r\n\r\n")
        .filter(|block| block.trim_start().starts_with("HTTP/"))
        .last()
        .unwrap_or_default();
    let mut usage = None;
    let mut profile = None;
    let mut disposition = None;
    for line in last.lines().skip(1) {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        match name.trim().to_ascii_lowercase().as_str() {
            "subscription-userinfo" => usage = Usage::parse(value),
            "profile-title" => {
                if let Some(t) = profile_title(value) {
                    profile = Some(t);
                }
            }
            "content-disposition" => {
                if let Some(t) = content_disposition_title(value) {
                    disposition = Some(t);
                }
            }
            _ => {}
        }
    }
    (usage, profile.or(disposition))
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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FetchVia {
    #[default]
    Auto,
    Direct,
    Proxy,
}

pub fn curl() -> Result<Command> {
    #[cfg(windows)]
    let mut cmd = Command::new(
        PathBuf::from(std::env::var_os("SystemRoot").ok_or(io())?).join("System32/curl.exe"),
    );
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x08000000);
    #[cfg(target_os = "android")]
    let cmd = Command::new("/system/bin/curl");
    #[cfg(not(any(windows, target_os = "linux", target_os = "android")))]
    let cmd = Command::new("/usr/bin/curl");
    #[cfg(target_os = "linux")]
    let cmd = Command::new("curl");
    Ok(cmd)
}

/// Default User-Agent used when neither the subscription nor global settings
/// specifies one. Avoids legacy client tokens that cause panels to downgrade
/// responses to empty YAML or Base64 link lists.
pub const DEFAULT_USER_AGENT: &str = "mihomo/1.19.0 clash.meta/1.19.0 Clash-Meta/1.19.0";

pub fn sanitize_user_agent(ua: Option<String>) -> Result<Option<String>> {
    let Some(raw) = ua else {
        return Ok(None);
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.len() > 256 || trimmed.chars().any(char::is_control) {
        return Err(t().subscription.invalid_user_agent);
    }
    Ok(Some(trimmed.to_owned()))
}

pub fn sanitize_timeout(secs: Option<u32>) -> Result<Option<u32>> {
    match secs {
        None => Ok(None),
        Some(n) if (5..=120).contains(&n) => Ok(Some(n)),
        Some(_) => Err(t().subscription.invalid_timeout),
    }
}

// A retry gets fresh pipes and files. Never append to a partial subscription.
pub(super) fn download(
    url: &str,
    via: FetchVia,
    port: Option<u16>,
    user_agent: Option<&str>,
    timeout_secs: Option<u32>,
) -> Result<Fetched> {
    let mut retry = false;
    match download_once(url, via, port, user_agent, timeout_secs, &mut retry) {
        Err(_) if retry => {
            std::thread::sleep(std::time::Duration::from_secs(2));
            download_once(url, via, port, user_agent, timeout_secs, &mut retry)
        }
        result => result,
    }
}

#[cfg(any(not(target_os = "android"), test))]
pub(super) fn curl_failure(code: Option<i32>, headers: &str) -> (&'static str, bool) {
    let s = &t().subscription;
    match code {
        Some(51 | 58 | 60 | 77 | 83 | 90 | 91) => (s.certificate, false),
        Some(5 | 6 | 7 | 18 | 28 | 52 | 55 | 56 | 92) => (s.network, true),
        Some(22) => {
            let status = headers
                .lines()
                .rev()
                .find(|line| line.starts_with("HTTP/"))
                .and_then(|line| line.split_whitespace().nth(1))
                .and_then(|s| s.parse::<u16>().ok());
            match status {
                Some(408 | 500 | 502 | 503 | 504) => (s.unavailable, true),
                Some(429) => (s.rate_limited, false),
                _ => (s.fetch, false),
            }
        }
        _ => (s.fetch, false),
    }
}

fn download_once(
    url: &str,
    via: FetchVia,
    port: Option<u16>,
    user_agent: Option<&str>,
    timeout_secs: Option<u32>,
    retry: &mut bool,
) -> Result<Fetched> {
    #[cfg(target_os = "android")]
    {
        download_once_android(url, via, port, user_agent, timeout_secs, retry)
    }
    #[cfg(not(target_os = "android"))]
    {
        let proxy_arg = match via {
            FetchVia::Auto | FetchVia::Direct => None,
            FetchVia::Proxy => {
                let Some(port) = port else {
                    return Err(t().subscription.proxy_required);
                };
                Some(format!("http://127.0.0.1:{port}"))
            }
        };
        let max_time = timeout_secs.unwrap_or(25).clamp(5, 120).to_string();
        let connect_timeout = timeout_secs.unwrap_or(25).clamp(5, 8).to_string();
        let ua = user_agent
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(DEFAULT_USER_AGENT);
        // Headers go to a private file and only two of them are kept. Cookies are discarded.
        let headers = tempfile::NamedTempFile::new().map_err(|_| io())?;
        let quote = |s: &str| s.replace('\\', "\\\\").replace('"', "\\\"");
        let mut cmd = curl()?;
        if via == FetchVia::Direct {
            cmd.args(["--noproxy", "*"]);
        } else if let Some(proxy) = &proxy_arg {
            cmd.args(["--noproxy", "", "--proxy", proxy]);
        }
        // Keep private URLs out of process listings, shell expansion and diagnostic logs.
        let mut child = cmd
            .args([
                "-q",
                "--globoff",
                "--fail",
                "--silent",
                "--compressed",
                "--location",
                "--max-redirs",
                "4",
                "--proto",
                "=http,https",
                "--proto-redir",
                if url.starts_with("https:") {
                    "=https"
                } else {
                    "=http,https"
                },
                "--connect-timeout",
                &connect_timeout,
                "--max-time",
                &max_time,
                "--user-agent",
                // Request the extended Clash.Meta format without claiming a third-party version.
                ua,
                "--config",
                "-",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| t().subscription.no_curl)?;
        let written = writeln!(
            child.stdin.take().unwrap(),
            "url = \"{}\"\ndump-header = \"{}\"",
            quote(url),
            quote(&headers.path().to_string_lossy())
        )
        .map_err(|_| super::fetch());
        // Close the config pipe before waiting for curl to produce output.
        let result = written.and_then(|_| read(child.stdout.take().unwrap()));
        if result.is_err() {
            let _ = child.kill();
        }
        let status = child.wait().map_err(|_| super::fetch())?;
        let body = result?;
        let mut dump = String::new();
        let _ = fs::File::open(headers.path())
            .and_then(|f| f.take(256 * 1024).read_to_string(&mut dump));
        if !status.success() {
            let (message, transient) = curl_failure(status.code(), &dump);
            *retry = transient;
            return Err(message);
        }
        let (usage, title) = response_headers(&dump);
        Ok(Fetched { body, usage, title })
    }
}

#[cfg(target_os = "android")]
fn download_once_android(
    url: &str,
    via: FetchVia,
    port: Option<u16>,
    user_agent: Option<&str>,
    timeout_secs: Option<u32>,
    retry: &mut bool,
) -> Result<Fetched> {
    let proxy_port = match via {
        FetchVia::Auto | FetchVia::Direct => None,
        FetchVia::Proxy => {
            let Some(port) = port else {
                return Err(t().subscription.proxy_required);
            };
            Some(port)
        }
    };
    let timeout = timeout_secs.unwrap_or(25).clamp(5, 120);
    let ua = user_agent
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(DEFAULT_USER_AGENT);
    let response = crate::platform::android::request(
        url,
        proxy_port,
        via == FetchVia::Direct,
        ua,
        timeout,
        20 * 1024 * 1024,
        Some(crate::platform::android::progress::Kind::Profile),
    )?;
    android_status(response.status, retry)?;
    let body_file = response.body;
    let headers_file = response.headers;
    let body = fs::File::open(body_file.path())
        .map_err(|_| io())
        .and_then(read)?;
    let mut dump = String::new();
    let _ = fs::File::open(headers_file.path())
        .and_then(|f| f.take(256 * 1024).read_to_string(&mut dump));
    let (usage, title) = response_headers(&dump);
    Ok(Fetched { body, usage, title })
}

#[cfg(any(target_os = "android", test))]
fn android_status(code: i32, retry: &mut bool) -> Result<()> {
    *retry = matches!(code, -1 | -5 | 408 | 500 | 502 | 503 | 504);
    let s = &t().subscription;
    match code {
        200..=299 => Ok(()),
        -1 => Err(s.network),
        -2 => Err(s.certificate),
        -3 => Err(s.too_large),
        -4 => Err(s.invalid_link),
        -5 | 408 | 504 => Err(s.request_timeout),
        500 | 502 | 503 => Err(s.unavailable),
        429 => Err(s.rate_limited),
        _ => Err(s.fetch),
    }
}

#[test]
fn android_request_errors_are_distinct_and_retry_only_transient_failures() {
    let s = &t().subscription;
    for (code, msg, retry) in [
        (-1, s.network, true),
        (-2, s.certificate, false),
        (-3, s.too_large, false),
        (-4, s.invalid_link, false),
        (-5, s.request_timeout, true),
        (408, s.request_timeout, true),
        (429, s.rate_limited, false),
        (503, s.unavailable, true),
        (404, s.fetch, false),
    ] {
        let mut actual = !retry;
        assert_eq!(android_status(code, &mut actual), Err(msg));
        assert_eq!(actual, retry);
    }
    assert!(android_status(200, &mut false).is_ok());
}

#[test]
fn default_user_agent_is_valid_and_compatible() {
    let lower = DEFAULT_USER_AGENT.to_ascii_lowercase();
    assert!(lower.contains("mihomo"));
    assert!(lower.contains("clash.meta"));
    assert!(lower.contains("clash-meta"));
    for downgraded in ["concord", "curl", "mozilla", "clash-lite"] {
        assert!(
            !lower.contains(downgraded),
            "unexpected token: {downgraded}"
        );
    }
    assert_eq!(
        sanitize_user_agent(Some(DEFAULT_USER_AGENT.to_owned())).unwrap(),
        Some(DEFAULT_USER_AGENT.to_owned())
    );
}
