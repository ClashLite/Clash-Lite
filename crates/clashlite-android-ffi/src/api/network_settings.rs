use super::{Message, MobileMaintenance, Phase, Result, Status};
use clashlite::{dns, features::network::AdvancedDns, preferences::Change};
use serde::Deserialize;
use serde_json::{Value, json};
use std::hash::{DefaultHasher, Hash, Hasher};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Draft {
    custom: bool,
    nameserver: String,
    fallback: String,
    advanced: Option<Box<AdvancedDns>>,
    policy: Option<String>,
    fake_ip: Option<bool>,
    fake_ip_filter: Option<String>,
    revision: Option<u64>,
}

// A backup or migration can replace settings while the dialog is still open.
// Compare the whole DNS object, including advanced fields that are not editable.
fn revision(settings: &dns::Settings) -> u64 {
    let mut hash = DefaultHasher::new();
    serde_json::to_vec(settings)
        .unwrap_or_default()
        .hash(&mut hash);
    hash.finish() & i64::MAX as u64
}

pub(super) fn form(s: &Status) -> Value {
    let saved = &s.dns;
    json!({
        "revision": revision(saved), "custom":saved.custom, "ipv6":s.prefs.ipv6,
        "nameserver":dns::format_servers(&saved.nameserver),
        "fallback":dns::format_servers(&saved.fallback),
        "policy":dns::format_policy(&saved.policy),
        "fake_ip":saved.android_fake_ip(), "advanced":AdvancedDns::read(saved),
        "fake_ip_filter":dns::format_filter(&saved.fake_ip_filter)
    })
}

pub(super) fn ready(s: &Status) -> Result<()> {
    if s.library.busy
        || s.tun_authorizing
        || s.proxy_authorizing
        || s.recovery
        || !matches!(s.phase, Phase::Idle | Phase::Running)
    {
        return Err("busy");
    }
    Ok(())
}

fn candidate(s: &Status, draft: Draft) -> Result<dns::Settings> {
    ready(s)?;
    if draft.revision.is_some_and(|id| id != revision(&s.dns)) {
        return Err("dns_stale");
    }
    let mut next = s.dns.clone();
    next.custom = draft.custom;
    if next.custom {
        if let Some(fake_ip) = draft.fake_ip {
            next.fake_ip = fake_ip;
            next.explicit_mode = true;
        }
        next = next
            .edited(
                &draft.nameserver,
                &draft.fallback,
                draft.policy.as_deref(),
                draft.fake_ip_filter.as_deref(),
            )
            .map_err(|_| "dns_invalid")?;
        if let Some(extra) = draft.advanced {
            next = extra.apply(next)?;
        } else if next.advanced.is_some() {
            // Older clients send only the simple fields.
            next = AdvancedDns::read(&next).apply(next)?;
        }
    }
    Ok(next)
}

pub(super) fn preview(s: &Status, draft: Draft) -> Result<Value> {
    let next = candidate(s, draft)?;
    clashlite::core::mobile_dns_preview(&s.prefs, &next).map_err(|_| "dns_invalid")
}

pub(super) fn save(s: &Status, draft: Draft) -> Result<Message> {
    candidate(s, draft).map(Message::Dns)
}

pub(super) fn change(s: &Status, change: Change) -> Result<Message> {
    ready(s)?;
    if matches!(change, Change::SecureDns(_)) && s.dns.custom {
        return Err("dns_stale");
    }
    if matches!(change, Change::Fallback(_)) && s.mobile_port_locked() {
        return Err("busy");
    }
    Ok(Message::Set(change))
}

pub(super) fn maintenance(
    s: &Status,
    action: MobileMaintenance,
    confirm: Option<u64>,
) -> Result<Value> {
    let revision = action.revision(s).ok_or("busy")?;
    if let Some(confirm) = confirm {
        if confirm != revision {
            return Err("maintenance_stale");
        }
        return Ok(super::send(Message::MobileMaintenance(action, revision)));
    }
    let plan = clashlite::commands::repair_plan(s);
    Ok(json!({"revision":revision, "reset_dns":plan.dns, "restart":plan.restart}))
}

pub(super) fn flush(s: &Status) -> Result<Message> {
    if s.phase != Phase::Running {
        return Err("offline");
    }
    ready(s)?;
    Ok(Message::FlushDns)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> Status {
        Status {
            phase: Phase::Idle,
            ..Status::default()
        }
    }

    fn draft(payload: Value) -> Draft {
        match serde_json::from_value::<super::super::Call>(payload).unwrap() {
            super::super::Call::SaveDns(draft) => draft,
            _ => panic!("unexpected operation"),
        }
    }

    fn message() -> Value {
        json!({"op":"save_dns","custom":true,"nameserver":"tcp://127.0.0.1:19284",
            "fallback":"192.0.2.2", "fake_ip":false, "fake_ip_filter":"*.lan, +.private.test",
            "policy":"+.corp.test=192.0.2.1,192.0.2.2; geosite:cn=192.0.2.3"})
    }

    fn advanced_message() -> Value {
        let mut msg = message();
        msg["policy"] = json!("+.qa.test=127.0.0.1:15057");
        msg["fake_ip"] = true.into();
        msg["advanced"] = json!({"bootstrap":"127.0.0.1:15058","proxy":"127.0.0.1:15059",
        "direct":"127.0.0.1:15060","respect_rules":true,"fake_range":"198.19.0.1/16",
        "geoip":true,"country":"JP","cidr":"198.51.100.0/24, 2001:db8::/32","domains":"+.blocked.test"});
        msg
    }

    #[test]
    fn mobile_advanced_uses_the_shared_writer_without_serializing_hosts() {
        let mut s = base();
        let msg = advanced_message();
        let result = preview(&s, draft(msg.clone())).unwrap();
        assert_eq!(result["mode"], "fake-ip");
        for key in [
            "nameserver",
            "policies",
            "fallback",
            "bootstrap",
            "proxy",
            "direct",
            "domains",
        ] {
            assert_eq!(result[key], 1, "{key}: {result}");
        }
        assert_eq!(result["cidr"], 2);
        assert_eq!(result["respect"], true);
        assert_eq!(result["follow"], true);
        assert_eq!(result["geoip"], true);
        for secret in [
            "127.0.",
            "qa.test",
            "blocked.test",
            "dns-hijack",
            "listen",
            "tun",
        ] {
            assert!(!result.to_string().contains(secret));
        }
        assert!(!s.dns.custom);
        let Message::Dns(saved) = save(&s, draft(msg.clone())).unwrap() else {
            panic!()
        };
        assert_eq!(saved.advanced.as_ref().unwrap()["ipv6"], Value::Null);
        s.dns = saved;
        assert_eq!(form(&s)["advanced"], msg["advanced"]);
        let old_client = json!({"op":"save_dns","custom":true,"nameserver":"127.0.0.1:15555","fallback":"","fake_ip":false});
        let Message::Dns(changed) = save(&s, draft(old_client.clone())).unwrap() else {
            panic!()
        };
        let saved = changed.advanced.as_ref().unwrap();
        assert_eq!(saved["dns"]["nameserver"][0], "127.0.0.1:15555");
        assert_eq!(saved["dns"]["direct_nameserver"][0], "127.0.0.1:15060");
        assert_eq!(saved["dns"]["enhanced_mode"], "redir-host");
        assert_eq!(preview(&s, draft(old_client)).unwrap()["filter"], 0);
        let mut bad = msg;
        bad["revision"] = json!(0);
        assert_eq!(preview(&s, draft(bad)), Err("dns_stale"));
    }

    #[test]
    fn resetting_mobile_options_restores_automatic_bootstrap_but_keeps_other_settings() {
        let mut s = base();
        let Message::Dns(saved) = save(&s, draft(advanced_message())).unwrap() else {
            panic!()
        };
        s.dns = saved;
        let mut reset = message();
        reset["advanced"] = form(&base())["advanced"].clone();
        reset["nameserver"] = json!("https://bootstrap.invalid/query");
        let view = preview(&s, draft(reset.clone())).unwrap();
        assert_eq!(view["bootstrap"], 1);
        assert_eq!(view["respect"], false);
        assert_eq!(view["proxy"], 0);
        let Message::Dns(simple) = save(&s, draft(reset.clone())).unwrap() else {
            panic!()
        };
        assert!(simple.advanced.is_none());
        assert!(!simple.fake_ip);
        assert_eq!(simple.fallback, ["192.0.2.2"]);

        // An imported desktop document can have an explicit IPv6 setting or
        // custom TUN values outside the subset this mobile form owns.
        reset["nameserver"] = json!("127.0.0.1:1053");
        for (field, value) in [("ipv6", json!(false)), ("mtu", json!(1450))] {
            let mut imported = s.dns.clone();
            let doc = imported.advanced.as_mut().unwrap();
            if field == "ipv6" {
                doc["ipv6"] = value.clone();
            } else {
                doc["tun"]["mtu"] = value.clone();
            }
            let mut owner = base();
            owner.dns = imported;
            let Message::Dns(saved) = save(&owner, draft(reset.clone())).unwrap() else {
                panic!()
            };
            let doc = saved.advanced.unwrap();
            assert_eq!(doc["dns"]["respect_rules"], false);
            let actual = if field == "ipv6" {
                &doc["ipv6"]
            } else {
                &doc["tun"]["mtu"]
            };
            assert_eq!(actual, &value);
        }
    }

    #[test]
    fn mobile_preview_and_save_reject_identical_conflicts_and_ignore_no_host_keys() {
        let s = base();
        for (key, value, code) in [
            ("proxy", "", "dns_respect"),
            ("bootstrap", "https://secret.invalid/path", "dns_bootstrap"),
            ("fake_range", "198.18.1.1/31", "dns_range"),
            ("fake_range", "172.19.0.1/24", "dns_range"),
            ("fake_range", "127.0.0.1/16", "dns_range"),
            ("domains", "<invalid>", "dns_filter"),
            ("cidr", "198.51.100.0/42", "dns_filter"),
            ("country", "123", "dns_filter"),
        ] {
            let mut msg = advanced_message();
            msg["advanced"][key] = json!(value);
            assert_eq!(preview(&s, draft(msg.clone())), Err(code), "{key}");
            assert_eq!(save(&s, draft(msg)).err(), Some(code), "{key}");
        }
        let mut msg = advanced_message();
        msg["advanced"]["tun"] = json!({"enable":true});
        assert!(serde_json::from_value::<super::super::Call>(msg).is_err());
        let mut msg = advanced_message();
        msg["advanced"]["bootstrap"] = json!("");
        msg["nameserver"] = json!("https://secret.invalid/path");
        assert_eq!(preview(&s, draft(msg.clone())), Err("dns_bootstrap"));
        msg["advanced"] = form(&s)["advanced"].clone();
        assert_eq!(preview(&s, draft(msg)).unwrap()["bootstrap"], 1);
    }

    #[test]
    fn dns_editor_round_trips_split_policy_exceptions_and_explicit_real_ip() {
        let mut status = base();
        assert_eq!(form(&status)["fake_ip"], true);
        let Message::Dns(saved) = save(&status, draft(message())).unwrap() else {
            panic!()
        };
        assert_eq!(saved.policy[0].1.len(), 2);
        assert_eq!(saved.fake_ip_filter.len(), 2);
        assert_eq!(saved.policy[1].0, "geosite:cn");
        status.dns = serde_json::from_value(serde_json::to_value(saved).unwrap()).unwrap();
        let view = form(&status);
        for key in [
            "nameserver",
            "fallback",
            "policy",
            "fake_ip_filter",
            "fake_ip",
        ] {
            assert_eq!(view[key], message()[key]);
        }
        let old = json!({"op":"save_dns","custom":true,"nameserver":"192.0.2.14","fallback":""});
        let Message::Dns(edited) = save(&status, draft(old)).unwrap() else {
            panic!()
        };
        assert_eq!(edited.fake_ip_filter, status.dns.fake_ip_filter);
        assert_eq!(edited.policy, status.dns.policy);
        assert!(!edited.android_fake_ip());
    }

    #[test]
    fn disabling_custom_keeps_the_whole_saved_configuration_and_rejects_stale_edits() {
        let mut status = base();
        let mut payload = message();
        payload["revision"] = form(&status)["revision"].clone();
        let Message::Dns(saved) = save(&status, draft(payload.clone())).unwrap() else {
            panic!()
        };
        status.dns = saved.clone();
        assert!(matches!(save(&status, draft(payload)), Err("dns_stale")));
        let Message::Dns(disabled) = save(
            &status,
            draft(json!({"op":"save_dns",
            "custom":false, "nameserver":"", "fallback":""})),
        )
        .unwrap() else {
            panic!()
        };
        assert_eq!(
            disabled,
            dns::Settings {
                custom: false,
                ..saved
            }
        );
    }

    #[test]
    fn invalid_advanced_inputs_use_the_same_limits_as_the_desktop_editor() {
        for (field, input) in [
            ("nameserver", "".to_string()),
            ("fallback", "https://user@dns.test/q".to_string()),
            ("policy", "no-equals".to_string()),
            ("policy", "bad host=192.0.2.1".to_string()),
            ("policy", "+.a.test=192.0.2.1;".repeat(65)),
            ("fake_ip_filter", "*.test,".repeat(65)),
        ] {
            let mut data = message();
            data[field] = input.into();
            assert!(
                matches!(save(&base(), draft(data)), Err("dns_invalid")),
                "{field}"
            );
        }
        let mut extra = message();
        extra["listen"] = "0.0.0.0:53".into();
        assert!(serde_json::from_value::<super::super::Call>(extra).is_err());
    }

    #[test]
    fn custom_dns_prevents_overwriting_the_remembered_secure_preset() {
        let mut s = base();
        assert!(matches!(
            change(&s, Change::SecureDns(true)),
            Ok(Message::Set(Change::SecureDns(true)))
        ));
        s.dns.custom = true;
        assert!(matches!(
            change(&s, Change::SecureDns(false)),
            Err("dns_stale")
        ));
        s.proxy_authorizing = true;
        assert!(matches!(change(&s, Change::AutoRestart(true)), Err("busy")));
    }

    #[test]
    fn mobile_maintenance_needs_an_unchanged_confirmation() {
        let mut s = base();
        let reset = MobileMaintenance::Reset;
        let preview = maintenance(&s, reset, None).unwrap();
        assert!(preview.get("accepted").is_none());
        s.prefs.ipv6 = !s.prefs.ipv6;
        assert_eq!(
            maintenance(&s, reset, preview["revision"].as_u64()),
            Err("maintenance_stale")
        );
        s.phase = Phase::Running;
        assert_eq!(maintenance(&s, reset, None), Err("busy"));
    }

    #[test]
    fn network_actions_respect_offline_busy_recovery_and_listener_state() {
        let mut s = base();
        assert!(matches!(flush(&s), Err("offline")));
        assert!(matches!(
            change(&s, Change::Fallback(false)),
            Ok(Message::Set(Change::Fallback(false)))
        ));
        s.phase = Phase::Running;
        assert!(matches!(change(&s, Change::Fallback(true)), Err("busy")));
        assert!(matches!(
            change(&s, Change::Sniffer(true)),
            Ok(Message::Set(Change::Sniffer(true)))
        ));
        assert!(matches!(flush(&s), Ok(Message::FlushDns)));
        s.library.busy = true;
        assert!(matches!(flush(&s), Err("busy")));
        s.library.busy = false;
        s.recovery = true;
        assert!(matches!(save(&s, draft(message())), Err("busy")));
        s.recovery = false;
        s.phase = Phase::Starting;
        assert!(matches!(change(&s, Change::Ipv6(true)), Err("busy")));
    }
}
