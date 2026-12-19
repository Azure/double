//! Randomness: the seeded source of generated identifiers.

use std::fmt;
use std::hash::{BuildHasher, Hasher, RandomState};

/// One environment's source of generated values, such as object identifiers.
///
/// Values come from the environment's seed through the `SplitMix64` algorithm, so the same seed
/// gives the same values in the same order. Anyone who knows the seed can predict every value, so
/// keys and secrets never come from this source. They come from the operating system's random
/// source instead.
///
/// ```
/// use azure_double_ambient::Randomness;
///
/// let mut first = Randomness::from_seed(42);
/// let mut second = Randomness::from_seed(first.seed());
/// assert_eq!(first.next_guid(), second.next_guid());
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Randomness {
    seed: u64,
    state: u64,
}

impl Randomness {
    /// Creates a source for a new environment, with a seed derived from the standard library's
    /// randomly keyed hasher, [`RandomState`].
    #[must_use]
    #[expect(
        clippy::disallowed_methods,
        reason = "this is the seeded source; its seed is the one value drawn from the host"
    )]
    pub fn new() -> Self {
        Self::from_seed(RandomState::new().build_hasher().finish())
    }

    /// Creates a source that starts the sequence for `seed`.
    #[must_use]
    pub const fn from_seed(seed: u64) -> Self {
        Self { seed, state: seed }
    }

    /// Returns the seed, so a scenario can record it and set it again in a rerun.
    #[must_use]
    pub const fn seed(&self) -> u64 {
        self.seed
    }

    /// Restarts the sequence from `seed`.
    pub fn set_seed(&mut self, seed: u64) {
        *self = Self::from_seed(seed);
    }

    /// Returns the next generated identifier.
    pub fn next_guid(&mut self) -> Guid {
        let random = (u128::from(self.next_u64()) << 64) | u128::from(self.next_u64());
        Guid(((random & !GUID_VERSION_MASK) | GUID_VERSION_4).to_be_bytes())
    }

    /// Advances the `SplitMix64` sequence by one value.
    fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut value = self.state;
        value = (value ^ (value >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        value = (value ^ (value >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        value ^ (value >> 31)
    }
}

/// The version and variant bits of a GUID.
const GUID_VERSION_MASK: u128 = 0x0000_0000_0000_f000_c000_0000_0000_0000;
/// Version 4 and the RFC 9562 variant.
const GUID_VERSION_4: u128 = 0x0000_0000_0000_4000_8000_0000_0000_0000;

impl Default for Randomness {
    fn default() -> Self {
        Self::new()
    }
}

/// A generated identifier in the GUID format that Azure uses for object and tenant identifiers.
///
/// It displays as 32 lowercase hexadecimal digits in groups of 8, 4, 4, 4, and 12, separated by
/// hyphens. It carries the version and variant bits of a random UUID, as
/// [RFC 9562](https://www.rfc-editor.org/rfc/rfc9562#name-uuid-version-4) defines them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Guid([u8; 16]);

impl fmt::Display for Guid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, byte) in self.0.iter().enumerate() {
            if matches!(index, 4 | 6 | 8 | 10) {
                f.write_str("-")?;
            }
            write!(f, "{byte:02x}")?;
        }
        Ok(())
    }
}
