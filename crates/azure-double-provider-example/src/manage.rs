//! The example provider's management operations, which list, show, set, and delete the items in
//! its store. They exist to test the management API.

use azure_double_provider::http::Method;
use azure_double_provider::serde_json::{Map, Value};
use azure_double_provider::{
    Field, Kind, Manage, ManagementError, Operation, Output, Record, Reply,
};
use azure_double_state::{Precondition, PreconditionFailed, Store, Version};

const LIST: &str = "item-list";
const SHOW: &str = "item-show";
const SET: &str = "item-set";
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

const ITEM: &[Field] = &[NAME, VALUE];

/// The four operations, in the order the reference, the help, and the portal list them.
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

fn record(name: &str, value: &str, version: Version) -> Record {
    let mut fields = Map::new();
    fields.insert(NAME.name.to_owned(), Value::from(name));
    fields.insert(VALUE.name.to_owned(), Value::from(value));
    Record {
        fields,
        version: Some(version.get()),
    }
}

fn check_name(name: &str) -> Result<(), ManagementError> {
    let valid = (1..=63).contains(&name.len())
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-');
    if valid {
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
