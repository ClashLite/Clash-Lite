use super::{convert, encode};
use crate::subscriptions::{Catalog, Operation, Source, shared_operation};
use serde_yaml::Value;
use std::{fs, path::Path};

const LOCAL: &str = "http://127.0.0.1:8080#Local [01] | HTTP";
const LAB: &str = "trojan://demo@127.0.0.1:443#Lab";
const NAME: &str = "trojan://demo@127.0.0.1:443#香港 [01] | A+B%20%2520"; // l10n: data
const ENCODED: &str = "trojan://demo@127.0.0.1:443#香港%20[01]%20%7C%20A+B%20%2520"; // l10n: data
const FULL: &str = "香港 [01] | A+B %20"; // l10n: data
const ANY: &str = "anytls://demo@127.0.0.1:443#Only";
const YAML: &str =
    "proxies:\n  - {name: Meta-01, type: anytls, server: 192.0.2.12, port: 443, password: test}";

fn samples() -> Vec<(&'static str, String, Vec<&'static str>)> {
    let mixed = format!("{LOCAL}\n{LAB}");
    vec![
        ("node-raw", NAME.into(), vec![FULL]),
        ("node-encoded", ENCODED.into(), vec![FULL]),
        (
            "http",
            "http://127.0.0.1:8080".into(),
            vec!["127.0.0.1:8080"],
        ),
        ("http-label", LOCAL.into(), vec!["Local [01] | HTTP"]),
        (
            "http-first",
            mixed.clone(),
            vec!["Local [01] | HTTP", "Lab"],
        ),
        (
            "http-last",
            format!("{LAB}\n{LOCAL}"),
            vec!["Lab", "Local [01] | HTTP"],
        ),
        (
            "group-b64",
            encode(mixed.as_bytes()),
            vec!["Local [01] | HTTP", "Lab"],
        ),
        ("node-b64", encode(NAME.as_bytes()), vec![FULL]),
        ("anytls-link", ANY.into(), vec!["Only"]),
        ("anytls-yaml", YAML.into(), vec!["Meta-01"]),
    ]
}

fn rejected() -> [(&'static str, &'static str); 3] {
    [
        ("url-user", "https://user@example.invalid/sub#Lab"),
        ("node-newline", "trojan://demo@127.0.0.1:443#Lab%0A01"),
        ("bad-port", "trojan://demo@lab.invalid:65536#A B"),
    ]
}

fn remote() -> [(&'static str, &'static str); 2] {
    [
        (
            "url-encoded",
            "https://example.invalid/sub?token=x#Lab%20Network",
        ),
        (
            "url-raw",
            "https://example.invalid/sub?token=x#Lab Network | 备注", // l10n: data
        ),
    ]
}

fn names(raw: &str) -> Vec<String> {
    let v: Value = serde_yaml::from_str(raw).unwrap();
    v["proxies"]
        .as_sequence()
        .unwrap()
        .iter()
        .map(|n| n["name"].as_str().unwrap().to_owned())
        .collect()
}

fn parse(raw: &str, dir: &Path) -> Option<String> {
    match shared_operation(&format!("text:{raw}"), dir).ok()? {
        Operation::Paste(body) => convert(&body).ok().flatten(),
        Operation::Import(Source::Local(path)) => fs::read_to_string(path).ok(),
        _ => None,
    }
}

#[test]
fn shared_fifteen_cases_keep_every_name_or_reject_invalid_input() {
    let dir = tempfile::tempdir().unwrap();
    let mut failed = vec![];
    for (label, raw) in remote() {
        if !matches!(shared_operation(&format!("text:{raw}"),dir.path()),Ok(Operation::Import(Source::Remote(u))) if u==raw)
        {
            failed.push(label);
        }
    }
    for (label, raw) in rejected() {
        if shared_operation(&format!("text:{raw}"), dir.path()).is_ok() {
            failed.push(label);
        }
    }
    for (label, raw, want) in samples() {
        if !parse(&raw, dir.path()).is_some_and(|yaml| names(&yaml) == want) {
            failed.push(label);
        }
    }
    assert!(failed.is_empty(), "mismatched cases: {failed:?}");
}

#[test]
fn broken_entries_never_leave_a_partial_import() {
    let dir = tempfile::tempdir().unwrap();
    for (index, broken) in [
        "unknown://demo@lab.invalid:1234#Name",
        "http://@lab.invalid:8080/sub#A B",
        "http://:8080",
        "http://lab.invalid",
        "http://lab.invalid:0",
        "http://lab.invalid:65536",
        "http://lab.invalid:8080/sub",
        "http://lab.invalid:8080/../",
        "http://lab.invalid:8080?token=x",
        "http://lab.invalid:8080#A%00B",
        "trojan://bad host:443#Lab",
        "trojan://demo@lab.invalid:0#A B",
        "trojan://demo@lab.invalid:65536#A B",
        "trojan://demo@lab.invalid:443#Bad%0AName",
        "anytls://demo@lab.invalid:443#Lab%0D",
        "ss://bad",
        "vmess://!?",
        "not a link",
    ]
    .iter()
    .enumerate()
    {
        for text in [format!("{LAB}\n{broken}"), format!("{broken}\n{LAB}")] {
            for content in [text.clone(), encode(text.as_bytes())] {
                assert!(
                    shared_operation(&format!("text:{content}"), dir.path()).is_err(),
                    "bad row {index}"
                );
            }
        }
    }
}

#[test]
fn http_endpoints_keep_explicit_ports_and_never_reclassify_feeds() {
    let dir = tempfile::tempdir().unwrap();
    for (url, port, host) in [
        ("http://127.0.0.1:80", 80, "127.0.0.1"),
        ("http://[::1]:8080/#LAN", 8080, "::1"),
        (
            "HTTP://user:p%2Bass@lab.invalid:65535/#A+B",
            65535,
            "lab.invalid",
        ),
    ] {
        let yaml = parse(url, dir.path()).expect("proxy rather than subscription");
        let v: Value = serde_yaml::from_str(&yaml).unwrap();
        let node = &v["proxies"][0];
        assert_eq!(node["port"], port);
        assert_eq!(node["type"], "http");
        assert_eq!(node["server"], host);
        if port == 65535 {
            assert_eq!(node["username"], "user");
            assert_eq!(node["password"], "p+ass");
            assert_eq!(node["name"], "A+B");
        }
    }
    for url in [
        "https://lab.invalid:8080#Lab",
        "http://lab.invalid:8080/sub",
        "http://lab.invalid:8080/?token=x",
    ] {
        assert!(matches!(
            shared_operation(&format!("text:{url}"), dir.path()),
            Ok(Operation::Import(Source::Remote(_)))
        ));
    }
}

#[test]
#[ignore = "requires the pinned local Concord and Geo assets"]
fn live_import_all_fifteen() {
    let exe = std::path::PathBuf::from(std::env::var_os("CLASHLITE_TEST_EXE").unwrap());
    let dir = tempfile::tempdir().unwrap();
    for (case, raw, expected) in samples() {
        for as_file in [false, true] {
            let input = if as_file {
                let path = dir.path().join(if case == "anytls-yaml" {
                    "test.yaml"
                } else {
                    "test.txt"
                });
                fs::write(&path, &raw).unwrap();
                format!("file:{}", path.display())
            } else {
                format!("text:{raw}")
            };
            let op = shared_operation(&input, dir.path()).expect(case);
            assert!(
                matches!(
                    op,
                    Operation::Paste(_) | Operation::Import(Source::Local(_))
                ),
                "{case} must stay offline"
            );
            let cat = Catalog::default().apply(op, dir.path(), &exe).expect(case);
            assert_eq!(cat.cards()[0].nodes, Some(expected.len()), "{case}");
            assert_eq!(
                names(&fs::read_to_string(cat.current()).unwrap()),
                expected,
                "{case}"
            );
        }
        println!("verified {case} via text and file");
    }
    for (case, raw) in remote() {
        assert!(
            matches!(shared_operation(&format!("text:{raw}"),dir.path()),Ok(Operation::Import(Source::Remote(link))) if link==raw)
        );
        println!("verified {case} offline");
    }
    for (case, raw) in rejected() {
        assert!(shared_operation(&format!("text:{raw}"), dir.path()).is_err());
        println!("rejected {case}");
    }
}

#[test]
#[ignore = "requires the pinned local Concord, Geo assets and curl"]
fn live_share_feed_keeps_last_good_snapshot() {
    use crate::{i18n::t, subscriptions::import_text};
    use std::{
        io::{BufRead, BufReader, Write},
        net::TcpListener,
    };
    let exe = std::path::PathBuf::from(std::env::var_os("CLASHLITE_TEST_EXE").unwrap());
    let dir = tempfile::tempdir().unwrap();
    let addr = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}/feed?token=x%2By", addr.local_addr().unwrap());
    let link = format!("{base}#Lab Network | 备注");
    let valid = format!("{LOCAL}\n{LAB}");
    let invalid = format!("{LAB}\nhttp://127.0.0.1:65536#Bad\n{ANY}");
    let replies = [
        valid,
        invalid.clone(),
        encode(invalid.as_bytes()),
        encode(format!("{ANY}\n{LAB}\n{LOCAL}").as_bytes()),
    ];
    let peer = std::thread::spawn(move || {
        for body in replies {
            let (mut stream, _) = addr.accept().unwrap();
            let mut request = BufReader::new(&stream).lines();
            let line = request.next().unwrap().unwrap();
            assert_eq!(line.split_whitespace().nth(1), Some("/feed?token=x%2By"));
            for header in request {
                let header = header.unwrap();
                if header.is_empty() {
                    break;
                }
                assert!(!header.contains("Lab Network"));
            }
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
        }
    });
    let catalog = Catalog::default()
        .apply(import_text(&link).unwrap(), dir.path(), &exe)
        .unwrap();
    let id = catalog.cards()[0].id;
    let original = fs::read_to_string(catalog.current()).unwrap();
    assert_eq!(catalog.link(id).as_deref(), Some(link.as_str()));
    assert_eq!(names(&original), ["Local [01] | HTTP", "Lab"]);
    let other = import_text(&format!("{base}#Other")).unwrap();
    assert_eq!(
        catalog.clone().apply(other, dir.path(), &exe).err(),
        Some(t().subscription.duplicate)
    );
    assert_eq!(
        catalog
            .clone()
            .apply(Operation::Update(id), dir.path(), &exe)
            .err(),
        Some(t().subscription.invalid_share_list)
    );
    let mut catalog = catalog
        .apply(Operation::UpdateMany(vec![id]), dir.path(), &exe)
        .unwrap();
    let batch = catalog.take_batch().unwrap();
    assert_eq!(
        batch.failed,
        [(id, t().subscription.invalid_share_list.to_owned())]
    );
    assert!(batch.updated.is_empty() && batch.unchanged.is_empty());
    assert_eq!(catalog.cards()[0].nodes, Some(2));
    assert_eq!(fs::read_to_string(catalog.current()).unwrap(), original);
    let catalog = catalog
        .apply(Operation::Update(id), dir.path(), &exe)
        .unwrap();
    assert_eq!(catalog.link(id).as_deref(), Some(link.as_str()));
    assert_eq!(catalog.cards()[0].nodes, Some(3));
    assert_eq!(
        names(&fs::read_to_string(catalog.current()).unwrap()),
        ["Only", "Lab", "Local [01] | HTTP"]
    );
    peer.join().unwrap();
}

#[test]
fn wrapped_lists_same_line_and_name_collisions_keep_every_node() {
    use base64::{
        Engine,
        engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
    };
    let dir = tempfile::tempdir().unwrap();
    let raw = format!("\u{feff}# nodes\r\n{LOCAL}\t{NAME}  {ANY}\r{LAB}\n{LAB} 2\n{LAB}");
    let expected = ["Local [01] | HTTP", FULL, "Only", "Lab", "Lab 2", "Lab 3"];
    let wrapped = STANDARD.encode(&raw);
    let wrapped = wrapped
        .as_bytes()
        .chunks(13)
        .map(|x| std::str::from_utf8(x).unwrap())
        .collect::<Vec<_>>()
        .join("\r\n");
    for body in [&raw, &wrapped, &URL_SAFE_NO_PAD.encode(&raw)] {
        let yaml = parse(body, dir.path()).expect("all entries");
        assert_eq!(names(&yaml), expected);
        let v: Value = serde_yaml::from_str(&yaml).unwrap();
        let group = &v["proxy-groups"][1]["proxies"];
        assert_eq!(group.as_sequence().unwrap().len(), expected.len());
        for (index, want) in expected.iter().enumerate() {
            assert_eq!(group[index].as_str(), Some(*want));
            assert_eq!(
                v["proxy-groups"][0]["proxies"][index + 1].as_str(),
                Some(*want)
            );
        }
    }
    for name in [
        "DIRECT",
        "REJECT",
        crate::i18n::t().subscription.links_select,
        crate::i18n::t().subscription.links_auto,
    ] {
        let text = format!("http://127.0.0.1:80#{name}\n{LAB}");
        assert_eq!(
            names(&parse(&text, dir.path()).unwrap()),
            [format!("{name} 2"), "Lab".to_owned()]
        );
    }
}

#[test]
fn malformed_or_ambiguous_input_cannot_become_a_feed_or_a_partial_list() {
    use base64::{Engine, engine::general_purpose::STANDARD};
    let dir = tempfile::tempdir().unwrap();
    let mut broken = STANDARD.encode(format!("{LAB}\n{ANY}"));
    broken.insert(8, '=');
    for (index, body) in [
        broken,
        format!("{}===", encode(LAB.as_bytes())),
        format!("https://example.invalid/sub#Feed {LAB}"),
        format!("http://example.invalid/sub#Feed {ANY}"),
        format!("{LAB} unknown://127.0.0.1:80"),
        format!("{LOCAL}\nss://notvalid\n{LAB}"),
        format!("{LOCAL}\nanytls://demo@127.0.0.1:443#Bad\tName"),
        format!("{NAME}\ntrojan://demo@127.0.0.1:443#Bad%FF"),
        format!("{LAB}\nhttp://127.0.0.1:8080#Bad%7F"),
        format!("{LAB}\nhttp://127.0.0.1:8080#Bad%E2%80%A8Name"),
        format!("{ANY}\nhttp://@lab.invalid:80"),
        format!("{LAB}\nhttp://:pass@lab.invalid:8080"),
        format!("{LAB}\nhttp://user@lab.invalid:8080"),
        format!("{LAB}\nhttp://user:p@ss@lab.invalid:8080"),
        format!("{LAB}\nanytls://demo@127.0.0.1"),
        format!("{LAB}\ntrojan://demo@127.0.0.1:#Bad"),
    ]
    .into_iter()
    .enumerate()
    {
        assert!(
            shared_operation(&format!("text:{body}"), dir.path()).is_err(),
            "accepted malformed case {index}"
        );
    }
}

#[test]
fn large_duplicate_lists_keep_all_members_in_original_order() {
    let count = 1500;
    let raw = (1..=count)
        .map(|port| format!("http://127.0.0.1:{port}#A B"))
        .collect::<Vec<_>>()
        .join("\n");
    let yaml = convert(&raw).unwrap().unwrap();
    let doc: Value = serde_yaml::from_str(&yaml).unwrap();
    let proxies = doc["proxies"].as_sequence().unwrap();
    assert_eq!(proxies.len(), count);
    for (index, node) in proxies.iter().enumerate() {
        assert_eq!(node["port"], index + 1);
        assert_eq!(node["name"], doc["proxy-groups"][1]["proxies"][index]);
    }
    assert_eq!(proxies[count - 1]["name"], "A B 1500");
}
