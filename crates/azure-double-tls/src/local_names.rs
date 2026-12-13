//! The local names: the only names the installation root may certify.

use std::net::Ipv6Addr;

use rcgen::{CidrSubnet, GeneralSubtree, NameConstraints};

/// The DNS name of the authority host.
const LOCAL_DNS_NAME: &str = "localhost";

/// The names the authority leaf certifies: the authority host, each vault's host, and the
/// loopback addresses. A vault's host is its name followed by `.vault.localhost`, as it is its
/// name followed by `.vault.azure.net` in the public cloud.
pub(crate) const AUTHORITY_NAMES: [&str; 4] =
    [LOCAL_DNS_NAME, "*.vault.localhost", "127.0.0.1", "::1"];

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
