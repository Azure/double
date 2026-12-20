//! Quoting for the PowerShell commands Azure Double writes.

/// `value` as a PowerShell string literal: in single quotation marks, with each character
/// PowerShell treats as a single quotation mark doubled, so PowerShell reads exactly `value`.
#[must_use]
pub fn powershell_string(value: &str) -> String {
    let mut literal = String::with_capacity(value.len() + 2);
    literal.push('\'');
    for character in value.chars() {
        if matches!(character, '\'' | '\u{2018}'..='\u{201B}') {
            literal.push(character);
        }
        literal.push(character);
    }
    literal.push('\'');
    literal
}
