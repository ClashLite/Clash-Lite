use clashlite::routing::validate_process;
use std::collections::BTreeMap;

#[derive(Clone, PartialEq)]
pub(super) struct Application {
    pub parents: Vec<String>,
    pub exe: String,
    pub shortcut: String,
    pub label: String,
    pub running: bool,
    #[cfg(any(target_os = "android", test))]
    pub shared_uid: Option<bool>,
    pub search: String,
}
fn add(map: &mut BTreeMap<String, Application>, exe: String, title: &str, running: bool) {
    if validate_process(&exe).is_err() {
        return;
    }
    let key = exe.to_lowercase();
    if !running
        && (key.starts_with("unins")
            || title.contains("卸载") // l10n: data
            || title.to_lowercase().starts_with("uninstall"))
    {
        return;
    }
    let alias = match key.as_str() {
        "wechat.exe" | "weixin.exe" => "微信 WeChat", // l10n: data
        "wxwork.exe" => "企业微信 WeCom",             // l10n: data
        "chrome.exe" => "谷歌浏览器 Google Chrome",   // l10n: data
        "msedge.exe" => "微软浏览器 Microsoft Edge",  // l10n: data
        "firefox.exe" => "火狐 Firefox",              // l10n: data
        "feishu.exe" => "飞书 Feishu",                // l10n: data
        "dingtalk.exe" => "钉钉 DingTalk",            // l10n: data
        "code.exe" => "Visual Studio Code",
        "cloudmusic.exe" => "网易云音乐",  // l10n: data
        "telegram.exe" => "电报 Telegram", // l10n: data
        #[cfg(target_os = "macos")]
        "wechat" | "weixin" => "微信 WeChat", // l10n: data
        #[cfg(target_os = "macos")]
        "wecom" | "wxwork" => "企业微信 WeCom", // l10n: data
        #[cfg(target_os = "macos")]
        "google chrome" => "谷歌浏览器 Google Chrome", // l10n: data
        #[cfg(target_os = "macos")]
        "microsoft edge" => "微软浏览器 Microsoft Edge", // l10n: data
        #[cfg(target_os = "macos")]
        "firefox" => "火狐 Firefox", // l10n: data
        #[cfg(target_os = "macos")]
        "feishu" => "飞书 Feishu", // l10n: data
        #[cfg(target_os = "macos")]
        "dingtalk" => "钉钉 DingTalk", // l10n: data
        #[cfg(target_os = "macos")]
        "neteasemusic" => "网易云音乐", // l10n: data
        #[cfg(target_os = "macos")]
        "telegram" => "电报 Telegram", // l10n: data
        #[cfg(target_os = "macos")]
        "safari" => "Safari 浏览器", // l10n: data
        _ => "",
    };
    let item = map.entry(key.clone()).or_insert_with(|| Application {
        parents: vec![],
        shortcut: String::new(),
        label: alias.into(),
        search: format!("{key} {}", alias.to_lowercase()),
        exe,
        running,
        #[cfg(any(target_os = "android", test))]
        shared_uid: None,
    });
    item.running |= running;
    if !title.is_empty() {
        item.search.push(' ');
        item.search.push_str(&title.to_lowercase());
        if item.label.is_empty() {
            item.label = title.to_owned()
        }
    }
}
fn add_processes(map: &mut BTreeMap<String, Application>, rows: Vec<(u32, u32, String)>) {
    let names: BTreeMap<_, _> = rows.iter().map(|(id, _, name)| (*id, name)).collect();
    for (_, pid, name) in &rows {
        add(map, name.clone(), "", true);
        if let Some(parent) = names.get(pid)
            && !name.eq_ignore_ascii_case(parent)
            && validate_process(parent).is_ok()
            && let Some(item) = map.get_mut(&name.to_lowercase())
            && !item.parents.contains(parent)
        {
            item.parents.push((*parent).clone());
            item.search.push(' ');
            item.search.push_str(&parent.to_lowercase());
        }
    }
}
/// `comm` on Linux is a bare name that may itself contain `/` (`kworker/0:1`), so it is
/// kept whole. Kernel threads hang off kthreadd (pid 2) and can never match a rule.
#[cfg(any(test, all(unix, not(target_os = "macos"))))]
fn linux_rows(ps: &str) -> Vec<(u32, u32, String)> {
    ps.lines()
        .filter_map(|line| {
            let (pid, rest) = line.trim().split_once(char::is_whitespace)?;
            let (ppid, name) = rest.trim().split_once(char::is_whitespace)?;
            let (pid, ppid): (u32, u32) = (pid.parse().ok()?, ppid.parse().ok()?);
            let name = name.trim();
            (pid != 2 && ppid != 2 && !name.is_empty()).then(|| (pid, ppid, name.to_owned()))
        })
        .collect()
}
#[cfg(any(target_os = "android", test))]
fn package_catalog(
    packages: impl IntoIterator<Item = (String, String, Option<bool>)>,
) -> Vec<Application> {
    let mut items: Vec<_> = packages
        .into_iter()
        .filter(|(package, _, _)| validate_process(package).is_ok())
        .map(|(exe, label, shared_uid)| Application {
            shared_uid,
            search: format!("{label} {exe}").to_lowercase(),
            parents: vec![],
            shortcut: String::new(),
            label,
            exe,
            running: false,
        })
        .collect();
    items.sort_by_cached_key(|app| app.search.clone());
    items
}

// Some Android builds restrict bulk package enumeration. Only offer an
// exact, user-entered package after PackageManager confirms it is installed.
#[cfg(any(target_os = "android", test))]
pub(super) fn package_candidate(name: &str) -> bool {
    name.len() <= 255
        && name.contains('.')
        && name.split('.').all(|part| {
            part.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
                && part.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
        })
}

#[cfg(any(target_os = "android", test))]
pub(super) fn flow_package(
    process: &str,
    unique_owner: impl FnOnce(&str) -> bool,
) -> Option<String> {
    let package = process.split(':').next()?;
    (package_candidate(package) && unique_owner(package)).then(|| package.to_owned())
}

#[test]
fn flow_rules_need_a_unique_installed_package() {
    let unique = |id: &str| id == "org.demo.app";
    assert_eq!(
        flow_package("org.demo.app:worker", unique).as_deref(),
        Some("org.demo.app")
    );
    for invalid in [
        "",
        "unknown",
        ":worker",
        "org.missing",
        "org.demo.app/invalid",
    ] {
        assert!(flow_package(invalid, unique).is_none());
    }
    assert!(flow_package("org.demo.app", |_| false).is_none());
}

#[cfg(target_os = "android")]
pub(super) fn package_identity(
    name: &str,
) -> Option<clashlite::platform::android::PackageIdentity> {
    if !package_candidate(name) {
        return None;
    }
    clashlite::platform::android::package_identity(name)
}

#[cfg(target_os = "android")]
pub(super) fn with_exact_package(
    catalog: std::rc::Rc<Vec<Application>>,
    name: &str,
) -> std::rc::Rc<Vec<Application>> {
    use clashlite::platform::android::PackageIdentity;
    if !package_candidate(name) || catalog.iter().any(|a| a.exe == name) {
        return catalog;
    }
    let Some((app, identity)) = clashlite::platform::android::lookup_installed_app(name) else {
        return catalog;
    };
    let shared = match identity {
        PackageIdentity::Unique => Some(false),
        PackageIdentity::Shared => Some(true),
        PackageIdentity::Unknown => None,
    };
    let mut result = catalog;
    std::rc::Rc::make_mut(&mut result).extend(package_catalog([(app.package, app.label, shared)]));
    result
}

#[cfg(test)]
#[test]
fn exact_package_requires_complete_segments() {
    assert!(package_candidate("app.clashlite.qa.alpha"));
    for invalid in [
        "",
        "com",
        "com.",
        ".app",
        "com..app",
        "com.0",
        "app/foo.bar",
    ] {
        assert!(!package_candidate(invalid));
    }
}

#[cfg(target_os = "android")]
pub(super) fn discover() -> Vec<Application> {
    package_catalog(
        clashlite::platform::android::list_installed_apps()
            .into_iter()
            .map(|app| (app.package, app.label, Some(app.shared_uid))),
    )
}

#[cfg(not(target_os = "android"))]
pub(super) fn discover() -> Vec<Application> {
    let mut map = BTreeMap::new();
    #[cfg(windows)]
    windows_apps::collect(&mut map);
    #[cfg(target_os = "macos")]
    macos_apps::collect(&mut map);
    #[cfg(all(unix, not(target_os = "macos")))]
    if let Ok(out) = std::process::Command::new("ps")
        .args(["-A", "-o", "pid=,ppid=,comm="])
        .output()
    {
        add_processes(&mut map, linux_rows(&String::from_utf8_lossy(&out.stdout)));
    }
    let mut items: Vec<_> = map.into_values().collect();
    items.sort_by_key(|v| !v.running);
    items
}

#[cfg(target_os = "macos")]
pub(super) mod macos_apps {
    use super::*;
    use std::{
        ffi::{CStr, CString, c_char, c_void},
        path::Path,
    };

    unsafe extern "C" {
        fn lite_app_bundle_info(plist_path: *const c_char) -> *mut c_char;
        fn lite_ui_free(ptr: *mut c_void);
    }

    pub(super) fn read_bundle_info(bundle: &Path) -> Option<(String, String)> {
        let plist = bundle.join("Contents/Info.plist");
        let c_path = CString::new(plist.to_str()?).ok()?;
        // SAFETY: returns NULL or a malloc-owned NUL-terminated UTF-8 JSON string.
        let ptr = unsafe { lite_app_bundle_info(c_path.as_ptr()) };
        if ptr.is_null() {
            return None;
        }
        let parsed = unsafe { CStr::from_ptr(ptr).to_str().ok() }
            .and_then(|s| serde_json::from_str::<serde_json::Value>(s).ok());
        // SAFETY: matches malloc inside lite_app_bundle_info.
        unsafe { lite_ui_free(ptr.cast()) };
        let value = parsed?;
        let exe = value["exe"].as_str()?.to_owned();
        let name = value["name"].as_str().unwrap_or_default().to_owned();
        Some((exe, name))
    }

    pub(super) fn bundles(map: &mut BTreeMap<String, Application>, dir: &Path, depth: usize) {
        let Ok(entries) = dir.read_dir() else { return };
        for entry in entries.flatten() {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if !kind.is_dir() {
                continue;
            }
            let path = entry.path();
            if path
                .extension()
                .is_some_and(|x| x.eq_ignore_ascii_case("app"))
            {
                let Some((exe, plist_name)) = read_bundle_info(&path) else {
                    continue;
                };
                let stem = path
                    .file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned();
                let title = if plist_name.is_empty() {
                    stem
                } else {
                    plist_name
                };
                let key = exe.to_lowercase();
                add(map, exe, &title, false);
                if let Some(app) = map.get_mut(&key)
                    && app.shortcut.is_empty()
                {
                    app.shortcut = path.to_string_lossy().into_owned();
                }
            } else if depth > 0 {
                bundles(map, &path, depth - 1);
            }
        }
    }

    pub(in crate::ui) fn processes() -> Vec<(u32, u32, String, String)> {
        let Ok(out) = std::process::Command::new("/bin/ps")
            .args(["-A", "-o", "pid=,ppid=,comm="])
            .output()
        else {
            return vec![];
        };
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .filter_map(|line| {
                let (pid, rest) = line.trim().split_once(char::is_whitespace)?;
                let (ppid, raw_path) = rest.trim().split_once(char::is_whitespace)?;
                let full = raw_path.trim().to_owned();
                let name = Path::new(&full).file_name()?.to_string_lossy().into_owned();
                Some((pid.parse().ok()?, ppid.parse().ok()?, name, full))
            })
            .collect()
    }

    pub(super) fn collect(map: &mut BTreeMap<String, Application>) {
        let rows = processes();
        let basic = rows
            .iter()
            .map(|(pid, ppid, name, _)| (*pid, *ppid, name.clone()))
            .collect();
        add_processes(map, basic);
        for (_, _, name, full) in rows {
            if let Some(app) = map.get_mut(&name.to_lowercase())
                && app.shortcut.is_empty()
                && full.starts_with('/')
            {
                app.shortcut = full;
            }
        }
        for base in [
            Some(std::path::PathBuf::from("/Applications")),
            Some(std::path::PathBuf::from("/System/Applications")),
            dirs::home_dir().map(|h| h.join("Applications")),
        ]
        .into_iter()
        .flatten()
        {
            bundles(map, &base, 1);
        }
    }
}

#[cfg(windows)]
pub(super) mod windows_apps {
    use super::*;
    pub(in crate::ui) use clashlite::platform::processes;
    pub(super) fn collect(map: &mut BTreeMap<String, Application>) {
        add_processes(map, processes());

        for item in &crate::ui::windows_icons::installed().apps {
            add(map, item.name.clone(), &item.title, false);
            if let Some(app) = map.get_mut(&item.name.to_lowercase())
                && app.shortcut.is_empty()
            {
                app.shortcut = item.path.clone();
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn android_catalog_rebuilds_by_package_without_running_processes() {
        let app = |id: &str| (id.to_owned(), "测试应用".to_owned(), Some(false));
        let items = package_catalog([app("org.demo.b"), app("org.demo.a")]);
        assert_eq!(
            items.iter().filter(|a| a.search.contains("测试")).count(),
            2
        );
        assert_eq!(items[0].exe, "org.demo.a");
        assert!(items[1].search.contains("demo.b"));
        assert!(items.iter().all(|a| !a.running));
        let next = package_catalog([app("org.demo.c")]);
        assert_eq!(next.len(), 1);
        assert_eq!(next[0].exe, "org.demo.c");
    }
    #[test]
    fn process_parents_exclude_same_name_and_keep_distinct_apps() {
        let mut m = BTreeMap::new();
        add_processes(
            &mut m,
            vec![
                (1, 0, "a.exe".into()),
                (2, 1, "helper.exe".into()),
                (3, 2, "helper.exe".into()),
                (4, 0, "b.exe".into()),
                (5, 4, "helper.exe".into()),
            ],
        );
        assert_eq!(m["helper.exe"].parents, ["a.exe", "b.exe"]);
    }
    #[test]
    fn bilingual_names_and_unique_process() {
        let mut names = BTreeMap::new();
        add(&mut names, "WeChat.exe".into(), "", true);
        add(&mut names, "wechat.exe".into(), "微信桌面版", false);
        add(&mut names, "unins000.exe".into(), "卸载微信", false);
        assert_eq!(names.len(), 1);
        let item = &names["wechat.exe"];
        assert!(item.running && item.search.contains("微信") && item.search.contains("wechat"));
    }
    #[cfg(target_os = "macos")]
    #[test]
    fn scans_macos_app_bundles() {
        let dir = tempfile::tempdir().unwrap();
        let app = dir.path().join("Sample.app");
        let contents = app.join("Contents");
        std::fs::create_dir_all(&contents).unwrap();
        std::fs::write(
            contents.join("Info.plist"),
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleExecutable</key><string>SampleBin</string>
<key>CFBundleDisplayName</key><string>Sample App</string>
</dict></plist>"#,
        )
        .unwrap();
        let mut map = BTreeMap::new();
        macos_apps::bundles(&mut map, dir.path(), 1);
        let item = map.get("samplebin").expect("discovered bundle");
        assert_eq!(item.exe, "SampleBin");
        assert_eq!(item.label, "Sample App");
        assert_eq!(item.shortcut, app.to_string_lossy());
        assert!(!item.running);
    }

    #[test]
    fn linux_rows_skip_kernel_threads_and_keep_slashes() {
        let rows = linux_rows(
            "    1     0 systemd\n    2     0 kthreadd\n   90     2 kworker/0:1\n  812     2 irq/132-nvidia\n 4000     1 gvfsd/helper\n",
        );
        assert_eq!(
            rows,
            vec![(1, 0, "systemd".into()), (4000, 1, "gvfsd/helper".into())]
        );
    }

    #[cfg(windows)]
    #[test]
    fn discovers_own_process() {
        let exe = std::env::current_exe().unwrap();
        assert!(discover().iter().any(|a| {
            a.running
                && exe
                    .file_name()
                    .unwrap()
                    .eq_ignore_ascii_case(a.exe.as_str())
        }));
    }
}
