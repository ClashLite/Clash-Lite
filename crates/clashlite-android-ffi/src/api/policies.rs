//! Original subscription rules keep their source scope and position. The UI
//! sends an index into one revision, never a substitute rule line.
use super::{Card, Operation, Result, Status, card, projected_page};
use clashlite::routing::{Routes, Rule, valid_field};
use serde_json::{Value, json};
use std::collections::HashMap;

pub(super) fn active<'a>(status: &'a Status, id: &str) -> Result<&'a Card> {
    let profile = card(status, id)?;
    if !profile.active {
        return Err("profile");
    }
    Ok(profile)
}

/// A cold cache is not a successful query with zero results. The Binder thread
/// only queues a read; the caller can resume after the rules revision advances.
pub(super) fn read(
    version: u64,
    render: impl FnOnce(&clashlite::session::RoutingView) -> Result<Value>,
) -> Result<Value> {
    let view = clashlite::session::routing_view();
    if version != view.version {
        return Err("stale");
    }
    if !view.rules.loaded {
        clashlite::session::send(clashlite::service::Message::ReadRules);
        return Ok(json!({"rules_pending":true,"revision":view.revision}));
    }
    render(&view)
}

pub(super) fn page(
    routes: &Routes,
    rules: &[Rule],
    search: &str,
    category: usize,
    changed: bool,
    offset: usize,
) -> Result<Value> {
    if category > 3 {
        return Err("invalid");
    }
    let q = search.trim().to_lowercase();
    let mut overrides = HashMap::new();
    for (key, value) in &routes.overrides {
        overrides.entry(key).or_insert(value.as_str());
    }
    let applied = |rule: &Rule| -> Option<&str> {
        rule.process()
            .and_then(|p| routes.apps.get(p).map(String::as_str))
            .or_else(|| overrides.get(rule).copied())
    };
    let items = rules.iter().enumerate().filter(|(_, rule)| {
        (category == 0 || category == rule.category)
            && (!changed || applied(rule).is_some())
            && (q.is_empty()
                || rule.scope.to_lowercase().contains(&q)
                || rule.line.to_lowercase().contains(&q)
                || applied(rule).is_some_and(|v| v.to_lowercase().contains(&q)))
    });
    let mut result = projected_page(items, offset, |(slot, rule)| {
        let mut chars = rule.line.chars();
        let mut line = chars.by_ref().take(900).collect::<String>();
        if chars.next().is_some() {
            line.push('…');
        }
        json!({"slot":slot,"line":line,"index":rule.index,"scope":rule.scope.chars().take(128).collect::<String>(),
            "original":rule.original_target().filter(|name|valid_field(name)),
            "process":rule.process(),"target":applied(rule)})
    });
    result["total"] = rules.len().into();
    Ok(result)
}

pub(super) fn retarget(
    profile: &Card,
    rules: &[Rule],
    slot: usize,
    target: Option<String>,
) -> Result<Operation> {
    let rule = rules.get(slot).ok_or("stale")?;
    if !profile.active
        || rule.original_target().is_none()
        || target.as_deref().is_some_and(|s| !valid_field(s))
    {
        return Err("invalid");
    }
    Ok(Operation::Retarget {
        id: profile.id,
        rule: rule.clone(),
        target,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn rule(i: usize, line: &str) -> Rule {
        Rule {
            scope: if i == 2 {
                "child".into()
            } else {
                String::new()
            },
            index: i,
            line: line.into(),
            category: 2,
        }
    }

    #[test]
    fn indexed_search_uses_original_slots_and_retains_flags_and_subrule_scope() {
        let mut p: Card = serde_json::from_value(json!({"id":9,"name":"qa","origin":"synthetic",
            "updated":42,"active":true,"remote":false}))
        .unwrap();
        let mut rules = vec![
            rule(1, "DOMAIN,example.test,DIRECT"),
            rule(2, "IP-CIDR6,2001:db8::/32,DIRECT,no-resolve"),
            rule(3, "PROCESS-NAME,app.clashlite.qa.alpha,Proxy"),
            rule(4, "AND,((NETWORK,TCP),(DST-PORT,443)),Proxy"),
        ];
        rules[1].category = 3;
        rules[2].category = 1;
        p.routes.overrides.push((rules[1].clone(), "US".into()));
        p.routes
            .apps
            .insert("app.clashlite.qa.alpha".into(), "App".into());
        let matches = page(&p.routes, &rules, "CHILD", 3, true, 0).unwrap();
        assert_eq!(matches["count"], 1);
        let item = &matches["rows"][0];
        assert_eq!(item["slot"], 1);
        assert_eq!(item["original"], "DIRECT");
        assert_eq!(item["target"], "US");
        let Operation::Retarget { rule, target, .. } =
            retarget(&p, &rules, 1, Some("JP".into())).unwrap()
        else {
            panic!()
        };
        assert_eq!(rule.scope, "child");
        assert_eq!(
            rule.retarget(&target.unwrap()).as_deref(),
            Some("IP-CIDR6,2001:db8::/32,JP,no-resolve")
        );
        let process = page(&p.routes, &rules, "app", 1, true, 0).unwrap();
        assert_eq!(process["rows"][0]["process"], "app.clashlite.qa.alpha");
        assert_eq!(process["rows"][0]["target"], "App");
        assert!(retarget(&p, &rules, 2, Some("JP".into())).is_err());
        assert!(retarget(&p, &rules, 3, Some("JP".into())).is_err());
        assert!(retarget(&p, &rules, 4, None).is_err());
        assert!(retarget(&p, &rules, 0, Some("DIRECT,REJECT".into())).is_err());
        assert!(matches!(
            retarget(&p, &rules, 1, None),
            Ok(Operation::Retarget { target: None, .. })
        ));
    }

    #[test]
    fn long_uneditable_lines_do_not_overflow_or_hide_the_next_page() {
        let long = "🌐".repeat(1500);
        let rules: Vec<_> = (0..1200)
            .map(|n| rule(n + 1, &format!("UNSUPPORTED,{long},{n}")))
            .collect();
        let routes = Routes::default();
        let first = page(&routes, &rules, "", 0, false, 0).unwrap();
        let rows = first["rows"].as_array().unwrap();
        assert!(first.to_string().len() < crate::api::LIMIT);
        assert_eq!(first["count"], 1200);
        assert_eq!(
            page(&routes, &rules, "", 0, false, rows.len()).unwrap()["rows"][0]["slot"],
            rows.len()
        );
    }
}
