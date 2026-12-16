//! Splits DER encodings into their elements, enough to compare one certificate's fields with
//! another's.

/// One DER element.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Element<'a> {
    /// The tag byte.
    pub(crate) tag: u8,
    /// The contents, after the tag and length.
    pub(crate) contents: &'a [u8],
    /// The whole encoding: tag, length, and contents.
    pub(crate) encoded: &'a [u8],
}

/// The tag of a constructed SEQUENCE.
pub(crate) const SEQUENCE: u8 = 0x30;

/// The tag of a BIT STRING.
pub(crate) const BIT_STRING: u8 = 0x03;

/// Splits `input` into the elements it holds, in order. Returns `None` when an element uses a
/// tag of more than one byte, an indefinite or non-minimal length, or runs past the end of
/// `input`.
pub(crate) fn elements(mut input: &[u8]) -> Option<Vec<Element<'_>>> {
    let mut found = Vec::new();
    while !input.is_empty() {
        let (element, rest) = element(input)?;
        found.push(element);
        input = rest;
    }
    Some(found)
}

/// Reads `input` as exactly one SEQUENCE and returns the elements it holds.
pub(crate) fn sequence(input: &[u8]) -> Option<Vec<Element<'_>>> {
    match elements(input)?.as_slice() {
        [only] if only.tag == SEQUENCE => elements(only.contents),
        _ => None,
    }
}

/// Encodes one element with `tag` and `contents`, using the shortest definite length.
#[cfg(any(unix, windows, test))]
pub(crate) fn encode(tag: u8, contents: &[u8]) -> Vec<u8> {
    let length = contents.len().to_be_bytes();
    let first = length
        .iter()
        .position(|&byte| byte != 0)
        .unwrap_or(length.len() - 1);
    let significant = &length[first..];
    let mut encoded = vec![tag];
    match significant {
        [short] if *short < 0x80 => encoded.push(*short),
        _ => {
            #[expect(
                clippy::cast_possible_truncation,
                reason = "a length has at most eight bytes"
            )]
            let count = significant.len() as u8;
            encoded.push(0x80 | count);
            encoded.extend_from_slice(significant);
        }
    }
    encoded.extend_from_slice(contents);
    encoded
}

/// Reads the first element of `input` and returns it with the bytes that follow it.
fn element(input: &[u8]) -> Option<(Element<'_>, &[u8])> {
    let (&tag, rest) = input.split_first()?;
    if tag & 0x1F == 0x1F {
        return None;
    }
    let (&first, rest) = rest.split_first()?;
    let (length, rest) = if first < 0x80 {
        (usize::from(first), rest)
    } else {
        let count = usize::from(first & 0x7F);
        if count == 0 || count > 4 || rest.len() < count {
            return None;
        }
        let (bytes, rest) = rest.split_at(count);
        if bytes.first() == Some(&0) {
            return None;
        }
        let length = bytes
            .iter()
            .fold(0_usize, |length, &byte| (length << 8) | usize::from(byte));
        if length < 0x80 {
            return None;
        }
        (length, rest)
    };
    if rest.len() < length {
        return None;
    }
    let (contents, remaining) = rest.split_at(length);
    let header = input.len() - rest.len();
    let (encoded, _) = input.split_at(header + length);
    Some((
        Element {
            tag,
            contents,
            encoded,
        },
        remaining,
    ))
}

#[cfg(test)]
mod tests {
    use super::{SEQUENCE, elements, encode, sequence};

    #[test]
    fn encodes_short_and_long_lengths_that_split_back() {
        assert_eq!(encode(0x04, &[]), [0x04, 0x00]);
        assert_eq!(encode(0x04, &[0xAB; 0x7F])[..2], [0x04, 0x7F]);
        assert_eq!(encode(0x04, &[0xAB; 0x80])[..3], [0x04, 0x81, 0x80]);
        assert_eq!(encode(0x04, &[0xAB; 0x100])[..4], [0x04, 0x82, 0x01, 0x00]);
        for length in [0, 1, 0x7F, 0x80, 0xFF, 0x100, 0x1_0000] {
            let contents = vec![0x5A; length];
            let encoded = encode(0x30, &contents);
            let found = elements(&encoded).unwrap();
            assert_eq!(found.len(), 1, "{length}");
            assert_eq!(found[0].tag, 0x30, "{length}");
            assert_eq!(found[0].contents, contents.as_slice(), "{length}");
        }
    }

    #[test]
    fn splits_short_and_long_lengths() {
        let mut long = vec![0x04, 0x81, 0x80];
        long.extend([0xAB; 0x80]);
        let mut input = vec![0x02, 0x01, 0x05];
        input.extend(&long);
        let found = elements(&input).unwrap();
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].tag, 0x02);
        assert_eq!(found[0].contents, [0x05]);
        assert_eq!(found[0].encoded, [0x02, 0x01, 0x05]);
        assert_eq!(found[1].tag, 0x04);
        assert_eq!(found[1].contents.len(), 0x80);
        assert_eq!(found[1].encoded, long.as_slice());
    }

    #[test]
    fn reads_one_sequence_and_its_elements() {
        let input = [SEQUENCE, 0x06, 0x02, 0x01, 0x01, 0x05, 0x01, 0x00];
        let found = sequence(&input).unwrap();
        assert_eq!(found.len(), 2);
        assert_eq!(found[1].encoded, [0x05, 0x01, 0x00]);
    }

    #[test]
    fn refuses_malformed_encodings() {
        let cases: [(&str, &[u8]); 8] = [
            ("truncated contents", &[0x04, 0x02, 0x00]),
            ("missing length", &[0x04]),
            ("multi-byte tag", &[0x1F, 0x01, 0x00]),
            ("indefinite length", &[0x30, 0x80, 0x00, 0x00]),
            (
                "length with a leading zero",
                &[0x04, 0x82, 0x00, 0x01, 0x00],
            ),
            ("long form for a short length", &[0x04, 0x81, 0x01, 0x00]),
            (
                "length too large",
                &[0x04, 0x85, 0x01, 0x00, 0x00, 0x00, 0x00],
            ),
            ("truncated long length", &[0x04, 0x82, 0x01]),
        ];
        for (case, input) in cases {
            assert_eq!(elements(input), None, "{case}");
        }
    }

    #[test]
    fn a_sequence_refuses_trailing_bytes_and_other_tags() {
        assert_eq!(sequence(&[SEQUENCE, 0x00, 0x05, 0x00]), None);
        assert_eq!(sequence(&[0x31, 0x00]), None);
        assert_eq!(sequence(&[SEQUENCE, 0x00]), Some(Vec::new()));
    }
}
