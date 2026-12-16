//! The authority a request targets, shared by routing and providers that render links.

use http::Request;
use http::header::HOST;
use http::uri::Authority;

/// The host name a request targets, in lowercase and without its port or a trailing dot.
///
/// An absolute-form target names it in its authority, and the `Host` header is ignored (RFC 9112,
/// section 3.2.2). Otherwise the `Host` header names it.
#[must_use]
pub fn target_name<B>(request: &Request<B>) -> Option<String> {
    let from_header;
    let authority = if let Some(authority) = request.uri().authority() {
        authority
    } else {
        from_header = request
            .headers()
            .get(HOST)?
            .to_str()
            .ok()?
            .parse::<Authority>()
            .ok()?;
        &from_header
    };
    let host = authority.host();
    let host = host
        .strip_prefix('[')
        .and_then(|inner| inner.strip_suffix(']'))
        .unwrap_or(host);
    Some(normalize_name(host))
}

/// A host name as received, in lowercase and without a trailing dot.
#[must_use]
pub fn normalize_name(name: &str) -> String {
    name.strip_suffix('.').unwrap_or(name).to_ascii_lowercase()
}

/// Whether a wildcard listener pattern matches a concrete target.
///
/// Unlike certificate pattern matching, this does not allow a wildcard to match itself.
#[must_use]
pub fn wildcard_target_matches(pattern: &str, target: &str) -> bool {
    let Some(suffix) = pattern.strip_prefix("*.") else {
        return false;
    };
    target.split_once('.').is_some_and(|(label, rest)| {
        !label.is_empty()
            && label
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
            && rest.eq_ignore_ascii_case(suffix)
    })
}
