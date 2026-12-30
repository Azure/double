use std::collections::BTreeMap;
use std::time::Duration;

use azure_double_amqp::types::primitives::SimpleValue;

use super::{Action, Facts, Filter, Property, Value, time_to_live};

fn facts(user: &[(&str, Value)], system: &[(&'static str, Value)]) -> Facts {
    Facts {
        user: user
            .iter()
            .map(|(name, value)| Property {
                name: (*name).to_owned(),
                value: value.clone(),
                original: None,
            })
            .collect(),
        system: system.iter().cloned().collect::<BTreeMap<_, _>>(),
    }
}

fn no_guid() -> [u8; 16] {
    [7; 16]
}

fn selects(filter: &str, facts: &Facts) -> bool {
    let parsed = Filter::parse(filter).unwrap_or_else(|problem| panic!("{filter}: {problem}"));
    parsed
        .matches(facts, &mut no_guid)
        .unwrap_or_else(|failure| panic!("{filter}: {}", failure.0))
}

/// Why `filter` fails on `facts`, or `None` when it selects it or not.
fn filter_failure(filter: &str, facts: &Facts) -> Option<String> {
    let parsed = Filter::parse(filter).unwrap_or_else(|problem| panic!("{filter}: {problem}"));
    let failure = parsed.matches(facts, &mut no_guid).err();
    failure.map(|failure| failure.0)
}

fn text(value: &str) -> Value {
    Value::Text(value.to_owned())
}

#[test]
fn comparisons_select_by_application_and_system_properties() {
    let message = facts(
        &[("color", text("red")), ("n", Value::Integer(5, "long"))],
        &[("Label", text("s")), ("MessageId", text("m-1"))],
    );
    assert!(selects("color = 'red'", &message));
    assert!(selects("user.color = 'red' AND sys.Label = 's'", &message));
    assert!(!selects("color = 'blue'", &message));
    assert!(selects("n > 4 AND n <= 5", &message));
    assert!(selects("n IN (1, 5, 9)", &message));
    assert!(selects("sys.MessageId LIKE 'm-%'", &message));
    assert!(selects("1=1", &message));
    assert!(!selects("1=0", &message));
}

#[test]
fn a_missing_property_is_unknown_and_never_selects() {
    let message = facts(&[], &[]);
    assert!(!selects("missing = 1", &message));
    assert!(!selects("NOT (missing = 1)", &message));
    assert!(selects("missing IS NULL", &message));
    assert!(!selects("EXISTS (missing)", &message));
    assert!(selects("missing = 1 OR 1=1", &message));
}

#[test]
fn text_concatenates_and_like_escapes() {
    let message = facts(&[("a", text("x_y")), ("b", Value::Integer(2, "long"))], &[]);
    assert!(selects("a + b = 'x_y2'", &message));
    assert!(selects("a LIKE 'x!_y' ESCAPE '!'", &message));
    assert!(!selects("a LIKE 'x!_z' ESCAPE '!'", &message));
}

#[test]
fn like_matches_any_run_and_any_one_character() {
    let message = facts(&[("a", text("abcabd"))], &[]);
    for pattern in [
        "%", "abcabd", "a%", "%d", "%ab_", "a%b%d", "______", "%%abd%",
    ] {
        assert!(
            selects(&format!("a LIKE '{pattern}'"), &message),
            "{pattern}"
        );
    }
    for pattern in ["", "_", "ab", "%c", "a%c", "_______", "b%"] {
        assert!(
            !selects(&format!("a LIKE '{pattern}'"), &message),
            "{pattern}"
        );
    }
}

#[test]
fn a_like_pattern_of_many_wildcards_takes_little_time() {
    let message = facts(&[("a", text(&"a".repeat(60_000)))], &[]);
    // A matcher that tries every way to split the text would not end.
    assert!(!selects(
        &format!("a LIKE '{}b'", "%a".repeat(400)),
        &message
    ));
}

#[test]
fn a_parse_error_names_the_token_as_azure_does() {
    let problem = Filter::parse("a =").err();
    assert_eq!(
        problem.as_deref(),
        Some(
            "There was an error parsing the SQL expression. [Token line=2, column=0, Token in error= , Additional details= syntax error, unexpected EOF]"
        )
    );
    let unknown = Filter::parse("nope(1) = 1").err().unwrap_or_default();
    assert!(
        unknown.contains("The specified function name (nope) is unknown."),
        "{unknown}"
    );
    let scope = Filter::parse("foo.a = 1").err().unwrap_or_default();
    assert!(
        scope.contains("The specified scope (foo) is not supported."),
        "{scope}"
    );
    let placed = Filter::parse("a = 'x\ny' AND\n  foo.b = 1").err();
    assert_eq!(
        placed.as_deref(),
        Some(
            "There was an error parsing the SQL expression. [Token line=3, column=6, Token in error= b, Additional details= The specified scope (foo) is not supported.]"
        )
    );
}

#[test]
fn division_by_zero_fails_the_filter() {
    let message = facts(&[("n", Value::Integer(5, "long"))], &[]);
    let parsed = Filter::parse("n / 0 = 1").expect("parses");
    let failure = parsed.matches(&message, &mut no_guid).err();
    assert_eq!(
        failure.map(|failure| failure.0).as_deref(),
        Some("Attempted to divide by zero.")
    );
}

#[test]
fn an_action_sets_and_removes_properties() {
    let mut message = facts(&[("a", Value::Integer(1, "long")), ("b", text("x"))], &[]);
    let action = Action::parse("SET a = 2; SET c = 'new'; REMOVE b").expect("parses");
    action.apply(&mut message, &mut no_guid).expect("applies");
    let names: Vec<_> = message
        .user
        .iter()
        .map(|property| property.name.as_str())
        .collect();
    assert_eq!(names, ["a", "c"]);
    assert_eq!(message.user[0].value, Value::Integer(2, "long"));
    assert_eq!(message.user[1].value, text("new"));
}

#[test]
fn an_action_leaves_the_message_id() {
    let mut message = facts(&[], &[("MessageId", text("m-1"))]);
    let action = Action::parse("SET sys.MessageId = 'other'").expect("parses");
    action.apply(&mut message, &mut no_guid).expect("applies");
    assert_eq!(message.system.get("MessageId"), Some(&text("m-1")));
}

/// Why `action` fails on a message without properties, or `None` when it applies.
fn action_failure(action: &str, message: &Facts) -> Option<String> {
    let parsed = Action::parse(action).unwrap_or_else(|problem| panic!("{action}: {problem}"));
    let applied = parsed.apply(&mut message.clone(), &mut no_guid);
    applied.err().map(|failure| failure.0)
}

#[test]
fn a_time_to_live_reads_as_dotnet_writes_a_time_span() {
    for (written, milliseconds) in [
        ("00:01:00", 60_000),
        ("00:01", 60_000),
        ("1.02:03:04", 93_784_000),
        ("1:02:03:04", 93_784_000),
        ("00:00:30.5", 30_500),
        ("30", 30 * 86_400_000),
    ] {
        let expected = Ok(Duration::from_millis(milliseconds));
        assert_eq!(time_to_live(&text(written)), expected, "{written}");
    }
}

#[test]
fn an_action_that_sets_no_time_to_live_fails_with_azures_text() {
    let positive = |given: &str| {
        format!(
            "Argument TimeToLIve must be a positive timeout value. The provided value was {given}. Parameter name: TimeToLIve Actual value was {given}."
        )
    };
    let unread = "String was not recognized as a valid TimeSpan.".to_owned();
    let range = "The TimeSpan could not be parsed because at least one of the numeric components is out of range or contains too many digits.".to_owned();
    for (value, expected) in [
        ("'garbage'", &unread),
        ("'00:00:inf'", &unread),
        ("'00:00:1e30'", &unread),
        ("''", &unread),
        ("'1:2:3:4:5'", &unread),
        ("'00:61:00'", &range),
        ("'99999999999.00:00:00'", &range),
        ("'00:00:01.12345678'", &range),
        ("'-00:01:00'", &positive("-00:01:00")),
        ("'-1.00:00:00.5'", &positive("-1.00:00:00.5000000")),
        ("'00:00:00'", &positive("00:00:00")),
        (
            "60",
            &"Invalid cast from 'System.Int64' to 'System.TimeSpan'.".to_owned(),
        ),
        (
            "NULL",
            &"Object reference not set to an instance of an object.".to_owned(),
        ),
    ] {
        let action = format!("SET sys.TimeToLive = {value}");
        let failure = action_failure(&action, &facts(&[], &[]));
        assert_eq!(failure.as_ref(), Some(expected), "{value}");
    }
}

#[test]
fn dividing_the_lowest_number_by_minus_one_overflows() {
    let message = facts(
        &[
            ("long", Value::Integer(i128::from(i64::MIN), "long")),
            ("int", Value::Integer(i128::from(i32::MIN), "int")),
            ("minus", Value::Integer(-1, "int")),
        ],
        &[],
    );
    for action in [
        "SET a = long / -1",
        "SET a = long % -1",
        "SET a = int / minus",
    ] {
        assert_eq!(
            action_failure(action, &message).as_deref(),
            Some("Arithmetic operation resulted in an overflow."),
            "{action}"
        );
    }
    assert_eq!(action_failure("SET a = int / -1", &message), None);
}

#[test]
fn an_action_has_at_most_1024_characters_and_32_statements() {
    let long = format!("SET a = '{}'", "x".repeat(1990));
    assert_eq!(
        Action::parse(&long).err().as_deref(),
        Some(
            "The length of the filter action statement is 2000, which exceeds the maximum length of 1024."
        )
    );
    Action::parse(&"SET a = 1;".repeat(32)).unwrap();
    assert_eq!(
        Action::parse(&"SET a = 1;".repeat(33)).err().as_deref(),
        Some(
            "There are 33 statements defined in the filter action, which exceeds the allowed maximum of 32."
        )
    );
}

#[test]
fn an_expression_nests_100_levels_on_a_small_stack_and_no_more() {
    let nested = |levels: usize| {
        let (open, close) = ("(".repeat(levels), ")".repeat(levels));
        [
            format!("{open}1{close} = 1"),
            format!("{open}1=1{close}"),
            format!("{}1 = 1", "-".repeat(levels)),
        ]
    };
    let wide = [
        format!("{}1=1", "NOT ".repeat(100)),
        format!("1=1{}", " OR 1=1".repeat(145)),
        format!("1{} = 1", "+1".repeat(500)),
    ];
    let check = move || {
        let message = facts(&[], &[]);
        for filter in nested(100).into_iter().chain(wide) {
            assert!(filter.len() <= 1024, "{}", filter.len());
            let parsed = Filter::parse(&filter).unwrap_or_else(|problem| panic!("{problem}"));
            parsed.matches(&message, &mut no_guid).unwrap();
        }
        for filter in nested(101) {
            assert_eq!(
                Filter::parse(&filter).err().as_deref(),
                Some(
                    "The filter expression computation time exceeded the allowed value. Reduce the complexity of the expression."
                )
            );
        }
        let action = format!("SET a = {}1{}", "(".repeat(100), ")".repeat(100));
        assert_eq!(action_failure(&action, &message), None);
    };
    // Half the stack of a runtime's thread.
    let thread = std::thread::Builder::new().stack_size(1024 * 1024);
    thread.spawn(check).unwrap().join().unwrap();
}

#[test]
fn an_expression_that_makes_more_text_than_a_message_holds_fails() {
    let message = facts(&[("a", text("x"))], &[]);
    let long = "SET a=a+a+a+a+a+a+a+a+a+a+a+a+a;".repeat(31);
    assert_eq!(
        action_failure(&long, &message).as_deref(),
        Some("The expression makes a text of 285610 bytes, which exceeds the maximum of 262144.")
    );
    assert_eq!(action_failure("SET a=a+a+a", &message), None);
}

#[test]
fn a_ulong_over_the_largest_long_keeps_its_value() {
    let ulong = |number: u64| Value::Integer(i128::from(number), "ulong");
    let mut message = facts(
        &[
            ("a", ulong((1 << 63) + 1)),
            ("b", ulong((1 << 63) + 2)),
            ("one", ulong(1)),
            ("n", Value::Integer(5, "int")),
            ("small", Value::Integer(1, "uint")),
            ("d", Value::Float(0.5, "double")),
            ("f", Value::Float(f64::from(0.1_f32), "float")),
        ],
        &[],
    );
    assert!(selects("a < b", &message));
    assert!(selects("a <> b", &message));
    assert!(selects("a = a", &message));
    assert!(selects("a > small AND one = small AND one = 1.0", &message));
    assert!(selects("a > 1.5", &message));
    assert!(selects("a + one = b", &message));
    assert!(selects("a + 1.5 > a - 5000.5", &message));
    assert!(selects("f + '' = '0.1'", &message));
    for left in ["a", "one"] {
        assert_eq!(
            action_failure(&format!("SET c = {left} + n"), &message),
            Some("Operator '+' cannot be applied to operands of type 'ulong' and 'int'".to_owned())
        );
        assert_eq!(
            action_failure(&format!("SET c = -{left}"), &message),
            Some("Operator '-' cannot be applied to operand of type 'ulong'".to_owned())
        );
    }
    for (filter, operator, right) in [
        ("one = 1", "==", "long"),
        ("one <> n", "!=", "int"),
        ("one > n", ">", "int"),
        ("one IN (1)", "==", "long"),
    ] {
        assert_eq!(
            filter_failure(filter, &message),
            Some(format!(
                "Operator '{operator}' cannot be applied to operands of type 'ulong' and '{right}'"
            )),
            "{filter}"
        );
    }
    let action = Action::parse("SET d = a; SET a = 1e19").expect("parses");
    action.apply(&mut message, &mut no_guid).expect("applies");
    assert_eq!(
        message.user[5].value,
        Value::Float(9_223_372_036_854_775_808.0, "double")
    );
    assert_eq!(message.user[0].value, ulong(10_000_000_000_000_000_000));
}

const OVERFLOW: &str = "Arithmetic operation resulted in an overflow.";

/// A message with a number of each type.
fn numbers() -> Facts {
    let integer = |number: i64, name| Value::Integer(i128::from(number), name);
    facts(
        &[
            ("ul", integer(9, "ulong")),
            ("big", Value::Integer(i128::from(u64::MAX), "ulong")),
            ("ui", integer(9, "uint")),
            ("uimax", integer(i64::from(u32::MAX), "uint")),
            ("us", integer(9, "ushort")),
            ("by", integer(9, "byte")),
            ("bmax", integer(255, "byte")),
            ("sb", integer(9, "sbyte")),
            ("sh", integer(9, "short")),
            ("i", integer(9, "int")),
            ("imax", integer(i64::from(i32::MAX), "int")),
            ("imin", integer(i64::from(i32::MIN), "int")),
            ("l", integer(9, "long")),
            ("lmax", integer(i64::MAX, "long")),
            ("lmin", integer(i64::MIN, "long")),
            ("f", Value::Float(f64::from(0.1_f32), "float")),
            ("g", Value::Float(f64::from(0.3_f32), "float")),
            ("d", Value::Float(1.5, "double")),
            ("c", Value::Other("char", SimpleValue::Char('c'))),
        ],
        &[],
    )
}

/// What `SET z = expression` gives, or why it fails.
fn computed(expression: &str) -> Result<Value, String> {
    let action = format!("SET z = {expression}");
    let action = Action::parse(&action).unwrap_or_else(|problem| panic!("{action}: {problem}"));
    let mut message = numbers();
    let applied = action.apply(&mut message, &mut no_guid);
    applied.map_err(|failure| failure.0)?;
    Ok(message.user.pop().expect("SET adds a property").value)
}

#[test]
fn integers_compute_in_the_type_that_dotnet_gives_them() {
    for (expression, number, name) in [
        ("ui + ui", 18, "uint"),
        ("by + by", 18, "int"),
        ("sh + sh", 18, "int"),
        ("us + sb", 18, "int"),
        ("bmax + by", 264, "int"),
        ("ui + i", 18, "long"),
        ("ui + 1", 10, "long"),
        ("by + ul", 18, "ulong"),
        ("-ui", -9, "long"),
        ("-by", -9, "int"),
        ("-i", -9, "int"),
        ("c + 1", 100, "long"),
        ("imin % 5", -3, "long"),
    ] {
        assert_eq!(
            computed(expression),
            Ok(Value::Integer(number, name)),
            "{expression}"
        );
    }
}

#[test]
fn an_integer_result_out_of_its_type_overflows() {
    for expression in [
        "uimax + ui",
        "ui - uimax",
        "imax + i",
        "imax * i",
        "-imin",
        "lmax + 1",
        "lmin - 1",
        "lmin * 2",
        "lmin % -1",
        "lmin / -1",
        "-lmin",
        "big + ul",
        "ul - big",
        "big * big",
    ] {
        assert_eq!(
            computed(expression),
            Err(OVERFLOW.to_owned()),
            "{expression}"
        );
    }
}

#[test]
fn floats_compute_in_single_precision() {
    let message = numbers();
    assert!(selects("f * 3 = g", &message));
    assert!(!selects("f = 0.1", &message));
    assert_eq!(
        computed("f * 3"),
        Ok(Value::Float(f64::from(0.3_f32), "float"))
    );
    assert_eq!(
        computed("f + d"),
        Ok(Value::Float(f64::from(0.1_f32) + 1.5, "double"))
    );
}

#[test]
fn a_char_acts_as_a_number() {
    let message = numbers();
    assert!(selects("c > 5 AND c = 99 AND c = c", &message));
    assert!(!selects("c = 9", &message));
    assert!(!selects("c + 1 = 10", &message));
}

#[test]
fn set_converts_to_the_type_of_the_property() {
    for (action, value) in [
        ("SET i = 1.5", Value::Integer(2, "int")),
        ("SET i = 2.5", Value::Integer(2, "int")),
        ("SET i = -1.5", Value::Integer(-2, "int")),
        ("SET ul = 5", Value::Integer(5, "ulong")),
        ("SET ul = l", Value::Integer(9, "ulong")),
        ("SET f = 0.1", Value::Float(f64::from(0.1_f32), "float")),
    ] {
        let mut message = numbers();
        let parsed = Action::parse(action).expect("parses");
        parsed.apply(&mut message, &mut no_guid).expect(action);
        let name = action.split(' ').nth(1).expect("a name");
        let property = message.user.iter().find(|property| property.name == name);
        assert_eq!(property.map(|property| &property.value), Some(&value));
    }
    let range = |name| format!("Value was either too large or too small for {name}.");
    for (action, failure) in [
        ("SET i = 2147483648", range("an Int32")),
        ("SET i = 1e10", range("an Int32")),
        ("SET by = 256", range("an unsigned byte")),
        ("SET by = -1", range("an unsigned byte")),
        ("SET sb = 128", range("a signed byte")),
        ("SET sh = 40000", range("an Int16")),
        ("SET us = -1", range("a UInt16")),
        ("SET ui = -1", range("a UInt32")),
        ("SET ul = -1", range("a UInt64")),
        ("SET l = big", range("an Int64")),
        ("SET l = 1e19", OVERFLOW.to_owned()),
        ("SET ul = 1e20", OVERFLOW.to_owned()),
    ] {
        assert_eq!(
            action_failure(action, &numbers()),
            Some(failure),
            "{action}"
        );
    }
}
