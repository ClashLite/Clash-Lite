//! Minimal WebDAV client for explicit user-configured backup remotes.
//! Android uses in-process HTTPS for DAV verbs. Desktop sends credentials through
//! curl's stdin. Neither follows redirects. Plain HTTP is loopback only.
use super::model::{MAX_BUNDLE_BYTES, sha256_hex};
use super::*;
use serde_json::Value;
use serde_json::json;
use std::io::Write;
use std::path::Path;
#[cfg(not(target_os = "android"))]
use std::process::Stdio;

type HttpOutcome = (u16, Vec<(String, String)>, Vec<u8>);

pub(crate) struct Client {
    pub endpoint: String,
    pub username: String,
    pub password: String,
    pub remote: String,
    #[cfg(test)]
    pub(super) use_android: bool,
}

impl std::fmt::Debug for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WebDavClient")
            .field("endpoint", &self.endpoint)
            .finish_non_exhaustive()
    }
}

pub(crate) fn is_loopback_host(host: &str) -> bool {
    let h = host
        .trim_matches(|c| c == '[' || c == ']')
        .to_ascii_lowercase();
    h == "localhost" || h == "127.0.0.1" || h == "::1"
}

pub(crate) fn validate_endpoint(raw: &str) -> Result<(), String> {
    let u = url::Url::parse(raw.trim()).map_err(|_| "webdav_endpoint_invalid".to_string())?;
    match u.scheme() {
        "https" => {}
        "http" => {
            if !u.host_str().map(is_loopback_host).unwrap_or(false) {
                return Err("webdav_https_required".into());
            }
        }
        _ => return Err("webdav_endpoint_invalid".into()),
    }
    if u.host_str().is_none()
        || u.query().is_some()
        || u.fragment().is_some()
        || !u.username().is_empty()
        || u.password().is_some()
    {
        return Err("webdav_endpoint_invalid".into());
    }
    Ok(())
}

pub(crate) fn normalize_remote(raw: &str) -> Result<String, String> {
    let mut parts: Vec<String> = Vec::new();
    for part in raw.trim().trim_matches('/').split('/') {
        if part.is_empty() {
            continue;
        }
        if part == "."
            || part == ".."
            || part.contains('\\')
            || part.chars().any(|c| c.is_control() || c == '?' || c == '#')
        {
            return Err("webdav_remote_invalid".into());
        }
        parts.push(part.to_string());
    }
    Ok(parts.join("/"))
}

const PATH_SEG_ENCODE: &percent_encoding::AsciiSet = &percent_encoding::NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'~');

fn enc_seg(s: &str) -> String {
    percent_encoding::utf8_percent_encode(s, PATH_SEG_ENCODE).to_string()
}

pub(crate) fn parse_backup_name(name: &str) -> Option<(u64, String)> {
    let rest = name.strip_prefix("clash-lite-")?.strip_suffix(".json")?;
    let (ts, hash) = rest.split_once('-')?;
    if ts.is_empty() || hash.len() != 16 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    Some((ts.parse().ok()?, hash.to_ascii_lowercase()))
}

impl Client {
    pub(crate) fn from_config(cfg: &super::WebDavConfig, key_path: &Path) -> Result<Self, String> {
        validate_endpoint(&cfg.endpoint)?;
        let sealed = cfg.password.as_ref().ok_or("webdav_not_configured")?;
        let plain = crypto::unprotect(sealed, key_path)
            .map_err(|_| "webdav_password_unavailable".to_string())?;
        let password =
            String::from_utf8(plain).map_err(|_| "webdav_password_unavailable".to_string())?;
        let remote = normalize_remote(&cfg.remote)?;
        Ok(Client {
            endpoint: cfg.endpoint.trim_end_matches('/').to_string(),
            username: cfg.username.clone(),
            password,
            remote,
            #[cfg(test)]
            use_android: false,
        })
    }

    pub(crate) fn dir_url(&self) -> String {
        if self.remote.is_empty() {
            format!("{}/", self.endpoint)
        } else {
            format!(
                "{}/{}/",
                self.endpoint,
                self.remote
                    .split('/')
                    .map(enc_seg)
                    .collect::<Vec<_>>()
                    .join("/")
            )
        }
    }

    pub(crate) fn file_url(&self, name: &str) -> String {
        format!("{}{}", self.dir_url(), enc_seg(name))
    }

    fn http(
        &self,
        method: &str,
        url: &str,
        headers: &[(&str, String)],
        upload: Option<&Path>,
        max_bytes: u64,
    ) -> Result<HttpOutcome, String> {
        #[cfg(target_os = "android")]
        {
            self.http_android(method, url, headers, upload, max_bytes)
        }
        #[cfg(not(target_os = "android"))]
        {
            #[cfg(test)]
            if self.use_android {
                return self.http_android(method, url, headers, upload, max_bytes);
            }
            self.http_curl(method, url, headers, upload, max_bytes)
        }
    }

    #[cfg(any(target_os = "android", test))]
    fn http_android(
        &self,
        method: &str,
        url: &str,
        headers: &[(&str, String)],
        upload: Option<&Path>,
        max_bytes: u64,
    ) -> Result<HttpOutcome, String> {
        use base64::Engine;
        use std::time::Duration;
        fn failure(err: ureq::Error) -> String {
            match err {
                ureq::Error::Timeout(_) => "webdav_timeout",
                ureq::Error::BodyExceedsLimit(_) => "bundle_too_large",
                _ => "webdav_network",
            }
            .into()
        }
        let agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .proxy(None)
            .max_redirects(0)
            .allow_non_standard_methods(true)
            .timeout_global(Some(Duration::from_secs(if cfg!(test) { 2 } else { 40 })))
            .timeout_connect(Some(Duration::from_secs(5)))
            .build()
            .new_agent();
        let auth = base64::engine::general_purpose::STANDARD
            .encode(format!("{}:{}", self.username, self.password));
        let mut req = ureq::http::Request::builder()
            .method(method)
            .uri(url)
            .header("Authorization", format!("Basic {auth}"));
        for (key, value) in headers {
            req = req.header(*key, value);
        }
        let mut res = if let Some(path) = upload {
            let file = std::fs::File::open(path).map_err(|_| "webdav_temp_failed")?;
            agent.run(req.body(file).map_err(|_| "webdav_endpoint_invalid")?)
        } else {
            agent.run(req.body(()).map_err(|_| "webdav_endpoint_invalid")?)
        }
        .map_err(failure)?;
        let status = res.status().as_u16();
        if res.status().is_redirection() {
            return Err("webdav_status".into());
        }
        let response_headers = res
            .headers()
            .iter()
            .filter_map(|(k, v)| Some((k.to_string(), v.to_str().ok()?.to_string())))
            .collect();
        let body = if max_bytes > 0 && res.status().is_success() {
            res.body_mut()
                .with_config()
                .limit(max_bytes)
                .read_to_vec()
                .map_err(failure)?
        } else {
            Vec::new()
        };
        Ok((status, response_headers, body))
    }

    #[cfg(not(target_os = "android"))]
    fn http_curl(
        &self,
        method: &str,
        url: &str,
        headers: &[(&str, String)],
        upload: Option<&Path>,
        max_bytes: u64,
    ) -> Result<HttpOutcome, String> {
        let mut cmd = crate::subscriptions::curl().map_err(|_| "webdav_network".to_string())?;
        cmd.args(["--config", "-"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut child = cmd.spawn().map_err(|_| "webdav_network".to_string())?;
        let headers_file =
            tempfile::NamedTempFile::new().map_err(|_| "webdav_temp_failed".to_string())?;
        let body_file =
            tempfile::NamedTempFile::new().map_err(|_| "webdav_temp_failed".to_string())?;
        let q = |s: &str| {
            s.replace('\\', "\\\\")
                .replace('"', "\\\"")
                .replace('\r', "\\r")
                .replace('\n', "\\n")
        };
        let mut cfg = String::new();
        // Ambient proxy variables would otherwise route basic-auth WebDAV requests
        // (and loopback test traffic) through a third party. WebDAV is always direct.
        cfg.push_str("silent\nshow-error\ngloboff\nproto = \"=http,https\"\nnoproxy = \"*\"\n");
        // Tests use a short deadline so the real curl timeout path is exercised quickly.
        let (connect_timeout, max_time) = if cfg!(test) { (2, 2) } else { (5, 40) };
        cfg.push_str(&format!(
            "connect-timeout = {connect_timeout}\nmax-time = {max_time}\nmax-redirs = 0\n"
        ));
        cfg.push_str(&format!(
            "request = \"{}\"\nurl = \"{}\"\n",
            q(method),
            q(url)
        ));
        cfg.push_str(&format!(
            "user = \"{}\"\n",
            q(&format!("{}:{}", self.username, self.password))
        ));
        cfg.push_str(&format!(
            "output = \"{}\"\ndump-header = \"{}\"\nwrite-out = \"%{{http_code}}\"\n",
            q(&body_file.path().to_string_lossy()),
            q(&headers_file.path().to_string_lossy())
        ));
        if let Some(path) = upload {
            cfg.push_str(&format!(
                "upload-file = \"{}\"\n",
                q(&path.to_string_lossy())
            ));
        }
        for (k, v) in headers {
            cfg.push_str(&format!("header = \"{}: {}\"\n", q(k), q(v)));
        }
        if max_bytes > 0 {
            cfg.push_str(&format!("max-filesize = {}\n", max_bytes));
        }
        if let Some(stdin) = child.stdin.as_mut() {
            stdin
                .write_all(cfg.as_bytes())
                .map_err(|_| "webdav_network".to_string())?;
        }
        let out = child
            .wait_with_output()
            .map_err(|_| "webdav_network".to_string())?;
        if !out.status.success() {
            let code = out.status.code().unwrap_or(-1);
            return Err(match code {
                28 => "webdav_timeout".to_string(),
                63 => "bundle_too_large".to_string(),
                _ => "webdav_network".to_string(),
            });
        }
        let status: u16 = String::from_utf8_lossy(&out.stdout)
            .trim()
            .parse()
            .map_err(|_| "webdav_network".to_string())?;
        let mut headers_out: Vec<(String, String)> = Vec::new();
        if let Ok(text) = std::fs::read_to_string(headers_file.path()) {
            for line in text.lines() {
                if let Some((k, v)) = line.split_once(':') {
                    headers_out.push((k.trim().to_ascii_lowercase(), v.trim().to_string()));
                }
            }
        }
        let meta = std::fs::metadata(body_file.path()).map_err(|_| "webdav_network".to_string())?;
        if max_bytes > 0 && meta.len() > max_bytes {
            return Err("bundle_too_large".into());
        }
        let body = if method == "GET" || method == "PROPFIND" {
            std::fs::read(body_file.path()).map_err(|_| "webdav_network".to_string())?
        } else {
            Vec::new()
        };
        Ok((status, headers_out, body))
    }

    fn map_status(status: u16) -> Option<String> {
        match status {
            401 => Some("webdav_unauthorized".into()),
            403 => Some("webdav_forbidden".into()),
            409 => Some("webdav_parent_missing".into()),
            412 => Some("webdav_precondition_failed".into()),
            413 => Some("bundle_too_large".into()),
            507 => Some("webdav_insufficient_storage".into()),
            s if s >= 400 => Some("webdav_status".into()),
            _ => None,
        }
    }

    fn fail_on_status(&self, status: u16) -> Result<(), String> {
        match Self::map_status(status) {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }

    /// PROPFIND Depth:0 on the remote directory; creates the directory (and parents) when missing.
    pub(crate) fn ensure_dir(&self) -> Result<u16, String> {
        let (status, _, _) = self.http(
            "PROPFIND",
            &self.dir_url(),
            &[("Depth", "0".into())],
            None,
            1024 * 1024,
        )?;
        if status == 207 || status == 200 {
            return Ok(status);
        }
        if status == 404 {
            if self.remote.is_empty() {
                return Err("webdav_parent_missing".into());
            }
            let mut prefix = String::from(&self.endpoint);
            for seg in self.remote.split('/') {
                prefix.push('/');
                prefix.push_str(&enc_seg(seg));
                let (st, _, _) = self.http(
                    "PROPFIND",
                    &format!("{prefix}/"),
                    &[("Depth", "0".into())],
                    None,
                    1024 * 1024,
                )?;
                if st == 207 || st == 200 {
                    continue;
                }
                if st == 404 {
                    let (ms, _, _) = self.http("MKCOL", &format!("{prefix}/"), &[], None, 0)?;
                    if !(ms == 201 || ms == 200 || ms == 405) {
                        return Err(Self::map_status(ms).unwrap_or_else(|| "webdav_status".into()));
                    }
                } else {
                    return Err(Self::map_status(st).unwrap_or_else(|| "webdav_status".into()));
                }
            }
            let (st, _, _) = self.http(
                "PROPFIND",
                &self.dir_url(),
                &[("Depth", "0".into())],
                None,
                1024 * 1024,
            )?;
            if st == 207 || st == 200 {
                return Ok(st);
            }
            return Err(Self::map_status(st).unwrap_or_else(|| "webdav_status".into()));
        }
        Err(Self::map_status(status).unwrap_or_else(|| "webdav_status".into()))
    }

    pub(crate) fn test(&self) -> Result<Value, String> {
        let status = self.ensure_dir()?;
        Ok(json!({"status": status}))
    }

    /// PUT to a hidden temp name, MOVE to the immutable final name, then GET and verify the digest.
    pub(crate) fn upload(&self, name: &str, bytes: &[u8]) -> Result<(), String> {
        let (_, hash) = parse_backup_name(name).ok_or("webdav_invalid_name")?;
        let sha = sha256_hex(bytes);
        if !sha.starts_with(&hash) {
            return Err("webdav_invalid_name".into());
        }
        self.ensure_dir()?;
        #[cfg(target_os = "android")]
        let mut tmp = tempfile::NamedTempFile::new_in(
            crate::platform::android::data_dir().ok_or("webdav_temp_failed")?,
        )
        .map_err(|_| "webdav_temp_failed")?;
        #[cfg(not(target_os = "android"))]
        let mut tmp =
            tempfile::NamedTempFile::new().map_err(|_| "webdav_temp_failed".to_string())?;
        tmp.write_all(bytes).map_err(|_| "disk_full".to_string())?;
        tmp.as_file()
            .sync_all()
            .map_err(|_| "disk_full".to_string())?;
        let temp_name = format!(".{name}.uploading");
        let temp_url = self.file_url(&temp_name);
        let (st, _, _) = self.http("PUT", &temp_url, &[], Some(tmp.path()), 0)?;
        if let Err(e) = self.fail_on_status(st) {
            let _ = self.http("DELETE", &temp_url, &[], None, 0);
            return Err(e);
        }
        let (st, _, _) = self.http(
            "MOVE",
            &temp_url,
            &[
                ("Destination", self.file_url(name)),
                ("Overwrite", "F".into()),
            ],
            None,
            0,
        )?;
        if st != 201 && st != 204 && st != 200 {
            let _ = self.http("DELETE", &temp_url, &[], None, 0);
            if st == 405 || st == 501 {
                return Err("webdav_move_unsupported".into());
            }
            return Err(Self::map_status(st).unwrap_or_else(|| "webdav_status".into()));
        }
        match self.download_bounded(name, bytes.len() as u64) {
            Ok(got) if got == bytes => Ok(()),
            _ => {
                let _ = self.http("DELETE", &self.file_url(name), &[], None, 0);
                Err("webdav_digest_mismatch".into())
            }
        }
    }

    pub(crate) fn download(&self, name: &str) -> Result<Vec<u8>, String> {
        self.download_bounded(name, MAX_BUNDLE_BYTES)
    }

    pub(crate) fn download_bounded(&self, name: &str, limit: u64) -> Result<Vec<u8>, String> {
        let (_, hash) = parse_backup_name(name).ok_or("webdav_invalid_name")?;
        let (st, _, body) = self.http("GET", &self.file_url(name), &[], None, limit)?;
        self.fail_on_status(st)?;
        if st != 200 {
            return Err("webdav_status".into());
        }
        if !sha256_hex(&body).starts_with(&hash) {
            return Err("webdav_digest_mismatch".into());
        }
        Ok(body)
    }

    pub(crate) fn delete(&self, name: &str) -> Result<(), String> {
        if parse_backup_name(name).is_none() {
            return Err("webdav_invalid_name".into());
        }
        let (st, _, _) = self.http("DELETE", &self.file_url(name), &[], None, 0)?;
        if st == 404 || st == 204 || st == 200 {
            return Ok(());
        }
        self.fail_on_status(st)
    }

    pub(crate) fn list(&self) -> Result<Vec<WebDavVersion>, String> {
        let (st, _, body) = self.http(
            "PROPFIND",
            &self.dir_url(),
            &[("Depth", "1".into())],
            None,
            8 * 1024 * 1024,
        )?;
        if st != 207 && st != 200 {
            return Err(Self::map_status(st).unwrap_or_else(|| "webdav_status".into()));
        }
        let xml = String::from_utf8_lossy(&body);
        let doc = roxmltree::Document::parse(&xml).map_err(|_| "webdav_status".to_string())?;
        let mut out: Vec<WebDavVersion> = Vec::new();
        for response in doc
            .descendants()
            .filter(|n| n.is_element() && n.tag_name().name().eq_ignore_ascii_case("response"))
        {
            let Some(href_raw) = response
                .descendants()
                .find(|n| n.is_element() && n.tag_name().name().eq_ignore_ascii_case("href"))
                .and_then(|n| n.text())
                .map(str::trim)
            else {
                continue;
            };
            let decoded = percent_encoding::percent_decode_str(href_raw)
                .decode_utf8_lossy()
                .to_string();
            let name = decoded
                .trim_end_matches('/')
                .rsplit('/')
                .next()
                .unwrap_or("")
                .to_string();
            if let Some((at, hash)) = parse_backup_name(&name)
                && !out.iter().any(|v| v.name == name)
            {
                let bytes = response
                    .descendants()
                    .find(|n| {
                        n.is_element()
                            && n.tag_name().name().eq_ignore_ascii_case("getcontentlength")
                    })
                    .and_then(|n| n.text())
                    .and_then(|t| t.trim().parse::<u64>().ok())
                    .unwrap_or(0);
                out.push(WebDavVersion {
                    name,
                    sha256: hash,
                    bytes,
                    at,
                });
            }
        }
        out.sort_unstable_by(|a, b| b.at.cmp(&a.at).then_with(|| b.name.cmp(&a.name)));
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn endpoint_policy_and_names() {
        assert!(validate_endpoint("https://example.invalid/dav").is_ok());
        assert!(validate_endpoint("http://127.0.0.1:8080/dav").is_ok());
        assert_eq!(
            validate_endpoint("http://example.com/dav").err().as_deref(),
            Some("webdav_https_required")
        );
        assert_eq!(
            validate_endpoint("ftp://example.com").err().as_deref(),
            Some("webdav_endpoint_invalid")
        );
        assert!(validate_endpoint("https://user:pw@example.invalid/").is_err());
        assert_eq!(
            normalize_remote("../x").err().as_deref(),
            Some("webdav_remote_invalid")
        );
        assert_eq!(normalize_remote("/a/b/").unwrap(), "a/b");
        let n = "clash-lite-1700000000-0123456789abcdef.json";
        assert_eq!(
            parse_backup_name(n),
            Some((1700000000, "0123456789abcdef".into()))
        );
        assert!(parse_backup_name("other.json").is_none());
        assert!(parse_backup_name("clash-lite-1-zzzz.json").is_none());
    }
}
