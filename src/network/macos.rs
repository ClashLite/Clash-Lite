use super::{Result, Settings};
use std::process::Command;

fn network_services() -> Vec<String> {
    let Ok(out) = Command::new("networksetup")
        .arg("-listallnetworkservices")
        .output()
    else {
        return vec!["Wi-Fi".into(), "Ethernet".into()];
    };
    if !out.status.success() {
        return vec!["Wi-Fi".into(), "Ethernet".into()];
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let services: Vec<String> = text
        .lines()
        .skip(1)
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('*'))
        .map(ToOwned::to_owned)
        .collect();
    if services.is_empty() {
        vec!["Wi-Fi".into(), "Ethernet".into()]
    } else {
        services
    }
}

fn parse_field(text: &str, key: &str) -> String {
    text.lines()
        .find_map(|line| line.strip_prefix(key))
        .map(str::trim)
        .unwrap_or_default()
        .to_owned()
}

pub fn read() -> Result<Settings> {
    let services = network_services();
    let mut enabled = false;
    let mut server = String::new();
    let mut bypass = String::new();

    for service in &services {
        let Ok(out) = Command::new("networksetup")
            .args(["-getwebproxy", service])
            .output()
        else {
            continue;
        };
        if !out.status.success() {
            continue;
        }
        let text = String::from_utf8_lossy(&out.stdout);
        if parse_field(&text, "Enabled:") == "Yes" {
            enabled = true;
            let host = parse_field(&text, "Server:");
            let port = parse_field(&text, "Port:");
            if !host.is_empty() && !port.is_empty() {
                server = format!("{host}:{port}");
            }
            if let Ok(bp) = Command::new("networksetup")
                .args(["-getproxybypassdomains", service])
                .output()
                && bp.status.success()
            {
                let items: Vec<&str> = std::str::from_utf8(&bp.stdout)
                    .unwrap_or_default()
                    .lines()
                    .map(str::trim)
                    .filter(|l| !l.is_empty() && !l.starts_with("There aren't any"))
                    .collect();
                bypass = items.join(";");
            }
            break;
        }
    }

    Ok(Settings {
        flags: if enabled { 3 } else { 1 },
        server: server.encode_utf16().collect(),
        bypass: bypass.encode_utf16().collect(),
    })
}

pub fn write(s: &Settings) -> Result<()> {
    let enable = s.flags & 2 != 0;
    let server = String::from_utf16_lossy(&s.server);
    let bypass = String::from_utf16_lossy(&s.bypass);
    let services = network_services();

    if enable {
        let (host, port) = server
            .rsplit_once(':')
            .ok_or("无效的 macOS 系统代理地址。")?;
        let bypass_items: Vec<&str> = bypass
            .split(';')
            .map(str::trim)
            .filter(|x| !x.is_empty() && *x != "<local>")
            .collect();
        for service in &services {
            let mut ok = true;
            for flag in [
                "-setwebproxy",
                "-setsecurewebproxy",
                "-setsocksfirewallproxy",
            ] {
                ok &= Command::new("networksetup")
                    .args([flag, service, host, port])
                    .status()
                    .is_ok_and(|st| st.success());
            }
            if !bypass_items.is_empty() {
                let mut args = vec!["-setproxybypassdomains", service];
                args.extend_from_slice(&bypass_items);
                ok &= Command::new("networksetup")
                    .args(args)
                    .status()
                    .is_ok_and(|st| st.success());
            }
            for flag in [
                "-setwebproxystate",
                "-setsecurewebproxystate",
                "-setsocksfirewallproxystate",
            ] {
                ok &= Command::new("networksetup")
                    .args([flag, service, "on"])
                    .status()
                    .is_ok_and(|st| st.success());
            }
            if !ok {
                return Err("macOS 拒绝修改系统代理。");
            }
        }
    } else {
        for service in &services {
            for flag in [
                "-setwebproxystate",
                "-setsecurewebproxystate",
                "-setsocksfirewallproxystate",
            ] {
                let _ = Command::new("networksetup")
                    .args([flag, service, "off"])
                    .status();
            }
        }
    }
    Ok(())
}
