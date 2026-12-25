//! Network takeover, bypass, DNS and connection decisions. The service loop
//! keeps owning the session, core and status and publishes every result in
//! order; these helpers only decide, validate and spawn the connection
//! fetch, so the loop routes each message exactly once.
use super::CoreEpoch;
use crate::dns::Settings as DnsSettings;
use crate::network::Mode;
use std::sync::mpsc;

/// How a takeover request is routed before the main match: refused while a
/// proxy restore is pending, turned into a core start when no core runs, or
/// applied to the running session.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum NetworkRoute {
    RefuseRecovery,
    StartCore,
    Apply,
}

pub(super) fn network_route(has_core: bool, recovery_pending: bool, next: Mode) -> NetworkRoute {
    if has_core || next == Mode::Local {
        NetworkRoute::Apply
    } else if recovery_pending {
        NetworkRoute::RefuseRecovery
    } else {
        NetworkRoute::StartCore
    }
}

/// Whether a remembered takeover can be applied now. Without a core only
/// returning to `Local` applies immediately; anything else waits for the
/// start it triggered.
pub(super) fn applies_now(next: Mode, has_core: bool) -> bool {
    has_core || next == Mode::Local
}

/// A bypass list is valid only when joining and re-parsing it reproduces it
/// exactly, so entries carrying separators or duplicates are rejected before
/// they reach the session.
pub(super) fn bypass_is_valid(list: &[String]) -> bool {
    crate::network::parse_bypass(&list.join(",")).is_ok_and(|parsed| parsed == list)
}

/// Whether flushing must also clear the fake-IP cache: only the effective
/// custom DNS enables fake-IP.
pub(super) fn needs_fake_ip(settings: &DnsSettings) -> bool {
    settings.effective().is_some_and(|d| d.fake_ip)
}

/// Flushes the DNS cache through `call` and, when fake-IP is in use, the
/// fake-IP cache too. A failed DNS flush short-circuits like the controller
/// calls did inline.
pub(super) fn flush_dns(call: impl FnMut(&str) -> bool, needs_fake_ip: bool) -> bool {
    let mut call = call;
    call("/cache/dns/flush") && (!needs_fake_ip || call("/cache/fakeip/flush"))
}

/// The validation error to publish for a DNS change, or `None` when valid.
pub(super) fn dns_validation_error(settings: &DnsSettings) -> Option<String> {
    settings.validate().err().map(String::from)
}

/// Prepares a DNS change for saving by syncing its advanced preview.
pub(super) fn dns_change(mut settings: DnsSettings) -> DnsSettings {
    settings.sync_advanced();
    settings
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum FetchStart {
    NoCore,
    Busy,
    Started,
}

/// Starts the one connection fetch in flight against the current core epoch,
/// mirroring the catalog jobs: the loop keeps the slot and publishes the
/// reply, dropping it when the epoch has moved on.
pub(super) fn start_fetch<F>(
    token: u64,
    api: Option<&crate::proxy::Controller>,
    fetching: &mut Option<(CoreEpoch, mpsc::Receiver<crate::connections::Response>)>,
    epoch: CoreEpoch,
    fetch: F,
) -> FetchStart
where
    F: FnOnce(&crate::proxy::Controller) -> Result<Vec<crate::connections::Flow>, String>
        + Send
        + 'static,
{
    let Some(api) = api else {
        return FetchStart::NoCore;
    };
    if fetching.is_some() {
        return FetchStart::Busy;
    }
    let api = api.clone();
    let (tx, rx) = mpsc::channel();
    *fetching = Some((epoch, rx));
    std::thread::spawn(move || {
        let _ = tx.send((token, fetch(&api)));
    });
    FetchStart::Started
}

/// Closes one connection (or all of them) and reports a failure exactly
/// once. Without a core there is nothing to close and nothing to report.
pub(super) fn close_connections<F>(
    api: Option<&crate::proxy::Controller>,
    id: Option<&str>,
    close: F,
    flows: &impl Fn(crate::connections::Response),
) where
    F: Fn(&crate::proxy::Controller, Option<&str>) -> Result<(), String>,
{
    if let Some(api) = api
        && let Err(e) = close(api, id)
    {
        flows((0, Err(e)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn epoch(steps: u64) -> super::super::CoreEpoch {
        let mut epoch = super::super::CoreEpoch::default();
        for _ in 0..steps {
            epoch = epoch.next();
        }
        epoch
    }
    use std::{
        cell::RefCell,
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
            mpsc,
        },
        time::Duration,
    };

    fn dummy_api() -> crate::proxy::Controller {
        crate::proxy::Controller {
            address: "127.0.0.1:9".parse().unwrap(),
            secret: String::new(),
        }
    }

    #[test]
    fn network_route_refuses_recovery_and_starts_a_missing_core() {
        assert_eq!(
            network_route(false, true, Mode::System),
            NetworkRoute::RefuseRecovery
        );
        assert_eq!(
            network_route(false, true, Mode::Both),
            NetworkRoute::RefuseRecovery
        );
        assert_eq!(
            network_route(false, false, Mode::System),
            NetworkRoute::StartCore
        );
        assert_eq!(
            network_route(false, false, Mode::Tun),
            NetworkRoute::StartCore
        );
        // Local needs no core, and a running core applies directly; a pending
        // restore only blocks the start-core path above.
        assert_eq!(network_route(false, true, Mode::Local), NetworkRoute::Apply);
        assert_eq!(
            network_route(false, false, Mode::Local),
            NetworkRoute::Apply
        );
        assert_eq!(network_route(true, true, Mode::Both), NetworkRoute::Apply);
        assert_eq!(
            network_route(true, false, Mode::System),
            NetworkRoute::Apply
        );
    }

    #[test]
    fn applies_now_without_a_core_only_for_local() {
        for mode in [Mode::System, Mode::Tun, Mode::Both] {
            assert!(!applies_now(mode, false), "{mode:?} must wait for its core");
            assert!(applies_now(mode, true), "{mode:?} applies with a core");
        }
        assert!(applies_now(Mode::Local, false));
        assert!(applies_now(Mode::Local, true));
    }

    #[test]
    fn bypass_is_valid_only_when_the_list_round_trips() {
        let valid: Vec<Vec<String>> = vec![
            vec![],
            vec!["example.com".into()],
            vec!["*.example.com".into(), "10.0.0.0/8".into()],
            (0..64).map(|i| format!("host-{i}.invalid")).collect(),
        ];
        for list in &valid {
            assert!(bypass_is_valid(list), "expected valid: {list:?}");
        }
        let too_long = "a".repeat(254);
        let mut too_many: Vec<String> = (0..65).map(|i| format!("host-{i}.invalid")).collect();
        too_many.push(too_long.clone());
        let invalid: Vec<Vec<String>> = vec![
            vec!["a b".into()],
            vec!["a,b".into()],
            vec!["a;b".into()],
            vec!["a|b".into()],
            vec!["".into()],
            vec!["Example.com".into(), "example.com".into()],
            vec!["dup.invalid".into(), "dup.invalid".into()],
            vec![too_long],
            (0..65).map(|i| format!("host-{i}.invalid")).collect(),
        ];
        for list in &invalid {
            assert!(!bypass_is_valid(list), "expected invalid: {list:?}");
        }
        assert!(bypass_is_valid(&[]));
        assert!(!bypass_is_valid(&too_many));
    }

    #[test]
    fn needs_fake_ip_follows_the_effective_dns() {
        assert!(!needs_fake_ip(&DnsSettings::default()));
        assert!(!needs_fake_ip(&DnsSettings {
            fake_ip: true,
            ..Default::default()
        }));
        assert!(!needs_fake_ip(&DnsSettings {
            custom: true,
            ..Default::default()
        }));
        assert!(needs_fake_ip(&DnsSettings {
            custom: true,
            fake_ip: true,
            ..Default::default()
        }));
    }

    #[test]
    fn flush_dns_calls_in_order_and_short_circuits_on_failure() {
        let run = |dns_ok: bool, fake_ok: bool, needs_fake: bool| {
            let calls = RefCell::new(Vec::new());
            let flushed = flush_dns(
                |path| {
                    calls.borrow_mut().push(path.to_owned());
                    if path == "/cache/dns/flush" {
                        dns_ok
                    } else {
                        fake_ok
                    }
                },
                needs_fake,
            );
            (flushed, calls.into_inner())
        };
        let (flushed, calls) = run(true, true, false);
        assert!(flushed);
        assert_eq!(calls, ["/cache/dns/flush"]);

        let (flushed, calls) = run(true, true, true);
        assert!(flushed);
        assert_eq!(calls, ["/cache/dns/flush", "/cache/fakeip/flush"]);

        let (flushed, calls) = run(true, false, true);
        assert!(!flushed);
        assert_eq!(calls, ["/cache/dns/flush", "/cache/fakeip/flush"]);

        // A failed DNS flush never attempts the fake-IP flush.
        let (flushed, calls) = run(false, true, true);
        assert!(!flushed);
        assert_eq!(calls, ["/cache/dns/flush"]);

        let (flushed, calls) = run(false, false, false);
        assert!(!flushed);
        assert_eq!(calls, ["/cache/dns/flush"]);
    }

    #[test]
    fn dns_validation_error_accepts_valid_and_rejects_invalid_settings() {
        assert_eq!(dns_validation_error(&DnsSettings::default()), None);
        let valid = DnsSettings {
            custom: true,
            nameserver: vec!["192.0.2.1".into()],
            ..Default::default()
        };
        assert_eq!(dns_validation_error(&valid), None);
        // Repeating the check answers the same way.
        assert_eq!(dns_validation_error(&valid), dns_validation_error(&valid));

        for invalid in [
            DnsSettings {
                custom: true,
                ..Default::default()
            },
            DnsSettings {
                custom: true,
                nameserver: vec!["not valid".into()],
                ..Default::default()
            },
            DnsSettings {
                custom: true,
                nameserver: vec!["192.0.2.1".into()],
                policy: vec![("bad pattern".into(), vec!["192.0.2.1".into()])],
                ..Default::default()
            },
        ] {
            let error = dns_validation_error(&invalid).expect("invalid DNS must be rejected");
            assert!(!error.is_empty());
            assert_eq!(dns_validation_error(&invalid), Some(error));
        }
    }

    #[test]
    fn dns_change_syncs_the_advanced_preview_idempotently() {
        let plain = DnsSettings {
            custom: true,
            nameserver: vec!["192.0.2.1".into()],
            ..Default::default()
        };
        assert_eq!(dns_change(plain.clone()), plain);

        let settings = DnsSettings {
            custom: true,
            nameserver: vec!["192.0.2.1".into()],
            policy: vec![("+.example.com".into(), vec!["192.0.2.2".into()])],
            fake_ip: true,
            advanced: Some(serde_json::json!({
                "dns": {"nameserver": ["192.0.2.9"], "enhanced_mode": "redir-host"},
            })),
            ..Default::default()
        };
        let changed = dns_change(settings);
        let dns = &changed.advanced.as_ref().unwrap()["dns"];
        assert_eq!(dns["nameserver"], serde_json::json!(["192.0.2.1"]));
        assert_eq!(dns["enhanced_mode"], "fake-ip");
        assert_eq!(
            dns["policy"],
            serde_json::json!([{"pattern": "+.example.com", "servers": ["192.0.2.2"]}])
        );
        assert_eq!(
            dns["fake_ip_filter"].as_array().map(Vec::len),
            Some(crate::dns::FAKE_IP_FILTER.len())
        );
        assert_eq!(dns_change(changed.clone()), changed);
    }

    #[test]
    fn start_fetch_without_a_core_or_when_busy_never_spawns() {
        let called = Arc::new(AtomicBool::new(false));
        let fetch = {
            let called = Arc::clone(&called);
            move |_: &crate::proxy::Controller| {
                called.store(true, Ordering::SeqCst);
                Ok(Vec::new())
            }
        };
        let mut fetching = None;
        assert_eq!(
            start_fetch(1, None, &mut fetching, epoch(3), fetch),
            FetchStart::NoCore
        );
        assert!(fetching.is_none());
        assert!(!called.load(Ordering::SeqCst));

        let called = Arc::new(AtomicBool::new(false));
        let fetch = {
            let called = Arc::clone(&called);
            move |_: &crate::proxy::Controller| {
                called.store(true, Ordering::SeqCst);
                Ok(Vec::new())
            }
        };
        let api = dummy_api();
        let (tx, rx) = mpsc::channel();
        let mut fetching = Some((epoch(7), rx));
        assert_eq!(
            start_fetch(2, Some(&api), &mut fetching, epoch(9), fetch),
            FetchStart::Busy
        );
        // The in-flight slot is untouched: same epoch, no reply claimed.
        let (_, rx) = fetching.as_ref().unwrap();
        assert_eq!(fetching.as_ref().unwrap().0, epoch(7));
        assert!(matches!(rx.try_recv(), Err(mpsc::TryRecvError::Empty)));
        assert!(!called.load(Ordering::SeqCst));
        drop(tx);
    }

    #[test]
    fn start_fetch_replies_with_token_and_result_under_the_current_epoch() {
        let api = dummy_api();
        let mut fetching = None;
        let start = start_fetch(
            42,
            Some(&api),
            &mut fetching,
            epoch(3),
            |_: &crate::proxy::Controller| Ok(vec![crate::connections::Flow::default()]),
        );
        assert_eq!(start, FetchStart::Started);
        assert_eq!(fetching.as_ref().unwrap().0, epoch(3));

        // A second request while the first is in flight is turned away and
        // does not claim the slot.
        let again = start_fetch(
            43,
            Some(&api),
            &mut fetching,
            epoch(3),
            |_: &crate::proxy::Controller| Ok(Vec::new()),
        );
        assert_eq!(again, FetchStart::Busy);

        let (_, rx) = fetching.as_ref().unwrap();
        let (token, result) = rx
            .recv_timeout(Duration::from_secs(5))
            .expect("fetch reply");
        assert_eq!(token, 42);
        assert_eq!(result.unwrap().len(), 1);

        let mut fetching = None;
        assert_eq!(
            start_fetch(
                44,
                Some(&api),
                &mut fetching,
                epoch(4),
                |_: &crate::proxy::Controller| Err("synthetic".into()),
            ),
            FetchStart::Started
        );
        let (_, rx) = fetching.as_ref().unwrap();
        let (token, result) = rx
            .recv_timeout(Duration::from_secs(5))
            .expect("fetch reply");
        assert_eq!(token, 44);
        match result {
            Err(e) => assert_eq!(e, "synthetic"),
            Ok(_) => panic!("synthetic failure must be reported"),
        }
    }

    #[test]
    fn close_connections_reports_failures_once_and_passes_the_id_through() {
        let api = dummy_api();
        let (tx, rx) = mpsc::channel();
        let flows = |response: crate::connections::Response| {
            let _ = tx.send(response);
        };
        let seen: RefCell<Vec<Option<String>>> = RefCell::new(Vec::new());
        let record = |id: Option<&str>| seen.borrow_mut().push(id.map(str::to_owned));

        // No core: nothing is closed and nothing is reported.
        close_connections(
            None,
            Some("conn-1"),
            |_, _| {
                record(Some("called"));
                Ok(())
            },
            &flows,
        );
        assert!(seen.borrow().is_empty());
        assert!(rx.try_recv().is_err());

        // Success stays silent.
        close_connections(
            Some(&api),
            Some("conn-1"),
            |_, id| {
                record(id);
                Ok(())
            },
            &flows,
        );
        assert_eq!(seen.borrow().as_slice(), [Some("conn-1".to_string())]);
        assert!(matches!(rx.try_recv(), Err(mpsc::TryRecvError::Empty)));

        // Closing everything passes `None` through, still silently.
        close_connections(
            Some(&api),
            None,
            |_, id| {
                record(id);
                Ok(())
            },
            &flows,
        );
        assert_eq!(seen.borrow().as_slice(), [Some("conn-1".to_string()), None]);
        assert!(matches!(rx.try_recv(), Err(mpsc::TryRecvError::Empty)));

        // A failure is reported exactly once, tagged with token 0.
        close_connections(
            Some(&api),
            Some("conn-2"),
            |_, id| {
                record(id);
                Err("synthetic".into())
            },
            &flows,
        );
        let (token, result) = rx
            .recv_timeout(Duration::from_secs(5))
            .expect("close reply");
        assert_eq!(token, 0);
        match result {
            Err(e) => assert_eq!(e, "synthetic"),
            Ok(_) => panic!("synthetic failure must be reported"),
        }
        assert!(matches!(rx.try_recv(), Err(mpsc::TryRecvError::Empty)));
    }

    #[test]
    fn close_connections_rejects_an_empty_id_without_touching_the_core() {
        // The real close rejects an empty id before any controller call, so
        // this stays offline even with a dummy controller address.
        let api = dummy_api();
        let (tx, rx) = mpsc::channel();
        let flows = |response: crate::connections::Response| {
            let _ = tx.send(response);
        };
        close_connections(Some(&api), Some(""), crate::connections::close, &flows);
        let (token, result) = rx
            .recv_timeout(Duration::from_secs(5))
            .expect("close reply");
        assert_eq!(token, 0);
        match result {
            Err(error) => assert!(!error.is_empty()),
            Ok(_) => panic!("empty id must fail"),
        }
        assert!(matches!(rx.try_recv(), Err(mpsc::TryRecvError::Empty)));

        // Without a core the same empty id is not even attempted.
        close_connections(None, Some(""), crate::connections::close, &flows);
        assert!(matches!(rx.try_recv(), Err(mpsc::TryRecvError::Empty)));
    }
}
