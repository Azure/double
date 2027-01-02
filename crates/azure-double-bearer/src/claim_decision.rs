//! The decision on a bearer token's parsed claims.
//!
//! [`decide`] covers the parsed issuer, audience, `exp` and `nbf` results: whether the issuer and
//! audience matched, and how `exp` and `nbf` compare with the service time. Signature checks and
//! claim parsing stay with the caller.

#[cfg(feature = "verus")]
use vstd::prelude::*;

/// A token that passes the claim checks, or passes all of them except that it has expired.
#[cfg_attr(feature = "verus", vstd::prelude::verus_verify)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ClaimDecision {
    Current,
    Expired { exp: u64, now: u64 },
}

/// Decides a token from the caller's issuer and audience comparisons and its times, or `None`
/// when the token fails.
#[cfg_attr(
    feature = "verus",
    vstd::prelude::verus_spec(result =>
        ensures
            result == if issuer_matches && audience_matches && nbf <= now && exp != now {
                if exp < now {
                    Some(ClaimDecision::Expired { exp, now })
                } else {
                    Some(ClaimDecision::Current)
                }
            } else {
                None
            },
    )
)]
pub(crate) fn decide(
    issuer_matches: bool,
    audience_matches: bool,
    exp: u64,
    nbf: u64,
    now: u64,
) -> Option<ClaimDecision> {
    if !issuer_matches || !audience_matches || exp == now || nbf > now {
        return None;
    }
    if exp < now {
        Some(ClaimDecision::Expired { exp, now })
    } else {
        Some(ClaimDecision::Current)
    }
}

#[cfg(test)]
mod tests {
    use super::{ClaimDecision, decide};

    #[test]
    fn refuses_issuer_audience_and_time_mismatches() {
        assert_eq!(decide(false, true, 11, 9, 10), None);
        assert_eq!(decide(true, false, 11, 9, 10), None);
        assert_eq!(decide(false, false, 9, 11, 10), None);
        assert_eq!(decide(true, true, 11, 11, 10), None);
        assert_eq!(decide(true, true, 10, 9, 10), None);
    }

    #[test]
    fn distinguishes_expiration_and_adjacent_times() {
        assert_eq!(
            decide(true, true, 9, 9, 10),
            Some(ClaimDecision::Expired { exp: 9, now: 10 })
        );
        assert_eq!(decide(true, true, 11, 9, 10), Some(ClaimDecision::Current));
        assert_eq!(decide(true, true, 11, 10, 10), Some(ClaimDecision::Current));
        assert_eq!(decide(true, true, 10, 10, 10), None);
    }

    #[test]
    fn handles_unsigned_limits_and_competing_refusals() {
        let max = u64::MAX;
        assert_eq!(decide(true, true, max, max, max), None);
        assert_eq!(
            decide(true, true, max, max - 1, max - 1),
            Some(ClaimDecision::Current)
        );
        assert_eq!(
            decide(true, true, max - 1, max - 1, max),
            Some(ClaimDecision::Expired {
                exp: max - 1,
                now: max
            })
        );
        assert_eq!(decide(true, true, max - 1, max, max - 1), None);
    }
}
