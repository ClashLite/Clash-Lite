//! Same Geo task and toast stream as desktop. Never echo custom URLs over the
//! general status channel or allow the UI to pick a destination path.
use super::{Message, Result};
use clashlite::{
    geo,
    service::{GeoRequest, GeoState},
};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Command {
    Update {
        updated: u64,
        site: String,
        mmdb: String,
        defaults: bool,
        confirmed: bool,
    },
    Reset {
        updated: u64,
        confirmed: bool,
    },
}

pub(super) fn state(geo: &GeoState) -> Value {
    json!({"updated":geo.meta.updated, "busy":geo.busy,
        "site":!geo.meta.site_url.is_empty(),"mmdb":!geo.meta.mmdb_url.is_empty()})
}

pub(super) fn change(g: &GeoState, command: Command) -> Result<Message> {
    if g.busy {
        return Err("busy");
    }
    let meta = &g.meta;
    let op = match command {
        Command::Reset {
            updated,
            confirmed: true,
        } if updated != 0 && updated == meta.updated => GeoRequest::Reset,
        Command::Update {
            updated,
            site,
            mmdb,
            defaults,
            confirmed: true,
        } if updated == meta.updated => {
            if defaults && (!site.trim().is_empty() || !mmdb.trim().is_empty()) {
                return Err("invalid");
            }
            let (site, mmdb) = if defaults {
                (String::new(), String::new())
            } else {
                (
                    geo::source(&site, &meta.site_url),
                    geo::source(&mmdb, &meta.mmdb_url),
                )
            };
            if !geo::public_source(&site) || !geo::public_source(&mmdb) {
                return Err("geo_source");
            }
            GeoRequest::Update { site, mmdb }
        }
        _ => return Err("invalid"),
    };
    Ok(Message::Geo(op))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn update(site: &str, defaults: bool) -> Command {
        Command::Update {
            updated: 10,
            site: site.into(),
            mmdb: String::new(),
            defaults,
            confirmed: true,
        }
    }
    #[test]
    fn partial_geo_change_keeps_the_other_source_and_hides_private_fields() {
        let mut g = GeoState::default();
        g.meta.updated = 10;
        g.meta.mmdb_url = "https://qa.invalid/geo.mmdb?key=hidden".into();
        let summary = state(&g);
        assert_eq!(summary["mmdb"], true);
        assert!(!summary.to_string().contains("hidden"));
        let Ok(Message::Geo(GeoRequest::Update { site, mmdb })) =
            change(&g, update(" https://example.org/site ", false))
        else {
            panic!()
        };
        assert_eq!(site, "https://example.org/site");
        assert_eq!(mmdb, g.meta.mmdb_url);
        let Ok(Message::Geo(GeoRequest::Update { site, mmdb })) = change(&g, update("", true))
        else {
            panic!()
        };
        assert!(site.is_empty() && mmdb.is_empty());
        assert!(change(&g, update("http://qa.invalid", false)).is_err());
        assert!(change(&g, update("https://qa.invalid", true)).is_err());
    }

    #[test]
    fn geo_requires_confirmation_correct_version_and_an_idle_job() {
        let mut g = GeoState::default();
        let reset = |updated, confirmed| Command::Reset { updated, confirmed };
        assert!(change(&g, reset(0, true)).is_err());
        assert!(change(&g, update("", true)).is_err());
        g.meta.updated = 10;
        assert!(change(&g, reset(10, false)).is_err());
        assert!(change(&g, reset(9, true)).is_err());
        assert!(matches!(
            change(&g, reset(10, true)),
            Ok(Message::Geo(GeoRequest::Reset))
        ));
        assert!(
            serde_json::from_value::<Command>(
                json!({"action":"reset","updated":10,"confirmed":true,"path":"temp"})
            )
            .is_err()
        );
        g.busy = true;
        assert!(matches!(change(&g, reset(10, true)), Err("busy")));
        assert!(matches!(change(&g, update("", false)), Err("busy")));
    }
}
