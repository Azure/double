//! Randomness: the seeded source of generated identifiers.

use std::hash::{BuildHasher, Hasher, RandomState};
use std::sync::atomic::{AtomicU64, Ordering};

use azure_double_guid::Guid;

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

    /// Returns the source for the sequence that `name` names under this source's seed. Each
    /// service takes its own, so two services don't generate the same identifiers, and one
    /// service's requests don't change another's. The same seed and name give the same sequence,
    /// however far this source has advanced.
    ///
    /// ```
    /// use azure_double_ambient::Randomness;
    ///
    /// let environment = Randomness::from_seed(42);
    /// assert_eq!(environment.stream("mail"), environment.stream("mail"));
    /// assert_ne!(environment.stream("mail"), environment.stream("devops"));
    /// ```
    #[must_use]
    pub fn stream(&self, name: &str) -> Self {
        let seed = name.bytes().fold(self.seed, |state, byte| {
            mix(state.wrapping_add(GOLDEN_GAMMA) ^ u64::from(byte))
        });
        Self::from_seed(seed)
    }

    /// Returns the next generated identifier: a GUID with the version and variant bits of a random
    /// UUID, as [RFC 9562](https://www.rfc-editor.org/rfc/rfc9562#name-uuid-version-4) defines them.
    pub fn next_guid(&mut self) -> Guid {
        let random = (u128::from(self.next_u64()) << 64) | u128::from(self.next_u64());
        Guid::from_u128((random & !GUID_VERSION_MASK) | GUID_VERSION_4)
    }

    /// Returns the identifier at `position` in the identifiers `seed` names, without a source to
    /// step, so a caller that counts its own positions can generate them from many threads.
    ///
    /// The seed and the position stay separate inputs to a 128-bit permutation, so two different
    /// pairs give two different values before the version and variant bits are set. Setting those
    /// bits drops six of the 128 bits, so two different pairs can still give the same identifier.
    ///
    /// ```
    /// use azure_double_ambient::Randomness;
    ///
    /// assert_eq!(Randomness::guid_at(42, 3), Randomness::guid_at(42, 3));
    /// assert_ne!(Randomness::guid_at(7, 1), Randomness::guid_at(8, 0));
    /// ```
    #[must_use]
    pub fn guid_at(seed: u64, position: u64) -> Guid {
        // Four Feistel rounds: each round is invertible whatever `mix` does, so the whole is too.
        let (mut left, mut right) = (seed, position);
        for round in 1..=4_u64 {
            (left, right) = (
                right,
                left ^ mix(right.wrapping_add(round.wrapping_mul(GOLDEN_GAMMA))),
            );
        }
        let value = (u128::from(left) << 64) | u128::from(right);
        Guid::from_u128((value & !GUID_VERSION_MASK) | GUID_VERSION_4)
    }

    /// Advances the `SplitMix64` sequence by one value.
    fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(GOLDEN_GAMMA);
        mix(self.state)
    }
}

/// The identifiers of one seed, which many threads draw from, each taking the next position.
///
/// ```
/// use azure_double_ambient::{Randomness, Sequence};
///
/// let sequence = Sequence::new(42);
/// assert_eq!(sequence.next_guid(), Randomness::guid_at(42, 0));
/// assert_eq!(sequence.next_guid(), Randomness::guid_at(42, 1));
/// ```
#[derive(Debug)]
pub struct Sequence {
    seed: u64,
    position: AtomicU64,
}

impl Sequence {
    /// The identifiers of `seed`, starting at the first.
    #[must_use]
    pub const fn new(seed: u64) -> Self {
        Self {
            seed,
            position: AtomicU64::new(0),
        }
    }

    /// Returns the identifier at the next position.
    pub fn next_guid(&self) -> Guid {
        Randomness::guid_at(self.seed, self.position.fetch_add(1, Ordering::Relaxed))
    }
}

impl Default for Sequence {
    /// The identifiers of a seed drawn from the host, as [`Randomness::new`] draws one.
    fn default() -> Self {
        Self::new(Randomness::new().seed())
    }
}

/// The `SplitMix64` increment.
const GOLDEN_GAMMA: u64 = 0x9e37_79b9_7f4a_7c15;

/// The `SplitMix64` output function, which scrambles one state into one value.
const fn mix(mut value: u64) -> u64 {
    value = (value ^ (value >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    value = (value ^ (value >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    value ^ (value >> 31)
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
