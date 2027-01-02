//! Address prefixes in CIDR notation, such as `10.0.0.0/16`, and the rules Microsoft documents for
//! the ranges of a network and its subnets.

use std::net::IpAddr;

/// The IPv4 ranges that Azure doesn't allow in a network's address space
/// (<https://learn.microsoft.com/azure/virtual-network/virtual-networks-faq#what-address-ranges-can-i-use-in-my-virtual-networks>).
const RESERVED: [Prefix; 5] = [
    Prefix::v4([224, 0, 0, 0], 4),
    Prefix::v4([255, 255, 255, 255], 32),
    Prefix::v4([127, 0, 0, 0], 8),
    Prefix::v4([169, 254, 0, 0], 16),
    Prefix::v4([168, 63, 129, 16], 32),
];

/// An address range as the request wrote it, which a read returns, and the prefix it names.
#[derive(Clone, Debug)]
pub(crate) struct Range {
    pub(crate) text: String,
    pub(crate) prefix: Prefix,
}

impl Range {
    /// Reads `text` as [`Prefix::parse`] does.
    pub(crate) fn parse(text: &str) -> Option<Self> {
        Prefix::parse(text).map(|prefix| Self {
            text: text.to_owned(),
            prefix,
        })
    }
}

/// One address prefix: its address family, its network address as a number, and its length.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Prefix {
    v6: bool,
    network: u128,
    length: u32,
}

impl Prefix {
    /// Reads `text` as `<address>/<length>`, an IPv4 or IPv6 address and a length no longer than
    /// the address, with no bit set after the length. Returns `None` for anything else.
    pub(crate) fn parse(text: &str) -> Option<Self> {
        let (address, length) = text.split_once('/')?;
        if length.is_empty() || !length.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        let length: u32 = length.parse().ok()?;
        let (v6, bits, network) = match address.parse::<IpAddr>().ok()? {
            IpAddr::V4(address) => (false, 32, u128::from(u32::from(address))),
            IpAddr::V6(address) => (true, 128, u128::from(address)),
        };
        if length > bits || network & !mask(length, bits) != 0 {
            return None;
        }
        Some(Self {
            v6,
            network,
            length,
        })
    }

    const fn v4(address: [u8; 4], length: u32) -> Self {
        Self {
            v6: false,
            network: u32::from_be_bytes(address) as u128,
            length,
        }
    }

    /// Whether the range includes an address that Azure reserves.
    pub(crate) fn is_reserved(self) -> bool {
        RESERVED.iter().any(|reserved| reserved.overlaps(self))
    }

    /// Whether Azure allows a subnet of this size: `/2` to `/29` for IPv4, and `/64` for IPv6
    /// (<https://learn.microsoft.com/azure/virtual-network/virtual-networks-faq#how-small-and-how-large-can-virtual-networks-and-subnets-be>).
    pub(crate) fn fits_a_subnet(self) -> bool {
        if self.v6 {
            self.length == 64
        } else {
            (2..=29).contains(&self.length)
        }
    }

    fn bits(self) -> u32 {
        if self.v6 { 128 } else { 32 }
    }

    /// Whether every address of `inner` is an address of `self`.
    pub(crate) fn contains(self, inner: Self) -> bool {
        self.v6 == inner.v6
            && self.length <= inner.length
            && inner.network & mask(self.length, self.bits()) == self.network
    }

    /// Whether `self` and `other` share an address.
    pub(crate) fn overlaps(self, other: Self) -> bool {
        self.contains(other) || other.contains(self)
    }
}

/// The mask of the first `length` bits of a `bits`-bit address, as the low bits of a `u128`.
fn mask(length: u32, bits: u32) -> u128 {
    let all = if bits == 128 {
        u128::MAX
    } else {
        (1u128 << bits) - 1
    };
    if length == 0 {
        0
    } else {
        // `length` is at least 1 here, so the shift is at most 127.
        all & !((1u128 << (bits - length)) - 1)
    }
}

#[cfg(test)]
mod tests {
    use super::Prefix;

    fn prefix(text: &str) -> Prefix {
        Prefix::parse(text).unwrap_or_else(|| panic!("{text} is a prefix"))
    }

    #[test]
    fn reads_ipv4_and_ipv6_prefixes_and_refuses_other_text() {
        for text in [
            "10.0.0.0/16",
            "0.0.0.0/0",
            "10.0.0.1/32",
            "fd00::/8",
            "::/0",
        ] {
            assert!(Prefix::parse(text).is_some(), "{text}");
        }
        for text in [
            "10.0.0.0",
            "10.0.0.0/",
            "10.0.0.0/33",
            "10.0.0.1/24",
            "10.0.0.0/+8",
            "fd00::1/8",
            "network/8",
        ] {
            assert!(Prefix::parse(text).is_none(), "{text}");
        }
    }

    #[test]
    fn a_subnet_inside_the_address_space_is_contained_and_one_outside_is_not() {
        let space = prefix("10.0.0.0/16");
        assert!(space.contains(prefix("10.0.0.0/24")));
        assert!(space.contains(prefix("10.0.255.0/24")));
        assert!(space.contains(space));
        assert!(!space.contains(prefix("192.168.0.0/24")));
        assert!(!space.contains(prefix("10.0.0.0/8")));
        assert!(!space.contains(prefix("fd00::/64")));
        assert!(prefix("0.0.0.0/0").contains(prefix("192.168.0.0/24")));
    }

    #[test]
    fn overlapping_subnets_share_an_address_and_neighbors_do_not() {
        assert!(prefix("10.0.0.0/24").overlaps(prefix("10.0.0.128/25")));
        assert!(prefix("10.0.0.128/25").overlaps(prefix("10.0.0.0/24")));
        assert!(!prefix("10.0.0.0/24").overlaps(prefix("10.0.1.0/24")));
        assert!(prefix("fd00::/64").overlaps(prefix("fd00::/80")));
        assert!(!prefix("fd00::/64").overlaps(prefix("fd00:0:0:1::/64")));
    }
}
