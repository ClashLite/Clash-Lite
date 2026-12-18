//! The public address traffic leaves from, looked up through the local proxy for the home page.
use serde::Deserialize;

/// Answers with the caller's address only; no key, and nothing about this device is sent.
const LOOKUP_URL: &str = "https://ipinfo.io/json";

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct IpInfo {
    pub ip: String,
    pub city: String,
    pub region: String,
    /// ISO 3166 code, such as `US`.
    pub country: String,
    /// `AS<number> <provider>`.
    pub org: String,
    pub timezone: String,
}

impl IpInfo {
    pub fn parse(text: &str) -> Option<Self> {
        let info: Self = serde_json::from_str(text).ok()?;
        (info.ip.parse::<std::net::IpAddr>().is_ok()).then_some(info)
    }

    pub fn asn(&self) -> Option<&str> {
        self.org
            .split_once(' ')
            .map_or(Some(self.org.as_str()), |(asn, _)| Some(asn))
            .filter(|a| a.starts_with("AS") && a.len() > 2)
    }

    pub fn provider(&self) -> &str {
        match self.asn() {
            Some(asn) => self.org[asn.len()..].trim(),
            None => self.org.trim(),
        }
    }

    pub fn location(&self) -> String {
        [self.city.as_str(), self.region.as_str()]
            .into_iter()
            .filter(|p| !p.is_empty())
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// The address with its host part hidden, so a screenshot does not give it away.
    pub fn masked(&self) -> String {
        match self.ip.parse::<std::net::IpAddr>() {
            Ok(std::net::IpAddr::V4(v4)) => {
                let o = v4.octets();
                format!("{}.{}.*.*", o[0], o[1])
            }
            Ok(std::net::IpAddr::V6(v6)) => {
                let s = v6.segments();
                format!("{:x}:{:x}:*", s[0], s[1])
            }
            Err(_) => String::new(),
        }
    }
}

/// Asks through the mixed port, so the answer is the exit of the current rules and node.
pub fn lookup(port: u16) -> Result<IpInfo, String> {
    let t = crate::i18n::t();
    let output = crate::subscriptions::curl()
        .map_err(|_| t.probes.no_curl.to_owned())?
        .args([
            "-q",
            "--silent",
            "--noproxy",
            "",
            "--proxy",
            &format!("http://127.0.0.1:{port}"),
            "--connect-timeout",
            "5",
            "--max-time",
            "8",
            "--max-filesize",
            "65536",
            "--header",
            "Accept: application/json",
            LOOKUP_URL,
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
    use super::IpInfo;

    #[test]
    fn answers_parse_and_mask() {
        let info = IpInfo::parse(
            r#"{"ip":"37.9.10.11","city":"Santa Clara","region":"California","country":"US",
                "org":"AS199524 G-Core Labs SA","timezone":"America/Los_Angeles","readme":"x"}"#,
        )
        .unwrap();
        assert_eq!(info.asn(), Some("AS199524"));
        assert_eq!(info.provider(), "G-Core Labs SA");
        assert_eq!(info.location(), "Santa Clara, California");
        assert_eq!(info.masked(), "37.9.*.*");

        let v6 = IpInfo::parse(r#"{"ip":"2001:db8::1","org":"Example"}"#).unwrap();
        assert_eq!(v6.masked(), "2001:db8:*");
        assert_eq!(v6.asn(), None);
        assert_eq!(v6.provider(), "Example");
        assert_eq!(v6.location(), "");

        for bad in [
            "",
            "{}",
            r#"{"ip":"not an ip"}"#,
            "<html>rate limited</html>",
        ] {
            assert!(IpInfo::parse(bad).is_none(), "{bad}");
        }
    }
}
