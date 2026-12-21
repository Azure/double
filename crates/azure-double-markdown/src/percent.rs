//! The `%` escapes of a link target.

use std::{collections::HashSet, hash::BuildHasher};

/// Returns `text` with each `%` and two hexadecimal digits replaced by the
/// byte they name, as in `%20` for a space.
///
/// A link's fragment is written this way, so a check decodes it before it
/// compares it with an anchor. A check that decodes a path must keep the
/// result inside the files it checks, because an escape can spell an absolute
/// or network path. Bytes that aren't UTF-8 become U+FFFD.
#[must_use]
pub fn decoded(text: &str) -> String {
    percent_encoding::percent_decode_str(text)
        .decode_utf8_lossy()
        .into_owned()
}
/// Whether `fragment`, as a link writes it, names one of `anchors`: either as
/// written or with its `%` escapes decoded, the two forms that HTML tries in
/// turn when it looks for the element that a fragment names.
#[must_use]
pub fn names<S: BuildHasher>(anchors: &HashSet<String, S>, fragment: &str) -> bool {
    anchors.contains(fragment) || anchors.contains(&decoded(fragment))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_escape_becomes_its_byte() {
        assert_eq!(decoded("caf%C3%A9%20au%2flait"), "caf\u{e9} au/lait");
        assert_eq!(decoded("100%"), "100%");
        assert_eq!(decoded("%zz%4"), "%zz%4");
        assert_eq!(decoded("%+A %-1 % A %41"), "%+A %-1 % A A");
    }

    #[test]
    fn a_fragment_names_an_anchor_as_written_or_decoded() {
        let anchors = HashSet::from(["a%41".to_owned(), "caf\u{e9}".to_owned()]);
        assert!(names(&anchors, "a%41"));
        assert!(names(&anchors, "caf%C3%A9"));
        assert!(!names(&anchors, "aA"));
    }
}
