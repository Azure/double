//! The values `start` reads for its origin and host-certificate options.

use std::path::PathBuf;

use azure_double_provider::registry::Protocol;
use tokio_rustls::rustls::pki_types::{IpAddr, ServerName};

/// The origin of a listener with TLS, given on the command line: an HTTPS origin, or the origin of a
/// provider's stream listener.
pub(in crate::cli) struct TlsOrigin {
    /// The value as given, for messages.
    pub(super) given: String,
    /// The host, in lowercase.
    pub(in crate::cli) host: String,
    pub(super) port: u16,
}

impl TlsOrigin {
    /// Parses `https://<host>` or `https://<host>:<port>`, with an optional trailing `/`. The
    /// host is a DNS name or an IPv4 address; for IPv6 loopback, `localhost` also listens on
    /// `::1`. It may also be `*.` followed by a DNS name, for every name one label under it, such
    /// as `*.vault.azure.net` for every vault.
    pub(in crate::cli) fn parse(given: &str) -> Option<Self> {
        Self::parse_as(Protocol::Http, given)
    }

    /// Parses an origin that speaks `protocol` over TLS, as [`TlsOrigin::parse`] does for
    /// HTTPS. Only HTTPS has a default port, so any other origin needs one.
    pub(super) fn parse_as(protocol: Protocol, given: &str) -> Option<Self> {
        let (scheme, rest) = given.split_once("://")?;
        if !scheme.eq_ignore_ascii_case(&protocol.scheme(true)) {
            return None;
        }
        let authority = rest.strip_suffix('/').unwrap_or(rest);
        if authority.contains(['/', '?', '#', '@', '[', ']']) {
            return None;
        }
        let (host, port) = match authority.split_once(':') {
            Some((host, port)) if !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) => {
                (host, port.parse().ok()?)
            }
            None if protocol == Protocol::Http => (authority, 443),
            _ => return None,
        };
        let (wildcard, name) = match host.strip_prefix("*.") {
            Some(name) => (true, name),
            None => (false, host),
        };
        match ServerName::try_from(name).ok()? {
            ServerName::DnsName(_) if !name.ends_with('.') => {}
            ServerName::IpAddress(IpAddr::V4(_)) if !wildcard => {}
            _ => return None,
        }
        Some(Self {
            given: given.to_owned(),
            host: host.to_ascii_lowercase(),
            port,
        })
    }
}

/// A `--host-certificate <name>=<certificate>,<key>` value.
pub(super) struct HostCertificateFiles {
    pub(super) name: String,
    pub(super) certificate: PathBuf,
    pub(super) key: PathBuf,
}

impl HostCertificateFiles {
    /// Splits the value at its first `=` and then at the first `,` after it.
    pub(super) fn parse(value: &str) -> Option<Self> {
        let (name, files) = value.split_once('=')?;
        let (certificate, key) = files.split_once(',')?;
        if name.is_empty() || certificate.is_empty() || key.is_empty() {
            return None;
        }
        Some(Self {
            name: name.to_ascii_lowercase(),
            certificate: PathBuf::from(certificate),
            key: PathBuf::from(key),
        })
    }
}

#[cfg(test)]
mod tests {
    use azure_double_provider::registry::Protocol;

    use super::{HostCertificateFiles, TlsOrigin};

    fn parsed(origin: &str) -> Option<(String, u16)> {
        TlsOrigin::parse(origin).map(|origin| (origin.host, origin.port))
    }

    #[test]
    fn an_origin_without_a_port_uses_443() {
        assert_eq!(
            parsed("https://graph.microsoft.com"),
            Some(("graph.microsoft.com".to_owned(), 443))
        );
        assert_eq!(
            parsed("https://graph.microsoft.com/"),
            Some(("graph.microsoft.com".to_owned(), 443))
        );
    }

    #[test]
    fn an_origin_keeps_its_port_and_lowercases_its_host() {
        assert_eq!(
            parsed("HTTPS://LocalHost:18443"),
            Some(("localhost".to_owned(), 18443))
        );
        assert_eq!(
            parsed("https://127.0.0.1:0/"),
            Some(("127.0.0.1".to_owned(), 0))
        );
    }

    #[test]
    fn a_stream_origin_has_its_own_scheme_and_always_a_port() {
        let parsed = |origin: &str| {
            TlsOrigin::parse_as(Protocol::Stream { scheme: "amqp" }, origin)
                .map(|origin| (origin.host, origin.port))
        };
        assert_eq!(
            parsed("AMQPS://LocalHost:5671/"),
            Some(("localhost".to_owned(), 5671))
        );
        for origin in [
            "amqps://localhost",
            "amqp://localhost:5671",
            "https://localhost:5671",
            "localhost:5671",
        ] {
            assert_eq!(parsed(origin), None, "{origin}");
        }
    }

    #[test]
    fn an_origin_with_a_malformed_port_or_host_is_refused() {
        for origin in [
            "https://localhost:",
            "https://localhost:+1",
            "https://localhost:65536",
            "https://:443",
            "https://",
            "https://localhost.:443",
            "https://::1",
            "https://local host",
        ] {
            assert!(TlsOrigin::parse(origin).is_none(), "{origin}");
        }
    }

    #[test]
    fn an_origin_can_name_every_host_under_a_domain() {
        assert_eq!(
            parsed("https://*.Vault.Azure.net"),
            Some(("*.vault.azure.net".to_owned(), 443))
        );
        assert_eq!(
            parsed("https://*.vault.azure.net:8443/"),
            Some(("*.vault.azure.net".to_owned(), 8443))
        );
        for origin in [
            "https://*",
            "https://*.",
            "https://*.*.azure.net",
            "https://contoso*.vault.azure.net",
            "https://contoso.*.azure.net",
            "https://*.127.0.0.1",
            "https://*.vault.azure.net.",
        ] {
            assert!(TlsOrigin::parse(origin).is_none(), "{origin}");
        }
    }

    #[test]
    fn a_host_certificate_splits_at_the_first_equals_sign_and_comma() {
        let files =
            HostCertificateFiles::parse("Graph.Microsoft.com=/certs/a=b.pem,/certs/key,1.pem")
                .expect("a valid value");
        assert_eq!(files.name, "graph.microsoft.com");
        assert_eq!(files.certificate.to_str(), Some("/certs/a=b.pem"));
        assert_eq!(files.key.to_str(), Some("/certs/key,1.pem"));
        for value in [
            "graph.microsoft.com",
            "graph.microsoft.com=cert",
            "=cert,key",
            "name=,key",
        ] {
            assert!(HostCertificateFiles::parse(value).is_none(), "{value}");
        }
    }
}
