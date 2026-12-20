//! Constrained HTTP transfer: one hop per call, bounded redirects/time/size,
//! credentials go through stdin config only and are dropped across origins.
use super::core::{DownloadSettings, MAX_BODY, MAX_REDIRECTS, ProxyMode};
use std::io::{Read, Write};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

#[derive(Clone, Debug)]
pub(crate) struct HttpRequest {
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub timeout_secs: u32,
    pub proxy: ProxyChoice,
    pub max_body: usize,
}

#[derive(Clone, Debug)]
pub(crate) enum ProxyChoice {
    Auto,
    Direct,
    Current(String),
}

pub(crate) struct HttpResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum TransferError {
    Canceled,
    Timeout,
    TooLarge,
    InvalidRedirect,
    Unavailable,
    Transport,
    Connect,
    Tls,
    Protocol,
    TooManyRedirects,
    ProxyUnavailable,
}
impl TransferError {
    pub(crate) fn kind(&self) -> &'static str {
        match self {
            TransferError::Canceled => "cancelled",
            TransferError::Timeout => "timeout",
            TransferError::TooLarge => "too_large",
            TransferError::TooManyRedirects => "too_many_redirects",
            TransferError::InvalidRedirect => "invalid_redirect",
            TransferError::Unavailable => "transport_unavailable",
            TransferError::Transport => "transport",
            TransferError::Connect => "connect",
            TransferError::Tls => "tls",
            TransferError::Protocol => "protocol",
            TransferError::ProxyUnavailable => "proxy_unavailable",
        }
    }
    pub(crate) fn retryable(&self) -> bool {
        matches!(
            self,
            TransferError::Timeout | TransferError::Connect | TransferError::Transport
        )
    }
}

pub(crate) trait Transport: Send + Sync {
    fn send(
        &self,
        request: &HttpRequest,
        cancel: &AtomicBool,
    ) -> Result<HttpResponse, TransferError>;
}

pub(crate) struct CurlTransport;
impl Transport for CurlTransport {
    fn send(
        &self,
        request: &HttpRequest,
        cancel: &AtomicBool,
    ) -> Result<HttpResponse, TransferError> {
        let mut cmd = crate::subscriptions::curl().map_err(|_| TransferError::Unavailable)?;
        let header_file = tempfile::NamedTempFile::new().map_err(|_| TransferError::Transport)?;
        let body_file = tempfile::NamedTempFile::new().map_err(|_| TransferError::Transport)?;
        let header_path = header_file.path().to_path_buf();
        let body_path = body_file.path().to_path_buf();

        let mut cfg = String::new();
        cfg.push_str("silent\nshow-error\ncompressed\ngloboff\nproto = \"=http,https\"\n");
        let mut arg = |name: &str, value: &str| {
            cfg.push_str(name);
            cfg.push_str(" = \"");
            for ch in value.chars() {
                for c in ch.escape_default() {
                    cfg.push(c);
                }
            }
            cfg.push_str("\"\n");
        };
        arg("url", &request.url);
        arg("request", "GET");
        arg("user-agent", &user_agent_header(&request.headers));
        for (name, value) in &request.headers {
            if name.eq_ignore_ascii_case("user-agent") {
                continue;
            }
            arg("header", &format!("{name}: {value}"));
        }
        arg(
            "connect-timeout",
            &request.timeout_secs.clamp(1, 8).to_string(),
        );
        arg("max-time", &request.timeout_secs.max(1).to_string());
        arg("max-filesize", &request.max_body.to_string());
        arg("dump-header", &header_path.to_string_lossy());
        arg("output", &body_path.to_string_lossy());
        arg("write-out", "%{http_code}");
        match &request.proxy {
            ProxyChoice::Auto => {}
            ProxyChoice::Direct => cfg.push_str("noproxy = \"*\"\n"),
            ProxyChoice::Current(url) => arg("proxy", url),
        }
        let _ = cmd
            .args(["-q", "--config", "-"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = cmd.spawn().map_err(|_| TransferError::Unavailable)?;
        if let Some(mut stdin) = child.stdin.take()
            && stdin.write_all(cfg.as_bytes()).is_err()
        {
            let _ = child.kill();
            return Err(TransferError::Transport);
        }
        let start = Instant::now();
        let wall =
            Duration::from_secs(u64::from(request.timeout_secs.max(1))) + Duration::from_secs(2);
        loop {
            if cancel.load(Ordering::SeqCst) {
                let _ = child.kill();
                let _ = child.wait();
                return Err(TransferError::Canceled);
            }
            if start.elapsed() > wall {
                let _ = child.kill();
                let _ = child.wait();
                return Err(TransferError::Timeout);
            }
            if let Ok(metadata) = std::fs::metadata(&body_path)
                && metadata.len() > request.max_body as u64
            {
                let _ = child.kill();
                let _ = child.wait();
                return Err(TransferError::TooLarge);
            }
            match child.try_wait() {
                Ok(Some(status)) => {
                    let output = child
                        .wait_with_output()
                        .map_err(|_| TransferError::Transport)?;
                    return finish(
                        status.code(),
                        &output.stdout,
                        &output.stderr,
                        &header_path,
                        &body_path,
                        request.max_body,
                    );
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(15)),
                Err(_) => {
                    let _ = child.kill();
                    return Err(TransferError::Transport);
                }
            }
        }
    }
}

fn user_agent_header(headers: &[(String, String)]) -> String {
    headers
        .iter()
        .find(|(n, _)| n.eq_ignore_ascii_case("user-agent"))
        .map(|(_, v)| v.clone())
        .unwrap_or_else(|| super::core::DEFAULT_UA.to_string())
}

fn finish(
    code: Option<i32>,
    stdout: &[u8],
    _stderr: &[u8],
    header_path: &std::path::Path,
    body_path: &std::path::Path,
    max_body: usize,
) -> Result<HttpResponse, TransferError> {
    let out = String::from_utf8_lossy(stdout);
    let mut lines = out.lines();
    let status: u16 = lines
        .next()
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(0);
    if let Some(code) = code
        && code != 0
    {
        return Err(match code {
            28 => TransferError::Timeout,
            6 | 7 | 52 => TransferError::Connect,
            35 | 51 | 53 | 54 | 58 | 59 | 60 | 66 | 77 | 80 | 82 | 83 | 90 | 91 => {
                TransferError::Tls
            }
            18 | 56 | 61 | 92 => TransferError::Protocol,
            63 => TransferError::TooLarge,
            _ => TransferError::Transport,
        });
    }
    if status == 0 {
        return Err(TransferError::Protocol);
    }
    let mut dump = String::new();
    let hf = std::fs::File::open(header_path).map_err(|_| TransferError::Transport)?;
    hf.take(262144)
        .read_to_string(&mut dump)
        .map_err(|_| TransferError::Transport)?;
    let mut headers = Vec::new();
    let blocks: Vec<&str> = dump
        .split("\r\n\r\n")
        .filter(|b| b.trim_start().starts_with("HTTP/"))
        .collect();
    if let Some(block) = blocks.last() {
        for line in block.lines().skip(1) {
            if let Some((n, v)) = line.split_once(':') {
                headers.push((n.trim().to_ascii_lowercase(), v.trim().to_string()));
            }
        }
    }
    let body = std::fs::read(body_path).map_err(|_| TransferError::Transport)?;
    if body.len() > max_body {
        return Err(TransferError::TooLarge);
    }
    Ok(HttpResponse {
        status,
        headers,
        body,
    })
}

fn header_value(headers: &[(String, String)], name: &str) -> Option<String> {
    headers
        .iter()
        .find(|(n, _)| n.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.clone())
}

#[derive(Debug)]
pub(crate) struct Fetched {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

fn origin_of(u: &url::Url) -> (String, Option<String>, Option<u16>) {
    (
        u.scheme().to_string(),
        u.host_str().map(|h| h.to_string()),
        u.port_or_known_default(),
    )
}

/// Fetch one resource, following at most MAX_REDIRECTS redirects. Once a redirect
/// crosses scheme/host/port the Authorization-style header is withdrawn.
pub(crate) fn fetch_with_redirects(
    transport: &dyn Transport,
    url: &str,
    settings: &DownloadSettings,
    current_proxy: Option<&str>,
    auth_header: Option<&str>,
    extra_headers: &[(String, String)],
    cancel: &AtomicBool,
) -> Result<Fetched, TransferError> {
    let started = Instant::now();
    let mut current = url::Url::parse(url).map_err(|_| TransferError::InvalidRedirect)?;
    let original_origin = origin_of(&current);
    let mut auth = auth_header.map(|s| s.to_string());
    let mut redirects = 0usize;
    loop {
        if cancel.load(Ordering::SeqCst) {
            return Err(TransferError::Canceled);
        }
        let elapsed = started.elapsed();
        let total = Duration::from_secs(u64::from(settings.timeout_secs.max(1)));
        if elapsed >= total {
            return Err(TransferError::Timeout);
        }
        let remaining = (total - elapsed)
            .as_secs()
            .clamp(1, u64::from(settings.timeout_secs.max(1))) as u32;
        let proxy = match settings.proxy {
            ProxyMode::Auto => ProxyChoice::Auto,
            ProxyMode::Direct => ProxyChoice::Direct,
            ProxyMode::CurrentProxy => {
                let Some(p) = current_proxy.filter(|p| !p.trim().is_empty()) else {
                    return Err(TransferError::ProxyUnavailable);
                };
                ProxyChoice::Current(p.to_string())
            }
        };
        let mut headers = vec![(
            "User-Agent".to_string(),
            settings
                .user_agent
                .clone()
                .unwrap_or_else(|| super::core::DEFAULT_UA.to_string()),
        )];
        for (name, value) in extra_headers {
            // Conditional headers are not credentials and survive same-origin redirects.
            headers.push((name.clone(), value.clone()));
        }
        if let Some((n, v)) = auth.as_deref().and_then(|a| a.split_once(':')) {
            headers.push((n.trim().to_string(), v.trim().to_string()));
        }
        let request = HttpRequest {
            url: current.to_string(),
            headers,
            timeout_secs: remaining,
            proxy,
            max_body: MAX_BODY,
        };
        let response = transport.send(&request, cancel)?;
        if matches!(response.status, 301 | 302 | 303 | 307 | 308) {
            let Some(location) = header_value(&response.headers, "location") else {
                return Err(TransferError::InvalidRedirect);
            };
            redirects += 1;
            if redirects > MAX_REDIRECTS {
                return Err(TransferError::TooManyRedirects);
            }
            let next = current
                .join(&location)
                .map_err(|_| TransferError::InvalidRedirect)?;
            if !matches!(next.scheme(), "http" | "https") || next.host_str().is_none() {
                return Err(TransferError::InvalidRedirect);
            }
            if origin_of(&next) != original_origin {
                auth = None;
            }
            current = next;
            continue;
        }
        return Ok(Fetched {
            status: response.status,
            headers: response.headers,
            body: response.body,
        });
    }
}

/// Validate a user-supplied authorization header. Returns a canonical "Name: value".
pub(crate) fn validate_auth_header(raw: &str) -> Result<String, &'static str> {
    if raw.len() > 4096
        || raw.chars().any(|c| c.is_control())
        || raw.contains('\n')
        || raw.contains('\r')
    {
        return Err("header.control");
    }
    let Some((name, value)) = raw.split_once(':') else {
        return Err("header.format");
    };
    let name = name.trim();
    let value = value.trim();
    if name.is_empty() || value.is_empty() {
        return Err("header.format");
    }
    let lname = name.to_ascii_lowercase();
    let forbidden = [
        "host",
        "content-length",
        "transfer-encoding",
        "connection",
        "proxy-authorization",
        "proxy-authenticate",
        "upgrade",
        "te",
        "expect",
        "trailer",
        "accept-encoding",
        "content-type",
        "content-encoding",
    ];
    if forbidden.contains(&lname.as_str()) {
        return Err("header.forbidden");
    }
    let allowed = [
        "authorization",
        "x-auth-token",
        "x-api-key",
        "x-token",
        "cookie",
    ];
    if !allowed.contains(&lname.as_str()) {
        return Err("header.unsupported");
    }
    if !name
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err("header.format");
    }
    Ok(format!("{name}: {value}"))
}

/// Validate a custom user agent: one visible line, bounded.
pub(crate) fn validate_user_agent(raw: &str) -> Result<String, &'static str> {
    if raw.is_empty() || raw.len() > 512 || raw.chars().any(|c| c.is_control()) {
        return Err("ua.invalid");
    }
    Ok(raw.to_string())
}

pub(crate) fn parse_retry_after(headers: &[(String, String)], now: u64) -> Option<u64> {
    let raw = header_value(headers, "retry-after")?;
    let raw = raw.trim();
    if let Ok(secs) = raw.parse::<u64>() {
        return Some(now.saturating_add(secs.min(7 * 24 * 3600)));
    }
    // IMF-fixdate: Sun, 06 Nov 1994 08:49:37 GMT
    let parts: Vec<&str> = raw.split_whitespace().collect();
    if parts.len() != 6 {
        return None;
    }
    let day: i64 = parts[1].parse().ok()?;
    let month = match parts[2] {
        "Jan" => 1,
        "Feb" => 2,
        "Mar" => 3,
        "Apr" => 4,
        "May" => 5,
        "Jun" => 6,
        "Jul" => 7,
        "Aug" => 8,
        "Sep" => 9,
        "Oct" => 10,
        "Nov" => 11,
        "Dec" => 12,
        _ => return None,
    };
    let year: i64 = parts[3].parse().ok()?;
    let time: Vec<&str> = parts[4].split(':').collect();
    if time.len() != 3 {
        return None;
    }
    let (h, m, s): (i64, i64, i64) = (
        time[0].parse().ok()?,
        time[1].parse().ok()?,
        time[2].parse().ok()?,
    );
    // days from civil (Howard Hinnant's algorithm)
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    let target = days * 86400 + h * 3600 + m * 60 + s;
    Some(if target > now as i64 {
        ((target - now as i64).min(7 * 24 * 3600)) as u64 + now
    } else {
        now
    })
}

pub(crate) fn parse_usage(headers: &[(String, String)]) -> Option<super::core::UsageInfo> {
    let value = header_value(headers, "subscription-userinfo")?;
    let mut u = super::core::UsageInfo::default();
    let mut seen = false;
    for part in value.split(';') {
        let Some((k, v)) = part.split_once('=') else {
            continue;
        };
        let Some(n) = v
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|n| n.is_finite() && *n >= 0.0)
            .map(|n| n as u64)
        else {
            continue;
        };
        match k.trim().to_ascii_lowercase().as_str() {
            "upload" => u.upload = n,
            "download" => u.download = n,
            "total" => u.total = n,
            "expire" => u.expire = (n > 0).then_some(n),
            _ => continue,
        }
        seen = true;
    }
    seen.then_some(u)
}

fn base64_decode(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let (mut acc, mut bits) = (0u32, 0u32);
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

pub(crate) fn profile_title(headers: &[(String, String)]) -> Option<String> {
    let raw = header_value(headers, "profile-title")?;
    let raw = raw.trim();
    let title = if let Some(encoded) = raw.strip_prefix("base64:") {
        String::from_utf8(base64_decode(encoded)?).ok()?
    } else {
        raw.to_string()
    };
    let title = title.trim();
    if title.is_empty() || title.chars().count() > 64 || title.chars().any(char::is_control) {
        None
    } else {
        Some(title.to_string())
    }
}

pub(crate) fn response_digest_headers(
    headers: &[(String, String)],
) -> (Option<String>, Option<String>) {
    let mut etag = header_value(headers, "etag");
    if let Some(e) = &etag
        && (e.len() > 512 || e.chars().any(|c| c.is_control()))
    {
        etag = None;
    }
    let mut lm = header_value(headers, "last-modified");
    if let Some(v) = &lm
        && (v.len() > 128 || v.chars().any(|c| c.is_control()))
    {
        lm = None;
    }
    (etag, lm)
}
