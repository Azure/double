//! The local names: the only names the installation root may certify.

use std::net::Ipv6Addr;

use azure_double_cloud::KEY_VAULT_WILDCARD;
use rcgen::{CidrSubnet, GeneralSubtree, NameConstraints};
use rustls::pki_types::ServerName;

/// The DNS name of the authority host.
const LOCAL_DNS_NAME: &str = "localhost";

/// The names the authority leaf certifies: the authority host, each vault's host, and the loopback
/// addresses. A vault's host is its name followed by `.vault.azure-double.localhost`, the Key Vault
/// DNS suffix of Azure Double's own cloud, as it is its name followed by `.vault.azure.net` in the
/// public cloud.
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

/// The names every leaf from [`crate::InstallationRoot::issue_leaf`] covers, before the names a
/// run serves: `localhost` and the loopback addresses.
const LOOPBACK_NAMES: [&str; 3] = [LOCAL_DNS_NAME, "127.0.0.1", "::1"];

/// Whether Azure Double may serve `name` under the name suffix `suffix`.
///
/// A served name is `localhost`, a concrete name below `.<suffix>`, or one leading `*.` label
/// before `suffix` or a concrete name below it, such as `*.vault.azure-double.localhost` for
/// every vault. A name below `.localhost` but outside the suffix, such as `contoso.localhost`,
/// isn't one, so every name a run serves follows one naming rule.
#[must_use]
pub fn is_served_name(name: &str, suffix: &str) -> bool {
    let suffix = suffix.to_ascii_lowercase();
    let under = |name: &str| {
        name.to_ascii_lowercase()
            .strip_suffix(&suffix)
            .is_some_and(|prefix| prefix.len() > 1 && prefix.ends_with('.'))
    };
    if let Some(rest) = name.strip_prefix("*.")
        && is_local_wildcard_name(name)
    {
        rest.eq_ignore_ascii_case(&suffix) || under(rest)
    } else {
        is_local_dns_name(name) && (name.eq_ignore_ascii_case(LOCAL_DNS_NAME) || under(name))
    }
}

/// The names of the leaf that certifies `served`, the names a run serves: `localhost`,
/// `127.0.0.1` and `::1`, then each served name in lowercase, each once, in order.
#[must_use]
pub fn leaf_names<'a>(served: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let mut names: Vec<String> = LOOPBACK_NAMES
        .iter()
        .map(|name| (*name).to_owned())
        .collect();
    for name in served {
        let name = name.to_ascii_lowercase();
        if !names.contains(&name) {
            names.push(name);
        }
    }
    names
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
    use super::{covers_dns_name, is_local_wildcard_name, is_served_name, leaf_names};

    #[test]
    fn a_local_wildcard_is_one_leading_label_before_a_concrete_local_name() {
        assert!(is_local_wildcard_name("*.vault.azure-double.localhost"));
        assert!(is_local_wildcard_name("*.Keys.Azure-Double.LocalHost"));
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
    fn a_served_name_is_localhost_or_under_the_name_suffix() {
        for name in [
            "localhost",
            "LocalHost",
            "graph.azure-double.localhost",
            "Graph.Azure-Double.LocalHost",
            "*.vault.azure-double.localhost",
            "*.azure-double.localhost",
        ] {
            assert!(is_served_name(name, "azure-double.localhost"), "{name}");
        }
        for name in [
            "azure-double.localhost",
            "contoso.localhost",
            "*.vault.localhost",
            "graph.other.localhost",
            "graph.xazure-double.localhost",
            "*.localhost",
            "127.0.0.1",
            "graph.microsoft.com",
        ] {
            assert!(!is_served_name(name, "azure-double.localhost"), "{name}");
        }
        assert!(is_served_name("graph.other.localhost", "other.localhost"));
        assert!(!is_served_name(
            "graph.azure-double.localhost",
            "other.localhost"
        ));
    }

    #[test]
    fn a_leaf_names_the_loopback_names_then_each_served_name_once() {
        assert_eq!(
            leaf_names([
                "Graph.Azure-Double.LocalHost",
                "localhost",
                "*.vault.azure-double.localhost"
            ]),
            [
                "localhost",
                "127.0.0.1",
                "::1",
                "graph.azure-double.localhost",
                "*.vault.azure-double.localhost"
            ]
        );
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
