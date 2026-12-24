//! The schema of each kind of entry that a page's YAML file holds. A file groups its entries by
//! kind, then by the table of the page that shows them. Each type refuses a field it doesn't
//! declare and an entry without a field it requires.

use std::fmt::Write as _;

use serde::Deserialize;
use serde_json::{Map, Value as Json};

use super::page::is_blank;
use super::yaml::{Node, Value};

/// The keys of a YAML file that hold entries, one for each kind.
pub(super) const KINDS: &[&str] = &["operations", "scenarios"];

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
    method: Methods,
    path: String,
    /// The `id` of an anchor before the operation, for links to it.
    anchor: Option<String>,
    /// Other methods and paths that the same entry covers.
    also: Option<Vec<Route>>,
    summary: String,
    status: Option<String>,
    behavior: Text,
    status_notes: Option<Text>,
    evidence: Option<Text>,
}

/// An operation's method, or each of the methods that reach it.
#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum Methods {
    One(String),
    Many(Vec<String>),
}

/// A further method and path of an operation.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Route {
    method: String,
    path: String,
}

/// A scenario: a local check, or a validation that's still open.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
#[expect(dead_code, reason = "the schema checks fields that no table shows")]
struct Scenario {
    #[serde(rename = "scenario")]
    name: String,
    summary: String,
    status: Option<String>,
    /// The scenario in full, where the page shows it shortened.
    in_full: Option<String>,
    local_check: Option<Text>,
    open_validation: Option<Text>,
}

/// What a table's first column shows for the entry `node` of `kind`, or what the schema refuses.
pub(super) fn item(kind: &str, node: &Node) -> Result<String, String> {
    let json = json("entry", node)?;
    let item = match kind {
        "operations" => {
            let operation = Operation::deserialize(json).map_err(|error| error.to_string())?;
            return operation.one_line().map(|()| operation.item());
        }
        "scenarios" => Scenario::deserialize(json).map(|scenario| scenario.name),
        _ => return Err(format!("`{kind}` has no schema")),
    };
    item.map_err(|error| error.to_string())
}

impl Operation {
    /// Refuses a method or path that would split the table row.
    fn one_line(&self) -> Result<(), String> {
        let methods = match &self.method {
            Methods::One(method) => std::slice::from_ref(method),
            Methods::Many(methods) => methods,
        };
        let routes = self.also.iter().flatten();
        let split = methods
            .iter()
            .chain([&self.path])
            .chain(routes.flat_map(|route| [&route.method, &route.path]))
            .any(|field| field.contains(['\n', '\r']));
        if split {
            return Err("`method` and `path` must each be one line of text".to_owned());
        }
        Ok(())
    }

    fn item(self) -> String {
        let methods = match self.method {
            Methods::One(method) => format!("`{method}`"),
            Methods::Many(methods) => {
                let spans: Vec<String> = methods.iter().map(|one| format!("`{one}`")).collect();
                spans.join(" and ")
            }
        };
        let anchor = self
            .anchor
            .map(|id| format!("<a id=\"{id}\"></a>"))
            .unwrap_or_default();
        // One method shares a code span with its path; a list of them leads into the last one.
        let mut item = match methods.rsplit_once(' ') {
            Some((earlier, last)) => {
                format!(
                    "{anchor}{earlier} `{} {}`",
                    last.trim_matches('`'),
                    self.path
                )
            }
            None => format!("{anchor}`{} {}`", methods.trim_matches('`'), self.path),
        };
        for route in self.also.unwrap_or_default() {
            let _ = write!(item, ", `{} {}`", route.method, route.path);
        }
        item
    }
}

/// The value of the field `name` as JSON, or why it has none: a field without a value, or a map
/// with a key twice.
fn json(name: &str, node: &Node) -> Result<Json, String> {
    Ok(match &node.value {
        Value::Scalar(text) if is_blank(text) => return Err(format!("`{name}` has no value")),
        Value::Scalar(text) => Json::String(text.clone()),
        Value::List(items) if items.is_empty() => return Err(format!("`{name}` has no value")),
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
