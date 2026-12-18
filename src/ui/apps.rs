use crate::routing::validate_process;
use std::collections::BTreeMap;

#[derive(Clone, PartialEq)]
pub(super) struct Application {
    pub parents: Vec<String>,
    pub exe: String,
    pub shortcut: String,
    pub label: String,
    pub running: bool,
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
        _ => "",
    };
    let item = map.entry(key.clone()).or_insert_with(|| Application {
        parents: vec![],
        shortcut: String::new(),
        label: alias.into(),
        search: format!("{key} {}", alias.to_lowercase()),
        exe,
        running,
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
pub(super) fn discover() -> Vec<Application> {
    let mut map = BTreeMap::new();
    #[cfg(windows)]
    windows_apps::collect(&mut map);
    #[cfg(not(windows))]
    if let Ok(out) = std::process::Command::new("ps")
        .args(["-A", "-o", "pid=,ppid=,comm="])
        .output()
    {
        let rows = String::from_utf8_lossy(&out.stdout)
            .lines()
            .filter_map(|line| {
                let (pid, rest) = line.trim().split_once(char::is_whitespace)?;
                let (ppid, path) = rest.trim().split_once(char::is_whitespace)?;
                Some((
                    pid.parse().ok()?,
                    ppid.parse().ok()?,
                    std::path::Path::new(path.trim())
                        .file_name()?
                        .to_string_lossy()
                        .into_owned(),
                ))
            })
            .collect();
        add_processes(&mut map, rows);
    }
    let mut items: Vec<_> = map.into_values().collect();
    items.sort_by_key(|v| !v.running);
    items
}

#[cfg(windows)]
pub(super) mod windows_apps {
    use super::*;
    use std::{path::Path, ptr::null_mut};
    use windows::{
        Win32::{
            Foundation::CloseHandle,
            System::{Com::*, Diagnostics::ToolHelp::*},
            UI::Shell::{IShellLinkW, SLGP_RAWPATH, ShellLink},
        },
        core::{HSTRING, Interface},
    };
    fn decode(buf: &[u16]) -> String {
        String::from_utf16_lossy(&buf[..buf.iter().position(|v| *v == 0).unwrap_or(buf.len())])
    }
    fn target(path: &Path) -> windows::core::Result<String> {
        // Read the shortcut's raw path without resolving it or launching the application.
        unsafe {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            let file: IPersistFile = link.cast()?;
            file.Load(&HSTRING::from(path.as_os_str()), STGM_READ)?;
            let mut buffer = [0u16; 1024];
            link.GetPath(&mut buffer, null_mut(), SLGP_RAWPATH.0 as u32)?;
            Ok(decode(&buffer))
        }
    }
    fn shortcuts(map: &mut BTreeMap<String, Application>, dir: &Path, depth: usize) {
        let Ok(entries) = dir.read_dir() else { return };
        for entry in entries.flatten() {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let path = entry.path();
            if kind.is_dir() && depth > 0 {
                shortcuts(map, &path, depth - 1)
            } else if kind.is_file()
                && path
                    .extension()
                    .is_some_and(|x| x.eq_ignore_ascii_case("lnk"))
                && let Ok(dest) = target(&path)
                && dest.to_lowercase().ends_with(".exe")
                && let Some(name) = Path::new(&dest).file_name()
            {
                add(
                    map,
                    name.to_string_lossy().into_owned(),
                    &path.file_stem().unwrap_or_default().to_string_lossy(),
                    false,
                );
                if let Some(app) = map.get_mut(&name.to_string_lossy().to_lowercase())
                    && app.shortcut.is_empty()
                {
                    app.shortcut = dest;
                }
            }
        }
    }
    pub(in crate::ui) fn processes() -> Vec<(u32, u32, String)> {
        let mut processes = Vec::new();
        unsafe {
            if let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) {
                let mut entry = PROCESSENTRY32W {
                    dwSize: size_of::<PROCESSENTRY32W>() as u32,
                    ..Default::default()
                };
                let mut result = Process32FirstW(snapshot, &mut entry);
                while result.is_ok() {
                    let name = decode(&entry.szExeFile);
                    if name.to_lowercase().ends_with(".exe") {
                        processes.push((entry.th32ProcessID, entry.th32ParentProcessID, name))
                    }
                    result = Process32NextW(snapshot, &mut entry);
                }
                let _ = CloseHandle(snapshot);
            }
        }
        processes
    }
    pub(super) fn collect(map: &mut BTreeMap<String, Application>) {
        add_processes(map, processes());
        unsafe {
            if CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_err() {
                return;
            }
        }
        for base in [
            dirs::data_dir(),
            std::env::var_os("ProgramData").map(Into::into),
        ]
        .into_iter()
        .flatten()
        {
            shortcuts(map, &base.join("Microsoft/Windows/Start Menu/Programs"), 5);
        }
        unsafe { CoUninitialize() }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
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
