//! Shared classification for the desktop import field, Android shares and QR codes.
//! Explicit subscription edits always go through Source, even for a root URL.
use super::{Operation, Result, Source};
use crate::i18n::t;
use url::Url;

pub fn import_text(raw: &str) -> Result<Operation> {
    let text = raw.trim().trim_start_matches('\u{feff}').trim();
    if text.is_empty() {
        return Err(t().subscription.invalid_link);
    }
    if text.len() as u64 > super::MAX {
        return Err(t().subscription.too_large);
    }
    // Never turn a multi-line list into a request to its first host.
    if !text.contains(['\n', '\r'])
        && let Some((scheme, rest)) = endpoint(text).split_once("://")
    {
        let (authority, tail) = authority_and_path(rest);
        let http = scheme.eq_ignore_ascii_case("http");
        // Bare HTTP host:port is a local proxy. A path or query still denotes
        // a feed. HTTPS is kept as a subscription, including explicit ports.
        let proxy = http
            && (authority.contains('@')
                || (matches!(tail, "" | "/") && explicit_port(authority).is_some()));
        if !proxy && (http || scheme.eq_ignore_ascii_case("https")) {
            // An adjacent link after a remark must not disappear into that remark.
            if super::links::entries(text).nth(1).is_some() {
                return Err(t().subscription.invalid_share_list);
            }
            return Ok(Operation::Import(
                Source::Remote(text.to_owned()).validate()?,
            ));
        }
    }
    // Parsing and core validation of long node lists run in the service.
    Ok(Operation::Paste(text.to_owned()))
}

pub(super) fn endpoint(value: &str) -> &str {
    value.split_once('#').map_or(value, |(url, _)| url)
}

pub(super) fn authority_and_path(rest: &str) -> (&str, &str) {
    rest.split_at(rest.find(['/', '?']).unwrap_or(rest.len()))
}

// Url removes default ports such as :80. Inspect the original authority so
// a missing port and an explicitly supplied default port stay distinguishable.
pub(super) fn explicit_port(authority: &str) -> Option<&str> {
    let host = authority.rsplit('@').next()?;
    let (_, port) = host.rsplit_once(':')?;
    (!port.contains(']')).then_some(port)
}

pub(super) fn normalize_remote(value: &str) -> Result<String> {
    let invalid = t().subscription.invalid_link;
    let text = value.trim();
    let base = endpoint(text);
    let (scheme, rest) = base.split_once("://").ok_or(invalid)?;
    let (authority, _) = authority_and_path(rest);
    if value.len() > 16384
        || text.chars().any(char::is_control)
        || !["http", "https"]
            .iter()
            .any(|s| scheme.eq_ignore_ascii_case(s))
        || base.contains('\\')
        || base.chars().any(char::is_whitespace)
        || authority.is_empty()
        || authority.contains('@')
        || authority.ends_with(':')
    {
        return Err(invalid);
    }
    let url = Url::parse(base).map_err(|_| invalid)?;
    if !url.has_host()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port() == Some(0)
    {
        return Err(invalid);
    }
    // Keep the original remark inside the existing protected source. It is
    // excluded both from request URLs and from subscription identity.
    let mut stored = String::from(url);
    stored.push_str(&text[base.len()..]);
    if stored.len() > 16384 {
        return Err(invalid);
    }
    Ok(stored)
}
