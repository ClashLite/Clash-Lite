//! A single short-lived result scoped to the visible home page, never part of Status.
use clashlite::ipinfo::{self, IpInfo, Route};
use serde_json::{Value, json};
use std::sync::Mutex;

#[derive(Default)]
struct Lookup {
    generation: u64,
    route_key: Option<String>,
    response: Option<Result<IpInfo, String>>,
    running: u8,
}

static LOOKUP: Mutex<Lookup> = Mutex::new(Lookup {
    generation: 0,
    route_key: None,
    response: None,
    running: 0,
});

impl Lookup {
    fn clear(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.response = None;
        self.route_key = None;
    }

    fn begin(&mut self, key: String) -> Option<u64> {
        if self.running >= 2 {
            return None;
        }
        self.clear();
        self.running += 1;
        self.route_key = Some(key);
        Some(self.generation)
    }

    fn complete(&mut self, token: u64, result: Result<IpInfo, String>) {
        self.running = self.running.saturating_sub(1);
        if self.generation == token {
            self.response = Some(result);
        }
    }

    fn result(&self, token: u64, key: Option<&str>, chinese: bool, reveal: bool) -> Value {
        if key.is_none() || self.generation != token || key != self.route_key.as_deref() {
            return json!({"state":"stale"});
        }
        match self.response.as_ref() {
            None => json!({"state":"pending"}),
            Some(Err(_)) => json!({"state":"failed"}),
            Some(Ok(info)) => json!({
                "state":"ready",
                "address":if reveal { info.ip.to_string() } else { ipinfo::mask_address(info.ip, true) },
                "location":info.location(chinese),
                "country":info.country,
                "mobile":info.mobile, "hosting":info.hosting, "risk":info.risk,
            }),
        }
    }
}

pub(super) fn clear() {
    LOOKUP.lock().unwrap().clear();
}

pub(super) fn start(s: &clashlite::service::Status) -> Result<Value, &'static str> {
    let route = Route::current(s).ok_or("offline")?;
    let key = ipinfo::lookup_key(s, clashlite::session::groups().as_deref()).ok_or("offline")?;
    let Some(token) = LOOKUP.lock().unwrap().begin(key) else {
        return Ok(json!({"state":"busy"}));
    };
    // Never hold the Binder request or session lock while a remote lookup is running.
    let started = std::thread::Builder::new()
        .name("exit-address".into())
        .spawn(move || {
            let reply = ipinfo::lookup(route);
            LOOKUP.lock().unwrap().complete(token, reply);
        });
    if started.is_err() {
        LOOKUP.lock().unwrap().complete(token, Err(String::new()));
    }
    Ok(json!({"token":token}))
}

pub(super) fn read(
    s: &clashlite::service::Status,
    token: u64,
    chinese: bool,
    reveal: bool,
) -> Value {
    let key = ipinfo::lookup_key(s, clashlite::session::groups().as_deref());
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
        let info = IpInfo::parse(r#"{"ip":"203.0.113.77","location":{"country_code":"US","city":"Los Angeles"},"risk":{"risk_score":0}}"#).unwrap();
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
    fn leaving_the_page_drops_in_flight_results() {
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
