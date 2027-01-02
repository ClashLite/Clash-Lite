//! Opt-in allocation probe over synthetic session data.
//!
//! Run with `CLASH_LITE_ALLOC_PROBE=1 cargo test --locked session::alloc_probe::synthetic_alloc_probe -- --exact --test-threads=1 --nocapture`.
//! The environment gate keeps normal test runs independent and avoids starting the
//! process-wide wake channel. No core, service, network socket or user file is opened.
use std::alloc::{GlobalAlloc, Layout, System};
use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use crate::connections::Flow;
use crate::logs::{Entry, Level};
use crate::proxy::{Group, Node, Provider, ProviderKind, ProxyMode, Snapshot};
use crate::routing::Rule;
use crate::service::{Phase, Status};

pub(crate) struct Counting;

static ALLOCS: AtomicU64 = AtomicU64::new(0);
static REALLOCS: AtomicU64 = AtomicU64::new(0);
static BYTES: AtomicU64 = AtomicU64::new(0);

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOCS.fetch_add(1, Ordering::Relaxed);
        BYTES.fetch_add(layout.size() as u64, Ordering::Relaxed);
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        REALLOCS.fetch_add(1, Ordering::Relaxed);
        BYTES.fetch_add(new_size as u64, Ordering::Relaxed);
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[derive(Clone, Copy)]
struct Cost {
    allocs: u64,
    reallocs: u64,
    bytes: u64,
    nanos: u128,
}

fn measure(mut f: impl FnMut()) -> Cost {
    ALLOCS.store(0, Ordering::Relaxed);
    REALLOCS.store(0, Ordering::Relaxed);
    BYTES.store(0, Ordering::Relaxed);
    let start = Instant::now();
    f();
    let nanos = start.elapsed().as_nanos();
    Cost {
        allocs: ALLOCS.load(Ordering::Relaxed),
        reallocs: REALLOCS.load(Ordering::Relaxed),
        bytes: BYTES.load(Ordering::Relaxed),
        nanos,
    }
}

/// Counter snapshot without resetting: deltas stay meaningful next to
/// parallel tests (exact per-call baselines still need `--test-threads=1`).
pub(crate) fn alloc_snapshot() -> (u64, u64, u64) {
    (
        ALLOCS.load(Ordering::Relaxed),
        REALLOCS.load(Ordering::Relaxed),
        BYTES.load(Ordering::Relaxed),
    )
}

fn report(name: &str, calls: u64, c: Cost) {
    println!(
        "{name}: calls={calls} allocs={} reallocs={} bytes={} ns_per_call={}",
        c.allocs / calls,
        c.reallocs / calls,
        c.bytes / calls,
        c.nanos / calls as u128
    );
}

fn compare(
    name: &str,
    calls: u64,
    mut before: impl FnMut() -> usize,
    mut after: impl FnMut() -> usize,
) {
    let mut sink = 0usize;
    let old = measure(|| {
        for _ in 0..calls {
            sink = sink.wrapping_add(before());
        }
    });
    report(&format!("{name}_before"), calls, old);
    let new = measure(|| {
        for _ in 0..calls {
            sink = sink.wrapping_add(after());
        }
    });
    report(&format!("{name}_after"), calls, new);
    println!("{name}: sink={sink}");
}

fn big(prefix: &str, len: usize) -> String {
    let mut s = String::with_capacity(len);
    s.push_str(prefix);
    while s.len() < len {
        s.push('x');
    }
    s
}

fn seed() {
    let dir = tempfile::tempdir().expect("temp dir");
    super::install(dir.path().to_path_buf(), false, false);
    let status = Status {
        phase: Phase::Idle,
        yaml: big("synthetic-profile", 64 * 1024),
        notice: Some(big("synthetic-notice", 4 * 1024)),
        bypass: (0..256).map(|i| format!("10.0.{}.0/24", i)).collect(),
        ..Default::default()
    };
    let mut snapshot = Snapshot {
        mode: ProxyMode::Rule,
        ..Snapshot::default()
    };
    for i in 0..32 {
        snapshot.groups.push(Group {
            name: format!("synthetic-group-{i}"),
            kind: "Selector".into(),
            now: format!("synthetic-node-{i}"),
            fixed: false,
            members: (0..16).map(|j| format!("synthetic-node-{j}")).collect(),
        });
    }
    snapshot.nodes = (0..512)
        .map(|i| {
            (
                format!("synthetic-node-{i}"),
                Node {
                    kind: "Shadowsocks".into(),
                    udp: true,
                    delay: Some(i),
                },
            )
        })
        .collect::<BTreeMap<_, _>>();
    let providers: Vec<Provider> = (0..32)
        .map(|i| Provider {
            kind: ProviderKind::Proxy,
            name: format!("synthetic-provider-{i}"),
            vehicle: "HTTP".into(),
            count: 16,
            updated: "synthetic".into(),
        })
        .collect();
    let rules: Vec<Rule> = (0..512)
        .map(|i| Rule {
            scope: String::new(),
            index: i + 1,
            line: format!("DOMAIN-SUFFIX,synthetic-{i}.example,DIRECT"),
            category: i % 5,
        })
        .collect();
    let targets: Vec<(String, bool)> = (0..512)
        .map(|i| (format!("synthetic-target-{i}"), i % 2 == 0))
        .collect();
    let events: VecDeque<(u64, String, String)> = (0..300)
        .map(|i| {
            (
                1_700_000_000 + i,
                ["INFO", "WARN", "ERROR", "DEBUG"][i as usize % 4].to_owned(),
                big(&format!("synthetic-event-{i} "), 256),
            )
        })
        .collect();
    let core_logs: VecDeque<Entry> = (0..1000)
        .map(|i| Entry {
            time: 1_700_000_000 + i,
            level: [Level::Info, Level::Warning, Level::Error, Level::Debug][i as usize % 4],
            text: big(&format!("synthetic-core-{i} "), 256),
        })
        .collect();
    let flows: Vec<std::sync::Arc<Flow>> = (0..400)
        .map(|i| {
            std::sync::Arc::new(Flow {
                id: format!("synthetic-flow-{i}"),
                host: format!("synthetic-host-{i}.example"),
                ip: format!("198.51.100.{}", i % 250 + 1),
                network: "tcp".into(),
                process: "synthetic.exe".into(),
                path: format!("C:\\\\synthetic\\\\flow-{i}.exe"),
                chain: "synthetic-group -> synthetic-node".into(),
                rule: "DOMAIN-SUFFIX,synthetic.example".into(),
                source: "198.51.100.1:40000".into(),
                inbound: "mixed".into(),
                start: "2026-12-19T10:00:00Z".into(),
                down: i * 128,
                up: i * 32,
                download_rate: Some(i),
                upload_rate: Some(i),
            })
        })
        .collect();

    let mut s = super::state().lock().expect("synthetic state");
    s.status = std::sync::Arc::new(status);
    s.groups = Some(std::sync::Arc::new(snapshot));
    s.providers = Some(std::sync::Arc::new(providers));
    s.rules = std::sync::Arc::new(super::RuleList::new(rules));
    s.route_targets = std::sync::Arc::new(targets);
    s.events = std::sync::Arc::new(events);
    s.core_logs = std::sync::Arc::new(core_logs);
    s.flows = std::sync::Arc::new(flows);
}

fn legacy_status() -> Status {
    super::state()
        .lock()
        .expect("synthetic state")
        .status
        .as_ref()
        .clone()
}

fn legacy_groups() -> Option<Snapshot> {
    super::state()
        .lock()
        .expect("synthetic state")
        .groups
        .as_ref()
        .map(|snapshot| snapshot.as_ref().clone())
}

fn legacy_providers() -> Option<Vec<Provider>> {
    super::state()
        .lock()
        .expect("synthetic state")
        .providers
        .as_ref()
        .map(|providers| providers.as_ref().clone())
}

fn legacy_rules() -> Vec<Rule> {
    // The legacy path deep-copied the list; keep measuring that cost even
    // though the live list now hands out its shared Arc.
    let state = super::state().lock().expect("synthetic state");
    (*state.rules.items).clone()
}

fn legacy_route_targets() -> Vec<(String, bool)> {
    super::state()
        .lock()
        .expect("synthetic state")
        .route_targets
        .as_ref()
        .clone()
}

fn legacy_core_logs() -> Vec<Entry> {
    super::state()
        .lock()
        .expect("synthetic state")
        .core_logs
        .iter()
        .cloned()
        .collect()
}

fn legacy_events() -> Vec<(u64, String, String)> {
    super::state()
        .lock()
        .expect("synthetic state")
        .events
        .iter()
        .cloned()
        .collect()
}

fn legacy_flows() -> Vec<std::sync::Arc<Flow>> {
    super::state()
        .lock()
        .expect("synthetic state")
        .flows
        .as_ref()
        .clone()
}

fn legacy_visible(
    entries: impl IntoIterator<Item = (u64, String, String)>,
    level: Option<&str>,
    query: &str,
    limit: usize,
) -> (usize, usize) {
    let matching: Vec<_> = entries
        .into_iter()
        .filter(|(_, entry_level, msg)| {
            level.is_none_or(|level| level == *entry_level)
                && (query.is_empty() || msg.to_lowercase().contains(query))
        })
        .collect();
    let total = matching.len();
    let shown: Vec<_> = matching.into_iter().take(limit).collect();
    (total, shown.len())
}

fn legacy_core_screen(level: Option<&str>, query: &str, limit: usize) -> (usize, usize) {
    let entries: Vec<_> = legacy_core_logs()
        .into_iter()
        .map(|entry| (entry.time, entry.level.badge().to_owned(), entry.text))
        .collect();
    legacy_visible(entries, level, query, limit)
}

fn legacy_events_screen(level: Option<&str>, query: &str, limit: usize) -> (usize, usize) {
    legacy_visible(legacy_events(), level, query, limit)
}

fn shared_core_screen(level: Option<&str>, query: &str, limit: usize) -> (usize, usize) {
    let logs = super::core_logs();
    let (total, rows) = crate::logs::visible_rows(
        logs.iter()
            .map(|entry| (entry.time, entry.level.badge(), entry.text.as_str())),
        level,
        query,
        limit,
    );
    (total, rows.len())
}

fn shared_events_screen(level: Option<&str>, query: &str, limit: usize) -> (usize, usize) {
    let events = super::events();
    let (total, rows) = crate::logs::visible_rows(
        events
            .iter()
            .map(|(time, level, msg)| (*time, level.as_str(), msg.as_str())),
        level,
        query,
        limit,
    );
    (total, rows.len())
}

fn total(result: (usize, usize)) -> usize {
    result.0 + result.1
}

/// Warm the output buffer before counting so the result only includes the
/// cost of building a snapshot and encoding it, independent of JSON length.
#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
fn measure_channel<T: serde::Serialize>(name: &str, snapshot: impl Fn() -> T) {
    let mut buf = serde_json::to_vec(&snapshot()).expect("encode fixture");
    let calls = 20;
    let cost = measure(|| {
        for _ in 0..calls {
            buf.clear();
            serde_json::to_writer(&mut buf, &snapshot()).expect("encode snapshot");
            std::hint::black_box(&buf);
        }
    });
    report(name, calls, cost);
}

#[test]
fn synthetic_alloc_probe() {
    if std::env::var_os("CLASH_LITE_ALLOC_PROBE").is_none() {
        return;
    }
    seed();
    #[cfg(any(target_os = "macos", windows, target_os = "linux"))]
    {
        measure_channel("ipc_status", super::status_channel);
        measure_channel("ipc_rate", super::rate_channel);
        measure_channel("ipc_groups", super::groups_channel);
        measure_channel("ipc_providers", super::providers_channel);
        measure_channel("ipc_rules", super::rules_channel);
        measure_channel("ipc_logs", super::logs_channel);
        measure_channel("ipc_flows", super::flows_channel);
    }
    compare(
        "status_one_field",
        200,
        || {
            let status = legacy_status();
            status.yaml.len() + status.bypass.len()
        },
        || {
            let status = super::status();
            status.yaml.len() + status.bypass.len()
        },
    );
    compare(
        "groups",
        50,
        || legacy_groups().map_or(0, |snapshot| snapshot.groups.len() + snapshot.nodes.len()),
        || super::groups().map_or(0, |snapshot| snapshot.groups.len() + snapshot.nodes.len()),
    );
    compare(
        "providers",
        200,
        || legacy_providers().map_or(0, |providers| providers.len()),
        || super::providers().map_or(0, |providers| providers.len()),
    );
    compare(
        "rules",
        200,
        || legacy_rules().len(),
        || super::rules().items.len(),
    );
    compare(
        "route_targets",
        200,
        || legacy_route_targets().len(),
        || super::route_targets().len(),
    );
    compare(
        "core_logs_shared_snapshot",
        200,
        || legacy_core_logs().len(),
        || super::core_logs().len(),
    );
    compare(
        "events_shared_snapshot",
        200,
        || legacy_events().len(),
        || super::events().len(),
    );
    compare(
        "flows_shared_vector",
        200,
        || legacy_flows().len(),
        || super::flows().0.len(),
    );
    for (name, query) in [
        ("logs_ui_core_unfiltered", ""),
        ("logs_ui_core_filtered", "synthetic-core-"),
    ] {
        compare(
            name,
            20,
            || total(legacy_core_screen(None, query, 200)),
            || total(shared_core_screen(None, query, 200)),
        );
    }
    for (name, query) in [
        ("logs_ui_events_unfiltered", ""),
        ("logs_ui_events_filtered", "synthetic-event-"),
    ] {
        compare(
            name,
            20,
            || total(legacy_events_screen(None, query, 200)),
            || total(shared_events_screen(None, query, 200)),
        );
    }
}

/// P2 guardrail: `home_traffic()` snapshot read. The traffic summary and
/// the 301-entry sample deque are both shared through `Arc`, so a snapshot
/// read must not allocate. Seeding mutates process-wide session state,
/// so like `synthetic_alloc_probe` this is env-gated and must run
/// single-threaded:
/// `CLASH_LITE_ALLOC_PROBE=1 cargo test --locked --lib session::alloc_probe::home_traffic_alloc_baseline -- --exact --test-threads=1 --nocapture`
#[test]
fn home_traffic_alloc_baseline() {
    if std::env::var_os("CLASH_LITE_ALLOC_PROBE").is_none() {
        return;
    }
    let samples: VecDeque<(u64, u64)> = (0..301).map(|i| (i * 1024, i * 512)).collect();
    let shared_samples = std::sync::Arc::new(samples.clone());
    let summary = std::sync::Arc::new(crate::traffic::Summary {
        today: (1_000_000, 2_000_000),
        month: (3_000_000, 4_000_000),
        days: (0..30i64)
            .map(|day| (20_000 + day, (day as u64) * 1000, (day as u64) * 500))
            .collect(),
    });
    {
        let mut state = super::state().lock().expect("session state");
        state.status = std::sync::Arc::new(Status {
            phase: Phase::Running,
            rate: Some(crate::core::Rate { down: 111, up: 222 }),
            samples: std::sync::Arc::clone(&shared_samples),
            traffic: std::sync::Arc::clone(&summary),
            ..Default::default()
        });
    }

    let snap = super::home_traffic();
    assert_eq!(snap.rate.map(|rate| (rate.down, rate.up)), Some((111, 222)));
    assert_eq!(&*snap.samples, &samples);
    assert!(std::sync::Arc::ptr_eq(&snap.samples, &shared_samples));
    assert!(std::sync::Arc::ptr_eq(&snap.traffic, &summary));
    assert_eq!(snap.traffic.today, (1_000_000, 2_000_000));

    const CALLS: u64 = 200;
    let (allocs0, reallocs0, bytes0) = alloc_snapshot();
    let start = Instant::now();
    let mut sink = 0u64;
    for _ in 0..CALLS {
        let snap = super::home_traffic();
        sink = sink.wrapping_add(snap.samples.len() as u64 + snap.traffic.today.0);
        assert!(std::sync::Arc::ptr_eq(&snap.samples, &shared_samples));
        assert!(std::sync::Arc::ptr_eq(&snap.traffic, &summary));
    }
    let elapsed_ms = start.elapsed().as_millis();
    let (allocs1, reallocs1, bytes1) = alloc_snapshot();
    let (allocs, reallocs, bytes) = (allocs1 - allocs0, reallocs1 - reallocs0, bytes1 - bytes0);
    eprintln!(
        "home_traffic_alloc_baseline: calls={CALLS} allocs_per_call={:.2} \
         reallocs_per_call={:.2} bytes_per_call={:.1} ms={elapsed_ms} sink={sink}",
        allocs as f64 / CALLS as f64,
        reallocs as f64 / CALLS as f64,
        bytes as f64 / CALLS as f64,
    );
    // P2: samples are shared via Arc, so home_traffic() must not allocate.
    assert_eq!(
        allocs, 0,
        "expected zero allocs, got {allocs} for {CALLS} calls"
    );
    assert_eq!(
        bytes, 0,
        "expected zero bytes, got {bytes} for {CALLS} calls"
    );
}
