use super::{Result, Settings};
use std::ptr::{null, null_mut};
use windows_sys::Win32::{
    Foundation::GlobalFree, Networking::WinInet::*, UI::Shell::IsUserAnAdmin,
};

pub fn elevated() -> bool {
    unsafe { IsUserAnAdmin() != 0 }
}

// NULL connection selects the current user's LAN profile. Do not touch the
// PAC URL, WinHTTP machine settings or individual dial-up/VPN connections.
fn options() -> [INTERNET_PER_CONN_OPTIONW; 3] {
    [
        INTERNET_PER_CONN_FLAGS_UI,
        INTERNET_PER_CONN_PROXY_SERVER,
        INTERNET_PER_CONN_PROXY_BYPASS,
    ]
    .map(|option| INTERNET_PER_CONN_OPTIONW {
        dwOption: option,
        ..Default::default()
    })
}
fn list(opts: &mut [INTERNET_PER_CONN_OPTIONW]) -> INTERNET_PER_CONN_OPTION_LISTW {
    INTERNET_PER_CONN_OPTION_LISTW {
        dwSize: size_of::<INTERNET_PER_CONN_OPTION_LISTW>() as u32,
        dwOptionCount: opts.len() as u32,
        pOptions: opts.as_mut_ptr(),
        ..Default::default()
    }
}
pub fn read() -> Result<Settings> {
    let mut opts = options();
    let mut data = list(&mut opts);
    let mut len = data.dwSize;
    // SAFETY: data refers to the fixed array for the duration of the call.
    // WinINet allocates the returned wide strings with GlobalAlloc.
    unsafe {
        if InternetQueryOptionW(
            null(),
            INTERNET_OPTION_PER_CONNECTION_OPTION,
            (&raw mut data).cast(),
            &mut len,
        ) == 0
        {
            return Err("无法读取 Windows 系统代理。");
        }
        let take = |p: *mut u16| {
            if p.is_null() {
                return Vec::new();
            }
            let mut n = 0;
            while *p.add(n) != 0 {
                n += 1
            }
            let value = std::slice::from_raw_parts(p, n).to_vec();
            GlobalFree(p.cast());
            value
        };
        Ok(Settings {
            flags: opts[0].Value.dwValue,
            server: take(opts[1].Value.pszValue),
            bypass: take(opts[2].Value.pszValue),
        })
    }
}
pub fn write(s: &Settings) -> Result<()> {
    let mut opts = options();
    opts[0].dwOption = INTERNET_PER_CONN_FLAGS;
    opts[0].Value.dwValue = s.flags;
    let mut server = s.server.clone();
    server.push(0);
    let mut bypass = s.bypass.clone();
    bypass.push(0);
    opts[1].Value.pszValue = server.as_mut_ptr();
    opts[2].Value.pszValue = bypass.as_mut_ptr();
    let mut data = list(&mut opts);
    // SAFETY: opts and both NUL terminated buffers stay live through SetOption.
    unsafe {
        if InternetSetOptionW(
            null(),
            INTERNET_OPTION_PER_CONNECTION_OPTION,
            (&raw mut data).cast(),
            data.dwSize,
        ) == 0
        {
            return Err("Windows 拒绝修改系统代理。");
        }
        for flag in [INTERNET_OPTION_SETTINGS_CHANGED, INTERNET_OPTION_REFRESH] {
            InternetSetOptionW(null(), flag, null_mut(), 0);
        }
    }
    Ok(())
}

#[test]
fn can_query_lan_options_without_mutation() {
    read().expect("read current LAN options");
}
