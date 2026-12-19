//! GNOME only. Preserve disabled HTTP(S) values and never toggle another desktop's settings.
use super::{Result, Settings, externally_changed};
use std::process::Command;

fn error() -> &'static str {
    crate::i18n::t().proxy_settings.gnome_error
}
const MODE: (&str, &str) = ("org.gnome.system.proxy", "mode");
const KEYS: [(&str, &str); 4] = [
    ("org.gnome.system.proxy.http", "host"),
    ("org.gnome.system.proxy.http", "port"),
    ("org.gnome.system.proxy.https", "host"),
    ("org.gnome.system.proxy.https", "port"),
];

fn get((schema, key): (&str, &str)) -> Result<String> {
    let out = Command::new("gsettings")
        .args(["get", schema, key])
        .output()
        .map_err(|_| error())?;
    if !out.status.success() {
        return Err(error());
    }
    Ok(String::from_utf8(out.stdout)
        .map_err(|_| error())?
        .trim()
        .to_owned())
}
fn set((schema, key): (&str, &str), value: &str) -> Result<()> {
    if Command::new("gsettings")
        .args(["set", schema, key, value])
        .output()
        .is_ok_and(|o| o.status.success())
        && get((schema, key))? == value
    {
        Ok(())
    } else {
        Err(error())
    }
}
fn fields() -> Result<[String; 4]> {
    Ok([get(KEYS[0])?, get(KEYS[1])?, get(KEYS[2])?, get(KEYS[3])?])
}
const IGNORE: (&str, &str) = ("org.gnome.system.proxy", "ignore-hosts");
pub(super) fn exceptions() -> Result<super::Exceptions> {
    get(IGNORE).map(super::Exceptions::Gnome)
}
pub(super) fn set_exceptions(list: &str) -> Result<()> {
    set(IGNORE, list)
}
pub fn read() -> Result<Settings> {
    if !super::supported() {
        return Err(error());
    }
    let mode = get(MODE)?;
    let values = fields()?;
    if mode == "'manual'"
        && get(("org.gnome.system.proxy.http", "use-authentication"))? == "false"
        && get(("org.gnome.system.proxy.socks", "host"))? == "''"
        && get(("org.gnome.system.proxy.ftp", "host"))? == "''"
        && values[0] == "'127.0.0.1'"
        && values[2] == values[0]
        && values[1] == values[3]
        && let Ok(port) = values[1].parse::<u16>()
    {
        return Ok(Settings::local(port));
    }
    Ok(Settings {
        flags: match mode.as_str() {
            "'none'" => 1,
            "'auto'" => 5,
            _ => 3,
        },
        server: vec![],
        bypass: vec![],
        gnome: Some(values),
        kde: None,
    })
}

pub fn write(old: &Settings, new: &Settings) -> Result<()> {
    if read()? != *old {
        return Err(externally_changed());
    }
    let enable = new.flags == 3;
    let (from, to) = if enable {
        if old.flags != 1
            || get(("org.gnome.system.proxy.http", "use-authentication"))? != "false"
            || get(("org.gnome.system.proxy.socks", "host"))? != "''"
            || get(("org.gnome.system.proxy.ftp", "host"))? != "''"
        {
            return Err(crate::i18n::t().proxy_settings.gnome_existing);
        }
        let addr = String::from_utf16(&new.server).map_err(|_| error())?;
        let port = addr
            .strip_prefix("127.0.0.1:")
            .ok_or(error())?
            .parse::<u16>()
            .map_err(|_| error())?
            .to_string();
        (
            old.gnome.clone().ok_or(error())?,
            [
                "'127.0.0.1'".into(),
                port.clone(),
                "'127.0.0.1'".into(),
                port,
            ],
        )
    } else {
        let target = new.gnome.clone().ok_or(error())?;
        let from = fields()?;
        if read()? != *old {
            return Err(externally_changed());
        }
        set(MODE, "'none'")?;
        (from, target)
    };
    let result = (|| {
        for (i, key) in KEYS.iter().enumerate() {
            if get(MODE)? != "'none'" || get(*key)? != from[i] {
                return Err(externally_changed());
            }
            if from[i] != to[i] {
                set(*key, &to[i])?
            }
        }
        if fields()? != to || get(MODE)? != "'none'" {
            return Err(externally_changed());
        }
        if enable {
            set(MODE, "'manual'")?
        }
        Ok(())
    })();
    if result.is_err() && get(MODE).as_deref() == Ok("'none'") {
        for (i, key) in KEYS.iter().enumerate() {
            if get(*key).as_ref() == Ok(&to[i]) && from[i] != to[i] {
                let _ = set(*key, &from[i]);
            }
        }
        if !enable && fields().as_ref() == Ok(&from) && get(MODE).as_deref() == Ok("'none'") {
            let _ = set(MODE, "'manual'");
        }
    }
    result
}

#[cfg(test)]
#[test]
#[ignore = "requires disposable GNOME keyfile backend"]
fn isolated_gnome_restore() {
    use super::{Mode, Session};
    assert_eq!(std::env::var("GSETTINGS_BACKEND").as_deref(), Ok("keyfile"));
    let config = std::path::PathBuf::from(std::env::var_os("XDG_CONFIG_HOME").unwrap())
        .canonicalize()
        .unwrap();
    assert!(
        config.starts_with(std::env::temp_dir()) && config.read_dir().unwrap().next().is_none()
    );
    let dir = tempfile::tempdir().unwrap();
    let mut session = Session::new(dir.path());
    let port = std::net::TcpListener::bind(("127.0.0.1", 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    set(KEYS[0], "'example.test'").unwrap();
    set(KEYS[3], "5555").unwrap();
    let before = read().unwrap();
    session.switch(&None, Mode::System, Some(port)).unwrap();
    assert_eq!(read().unwrap(), Settings::local(port));
    session.switch(&None, Mode::Local, None).unwrap();
    assert_eq!(read().unwrap(), before);
    session.switch(&None, Mode::System, Some(port)).unwrap();
    Session::new(dir.path()).recover_startup().unwrap();
    assert_eq!(read().unwrap(), before);
    set(MODE, "'auto'").unwrap();
    assert!(session.auto_proxy(&None, Some(port)).is_err());
    assert_eq!(get(MODE).unwrap(), "'auto'");
}
