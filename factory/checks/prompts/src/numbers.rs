//! Numbers as the check reads them. `serde_json` reads an integer within 64 bits exactly and any
//! other number as a 64-bit floating-point value, so two numbers that differ only past that
//! precision read as one, and a rule that compares values, such as a case kept unchanged, would
//! take one for the other. Its default parse is approximate rather than correctly rounded, so a
//! long decimal can also read one unit off in its last place; the defect names the value read.
use crate::{Defect, defect};

/// A defect for the first number in `text`, an output that parsed as JSON, that doesn't read as
/// the number it writes.
pub(crate) fn exact(text: &str) -> Option<Defect> {
    let bytes = text.as_bytes();
    let mut at = 0;
    let mut quoted = false;
    while let Some(&byte) = bytes.get(at) {
        if quoted {
            match byte {
                b'\\' => at += 1,
                b'"' => quoted = false,
                _ => {}
            }
            at += 1;
        } else if byte == b'"' {
            quoted = true;
            at += 1;
        } else if byte == b'-' || byte.is_ascii_digit() {
            let length = bytes[at..]
                .iter()
                .position(|byte| !matches!(byte, b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9'))
                .unwrap_or(bytes.len() - at);
            let token = &text[at..at + length];
            if let Some(read) = misread(token) {
                return Some(defect(
                    "output-inexact-number",
                    format!(
                        "`{token}` reads as `{read}`: write an integer within 64 bits, a decimal \
                         equal to the shortest form of the 64-bit floating-point value it reads \
                         as, or a string"
                    ),
                ));
            }
            at += length;
        } else {
            at += 1;
        }
    }
    None
}

/// The value `serde_json` reads the JSON number `token` as, when that isn't the number it writes.
fn misread(token: &str) -> Option<String> {
    let number: serde_json::Number = serde_json::from_str(token).ok()?;
    if !number.is_f64() {
        return None;
    }
    let shortest = format!("{:e}", number.as_f64()?);
    (decimal(token) != decimal(&shortest)).then_some(shortest)
}

/// The number `text` writes as its sign, its significant digits, and the power of ten that puts
/// the decimal point before them; `None` when that power doesn't fit in 64 bits.
fn decimal(text: &str) -> Option<(bool, String, i64)> {
    let (negative, unsigned) = text
        .strip_prefix('-')
        .map_or((false, text), |rest| (true, rest));
    let (mantissa, exponent) = match unsigned.split_once(['e', 'E']) {
        Some((mantissa, exponent)) => (mantissa, exponent.parse::<i64>().ok()?),
        None => (unsigned, 0),
    };
    let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let digits = format!("{whole}{fraction}");
    let trimmed = digits.trim_start_matches('0');
    let leading = digits.len() - trimmed.len();
    let significant = trimmed.trim_end_matches('0');
    if significant.is_empty() {
        return Some((negative, String::new(), 0));
    }
    let point = i64::try_from(whole.len())
        .ok()?
        .checked_add(exponent)?
        .checked_sub(i64::try_from(leading).ok()?)?;
    Some((negative, significant.to_owned(), point))
}
