//! The local names: the only names the installation root may certify.

use std::net::Ipv6Addr;

use azure_double_cloud::KEY_VAULT_WILDCARD;
use rcgen::{CidrSubnet, GeneralSubtree, NameConstraints};
use rustls::pki_types::ServerName;

/// The DNS name of the authority host.
const LOCAL_DNS_NAME: &str = "localhost";

/// The names the authority leaf certifies: the authority host, each vault's host, and the
/// loopback addresses. A vault's host is its name followed by `.vault.azure-double.localhost`, the
/// Key Vault DNS suffix of Azure Double's own cloud, as it is its name followed by `.vault.azure.net`
/// in the public cloud.
pub(crate) const AUTHORITY_NAMES: [&str; 4] =
    [LOCAL_DNS_NAME, KEY_VAULT_WILDCARD, "127.0.0.1", "::1"];

/// The root's name constraints: DNS `localhost` and its subdomains, IPv4 127.0.0.0/8, and IPv6
/// `::1`.
pub(crate) fn name_constraints() -> NameConstraints {
    NameConstraints {
        permitted_subtrees: vec![
            GeneralSubtree::DnsName(LOCAL_DNS_NAME.to_owned()),
            GeneralSubtree::IpAddress(CidrSubnet::from_v4_prefix([127, 0, 0, 0], 8)),
            GeneralSubtree::IpAddress(CidrSubnet::from_v6_prefix(
                Ipv6Addr::LOCALHOST.octets(),
                128,
            )),
        ],
        excluded_subtrees: Vec::new(),
    }
}

/// Whether the root's DNS constraint covers a name. An X.509 DNS constraint covers the name
/// itself and every subdomain.
pub(crate) fn covers_dns_name(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name == LOCAL_DNS_NAME
        || name
            .strip_suffix(LOCAL_DNS_NAME)
            .is_some_and(|prefix| prefix.ends_with('.'))
}

/// Whether a concrete DNS name belongs to `localhost` without a DNS lookup.
#[must_use]
pub fn is_local_dns_name(name: &str) -> bool {
    !name.contains('*')
        && !name.ends_with('.')
        && matches!(ServerName::try_from(name), Ok(ServerName::DnsName(_)))
        && covers_dns_name(name)
}

/// Whether a name is a local wildcard such as `*.vault.azure-double.localhost`.
///
/// A local wildcard is one leading `*.` label before a concrete name below `localhost`, and covers
/// each name one label under it. The rest can't be `localhost` itself, so a wildcard never covers
/// every local service name.
#[must_use]
pub fn is_local_wildcard_name(name: &str) -> bool {
    name.strip_prefix("*.")
        .is_some_and(|rest| !rest.eq_ignore_ascii_case(LOCAL_DNS_NAME) && is_local_dns_name(rest))
}

/// Whether the default listener leaf covers this host, not just its root's constraints.
#[must_use]
pub fn authority_leaf_covers(host: &str) -> bool {
    AUTHORITY_NAMES.iter().any(|name| {
        name.strip_prefix("*.").map_or_else(
            || host.eq_ignore_ascii_case(name),
            |suffix| {
                host.split_once('.').is_some_and(|(label, rest)| {
                    !label.is_empty() && rest.eq_ignore_ascii_case(suffix)
                })
            },
        )
    })
}

#[cfg(test)]
mod tests {
    use super::{covers_dns_name, is_local_wildcard_name};

    #[test]
    fn a_local_wildcard_is_one_leading_label_before_a_concrete_local_name() {
        assert!(is_local_wildcard_name("*.vault.azure-double.localhost"));
        assert!(is_local_wildcard_name("*.Keys.LocalHost"));
        for name in [
            "*",
            "*.",
            "*.localhost",
            "*.LOCALHOST",
            "*.*.localhost",
            "**.vault.azure-double.localhost",
            "contoso*.vault.azure-double.localhost",
            "contoso.*.localhost",
            "*.vault.azure-double.localhost.",
            "*.vault.azure.net",
            "vault.azure-double.localhost",
        ] {
            assert!(!is_local_wildcard_name(name), "{name}");
        }
    }

    #[test]
    fn the_constraint_covers_localhost_and_its_subdomains() {
        assert!(covers_dns_name("localhost"));
        assert!(covers_dns_name("LocalHost"));
        assert!(covers_dns_name("login.azure-double.localhost"));
    }

    #[test]
    fn the_constraint_does_not_cover_other_names() {
        assert!(!covers_dns_name("graph.microsoft.com"));
        assert!(!covers_dns_name("notlocalhost"));
        assert!(!covers_dns_name("localhost.example.com"));
    }
}
