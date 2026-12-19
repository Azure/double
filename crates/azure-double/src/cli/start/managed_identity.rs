//! The managed identity listener, which `start` runs only when `--managed-identity-origin` gives
//! its origin.
//!
//! Released clients reach the Azure Instance Metadata Service (IMDS) at `http://169.254.169.254`
//! and the App Service token endpoint at the URL in `IDENTITY_ENDPOINT`, with the secret in
//! `IDENTITY_HEADER`. The listener serves both, over plain HTTP as Azure does, at an address this
//! machine already has: a loopback address, or 169.254.169.254 once an operator adds it. Azure
//! Double never adds an address itself.

use std::fmt::Write as _;
use std::net::Ipv4Addr;

use ring::rand::{SecureRandom, SystemRandom};

/// The option that runs the listener at an origin.
pub(super) const ORIGIN_OPTION: &str = "--managed-identity-origin";
/// The option that sets the App Service secret.
pub(super) const HEADER_OPTION: &str = "--managed-identity-header";
/// Names the listener in help and errors.
pub(super) const LISTENER: &str = "managed identity";
/// Labels the endpoint in the startup banner.
pub(super) const LABEL: &str = "Managed identity";
/// The address Microsoft documents for IMDS.
pub(super) const IMDS_ADDRESS: Ipv4Addr = Ipv4Addr::new(169, 254, 169, 254);

/// A `--managed-identity-origin` value.
pub(super) struct HttpOrigin {
    pub(super) address: Ipv4Addr,
    pub(super) port: u16,
}

impl HttpOrigin {
    /// Parses `http://<address>` or `http://<address>:<port>`, with an optional trailing `/`. The
    /// address is an IPv4 address the listener can listen on: a loopback address or
    /// 169.254.169.254. The port defaults to 80, as IMDS's does.
    pub(super) fn parse(given: &str) -> Option<Self> {
        let scheme = given.get(..7)?;
        if !scheme.eq_ignore_ascii_case("http://") {
            return None;
        }
        let rest = &given[7..];
        let authority = rest.strip_suffix('/').unwrap_or(rest);
        let (address, port) = match authority.split_once(':') {
            Some((address, port))
                if !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) =>
            {
                (address, port.parse().ok()?)
            }
            Some(_) => return None,
            None => (authority, 80),
        };
        let address: Ipv4Addr = address.parse().ok()?;
        (address.is_loopback() || address == IMDS_ADDRESS).then_some(Self { address, port })
    }
}

/// Whether `value` can be the App Service secret: one or more visible ASCII characters, which
/// every HTTP client can send in a header and every shell can set without quoting spaces.
pub(super) fn valid_secret(value: &str) -> bool {
    !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_graphic())
}

/// A new App Service secret: 16 bytes from the operating system's random source, as 32
/// lowercase hexadecimal digits. App Service rotates its secret, so a client can't rely on one
/// value, and each start makes a new one. `None` means the random source failed.
#[expect(
    clippy::disallowed_methods,
    reason = "keys and secrets come from the operating system's random source, never a seeded one"
)]
pub(super) fn new_secret() -> Option<String> {
    let mut bytes = [0_u8; 16];
    SystemRandom::new().fill(&mut bytes).ok()?;
    let mut hex = String::with_capacity(2 * bytes.len());
    for byte in bytes {
        write!(hex, "{byte:02x}").ok()?;
    }
    Some(hex)
}

#[cfg(test)]
mod tests {
    use std::net::Ipv4Addr;

    use super::{HttpOrigin, new_secret, valid_secret};

    fn parsed(origin: &str) -> Option<(Ipv4Addr, u16)> {
        HttpOrigin::parse(origin).map(|origin| (origin.address, origin.port))
    }

    #[test]
    fn an_origin_without_a_port_uses_80() {
        assert_eq!(
            parsed("http://169.254.169.254"),
            Some((Ipv4Addr::new(169, 254, 169, 254), 80))
        );
        assert_eq!(parsed("HTTP://127.0.0.1/"), Some((Ipv4Addr::LOCALHOST, 80)));
        assert_eq!(
            parsed("http://127.0.0.2:7405"),
            Some((Ipv4Addr::new(127, 0, 0, 2), 7405))
        );
    }

    #[test]
    fn a_secret_is_visible_ascii_and_each_new_one_differs() {
        assert!(valid_secret("synthetic-secret"));
        assert!(!valid_secret(""));
        assert!(!valid_secret("two words"));
        let secret = new_secret().expect("the random source works");
        assert!(valid_secret(&secret));
        assert_ne!(new_secret(), Some(secret));
    }
}
