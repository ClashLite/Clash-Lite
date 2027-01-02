//! Shared update-dialog helpers (package/route/installer formatting and
//! release-notes parsing) used by both desktop frontends.

use clashlite::preferences::UpdateMirror;
use clashlite::updater::{Package, State};

pub(crate) const PLATFORM_SUFFIXES: [&str; 2] = [
    "适用于 Windows、macOS 和 Linux。", // l10n: data
    "Applies to Windows, macOS and Linux.",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NoteIcon {
    Earth,
    Layers,
    Route,
    GitBranch,
    Sliders,
    Code,
    Download,
    AppWindow,
    MessageCircle,
    AlignLeft,
}

pub(crate) fn package(state: &State) -> Option<&Package> {
    match state {
        State::Available(pkg) | State::Ready(pkg) | State::Downloading { package: pkg, .. } => {
            Some(pkg)
        }
        _ => None,
    }
}

pub(crate) fn route(retries: u8, port: Option<u16>, mirror: UpdateMirror) -> String {
    let u = &clashlite::i18n::t().update;
    let net = port.map_or_else(
        || u.default_route.to_owned(),
        |p| format!("Clash Lite · 127.0.0.1:{p}"),
    );
    let route = match mirror.host() {
        Some(host) => format!("{host} · {net}"),
        None => net,
    };
    if retries > 0 {
        u.reconnected(route, retries)
    } else {
        route
    }
}

/// Hint + button label for handing a downloaded package to the OS installer.
pub(crate) fn installer(pkg: &Package) -> Option<(&'static str, &'static str)> {
    let u = &clashlite::i18n::t().update;
    if !pkg.installer {
        None
    } else if cfg!(windows) {
        Some((u.install_hint, u.install))
    } else if cfg!(target_os = "macos") {
        Some((u.dmg_hint, u.open_dmg))
    } else if cfg!(target_os = "linux") {
        Some(if pkg.appimage() {
            (u.appimage_hint, u.launch)
        } else {
            (u.linux_hint, u.install)
        })
    } else {
        None
    }
}

pub(crate) fn update_label(state: &State) -> String {
    use State::*;
    let u = &clashlite::i18n::t().update_state;
    match state {
        Idle => u.idle.into(),
        Checking => u.checking.into(),
        Empty | Current => u.current.into(),
        Missing(version) => u.missing(version),
        Failed(err) => err.clone(),
        Available(pkg) => u.available(&pkg.version),
        Downloading {
            received, package, ..
        } => u.downloading(&package.version, received),
        Verifying(_) => u.verifying.into(),
        Ready(pkg) => u.ready(&pkg.version),
    }
}

pub(crate) fn note_icon_kind(module: &str) -> NoteIcon {
    match module {
        "代理组" | "代理" | "节点" | "Proxies" | "Proxy groups" => NoteIcon::Earth, // l10n: data
        "订阅" | "订阅扩展" | "自定义分组" => NoteIcon::Layers,                     // l10n: data
        "Subscriptions" | "Subscription extensions" => NoteIcon::Layers,
        "规则" | "分流" | "路由" | "Rules" => NoteIcon::Route, // l10n: data
        "连接" | "网络" | "链式代理" | "Connections" | "Network" => NoteIcon::GitBranch, // l10n: data
        "设置" | "Settings" => NoteIcon::Sliders,              // l10n: data
        "脚本" | "开发工具" | "Scripts" => NoteIcon::Code,     // l10n: data
        "更新" | "下载" | "Update" | "Updates" => NoteIcon::Download, // l10n: data
        "界面" | "侧栏" | "首页" | "托盘" | "UI" => NoteIcon::AppWindow, // l10n: data
        "通知" | "Notifications" => NoteIcon::MessageCircle,   // l10n: data
        _ => NoteIcon::AlignLeft,
    }
}

pub(crate) fn note_heading_kind(heading: &str) -> (NoteIcon, &str) {
    let (module, label) = heading.split_once('·').unwrap_or((heading, heading));
    let icon = note_icon_kind(module.trim());
    (
        icon,
        if icon == NoteIcon::AlignLeft || label.trim().is_empty() {
            heading
        } else {
            label.trim()
        },
    )
}

pub(crate) fn note_items(notes: &str) -> Vec<(Option<&str>, &str)> {
    notes
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(|line| {
            let plain = line.trim_start_matches(|c: char| c.is_ascii_digit());
            let line = plain
                .strip_prefix(". ")
                .or_else(|| plain.strip_prefix("、"))
                .unwrap_or(line);
            let line = ["- ", "• ", "* "]
                .iter()
                .find_map(|p| line.strip_prefix(p))
                .unwrap_or(line);
            match line.split_once('：').or_else(|| line.split_once(": ")) {
                Some((title, detail))
                    if !title.trim().is_empty() && title.chars().count() <= 24 =>
                {
                    (Some(title.trim()), detail.trim())
                }
                _ => (None, line),
            }
        })
        .collect()
}
