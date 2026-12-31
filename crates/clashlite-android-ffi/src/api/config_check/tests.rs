use super::*;
use clashlite::features::compat::check::{HostPolicy, check_with_kernel};

fn projected(yaml: &str, ok: bool) -> View {
    let outcome = check_with_kernel(yaml, &HostPolicy { ipv6: false }, &[], || {
        if ok {
            Ok(())
        } else {
            Err("private.invalid/personal/123".into())
        }
    });
    View::new(LocalReport {
        outcome,
        fingerprint: "internal-only".into(),
    })
}

#[test]
fn checked_fields_never_expose_dynamic_keys_paths_or_arbitrary_values() {
    assert_eq!(
        field("proxy-groups[52].interface-name"),
        "proxy-groups[52].interface-name"
    );
    assert_eq!(
        field("proxy-providers.private.invalid.url"),
        "proxy-providers"
    );
    assert_eq!(field("hosts.VPN-QA-NAME"), "hosts");
    assert_eq!(field("yaml[1:27]"), "yaml[1:27]");
    for path in [
        "private.invalid",
        "https://example.test/x",
        "yaml[2:3]oops",
        "$.mypassword",
    ] {
        assert_eq!(field(path), "$");
    }
    assert_eq!(location("line 5, column 6: private"), Some((5, 6)));
    let yaml = "mode: rule\nsecret: my-private-secret\nhosts: {private.invalid: 192.0.2.1}\nrules: ['MATCH,DIRECT']\n";
    let result = projected(yaml, false).page(0).unwrap();
    assert_eq!(result["kernel"], "failed");
    assert_eq!(result["passed"], false);
    for private in [
        "internal-only",
        "192.0.2.1",
        "private.invalid",
        "my-private-secret",
        "personal",
    ] {
        assert!(!result.to_string().contains(private));
    }
}

#[test]
fn syntax_kernel_errors_and_individual_approvals_stay_distinct() {
    let bad = projected("rules: [", true).page(0).unwrap();
    assert_eq!(bad["syntax"], false);
    assert_eq!(bad["kernel"], "skipped");
    assert_eq!(bad["passed"], false);
    assert!(bad["errors"].as_u64().unwrap() > 0);
    let yaml = "mode: rule\nproxy-groups: [{name: g, type: select, proxies: [DIRECT], interface-name: en0}]\nrules: ['MATCH,DIRECT']\n";
    let pending = projected(yaml, true).page(0).unwrap();
    assert_eq!(pending["pending"], 1);
    assert_eq!(pending["kernel"], "passed");
    assert_eq!(pending["passed"], false);
    assert_eq!(
        pending["rows"][0]["field"],
        "proxy-groups[0].interface-name"
    );
    let refusal = projected(&format!("mixed-port: 99999\n{yaml}"), true)
        .page(0)
        .unwrap();
    assert_eq!(refusal["blocked"], true);
    assert_eq!(refusal["passed"], false);
}

#[test]
fn report_pages_expire_on_replacement_policy_and_timeout() {
    let view = projected("mode: rule\nrules: ['MATCH,DIRECT']", true);
    assert_eq!(view.header["passed"], true);
    assert!(view.page(usize::MAX).is_err());
    let mut s = Status::default();
    let target = Target {
        id: 12,
        library: 3,
        ipv6: s.prefs.ipv6,
        draft: None,
    };
    let mut store = Store {
        ticket: 13,
        job: Some(Job {
            target,
            started: Instant::now(),
            progress: Progress::Finished(view),
            acknowledged: vec![],
        }),
    };
    assert!(store.current(13, 12, 3, &s).is_ok());
    for (ticket, id, revision) in [(14, 12, 3), (13, 13, 3), (13, 12, 4)] {
        assert!(store.current(ticket, id, revision, &s).is_err());
    }
    s.prefs.ipv6 = !s.prefs.ipv6;
    assert!(store.current(13, 12, 3, &s).is_err());
    s.prefs.ipv6 = !s.prefs.ipv6;
    store.job.as_mut().unwrap().started -= TTL;
    assert!(store.current(13, 12, 3, &s).is_err());
    let (_, rx) = async_channel::bounded(1);
    store.job.as_mut().unwrap().progress = Progress::Pending(rx);
    assert_eq!(store.job.as_mut().unwrap().page(0), Err("check_stale"));
}

#[test]
fn large_reports_are_paged_and_sensitive_entries_are_never_echoed() {
    let mut outcome = check_with_kernel(
        "mode: rule\nrules: ['MATCH,DIRECT']",
        &HostPolicy { ipv6: false },
        &[],
        || Ok(()),
    );
    outcome.report.needs_confirmation = (0..MAX_ROWS + 30)
        .map(|i| format!("proxy-groups[{i}].interface-name"))
        .collect();
    let view = View::new(LocalReport {
        outcome,
        fingerprint: "test".into(),
    });
    assert!(view.header["total"].as_u64().unwrap() > MAX_ROWS as u64);
    assert_eq!(view.rows.len(), MAX_ROWS);
    let mut seen = 0;
    for offset in (0..MAX_ROWS).step_by(PAGE) {
        let result = view.page(offset).unwrap();
        assert!(result.to_string().len() < super::super::LIMIT);
        for row in result["rows"].as_array().unwrap() {
            assert_eq!(row["index"], seen);
            seen += 1;
        }
    }
    assert_eq!(seen, MAX_ROWS);
}
