//! The schema of each kind of entry that a page's YAML file holds. A file groups its entries by
//! kind, then by the table of the page that shows them. Each type refuses a field it doesn't
//! declare and an entry without a field it requires.

use std::fmt::Write as _;

use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value as Json};

use super::page::is_blank;
use super::yaml::{Node, Value};

/// The keys of a YAML file that hold entries, one for each kind.
pub(super) const KINDS: &[&str] = &[
    "operations",
    "cases",
    "behaviors",
    "scenarios",
    "clients",
    "settings",
    "dependencies",
    "contributions",
];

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

/// An operation of a service: a request that it answers. It has a `method` and `path`, a `name`,
/// or both.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
#[expect(dead_code, reason = "the schema checks fields that no table shows")]
struct Operation {
    method: Option<Methods>,
    path: Option<String>,
    name: Option<String>,
    /// An example of the request.
    request: Option<String>,
    /// The `id` of an anchor before the operation, for links to it.
    anchor: Option<String>,
    /// Other methods and paths that the same entry covers.
    also: Option<Vec<Route>>,
    summary: String,
    status: Option<String>,
    note: Option<String>,
    behavior: Option<Text>,
    status_notes: Option<Text>,
    evidence: Option<Text>,
    documentation: Option<Text>,
    in_full: Option<String>,
    plane: Option<Text>,
    source: Option<Text>,
}

/// An operation's method, or each of the methods that reach it.
#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum Methods {
    One(String),
    Many(Vec<String>),
}

/// A method and path of an operation.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Route {
    pub(super) method: String,
    pub(super) path: String,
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
    note: Option<String>,
    /// The scenario in full, where the page shows it shortened.
    in_full: Option<String>,
    behavior: Option<Text>,
    source: Option<Text>,
    local_check: Option<Text>,
    open_validation: Option<Text>,
    test: Option<Text>,
    assertion: Option<Text>,
}

/// A request and what answers it, such as an example of a query.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
#[expect(dead_code, reason = "the schema checks fields that no table shows")]
struct Case {
    request: String,
    summary: String,
    in_full: Option<String>,
    answer: Option<Text>,
    source: Option<Text>,
}

/// A behavior that a coverage table reports.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
#[expect(dead_code, reason = "the schema checks fields that no table shows")]
struct Behavior {
    #[serde(rename = "behavior")]
    name: String,
    summary: String,
    status: Option<String>,
    note: Option<String>,
    in_full: Option<String>,
    evidence: Option<Text>,
    contract: Option<Text>,
    assertion: Option<Text>,
    scope: Option<Text>,
    azure_validation: Option<Text>,
    coverage: Option<Text>,
    detail: Option<Text>,
    implementation: Option<Text>,
    source: Option<Text>,
    released_client: Option<Text>,
}

/// A client, or a package of one, that reaches the service.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
#[expect(dead_code, reason = "the schema checks fields that no table shows")]
struct Client {
    name: String,
    summary: String,
    in_full: Option<String>,
    version: Option<Text>,
    setting: Option<Text>,
    request: Option<Text>,
    source: Option<Text>,
}

/// A setting, such as an environment variable or a property of a resource.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
#[expect(dead_code, reason = "the schema checks fields that no table shows")]
struct Setting {
    name: String,
    summary: String,
    meaning: Option<Text>,
    in_full: Option<String>,
    values: Option<Text>,
    challenge_resource: Option<Text>,
    default_verification: Option<Text>,
}

/// A package that the service's provider, portal or client tests use.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
#[expect(dead_code, reason = "the schema checks fields that no table shows")]
struct Dependency {
    #[serde(rename = "dependency")]
    name: String,
    summary: String,
    #[serde(rename = "use")]
    purpose: Text,
}

/// A contribution of an extension that a page's local host accepts.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
#[expect(dead_code, reason = "the schema checks fields that no table shows")]
struct Contribution {
    #[serde(rename = "contribution")]
    name: String,
    summary: String,
    /// The target that it contributes to.
    target: Text,
    /// What the host gives it.
    context: Text,
}

/// The entry `node` as a `T`, or what `T`'s schema refuses.
pub(super) fn entry<T: DeserializeOwned>(node: &Node) -> Result<T, String> {
    T::deserialize(json("entry", node)?).map_err(|error| error.to_string())
}

/// What a table's first column shows for the entry `node` of `kind`, with the methods and paths of
/// an operation, or what the schema refuses.
pub(super) fn item(kind: &str, node: &Node) -> Result<(String, Vec<Route>), String> {
    let json = json("entry", node)?;
    let mut routes = Vec::new();
    let item = match kind {
        "operations" => {
            let operation = Operation::deserialize(json).map_err(|error| error.to_string())?;
            let (item, listed) = operation.item()?;
            routes = listed;
            Ok(item)
        }
        "cases" => shown(Case::deserialize(json).map(|case| case.request)),
        "behaviors" => shown(Behavior::deserialize(json).map(|behavior| behavior.name)),
        "scenarios" => shown(Scenario::deserialize(json).map(|scenario| scenario.name)),
        "clients" => shown(Client::deserialize(json).map(|client| client.name)),
        "settings" => shown(Setting::deserialize(json).map(|setting| setting.name)),
        "dependencies" => shown(Dependency::deserialize(json).map(|dependency| dependency.name)),
        "contributions" => {
            shown(Contribution::deserialize(json).map(|contribution| contribution.name))
        }
        _ => return Err(format!("`{kind}` has no schema")),
    }?;
    // A second line would split the table row.
    if item.contains(['\n', '\r']) {
        return Err("what the first column shows must be one line of text".to_owned());
    }
    Ok((item, routes))
}

fn shown(item: Result<String, serde_json::Error>) -> Result<String, String> {
    item.map_err(|error| error.to_string())
}

impl Operation {
    /// The method and path, followed by the name when the operation has one, or the name as
    /// written when it has neither. Each method and path comes with it, those in `also` last.
    fn item(self) -> Result<(String, Vec<Route>), String> {
        let (methods, path) = match (self.method, self.path, &self.name) {
            (Some(methods), Some(path), _) => (methods, path),
            (None, None, Some(name)) if self.anchor.is_none() && self.also.is_none() => {
                return Ok((name.clone(), Vec::new()));
            }
            _ => {
                return Err("an operation needs a `method` and `path`, or only a `name`".to_owned());
            }
        };
        let methods = match methods {
            Methods::One(method) => vec![method],
            Methods::Many(methods) => methods,
        };
        // The last method shares a code span with the path.
        let (last, others) = methods.split_last().ok_or("`method` lists no method")?;
        let mut item = self
            .anchor
            .map(|id| format!("<a id=\"{id}\"></a>"))
            .unwrap_or_default();
        if !others.is_empty() {
            let spans: Vec<String> = others.iter().map(|one| format!("`{one}`")).collect();
            let _ = write!(item, "{} and ", spans.join(", "));
        }
        let _ = write!(item, "`{last} {path}`");
        let also = self.also.unwrap_or_default();
        for route in &also {
            let _ = write!(item, ", `{} {}`", route.method, route.path);
        }
        if let Some(name) = self.name {
            let _ = write!(item, " (`{name}`)");
        }
        let own = methods.into_iter().map(|method| Route {
            method,
            path: path.clone(),
        });
        Ok((item, own.chain(also).collect()))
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
