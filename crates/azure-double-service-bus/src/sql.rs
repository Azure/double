//! The SQL language of subscription rules: a filter that selects the messages a subscription
//! receives, and an action that changes the copy a rule selects.
//!
//! Microsoft documents the grammar in [Subscription rule SQL filter
//! syntax](https://learn.microsoft.com/azure/service-bus-messaging/service-bus-messaging-sql-filter)
//! and [Subscription rule SQL action
//! syntax](https://learn.microsoft.com/azure/service-bus-messaging/service-bus-messaging-sql-rule-action).
//! The errors, and how a filter treats a missing property, a null, and values of types that don't
//! compare, are what Azure answered to the released clients, as the scenarios of the service's
//! acceptance suite record them. The service page lists each of them.

use std::collections::BTreeMap;
use std::time::Duration;

use azure_double_amqp::types::primitives::SimpleValue;
use azure_double_guid::Guid;

mod convert;

use convert::{holds, keep_type};

/// The system properties a filter reads with `sys.`, in the letter case of their names.
const GETTABLE: [&str; 12] = [
    "ContentType",
    "CorrelationId",
    "DeliveryCount",
    "EnqueuedSequenceNumber",
    "EnqueuedTimeUtc",
    "Label",
    "MessageId",
    "ReplyTo",
    "ReplyToSessionId",
    "SequenceNumber",
    "SessionId",
    "To",
];

/// The system properties an action sets or removes with `sys.`.
const SETTABLE: [&str; 8] = [
    "ContentType",
    "CorrelationId",
    "Label",
    "MessageId",
    "ReplyTo",
    "ReplyToSessionId",
    "TimeToLive",
    "To",
];

/// The most characters of an action, and the most statements in it.
const LONGEST_ACTION: usize = 1024;
const MOST_STATEMENTS: usize = 32;

/// The most parentheses, signs and `NOT`s around one another, which bounds the stack that reading
/// and evaluating an expression takes. Azure takes at least 500 parentheses.
const DEEPEST: usize = 100;

const TOO_COMPLEX: &str = "The filter expression computation time exceeded the allowed value. Reduce the complexity of the expression.";

/// The words that Azure refuses as a property name unless it is delimited.
const RESERVED: [&str; 1] = ["BETWEEN"];

const KEYWORDS: [&str; 13] = [
    "AND", "OR", "NOT", "LIKE", "IN", "IS", "NULL", "EXISTS", "ESCAPE", "TRUE", "FALSE", "SET",
    "REMOVE",
];

/// A value that a filter or an action reads or makes. A number keeps the .NET type it came as,
/// whose name an error gives.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Value {
    Null,
    Bool(bool),
    /// Wide enough for a `long` and a `ulong`.
    Integer(i128, &'static str),
    Float(f64, &'static str),
    Decimal(f64),
    Text(String),
    /// A `System.DateTime`, in milliseconds since 1970.
    Time(i64),
    Guid([u8; 16]),
    /// A value that none of the others holds, such as a `char` or bytes: the name of its
    /// type, and the value as the client sent it.
    Other(&'static str, SimpleValue),
}

impl Value {
    /// The type name that an error gives for the value.
    fn type_name(&self) -> &'static str {
        match self {
            Self::Null => "<null>",
            Self::Bool(_) => "bool",
            Self::Integer(_, name) | Self::Float(_, name) | Self::Other(name, _) => name,
            Self::Decimal(_) => "decimal",
            Self::Text(_) => "string",
            Self::Time(_) => "System.DateTime",
            Self::Guid(_) => "System.Guid",
        }
    }

    /// The full name of the value's .NET type.
    fn dotnet_type(&self) -> &'static str {
        match self {
            Self::Bool(_) => "System.Boolean",
            Self::Integer(_, name) => match *name {
                "byte" => "System.Byte",
                "sbyte" => "System.SByte",
                "short" => "System.Int16",
                "ushort" => "System.UInt16",
                "int" => "System.Int32",
                "uint" => "System.UInt32",
                "ulong" => "System.UInt64",
                _ => "System.Int64",
            },
            Self::Float(_, "float") => "System.Single",
            Self::Float(..) => "System.Double",
            Self::Decimal(_) => "System.Decimal",
            Self::Text(_) => "System.String",
            Self::Other("char", _) => "System.Char",
            Self::Null | Self::Other(..) => "System.Object",
            Self::Time(_) | Self::Guid(_) => self.type_name(),
        }
    }

    /// The text of the value, as .NET's `ToString` writes it, except that a time is its
    /// milliseconds since 1970 and a large or small `double` has no exponent.
    pub(crate) fn text(&self) -> String {
        match self {
            Self::Null => String::new(),
            Self::Bool(true) => "True".to_owned(),
            Self::Bool(false) => "False".to_owned(),
            Self::Integer(number, _) => number.to_string(),
            Self::Float(number, "float") => single(*number).to_string(),
            Self::Float(number, _) | Self::Decimal(number) => number.to_string(),
            Self::Text(text) => text.clone(),
            Self::Time(millis) => millis.to_string(),
            Self::Guid(bytes) => guid_text(bytes),
            Self::Other(_, SimpleValue::Char(letter)) => letter.to_string(),
            Self::Other(name, _) => (*name).to_owned(),
        }
    }
}

/// The `float` nearest to `number`.
#[expect(
    clippy::cast_possible_truncation,
    reason = "a float rounds as .NET's does"
)]
const fn single(number: f64) -> f32 {
    number as f32
}

/// The lowercase text of a GUID whose bytes are in network order.
pub(crate) fn guid_text(bytes: &[u8; 16]) -> String {
    Guid::from_u128(u128::from_be_bytes(*bytes)).to_string()
}

/// An application property of a message: its name, its value, and the value as the client encoded
/// it, which a copy keeps while no action changes it.
#[derive(Clone, Debug)]
pub(crate) struct Property {
    pub(crate) name: String,
    pub(crate) value: Value,
    pub(crate) original: Option<SimpleValue>,
}

/// What a filter reads of a message, and an action changes: the application properties, in order,
/// and the system properties by name.
#[derive(Clone, Debug, Default)]
pub(crate) struct Facts {
    pub(crate) user: Vec<Property>,
    pub(crate) system: BTreeMap<&'static str, Value>,
}

impl Facts {
    fn user(&self, name: &str) -> Option<&Property> {
        self.user
            .iter()
            .find(|property| property.name.eq_ignore_ascii_case(name))
    }

    fn read(&self, property: &Prop) -> Option<Value> {
        match property {
            Prop::User(name) => self.user(name).map(|property| property.value.clone()),
            Prop::Sys(name) => Some(self.system.get(name).cloned().unwrap_or(Value::Null)),
        }
    }
}

/// Why a filter or an action failed on a message, as .NET describes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Failure(pub(crate) String);

/// A property that an expression names.
#[derive(Clone, Debug, PartialEq)]
enum Prop {
    User(String),
    Sys(&'static str),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Arith {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
}

impl Arith {
    const fn symbol(self) -> &'static str {
        match self {
            Self::Add => "+",
            Self::Sub => "-",
            Self::Mul => "*",
            Self::Div => "/",
            Self::Rem => "%",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cmp {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

impl Cmp {
    const fn symbol(self) -> &'static str {
        match self {
            Self::Eq => "==",
            Self::Ne => "!=",
            Self::Lt => "<",
            Self::Le => "<=",
            Self::Gt => ">",
            Self::Ge => ">=",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Expr {
    Literal(Value),
    Property(Prop),
    NewId,
    Negate(Box<Expr>),
    Binary(Arith, Box<Expr>, Box<Expr>),
}

#[derive(Clone, Debug, PartialEq)]
enum Pred {
    Compare(Cmp, Expr, Expr),
    Like {
        value: Expr,
        pattern: Vec<char>,
        escape: Option<char>,
        negated: bool,
    },
    In {
        value: Expr,
        items: Vec<Expr>,
        negated: bool,
    },
    IsNull {
        value: Expr,
        negated: bool,
    },
    Exists(Prop),
    Not(Box<Pred>),
    And(Box<Pred>, Box<Pred>),
    Or(Box<Pred>, Box<Pred>),
}

#[derive(Clone, Debug, PartialEq)]
enum Statement {
    Set(Prop, Expr),
    Remove(Prop),
}

/// A parsed SQL filter.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Filter(Pred);

/// A parsed SQL action.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Action(Vec<Statement>);

/// Three-valued logic: a comparison with a missing property is unknown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Truth {
    True,
    False,
    Unknown,
}

impl Truth {
    const fn of(value: bool) -> Self {
        if value { Self::True } else { Self::False }
    }

    const fn not(self) -> Self {
        match self {
            Self::True => Self::False,
            Self::False => Self::True,
            Self::Unknown => Self::Unknown,
        }
    }
}

impl Filter {
    /// Parses `text`, or returns the message Azure refuses it with.
    pub(crate) fn parse(text: &str) -> Result<Self, String> {
        let mut parser = Parser::new(text, Mode::Filter)?;
        let predicate = parser.or()?;
        parser.end()?;
        Ok(Self(predicate))
    }

    /// Whether the filter selects the message that `facts` describes. A comparison with a missing
    /// property doesn't select it.
    pub(crate) fn matches(
        &self,
        facts: &Facts,
        newid: &mut dyn FnMut() -> [u8; 16],
    ) -> Result<bool, Failure> {
        let mut evaluation = Evaluation { facts, newid };
        Ok(evaluation.truth(&self.0)? == Truth::True)
    }
}

impl Action {
    /// Parses `text`, or returns the message Azure refuses it with.
    pub(crate) fn parse(text: &str) -> Result<Self, String> {
        let length = text.chars().count();
        if length > LONGEST_ACTION {
            return Err(format!(
                "The length of the filter action statement is {length}, which exceeds the maximum length of {LONGEST_ACTION}."
            ));
        }
        let mut parser = Parser::new(text, Mode::Action)?;
        let statements = parser.statements()?;
        if statements.len() > MOST_STATEMENTS {
            return Err(format!(
                "There are {} statements defined in the filter action, which exceeds the allowed maximum of {MOST_STATEMENTS}.",
                statements.len()
            ));
        }
        Ok(Self(statements))
    }

    /// Applies each statement to `facts` in order. Setting an existing property keeps its type,
    /// and setting `sys.MessageId` changes nothing.
    pub(crate) fn apply(
        &self,
        facts: &mut Facts,
        newid: &mut dyn FnMut() -> [u8; 16],
    ) -> Result<(), Failure> {
        for statement in &self.0 {
            match statement {
                Statement::Set(property, expression) => {
                    let value = Evaluation {
                        facts: &*facts,
                        newid: &mut *newid,
                    }
                    .value(expression)?
                    .unwrap_or(Value::Null);
                    set(facts, property, value)?;
                }
                Statement::Remove(Prop::User(name)) => {
                    facts
                        .user
                        .retain(|property| !property.name.eq_ignore_ascii_case(name));
                }
                Statement::Remove(Prop::Sys(name)) => {
                    if *name != "MessageId" {
                        facts.system.insert(name, Value::Null);
                    }
                }
            }
        }
        Ok(())
    }
}

fn set(facts: &mut Facts, property: &Prop, value: Value) -> Result<(), Failure> {
    match property {
        Prop::Sys("MessageId") => {}
        Prop::Sys("TimeToLive") => {
            time_to_live(&value)?;
            facts.system.insert("TimeToLive", value);
        }
        Prop::Sys(name) => {
            let value = match value {
                Value::Null => Value::Null,
                Value::Text(text) => Value::Text(text),
                other => Value::Text(other.text()),
            };
            facts.system.insert(name, value);
        }
        Prop::User(name) => {
            if let Some(existing) = facts
                .user
                .iter_mut()
                .find(|existing| existing.name.eq_ignore_ascii_case(name))
            {
                existing.value = keep_type(&existing.value, value)?;
                existing.original = None;
            } else {
                facts.user.push(Property {
                    name: name.clone(),
                    value,
                    original: None,
                });
            }
        }
    }
    Ok(())
}

/// The most days that a .NET `TimeSpan` holds.
const LONGEST_DAYS: u64 = 10_675_199;

const OUT_OF_RANGE: &str = "The TimeSpan could not be parsed because at least one of the numeric components is out of range or contains too many digits.";

/// The time to live that `value` sets, or why Azure fails the action that sets it.
pub(crate) fn time_to_live(value: &Value) -> Result<Duration, Failure> {
    let text = match value {
        Value::Text(text) => text.trim(),
        Value::Null => {
            return Err(Failure(
                "Object reference not set to an instance of an object.".to_owned(),
            ));
        }
        other => {
            return Err(Failure(format!(
                "Invalid cast from '{}' to 'System.TimeSpan'.",
                other.dotnet_type()
            )));
        }
    };
    let (sign, digits) = text
        .strip_prefix('-')
        .map_or(("", text), |digits| ("-", digits));
    let life = parse_time_span(digits)?;
    if life.is_zero() || !sign.is_empty() {
        let sign = if life.is_zero() { "" } else { sign };
        let given = format!("{sign}{}", time_span_text(life));
        return Err(Failure(format!(
            "Argument TimeToLIve must be a positive timeout value. The provided value was {given}. Parameter name: TimeToLIve Actual value was {given}."
        )));
    }
    Ok(life)
}

/// The duration that `text` writes as a .NET `TimeSpan` without a sign: days, `[d.]hh:mm`,
/// `[d.]hh:mm:ss[.fffffff]` or `d:hh:mm:ss[.fffffff]`.
fn parse_time_span(text: &str) -> Result<Duration, Failure> {
    let number = |part: &str, most: u64| -> Result<u64, Failure> {
        if part.is_empty() || !part.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(Failure(
                "String was not recognized as a valid TimeSpan.".to_owned(),
            ));
        }
        part.parse()
            .ok()
            .filter(|number| *number <= most)
            .ok_or_else(|| Failure(OUT_OF_RANGE.to_owned()))
    };
    let parts: Vec<&str> = text.split(':').collect();
    let (days, hours, minutes, last) = match parts[..] {
        [days] => (days, "0", "0", "0"),
        [first, minutes] => {
            let (days, hours) = first.split_once('.').unwrap_or(("0", first));
            (days, hours, minutes, "0")
        }
        [first, minutes, last] => {
            let (days, hours) = first.split_once('.').unwrap_or(("0", first));
            (days, hours, minutes, last)
        }
        [days, hours, minutes, last] => (days, hours, minutes, last),
        // More parts than a time has fail as text that isn't a number does.
        _ => ("", "", "", ""),
    };
    let (seconds, fraction) = last.split_once('.').unwrap_or((last, "0"));
    let (days, hours) = (number(days, LONGEST_DAYS)?, number(hours, 23)?);
    let (minutes, seconds) = (number(minutes, 59)?, number(seconds, 59)?);
    number(fraction, 9_999_999)?;
    let ticks = number(&format!("{fraction:0<7}"), 9_999_999)?;
    let whole = days * 86_400 + hours * 3600 + minutes * 60 + seconds;
    Ok(Duration::from_secs(whole) + Duration::from_nanos(ticks * 100))
}

/// The text of `life`, as .NET writes a `TimeSpan`.
fn time_span_text(life: Duration) -> String {
    let whole = life.as_secs();
    let (days, seconds) = (whole / 86_400, whole % 86_400);
    let days = if days > 0 {
        format!("{days}.")
    } else {
        String::new()
    };
    let (hours, minutes, seconds) = (seconds / 3600, seconds % 3600 / 60, seconds % 60);
    let ticks = life.subsec_nanos() / 100;
    let fraction = if ticks > 0 {
        format!(".{ticks:07}")
    } else {
        String::new()
    };
    format!("{days}{hours:02}:{minutes:02}:{seconds:02}{fraction}")
}

/// The result of an operation in the integer type `name`, which .NET computes checked.
fn checked(result: Option<i128>, name: &'static str) -> Result<Value, Failure> {
    match result {
        Some(number) if holds(name, number) => Ok(Value::Integer(number, name)),
        _ => Err(Failure(OVERFLOW.to_owned())),
    }
}

/// A number, as an operation reads it.
#[derive(Clone, Copy)]
enum Number {
    Integer(i128, &'static str),
    Float(f64, &'static str),
    Decimal(f64),
}

fn number(value: &Value) -> Option<Number> {
    match value {
        Value::Integer(number, name) => Some(Number::Integer(*number, name)),
        Value::Float(number, name) => Some(Number::Float(*number, name)),
        Value::Decimal(number) => Some(Number::Decimal(*number)),
        // In an operation, .NET reads a char as the number of its character.
        Value::Other(name, SimpleValue::Char(letter)) => {
            Some(Number::Integer(i128::from(u32::from(*letter)), name))
        }
        _ => None,
    }
}

#[expect(
    clippy::cast_precision_loss,
    reason = "a double holds the nearest value"
)]
const fn float(number: Number) -> f64 {
    match number {
        Number::Integer(value, _) => value as f64,
        Number::Float(value, _) | Number::Decimal(value) => value,
    }
}

/// The type in which .NET computes with two integers of the types `a` and `b`, or `None` when it
/// has none, because one is a `ulong` and the other can be negative.
fn common(a: &str, b: &str) -> Option<&'static str> {
    let signed = |name| matches!(name, "sbyte" | "short" | "int" | "long");
    let either = |name| a == name || b == name;
    if either("ulong") {
        (!signed(a) && !signed(b)).then_some("ulong")
    } else if either("long") || (either("uint") && (signed(a) || signed(b))) {
        Some("long")
    } else if either("uint") {
        Some("uint")
    } else {
        Some("int")
    }
}

/// The most bytes of text that an expression makes, the size of the largest message. Without a
/// limit, an action that repeats `SET a=a+a` would double the text with each statement.
const LONGEST_TEXT: usize = 256 * 1024;

const DIVIDE_BY_ZERO: &str = "Attempted to divide by zero.";
const OVERFLOW: &str = "Arithmetic operation resulted in an overflow.";

struct Evaluation<'a, 'b> {
    facts: &'a Facts,
    newid: &'b mut dyn FnMut() -> [u8; 16],
}

impl Evaluation<'_, '_> {
    /// The value of `expression`, or `None` when it reads a missing property.
    fn value(&mut self, expression: &Expr) -> Result<Option<Value>, Failure> {
        Ok(match expression {
            Expr::Literal(value) => Some(value.clone()),
            Expr::Property(property) => self.facts.read(property),
            Expr::NewId => Some(Value::Guid((self.newid)())),
            Expr::Negate(inner) => match self.value(inner)? {
                None => None,
                Some(value) => Some(negate(&value)?),
            },
            Expr::Binary(operation, left, right) => {
                let left = self.value(left)?;
                let right = self.value(right)?;
                match (left, right) {
                    (Some(left), Some(right)) => Some(arithmetic(*operation, &left, &right)?),
                    _ => None,
                }
            }
        })
    }

    fn truth(&mut self, predicate: &Pred) -> Result<Truth, Failure> {
        Ok(match predicate {
            Pred::Compare(operation, left, right) => {
                let left = self.value(left)?;
                let right = self.value(right)?;
                match (left, right) {
                    (Some(left), Some(right)) => compare(*operation, &left, &right)?,
                    _ => Truth::Unknown,
                }
            }
            Pred::Like {
                value,
                pattern,
                escape,
                negated,
            } => {
                let truth = match self.value(value)? {
                    None => Truth::Unknown,
                    Some(Value::Null) => Truth::False,
                    Some(value) => {
                        let text: Vec<char> = value.text().chars().collect();
                        Truth::of(like(&text, pattern, *escape))
                    }
                };
                if *negated { truth.not() } else { truth }
            }
            Pred::In {
                value,
                items,
                negated,
            } => {
                let truth = match self.value(value)? {
                    None => Truth::Unknown,
                    Some(value) => {
                        let mut truth = Truth::False;
                        for item in items {
                            match self.value(item)? {
                                None => truth = Truth::Unknown,
                                Some(item) => match compare(Cmp::Eq, &value, &item)? {
                                    Truth::True => {
                                        truth = Truth::True;
                                        break;
                                    }
                                    Truth::Unknown => truth = Truth::Unknown,
                                    Truth::False => {}
                                },
                            }
                        }
                        truth
                    }
                };
                if *negated { truth.not() } else { truth }
            }
            Pred::IsNull { value, negated } => {
                let null = matches!(self.value(value)?, None | Some(Value::Null));
                Truth::of(null != *negated)
            }
            Pred::Exists(property) => Truth::of(self.facts.read(property).is_some()),
            Pred::Not(inner) => self.truth(inner)?.not(),
            Pred::And(left, right) => match self.truth(left)? {
                Truth::False => Truth::False,
                left => match (left, self.truth(right)?) {
                    (_, Truth::False) => Truth::False,
                    (Truth::True, Truth::True) => Truth::True,
                    _ => Truth::Unknown,
                },
            },
            Pred::Or(left, right) => match self.truth(left)? {
                Truth::True => Truth::True,
                left => match (left, self.truth(right)?) {
                    (_, Truth::True) => Truth::True,
                    (Truth::False, Truth::False) => Truth::False,
                    _ => Truth::Unknown,
                },
            },
        })
    }
}

fn operand_error(symbol: &str, left: &Value, right: &Value) -> Failure {
    Failure(format!(
        "Operator '{symbol}' cannot be applied to operands of type '{}' and '{}'",
        left.type_name(),
        right.type_name()
    ))
}

fn negate(value: &Value) -> Result<Value, Failure> {
    match number(value) {
        Some(Number::Integer(number, name)) if name != "ulong" => {
            let name = if matches!(name, "long" | "uint") {
                "long"
            } else {
                "int"
            };
            checked(Some(-number), name)
        }
        Some(Number::Float(number, name)) => Ok(Value::Float(-number, name)),
        Some(Number::Decimal(number)) => Ok(Value::Decimal(-number)),
        None if *value == Value::Null => Ok(Value::Null),
        _ => Err(Failure(format!(
            "Operator '-' cannot be applied to operand of type '{}'",
            value.type_name()
        ))),
    }
}

fn arithmetic(operation: Arith, left: &Value, right: &Value) -> Result<Value, Failure> {
    if operation == Arith::Add
        && (matches!(left, Value::Text(_)) || matches!(right, Value::Text(_)))
    {
        let text = format!("{}{}", left.text(), right.text());
        if text.len() > LONGEST_TEXT {
            return Err(Failure(format!(
                "The expression makes a text of {} bytes, which exceeds the maximum of {LONGEST_TEXT}.",
                text.len()
            )));
        }
        return Ok(Value::Text(text));
    }
    let (Some(a), Some(b)) = (number(left), number(right)) else {
        let null_with_number = (*left == Value::Null || number(left).is_some())
            && (*right == Value::Null || number(right).is_some());
        if null_with_number {
            return Ok(Value::Null);
        }
        return Err(operand_error(operation.symbol(), left, right));
    };
    match (a, b) {
        (Number::Decimal(_), Number::Float(..)) | (Number::Float(..), Number::Decimal(_)) => {
            Err(operand_error(operation.symbol(), left, right))
        }
        (Number::Integer(x, name_x), Number::Integer(y, name_y)) => {
            let Some(name) = common(name_x, name_y) else {
                return Err(operand_error(operation.symbol(), left, right));
            };
            let result = match operation {
                Arith::Add => x.checked_add(y),
                Arith::Sub => x.checked_sub(y),
                Arith::Mul => x.checked_mul(y),
                Arith::Div | Arith::Rem if y == 0 => {
                    return Err(Failure(DIVIDE_BY_ZERO.to_owned()));
                }
                Arith::Div => x.checked_div(y),
                // .NET divides for the remainder too, and the lowest number has no positive
                // counterpart.
                Arith::Rem if y == -1 && !holds(name, -x) => None,
                Arith::Rem => x.checked_rem(y),
            };
            checked(result, name)
        }
        (Number::Decimal(_), _) | (_, Number::Decimal(_)) => {
            let (x, y) = (float(a), float(b));
            if matches!(operation, Arith::Div | Arith::Rem) && y == 0.0 {
                return Err(Failure(DIVIDE_BY_ZERO.to_owned()));
            }
            Ok(Value::Decimal(apply(operation, x, y)))
        }
        _ => {
            let (x, y, name) = floats(a, b);
            let result = apply(operation, x, y);
            Ok(Value::Float(
                if name == "float" {
                    f64::from(single(result))
                } else {
                    result
                },
                name,
            ))
        }
    }
}

/// Two numbers in the type in which .NET computes with them when one is a `float` or a `double`,
/// and that type's name. An integer becomes a `float` beside a `float`.
fn floats(a: Number, b: Number) -> (f64, f64, &'static str) {
    let (x, y) = (float(a), float(b));
    let wide = |number| matches!(number, Number::Float(_, name) if name != "float");
    if wide(a) || wide(b) {
        (x, y, "double")
    } else {
        (f64::from(single(x)), f64::from(single(y)), "float")
    }
}

fn apply(operation: Arith, x: f64, y: f64) -> f64 {
    match operation {
        Arith::Add => x + y,
        Arith::Sub => x - y,
        Arith::Mul => x * y,
        Arith::Div => x / y,
        Arith::Rem => x % y,
    }
}

fn ordered(operation: Cmp, ordering: Option<std::cmp::Ordering>) -> Truth {
    use std::cmp::Ordering::{Equal, Greater, Less};
    Truth::of(match (operation, ordering) {
        (_, None) => operation == Cmp::Ne,
        (Cmp::Eq, Some(order)) => order == Equal,
        (Cmp::Ne, Some(order)) => order != Equal,
        (Cmp::Lt, Some(order)) => order == Less,
        (Cmp::Le, Some(order)) => order != Greater,
        (Cmp::Gt, Some(order)) => order == Greater,
        (Cmp::Ge, Some(order)) => order != Less,
    })
}

fn compare(operation: Cmp, left: &Value, right: &Value) -> Result<Truth, Failure> {
    let equality = matches!(operation, Cmp::Eq | Cmp::Ne);
    let refuse = || Err(operand_error(operation.symbol(), left, right));
    match (left, right) {
        (Value::Null, Value::Null) => Ok(Truth::of(operation == Cmp::Eq)),
        (Value::Null, other) | (other, Value::Null) => {
            if equality {
                Ok(Truth::of(operation == Cmp::Ne))
            } else if number(other).is_some() {
                Ok(Truth::False)
            } else {
                refuse()
            }
        }
        (Value::Text(a), Value::Text(b)) if equality => Ok(ordered(operation, Some(a.cmp(b)))),
        (Value::Bool(a), Value::Bool(b)) if equality => Ok(ordered(operation, Some(a.cmp(b)))),
        (Value::Time(a), Value::Time(b)) => Ok(ordered(operation, Some(a.cmp(b)))),
        (Value::Guid(a), Value::Guid(b)) if equality => Ok(ordered(operation, Some(a.cmp(b)))),
        (Value::Guid(guid), Value::Text(text)) | (Value::Text(text), Value::Guid(guid))
            if equality =>
        {
            let same = guid_text(guid).eq_ignore_ascii_case(text.trim());
            Ok(Truth::of(same == (operation == Cmp::Eq)))
        }
        (Value::Other(a, left), Value::Other(b, right)) if equality && a == b => {
            Ok(Truth::of((left == right) == (operation == Cmp::Eq)))
        }
        _ => match (number(left), number(right)) {
            (Some(Number::Decimal(_)), Some(Number::Float(..)))
            | (Some(Number::Float(..)), Some(Number::Decimal(_))) => refuse(),
            (Some(Number::Integer(a, name_a)), Some(Number::Integer(b, name_b))) => {
                if common(name_a, name_b).is_none() {
                    return refuse();
                }
                Ok(ordered(operation, Some(a.cmp(&b))))
            }
            (Some(a @ Number::Decimal(_)), Some(b)) | (Some(a), Some(b @ Number::Decimal(_))) => {
                Ok(ordered(operation, float(a).partial_cmp(&float(b))))
            }
            (Some(a), Some(b)) => {
                let (a, b, _) = floats(a, b);
                Ok(ordered(operation, a.partial_cmp(&b)))
            }
            _ => refuse(),
        },
    }
}

/// One step of a `LIKE` pattern.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Step {
    /// `%`, any text.
    Any,
    /// `_`, one character.
    One,
    /// The character itself.
    Exact(char),
}

/// The steps of a `LIKE` pattern, where the escape character makes the next one literal. An
/// escape character at the end stands for nothing.
fn steps(pattern: &[char], escape: Option<char>) -> Vec<Step> {
    let mut steps = Vec::with_capacity(pattern.len());
    let mut characters = pattern.iter().copied();
    while let Some(c) = characters.next() {
        if Some(c) == escape {
            steps.extend(characters.next().map(Step::Exact));
        } else {
            steps.push(match c {
                '%' => Step::Any,
                '_' => Step::One,
                c => Step::Exact(c),
            });
        }
    }
    steps
}

/// Whether `text` matches the `LIKE` pattern. When a step fails, only the last `%` takes one more
/// character, so the work is at most the product of the two lengths.
fn like(text: &[char], pattern: &[char], escape: Option<char>) -> bool {
    let steps = steps(pattern, escape);
    let (mut at, mut step) = (0, 0);
    let mut retry = None;
    while at < text.len() {
        let matched = match steps.get(step) {
            Some(Step::Any) => {
                step += 1;
                retry = Some((at, step));
                continue;
            }
            Some(Step::One) => true,
            Some(Step::Exact(c)) => *c == text[at],
            None => false,
        };
        if matched {
            at += 1;
            step += 1;
        } else if let Some((taken, after)) = retry {
            at = taken + 1;
            step = after;
            retry = Some((at, step));
        } else {
            return false;
        }
    }
    steps[step..].iter().all(|step| *step == Step::Any)
}

/// Which language a text is in: the filter language reads `,` in an `IN` list, and the action
/// language separates statements with `;`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Filter,
    Action,
}

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Ident { scope: Option<String>, name: String },
    Delimited(String),
    Str(String),
    Int(i64),
    Real(f64),
    Param(String),
    Sym(&'static str),
    Kw(&'static str),
    Eof,
}

#[derive(Clone, Debug)]
struct Token {
    tok: Tok,
    line: usize,
    column: usize,
    text: String,
}

impl Token {
    /// The name that a syntax error gives for the token.
    fn name(&self) -> String {
        match &self.tok {
            Tok::Ident { .. } => "IDENTIFIER".to_owned(),
            Tok::Delimited(_) => "DELIMITED_IDENTIFIER".to_owned(),
            Tok::Str(_) => "STRING_LITERAL".to_owned(),
            Tok::Int(_) => "INTEGER_LITERAL".to_owned(),
            Tok::Real(_) => "DECIMAL_LITERAL".to_owned(),
            Tok::Param(_) => "PARAMETER".to_owned(),
            Tok::Kw(word) => (*word).to_owned(),
            Tok::Eof => "EOF".to_owned(),
            Tok::Sym(symbol) => match *symbol {
                "=" => "EQ".to_owned(),
                "<>" | "!=" => "NEQ".to_owned(),
                "<" => "LT".to_owned(),
                "<=" => "LTE".to_owned(),
                ">" => "GT".to_owned(),
                ">=" => "GTE".to_owned(),
                other => format!("'{other}'"),
            },
        }
    }
}

/// The message of an error that Azure reports at a token of the text.
fn located(line: usize, column: usize, text: &str, details: &str) -> String {
    format!(
        "There was an error parsing the SQL expression. [Token line={line}, column={column}, Token in error= {text}, Additional details= {details}]"
    )
}

/// The name, scoped name or keyword that starts at `at`, on `line` at `column`.
fn lex_word(chars: &[char], at: &mut usize, line: usize, column: usize) -> Result<Tok, String> {
    let start = *at;
    let word = |at: &mut usize| {
        let from = *at;
        while *at < chars.len() && (chars[*at].is_ascii_alphanumeric() || chars[*at] == '_') {
            *at += 1;
        }
        chars[from..*at].iter().collect::<String>()
    };
    let first = word(at);
    let qualified = *at + 1 < chars.len()
        && chars[*at] == '.'
        && (chars[*at + 1].is_ascii_alphabetic() || chars[*at + 1] == '_');
    if qualified {
        let scope_column = column + (*at - start) + 1;
        *at += 1;
        let name = word(at);
        if !["sys", "user"]
            .iter()
            .any(|scope| scope.eq_ignore_ascii_case(&first))
        {
            return Err(located(
                line,
                scope_column,
                &name,
                &format!("The specified scope ({first}) is not supported."),
            ));
        }
        Ok(Tok::Ident {
            scope: Some(first.to_ascii_lowercase()),
            name,
        })
    } else if let Some(word) = KEYWORDS
        .iter()
        .find(|keyword| keyword.eq_ignore_ascii_case(&first))
    {
        Ok(Tok::Kw(word))
    } else if let Some(word) = RESERVED
        .iter()
        .find(|reserved| reserved.eq_ignore_ascii_case(&first))
    {
        Err(located(
            line,
            column,
            &first,
            &format!(
                "'{word}' is a reserved keyword. Use a delimited identifier if you intended to use a reserved keyword as a property name."
            ),
        ))
    } else {
        Ok(Tok::Ident {
            scope: None,
            name: first,
        })
    }
}

/// The number that starts at `at`, on `line` at `column`.
fn lex_number(chars: &[char], at: &mut usize, line: usize, column: usize) -> Result<Tok, String> {
    let start = *at;
    let mut real = false;
    while *at < chars.len() && chars[*at].is_ascii_digit() {
        *at += 1;
    }
    if *at < chars.len() && chars[*at] == '.' {
        real = true;
        *at += 1;
        while *at < chars.len() && chars[*at].is_ascii_digit() {
            *at += 1;
        }
    }
    if *at < chars.len() && (chars[*at] == 'e' || chars[*at] == 'E') {
        let mut next = *at + 1;
        if next < chars.len() && (chars[next] == '+' || chars[next] == '-') {
            next += 1;
        }
        if next < chars.len() && chars[next].is_ascii_digit() {
            real = true;
            *at = next;
            while *at < chars.len() && chars[*at].is_ascii_digit() {
                *at += 1;
            }
        }
    }
    let text: String = chars[start..*at].iter().collect();
    if real {
        match text.parse::<f64>() {
            Ok(value) if value.is_finite() => Ok(Tok::Real(value)),
            _ => Err(located(
                line,
                column,
                &text,
                "Value was either too large or too small for a Double.",
            )),
        }
    } else {
        match text.parse::<i64>() {
            Ok(value) => Ok(Tok::Int(value)),
            Err(_) => Err(located(
                line,
                column,
                &text,
                "Value was either too large or too small for an Int64.",
            )),
        }
    }
}

/// The string or delimited name that `open` starts at `at`. A line break in it moves `line` and
/// `column`. The error of one that doesn't end is what `eof_error` makes of its details.
fn lex_quoted(
    chars: &[char],
    at: &mut usize,
    (line, column): (&mut usize, &mut usize),
    eof_error: impl Fn(&str) -> String,
) -> Result<Tok, String> {
    let c = chars[*at];
    let close = if c == '[' { ']' } else { c };
    *at += 1;
    let mut text = String::new();
    loop {
        match chars.get(*at) {
            None => {
                return Err(eof_error(&format!(
                    "The string ({text}) was not terminated properly."
                )));
            }
            Some(&next) if next == close => {
                if close != ']' && chars.get(*at + 1) == Some(&close) {
                    text.push(close);
                    *at += 2;
                } else {
                    *at += 1;
                    break;
                }
            }
            Some(&next) => {
                if next == '\n' {
                    *line += 1;
                    *column = 0;
                }
                text.push(next);
                *at += 1;
            }
        }
    }
    if c == '\'' {
        Ok(Tok::Str(text))
    } else {
        Ok(Tok::Delimited(text))
    }
}

/// The symbol of the `mode`'s language that starts at `at`, on `line` at `column`.
fn lex_symbol(
    chars: &[char],
    at: &mut usize,
    mode: Mode,
    line: usize,
    column: usize,
) -> Result<Tok, String> {
    let c = chars[*at];
    let two: String = chars[*at..chars.len().min(*at + 2)].iter().collect();
    let symbol = match two.as_str() {
        "<>" => Some("<>"),
        "!=" => Some("!="),
        "<=" => Some("<="),
        ">=" => Some(">="),
        _ => None,
    };
    if let Some(symbol) = symbol {
        *at += 2;
        Ok(Tok::Sym(symbol))
    } else {
        let symbol = match c {
            '(' => Some("("),
            ')' => Some(")"),
            '+' => Some("+"),
            '-' => Some("-"),
            '*' => Some("*"),
            '/' => Some("/"),
            '%' => Some("%"),
            '=' => Some("="),
            '<' => Some("<"),
            '>' => Some(">"),
            ',' if mode == Mode::Filter => Some(","),
            ';' if mode == Mode::Action => Some(";"),
            _ => None,
        };
        let Some(symbol) = symbol else {
            return Err(located(
                line,
                column,
                &c.to_string(),
                &format!("Unrecognized character. '{c}'"),
            ));
        };
        *at += 1;
        Ok(Tok::Sym(symbol))
    }
}

fn lex(source: &str, mode: Mode) -> Result<Vec<Token>, String> {
    let chars: Vec<char> = source.chars().collect();
    let mut tokens = Vec::new();
    let (mut at, mut line, mut column) = (0, 1, 0);
    let end_line = source.split('\n').count() + 1;
    let eof_error = |details: &str| located(end_line, 0, "", details);
    while at < chars.len() {
        let c = chars[at];
        if c == '\n' {
            at += 1;
            line += 1;
            column = 0;
            continue;
        }
        if c.is_whitespace() {
            at += 1;
            column += 1;
            continue;
        }
        let start = at;
        let (start_line, start_column) = (line, column);
        let tok = if c.is_ascii_alphabetic() || c == '_' {
            lex_word(&chars, &mut at, line, column)?
        } else if c.is_ascii_digit()
            || (c == '.' && chars.get(at + 1).is_some_and(char::is_ascii_digit))
        {
            lex_number(&chars, &mut at, line, column)?
        } else if c == '\'' || c == '"' || c == '[' {
            lex_quoted(&chars, &mut at, (&mut line, &mut column), eof_error)?
        } else if c == '@' {
            at += 1;
            while at < chars.len() && (chars[at].is_ascii_alphanumeric() || chars[at] == '_') {
                at += 1;
            }
            Tok::Param(chars[start..at].iter().collect())
        } else {
            lex_symbol(&chars, &mut at, mode, line, column)?
        };
        if line == start_line {
            column += at - start;
        }
        tokens.push(Token {
            tok,
            line: start_line,
            column: start_column,
            text: chars[start..at].iter().collect(),
        });
    }
    tokens.push(Token {
        tok: Tok::Eof,
        line: end_line,
        column: 0,
        text: String::new(),
    });
    Ok(tokens)
}

struct Parser {
    tokens: Vec<Token>,
    at: usize,
    mode: Mode,
    /// How many parentheses, signs and `NOT`s the parser is inside of.
    depth: usize,
}

impl Parser {
    fn new(text: &str, mode: Mode) -> Result<Self, String> {
        Ok(Self {
            tokens: lex(text, mode)?,
            at: 0,
            mode,
            depth: 0,
        })
    }

    /// Reads what `read` does, one level deeper.
    fn deeper<T>(
        &mut self,
        read: impl FnOnce(&mut Self) -> Result<T, String>,
    ) -> Result<T, String> {
        if self.depth == DEEPEST {
            return Err(TOO_COMPLEX.to_owned());
        }
        self.depth += 1;
        let found = read(self);
        self.depth -= 1;
        found
    }

    fn peek(&self) -> &Token {
        &self.tokens[self.at.min(self.tokens.len() - 1)]
    }

    fn advance(&mut self) -> Token {
        let token = self.peek().clone();
        if self.at < self.tokens.len() - 1 {
            self.at += 1;
        }
        token
    }

    fn is_sym(&self, symbol: &str) -> bool {
        matches!(&self.peek().tok, Tok::Sym(found) if *found == symbol)
    }

    fn is_kw(&self, word: &str) -> bool {
        matches!(self.peek().tok, Tok::Kw(found) if found == word)
    }

    /// The syntax error at the next token, with the tokens a parser would take there.
    fn unexpected(&self, expecting: &[&str]) -> String {
        let token = self.peek();
        let mut details = format!("syntax error, unexpected {}", token.name());
        if !expecting.is_empty() {
            details.push_str(", expecting ");
            details.push_str(&expecting.join(", or "));
        }
        located(token.line, token.column, &token.text, &details)
    }

    fn end(&self) -> Result<(), String> {
        if self.peek().tok == Tok::Eof {
            Ok(())
        } else {
            Err(self.unexpected(&[]))
        }
    }

    fn expect_sym(&mut self, symbol: &str, expecting: &[&str]) -> Result<(), String> {
        if self.is_sym(symbol) {
            self.advance();
            Ok(())
        } else {
            Err(self.unexpected(expecting))
        }
    }

    fn or(&mut self) -> Result<Pred, String> {
        let mut left = self.and()?;
        while self.is_kw("OR") {
            self.advance();
            let right = self.and()?;
            left = Pred::Or(Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn and(&mut self) -> Result<Pred, String> {
        let mut left = self.not()?;
        while self.is_kw("AND") {
            self.advance();
            let right = self.not()?;
            left = Pred::And(Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn not(&mut self) -> Result<Pred, String> {
        if self.is_kw("NOT") {
            self.advance();
            return Ok(Pred::Not(Box::new(self.deeper(Self::not)?)));
        }
        self.primary()
    }

    /// Whether the next token continues an expression after a closing parenthesis, which makes
    /// the parenthesis an arithmetic one.
    fn continues_expression(&self) -> bool {
        match &self.peek().tok {
            Tok::Sym(symbol) => !matches!(*symbol, ")" | "," | ";"),
            Tok::Kw(word) => matches!(*word, "LIKE" | "IN" | "IS" | "NOT"),
            _ => false,
        }
    }

    fn primary(&mut self) -> Result<Pred, String> {
        if self.is_sym("(") {
            let start = self.at;
            self.advance();
            let grouped = match self.deeper(Self::or) {
                Ok(predicate) if self.is_sym(")") => {
                    self.advance();
                    if self.continues_expression() {
                        None
                    } else {
                        return Ok(predicate);
                    }
                }
                Ok(_) => Some(self.unexpected(&["')'", "AND", "OR"])),
                Err(problem) => Some(problem),
            };
            self.at = start;
            return match (self.predicate(), grouped) {
                (Ok(predicate), _) => Ok(predicate),
                (Err(problem), None) | (Err(_), Some(problem)) => Err(problem),
            };
        }
        if self.is_kw("EXISTS") {
            self.advance();
            self.expect_sym("(", &["'('"])?;
            let property = self.property_reference()?;
            self.expect_sym(")", &[])?;
            return Ok(Pred::Exists(property));
        }
        self.predicate()
    }

    fn property_reference(&mut self) -> Result<Prop, String> {
        match self.expression()? {
            Expr::Property(property) => Ok(property),
            _ => Err(self.unexpected(&[])),
        }
    }

    fn predicate(&mut self) -> Result<Pred, String> {
        let value = self.expression()?;
        let comparison = match &self.peek().tok {
            Tok::Sym("=") => Some(Cmp::Eq),
            Tok::Sym("<>" | "!=") => Some(Cmp::Ne),
            Tok::Sym("<") => Some(Cmp::Lt),
            Tok::Sym("<=") => Some(Cmp::Le),
            Tok::Sym(">") => Some(Cmp::Gt),
            Tok::Sym(">=") => Some(Cmp::Ge),
            _ => None,
        };
        if let Some(comparison) = comparison {
            self.advance();
            let right = self.expression()?;
            return Ok(Pred::Compare(comparison, value, right));
        }
        if self.is_kw("IS") {
            self.advance();
            let negated = self.is_kw("NOT");
            if negated {
                self.advance();
            }
            if !self.is_kw("NULL") {
                return Err(self.unexpected(&[]));
            }
            self.advance();
            return Ok(Pred::IsNull { value, negated });
        }
        let negated = self.is_kw("NOT");
        if negated {
            self.advance();
        }
        if self.is_kw("LIKE") {
            self.advance();
            return self.like(value, negated);
        }
        if self.is_kw("IN") {
            self.advance();
            self.expect_sym("(", &[])?;
            let mut items = vec![self.expression()?];
            while self.is_sym(",") {
                self.advance();
                items.push(self.expression()?);
            }
            self.expect_sym(")", &[])?;
            return Ok(Pred::In {
                value,
                items,
                negated,
            });
        }
        Err(self.unexpected(&[]))
    }

    fn like(&mut self, value: Expr, negated: bool) -> Result<Pred, String> {
        let pattern = match &self.peek().tok {
            Tok::Str(text) => text.chars().collect(),
            Tok::Int(_) => return Err(like_type("System.Int64")),
            Tok::Real(_) => return Err(like_type("System.Double")),
            Tok::Kw("TRUE" | "FALSE") => return Err(like_type("System.Boolean")),
            _ => return Err(self.unexpected(&[])),
        };
        self.advance();
        let mut escape = None;
        if self.is_kw("ESCAPE") {
            self.advance();
            match &self.peek().tok {
                Tok::Str(text) => escape = text.chars().next(),
                _ => return Err(self.unexpected(&[])),
            }
            self.advance();
        }
        Ok(Pred::Like {
            value,
            pattern,
            escape,
            negated,
        })
    }

    fn expression(&mut self) -> Result<Expr, String> {
        let mut left = self.term()?;
        loop {
            let operation = match &self.peek().tok {
                Tok::Sym("+") => Arith::Add,
                Tok::Sym("-") => Arith::Sub,
                _ => return Ok(left),
            };
            self.advance();
            let right = self.term()?;
            left = Expr::Binary(operation, Box::new(left), Box::new(right));
        }
    }

    fn term(&mut self) -> Result<Expr, String> {
        let mut left = self.unary()?;
        loop {
            let operation = match &self.peek().tok {
                Tok::Sym("*") => Arith::Mul,
                Tok::Sym("/") => Arith::Div,
                Tok::Sym("%") => Arith::Rem,
                _ => return Ok(left),
            };
            self.advance();
            let right = self.unary()?;
            left = Expr::Binary(operation, Box::new(left), Box::new(right));
        }
    }

    fn unary(&mut self) -> Result<Expr, String> {
        match &self.peek().tok {
            Tok::Sym("-") => {
                self.advance();
                Ok(Expr::Negate(Box::new(self.deeper(Self::unary)?)))
            }
            Tok::Sym("+") => {
                self.advance();
                self.deeper(Self::unary)
            }
            _ => self.atom(),
        }
    }

    fn atom(&mut self) -> Result<Expr, String> {
        let token = self.peek().clone();
        let expression = match token.tok {
            Tok::Int(value) => Expr::Literal(Value::Integer(i128::from(value), "long")),
            Tok::Real(value) => Expr::Literal(Value::Float(value, "double")),
            Tok::Str(text) => Expr::Literal(Value::Text(text)),
            Tok::Kw("TRUE") => Expr::Literal(Value::Bool(true)),
            Tok::Kw("FALSE") => Expr::Literal(Value::Bool(false)),
            Tok::Kw("NULL") => Expr::Literal(Value::Null),
            Tok::Delimited(name) => Expr::Property(Prop::User(name)),
            Tok::Param(name) => {
                return Err(format!(
                    "A parameter ({name}) used in the expression specified in SqlExpression is missing from the Parameters property."
                ));
            }
            Tok::Ident { scope, name } => {
                self.advance();
                if scope.is_none() && self.is_sym("(") {
                    return self.function(&name);
                }
                return Ok(Expr::Property(self.qualified(
                    scope.as_deref(),
                    &name,
                    false,
                )?));
            }
            Tok::Sym("(") => {
                self.advance();
                let inner = self.deeper(Self::expression)?;
                self.expect_sym(")", &[])?;
                return Ok(inner);
            }
            _ => return Err(self.unexpected(&[])),
        };
        self.advance();
        Ok(expression)
    }

    /// The property that `name` names in `scope`, where `sys.` names a system property.
    fn qualified(&self, scope: Option<&str>, name: &str, write: bool) -> Result<Prop, String> {
        if scope != Some("sys") {
            return Ok(Prop::User(name.to_owned()));
        }
        let (known, refusal): (&[&'static str], _) = match (self.mode, write) {
            (Mode::Filter, _) | (Mode::Action, false) => (
                &GETTABLE,
                format!(
                    "The specified property {name} does not exist, or it is not a gettable property of the Microsoft.ServiceBus.Messaging.BrokeredMessage class. Parameter name: qualifiedPropertyName"
                ),
            ),
            (Mode::Action, true) => (
                &SETTABLE,
                format!(
                    "The specified property ({name}) does not exist or it is not a settable property of the Microsoft.ServiceBus.Messaging.BrokeredMessage class. Parameter name: property"
                ),
            ),
        };
        known
            .iter()
            .find(|known| known.eq_ignore_ascii_case(name))
            .map(|known| Prop::Sys(known))
            .ok_or(refusal)
    }

    fn function(&mut self, name: &str) -> Result<Expr, String> {
        self.advance();
        if name.eq_ignore_ascii_case("newid") {
            self.expect_sym(")", &[])?;
            return Ok(Expr::NewId);
        }
        if name.eq_ignore_ascii_case("property") || name.eq_ignore_ascii_case("p") {
            let argument = match &self.peek().tok {
                Tok::Str(text) | Tok::Delimited(text) => text.clone(),
                Tok::Ident { scope: None, name } => name.clone(),
                Tok::Ident {
                    scope: Some(scope),
                    name,
                } => format!("{scope}.{name}"),
                _ => return Err(self.unexpected(&[])),
            };
            self.advance();
            self.expect_sym(")", &[])?;
            let (scope, name) = match argument.split_once('.') {
                Some((scope, name))
                    if scope.eq_ignore_ascii_case("sys") || scope.eq_ignore_ascii_case("user") =>
                {
                    (Some(scope.to_ascii_lowercase()), name.to_owned())
                }
                _ => (None, argument),
            };
            return Ok(Expr::Property(self.qualified(
                scope.as_deref(),
                &name,
                false,
            )?));
        }
        Err(format!(
            "The specified function name ({name}) is unknown. Make sure the function name is correct."
        ))
    }

    fn statements(&mut self) -> Result<Vec<Statement>, String> {
        let mut statements = Vec::new();
        loop {
            let set = if self.is_kw("SET") {
                true
            } else if self.is_kw("REMOVE") {
                false
            } else {
                return Err(self.unexpected(&["SET", "REMOVE"]));
            };
            self.advance();
            let property = match self.peek().tok.clone() {
                Tok::Ident { scope, name } => self.qualified(scope.as_deref(), &name, true)?,
                Tok::Delimited(name) => Prop::User(name),
                _ => return Err(self.unexpected(&["IDENTIFIER", "DELIMITED_IDENTIFIER"])),
            };
            self.advance();
            if set {
                self.expect_sym("=", &["'='"])?;
                let value = self.expression()?;
                statements.push(Statement::Set(property, value));
            } else {
                statements.push(Statement::Remove(property));
            }
            if self.is_sym(";") {
                self.advance();
            }
            match &self.peek().tok {
                Tok::Eof => return Ok(statements),
                Tok::Kw("SET" | "REMOVE") => {}
                _ => return Err(self.unexpected(&[])),
            }
        }
    }
}

fn like_type(name: &str) -> String {
    format!(
        "Expression of type '{name}' cannot be used for parameter of type 'System.Object' of method 'System.Nullable`1[System.Boolean] LikeMethod(System.Object, System.Object, System.Object)'"
    )
}

#[cfg(test)]
mod tests;
