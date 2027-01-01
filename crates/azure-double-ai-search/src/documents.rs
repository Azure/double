//! Documents: `Documents_Index`, `Documents_Get`, and `Documents_Count` of the pinned
//! `search.json`.

use std::sync::Arc;

use azure_double_provider::http::StatusCode;
use azure_double_provider::{Response, response};
use azure_double_state::{Precondition, Store};
use serde_json::{Map, Value, json};

use crate::indexes::{Document, Index};
use crate::schema::{Field, Schema, check_modeled};
use crate::wire::Problem;

/// The property of an indexing action that names what it does.
const ACTION: &str = "@search.action";

/// The most actions a batch can have, as
/// [Service limits](https://learn.microsoft.com/azure/search/search-limits-quotas-capacity#api-request-limits)
/// gives.
const MAX_ACTIONS: usize = 1000;

/// What an indexing action does, an `IndexActionType` of `search.json`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Upload,
    Merge,
    MergeOrUpload,
    Delete,
}

/// One indexing action, checked against the index's fields.
struct Change {
    action: Action,
    key: String,
    /// The fields that the action carries, in the form that a document stores.
    fields: Document,
}

/// `Documents_Index`: applies each action of the batch in `body` to the index `name`, in order
/// and in one write, and answers with an `IndexingResult` for each.
///
/// A batch of more than 1,000 actions is `413`, and none of its actions applies, as
/// [Load data into a search index](https://learn.microsoft.com/azure/search/search-how-to-load-search-index)
/// gives.
///
/// A merge into a document that doesn't exist fails alone, and the answer is then
/// `207 Multi-Status`, as `IndexingTests/ThrowsWhenMergingWithNewKey.json` in
/// Azure/azure-sdk-assets at `8d072f6f7c0b92076a4aa14add7f0be23b48ff15` records. An action that
/// can't be read fails the whole request, as `IndexingTests/ThrowsOnInvalidDocument.json` there
/// records for one without a key.
pub(crate) fn index(indexes: &Store<Index>, name: &str, body: &[u8]) -> Result<Response, Problem> {
    let batch: Map<String, Value> = serde_json::from_slice(body).unwrap_or_default();
    check_modeled(&batch, &["value"], "batch")?;
    let Some(Value::Array(actions)) = batch.get("value") else {
        return Err(Problem::Invalid(
            "The request body must be a JSON object whose value is an array of indexing actions."
                .to_owned(),
        ));
    };
    if actions.len() > MAX_ACTIONS {
        return Err(Problem::TooLarge(format!(
            "The batch has {} indexing actions. A batch can have up to 1,000.",
            actions.len()
        )));
    }
    loop {
        let entry = indexes.get(name).ok_or(Problem::NotFound)?;
        let mut index = (*entry.value).clone();
        let changes: Vec<Change> = actions
            .iter()
            .map(|action| read(&index.schema, action))
            .collect::<Result<_, _>>()?;
        let results: Vec<(String, StatusCode)> = changes
            .into_iter()
            .map(|change| (change.key.clone(), apply(&mut index, change)))
            .collect();
        // Another request changed the index, so the batch applies to what it is now.
        if indexes
            .put(name, index, Precondition::Matches(entry.version))
            .is_err()
        {
            continue;
        }
        return Ok(answer(&results));
    }
}

/// Reads one indexing action against `schema`.
fn read(schema: &Schema, action: &Value) -> Result<Change, Problem> {
    let missing_key = || Problem::MissingKey(schema.key.clone());
    let sent = action.as_object().ok_or_else(missing_key)?;
    let key = sent
        .get(&schema.key)
        .and_then(Value::as_str)
        .ok_or_else(missing_key)?;
    if !valid_key(key) {
        return Err(Problem::Invalid(format!(
            "'{key}' isn't a document key. Use up to 1,024 letters, digits, dashes, underscores, and equal signs, and don't start with an underscore."
        )));
    }
    let action = match sent.get(ACTION) {
        None | Some(Value::Null) => Action::Upload,
        Some(Value::String(name)) if name == "upload" => Action::Upload,
        Some(Value::String(name)) if name == "merge" => Action::Merge,
        Some(Value::String(name)) if name == "mergeOrUpload" => Action::MergeOrUpload,
        Some(Value::String(name)) if name == "delete" => Action::Delete,
        Some(_) => {
            return Err(Problem::Invalid(format!(
                "{ACTION} must be upload, merge, mergeOrUpload, or delete."
            )));
        }
    };
    let mut fields = Document::new();
    // A delete reads only the key.
    if action != Action::Delete {
        for (name, value) in sent.iter().filter(|(name, _)| *name != ACTION) {
            let field = schema
                .fields
                .iter()
                .find(|field| field.name == *name)
                .ok_or_else(|| {
                    Problem::Invalid(format!(
                        "The property '{name}' does not exist on type 'search.documentFields'."
                    ))
                })?;
            fields.insert(name.clone(), field.kind.store(name, value)?);
        }
    }
    Ok(Change {
        action,
        key: key.to_owned(),
        fields,
    })
}

/// Applies `change` to `index` and returns its `statusCode`, which `search.json` gives as 201 for
/// a created document and 200 for a changed or deleted one.
fn apply(index: &mut Index, change: Change) -> StatusCode {
    let Change {
        action,
        key,
        fields,
    } = change;
    let stored = index.documents.get_mut(&key);
    let status = match (action, stored) {
        (Action::Delete, _) => {
            index.documents.remove(&key);
            return StatusCode::OK;
        }
        (Action::Merge, None) => return StatusCode::NOT_FOUND,
        (Action::Merge | Action::MergeOrUpload, Some(document)) => {
            Arc::make_mut(document).extend(fields);
            return StatusCode::OK;
        }
        (Action::Upload, Some(_)) => StatusCode::OK,
        (Action::Upload | Action::MergeOrUpload, None) => StatusCode::CREATED,
    };
    let mut document: Document = index
        .schema
        .fields
        .iter()
        .map(|field| (field.name.clone(), field.kind.absent()))
        .collect();
    document.extend(fields);
    index.documents.insert(key, Arc::new(document));
    status
}

/// The answer to a batch: one `IndexingResult` for each action.
fn answer(results: &[(String, StatusCode)]) -> Response {
    let value: Vec<Value> = results
        .iter()
        .map(|(key, status)| {
            json!({
                "key": key,
                "status": status.is_success(),
                "errorMessage": (!status.is_success()).then_some("Document not found."),
                "statusCode": status.as_u16(),
            })
        })
        .collect();
    let status = if results.iter().all(|(_, status)| status.is_success()) {
        StatusCode::OK
    } else {
        StatusCode::MULTI_STATUS
    };
    response::json(status, &json!({ "value": value }))
}

/// Whether `key` follows the
/// [naming rules](https://learn.microsoft.com/rest/api/searchservice/naming-rules) for a document
/// key.
fn valid_key(key: &str) -> bool {
    (1..=1024).contains(&key.len())
        && !key.starts_with('_')
        && key
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'='))
}

/// `document` with only `fields`.
pub(crate) fn project(document: &Document, fields: &[&Field]) -> Document {
    fields
        .iter()
        .filter_map(|field| document.get_key_value(&field.name))
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect()
}

/// `Documents_Get`: the document `key` of the index `name`, with the fields that `$select` names
/// or every retrievable one.
pub(crate) fn get(
    indexes: &Store<Index>,
    name: &str,
    key: &str,
    select: Option<&str>,
) -> Result<Response, Problem> {
    let entry = indexes.get(name).ok_or(Problem::NotFound)?;
    let fields = entry.value.schema.select(select)?;
    let document = entry.value.documents.get(key).ok_or(Problem::NotFound)?;
    let document = Value::Object(project(document, &fields));
    Ok(response::json(StatusCode::OK, &document))
}

/// `Documents_Count`: the number of documents in the index `name`, as the plain number that the
/// `SearchIndexCountDocuments.json` example shows.
pub(crate) fn count(indexes: &Store<Index>, name: &str) -> Result<Response, Problem> {
    let entry = indexes.get(name).ok_or(Problem::NotFound)?;
    let count = Value::from(entry.value.documents.len());
    Ok(response::json(StatusCode::OK, &count))
}

#[cfg(test)]
mod tests {
    use super::valid_key;

    #[test]
    fn a_key_follows_the_naming_rules() {
        for key in ["1", "a-b_c=", &"a".repeat(1024)] {
            assert!(valid_key(key), "{key}");
        }
        for key in ["", "_a", "a b", "a/b", &"a".repeat(1025)] {
            assert!(!valid_key(key), "{key}");
        }
    }
}
