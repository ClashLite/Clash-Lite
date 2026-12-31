//! One automatic latency probe for the actual VPN exit, shared by all UI bindings.
use clashlite::{
    proxy::Snapshot,
    service::{Message, Status},
};

#[derive(Default)]
pub(crate) struct ExitProbe {
    last: Option<(u64, u64, String)>,
}

impl ExitProbe {
    pub(crate) fn next(
        &mut self,
        status: &Status,
        profile: u64,
        snapshot: &Snapshot,
        name: &str,
    ) -> Option<Message> {
        if status.tun_authorizing
            || status.library.busy
            || status.testing()
            || status.mode != snapshot.mode
            || status.core_generation == 0
        {
            return None;
        }
        let node = snapshot.nodes.get(name).filter(|n| n.is_endpoint())?;
        let same_session = self.last.as_ref().is_some_and(|(id, generation, _)| {
            *id == profile && *generation == status.core_generation
        });
        if same_session && self.last.as_ref().is_some_and(|(_, _, prev)| prev == name) {
            return None;
        }
        // A connection gets a fresh reading. Reuse successful measurements on
        // subsequent switches, including automatic failover back to a known exit.
        self.last = Some((profile, status.core_generation, name.into()));
        if same_session && node.delay.is_some_and(|ms| ms > 0) {
            return None;
        }
        Some(Message::MobileExitDelay {
            profile,
            core_generation: status.core_generation,
            node: name.into(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clashlite::proxy::{Group, Node, ProxyMode};

    fn snapshot() -> Snapshot {
        Snapshot {
            groups: vec![
                Group {
                    name: "Pool".into(),
                    kind: "LoadBalance".into(),
                    now: "A".into(),
                    ..Default::default()
                },
                Group {
                    name: "Pick".into(),
                    kind: "Selector".into(),
                    now: "Auto".into(),
                    ..Default::default()
                },
                Group {
                    name: "Auto".into(),
                    kind: "URLTest".into(),
                    now: "B".into(),
                    ..Default::default()
                },
            ],
            nodes: [
                ("A", "Socks5"),
                ("B", "HTTP"),
                ("DIRECT", "Direct"),
                ("REJECT", "Reject"),
                ("Pick", "Selector"),
                ("Auto", "URLTest"),
                ("Provider", "Compatible"),
            ]
            .into_iter()
            .map(|(name, kind)| {
                (
                    name.into(),
                    Node {
                        kind: kind.into(),
                        ..Default::default()
                    },
                )
            })
            .collect(),
            ..Default::default()
        }
    }

    #[test]
    fn measures_nested_live_exit_once_even_on_timeout_then_follows_changes() {
        let mut probe = ExitProbe::default();
        let mut status = Status {
            core_generation: 1,
            ..Default::default()
        };
        let mut snap = snapshot();
        let exit = crate::api::selected_exit(&snap, ProxyMode::Rule).unwrap();
        assert_eq!(exit, "B");
        let read =
            |m| matches!(m, Some(Message::MobileExitDelay { profile: 7, node, .. }) if node == "B");
        assert!(read(probe.next(&status, 7, &snap, &exit)));
        assert!(probe.next(&status, 7, &snap, &exit).is_none());
        snap.nodes.get_mut("B").unwrap().delay = Some(0);
        assert!(probe.next(&status, 7, &snap, &exit).is_none());
        snap.groups[2].now = "A".into();
        let next = crate::api::selected_exit(&snap, ProxyMode::Rule).unwrap();
        assert!(matches!(probe.next(&status, 7, &snap, &next),
            Some(Message::MobileExitDelay { node, .. }) if node == "A"));
        snap.nodes.get_mut("B").unwrap().delay = Some(12);
        assert!(probe.next(&status, 7, &snap, "B").is_none());
        status.core_generation += 1;
        assert!(read(probe.next(&status, 7, &snap, "B")));
        assert!(probe.next(&status, 8, &snap, "B").is_some());
    }

    #[test]
    fn skips_policies_aliases_and_busy_windows_without_consuming_the_next_probe() {
        let snap = snapshot();
        let mut probe = ExitProbe::default();
        let mut status = Status {
            core_generation: 1,
            ..Default::default()
        };
        for invalid in [
            "", "DIRECT", "REJECT", "Pick", "Auto", "Provider", "removed",
        ] {
            assert!(probe.next(&status, 1, &snap, invalid).is_none());
        }
        status.delay_group = Some("Other".into());
        assert!(probe.next(&status, 1, &snap, "B").is_none());
        status.delay_group = None;
        status.bandwidth.running = true;
        assert!(probe.next(&status, 1, &snap, "B").is_none());
        status.bandwidth.running = false;
        status.tun_authorizing = true;
        assert!(probe.next(&status, 1, &snap, "B").is_none());
        status.tun_authorizing = false;
        assert!(probe.next(&status, 1, &snap, "B").is_some());
    }
}
