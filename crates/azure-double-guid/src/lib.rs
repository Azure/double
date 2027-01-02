//! The GUID text that Azure uses for object, tenant, and correlation identifiers.
//!
//! [`Guid`] is the one place that parses and formats that text. A GUID is written as 32
//! hexadecimal digits in groups of 8, 4, 4, 4, and 12, separated by hyphens. Parsing accepts
//! uppercase and lowercase digits and nothing else: no braces, no `urn:uuid:` prefix, and no
//! missing hyphens. Formatting always writes lowercase digits, so a GUID parsed and written back
//! comes out the same apart from case.
//!
//! ```
//! use azure_double_guid::Guid;
//!
//! let guid: Guid = "9B2D6C52-0000-4000-8000-000000000042".parse().unwrap();
//! assert_eq!(guid.to_string(), "9b2d6c52-0000-4000-8000-000000000042");
//! assert_eq!(u128::from(guid), 0x9b2d_6c52_0000_4000_8000_0000_0000_0042);
//! assert!("{9b2d6c52-0000-4000-8000-000000000042}".parse::<Guid>().is_err());
//! ```
//!
//! [`Guid`] converts to and from `u128`, and the crate has no dependencies. The directory import
//! reads tenant, object, and key IDs with it, the request log reads correlation IDs with it, the
//! monitor writes correlation IDs and the Activity Log's event and fallback correlation IDs with it,
//! the Azure DevOps pull request list reads `searchCriteria.repositoryId` with it, `xtask` reads the
//! IDs of the Microsoft Entra objects that an Azure run creates with it, and `Randomness` in
//! `azure-double-ambient` generates values of its type. Test fixtures and the `xtask` benchmark
//! write a few fixed GUIDs as literal text.

use std::error::Error;
use std::fmt;
use std::str::FromStr;

#[cfg(feature = "verus")]
use vstd::prelude::*;

/// A GUID, held as the 128-bit number its text names.
///
/// It displays as 32 lowercase hexadecimal digits in groups of 8, 4, 4, 4, and 12, separated by
/// hyphens, and [`str::parse`] reads that text back in either case.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Guid(u128);

impl Guid {
    /// The GUID that names `value`.
    #[must_use]
    pub const fn from_u128(value: u128) -> Self {
        Self(value)
    }

    /// The number this GUID names.
    #[must_use]
    pub const fn as_u128(self) -> u128 {
        self.0
    }
}

impl From<u128> for Guid {
    fn from(value: u128) -> Self {
        Self(value)
    }
}

impl From<Guid> for u128 {
    fn from(guid: Guid) -> Self {
        guid.0
    }
}

/// The length of a GUID's text: 32 digits and 4 hyphens.
#[cfg_attr(feature = "verus", vstd::prelude::verus_verify)]
const TEXT_LENGTH: usize = 36;

/// Continues parsing a fixed-length GUID after the accepted prefix.
#[cfg_attr(
    feature = "verus",
    vstd::prelude::verus_spec(
        result =>
            requires
                bytes.len() == 36,
                index <= bytes.len(),
                value == guid_text_value_prefix(bytes@, index as int),
                forall|position: int| 0 <= position < index as int ==> {
                    if is_separator(position) {
                        bytes@[position] == b'-'
                    } else {
                        is_hex_digit(bytes@[position])
                    }
                },
            ensures
                match result {
                    Some(parsed) => valid_guid_text(bytes@)
                        && parsed == guid_text_value(bytes@),
                    None => !valid_guid_text(bytes@),
                },
            decreases bytes.len() - index,
    )
)]
fn parse_guid_bytes_from(bytes: &[u8], index: usize, value: u128) -> Option<u128> {
    if index == bytes.len() {
        return Some(value);
    }

    if matches!(index, 8 | 13 | 18 | 23) {
        if bytes[index] != b'-' {
            return None;
        }
        return parse_guid_bytes_from(bytes, index + 1, value);
    }

    let digit = match bytes[index] {
        b'0'..=b'9' => bytes[index] - b'0',
        b'a'..=b'f' => bytes[index] - b'a' + 10,
        b'A'..=b'F' => bytes[index] - b'A' + 10,
        _ => return None,
    };
    parse_guid_bytes_from(bytes, index + 1, value << 4 | u128::from(digit))
}

/// Parses the GUID digits from their byte representation.
#[cfg_attr(feature = "verus", vstd::prelude::verus_spec(result =>
    ensures
        match result {
            Some(value) => valid_guid_text(bytes@) && value == guid_text_value(bytes@),
            None => !valid_guid_text(bytes@),
        },
))]
fn parse_guid_bytes(bytes: &[u8]) -> Option<u128> {
    if bytes.len() != TEXT_LENGTH {
        return None;
    }
    parse_guid_bytes_from(bytes, 0, 0)
}

/// Formats the numeric GUID as its canonical 36-byte text.
#[cfg_attr(
    feature = "verus",
    vstd::prelude::verus_spec(
        result =>
            ensures
                forall|index: int| 0 <= index < 36 ==>
                    result@[index] as int == guid_format_byte(value, index),
                valid_guid_text(result@),
                guid_text_value(result@) == value,
                // Formatting what an accepted spelling parses to changes only letter case.
                forall|text: Seq<u8>|
                    #[trigger] valid_guid_text(text) && guid_text_value(text) == value
                        ==> forall|index: int| 0 <= index < 36 ==>
                            result@[index] as int == ascii_lowercase(#[trigger] text[index]),
    )
)]
fn format_guid_bytes(value: u128) -> [u8; 36] {
    let bytes = format_guid_bytes_from(value, 0, [0; 36]);
    #[cfg(feature = "verus")]
    vstd::prelude::proof! {
        guid_format_changes_only_case(value, bytes@);
    }
    bytes
}

#[cfg_attr(
    feature = "verus",
    vstd::prelude::verus_spec(
        result =>
            requires
                index <= 36,
                guid_text_value_prefix(bytes@, index as int)
                    == guid_format_prefix_value(value, index as int),
                forall|position: int| 0 <= position < index as int ==>
                    bytes@[position] as int == guid_format_byte(value, position),
                forall|position: int| 0 <= position < index as int ==>
                    if is_separator(position) {
                        bytes@[position] == b'-'
                    } else {
                        is_hex_digit(bytes@[position])
                    },
            ensures
                forall|position: int| 0 <= position < 36 ==>
                    result@[position] as int == guid_format_byte(value, position),
                valid_guid_text(result@),
                guid_text_value(result@) == value,
            decreases 36 - index,
    )
)]
fn format_guid_bytes_from(value: u128, index: usize, mut bytes: [u8; 36]) -> [u8; 36] {
    if index == bytes.len() {
        return bytes;
    }

    #[cfg(feature = "verus")]
    let previous_bytes = bytes;

    if matches!(index, 8 | 13 | 18 | 23) {
        bytes[index] = b'-';
        #[cfg(feature = "verus")]
        vstd::prelude::proof! {
            guid_format_separator_step(value, previous_bytes@, index as int);
            assert(bytes@ == previous_bytes@.update(index as int, b'-'));
        }
    } else {
        let digit_index = if index < 8 {
            index
        } else if index < 13 {
            index - 1
        } else if index < 18 {
            index - 2
        } else if index < 23 {
            index - 3
        } else {
            index - 4
        };
        let shift = 4 * (31 - digit_index);
        let formatted_digit = format_hex_digit((value >> shift) % 16);
        bytes[index] = formatted_digit;
        #[cfg(feature = "verus")]
        vstd::prelude::proof! {
            guid_format_digit_step(value, previous_bytes@, index as int, formatted_digit);
            assert(bytes@ == previous_bytes@.update(index as int, formatted_digit));
        }
    }
    format_guid_bytes_from(value, index + 1, bytes)
}

#[cfg_attr(
    feature = "verus",
    vstd::prelude::verus_spec(
        result =>
            requires digit <= 15,
            ensures result as int == guid_hex_character(digit)
                && is_hex_digit(result)
                && hex_digit_value(result) == digit as int,
    )
)]
fn format_hex_digit(digit: u128) -> u8 {
    if digit <= 9 {
        b'0' + u8::try_from(digit).expect("digit is at most 9")
    } else {
        b'a' + u8::try_from(digit - 10).expect("digit is at most 15")
    }
}

impl fmt::Display for Guid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let bytes = format_guid_bytes(self.0);
        let Ok(text) = std::str::from_utf8(&bytes) else {
            return Err(fmt::Error);
        };
        f.write_str(text)
    }
}

impl FromStr for Guid {
    type Err = ParseGuidError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        parse_guid_bytes(text.as_bytes())
            .map(Self)
            .ok_or(ParseGuidError)
    }
}

/// The text isn't a GUID: 32 hexadecimal digits in groups of 8, 4, 4, 4, and 12, separated by
/// hyphens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ParseGuidError;

impl fmt::Display for ParseGuidError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(
            "a GUID is 32 hexadecimal digits in the form 00000000-0000-0000-0000-000000000000",
        )
    }
}

impl Error for ParseGuidError {}

#[cfg(feature = "verus")]
verus! {

/// Whether `index` is one of the four separator positions.
pub open spec fn is_separator(index: int) -> bool {
    index == 8 || index == 13 || index == 18 || index == 23
}

/// Whether `byte` is an ASCII hexadecimal digit.
pub open spec fn is_hex_digit(byte: u8) -> bool {
    b'0' <= byte <= b'9'
        || b'a' <= byte <= b'f'
        || b'A' <= byte <= b'F'
}

/// The numeric value of an ASCII hexadecimal digit, and zero otherwise.
pub open spec fn hex_digit_value(byte: u8) -> int {
    if b'0' <= byte <= b'9' {
        (byte - b'0') as int
    } else if b'a' <= byte <= b'f' {
        (byte - b'a') as int + 10
    } else if b'A' <= byte <= b'F' {
        (byte - b'A') as int + 10
    } else {
        0
    }
}

/// Whether `bytes` has exactly the accepted GUID spelling.
pub open spec fn valid_guid_text(bytes: Seq<u8>) -> bool {
    bytes.len() == 36
        && forall|index: int| 0 <= index < 36 ==> {
            if is_separator(index) {
                bytes[index] == b'-'
            } else {
                is_hex_digit(bytes[index])
            }
        }
}

/// The value of the first `length` text bytes, with separators omitted.
pub open spec fn guid_text_value_prefix(bytes: Seq<u8>, length: int) -> u128
    decreases length,
{
    if length <= 0 || length > bytes.len() as int {
        0
    } else {
        let previous = guid_text_value_prefix(bytes, length - 1);
        if is_separator(length - 1) {
            previous
        } else {
            previous << 4 | hex_digit_value(bytes[length - 1]) as u128
        }
    }
}

/// The value of the 32 hexadecimal digits in text order.
pub open spec fn guid_text_value(bytes: Seq<u8>) -> u128 {
    guid_text_value_prefix(bytes, 36)
}

/// The digit number for a non-separator position in the GUID text.
pub open spec fn guid_digit_index(index: int) -> int {
    if index < 8 {
        index
    } else if index < 13 {
        index - 1
    } else if index < 18 {
        index - 2
    } else if index < 23 {
        index - 3
    } else {
        index - 4
    }
}

/// The number of hexadecimal digits before a text position.
pub open spec fn guid_digits_before(index: int) -> int {
    if index <= 8 {
        index
    } else if index <= 13 {
        index - 1
    } else if index <= 18 {
        index - 2
    } else if index <= 23 {
        index - 3
    } else {
        index - 4
    }
}

/// The value of the hexadecimal digits before a text position.
pub open spec fn guid_format_prefix_value(value: u128, index: int) -> u128 {
    let digits = guid_digits_before(index);
    if digits >= 32 {
        value
    } else if digits <= 0 {
        0
    } else {
        value >> (((32 - digits) * 4) as u32)
    }
}

pub proof fn guid_format_prefix_step(value: u128, shift: u32)
    requires shift <= 124,
    ensures
        ((value >> (shift + 4)) << 4) | ((value >> shift) % 16)
            == value >> shift,
{
    assert(
        ((value >> (shift + 4)) << 4) | ((value >> shift) % 16)
            == value >> shift
    ) by (bit_vector);
}

/// The lowercase ASCII character for a hexadecimal digit.
pub open spec fn guid_hex_character(digit: u128) -> int {
    if digit <= 9 {
        b'0' + digit as int
    } else if digit <= 15 {
        b'a' + (digit - 10) as int
    } else {
        b'0' as int
    }
}

/// The byte emitted at a position in the canonical GUID text.
pub open spec fn guid_format_byte(value: u128, index: int) -> int {
    if is_separator(index) {
        b'-' as int
    } else {
        let digit_index = guid_digit_index(index);
        let shift = ((31 - digit_index) * 4) as u32;
        let digit = (value >> shift) % 16;
        guid_hex_character(digit)
    }
}

pub proof fn guid_text_value_prefix_unchanged_after_write(
    bytes: Seq<u8>,
    length: int,
    position: int,
    byte: u8,
)
    requires
        0 <= length <= position,
        position < bytes.len(),
    ensures
        guid_text_value_prefix(bytes.update(position, byte), length)
            == guid_text_value_prefix(bytes, length),
    decreases length,
{
    if length > 0 {
        reveal(guid_text_value_prefix);
        guid_text_value_prefix_unchanged_after_write(bytes, length - 1, position, byte);
    }
}

/// The lowercase form of an ASCII byte.
pub open spec fn ascii_lowercase(byte: u8) -> int {
    if b'A' <= byte <= b'Z' {
        byte + 32
    } else {
        byte as int
    }
}

/// Writing the separator at `index` keeps the text value equal to the value's digits so far.
pub proof fn guid_format_separator_step(value: u128, bytes: Seq<u8>, index: int)
    requires
        0 <= index < 36,
        bytes.len() == 36,
        is_separator(index),
        guid_text_value_prefix(bytes, index) == guid_format_prefix_value(value, index),
    ensures
        guid_text_value_prefix(bytes.update(index, b'-'), index + 1)
            == guid_format_prefix_value(value, index + 1),
{
    guid_text_value_prefix_unchanged_after_write(bytes, index, index, b'-');
    reveal(guid_text_value_prefix);
}

/// Writing a digit at `index` adds the value's next digit to the text value.
pub proof fn guid_format_digit_step(value: u128, bytes: Seq<u8>, index: int, byte: u8)
    requires
        0 <= index < 36,
        bytes.len() == 36,
        !is_separator(index),
        byte as int == guid_format_byte(value, index),
        guid_text_value_prefix(bytes, index) == guid_format_prefix_value(value, index),
    ensures
        guid_text_value_prefix(bytes.update(index, byte), index + 1)
            == guid_format_prefix_value(value, index + 1),
        is_hex_digit(byte),
{
    let digit_index = guid_digit_index(index);
    let shift = ((31 - digit_index) * 4) as u32;
    let digit = (value >> shift) % 16;
    assert(digit <= 15);
    assert(hex_digit_value(byte) == digit as int);
    guid_text_value_prefix_unchanged_after_write(bytes, index, index, byte);
    reveal(guid_text_value_prefix);
    if index == 0 {
        assert(value >> 128u32 == 0) by (bit_vector);
    }
    if digit_index == 31 {
        assert(value >> 0u32 == value) by (bit_vector);
    }
    guid_format_prefix_step(value, shift);
}

/// The digits read so far fit in four bits each.
pub proof fn guid_text_value_prefix_bound(text: Seq<u8>, length: int)
    requires
        text.len() == 36,
        0 <= length < 36,
    ensures
        guid_text_value_prefix(text, length) >> ((guid_digits_before(length) * 4) as u32) == 0,
    decreases length,
{
    reveal(guid_text_value_prefix);
    if length == 0 {
        assert(0u128 >> 0u32 == 0) by (bit_vector);
    } else {
        guid_text_value_prefix_bound(text, length - 1);
        if !is_separator(length - 1) {
            let previous = guid_text_value_prefix(text, length - 1);
            let digit = hex_digit_value(text[length - 1]) as u128;
            let shift = (guid_digits_before(length - 1) * 4) as u32;
            assert((previous << 4 | digit) >> add(shift, 4) == 0) by (bit_vector)
                requires
                    previous >> shift == 0,
                    digit < 16,
                    shift <= 120,
            ;
        }
    }
}

/// Two accepted spellings with the same value have the same digit at every position.
pub proof fn guid_same_value_same_digits(left: Seq<u8>, right: Seq<u8>, length: int)
    requires
        valid_guid_text(left),
        valid_guid_text(right),
        0 <= length <= 36,
        guid_text_value_prefix(left, length) == guid_text_value_prefix(right, length),
    ensures
        forall|index: int| 0 <= index < length && !is_separator(index) ==>
            hex_digit_value(#[trigger] left[index]) == hex_digit_value(right[index]),
    decreases length,
{
    if length > 0 {
        reveal(guid_text_value_prefix);
        if !is_separator(length - 1) {
            guid_text_value_prefix_bound(left, length - 1);
            guid_text_value_prefix_bound(right, length - 1);
            let left_previous = guid_text_value_prefix(left, length - 1);
            let right_previous = guid_text_value_prefix(right, length - 1);
            let left_digit = hex_digit_value(left[length - 1]) as u128;
            let right_digit = hex_digit_value(right[length - 1]) as u128;
            let shift = (guid_digits_before(length - 1) * 4) as u32;
            assert(left_previous == right_previous && left_digit == right_digit) by (bit_vector)
                requires
                    (left_previous << 4 | left_digit) == (right_previous << 4 | right_digit),
                    left_previous >> shift == 0,
                    right_previous >> shift == 0,
                    shift <= 124,
                    left_digit < 16,
                    right_digit < 16,
            ;
        }
        guid_same_value_same_digits(left, right, length - 1);
    }
}

/// The canonical text of a value differs from any accepted spelling of it only in letter case.
pub proof fn guid_format_changes_only_case(value: u128, formatted: Seq<u8>)
    requires
        valid_guid_text(formatted),
        guid_text_value(formatted) == value,
        forall|index: int| 0 <= index < 36 ==>
            #[trigger] formatted[index] as int == guid_format_byte(value, index),
    ensures
        forall|text: Seq<u8>|
            #[trigger] valid_guid_text(text) && guid_text_value(text) == value
                ==> forall|index: int| 0 <= index < 36 ==>
                    formatted[index] as int == ascii_lowercase(#[trigger] text[index]),
{
    assert forall|text: Seq<u8>|
        #[trigger] valid_guid_text(text) && guid_text_value(text) == value
            implies forall|index: int| 0 <= index < 36 ==>
                formatted[index] as int == ascii_lowercase(#[trigger] text[index])
    by {
        guid_same_value_same_digits(formatted, text, 36);
        assert forall|index: int| 0 <= index < 36 implies
            formatted[index] as int == ascii_lowercase(#[trigger] text[index])
        by {
            assert(formatted[index] as int == guid_format_byte(value, index));
            if !is_separator(index) {
                assert(hex_digit_value(formatted[index]) == hex_digit_value(text[index]));
            }
        }
    }
}

} // verus!

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_in_either_case_parses_to_the_number_it_names() {
        let expected = Guid::from_u128(0x9610_5bea_7666_4165_8e4e_2204_07ad_db9b);

        assert_eq!("96105bea-7666-4165-8e4e-220407addb9b".parse(), Ok(expected));
        assert_eq!("96105BEA-7666-4165-8E4E-220407ADDB9B".parse(), Ok(expected));
    }

    #[test]
    fn parser_handles_leading_zeros_mixed_case_and_the_largest_value() {
        assert_eq!(
            "00000000-0000-0000-0000-000000000001".parse::<Guid>(),
            Ok(Guid::from_u128(1))
        );
        assert_eq!(
            "aBcd1234-56Ef-7890-AbCd-Ef0123456789".parse::<Guid>(),
            Ok(Guid::from_u128(0xabcd_1234_56ef_7890_abcd_ef01_2345_6789))
        );
        assert_eq!(
            "FFFFFFFF-FFFF-FFFF-FFFF-FFFFFFFFFFFF".parse::<Guid>(),
            Ok(Guid::from_u128(u128::MAX))
        );
    }

    #[test]
    fn only_the_hyphenated_form_parses() {
        for text in [
            "",
            "96105bea766641658e4e220407addb9b",
            "96105bea-7666-4165-8e4e-220407addb9g",
            "{96105bea-7666-4165-8e4e-220407addb9b}",
            "urn:uuid:96105bea-7666-4165-8e4e-220407addb9b",
            "96105bea-7666-4165-8e4e-220407addb9b ",
            "96105bea+7666-4165-8e4e-220407addb9b",
            "96105bea-7666-4165-8e4e2-20407addb9b",
            "+6105bea-7666-4165-8e4e-220407addb9b",
            "\u{e9}6105be-7666-4165-8e4e-220407addb9b",
            "96105bea-7666-4165-8e4e-220407addb\u{e9}",
        ] {
            assert_eq!(text.parse::<Guid>(), Err(ParseGuidError), "{text:?}");
        }
    }

    #[test]
    fn display_writes_lowercase_groups_with_leading_zeros() {
        assert_eq!(
            Guid::from_u128(0).to_string(),
            "00000000-0000-0000-0000-000000000000"
        );
        assert_eq!(
            Guid::from_u128(u128::MAX).to_string(),
            "ffffffff-ffff-ffff-ffff-ffffffffffff"
        );
        assert_eq!(
            Guid::from_u128(0x0000_00ab_0001_0002_0003_0000_0000_0004).to_string(),
            "000000ab-0001-0002-0003-000000000004"
        );
        assert_eq!(
            Guid::from_u128(0x0123_4567_89ab_cdef_0123_4567_89ab_cdef).to_string(),
            "01234567-89ab-cdef-0123-456789abcdef"
        );
    }

    #[test]
    fn written_text_parses_back_to_the_same_guid() {
        for value in [
            0,
            1,
            u128::MAX,
            0x9b2d_6c52_0000_4000_8000_0000_0000_0042,
            1 << 127,
        ] {
            let guid = Guid::from(value);

            assert_eq!(guid.to_string().parse(), Ok(guid));
            assert_eq!(u128::from(guid), value);
        }
    }

    #[test]
    fn formatting_a_parsed_guid_only_lowercases_hexadecimal_letters() {
        let text = "AbCdEf01-2345-6789-ABcd-Ef0123456789";
        assert_eq!(
            text.parse::<Guid>().unwrap().to_string(),
            "abcdef01-2345-6789-abcd-ef0123456789"
        );
    }
}
