//! The [data types](https://learn.microsoft.com/rest/api/searchservice/supported-data-types) of
//! fields, and their values as documents store them and as filters and orders compare them.

use std::cmp::Ordering;

use serde_json::{Number, Value};
use time::format_description::well_known::Rfc3339;
use time::{OffsetDateTime, UtcOffset};

use crate::wire::Problem;

const NANOSECONDS_PER_MILLISECOND: u32 = 1_000_000;

/// The type of a single value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Primitive {
    String,
    Int32,
    Int64,
    Double,
    Boolean,
    DateTimeOffset,
}

impl Primitive {
    const ALL: [Self; 6] = [
        Self::String,
        Self::Int32,
        Self::Int64,
        Self::Double,
        Self::Boolean,
        Self::DateTimeOffset,
    ];

    /// The type's name in an index definition.
    const fn name(self) -> &'static str {
        match self {
            Self::String => "Edm.String",
            Self::Int32 => "Edm.Int32",
            Self::Int64 => "Edm.Int64",
            Self::Double => "Edm.Double",
            Self::Boolean => "Edm.Boolean",
            Self::DateTimeOffset => "Edm.DateTimeOffset",
        }
    }

    /// `value` as a document stores it, or `None` when it isn't of this type. Instants are kept in
    /// UTC and to the whole millisecond, as the data types page says. The page's example,
    /// `2024-04-15T10:30:09.7552052Z` returned as `2024-04-15T10:30:09.7550000Z`, doesn't say
    /// whether Azure drops the digits below the millisecond or rounds to the nearest one. Dropping
    /// them is Azure Double's own choice.
    fn store(self, value: &Value) -> Option<Value> {
        match self {
            Self::String => value.is_string().then(|| value.clone()),
            Self::Int32 => i32::try_from(value.as_i64()?).ok().map(Value::from),
            Self::Int64 => value.as_i64().map(Value::from),
            Self::Double => value.is_number().then(|| value.clone()),
            Self::Boolean => value.is_boolean().then(|| value.clone()),
            Self::DateTimeOffset => {
                let instant = instant(value.as_str()?)?.checked_to_offset(UtcOffset::UTC)?;
                let whole = instant.nanosecond() / NANOSECONDS_PER_MILLISECOND;
                instant
                    .replace_nanosecond(whole * NANOSECONDS_PER_MILLISECOND)
                    .ok()?
                    .format(&Rfc3339)
                    .ok()
                    .map(Value::from)
            }
        }
    }

    /// A stored `value` of this type, read for comparison.
    pub(crate) fn read(self, value: &Value) -> Scalar {
        match value {
            Value::Bool(boolean) => Scalar::Boolean(*boolean),
            Value::Number(number) => Scalar::Number(number.clone()),
            Value::String(text) if self == Self::DateTimeOffset => {
                instant(text).map_or(Scalar::Null, Scalar::Instant)
            }
            Value::String(text) => Scalar::Text(text.clone()),
            _ => Scalar::Null,
        }
    }

    /// Whether a filter can compare a field of this type with `literal`. Every number compares
    /// with every numeric type, and null with every type.
    pub(crate) const fn compares_with(self, literal: &Scalar) -> bool {
        match literal {
            Scalar::Null => true,
            Scalar::Boolean(_) => matches!(self, Self::Boolean),
            Scalar::Number(_) => matches!(self, Self::Int32 | Self::Int64 | Self::Double),
            Scalar::Text(_) => matches!(self, Self::String),
            Scalar::Instant(_) => matches!(self, Self::DateTimeOffset),
        }
    }
}

/// The type of a field: a single value or a collection of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Type {
    pub(crate) primitive: Primitive,
    pub(crate) collection: bool,
}

impl Type {
    /// The type that an index definition names, or `None` for one the provider doesn't emulate.
    pub(crate) fn find(name: &str) -> Option<Self> {
        let inner = name
            .strip_prefix("Collection(")
            .and_then(|rest| rest.strip_suffix(')'));
        let primitive = Primitive::ALL
            .into_iter()
            .find(|primitive| primitive.name() == inner.unwrap_or(name))?;
        Some(Self {
            primitive,
            collection: inner.is_some(),
        })
    }

    /// The type's name in an index definition.
    pub(crate) fn name(self) -> String {
        let name = self.primitive.name();
        if self.collection {
            format!("Collection({name})")
        } else {
            name.to_owned()
        }
    }

    /// The value of a field that a document doesn't give: null, or an empty collection.
    pub(crate) const fn absent(self) -> Value {
        if self.collection {
            Value::Array(Vec::new())
        } else {
            Value::Null
        }
    }

    /// `value` as a document stores it in the field `field` of this type.
    pub(crate) fn store(self, field: &str, value: &Value) -> Result<Value, Problem> {
        if value.is_null() {
            return Ok(self.absent());
        }
        if !self.collection {
            return self.store_one(field, value);
        }
        let items = value.as_array().ok_or_else(|| self.mismatch(field))?;
        items
            .iter()
            .map(|item| self.store_one(field, item))
            .collect::<Result<_, _>>()
            .map(Value::Array)
    }

    fn store_one(self, field: &str, value: &Value) -> Result<Value, Problem> {
        if self.primitive == Primitive::Double
            && matches!(value.as_str(), Some("NaN" | "INF" | "-INF"))
        {
            return Err(Problem::Unmodeled("NaN and infinite numbers".to_owned()));
        }
        self.primitive
            .store(value)
            .ok_or_else(|| self.mismatch(field))
    }

    fn mismatch(self, field: &str) -> Problem {
        Problem::Invalid(format!(
            "The value of the field '{field}' isn't of its type {}.",
            self.name()
        ))
    }
}

/// A value read for comparison.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Scalar {
    Null,
    Boolean(bool),
    Number(Number),
    Text(String),
    Instant(OffsetDateTime),
}

impl Scalar {
    /// How two values of one field's type compare, with null before every other value.
    pub(crate) fn order(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Self::Null, Self::Null) => Ordering::Equal,
            (Self::Null, _) => Ordering::Less,
            (_, Self::Null) => Ordering::Greater,
            _ => self.compare(other).unwrap_or(Ordering::Equal),
        }
    }

    /// How two values compare in a filter, where null equals null and orders with nothing else.
    pub(crate) fn compare(&self, other: &Self) -> Option<Ordering> {
        match (self, other) {
            (Self::Null, Self::Null) => Some(Ordering::Equal),
            (Self::Boolean(first), Self::Boolean(second)) => Some(first.cmp(second)),
            (Self::Number(first), Self::Number(second)) => {
                match (first.as_i64(), second.as_i64()) {
                    (Some(first), Some(second)) => Some(first.cmp(&second)),
                    _ => first.as_f64()?.partial_cmp(&second.as_f64()?),
                }
            }
            (Self::Text(first), Self::Text(second)) => Some(first.cmp(second)),
            (Self::Instant(first), Self::Instant(second)) => Some(first.cmp(second)),
            _ => None,
        }
    }
}

/// An `Edm.DateTimeOffset` value, such as `2020-01-01T02:00:00.5+02:00`.
pub(crate) fn instant(text: &str) -> Option<OffsetDateTime> {
    OffsetDateTime::parse(text, &Rfc3339).ok()
}

#[cfg(test)]
mod tests {
    use std::cmp::Ordering;

    use serde_json::{Value, json};

    use super::{Scalar, Type};
    use crate::wire::Problem;

    fn store(name: &str, value: &Value) -> Result<Value, Problem> {
        Type::find(name).expect(name).store("Field", value)
    }

    #[test]
    fn values_are_stored_in_their_types_form() {
        for (name, sent, stored) in [
            ("Edm.String", json!("a"), json!("a")),
            ("Edm.String", json!(null), json!(null)),
            ("Edm.Int32", json!(2_147_483_647), json!(2_147_483_647)),
            ("Edm.Int64", json!(i64::MAX), json!(i64::MAX)),
            ("Edm.Double", json!(4), json!(4)),
            ("Edm.Boolean", json!(true), json!(true)),
            (
                "Edm.DateTimeOffset",
                json!("2020-01-01T02:00:00.5+02:00"),
                json!("2020-01-01T00:00:00.5Z"),
            ),
            ("Collection(Edm.String)", json!(null), json!([])),
            ("Collection(Edm.Int32)", json!([1, 2]), json!([1, 2])),
        ] {
            assert_eq!(store(name, &sent), Ok(stored), "{name} {sent}");
        }
    }

    #[test]
    fn instants_keep_whole_milliseconds() {
        for (name, sent, stored) in [
            (
                "Edm.DateTimeOffset",
                json!("2024-04-15T10:30:09.7552052Z"),
                json!("2024-04-15T10:30:09.755Z"),
            ),
            (
                "Edm.DateTimeOffset",
                json!("2024-04-15T10:30:09.7552052+02:00"),
                json!("2024-04-15T08:30:09.755Z"),
            ),
            (
                "Collection(Edm.DateTimeOffset)",
                json!(["2024-04-15T10:30:09.0001Z"]),
                json!(["2024-04-15T10:30:09Z"]),
            ),
        ] {
            assert_eq!(store(name, &sent), Ok(stored), "{name} {sent}");
        }
    }

    #[test]
    fn values_of_another_type_are_invalid() {
        for (name, sent) in [
            ("Edm.String", json!(1)),
            ("Edm.Int32", json!(2_147_483_648_i64)),
            ("Edm.Int64", json!(1.5)),
            ("Edm.Double", json!("1")),
            ("Edm.Boolean", json!("true")),
            ("Edm.DateTimeOffset", json!("2020-01-01")),
            ("Edm.DateTimeOffset", json!("0000-01-01T00:00:00+01:00")),
            ("Collection(Edm.String)", json!("a")),
            ("Collection(Edm.String)", json!(["a", null])),
        ] {
            assert!(
                matches!(store(name, &sent), Err(Problem::Invalid(_))),
                "{name} {sent}"
            );
        }
        assert!(matches!(
            store("Edm.Double", &json!("NaN")),
            Err(Problem::Unmodeled(_))
        ));
    }

    #[test]
    fn large_integers_compare_exactly() {
        let number = |value: i64| Scalar::Number(value.into());
        assert_eq!(
            number(i64::MAX).compare(&number(i64::MAX - 1)),
            Some(Ordering::Greater)
        );
    }
}
