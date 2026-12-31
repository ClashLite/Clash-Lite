//! Verify the actual controller results for the same text editor as Android.
use super::*;
use std::net::UdpSocket;

#[test]
#[ignore = "requires trusted CLASHLITE_TEST_EXE; two synthetic loopback resolvers"]
fn live_policy_exceptions_and_listener_fallback() {
    let root = tempfile::tempdir().unwrap();
    let occupied = free().unwrap();
    let occupied_port = occupied.local_addr().unwrap().port();
    let raw = "mixed-port: 1080\nrules: ['MATCH,REJECT']";
    for fake in [false, true] {
        let main = UdpSocket::bind((LOCAL, 0)).unwrap();
        let split = UdpSocket::bind((LOCAL, 0)).unwrap();
        let policy = format!("+.corp.test={}", split.local_addr().unwrap());
        let dns = crate::dns::Settings {
            custom: true,
            explicit_mode: true,
            fake_ip: fake,
            ..Default::default()
        }
        .edited(
            &main.local_addr().unwrap().to_string(),
            "",
            Some(&policy),
            Some("+.corp.test"),
        )
        .unwrap();
        let mut files = Files {
            exe: std::env::var_os("CLASHLITE_TEST_EXE").unwrap().into(),
            prefs: Preferences {
                mixed_port: std::num::NonZeroU16::new(occupied_port),
                fallback: false,
                sniffer: true,
                ..Default::default()
            },
            dns,
            ..Default::default()
        };
        assert!(
            matches!(Core::start_raw(&files, root.path(), None, raw), Err(e) if e == port_busy())
        );
        files.prefs.fallback = true;
        let core = Core::start_raw(&files, root.path(), None, raw).unwrap();
        assert_ne!(core.http_port.unwrap(), occupied_port);
        assert_eq!(core.uses_fake_ip, fake);
        let primary = answer_dns(main, 77);
        let specific = answer_dns(split, 88);
        let query = |name: &str| {
            let path = format!("/dns/query?name={name}&type=A");
            let data = core.controller.call("GET", &path, None).unwrap();
            data["Answer"][0]["data"].as_str().unwrap().to_owned()
        };
        for round in 0..3 {
            assert_eq!(query("office.corp.test"), "192.0.2.88");
            assert_eq!(query("default.probe.test"), "192.0.2.77");
            if round == 1 {
                core.controller
                    .call("POST", "/cache/dns/flush", None)
                    .unwrap();
                if fake {
                    core.controller
                        .call("POST", "/cache/fakeip/flush", None)
                        .unwrap();
                }
            }
        }
        assert_eq!(primary.join().unwrap(), 2);
        assert_eq!(specific.join().unwrap(), 2);
    }
}
