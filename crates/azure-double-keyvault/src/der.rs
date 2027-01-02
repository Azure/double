//! A small DER writer and reader (ITU-T X.690) for the keys, certificates and PKCS #12 files that
//! the vault builds and reads. `rcgen` writes the certificates and requests, and doesn't export
//! its DER writer or read a PKCS #12 file. The reader refuses what DER forbids: an indefinite
//! length, and a length in more bytes than it needs.

pub(crate) const BOOLEAN: u8 = 0x01;
pub(crate) const INTEGER: u8 = 0x02;
pub(crate) const BIT_STRING: u8 = 0x03;
pub(crate) const OCTET_STRING: u8 = 0x04;
pub(crate) const NULL: u8 = 0x05;
pub(crate) const OID: u8 = 0x06;
pub(crate) const UTF8_STRING: u8 = 0x0c;
pub(crate) const BMP_STRING: u8 = 0x1e;
pub(crate) const SEQUENCE: u8 = 0x30;
pub(crate) const SET: u8 = 0x31;
/// The tag of an explicit or constructed context-specific `[0]`.
pub(crate) const CONTEXT_0: u8 = 0xa0;
/// The tag of an explicit context-specific `[3]`.
pub(crate) const CONTEXT_3: u8 = 0xa3;
/// The tag of a primitive, implicitly tagged context-specific `[0]`.
pub(crate) const IMPLICIT_0: u8 = 0x80;

/// One element: `tag`, then the length of `content`, then `content`.
pub(crate) fn tlv(tag: u8, content: &[u8]) -> Vec<u8> {
    let mut out = vec![tag];
    let length: Vec<u8> = content
        .len()
        .to_be_bytes()
        .into_iter()
        .skip_while(|byte| *byte == 0)
        .collect();
    match length.as_slice() {
        [] => out.push(0),
        [short] if *short < 0x80 => out.push(*short),
        long => {
            out.push(long.iter().fold(0x80, |count, _| count + 1));
            out.extend_from_slice(long);
        }
    }
    out.extend_from_slice(content);
    out
}

/// A SEQUENCE of the already encoded `parts`.
pub(crate) fn sequence(parts: &[&[u8]]) -> Vec<u8> {
    tlv(SEQUENCE, &parts.concat())
}

/// A SET of the already encoded `parts`, which callers give in DER order.
pub(crate) fn set(parts: &[&[u8]]) -> Vec<u8> {
    tlv(SET, &parts.concat())
}

/// An explicit context-specific `[0]` around the already encoded `inner`.
pub(crate) fn explicit_0(inner: &[u8]) -> Vec<u8> {
    tlv(CONTEXT_0, inner)
}

/// An OBJECT IDENTIFIER's content octets for `arcs`.
pub(crate) fn oid_content(arcs: &[u64]) -> Vec<u8> {
    let mut out = Vec::new();
    if let [first, second, rest @ ..] = arcs {
        push_base128(&mut out, first * 40 + second);
        for arc in rest {
            push_base128(&mut out, *arc);
        }
    }
    out
}

fn push_base128(out: &mut Vec<u8>, value: u64) {
    let group = |value: u64| value.to_le_bytes()[0] & 0x7f;
    let mut groups = vec![group(value)];
    let mut rest = value >> 7;
    while rest > 0 {
        groups.push(0x80 | group(rest));
        rest >>= 7;
    }
    out.extend(groups.iter().rev());
}

/// An OBJECT IDENTIFIER element for `arcs`.
pub(crate) fn oid(arcs: &[u64]) -> Vec<u8> {
    tlv(OID, &oid_content(arcs))
}

/// A non-negative INTEGER whose big-endian magnitude is `magnitude`.
pub(crate) fn unsigned(magnitude: &[u8]) -> Vec<u8> {
    let start = magnitude
        .iter()
        .position(|byte| *byte != 0)
        .unwrap_or(magnitude.len());
    let trimmed = &magnitude[start..];
    let mut content = Vec::with_capacity(trimmed.len() + 1);
    if trimmed.first().is_none_or(|byte| byte & 0x80 != 0) {
        content.push(0);
    }
    content.extend_from_slice(trimmed);
    tlv(INTEGER, &content)
}

/// A non-negative INTEGER of the value `value`.
pub(crate) fn integer(value: u32) -> Vec<u8> {
    unsigned(&value.to_be_bytes())
}

/// An OCTET STRING.
pub(crate) fn octet_string(bytes: &[u8]) -> Vec<u8> {
    tlv(OCTET_STRING, bytes)
}

/// An `AlgorithmIdentifier` with the OID `arcs` and NULL parameters.
pub(crate) fn algorithm_with_null(arcs: &[u64]) -> Vec<u8> {
    sequence(&[&oid(arcs), &tlv(NULL, &[])])
}

/// Reads DER elements one after another from a byte slice.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Reader<'a> {
    rest: &'a [u8],
}

/// One element a [`Reader`] read.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Element<'a> {
    pub(crate) tag: u8,
    pub(crate) content: &'a [u8],
    /// The element's tag, length and content together.
    pub(crate) whole: &'a [u8],
}

impl<'a> Reader<'a> {
    pub(crate) fn new(input: &'a [u8]) -> Self {
        Self { rest: input }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.rest.is_empty()
    }

    fn peek_tag(&self) -> Option<u8> {
        self.rest.first().copied()
    }

    /// The next element, whatever its tag.
    pub(crate) fn any(&mut self) -> Option<Element<'a>> {
        let (&tag, after) = self.rest.split_first()?;
        let (&first, after) = after.split_first()?;
        let (length, after) = if first < 0x80 {
            (usize::from(first), after)
        } else {
            let count = usize::from(first & 0x7f);
            if count == 0 || count > 4 || after.len() < count {
                return None;
            }
            let (bytes, after) = after.split_at(count);
            let short = count == 1 && bytes.first().is_some_and(|byte| *byte < 0x80);
            if short || bytes.first() == Some(&0) {
                return None;
            }
            let length = bytes
                .iter()
                .fold(0_usize, |length, byte| (length << 8) | usize::from(*byte));
            (length, after)
        };
        if after.len() < length {
            return None;
        }
        let (content, after) = after.split_at(length);
        let header = self.rest.len() - after.len() - length;
        let whole = &self.rest[..header + length];
        self.rest = after;
        Some(Element {
            tag,
            content,
            whole,
        })
    }

    /// The next element's content when its tag is `tag`.
    pub(crate) fn expect(&mut self, tag: u8) -> Option<&'a [u8]> {
        let element = self.any()?;
        (element.tag == tag).then_some(element.content)
    }

    /// The next element when its tag is `tag`, without reading anything otherwise.
    pub(crate) fn optional(&mut self, tag: u8) -> Option<Element<'a>> {
        if self.peek_tag()? == tag {
            self.any()
        } else {
            None
        }
    }

    /// A reader over the content of the next element, which must have tag `tag`.
    pub(crate) fn nested(&mut self, tag: u8) -> Option<Self> {
        self.expect(tag).map(Self::new)
    }
}

/// The value of a non-negative INTEGER's content that fits in a `u32`.
pub(crate) fn small_unsigned(content: &[u8]) -> Option<u32> {
    let first = content.first()?;
    let trimmed = content.strip_prefix(&[0]).unwrap_or(content);
    if first & 0x80 != 0 || trimmed.len() > 4 {
        return None;
    }
    Some(
        trimmed
            .iter()
            .fold(0_u32, |value, byte| (value << 8) | u32::from(*byte)),
    )
}

#[cfg(test)]
mod tests;
