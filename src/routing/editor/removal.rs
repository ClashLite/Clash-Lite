//! A deletion preview and the corresponding edit must see the same dependencies.
//! Empty groups disappear, chains require every hop, and ordinary groups keep
//! any remaining members. Follow references iteratively even for deep imports.
use super::{Chain, Custom, Group, HashMap, HashSet};
use crate::routing::Routes;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct References {
    pub rules: usize,
    pub groups: usize,
    pub chains: usize,
}

impl References {
    pub fn any(self) -> bool {
        self.rules + self.groups + self.chains > 0
    }
}

#[derive(Debug)]
pub struct Removal {
    removed: HashSet<String>,
    pub references: References,
}

impl Removal {
    /// The root is the group or chain named in the confirmation. The summary
    /// counts other affected items once, including groups that survive edits.
    pub fn plan(root: &str, rules: &[Custom], groups: &[Group], chains: &[Chain]) -> Self {
        enum Dependent<'a> {
            Group(usize),
            Chain(&'a str),
        }
        let mut parents: HashMap<&str, Vec<Dependent>> = HashMap::new();
        let mut remaining = Vec::with_capacity(groups.len());
        for (index, group) in groups.iter().enumerate() {
            remaining.push(group.members.len());
            for member in &group.members {
                parents
                    .entry(member)
                    .or_default()
                    .push(Dependent::Group(index));
            }
        }
        for chain in chains {
            for hop in &chain.hops {
                parents
                    .entry(hop)
                    .or_default()
                    .push(Dependent::Chain(&chain.name));
            }
        }
        let mut removed = HashSet::new();
        let mut pending = vec![root];
        while let Some(name) = pending.pop() {
            if !removed.insert(name) {
                continue;
            }
            for parent in parents.remove(name).unwrap_or_default() {
                match parent {
                    Dependent::Group(index) => {
                        remaining[index] -= 1;
                        if remaining[index] == 0 {
                            pending.push(&groups[index].name);
                        }
                    }
                    Dependent::Chain(name) => pending.push(name),
                }
            }
        }
        let references = References {
            rules: rules
                .iter()
                .filter(|r| removed.contains(r.target.as_str()))
                .count(),
            groups: groups
                .iter()
                .zip(remaining)
                .filter(|(g, left)| g.name != root && g.members.len() != *left)
                .count(),
            chains: chains
                .iter()
                .filter(|c| c.name != root && removed.contains(c.name.as_str()))
                .count(),
        };
        Self {
            removed: removed.into_iter().map(str::to_owned).collect(),
            references,
        }
    }

    pub fn blocked_by(&self, routes: &Routes) -> bool {
        routes.external_targets().any(|t| self.removed.contains(t))
    }

    pub fn apply(&self, rules: &mut Vec<Custom>, groups: &mut Vec<Group>, chains: &mut Vec<Chain>) {
        rules.retain(|r| !self.removed.contains(&r.target));
        groups.retain_mut(|g| {
            if self.removed.contains(&g.name) {
                return false;
            }
            g.members.retain(|m| !self.removed.contains(m));
            true
        });
        chains.retain(|c| !self.removed.contains(&c.name));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn group(name: &str, members: &[&str]) -> Group {
        Group {
            name: name.into(),
            kind: "select".into(),
            members: members.iter().map(|s| s.to_string()).collect(),
            url: String::new(),
            interval: 0,
        }
    }

    #[test]
    fn cascade_deduplicates_diamonds_preserves_siblings_and_is_order_independent() {
        let base = vec![
            group("Root", &["one"]),
            group("A", &["Relay"]),
            group("B", &["Root"]),
            group("Join", &["A", "B"]),
            group("Keep", &["Join", "two", "B", "one"]),
        ];
        let hops = vec![Chain {
            name: "Relay".into(),
            hops: vec!["Root".into(), "two".into()],
        }];
        for reverse in [false, true] {
            let mut groups = base.clone();
            if reverse {
                groups.reverse()
            }
            let mut chains = hops.clone();
            let mut rules: Vec<Custom> = ["Root", "Join", "Relay", "Keep"]
                .into_iter()
                .map(|t| Custom {
                    kind: "DOMAIN".into(),
                    value: "qa.test".into(),
                    target: t.into(),
                })
                .collect();
            let plan = Removal::plan("Root", &rules, &groups, &chains);
            assert_eq!(
                plan.references,
                References {
                    rules: 3,
                    groups: 4,
                    chains: 1
                }
            );
            let mut routes = Routes::default();
            routes.apps.insert("app.qa".into(), "Keep".into());
            assert!(!plan.blocked_by(&routes));
            routes.smart = Some(crate::smart::Active::new(crate::smart::Settings {
                preset: crate::smart::Preset::Mainland,
                target: "Join".into(),
                dns: false,
                auto: false,
                apps: false,
                prefer: true,
            }));
            assert!(plan.blocked_by(&routes));
            plan.apply(&mut rules, &mut groups, &mut chains);
            assert_eq!(rules.len(), 1);
            assert_eq!(rules[0].target, "Keep");
            assert!(chains.is_empty());
            assert_eq!(groups, [group("Keep", &["two", "one"])]);
        }
    }

    #[test]
    fn deep_references_and_cycles_do_not_recurse() {
        let mut groups = vec![group("g0", &["g4096"])];
        for i in 1..=4096 {
            groups.push(group(&format!("g{i}"), &[&format!("g{}", i - 1)]));
        }
        let plan = Removal::plan("g0", &[], &groups, &[]);
        assert_eq!(plan.references.groups, 4096);
        assert_eq!(plan.removed.len(), 4097);
    }
}
