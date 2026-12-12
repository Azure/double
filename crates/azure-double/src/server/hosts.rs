//! Chooses the host that answers a request on a listener.
//!
//! Released clients reach Microsoft Graph and every vault on port 443, so one HTTPS listener can
//! serve several hosts. A listener that serves one host answers every request with it, whatever
//! name the request uses: its TLS handshake presents only that host's certificates, or a leaf from
//! the installation root, so a client that checks names reaches it only for a name the host has or
//! a local name. A listener that serves several chooses by the name the request targets, and
//! answers 421 (Misdirected Request) when the connection can't serve that name (RFC 9110,
//! sections 7.4 and 15.5.20).

use std::net::IpAddr;

use azure_double_provider::Host;
use azure_double_tls::host_matches;
use hyper::Request;
use hyper::header::HOST;
use hyper::http::uri::Authority;

/// The host that answers a request, or `None` when the listener can't serve the name the request
/// targets.
///
/// `hosts` lists each host the listener serves with a name clients reach it at, which may be a
/// wildcard such as `*.vault.azure.net`. A host can be listed with more than one name.
/// `server_name` is the name the client sent in the TLS handshake, and `target` is the request's
/// [`target_name`].
pub(super) fn choose(
    hosts: &[(Host, String)],
    server_name: Option<&str>,
    target: Option<&str>,
) -> Option<Host> {
    if let Some(((host, _), others)) = hosts.split_first()
        && others.iter().all(|(other, _)| other == host)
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
        .find(|(_, name)| name.eq_ignore_ascii_case(target))
        .or_else(|| hosts.iter().find(|(_, name)| host_matches(name, target)))
        .map(|(host, _)| *host)
}

/// The host a request that [`choose`] refuses is recorded under: the host whose name the client
/// sent in the TLS handshake, which is the host whose certificate it accepted, or else the first
/// host the listener serves.
pub(super) fn refused_by(hosts: &[(Host, String)], server_name: Option<&str>) -> Host {
    let named = server_name.and_then(|server_name| {
        hosts
            .iter()
            .find(|(_, name)| name.eq_ignore_ascii_case(server_name))
            .or_else(|| {
                hosts
                    .iter()
                    .find(|(_, name)| host_matches(name, server_name))
            })
    });
    named
        .or_else(|| hosts.first())
        .map_or(Host::Portal, |(host, _)| *host)
}

/// The host name a request targets, in lowercase and without its port or a trailing dot. An
/// absolute-form target names it in its authority, and the `Host` header is ignored (RFC 9112,
/// section 3.2.2). Otherwise the `Host` header names it.
pub(super) fn target_name<B>(request: &Request<B>) -> Option<String> {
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
    Some(normalize(host))
}

/// A host name as received, in lowercase and without a trailing dot.
pub(super) fn normalize(name: &str) -> String {
    name.strip_suffix('.').unwrap_or(name).to_ascii_lowercase()
}

#[cfg(test)]
mod tests {
    use azure_double_provider::Host;
    use hyper::Request;

    use super::{choose, normalize, target_name};

    const GRAPH: &str = "graph.microsoft.com";
    const VAULTS: &str = "*.vault.azure.net";

    fn shared() -> Vec<(Host, String)> {
        vec![
            (Host::Graph, GRAPH.to_owned()),
            (Host::KeyVault, VAULTS.to_owned()),
            (Host::Portal, "special.vault.azure.net".to_owned()),
        ]
    }

    /// Chooses for a request whose client sent `name` both as the server name and as the target.
    fn by_name(hosts: &[(Host, String)], name: &str) -> Option<Host> {
        choose(hosts, Some(name), Some(name))
    }

    #[test]
    fn a_listener_with_one_host_answers_every_name() {
        let hosts = [(Host::Authority, "localhost".to_owned())];
        assert_eq!(
            choose(&hosts, Some("login.microsoftonline.com"), Some("localhost")),
            Some(Host::Authority)
        );
        assert_eq!(choose(&hosts, None, None), Some(Host::Authority));
        // The same holds for one host with two names.
        let hosts = [
            (Host::Authority, "localhost".to_owned()),
            (Host::Authority, "login.microsoftonline.com".to_owned()),
        ];
        assert_eq!(
            choose(&hosts, None, Some("127.0.0.1")),
            Some(Host::Authority)
        );
        assert_eq!(choose(&hosts, None, None), Some(Host::Authority));
    }

    #[test]
    fn a_shared_listener_routes_each_name_of_a_host_to_it() {
        let mut hosts = shared();
        hosts.push((Host::Authority, "localhost".to_owned()));
        hosts.push((Host::Authority, "login.microsoftonline.com".to_owned()));
        assert_eq!(
            by_name(&hosts, "login.microsoftonline.com"),
            Some(Host::Authority)
        );
        assert_eq!(by_name(&hosts, "localhost"), Some(Host::Authority));
        assert_eq!(by_name(&hosts, GRAPH), Some(Host::Graph));
    }

    #[test]
    fn a_shared_listener_chooses_by_name_and_an_exact_name_wins() {
        let hosts = shared();
        assert_eq!(by_name(&hosts, GRAPH), Some(Host::Graph));
        assert_eq!(
            by_name(&hosts, "contoso.vault.azure.net"),
            Some(Host::KeyVault)
        );
        assert_eq!(
            by_name(&hosts, "special.vault.azure.net"),
            Some(Host::Portal)
        );
    }

    #[test]
    fn a_wildcard_matches_one_label_only() {
        let hosts = shared();
        assert_eq!(by_name(&hosts, "a.b.vault.azure.net"), None);
        assert_eq!(by_name(&hosts, "vault.azure.net"), None);
        assert_eq!(by_name(&hosts, "login.microsoftonline.com"), None);
    }

    /// The connection's certificate was chosen for the server name, so it may not cover another
    /// name (RFC 9110, section 7.4).
    #[test]
    fn a_shared_listener_refuses_a_target_other_than_the_server_name() {
        let hosts = shared();
        assert_eq!(
            choose(&hosts, Some(GRAPH), Some("contoso.vault.azure.net")),
            None
        );
        assert_eq!(
            choose(
                &hosts,
                Some("contoso.vault.azure.net"),
                Some("fabrikam.vault.azure.net")
            ),
            None
        );
        // Only a client that connects to an IP address sends no server name (RFC 6066,
        // section 3).
        assert_eq!(choose(&hosts, None, Some(GRAPH)), None);
        assert_eq!(choose(&hosts, Some(GRAPH), None), None);
    }

    #[test]
    fn the_target_comes_from_an_absolute_form_target_before_the_host_header() {
        let request = |uri: &str, host: &str| {
            Request::get(uri)
                .header("host", host)
                .body(())
                .expect("a request")
        };
        assert_eq!(
            target_name(&request("/v1.0/me", "Graph.Microsoft.com:443")).as_deref(),
            Some(GRAPH)
        );
        assert_eq!(
            target_name(&request("/v1.0/me", "graph.microsoft.com.")).as_deref(),
            Some(GRAPH)
        );
        assert_eq!(
            target_name(&request(
                "https://graph.microsoft.com/v1.0/me",
                "other.example"
            ))
            .as_deref(),
            Some(GRAPH)
        );
        assert_eq!(
            target_name(&request("/", "[::1]:8443")).as_deref(),
            Some("::1")
        );
        let no_host = Request::get("/").body(()).expect("a request");
        assert_eq!(target_name(&no_host), None);
    }

    #[test]
    fn a_server_name_is_compared_in_lowercase_without_a_trailing_dot() {
        assert_eq!(normalize("Graph.Microsoft.com."), GRAPH);
    }
}
