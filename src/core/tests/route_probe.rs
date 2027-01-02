//! Cross-check the static tester used by NSH and Compose against a real
//! rule-mode core. Only fixed loopback servers run; neither exit forwards.
use super::*;
use crate::routing::{
    Routes, Rule, RuleSet, export_custom_rules, match_rule, overlay_in, parse_custom_rules_batch,
};

fn expect_rules_request(stream: &TcpStream) {
    use std::io::{BufRead, BufReader};

    // Winsock may inherit nonblocking mode from the listening socket.
    // Accepting a connection does not mean its first frame has arrived.
    stream.set_nonblocking(false).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    let mut input = BufReader::new(stream.take(16 * 1024));
    let mut line = String::new();
    input.read_line(&mut line).unwrap();
    assert!(line.starts_with("GET /local "));
    loop {
        line.clear();
        assert_ne!(input.read_line(&mut line).unwrap(), 0, "incomplete request");
        if line == "\r\n" {
            break;
        }
    }
}

#[test]
fn rule_server_accepts_delayed_fragmented_headers() {
    let server = free().unwrap();
    server.set_nonblocking(true).unwrap();
    let mut client = TcpStream::connect(server.local_addr().unwrap()).unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    let (stream, _) = loop {
        match server.accept() {
            Ok(accepted) => break accepted,
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                assert!(
                    std::time::Instant::now() < deadline,
                    "loopback connect never arrived"
                );
                sleep(Duration::from_millis(1));
            }
            Err(error) => panic!("accept failed: {error}"),
        }
    };
    let sender = std::thread::spawn(move || {
        for part in ["GE", "T /local HTTP/1.1\r\n", "Host: localhost\r\n", "\r\n"] {
            sleep(Duration::from_millis(10));
            client.write_all(part.as_bytes()).unwrap();
        }
    });
    expect_rules_request(&stream);
    sender.join().unwrap();
}

#[test]
#[ignore = "requires CLASHLITE_TEST_EXE pointing to a trusted local Concord"]
fn live_batch_preview_and_merged_targets() {
    let hosts = [
        "api.site.test",
        "site.test",
        "static.test",
        "cdn.static.test",
        "otherstatic.test",
        "one.edge.test",
        "two.one.edge.test",
        "edge.test",
        "node42.part.test",
        "node.part.test",
        "pic0.media.test",
        "pic10.media.test",
        "selected.test",
        "x-block.test",
        "plain.test",
        "plus.test",
        "a.plus.test",
        "a.b.plus.test",
    ];
    let root = tempfile::tempdir().unwrap();
    let files = Files {
        exe: std::env::var_os("CLASHLITE_TEST_EXE").unwrap().into(),
        ..Default::default()
    };
    let exits = [free().unwrap(), free().unwrap()];
    let port = |i: usize| exits[i].local_addr().unwrap().port();
    let source = free().unwrap();
    let address = source.local_addr().unwrap();
    let mixed = free().unwrap().local_addr().unwrap().port();
    let mut config:Value=serde_yaml::from_str(&format!(
        "mixed-port: {mixed}\nmode: rule\nproxies:\n - {{name: Base, type: socks5, server: 127.0.0.1, port: {}}}\n - {{name: Match, type: socks5, server: 127.0.0.1, port: {}}}\nrules: ['DOMAIN-WILDCARD,+.plus.test,Match','MATCH,Base']",port(0),port(1)
    )).unwrap();
    let batch = "IP-CIDR,127.0.0.1/32,DIRECT\nDOMAIN-SUFFIX,static.test,Match\nDOMAIN-WILDCARD,*.edge.test,Match\nDOMAIN-WILDCARD,node*.part.test,Match\nDOMAIN-WILDCARD,pic?.media.test,Match\nDOMAIN-KEYWORD,block,Match\nRULE-SET,LocalSet,Match";
    let routes = Routes {
        sites: [
            ("site.test".to_string(), "Match".into()),
            ("api.site.test".into(), "Base".into()),
        ]
        .into(),
        custom: parse_custom_rules_batch(batch).unwrap(),
        rule_sets: vec![RuleSet {
            name: "LocalSet".into(),
            url: format!("http://{address}/local"),
            behavior: "classical".into(),
            format: "yaml".into(),
        }],
        ..Default::default()
    };
    assert_eq!(export_custom_rules(&routes.custom), batch);
    overlay_in(&mut config, &routes, root.path()).unwrap();
    let profile = [
        Rule {
            scope: String::new(),
            index: 1,
            category: 0,
            line: "DOMAIN-WILDCARD,+.plus.test,Match".into(),
        },
        Rule {
            scope: String::new(),
            index: 2,
            category: 0,
            line: "MATCH,Base".into(),
        },
    ];
    let server = std::thread::spawn(move || {
        source.set_nonblocking(true).unwrap();
        for e in &exits {
            e.set_nonblocking(true).unwrap();
        }
        let until = Instant::now() + Duration::from_secs(35);
        let mut requests = Vec::new();
        let mut fetched = false;
        while Instant::now() < until && requests.len() < hosts.len() {
            if let Ok((mut stream, _)) = source.accept() {
                expect_rules_request(&stream);
                let body = "payload:\n  - DOMAIN,selected.test\n";
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
                fetched = true;
            }
            for (i, exit) in exits.iter().enumerate() {
                if let Ok((socket, _)) = exit.accept() {
                    requests.push(marker_reply(socket, 90 + i as u8));
                }
            }
            sleep(Duration::from_millis(3));
        }
        assert!(fetched);
        assert_eq!(requests, hosts);
    });
    let core = Core::start_raw(
        &files,
        root.path(),
        None,
        &serde_yaml::to_string(&config).unwrap(),
    )
    .unwrap();
    let mut different = Vec::new();
    for host in hosts {
        let mut req = vec![5, 1, 0, 3, host.len() as u8];
        req.extend_from_slice(host.as_bytes());
        req.extend_from_slice(&443u16.to_be_bytes());
        let (mut socket, _) = socks_request(&core, &req);
        socket.write_all(&[1]).unwrap();
        let mut reply = [0];
        socket.read_exact(&mut reply).unwrap();
        let received = match reply[0] {
            90 => "Base",
            91 => "Match",
            _ => panic!("bad marker"),
        };
        let prediction = match_rule(host, &routes, &profile).unwrap();
        if host == "selected.test" {
            assert!(prediction.saw_dynamic);
            assert_eq!(received, "Match");
        } else if prediction.target != received {
            different.push((host, prediction.target, received));
        }
    }
    server.join().unwrap();
    assert!(different.is_empty(), "{different:?}");
}
