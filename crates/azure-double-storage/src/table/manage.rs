//! Local management of tables and entities identified by their partition and row keys.

use azure_double_provider::http::{Method, StatusCode};
use azure_double_provider::{
    Field, Kind, Manage, ManagementError, Operation, Output, Record, Reply,
};
use azure_double_state::{Precondition, Store, Version};
use serde_json::{Map, Value};

use super::{Table, TableService, entity_key, prepare, table_key, valid_key, valid_name};
use crate::accounts::{ACCOUNT_VERSION, NAME};

const LIST: &str = "storage-table-list";
pub(crate) const CREATE: &str = "storage-table-create";
const DELETE: &str = "storage-table-delete";
const SHOW: &str = "storage-entity-show";
pub(crate) const INSERT: &str = "storage-entity-insert";
const REMOVE: &str = "storage-entity-delete";

const TABLE: Field = Field {
    name: "table",
    kind: Kind::Text,
    required: true,
    summary: "A table name with 3 to 63 letters and digits, starting with a letter, other than Tables.",
};
const GENERATION: Field = Field {
    name: "tableVersion",
    kind: Kind::Text,
    required: true,
    summary: "The number inside the listed table's quoted ETag.",
};
const PARTITION: Field = Field {
    name: "partition",
    kind: Kind::Text,
    required: true,
    summary: "The partition key.",
};
const ROW: Field = Field {
    name: "row",
    kind: Kind::Text,
    required: true,
    summary: "The row key within this partition.",
};
const PROPERTIES: Field = Field {
    name: "properties",
    kind: Kind::Document,
    required: true,
    summary: "The string and Boolean properties to store, without the keys or timestamp.",
};
const ENTITY: Field = Field {
    name: "entity",
    kind: Kind::Document,
    required: true,
    summary: "The stored properties with their keys and service timestamp.",
};
const KEYS: &[Field] = &[NAME, TABLE, ACCOUNT_VERSION, GENERATION, PARTITION, ROW];

pub(crate) fn operations() -> Vec<Operation> {
    let table = "/storage/accounts/{name}/tables/{table}";
    let entity = "/storage/accounts/{name}/tables/{table}/entity";
    vec![
        Operation {
            id: LIST,
            summary: "List the tables in a storage account.",
            noun: "storage table",
            verb: "list",
            method: Method::GET,
            path: "/storage/accounts/{name}/tables",
            input: &[NAME, ACCOUNT_VERSION],
            output: Output::List(&[TABLE]),
        },
        Operation {
            id: CREATE,
            summary: "Create an empty table.",
            noun: "storage table",
            verb: "create",
            method: Method::PUT,
            path: table,
            input: &[NAME, TABLE, ACCOUNT_VERSION],
            output: Output::Item(&[TABLE]),
        },
        Operation {
            id: DELETE,
            summary: "Delete a table and every entity in it at the listed table version.",
            noun: "storage table",
            verb: "delete",
            method: Method::DELETE,
            path: table,
            input: &[NAME, TABLE, ACCOUNT_VERSION],
            output: Output::Nothing,
        },
        Operation {
            id: SHOW,
            summary: "Find an entity by its partition and row keys.",
            noun: "storage entity",
            verb: "show",
            method: Method::GET,
            path: entity,
            input: KEYS,
            output: Output::Item(&[ENTITY]),
        },
        Operation {
            id: INSERT,
            summary: "Insert a new entity without replacing an existing one.",
            noun: "storage entity",
            verb: "insert",
            method: Method::PUT,
            path: entity,
            input: &[
                NAME,
                TABLE,
                ACCOUNT_VERSION,
                GENERATION,
                PARTITION,
                ROW,
                PROPERTIES,
            ],
            output: Output::Item(&[ENTITY]),
        },
        Operation {
            id: REMOVE,
            summary: "Delete the entity at the version you read.",
            noun: "storage entity",
            verb: "delete",
            method: Method::DELETE,
            path: entity,
            input: KEYS,
            output: Output::Nothing,
        },
    ]
}

pub(crate) fn handles(operation: &str) -> bool {
    matches!(operation, LIST | CREATE | DELETE | SHOW | INSERT | REMOVE)
}

fn record(field: &Field, value: Value, version: Version) -> Record {
    Record {
        fields: Map::from_iter([(field.name.to_owned(), value)]),
        version: Some(version.get()),
    }
}

fn delete<T: Clone>(
    store: &Store<T>,
    key: &str,
    target: &str,
    sent: Option<u64>,
) -> Result<Reply, ManagementError> {
    let Some(version) = sent else {
        let current = store.get(key).map(|entry| entry.version.get());
        return Err(ManagementError::stale(target, None, current));
    };
    store
        .delete(key, Precondition::Matches(Version::new(version)))
        .map_err(|failed| ManagementError::stale(target, sent, failed.current.map(Version::get)))?;
    Ok(Reply::Nothing)
}

impl TableService {
    pub(crate) fn manage(&self, call: &Manage<'_>) -> Result<Reply, ManagementError> {
        let account = self.accounts.data(call)?;
        let store = &account.tables.tables;
        let account_name = call.text(NAME.name).unwrap_or_default();
        if call.operation == LIST {
            let prefix = format!("{account_name}/");
            let records = store
                .snapshot()
                .iter()
                .filter(|(key, _)| key.starts_with(&prefix))
                .map(|(_, table)| {
                    record(&TABLE, Value::from(table.value.name.clone()), table.version)
                })
                .collect();
            return Ok(Reply::List(records));
        }
        let name = call.text(TABLE.name).unwrap_or_default();
        if !valid_name(name) {
            return Err(ManagementError::invalid_input(TABLE.summary));
        }
        let key = table_key(account_name, name);
        if call.operation == CREATE {
            let Ok(version) = store.put(&key, Table::new(name), Precondition::Absent) else {
                return Err(ManagementError::new(
                    StatusCode::CONFLICT,
                    "TableAlreadyExists",
                    "This table already exists. Choose another name.",
                ));
            };
            return Ok(Reply::Item(record(&TABLE, Value::from(name), version)));
        }
        if call.operation == DELETE {
            return delete(store, &key, "Table", call.if_match);
        }
        let table = store.get(&key).ok_or_else(|| {
            ManagementError::not_found("Table not found. Refresh the table list.")
        })?;
        if call.text(GENERATION.name).unwrap_or_default() != table.version.get().to_string() {
            return Err(ManagementError::new(
                StatusCode::PRECONDITION_FAILED,
                "TableChanged",
                "The table changed. Refresh the table list and reopen it.",
            ));
        }
        self.manage_entity(call, &table.value)
    }

    fn manage_entity(&self, call: &Manage<'_>, table: &Table) -> Result<Reply, ManagementError> {
        let partition = call.text(PARTITION.name).unwrap_or_default();
        let row = call.text(ROW.name).unwrap_or_default();
        if !valid_key(partition) || !valid_key(row) {
            return Err(ManagementError::invalid_input(
                "Use up to 1024 characters per key without slash, backslash, #, ? or control characters.",
            ));
        }
        let key = entity_key(partition, row);
        let store = &table.entities;
        if call.operation == SHOW {
            let entry = store.get(&key).ok_or_else(|| {
                ManagementError::not_found("Entity not found. Check both keys or add a new entity.")
            })?;
            return Ok(Reply::Item(record(
                &ENTITY,
                Value::Object((*entry.value).clone()),
                entry.version,
            )));
        }
        if call.operation == REMOVE {
            return delete(store, &key, "Entity", call.if_match);
        }
        let mut fields = call
            .input
            .get(PROPERTIES.name)
            .and_then(Value::as_object)
            .cloned()
            .ok_or_else(|| ManagementError::invalid_input(PROPERTIES.summary))?;
        if fields.keys().any(|name| {
            matches!(
                name.as_str(),
                "PartitionKey" | "RowKey" | "Timestamp" | "odata.etag"
            )
        }) {
            return Err(ManagementError::invalid_input(
                "Leave keys, Timestamp and odata.etag out of the property list.",
            ));
        }
        fields.insert("PartitionKey".to_owned(), Value::from(partition));
        fields.insert("RowKey".to_owned(), Value::from(row));
        prepare(&mut fields, &self.clock)
            .map_err(|(status, code, message)| ManagementError::new(status, code, message))?;
        let Ok(version) = store.put(&key, fields.clone(), Precondition::Absent) else {
            return Err(ManagementError::new(
                StatusCode::CONFLICT,
                "EntityAlreadyExists",
                "These keys already identify an entity. Choose another key.",
            ));
        };
        Ok(Reply::Item(record(&ENTITY, Value::Object(fields), version)))
    }
}
