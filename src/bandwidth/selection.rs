//! A test applies to the reviewed subscription, member list and routing session.
//! A completed chart can survive a manual choice within that same list.
use super::Report;
use crate::{
    proxy::{Group, ProxyMode, Snapshot},
    service::Status,
};
use std::hash::{DefaultHasher, Hash, Hasher};

fn fingerprint(value: impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Review {
    session: u64,
    members: u64,
    choice: u64,
}

fn session(status: &Status) -> u64 {
    let profile = status
        .library
        .cards
        .iter()
        .find(|c| c.active)
        .map(|c| (c.id, c.updated));
    // A profile label may be changed or shared by several sources.
    let legacy = profile.is_none().then_some(status.yaml.as_str());
    fingerprint((
        status.core_generation,
        status.started_at,
        profile,
        legacy,
        status.network.tun(),
    ))
}

fn members(group: &Group) -> u64 {
    fingerprint((&group.name, &group.kind, &group.members))
}

fn choice(mode: ProxyMode, group: &Group, snapshot: &Snapshot) -> u64 {
    // A fallback may keep serving B while the requested pin changes from A to C.
    fingerprint((
        mode.as_str(),
        &group.now,
        group.fixed,
        snapshot.fixed_targets.get(&group.name),
    ))
}

impl Review {
    pub fn new(status: &Status, group: &Group, snapshot: &Snapshot) -> Self {
        Self {
            session: session(status),
            members: members(group),
            choice: choice(status.mode, group, snapshot),
        }
    }

    /// Opaque in-process correlation only. Never persist the UI confirmation.
    pub fn key(self) -> String {
        fingerprint((self.session, self.members, self.choice)).to_string()
    }

    pub(super) fn revision(self) -> u64 {
        fingerprint((self.session, self.members))
    }

    pub(super) fn unchanged(self, mode: ProxyMode, group: &Group, snapshot: &Snapshot) -> bool {
        self.members == members(group) && self.choice == choice(mode, group, snapshot)
    }
}

impl Report {
    pub fn matches(&self, status: &Status, group: &Group) -> bool {
        self.group == group.name
            && self.revision == Some(fingerprint((session(status), members(group))))
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chart_tracks_only_its_session_and_member_list() {
        let mut status = Status {
            core_generation: 14,
            ..Default::default()
        };
        let group = Group {
            name: "users".into(),
            kind: "Fallback".into(),
            now: "b".into(),
            members: vec!["a".into(), "b".into(), "c".into()],
            fixed: true,
        };
        let mut snapshot = Snapshot::default();
        snapshot
            .fixed_targets
            .insert(group.name.clone(), "a".into());
        let before = Review::new(&status, &group, &snapshot);
        let report = Report {
            group: group.name.clone(),
            revision: Some(before.revision()),
            ..Default::default()
        };
        assert!(report.matches(&status, &group));
        assert!(before.unchanged(status.mode, &group, &snapshot));

        // A new pin may keep exactly the same live fallback. Preserve the figures,
        // but never auto-select over that new preference.
        snapshot
            .fixed_targets
            .insert(group.name.clone(), "c".into());
        assert!(!before.unchanged(status.mode, &group, &snapshot));
        assert!(report.matches(&status, &group));
        snapshot
            .fixed_targets
            .insert(group.name.clone(), "a".into());
        assert!(!before.unchanged(ProxyMode::Global, &group, &snapshot));
        for case in 0..4 {
            let mut changed = group.clone();
            match case {
                0 => changed.name = "elsewhere".into(),
                1 => changed.kind = "Selector".into(),
                2 => changed.members.swap(0, 1),
                _ => changed.members[1] = "other".into(),
            }
            assert!(!report.matches(&status, &changed));
            assert!(!before.unchanged(status.mode, &changed, &snapshot));
        }
        status.core_generation += 1;
        assert!(!report.matches(&status, &group));
    }
}
