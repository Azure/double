//! The index operations of the pinned `search.json`, each index kept with its documents in one
//! versioned entry.

use std::collections::BTreeMap;
use std::sync::Arc;

use azure_double_provider::http::StatusCode;
use azure_double_provider::{Response, response};
use azure_double_state::{Precondition, Store};
use serde_json::{Map, Value, json};

use crate::schema::{PROPERTIES, Schema};
use crate::wire::{Problem, empty};

/// A stored document: a value for every field of its index.
pub(crate) type Document = Map<String, Value>;

/// One index and its documents.
#[derive(Clone, Debug)]
pub(crate) struct Index {
    pub(crate) schema: Arc<Schema>,
    /// The documents, by key. A batch copies the map and shares the documents it doesn't change.
    pub(crate) documents: BTreeMap<String, Arc<Document>>,
}

/// `Indexes_Create`: stores the index that `body` defines and answers with its definition.
pub(crate) fn create(indexes: &Store<Index>, body: &[u8]) -> Result<Response, Problem> {
    let schema = Schema::read(body)?;
    let name = schema.name.clone();
    let definition = Value::Object(schema.definition());
    let index = Index {
        schema: Arc::new(schema),
        documents: BTreeMap::new(),
    };
    Ok(match indexes.put(&name, index, Precondition::Absent) {
        Ok(_) => response::json(StatusCode::CREATED, &definition),
        Err(_) => response::error(
            StatusCode::CONFLICT,
            "",
            &format!("The index '{name}' already exists."),
        ),
    })
}

/// `Indexes_List`: every index. With `$select`, each keeps only the properties it names, as
/// `GetIndexNames` asks for `name` alone.
pub(crate) fn list(indexes: &Store<Index>, select: Option<&str>) -> Result<Response, Problem> {
    let selected: Option<Vec<&str>> = select
        .filter(|select| !matches!(select.trim(), "" | "*"))
        .map(|select| select.split(',').map(str::trim).collect());
    if let Some(name) = selected
        .iter()
        .flatten()
        .find(|name| !PROPERTIES.contains(name))
    {
        return Err(Problem::Unmodeled(format!("the index property {name}")));
    }
    let value: Vec<Value> = indexes
        .snapshot()
        .iter()
        .map(|(_, entry)| {
            let mut definition = entry.value.schema.definition();
            if let Some(names) = &selected {
                definition.retain(|property, _| names.contains(&property.as_str()));
            }
            Value::Object(definition)
        })
        .collect();
    Ok(response::json(StatusCode::OK, &json!({ "value": value })))
}

/// `Indexes_Get`: the definition of the index `name`.
pub(crate) fn get(indexes: &Store<Index>, name: &str) -> Result<Response, Problem> {
    let entry = indexes.get(name).ok_or(Problem::NotFound)?;
    let definition = Value::Object(entry.value.schema.definition());
    Ok(response::json(StatusCode::OK, &definition))
}

/// `Indexes_Delete`: removes the index `name` and its documents.
pub(crate) fn delete(indexes: &Store<Index>, name: &str) -> Result<Response, Problem> {
    match indexes.delete(name, Precondition::None) {
        Ok(true) => Ok(empty(StatusCode::NO_CONTENT)),
        _ => Err(Problem::NotFound),
    }
}
