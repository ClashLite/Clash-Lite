use serde::{Deserialize, Serialize};
#[cfg(windows)]
use std::path::PathBuf;
use std::{
    fs,
    io::{Read, Write},
    process::{Command, Stdio},
};

use super::storage::read;
use super::{Result, Source, io};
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
    let mut out = Vec::new();
    let (mut acc, mut bits) = (0u32, 0);
    for c in text.trim().bytes().filter(|c| *c != b'=') {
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
    Some(out)
}

pub(crate) fn profile_title(header: &str) -> Option<String> {
    let header = header.trim();
    let title = match header.strip_prefix("base64:") {
        Some(encoded) => String::from_utf8(decode_base64(encoded)?).ok()?,
        None => header.to_owned(),
    };
    let title = title.trim();
    (!title.is_empty() && title.chars().count() <= 64 && !title.chars().any(char::is_control))
        .then(|| title.to_owned())
}

// Keep only the final response's headers, after any redirects.
pub(super) fn response_headers(dump: &str) -> (Option<Usage>, Option<String>) {
    let last = dump
        .split("\r\n\r\n")
        .filter(|block| block.trim_start().starts_with("HTTP/"))
        .last()
        .unwrap_or_default();
    let mut usage = None;
    let mut title = None;
    for line in last.lines().skip(1) {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        match name.trim().to_ascii_lowercase().as_str() {
            "subscription-userinfo" => usage = Usage::parse(value),
            "profile-title" => title = profile_title(value),
            _ => {}
        }
    }
    (usage, title)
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

/// Read-only fetch of a subscription link that has not been imported yet, for the
/// onboarding preview. The link is validated the same way an import validates it.
/// Returns the converted body, the title from the response headers and the normalized
/// link to store when the user goes ahead.
pub(crate) fn fetch_remote(
    url: &str,
) -> std::result::Result<(String, Option<String>, String), &'static str> {
    let source = Source::Remote(url.to_owned()).normalize()?;
    let fetched = source.load(FetchVia::Auto, None, None, None)?;
    let link = match source {
        Source::Remote(link) => link,
        Source::Local(_) => return Err(t().subscription.invalid_link),
    };
    Ok((fetched.body, fetched.title, link))
}

pub(crate) fn curl() -> Result<Command> {
    #[cfg(windows)]
    let mut cmd = Command::new(
        PathBuf::from(std::env::var_os("SystemRoot").ok_or(io())?).join("System32/curl.exe"),
    );
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x08000000);
    #[cfg(not(windows))]
    #[cfg(not(target_os = "linux"))]
    let cmd = Command::new("/usr/bin/curl");
    #[cfg(target_os = "linux")]
    let cmd = Command::new("curl");
    Ok(cmd)
}

pub(crate) fn sanitize_user_agent(ua: Option<String>) -> Result<Option<String>> {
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

pub(crate) fn sanitize_timeout(secs: Option<u32>) -> Result<Option<u32>> {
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
    let default_ua = concat!(
        "mihomo (Clash.Meta compatible) Clash-Lite/",
        env!("CARGO_PKG_VERSION"),
        " Concord"
    );
    let ua = user_agent
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(default_ua);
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
    let _ =
        fs::File::open(headers.path()).and_then(|f| f.take(256 * 1024).read_to_string(&mut dump));
    if !status.success() {
        let (message, transient) = curl_failure(status.code(), &dump);
        *retry = transient;
        return Err(message);
    }
    let (usage, title) = response_headers(&dump);
    Ok(Fetched { body, usage, title })
}
