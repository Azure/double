//! Decoding of `application/x-www-form-urlencoded` text, as a request body carries it.

use std::collections::HashMap;

/// `text` with each `+` read as a space and its percent-encoded bytes decoded.
fn decode(text: &str) -> String {
    crate::resources::decode(&text.replace('+', " "))
}

/// The decoded `name=value` pairs of `input`. A part without `=` is left out, and the last value
/// of a repeated name wins.
#[must_use]
pub fn fields(input: &str) -> HashMap<String, String> {
    input
        .split('&')
        .filter_map(|pair| {
            let (name, value) = pair.split_once('=')?;
            Some((decode(name), decode(value)))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{decode, fields};

    #[test]
    fn decodes_spaces_and_escapes() {
        assert_eq!(decode("a+b%2Bc%3d"), "a b+c=");
        assert_eq!(decode("100% %zz %4"), "100% %zz %4");
    }

    #[test]
    fn reads_named_values() {
        let read = fields("a=1&flag&a=2&b%20c=d+e");
        assert_eq!(read.len(), 2);
        assert_eq!(read["a"], "2");
        assert_eq!(read["b c"], "d e");
    }
}
