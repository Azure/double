//! The conversion of a value that `SET` gives an existing property. The property keeps its type, and
//! the value converts as Azure converts it, mostly with .NET's `Convert.ChangeType`. Azure's answers
//! were recorded on 2026-12-27. Three conversions of Azure fail here: a string to a `DateTime`, and
//! any value to or from a type that a filter can't read, such as a `TimeSpan`.

use azure_double_amqp::types::primitives::SimpleValue;
use azure_double_guid::Guid;

use super::{Failure, OVERFLOW, Value, single};

/// The number just over the largest `decimal`.
const DECIMAL_END: f64 = 79_228_162_514_264_337_593_543_950_336.0;

const NOT_A_NUMBER: &str = "Input string was not in a correct format.";

/// `value` in the type of `existing`, or the error of .NET's conversion.
pub(super) fn keep_type(existing: &Value, value: Value) -> Result<Value, Failure> {
    match (existing, &value) {
        (Value::Null, _)
        | (Value::Text(_), Value::Null)
        | (Value::Guid(_), Value::Guid(_))
        | (Value::Time(_), Value::Time(_)) => return Ok(value),
        (Value::Other(kept, _), Value::Other(given, _)) if kept == given => return Ok(value),
        (Value::Other(name, _), _) | (_, Value::Other(name, _)) if *name != "char" => {
            return failure("Azure Double doesn't convert a value of this type.");
        }
        (Value::Text(_), _) => return Ok(Value::Text(value.text())),
        (_, Value::Null) => {
            return failure("Null object cannot be converted to a value type.");
        }
        (Value::Guid(_), Value::Text(text)) => return guid(text),
        (_, Value::Guid(_)) => return failure("Object must implement IConvertible."),
        _ => {}
    }
    match existing {
        Value::Bool(_) => boolean(&value),
        Value::Integer(_, name) => integer(&value, name),
        Value::Float(_, name) => floating(&value, name),
        Value::Decimal(_) => decimal(&value),
        Value::Other("char", _) => character(&value),
        Value::Time(_) if matches!(value, Value::Text(_)) => {
            failure("Azure Double doesn't convert a string to a DateTime.")
        }
        _ => Err(invalid_cast(&value, existing.dotnet_type())),
    }
}

fn failure<T>(text: &str) -> Result<T, Failure> {
    Err(Failure(text.to_owned()))
}

/// The error for two types that .NET doesn't convert. Between two of its basic types, .NET names
/// them without their namespace.
fn invalid_cast(value: &Value, target: &str) -> Failure {
    let source = value.dotnet_type();
    let (source, target) = if matches!(target, "System.Guid" | "System.Object") {
        (source, target)
    } else {
        (short(source), short(target))
    };
    Failure(format!("Invalid cast from '{source}' to '{target}'."))
}

fn short(name: &str) -> &str {
    name.strip_prefix("System.").unwrap_or(name)
}

fn boolean(value: &Value) -> Result<Value, Failure> {
    Ok(Value::Bool(match value {
        Value::Bool(flag) => *flag,
        Value::Integer(number, _) => *number != 0,
        Value::Float(number, _) | Value::Decimal(number) => *number != 0.0,
        Value::Text(text) if text.trim().eq_ignore_ascii_case("true") => true,
        Value::Text(text) if text.trim().eq_ignore_ascii_case("false") => false,
        Value::Text(_) => return failure("String was not recognized as a valid Boolean."),
        _ => return Err(invalid_cast(value, "System.Boolean")),
    }))
}

fn integer(value: &Value, name: &'static str) -> Result<Value, Failure> {
    let number = match value {
        Value::Bool(flag) => i128::from(*flag),
        Value::Integer(number, _) => *number,
        Value::Other(_, SimpleValue::Char(letter)) => i128::from(u32::from(*letter)),
        Value::Float(number, _) => {
            // .NET converts to the smaller types through an int.
            let through = match name {
                "byte" | "sbyte" | "short" | "ushort" => "int",
                name => name,
            };
            match round(*number).filter(|number| holds(through, *number)) {
                Some(number) => number,
                None if matches!(name, "long" | "ulong") => return failure(OVERFLOW),
                None => return Err(out_of_range(through)),
            }
        }
        Value::Decimal(number) => round(*number).ok_or_else(|| out_of_range(name))?,
        Value::Text(text) => whole(text.trim()).ok_or_else(|| Failure(NOT_A_NUMBER.to_owned()))?,
        _ => {
            let empty = Value::Integer(0, name);
            return Err(invalid_cast(value, empty.dotnet_type()));
        }
    };
    if holds(name, number) {
        Ok(Value::Integer(number, name))
    } else {
        Err(out_of_range(name))
    }
}

/// The whole number that `text` writes, or `None` when it writes none. One with more digits than
/// an `i128` holds becomes the largest or the lowest, which no .NET type holds.
fn whole(text: &str) -> Option<i128> {
    let (negative, digits) = match text.as_bytes().first()? {
        b'-' => (true, &text[1..]),
        b'+' => (false, &text[1..]),
        _ => (false, text),
    };
    if digits.is_empty() || !digits.bytes().all(|digit| digit.is_ascii_digit()) {
        return None;
    }
    let number = digits.parse().unwrap_or(i128::MAX);
    Some(if negative { -number } else { number })
}

fn floating(value: &Value, name: &'static str) -> Result<Value, Failure> {
    let empty = Value::Float(0.0, name);
    let number = fraction(value, empty.dotnet_type())?;
    let held = if name == "float" {
        f64::from(single(number))
    } else {
        number
    };
    if held.is_infinite() && matches!(value, Value::Text(_)) {
        return Err(out_of_range(name));
    }
    Ok(Value::Float(held, name))
}

fn decimal(value: &Value) -> Result<Value, Failure> {
    let number = fraction(value, "System.Decimal")?;
    // .NET keeps 7 significant digits of a float, and 15 of a double.
    let number = match value {
        Value::Float(_, "float") => format!("{number:.6e}").parse().unwrap_or(number),
        Value::Float(..) => format!("{number:.14e}").parse().unwrap_or(number),
        _ => number,
    };
    if number.abs() < DECIMAL_END {
        Ok(Value::Decimal(number))
    } else {
        Err(out_of_range("decimal"))
    }
}

/// `value` as a number that can have a fraction, for a property of the .NET type `target`.
#[expect(
    clippy::cast_precision_loss,
    reason = "a conversion rounds as .NET's does"
)]
fn fraction(value: &Value, target: &str) -> Result<f64, Failure> {
    match value {
        Value::Bool(flag) => Ok(f64::from(u8::from(*flag))),
        Value::Integer(number, _) => Ok(*number as f64),
        Value::Float(number, _) | Value::Decimal(number) => Ok(*number),
        Value::Text(text) => {
            let text = text.trim();
            // Rust also reads names such as `inf`.
            let exponent = target != "System.Decimal";
            let written = |c: char| {
                c.is_ascii_digit()
                    || matches!(c, '+' | '-' | '.')
                    || (exponent && matches!(c, 'e' | 'E'))
            };
            text.parse()
                .ok()
                .filter(|_| text.chars().all(written))
                .ok_or_else(|| Failure(NOT_A_NUMBER.to_owned()))
        }
        _ => Err(invalid_cast(value, target)),
    }
}

fn character(value: &Value) -> Result<Value, Failure> {
    let letter = match value {
        Value::Other("char", _) => return Ok(value.clone()),
        Value::Text(text) => {
            let mut letters = text.chars();
            match (letters.next(), letters.next()) {
                (Some(letter), None) if letter.len_utf16() == 1 => letter,
                _ => return failure("String must be exactly one character long."),
            }
        }
        // Half of a surrogate pair is a char in .NET, and not in AMQP.
        Value::Integer(number, _) => u16::try_from(*number)
            .ok()
            .and_then(|number| char::from_u32(u32::from(number)))
            .ok_or_else(|| out_of_range("char"))?,
        _ => return Err(invalid_cast(value, "System.Char")),
    };
    Ok(Value::Other("char", SimpleValue::Char(letter)))
}

/// The GUID that `text` writes with or without hyphens, and with hyphens also in braces or
/// parentheses.
fn guid(text: &str) -> Result<Value, Failure> {
    let text = text.trim();
    if text.is_empty() {
        return failure("Unrecognized Guid format.");
    }
    let inner = [('{', '}'), ('(', ')')]
        .into_iter()
        .find_map(|(open, close)| text.strip_prefix(open)?.strip_suffix(close))
        .unwrap_or(text);
    let hyphenated;
    let inner = if text.len() == 32 && text.is_ascii() {
        let part = |from, to| &text[from..to];
        hyphenated = [
            part(0, 8),
            part(8, 12),
            part(12, 16),
            part(16, 20),
            part(20, 32),
        ]
        .join("-");
        &hyphenated
    } else {
        inner
    };
    inner.parse::<Guid>().map_or_else(
        |_| {
            failure(
                "Guid should contain 32 digits with 4 dashes (xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx).",
            )
        },
        |guid| Ok(Value::Guid(guid.as_u128().to_be_bytes())),
    )
}

/// Whether the integer type `name` holds `number`.
pub(super) fn holds(name: &str, number: i128) -> bool {
    match name {
        "byte" => u8::try_from(number).is_ok(),
        "sbyte" => i8::try_from(number).is_ok(),
        "short" => i16::try_from(number).is_ok(),
        "ushort" => u16::try_from(number).is_ok(),
        "int" => i32::try_from(number).is_ok(),
        "uint" => u32::try_from(number).is_ok(),
        "ulong" => u64::try_from(number).is_ok(),
        _ => i64::try_from(number).is_ok(),
    }
}

/// The error for a number that the type `name` doesn't hold.
fn out_of_range(name: &str) -> Failure {
    let name = match name {
        "byte" => "an unsigned byte",
        "sbyte" => "a signed byte",
        "short" => "an Int16",
        "ushort" => "a UInt16",
        "int" => "an Int32",
        "uint" => "a UInt32",
        "ulong" => "a UInt64",
        "char" => "a character",
        "float" => "a Single",
        "double" => "a Double",
        "decimal" => "a Decimal",
        _ => "an Int64",
    };
    Failure(format!(
        "Value was either too large or too small for {name}."
    ))
}

/// The whole number nearest to `number`, and the even one of two that are equally near. A value
/// that isn't a number has none.
#[expect(
    clippy::cast_possible_truncation,
    reason = "a number outside the range becomes the nearest end, which no .NET type holds"
)]
fn round(number: f64) -> Option<i128> {
    (!number.is_nan()).then(|| number.round_ties_even() as i128)
}

#[cfg(test)]
mod tests;
