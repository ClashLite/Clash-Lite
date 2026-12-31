//! On-demand exit address lookup using the selected network path.
use std::net::IpAddr;

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct IpInfo {
    pub ip: IpAddr,
    pub city: String,
    pub country: String,
    // Approximate network location in whole degrees [longitude, latitude].
    // Never carry the original precision into the cache or IPC.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub map_point: Option<[i16; 2]>,
    pub hosting: Option<bool>,
    pub mobile: bool,
    pub risk: Option<u8>,
}

fn map_point(area: &serde_json::Value) -> Option<[i16; 2]> {
    let lon = area["longitude"].as_f64()?;
    let lat = area["latitude"].as_f64()?;
    if !(-180.0..=180.0).contains(&lon) || !(-90.0..=90.0).contains(&lat) {
        return None;
    }
    let point = [lon.round() as i16, lat.round() as i16];
    (point != [0, 0]).then_some(point)
}

impl IpInfo {
    pub fn parse(text: &str) -> Option<Self> {
        let data: serde_json::Value = serde_json::from_str(text).ok()?;
        let area = &data["location"];
        Some(Self {
            ip: data["ip"].as_str()?.parse().ok()?,
            country: area["country_code"]
                .as_str()
                .unwrap_or_default()
                .to_ascii_uppercase(),
            city: area["city"].as_str().unwrap_or_default().to_owned(),
            map_point: map_point(area),
            hosting: data["risk"]["is_datacenter"].as_bool(),
            mobile: data["risk"]["is_mobile"].as_bool() == Some(true),
            risk: data["risk"]["risk_score"]
                .as_u64()
                .filter(|n| *n <= 100)
                .map(|n| n as u8),
        })
    }
    pub fn location(&self, chinese: bool) -> String {
        let country = self.country.as_str();
        let city = self.city.as_str();
        if chinese {
            let names = chinese_names();
            let region = names.countries.get(country).map_or(country, String::as_str);
            let place = names
                .cities
                .get(country)
                .and_then(|cities| cities.get(&city.to_ascii_lowercase()))
                .map(String::as_str);
            return format_location(region, place.unwrap_or(city));
        }
        format_location(country, city)
    }
}

#[derive(serde::Deserialize)]
struct GeoNames {
    countries: std::collections::HashMap<String, String>,
    cities: std::collections::HashMap<String, std::collections::HashMap<String, String>>,
}

fn chinese_names() -> &'static GeoNames {
    static NAMES: std::sync::OnceLock<GeoNames> = std::sync::OnceLock::new();
    NAMES.get_or_init(|| {
        serde_json::from_str(include_str!("../assets/geo-names.zh-CN.json"))
            .expect("bundled place names")
    })
}

fn format_location(country: &str, city: &str) -> String {
    [country, city]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" · ")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route {
    Local,
    Proxy(u16),
}

impl Route {
    pub fn current(s: &crate::service::Status) -> Option<Self> {
        use crate::service::Phase;
        // Never fall back to a direct request while takeover is pending or protected.
        if s.recovery || !matches!(s.phase, Phase::Idle | Phase::Running) {
            return None;
        }
        if !s.network.system() && !s.network.tun() {
            return Some(Self::Local);
        }
        s.http_port
            .filter(|_| s.phase == Phase::Running)
            .map(Self::Proxy)
    }
}

pub fn mask_address(ip: std::net::IpAddr, mobile: bool) -> String {
    match ip.to_canonical() {
        std::net::IpAddr::V4(addr) => {
            let [a, b, ..] = addr.octets();
            let mask = if mobile { "***" } else { "•••" };
            format!("{a}.{b}.{mask}.{mask}")
        }
        std::net::IpAddr::V6(addr) => {
            let [a, b, c, d, e, f, ..] = addr.segments();
            let mask = if mobile { "****" } else { "••••" };
            format!("{a:x}:{b:x}:{c:x}:{d:x}:{e:x}:{f:x}:{mask}:{mask}")
        }
    }
}

pub fn lookup_key(
    s: &crate::service::Status,
    groups: Option<&crate::proxy::Snapshot>,
) -> Option<String> {
    let exit = groups.and_then(|g| crate::proxy::exit_node(g, s.mode));
    lookup_key_for_exit(s, exit.as_ref().map(|(_, node)| node.as_str()))
}

/// Use the caller's resolved exit. The first visible tab may be a read-only
/// load balancer while a different selector controls the actual route.
pub fn lookup_key_for_exit(s: &crate::service::Status, exit: Option<&str>) -> Option<String> {
    Route::current(s).map(|route| match route {
        Route::Local => format!("local|{:?}|{:?}", s.phase, s.network),
        Route::Proxy(port) => format!(
            "{port}|{:?}|{}|{}|{:?}|{:?}",
            s.network, s.started_at, s.yaml, s.mode, exit
        ),
    })
}

#[cfg(target_os = "android")]
pub fn lookup(route: Route) -> Result<IpInfo, String> {
    let errors = &crate::i18n::t().probes;
    let proxy = match route {
        Route::Local => None,
        Route::Proxy(0) => return Err(errors.connect_failed.into()),
        Route::Proxy(port) => Some(port),
    };
    let response = crate::platform::android::request(
        "https://api.ipquery.io/?format=json",
        proxy,
        proxy.is_none(),
        "ClashLite",
        8,
        65536,
        None,
    )
    .map_err(|_| errors.connect_failed)?;
    match response.status {
        200..=299 => {
            let body =
                std::fs::read_to_string(response.body.path()).map_err(|_| errors.no_response)?;
            IpInfo::parse(&body).ok_or_else(|| errors.no_response.into())
        }
        -5 => Err(errors.timeout.into()),
        _ => Err(errors.connect_failed.into()),
    }
}

#[cfg(not(target_os = "android"))]
pub fn lookup(route: Route) -> Result<IpInfo, String> {
    let t = crate::i18n::t();
    let (bypass, proxy) = match route {
        Route::Local => ("*", String::new()),
        Route::Proxy(port) => ("", format!("http://127.0.0.1:{port}")),
    };
    let output = crate::subscriptions::curl()
        .map_err(|_| t.probes.no_curl.to_owned())?
        .args([
            "-q",
            "--silent",
            "--noproxy",
            bypass,
            "--proxy",
            &proxy,
            "--connect-timeout",
            "5",
            "--max-time",
            "8",
            "--max-filesize",
            "65536",
            "--header",
            "Accept: application/json",
            "--fail",
            "https://api.ipquery.io/?format=json",
        ])
        .output()
        .map_err(|_| t.probes.no_curl.to_owned())?;
    if !output.status.success() {
        return Err(if output.status.code() == Some(28) {
            t.probes.timeout
        } else {
            t.probes.connect_failed
        }
        .into());
    }
    IpInfo::parse(&String::from_utf8_lossy(&output.stdout))
        .ok_or_else(|| t.probes.no_response.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn globe_uses_only_a_valid_pair_and_never_keeps_precise_coordinates() {
        let location = |coords: &str| {
            let body =
                format!(r#"{{"ip":"203.0.113.4","location":{{"country_code":"US",{coords}}}}}"#);
            let parsed = IpInfo::parse(&body).unwrap();
            let saved = serde_json::to_string(&parsed).unwrap();
            assert!(!saved.contains("118.24368"));
            assert_eq!(serde_json::from_str::<IpInfo>(&saved).unwrap(), parsed);
            serde_json::to_value(&parsed).unwrap()["map_point"].clone()
        };
        assert_eq!(
            location(r#""longitude":-118.24368,"latitude":34.0522"#),
            serde_json::json!([-118, 34])
        );
        assert_eq!(
            location(r#""latitude":-34.62,"longitude":-58.52"#),
            serde_json::json!([-59, -35])
        );
        for fields in [
            r#""longitude":-118.24368"#,
            r#""latitude":34.1"#,
            r#""longitude":181,"latitude":24"#,
            r#""longitude":12,"latitude":-90.1"#,
            r#""longitude":"1","latitude":15"#,
            r#""longitude":0,"latitude":0"#,
        ] {
            assert!(location(fields).is_null());
        }
    }

    #[test]
    fn lookup_follows_takeover_without_direct_fallback() {
        use crate::{
            network::Mode,
            service::{Phase, Status},
        };
        let mut s = Status {
            phase: Phase::Idle,
            ..Default::default()
        };
        assert_eq!(Route::current(&s), Some(Route::Local));
        s.network = Mode::System;
        assert_eq!(Route::current(&s), None);
        s.phase = Phase::Running;
        assert_eq!(Route::current(&s), None);
        s.http_port = Some(7891);
        for mode in [Mode::System, Mode::Tun, Mode::Both] {
            s.network = mode;
            assert_eq!(Route::current(&s), Some(Route::Proxy(7891)));
        }
        s.network = Mode::Local;
        assert_eq!(Route::current(&s), Some(Route::Local));
        s.recovery = true;
        assert_eq!(Route::current(&s), None);
    }

    #[test]
    fn hosting_and_risk_are_independent() {
        let ip =
            IpInfo::parse(r#"{"ip":"203.0.113.4","risk":{"is_datacenter":true,"risk_score":0}}"#)
                .unwrap();
        assert_eq!((ip.hosting, ip.risk), (Some(true), Some(0)));
        let shanghai = IpInfo::parse(
            r#"{"ip":"203.0.113.4","location":{"country_code":"CN","city":"Shanghai"}}"#,
        )
        .unwrap();
        assert_eq!(shanghai.location(true), "中国 · 上海");
        assert_eq!(shanghai.location(false), "CN · Shanghai");
        let missing = IpInfo::parse(r#"{"ip":"2001:db8::1","risk":{"risk_score":101}}"#).unwrap();
        assert_eq!((missing.hosting, missing.risk), (None, None));
        assert!(IpInfo::parse(r#"{"ip":"invalid"}"#).is_none());
    }
}
