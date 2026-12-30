//! The listener a provider declares for its own data plane.

use crate::Host;

/// An opt-in listener owned by one provider. The server supplies the socket and TLS, and for
/// [`Protocol::Http`] also HTTP and routing.
#[derive(Clone, Copy, Debug)]
pub struct Endpoint {
    /// The host this endpoint serves and reports in readiness. A new name starts with a
    /// lowercase ASCII letter and contains only ASCII letters, digits, and hyphens.
    pub host: Host,
    /// The label in the startup banner.
    pub label: &'static str,
    /// The listener's name in help and errors.
    pub listener: &'static str,
    /// What the listener speaks.
    pub protocol: Protocol,
    /// The start option that selects a listener without TLS, such as `--example-port`.
    pub port_option: &'static str,
    /// The start option that selects a listener with TLS, such as `--example-origin`.
    pub origin_option: &'static str,
}

/// What a declared listener speaks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Protocol {
    /// HTTP/1.1. The server reads each request and sends it to the provider's routes.
    Http,
    /// A protocol of the provider's own over TCP, such as AMQP. The server accepts each
    /// connection, completes its TLS handshake when the listener has TLS, and gives the connection
    /// to the provider's [`StreamHandler`](crate::stream::StreamHandler).
    Stream {
        /// The scheme of the listener's origin without TLS, such as `amqp`. With TLS, the scheme
        /// has an `s` at the end, such as `amqps`. It starts with a lowercase ASCII letter,
        /// contains only lowercase ASCII letters and digits, and is neither `http` nor `https`.
        scheme: &'static str,
    },
}

impl Protocol {
    /// The scheme of an origin that speaks this protocol, with TLS or without it.
    #[must_use]
    pub fn scheme(self, tls: bool) -> String {
        let plain = match self {
            Self::Http => "http",
            Self::Stream { scheme } => scheme,
        };
        format!("{plain}{}", if tls { "s" } else { "" })
    }

    /// The declared scheme, if it breaks the rule that [`Protocol::Stream`] states.
    pub(super) fn invalid_scheme(self) -> Option<&'static str> {
        let Self::Stream { scheme } = self else {
            return None;
        };
        (!Self::is_stream_scheme(scheme)).then_some(scheme)
    }

    /// Whether `scheme` follows the rule that [`Protocol::Stream`] states for a scheme: a
    /// lowercase ASCII letter, then lowercase ASCII letters and digits, and neither `http` nor
    /// `https`.
    #[must_use]
    pub fn is_stream_scheme(scheme: &str) -> bool {
        scheme
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_lowercase)
            && scheme
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
            && !matches!(scheme, "http" | "https")
    }
}

impl Endpoint {
    pub(super) fn valid(&self) -> bool {
        let name = self.host.name();
        let word = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'-';
        let option = |value: &str, suffix: &str| {
            value
                .strip_prefix("--")
                .and_then(|value| value.strip_suffix(suffix))
                .is_some_and(|stem| !stem.is_empty() && stem.bytes().all(word))
        };
        self.host.is_dedicated()
            && name.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
            && name.bytes().all(word)
            && !matches!(self.host, Host::Named(_) if Host::from_name(name).is_some())
            && option(self.port_option, "-port")
            && option(self.origin_option, "-origin")
    }
}
