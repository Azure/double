//! The search service, its keys, and its grants, which the management API creates and shows.
//!
//! The listener serves one search service, as a service's own host name does in Azure, and it
//! exists only after `ai-search service create` creates it. Creating it makes its two admin keys
//! and its query key from the operating system's random source. No key is built in. A service can
//! belong to a tenant and grant its principals roles, which decide what a request with a Microsoft
//! Entra token may do. The keys need neither.

use azure_double_directory::Directory;
use azure_double_provider::http::{Method, StatusCode};
use azure_double_provider::{
    Field, Kind, Manage, ManagementError, Operation, Origins, Output, Record, Reply, secret,
};
use azure_double_state::{Precondition, Store};
use serde_json::{Map, Value};

use crate::HOST;
use crate::roles::{Access, Role, is_grantee};

/// The management operation that creates the service. It only creates, so it keeps no version.
pub(crate) const CREATE: &str = "ai-search-service-create";

/// The store key of the one service.
const SERVICE: &str = "service";

const ENDPOINT: Field = Field {
    name: "endpoint",
    kind: Kind::Text,
    required: true,
    summary: "The service's endpoint, which is the AI Search listener's origin.",
};

const PRIMARY_KEY: Field = Field {
    name: "primaryKey",
    kind: Kind::Text,
    required: true,
    summary: "The primary admin key, which allows every operation.",
};

const SECONDARY_KEY: Field = Field {
    name: "secondaryKey",
    kind: Kind::Text,
    required: true,
    summary: "The secondary admin key, which also allows every operation.",
};

const QUERY_KEY: Field = Field {
    name: "queryKey",
    kind: Kind::Text,
    required: true,
    summary: "The query key, which only reads, counts, and searches documents.",
};

const TENANT: Field = Field {
    name: "tenant",
    kind: Kind::Text,
    required: false,
    summary: "The ID of the imported tenant whose Microsoft Entra tokens the service accepts. A service without one accepts only its keys.",
};

const GRANTS: Field = Field {
    name: "grants",
    kind: Kind::Pairs,
    required: false,
    summary: "The roles of each user, group, or service principal, by object ID. Separate several roles with commas: Search Service Contributor, Search Index Data Contributor, or Search Index Data Reader.",
};

const FIELDS: &[Field] = &[
    ENDPOINT,
    PRIMARY_KEY,
    SECONDARY_KEY,
    QUERY_KEY,
    TENANT,
    GRANTS,
];

/// The service operations, in the order the reference, the help, and the portal list them.
pub(crate) fn operations() -> Vec<Operation> {
    vec![
        Operation {
            id: CREATE,
            summary: "Create the search service with two admin keys and a query key.",
            noun: "ai-search service",
            verb: "create",
            method: Method::POST,
            path: "/ai-search/service",
            input: &[TENANT, GRANTS],
            output: Output::Item(FIELDS),
        },
        Operation {
            id: "ai-search-service-show",
            summary: "Show the search service's endpoint, keys, tenant, and grants.",
            noun: "ai-search service",
            verb: "show",
            method: Method::GET,
            path: "/ai-search/service",
            input: &[],
            output: Output::Item(FIELDS),
        },
    ]
}

/// Which of the service's keys a request carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Key {
    Primary,
    Secondary,
    Query,
}

impl Key {
    /// The key's field in a management reply, which names its caller to the gate.
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Primary => PRIMARY_KEY.name,
            Self::Secondary => SECONDARY_KEY.name,
            Self::Query => QUERY_KEY.name,
        }
    }
}

/// The service's keys, and who may use it with a Microsoft Entra token.
struct Entry {
    keys: [(Key, String); 3],
    access: Option<Access>,
}

/// The one search service, once it's created.
pub(crate) struct Service {
    store: Store<Entry>,
}

impl Service {
    /// No service.
    pub(crate) fn new() -> Self {
        Self {
            store: Store::new(),
        }
    }

    /// Which of the service's keys `sent` is.
    pub(crate) fn key(&self, sent: &[u8]) -> Option<Key> {
        let entry = self.store.get(SERVICE)?;
        entry
            .value
            .keys
            .iter()
            .find(|(_, value)| value.as_bytes() == sent)
            .map(|(key, _)| *key)
    }

    /// Who may use the service with a token, or `None` when it belongs to no tenant.
    pub(crate) fn access(&self) -> Option<Access> {
        self.store.get(SERVICE)?.value.access.clone()
    }

    /// Runs a service operation.
    pub(crate) fn manage(
        &self,
        call: &Manage<'_>,
        directory: &Directory,
    ) -> Result<Reply, ManagementError> {
        let origin = listener(call.origins)?;
        if call.operation == CREATE {
            return self.create(origin, access(call, directory)?);
        }
        let entry = self.store.get(SERVICE).ok_or_else(|| {
            ManagementError::not_found(
                "The search service doesn't exist. Create it with azure-double ai-search service create.",
            )
        })?;
        Ok(Reply::Item(record(origin, &entry.value)))
    }

    fn create(&self, origin: &str, access: Option<Access>) -> Result<Reply, ManagementError> {
        let entry = Entry {
            keys: [
                (Key::Primary, new_key()?),
                (Key::Secondary, new_key()?),
                (Key::Query, new_key()?),
            ],
            access,
        };
        let fields = record(origin, &entry);
        self.store
            .put(SERVICE, entry, Precondition::Absent)
            .map_err(|_failed| {
                ManagementError::new(
                    StatusCode::CONFLICT,
                    "ServiceExists",
                    "The search service already exists. Read its keys with azure-double ai-search service show.",
                )
            })?;
        Ok(Reply::Item(fields))
    }
}

/// A new key from the operating system's random source.
fn new_key() -> Result<String, ManagementError> {
    secret::opaque().map_err(|failure| {
        ManagementError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "RandomSourceFailed",
            format!("The operating system's random source failed: {failure}."),
        )
    })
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
    let mut grants: Vec<(String, Vec<Role>)> = Vec::new();
    for (principal, names) in pairs {
        if !is_grantee(&tenant, principal) {
            return Err(ManagementError::invalid_input(format!(
                "'{principal}' isn't the object ID of a user, group, or service principal in the tenant '{}'.",
                tenant.id()
            )));
        }
        let principal = principal.to_ascii_lowercase();
        if grants.iter().any(|(granted, _)| *granted == principal) {
            return Err(ManagementError::invalid_input(format!(
                "The grants name '{principal}' more than once. Give each object ID once, with its roles separated by commas."
            )));
        }
        grants.push((principal, roles(names)?));
    }
    Ok(Some(Access {
        tenant: tenant.id().to_owned(),
        grants,
    }))
}

/// The roles that the comma-separated `names` give.
fn roles(names: &str) -> Result<Vec<Role>, ManagementError> {
    names
        .split(',')
        .map(str::trim)
        .map(|name| {
            Role::find(name).ok_or_else(|| {
                let [contributor, writer, reader] = Role::ALL.map(Role::name);
                ManagementError::invalid_input(format!(
                    "'{name}' isn't an Azure AI Search role. Use {contributor}, {writer}, or {reader}."
                ))
            })
        })
        .collect()
}

/// The AI Search listener's origin, which is the service's endpoint.
fn listener(origins: &Origins) -> Result<&str, ManagementError> {
    origins.get(HOST).ok_or_else(|| {
        ManagementError::new(
            StatusCode::CONFLICT,
            "ListenerNotRunning",
            "The AI Search listener isn't running, so the search service has no endpoint. Start Azure Double with --ai-search-port or --ai-search-origin.",
        )
    })
}

fn record(origin: &str, entry: &Entry) -> Record {
    let mut fields = Map::new();
    fields.insert(ENDPOINT.name.to_owned(), Value::from(origin));
    for (key, value) in &entry.keys {
        fields.insert(key.name().to_owned(), Value::from(value.as_str()));
    }
    if let Some(access) = &entry.access {
        let grants: Map<String, Value> = access
            .grants
            .iter()
            .map(|(principal, roles)| {
                let names: Vec<&str> = roles.iter().map(|role| role.name()).collect();
                (principal.clone(), Value::from(names.join(", ")))
            })
            .collect();
        fields.insert(TENANT.name.to_owned(), Value::from(access.tenant.as_str()));
        fields.insert(GRANTS.name.to_owned(), Value::Object(grants));
    }
    Record {
        fields,
        version: None,
    }
}
