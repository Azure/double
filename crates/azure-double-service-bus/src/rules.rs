//! The rules of a subscription: each has a filter that selects messages, and may have an action
//! that changes the copy it selects. A new subscription has the rule `$Default`, whose filter is
//! true.
//!
//! Microsoft documents filters and actions in [Topic
//! filters](https://learn.microsoft.com/azure/service-bus-messaging/topic-filters). What a
//! subscription receives when several rules select a message, and what it gets when a filter or an
//! action fails, are what Azure answered to the released clients, as the service page describes.

use std::sync::Arc;
use std::time::{Duration, SystemTime};

use azure_double_amqp::serde_amqp::Value as Amqp;
use azure_double_amqp::serde_amqp::described::Described;
use azure_double_amqp::serde_amqp::descriptor::Descriptor;
use azure_double_amqp::types::messaging::{ApplicationProperties, MessageId, Properties};
use azure_double_amqp::types::primitives::{OrderedMap, SimpleValue, Symbol, Timestamp, Uuid};
use azure_double_amqp::{Message, timestamp};
use serde_json::{Map, Value as Json, json};

use crate::sql::{self, Facts, Failure, Property, Value};

/// The rule that a new subscription has.
pub(crate) const DEFAULT_RULE: &str = "$Default";
/// The application property that names the rule whose action made a copy.
const RULE_NAME: &str = "RuleName";
/// The compatibility level that Azure gives every SQL filter and action.
const COMPATIBILITY_LEVEL: i32 = 20;
/// The longest SQL filter that Azure takes.
const LONGEST_FILTER: usize = 1024;
/// The descriptor codes that `AmqpRuleManager.cs` of the released .NET client registers
/// ([Azure.Messaging.ServiceBus](https://github.com/Azure/azure-sdk-for-net/blob/4e4c19469fe598b9f28a73d065514106985e7560/sdk/servicebus/Azure.Messaging.ServiceBus/src/Amqp/AmqpRuleManager.cs#L49-L58)).
const RULE_DESCRIPTION: u64 = 0x0000_0137_0000_0004;
const SQL_FILTER: u64 = 0x0000_0013_7000_0006;
const TRUE_FILTER: u64 = 0x0000_0013_7000_0007;
const CORRELATION_FILTER: u64 = 0x0000_0013_7000_0009;
const EMPTY_ACTION: u64 = 0x0000_0137_0000_0005;
const SQL_ACTION: u64 = 0x0000_0137_0000_0006;

/// The system properties of a correlation filter: the name Resource Manager gives each, the name
/// the AMQP rule description gives it, and the name of the system property it compares.
const CORRELATION_FIELDS: [(&str, &str, &str); 8] = [
    ("correlationId", "correlation-id", "CorrelationId"),
    ("messageId", "message-id", "MessageId"),
    ("to", "to", "To"),
    ("replyTo", "reply-to", "ReplyTo"),
    ("label", "label", "Label"),
    ("sessionId", "session-id", "SessionId"),
    (
        "replyToSessionId",
        "reply-to-session-id",
        "ReplyToSessionId",
    ),
    ("contentType", "content-type", "ContentType"),
];

/// Why a request to create a rule is refused: the status, the error code, and the message.
#[derive(Debug)]
pub(crate) struct Refusal {
    pub(crate) status: u16,
    pub(crate) code: &'static str,
    pub(crate) message: String,
}

fn refusal(status: u16, code: &'static str, message: impl Into<String>) -> Refusal {
    Refusal {
        status,
        code,
        message: message.into(),
    }
}

fn bad_request(message: impl Into<String>) -> Refusal {
    refusal(400, "MessagingGatewayBadRequest", message)
}

fn deserialization(message: &str) -> Refusal {
    refusal(
        400,
        "RequestJsonDeserializationFailure",
        format!("Failed to deserialize input. Got error message: {message}"),
    )
}

#[derive(Clone, Debug)]
pub(crate) enum Filter {
    /// The filter of the rule `$Default` that a new subscription gets.
    True,
    Sql {
        expression: String,
        parsed: Arc<sql::Filter>,
    },
    Correlation(Arc<Correlation>),
}

/// A correlation filter: the system properties and application properties a message must equal.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Correlation {
    /// The value of each of [`CORRELATION_FIELDS`], in its order.
    fields: [Option<String>; 8],
    properties: Vec<(String, Value)>,
}

impl Correlation {
    fn is_empty(&self) -> bool {
        self.fields.iter().all(Option::is_none) && self.properties.is_empty()
    }

    /// Whether each value equals the message's: a system property in the same letter case, and an
    /// application property, whose name ignores case, of the same type.
    fn matches(&self, facts: &Facts) -> bool {
        let system = self
            .fields
            .iter()
            .zip(CORRELATION_FIELDS)
            .all(|(expected, (_, _, name))| match expected {
                None => true,
                Some(expected) => facts.system.get(name) == Some(&Value::Text(expected.clone())),
            });
        system
            && self.properties.iter().all(|(name, expected)| {
                facts
                    .user
                    .iter()
                    .find(|property| property.name.eq_ignore_ascii_case(name))
                    .is_some_and(|property| same(&property.value, expected))
            })
    }
}

/// Whether two values are of the same type and equal.
fn same(left: &Value, right: &Value) -> bool {
    match (left, right) {
        (Value::Integer(a, x), Value::Integer(b, y)) => a == b && x == y,
        #[expect(
            clippy::float_cmp,
            reason = "a correlation filter compares values exactly"
        )]
        (Value::Float(a, x), Value::Float(b, y)) => a == b && x == y,
        _ => left == right,
    }
}

#[derive(Clone, Debug)]
pub(crate) struct RuleAction {
    pub(crate) expression: String,
    parsed: Arc<sql::Action>,
}

/// A rule of a subscription.
#[derive(Clone, Debug)]
pub(crate) struct Rule {
    pub(crate) name: String,
    pub(crate) filter: Filter,
    pub(crate) action: Option<RuleAction>,
    pub(crate) created: SystemTime,
}

impl Rule {
    /// The rule `$Default` of a new subscription.
    pub(crate) fn default_rule(now: SystemTime) -> Self {
        Self {
            name: DEFAULT_RULE.to_owned(),
            filter: Filter::True,
            action: None,
            created: now,
        }
    }

    fn selects(&self, facts: &Facts, newid: &mut dyn FnMut() -> [u8; 16]) -> Result<bool, Failure> {
        match &self.filter {
            Filter::True => Ok(true),
            Filter::Sql { parsed, .. } => parsed.matches(facts, newid),
            Filter::Correlation(correlation) => Ok(correlation.matches(facts)),
        }
    }
}

/// The SQL filter `expression`, or why Azure refuses it.
fn sql_filter(expression: Option<&str>) -> Result<Filter, Refusal> {
    let Some(expression) = expression.filter(|text| !text.is_empty()) else {
        return Err(deserialization(
            "Value cannot be null. Parameter name: sqlExpression",
        ));
    };
    let length = expression.chars().count();
    if length > LONGEST_FILTER {
        return Err(deserialization(&format!(
            "The length of the filter statement is {length}, which exceeds the maximum length of {LONGEST_FILTER} Parameter name: sqlExpression"
        )));
    }
    let parsed = sql::Filter::parse(expression).map_err(bad_request)?;
    Ok(Filter::Sql {
        expression: expression.to_owned(),
        parsed: Arc::new(parsed),
    })
}

/// The SQL action `expression`, or why Azure refuses it.
fn sql_action(expression: Option<&str>) -> Result<RuleAction, Refusal> {
    let Some(expression) = expression.filter(|text| !text.is_empty()) else {
        return Err(bad_request(
            "The property 'SqlExpression' is null or empty.",
        ));
    };
    let parsed = sql::Action::parse(expression).map_err(bad_request)?;
    Ok(RuleAction {
        expression: expression.to_owned(),
        parsed: Arc::new(parsed),
    })
}

fn unserved(message: String) -> Refusal {
    refusal(501, "NotImplemented", message)
}

fn invalid(message: String) -> Refusal {
    refusal(400, "InvalidRequestContent", message)
}

/// Refuses `object`, the part `part` of a rule, when it is neither null nor a JSON object, or when it has a
/// property that `known` doesn't name, which would have no effect.
fn check_known(part: &str, object: &Json, known: &[&str]) -> Result<(), Refusal> {
    if object.is_null() {
        return Ok(());
    }
    let Some(object) = object.as_object() else {
        return Err(invalid(format!("The {part} of a rule must be an object.")));
    };
    match object
        .iter()
        .find(|(name, value)| !value.is_null() && !known.contains(&name.as_str()))
    {
        Some((name, _)) => Err(unserved(format!(
            "Azure Double doesn't implement Rules_CreateOrUpdate with the property '{name}' of the {part}."
        ))),
        None => Ok(()),
    }
}

/// The string `name` of `object`, a part of a rule, or `None` when it has none.
fn string<'a>(object: &'a Json, name: &str) -> Result<Option<&'a str>, Refusal> {
    match object.get(name) {
        None | Some(Json::Null) => Ok(None),
        Some(Json::String(text)) => Ok(Some(text)),
        Some(_) => Err(invalid(format!("The {name} must be a string."))),
    }
}

/// The `sqlExpression` of `object`, the SQL filter or the action of a rule, or a refusal of a
/// setting beside it that Azure Double doesn't apply.
fn sql_expression<'a>(part: &str, object: &'a Json) -> Result<Option<&'a str>, Refusal> {
    check_known(
        part,
        object,
        &[
            "sqlExpression",
            "compatibilityLevel",
            "parameters",
            "requiresPreprocessing",
        ],
    )?;
    if let Some(level) = object
        .get("compatibilityLevel")
        .filter(|level| !level.is_null())
        && level.as_i64() != Some(i64::from(COMPATIBILITY_LEVEL))
    {
        return Err(unserved(format!(
            "Azure Double doesn't implement Rules_CreateOrUpdate with the compatibilityLevel {level}."
        )));
    }
    match object.get("parameters") {
        None | Some(Json::Null) => {}
        Some(Json::Object(parameters)) if parameters.is_empty() => {}
        Some(_) => {
            return Err(unserved(format!(
                "Azure Double doesn't implement Rules_CreateOrUpdate with parameters of the {part}."
            )));
        }
    }
    preprocessing(object)?;
    string(object, "sqlExpression")
}

/// Refuses a `requiresPreprocessing` that isn't a Boolean. Its value has no effect: the Azure CLI
/// sends true with each filter and action unless it is told otherwise.
fn preprocessing(object: &Json) -> Result<(), Refusal> {
    match object.get("requiresPreprocessing") {
        None | Some(Json::Null | Json::Bool(_)) => Ok(()),
        Some(_) => Err(invalid(
            "The requiresPreprocessing must be a Boolean.".to_owned(),
        )),
    }
}

fn true_filter() -> Filter {
    sql_filter(Some("1=1")).unwrap_or(Filter::True)
}

/// The rule `name` that a Resource Manager request's `properties` describe, or why Azure refuses
/// it. A rule without a filter gets the SQL filter `1=1`, and a rule with both filters and no
/// `filterType` keeps the SQL one. Azure doesn't read the filter that the `filterType` doesn't
/// select, which a client that reads a rule, changes its kind and writes it back still sends.
pub(crate) fn from_arm(name: &str, properties: &Json, now: SystemTime) -> Result<Rule, Refusal> {
    check_known(
        "properties",
        properties,
        &["filterType", "sqlFilter", "correlationFilter", "action"],
    )?;
    let sql = properties.get("sqlFilter").filter(|value| !value.is_null());
    let correlation = properties
        .get("correlationFilter")
        .filter(|value| !value.is_null());
    let use_sql = |sql: &Json| sql_filter(sql_expression("sqlFilter", sql)?);
    let filter = match string(properties, "filterType")? {
        Some("CorrelationFilter") => match correlation {
            Some(correlation) => correlation_from_arm(correlation)?,
            None => true_filter(),
        },
        Some("SqlFilter") => match sql {
            Some(sql) => use_sql(sql)?,
            None => true_filter(),
        },
        Some(other) => {
            return Err(refusal(
                400,
                "InvalidRequestContent",
                format!("The filterType '{other}' isn't SqlFilter or CorrelationFilter."),
            ));
        }
        None => match (sql, correlation) {
            (Some(sql), _) => use_sql(sql)?,
            (None, Some(correlation)) => correlation_from_arm(correlation)?,
            (None, None) => true_filter(),
        },
    };
    let action = match properties.get("action").filter(|value| !value.is_null()) {
        Some(action) => {
            let expression = sql_expression("action", action)?;
            if action.get("sqlExpression").is_some() {
                Some(sql_action(expression)?)
            } else {
                None
            }
        }
        None => None,
    };
    Ok(Rule {
        name: name.to_owned(),
        filter,
        action,
        created: now,
    })
}

fn correlation_from_arm(body: &Json) -> Result<Filter, Refusal> {
    let mut known = vec!["properties", "requiresPreprocessing"];
    known.extend(CORRELATION_FIELDS.iter().map(|(field, _, _)| *field));
    check_known("correlationFilter", body, &known)?;
    preprocessing(body)?;
    let mut correlation = Correlation::default();
    for (slot, (field, _, _)) in correlation.fields.iter_mut().zip(CORRELATION_FIELDS) {
        *slot = string(body, field)?.map(str::to_owned);
    }
    if let Some(properties) = body.get("properties").filter(|value| !value.is_null()) {
        let Some(properties) = properties.as_object() else {
            return Err(invalid(
                "The properties of a correlationFilter must be an object.".to_owned(),
            ));
        };
        for (name, value) in properties {
            let value = match value {
                Json::String(text) => Value::Text(text.clone()),
                Json::Bool(flag) => Value::Bool(*flag),
                Json::Number(number) if !number.is_u64() || number.is_i64() => {
                    match number.as_i64() {
                        Some(whole) => Value::Integer(i128::from(whole), "long"),
                        None => Value::Float(number.as_f64().unwrap_or_default(), "double"),
                    }
                }
                _ => {
                    return Err(refusal(
                        501,
                        "NotImplemented",
                        format!(
                            "Azure Double doesn't implement a correlation filter property '{name}' that isn't a string, a Boolean, or a number that a long or a double holds."
                        ),
                    ));
                }
            };
            correlation.properties.push((name.clone(), value));
        }
    }
    finish_correlation(correlation).map_err(bad_request)
}

fn finish_correlation(correlation: Correlation) -> Result<Filter, String> {
    if correlation.is_empty() {
        return Err(
            "At least one system or user property must be set for a correlation filter.".to_owned(),
        );
    }
    Ok(Filter::Correlation(Arc::new(correlation)))
}

fn json_of(value: &Value) -> Json {
    match value {
        Value::Other(_, SimpleValue::Char(letter)) => json!(letter.to_string()),
        Value::Null | Value::Other(..) => Json::Null,
        Value::Bool(flag) => json!(flag),
        Value::Integer(number, _) => json!(number),
        Value::Time(number) => json!(number),
        Value::Float(number, _) | Value::Decimal(number) => json!(number),
        Value::Text(text) => json!(text),
        Value::Guid(bytes) => json!(sql::guid_text(bytes)),
    }
}

/// The `properties` of the Resource Manager body of `rule`. A read adds the empty `parameters` of
/// a SQL filter, which the answer to a write leaves out.
pub(crate) fn arm_properties(rule: &Rule, read: bool) -> Json {
    let action = rule.action.as_ref().map_or_else(
        || json!({}),
        |action| json!({"sqlExpression": action.expression, "compatibilityLevel": COMPATIBILITY_LEVEL}),
    );
    match &rule.filter {
        Filter::Correlation(correlation) => {
            let mut filter = Map::new();
            for (value, (field, _, _)) in correlation.fields.iter().zip(CORRELATION_FIELDS) {
                if let Some(value) = value {
                    filter.insert(field.to_owned(), json!(value));
                }
            }
            let properties: Map<String, Json> = correlation
                .properties
                .iter()
                .map(|(name, value)| (name.clone(), json_of(value)))
                .collect();
            filter.insert("properties".to_owned(), Json::Object(properties));
            json!({"action": action, "filterType": "CorrelationFilter", "correlationFilter": filter})
        }
        Filter::True | Filter::Sql { .. } => {
            let expression = match &rule.filter {
                Filter::Sql { expression, .. } => expression.as_str(),
                _ => "1=1",
            };
            let mut filter =
                json!({"sqlExpression": expression, "compatibilityLevel": COMPATIBILITY_LEVEL});
            if read {
                filter["parameters"] = json!({});
            }
            json!({"action": action, "filterType": "SqlFilter", "sqlFilter": filter})
        }
    }
}

/// The value of `name` in an AMQP map whose keys are strings or symbols.
pub(crate) fn field<'a>(map: &'a OrderedMap<Amqp, Amqp>, name: &str) -> Option<&'a Amqp> {
    map.get(&Amqp::String(name.to_owned()))
        .or_else(|| map.get(&Amqp::Symbol(Symbol::from(name))))
        .filter(|value| **value != Amqp::Null)
}

fn amqp_text(value: Option<&Amqp>) -> Option<String> {
    match value? {
        Amqp::String(text) => Some(text.clone()),
        Amqp::Symbol(symbol) => Some(symbol.0.clone()),
        _ => None,
    }
}

/// Refuses `map`, the part `part` of a rule, when it has a setting that `known` doesn't name, which
/// would have no effect.
fn check_keys(part: &str, map: &OrderedMap<Amqp, Amqp>, known: &[&str]) -> Result<(), String> {
    for (key, value) in map {
        let name = amqp_text(Some(key)).unwrap_or_default();
        if *value != Amqp::Null && !known.contains(&name.as_str()) {
            return Err(format!(
                "The setting '{name}' of the {part} of a rule isn't served."
            ));
        }
    }
    Ok(())
}

/// The map `name` of `map`, or `None` when it has none.
fn amqp_map<'a>(
    map: &'a OrderedMap<Amqp, Amqp>,
    name: &str,
) -> Result<Option<&'a OrderedMap<Amqp, Amqp>>, String> {
    match field(map, name) {
        None => Ok(None),
        Some(Amqp::Map(inner)) => Ok(Some(inner)),
        Some(_) => Err(format!("The {name} of a rule must be a map.")),
    }
}

/// The text `name` of `map`, or `None` when it has none.
fn amqp_string(map: &OrderedMap<Amqp, Amqp>, name: &str) -> Result<Option<String>, String> {
    match field(map, name) {
        None => Ok(None),
        value => amqp_text(value)
            .map(Some)
            .ok_or_else(|| format!("The {name} of a rule must be a string.")),
    }
}

/// The `expression` of `map`, the SQL filter or the action of a rule, or a refusal of a setting
/// beside it that Azure Double doesn't apply.
fn amqp_expression(part: &str, map: &OrderedMap<Amqp, Amqp>) -> Result<Option<String>, String> {
    check_keys(part, map, &["expression", "parameters"])?;
    if amqp_map(map, "parameters")?.is_some_and(|parameters| !parameters.is_empty()) {
        return Err(format!("A {part} with parameters isn't served."));
    }
    amqp_string(map, "expression")
}

/// The rule that an `add-rule` request's `rule-description` holds, which the released .NET client
/// builds in `AmqpRuleManager.cs`, or why it can't be added.
pub(crate) fn from_amqp(
    name: &str,
    description: &OrderedMap<Amqp, Amqp>,
    now: SystemTime,
) -> Result<Rule, String> {
    let message = |refusal: Refusal| refusal.message;
    check_keys(
        "description",
        description,
        &[
            "rule-name",
            "sql-filter",
            "correlation-filter",
            "sql-rule-action",
        ],
    )?;
    let sql = amqp_map(description, "sql-filter")?;
    let correlation = amqp_map(description, "correlation-filter")?;
    if sql.is_some() && correlation.is_some() {
        return Err("A rule with two filters isn't served.".to_owned());
    }
    let filter = if let Some(sql) = sql {
        sql_filter(amqp_expression("sql-filter", sql)?.as_deref()).map_err(message)?
    } else if let Some(map) = correlation {
        let mut known = vec!["properties"];
        known.extend(CORRELATION_FIELDS.iter().map(|(_, key, _)| *key));
        check_keys("correlation-filter", map, &known)?;
        let mut correlation = Correlation::default();
        for (slot, (_, key, _)) in correlation.fields.iter_mut().zip(CORRELATION_FIELDS) {
            *slot = amqp_string(map, key)?;
        }
        if let Some(properties) = amqp_map(map, "properties")? {
            for (key, value) in properties {
                let Some(key) = amqp_text(Some(key)) else {
                    return Err("A correlation filter property has no name.".to_owned());
                };
                let simple = SimpleValue::try_from(value.clone())
                    .map_err(|_compound| format!("The property '{key}' isn't a simple value."))?;
                correlation.properties.push((key, value_of(&simple)));
            }
        }
        finish_correlation(correlation)?
    } else {
        return Err("The rule description has no filter.".to_owned());
    };
    let action = match amqp_map(description, "sql-rule-action")? {
        Some(action) => {
            let expression = amqp_expression("sql-rule-action", action)?;
            Some(sql_action(expression.as_deref()).map_err(message)?)
        }
        None => None,
    };
    Ok(Rule {
        name: name.to_owned(),
        filter,
        action,
        created: now,
    })
}

fn described(code: u64, fields: Vec<Amqp>) -> Amqp {
    Amqp::Described(Box::new(Described {
        descriptor: Descriptor::Code(code),
        value: Amqp::List(fields),
    }))
}

fn optional(text: Option<&String>) -> Amqp {
    text.map_or(Amqp::Null, |text| Amqp::String(text.clone()))
}

/// The AMQP value of a simple value that a filter or an action made.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the value was read from a property of that type"
)]
fn simple_of(value: &Value) -> SimpleValue {
    match value {
        Value::Null => SimpleValue::Null,
        Value::Other(_, original) => original.clone(),
        Value::Bool(flag) => SimpleValue::Bool(*flag),
        Value::Integer(number, name) => match *name {
            "byte" => SimpleValue::Ubyte(*number as u8),
            "sbyte" => SimpleValue::Byte(*number as i8),
            "short" => SimpleValue::Short(*number as i16),
            "ushort" => SimpleValue::Ushort(*number as u16),
            "int" => SimpleValue::Int(*number as i32),
            "uint" => SimpleValue::Uint(*number as u32),
            "ulong" => SimpleValue::Ulong(*number as u64),
            _ => SimpleValue::Long(*number as i64),
        },
        Value::Float(number, "float") => SimpleValue::from(*number as f32),
        Value::Float(number, _) | Value::Decimal(number) => SimpleValue::from(*number),
        Value::Text(text) => SimpleValue::String(text.clone()),
        Value::Time(millis) => SimpleValue::Timestamp(Timestamp::from_milliseconds(*millis)),
        Value::Guid(bytes) => SimpleValue::Uuid(Uuid::from(*bytes)),
    }
}

/// The value a filter reads for an AMQP application property.
pub(crate) fn value_of(simple: &SimpleValue) -> Value {
    match simple {
        SimpleValue::Null => Value::Null,
        SimpleValue::Bool(flag) => Value::Bool(*flag),
        SimpleValue::Ubyte(number) => Value::Integer(i128::from(*number), "byte"),
        SimpleValue::Ushort(number) => Value::Integer(i128::from(*number), "ushort"),
        SimpleValue::Uint(number) => Value::Integer(i128::from(*number), "uint"),
        SimpleValue::Ulong(number) => Value::Integer(i128::from(*number), "ulong"),
        SimpleValue::Byte(number) => Value::Integer(i128::from(*number), "sbyte"),
        SimpleValue::Short(number) => Value::Integer(i128::from(*number), "short"),
        SimpleValue::Int(number) => Value::Integer(i128::from(*number), "int"),
        SimpleValue::Long(number) => Value::Integer(i128::from(*number), "long"),
        SimpleValue::Float(number) => Value::Float(f64::from(number.into_inner()), "float"),
        SimpleValue::Double(number) => Value::Float(number.into_inner(), "double"),
        SimpleValue::Decimal128(number) => decimal(number.as_inner())
            .map_or(Value::Other("decimal", simple.clone()), Value::Decimal),
        SimpleValue::Timestamp(time) => Value::Time(time.milliseconds()),
        SimpleValue::Uuid(uuid) => Value::Guid(*uuid.as_inner()),
        SimpleValue::String(text) => Value::Text(text.clone()),
        SimpleValue::Symbol(symbol) => Value::Text(symbol.0.clone()),
        SimpleValue::Char(_) => Value::Other("char", simple.clone()),
        _ => Value::Other("object", simple.clone()),
    }
}

/// The value of an AMQP decimal128 as `DecimalEncoding` of the released
/// [Microsoft.Azure.Amqp 2.7.0](https://www.nuget.org/packages/Microsoft.Azure.Amqp/2.7.0), which
/// Azure.Messaging.ServiceBus 7.21.0 sends with, encodes a .NET `decimal`: the sign in the first
/// bit, the exponent biased by 6176 with its bits from the tenth up in the rest of the first byte
/// and its low seven bits in the top of the second, and the coefficient in the low 96 bits. So
/// `10` is `0C 40 00 .. 0A`.
#[expect(
    clippy::cast_precision_loss,
    reason = "the decimal is held as a double"
)]
fn decimal(bytes: &[u8; 16]) -> Option<f64> {
    if bytes[0] & 0x60 == 0x60 {
        return None;
    }
    let negative = bytes[0] & 0x80 != 0;
    let exponent = ((i32::from(bytes[0] & 0x7f) << 9) | i32::from(bytes[1] >> 1)) - 6176;
    let mut coefficient = u128::from(bytes[1] & 0x01);
    for byte in &bytes[2..] {
        coefficient = (coefficient << 8) | u128::from(*byte);
    }
    let value = if exponent < 0 {
        coefficient as f64 / 10f64.powi(-exponent)
    } else {
        coefficient as f64 * 10f64.powi(exponent)
    };
    Some(if negative { -value } else { value })
}

/// The entry of an `enumerate-rules` answer for `rule`: its description, described as the
/// released .NET client decodes it.
pub(crate) fn amqp_description(rule: &Rule) -> Amqp {
    let level = Amqp::Int(COMPATIBILITY_LEVEL);
    let filter = match &rule.filter {
        Filter::True => described(
            TRUE_FILTER,
            vec![Amqp::String("1=1".to_owned()), level.clone()],
        ),
        Filter::Sql { expression, .. } => described(
            SQL_FILTER,
            vec![Amqp::String(expression.clone()), level.clone()],
        ),
        Filter::Correlation(correlation) => {
            let mut fields: Vec<Amqp> = correlation
                .fields
                .iter()
                .map(|value| optional(value.as_ref()))
                .collect();
            let mut properties = OrderedMap::new();
            for (name, value) in &correlation.properties {
                properties.insert(Amqp::String(name.clone()), Amqp::from(simple_of(value)));
            }
            fields.push(Amqp::Map(properties));
            described(CORRELATION_FILTER, fields)
        }
    };
    let action = match &rule.action {
        None => described(EMPTY_ACTION, Vec::new()),
        Some(action) => described(
            SQL_ACTION,
            vec![Amqp::String(action.expression.clone()), level],
        ),
    };
    described(
        RULE_DESCRIPTION,
        vec![
            filter,
            action,
            Amqp::String(rule.name.clone()),
            Amqp::Timestamp(timestamp(rule.created)),
        ],
    )
}

/// What a filter and an action read of `message`, whose sequence number in its topic is `sequence`
/// and which the topic took at `enqueued`.
pub(crate) fn facts(message: &Message, sequence: i64, enqueued: SystemTime) -> Facts {
    let mut facts = Facts::default();
    if let Some(application) = &message.application_properties {
        for (name, value) in &application.0 {
            facts.user.push(Property {
                name: name.clone(),
                value: value_of(value),
                original: Some(value.clone()),
            });
        }
    }
    let text = |value: Option<String>| value.map_or(Value::Null, Value::Text);
    let properties = message.properties.clone().unwrap_or_default();
    let id = |id: Option<&MessageId>| id.map(message_id_text);
    let system = [
        ("MessageId", text(id(properties.message_id.as_ref()))),
        ("Label", text(properties.subject.clone())),
        (
            "CorrelationId",
            text(id(properties.correlation_id.as_ref())),
        ),
        ("To", text(properties.to.clone())),
        ("ReplyTo", text(properties.reply_to.clone())),
        (
            "ContentType",
            text(
                properties
                    .content_type
                    .as_ref()
                    .map(|symbol| symbol.0.clone()),
            ),
        ),
        ("SessionId", text(properties.group_id.clone())),
        (
            "ReplyToSessionId",
            text(properties.reply_to_group_id.clone()),
        ),
        (
            "SequenceNumber",
            Value::Integer(i128::from(sequence), "long"),
        ),
        (
            "EnqueuedSequenceNumber",
            Value::Integer(i128::from(sequence), "long"),
        ),
        (
            "EnqueuedTimeUtc",
            Value::Time(timestamp(enqueued).milliseconds()),
        ),
        ("DeliveryCount", Value::Null),
    ];
    facts.system.extend(system);
    facts
}

/// The text of a message ID, as a filter compares it.
pub(crate) fn message_id_text(id: &MessageId) -> String {
    match id {
        MessageId::String(text) => text.clone(),
        MessageId::Ulong(number) => number.to_string(),
        MessageId::Uuid(uuid) => sql::guid_text(uuid.as_inner()),
        MessageId::Binary(bytes) => format!("{bytes:?}"),
    }
}

/// A copy of a message that a subscription gets.
#[derive(Debug)]
pub(crate) enum Delivery {
    /// A copy to deliver: its bare message when an action changed it, and the time to live an
    /// action set.
    Deliver {
        bare: Option<Vec<u8>>,
        life: Option<Duration>,
    },
    /// A copy that goes to the subscription's dead-letter queue.
    DeadLetter {
        bare: Option<Vec<u8>>,
        reason: &'static str,
        description: String,
    },
}

/// The copies of `message` that a subscription with `rules` gets. All the rules without an action
/// that select it give one copy together, and each rule with an action that selects it gives a
/// copy of its own, with the rule's name in the application property `RuleName`. A filter that
/// fails dead-letters a copy when the subscription dead-letters on filter evaluation exceptions,
/// and an action that fails dead-letters its copy.
pub(crate) fn copies(
    rules: &[Rule],
    message: &Message,
    facts: &Facts,
    dead_letter_on_failure: bool,
    newid: &mut dyn FnMut() -> [u8; 16],
) -> Vec<Delivery> {
    let mut plain = false;
    let mut acting: Vec<(&Rule, &RuleAction)> = Vec::new();
    let mut failure = None;
    for rule in rules {
        match rule.selects(facts, newid) {
            Ok(true) => match &rule.action {
                Some(action) => acting.push((rule, action)),
                None => plain = true,
            },
            Ok(false) => {}
            Err(Failure(description)) => {
                failure.get_or_insert(description);
            }
        }
    }
    let mut copies = Vec::new();
    if plain {
        copies.push(Delivery::Deliver {
            bare: None,
            life: None,
        });
    }
    acting.sort_by(|(left, _), (right, _)| {
        right
            .name
            .to_ascii_lowercase()
            .cmp(&left.name.to_ascii_lowercase())
    });
    for (rule, action) in acting {
        let mut named = facts.clone();
        named
            .user
            .retain(|property| !property.name.eq_ignore_ascii_case(RULE_NAME));
        named.user.push(Property {
            name: RULE_NAME.to_owned(),
            value: Value::Text(rule.name.clone()),
            original: None,
        });
        let mut changed = named.clone();
        match action.parsed.apply(&mut changed, newid) {
            Ok(()) => copies.push(Delivery::Deliver {
                bare: Some(rewrite(message, facts, &changed)),
                // The action fails when it sets a time to live that isn't one.
                life: changed
                    .system
                    .get("TimeToLive")
                    .and_then(|value| sql::time_to_live(value).ok()),
            }),
            Err(Failure(description)) => copies.push(Delivery::DeadLetter {
                bare: Some(rewrite(message, facts, &named)),
                reason: "RuleActionException",
                description,
            }),
        }
    }
    if let Some(description) = failure.filter(|_| dead_letter_on_failure) {
        copies.push(Delivery::DeadLetter {
            bare: None,
            reason: "FilterException",
            description,
        });
    }
    copies
}

/// The bare message of `message` with the properties that `after` holds.
fn rewrite(message: &Message, before: &Facts, after: &Facts) -> Vec<u8> {
    let mut application = OrderedMap::new();
    for property in &after.user {
        let value = property
            .original
            .clone()
            .unwrap_or_else(|| simple_of(&property.value));
        application.insert(property.name.clone(), value);
    }
    let application = ApplicationProperties(application);
    let changed = |name: &str| after.system.get(name) != before.system.get(name);
    let system_changed = [
        "Label",
        "CorrelationId",
        "To",
        "ReplyTo",
        "ContentType",
        "ReplyToSessionId",
    ]
    .into_iter()
    .any(changed);
    if !system_changed {
        return message
            .bare_with(&application)
            .unwrap_or_else(|_unencodable| message.bare().to_vec());
    }
    let text = |name: &str| match after.system.get(name) {
        Some(Value::Text(text)) => Some(text.clone()),
        _ => None,
    };
    // A property that the action didn't change keeps the type that the client sent.
    let mut properties: Properties = message.properties.clone().unwrap_or_default();
    if changed("Label") {
        properties.subject = text("Label");
    }
    if changed("CorrelationId") {
        properties.correlation_id = text("CorrelationId").map(MessageId::String);
    }
    if changed("To") {
        properties.to = text("To");
    }
    if changed("ReplyTo") {
        properties.reply_to = text("ReplyTo");
    }
    if changed("ContentType") {
        properties.content_type = text("ContentType").map(Symbol::from);
    }
    if changed("ReplyToSessionId") {
        properties.reply_to_group_id = text("ReplyToSessionId");
    }
    message
        .bare_with_properties(&properties, &application)
        .unwrap_or_else(|_unencodable| message.bare().to_vec())
}

#[cfg(test)]
mod tests {
    use super::{Filter, decimal, from_arm};
    use crate::sql::{Facts, Value};
    use serde_json::json;
    use std::time::SystemTime;

    #[test]
    fn a_decimal_reads_its_coefficient_and_exponent() {
        // The bytes Microsoft.Azure.Amqp 2.7.0 writes for 10m, -10m and 2.5m.
        let mut ten = [0u8; 16];
        ten[0] = 0x0c;
        ten[1] = 0x40;
        ten[15] = 10;
        assert_eq!(decimal(&ten), Some(10.0));
        ten[0] |= 0x80;
        assert_eq!(decimal(&ten), Some(-10.0));
        let mut two_and_a_half = [0u8; 16];
        two_and_a_half[0] = 0x0c;
        two_and_a_half[1] = 0x3e;
        two_and_a_half[15] = 25;
        assert_eq!(decimal(&two_and_a_half), Some(2.5));
    }

    #[test]
    fn a_rule_without_a_filter_is_true_and_an_empty_correlation_is_refused() {
        let rule = from_arm("r", &json!({}), SystemTime::UNIX_EPOCH).expect("a rule");
        assert!(matches!(rule.filter, Filter::Sql { ref expression, .. } if expression == "1=1"));
        let refused = from_arm(
            "r",
            &json!({"filterType": "CorrelationFilter", "correlationFilter": {"label": null}}),
            SystemTime::UNIX_EPOCH,
        )
        .expect_err("a refusal");
        assert_eq!(refused.status, 400);
        assert_eq!(
            refused.message,
            "At least one system or user property must be set for a correlation filter."
        );
        // Azure takes an empty value, which only a message with the property empty has.
        let empty = from_arm(
            "r",
            &json!({"filterType": "CorrelationFilter", "correlationFilter": {"to": ""}}),
            SystemTime::UNIX_EPOCH,
        )
        .expect("a rule");
        let Filter::Correlation(empty) = empty.filter else {
            panic!("not a correlation filter");
        };
        let with_to = |to: &str| Facts {
            system: [("To", Value::Text(to.to_owned()))].into_iter().collect(),
            ..Facts::default()
        };
        assert!(empty.matches(&with_to("")));
        assert!(!empty.matches(&with_to("t")));
        assert!(!empty.matches(&Facts::default()));
        let both = from_arm(
            "r",
            &json!({"sqlFilter": {"sqlExpression": "a = 1"}, "correlationFilter": {"label": "x"}}),
            SystemTime::UNIX_EPOCH,
        )
        .expect("a rule");
        assert!(matches!(both.filter, Filter::Sql { .. }));
    }
}
