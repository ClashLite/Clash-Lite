#[test]
fn provider_headers_from_the_final_response() {
    use super::*;
    let dump = "HTTP/1.1 302 Found\r\nLocation: /b\r\nprofile-title: Old\r\n\r\n\
            HTTP/2 200\r\nSet-Cookie: session=private\r\n\
            Subscription-Userinfo: upload=1024; download=2.5e3; total=1073741824; expire=0\r\n\
            profile-title: base64:5py65Zy6IEE=\r\n\r\n";
    let meta = response_headers(dump);
    let (usage, title) = (meta.usage, meta.title);
    assert_eq!(
        usage,
        Some(Usage {
            upload: 1024,
            download: 2500,
            total: 1073741824,
            expire: None,
        })
    );
    assert_eq!(usage.unwrap().used(), 3524);
    assert_eq!(title.as_deref(), Some("机场 A"));
    assert_eq!(
        Usage::parse("expire=1767225600; total=x").unwrap().expire,
        Some(1767225600)
    );
    assert!(Usage::parse("nothing here").is_none());
    assert!(profile_title("bad\u{7}name").is_none());
    assert!(profile_title(&"x".repeat(65)).is_none());
    assert_eq!(
        content_disposition_title("attachment;filename*=UTF-8''HENET").as_deref(),
        Some("HENET")
    );
    assert_eq!(
        content_disposition_title("attachment; filename*=utf-8'zh-CN'%E6%9C%BA%E5%9C%BA%20A.yaml")
            .as_deref(),
        Some("机场 A")
    );
    assert_eq!(
        content_disposition_title("attachment; filename=\"my-sub.yml\"").as_deref(),
        Some("my-sub")
    );
    assert_eq!(
        content_disposition_title(
            "attachment; filename=\"fallback.yaml\"; filename*=UTF-8''preferred.json"
        )
        .as_deref(),
        Some("preferred")
    );
    assert_eq!(
        content_disposition_title("attachment; filename=\"a/b/node-sub.yaml\"").as_deref(),
        Some("node-sub")
    );
    assert!(content_disposition_title("attachment; filename=\"\"").is_none());
    assert!(content_disposition_title("attachment; filename*=UTF-8''%ZZ").is_none());
    assert!(content_disposition_title("attachment; filename=\"bad\\u0007\"").is_some());
    assert!(content_disposition_title("attachment; filename=\"bad\u{7}\"").is_none());
    let cd_only = "HTTP/2 200\r\ncontent-disposition: attachment;filename*=UTF-8''HENET\r\n\r\n";
    assert_eq!(response_headers(cd_only).title.as_deref(), Some("HENET"));
    let both = "HTTP/2 200\r\ncontent-disposition: attachment;filename*=UTF-8''HENET\r\nprofile-title: Priority\r\n\r\n";
    assert_eq!(response_headers(both).title.as_deref(), Some("Priority"));
    let invalid_pt = "HTTP/2 200\r\nprofile-title: bad\u{7}\r\ncontent-disposition: attachment;filename*=UTF-8''HENET\r\n\r\n";
    assert_eq!(response_headers(invalid_pt).title.as_deref(), Some("HENET"));
    assert!(looks_like_html("\u{feff}  <!DOCTYPE html><html>"));
    assert!(looks_like_html("<html lang=en>"));
    assert!(!looks_like_html("proxies: []\n# <html>"));
}

#[test]
fn choices_survive_inflight_update_and_unpin() {
    use crate::proxy::Request;
    let mut current = Catalog::default();
    current.migrate(Path::new("sample.yaml"));
    let mut pending = current.clone();
    current.remember(Request::Select("Pick".into(), "A".into()));
    pending.merge_choices(&current);
    let pinned =
        |c: &Catalog| serde_json::to_value(c.choices().unwrap()).unwrap()["pinned"]["Pick"].clone();
    assert_eq!(pinned(&pending), "A");
    current.remember(Request::Unpin("Pick".into()));
    pending.merge_choices(&current);
    assert!(pinned(&pending).is_null());
}

use super::*;
use crate::service::{self, Action, Message, Phase, Status};
use std::{net::TcpListener, sync::mpsc, time::Duration};
#[test]
#[ignore = "requires packaged Concord"]
fn live_boundary_subscription() {
    let exe = PathBuf::from(std::env::var_os("CLASHLITE_TEST_EXE").unwrap());
    let dir = tempfile::tempdir().unwrap();
    let template =
        "proxies: [{name: A, type: socks5, server: 127.0.0.1, port: 9}]\nrules: ['MATCH,A']\n#";
    for limit in [512 * 1024, 1024 * 1024, 8 * 1024 * 1024] {
        for size in limit - 1..=limit + 1 {
            let body = format!("{template}{}", "x".repeat(size - template.len()));
            let raw = read(body.as_bytes());
            if size > 8 * 1024 * 1024 {
                assert_eq!(raw.unwrap_err(), t().subscription.too_large);
            } else {
                assert_eq!(
                    crate::core::inspect(&exe, dir.path(), &raw.unwrap(), &Routes::default())
                        .unwrap(),
                    1
                );
            }
        }
    }
}

// This exact file also goes through the document picker and the QA URL on Android.
#[test]
#[ignore = "requires packaged Concord and loopback curl"]
fn live_combined_profile_imports() {
    use std::io::{BufRead, BufReader};
    let exe = PathBuf::from(std::env::var_os("CLASHLITE_TEST_EXE").unwrap());
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let raw = include_str!("../../android/tests/combined.yaml.in")
        .replace("@PORT@", &port.to_string())
        .replace("\r\n", "\n")
        .replace('\n', "\r\n");
    listener.set_nonblocking(true).unwrap();
    let (done, exit) = mpsc::channel::<()>();
    let body = raw.clone();
    let peer = std::thread::spawn(move || {
        let mut visits = [0u32; 3];
        while matches!(exit.try_recv(), Err(mpsc::TryRecvError::Empty)) {
            let Ok((mut stream, _)) = listener.accept() else {
                std::thread::sleep(Duration::from_millis(10));
                continue;
            };
            stream.set_nonblocking(false).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let mut lines = BufReader::new(&stream).lines();
            let head = lines.next().unwrap().unwrap();
            for line in lines {
                if line.unwrap().is_empty() {
                    break;
                }
            }
            let (index, data) = match head.split_whitespace().nth(1).unwrap() {
                "/combined.yaml" => (0, body.as_str()),
                "/combined-nodes.yaml" => {
                    (1, include_str!("../../android/tests/combined-nodes.yaml"))
                }
                "/combined-sites.yaml" => {
                    (2, include_str!("../../android/tests/combined-sites.yaml"))
                }
                _ => panic!("unexpected loopback request"),
            };
            visits[index] += 1;
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{data}",
                data.len()
            )
            .unwrap();
        }
        visits
    });
    let mut results = Vec::new();
    for remote in [false, true] {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let path = dir.join("合成配置.yaml");
        fs::write(&path, &raw).unwrap();
        let source = if remote {
            Source::Remote(format!("http://127.0.0.1:{port}/combined.yaml"))
        } else {
            Source::Local(path)
        };
        let catalog = Catalog::default()
            .apply(Operation::Import(source), dir, &exe)
            .unwrap();
        assert_eq!(catalog.items[0].nodes, Some(2));
        let files = crate::core::Files {
            exe: exe.clone(),
            yaml: catalog.current(),
            profiles: catalog,
            ..Default::default()
        };
        let core = crate::core::Core::start(&files, dir).unwrap();
        let started = std::time::Instant::now();
        let nodes = loop {
            let nodes = core.controller.call("GET", "/proxies", None).unwrap();
            if nodes["proxies"]["FromSet"]["all"] != serde_json::json!(["COMPATIBLE"])
                || started.elapsed() >= Duration::from_secs(5)
            {
                break nodes;
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        let groups = &nodes["proxies"];
        let members = &groups["FromSet"]["all"];
        assert_eq!(members, &serde_json::json!(["WebExit"]));
        assert_eq!(
            groups["Proxy"]["all"],
            serde_json::json!(["AppExit", "FromSet", "备用 · 香港"])
        );
        let rules = core
            .controller
            .call("GET", "/providers/rules", None)
            .unwrap();
        assert_eq!(rules["providers"]["Sites"]["ruleCount"], 1);
        results.push((fs::read(&files.yaml).unwrap(), members.clone()));
    }
    // The same feed without an explicit download route is blocked by MATCH,REJECT.
    // Preserve that user policy and distinguish the empty-group fallback from a real node.
    let tmp = tempfile::tempdir().unwrap();
    let blocked = crate::core::Files {
        exe,
        yaml: tmp.path().join("blocked.yaml"),
        ..Default::default()
    };
    fs::write(&blocked.yaml, raw.replace(", proxy: DIRECT", "")).unwrap();
    let blocked_core = crate::core::Core::start(&blocked, tmp.path()).unwrap();
    let data = blocked_core
        .controller
        .call("GET", "/proxies", None)
        .unwrap();
    assert_eq!(
        data["proxies"]["FromSet"]["all"],
        serde_json::json!(["COMPATIBLE"])
    );
    assert_eq!(data["proxies"]["COMPATIBLE"]["type"], "Compatible");
    let sources = blocked_core
        .controller
        .providers()
        .unwrap()
        .providers
        .unwrap();
    assert_eq!(sources.len(), 2);
    assert!(sources.iter().all(|provider| provider.count == 0));
    drop(blocked_core);
    done.send(()).unwrap();
    let visits = peer.join().unwrap();
    assert_eq!(visits[0], 1);
    assert!(visits[1] >= 2 && visits[2] >= 2);
    assert_eq!(results[0], results[1]);
}

#[test]
#[ignore = "requires packaged Concord and loopback curl"]
fn live_yaml_import_parity_and_rollback() {
    use std::io::{BufRead, BufReader};
    let exe = PathBuf::from(std::env::var_os("CLASHLITE_TEST_EXE").unwrap());
    let valid = r#"defaults: &base {type: socks5, server: 127.0.0.1, port: 9}
proxies:
  - {<<: *base, name: HK-01}
  - {<<: *base, name: JP-01}
proxy-groups:
  - {name: Asia, type: select, proxies: [HK-01, JP-01], filter: '^(HK|JP)-'}
  - {name: Pick, type: select, proxies: [Asia, DIRECT]}
rules: ['DOMAIN-SUFFIX,fixture.invalid,Asia', 'MATCH,Pick']
"#;
    let duplicate = valid.replace("JP-01", "HK-01");
    let broken = valid.replace("*base", "*unknown");
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/sub", listener.local_addr().unwrap());
    let payloads = [valid.to_owned(), duplicate.clone(), broken.clone()];
    let peer = std::thread::spawn(move || {
        for body in payloads {
            let (mut stream, _) = listener.accept().unwrap();
            for line in BufReader::new(&stream).lines() {
                if line.unwrap().is_empty() {
                    break;
                }
            }
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
        }
    });
    for remote in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let path = root.join("input.yaml");
        fs::write(&path, valid).unwrap();
        let source = if remote {
            Source::Remote(url.clone())
        } else {
            Source::Local(path.clone())
        };
        let catalog = Catalog::default()
            .apply(Operation::Import(source), root, &exe)
            .unwrap();
        assert_eq!(catalog.items[0].nodes, Some(2));
        let file = catalog.current();
        assert_eq!(fs::read_to_string(&file).unwrap(), valid);
        for (body, expected) in [
            (&duplicate, t().core.duplicate_target),
            (&broken, t().core.invalid_yaml),
        ] {
            fs::write(&path, body).unwrap();
            let error = catalog
                .clone()
                .apply_via(Operation::Update(1), root, &exe, None)
                .err()
                .unwrap();
            assert_eq!(error.message, expected);
            assert_eq!(fs::read_to_string(&file).unwrap(), valid);
            assert_eq!(
                crate::core::inspect(&exe, root, valid, &Routes::default()).unwrap(),
                2
            );
        }
    }
    peer.join().unwrap();
}

#[test]
#[ignore = "requires packaged Concord and loopback curl"]
fn live_missing_targets_keep_last_good_profile_and_clear_after_refresh() {
    use std::io::{BufRead, BufReader};
    let dir = tempfile::tempdir().unwrap();
    let exe = PathBuf::from(std::env::var_os("CLASHLITE_TEST_EXE").unwrap());
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/sub", listener.local_addr().unwrap());
    let valid = "proxies: [{name: Node, type: socks5, server: 127.0.0.1, port: 9}]\nproxy-groups: [{name: Pick, type: select, proxies: [Node]}]\nrules: ['MATCH,DIRECT']\n";
    let peer = std::thread::spawn(move || {
        for (status, body) in [
            ("503 Unavailable", ""),
            ("200 OK", valid),
            // Single refresh fails, then only the first of two batch refreshes fails.
            ("200 OK", "rules: ['MATCH,DIRECT']\n"),
            ("200 OK", "rules: ['MATCH,DIRECT']\n"),
            ("200 OK", valid),
            ("200 OK", valid),
        ] {
            let (mut stream, _) = listener.accept().unwrap();
            for line in BufReader::new(&stream).lines() {
                if line.unwrap().is_empty() {
                    break;
                }
            }
            write!(
                stream,
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
        }
    });
    let mut c = Catalog::default()
        .apply(
            Operation::Import(Source::Remote(url.clone())),
            dir.path(),
            &exe,
        )
        .unwrap();
    c.items[0]
        .routes
        .apps
        .insert("demo.exe".into(), "Pick".into());
    c.items[0]
        .routes
        .sites
        .insert("example.org".into(), "Node".into());
    let file = c.current();
    let failure = c
        .clone()
        .apply_via(Operation::Update(1), dir.path(), &exe, None)
        .err()
        .unwrap();
    assert_eq!(failure.message, t().subscription.missing_targets);
    c.record_failure(failure);
    assert_eq!(c.cards()[0].missing_targets, ["Node", "Pick"]);
    assert_eq!(fs::read_to_string(&file).unwrap(), valid);
    // A successful sibling refresh must not mask a failed profile's missing targets.
    let mut other = c.items[0].clone();
    other.id = 2;
    other.routes = Routes::default();
    other.source = Source::Remote(format!("{url}/other"));
    c.items.push(other);
    c.items[0].missing_targets.clear();
    let c = c.apply(Operation::UpdateAll, dir.path(), &exe).unwrap();
    assert_eq!(c.cards()[0].missing_targets, ["Node", "Pick"]);
    assert!(c.cards()[1].missing_targets.is_empty());
    let restored = c.apply(Operation::Update(1), dir.path(), &exe).unwrap();
    assert!(restored.cards()[0].missing_targets.is_empty());
    assert_eq!(restored.current(), file);
    peer.join().unwrap();
}

#[test]
fn download_retries_only_transient_failures() {
    let s = &t().subscription;
    assert_eq!(curl_failure(Some(60), ""), (s.certificate, false));
    assert_eq!(curl_failure(Some(28), ""), (s.network, true));
    assert_eq!(
        curl_failure(Some(22), "HTTP/1.1 301 Moved\nHTTP/2 503"),
        (s.unavailable, true)
    );
    assert_eq!(
        curl_failure(Some(22), "HTTP/2 429"),
        (s.rate_limited, false)
    );
    assert_eq!(curl_failure(Some(22), "HTTP/2 403"), (s.fetch, false));
}

#[test]
fn refresh_schedule_is_per_remote_and_cools_down_on_failure() {
    let mut c = Catalog::default();
    c.migrate(Path::new("local.yaml"));
    let edit = |id, interval| Operation::Edit {
        id,
        interval,
        via: FetchVia::Auto,
        user_agent: None,
        timeout_secs: None,
        transform: None,
        name: "test".into(),
        source: None,
    };
    let apply = |c: Catalog, op| c.apply(op, Path::new("."), Path::new("unused"));
    assert!(apply(c.clone(), edit(1, Some(60))).is_err());
    for id in [2, 3] {
        let mut p = c.items[0].clone();
        p.id = id;
        p.source = Source::Remote(format!("https://example.org/{id}"));
        p.updated = 10;
        c.items.push(p);
    }
    assert_eq!(c.refresh_wait(10), None);
    assert!(apply(c.clone(), edit(2, Some(0))).is_err());
    for id in [2, 3] {
        c = apply(c, edit(id, Some(60))).unwrap();
    }
    let mut c: Catalog = serde_json::from_slice(&serde_json::to_vec(&c).unwrap()).unwrap();
    assert_eq!(c.refresh_wait(10), Some(Duration::from_secs(3600)));
    assert_eq!(c.claim_due(3609), None);
    assert_eq!(c.claim_due(3610), Some(2));
    assert_eq!(c.claim_due(3610), Some(3));
    assert_eq!(c.claim_due(7209), None);
    assert_eq!(c.items[1].updated, 10);
    c = apply(c, edit(2, None)).unwrap();
    assert_eq!(c.claim_due(7210), Some(3));
    assert_eq!(c.claim_due(7210), None);
}
#[test]
fn migration_keeps_original_file() {
    let path = Path::new("legacy.yaml");
    let mut catalog = Catalog::default();
    catalog.migrate(path);
    catalog.migrate(path);
    assert_eq!(catalog.cards().len(), 1);
    assert_eq!(catalog.current(), path);
    assert!(catalog.cards()[0].active);
}
#[test]
fn global_default_user_agent_validates_persists_and_merges() {
    let mut catalog = Catalog::default();
    assert_eq!(catalog.default_user_agent(), None);

    catalog
        .set_default_user_agent(Some("  Custom-UA/2.0  ".into()))
        .unwrap();
    assert_eq!(catalog.default_user_agent(), Some("Custom-UA/2.0"));

    let raw = serde_json::to_string(&catalog).unwrap();
    let restored: Catalog = serde_json::from_str(&raw).unwrap();
    assert_eq!(restored.default_user_agent(), Some("Custom-UA/2.0"));

    let mut stale = Catalog::default();
    stale.merge_choices(&catalog);
    assert_eq!(stale.default_user_agent(), Some("Custom-UA/2.0"));

    assert!(
        catalog
            .set_default_user_agent(Some("Bad\nUA".into()))
            .is_err()
    );
    assert_eq!(catalog.default_user_agent(), Some("Custom-UA/2.0"));

    catalog.set_default_user_agent(Some("   ".into())).unwrap();
    assert_eq!(catalog.default_user_agent(), None);
}
#[test]
fn source_identity_and_privacy() {
    let src = Source::Remote("HTTPS://EXAMPLE.org:443/feed?token=secret#abc".into())
        .normalize()
        .unwrap();
    assert!(src.same_endpoint(&Source::Remote(
        "https://example.org/feed?token=secret".into()
    )));
    assert!(
        matches!(&src,Source::Remote(link) if link=="https://example.org/feed?token=secret#abc" &&
            input::endpoint(link)=="https://example.org/feed?token=secret")
    );
    assert_eq!(src.label(), "example.org");
    for url in [
        "file:///x",
        "http://user:pass@example.org",
        "https://example.org\nurl=x",
        "junk",
    ] {
        assert!(Source::Remote(url.into()).normalize().is_err())
    }
    assert!(read(std::io::repeat(0)).is_err());
}
#[test]
#[ignore = "requires packaged Concord and system curl"]
fn live_meta_subscription() {
    use std::io::{BufRead, BufReader};
    let root = tempfile::tempdir().unwrap();
    let exe = PathBuf::from(std::env::var_os("CLASHLITE_TEST_EXE").unwrap());
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/sub", listener.local_addr().unwrap());
    let peer = std::thread::spawn(move || {
        for _ in 0..3 {
            let (mut stream, _) = listener.accept().unwrap();
            let mut ua = String::new();
            for line in BufReader::new(&stream).lines() {
                let line = line.unwrap();
                if line.is_empty() {
                    break;
                }
                if let Some((name, value)) = line.split_once(':')
                    && name.eq_ignore_ascii_case("User-Agent")
                {
                    ua = value.trim().to_ascii_lowercase();
                }
            }
            let mut body = String::from("proxies:\n");
            for i in 0..83 {
                body.push_str(&format!("  - {{name: T{i}, type: trojan, server: 127.0.0.1, port: 443, password: demo}}\n"));
            }
            if ua.contains("clash.meta") || ua.starts_with("mihomo") {
                for i in 0..16 {
                    body.push_str(&format!("  - {{name: M{i}, type: mieru, server: 127.0.0.1, port: 443, username: test, password: sample, transport: TCP}}\n"));
                }
            }
            body.push_str("rules: ['MATCH,DIRECT']\n");
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
        }
    });
    let old = curl()
        .unwrap()
        .args(["-q", "--user-agent", "Clash-Lite/Concord", &url])
        .output()
        .unwrap();
    assert_eq!(
        crate::core::inspect(
            &exe,
            root.path(),
            &String::from_utf8(old.stdout).unwrap(),
            &Default::default()
        )
        .unwrap(),
        83
    );
    let catalog = Catalog::default()
        .apply(Operation::Import(Source::Remote(url)), root.path(), &exe)
        .unwrap();
    assert_eq!(catalog.cards()[0].nodes, Some(99));
    let updated = catalog
        .apply(Operation::Update(1), root.path(), &exe)
        .unwrap();
    assert_eq!(updated.cards()[0].nodes, Some(99));
    peer.join().unwrap();
}

#[test]
#[ignore = "requires packaged Concord and system curl"]
fn live_provider_headers_and_html_rejection() {
    use std::io::{BufRead, BufReader};
    let root = tempfile::tempdir().unwrap();
    let exe = PathBuf::from(std::env::var_os("CLASHLITE_TEST_EXE").unwrap());
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/sub", listener.local_addr().unwrap());
    let peer = std::thread::spawn(move || {
        let body = "proxies: [{name: A, type: http, server: 127.0.0.1, port: 9}]\nrules: ['MATCH,DIRECT']\n";
        let replies = [
                "HTTP/1.1 302 Found\r\nLocation: /final\r\nprofile-title: Redirect\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_owned(),
                format!("HTTP/1.1 200 OK\r\nSet-Cookie: private=1\r\nsubscription-userinfo: upload=10; download=20; total=1000; expire=1798761600\r\nprofile-title: base64:5py65Zy6IEE=\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()),
                "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: 34\r\nConnection: close\r\n\r\n<!DOCTYPE html><html>login</html>\n".to_owned(),
            ];
        for reply in replies {
            let (mut stream, _) = listener.accept().unwrap();
            for line in BufReader::new(&stream).lines() {
                if line.unwrap().is_empty() {
                    break;
                }
            }
            stream.write_all(reply.as_bytes()).unwrap();
        }
    });
    let catalog = Catalog::default()
        .apply(Operation::Import(Source::Remote(url)), root.path(), &exe)
        .unwrap();
    let card = &catalog.cards()[0];
    assert_eq!(card.name, "机场 A");
    assert_eq!(
        card.usage,
        Some(Usage {
            upload: 10,
            download: 20,
            total: 1000,
            expire: Some(1798761600),
        })
    );
    assert!(
        !serde_json::to_string(&catalog)
            .unwrap()
            .contains("private=1")
    );
    let error = catalog
        .clone()
        .apply(Operation::Update(1), root.path(), &exe)
        .err()
        .unwrap();
    assert_eq!(error, t().subscription.html);
    peer.join().unwrap();
}

#[test]
#[ignore = "requires trusted local Concord and loopback HTTP"]
fn live_batch_cancel_retry_merge_and_correct_legacy_site() {
    use std::{
        io::{BufRead, BufReader},
        sync::Arc,
    };
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();
    let exe = PathBuf::from(std::env::var_os("CLASHLITE_TEST_EXE").unwrap());
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", server.local_addr().unwrap());
    let stop = Arc::new(AtomicBool::new(false));
    let trigger = stop.clone();
    let yaml = |name: &str| {
        format!(
            "proxies: [{{name: {name}, type: http, server: 127.0.0.1, port: 9}}]\nrules: ['MATCH,DIRECT']\n"
        )
    };
    let worker = std::thread::spawn(move || {
        let mut seen = Vec::new();
        for name in ["A", "B", "A2", "A3", "bad", "B2"] {
            let (mut stream, _) = server.accept().unwrap();
            let mut input = BufReader::new(&stream).lines();
            let first = input.next().unwrap().unwrap();
            seen.push(first.split_whitespace().nth(1).unwrap().to_owned());
            for line in input {
                if line.unwrap().is_empty() {
                    break;
                }
            }
            if name == "A2" {
                trigger.store(true, Ordering::Relaxed);
            }
            let body = if name == "bad" {
                "<!doctype html><html>login</html>".into()
            } else {
                yaml(name)
            };
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
        }
        seen
    });
    let path = dir.join("control.yaml");
    fs::write(&path, yaml("Local")).unwrap();
    let mut catalog = Catalog::default();
    for source in [
        Source::Remote(format!("{base}/a")),
        Source::Remote(format!("{base}/b")),
        Source::Local(path),
    ] {
        catalog = catalog.apply(Operation::Import(source), dir, &exe).unwrap();
    }
    let local = catalog.items[2].path.clone();
    let original_b = catalog.items[1].path.clone();
    catalog = catalog
        .apply_via_cancellable(Operation::UpdateAll, dir, &exe, None, Some(&stop))
        .unwrap();
    let batch = catalog.take_batch().unwrap();
    assert_eq!(batch.updated, [1]);
    assert_eq!(batch.cancelled, [2]);
    assert_eq!(catalog.items[1].path, original_b);
    assert_eq!(
        fs::read_to_string(&catalog.items[0].path).unwrap(),
        yaml("A2")
    );
    catalog = catalog.apply(Operation::UpdateAll, dir, &exe).unwrap();
    let batch = catalog.take_batch().unwrap();
    assert_eq!(batch.updated, [1]);
    assert_eq!(batch.failed.len(), 1);
    assert_eq!(batch.failed[0].0, 2);
    assert_eq!(catalog.items[1].path, original_b);
    catalog = catalog
        .apply(Operation::UpdateMany(vec![2]), dir, &exe)
        .unwrap();
    assert_eq!(catalog.take_batch().unwrap().updated, [2]);
    assert_eq!(worker.join().unwrap(), ["/a", "/b", "/a", "/a", "/b", "/b"]);
    assert_eq!(catalog.items[2].path, local);
    let old = catalog
        .items
        .iter()
        .map(|p| p.path.clone())
        .collect::<Vec<_>>();
    let merged = catalog
        .clone()
        .apply(
            Operation::Merge {
                name: "QA".into(),
                ids: vec![1, 2],
            },
            dir,
            &exe,
        )
        .unwrap();
    assert_eq!(merged.items.len(), 4);
    let data = fs::read_to_string(&merged.items[3].path).unwrap();
    let doc: serde_yaml::Value = serde_yaml::from_str(&data).unwrap();
    assert_eq!(doc["proxies"].as_sequence().unwrap().len(), 2);
    assert!(!doc["proxy-groups"].as_sequence().unwrap().is_empty());
    assert!(data.contains("A3") && data.contains("B2"));
    for (i, path) in old.iter().enumerate() {
        assert_eq!(&merged.items[i].path, path);
    }
    let host = "com.xingin.xhs";
    let with_site = catalog
        .apply(Operation::Select(1), dir, &exe)
        .unwrap()
        .apply(
            Operation::Site {
                id: 1,
                host: host.into(),
                target: Some("A3".into()),
            },
            dir,
            &exe,
        )
        .unwrap();
    let corrected = with_site
        .clone()
        .apply(
            Operation::ConvertSiteToApp {
                id: 1,
                host: host.into(),
                package: host.into(),
                expected_target: "A3".into(),
            },
            dir,
            &exe,
        )
        .unwrap();
    assert_eq!(with_site.items[0].routes.sites[host], "A3");
    let persisted: Catalog =
        serde_json::from_slice(&serde_json::to_vec(&corrected).unwrap()).unwrap();
    assert_eq!(persisted.items[0].routes.apps[host], "A3");
    assert!(!persisted.items[0].routes.sites.contains_key(host));
}

#[test]
#[ignore = "requires trusted local Concord and loopback HTTP"]
fn live_refresh_recovers_after_outage_without_losing_cached_profile() {
    use std::io::{BufRead, BufReader};
    let root = tempfile::tempdir().unwrap();
    let exe = PathBuf::from(std::env::var_os("CLASHLITE_TEST_EXE").unwrap());
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let serve = |listener: TcpListener, name: &'static str, used| {
        std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            for line in BufReader::new(&socket).lines() {
                if line.unwrap().is_empty() {
                    break;
                }
            }
            let body = format!(
                "proxies: [{{name: {name}, type: http, server: 127.0.0.1, port: 9}}]\nrules: ['MATCH,{name}']\n"
            );
            write!(socket, "HTTP/1.1 200 OK\r\nsubscription-userinfo: upload=10; download={used}; total=1000; expire=1798761600\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
        })
    };
    let first = serve(listener, "First", 20);
    let source = Source::Remote(format!("http://{addr}/sub"));
    let mut catalog = Catalog::default()
        .apply(Operation::Import(source), root.path(), &exe)
        .unwrap();
    first.join().unwrap();
    let path = catalog.current();
    let bytes = fs::read(&path).unwrap();
    let updated = catalog.items[0].updated;
    catalog.items[0].interval = Some(1);
    let due = updated + 60;
    assert_eq!(catalog.claim_due(due), Some(1));
    let mut retained = catalog
        .apply(Operation::UpdateMany(vec![1]), root.path(), &exe)
        .unwrap();
    assert_eq!(retained.take_batch().unwrap().failed.len(), 1);
    assert_eq!(retained.items[0].updated, updated);
    assert_eq!(retained.current(), path);
    assert_eq!(fs::read(&path).unwrap(), bytes);
    assert_eq!(retained.cards()[0].usage.as_ref().unwrap().download, 20);
    assert_eq!(retained.claim_due(due + 59), None);
    let second = serve(TcpListener::bind(addr).unwrap(), "Second", 70);
    let recovered = retained
        .apply(Operation::Update(1), root.path(), &exe)
        .unwrap();
    second.join().unwrap();
    assert_ne!(recovered.current(), path);
    assert!(
        fs::read_to_string(recovered.current())
            .unwrap()
            .contains("Second")
    );
    assert_eq!(recovered.cards()[0].usage.as_ref().unwrap().download, 70);
}

#[test]
#[ignore = "requires CLASHLITE_TEST_EXE pointing to a trusted local Concord"]
fn live_android_import_survives_picked_cache_removal() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();
    let exe = PathBuf::from(std::env::var_os("CLASHLITE_TEST_EXE").unwrap());
    let picked = dir.join("cache/picked");
    fs::create_dir_all(&picked).unwrap();
    let path = picked.join("1798437756066-test.yaml");
    let yaml = "mode: rule\nrules: ['MATCH,REJECT']\n";
    fs::write(&path, yaml).unwrap();
    let catalog = Catalog::default()
        .apply(Operation::Import(Source::Local(path.clone())), dir, &exe)
        .unwrap();
    fs::remove_file(&path).unwrap();
    let mut catalog: Catalog =
        serde_json::from_slice(&serde_json::to_vec(&catalog).unwrap()).unwrap();
    catalog.adopt_picked_sources(dir);
    catalog.adopt_picked_sources(dir);
    let card = &catalog.cards()[0];
    assert_eq!(card.name, "test.yaml");
    assert_eq!(read_snapshot(card.local.as_ref().unwrap()).unwrap(), yaml);
    let id = card.id;
    let edited = "mode: rule\nrules: ['MATCH,DIRECT']\n";
    let catalog = catalog
        .apply(
            Operation::SaveLocal {
                id,
                original: file_hash(yaml),
                text: edited.into(),
            },
            dir,
            &exe,
        )
        .unwrap();
    let catalog = catalog.apply(Operation::Update(id), dir, &exe).unwrap();
    assert_eq!(
        read_snapshot(catalog.cards()[0].local.as_ref().unwrap()).unwrap(),
        edited
    );
}

#[test]
#[ignore = "requires packaged Concord"]
fn live_scheduled_remote() {
    let root = tempfile::tempdir().unwrap();
    let exe = PathBuf::from(std::env::var_os("CLASHLITE_TEST_EXE").unwrap());
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/sub", server.local_addr().unwrap());
    let mut files = Files::default();
    files.prefs.auto_update_check = false;
    let old = root.path().join("old.yaml");
    fs::write(&old, "mode: direct\n").unwrap();
    files.profiles.migrate(&old);
    let p = &mut files.profiles.items[0];
    p.source = Source::Remote(url);
    p.interval = Some(60);
    p.updated = now() - 3601;
    files.yaml = old;
    let path = root.path().join("files.json");
    fs::write(&path, serde_json::to_vec(&files).unwrap()).unwrap();
    std::thread::spawn(move || {
        let (mut stream, _) = server.accept().unwrap();
        // Closing a socket with unread request headers may reset it on Windows.
        use std::io::{BufRead, BufReader};
        let mut lines = BufReader::new(&stream).lines();
        assert!(lines.next().unwrap().unwrap().starts_with("GET /sub "));
        assert!(lines.any(|line| line.unwrap().is_empty()));
        let body = "mode: rule\nrules: ['MATCH,DIRECT']\n";
        write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
    });
    let (tx, rx) = mpsc::channel();
    let (done, wait) = mpsc::channel();
    let svc = service::serve(
        root.path().into(),
        exe,
        move |s| tx.send(s).unwrap(),
        |_| {},
        |_| {},
        |_| {},
        move || done.send(()).unwrap(),
    );
    let recv = || rx.recv_timeout(Duration::from_secs(15)).unwrap();
    assert!(!recv().library.busy);
    let next = recv();
    assert!(next.library.busy && next.library.automatic);
    let result = recv();
    assert!(
        matches!(result.library.result, Some(Ok(_))),
        "{:?}",
        result.library.result
    );
    svc.send(Message::Quit).unwrap();
    wait.recv_timeout(Duration::from_secs(5)).unwrap();
    let saved: Files = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    assert_eq!(saved.profiles.items[0].interval, Some(60));
    assert!(
        fs::read_to_string(saved.yaml)
            .unwrap()
            .contains("MATCH,DIRECT")
    );
}
#[test]
#[ignore = "requires packaged Concord"]
fn live_backup_round_trip() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let exe = PathBuf::from(std::env::var_os("CLASHLITE_TEST_EXE").unwrap());
    let yaml = "mode: rule\nproxies: [{name: a, type: socks5, server: 127.0.0.1, port: 9}]\nrules: ['MATCH,DIRECT']\n";
    let profile = |id, name: &str, source, path: PathBuf| Profile {
        draft: None,
        choices: Default::default(),
        interval: Some(30),
        via: FetchVia::Auto,
        user_agent: None,
        timeout_secs: None,
        attempted: 0,
        missing_targets: Vec::new(),
        routes: Routes::default(),
        id,
        name: name.into(),
        source,
        path,
        updated: 1,
        nodes: Some(1),
        usage: None,
        provider: ProviderLinks::default(),
    };
    let cached = root.join("cached.yaml");
    fs::write(&cached, yaml).unwrap();
    let link = "https://example.invalid/sub?private_token".to_owned();
    let original = Catalog {
        default_user_agent: None,
        items: vec![
            profile(1, "remote", Source::Remote(link.clone()), cached.clone()),
            profile(2, "local", Source::Local(cached.clone()), cached.clone()),
            profile(
                3,
                "gone",
                Source::Local(cached.clone()),
                root.join("missing"),
            ),
        ],
        active: Some(2),
        superseded: Vec::new(),
        removed: None,
        batch: None,
        copy_warning: false,
    };
    let (plain, skipped) = original.export(false);
    assert_eq!((plain.len(), skipped), (2, 1));
    assert!(plain.iter().all(|e| e.link.is_none()));
    let (mut linked, _) = original.export(true);
    assert_eq!(linked[0].link.as_deref(), Some(link.as_str()));
    linked.push(Exported {
        name: "broken".into(),
        link: None,
        interval: None,
        via: FetchVia::Auto,
        user_agent: None,
        timeout_secs: None,
        routes: Routes::default(),
        choices: Default::default(),
        active: false,
        config: "proxies: 1".into(),
    });

    let data = root.join("data");
    let fresh = Catalog::default().restore(plain, &data, &exe).unwrap();
    assert_eq!(fresh.items.len(), 2);
    assert_eq!(fresh.active, Some(2));
    for p in &fresh.items {
        let Source::Local(file) = &p.source else {
            panic!("a backup without links restores local files")
        };
        assert!(file.starts_with(data.join("restored")));
        assert!(p.path.starts_with(data.join("profiles")));
        assert_eq!(p.interval, None);
        assert_eq!(fs::read_to_string(&p.path).unwrap(), yaml);
    }

    let merged = original.clone().restore(linked, &data, &exe).unwrap();
    // The remote link already exists and the broken config fails validation.
    assert_eq!(merged.items.len(), 4);
    assert_eq!(merged.items[3].name, "local");
    assert_eq!(merged.active, Some(2));
}
#[test]
#[ignore = "requires packaged Concord"]
fn live_library() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    // The desktop defaults may offer network takeover. Keep this catalog
    // regression entirely in a disposable, local-listener-only instance.
    let mut initial = Files::default();
    initial.prefs.startup_proxy = false;
    initial.prefs.startup_tun = false;
    initial.prefs.startup_running = false;
    initial.prefs.auto_update_check = false;
    initial.prefs.auto_restart = false;
    initial.prefs.allow_lan = false;
    initial.prefs.geo_days = 0;
    fs::write(
        root.join("files.json"),
        serde_json::to_vec(&initial).unwrap(),
    )
    .unwrap();
    let exe = PathBuf::from(std::env::var_os("CLASHLITE_TEST_EXE").unwrap());
    let file = root.join("local.yaml");
    let free = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = free.local_addr().unwrap().port();
    let yaml = format!("mixed-port: {port}\nmode: direct\nrules: ['MATCH,DIRECT']\n");
    fs::write(&file, &yaml).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!(
        "http://{}/sub?private_token",
        listener.local_addr().unwrap()
    );
    let remote = yaml.replace("direct", "rule");
    let empty_global = remote.replace("rule\n", "global\n");
    let changed = format!(
        "{empty_global}proxies:\n  - {{name: LocalQA, type: http, server: 127.0.0.1, port: 1}}\n"
    );
    std::thread::spawn(move || {
        for body in [&remote, &empty_global, &changed, "<html>invalid</html>"] {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf = [0u8; 4096];
            let _ = stream.read(&mut buf).unwrap();
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
        }
    });
    let (tx, rx) = mpsc::channel();
    let (done, wait) = mpsc::channel();
    let svc = service::serve(
        root.into(),
        exe,
        move |s| tx.send(s).unwrap(),
        |_| {},
        |_| {},
        |_| {},
        move || done.send(()).unwrap(),
    );
    let recv = || rx.recv_timeout(Duration::from_secs(40)).unwrap();
    let op = |op, ok| {
        let refreshing = match &op {
            Operation::Update(id) => Some(*id),
            _ => None,
        };
        svc.send(Message::Subscription(op)).unwrap();
        let mut busy = false;
        loop {
            let s: Status = recv();
            assert_eq!(s.library.refreshing, refreshing.filter(|_| s.library.busy));
            if s.library.busy {
                busy = true;
            }
            if busy
                && !s.library.busy
                && let Some(r) = &s.library.result
            {
                assert_eq!(r.is_ok(), ok, "{r:?}");
                return s;
            }
        }
    };
    assert!(recv().library.cards.is_empty());
    let local = Source::Local(file.clone());
    let s = op(Operation::Import(local.clone()), true);
    assert_eq!(s.yaml, "local.yaml");
    op(Operation::Import(local), false);
    let s = op(Operation::Import(Source::Remote(url)), true);
    assert!(!serde_json::to_string(&s).unwrap().contains("private_token"));
    assert_eq!(s.library.cards.len(), 2);
    assert_eq!(s.yaml, "local.yaml");
    drop(free);
    svc.send(Message::Run(Action::Start)).unwrap();
    assert_eq!(recv().phase, Phase::Starting);
    assert_eq!(recv().phase, Phase::Running);
    let rule = crate::routing::imported(&serde_yaml::from_str(&yaml).unwrap())[0].clone();
    let change = |target: Option<&str>| Operation::Retarget {
        id: 1,
        rule: rule.clone(),
        target: target.map(String::from),
    };
    let changed = op(change(Some("DIRECT")), true);
    assert_eq!(
        changed.library.cards[0].routes.target(&rule),
        Some("DIRECT")
    );
    let restored: Files =
        serde_json::from_slice(&fs::read(root.join("files.json")).unwrap()).unwrap();
    assert_eq!(
        restored.profiles.routes().unwrap().target(&rule),
        Some("DIRECT")
    );
    assert_eq!(fs::read_to_string(&file).unwrap(), yaml);
    assert!(
        op(change(None), true).library.cards[0]
            .routes
            .overrides
            .is_empty()
    );
    let route = |target: Option<&str>| Operation::Route {
        id: 1,
        process: "demo.exe".into(),
        target: target.map(String::from),
    };
    let s = op(route(Some("DIRECT")), true);
    assert_eq!(s.library.cards[0].routes.apps["demo.exe"], "DIRECT");
    assert_eq!(s.phase, Phase::Running);
    fs::write(&file, "invalid").unwrap();
    assert_eq!(op(Operation::Update(1), false).phase, Phase::Running);
    fs::write(&file, yaml.replace("direct", "rule")).unwrap();
    let save = |text: String| Operation::SaveLocal {
        id: 1,
        original: file_hash(&yaml),
        text,
    };
    op(save("bad".into()), false);
    op(save(yaml.clone()), false);
    assert_eq!(
        fs::read_to_string(&file).unwrap(),
        yaml.replace("direct", "rule")
    );
    fs::write(&file, &yaml).unwrap();
    let edited = op(save(yaml.replace("direct", "rule")), true);
    assert_eq!(
        fs::read_to_string(&file).unwrap(),
        yaml.replace("direct", "rule")
    );
    assert_eq!(edited.mode.as_str(), "rule");
    assert_eq!(edited.library.cards[0].routes.apps["demo.exe"], "DIRECT");
    assert!(
        op(route(None), true).library.cards[0]
            .routes
            .apps
            .is_empty()
    );
    fs::write(&file, &yaml).unwrap();
    let s = op(Operation::Select(2), true);
    assert!(s.library.cards[1].routes.apps.is_empty());
    assert_eq!(s.mode.as_str(), "rule");
    // A refresh can require global mode without supplying a selectable proxy.
    // Preserve the existing rule mode and saved configuration, then allow a valid retry.
    let saved = fs::read(root.join("files.json")).unwrap();
    let blocked = op(Operation::Update(2), false);
    assert_eq!(blocked.phase, Phase::Running);
    assert_eq!(blocked.mode.as_str(), "rule");
    assert_eq!(saved, fs::read(root.join("files.json")).unwrap());
    let error = blocked.library.result.unwrap().unwrap_err();
    assert!(error.contains(t().proxy.global_unavailable), "{error}");
    let s = op(Operation::Update(2), true);
    assert_eq!(s.phase, Phase::Running);
    assert_eq!(s.mode.as_str(), "global");
    let before = fs::read(root.join("files.json")).unwrap();
    let s = op(Operation::Update(2), false);
    assert_eq!(s.phase, Phase::Running);
    assert_eq!(before, fs::read(root.join("files.json")).unwrap());
    let s = op(
        Operation::Edit {
            interval: None,
            via: FetchVia::Auto,
            user_agent: None,
            timeout_secs: None,
            transform: None,
            id: 2,
            name: "工作".into(),
            source: None,
        },
        true,
    );
    assert_eq!(s.yaml, "工作");
    op(Operation::Update(1), true);
    let s = op(Operation::Remove(2), true);
    assert_eq!(
        s.library.result.as_ref().unwrap().as_deref().unwrap(),
        t().service.subscription_removed
    );
    assert_eq!(s.mode.as_str(), "direct");
    assert_eq!(fs::read_to_string(&file).unwrap(), yaml);
    // The card removed before it is kept, with its cache, until it can no longer be
    // undone; coming back it is the enabled configuration again.
    assert_eq!(fs::read_dir(root.join("profiles")).unwrap().count(), 2);
    let s = op(
        Operation::UndoRemove(s.library.removal_ticket.unwrap()),
        true,
    );
    assert_eq!(
        s.library.result.as_ref().unwrap().as_deref().unwrap(),
        t().service.subscription_undone
    );
    assert_eq!(s.library.cards.len(), 2);
    assert_eq!(s.yaml, "工作");
    let s = op(Operation::Remove(2), true);
    assert_eq!(
        s.library.result.as_ref().unwrap().as_deref().unwrap(),
        t().service.subscription_removed
    );
    assert_eq!(s.mode.as_str(), "direct");
    assert_eq!(s.library.removed.as_deref(), Some("工作"));
    // The next change to a card's content ends the undo and takes the file.
    let s = op(save(yaml.replace("direct", "rule")), true);
    assert_eq!(
        s.library.result.as_ref().unwrap().as_deref().unwrap(),
        t().service.subscription_saved
    );
    assert!(s.library.removed.is_none());
    assert_eq!(fs::read_dir(root.join("profiles")).unwrap().count(), 1);
    // Local-only service stops when the final card is removed.
    assert_eq!(s.network, crate::network::Mode::Local);
    let removed = op(Operation::Remove(1), true);
    assert_eq!(
        removed.library.result.as_ref().unwrap().as_deref().unwrap(),
        t().service.subscription_removed
    );
    assert_eq!(removed.phase, Phase::Idle);
    assert!(removed.library.cards.is_empty());
    assert_eq!(
        fs::read_to_string(&file).unwrap(),
        yaml.replace("direct", "rule")
    );
    svc.send(Message::Quit).unwrap();
    wait.recv_timeout(Duration::from_secs(5)).unwrap();
}

#[test]
fn reorder_moves_and_pins_profiles() {
    let mut catalog = Catalog {
        default_user_agent: None,
        items: [1u64, 2, 3]
            .into_iter()
            .map(|id| Profile {
                draft: None,
                missing_targets: Vec::new(),
                via: FetchVia::Auto,
                user_agent: None,
                timeout_secs: None,
                choices: Default::default(),
                interval: None,
                attempted: 0,
                routes: Routes::default(),
                id,
                name: format!("p{id}"),
                source: Source::Remote(format!("https://example.com/{id}.yaml")),
                path: PathBuf::from(format!("/tmp/p{id}.yaml")),
                updated: 1,
                nodes: Some(1),
                usage: None,
                provider: ProviderLinks::default(),
            })
            .collect(),
        active: Some(2),
        superseded: Vec::new(),
        removed: None,
        batch: None,
        copy_warning: false,
    };
    let dir = tempfile::tempdir().unwrap();
    let exe = PathBuf::from("/nonexistent");
    catalog = catalog
        .apply(Operation::Reorder { id: 3, to: 0 }, dir.path(), &exe)
        .unwrap();
    let ids: Vec<u64> = catalog.items.iter().map(|p| p.id).collect();
    assert_eq!(ids, vec![3, 1, 2]);
    assert_eq!(catalog.active, Some(2));

    catalog = catalog
        .apply(Operation::Reorder { id: 3, to: 99 }, dir.path(), &exe)
        .unwrap();
    let ids: Vec<u64> = catalog.items.iter().map(|p| p.id).collect();
    assert_eq!(ids, vec![1, 2, 3]);
}

/// Cards whose cache copies live where the app writes them, as after an import.
fn managed_catalog(ids: &[u64], dir: &Path, active: Option<u64>) -> Catalog {
    let cache = dir.join("profiles");
    fs::create_dir_all(&cache).unwrap();
    Catalog {
        items: ids
            .iter()
            .map(|id| {
                let path = cache.join(format!("profile-{id}.yaml"));
                fs::write(&path, format!("rules: ['MATCH,DIRECT'] # {id}\n")).unwrap();
                Profile {
                    draft: None,
                    missing_targets: Vec::new(),
                    via: FetchVia::Auto,
                    user_agent: None,
                    timeout_secs: None,
                    choices: Default::default(),
                    interval: None,
                    attempted: 0,
                    routes: Routes::default(),
                    id: *id,
                    name: format!("p{id}"),
                    source: Source::Local(path.clone()),
                    path,
                    updated: 1,
                    nodes: Some(1),
                    usage: None,
                    provider: ProviderLinks::default(),
                }
            })
            .collect(),
        active,
        ..Default::default()
    }
}

#[test]
fn a_removal_is_undoable_until_other_content_replaces_it() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let exe = PathBuf::from("/nonexistent");
    let cache = |id: u64| root.join("profiles").join(format!("profile-{id}.yaml"));
    let apply = |catalog: Catalog, op| catalog.apply(op, root, &exe).unwrap();
    let catalog = managed_catalog(&[1, 2], root, Some(1));
    let catalog = apply(catalog, Operation::Remove(1));
    // The enabled configuration fell back to the first card left; the cache stays.
    assert_eq!(catalog.active, Some(2));
    assert_eq!(catalog.cards().len(), 1);
    let kept = catalog.removed_card().unwrap();
    assert!(kept.was_active());
    assert_eq!(kept.fallback(), Some(2));
    assert_eq!(kept.name(), "p1");
    assert!(cache(1).is_file());
    // The kept card is part of the saved catalog, so the undo outlives a restart.
    let catalog =
        serde_json::from_slice::<Catalog>(&serde_json::to_vec(&catalog).unwrap()).unwrap();
    assert_eq!(catalog.removed_card().map(|k| k.name()), Some("p1"));
    // Cleanup of the catalog that removed the card must keep the kept copy.
    let files = Files {
        profiles: catalog.clone(),
        ..Default::default()
    };
    managed_catalog(&[1, 2], root, Some(1)).cleanup(&files, root);
    assert!(cache(1).is_file());
    let catalog = catalog.undo_remove(true).unwrap();
    let ids: Vec<u64> = catalog.items.iter().map(|p| p.id).collect();
    assert_eq!(ids, vec![1, 2]);
    assert_eq!(catalog.active, Some(1));
    assert!(catalog.removed_card().is_none());
    // With another card enabled in the meantime the card returns unused.
    let mut catalog = managed_catalog(&[1, 2, 3], root, Some(1));
    catalog = apply(catalog, Operation::Remove(1));
    assert_eq!(catalog.removed_card().unwrap().fallback(), Some(2));
    catalog.active = Some(3);
    let reclaim = catalog.active_id() == catalog.removed_card().unwrap().fallback();
    let catalog = catalog.undo_remove(reclaim).unwrap();
    assert_eq!(catalog.active, Some(3));
    assert!(catalog.items.iter().any(|p| p.id == 1));
    assert!(catalog.undo_remove(true).err().is_some());
}

#[test]
fn only_content_ends_an_undo_window_and_the_files_go_once_it_is_saved() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let exe = PathBuf::from("/nonexistent");
    let cache = |id: u64| root.join("profiles").join(format!("profile-{id}.yaml"));
    let catalog = managed_catalog(&[1, 2], root, Some(2));
    let catalog = catalog.apply(Operation::Remove(1), root, &exe).unwrap();
    // A card that was not enabled comes back unused.
    assert!(!catalog.removed_card().unwrap().was_active());
    // Changes that touch no content leave the window open.
    let catalog = catalog
        .apply(Operation::Reorder { id: 2, to: 0 }, root, &exe)
        .unwrap();
    assert!(catalog.removed_card().is_some());
    assert!(cache(1).is_file());
    // A second replacement of the kept card keeps the first one's files until the
    // change is saved; a refused change must leave it undoable.
    fs::create_dir_all(root.join("history/1")).unwrap();
    fs::write(root.join("history/1/index.json"), "{}").unwrap();
    let mut catalog = catalog.apply(Operation::Remove(2), root, &exe).unwrap();
    assert_eq!(catalog.removed_card().map(|k| k.name()), Some("p2"));
    assert!(cache(1).is_file());
    catalog.purge_removed(root);
    assert!(!cache(1).exists());
    assert!(!root.join("history/1").exists());
    assert!(cache(2).is_file());
    // Content added by a restore ends the window the same way.
    let restored = || Exported {
        name: "restored".into(),
        link: None,
        interval: None,
        via: FetchVia::Auto,
        user_agent: None,
        timeout_secs: None,
        routes: Routes::default(),
        choices: Default::default(),
        active: false,
        config: "rules: ['MATCH,DIRECT']".into(),
    };
    let mut catalog = catalog
        .restore_with(vec![restored()], root, &exe, false)
        .unwrap();
    assert!(catalog.removed_card().is_none());
    assert!(cache(2).is_file());
    catalog.purge_removed(root);
    assert!(!cache(2).exists());
    assert_eq!(catalog.cards().len(), 1);
    // The list of the last run's window is what startup clears.
    let catalog = managed_catalog(&[3], root, Some(3));
    let catalog = catalog.apply(Operation::Remove(3), root, &exe).unwrap();
    let mut catalog =
        serde_json::from_slice::<Catalog>(&serde_json::to_vec(&catalog).unwrap()).unwrap();
    assert!(cache(3).is_file());
    catalog.discard_removed(root);
    assert!(catalog.removed_card().is_none());
    assert!(!cache(3).exists());
}

#[test]
fn a_user_file_removed_with_its_card_is_never_deleted() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let exe = PathBuf::from("/nonexistent");
    let mine = root.join("mine.yaml");
    fs::write(&mine, "rules: ['MATCH,DIRECT']\n").unwrap();
    let mut catalog = managed_catalog(&[1], root, Some(1));
    catalog.items[0].path = mine.clone();
    let catalog = catalog.apply(Operation::Remove(1), root, &exe).unwrap();
    let mut catalog = catalog;
    catalog.discard_removed(root);
    assert!(catalog.removed_card().is_none());
    assert!(mine.is_file());
}

#[test]
fn replaced_versions_are_kept_beside_the_card_and_read_back_by_hash() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let cache = root.join("profiles/profile-1.yaml");
    let catalog = managed_catalog(&[1], root, Some(1));
    let first = read_snapshot(&cache).unwrap();
    // The content a change is about to replace is recorded once it differs.
    catalog.archive(root, 1, &file_hash(&first), "edit");
    assert!(catalog.history(root, 1).is_empty());
    assert!(catalog.history(root, 9).is_empty());
    // The record is written before the replacement, so it holds the earlier content.
    catalog.archive(root, 1, &"0".repeat(64), "update");
    fs::write(&cache, "mode: rule\nrules: ['MATCH,PROXY']\n").unwrap();
    let history = catalog.history(root, 1);
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].kind, "update");
    assert_eq!(history[0].nodes, Some(1));
    assert!(history[0].saved > 0);
    assert_eq!(
        Catalog::version_text(root, 1, &history[0].id).unwrap(),
        first
    );
    // Unknown and tampered versions are refused rather than restored.
    assert!(Catalog::version_text(root, 1, &"0".repeat(64)).is_err());
    assert!(Catalog::version_text(root, 1, "not-a-hash").is_err());
    // Only the newest versions stay; the files of the older ones go with them.
    // The newest is what the last step was about to replace.
    for i in 0..(HISTORY_KEPT + 3) {
        catalog.archive(root, 1, "x", "edit");
        fs::write(&cache, format!("rules: ['MATCH,DIRECT'] # {i}\n")).unwrap();
    }
    let history = catalog.history(root, 1);
    assert_eq!(history.len(), HISTORY_KEPT);
    assert!(history.iter().all(|v| v.kind == "edit"));
    assert_eq!(
        fs::read_dir(root.join("history/1")).unwrap().count(),
        HISTORY_KEPT + 1
    );
    assert_eq!(
        Catalog::version_text(root, 1, &history[0].id).unwrap(),
        format!("rules: ['MATCH,DIRECT'] # {}\n", HISTORY_KEPT + 1)
    );
    assert_eq!(
        Catalog::version_text(root, 1, &history[HISTORY_KEPT - 1].id).unwrap(),
        "rules: ['MATCH,DIRECT'] # 2\n"
    );
}

/// Exercise the same catalog commands used by both editors with a real
/// validator. Only generated content may change, never the selected file.
#[test]
#[ignore = "requires CLASHLITE_TEST_EXE pointing to a trusted local Concord"]
fn live_editor_transform_patch_reset_and_reorder_keep_the_source() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let exe = PathBuf::from(std::env::var_os("CLASHLITE_TEST_EXE").unwrap());
    crate::service::verify_core(&exe).unwrap();
    let raw = r#"proxies:
  - {name: HK 1, type: socks5, server: 127.0.0.1, port: 10100}
  - {name: HK expired, type: socks5, server: 127.0.0.1, port: 10101}
  - {name: US 1, type: socks5, server: 127.0.0.1, port: 10102}
proxy-groups:
  - {name: Pick, type: select, proxies: [HK 1, HK expired, US 1]}
rules: ["MATCH,Pick"]
"#;
    let file = root.join("qa.yaml");
    fs::write(&file, raw).unwrap();
    let catalog = Catalog::default()
        .apply(Operation::Import(Source::Local(file.clone())), root, &exe)
        .unwrap();
    let id = catalog.items[0].id;
    assert_eq!(catalog.items[0].nodes, Some(3));
    let edit = Operation::Edit {
        id,
        name: "filtered".into(),
        via: FetchVia::Auto,
        interval: None,
        source: None,
        timeout_secs: None,
        user_agent: None,
        transform: Some(crate::routing::NodeTransform {
            include: vec!["HK".into(), "US".into()],
            exclude: vec!["expired".into()],
            rename: vec![("HK".into(), "Hong Kong".into())],
        }),
    };
    let catalog = catalog.apply(edit, root, &exe).unwrap();
    assert_eq!(catalog.items[0].nodes, Some(2));
    let patch = |s: &str| Operation::Patch {
        id,
        patch: Some(s.into()),
    };
    let override_one = r#"proxies:
  - {name: local, type: socks5, server: 127.0.0.1, port: 10103}
proxy-groups: []
rules: ["MATCH,DIRECT"]
"#;
    let changed = catalog.apply(patch(override_one), root, &exe).unwrap();
    assert_eq!(changed.items[0].nodes, Some(1));
    assert!(
        changed
            .clone()
            .apply(patch("rules: ["), root, &exe)
            .is_err()
    );
    assert_eq!(changed.items[0].routes.patch.as_deref(), Some(override_one));
    let reset = changed
        .apply(Operation::Patch { id, patch: None }, root, &exe)
        .unwrap();
    assert_eq!(reset.items[0].nodes, Some(2));
    let ordered = reset
        .apply(
            Operation::SaveLocalCopy {
                id,
                name: "copy".into(),
            },
            root,
            &exe,
        )
        .unwrap();
    let copy = ordered.items[1].id;
    let active = ordered.active_id();
    let reordered = ordered
        .apply(Operation::Reorder { id: copy, to: 0 }, root, &exe)
        .unwrap();
    assert_eq!(reordered.items[0].id, copy);
    assert_eq!(reordered.active_id(), active);
    assert_eq!(fs::read_to_string(&file).unwrap(), raw);
    assert_eq!(read_snapshot(&reordered.items[1].path).unwrap(), raw);
}

/// Restoring and copying versions, with the kernel that validates each one.
#[test]
#[ignore = "requires packaged Concord"]
fn live_history_restore_and_local_copies() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let exe = PathBuf::from(std::env::var_os("CLASHLITE_TEST_EXE").unwrap());
    crate::service::verify_core(&exe).unwrap();
    let first = "mode: rule\nrules: ['MATCH,DIRECT']\n";
    let second = "mode: rule\nrules: ['MATCH,REJECT']\n";
    let file = root.join("mine.yaml");
    fs::write(&file, first).unwrap();
    let catalog = Catalog::default()
        .apply(Operation::Import(Source::Local(file.clone())), root, &exe)
        .unwrap();
    let id = catalog.items[0].id;
    assert!(catalog.history(root, id).is_empty());
    // The content an update replaces is kept as a version.
    fs::write(&file, second).unwrap();
    let catalog = catalog.apply(Operation::Update(id), root, &exe).unwrap();
    let history = catalog.history(root, id);
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].kind, "update");
    let version = history[0].id.clone();
    // Restoring makes the version the card's content and records what it replaced.
    let catalog = catalog
        .apply(
            Operation::RestoreVersion {
                id,
                version: version.clone(),
            },
            root,
            &exe,
        )
        .unwrap();
    assert_eq!(read_snapshot(&catalog.items[0].path).unwrap(), first);
    let history = catalog.history(root, id);
    assert_eq!(history.len(), 2);
    assert_eq!(history[0].kind, "restore");
    assert_eq!(
        Catalog::version_text(root, id, &history[0].id).unwrap(),
        second
    );
    assert_eq!(Catalog::version_text(root, id, &version).unwrap(), first);
    // A kept version becomes a card of its own, not the enabled one.
    let catalog = catalog
        .apply(
            Operation::SaveVersionAs {
                id,
                version: history[0].id.clone(),
                name: "copy".into(),
            },
            root,
            &exe,
        )
        .unwrap();
    let copy = catalog.items.iter().find(|p| p.name == "copy").unwrap();
    assert_eq!(read_snapshot(&copy.path).unwrap(), second);
    assert!(!copy.interval.is_some() && catalog.active == Some(id));
    // The same for the current content and for text that is not saved anywhere.
    let catalog = catalog
        .apply(
            Operation::SaveLocalCopy {
                id,
                name: "local".into(),
            },
            root,
            &exe,
        )
        .unwrap();
    let local = catalog.items.iter().find(|p| p.name == "local").unwrap();
    assert!(matches!(local.source, Source::Local(_)) && local.interval.is_none());
    assert_eq!(read_snapshot(&local.path).unwrap(), first);
    let catalog = catalog
        .apply(
            Operation::SaveDraftAs {
                id,
                text: "mode: global\n".into(),
                name: "draft".into(),
            },
            root,
            &exe,
        )
        .unwrap();
    assert!(catalog.items.iter().any(|p| p.name == "draft"));
    assert_eq!(catalog.cards().len(), 4);
    assert_eq!(catalog.active, Some(id));
    // A version that cannot be read never replaces the current content.
    for name in ["not-a-hash".to_owned(), "0".repeat(64)] {
        assert!(
            catalog
                .clone()
                .apply(Operation::RestoreVersion { id, version: name }, root, &exe)
                .is_err()
        );
    }
    assert_eq!(read_snapshot(&catalog.items[0].path).unwrap(), first);
    // A copy with no usable name is refused before anything is written.
    assert!(
        catalog
            .clone()
            .apply(
                Operation::SaveLocalCopy {
                    id,
                    name: "  ".into()
                },
                root,
                &exe
            )
            .is_err()
    );
    assert_eq!(catalog.cards().len(), 4);
}

#[test]
fn merge_refuses_missing_sources_and_reserves_group_names() {
    let label = t().subscription.links_auto;
    let a = format!("proxies:\n  - name: '{label}'\n    type: direct\n");
    for bad in [
        "not: [",
        "proxies: []",
        "proxy-providers: {}",
        "proxies: [{}]",
    ] {
        assert!(merge_profiles(&[("A", &a), ("B", bad)]).is_err());
    }
    let b = "base: &node {name: ' Node ', type: direct}\nproxies: [{<<: *node}]";
    let merged = merge_profiles(&[("A", &a), ("B", b)]).unwrap();
    let doc: serde_yaml::Value = serde_yaml::from_str(&merged).unwrap();
    assert_eq!(
        doc["proxies"][0]["name"].as_str().unwrap(),
        format!("{label} [A]")
    );
    assert_eq!(doc["proxies"][1]["name"], "Node");
    assert_eq!(doc["proxy-groups"][0]["proxies"][2], "Node");
}

#[test]
fn merge_preserves_explicit_suffixes_and_numbers_collisions() {
    let first = "proxies: [{name: X}, {name: 'X [B] #2'}]";
    let next = "proxies: [{name: X}]";
    let result = merge_profiles(&[("A", first), ("B", next), ("B", next), ("B", next)]).unwrap();
    let doc: serde_yaml::Value = serde_yaml::from_str(&result).unwrap();
    let names: Vec<_> = doc["proxies"]
        .as_sequence()
        .unwrap()
        .iter()
        .map(|p| p["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["X", "X [B] #2", "X [B]", "X [B] #3", "X [B] #4"]);
    for group in doc["proxy-groups"].as_sequence().unwrap() {
        let members = group["proxies"].as_sequence().unwrap();
        assert!(
            names
                .iter()
                .all(|name| members.iter().any(|m| m.as_str() == Some(*name)))
        );
    }
}

#[test]
fn merge_profiles_deduplicates_proxy_names() {
    let a = "proxies:\n  - {name: HK-1, type: ss, server: 1.1.1.1, port: 443, cipher: aes-128-gcm, password: a}\n  - {name: JP-1, type: ss, server: 1.1.1.2, port: 443, cipher: aes-128-gcm, password: a}\n";
    let b = "proxies:\n  - {name: HK-1, type: ss, server: 2.2.2.2, port: 443, cipher: aes-128-gcm, password: b}\n";
    let merged = merge_profiles(&[("Alpha", a), ("Beta", b)]).unwrap();
    let doc: serde_yaml::Value = serde_yaml::from_str(&merged).unwrap();
    let names: Vec<&str> = doc["proxies"]
        .as_sequence()
        .unwrap()
        .iter()
        .map(|p| p["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, vec!["HK-1", "JP-1", "HK-1 [Beta]"]);
    assert_eq!(doc["proxy-groups"].as_sequence().unwrap().len(), 2);
    assert_eq!(doc["rules"].as_sequence().unwrap().len(), 1);
}

fn batch_profile(id: u64, source: Source, cached: &Path) -> Profile {
    Profile {
        draft: None,
        missing_targets: Vec::new(),
        choices: Default::default(),
        interval: Some(30),
        via: FetchVia::Auto,
        user_agent: None,
        timeout_secs: None,
        attempted: 0,
        routes: Routes::default(),
        id,
        name: format!("p{id}"),
        source,
        path: cached.to_path_buf(),
        updated: 1,
        nodes: Some(1),
        usage: None,
        provider: ProviderLinks::default(),
    }
}

#[test]
fn check_target_keeps_drafts_and_routing_on_their_own_card() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("stored.yaml");
    let missing = dir.path().join("gone.yaml");
    fs::write(&path, "mode: rule").unwrap();
    let mut primary = batch_profile(1, Source::Local(path.clone()), &path);
    let mut other = batch_profile(2, Source::Local(missing.clone()), &missing);
    primary
        .routes
        .sites
        .insert("qa.test".into(), "DIRECT".into());
    other.routes.sites.insert("qa.test".into(), "REJECT".into());
    let library = Catalog {
        items: vec![primary, other],
        active: Some(1),
        ..Default::default()
    };
    let (stored, routes) = library.check_target(Some(1), None).unwrap();
    assert_eq!(stored, "mode: rule");
    assert_eq!(routes.sites["qa.test"], "DIRECT");
    assert!(library.check_target(Some(2), None).is_none());
    let (draft, routes) = library
        .check_target(Some(2), Some("mode: global".into()))
        .unwrap();
    assert_eq!(draft, "mode: global");
    assert_eq!(routes.sites["qa.test"], "REJECT");
    assert!(
        library
            .check_target(Some(3), Some("mode: rule".into()))
            .is_none()
    );
    assert!(library.check_target(None, None).is_none());
    assert_eq!(
        library
            .check_target(None, Some("mode: rule".into()))
            .unwrap()
            .1
            .sites["qa.test"],
        "DIRECT"
    );
}

#[test]
fn batch_summary_lists_each_outcome_and_leaves_out_empty_parts() {
    let s = &t().subscription;
    let full = Batch {
        updated: vec![1, 2],
        unchanged: vec![3],
        failed: vec![(4, "x".into())],
        cancelled: vec![5],
    };
    let parts = [
        s.batch_updated("2"),
        s.batch_unchanged("1"),
        s.batch_failed("1"),
        s.batch_cancelled("1"),
    ];
    assert_eq!(full.summary(), parts.join(s.batch_separator));
    assert!(!full.nothing_done());
    // Only failures: nothing claims a save.
    let failed = Batch {
        failed: vec![(4, "x".into())],
        ..Default::default()
    };
    assert!(failed.nothing_done());
    assert_eq!(failed.summary(), s.batch_failed("1"));
    assert_eq!(Batch::default().summary(), s.batch_nothing);
}

#[test]
fn batch_stopped_before_start_downloads_nothing_and_keeps_every_profile() {
    let dir = tempfile::tempdir().unwrap();
    let exe = PathBuf::from("/nonexistent");
    let cached = dir.path().join("cached.yaml");
    fs::write(&cached, "mode: rule\nrules: ['MATCH,DIRECT']\n").unwrap();
    let catalog = Catalog {
        default_user_agent: None,
        items: vec![
            batch_profile(
                1,
                Source::Remote("https://example.invalid/a.yaml".to_owned()),
                &cached,
            ),
            batch_profile(2, Source::Local(cached.clone()), &cached),
        ],
        active: Some(1),
        superseded: Vec::new(),
        removed: None,
        batch: None,
        copy_warning: false,
    };
    let stop = AtomicBool::new(true);
    // Update all covers remote profiles only.
    let mut next = catalog
        .clone()
        .apply_via_cancellable(Operation::UpdateAll, dir.path(), &exe, None, Some(&stop))
        .unwrap();
    assert_eq!(next.take_batch().unwrap().cancelled, vec![1]);
    // An explicit list also reports the local profile it has nothing to fetch.
    let mut next = catalog
        .apply_via_cancellable(
            Operation::UpdateMany(vec![1, 2]),
            dir.path(),
            &exe,
            None,
            Some(&stop),
        )
        .unwrap();
    let batch = next.take_batch().unwrap();
    assert_eq!(batch.cancelled, vec![1, 2]);
    assert!(batch.updated.is_empty() && batch.failed.is_empty());
    assert_eq!(next.items.len(), 2);
    assert_eq!(next.active, Some(1));
    // Nothing was fetched, so the data directory still holds only the fixture.
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[test]
fn batch_keeps_a_failed_profile_and_its_reason_without_losing_the_catalog() {
    let dir = tempfile::tempdir().unwrap();
    let exe = PathBuf::from("/nonexistent");
    let cached = dir.path().join("cached.yaml");
    fs::write(&cached, "mode: rule\nrules: ['MATCH,DIRECT']\n").unwrap();
    let catalog = Catalog {
        default_user_agent: None,
        items: vec![
            // Loopback port 1 refuses the connection at once; no network is used.
            batch_profile(
                7,
                Source::Remote("http://127.0.0.1:1/sub".to_owned()),
                &cached,
            ),
            batch_profile(
                8,
                Source::Remote("https://example.invalid/b.yaml".to_owned()),
                &cached,
            ),
        ],
        active: Some(7),
        superseded: Vec::new(),
        removed: None,
        batch: None,
        copy_warning: false,
    };
    let stop = AtomicBool::new(false);
    let mut next = catalog
        .clone()
        .apply_via_cancellable(
            Operation::UpdateMany(vec![7]),
            dir.path(),
            &exe,
            None,
            Some(&stop),
        )
        .unwrap();
    let batch = next.take_batch().unwrap();
    assert_eq!(batch.failed.len(), 1);
    assert_eq!(batch.failed[0].0, 7);
    assert!(!batch.failed[0].1.is_empty());
    assert!(batch.nothing_done());
    let ids: Vec<u64> = next.items.iter().map(|p| p.id).collect();
    assert_eq!(ids, vec![7, 8]);
    assert_eq!(next.active, Some(7));
}

#[test]
fn update_many_without_remote_profiles_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let exe = PathBuf::from("/nonexistent");
    let cached = dir.path().join("cached.yaml");
    fs::write(&cached, "mode: rule\nrules: ['MATCH,DIRECT']\n").unwrap();
    let local_only = Catalog {
        default_user_agent: None,
        items: vec![batch_profile(3, Source::Local(cached.clone()), &cached)],
        active: Some(3),
        superseded: Vec::new(),
        removed: None,
        batch: None,
        copy_warning: false,
    };
    assert!(
        local_only
            .apply(Operation::UpdateAll, dir.path(), &exe)
            .is_err()
    );
    assert!(
        Catalog::default()
            .apply(Operation::UpdateMany(vec![42]), dir.path(), &exe)
            .is_err()
    );
}

#[test]
fn offload_filter_targets_heavy_operations_only() {
    assert!(should_offload_operation(&Operation::Update(1)));
    assert!(should_offload_operation(&Operation::RefreshSmart(1)));
    assert!(should_offload_operation(&Operation::Paste(String::new())));
    assert!(!should_offload_operation(&Operation::Select(1)));
    assert!(!should_offload_operation(&Operation::UpdateAll));
}

#[test]
fn worker_io_round_trips_catalog_and_errors() {
    let dir = tempfile::tempdir().unwrap();
    let exe = PathBuf::from("/nonexistent");
    let req = WorkerRequest {
        catalog: Catalog::default(),
        op: Operation::Update(999),
        folder: dir.path().to_path_buf(),
        exe,
        port: None,
    };
    let input = serde_json::to_vec(&req).unwrap();
    let mut output = Vec::new();
    run_worker_io(input.as_slice(), &mut output).unwrap();
    let resp: WorkerResponse = serde_json::from_slice(&output).unwrap();
    assert!(matches!(resp, WorkerResponse::Err(_)));
}
