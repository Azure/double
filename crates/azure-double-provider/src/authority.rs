//! The authority a request targets, shared by routing and providers that render links, and the
//! 421 answer to a request for a name that isn't served.

use std::net::IpAddr;

use http::header::{CONTENT_TYPE, HOST, HeaderValue};
use http::uri::Authority;
use http::{Request, StatusCode};

use crate::{Bytes, Host, Response};

/// The 421 (Misdirected Request) answer, whose plain-text body names the requested `host`.
///
/// A listener, or the service behind it, gives it to a request for a name it doesn't serve. The
/// client may retry the request on a different connection (RFC 9110, sections 7.4 and 15.5.20).
/// The body says only that the request was misdirected when the request names no host.
#[must_use]
pub fn misdirected(host: Option<&str>) -> Response {
    misdirected_with(host.map_or_else(
        || "Misdirected request.\n".to_owned(),
        |host| format!("Misdirected request: this listener doesn't serve {host}.\n"),
    ))
}

/// The [`misdirected`] 421 for a request to `host` that also names `served`, the host the
/// listener does serve, so the client knows which URL to use instead.
#[must_use]
pub fn misdirected_serving(host: &str, served: &str) -> Response {
    misdirected_with(format!(
        "Misdirected request: this listener doesn't serve {host}. It serves {served}.\n"
    ))
}

fn misdirected_with(body: String) -> Response {
    let mut response = http::Response::new(Bytes::from(body));
    *response.status_mut() = StatusCode::MISDIRECTED_REQUEST;
    response.headers_mut().insert(
        CONTENT_TYPE,
        HeaderValue::from_static("text/plain; charset=utf-8"),
    );
    response
}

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

/// The host a listener that serves `hosts` answers a request with.
///
/// It returns `None` when the listener can't serve the name the request targets and answers 421
/// (Misdirected Request) (RFC 9110, sections 7.4 and 15.5.20). `hosts` lists each host the
/// listener serves with a name clients reach it at, which may be a wildcard such as
/// `*.vault.azure.net`. A host can be listed with more than one name. A listener that serves one
/// host under concrete names answers every request with it. Otherwise `server_name`, the name the
/// client sent in the TLS handshake, and `target`, the request's [`target_name`], choose the host.
#[must_use]
pub fn listener_host(
    hosts: &[(Host, String)],
    server_name: Option<&str>,
    target: Option<&str>,
) -> Option<Host> {
    if let Some((host, _)) = hosts.first()
        && hosts
            .iter()
            .all(|(other, name)| other == host && !name.starts_with("*."))
    {
        return Some(*host);
    }
    let target = target?;
    match server_name {
        // The certificate was chosen for the server name, so it may not cover another name.
        Some(server_name) if !server_name.eq_ignore_ascii_case(target) => return None,
        // Only a client that connects to an IP address sends no server name (RFC 6066, section 3).
        None if target.parse::<IpAddr>().is_err() => return None,
        _ => {}
    }
    hosts
        .iter()
        .find(|(_, name)| !name.starts_with("*.") && name.eq_ignore_ascii_case(target))
        .or_else(|| {
            hosts
                .iter()
                .find(|(_, name)| wildcard_target_matches(name, target))
        })
        .map(|(host, _)| *host)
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
