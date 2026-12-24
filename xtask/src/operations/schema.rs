//! The schema of each kind of entry that a page's YAML file holds. A file groups its entries by
//! kind, then by the table of the page that shows them. Each type refuses a field it doesn't
//! declare and an entry without a field it requires.

use serde::Deserialize;
use serde_json::{Map, Value as Json};

use super::page::is_blank;
use super::yaml::{Node, Value};

/// The keys of a YAML file that hold entries, one for each kind.
pub(super) const KINDS: &[&str] = &["operations"];

/// A field's text, or its list of text where it has more than one paragraph.
#[derive(Debug, Deserialize)]
#[serde(untagged)]
#[expect(
    dead_code,
    reason = "the page links to these fields without showing them"
)]
enum Text {
    One(String),
    Many(Vec<String>),
}

/// An operation of a service: a request that it answers.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
#[expect(dead_code, reason = "the schema checks fields that no table shows")]
struct Operation {
    method: String,
    path: String,
    summary: String,
    status: Option<String>,
    behavior: Text,
    status_notes: Option<Text>,
    evidence: Option<Text>,
}

/// What a table's first column shows for the entry `node` of `kind`, or what the schema refuses.
pub(super) fn item(kind: &str, node: &Node) -> Result<String, String> {
    debug_assert_eq!(kind, "operations");
    let operation =
        Operation::deserialize(json("entry", node)?).map_err(|error| error.to_string())?;
    if [&operation.method, &operation.path]
        .iter()
        .any(|field| field.contains(['\n', '\r']))
    {
        return Err("`method` and `path` must each be one line of text".to_owned());
    }
    Ok(format!("`{} {}`", operation.method, operation.path))
}

/// The value of the field `name` as JSON, or why it has none: a field without a value, or a map
/// with a key twice.
fn json(name: &str, node: &Node) -> Result<Json, String> {
    Ok(match &node.value {
        Value::Scalar(text) if is_blank(text) => return Err(format!("`{name}` has no value")),
        Value::Scalar(text) => Json::String(text.clone()),
        Value::List(items) => Json::Array(
            items
                .iter()
                .map(|item| json(name, item))
                .collect::<Result<_, _>>()?,
        ),
        Value::Map(entries) => {
            let mut map = Map::new();
            for (key, value) in entries {
                let key = key.text().unwrap_or_default();
                if map.insert(key.to_owned(), json(key, value)?).is_some() {
                    return Err(format!("`{key}` appears twice"));
                }
            }
            Json::Object(map)
        }
    })
}
