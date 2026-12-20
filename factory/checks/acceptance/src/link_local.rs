//! The address grammar that the suite parser and the tools program's `addresses` mode share.
//!
//! The tools image builds `tools.rs` with `rustc` alone, so this file uses only the standard
//! library.

use std::net::Ipv4Addr;

/// Reads one address in 169.254.0.0/16, written bare or with a `/32` suffix.
pub fn link_local(text: &str) -> Result<Ipv4Addr, String> {
    let bare = text.strip_suffix("/32").unwrap_or(text);
    bare.parse::<Ipv4Addr>()
        .ok()
        .filter(Ipv4Addr::is_link_local)
        .ok_or_else(|| {
            format!("address {text} is not a single link-local IPv4 address in 169.254.0.0/16")
        })
}

#[cfg(test)]
mod tests {
    use std::net::Ipv4Addr;

    use super::link_local;

    #[test]
    fn only_one_address_in_169_254_0_0_16_is_accepted() {
        let endpoint = Ipv4Addr::new(169, 254, 169, 254);
        assert_eq!(link_local("169.254.169.254"), Ok(endpoint));
        assert_eq!(link_local("169.254.169.254/32"), Ok(endpoint));
        for refused in [
            "1.1.1.1",
            "127.0.0.2",
            "169.254.169.254/24",
            "169.254.169.254/32/32",
            "fe80::1",
            "169.254.169.254;id",
            "dev",
            "",
        ] {
            assert_eq!(
                link_local(refused),
                Err(format!(
                    "address {refused} is not a single link-local IPv4 address in 169.254.0.0/16"
                ))
            );
        }
    }
}
