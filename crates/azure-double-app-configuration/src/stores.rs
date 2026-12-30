//! App Configuration stores and their access keys, which the management API creates and shows.
//!
//! A store exists only after `app-configuration store create` creates it. Creating it generates
//! its read-write access key: an `Id` and a 32-byte `Secret` from the operating system's random
//! source, which the store's connection string carries as
//! `Endpoint=<endpoint>;Id=<id>;Secret=<base64 secret>`, the form `ConfigurationClient` reads.
//! Nothing configures a store or a key at startup, and no key is built in.
//!
//! A store can belong to a tenant and grant its principals data roles, which decide what a request
//! with a Microsoft Entra token may do. The access key needs neither.

use std::sync::Arc;

use azure_double_directory::Directory;
use azure_double_provider::http::{Method, StatusCode};
use azure_double_provider::{
    Field, Host, Kind, Manage, ManagementError, Operation, Origins, Output, Record, Reply, secret,
};
use azure_double_state::{Precondition, Store};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Map, Value};

use crate::roles::{Access, Role, is_grantee};

/// The management operation that creates a store. It only creates, so it keeps no version.
pub(crate) const CREATE: &str = "app-configuration-store-create";
const SHOW: &str = "app-configuration-store-show";

const NAME: Field = Field {
    name: "name",
    kind: Kind::Text,
    required: true,
    summary: "The store's name: 5 to 50 letters, digits, and hyphens, such as contoso-settings.",
};

const ENDPOINT: Field = Field {
    name: "endpoint",
    kind: Kind::Text,
    required: false,
    summary: "The store's endpoint: the App Configuration listener's origin followed by the store's name.",
};

const CONNECTION_STRING: Field = Field {
    name: "connectionString",
    kind: Kind::Text,
    required: false,
    summary: "The store's read-write connection string, with the endpoint and the access key's Id and Secret.",
};

const TENANT: Field = Field {
    name: "tenant",
    kind: Kind::Text,
    required: false,
    summary: "The ID of the imported tenant whose Microsoft Entra tokens the store accepts. A store without one accepts only its access key.",
};

const GRANTS: Field = Field {
    name: "grants",
    kind: Kind::Pairs,
    required: false,
    summary: "The data role of each user, group, or service principal, by object ID: App Configuration Data Reader or App Configuration Data Owner.",
};

const STORE: &[Field] = &[NAME, ENDPOINT, CONNECTION_STRING, TENANT, GRANTS];

/// The store operations, in the order the reference, the help, and the portal list them.
pub(crate) fn operations() -> Vec<Operation> {
    vec![
        Operation {
            id: CREATE,
            summary: "Create an App Configuration store and its read-write access key.",
            noun: "app-configuration store",
            verb: "create",
            method: Method::POST,
            path: "/app-configuration/stores",
            input: &[NAME, TENANT, GRANTS],
            output: Output::Item(STORE),
        },
        Operation {
            id: SHOW,
            summary: "Show an App Configuration store's endpoint, connection string, tenant, and grants.",
            noun: "app-configuration store",
            verb: "show",
            method: Method::GET,
            path: "/app-configuration/stores/{name}",
            input: &[NAME],
            output: Output::Item(STORE),
        },
    ]
}

/// One store: its access key, and who may use it with a Microsoft Entra token.
struct Entry {
    key: Key,
    access: Option<Access>,
}

/// One store's access key.
struct Key {
    /// The key's `Id`, which a request names as its HMAC `Credential`.
    id: String,
    /// The key's secret bytes, which sign a request.
    secret: Vec<u8>,
}

#[derive(Clone)]
pub(crate) struct Stores {
    store: Arc<Store<Entry>>,
}

impl Stores {
    /// No stores.
    pub(crate) fn new() -> Self {
        Self {
            store: Arc::new(Store::new()),
        }
    }

    /// Whether the store `name` exists.
    pub(crate) fn exists(&self, name: &str) -> bool {
        self.store.get(name).is_some()
    }

    /// The secret of the key whose `Id` is `id`, when it is the access key of the store `name`.
    pub(crate) fn secret(&self, name: &str, id: &str) -> Option<Vec<u8>> {
        self.store
            .get(name)
            .filter(|entry| entry.value.key.id == id)
            .map(|entry| entry.value.key.secret.clone())
    }

    /// What `check` finds of the access of the store `name`, which is `None` for a store that
    /// belongs to no tenant. Returns `None` when the store doesn't exist.
    pub(crate) fn access<T>(
        &self,
        name: &str,
        check: impl FnOnce(Option<&Access>) -> T,
    ) -> Option<T> {
        self.store
            .get(name)
            .map(|entry| check(entry.value.access.as_ref()))
    }

    /// Runs a store operation.
    pub(crate) fn manage(
        &self,
        call: &Manage<'_>,
        directory: &Directory,
    ) -> Result<Reply, ManagementError> {
        let name = call.text(NAME.name).unwrap_or_default();
        if !valid_name(name) {
            return Err(ManagementError::invalid_input(format!(
                "'{name}' isn't a store name. Use 5 to 50 letters, digits, and hyphens, such as contoso-settings."
            )));
        }
        let origin = listener(call.origins)?;
        if call.operation == CREATE {
            return self.create(name, &origin, access(call, directory)?);
        }
        let entry = self.store.get(name).ok_or_else(|| {
            ManagementError::not_found(format!(
                "No App Configuration store is named '{name}'. Create it with azure-double app-configuration store create --name {name}."
            ))
        })?;
        Ok(Reply::Item(record(name, &origin, &entry.value)))
    }

    fn create(
        &self,
        name: &str,
        origin: &str,
        access: Option<Access>,
    ) -> Result<Reply, ManagementError> {
        let random = |failure: String| {
            ManagementError::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                "RandomSourceFailed",
                format!("The operating system's random source failed: {failure}."),
            )
        };
        // 32 bytes, which a connection string carries as 44 characters of base64.
        let secret = secret::bytes::<32>().map_err(random)?.to_vec();
        let id: String = secret::opaque().map_err(random)?.chars().take(20).collect();
        let entry = Entry {
            key: Key { id, secret },
            access,
        };
        let fields = record(name, origin, &entry);
        self.store
            .put(name, entry, Precondition::Absent)
            .map_err(|_failed| {
                ManagementError::new(
                    StatusCode::CONFLICT,
                    "StoreExists",
                    format!(
                        "An App Configuration store named '{name}' already exists. Read its connection string with azure-double app-configuration store show --name {name}."
                    ),
                )
            })?;
        Ok(Reply::Item(fields))
    }
}

/// The access that a create's `tenant` and `grants` describe, or `None` when it has neither.
fn access(call: &Manage<'_>, directory: &Directory) -> Result<Option<Access>, ManagementError> {
    let pairs = call.pairs(GRANTS.name).unwrap_or_default();
    let Some(id) = call.text(TENANT.name) else {
        if pairs.is_empty() {
            return Ok(None);
        }
        return Err(ManagementError::invalid_input(
            "Grants need the tenant whose principals they name. Give the tenant's ID as tenant.",
        ));
    };
    let tenant = directory.tenant(id).ok_or_else(|| {
        ManagementError::invalid_input(format!(
            "No imported tenant has the ID '{id}'. Import it with azure-double tenant import first."
        ))
    })?;
    let mut grants: Vec<(String, Role)> = Vec::new();
    for (principal, name) in pairs {
        if !is_grantee(&tenant, principal) {
            return Err(ManagementError::invalid_input(format!(
                "'{principal}' isn't the object ID of a user, group, or service principal in the tenant '{}'.",
                tenant.id()
            )));
        }
        let role = Role::find(name).ok_or_else(|| {
            ManagementError::invalid_input(format!(
                "'{name}' isn't an App Configuration data role. Use {} or {}.",
                Role::DataReader.name(),
                Role::DataOwner.name()
            ))
        })?;
        let principal = principal.to_ascii_lowercase();
        if grants.iter().any(|(granted, _)| *granted == principal) {
            return Err(ManagementError::invalid_input(format!(
                "The grants name '{principal}' more than once. Give each object ID one role."
            )));
        }
        grants.push((principal, role));
    }
    Ok(Some(Access {
        tenant: tenant.id().to_owned(),
        grants,
    }))
}

/// The App Configuration listener's origin, which every store's endpoint starts with.
fn listener(origins: &Origins) -> Result<String, ManagementError> {
    origins
        .get(Host::AppConfiguration)
        .map(str::to_owned)
        .ok_or_else(|| {
            ManagementError::new(
                StatusCode::CONFLICT,
                "ListenerNotRunning",
                "The App Configuration listener isn't running, so a store has no endpoint. Start Azure Double with --app-configuration-port or --app-configuration-origin.",
            )
        })
}

fn record(name: &str, origin: &str, entry: &Entry) -> Record {
    let endpoint = format!("{origin}{name}");
    let connection = format!(
        "Endpoint={endpoint};Id={};Secret={}",
        entry.key.id,
        STANDARD.encode(&entry.key.secret)
    );
    let mut fields = Map::new();
    fields.insert("name".to_owned(), Value::from(name));
    fields.insert("endpoint".to_owned(), Value::from(endpoint));
    fields.insert("connectionString".to_owned(), Value::from(connection));
    if let Some(access) = &entry.access {
        let grants: Map<String, Value> = access
            .grants
            .iter()
            .map(|(principal, role)| (principal.clone(), Value::from(role.name())))
            .collect();
        fields.insert("tenant".to_owned(), Value::from(access.tenant.as_str()));
        fields.insert("grants".to_owned(), Value::Object(grants));
    }
    Record {
        fields,
        version: None,
    }
}

fn valid_name(name: &str) -> bool {
    (5..=50).contains(&name.len())
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
}

#[cfg(test)]
mod tests {
    use super::valid_name;

    #[test]
    fn a_store_name_has_5_to_50_letters_digits_and_hyphens() {
        assert!(valid_name("contoso-settings"));
        assert!(valid_name("abcde"));
        assert!(!valid_name("abcd"));
        assert!(!valid_name(&"a".repeat(51)));
        assert!(!valid_name("contoso settings"));
        assert!(!valid_name("contoso/settings"));
    }
}
