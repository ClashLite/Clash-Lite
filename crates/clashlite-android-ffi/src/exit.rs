//! A single short-lived exit observation scoped to the network and route, never part of Status.
use clashlite::ipinfo::{self, IpInfo, Route};
use serde_json::{Value, json};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

const SUCCESS_TTL: u64 = 15 * 60;
const RETRY_TTL: u64 = 30;

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

#[derive(serde::Serialize, serde::Deserialize)]
struct SavedExit {
    at: u64,
    // A failed explicit refresh supersedes any older success, even after a
    // process restart. Record only the cooldown, never the provider error.
    info: Option<IpInfo>,
}

fn remaining(at: u64, time: u64, success: bool) -> Option<u64> {
    let ttl = if success { SUCCESS_TTL } else { RETRY_TTL };
    ttl.checked_sub(time.checked_sub(at)?).filter(|n| *n > 0)
}

fn cache(scope: &str, value: Option<&str>) -> Option<String> {
    #[cfg(target_os = "android")]
    return clashlite::platform::android::exit_cache(scope, value);
    #[cfg(not(target_os = "android"))]
    {
        let _ = (scope, value);
        None
    }
}

pub(super) fn route_key(s: &clashlite::service::Status, network: u64) -> Option<String> {
    let groups = clashlite::session::groups();
    key_for_snapshot(s, network, groups.as_deref())
}

fn key_for_snapshot(
    s: &clashlite::service::Status,
    network: u64,
    snapshot: Option<&clashlite::proxy::Snapshot>,
) -> Option<String> {
    if s.tun_authorizing || s.proxy_authorizing {
        return None;
    }
    // 只启停本地控制器不会更换手机的直连出口。
    let path = match Route::current(s)? {
        Route::Local => "local".to_owned(),
        Route::Proxy(_) => {
            let exit = snapshot.and_then(|groups| super::api::selected_exit(groups, s.mode));
            let path = ipinfo::lookup_key_for_exit(s, exit.as_deref())?;
            let profile = s.library.cards.iter().find(|c| c.active).map(|c| c.id);
            format!("{}|{profile:?}|{path}", s.core_generation)
        }
    };
    Some(format!("{network}|{path}"))
}

#[derive(Default)]
struct Lookup {
    generation: u64,
    route_key: Option<String>,
    response: Option<Result<IpInfo, String>>,
    running: u8,
    at: u64,
}

static LOOKUP: Mutex<Lookup> = Mutex::new(Lookup {
    generation: 0,
    route_key: None,
    response: None,
    running: 0,
    at: 0,
});

impl Lookup {
    fn clear(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.response = None;
        self.route_key = None;
        self.at = 0;
    }

    fn begin(&mut self, key: String) -> Option<u64> {
        if self.running >= 2 {
            return None;
        }
        self.clear();
        self.running += 1;
        self.route_key = Some(key);
        self.at = now();
        Some(self.generation)
    }

    fn complete(&mut self, token: u64, result: Result<IpInfo, String>) {
        self.running = self.running.saturating_sub(1);
        if self.generation == token {
            self.at = now();
            self.response = Some(result);
        }
    }

    fn reusable(&self, key: &str, time: u64) -> bool {
        self.route_key.as_deref() == Some(key)
            && remaining(self.at, time, matches!(self.response, Some(Ok(_)))).is_some()
    }

    // The UI may have left and re-entered Home between its cache read and the start command.
    // A user refresh skips completed results, but never doubles an in-flight request.
    fn existing(&self, key: &str, time: u64, refresh: bool) -> Option<u64> {
        (self.reusable(key, time) && (!refresh || self.response.is_none()))
            .then_some(self.generation)
    }

    fn restore(&mut self, key: &str, saved: SavedExit, time: u64) -> bool {
        if remaining(saved.at, time, saved.info.is_some()).is_none() {
            return false;
        }
        self.clear();
        self.route_key = Some(key.to_owned());
        self.at = saved.at;
        self.response = Some(saved.info.ok_or_else(String::new));
        true
    }

    fn result(&self, token: u64, key: Option<&str>, chinese: bool, reveal: bool) -> Value {
        if key.is_none() || self.generation != token || key != self.route_key.as_deref() {
            return json!({"state":"stale"});
        }
        let Some(ttl) = remaining(self.at, now(), matches!(self.response, Some(Ok(_)))) else {
            return json!({"state":"stale"});
        };
        match self.response.as_ref() {
            None => json!({"state":"pending"}),
            Some(Err(_)) => json!({"state":"failed"}),
            Some(Ok(info)) => json!({
                "state":"ready", "ttl":ttl,
                "address":if reveal { info.ip.to_string() } else { ipinfo::mask_address(info.ip, true) },
                "location":info.location(chinese),
                "country":info.country, "map_point":info.map_point,
                "mobile":info.mobile, "hosting":info.hosting, "risk":info.risk,
            }),
        }
    }
}

pub(super) fn clear() {
    let mut lookup = LOOKUP.lock().unwrap();
    lookup.clear();
    cache("", Some(""));
}

pub(super) fn cached(s: &clashlite::service::Status, network: u64, chinese: bool) -> Value {
    let Some(key) = route_key(s, network) else {
        return json!({"state":"empty"});
    };
    let mut lookup = LOOKUP.lock().unwrap();
    let time = now();
    if !lookup.reusable(&key, time) {
        if network == 0 || lookup.route_key.as_deref() == Some(key.as_str()) {
            return json!({"state":"empty"});
        }
        let saved = cache(&key, None).and_then(|v| serde_json::from_str::<SavedExit>(&v).ok());
        if !saved.is_some_and(|v| lookup.restore(&key, v, time)) {
            return json!({"state":"empty"});
        }
    }
    let mut response = lookup.result(lookup.generation, Some(&key), chinese, false);
    response["token"] = json!(lookup.generation);
    response
}

pub(super) fn start(
    s: &clashlite::service::Status,
    network: u64,
    refresh: bool,
) -> Result<Value, &'static str> {
    start_with(s, network, refresh, ipinfo::lookup)
}

fn start_with(
    s: &clashlite::service::Status,
    network: u64,
    refresh: bool,
    fetch: impl FnOnce(Route) -> Result<IpInfo, String> + Send + 'static,
) -> Result<Value, &'static str> {
    let route = Route::current(s).ok_or("offline")?;
    let key = route_key(s, network).ok_or("offline")?;
    let token = {
        let mut lookup = LOOKUP.lock().unwrap();
        if let Some(token) = lookup.existing(&key, now(), refresh) {
            return Ok(json!({"token":token}));
        }
        // UI 发起自动查询后 VPN 可能已断开。只允许手动刷新新建直连请求。
        if !refresh && (network == 0 || route == Route::Local) {
            return Err("offline");
        }
        let Some(token) = lookup.begin(key.clone()) else {
            return Ok(json!({"state":"busy"}));
        };
        token
    };
    // Never hold the Binder request or session lock while a remote lookup is running.
    let started = std::thread::Builder::new()
        .name("exit-address".into())
        .spawn(move || {
            let reply = fetch(route);
            let mut lookup = LOOKUP.lock().unwrap();
            lookup.complete(token, reply);
            if network != 0
                && lookup.generation == token
                && let Some(result) = &lookup.response
                && let Ok(body) = serde_json::to_string(&SavedExit {
                    at: lookup.at,
                    info: result.as_ref().ok().cloned(),
                })
            {
                cache(&key, Some(&body));
            }
        });
    if started.is_err() {
        LOOKUP.lock().unwrap().complete(token, Err(String::new()));
    }
    Ok(json!({"token":token}))
}

pub(super) fn read(
    s: &clashlite::service::Status,
    network: u64,
    token: u64,
    chinese: bool,
    reveal: bool,
) -> Value {
    let key = route_key(s, network);
    LOOKUP
        .lock()
        .unwrap()
        .result(token, key.as_deref(), chinese, reveal)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stale_response_is_discarded_and_address_is_explicit() {
        let mut lookup = Lookup::default();
        let first = lookup.begin("A".to_owned()).unwrap();
        let next = lookup.begin("B".to_owned()).unwrap();
        assert!(lookup.begin("C".into()).is_none());
        let info = IpInfo::parse(r#"{"ip":"203.0.113.77","location":{"country_code":"US","city":"Los Angeles","longitude":-118.24368,"latitude":34.0522},"risk":{"risk_score":0}}"#).unwrap();
        lookup.complete(first, Ok(info.clone()));
        assert_eq!(
            lookup.result(next, Some("B"), true, true)["state"],
            "pending"
        );
        lookup.complete(next, Ok(info));
        assert_eq!(
            lookup.result(first, Some("A"), false, true)["state"],
            "stale"
        );
        assert_eq!(
            lookup.result(next, Some("C"), false, true)["state"],
            "stale"
        );
        let masked = lookup.result(next, Some("B"), true, false);
        assert_eq!(masked["address"], "203.0.***.***");
        assert_eq!(masked["risk"], 0);
        assert_eq!(masked["map_point"], json!([-118, 34]));
        assert!(!masked.to_string().contains("118.24368"));
        assert!(
            lookup
                .result(first, Some("A"), true, false)
                .get("map_point")
                .is_none()
        );
        assert!(masked["location"].as_str().unwrap().contains("洛杉矶"));
        assert!(!masked.to_string().contains("203.0.113.77"));
        assert_eq!(
            lookup.result(next, Some("B"), false, true)["address"],
            "203.0.113.77"
        );
        lookup.clear();
        assert_eq!(
            lookup.result(next, Some("B"), false, true)["state"],
            "stale"
        );
    }

    #[test]
    fn network_cache_survives_navigation_and_expires_without_extending_on_reads() {
        let mut lookup = Lookup::default();
        let token = lookup.begin("17|A".into()).unwrap();
        assert!(lookup.reusable("17|A", lookup.at));
        assert!(!lookup.reusable("18|A", lookup.at));
        let info =
            IpInfo::parse(r#"{"ip":"203.0.113.5","location":{"country_code":"US"}}"#).unwrap();
        lookup.complete(token, Ok(info.clone()));
        assert!(lookup.reusable("17|A", lookup.at + SUCCESS_TTL - 1));
        assert!(!lookup.reusable("17|B", lookup.at + 1));
        assert!(!lookup.reusable("17|A", lookup.at + SUCCESS_TTL));
        let at = now() - 10;
        let saved = SavedExit {
            at,
            info: Some(info),
        };
        let json = serde_json::to_string(&saved).unwrap();
        let mut restored = Lookup::default();
        assert!(!restored.restore("17|A", serde_json::from_str(&json).unwrap(), at - 1));
        assert!(!restored.restore(
            "17|A",
            serde_json::from_str(&json).unwrap(),
            at + SUCCESS_TTL
        ));
        assert!(restored.restore("17|A", saved, at + 10));
        assert_eq!(
            restored.result(restored.generation, Some("17|A"), true, false)["address"],
            "203.0.***.***"
        );
        assert!(!restored.reusable("17|A", at + SUCCESS_TTL));
        let retry = restored.begin("17|A".into()).unwrap();
        restored.complete(retry, Err("synthetic".into()));
        assert!(restored.reusable("17|A", restored.at + 1));
        assert!(!restored.reusable("17|A", restored.at + RETRY_TTL));
    }

    #[test]
    fn cache_follows_the_real_exit_even_when_the_first_tab_is_read_only() {
        use clashlite::proxy::{Group, Snapshot};
        use clashlite::service::{Phase, Status};
        let mut s = Status::default();
        let mut snapshot = Snapshot::default();
        let key = |status: &Status, network, groups: &Snapshot| {
            key_for_snapshot(status, network, Some(groups)).unwrap()
        };
        assert!(key_for_snapshot(&s, 17, Some(&snapshot)).is_none());
        s.phase = Phase::Idle;
        let local = key(&s, 17, &snapshot);
        s.phase = Phase::Running;
        s.http_port = Some(7890);
        assert_eq!(key(&s, 17, &snapshot), local);
        assert_ne!(key(&s, 18, &snapshot), local);
        s.tun_authorizing = true;
        assert!(key_for_snapshot(&s, 17, Some(&snapshot)).is_none());
        s.tun_authorizing = false;
        s.proxy_authorizing = true;
        assert!(key_for_snapshot(&s, 17, Some(&snapshot)).is_none());
        s.proxy_authorizing = false;
        s.network = clashlite::network::Mode::Tun;
        for (name, kind, now) in [("Balance", "LoadBalance", "A"), ("Manual", "Selector", "B")] {
            snapshot.groups.push(Group {
                name: name.into(),
                kind: kind.into(),
                now: now.into(),
                members: vec!["A".into(), "B".into(), "C".into()],
                ..Default::default()
            });
        }
        let original = key(&s, 17, &snapshot);
        assert_ne!(local, original);
        // A same-second restart may keep the same port, label and exit name.
        s.core_generation += 1;
        assert_ne!(key(&s, 17, &snapshot), original);
        s.core_generation -= 1;
        snapshot.groups[0].now = "C".into();
        assert_eq!(key(&s, 17, &snapshot), original);
        snapshot.groups[1].now = "C".into();
        assert_ne!(key(&s, 17, &snapshot), original);
    }

    #[test]
    fn only_manual_refresh_can_restart_a_fresh_query_and_pending_is_shared() {
        let mut lookup = Lookup::default();
        let token = lookup.begin("wifi|A".into()).unwrap();
        for refresh in [true, false] {
            assert_eq!(lookup.existing("wifi|A", lookup.at, refresh), Some(token));
            assert_eq!(lookup.existing("wifi|B", lookup.at, refresh), None);
        }
        lookup.complete(token, Ok(IpInfo::parse(r#"{"ip":"203.0.113.6"}"#).unwrap()));
        assert_eq!(lookup.existing("wifi|A", lookup.at, false), Some(token));
        assert_eq!(lookup.existing("wifi|A", lookup.at, true), None);
        assert_eq!(
            lookup.existing("wifi|A", lookup.at + SUCCESS_TTL, false),
            None
        );
        let retry = lookup.begin("wifi|A".into()).unwrap();
        lookup.complete(retry, Err("offline".into()));
        assert_eq!(lookup.existing("wifi|A", lookup.at, false), Some(retry));
        assert_eq!(lookup.existing("wifi|A", lookup.at, true), None);
        assert_eq!(
            lookup.existing("wifi|A", lookup.at + RETRY_TTL, false),
            None
        );
    }

    #[test]
    fn expiry_and_clock_rollback_block_reveal_even_with_the_current_token() {
        let mut lookup = Lookup::default();
        let token = lookup.begin("17|A".into()).unwrap();
        let info = IpInfo::parse(r#"{"ip":"203.0.113.54"}"#).unwrap();
        lookup.complete(token, Ok(info));
        for at in [now() - SUCCESS_TTL, now() + 3600] {
            lookup.at = at;
            let reply = lookup.result(token, Some("17|A"), false, true);
            assert_eq!(reply["state"], "stale");
            assert!(reply.get("address").is_none());
        }
    }

    #[test]
    fn controlled_lookup_coalesces_navigation_and_rechecks_consent_boundaries() {
        use clashlite::service::{Phase, Status};
        use std::sync::mpsc;
        use std::time::{Duration, Instant};

        const WAIT: Duration = Duration::from_secs(5);
        let (ask, requests) = mpsc::channel();
        let start = |s: &Status, network, refresh| {
            let ask = ask.clone();
            start_with(s, network, refresh, move |route| {
                let (reply, receive) = mpsc::channel();
                ask.send((route, reply)).unwrap();
                receive.recv_timeout(WAIT).unwrap()
            })
            .map(|v| v["token"].as_u64().unwrap())
        };
        let wait = |s: &Status, network, state| {
            let deadline = Instant::now() + WAIT;
            loop {
                let value = cached(s, network, true);
                if value["state"] == state {
                    return value;
                }
                assert!(Instant::now() < deadline, "{value}");
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        let mut s = Status {
            phase: Phase::Idle,
            ..Status::default()
        };
        clear();
        assert_eq!(cached(&s, 17, true)["state"], "empty");
        assert!(requests.try_recv().is_err());
        assert_eq!(start(&s, 17, false), Err("offline"));
        assert!(requests.try_recv().is_err());
        let token = start(&s, 17, true).unwrap();
        let (route, reply) = requests.recv_timeout(WAIT).unwrap();
        assert_eq!(route, Route::Local);
        for _ in 0..10 {
            assert_eq!(cached(&s, 17, true)["state"], "pending");
            assert_eq!(start(&s, 17, true), Ok(token));
        }
        let info = IpInfo::parse(r#"{"ip":"203.0.113.42","location":{"country_code":"US","city":"Los Angeles"},"risk":{"is_datacenter":true,"risk_score":0}}"#).unwrap();
        reply.send(Ok(info.clone())).unwrap();
        let ready = wait(&s, 17, "ready");
        assert_eq!(ready["risk"], 0);
        assert_eq!(ready["hosting"], true);
        assert!(ready["location"].as_str().unwrap().contains("洛杉矶"));
        for _ in 0..10 {
            assert_eq!(start(&s, 17, false), Ok(token));
            assert_eq!(read(&s, 17, token, true, true)["address"], "203.0.113.42");
            let hidden = cached(&s, 17, true);
            assert_eq!(hidden["address"], "203.0.***.***");
            assert!(!hidden.to_string().contains("113.42"));
        }
        assert!(requests.try_recv().is_err());
        let retry = start(&s, 17, true).unwrap();
        assert_ne!(retry, token);
        requests
            .recv_timeout(WAIT)
            .unwrap()
            .1
            .send(Err("test failure".into()))
            .unwrap();
        wait(&s, 17, "failed");
        for _ in 0..10 {
            assert_eq!(start(&s, 17, false), Ok(retry));
        }
        assert!(requests.try_recv().is_err());
        let second = start(&s, 17, true).unwrap();
        requests
            .recv_timeout(WAIT)
            .unwrap()
            .1
            .send(Ok(info.clone()))
            .unwrap();
        wait(&s, 17, "ready");
        assert_ne!(retry, second);
        assert_eq!(read(&s, 18, second, true, true)["state"], "stale");
        s.phase = Phase::Running;
        s.network = clashlite::network::Mode::Tun;
        assert_eq!(start(&s, 18, false), Err("offline"));
        s.http_port = Some(12345);
        assert_eq!(start(&s, 0, false), Err("offline"));
        assert!(requests.try_recv().is_err());
        let next = start(&s, 18, false).unwrap();
        let (route, reply) = requests.recv_timeout(WAIT).unwrap();
        assert_eq!(route, Route::Proxy(12345));
        clear();
        reply.send(Ok(info)).unwrap();
        let deadline = Instant::now() + WAIT;
        while LOOKUP.lock().unwrap().running > 0 {
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(read(&s, 18, next, true, true)["state"], "stale");
        assert_eq!(cached(&s, 18, true)["state"], "empty");
        assert!(requests.try_recv().is_err());
    }

    #[test]
    fn restart_respects_the_negative_cache_but_does_not_store_error_text() {
        let at = now();
        let saved = SavedExit { at, info: None };
        let raw = serde_json::to_string(&saved).unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&raw).unwrap(),
            json!({"at":at,"info":null})
        );
        let mut restored = Lookup::default();
        assert!(restored.restore("path", serde_json::from_str(&raw).unwrap(), at + 29));
        assert_eq!(
            restored.result(restored.generation, Some("path"), true, true)["state"],
            "failed"
        );
        assert!(!restored.restore("path", saved, at + 30));
        assert_eq!(restored.existing("path", at + 30, false), None);
    }

    #[test]
    fn explicit_clear_drops_in_flight_results() {
        let mut lookup = Lookup::default();
        let token = lookup.begin("active".into()).unwrap();
        lookup.clear();
        lookup.complete(token, Err("synthetic error".into()));
        assert!(lookup.response.is_none());
        assert_eq!(lookup.running, 0);
        assert_eq!(
            ipinfo::mask_address("2001:db8::ab:cd".parse().unwrap(), true),
            "2001:db8:0:0:0:0:****:****"
        );
    }
}
