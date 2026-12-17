use super::{Result, Settings};
use std::process::Command;

fn has_tool(name: &str) -> bool {
    Command::new("which")
        .arg(name)
        .output()
        .is_ok_and(|o| o.status.success())
}

fn read_gnome() -> Option<Settings> {
    let mode = Command::new("gsettings")
        .args(["get", "org.gnome.system.proxy", "mode"])
        .output()
        .ok()?;
    if !mode.status.success() {
        return None;
    }
    let enabled = String::from_utf8_lossy(&mode.stdout).contains("manual");
    if !enabled {
        return Some(Settings {
            flags: 1,
            server: Vec::new(),
            bypass: Vec::new(),
        });
    }
    let host = Command::new("gsettings")
        .args(["get", "org.gnome.system.proxy.http", "host"])
        .output()
        .ok()
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .trim()
                .trim_matches('\'')
                .to_owned()
        })
        .unwrap_or_default();
    let port = Command::new("gsettings")
        .args(["get", "org.gnome.system.proxy.http", "port"])
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
        .unwrap_or_default();
    let server = if !host.is_empty() && !port.is_empty() && port != "0" {
        format!("{host}:{port}")
    } else {
        String::new()
    };
    let bypass = Command::new("gsettings")
        .args(["get", "org.gnome.system.proxy", "ignore-hosts"])
        .output()
        .ok()
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .trim()
                .trim_start_matches('[')
                .trim_end_matches(']')
                .split(',')
                .map(|s| s.trim().trim_matches('\''))
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(";")
        })
        .unwrap_or_default();

    Some(Settings {
        flags: 3,
        server: server.encode_utf16().collect(),
        bypass: bypass.encode_utf16().collect(),
    })
}

fn write_gnome(enable: bool, host: &str, port: &str, bypass_items: &[&str]) -> bool {
    if !has_tool("gsettings") {
        return false;
    }
    if !enable {
        return Command::new("gsettings")
            .args(["set", "org.gnome.system.proxy", "mode", "none"])
            .status()
            .is_ok_and(|s| s.success());
    }
    let ignore_list = format!(
        "[{}]",
        bypass_items
            .iter()
            .map(|item| format!("'{}'", item.replace('\'', "\\'")))
            .collect::<Vec<_>>()
            .join(", ")
    );
    let cmds: &[&[&str]] = &[
        &["set", "org.gnome.system.proxy", "mode", "manual"],
        &["set", "org.gnome.system.proxy.http", "host", host],
        &["set", "org.gnome.system.proxy.http", "port", port],
        &["set", "org.gnome.system.proxy.https", "host", host],
        &["set", "org.gnome.system.proxy.https", "port", port],
        &["set", "org.gnome.system.proxy.socks", "host", host],
        &["set", "org.gnome.system.proxy.socks", "port", port],
        &[
            "set",
            "org.gnome.system.proxy",
            "ignore-hosts",
            &ignore_list,
        ],
    ];
    cmds.iter().all(|args| {
        Command::new("gsettings")
            .args(*args)
            .status()
            .is_ok_and(|s| s.success())
    })
}

fn write_kde(enable: bool, host: &str, port: &str, bypass_items: &[&str]) -> bool {
    let kwrite = if has_tool("kwriteconfig6") {
        "kwriteconfig6"
    } else if has_tool("kwriteconfig5") {
        "kwriteconfig5"
    } else {
        return false;
    };
    let ok = if enable {
        let http_url = format!("http://{host}:{port}");
        let socks_url = format!("socks5://{host}:{port}");
        let no_proxy = bypass_items.join(",");
        let ops: &[&[&str]] = &[
            &[
                "--file",
                "kioslaverc",
                "--group",
                "Proxy Settings",
                "--key",
                "ProxyType",
                "1",
            ],
            &[
                "--file",
                "kioslaverc",
                "--group",
                "Proxy Settings",
                "--key",
                "httpProxy",
                &http_url,
            ],
            &[
                "--file",
                "kioslaverc",
                "--group",
                "Proxy Settings",
                "--key",
                "httpsProxy",
                &http_url,
            ],
            &[
                "--file",
                "kioslaverc",
                "--group",
                "Proxy Settings",
                "--key",
                "socksProxy",
                &socks_url,
            ],
            &[
                "--file",
                "kioslaverc",
                "--group",
                "Proxy Settings",
                "--key",
                "NoProxyFor",
                &no_proxy,
            ],
        ];
        ops.iter().all(|args| {
            Command::new(kwrite)
                .args(*args)
                .status()
                .is_ok_and(|s| s.success())
        })
    } else {
        Command::new(kwrite)
            .args([
                "--file",
                "kioslaverc",
                "--group",
                "Proxy Settings",
                "--key",
                "ProxyType",
                "0",
            ])
            .status()
            .is_ok_and(|s| s.success())
    };
    if ok {
        let qdbus = if has_tool("qdbus6") {
            "qdbus6"
        } else {
            "qdbus"
        };
        let _ = Command::new(qdbus)
            .args([
                "org.kde.kded6",
                "/kded",
                "org.kde.kded6.reparseConfiguration",
                "kioslaverc",
            ])
            .status();
        let _ = Command::new(qdbus)
            .args([
                "org.kde.kded5",
                "/kded",
                "org.kde.kded5.reparseConfiguration",
                "kioslaverc",
            ])
            .status();
    }
    ok
}

pub fn read() -> Result<Settings> {
    if let Some(settings) = read_gnome() {
        return Ok(settings);
    }
    Ok(Settings {
        flags: 1,
        server: Vec::new(),
        bypass: Vec::new(),
    })
}

pub fn write(s: &Settings) -> Result<()> {
    let enable = s.flags & 2 != 0;
    let server = String::from_utf16_lossy(&s.server);
    let bypass = String::from_utf16_lossy(&s.bypass);
    let (host, port) = if enable {
        server
            .rsplit_once(':')
            .ok_or("无效的 Linux 系统代理地址。")?
    } else {
        ("", "")
    };
    let bypass_items: Vec<&str> = bypass
        .split(';')
        .map(str::trim)
        .filter(|x| !x.is_empty() && *x != "<local>")
        .collect();

    let gnome_ok = write_gnome(enable, host, port, &bypass_items);
    let kde_ok = write_kde(enable, host, port, &bypass_items);
    if !gnome_ok && !kde_ok {
        return Err("未检测到支持的 Linux 桌面代理配置工具（gsettings / kwriteconfig）。");
    }
    Ok(())
}
