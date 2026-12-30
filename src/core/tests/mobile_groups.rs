//! The mobile selector uses the same controller and persisted Choices as NSH.
//! Verify the leaf exit with real traffic, rather than trusting an HTTP 204.
use super::*;
use crate::proxy::{Choices, Group, Request, Snapshot};

#[test]
#[ignore = "requires CLASHLITE_TEST_EXE pointing to a trusted local Concord"]
fn live_automatic_groups_pin_restore_release() {
    fn group<'a>(view: &'a Snapshot, name: &str) -> &'a Group {
        view.groups.iter().find(|g| g.name == name).unwrap()
    }
    fn change(core: &mut Core, request: Request, saved: &mut Choices) -> Snapshot {
        let view = core
            .controller
            .apply(request.clone(), &mut core.mode)
            .unwrap();
        saved.record(request);
        view
    }
    fn check(core: &Core, view: &Snapshot, via: &str, host: &str) {
        let selected = group(view, "Proxy");
        assert_eq!(selected.now, via);
        let (_, node) = crate::proxy::resolve_exit(view, selected).unwrap();
        let want = match node.as_str() {
            "QA A" => 90,
            "QA B" => 91,
            _ => panic!("unexpected synthetic exit {node}"),
        };
        let mut req = vec![5, 1, 0, 3, host.len() as u8];
        req.extend_from_slice(host.as_bytes());
        req.extend_from_slice(&443u16.to_be_bytes());
        let (mut s, _) = socks_request(core, &req);
        s.write_all(&[1]).unwrap();
        let mut value = [0];
        s.read_exact(&mut value).unwrap();
        assert_eq!(value, [want], "{via}: {host}");
    }
    let root = tempfile::tempdir().unwrap();
    let files = Files {
        exe: std::env::var_os("CLASHLITE_TEST_EXE").unwrap().into(),
        ..Default::default()
    };
    let exits = [free().unwrap(), free().unwrap()];
    let port = |i: usize| exits[i].local_addr().unwrap().port();
    let config = format!(
        "mixed-port: {}\nmode: rule\nproxies:
 - {{name: QA A, type: socks5, server: 127.0.0.1, port: {}}}
 - {{name: QA B, type: socks5, server: 127.0.0.1, port: {}}}
proxy-groups:
 - {{name: Proxy, type: select, proxies: [自动选择, 故障转移, 均衡]}}
 - {{name: 自动选择, type: url-test, proxies: [QA A, QA B], url: 'http://check.test/', interval: 0, lazy: true}}
 - {{name: 故障转移, type: fallback, proxies: [QA A, QA B], url: 'http://check.test/', interval: 0, lazy: true}}
 - {{name: 均衡, type: load-balance, proxies: [QA A, QA B], url: 'http://check.test/', interval: 0, lazy: true}}
rules: ['MATCH,Proxy']",
        free().unwrap().local_addr().unwrap().port(), port(0), port(1)
    );
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };
    let failing = Arc::new(AtomicBool::new(false));
    let failure_seen = Arc::new(AtomicBool::new(false));
    let offline = Arc::clone(&failing);
    let observed = Arc::clone(&failure_seen);
    let (stop, stopped) = std::sync::mpsc::channel::<()>();
    let server = std::thread::spawn(move || {
        for e in &exits {
            e.set_nonblocking(true).unwrap();
        }
        let mut hits = Vec::new();
        while matches!(
            stopped.try_recv(),
            Err(std::sync::mpsc::TryRecvError::Empty)
        ) {
            for (i, e) in exits.iter().enumerate() {
                if let Ok((mut stream, _)) = e.accept() {
                    let host = marker_destination(&mut stream);
                    if host == "check.test" {
                        let mut request = [0; 2048];
                        if stream.read(&mut request).unwrap_or(0) > 0 {
                            if i == 1 && offline.load(Ordering::Acquire) {
                                observed.store(true, Ordering::Release);
                                // A failed health check is distinct from the saved selection.
                                continue;
                            }
                            let _ = stream
                                .write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n");
                        }
                    } else {
                        let mut ping = [0];
                        stream.read_exact(&mut ping).unwrap();
                        stream.write_all(&[90 + i as u8]).unwrap();
                        hits.push(host);
                    }
                }
            }
            sleep(Duration::from_millis(2));
        }
        hits
    });
    let start = || Core::start_raw(&files, root.path(), None, &config).unwrap();
    let mut saved = Choices::default();
    for (index, auto) in ["自动选择", "故障转移"].iter().copied().enumerate() {
        let mut core = start();
        let initial = change(
            &mut core,
            Request::Select("Proxy".into(), auto.into()),
            &mut saved,
        );
        assert!(group(&initial, auto).selectable());
        assert!(!group(&initial, auto).fixed);
        assert!(!group(&initial, "均衡").selectable());
        let pin = if group(&initial, auto).now == "QA A" {
            "QA B"
        } else {
            "QA A"
        };
        let fixed = change(
            &mut core,
            Request::Select(auto.into(), pin.into()),
            &mut saved,
        );
        assert!(group(&fixed, auto).fixed);
        assert_eq!(group(&fixed, auto).now, pin, "group {auto}");
        check(&core, &fixed, auto, &format!("fixed-{index}.test"));
        assert!(saved.record(Request::ToggleFavorite(pin.into())));
        drop(core);
        saved = serde_json::from_slice(&serde_json::to_vec(&saved).unwrap()).unwrap();
        assert!(saved.favorites.contains(pin));
        let mut core = start();
        saved.restore(&core.controller, core.mode).unwrap();
        let restored = change(&mut core, Request::Refresh, &mut saved);
        assert!(group(&restored, auto).fixed);
        assert_eq!(group(&restored, auto).now, pin);
        assert_eq!(restored.fixed_targets[auto], pin);
        check(&core, &restored, auto, &format!("restored-{index}.test"));
        let released = change(&mut core, Request::Unpin(auto.into()), &mut saved);
        assert!(!group(&released, auto).fixed);
        assert!(!released.fixed_targets.contains_key(auto));
        check(&core, &released, auto, &format!("released-{index}.test"));
        assert!(saved.record(Request::ToggleFavorite(pin.into())));
        drop(core);
        let mut core = start();
        saved.restore(&core.controller, core.mode).unwrap();
        let again = change(&mut core, Request::Refresh, &mut saved);
        assert!(!group(&again, auto).fixed);
        assert!(saved.favorites.is_empty());
        check(&core, &again, auto, &format!("final-{index}.test"));
    }
    failing.store(true, Ordering::Release);
    let mut core = start();
    let deadline = Instant::now() + Duration::from_secs(6);
    loop {
        let fresh = change(&mut core, Request::Refresh, &mut saved);
        if failure_seen.load(Ordering::Acquire) && fresh.nodes["QA B"].delay == Some(0) {
            break;
        }
        assert!(Instant::now() < deadline, "missing failed health check");
        sleep(Duration::from_millis(30));
    }
    let auto = "自动选择";
    change(
        &mut core,
        Request::Select("Proxy".into(), auto.into()),
        &mut saved,
    );
    let fallback = change(
        &mut core,
        Request::Select(auto.into(), "QA B".into()),
        &mut saved,
    );
    assert!(group(&fallback, auto).fixed);
    assert_eq!(group(&fallback, auto).now, "QA A");
    assert_eq!(fallback.fixed_targets[auto], "QA B");
    check(&core, &fallback, auto, "failed-health.test");
    drop(core);
    stop.send(()).unwrap();
    assert_eq!(server.join().unwrap().len(), 9);
}
