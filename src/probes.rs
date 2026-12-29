//! Shared fixed-target network checks. Desktop uses curl, Android uses the
//! cancellable in-process client. Only report reachability, never playback.
use crate::i18n::t;
use std::sync::atomic::{AtomicBool, Ordering};

pub const MEDIA: [(&str, &str); 2] = [
    ("Netflix", "www.netflix.com"),
    ("Disney+", "www.disneyplus.com"),
];
pub const SITES: [(&str, &str); 8] = [
    ("Apple", "www.apple.com"),
    ("Microsoft", "www.microsoft.com"),
    ("Google", "www.google.com"),
    ("GitHub", "github.com"),
    ("YouTube", "www.youtube.com"),
    ("X", "x.com"),
    ("ChatGPT", "chatgpt.com"),
    ("Gemini", "gemini.google.com"),
];
#[derive(Debug, Clone, PartialEq)]
pub struct Measurement {
    pub code: u16,
    pub ms: u64,
}
impl Measurement {
    pub fn parse(text: &str) -> Result<Self, String> {
        let none = t().probes.no_response;
        let (code, secs) = text.trim().split_once(' ').ok_or(none)?;
        let code = code
            .parse()
            .ok()
            .filter(|n| (100..600).contains(n))
            .ok_or(none)?;
        let seconds = secs
            .parse::<f64>()
            .ok()
            .filter(|n| n.is_finite() && *n >= 0.)
            .ok_or(none)?;
        // A zero delay in the node UI means timeout. A completed request never does.
        Ok(Self {
            code,
            ms: ((seconds * 1000.).round() as u64).max(1),
        })
    }
}

/// curl proxy arguments for a route: `Local` bypasses every proxy (including
/// environment variables), `Proxy` forces the local mixed port.
#[cfg(any(not(target_os = "android"), test))]
pub fn proxy_args(route: crate::ipinfo::Route) -> (&'static str, String) {
    match route {
        crate::ipinfo::Route::Local => ("*", String::new()),
        crate::ipinfo::Route::Proxy(port) => ("", format!("http://127.0.0.1:{port}")),
    }
}
#[cfg(target_os = "android")]
pub fn request(
    url: &str,
    route: crate::ipinfo::Route,
    media: Option<&str>,
    cancel: &AtomicBool,
) -> Result<(Measurement, Option<String>), String> {
    if cancel.load(Ordering::Relaxed) {
        return Err(t().probes.test_interrupted.into());
    }
    let port = match route {
        crate::ipinfo::Route::Local => None,
        crate::ipinfo::Route::Proxy(port) => Some(port),
    };
    let metrics = crate::platform::android::probe_http(url, port, media.is_some(), 0, cancel)?;
    let (text, effective) = metrics.split_once('\n').ok_or(t().probes.no_response)?;
    Ok((
        Measurement::parse(text)?,
        media.and_then(|host| site_locale(host, effective)),
    ))
}

#[cfg(not(target_os = "android"))]
pub fn request(
    url: &str,
    route: crate::ipinfo::Route,
    media: Option<&str>,
    cancel: &AtomicBool,
) -> Result<(Measurement, Option<String>), String> {
    if cancel.load(Ordering::Relaxed) {
        return Err(t().probes.test_interrupted.into());
    }
    let mut curl = crate::subscriptions::curl()?;
    curl.arg("-q");
    if media.is_some() {
        curl.args(["--location", "--max-redirs", "3", "--proto-redir", "=https"]);
    }
    let (bypass, proxy) = proxy_args(route);
    let output = curl
        .args([
            "--silent",
            "--head",
            "--noproxy",
            bypass,
            "--proxy",
            &proxy,
            "--connect-timeout",
            "5",
            "--max-time",
            "8",
            "--output",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
            "--write-out",
            "%{http_code} %{time_total}\\n%{url_effective}",
            url,
        ])
        .output()
        .map_err(|_| t().probes.no_curl)?;
    if !output.status.success() {
        return Err(if output.status.code() == Some(28) {
            t().probes.timeout
        } else {
            t().probes.connect_failed
        }
        .into());
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let (metrics, url) = text.split_once('\n').ok_or(t().probes.no_response)?;
    Ok((
        Measurement::parse(metrics)?,
        media.and_then(|host| site_locale(host, url)),
    ))
}
pub fn site_locale(host: &str, raw: &str) -> Option<String> {
    let url = url::Url::parse(raw).ok()?;
    let domain = host.strip_prefix("www.")?;
    if url.scheme() != "https" || !matches!(url.host_str(),Some(h) if h==domain || h==host) {
        return None;
    }
    let path = url.path_segments()?.next()?;
    let region = match (domain, path.split_once('-')) {
        ("netflix.com", None) => path,
        ("netflix.com", Some((country, _))) => country,
        ("disneyplus.com", Some((_, country))) => country,
        _ => return None,
    };
    (region.len() == 2 && region.bytes().all(|b| b.is_ascii_alphabetic()))
        .then(|| region.to_ascii_uppercase())
}

pub fn media_status(code: u16) -> &'static str {
    let p = &t().probes;
    match code {
        200..=299 => p.reachable,
        300..=399 => p.redirected,
        403 => p.forbidden,
        451 => p.restricted,
        _ => p.unverified,
    }
}
