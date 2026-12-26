//! The listener a provider declares for its own data plane.

use crate::Host;

/// An opt-in listener owned by one provider. The server supplies HTTP, HTTPS, and routing.
#[derive(Clone, Copy, Debug)]
pub struct Endpoint {
    /// The host this endpoint serves and reports in readiness. A new name starts with a
    /// lowercase ASCII letter and contains only ASCII letters, digits, and hyphens.
    pub host: Host,
    /// The label in the startup banner.
    pub label: &'static str,
    /// The listener's name in help and errors.
    pub listener: &'static str,
    /// The start option that selects a plain HTTP listener, such as `--example-port`.
    pub port_option: &'static str,
    /// The start option that selects an HTTPS listener, such as `--example-origin`.
    pub origin_option: &'static str,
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
