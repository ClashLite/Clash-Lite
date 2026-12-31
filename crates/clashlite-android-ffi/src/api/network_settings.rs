use super::{Message, MobileMaintenance, Phase, Result, Status};
use clashlite::{dns, features::network::AdvancedDns, preferences::Change};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Draft {
    custom: bool,
    secure: Option<bool>,
    nameserver: String,
    fallback: String,
    advanced: Option<Box<AdvancedDns>>,
    policy: Option<String>,
    fake_ip: Option<bool>,
    fake_ip_filter: Option<String>,
    revision: Option<u64>,
}

/// Validate an entry or a pasted list with the same parser used on save.
/// Only return positions and limits. Resolver URLs may contain private paths.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Entries {
    field: Field,
    text: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Field {
    Primary,
    Fallback,
    Policy,
    Filter,
}

impl Entries {
    pub(super) fn check(self) -> Value {
        let servers = matches!(self.field, Field::Primary | Field::Fallback);
        let policy = matches!(self.field, Field::Policy);
        let max = if servers {
            dns::MAX_SERVERS
        } else {
            dns::MAX_POLICIES
        };
        let mut count = 0;
        for entry in self
            .text
            .split(|c: char| c == ';' || c == '\n' || (!policy && (c == ',' || c.is_whitespace())))
            .map(str::trim)
            .filter(|e| !e.is_empty())
        {
            count += 1;
            let valid = match self.field {
                Field::Primary | Field::Fallback => dns::parse_servers(entry).is_ok(),
                Field::Policy => dns::parse_policy(entry).is_ok(),
                Field::Filter => dns::parse_filter(entry).is_ok(),
            };
            if count > max || !valid {
                return json!({"invalid":count, "overflow":count > max});
            }
        }
        if count == 0 && matches!(self.field, Field::Primary) {
            return json!({"invalid":1});
        }
        json!({"count":count})
    }
}

pub(super) fn form(s: &Status) -> Value {
    editor(&s.dns, s.prefs.secure_dns, s.prefs.ipv6)
}

fn editor(saved: &dns::Settings, secure: bool, ipv6: bool) -> Value {
    json!({
        "revision": saved.revision(secure), "custom":saved.custom, "secure":secure && !saved.custom, "ipv6":ipv6,
        "secure_upstreams":dns::SECURE_UPSTREAMS, "builtin_filter":dns::FAKE_IP_FILTER,
        "max_servers":dns::MAX_SERVERS, "max_policies":dns::MAX_POLICIES,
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
    if draft.custom && draft.secure == Some(true) {
        return Err("dns_invalid");
    }
    if draft
        .revision
        .is_some_and(|id| id != s.dns.revision(s.prefs.secure_dns))
    {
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
    let secure = draft.secure;
    let revision = draft.revision;
    let settings = candidate(s, draft)?;
    // A draft can fit while the normalized form plus presets exceeds Binder's
    // reply limit. Never accept an edit that the user cannot reopen.
    let display = editor(
        &settings,
        secure.unwrap_or(s.prefs.secure_dns),
        s.prefs.ipv6,
    );
    if display.to_string().len() + 128 > super::LIMIT {
        return Err("too_large");
    }
    match secure {
        Some(preset) => Ok(Message::MobileDnsMode(
            revision.ok_or("dns_stale")?,
            preset,
            settings,
        )),
        None => Ok(Message::Dns(settings)),
    }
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
    fn encrypted_edits_are_atomic_and_guard_both_stored_preferences() {
        let mut s = base();
        let follow = form(&s);
        assert_eq!(follow["max_servers"], 8);
        assert_eq!(follow["max_policies"], 64);
        assert_eq!(follow["builtin_filter"], json!(dns::FAKE_IP_FILTER));
        assert_eq!(follow["secure_upstreams"], json!(dns::SECURE_UPSTREAMS));
        let mut edit = message();
        edit["secure"] = false.into();
        assert!(matches!(save(&s, draft(edit.clone())), Err("dns_stale")));
        edit["revision"] = follow["revision"].clone();
        s.prefs.secure_dns = true;
        assert!(matches!(save(&s, draft(edit.clone())), Err("dns_stale")));
        edit["revision"] = form(&s)["revision"].clone();
        edit["secure"] = true.into();
        assert!(matches!(save(&s, draft(edit.clone())), Err("dns_invalid")));
        edit["secure"] = false.into();
        let Message::MobileDnsMode(revision, false, saved) = save(&s, draft(edit)).unwrap() else {
            panic!()
        };
        assert_eq!(revision, s.dns.revision(true));
        s.dns = saved.clone();
        assert!(s.dns.custom && s.prefs.secure_dns);
        let legacy = form(&s);
        assert_eq!(legacy["secure"], false);
        for secure in [true, false] {
            // Never replace the saved content with an unfinished hidden draft.
            let other = json!({"op":"save_dns","revision":legacy["revision"],
                "custom":false,"secure":secure,"nameserver":"invalid","fallback":"",
                "policy":"not done","fake_ip_filter":"oops!"});
            let Message::MobileDnsMode(_, flag, keep) = save(&s, draft(other)).unwrap() else {
                panic!()
            };
            assert_eq!(flag, secure);
            assert_eq!(
                keep,
                dns::Settings {
                    custom: false,
                    ..saved.clone()
                }
            );
        }
    }

    #[test]
    fn reject_an_edit_that_would_overflow_the_next_binder_reply() {
        // 64 valid policies, each with four legal long resolver URLs. Tune
        // the last part so the request fits but the expanded form would not.
        let mut data = message();
        let server = format!("https://dns.test/{}", "a".repeat(235));
        let list = vec![server; 4].join(",");
        let policies = (0..dns::MAX_POLICIES)
            .map(|i| format!("+.{i}.t={list}"))
            .collect::<Vec<_>>()
            .join(";");
        assert!(dns::parse_policy(&policies).is_ok());
        data["policy"] = policies.into();
        assert!(data.to_string().len() < super::super::LIMIT);
        assert!(matches!(save(&base(), draft(data)), Err("too_large")));
    }

    #[test]
    fn entry_checks_report_positions_without_echoing_private_addresses() {
        let check = |field: &str, text: &str| {
            let data = json!({"op":"check_dns_entries", "field":field, "text":text});
            let super::super::Call::CheckDnsEntries(entries) =
                serde_json::from_value(data).unwrap()
            else {
                panic!()
            };
            entries.check()
        };
        assert_eq!(check("primary", "")["invalid"], 1);
        assert_eq!(check("fallback", "")["count"], 0);
        assert_eq!(check("primary", &"127.0.0.1 ".repeat(8))["count"], 8);
        assert_eq!(
            check("fallback", &"system,".repeat(9)),
            json!({"invalid":9,"overflow":true})
        );
        let policy = "+.test=https://dns.test/q?token=secret; \ngeosite:cn=system,127.0.0.1";
        assert_eq!(check("policy", policy), json!({"count":2}));
        assert_eq!(
            check("policy", &format!("{policy}; bad name=system")),
            json!({"invalid":3,"overflow":false})
        );
        assert_eq!(check("policy", &"+.test=system;".repeat(64))["count"], 64);
        assert_eq!(check("policy", &"+.test=system;".repeat(65))["invalid"], 65);
        assert_eq!(check("filter", "*.lan bad?")["invalid"], 2);
        assert_eq!(
            check("policy", "+.test=system;invalid..team.test=system"),
            json!({"invalid":2,"overflow":false})
        );
        assert_eq!(
            check("filter", "*.lan +..local"),
            json!({"invalid":2,"overflow":false})
        );
        assert_eq!(check("filter", &"*.lan ".repeat(65))["invalid"], 65);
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
