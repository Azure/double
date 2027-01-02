//! Which `api-version` a Resource Manager request selects.
//!
//! A proof package also builds this file as its own library, and Verus checks [`select`] against
//! its contract. The proof takes the parsed field values and the supported versions as inputs.
//! Query parsing, authentication, error responses and subscription lookup stay with the caller.

#[cfg(feature = "verus")]
use vstd::prelude::*;

/// What the `api-version` fields of a request select.
#[cfg_attr(feature = "verus", vstd::prelude::verus_verify)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Selection {
    /// The request sends no `api-version` field.
    Missing,
    /// The request sends more than one field, or one value that isn't supported.
    Invalid,
    /// The request sends one supported value, at this position in the supported versions.
    Selected(usize),
}

/// Selects from `supported` the version that `versions`, the values of the request's
/// `api-version` fields, name.
#[cfg_attr(
    feature = "verus",
    vstd::prelude::verus_spec(result =>
        ensures
            match result {
                Selection::Missing => versions@.len() == 0,
                Selection::Invalid => versions@.len() > 0 && (versions@.len() != 1
                    || forall|i: int| 0 <= i < supported@.len()
                        ==> (#[trigger] supported@[i])@ != versions@[0]@),
                Selection::Selected(index) => versions@.len() == 1
                    && index < supported@.len()
                    && supported@[index as int]@ == versions@[0]@,
            },
    )
)]
pub(crate) fn select(supported: &[&str], versions: &[&str]) -> Selection {
    if versions.is_empty() {
        return Selection::Missing;
    }
    if versions.len() != 1 {
        return Selection::Invalid;
    }

    match position(supported, versions[0], 0) {
        Some(index) => Selection::Selected(index),
        None => Selection::Invalid,
    }
}

/// The first position at or after `from` that holds `version`. Recursion gives Verus its
/// induction without a loop invariant.
#[cfg_attr(
    feature = "verus",
    vstd::prelude::verus_spec(result =>
        requires from <= supported@.len(),
        ensures
            match result {
                Some(index) => index < supported@.len()
                    && supported@[index as int]@ == version@,
                None => forall|i: int| from <= i < supported@.len()
                    ==> (#[trigger] supported@[i])@ != version@,
            },
        decreases supported@.len() - from,
    )
)]
fn position(supported: &[&str], version: &str, from: usize) -> Option<usize> {
    if from == supported.len() {
        None
    } else if supported[from] == version {
        Some(from)
    } else {
        position(supported, version, from + 1)
    }
}

#[cfg(test)]
mod tests {
    use super::{Selection, select};

    const SUPPORTED: &[&str] = &["2022-12-01", "2021-01-01", "2016-06-01"];

    #[test]
    fn selects_only_a_single_supported_value() {
        for (index, version) in SUPPORTED.iter().enumerate() {
            assert_eq!(select(SUPPORTED, &[version]), Selection::Selected(index));
        }
    }

    #[test]
    fn distinguishes_missing_from_invalid_values() {
        assert_eq!(select(SUPPORTED, &[]), Selection::Missing);
        assert_eq!(select(SUPPORTED, &[""]), Selection::Invalid);
        assert_eq!(select(SUPPORTED, &["2099-01-01"]), Selection::Invalid);
    }

    #[test]
    fn refuses_all_repeated_values_including_identical_supported_values() {
        assert_eq!(
            select(SUPPORTED, &["2022-12-01", "2022-12-01"]),
            Selection::Invalid
        );
        assert_eq!(
            select(SUPPORTED, &["2022-12-01", "2016-06-01"]),
            Selection::Invalid
        );
        assert_eq!(select(SUPPORTED, &["2022-12-01", ""]), Selection::Invalid);
    }
}
