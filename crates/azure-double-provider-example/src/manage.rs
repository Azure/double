//! The example provider's management operations, which list, show, set, import, and delete the
//! items in its store. They exist to test the management API.

use azure_double_provider::http::{Method, StatusCode};
use azure_double_provider::serde_json::{Map, Value};
use azure_double_provider::{
    Field, Kind, Manage, ManagementError, Operation, Output, Record, Reply,
};
use azure_double_state::{Precondition, PreconditionFailed, Store, Version};

const LIST: &str = "item-list";
const SHOW: &str = "item-show";
const SET: &str = "item-set";
const IMPORT: &str = "item-import";
const DELETE: &str = "item-delete";

const NAME: Field = Field {
    name: "name",
    kind: Kind::Text,
    required: true,
    summary: "The item's name: 1 to 63 letters, digits, and hyphens.",
};

const VALUE: Field = Field {
    name: "value",
    kind: Kind::Text,
    required: true,
    summary: "The item's value.",
};

/// An output-only field: the item's value split on spaces, as a JSON array. It exists so this
/// layer's management API and command line are each exercised with a declared `Kind::List`
/// output field, the way an input field can't be (see `an_input_field_cannot_be_a_list`).
const TAGS: Field = Field {
    name: "tags",
    kind: Kind::List,
    required: false,
    summary: "The item's value split on spaces, as a JSON array.",
};

const ITEM: &[Field] = &[NAME, VALUE, TAGS];

const ITEMS: Field = Field {
    name: "items",
    kind: Kind::Document,
    required: true,
    summary: "The items to create, as a JSON object that maps each name to its value, such as {\"alpha\": \"blue\"}.",
};

/// The operations, in the order the reference, the help, and the portal list them.
pub(crate) fn operations() -> Vec<Operation> {
    vec![
        Operation {
            id: LIST,
            summary: "List the example items.",
            noun: "example item",
            verb: "list",
            method: Method::GET,
            path: "/example/items",
            input: &[],
            output: Output::List(ITEM),
        },
        Operation {
            id: SHOW,
            summary: "Show one example item.",
            noun: "example item",
            verb: "show",
            method: Method::GET,
            path: "/example/items/{name}",
            input: &[NAME],
            output: Output::Item(ITEM),
        },
        Operation {
            id: SET,
            summary: "Create an example item, or change one at the version you read.",
            noun: "example item",
            verb: "set",
            method: Method::PUT,
            path: "/example/items/{name}",
            input: &[NAME, VALUE],
            output: Output::Item(ITEM),
        },
        Operation {
            id: IMPORT,
            summary: "Create several example items at once from a JSON file.",
            noun: "example item",
            verb: "import",
            method: Method::POST,
            path: "/example/items",
            input: &[ITEMS],
            output: Output::List(ITEM),
        },
        Operation {
            id: DELETE,
            summary: "Delete an example item at the version you read.",
            noun: "example item",
            verb: "delete",
            method: Method::DELETE,
            path: "/example/items/{name}",
            input: &[NAME],
            output: Output::Nothing,
        },
    ]
}

/// Runs one of the operations against `items`.
pub(crate) fn run(items: &Store<String>, call: &Manage<'_>) -> Result<Reply, ManagementError> {
    if call.operation == LIST {
        let records = items
            .snapshot()
            .iter()
            .map(|(name, item)| record(name, &item.value, item.version))
            .collect();
        return Ok(Reply::List(records));
    }
    if call.operation == IMPORT {
        return import(items, call);
    }
    let name = call.text(NAME.name).unwrap_or_default();
    check_name(name)?;
    match call.operation {
        SHOW => items
            .get(name)
            .map(|item| Reply::Item(record(name, &item.value, item.version)))
            .ok_or_else(|| missing(name)),
        SET => {
            let value = call.text(VALUE.name).unwrap_or_default();
            // Without If-Match, a set only creates, so it can't overwrite a change it never saw.
            let precondition = call.if_match.map_or(Precondition::Absent, |version| {
                Precondition::Matches(Version::new(version))
            });
            let version = items
                .put(name, value.to_owned(), precondition)
                .map_err(|failed| stale(name, call.if_match, failed))?;
            Ok(Reply::Item(record(name, value, version)))
        }
        // DELETE, the only other operation.
        _ => {
            let Some(version) = call.if_match else {
                let current = items.get(name).ok_or_else(|| missing(name))?;
                return Err(ManagementError::stale(
                    &target(name),
                    None,
                    Some(current.version.get()),
                ));
            };
            items
                .delete(name, Precondition::Matches(Version::new(version)))
                .map_err(|failed| stale(name, call.if_match, failed))?;
            Ok(Reply::Nothing)
        }
    }
}

/// Creates every item in the document, or none when one is invalid or already exists. The store
/// has no transaction across items, so an item that another call creates while the import runs
/// stops it, and the error names the items it already created.
fn import(items: &Store<String>, call: &Manage<'_>) -> Result<Reply, ManagementError> {
    if call.if_match.is_some() {
        return Err(ManagementError::invalid_input(
            "'azure-double example item import' only creates items, so it takes no If-Match. To change an item, run 'azure-double example item set --name <name> --value <text> --if-match <etag>'.",
        ));
    }
    let empty = Map::new();
    let document = call.document(ITEMS.name).unwrap_or(&empty);
    let mut entries = Vec::new();
    for (name, value) in document {
        check_name(name)?;
        let Some(value) = value.as_str() else {
            return Err(ManagementError::invalid_input(format!(
                "Item '{name}' needs a text value in the file, such as \"{name}\": \"blue\"."
            )));
        };
        if let Some(current) = items.get(name) {
            return Err(taken(name, current.version, &[]));
        }
        entries.push((name.as_str(), value));
    }
    let mut records = Vec::new();
    let mut created = Vec::new();
    for (name, value) in entries {
        let version = items
            .put(name, value.to_owned(), Precondition::Absent)
            .map_err(|failed| {
                let current = failed.current.unwrap_or_else(|| Version::new(0));
                taken(name, current, &created)
            })?;
        created.push(name);
        records.push(record(name, value, version));
    }
    Ok(Reply::List(records))
}

/// The error for an import that names an item that already exists.
fn taken(name: &str, version: Version, created: &[&str]) -> ManagementError {
    let outcome = if created.is_empty() {
        "so the import created nothing".to_owned()
    } else {
        format!(
            "so the import stopped after creating {}",
            created.join(", ")
        )
    };
    ManagementError::new(
        StatusCode::CONFLICT,
        "AlreadyExists",
        format!(
            "Item '{name}' already exists, {outcome}. Leave it out of the file, or change it with 'azure-double example item set --name {name} --value <text> --if-match {}'.",
            version.get()
        ),
    )
}

fn record(name: &str, value: &str, version: Version) -> Record {
    let mut fields = Map::new();
    fields.insert(NAME.name.to_owned(), Value::from(name));
    fields.insert(VALUE.name.to_owned(), Value::from(value));
    let tags: Vec<Value> = value
        .split(' ')
        .filter(|word| !word.is_empty())
        .map(Value::from)
        .collect();
    fields.insert(TAGS.name.to_owned(), Value::from(tags));
    Record {
        fields,
        version: Some(version.get()),
    }
}

/// Whether `name` is a valid item name: 1 to 63 letters, digits, and hyphens.
pub(crate) fn valid_name(name: &str) -> bool {
    (1..=63).contains(&name.len())
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
}

fn check_name(name: &str) -> Result<(), ManagementError> {
    if valid_name(name) {
        Ok(())
    } else {
        Err(ManagementError::invalid_input(format!(
            "Item name '{name}' isn't valid. Use 1 to 63 letters, digits, and hyphens, such as 'alpha'."
        )))
    }
}

fn target(name: &str) -> String {
    format!("Item '{name}'")
}

fn missing(name: &str) -> ManagementError {
    ManagementError::not_found(format!(
        "Item '{name}' doesn't exist. Run 'azure-double example item list' to see the items, or create it with 'azure-double example item set --name {name} --value <text>'."
    ))
}

fn stale(name: &str, sent: Option<u64>, failed: PreconditionFailed) -> ManagementError {
    ManagementError::stale(&target(name), sent, failed.current.map(Version::get))
}

#[cfg(test)]
mod tests {
    use azure_double_provider::serde_json::json;

    use super::*;

    fn call<'a>(
        operation: &'static str,
        input: &'a Map<String, Value>,
        if_match: Option<u64>,
    ) -> Manage<'a> {
        Manage {
            operation,
            input,
            if_match,
            origins: Box::leak(Box::default()),
        }
    }

    fn input(value: Value) -> Map<String, Value> {
        match value {
            Value::Object(map) => map,
            _ => Map::new(),
        }
    }

    #[test]
    fn a_set_without_a_version_only_creates() {
        let items = Store::new();
        let alpha = input(json!({ "name": "alpha", "value": "blue" }));
        let created = run(&items, &call(SET, &alpha, None)).expect("the set creates");
        assert_eq!(
            created,
            Reply::Item(record("alpha", "blue", Version::new(1)))
        );
        let again = run(&items, &call(SET, &alpha, None)).expect_err("the item exists");
        assert_eq!(again.code, "VersionRequired");
        let changed = run(&items, &call(SET, &alpha, Some(1))).expect("version 1 is current");
        assert_eq!(
            changed,
            Reply::Item(record("alpha", "blue", Version::new(2)))
        );
        let stale = run(&items, &call(SET, &alpha, Some(1))).expect_err("version 1 is stale");
        assert_eq!(
            (stale.code, stale.status.as_u16()),
            ("PreconditionFailed", 412)
        );
    }

    #[test]
    fn a_delete_needs_the_current_version() {
        let items = Store::new();
        let alpha = input(json!({ "name": "alpha", "value": "blue" }));
        run(&items, &call(SET, &alpha, None)).expect("the set creates");
        let name = input(json!({ "name": "alpha" }));
        assert_eq!(
            run(&items, &call(DELETE, &name, None))
                .expect_err("no version")
                .code,
            "VersionRequired"
        );
        assert_eq!(
            run(&items, &call(DELETE, &name, Some(2)))
                .expect_err("stale")
                .code,
            "PreconditionFailed"
        );
        assert_eq!(
            run(&items, &call(DELETE, &name, Some(1))),
            Ok(Reply::Nothing)
        );
        assert_eq!(
            run(&items, &call(DELETE, &name, None))
                .expect_err("gone")
                .code,
            "NotFound"
        );
        assert_eq!(
            run(&items, &call(LIST, &Map::new(), None)),
            Ok(Reply::List(Vec::new()))
        );
    }

    #[test]
    fn an_import_creates_every_item_or_none() {
        let items = Store::new();
        let alpha = input(json!({ "name": "alpha", "value": "blue" }));
        run(&items, &call(SET, &alpha, None)).expect("the set creates");
        let taken = input(json!({ "items": { "beta": "red", "alpha": "x" } }));
        let error = run(&items, &call(IMPORT, &taken, None)).expect_err("alpha exists");
        assert_eq!((error.code, error.status.as_u16()), ("AlreadyExists", 409));
        assert!(
            error.message.contains("created nothing"),
            "{}",
            error.message
        );
        assert!(items.get("beta").is_none());
        let bad = input(json!({ "items": { "gamma": 5 } }));
        let error = run(&items, &call(IMPORT, &bad, None)).expect_err("not text");
        assert_eq!(error.code, "InvalidInput");
        let error = run(&items, &call(IMPORT, &bad, Some(1))).expect_err("no If-Match");
        assert_eq!(error.code, "InvalidInput");
        let fresh = input(json!({ "items": { "beta": "red", "gamma": "gold" } }));
        assert_eq!(
            run(&items, &call(IMPORT, &fresh, None)),
            Ok(Reply::List(vec![
                record("beta", "red", Version::new(2)),
                record("gamma", "gold", Version::new(3)),
            ]))
        );
    }

    #[test]
    fn names_are_checked_before_the_store() {
        let items = Store::new();
        for name in ["", "a b", &"a".repeat(64)] {
            let bad = input(json!({ "name": name }));
            let error = run(&items, &call(SHOW, &bad, None)).expect_err("the name is invalid");
            assert_eq!(error.code, "InvalidInput", "{name:?}");
        }
        let missing = run(
            &items,
            &call(SHOW, &input(json!({ "name": "ghost" })), None),
        );
        assert_eq!(missing.expect_err("no such item").code, "NotFound");
    }
}
