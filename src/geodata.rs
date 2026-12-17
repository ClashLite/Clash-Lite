use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    path::Path,
    process::{Command, Stdio},
    time::{SystemTime, UNIX_EPOCH},
};

pub const SOURCES: [(&str, &str); 2] = [
    (
        "GeoSite.dat",
        "https://github.com/MetaCubeX/meta-rules-dat/releases/latest/download/geosite.dat",
    ),
    (
        "Country.mmdb",
        "https://github.com/MetaCubeX/meta-rules-dat/releases/latest/download/country.mmdb",
    ),
];
const META: &str = "geodata-meta.json";
const MIN_BYTES: u64 = 64 * 1024;
const MAX_BYTES: &str = "67108864";

#[derive(Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Status {
    pub busy: bool,
    pub updated: Option<u64>,
    pub message: Option<String>,
    pub error: Option<String>,
    pub files: Vec<(String, u64)>,
}

#[derive(Default, Serialize, Deserialize)]
struct Meta {
    updated: u64,
    hashes: BTreeMap<String, String>,
}

fn read_meta(dir: &Path) -> Option<Meta> {
    fs::read(dir.join(META))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
}

pub fn is_custom_valid(dir: &Path, name: &str) -> bool {
    let Some(meta) = read_meta(dir) else {
        return false;
    };
    let Some(expected) = meta.hashes.get(name) else {
        return false;
    };
    crate::core::digest(&dir.join(name)).is_ok_and(|sha| sha == *expected)
}

pub fn inspect(dir: &Path) -> Status {
    let meta = read_meta(dir);
    let files = SOURCES
        .iter()
        .map(|(name, _)| {
            let size = fs::metadata(dir.join(name)).map_or(0, |m| m.len());
            ((*name).to_owned(), size)
        })
        .collect();
    Status {
        updated: meta.map(|m| m.updated),
        files,
        ..Default::default()
    }
}

fn curl_download(url: &str, dest: &Path, proxy_url: Option<&str>) -> Result<(), String> {
    let mut cmd = Command::new("curl");
    cmd.args([
        "-fSL",
        "--connect-timeout",
        "15",
        "--max-time",
        "90",
        "--max-filesize",
        MAX_BYTES,
    ]);
    #[cfg(not(test))]
    cmd.args(["--proto", "=https"]);
    #[cfg(windows)]
    cmd.arg("--ssl-no-revoke");
    cmd.arg("-o").arg(dest);
    if let Some(proxy) = proxy_url {
        cmd.args(["--proxy", proxy, "--noproxy", "localhost,127.0.0.1,::1"]);
    }
    cmd.arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let status = cmd
        .status()
        .map_err(|_| "未找到系统 curl，无法下载地理规则数据。".to_owned())?;
    if !status.success() {
        return Err("下载地理规则数据失败，请检查网络连接。".to_owned());
    }
    let size = fs::metadata(dest).map_or(0, |m| m.len());
    if size < MIN_BYTES {
        return Err("下载的地理规则数据不完整，已取消替换。".to_owned());
    }
    Ok(())
}

pub fn update(dir: &Path, proxy_port: Option<u16>) -> Result<u64, String> {
    update_from(dir, &SOURCES, proxy_port)
}

fn update_from(dir: &Path, sources: &[(&str, &str)], proxy_port: Option<u16>) -> Result<u64, String> {
    fs::create_dir_all(dir).map_err(|_| "无法创建数据目录。".to_owned())?;
    let mut staged = Vec::new();
    for &(name, url) in sources {
        let tmp = tempfile::NamedTempFile::new_in(dir)
            .map_err(|_| "无法创建临时文件，请检查目录权限。".to_owned())?;
        let mut routes: Vec<Option<String>> = Vec::new();
        if !url.starts_with("http://127.0.0.1") && !url.starts_with("http://localhost") {
            if let Some(port) = proxy_port {
                routes.push(Some(format!("http://127.0.0.1:{port}")));
            }
            if let Some(sys) = crate::network::system_proxy()
                && !routes.iter().any(|r| r.as_deref() == Some(sys.as_str()))
            {
                routes.push(Some(sys));
            }
        }
        routes.push(None);
        let mut attempt = Err("下载地理规则数据失败，请检查网络连接。".to_owned());
        for route in routes {
            attempt = curl_download(url, tmp.path(), route.as_deref());
            if attempt.is_ok() {
                break;
            }
        }
        attempt.map_err(|e| format!("{name}：{e}"))?;
        let sha = crate::core::digest(tmp.path())
            .map_err(|_| format!("无法校验已下载的 {name}。"))?;
        staged.push((name, tmp, sha));
    }
    let mut hashes = BTreeMap::new();
    for (name, tmp, sha) in staged {
        tmp.persist(dir.join(name))
            .map_err(|_| format!("无法写入 {name}，请检查文件占用或权限。"))?;
        hashes.insert(name.to_owned(), sha);
    }
    let updated = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let meta = Meta { updated, hashes };
    let mut tmp = tempfile::NamedTempFile::new_in(dir)
        .map_err(|_| "无法保存地理规则元数据。".to_owned())?;
    serde_json::to_writer(&mut tmp, &meta)
        .map_err(|_| "无法序列化地理规则元数据。".to_owned())?;
    tmp.persist(dir.join(META))
        .map_err(|_| "无法写入地理规则元数据。".to_owned())?;
    Ok(updated)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_geodata_meta_validates_matching_hash() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("GeoSite.dat");
        fs::write(&file, b"custom-geosite-payload").unwrap();
        let sha = crate::core::digest(&file).unwrap();
        let mut hashes = BTreeMap::new();
        hashes.insert("GeoSite.dat".into(), sha);
        let meta = Meta {
            updated: 1700000000,
            hashes,
        };
        fs::write(dir.path().join(META), serde_json::to_vec(&meta).unwrap()).unwrap();
        assert!(is_custom_valid(dir.path(), "GeoSite.dat"));
        assert!(!is_custom_valid(dir.path(), "Country.mmdb"));
        fs::write(&file, b"tampered").unwrap();
        assert!(!is_custom_valid(dir.path(), "GeoSite.dat"));
    }

    #[test]
    fn update_from_downloads_verifies_and_persists_meta() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let payload = vec![b'G'; 70 * 1024];
        let body = payload.clone();
        let server = std::thread::spawn(move || {
            for _ in 0..2 {
                let (mut stream, _) = listener.accept().unwrap();
                let mut req = [0u8; 512];
                let _ = stream.read(&mut req);
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                )
                .unwrap();
                stream.write_all(&body).unwrap();
            }
        });
        let dir = tempfile::tempdir().unwrap();
        let u1 = format!("http://127.0.0.1:{port}/geosite.dat");
        let u2 = format!("http://127.0.0.1:{port}/country.mmdb");
        let updated = update_from(
            dir.path(),
            &[("GeoSite.dat", &u1), ("Country.mmdb", &u2)],
            None,
        )
        .unwrap();
        server.join().unwrap();
        assert!(updated > 0);
        assert!(is_custom_valid(dir.path(), "GeoSite.dat"));
        assert!(is_custom_valid(dir.path(), "Country.mmdb"));
        let st = inspect(dir.path());
        assert_eq!(st.updated, Some(updated));
        assert_eq!(st.files.len(), 2);
        assert_eq!(st.files[0].1, payload.len() as u64);
    }
}
