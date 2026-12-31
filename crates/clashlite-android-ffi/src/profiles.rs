//! Subscription cards are public metadata. Links, credentials and filter settings
//! stay in the service even when the user edits a name or refresh interval.
use clashlite::{
    service::{Message, Status},
    session,
    subscriptions::{Batch, Card, HISTORY_KEPT, Operation, Quota, Version},
};
use serde_json::{Value, json};
use std::collections::HashSet;

pub(super) fn query<T>(
    read: impl FnOnce(async_channel::Sender<T>) -> Message,
) -> Result<T, &'static str> {
    query_with_timeout(read, 2)
}

pub(super) fn query_with_timeout<T>(
    read: impl FnOnce(async_channel::Sender<T>) -> Message,
    seconds: u64,
) -> Result<T, &'static str> {
    let (tx, rx) = async_channel::bounded(1);
    session::send(read(tx));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(seconds);
    loop {
        match rx.try_recv() {
            Ok(value) => return Ok(value),
            Err(async_channel::TryRecvError::Closed) => return Err("profile"),
            Err(_) if std::time::Instant::now() >= deadline => return Err("busy"),
            Err(_) => std::thread::sleep(std::time::Duration::from_millis(8)),
        }
    }
}

pub(super) fn history(id: u64) -> Result<Vec<Version>, &'static str> {
    query(|tx| Message::ReadHistory(id, tx))
}

fn valid_hash(version: &str) -> bool {
    version.len() == 64 && version.bytes().all(|c| c.is_ascii_hexdigit())
}

// Only send metadata. The service owns the snapshot and validates its hash at use.
pub(super) fn versions(history: &[Version]) -> Value {
    let mut seen = HashSet::new();
    let rows: Vec<_> = history
        .iter()
        .filter(|v| valid_hash(&v.id) && seen.insert(v.id.as_str()))
        .take(HISTORY_KEPT)
        .map(|v| {
            let kind = match v.kind.as_str() {
                "update" | "edit" | "restore" => v.kind.as_str(),
                _ => "unknown",
            };
            json!({"id":v.id,"at":v.at, "saved":v.saved, "nodes":v.nodes, "kind":kind})
        })
        .collect();
    json!({"rows":rows})
}

pub(super) fn check_version(history: &[Version], version: &str) -> Result<(), &'static str> {
    if valid_hash(version) && history.iter().take(HISTORY_KEPT).any(|v| v.id == version) {
        Ok(())
    } else {
        Err("profile")
    }
}

pub(super) fn copy_name(raw: &str) -> Result<String, &'static str> {
    clashlite::subscriptions::user_name(raw.to_owned()).map_err(|_| "profile_name")
}

pub(super) fn edit(
    card: &Card,
    name: &str,
    interval: Option<u32>,
) -> Result<Operation, &'static str> {
    let name = copy_name(name)?;
    if interval.is_some_and(|n| !card.remote || !(1..=10080).contains(&n)) {
        return Err("invalid");
    }
    Ok(Operation::Edit {
        id: card.id,
        name,
        source: None,
        via: card.via,
        interval,
        user_agent: card.user_agent.clone(),
        timeout_secs: card.timeout_secs,
        transform: None,
    })
}

pub(super) fn ids(s: &Status, ids: Vec<String>, remote: bool) -> Result<Vec<u64>, &'static str> {
    let mut seen = HashSet::new();
    if ids.is_empty() || ids.len() > s.library.cards.len() {
        return Err("profile");
    }
    ids.into_iter()
        .map(|key| {
            let c = super::api::card(s, &key)?;
            if (remote && !c.remote) || !seen.insert(c.id) {
                return Err("profile");
            }
            Ok(c.id)
        })
        .collect()
}

pub(super) fn outcome(batch: &Batch, id: u64) -> Option<&'static str> {
    if batch.failed.iter().any(|(key, _)| *key == id) {
        Some("failed")
    } else if batch.cancelled.contains(&id) {
        Some("cancelled")
    } else if batch.unchanged.contains(&id) {
        Some("unchanged")
    } else if batch.updated.contains(&id) {
        Some("updated")
    } else {
        None
    }
}

pub(super) fn row(c: &Card, batch: Option<&Batch>) -> Value {
    let q = Quota::from_usage(c.usage, clashlite::subscriptions::now());
    let quota = q.has_details().then(|| {
        json!({
            "used":q.used, "total":q.total, "remain":q.remain, "percent":q.percent,
            "nearLimit":q.near_limit, "expiryDate":q.expiry_date, "expired":q.expired,
            "ratio":q.remaining_ratio(),
        })
    });
    json!({
        "id":c.id.to_string(), "name":c.name, "active":c.active, "remote":c.remote,
        "enhanced":c.draft.as_ref().is_some_and(|(key,_)|key.starts_with("enhanced:")),
        "nodes":c.nodes, "updated":c.updated, "usage":c.usage, "quota":quota, "interval":c.interval,
        "outcome":batch.and_then(|b|outcome(b, c.id)), "missing":c.missing_targets.len(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn profile(id: u64, remote: bool) -> Card {
        serde_json::from_value(json!({
            "id":id, "name":"example", "origin":"private", "active":false, "remote":remote,
            "updated":100, "user_agent":"secret", "timeout_secs":45, "interval":120,
        }))
        .unwrap()
    }

    #[test]
    fn card_quota_keeps_unlimited_expiry_only_and_overdrawn_profiles_distinct() {
        use clashlite::subscriptions::Usage;
        let mut card = profile(1, true);
        assert!(row(&card, None)["quota"].is_null());
        card.usage = Some(Usage {
            upload: 5,
            download: 22,
            ..Default::default()
        });
        let quota = row(&card, None)["quota"].clone();
        assert_eq!(quota["used"], 27);
        assert_eq!(quota["total"], 0);
        assert_eq!(quota["nearLimit"], false);
        assert!(quota["expiryDate"].is_null());
        card.usage = Some(Usage {
            expire: Some(86400),
            ..Default::default()
        });
        let expired = row(&card, None)["quota"].clone();
        assert_eq!(expired["expiryDate"], "1970-01-02");
        assert_eq!(expired["expired"], true);
        card.usage = Some(Usage {
            upload: u64::MAX,
            download: 1,
            total: 1000,
            expire: None,
        });
        let quota = row(&card, None)["quota"].clone();
        assert_eq!(quota["used"], u64::MAX);
        assert_eq!(quota["percent"], 100);
        assert_eq!(quota["nearLimit"], true);
        assert_eq!(quota["remain"], 0);
        assert_eq!(quota["ratio"], 0.0);
    }

    #[test]
    fn only_current_history_entries_are_actionable() {
        let version = Version {
            id: "d".repeat(64),
            at: 0,
            saved: 42,
            nodes: Some(3),
            kind: "raw details".into(),
        };
        let other = "b".repeat(64);
        let list = [
            version.clone(),
            version.clone(),
            Version {
                id: "../hidden".into(),
                ..version.clone()
            },
        ];
        assert!(check_version(&list, &version.id).is_ok());
        assert!(check_version(&list, &other).is_err());
        assert!(check_version(&list, "../hidden").is_err());
        assert!(check_version(&[], &version.id).is_err());
        let data = versions(&list);
        assert_eq!(data["rows"].as_array().unwrap().len(), 1);
        assert_eq!(data["rows"][0]["kind"], "unknown");
        assert!(copy_name("  ").is_err());
        assert!(copy_name("a\nb").is_err());
        assert_eq!(copy_name(" 工作 ").unwrap(), "工作");
        assert!(copy_name(&"中".repeat(64)).is_ok());
        assert!(copy_name(&"x".repeat(65)).is_err());
    }

    #[test]
    fn interval_and_name_never_replace_the_source() {
        let c = profile(1, true);
        for value in [Some(1), Some(10080), None] {
            let Operation::Edit {
                source,
                interval,
                name,
                user_agent,
                timeout_secs,
                transform,
                ..
            } = edit(&c, " renamed ", value).unwrap()
            else {
                panic!()
            };
            assert_eq!(name, "renamed");
            assert!(source.is_none() && transform.is_none());
            assert_eq!(interval, value);
            assert_eq!(user_agent, c.user_agent);
            assert_eq!(timeout_secs, Some(45));
        }
        assert!(edit(&c, "x", Some(0)).is_err());
        assert!(edit(&c, "x", Some(10081)).is_err());
        assert!(edit(&profile(2, false), "x", Some(30)).is_err());
    }

    #[test]
    fn multi_selection_keeps_order_and_reports_only_outcomes() {
        let mut s = Status::default();
        s.library.cards = vec![profile(1, true), profile(2, false), profile(3, true)];
        let chosen = || vec!["3".to_owned(), "1".to_owned()];
        assert_eq!(ids(&s, chosen(), true).unwrap(), [3, 1]);
        assert!(ids(&s, vec!["2".into()], true).is_err());
        assert!(ids(&s, vec!["1".into(), "1".into()], false).is_err());
        assert!(ids(&s, vec!["4".into()], false).is_err());
        let batch = Batch {
            failed: vec![(1, "raw failure".into())],
            updated: vec![2],
            unchanged: vec![3],
            cancelled: vec![4],
        };
        let data = row(&s.library.cards[0], Some(&batch));
        assert_eq!(data["outcome"], "failed");
        assert_eq!(outcome(&batch, 2), Some("updated"));
        assert_eq!(outcome(&batch, 3), Some("unchanged"));
        assert_eq!(outcome(&batch, 4), Some("cancelled"));
        for secret in ["raw failure", "private", "secret"] {
            assert!(!data.to_string().contains(secret));
        }
    }
}
