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
//! the Azure DevOps pull request list reads `searchCriteria.repositoryId` with it, Communication
//! Services email checks operation IDs and the object IDs of grants with it, `xtask` reads the
//! IDs of the Microsoft Entra objects that an Azure run creates with it, and `Randomness` in
//! `azure-double-ambient` generates values of its type. Test fixtures and the `xtask` benchmark
//! write a few fixed GUIDs as literal text.

use std::error::Error;
use std::fmt;
use std::str::FromStr;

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
const TEXT_LENGTH: usize = 36;

/// Whether the byte at `index` of a GUID's text is a hyphen.
const fn is_hyphen_at(index: usize) -> bool {
    matches!(index, 8 | 13 | 18 | 23)
}

impl fmt::Display for Guid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let value = self.0;
        write!(
            f,
            "{:08x}-{:04x}-{:04x}-{:04x}-{:012x}",
            value >> 96,
            (value >> 80) & 0xffff,
            (value >> 64) & 0xffff,
            (value >> 48) & 0xffff,
            value & 0xffff_ffff_ffff
        )
    }
}

impl FromStr for Guid {
    type Err = ParseGuidError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let bytes = text.as_bytes();
        if bytes.len() != TEXT_LENGTH {
            return Err(ParseGuidError);
        }
        let mut value = 0_u128;
        for (index, byte) in bytes.iter().enumerate() {
            if is_hyphen_at(index) {
                if *byte != b'-' {
                    return Err(ParseGuidError);
                }
            } else {
                let digit = char::from(*byte).to_digit(16).ok_or(ParseGuidError)?;
                value = (value << 4) | u128::from(digit);
            }
        }
        Ok(Self(value))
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
}
