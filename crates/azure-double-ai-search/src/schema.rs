//! Index definitions: the `SearchIndex` and `SearchField` schemas of the pinned `search.json`,
//! their documented defaults, and the rules a definition follows.
//!
//! The rules are those of
//! [Create Index](https://learn.microsoft.com/rest/api/searchservice/indexes/create) and
//! [naming rules](https://learn.microsoft.com/rest/api/searchservice/naming-rules).

use serde_json::{Map, Value, json};

use crate::values::{Primitive, Type};
use crate::wire::Problem;

/// The properties of an index definition that an index here keeps.
pub(crate) const PROPERTIES: &[&str] = &["name", "description", "fields"];

/// One field of an index, with its defaults filled in.
#[derive(Clone, Debug)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is an attribute of its own in the SearchField schema"
)]
pub(crate) struct Field {
    pub(crate) name: String,
    pub(crate) kind: Type,
    key: bool,
    pub(crate) retrievable: bool,
    pub(crate) searchable: bool,
    pub(crate) filterable: bool,
    pub(crate) sortable: bool,
    facetable: bool,
}

/// An index's definition.
#[derive(Clone, Debug)]
pub(crate) struct Schema {
    pub(crate) name: String,
    description: Option<String>,
    pub(crate) fields: Vec<Field>,
    /// The name of the key field.
    pub(crate) key: String,
}

impl Schema {
    /// Reads the definition that a client sent.
    pub(crate) fn read(body: &[u8]) -> Result<Self, Problem> {
        let Ok(Value::Object(definition)) = serde_json::from_slice(body) else {
            return Err(invalid("The request body must be a JSON index definition."));
        };
        check_modeled(&definition, PROPERTIES, "index")?;
        let name = text(&definition, "name")?.unwrap_or_default();
        if !valid_index_name(name) {
            return Err(Problem::Invalid(format!(
                "'{name}' isn't an index name. Use 2 to 128 lowercase letters, digits, dashes, and underscores that start with a letter or a digit, without consecutive dashes or underscores."
            )));
        }
        let fields: Vec<Field> = definition
            .get("fields")
            .and_then(Value::as_array)
            .ok_or_else(|| invalid("An index definition needs an array of fields."))?
            .iter()
            .map(Field::read)
            .collect::<Result<_, _>>()?;
        for (at, field) in fields.iter().enumerate() {
            if fields[..at].iter().any(|other| other.name == field.name) {
                return Err(Problem::Invalid(format!(
                    "The index has more than one field named '{}'.",
                    field.name
                )));
            }
        }
        let mut keys = fields.iter().filter(|field| field.key);
        let (Some(key), None) = (keys.next(), keys.next()) else {
            return Err(invalid("An index must have exactly one key field."));
        };
        Ok(Self {
            name: name.to_owned(),
            description: text(&definition, "description")?.map(str::to_owned),
            key: key.name.clone(),
            fields,
        })
    }

    /// The definition as the service returns it.
    pub(crate) fn definition(&self) -> Map<String, Value> {
        let fields: Vec<Value> = self.fields.iter().map(Field::definition).collect();
        let mut definition = Map::new();
        definition.insert("name".to_owned(), Value::from(self.name.as_str()));
        if let Some(description) = &self.description {
            definition.insert("description".to_owned(), Value::from(description.as_str()));
        }
        definition.insert("fields".to_owned(), Value::Array(fields));
        definition
    }

    /// The field `name`, or the error of an expression that names a field the index lacks.
    pub(crate) fn field(&self, name: &str) -> Result<&Field, Problem> {
        self.fields
            .iter()
            .find(|field| field.name == name)
            .ok_or_else(|| {
                Problem::expression(&format!(
                    "Could not find a property named '{name}' on type 'search.document'."
                ))
            })
    }

    /// The fields that the comma-separated `select` names, or every retrievable field when it
    /// names none or `*`.
    pub(crate) fn select(&self, select: Option<&str>) -> Result<Vec<&Field>, Problem> {
        let select = select.unwrap_or_default().trim();
        if select.is_empty() || select == "*" {
            return Ok(self
                .fields
                .iter()
                .filter(|field| field.retrievable)
                .collect());
        }
        select
            .split(',')
            .map(|name| {
                let field = self.field(name.trim())?;
                field.require(field.retrievable, "retrievable")?;
                Ok(field)
            })
            .collect()
    }
}

impl Field {
    fn read(value: &Value) -> Result<Self, Problem> {
        const MODELED: &[&str] = &[
            "name",
            "type",
            "key",
            "retrievable",
            "searchable",
            "filterable",
            "sortable",
            "facetable",
            "stored",
        ];
        let definition = value
            .as_object()
            .ok_or_else(|| invalid("Each field must be a JSON object."))?;
        let name = text(definition, "name")?.unwrap_or_default();
        if !valid_field_name(name) {
            return Err(Problem::Invalid(format!(
                "'{name}' isn't a field name. Use 1 to 128 letters, digits, and underscores that start with a letter and not with azureSearch."
            )));
        }
        check_modeled(definition, MODELED, "field")?;
        let kind = text(definition, "type")?
            .ok_or_else(|| Problem::Invalid(format!("The field '{name}' needs a type.")))?;
        let kind =
            Type::find(kind).ok_or_else(|| Problem::Unmodeled(format!("the field type {kind}")))?;
        let is_text = kind.primitive == Primitive::String;
        let flag = |property: &str, default: bool| match definition.get(property) {
            None | Some(Value::Null) => Ok(default),
            Some(Value::Bool(set)) => Ok(*set),
            Some(_) => Err(Problem::Invalid(format!(
                "{property} must be true or false in the field '{name}'."
            ))),
        };
        // Azure takes only true for a field that isn't a vector.
        if !flag("stored", true)? {
            return Err(Problem::Unmodeled("the field property stored".to_owned()));
        }
        let field = Self {
            name: name.to_owned(),
            kind,
            key: flag("key", false)?,
            retrievable: flag("retrievable", true)?,
            searchable: flag("searchable", is_text)?,
            filterable: flag("filterable", true)?,
            sortable: flag("sortable", !kind.collection)?,
            facetable: flag("facetable", true)?,
        };
        let broken = if field.key && (!is_text || kind.collection || !field.retrievable) {
            "is the key, so it must be a retrievable Edm.String"
        } else if field.searchable && !is_text {
            "can't be searchable, because it doesn't hold strings"
        } else if field.sortable && kind.collection {
            "can't be sortable, because it's a collection"
        } else {
            return Ok(field);
        };
        Err(Problem::Invalid(format!("The field '{name}' {broken}.")))
    }

    fn definition(&self) -> Value {
        json!({
            "name": self.name,
            "type": self.kind.name(),
            "key": self.key,
            "retrievable": self.retrievable,
            "searchable": self.searchable,
            "filterable": self.filterable,
            "sortable": self.sortable,
            "facetable": self.facetable,
        })
    }

    /// Refuses an expression that uses the field without the `attribute` that the use needs.
    pub(crate) fn require(&self, set: bool, attribute: &str) -> Result<(), Problem> {
        if set {
            return Ok(());
        }
        Err(Problem::expression(&format!(
            "The field '{}' isn't {attribute}.",
            self.name
        )))
    }
}

fn invalid(message: &str) -> Problem {
    Problem::Invalid(message.to_owned())
}

/// The string `name` of a definition, which may be absent or null.
fn text<'a>(definition: &'a Map<String, Value>, name: &str) -> Result<Option<&'a str>, Problem> {
    match definition.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text)),
        Some(_) => Err(Problem::Invalid(format!("{name} must be a string."))),
    }
}

/// Refuses a property of `owner` outside `modeled` that sets anything.
pub(crate) fn check_modeled(
    definition: &Map<String, Value>,
    modeled: &[&str],
    owner: &str,
) -> Result<(), Problem> {
    match definition
        .iter()
        .find(|(name, value)| !modeled.contains(&name.as_str()) && !is_unset(value))
    {
        Some((name, _)) => Err(Problem::Unmodeled(format!("the {owner} property {name}"))),
        None => Ok(()),
    }
}

/// Whether `value` leaves a property unset: null or an empty array.
pub(crate) fn is_unset(value: &Value) -> bool {
    value.is_null() || value.as_array().is_some_and(Vec::is_empty)
}

fn valid_index_name(name: &str) -> bool {
    let separator = |byte: u8| matches!(byte, b'-' | b'_');
    let bytes = name.as_bytes();
    (2..=128).contains(&bytes.len())
        && !separator(bytes[0])
        && bytes
            .iter()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || separator(*byte))
        && !bytes
            .windows(2)
            .any(|pair| separator(pair[0]) && separator(pair[1]))
}

fn valid_field_name(name: &str) -> bool {
    name.len() <= 128
        && name.starts_with(|first: char| first.is_ascii_alphabetic())
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
        && !name.starts_with("azureSearch")
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::{Schema, valid_field_name, valid_index_name};
    use crate::wire::Problem;

    fn read(definition: &Value) -> Result<Schema, Problem> {
        Schema::read(definition.to_string().as_bytes())
    }

    #[test]
    fn a_definition_gets_the_documented_defaults() {
        let schema = read(&json!({"name": "hotels", "fields": [
            {"name": "Id", "type": "Edm.String", "key": true},
            {"name": "Rating", "type": "Edm.Double", "analyzer": null, "synonymMaps": [],
                "stored": true},
            {"name": "Tags", "type": "Collection(Edm.String)"}
        ]}))
        .expect("a definition");
        assert_eq!(
            Value::Object(schema.definition()),
            json!({"name": "hotels", "fields": [
                {"name": "Id", "type": "Edm.String", "key": true, "retrievable": true,
                    "searchable": true, "filterable": true, "sortable": true, "facetable": true},
                {"name": "Rating", "type": "Edm.Double", "key": false, "retrievable": true,
                    "searchable": false, "filterable": true, "sortable": true, "facetable": true},
                {"name": "Tags", "type": "Collection(Edm.String)", "key": false,
                    "retrievable": true, "searchable": true, "filterable": true,
                    "sortable": false, "facetable": true}
            ]})
        );
    }

    #[test]
    fn a_definition_that_breaks_a_rule_is_invalid() {
        let key = json!({"name": "Id", "type": "Edm.String", "key": true});
        for fields in [
            json!([]),
            json!([{"name": "Id", "type": "Edm.String"}]),
            json!([key, {"name": "Other", "type": "Edm.String", "key": true}]),
            json!([key, key]),
            json!([{"name": "Id", "type": "Edm.Int32", "key": true}]),
            json!([{"name": "Id", "type": "Edm.String", "key": true, "retrievable": false}]),
            json!([key, {"name": "Rating", "type": "Edm.Double", "searchable": true}]),
            json!([key, {"name": "Tags", "type": "Collection(Edm.String)", "sortable": true}]),
            json!([key, {"name": "Rating", "type": "Edm.Double", "filterable": "yes"}]),
            json!([key, {"name": "Rating"}]),
            json!([key, "Rating"]),
        ] {
            let read = read(&json!({"name": "hotels", "fields": fields}));
            assert!(
                matches!(read, Err(Problem::Invalid(_))),
                "{fields}: {read:?}"
            );
        }
    }

    #[test]
    fn a_feature_that_isnt_emulated_is_named() {
        let key = json!({"name": "Id", "type": "Edm.String", "key": true});
        for (definition, feature) in [
            (
                json!({"name": "hotels", "fields": [key], "suggesters": [{"name": "s"}]}),
                "the index property suggesters",
            ),
            (
                json!({"name": "hotels", "fields": [key, {"name": "Text", "type": "Edm.String", "analyzer": "en.lucene"}]}),
                "the field property analyzer",
            ),
            (
                json!({"name": "hotels", "fields": [key, {"name": "Text", "type": "Edm.String", "stored": false}]}),
                "the field property stored",
            ),
            (
                json!({"name": "hotels", "fields": [key, {"name": "Place", "type": "Edm.GeographyPoint"}]}),
                "the field type Edm.GeographyPoint",
            ),
        ] {
            assert_eq!(
                read(&definition).err(),
                Some(Problem::Unmodeled(feature.to_owned()))
            );
        }
    }

    #[test]
    fn names_follow_the_naming_rules() {
        for name in ["hotels", "1-hotel_index", "ab"] {
            assert!(valid_index_name(name), "{name}");
        }
        for name in [
            "",
            "a",
            "Hotels",
            "-hotels",
            "hotels--a",
            "hotels-_a",
            "a.b",
        ] {
            assert!(!valid_index_name(name), "{name}");
        }
        assert!(valid_field_name("Hotel_Id2"));
        for name in ["", "_Id", "2Id", "Hotel-Id", "azureSearchId"] {
            assert!(!valid_field_name(name), "{name}");
        }
    }
}
