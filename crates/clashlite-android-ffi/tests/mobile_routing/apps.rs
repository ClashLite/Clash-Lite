//! Validate process and site overrides through the production service without
//! claiming a Windows process is an Android socket owner.
use super::{CN, Matrix, reject};
use crate::common::{call, revision, until};
use serde_json::{Value, json};

const APP: &str = "app.clashlite.qa.alpha";

impl Matrix {
    fn route_request(&self, version: &Value, app: bool, target: Option<&str>) -> Value {
        json!({"op":"route","id":self.id,"version":version,"app":app,"value":APP,"target":target})
    }

    fn assignments(&self, app: bool) -> Value {
        call(json!({"op":"overrides","id":self.id,"app":app,"search":"QA.ALPHA","offset":0}))
    }

    fn assign(&self, app: bool, target: Option<&str>) {
        let version = revision();
        let packet = self.route_request(&version, app, target);
        assert_eq!(call(packet.clone())["accepted"], true);
        until("override committed", |s| {
            s["busy"] == false && s["results"] != version && s["last_ok"] == true
        });
        reject(packet, "stale");
        let data = self.assignments(app);
        assert_eq!(data["version"], revision());
        assert_eq!(data["count"], usize::from(target.is_some()));
        if let Some(target) = target {
            assert_eq!(data["rows"], json!([[APP, target]]));
        }
    }

    pub(super) fn check_apps(&self) {
        let empty = revision();
        let obsolete = self.route_request(&empty, true, Some("qa-b"));
        self.assign(true, Some("qa-a"));
        reject(obsolete, "stale");
        assert_eq!(self.options()["version"], revision());
        assert_eq!(self.preview(CN)["dynamic"], true);
        // A domain that happens to be a package name is still a separate rule.
        self.assign(false, Some("qa-b"));
        let hit = self.preview(APP);
        assert_eq!(hit["source"], "site");
        assert_eq!(hit["dynamic"], true);
        assert_eq!(hit["target"], "qa-b");
        self.assign(true, Some("REJECT"));
        assert_eq!(self.assignments(false)["rows"], json!([[APP, "qa-b"]]));
        self.assign(false, None);
        assert_eq!(self.assignments(true)["rows"], json!([[APP, "REJECT"]]));
        self.assign(true, Some("DIRECT"));
        self.assign(true, None);
        assert_eq!(self.preview(CN)["dynamic"], false);
        assert_eq!(self.assignments(false)["count"], 0);
        for op in ["refresh_smart", "smart"] {
            reject(json!({"op":op,"id":self.id,"version":empty}), "stale");
        }
    }

    pub(super) fn check_inactive(&self) {
        let old = revision();
        call(json!({"op":"copy_profile","id":self.id,"name":"QA copy","revision":old}));
        until("another profile", |s| s["count"] == 2 && s["busy"] == false);
        let rows = call(json!({"op":"profiles","offset":0}));
        let copy = rows["rows"][1]["id"].clone();
        assert_ne!(copy, self.id);
        call(json!({"op":"select_profile","id":copy}));
        until("selected copy", |s| {
            s["active"] == copy && s["busy"] == false
        });
        let now = revision();
        assert_ne!(old, now);
        for app in [true, false] {
            reject(self.route_request(&old, app, None), "stale");
            reject(self.route_request(&now, app, Some("qa-b")), "profile");
            reject(
                json!({"op":"overrides","id":self.id,"app":app,"search":"","offset":0}),
                "profile",
            );
        }
        for op in ["refresh_smart", "smart"] {
            reject(json!({"op":op,"id":self.id,"version":now}), "profile");
        }
        assert_eq!(revision(), now);
    }
}
