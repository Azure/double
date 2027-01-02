#[cfg(feature = "verus")]
use vstd::prelude::*;

#[cfg_attr(feature = "verus", vstd::prelude::verus_verify)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Selection {
    Missing,
    Invalid,
    Selected,
}

#[cfg_attr(
    feature = "verus",
    vstd::prelude::verus_spec(result =>
        ensures
            match result {
                Selection::Missing => versions@.len() == 0,
                Selection::Invalid => versions@.len() > 0
                    && (versions@.len() != 1 || !supported.contains(&versions[0])),
                Selection::Selected => versions@.len() == 1
                    && supported.contains(&versions[0]),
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

    if supported.contains(&versions[0]) {
        Selection::Selected
    } else {
        Selection::Invalid
    }
}

#[cfg(test)]
mod tests {
    use super::{Selection, select};

    const SUPPORTED: &[&str] = &["2022-12-01", "2021-01-01", "2016-06-01"];

    #[test]
    fn selects_only_a_single_supported_value() {
        assert_eq!(select(SUPPORTED, &["2021-01-01"]), Selection::Selected);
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
