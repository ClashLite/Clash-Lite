//! A filtered connection list is a view of one controller sample. Keep at
//! most one ordered set of Arc references while the screen requests its pages.
use super::{Result, projected_page};
use clashlite::{
    connections::{Flow, select_flows},
    session::{self, ConnectionView},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Query {
    search: String,
    #[serde(default)]
    route: usize,
    #[serde(default)]
    order: usize,
    #[serde(default)]
    descending: bool,
    offset: usize,
    frame: Option<u64>,
}

struct Frame {
    profile: Option<u64>,
    core: u64,
    total: usize,
    rows: Arc<Vec<Arc<Flow>>>,
    failed: bool,
    query: Query,
}

impl Frame {
    fn new(view: ConnectionView, query: Query) -> Self {
        let total = view.rows.len();
        let rows = select_flows(
            view.rows,
            &query.search,
            query.route,
            query.order,
            query.descending,
        );
        Self {
            profile: view.profile,
            core: view.core_generation,
            total,
            rows,
            failed: view.error.is_some(),
            query,
        }
    }

    fn accepts(&self, query: &Query, view: &ConnectionView) -> bool {
        self.profile == view.profile
            && self.core == view.core_generation
            && self.query.search == query.search
            && self.query.route == query.route
            && self.query.order == query.order
            && self.query.descending == query.descending
    }

    fn page(&self, serial: u64, offset: usize) -> Value {
        let mut page = projected_page(self.rows.iter(), offset, |flow| project(flow));
        page["frame"] = serial.into();
        page["total"] = self.total.into();
        page["error"] = self.failed.then_some("connections").into();
        page["active"] = self.profile.map(|id| id.to_string()).into();
        page["core_generation"] = self.core.into();
        page
    }
}

// Even a single row with control characters must fit a 64 KiB Binder reply.
// Never truncate an actionable ID or place shortened values on the clipboard.
fn project(f: &Flow) -> Value {
    let mut row = json!({
        "id": (f.id.len() <= 256).then_some(f.id.as_str()),
        "down": f.down, "up": f.up, "down_rate": f.download_rate, "up_rate": f.upload_rate
    });
    let mut clipped = Vec::new();
    for (key, text, limit) in [
        ("host", &f.host, 1024),
        ("ip", &f.ip, 512),
        ("network", &f.network, 64),
        ("process", &f.process, 512),
        ("path", &f.path, 2048),
        ("chain", &f.chain, 2048),
        ("rule", &f.rule, 1536),
        ("source", &f.source, 256),
        ("inbound", &f.inbound, 256),
        ("start", &f.start, 64),
    ] {
        if text.len() <= limit {
            row[key] = text.as_str().into();
        } else {
            let mut chars = text.chars();
            let mut excerpt = chars.by_ref().take(limit).collect::<String>();
            if chars.next().is_some() {
                excerpt.push('…');
                clipped.push(key);
            }
            row[key] = excerpt.into();
        }
    }
    row["clipped"] = json!(clipped);
    row
}

#[derive(Default)]
struct Pages {
    serial: u64,
    current: Option<Frame>,
}

impl Pages {
    fn read(&mut self, mut query: Query, view: ConnectionView) -> Result<Value> {
        if query.route > 2 || query.order > 4 || query.search.len() > 4096 {
            return Err("invalid");
        }
        query.search = query.search.trim().to_lowercase();
        let offset = query.offset;
        if let Some(serial) = query.frame {
            let frame = self
                .current
                .as_ref()
                .filter(|f| serial == self.serial && f.accepts(&query, &view))
                .ok_or("connection_stale")?;
            return Ok(frame.page(serial, offset));
        }
        if offset != 0 {
            return Err("invalid");
        }
        self.serial = self.serial.wrapping_add(1).max(1);
        let frame = Frame::new(view, query);
        let first = frame.page(self.serial, 0);
        let more = first["rows"]
            .as_array()
            .is_some_and(|rows| rows.len() < frame.rows.len());
        self.current = more.then_some(frame);
        Ok(first)
    }
}

static PAGES: Mutex<Pages> = Mutex::new(Pages {
    serial: 0,
    current: None,
});

pub(super) fn page(query: Query) -> Result<Value> {
    let mut pages = PAGES.lock().expect("connection pages");
    #[cfg(target_os = "android")]
    if !session::VISIBLE.load(std::sync::atomic::Ordering::Acquire) {
        return Err("empty");
    }
    pages.read(query, session::connection_view())
}

pub(crate) fn release() {
    PAGES.lock().expect("connection pages").current = None;
}

#[cfg(test)]
mod tests {
    use super::*;
    use clashlite::connections::metric;

    fn query(route: usize, order: usize, descending: bool) -> Query {
        Query {
            search: " qa. ".into(),
            route,
            order,
            descending,
            offset: 0,
            frame: None,
        }
    }
    fn sample(n: usize) -> ConnectionView {
        let rows = (0..n)
            .map(|i| {
                Arc::new(Flow {
                    id: i.to_string(),
                    host: format!("QA.{i}.test"),
                    chain: if i % 2 == 0 {
                        "DIRECT"
                    } else {
                        "Proxy → qa-a"
                    }
                    .into(),
                    ip: "192.0.2.5".into(),
                    process: "app.example.qa".into(),
                    path: "/qa/synthetic".into(),
                    inbound: "TUN".into(),
                    source: "127.0.0.1:5000".into(),
                    start: "2026-01-01 00:00:00".into(),
                    network: "TCP".into(),
                    rule: "MATCH".into(),
                    down: i as u64,
                    up: (n - i) as u64,
                    download_rate: (i > 0).then_some((i * 7 % n) as u64),
                    upload_rate: Some((i * 13 % n) as u64),
                })
            })
            .collect();
        ConnectionView {
            profile: Some(42),
            core_generation: 15,
            rows: Arc::new(rows),
            error: None,
        }
    }

    #[test]
    fn order_is_global_and_paging_never_splices_a_new_sample() {
        let mut cache = Pages::default();
        let n = 241;
        let original = sample(n);
        for order in 0..=4 {
            for descending in [true, false] {
                let first = cache.read(query(1, order, descending), sample(n)).unwrap();
                assert_eq!(first["count"], 120);
                assert_eq!(first["total"], n);
                assert_eq!(
                    first["rows"].as_array().unwrap().len(),
                    super::super::PAGE_SIZE
                );
                let mut rows = first["rows"].as_array().unwrap().clone();
                while rows.len() < 120 {
                    let next = Query {
                        frame: first["frame"].as_u64(),
                        offset: rows.len(),
                        ..query(1, order, descending)
                    };
                    // The OS sampled a completely different live set in between.
                    let page = cache.read(next, sample(1)).unwrap();
                    let batch = page["rows"].as_array().unwrap();
                    assert!(!batch.is_empty());
                    rows.extend_from_slice(batch);
                }
                let ids: Vec<usize> = rows
                    .iter()
                    .map(|f| f["id"].as_str().unwrap().parse().unwrap())
                    .collect();
                let mut complete = ids.clone();
                complete.sort_unstable();
                assert_eq!(complete, (1..n).step_by(2).collect::<Vec<_>>());
                if order == 0 {
                    assert_eq!(ids, complete);
                } else {
                    let scores: Vec<_> = ids
                        .iter()
                        .map(|i| metric(&original.rows[*i], order))
                        .collect();
                    assert!(scores.windows(2).all(|w| if descending {
                        w[0] >= w[1]
                    } else {
                        w[0] <= w[1]
                    }));
                }
            }
        }
        let page = cache.read(query(2, 0, false), sample(n)).unwrap();
        let row = &page["rows"][0];
        assert!(row["down_rate"].is_null());
        assert_eq!(row["up_rate"], 0);
        for key in [
            "host", "source", "network", "ip", "rule", "chain", "path", "process", "start",
            "inbound",
        ] {
            assert!(!row[key].as_str().unwrap().is_empty(), "{key}");
        }
        assert_eq!(row["clipped"], json!([]));
    }

    #[test]
    fn pages_expire_on_owner_filter_or_snapshot_change() {
        let mut cache = Pages::default();
        let first = cache.read(query(0, 1, true), sample(130)).unwrap();
        let more = || Query {
            frame: first["frame"].as_u64(),
            offset: 48,
            ..query(0, 1, true)
        };
        let stale = Err("connection_stale");
        assert_eq!(
            cache.read(
                more(),
                ConnectionView {
                    core_generation: 16,
                    ..sample(5)
                }
            ),
            stale
        );
        assert_eq!(
            cache.read(
                more(),
                ConnectionView {
                    profile: Some(43),
                    ..sample(5)
                }
            ),
            stale
        );
        assert_eq!(cache.read(Query { route: 1, ..more() }, sample(130)), stale);
        assert_eq!(cache.read(Query { order: 3, ..more() }, sample(130)), stale);
        assert_eq!(
            cache.read(
                Query {
                    frame: None,
                    ..more()
                },
                sample(130)
            ),
            Err("invalid")
        );
        assert_eq!(cache.read(query(0, 5, true), sample(3)), Err("invalid"));
        assert_eq!(cache.read(query(3, 0, true), sample(3)), Err("invalid"));
        cache.read(query(0, 1, true), sample(2)).unwrap();
        assert!(cache.current.is_none());
        assert_eq!(cache.read(more(), sample(5)), stale);
    }

    #[test]
    fn a_single_large_flow_cannot_break_the_reply_or_truncate_an_action_id() {
        let huge = "\u{1}".repeat(12000);
        let row = project(&Flow {
            id: huge.clone(),
            host: huge.clone(),
            ip: huge.clone(),
            source: huge.clone(),
            path: huge.clone(),
            chain: huge.clone(),
            rule: huge.clone(),
            process: huge.clone(),
            inbound: huge.clone(),
            network: huge.clone(),
            start: huge,
            ..Default::default()
        });
        assert!(row.to_string().len() + 2048 < super::super::LIMIT);
        assert!(row["id"].is_null());
        assert_eq!(row["clipped"].as_array().unwrap().len(), 10);
    }
}
