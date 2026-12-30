//! Android app directory and exact identity checks, independent of JNI.
use super::{AndroidVpnSettings, InstalledApp, PackageIdentity};
use crate::routing::{self, AppWarning, Routes};
use std::{borrow::Cow, collections::HashSet};

impl AndroidVpnSettings {
    /// Reuse the catalog's strings on each search or subsequent page. A saved
    /// package that is absent from the bulk scan may still have an exact match.
    pub fn app_rows<'a>(
        &self,
        apps: &'a [InstalledApp],
        text: &str,
        system: bool,
        exact: impl FnOnce(&str) -> Option<InstalledApp>,
    ) -> Vec<(Cow<'a, InstalledApp>, bool)> {
        let name = text.trim();
        let needle = name.to_lowercase();
        let mut missing: HashSet<_> = self.per_app_packages.iter().map(String::as_str).collect();
        let mut rows = Vec::new();
        let mut first = None;
        for app in apps {
            let saved = missing.remove(app.package.as_str());
            if app.package == name {
                first = Some(Cow::Borrowed(app));
            } else if (system || !app.system || saved)
                && (needle.is_empty()
                    || app.label.to_lowercase().contains(&needle)
                    || app.package.to_lowercase().contains(&needle))
            {
                rows.push((Cow::Borrowed(app), false));
            }
        }
        // Avoid PackageManager calls for partial names, labels and empty queries.
        if first.is_none()
            && !name.is_empty()
            && name.contains('.')
            && name.len() <= 255
            && name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'_')
            && let Some(app) = exact(name).filter(|app| app.package == name)
        {
            missing.remove(name);
            first = Some(Cow::Owned(app));
        }
        for package in &self.per_app_packages {
            if missing.remove(package.as_str())
                && (needle.is_empty() || package.to_lowercase().contains(&needle))
            {
                let row = (Cow::Owned(InstalledApp::unavailable(package)), true);
                if package == name {
                    rows.insert(0, row);
                } else {
                    rows.push(row);
                }
            }
        }
        if let Some(entry) = first {
            rows.insert(0, (entry, false));
        }
        rows
    }

    pub fn assignment_warning(
        &self,
        name: &str,
        identity: Option<PackageIdentity>,
    ) -> Option<AppWarning> {
        let shared = match identity {
            Some(PackageIdentity::Unique) => Some(false),
            Some(PackageIdentity::Shared) => Some(true),
            _ => None,
        };
        routing::app_warning(
            shared,
            self.per_app_enable,
            self.per_app_whitelist,
            self.per_app_packages.iter().any(|package| package == name),
        )
    }

    /// Recheck the owner on preview and confirmation. Preserve the original
    /// package spelling because website keys have been lowercased.
    pub fn site_suggestion(
        &self,
        routes: &Routes,
        host: &str,
        apps: &[InstalledApp],
        mut lookup: impl FnMut(&str) -> Option<(InstalledApp, PackageIdentity)>,
    ) -> Option<(InstalledApp, String, bool)> {
        if !routes.sites.contains_key(host) {
            return None;
        }
        let mut matching = apps.iter().filter(|a| a.package.eq_ignore_ascii_case(host));
        let package = matching.next().map_or(host, |a| a.package.as_str());
        if matching.next().is_some() || (package != host && lookup(host).is_some()) {
            return None;
        }
        let candidate = routes.site_correction(host, [package])?;
        let (app, owner) = lookup(&candidate.package)?;
        if candidate.package != app.package || app.shared_uid {
            return None;
        }
        let bypass = match self.assignment_warning(&app.package, Some(owner)) {
            None => false,
            Some(AppWarning::Bypass) => true,
            _ => return None,
        };
        Some((app, candidate.target, bypass))
    }
}

impl InstalledApp {
    /// App labels come from other packages. Bound them before caching so even
    /// 48 four-byte labels fit in the service's selected-app reply.
    pub(super) fn clean_label(mut self) -> Self {
        self.label.retain(|c| {
            !c.is_control() && !matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        });
        if let Some((end, _)) = self.label.char_indices().nth(128) {
            self.label.truncate(end);
            self.label.shrink_to_fit();
        }
        if self.label.trim().is_empty() {
            self.label.clone_from(&self.package);
        }
        self
    }

    pub(super) fn unavailable(name: &str) -> Self {
        Self {
            package: name.into(),
            label: name.into(),
            system: false,
            shared_uid: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALPHA: &str = "app.clashlite.qa.alpha";
    fn app(package: &str) -> InstalledApp {
        InstalledApp {
            package: package.into(),
            label: "合成测试".into(),
            system: false,
            shared_uid: false,
        }
    }

    #[test]
    fn directory_filters_chinese_duplicates_packages_and_system_apps_by_identity() {
        let scope = AndroidVpnSettings {
            per_app_packages: vec!["qa.sys".into(), "qa.uninstalled".into()],
            ..Default::default()
        };
        let mut apps = (0..1200)
            .map(|n| app(&format!("qa.node{n:04}")))
            .collect::<Vec<_>>();
        apps.extend(["qa.sys", "qa.other"].map(|p| InstalledApp {
            system: true,
            ..app(p)
        }));
        let no_ipc = |_: &str| panic!("no exact lookup expected");
        let rows = scope.app_rows(&apps, " 测试 ", false, no_ipc);
        assert_eq!(rows.len(), 1201);
        for (i, (row, missing)) in rows.iter().enumerate() {
            assert!(matches!(row, Cow::Borrowed(_)));
            assert_eq!(row.package, apps[i].package);
            assert!(!missing);
        }
        let rows = scope.app_rows(&apps, "", true, |_| panic!());
        assert_eq!(rows.len(), 1203);
        assert!(rows[1202].1);
        assert_eq!(rows[1202].0.package, "qa.uninstalled");
        let rows = scope.app_rows(&apps, "qa.other", false, |_| panic!());
        assert_eq!(rows.len(), 1);
        assert!(rows[0].0.system);
        let rows = scope.app_rows(&apps, "QA.NODE118", false, |_| None);
        assert_eq!(rows.len(), 10);
        let rows = scope.app_rows(&apps, "qa.uninstalled", false, |_| {
            Some(app("qa.uninstalled2"))
        });
        assert_eq!(rows.len(), 1);
        assert!(rows[0].1);
    }

    #[test]
    fn correcting_a_website_rechecks_identity_scope_case_and_assignment() {
        let mut routes = Routes::default();
        routes.sites.insert(ALPHA.into(), "qa-a".into());
        let owner = |name: &str| Some((app(name), PackageIdentity::Unique));
        let mut prefs = AndroidVpnSettings::default();
        let probe = |prefs: &AndroidVpnSettings| prefs.site_suggestion(&routes, ALPHA, &[], owner);
        assert_eq!(probe(&prefs), Some((app(ALPHA), "qa-a".into(), false)));
        for include in [false, true] {
            for selected in [false, true] {
                prefs.per_app_enable = true;
                prefs.per_app_whitelist = include;
                prefs.per_app_packages = if selected {
                    vec![ALPHA.into()]
                } else {
                    vec!["qa.beta".into()]
                };
                assert_eq!(probe(&prefs).unwrap().2, include != selected);
            }
        }
        let title = "app.clashlite.qa.Alpha";
        let fake = InstalledApp {
            label: ALPHA.into(),
            ..app("qa.fake")
        };
        let more = app(&format!("{ALPHA}2"));
        assert_eq!(
            prefs.site_suggestion(&routes, ALPHA, &[fake, more], |_| None),
            None
        );
        let mixed = [app(title)];
        let check = |apps: &[InstalledApp]| prefs.site_suggestion(&routes, ALPHA, apps, owner);
        assert_eq!(check(&mixed), None); // A second app with exact lower-case spelling is live.
        assert_eq!(check(&[app(ALPHA), app(title)]), None);
        let only_mixed = |name: &str| if name == title { owner(name) } else { None };
        let chosen = prefs
            .site_suggestion(&routes, ALPHA, &mixed, only_mixed)
            .unwrap();
        assert_eq!(chosen, (app(title), "qa-a".into(), true));
        for mut status in [
            None,
            Some(PackageIdentity::Shared),
            Some(PackageIdentity::Unknown),
        ] {
            assert_eq!(
                prefs.site_suggestion(&routes, ALPHA, &[app(ALPHA)], |_| status
                    .take()
                    .map(|s| (app(ALPHA), s))),
                None
            );
        }
        assert_eq!(
            prefs.site_suggestion(&routes, ALPHA, &[], |_| owner("qa.other")),
            None
        );
        assert_eq!(
            prefs.site_suggestion(&routes, "qa.other", &[], |_| panic!()),
            None
        );
        routes.apps.insert(title.into(), "qa-b".into());
        assert_eq!(
            prefs.site_suggestion(&routes, ALPHA, &mixed, only_mixed),
            None
        );
        routes.apps.clear();
        assert!(routes.convert_site_to_app(ALPHA, title, "DIRECT").is_err());
        assert!(routes.sites.contains_key(ALPHA));
        routes.convert_site_to_app(ALPHA, title, "qa-a").unwrap();
        assert!(routes.sites.is_empty());
        assert_eq!(routes.apps[title], "qa-a");
    }

    #[test]
    fn label_budget_preserves_unicode_and_package_identity_in_both_lookup_paths() {
        let package = format!("app.{}", "x".repeat(251));
        let row = serde_json::json!({"package":package,"label":format!("\u{202e}{}\n", "🌏".repeat(10_000)),"identity":1});
        let (one, _) = super::super::parse_exact_app(&package, &row.to_string()).unwrap();
        let all = super::super::parse_installed_apps(&serde_json::json!([row]).to_string());
        assert_eq!(all[0], one);
        assert_eq!(one.package, package);
        assert_eq!(one.label, "🌏".repeat(128));
        assert!(serde_json::to_vec(&vec![one; 48]).unwrap().len() < 60 * 1024);
        let empty = InstalledApp {
            label: "\r\n".into(),
            ..app(ALPHA)
        }
        .clean_label();
        assert_eq!(empty.label, ALPHA);
    }

    #[test]
    fn a_saved_name_does_not_mask_an_exact_lookup_after_reinstall() {
        let scope = AndroidVpnSettings {
            per_app_packages: vec![ALPHA.into()],
            ..Default::default()
        };
        let mut restored = app(ALPHA);
        restored.system = true;
        restored.shared_uid = true;
        let rows = scope.matching_apps(vec![app(&format!("{ALPHA}2"))], ALPHA, false, |name| {
            assert_eq!(name, ALPHA);
            Some(restored.clone())
        });
        assert_eq!(rows, [restored, app(&format!("{ALPHA}2"))]);
    }
}
