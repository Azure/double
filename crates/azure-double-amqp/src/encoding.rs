//! The parts of the AMQP 1.0 type system's encoding, section 1.6 of the types specification,
//! that the crate reads or writes byte by byte: the length of an encoded value, and the message
//! sections of a transfer's payload.

use std::ops::Range;

/// A payload that doesn't follow the type system's encoding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodeError(pub(crate) String);

impl std::fmt::Display for DecodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for DecodeError {}

fn short(at: usize) -> DecodeError {
    DecodeError(format!("The encoded value at byte {at} ends early."))
}

fn read_size(bytes: &[u8], at: usize, width: usize) -> Result<usize, DecodeError> {
    let field = bytes.get(at..at + width).ok_or_else(|| short(at))?;
    let size = field
        .iter()
        .fold(0_usize, |size, byte| (size << 8) | usize::from(*byte));
    Ok(size)
}

/// How many values may enclose a value. A deeper one is refused, because decoding calls itself for
/// each level, so a client could otherwise use up the stack.
const MAX_DEPTH: usize = 32;

/// The number of bytes of the encoded value that starts at `at`, its constructor included. Checks
/// the values inside it too, so a value that passes is safe to decode.
pub(crate) fn value_len(bytes: &[u8], at: usize) -> Result<usize, DecodeError> {
    nested_len(bytes, at, 0)
}

fn check_depth(at: usize, depth: usize) -> Result<(), DecodeError> {
    if depth > MAX_DEPTH {
        return Err(DecodeError(format!(
            "The encoded value at byte {at} is inside more than {MAX_DEPTH} others."
        )));
    }
    Ok(())
}

fn nested_len(bytes: &[u8], at: usize, depth: usize) -> Result<usize, DecodeError> {
    check_depth(at, depth)?;
    let code = *bytes.get(at).ok_or_else(|| short(at))?;
    if code == 0x00 {
        let descriptor = nested_len(bytes, at + 1, depth + 1)?;
        let value = nested_len(bytes, at + 1 + descriptor, depth + 1)?;
        return Ok(1 + descriptor + value);
    }
    Ok(1 + data_len(bytes, at + 1, code, depth)?)
}

/// The number of bytes that follow the constructor `code`, from `at`.
fn data_len(bytes: &[u8], at: usize, code: u8, depth: usize) -> Result<usize, DecodeError> {
    check_depth(at, depth)?;
    let kind = code >> 4;
    let length = match kind {
        0x4 => 0,
        0x5 => 1,
        0x6 => 2,
        0x7 => 4,
        0x8 => 8,
        0x9 => 16,
        0xa | 0xc | 0xe => 1 + read_size(bytes, at, 1)?,
        0xb | 0xd | 0xf => 4 + read_size(bytes, at, 4)?,
        _ => {
            return Err(DecodeError(format!(
                "The constructor {code:#04x} before byte {at} isn't defined."
            )));
        }
    };
    let data = bytes.get(..at + length).ok_or_else(|| short(at))?;
    match kind {
        0xc => check_items(data, at + 1, 1, code, depth)?,
        0xd => check_items(data, at + 4, 4, code, depth)?,
        0xe => check_array(data, at + 1, 1, depth)?,
        0xf => check_array(data, at + 4, 4, depth)?,
        _ => {}
    }
    Ok(length)
}

/// Checks the items of a list or a map that ends where `bytes` does, from its count at `at`.
fn check_items(
    bytes: &[u8],
    at: usize,
    width: usize,
    code: u8,
    depth: usize,
) -> Result<(), DecodeError> {
    let count = read_size(bytes, at, width)?;
    if matches!(code, 0xc1 | 0xd1) && count % 2 != 0 {
        return Err(DecodeError(format!(
            "The map with its count at byte {at} has a key without a value."
        )));
    }
    let mut next = at + width;
    for _ in 0..count {
        next += nested_len(bytes, next, depth + 1)?;
    }
    check_end(bytes, at, next)
}

/// Checks the elements of an array that ends where `bytes` does, from its count at `at`. The
/// elements share the constructor that follows the count.
fn check_array(bytes: &[u8], at: usize, width: usize, depth: usize) -> Result<(), DecodeError> {
    let count = read_size(bytes, at, width)?;
    if count == 0 {
        return Ok(());
    }
    let mut next = at + width;
    // Elements such as null take no bytes, so without this check a short array could declare
    // billions of them.
    if count > bytes.len() - next {
        return Err(short(at));
    }
    if bytes[next] == 0x00 {
        next += 1 + nested_len(bytes, next + 1, depth + 1)?;
    }
    let code = *bytes.get(next).ok_or_else(|| short(next))?;
    next += 1;
    for _ in 0..count {
        next += data_len(bytes, next, code, depth + 1)?;
    }
    check_end(bytes, at, next)
}

fn check_end(bytes: &[u8], at: usize, end: usize) -> Result<(), DecodeError> {
    if end == bytes.len() {
        Ok(())
    } else {
        Err(DecodeError(format!(
            "The size of the value with its count at byte {at} isn't the size of its items."
        )))
    }
}

/// The message sections, section 3.2 of the messaging specification, by their descriptor codes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Section {
    Header,
    DeliveryAnnotations,
    MessageAnnotations,
    Properties,
    ApplicationProperties,
    Data,
    AmqpSequence,
    AmqpValue,
    Footer,
}

impl Section {
    fn from_code(code: u64) -> Option<Self> {
        Some(match code {
            0x70 => Self::Header,
            0x71 => Self::DeliveryAnnotations,
            0x72 => Self::MessageAnnotations,
            0x73 => Self::Properties,
            0x74 => Self::ApplicationProperties,
            0x75 => Self::Data,
            0x76 => Self::AmqpSequence,
            0x77 => Self::AmqpValue,
            0x78 => Self::Footer,
            _ => return None,
        })
    }

    /// Whether this section may come after `last`. Only a body of data or sequence sections has
    /// more than one section of a kind, and a body has sections of one kind.
    fn may_follow(self, last: Self) -> bool {
        match self {
            Self::Data | Self::AmqpSequence if last >= Self::Data => self == last,
            Self::AmqpValue => last < Self::Data,
            _ => last < self,
        }
    }

    /// Whether a value with the constructor `code` can be this section's. Section 3.2 of the
    /// messaging specification makes delivery annotations and a footer maps, a data section binary,
    /// and a sequence section a list. The other sections are checked where they are decoded.
    const fn holds(self, code: u8) -> bool {
        match self {
            Self::DeliveryAnnotations | Self::Footer => matches!(code, 0xc1 | 0xd1),
            Self::Data => matches!(code, 0xa0 | 0xb0),
            Self::AmqpSequence => matches!(code, 0x45 | 0xc0 | 0xd0),
            _ => true,
        }
    }

    fn from_name(name: &[u8]) -> Option<Self> {
        Some(match name {
            b"amqp:header:list" => Self::Header,
            b"amqp:delivery-annotations:map" => Self::DeliveryAnnotations,
            b"amqp:message-annotations:map" => Self::MessageAnnotations,
            b"amqp:properties:list" => Self::Properties,
            b"amqp:application-properties:map" => Self::ApplicationProperties,
            b"amqp:data:binary" => Self::Data,
            b"amqp:amqp-sequence:list" => Self::AmqpSequence,
            b"amqp:amqp-value:*" => Self::AmqpValue,
            b"amqp:footer:map" => Self::Footer,
            _ => return None,
        })
    }
}

/// Splits a message payload into its sections, each with the range of its bytes.
pub(crate) fn sections(payload: &[u8]) -> Result<Vec<(Section, Range<usize>)>, DecodeError> {
    let mut found = Vec::new();
    let mut at = 0;
    while at < payload.len() {
        if payload[at] != 0x00 {
            return Err(DecodeError(format!(
                "The message section at byte {at} isn't a described type."
            )));
        }
        let descriptor = at + 1;
        let descriptor_len = value_len(payload, descriptor)?;
        let field = &payload[descriptor..descriptor + descriptor_len];
        let section = match field[0] {
            0x53 => Section::from_code(u64::from(field[1])),
            0x80 => Section::from_code(u64::from_be_bytes(
                field[1..9].try_into().map_err(|_slice| short(descriptor))?,
            )),
            0xa3 => Section::from_name(&field[2..]),
            0xb3 => Section::from_name(&field[5..]),
            _ => None,
        }
        .ok_or_else(|| {
            DecodeError(format!(
                "The descriptor at byte {descriptor} isn't a message section."
            ))
        })?;
        let value = descriptor + descriptor_len;
        let end = value + value_len(payload, value)?;
        if !section.holds(payload[value]) {
            return Err(DecodeError(format!(
                "The message section at byte {at} holds a value of another type than its own."
            )));
        }
        if found
            .last()
            .is_some_and(|(last, _)| !section.may_follow(*last))
        {
            return Err(DecodeError(format!(
                "The message section at byte {at} is out of order."
            )));
        }
        found.push((section, at..end));
        at = end;
    }
    Ok(found)
}

/// Encodes a message header, section 3.2.1 of the messaging specification, with each of its five
/// fields present even when it holds the default, so a client reads the delivery count it carries.
pub(crate) fn header(
    durable: bool,
    priority: u8,
    ttl: Option<u32>,
    first_acquirer: bool,
    delivery_count: u32,
) -> Vec<u8> {
    let boolean = |value: bool| if value { 0x41 } else { 0x42 };
    let mut fields = vec![5, boolean(durable), 0x50, priority];
    match ttl {
        Some(ttl) => {
            fields.push(0x70);
            fields.extend_from_slice(&ttl.to_be_bytes());
        }
        None => fields.push(0x40),
    }
    fields.push(boolean(first_acquirer));
    fields.push(0x70);
    fields.extend_from_slice(&delivery_count.to_be_bytes());
    let mut encoded = vec![0x00, 0x53, 0x70, 0xc0];
    encoded.push(u8::try_from(fields.len()).expect("the five header fields take at most 18 bytes"));
    encoded.extend_from_slice(&fields);
    encoded
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn value_lengths_follow_the_constructor() {
        assert_eq!(value_len(&[0x40], 0), Ok(1));
        assert_eq!(value_len(&[0x52, 7], 0), Ok(2));
        assert_eq!(value_len(&[0x70, 0, 0, 0, 1], 0), Ok(5));
        assert_eq!(value_len(&[0xa1, 2, b'h', b'i'], 0), Ok(4));
        assert_eq!(value_len(&[0xb0, 0, 0, 0, 1, 9], 0), Ok(6));
        assert_eq!(value_len(&[0x00, 0x53, 0x75, 0xa0, 1, 9], 0), Ok(6));
        value_len(&[0xa1, 5, b'h'], 0).unwrap_err();
        value_len(&[0x01], 0).unwrap_err();
    }

    #[test]
    fn a_header_keeps_a_delivery_count_of_zero() {
        assert_eq!(
            header(false, 4, None, false, 0),
            [
                0x00, 0x53, 0x70, 0xc0, 11, 5, 0x42, 0x50, 4, 0x40, 0x42, 0x70, 0, 0, 0, 0
            ]
        );
    }

    #[test]
    fn sections_are_found_by_code_and_by_name() {
        let mut payload = header(true, 4, Some(1000), false, 2);
        let data = payload.len();
        payload.extend_from_slice(&[0x00, 0xa3, 16]);
        payload.extend_from_slice(b"amqp:data:binary");
        payload.extend_from_slice(&[0xa0, 2, 1, 2]);
        let found = sections(&payload).unwrap();
        assert_eq!(
            found,
            [
                (Section::Header, 0..data),
                (Section::Data, data..payload.len())
            ]
        );
    }

    #[test]
    fn a_section_holds_only_its_own_type() {
        for accepted in [
            &[0x00, 0x53, 0x75, 0xa0, 1, 9][..],
            &[0x00, 0x53, 0x75, 0xb0, 0, 0, 0, 1, 9],
            &[0x00, 0x53, 0x76, 0x45],
            &[0x00, 0x53, 0x76, 0xc0, 2, 1, 0x40],
            &[0x00, 0x53, 0x76, 0xd0, 0, 0, 0, 5, 0, 0, 0, 1, 0x40],
            &[0x00, 0x53, 0x77, 0xa1, 1, b'x'],
            &[0x00, 0x53, 0x71, 0xc1, 1, 0],
            &[0x00, 0x53, 0x78, 0xd1, 0, 0, 0, 4, 0, 0, 0, 0],
        ] {
            sections(accepted).unwrap();
        }
        for refused in [
            &[0x00, 0x53, 0x75, 0xa1, 1, b'x'][..],
            &[0x00, 0x53, 0x75, 0x40],
            &[0x00, 0x53, 0x75, 0x00, 0x53, 0x75, 0xa0, 1, 9],
            &[0x00, 0x53, 0x76, 0xa0, 1, 9],
            &[0x00, 0x53, 0x76, 0xc1, 1, 0],
            &[0x00, 0x53, 0x71, 0x45],
            &[0x00, 0x53, 0x78, 0xa1, 1, b'x'],
        ] {
            sections(refused).unwrap_err();
        }
    }

    #[test]
    fn sections_out_of_order_are_refused() {
        const PROPERTIES: [u8; 4] = [0x00, 0x53, 0x73, 0x45];
        const DATA: [u8; 5] = [0x00, 0x53, 0x75, 0xa0, 0];
        const VALUE: [u8; 4] = [0x00, 0x53, 0x77, 0x40];
        const FOOTER: [u8; 6] = [0x00, 0x53, 0x78, 0xc1, 1, 0];
        sections(&[&PROPERTIES[..], &DATA, &DATA, &FOOTER].concat()).unwrap();
        for refused in [
            [&PROPERTIES[..], &header(false, 4, None, false, 0)],
            [&PROPERTIES[..], &PROPERTIES],
            [&FOOTER[..], &DATA],
            [&FOOTER[..], &FOOTER],
            [&DATA[..], &VALUE],
            [&VALUE[..], &VALUE],
        ] {
            sections(&refused.concat()).unwrap_err();
        }
    }

    /// `depth` lists, each inside the one before, around a null.
    fn nested_lists(depth: usize) -> Vec<u8> {
        let mut value = vec![0x40];
        for _ in 0..depth {
            let size = u32::try_from(value.len() + 4).unwrap();
            let mut list = vec![0xd0];
            list.extend_from_slice(&size.to_be_bytes());
            list.extend_from_slice(&1_u32.to_be_bytes());
            list.extend_from_slice(&value);
            value = list;
        }
        value
    }

    #[test]
    fn a_value_inside_too_many_others_is_refused() {
        let deepest = nested_lists(MAX_DEPTH);
        assert_eq!(value_len(&deepest, 0), Ok(deepest.len()));
        value_len(&nested_lists(MAX_DEPTH + 1), 0).unwrap_err();
        value_len(&nested_lists(5_000), 0).unwrap_err();
        // A descriptor that is itself described, and so on.
        value_len(&vec![0x00; 200_000], 0).unwrap_err();
    }

    #[test]
    fn arrays_and_lists_hold_what_they_declare() {
        // Two symbols, two described symbols, and an array without elements.
        assert_eq!(value_len(&[0xe0, 6, 2, 0xa3, 1, b'a', 1, b'b'], 0), Ok(8));
        assert_eq!(
            value_len(&[0xe0, 9, 2, 0x00, 0x53, 1, 0xa3, 1, b'a', 1, b'b'], 0),
            Ok(11)
        );
        assert_eq!(value_len(&[0xe0, 2, 0, 0xa3], 0), Ok(4));
        // A list with fewer items than it declares, and one with more.
        value_len(&[0xc0, 2, 2, 0x40], 0).unwrap_err();
        value_len(&[0xc0, 3, 1, 0x40, 0x40], 0).unwrap_err();
        // A map has a value for each key, so its count is even. A list's needn't be.
        assert_eq!(value_len(&[0xc1, 3, 2, 0x40, 0x40], 0), Ok(5));
        assert_eq!(value_len(&[0xc0, 2, 1, 0x40], 0), Ok(4));
        value_len(&[0xc1, 2, 1, 0x40], 0).unwrap_err();
        value_len(&[0xd1, 0, 0, 0, 5, 0, 0, 0, 1, 0x40], 0).unwrap_err();
        // Four billion nulls in ten bytes.
        value_len(&[0xf0, 0, 0, 0, 5, 0xff, 0xff, 0xff, 0xff, 0x40], 0).unwrap_err();
    }
}
