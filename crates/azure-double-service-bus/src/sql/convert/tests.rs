//! The two tables are what Azure answered on 2026-12-27. They leave out the answers that Azure Double
//! doesn't give, which the service page lists: a string to a `DateTime`, any value to a `TimeSpan`,
//! and the text of a time or a large number. They also leave out random GUIDs, `NULL` to a string,
//! and large numbers that .NET prints with an exponent, which `large_numbers_convert` checks.

use azure_double_amqp::types::primitives::SimpleValue;

use super::super::{Action, Facts, Property, Value};

/// A property `k` of each type, by a short name for the type.
fn properties() -> Vec<(&'static str, Value)> {
    let nine = |name| Value::Integer(9, name);
    vec![
        ("i", nine("int")),
        ("l", nine("long")),
        ("by", nine("byte")),
        ("sb", nine("sbyte")),
        ("sh", nine("short")),
        ("us", nine("ushort")),
        ("ui", nine("uint")),
        ("ul", nine("ulong")),
        ("f", Value::Float(9.0, "float")),
        ("d", Value::Float(9.5, "double")),
        ("m", Value::Decimal(9.5)),
        ("bo", Value::Bool(true)),
        ("c", Value::Other("char", SimpleValue::Char('c'))),
        ("s", Value::Text("s".to_owned())),
        ("g", Value::Guid([0; 16])),
        ("t", Value::Time(0)),
    ]
}

/// What `SET k = expression` leaves in `k`, as its text and its .NET type, or why it fails.
fn set(existing: &Value, expression: &str) -> Result<String, String> {
    let property = |name: &str, value| Property {
        name: name.to_owned(),
        value,
        original: None,
    };
    let mut message = Facts {
        user: vec![
            property("k", existing.clone()),
            property("c", Value::Other("char", SimpleValue::Char('c'))),
            property("m", Value::Decimal(9.5)),
            property("t", Value::Time(0)),
            property("lmax", Value::Integer(i128::from(i64::MAX), "long")),
            property("ulmax", Value::Integer(i128::from(u64::MAX), "ulong")),
        ],
        system: std::collections::BTreeMap::default(),
    };
    let action = Action::parse(&format!("SET k = {expression}")).expect("parses");
    let applied = action.apply(&mut message, &mut || [7; 16]);
    applied.map_err(|failure| failure.0)?;
    let value = &message.user[0].value;
    let name = value.dotnet_type();
    let name = name.strip_prefix("System.").unwrap_or(name);
    Ok(format!("{}:{name}", value.text()))
}

/// An expression, the properties that `SET` gives it, and the text that each holds afterward.
const KEPT: &[(&str, &str, &str)] = &[
    ("TRUE", "i l by sb sh us ui ul f d m", "1"),
    ("TRUE", "bo s", "True"),
    ("1", "i l by sb sh us ui ul f d m s", "1"),
    ("1", "bo", "True"),
    ("1", "c", "\u{1}"),
    ("1.5", "i l by sb sh us ui ul", "2"),
    ("1.5", "f d m s", "1.5"),
    ("1.5", "bo", "True"),
    ("-1", "i l sb sh f d m s", "-1"),
    ("-1", "bo", "True"),
    ("300", "i l sh us ui ul f d m s", "300"),
    ("300", "bo", "True"),
    ("300", "c", "Ĭ"),
    ("99999999999", "l ul d m s", "99999999999"),
    ("99999999999", "bo", "True"),
    ("1e10", "l ul d m s", "10000000000"),
    ("1e10", "bo", "True"),
    ("1e300", "bo", "True"),
    ("'5'", "i l by sb sh us ui ul f d m c s", "5"),
    ("'1.5'", "f d m s", "1.5"),
    ("'x'", "c s", "x"),
    ("''", "s", ""),
    ("c", "i l by sb sh us ui ul", "99"),
    ("c", "c s", "c"),
    ("m", "i l by sb sh us ui ul", "10"),
    ("m", "f d m s", "9.5"),
    ("m", "bo", "True"),
    ("t", "t", "0"),
    ("lmax", "l ul s", "9223372036854775807"),
    ("lmax", "bo", "True"),
    ("ulmax", "ul s", "18446744073709551615"),
    ("ulmax", "bo", "True"),
];

/// An expression, the properties that `SET` can't give it, and the failure.
const REFUSED: &[(&str, &str, &str)] = &[
    ("TRUE", "c", "Invalid cast from 'Boolean' to 'Char'."),
    (
        "TRUE",
        "g",
        "Invalid cast from 'System.Boolean' to 'System.Guid'.",
    ),
    ("TRUE", "t", "Invalid cast from 'Boolean' to 'DateTime'."),
    (
        "1",
        "g",
        "Invalid cast from 'System.Int64' to 'System.Guid'.",
    ),
    ("1", "t", "Invalid cast from 'Int64' to 'DateTime'."),
    ("1.5", "c", "Invalid cast from 'Double' to 'Char'."),
    (
        "1.5",
        "g",
        "Invalid cast from 'System.Double' to 'System.Guid'.",
    ),
    ("1.5", "t", "Invalid cast from 'Double' to 'DateTime'."),
    (
        "-1",
        "by",
        "Value was either too large or too small for an unsigned byte.",
    ),
    (
        "-1",
        "us",
        "Value was either too large or too small for a UInt16.",
    ),
    (
        "-1",
        "ui",
        "Value was either too large or too small for a UInt32.",
    ),
    (
        "-1",
        "ul",
        "Value was either too large or too small for a UInt64.",
    ),
    (
        "-1",
        "c",
        "Value was either too large or too small for a character.",
    ),
    (
        "-1",
        "g",
        "Invalid cast from 'System.Int64' to 'System.Guid'.",
    ),
    ("-1", "t", "Invalid cast from 'Int64' to 'DateTime'."),
    (
        "300",
        "by",
        "Value was either too large or too small for an unsigned byte.",
    ),
    (
        "300",
        "sb",
        "Value was either too large or too small for a signed byte.",
    ),
    (
        "300",
        "g",
        "Invalid cast from 'System.Int64' to 'System.Guid'.",
    ),
    ("300", "t", "Invalid cast from 'Int64' to 'DateTime'."),
    (
        "99999999999",
        "i",
        "Value was either too large or too small for an Int32.",
    ),
    (
        "99999999999",
        "by",
        "Value was either too large or too small for an unsigned byte.",
    ),
    (
        "99999999999",
        "sb",
        "Value was either too large or too small for a signed byte.",
    ),
    (
        "99999999999",
        "sh",
        "Value was either too large or too small for an Int16.",
    ),
    (
        "99999999999",
        "us",
        "Value was either too large or too small for a UInt16.",
    ),
    (
        "99999999999",
        "ui",
        "Value was either too large or too small for a UInt32.",
    ),
    (
        "99999999999",
        "c",
        "Value was either too large or too small for a character.",
    ),
    (
        "99999999999",
        "g",
        "Invalid cast from 'System.Int64' to 'System.Guid'.",
    ),
    (
        "99999999999",
        "t",
        "Invalid cast from 'Int64' to 'DateTime'.",
    ),
    (
        "1e10",
        "i by sb sh us",
        "Value was either too large or too small for an Int32.",
    ),
    (
        "1e10",
        "ui",
        "Value was either too large or too small for a UInt32.",
    ),
    ("1e10", "c", "Invalid cast from 'Double' to 'Char'."),
    (
        "1e10",
        "g",
        "Invalid cast from 'System.Double' to 'System.Guid'.",
    ),
    ("1e10", "t", "Invalid cast from 'Double' to 'DateTime'."),
    (
        "1e300",
        "i by sb sh us",
        "Value was either too large or too small for an Int32.",
    ),
    (
        "1e300",
        "l ul",
        "Arithmetic operation resulted in an overflow.",
    ),
    (
        "1e300",
        "ui",
        "Value was either too large or too small for a UInt32.",
    ),
    (
        "1e300",
        "m",
        "Value was either too large or too small for a Decimal.",
    ),
    ("1e300", "c", "Invalid cast from 'Double' to 'Char'."),
    (
        "1e300",
        "g",
        "Invalid cast from 'System.Double' to 'System.Guid'.",
    ),
    ("1e300", "t", "Invalid cast from 'Double' to 'DateTime'."),
    ("'5'", "bo", "String was not recognized as a valid Boolean."),
    (
        "'5'",
        "g",
        "Guid should contain 32 digits with 4 dashes (xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx).",
    ),
    (
        "'1.5'",
        "i l by sb sh us ui ul",
        "Input string was not in a correct format.",
    ),
    (
        "'1.5'",
        "bo",
        "String was not recognized as a valid Boolean.",
    ),
    ("'1.5'", "c", "String must be exactly one character long."),
    (
        "'1.5'",
        "g",
        "Guid should contain 32 digits with 4 dashes (xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx).",
    ),
    (
        "'x'",
        "i l by sb sh us ui ul f d m",
        "Input string was not in a correct format.",
    ),
    ("'x'", "bo", "String was not recognized as a valid Boolean."),
    (
        "'x'",
        "g",
        "Guid should contain 32 digits with 4 dashes (xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx).",
    ),
    (
        "''",
        "i l by sb sh us ui ul f d m",
        "Input string was not in a correct format.",
    ),
    ("''", "bo", "String was not recognized as a valid Boolean."),
    ("''", "c", "String must be exactly one character long."),
    ("''", "g", "Unrecognized Guid format."),
    (
        "NULL",
        "i l by sb sh us ui ul f d m bo c g t",
        "Null object cannot be converted to a value type.",
    ),
    (
        "newid()",
        "i l by sb sh us ui ul f d m bo c t",
        "Object must implement IConvertible.",
    ),
    ("c", "f", "Invalid cast from 'Char' to 'Single'."),
    ("c", "d", "Invalid cast from 'Char' to 'Double'."),
    ("c", "m", "Invalid cast from 'Char' to 'Decimal'."),
    ("c", "bo", "Invalid cast from 'Char' to 'Boolean'."),
    (
        "c",
        "g",
        "Invalid cast from 'System.Char' to 'System.Guid'.",
    ),
    ("c", "t", "Invalid cast from 'Char' to 'DateTime'."),
    ("m", "c", "Invalid cast from 'Decimal' to 'Char'."),
    (
        "m",
        "g",
        "Invalid cast from 'System.Decimal' to 'System.Guid'.",
    ),
    ("m", "t", "Invalid cast from 'Decimal' to 'DateTime'."),
    ("t", "i", "Invalid cast from 'DateTime' to 'Int32'."),
    ("t", "l", "Invalid cast from 'DateTime' to 'Int64'."),
    ("t", "by", "Invalid cast from 'DateTime' to 'Byte'."),
    ("t", "sb", "Invalid cast from 'DateTime' to 'SByte'."),
    ("t", "sh", "Invalid cast from 'DateTime' to 'Int16'."),
    ("t", "us", "Invalid cast from 'DateTime' to 'UInt16'."),
    ("t", "ui", "Invalid cast from 'DateTime' to 'UInt32'."),
    ("t", "ul", "Invalid cast from 'DateTime' to 'UInt64'."),
    ("t", "f", "Invalid cast from 'DateTime' to 'Single'."),
    ("t", "d", "Invalid cast from 'DateTime' to 'Double'."),
    ("t", "m", "Invalid cast from 'DateTime' to 'Decimal'."),
    ("t", "bo", "Invalid cast from 'DateTime' to 'Boolean'."),
    ("t", "c", "Invalid cast from 'DateTime' to 'Char'."),
    (
        "t",
        "g",
        "Invalid cast from 'System.DateTime' to 'System.Guid'.",
    ),
    (
        "lmax",
        "i",
        "Value was either too large or too small for an Int32.",
    ),
    (
        "lmax",
        "by",
        "Value was either too large or too small for an unsigned byte.",
    ),
    (
        "lmax",
        "sb",
        "Value was either too large or too small for a signed byte.",
    ),
    (
        "lmax",
        "sh",
        "Value was either too large or too small for an Int16.",
    ),
    (
        "lmax",
        "us",
        "Value was either too large or too small for a UInt16.",
    ),
    (
        "lmax",
        "ui",
        "Value was either too large or too small for a UInt32.",
    ),
    (
        "lmax",
        "c",
        "Value was either too large or too small for a character.",
    ),
    (
        "lmax",
        "g",
        "Invalid cast from 'System.Int64' to 'System.Guid'.",
    ),
    ("lmax", "t", "Invalid cast from 'Int64' to 'DateTime'."),
    (
        "ulmax",
        "i",
        "Value was either too large or too small for an Int32.",
    ),
    (
        "ulmax",
        "l",
        "Value was either too large or too small for an Int64.",
    ),
    (
        "ulmax",
        "by",
        "Value was either too large or too small for an unsigned byte.",
    ),
    (
        "ulmax",
        "sb",
        "Value was either too large or too small for a signed byte.",
    ),
    (
        "ulmax",
        "sh",
        "Value was either too large or too small for an Int16.",
    ),
    (
        "ulmax",
        "us",
        "Value was either too large or too small for a UInt16.",
    ),
    (
        "ulmax",
        "ui",
        "Value was either too large or too small for a UInt32.",
    ),
    (
        "ulmax",
        "c",
        "Value was either too large or too small for a character.",
    ),
    (
        "ulmax",
        "g",
        "Invalid cast from 'System.UInt64' to 'System.Guid'.",
    ),
    ("ulmax", "t", "Invalid cast from 'UInt64' to 'DateTime'."),
];

#[test]
fn set_keeps_the_type_of_each_property_as_azure_does() {
    let properties = properties();
    let existing = |name: &str| {
        let found = properties.iter().find(|(known, _)| *known == name);
        &found.expect("a property").1
    };
    for (expression, names, text) in KEPT {
        for name in names.split(' ') {
            let kind = existing(name).dotnet_type();
            let kind = kind.strip_prefix("System.").unwrap_or(kind);
            assert_eq!(
                set(existing(name), expression),
                Ok(format!("{text}:{kind}")),
                "SET {name} = {expression}"
            );
        }
    }
    for (expression, names, failure) in REFUSED {
        for name in names.split(' ') {
            assert_eq!(
                set(existing(name), expression),
                Err((*failure).to_owned()),
                "SET {name} = {expression}"
            );
        }
    }
}

#[test]
fn a_text_converts_only_when_dotnet_reads_it() {
    let guid = Value::Guid([0; 16]);
    let written = "00112233-4455-6677-8899-aabbccddeeff";
    for text in [
        written.to_owned(),
        written.replace('-', ""),
        format!("{{{written}}}"),
        format!("({written})"),
    ] {
        assert_eq!(
            set(&guid, &format!("'{text}'")),
            Ok(format!("{written}:Guid"))
        );
    }
    let format = Err("Input string was not in a correct format.".to_owned());
    for text in ["'inf'", "'nan'", "'-'", "'1 2'"] {
        assert_eq!(set(&Value::Float(1.0, "double"), text), format, "{text}");
        assert_eq!(set(&Value::Integer(1, "int"), text), format, "{text}");
    }
    let range = |name| {
        Err(format!(
            "Value was either too large or too small for {name}."
        ))
    };
    let digits = format!("'-{}'", "9".repeat(60));
    assert_eq!(set(&Value::Integer(1, "ulong"), &digits), range("a UInt64"));
    assert_eq!(
        set(&Value::Integer(1, "ulong"), "' +7 '"),
        Ok("7:UInt64".to_owned())
    );
    assert_eq!(
        set(&Value::Float(1.0, "double"), "'1e999'"),
        range("a Double")
    );
    assert_eq!(set(&Value::Decimal(1.0), "'1e2'"), format);
    let unsupported = Err("Azure Double doesn't convert a string to a DateTime.".to_owned());
    assert_eq!(set(&Value::Time(0), "'2026-12-27'"), unsupported);
    assert_eq!(set(&Value::Null, "5"), Ok("5:Int64".to_owned()));
}

#[test]
fn large_numbers_convert() {
    let number = |existing: &Value, expression: &str| set(existing, expression);
    let (float, double) = (Value::Float(9.0, "float"), Value::Float(9.5, "double"));
    let decimal = Value::Decimal(9.5);
    for (existing, expression, text) in [
        (&float, "99999999999", "100000000000:Single"),
        (&float, "1e10", "10000000000:Single"),
        (&float, "1e300", "inf:Single"),
        (&float, "lmax", "9223372000000000000:Single"),
        (&double, "lmax", "9223372036854776000:Double"),
        (&double, "ulmax", "18446744073709552000:Double"),
        (&decimal, "0.1 + 0.2", "0.3:Decimal"),
    ] {
        assert_eq!(
            number(existing, expression),
            Ok(text.to_owned()),
            "{expression}"
        );
    }
    let text = Value::Text(String::new());
    assert_eq!(set(&text, "NULL"), Ok(":Object".to_owned()));
}

/// A type that filters can't read keeps its value, and nothing else converts to or from it.
#[test]
fn a_type_that_filters_do_not_read_does_not_convert() {
    let span = Value::Other("object", SimpleValue::Null);
    let kept = super::keep_type(&span, span.clone()).map_err(|failure| failure.0);
    assert_eq!(kept.as_ref(), Ok(&span));
    let failure = "Azure Double doesn't convert a value of this type.";
    let letter = Value::Other("char", SimpleValue::Char('c'));
    for (existing, value) in [
        (&span, Value::Integer(5, "long")),
        (&span, letter.clone()),
        (&letter, span.clone()),
        (&Value::Text(String::new()), span.clone()),
        (&Value::Bool(true), span.clone()),
    ] {
        let failed = super::keep_type(existing, value).err();
        assert_eq!(failed.map(|failed| failed.0).as_deref(), Some(failure));
    }
}
