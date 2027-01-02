use super::*;
use sha2::{Digest, Sha256};
use std::{
    io::{BufRead, BufReader, Write},
    net::TcpListener,
};

fn fixture() -> (Vec<u8>, Vec<u8>, Package) {
    let mut data = vec![42; 512 * 1024];
    data[..4].copy_from_slice(b"PK\x03\x04");
    let sha = Sha256::digest(&data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    let json = serde_json::json!({"tag_name":"v9.10.0","draft":false,"prerelease":false,
        "assets":[{"name":filename("9.10.0",false).unwrap(),"size":data.len(),"digest":format!("sha256:{sha}")}]}).to_string().into_bytes();
    let State::Available(p) = select(&json, "9.9.0").unwrap() else {
        panic!()
    };
    (data, json, p)
}

fn mock(
    responses: Vec<(String, Vec<u8>)>,
) -> (
    Worker,
    mpsc::Receiver<State>,
    thread::JoinHandle<Vec<String>>,
) {
    mock_with(|_| responses)
}

/// Builds the responses after the port is known, for bodies that link back to the server.
fn mock_with(
    responses: impl FnOnce(&str) -> Vec<(String, Vec<u8>)>,
) -> (
    Worker,
    mpsc::Receiver<State>,
    thread::JoinHandle<Vec<String>>,
) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let repository = format!("http://{}", listener.local_addr().unwrap());
    let responses = responses(&repository);
    listener.set_nonblocking(true).unwrap();
    let (events, rx) = mpsc::channel();
    let server = thread::spawn(move || {
        responses
            .into_iter()
            .map(|(header, body)| {
                let start = Instant::now();
                let mut stream = loop {
                    if let Ok((s, _)) = listener.accept() {
                        break s;
                    }
                    assert!(start.elapsed() < Duration::from_secs(10));
                    thread::sleep(Duration::from_millis(10));
                };
                stream.set_nonblocking(false).unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                let req = BufReader::new(&stream)
                    .lines()
                    .map(|l| l.unwrap())
                    .take_while(|l| !l.is_empty())
                    .collect::<Vec<_>>()
                    .join("\n");
                write!(stream, "HTTP/1.1 {header}\r\nConnection: close\r\n\r\n").unwrap();
                let _ = stream.write_all(&body);
                if header.contains("X-Test-Stall") {
                    thread::sleep(Duration::from_secs(10));
                }
                if body.len() == 131072 {
                    thread::sleep(Duration::from_millis(650));
                }
                req.to_ascii_lowercase()
            })
            .collect()
    });
    (
        Worker {
            port: None,
            beta: false,
            android: None,
            mirror: crate::preferences::UpdateMirror::Direct,
            manifest: String::new(),
            repository,
            events,
            cancel: Arc::default(),
        },
        rx,
        server,
    )
}
fn full(data: Vec<u8>) -> (String, Vec<u8>) {
    (format!("200 OK\r\nContent-Length: {}", data.len()), data)
}

#[test]
fn exit_then_restart_or_cancel() {
    for discard in [false, true] {
        let (data, json, p) = fixture();
        let tmp = tempfile::tempdir().unwrap();
        let mut manager = Manager::with_release(tmp.path(), false, true);
        let dir = manager.dir.clone();
        fs::create_dir(&dir).unwrap();
        let (worker, rx, server) = mock(vec![(full(data.clone()).0, data[..131072].to_vec())]);
        let cancel = worker.cancel.clone();
        let dest = dir.clone();
        let pkg = p.clone();
        let handle = thread::spawn(move || {
            let _ = worker.download(&dest, &pkg);
        });
        while !matches!(
            rx.recv_timeout(Duration::from_secs(5)).unwrap(),
            State::Downloading { received: 1.., .. }
        ) {}
        manager.job = Some(Job { cancel, rx, handle });
        if discard {
            manager.command(Action::Cancel);
        }
        drop(manager);
        server.join().unwrap();
        assert!(!p.path(&dir).unwrap().exists());
        if discard {
            assert!(!p.partial(&dir).exists());
            continue;
        }
        let n = fs::metadata(p.partial(&dir)).unwrap().len() as usize;
        assert!(n > 0 && n < data.len());
        let header = format!(
            "206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {n}-{}/{}",
            data.len() - n,
            data.len() - 1,
            data.len()
        );
        let (worker, _, server) = mock(vec![full(json), (header, data[n..].to_vec())]);
        assert!(matches!(
            worker.check(&dir, &worker.repository).unwrap(),
            State::Ready(_)
        ));
        assert!(server.join().unwrap()[1].contains(&format!("range: bytes={n}-")));
        assert!(verified(&p.path(&dir).unwrap(), &p));
    }
}

#[test]
fn ignored_range_restarts_and_bad_digest_is_discarded() {
    let (data, _, p) = fixture();
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    fs::write(p.partial(dir), &data[..500]).unwrap();
    let (worker, _, server) = mock(vec![full(data.clone()), full(data.clone())]);
    assert!(matches!(worker.download(dir, &p).unwrap(), State::Ready(_)));
    let requests = server.join().unwrap();
    assert!(requests[0].contains("range: bytes=500-"));
    assert!(!requests[1].contains("range:"));
    let mut corrupt = data;
    corrupt[10] = 0;
    fs::remove_file(p.path(dir).unwrap()).unwrap();
    let (worker, _, server) = mock(vec![full(corrupt)]);
    assert!(matches!(worker.download(dir, &p), Err(BAD_FILE)));
    server.join().unwrap();
    assert!(!p.partial(dir).exists() && !p.path(dir).unwrap().exists());
}

#[test]
fn only_resume_matching_stable_package() {
    let (_, json, mut p) = fixture();
    assert!(matches!(select(&json, "10.0.0"), Ok(State::Current)));
    let mut info: serde_json::Value = serde_json::from_slice(&json).unwrap();
    info["assets"][0]["digest"] = serde_json::Value::Null;
    assert!(select(info.to_string().as_bytes(), "1.0.0").is_err());
    info["prerelease"] = true.into();
    assert!(matches!(
        select(info.to_string().as_bytes(), "1.0.0"),
        Ok(State::Empty)
    ));
    let tmp = tempfile::tempdir().unwrap();
    p.sha256 = "0".repeat(64);
    fs::write(p.partial(tmp.path()), b"old").unwrap();
    let (worker, _, server) = mock(vec![full(json)]);
    assert!(matches!(
        worker.check(tmp.path(), &worker.repository),
        Ok(State::Available(_))
    ));
    server.join().unwrap();
}

#[test]
fn preview_channel_prefers_a_newer_prerelease() {
    let stable = serde_json::json!({
        "tag_name": "v2.0.0", "draft": false, "prerelease": false,
        "assets": [{"name": filename("2.0.0", false).unwrap(), "size": 64, "digest": format!("sha256:{}", "ab".repeat(32))}]
    });
    let preview = serde_json::json!({
        "tag_name": "v2.1.0-beta.1", "draft": false, "prerelease": true,
        "assets": [{"name": filename("2.1.0-beta.1", false).unwrap(), "size": 64, "digest": format!("sha256:{}", "cd".repeat(32))}]
    });
    let body = serde_json::to_vec(&serde_json::json!([preview, stable])).unwrap();
    let Some(State::Available(pkg)) = select_page(&body, "2.0.0", true, None).unwrap() else {
        panic!("preview")
    };
    assert_eq!(pkg.version, "2.1.0-beta.1");
    assert!(pkg.is_preview());
    let Some(State::Available(pkg)) = select_page(&body, "1.9.0", false, None).unwrap() else {
        panic!("stable")
    };
    assert_eq!(pkg.version, "2.0.0");
    assert!(matches!(
        select_page(&body, "3.0.0", true, None),
        Ok(Some(State::Current))
    ));
}

#[test]
fn mac_preview_tag_is_platform_and_channel_specific() {
    let body = serde_json::to_vec(&serde_json::json!([
        {"tag_name":"v3.0.0-beta.1","draft":false,"prerelease":true,"assets":[]},
        {"tag_name":"mac-v2.0.0-alpha.4","draft":false,"prerelease":true,
        "assets":[{"name":filename("2.0.0-alpha.4", true).unwrap(),"size":64,"digest":format!("sha256:{}", "ab".repeat(32))}]}
    ])).unwrap();
    assert!(matches!(
        select_page(&body, "1.0.0", false, None),
        Ok(Some(State::Current))
    ));
    let result = select_page(&body, "1.0.0", true, None).unwrap().unwrap();
    if cfg!(target_os = "macos") {
        let State::Available(pkg) = result else {
            panic!("missing Mac preview")
        };
        assert_eq!(pkg.tag, "mac-v2.0.0-alpha.4");
        assert_eq!(pkg.version, "2.0.0-alpha.4");
        assert!(pkg.is_preview());
    } else {
        assert!(matches!(result, State::Missing(_)));
    }
}

#[test]
fn stable_channel_accepts_fix_hotfix_release() {
    let body = serde_json::json!({
        "tag_name": "v0.6.1-fix",
        "draft": false,
        "prerelease": false,
        "assets": [{
            "name": filename("0.6.1-fix", false).unwrap(),
            "size": 64,
            "digest": format!("sha256:{}", "ab".repeat(32)),
        }]
    })
    .to_string();
    let State::Available(pkg) = select(body.as_bytes(), "0.6.0").unwrap() else {
        panic!("expected v0.6.1-fix update for 0.6.0")
    };
    assert_eq!(pkg.version, "0.6.1-fix");
    let State::Available(pkg) = select(body.as_bytes(), "0.6.1").unwrap() else {
        panic!("expected v0.6.1-fix update for 0.6.1")
    };
    assert_eq!(pkg.version, "0.6.1-fix");
    assert!(!pkg.is_preview());
    assert!(matches!(
        select(body.as_bytes(), "0.6.1-fix"),
        Ok(State::Current)
    ));

    let list = serde_json::to_vec(&serde_json::json!([
        {"tag_name":"v0.6.1-fix","draft":false,"prerelease":false,"assets":[]}
    ]))
    .unwrap();
    assert!(matches!(
        select_page(&list, "0.6.0", false, None),
        Ok(Some(State::Missing(v))) if v == "0.6.1-fix"
    ));
}

#[cfg(target_os = "macos")]
#[test]
fn mac_preview_uses_selected_tags_checksums() {
    let dir = tempfile::tempdir().unwrap();
    let name = filename("9.0.0-alpha.4", true).unwrap();
    let body = serde_json::json!([
        {"tag_name":"v10.0.0","draft":false,"prerelease":false,"assets":[]},
        {"tag_name":"mac-v9.0.0-alpha.4","draft":false,"prerelease":true,
        "assets":[{"name":name,"size":64}]}
    ]);
    let hash = "ab".repeat(32);
    let (mut worker, _, server) = mock(vec![
        full(body.to_string().into_bytes()),
        full(format!("{hash}  {name}\n").into_bytes()),
    ]);
    worker.beta = true;
    let State::Available(pkg) = worker.check(dir.path(), &worker.repository).unwrap() else {
        panic!("missing preview")
    };
    assert_eq!(pkg.sha256, hash);
    assert!(
        server.join().unwrap()[1].contains("/releases/download/mac-v9.0.0-alpha.4/sha256sums.txt")
    );
}

fn manifest_entry(version: &str, installer: bool, channels: &[&str]) -> serde_json::Value {
    let name = filename(version, installer).unwrap();
    serde_json::json!({
        "platform": std::env::consts::OS,
        "version": version,
        "url": format!("{}/releases/download/v{version}/{name}", env!("CARGO_PKG_REPOSITORY")),
        "sha256": "ab".repeat(32),
        "size": 4096,
        "abis": ["*"],
        "channels": ["*"],
        "version_channel": channels,
        "notes": "**Faster**: quicker checks"
    })
}

fn pick(entries: Vec<serde_json::Value>, current: &str, beta: bool) -> Option<State> {
    let body = serde_json::to_vec(&entries).unwrap();
    select_manifest(&body, current, beta, env!("CARGO_PKG_REPOSITORY"), None)
}

#[test]
fn manifest_picks_the_newest_release_on_this_channel() {
    let stable = manifest_entry("2.0.0", false, &["stable", "beta"]);
    let preview = manifest_entry("2.1.0-beta.1", false, &["beta"]);
    let Some(State::Available(pkg)) = pick(vec![stable.clone(), preview.clone()], "1.0.0", false)
    else {
        panic!("stable")
    };
    assert_eq!(
        (pkg.version.as_str(), pkg.tag.as_str()),
        ("2.0.0", "v2.0.0")
    );
    assert_eq!(pkg.size, 4096);
    assert_eq!(pkg.notes, "Faster：quicker checks");
    let Some(State::Available(pkg)) = pick(vec![stable.clone(), preview], "1.0.0", true) else {
        panic!("preview")
    };
    assert_eq!(pkg.version, "2.1.0-beta.1");
    assert!(matches!(
        pick(vec![stable], "2.0.0", false),
        Some(State::Current)
    ));
}

#[test]
fn manifest_badge_follows_the_version_even_on_the_preview_channel() {
    for (version, preview) in [
        ("0.6.3", false),
        ("0.6.3-fix", false),
        ("0.6.3+build-1", false),
        ("0.7.0-alpha.2", true),
        ("0.7.0-beta.1", true),
        ("0.7.0-rc.1", true),
    ] {
        let entry = manifest_entry(version, false, &["beta"]);
        let Some(State::Available(pkg)) = pick(vec![entry], "0.6.2", true) else {
            panic!("missing {version}");
        };
        assert_eq!(pkg.is_preview(), preview, "{version}");
    }
}

#[test]
fn manifest_rejects_foreign_files_and_bad_digests() {
    let mut foreign = manifest_entry("2.0.0", false, &["stable"]);
    foreign["url"] = "https://example.com/ClashLite.zip".into();
    let mut short = manifest_entry("2.0.0", false, &["stable"]);
    short["sha256"] = "ab".into();
    let mut huge = manifest_entry("2.0.0", false, &["stable"]);
    huge["size"] = (MAX_PACKAGE + 1).into();
    let mut other = manifest_entry("2.0.0", false, &["stable"]);
    other["platform"] = "plan9".into();
    // Nothing usable for this machine, so the caller asks GitHub instead.
    assert!(pick(vec![foreign, short, huge, other], "1.0.0", false).is_none());
    assert!(pick(vec![], "1.0.0", false).is_none());
    assert!(select_manifest(b"not json", "1.0.0", false, "x", None).is_none());
}

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
#[test]
fn manifest_prefers_the_native_package() {
    let zip = manifest_entry("2.0.0", false, &["stable"]);
    let native = manifest_entry("2.0.0", true, &["stable"]);
    let Some(State::Available(pkg)) = pick(vec![zip, native], "1.0.0", false) else {
        panic!()
    };
    assert!(pkg.installer);
}

#[test]
fn missing_manifest_falls_back_to_github() {
    let dir = tempfile::tempdir().unwrap();
    let (_, json, _) = fixture();
    let (mut worker, _, server) = mock(vec![("404 Not Found".into(), vec![]), full(json)]);
    worker.manifest = format!("{}/update.json", worker.repository);
    let api = format!("{}/releases/latest", worker.repository);
    assert!(matches!(
        worker.check(dir.path(), &api),
        Ok(State::Available(_))
    ));
    let requests = server.join().unwrap();
    assert!(requests[0].starts_with("get /update.json"));
    assert!(requests[1].starts_with("get /releases/latest"));
}

#[test]
fn manifest_hit_skips_the_github_api() {
    let dir = tempfile::tempdir().unwrap();
    let (mut worker, _, server) = mock_with(|repo| {
        let mut entry = manifest_entry("9.10.0", false, &["stable"]);
        let name = filename("9.10.0", false).unwrap();
        entry["url"] = format!("{repo}/releases/download/v9.10.0/{name}").into();
        vec![full(serde_json::to_vec(&[entry]).unwrap())]
    });
    worker.manifest = format!("{}/update.json", worker.repository);
    let Ok(State::Available(pkg)) = worker.check(dir.path(), "unused") else {
        panic!()
    };
    assert_eq!(pkg.version, "9.10.0");
    assert_eq!(server.join().unwrap().len(), 1);
}

#[test]
fn stale_manifest_falls_back_to_github() {
    let dir = tempfile::tempdir().unwrap();
    let (_, json, _) = fixture();
    let (mut worker, _, server) = mock_with(|repo| {
        let mut entry = manifest_entry("0.0.1", false, &["stable"]);
        let name = filename("0.0.1", false).unwrap();
        entry["url"] = format!("{repo}/releases/download/v0.0.1/{name}").into();
        vec![full(serde_json::to_vec(&[entry]).unwrap()), full(json)]
    });
    worker.manifest = format!("{}/update.json", worker.repository);
    let api = format!("{}/releases/latest", worker.repository);
    let Ok(State::Available(pkg)) = worker.check(dir.path(), &api) else {
        panic!()
    };
    assert_eq!(pkg.version, "9.10.0");
    let requests = server.join().unwrap();
    assert!(requests[0].starts_with("get /update.json"));
    assert!(requests[1].starts_with("get /releases/latest"));
}

#[test]
fn current_manifest_survives_github_failure() {
    let dir = tempfile::tempdir().unwrap();
    let (mut worker, _, server) = mock_with(|repo| {
        let mut entry = manifest_entry("0.0.1", false, &["stable"]);
        let name = filename("0.0.1", false).unwrap();
        entry["url"] = format!("{repo}/releases/download/v0.0.1/{name}").into();
        vec![
            full(serde_json::to_vec(&[entry]).unwrap()),
            ("403 Forbidden".into(), vec![]),
        ]
    });
    worker.manifest = format!("{}/update.json", worker.repository);
    let api = format!("{}/releases/latest", worker.repository);
    assert!(matches!(worker.check(dir.path(), &api), Ok(State::Current)));
    let requests = server.join().unwrap();
    assert!(requests[0].starts_with("get /update.json"));
    assert!(requests[1].starts_with("get /releases/latest"));
}

#[test]
fn switching_channel_cancels_the_current_job() {
    use std::sync::atomic::{AtomicU8, Ordering};
    let dir = tempfile::tempdir().unwrap();
    let mut manager = Manager::with_release(dir.path(), false, true);
    let cancel = Arc::new(AtomicU8::new(0));
    let (tx, rx) = mpsc::channel();
    manager.job = Some(Job {
        rx,
        cancel: cancel.clone(),
        handle: thread::spawn(|| {}),
    });
    assert!(!manager.set_beta(false));
    assert!(manager.set_beta(true));
    assert!(manager.beta);
    assert!(manager.pending_check);
    assert_eq!(cancel.load(Ordering::Relaxed), super::DISCARD);
    drop(tx);
    drop(manager);
}

#[test]
fn release_notes_skip_download_and_install_sections() {
    let (_, json, _) = fixture();
    let mut info: serde_json::Value = serde_json::from_slice(&json).unwrap();
    info["body"] = "## 下载\r\n| Windows | ZIP |\r\n## 本版更新\r\n- **测速** 提速\n- 新图标\n## 安装与升级\n其他".into();
    let State::Available(pkg) = select(info.to_string().as_bytes(), "1.0.0").unwrap() else {
        panic!()
    };
    assert_eq!(pkg.notes, "- 测速：提速\n- 新图标");
}

#[test]
fn platform_sections_support_brackets_inline_lists_and_case() {
    let notes = "[macos]:1.支持 13.2 2.菜单\n[windows]：\n1.窗口\n[桌面端]:桌面\n### [Android]:\n1. **通知**：进度\n[Linux、Android]:设置\n[全平台]:共同";
    assert_eq!(
        platform_changelog(notes, "macos"),
        "1.支持 13.2\n2.菜单\n桌面\n共同"
    );
    assert_eq!(platform_changelog(notes, "windows"), "1.窗口\n桌面\n共同");
    assert_eq!(
        platform_changelog(notes, "android"),
        "1. 通知：进度\n设置\n共同"
    );
    assert_eq!(platform_changelog(notes, "linux"), "桌面\n设置\n共同");
    assert_eq!(
        platform_changelog("[Android]:手机\n[Unknown]:其它\n[全平台]:通用", "android"),
        "手机\n通用"
    );
    assert_eq!(
        platform_changelog("支持 1.2.3 和 2.0.0", "windows"),
        "支持 1.2.3 和 2.0.0"
    );
}

#[test]
fn number_across_visible_sections_only() {
    let body = "[macos]:1.支持 13.2 2.菜单\n[Android]:1.手机\n[桌面端]:1. 窗口\n[全平台]:1. 通用\n2.0.1 说明";
    assert_eq!(
        platform_changelog(body, "macos"),
        "1.支持 13.2\n2.菜单\n3. 窗口\n4. 通用\n2.0.1 说明"
    );
    assert_eq!(
        platform_changelog(body, "android"),
        "1.手机\n2. 通用\n2.0.1 说明"
    );
    assert_eq!(platform_changelog("5. 旧说明", "linux"), "5. 旧说明");
}

#[test]
fn release_notes_select_platform_in_both_channels() {
    let input = "## 本版更新\n### 桌面端\n1. **窗口**：桌面\n### Android\n1. **手机**：测速\n### Linux、macOS\n2. 托盘\n### 全平台\n- 通用\n## 安装\n其它";
    assert_eq!(
        platform_changelog(input, "android"),
        "1. 手机：测速\n- 通用"
    );
    assert_eq!(
        platform_changelog(input, "windows"),
        "1. 窗口：桌面\n- 通用"
    );
    for os in ["linux", "macos"] {
        assert_eq!(
            platform_changelog(input, os),
            "1. 窗口：桌面\n2. 托盘\n- 通用"
        );
    }
    assert_eq!(
        platform_changelog("未分类的旧说明", "android"),
        "未分类的旧说明"
    );
    assert_eq!(
        platform_changelog("### 桌面端\n仅桌面", "android"),
        t().updater.no_notes
    );
    assert_eq!(
        platform_changelog("### Android\n测试\n### Windows\n仅桌面", "android"),
        "测试"
    );
}

#[test]
fn release_notes_normalize_headings_without_changing_inline_emphasis() {
    for (input, expected) in [
        ("1. **界面**：调整布局", "1. 界面：调整布局"),
        ("2. **网络**　修复连接", "2. 网络：修复连接"),
        ("- **下载:** `ZIP`", "- 下载：ZIP"),
        ("支持 **Windows** 和 macOS", "支持 Windows 和 macOS"),
        ("Fixes", "Fixes"),
    ] {
        assert_eq!(platform_changelog(input, "android"), expected, "{input}");
    }
    assert!(!platform_changelog("", "android").is_empty());
}

#[test]
fn speed_excludes_partial_and_drops_to_zero() {
    let at = Instant::now();
    let mut meter = Meter {
        at,
        baseline: 1_000_000,
        speed: None,
    };
    assert_eq!(meter.sample(at, 1_000_000), None);
    assert_eq!(
        meter.sample(at + Duration::from_secs(2), 1_004_000),
        Some(2000)
    );
    assert_eq!(
        meter.sample(at + Duration::from_secs(3), 1_004_000),
        Some(0)
    );
}

#[test]
fn check_prompts_once_and_details_can_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let mut m = Manager::with_release(dir.path(), false, true);
    let (_, _, pkg) = fixture();
    let (tx, rx) = mpsc::channel();
    m.state = State::Checking;
    m.job = Some(Job {
        rx,
        cancel: Arc::default(),
        handle: thread::spawn(|| {}),
    });
    tx.send(State::Available(pkg.clone())).unwrap();
    assert!(m.tick(false) && m.prompt);
    m.command(Action::Dismiss);
    tx.send(State::Available(pkg)).unwrap();
    assert!(m.tick(false) && !m.prompt);
    m.command(Action::Details);
    assert!(m.prompt);
}

#[test]
fn github_requests_use_selected_local_proxy() {
    let dir = tempfile::tempdir().unwrap();
    let (_, _, pkg) = fixture();
    for (uri, host) in [
        (API, "api.github.com"),
        ("https://github.com/test.zip", "github.com"),
    ] {
        let (mut worker, _, server) = mock(vec![("403 Forbidden".into(), vec![])]);
        worker.port = Some(
            worker
                .repository
                .rsplit(':')
                .next()
                .unwrap()
                .parse()
                .unwrap(),
        );
        let path = dir.path().join("fetch");
        let asset = (host == "github.com").then_some(&pkg);
        assert!(worker.fetch(uri, &path, asset, 0, false).is_err());
        let requests = server.join().unwrap();
        assert!(requests[0].starts_with(&format!("connect {host}:443 ")));
    }
}

#[test]
fn transient_check_retries_once() {
    let (worker, _, server) = mock(vec![
        ("503 Unavailable".into(), vec![]),
        ("404 Not Found".into(), vec![]),
    ]);
    let dir = tempfile::tempdir().unwrap();
    assert!(matches!(
        worker.check(dir.path(), &worker.repository),
        Ok(State::Empty)
    ));
    let requests = server.join().unwrap();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0], requests[1]);
}

#[test]
fn truncated_response_reconnects_at_exact_offset() {
    let (data, _, pkg) = fixture();
    let dir = tempfile::tempdir().unwrap();
    let n = 65536;
    let header = format!(
        "206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {n}-{}/{}",
        data.len() - n,
        data.len() - 1,
        data.len()
    );
    let (worker, rx, server) = mock(vec![
        (full(data.clone()).0, data[..n].to_vec()),
        (header, data[n..].to_vec()),
    ]);
    assert!(matches!(
        worker.download(dir.path(), &pkg),
        Ok(State::Ready(_))
    ));
    assert!(server.join().unwrap()[1].contains("range: bytes=65536-"));
    assert!(rx.try_iter().any(|s| matches!(
        s,
        State::Downloading {
            received: 65536,
            retries: 1,
            ..
        }
    )));
    assert!(verified(&pkg.path(dir.path()).unwrap(), &pkg));
}

#[test]
fn bounded_retries_leave_partial_for_later() {
    let (data, _, pkg) = fixture();
    let dir = tempfile::tempdir().unwrap();
    let (worker, _, server) = mock(vec![(full(data).0, vec![]); 3]);
    assert!(matches!(
        worker.download(dir.path(), &pkg),
        Err(INTERRUPTED)
    ));
    assert_eq!(server.join().unwrap().len(), 3);
    assert!(!pkg.path(dir.path()).unwrap().exists());
}

#[test]
#[ignore = "Downloads the current GitHub release through an explicitly provided loopback proxy"]
fn live_update_via_proxy() {
    let port = std::env::var("CLASHLITE_TEST_PROXY_PORT")
        .unwrap()
        .parse::<u16>()
        .unwrap();
    assert_ne!(port, 0);
    let dir = tempfile::tempdir().unwrap();
    let (events, rx) = mpsc::channel();
    let worker = Worker {
        port: Some(port),
        beta: false,
        android: None,
        mirror: crate::preferences::UpdateMirror::Direct,
        manifest: String::new(),
        repository: env!("CARGO_PKG_REPOSITORY").into(),
        events,
        cancel: Arc::default(),
    };
    let path = dir.path().join("latest.json");
    assert_eq!(worker.fetch(API, &path, None, 0, false).unwrap(), 200);
    let State::Available(pkg) = select(&fs::read(path).unwrap(), "0.0.0").unwrap() else {
        panic!()
    };
    let start = Instant::now();
    assert!(matches!(
        worker.download(dir.path(), &pkg).unwrap(),
        State::Ready(_)
    ));
    assert!(verified(&pkg.path(dir.path()).unwrap(), &pkg));
    let mut attempts = 0;
    for s in rx.try_iter() {
        if let State::Downloading {
            port: route,
            retries,
            ..
        } = s
        {
            assert_eq!(route, Some(port));
            attempts = attempts.max(1 + retries);
        }
    }
    assert!((1..=3).contains(&attempts));
    println!(
        "v{} bytes={} port={port} attempts={attempts} elapsed={:?}",
        pkg.version,
        pkg.size,
        start.elapsed()
    );
}

#[test]
#[ignore = "Waits for the real curl low-speed timeout on loopback"]
fn slow_transfer_resumes_without_losing_prefix() {
    let (mut data, _, mut pkg) = fixture();
    data.resize(5 * 1024 * 1024, 23);
    pkg.size = data.len() as u64;
    pkg.sha256 = Sha256::digest(&data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let n = 65536;
    let stall = format!(
        "200 OK\r\nContent-Length: {}\r\nX-Test-Stall: true",
        data.len()
    );
    let resumed = format!(
        "206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {n}-{}/{}",
        data.len() - n,
        data.len() - 1,
        data.len()
    );
    let (mut worker, _, server) = mock(vec![
        (stall, data[..n].to_vec()),
        (resumed, data[n..].to_vec()),
    ]);
    worker.port = Some(1); // The loopback test transport bypasses proxies.
    let dir = tempfile::tempdir().unwrap();
    assert!(matches!(
        worker.download(dir.path(), &pkg),
        Ok(State::Ready(_))
    ));
    assert!(server.join().unwrap()[1].contains("range: bytes=65536-"));
    assert!(verified(&pkg.path(dir.path()).unwrap(), &pkg));
}

#[test]
fn dmg_requires_udif_trailer() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test.dmg");
    fs::write(&path, b"koly").unwrap();
    assert!(!dmg_format(&path));
    let mut data = [0; 1024];
    data[512..516].copy_from_slice(b"koly");
    fs::write(&path, data).unwrap();
    assert!(dmg_format(&path));
}

#[cfg(any(windows, target_os = "macos"))]
#[test]
fn prefers_installer_and_rechecks_before_launch() {
    let (_, json, zip) = fixture();
    assert!(!zip.installer);
    let mut release: serde_json::Value = serde_json::from_slice(&json).unwrap();
    let mut setup = release["assets"][0].clone();
    setup["name"] = filename("9.10.0", true).unwrap().into();
    let mut data = [0u8; 1024];
    if cfg!(windows) {
        data[..2].copy_from_slice(b"MZ");
    } else {
        data[512..516].copy_from_slice(b"koly");
    }
    setup["size"] = data.len().into();
    let sha: String = Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    setup["digest"] = format!("sha256:{sha}").into();
    release["assets"].as_array_mut().unwrap().push(setup);
    let State::Available(p) = select(release.to_string().as_bytes(), "9.9.0").unwrap() else {
        panic!()
    };
    assert!(p.installer);
    let (worker, _, server) = mock(vec![full(data.to_vec())]);
    let dir = tempfile::tempdir().unwrap();
    let state = worker.download(dir.path(), &p).unwrap();
    assert!(server.join().unwrap()[0].contains(if cfg!(windows) { "-setup.exe" } else { ".dmg" }));
    let path = p.path(dir.path()).unwrap();
    assert!(verified(&path, &p));
    fs::write(&path, b"MZ-test-changed").unwrap();
    let mut m = Manager::with_release(dir.path(), false, true);
    m.dir = dir.path().to_owned();
    m.state = state;
    assert!(!m.install());
    assert!(matches!(m.state, State::Failed(_)));
    release["assets"][1]["digest"] = serde_json::Value::Null;
    assert!(select(release.to_string().as_bytes(), "9.9.0").is_err());
}

#[test]
fn background_ready_only_confirms_once() {
    let dir = tempfile::tempdir().unwrap();
    let mut m = Manager::with_release(dir.path(), false, true);
    let (_, _, pkg) = fixture();
    let (tx, rx) = mpsc::channel();
    m.job = Some(Job {
        rx,
        cancel: Arc::default(),
        handle: thread::spawn(|| {}),
    });
    m.state = State::Verifying(pkg.version.clone());
    m.command(Action::Details);
    assert!(m.prompt);
    m.command(Action::Dismiss);
    tx.send(State::Ready(pkg)).unwrap();
    assert!(m.tick(false) && m.confirm && !m.prompt);
    m.command(Action::Dismiss);
    assert!(!m.confirm && !m.prompt);
    m.command(Action::Details);
    assert!(m.prompt && !m.confirm);
}

#[test]
fn dev_build_disables_all_update_checks() {
    let dir = tempfile::tempdir().unwrap();
    let mut m = Manager::with_release(dir.path(), true, false);
    assert!(matches!(m.state, State::Current));
    assert!(m.wait().is_none());
    assert!(!m.tick(true));
    assert!(!m.set_beta(true));
    m.command(Action::Check);
    assert!(matches!(m.state, State::Current));
    assert!(m.job.is_none());
}

fn android_build(abi: &str) -> Option<AndroidBuild<'_>> {
    Some(AndroidBuild { abi, code: 8 })
}

#[test]
fn android_switch_to_stable_obeys_install_code_in_both_feeds() {
    let repo = "https://github.com/ClashLite/Clash-Lite";
    let abi = "arm64-v8a";
    let alpha = "0.7.0-alpha.2";
    let stable = "0.6.3-fix";
    let entry = |v: &str, code: u32, preview: bool| {
        let name = android_filename(v, abi);
        let digest = "cd".repeat(32);
        let channels = if preview {
            vec!["beta"]
        } else {
            vec!["stable", "beta"]
        };
        let row = serde_json::json!({
            "platform":"android", "abis":[abi], "version":v, "version_code":code,
            "version_channel":channels, "size":4096, "sha256":digest,
            "url":format!("{repo}/releases/download/v{v}/{name}"),
            "notes":"[Android]:\n1. 连接恢复"
        });
        let release = serde_json::json!({
            "tag_name":format!("v{v}"), "draft":false, "prerelease":preview,
            "assets":[{"name":name,"size":4096,"digest":format!("sha256:{digest}")}],
            "body":format!("## 下载\n<!-- clashlite-android-version-code: {code} -->\n## 本版更新\n[Android]:\n1. 连接恢复")
        });
        (row, release)
    };
    let (fix, fix_release) = entry(stable, 11, false);
    let (preview, preview_release) = entry(alpha, 10, true);
    for reversed in [false, true] {
        let mut web = [preview.clone(), fix.clone()];
        let mut gh = [preview_release.clone(), fix_release.clone()];
        if reversed {
            web.reverse();
            gh.reverse();
        }
        let manifest = serde_json::to_vec(&web).unwrap();
        let releases = serde_json::to_vec(&gh).unwrap();
        for (installed, code, beta, expected) in [
            (alpha, 10, false, Some(stable)),
            (alpha, 10, true, None),
            (alpha, 11, false, None),
            (alpha, 12, false, None),
            (stable, 11, true, None),
            (stable, 11, false, None),
            ("0.6.3", 9, true, Some(alpha)),
            ("0.6.3", 9, false, Some(stable)),
            ("0.6.3", 10, true, Some(stable)),
            ("0.6.3", 11, false, None),
            ("0.6.4", 9, false, None),
        ] {
            let app = Some(AndroidBuild { abi, code });
            let web = select_manifest(&manifest, installed, beta, repo, app).unwrap();
            let gh = select_page(&releases, installed, beta, app)
                .unwrap()
                .unwrap();
            assert!(
                web == gh,
                "mismatched sources: {installed} ({code}) beta={beta}"
            );
            match (web, expected) {
                (State::Current, None) => {}
                (State::Available(pkg), Some(v)) => {
                    assert_eq!(pkg.version, v);
                    assert_eq!(pkg.notes, "1. 连接恢复");
                    assert!(pkg.installer && pkg.format == Format::Apk);
                }
                _ => panic!("unexpected offer: {installed} ({code}) beta={beta}"),
            }
        }
    }
    // Missing, ambiguous and malformed codes never authorize a channel change.
    let app = Some(AndroidBuild { abi, code: 10 });
    for bad in [
        "",
        "0",
        "10",
        "-1",
        "2100000001",
        "11 -->\n<!-- clashlite-android-version-code: 13",
    ] {
        let mut release = fix_release.clone();
        release["body"] = format!("<!-- clashlite-android-version-code: {bad} -->").into();
        let bytes = serde_json::to_vec(&[release]).unwrap();
        assert!(matches!(
            select_page(&bytes, alpha, false, app),
            Ok(Some(State::Current))
        ));
    }
    let mut old = fix;
    old.as_object_mut().unwrap().remove("version_code");
    let bytes = serde_json::to_vec(&[old]).unwrap();
    assert!(matches!(
        select_manifest(&bytes, alpha, false, repo, app),
        Some(State::Current)
    ));
    assert!(matches!(
        select_manifest(&bytes, "0.6.3", false, repo, app),
        Some(State::Available(_))
    ));
    assert!(!preview_suffix("fix") && !preview_suffix("") && preview_suffix("alpha.2"));
}

#[test]
fn android_manifest_filters_abi_channel_repository_and_integrity() {
    let repo = "https://github.com/ClashLite/Clash-Lite";
    let entry = |version: &str, abi: &str| {
        serde_json::json!({
            "platform":"android", "version":version, "abis":[abi], "size":12345, "version_code":12,
            "notes":"### [桌面端]:\n桌面\n### [Android]:\n手机\n### [全平台]:\n通用",
            "version_channel":["stable","beta"], "sha256":"ab".repeat(32),
            "url":format!("{repo}/releases/download/v{version}/ClashLite-{version}-android-{abi}.apk")
        })
    };
    // The final 0.1.x handoff is served to the old Kotlin updater only.
    // A newer-looking legacy URL must never steal a main-repository update.
    let mut legacy = entry("9.0.0", "arm64-v8a");
    legacy["url"] = serde_json::json!(
        "https://github.com/ClashLite/ClashLite-Android/releases/download/v9.0.0/ClashLite-9.0.0-android-arm64-v8a.apk"
    );
    for beta in [false, true] {
        let body = serde_json::to_vec(std::slice::from_ref(&legacy)).unwrap();
        assert!(select_manifest(&body, "0.6.2", beta, repo, android_build("arm64-v8a")).is_none());
        let mixed = serde_json::to_vec(&[legacy.clone(), entry("0.6.3", "arm64-v8a")]).unwrap();
        assert!(matches!(
            select_manifest(&mixed, "0.6.2", beta, repo, android_build("arm64-v8a")),
            Some(State::Available(pkg)) if pkg.version == "0.6.3"
        ));
    }
    for (arch, abi) in [
        ("arm", "armeabi-v7a"),
        ("aarch64", "arm64-v8a"),
        ("x86_64", "x86_64"),
    ] {
        assert_eq!(android_abi(arch), Some(abi));
        let body = serde_json::to_vec(&[entry("0.7.0", abi), entry("0.7.1-beta.1", abi)]).unwrap();
        for (beta, expected) in [(false, "0.7.0"), (true, "0.7.1-beta.1")] {
            let Some(State::Available(pkg)) =
                select_manifest(&body, "0.6.2", beta, repo, android_build(abi))
            else {
                panic!("missing Android {arch}")
            };
            assert_eq!(pkg.notes, "手机\n通用");
            assert_eq!(pkg.version, expected);
            assert!(pkg.installer && pkg.format == Format::Apk);
        }
        assert!(matches!(
            select_manifest(&body, "0.7.0", false, repo, android_build(abi)),
            Some(State::Current)
        ));
        for (key, value) in [
            ("abis", serde_json::json!(["unknown"])),
            ("sha256", serde_json::json!("bad")),
            ("url", serde_json::json!("https://example.invalid/test.apk")),
            ("size", serde_json::json!(0)),
            ("platform", serde_json::json!("linux")),
        ] {
            let mut bad = entry("0.7.0", abi);
            bad[key] = value;
            let body = serde_json::to_vec(&[bad]).unwrap();
            assert!(select_manifest(&body, "0.6.2", false, repo, android_build(abi)).is_none());
        }
    }
}

#[test]
fn android_release_list_ignores_desktop_tags_and_other_abis() {
    let release = |v: &str, suffix: &str, preview: bool| {
        serde_json::json!({
            "tag_name": format!("v{v}"), "draft": false, "prerelease": preview,
            "body":"<!-- clashlite-android-version-code: 12 -->\n## 本版更新\n### [桌面端]:\n桌面\n### [Android]:\n手机\n### [全平台]:\n通用\n## 安装\n其它",
            "assets": [{"name": format!("ClashLite-{v}-{suffix}"), "size": 4096,
                        "digest": format!("sha256:{}", "ba".repeat(32))}]
        })
    };
    let mut draft = release("1.0.0", "android-arm64-v8a.apk", false);
    draft["draft"] = true.into();
    let rows = vec![
        draft,
        release("0.8.2", "windows-x64-setup.exe", false),
        release("0.8.1", "android-x86_64.apk", false),
        release("0.8.0", "android-armeabi-v7a.apk", false),
        release("0.7.1-beta.2", "android-arm64-v8a.apk", true),
        release("0.7.1-beta.1", "android-arm64-v8a.apk", false),
        release("0.7.0", "android-arm64-v8a.apk", false),
        release("0.6.3-beta.1", "android-arm64-v8a.apk", true),
    ];
    for releases in [rows.clone(), rows.iter().rev().cloned().collect()] {
        let body = serde_json::to_vec(&releases).unwrap();
        for (abi, beta, expected) in [
            ("arm64-v8a", false, "0.7.0"),
            ("arm64-v8a", true, "0.7.1-beta.2"),
            ("x86_64", false, "0.8.1"),
            ("armeabi-v7a", false, "0.8.0"),
        ] {
            let Some(State::Available(pkg)) =
                select_page(&body, "0.6.2", beta, android_build(abi)).unwrap()
            else {
                panic!("no update for {abi}");
            };
            assert_eq!(pkg.notes, "手机\n通用");
            assert_eq!(pkg.version, expected);
            assert_eq!(pkg.tag, format!("v{expected}"));
            assert!(pkg.installer && pkg.format == Format::Apk);
        }
        assert!(matches!(
            select_page(&body, "0.7.0", false, android_build("arm64-v8a")),
            Ok(Some(State::Current))
        ));
    }
    let mut bad = rows[6].clone();
    bad["assets"][0]["digest"] = "sha256:bad".into();
    let body = serde_json::to_vec(&[bad]).unwrap();
    assert!(
        matches!(select_page(&body, "0.6.2", false, android_build("arm64-v8a")), Err(e) if e == t().updater.missing_sha)
    );
}

#[test]
fn android_background_query_only_reads_metadata_even_with_a_partial_download() {
    let dir = tempfile::tempdir().unwrap();
    let (mut worker, events, server) = mock_with(|repo| {
        let rows = serde_json::json!([{
            "platform":"android", "version":"9.1.0", "version_code":9, "abis":["arm64-v8a"], "size":4096,
            "version_channel":["stable","beta"], "sha256":"ab".repeat(32),
            "url":format!("{repo}/releases/download/v9.1.0/ClashLite-9.1.0-android-arm64-v8a.apk")
        }]);
        vec![full(serde_json::to_vec(&rows).unwrap()); 2]
    });
    worker.beta = is_preview_version(&Version::parse(env!("CARGO_PKG_VERSION")).unwrap());
    worker.android = android_build("arm64-v8a");
    worker.manifest = format!("{}/update.json", worker.repository);
    let State::Available(package) = worker.query(dir.path(), "unused").unwrap() else {
        panic!("missing Android package");
    };
    let partial = package.partial(dir.path());
    fs::write(&partial, b"unfinished").unwrap();
    assert!(
        matches!(worker.query(dir.path(), "unused"), Ok(State::Available(p)) if p.version == "9.1.0")
    );
    assert_eq!(fs::read(&partial).unwrap(), b"unfinished");
    assert!(events.try_recv().is_err());
    assert!(
        server
            .join()
            .unwrap()
            .iter()
            .all(|r| r.contains("get /update.json "))
    );
}

#[test]
fn android_current_manifest_survives_a_desktop_only_github_page() {
    let dir = tempfile::tempdir().unwrap();
    let (mut worker, _, server) = mock_with(|repo| {
        let v = env!("CARGO_PKG_VERSION");
        let rows = serde_json::json!([{
            "platform":"android", "version":v, "abis":["arm64-v8a"], "size":4096,
            "version_channel":["stable","beta"], "sha256":"ab".repeat(32),
            "url":format!("{repo}/releases/download/v{v}/ClashLite-{v}-android-arm64-v8a.apk")
        }]);
        let releases = serde_json::json!([{
            "tag_name":"v9.9.0","draft":false,"prerelease":false,
            "assets":[{"name":"ClashLite-9.9.0-windows-x64-setup.exe","size":4096}]
        }]);
        vec![
            full(serde_json::to_vec(&rows).unwrap()),
            full(serde_json::to_vec(&releases).unwrap()),
        ]
    });
    worker.beta = is_preview_version(&Version::parse(env!("CARGO_PKG_VERSION")).unwrap());
    worker.android = android_build("arm64-v8a");
    worker.manifest = format!("{}/update.json", worker.repository);
    let api = format!("{}/releases?per_page=8", worker.repository);
    assert!(matches!(worker.check(dir.path(), &api), Ok(State::Current)));
    assert_eq!(server.join().unwrap().len(), 2);
}

#[test]
fn android_checksums_follow_the_matching_apk_when_latest_is_desktop_only() {
    let dir = tempfile::tempdir().unwrap();
    let name = "ClashLite-9.1.0-android-arm64-v8a.apk";
    let feed = serde_json::json!([
        {"tag_name":"v9.2.0","draft":false,"prerelease":false,
         "assets":[{"name":"ClashLite-9.2.0-windows-x64-setup.exe","size":4096}]},
        {"tag_name":"v9.1.0","draft":false,"prerelease":false,
         "body":"<!-- clashlite-android-version-code: 9 -->",
         "assets":[{"name":name,"size":4096}]}
    ]);
    let sums = format!("{}  {name}\n", "de".repeat(32));
    let (mut worker, _, server) = mock(vec![
        full(serde_json::to_vec(&feed).unwrap()),
        full(sums.into_bytes()),
    ]);
    assert_eq!(worker.github_api(), API);
    worker.beta = is_preview_version(&Version::parse(env!("CARGO_PKG_VERSION")).unwrap());
    worker.android = android_build("arm64-v8a");
    assert_eq!(
        worker.github_api(),
        "https://api.github.com/repos/ClashLite/Clash-Lite/releases?per_page=8"
    );
    let api = format!("{}/releases?per_page=8", worker.repository);
    let Ok(State::Available(pkg)) = worker.check(dir.path(), &api) else {
        panic!("no apk");
    };
    assert_eq!(pkg.version, "9.1.0");
    assert_eq!(pkg.sha256, "de".repeat(32));
    let requests = server.join().unwrap();
    assert!(requests[0].starts_with("get /releases?per_page=8 "));
    assert!(requests[1].starts_with("get /releases/download/v9.1.0/sha256sums.txt "));
}

#[test]
fn android_pages_past_desktop_only_releases_and_stops_at_an_installed_apk() {
    let dir = tempfile::tempdir().unwrap();
    let version = env!("CARGO_PKG_VERSION");
    let desktop = serde_json::json!({
        "tag_name":"v9.9.0", "draft":false, "prerelease":false,
        "assets":[{"name":"ClashLite-9.9.0-windows-x64-setup.exe","size":4096}]
    });
    let desktop_page = serde_json::to_vec(&vec![desktop.clone(); 8]).unwrap();
    let apk_page = |v: &str| {
        let mut rows = vec![desktop.clone(); 7];
        rows.push(serde_json::json!({
            "tag_name":format!("v{v}"), "draft":false, "prerelease":false,
            "body":"<!-- clashlite-android-version-code: 9 -->",
            "assets":[{"name":android_filename(v,"arm64-v8a"),"size":4096,
                       "digest":format!("sha256:{}", "ef".repeat(32))}]
        }));
        serde_json::to_vec(&rows).unwrap()
    };
    let (mut worker, _, server) = mock(vec![
        full(desktop_page.clone()),
        full(apk_page("9.2.1")),
        full(apk_page(version)),
    ]);
    worker.beta = is_preview_version(&Version::parse(env!("CARGO_PKG_VERSION")).unwrap());
    worker.android = android_build("arm64-v8a");
    let api = format!("{}/releases?per_page=8", worker.repository);
    assert!(
        matches!(worker.check(dir.path(), &api), Ok(State::Available(p)) if p.version == "9.2.1")
    );
    assert!(matches!(worker.check(dir.path(), &api), Ok(State::Current)));
    let calls = server.join().unwrap();
    assert!(calls[1].starts_with("get /releases?per_page=8&page=2 "));
    assert!(calls[2].starts_with("get /releases?per_page=8 "));

    let (mut worker, _, server) = mock(vec![full(desktop_page); 4]);
    worker.beta = is_preview_version(&Version::parse(env!("CARGO_PKG_VERSION")).unwrap());
    worker.android = android_build("arm64-v8a");
    let api = format!("{}/releases?per_page=8", worker.repository);
    assert!(matches!(worker.check(dir.path(), &api), Ok(State::Empty)));
    assert_eq!(server.join().unwrap().len(), 4);
}

#[test]
fn mobile_transfer_verifies_abi_package_and_resumes_only_exact_ranges() {
    let (data, _, mut pkg) = fixture();
    pkg.format = Format::Apk;
    pkg.installer = true;
    let dir = tempfile::tempdir().unwrap();
    let path = pkg.partial(dir.path());
    let (worker, events, server) = mock(vec![
        full(data.clone()),
        (
            format!(
                "206 Partial Content\r\nContent-Range: bytes 120-{}/{}",
                data.len() - 1,
                data.len()
            ),
            data[120..].to_vec(),
        ),
        full(data.clone()),
    ]);
    let fetch = || worker.fetch_mobile(&worker.repository, &path, Some(&pkg), 0);
    assert_eq!(fetch(), Ok(200));
    assert!(
        events
            .try_iter()
            .any(|s| matches!(s,State::Downloading{received,..} if received==pkg.size))
    );
    assert!(verified(&path, &pkg));
    let mut invalid = pkg.clone();
    invalid.size += 1;
    assert!(!verified(&path, &invalid));
    invalid.size -= 1;
    let mut corrupt = data.clone();
    corrupt[77] ^= 1;
    fs::write(&path, &corrupt).unwrap();
    assert!(!verified(&path, &invalid));
    corrupt[0] = 0;

    invalid.sha256 = Sha256::digest(&corrupt)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    fs::write(&path, &corrupt).unwrap();
    assert!(!verified(&path, &invalid));

    fs::write(&path, &data[..120]).unwrap();
    assert_eq!(fetch(), Ok(206));
    assert!(verified(&path, &pkg));
    fs::write(&path, &data[..120]).unwrap();
    assert_eq!(fetch(), Err(RANGE));
    assert_eq!(fs::metadata(&path).unwrap().len(), 120);
    assert!(server.join().unwrap()[1].contains("range: bytes=120-"));
    worker.cancel.store(DISCARD, Ordering::Relaxed);
    assert_eq!(fetch(), Err(t().updater.cancelled));
}

#[test]
fn restoring_the_preview_channel_does_not_override_disabled_checks() {
    use crate::preferences::{Preferences, UpdateChannel};
    let dir = tempfile::tempdir().unwrap();
    for channel in [UpdateChannel::Stable, UpdateChannel::Beta] {
        let prefs = Preferences {
            auto_update_check: false,
            update_channel: channel,
            ..Default::default()
        };
        let mut m = Manager::from_settings(dir.path(), &prefs, true);
        let preview = channel == UpdateChannel::Beta;
        assert_eq!(m.beta, preview);
        assert!(!m.set_beta(preview));
        assert!(!m.tick(false));
        assert!(m.wait().is_none() && m.job.is_none());
    }
}

#[test]
fn returning_to_the_app_refreshes_a_dismissed_offer_without_reopening_it() {
    let dir = tempfile::tempdir().unwrap();
    let (worker, _, server) = mock_with(|repo| {
        ["9.0.0", "9.0.0", "9.0.1", "9.0.1"]
            .map(|version| {
                let mut row = manifest_entry(version, false, &["stable"]);
                row["url"] = row["url"]
                    .as_str()
                    .unwrap()
                    .replace(env!("CARGO_PKG_REPOSITORY"), repo)
                    .into();
                full(serde_json::to_vec(&[row]).unwrap())
            })
            .to_vec()
    });
    let mut manager = Manager::with_release(dir.path(), true, true);
    manager.fixture_server = Some(worker.repository.clone());
    for (action, prompt) in [
        (Action::Foreground, true),
        (Action::Foreground, false),
        (Action::Foreground, true),
        (Action::Check, true),
    ] {
        manager.command(action);
        assert!(matches!(manager.state, State::Checking));
        let start = Instant::now();
        while manager.job.is_some() {
            assert!(start.elapsed() < Duration::from_secs(8));
            thread::sleep(Duration::from_millis(10));
            manager.tick(true);
        }
        assert!(matches!(manager.state, State::Available(_)));
        assert_eq!(manager.prompt, prompt);
        if prompt {
            manager.command(Action::Foreground);
            assert!(manager.job.is_none());
            manager.command(Action::Dismiss);
        }
    }
    assert_eq!(server.join().unwrap().len(), 4);
    manager.state = State::Ready(fixture().2);
    manager.command(Action::Foreground);
    assert!(manager.job.is_none());
    assert!(matches!(manager.state, State::Ready(_)));
}

#[test]
fn startup_and_manual_checks_follow_the_same_saved_channel() {
    use crate::preferences::{Preferences, UpdateChannel};
    let dir = tempfile::tempdir().unwrap();
    let (fixture, _, server) = mock_with(|repo| {
        let mut entries = [
            manifest_entry("9.0.0", false, &["stable", "beta"]),
            manifest_entry("9.1.0-beta.1", false, &["beta"]),
        ];
        for entry in &mut entries {
            entry["url"] = entry["url"]
                .as_str()
                .unwrap()
                .replace(env!("CARGO_PKG_REPOSITORY"), repo)
                .into();
        }
        vec![full(serde_json::to_vec(&entries).unwrap()); 6]
    });
    for (channel, version) in [
        (UpdateChannel::Stable, "9.0.0"),
        (UpdateChannel::Beta, "9.1.0-beta.1"),
    ] {
        for (auto, foreground) in [(true, false), (true, true), (false, false)] {
            let prefs = Preferences {
                auto_update_check: auto,
                update_channel: channel,
                ..Default::default()
            };
            let mut m = Manager::from_settings(dir.path(), &prefs, true);
            m.fixture_server = Some(fixture.repository.clone());
            assert!(!m.set_beta(channel == UpdateChannel::Beta));
            if foreground {
                m.command(Action::Foreground);
                assert!(m.job.is_some());
                m.command(Action::Foreground);
                assert!(matches!(m.state, State::Checking));
            } else if auto {
                assert!(m.wait().is_some());
                m.next = Some(Instant::now());
                assert!(m.tick(true));
            } else {
                assert!(m.wait().is_none());
                m.command(Action::Foreground);
                assert!(m.job.is_none());
                m.command(Action::Check);
            }
            let start = Instant::now();
            while m.job.is_some() {
                assert!(start.elapsed() < Duration::from_secs(8));
                thread::sleep(Duration::from_millis(10));
                m.tick(auto);
            }
            assert!(matches!(&m.state,State::Available(pkg) if pkg.version == version));
            assert!(m.prompt);
            assert_eq!(m.wait().is_some(), auto);
        }
    }
    let requests = server.join().unwrap();
    assert_eq!(requests.len(), 6);
    assert!(requests.iter().all(|req| req.contains("get /update.json ")));
}
