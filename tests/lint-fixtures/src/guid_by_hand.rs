//! Reading a GUID by stripping its hyphens and parsing the digits, the C# `Convert.ToUInt128`
//! habit, which keeps a second copy of the GUID text format.
// expect-lint: clippy::disallowed_methods

use std::num::ParseIntError;

/// Returns the number that the GUID `text` names.
///
/// # Errors
///
/// Returns an error when `text` holds anything but hexadecimal digits and hyphens.
pub fn guid_number(text: &str) -> Result<u128, ParseIntError> {
    u128::from_str_radix(&text.replace('-', ""), 16)
}
