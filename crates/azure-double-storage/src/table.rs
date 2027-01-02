//! The Table Storage operations used by the released Tables client. Paths, status codes and
//! response shapes come from the 2019-02-02 Tables contract and the Table service REST reference:
//! <https://learn.microsoft.com/en-us/rest/api/storageservices/table-service-rest-api>.

use std::sync::Arc;

use azure_double_ambient::ServiceClock;
use azure_double_provider::http::{HeaderMap, StatusCode};
use azure_double_provider::{Call, Host, Response, resources, response, routes};
use azure_double_state::{Precondition, Store, Version};
use serde_json::{Map, Value, json};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

use super::accounts::Accounts;
use super::wire::{self, empty, header, set_header};

pub(super) mod manage;

pub(super) const HOST: Host = Host::Named("table");
pub(super) const API_VERSION: &str = "2019-02-02";

routes! {
    /// A request for an account's tables or for one entity.
    #[derive(Clone, Copy, Debug)]
    pub(super) enum TableRoute<'a> on Named("table") {
        #[route(POST, "/{account}/Tables")]
        Create { account } = "table-create",
        #[route(GET, "/{account}/Tables")]
        List { account } = "table-list",
        #[route(DELETE, "/{account}/Tables('{table}')")]
        Delete { account, table } = "table-delete",
        #[route(POST, "/{account}/{table}")]
        Insert { account, table } = "table-insert",
        // The shared router captures at most one value per segment. Parse the OData key predicate
        // after routing, while percent-encoded key bytes are still distinct from its delimiters.
        #[route(GET, "/{account}/{entity}")]
        ReadEntity { account, entity } = "table-read-entity",
        #[route(DELETE, "/{account}/{entity}")]
        DeleteEntity { account, entity } = "table-delete-entity",
    }
}

#[derive(Clone)]
struct Table {
    name: String,
    entities: Arc<Store<Map<String, Value>>>,
}

pub(super) struct TableService {
    clock: ServiceClock,
    accounts: Accounts,
}

pub(super) struct Contents {
    tables: Store<Table>,
}

impl TableService {
    pub(super) fn new(clock: ServiceClock, accounts: Accounts) -> Self {
        Self { clock, accounts }
    }

    pub(super) fn handle(&self, call: &Call<'_>, route: TableRoute<'_>) -> Response {
        let unsupported = || wire::not_modeled("Table Storage", call.request);
        let headers = call.request.headers();
        if header(headers, "x-ms-version") != API_VERSION || call.request.uri().query().is_some() {
            return unsupported();
        }
        let account = match route {
            TableRoute::Create { account }
            | TableRoute::List { account }
            | TableRoute::Delete { account, .. }
            | TableRoute::Insert { account, .. }
            | TableRoute::ReadEntity { account, .. }
            | TableRoute::DeleteEntity { account, .. } => resources::decode(account),
        };
        #[expect(
            clippy::disallowed_methods,
            reason = "the authorization point receives the ID as the name of the action"
        )]
        let action = route.id().text();
        let incarnation =
            match self
                .accounts
                .authorize(call, HOST, action, &account, &wire::Query::new())
            {
                Ok(incarnation) => incarnation,
                Err(refused) => return refused,
            };
        let contents = &incarnation.tables;
        let mut response = match route {
            TableRoute::Create { .. } if !headers.contains_key("prefer") => {
                contents.create(&account, call.request.body())
            }
            TableRoute::List { .. } => contents.list(&account),
            TableRoute::Delete { table, .. } => {
                contents.delete(&account, &resources::decode(table))
            }
            TableRoute::Insert { table, .. }
                if header(headers, "prefer") == "return-no-content" =>
            {
                contents.insert(
                    &account,
                    &resources::decode(table),
                    call.request.body(),
                    &self.clock,
                )
            }
            TableRoute::ReadEntity { entity, .. } | TableRoute::DeleteEntity { entity, .. } => {
                let Some((name, key)) = point(entity) else {
                    return unsupported();
                };
                let delete_headers =
                    matches!(route, TableRoute::DeleteEntity { .. }).then_some(headers);
                contents.entity(&account, &name, &key, delete_headers)
            }
            TableRoute::Create { .. } | TableRoute::Insert { .. } => return unsupported(),
        };
        set_header(
            &mut response,
            "date",
            &httpdate::fmt_http_date(self.clock.now()),
        );
        response
    }
}

impl Contents {
    pub(super) fn new() -> Self {
        Self {
            tables: Store::new(),
        }
    }

    // https://learn.microsoft.com/en-us/rest/api/storageservices/create-table
    fn create(&self, account: &str, body: &[u8]) -> Response {
        let Ok(body) = serde_json::from_slice::<Value>(body) else {
            return invalid_input("Send a JSON table definition.");
        };
        let Some(name) = body["TableName"].as_str().filter(|name| valid_name(name)) else {
            return invalid_input(
                "TableName must start with a letter, contain 3 to 63 ASCII letters and digits, and not be Tables.",
            );
        };
        let table = Table::new(name);
        if self
            .tables
            .put(&table_key(account, name), table, Precondition::Absent)
            .is_err()
        {
            return error(
                StatusCode::CONFLICT,
                "TableAlreadyExists",
                "The table already exists.",
            );
        }
        json_response(StatusCode::CREATED, &json!({"TableName": name}))
    }

    // https://learn.microsoft.com/en-us/rest/api/storageservices/query-tables
    fn list(&self, account: &str) -> Response {
        let prefix = format!("{account}/");
        let snapshot = self.tables.snapshot();
        let tables: Vec<_> = snapshot
            .iter()
            .filter(|(key, _)| key.starts_with(&prefix))
            .map(|(_, table)| json!({"TableName": table.value.name}))
            .collect();
        if tables.len() > 1000 {
            return error(
                StatusCode::NOT_IMPLEMENTED,
                "NotImplemented",
                "Azure Double does not emulate table-list continuation beyond 1000 tables.",
            );
        }
        json_response(StatusCode::OK, &json!({"value": tables}))
    }

    // https://learn.microsoft.com/en-us/rest/api/storageservices/delete-table
    fn delete(&self, account: &str, name: &str) -> Response {
        match self
            .tables
            .delete(&table_key(account, name), Precondition::Exists)
        {
            Ok(_) => empty(StatusCode::NO_CONTENT),
            Err(_) => table_not_found(),
        }
    }

    // https://learn.microsoft.com/en-us/rest/api/storageservices/insert-entity
    fn insert(&self, account: &str, name: &str, body: &[u8], clock: &ServiceClock) -> Response {
        let Some(table) = self.tables.get(&table_key(account, name)) else {
            return table_not_found();
        };
        let Ok(Value::Object(mut fields)) = serde_json::from_slice(body) else {
            return invalid_input("Send a JSON entity.");
        };
        let (Some(partition), Some(row)) = (
            fields.get("PartitionKey").and_then(Value::as_str),
            fields.get("RowKey").and_then(Value::as_str),
        ) else {
            return invalid_input("PartitionKey and RowKey must be strings.");
        };
        if !valid_key(partition) || !valid_key(row) {
            return invalid_input(
                "PartitionKey and RowKey must contain at most 1024 characters and no forbidden key characters.",
            );
        }
        let key = entity_key(partition, row);
        if let Err((status, code, message)) = prepare(&mut fields, clock) {
            return error(status, code, message);
        }
        match table.value.entities.put(&key, fields, Precondition::Absent) {
            Ok(version) => {
                let mut response = empty(StatusCode::NO_CONTENT);
                set_header(&mut response, "etag", &etag(table.version, version));
                response
            }
            Err(_) => error(
                StatusCode::CONFLICT,
                "EntityAlreadyExists",
                "The entity already exists.",
            ),
        }
    }

    // https://learn.microsoft.com/en-us/rest/api/storageservices/query-entities#response
    // https://learn.microsoft.com/en-us/rest/api/storageservices/delete-entity1#remarks
    fn entity(
        &self,
        account: &str,
        name: &str,
        key: &str,
        delete_headers: Option<&HeaderMap>,
    ) -> Response {
        if delete_headers.is_some_and(|headers| !headers.contains_key("if-match")) {
            return error(
                StatusCode::BAD_REQUEST,
                "MissingRequiredHeader",
                "Send the If-Match header to delete an entity.",
            );
        }
        let Some(table) = self.tables.get(&table_key(account, name)) else {
            return table_not_found();
        };
        let entities = &table.value.entities;
        let Some(entity) = entities.get(key) else {
            return entity_not_found();
        };
        let tag = etag(table.version, entity.version);
        let Some(headers) = delete_headers else {
            let mut fields = (*entity.value).clone();
            fields.insert("odata.etag".to_owned(), Value::String(tag.clone()));
            let mut response = json_response(StatusCode::OK, &Value::Object(fields));
            set_header(&mut response, "etag", &tag);
            return response;
        };
        let condition = header(headers, "if-match");
        let precondition = if condition == "*" {
            Precondition::Exists
        } else if condition == tag {
            Precondition::Matches(entity.version)
        } else {
            return condition_failed();
        };
        match entities.delete(key, precondition) {
            Ok(_) => empty(StatusCode::NO_CONTENT),
            Err(_) if entities.get(key).is_none() => entity_not_found(),
            Err(_) => condition_failed(),
        }
    }
}

impl Table {
    fn new(name: &str) -> Self {
        Self {
            name: name.to_owned(),
            entities: Arc::new(Store::new()),
        }
    }
}

fn prepare(
    fields: &mut Map<String, Value>,
    clock: &ServiceClock,
) -> Result<(), (StatusCode, &'static str, &'static str)> {
    let now = OffsetDateTime::from(clock.now());
    let Ok(timestamp) = now.format(&Rfc3339) else {
        return Err((
            StatusCode::INTERNAL_SERVER_ERROR,
            "InternalError",
            "The service time cannot be formatted.",
        ));
    };
    fields.remove("odata.etag");
    fields.remove("Timestamp");
    if !fields.iter().all(|(name, value)| {
        if let Some(property) = name.strip_suffix("@odata.type") {
            match (value.as_str(), fields.get(property)) {
                (Some("Edm.String"), Some(value)) => value.is_string(),
                (Some("Edm.Boolean"), Some(value)) => value.is_boolean(),
                _ => false,
            }
        } else {
            value.is_string() || value.is_boolean()
        }
    }) {
        return Err((
            StatusCode::NOT_IMPLEMENTED,
            "NotImplemented",
            "Azure Double emulates only string and Boolean entity properties.",
        ));
    }
    if let Some(refused) = over_limit(fields) {
        return Err(refused);
    }
    fields.insert("Timestamp".to_owned(), Value::String(timestamp));
    Ok(())
}

fn table_key(account: &str, name: &str) -> String {
    format!("{account}/{}", name.to_ascii_lowercase())
}

fn valid_name(name: &str) -> bool {
    (3..=63).contains(&name.len())
        && !name.eq_ignore_ascii_case("tables")
        && name.as_bytes()[0].is_ascii_alphabetic()
        && name.bytes().all(|byte| byte.is_ascii_alphanumeric())
}

fn valid_key(key: &str) -> bool {
    key.chars().count() <= 1024
        && !key.chars().any(|character| {
            matches!(character,
            '/' | '\\' | '#' | '?' | '\u{0000}'..='\u{001f}' | '\u{007f}'..='\u{009f}')
        })
}

// https://learn.microsoft.com/en-us/rest/api/storageservices/understanding-the-table-service-data-model#property-limitations
fn over_limit(fields: &Map<String, Value>) -> Option<(StatusCode, &'static str, &'static str)> {
    // A string holds up to 64 KiB of UTF-16.
    if fields
        .values()
        .filter_map(Value::as_str)
        .any(|value| value.encode_utf16().count() > 32 * 1024)
    {
        return Some((
            StatusCode::BAD_REQUEST,
            "PropertyValueTooLarge",
            "The property value is larger than the maximum size permitted.",
        ));
    }
    // 255 properties, less PartitionKey, RowKey and Timestamp.
    let custom = fields
        .keys()
        .filter(|name| !matches!(name.as_str(), "PartitionKey" | "RowKey"))
        .filter(|name| !name.ends_with("@odata.type"))
        .count();
    (custom > 252).then_some((
        StatusCode::BAD_REQUEST,
        "TooManyProperties",
        "The entity contains more properties than allowed.",
    ))
}

fn point(segment: &str) -> Option<(String, String)> {
    let (table, rest) = segment.split_once("(PartitionKey='")?;
    let (partition, rest) = quoted_key(rest)?;
    let (row, rest) = quoted_key(rest.strip_prefix(",RowKey='")?)?;
    if rest != ")" {
        return None;
    }
    Some((resources::decode(table), entity_key(&partition, &row)))
}

fn quoted_key(input: &str) -> Option<(String, &str)> {
    let mut rest = input;
    loop {
        let (_, after) = rest.split_once('\'')?;
        if let Some(after_escape) = after.strip_prefix('\'') {
            rest = after_escape;
        } else {
            let end = input.len() - after.len() - 1;
            return Some((resources::decode(&input[..end]).replace("''", "'"), after));
        }
    }
}

fn entity_key(partition: &str, row: &str) -> String {
    format!("{}:{partition}{row}", partition.len())
}

fn etag(table: Version, entity: Version) -> String {
    format!("W/\"{table}-{entity}\"")
}

fn json_response(status: StatusCode, body: &Value) -> Response {
    let mut response = response::json(status, body);
    set_header(
        &mut response,
        "content-type",
        "application/json;odata=minimalmetadata",
    );
    response
}

// https://learn.microsoft.com/en-us/rest/api/storageservices/table-service-error-codes
pub(super) fn error(status: StatusCode, code: &'static str, message: &str) -> Response {
    response::json(
        status,
        &json!({"odata.error": {"code": code, "message": {"lang": "en-US", "value": message}}}),
    )
}

fn invalid_input(message: &str) -> Response {
    error(StatusCode::BAD_REQUEST, "InvalidInput", message)
}

fn table_not_found() -> Response {
    error(
        StatusCode::NOT_FOUND,
        "TableNotFound",
        "The table does not exist.",
    )
}

fn entity_not_found() -> Response {
    error(
        StatusCode::NOT_FOUND,
        "EntityNotFound",
        "The entity does not exist.",
    )
}

fn condition_failed() -> Response {
    error(
        StatusCode::PRECONDITION_FAILED,
        "UpdateConditionNotSatisfied",
        "The supplied ETag does not match the entity.",
    )
}
