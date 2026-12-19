//! KDE Plasma 5/6. Use KConfig for defaults, policy locks and escaping.
use super::{Result, Settings, externally_changed};
use std::process::Command;

pub(super) type Values = [Option<String>; 3];
const KEYS: [&str; 3] = ["ProxyType", "httpProxy", "httpsProxy"];
fn error() -> &'static str {
    crate::i18n::t().proxy_settings.kde_error
}
const MISSING: &str = "__clashlite_missing_key__";

pub fn active() -> bool {
    std::env::var("XDG_CURRENT_DESKTOP")
        .is_ok_and(|s| s.split(':').any(|d| d.eq_ignore_ascii_case("KDE")))
}
fn config(key: &str, write: Option<&Option<String>>) -> Result<Option<String>> {
    for version in ["6", "5"] {
        let app = if write.is_some() {
            "kwriteconfig"
        } else {
            "kreadconfig"
        };
        let mut cmd = Command::new(format!("{app}{version}"));
        cmd.args([
            "--file",
            "kioslaverc",
            "--group",
            "Proxy Settings",
            "--key",
            key,
        ]);
        match write {
            Some(Some(s)) => {
                cmd.arg("--").arg(s);
            }
            Some(None) => {
                cmd.arg("--delete");
            }
            None => {
                cmd.args(["--default", MISSING]);
            }
        }
        match cmd.output() {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Ok(out) if out.status.success() => {
                let s = String::from_utf8(out.stdout).map_err(|_| error())?;
                let v = s.strip_suffix('\n').unwrap_or(&s);
                if v.contains(['\n', '\r', '@']) {
                    return Err(error());
                }
                return Ok((v != MISSING).then(|| v.to_owned()));
            }
            _ => return Err(error()),
        }
    }
    Err(error())
}
fn snapshot() -> Result<Values> {
    for key in ["socksProxy", "ftpProxy", "AuthMode", "ReversedException"] {
        if !matches!(
            config(key, None)?.as_deref(),
            None | Some("" | "0" | "false")
        ) {
            return Err(crate::i18n::t().proxy_settings.kde_existing);
        }
    }
    Ok([
        config(KEYS[0], None)?,
        config(KEYS[1], None)?,
        config(KEYS[2], None)?,
    ])
}
fn state(values: Values) -> Settings {
    let mode = values[0].as_deref().unwrap_or("0");
    let mut s = Settings::local(0);
    if mode == "1"
        && values[1] == values[2]
        && let Some(port) = values[1]
            .as_deref()
            .and_then(|v| v.strip_prefix("http://127.0.0.1 "))
            .and_then(|p| p.parse::<u16>().ok())
            .filter(|p| *p != 0)
    {
        s = Settings::local(port);
    } else {
        s.flags = match mode {
            "0" => 1,
            "1" => 3,
            _ => 5,
        };
        s.server.clear();
        s.bypass.clear();
    }
    s.kde = Some(values);
    s
}
pub(super) fn exceptions() -> Result<super::Exceptions> {
    config("NoProxyFor", None).map(super::Exceptions::Kde)
}
pub(super) fn set_exceptions(list: &Option<String>) -> Result<()> {
    config("NoProxyFor", Some(list))?;
    if config("NoProxyFor", None)? != *list {
        return Err(error());
    }
    notify()
}
pub fn read() -> Result<Settings> {
    snapshot().map(state)
}
fn notify() -> Result<()> {
    Command::new("dbus-send")
        .args([
            "--session",
            "--type=signal",
            "/KIO/Scheduler",
            "org.kde.KIO.Scheduler.reparseSlaveConfiguration",
            "string:",
        ])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|_| ())
        .ok_or(error())
}
fn target(old: &Settings, new: &Settings) -> Result<Values> {
    if old.flags == 1 && new.flags == 3 && new.kde.is_none() {
        let addr = String::from_utf16(&new.server).map_err(|_| error())?;
        let port = addr
            .strip_prefix("127.0.0.1:")
            .and_then(|s| s.parse::<u16>().ok())
            .filter(|p| *p != 0)
            .ok_or(error())?;
        let url = Some(format!("http://127.0.0.1 {port}"));
        Ok([Some("1".into()), url.clone(), url])
    } else if old.flags == 3 && new.flags == 1 {
        new.kde.clone().ok_or(error())
    } else {
        Err(externally_changed())
    }
}
pub fn write(old: &Settings, new: &Settings) -> Result<()> {
    let from = old.kde.as_ref().ok_or(error())?;
    let to = target(old, new)?;
    if snapshot()? != *from {
        return Err(externally_changed());
    }
    // Disable before restoring fields. Enable only after both URLs are verified.
    let order = if old.flags == 1 { [1, 2, 0] } else { [0, 1, 2] };
    let mut expected = from.clone();
    let result = (|| {
        for i in order {
            if snapshot()? != expected {
                return Err(externally_changed());
            }
            if expected[i] != to[i] {
                config(KEYS[i], Some(&to[i]))?;
                expected[i] = to[i].clone();
            }
        }
        if snapshot()? != to {
            return Err(error());
        }
        notify()
    })();
    if result.is_err() {
        for i in order.into_iter().rev() {
            if expected[i] != from[i]
                && snapshot().as_ref() == Ok(&expected)
                && config(KEYS[i], Some(&from[i])).is_ok()
            {
                expected[i] = from[i].clone();
            }
        }
        let _ = notify();
    }
    result
}
#[test]
fn kde_owner_and_disabled_values() {
    let before = state([None, Some("http://old 123".into()), None]);
    let local = Settings::local(9876);
    let ours = state(target(&before, &local).unwrap());
    assert!(ours.matches_local(9876));
    assert_eq!(state(target(&ours, &before).unwrap()), before);
    let pac = state([Some("2".into()), None, None]);
    assert!(target(&pac, &local).is_err());
    let mut other = ours.kde.unwrap();
    other[2] = Some("http://example.test 9876".into());
    assert!(!state(other).matches_local(9876));
}

#[test]
#[ignore = "requires isolated KConfig and session bus"]
fn isolated_restore() {
    use super::{Mode, Session};
    let dir = tempfile::tempdir().unwrap();
    let root = std::path::PathBuf::from(std::env::var_os("XDG_CONFIG_HOME").unwrap())
        .canonicalize()
        .unwrap();
    assert!(
        active()
            && root.starts_with(std::env::temp_dir())
            && root.read_dir().unwrap().next().is_none()
    );
    assert_eq!(
        std::env::var_os("XDG_CONFIG_HOME"),
        std::env::var_os("XDG_CONFIG_DIRS")
    );
    assert_eq!(std::env::var("LITE_TEST_BUS").as_deref(), Ok("isolated"));
    let port = std::net::TcpListener::bind(("127.0.0.1", 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    config(KEYS[1], Some(&Some("http://old.test 5555".to_owned()))).unwrap();
    let before = read().unwrap();
    let mut s = Session::new(dir.path());
    s.switch(&None, Mode::System, Some(port)).unwrap();
    assert!(read().unwrap().matches_local(port));
    s.switch(&None, Mode::Local, None).unwrap();
    assert_eq!(read().unwrap(), before);
    s.switch(&None, Mode::System, Some(port)).unwrap();
    Session::new(dir.path()).recover_startup().unwrap();
    assert_eq!(read().unwrap(), before);
    config(KEYS[0], Some(&Some("2".into()))).unwrap();
    assert!(
        Session::new(dir.path())
            .switch(&None, Mode::System, Some(port))
            .is_err()
    );
    assert_eq!(snapshot().unwrap()[0].as_deref(), Some("2"));
}
