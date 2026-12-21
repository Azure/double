//! The `%` escapes of a link target.

/// Returns `text` with each `%` and two hexadecimal digits replaced by the
/// byte they name, as in `%20` for a space.
///
/// A link's fragment is written this way, so a check decodes it before it
/// compares it with an anchor. A check that decodes a path must keep the
/// result inside the files it checks, because an escape can spell an absolute
/// or network path. Bytes that aren't UTF-8 become U+FFFD.
#[must_use]
pub fn decoded(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let byte = text
            .get(at + 1..at + 3)
            .filter(|_| bytes[at] == b'%')
            .and_then(|digits| u8::from_str_radix(digits, 16).ok());
        if let Some(byte) = byte {
            decoded.push(byte);
            at += 3;
        } else {
            decoded.push(bytes[at]);
            at += 1;
        }
    }
    String::from_utf8_lossy(&decoded).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_escape_becomes_its_byte() {
        assert_eq!(decoded("caf%C3%A9%20au%2flait"), "caf\u{e9} au/lait");
        assert_eq!(decoded("100%"), "100%");
        assert_eq!(decoded("%zz%4"), "%zz%4");
    }
}
