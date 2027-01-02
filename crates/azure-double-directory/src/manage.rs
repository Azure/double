//! The directory's management operations: import, list, show, and delete tenants, list, show,
//! set, and delete the resources in a tenant, and add a client secret to an application. Each
//! one is an HTTP request under `/api/management`, an `azure-double tenant ...` command, and a
//! portal form.

use std::sync::Arc;

use azure_double_ambient::ServiceClock;
use azure_double_provider::http::{Method, StatusCode};
use azure_double_provider::{
    Bytes, Call, Field, Kind, Manage, ManagementError, Operation, Output, Provider, Record, Reply,
    Response, Route,
};
use serde_json::{Map, Value};

use crate::{
    Collection, Directory, Resource, Tenant, build, missing_resource, missing_tenant, resource_id,
};

const IMPORT: &str = "tenant-import";
const LIST: &str = "tenant-list";
const SHOW: &str = "tenant-show";
const DELETE: &str = "tenant-delete";
const RESOURCE_LIST: &str = "tenant-resource-list";
const RESOURCE_SHOW: &str = "tenant-resource-show";
const RESOURCE_SET: &str = "tenant-resource-set";
const RESOURCE_DELETE: &str = "tenant-resource-delete";
const ADD_PASSWORD: &str = "tenant-application-add-password";

const TENANT: Field = Field {
    name: "tenant",
    kind: Kind::Text,
    required: true,
    summary: "The tenant's id: the id of its organization.",
};

const DOCUMENT_IN: Field = Field {
    name: "document",
    kind: Kind::Document,
    required: true,
    summary: "The tenant as Microsoft Graph resources and its Azure Resource Manager (ARM) subscriptions and role assignments: {\"organization\": {...}, \"users\": [...], \"groups\": [...], \"applications\": [...], \"servicePrincipals\": [...], \"appRoleAssignments\": [...], \"oauth2PermissionGrants\": [...], \"subscriptions\": [...], \"roleAssignments\": [...]}.",
};

const COLLECTION: Field = Field {
    name: "collection",
    kind: Kind::Text,
    required: true,
    summary: "The kind of resource: organization, users, groups, applications, servicePrincipals, appRoleAssignments, oauth2PermissionGrants, subscriptions, or roleAssignments.",
};

const ID: Field = Field {
    name: "id",
    kind: Kind::Text,
    required: true,
    summary: "The resource's id; for a subscription, its subscriptionId, and for a role assignment, its name.",
};

const RESOURCE_IN: Field = Field {
    name: "resource",
    kind: Kind::Document,
    required: true,
    summary: "The resource as a tenant document holds it, such as a user with passwordProfile.password or a group with members@odata.bind.",
};

const DISPLAY_NAME: Field = Field {
    name: "displayName",
    kind: Kind::Text,
    required: true,
    summary: "The displayName, or an empty string when there is none.",
};

const fn count(name: &'static str, summary: &'static str) -> Field {
    Field {
        name,
        kind: Kind::Integer,
        required: true,
        summary,
    }
}

const SUMMARY_FIELDS: [Field; 10] = [
    TENANT,
    DISPLAY_NAME,
    count("users", "How many users the tenant has."),
    count("groups", "How many groups the tenant has."),
    count("applications", "How many applications the tenant has."),
    count(
        "servicePrincipals",
        "How many service principals the tenant has.",
    ),
    count(
        "appRoleAssignments",
        "How many app role assignments the tenant has.",
    ),
    count(
        "oauth2PermissionGrants",
        "How many delegated permission grants the tenant has.",
    ),
    count("subscriptions", "How many subscriptions the tenant has."),
    count(
        "roleAssignments",
        "How many Azure role assignments the tenant has.",
    ),
];

const SUMMARY: &[Field] = &SUMMARY_FIELDS;

const CHANGES: Field = Field {
    name: "changes",
    kind: Kind::Document,
    required: true,
    summary: "Each field the tenant holds in another form than the document sent, by its path, such as applications[0].keyCredentials[0].key, with 'changed' or 'added'. Empty when the tenant holds the document as sent.",
};

/// The summary, then the changes the import made.
const IMPORT_OUT: &[Field] = &{
    let mut fields = [CHANGES; SUMMARY_FIELDS.len() + 1];
    let mut index = 0;
    while index < SUMMARY_FIELDS.len() {
        fields[index] = SUMMARY_FIELDS[index];
        index += 1;
    }
    fields
};

const TENANT_OUT: &[Field] = &[
    TENANT,
    DISPLAY_NAME,
    Field {
        name: "document",
        kind: Kind::Document,
        required: true,
        summary: "The whole tenant as a tenant document, which imports as it is.",
    },
];

const RESOURCE_OUT: &[Field] = &[
    ID,
    DISPLAY_NAME,
    Field {
        name: "resource",
        kind: Kind::Document,
        required: true,
        summary: "The resource as Microsoft Graph returns it, or, for a subscription or a role assignment, as ARM returns it.",
    },
    Field {
        name: "document",
        kind: Kind::Document,
        required: true,
        summary: "The resource as a tenant document holds it. Change it and send it back with 'azure-double tenant resource set'.",
    },
];

const APPLICATION_ID: Field = Field {
    name: "id",
    kind: Kind::Text,
    required: true,
    summary: "The application's object id, not its appId.",
};

const PASSWORD_CREDENTIAL: Field = Field {
    name: "passwordCredential",
    kind: Kind::Document,
    required: false,
    summary: "The new secret's displayName, startDateTime, and endDateTime, each optional, as {\"displayName\": \"ci\"}.",
};

const fn credential(name: &'static str, required: bool, summary: &'static str) -> Field {
    Field {
        name,
        kind: Kind::Text,
        required,
        summary,
    }
}

const ADD_PASSWORD_OUT: &[Field] = &[
    credential("customKeyIdentifier", false, "Always null."),
    credential("displayName", false, "The displayName given, or null."),
    credential(
        "endDateTime",
        true,
        "When the secret stops working, in UTC.",
    ),
    credential("hint", true, "The first three characters of the secret."),
    credential("keyId", true, "The new credential's id."),
    credential(
        "secretText",
        true,
        "The client secret. No other response holds it.",
    ),
    credential(
        "startDateTime",
        true,
        "When the secret starts to work, in UTC.",
    ),
];

/// Serves the [`Directory`]'s management operations. Register it with `azure-double start`, and
/// give the same `Arc<Directory>` to every provider that reads the directory.
#[derive(Debug, Clone)]
pub struct Management {
    directory: Arc<Directory>,
    clock: ServiceClock,
}

impl Management {
    /// Serves the management operations of `directory`, with new secrets starting at the time
    /// of `clock`.
    #[must_use]
    pub fn with_clock(directory: Arc<Directory>, clock: ServiceClock) -> Self {
        Self { directory, clock }
    }

    /// The directory this provider manages.
    #[must_use]
    pub fn directory(&self) -> &Arc<Directory> {
        &self.directory
    }
}

impl Provider for Management {
    /// None: the directory has only management operations.
    fn routes(&self) -> Vec<Route> {
        Vec::new()
    }

    fn handle(&self, _call: &Call<'_>) -> Response {
        let mut response = Response::new(Bytes::new());
        *response.status_mut() = StatusCode::NOT_FOUND;
        response
    }

    fn management(&self) -> Vec<Operation> {
        operations()
    }

    fn manage(&self, call: &Manage<'_>) -> Result<Reply, ManagementError> {
        if call.operation == ADD_PASSWORD {
            let empty = Map::new();
            let fields = self.directory.add_password(
                call.text(TENANT.name).unwrap_or_default(),
                call.text(APPLICATION_ID.name).unwrap_or_default(),
                call.document(PASSWORD_CREDENTIAL.name).unwrap_or(&empty),
                self.clock.now(),
            )?;
            return Ok(Reply::Item(Record {
                fields,
                version: None,
            }));
        }
        run(&self.directory, call)
    }

    /// Adding a password only appends a new credential, so it overwrites nothing and, as in
    /// Graph, takes no version.
    fn unversioned_operations(&self) -> &'static [&'static str] {
        &[ADD_PASSWORD]
    }
}

/// The operations, in the order the reference, the help, and the portal list them.
fn operations() -> Vec<Operation> {
    let resource = "/tenants/{tenant}/{collection}/{id}";
    vec![
        Operation {
            id: IMPORT,
            summary: "Create a tenant from a JSON file of Microsoft Graph resources and Azure Resource Manager (ARM) subscriptions and role assignments, or replace one at the version you read.",
            noun: "tenant",
            verb: "import",
            method: Method::POST,
            path: "/tenants",
            input: &[DOCUMENT_IN],
            output: Output::Item(IMPORT_OUT),
        },
        Operation {
            id: LIST,
            summary: "List the tenants, with how many resources of each kind they have.",
            noun: "tenant",
            verb: "list",
            method: Method::GET,
            path: "/tenants",
            input: &[],
            output: Output::List(SUMMARY),
        },
        Operation {
            id: SHOW,
            summary: "Show a whole tenant as a tenant document.",
            noun: "tenant",
            verb: "show",
            method: Method::GET,
            path: "/tenants/{tenant}",
            input: &[TENANT],
            output: Output::Item(TENANT_OUT),
        },
        Operation {
            id: DELETE,
            summary: "Delete a tenant and everything in it, at the version you read.",
            noun: "tenant",
            verb: "delete",
            method: Method::DELETE,
            path: "/tenants/{tenant}",
            input: &[TENANT],
            output: Output::Nothing,
        },
        Operation {
            id: RESOURCE_LIST,
            summary: "List the resources of one kind in a tenant.",
            noun: "tenant resource",
            verb: "list",
            method: Method::GET,
            path: "/tenants/{tenant}/{collection}",
            input: &[TENANT, COLLECTION],
            output: Output::List(RESOURCE_OUT),
        },
        Operation {
            id: RESOURCE_SHOW,
            summary: "Show one resource in a tenant.",
            noun: "tenant resource",
            verb: "show",
            method: Method::GET,
            path: resource,
            input: &[TENANT, COLLECTION, ID],
            output: Output::Item(RESOURCE_OUT),
        },
        Operation {
            id: RESOURCE_SET,
            summary: "Create a resource in a tenant, or replace one at the version you read.",
            noun: "tenant resource",
            verb: "set",
            method: Method::PUT,
            path: resource,
            input: &[TENANT, COLLECTION, ID, RESOURCE_IN],
            output: Output::Item(RESOURCE_OUT),
        },
        Operation {
            id: RESOURCE_DELETE,
            summary: "Delete a resource that nothing else refers to, at the version you read.",
            noun: "tenant resource",
            verb: "delete",
            method: Method::DELETE,
            path: resource,
            input: &[TENANT, COLLECTION, ID],
            output: Output::Nothing,
        },
        Operation {
            id: ADD_PASSWORD,
            summary: "Add a client secret to an application, as Microsoft Graph's addPassword does. The response is the only place the secret appears.",
            noun: "tenant application",
            verb: "add-password",
            method: Method::POST,
            path: "/tenants/{tenant}/applications/{id}/add-password",
            input: &[TENANT, APPLICATION_ID, PASSWORD_CREDENTIAL],
            output: Output::Item(ADD_PASSWORD_OUT),
        },
    ]
}

fn run(directory: &Directory, call: &Manage<'_>) -> Result<Reply, ManagementError> {
    let empty = Map::new();
    let tenant_id = call.text(TENANT.name).unwrap_or_default();
    match call.operation {
        IMPORT => {
            let document = call.document(DOCUMENT_IN.name).unwrap_or(&empty);
            let (tenant, version) = directory.import_versioned(document, call.if_match)?;
            let mut record = summary(&tenant, version);
            record.fields.insert(
                CHANGES.name.to_owned(),
                Value::Object(build::changes(document, &tenant)),
            );
            Ok(Reply::Item(record))
        }
        LIST => Ok(Reply::List(
            directory
                .versioned()
                .iter()
                .map(|(tenant, version)| summary(tenant, *version))
                .collect(),
        )),
        SHOW => {
            let tenant = directory
                .tenant(tenant_id)
                .ok_or_else(|| missing_tenant(tenant_id))?;
            let version = directory.version(tenant_id);
            let mut fields = Map::new();
            fields.insert(TENANT.name.to_owned(), Value::from(tenant.id()));
            fields.insert(
                DISPLAY_NAME.name.to_owned(),
                Value::from(tenant.display_name()),
            );
            fields.insert("document".to_owned(), Value::Object(tenant.document()));
            Ok(Reply::Item(Record { fields, version }))
        }
        DELETE => directory
            .delete_tenant(tenant_id, call.if_match)
            .map(|()| Reply::Nothing),
        _ => run_resource(directory, call, tenant_id),
    }
}

fn run_resource(
    directory: &Directory,
    call: &Manage<'_>,
    tenant_id: &str,
) -> Result<Reply, ManagementError> {
    let name = call.text(COLLECTION.name).unwrap_or_default();
    let collection = Collection::from_name(name).ok_or_else(|| {
        ManagementError::invalid_input(format!(
            "'{name}' isn't a collection. Use one of organization, users, groups, applications, servicePrincipals, appRoleAssignments, oauth2PermissionGrants, subscriptions, and roleAssignments."
        ))
    })?;
    let id = call.text(ID.name).unwrap_or_default();
    match call.operation {
        RESOURCE_SET => {
            let empty = Map::new();
            let resource = call.document(RESOURCE_IN.name).unwrap_or(&empty);
            directory
                .set_resource(tenant_id, collection, id, resource, call.if_match)
                .map(|resource| Reply::Item(record(&resource)))
        }
        RESOURCE_DELETE => directory
            .delete_resource(tenant_id, collection, id, call.if_match)
            .map(|()| Reply::Nothing),
        RESOURCE_LIST | RESOURCE_SHOW => {
            let tenant = directory
                .tenant(tenant_id)
                .ok_or_else(|| missing_tenant(tenant_id))?;
            if call.operation == RESOURCE_LIST {
                return Ok(Reply::List(
                    tenant.resources(collection).map(record).collect(),
                ));
            }
            let id = resource_id(collection, id)?;
            tenant
                .resource(collection, &id)
                .map(|resource| Reply::Item(record(resource)))
                .ok_or_else(|| missing_resource(tenant.id(), collection, &id))
        }
        other => Err(ManagementError::new(
            StatusCode::NOT_FOUND,
            "UnknownOperation",
            format!("The directory has no management operation '{other}'."),
        )),
    }
}

fn summary(tenant: &Tenant, version: u64) -> Record {
    let mut fields = Map::new();
    fields.insert(TENANT.name.to_owned(), Value::from(tenant.id()));
    fields.insert(
        DISPLAY_NAME.name.to_owned(),
        Value::from(tenant.display_name()),
    );
    for collection in &Collection::ALL[1..] {
        fields.insert(
            collection.name().to_owned(),
            Value::from(tenant.resources(*collection).count()),
        );
    }
    Record {
        fields,
        version: Some(version),
    }
}

fn record(resource: &Resource) -> Record {
    let mut fields = Map::new();
    fields.insert(ID.name.to_owned(), Value::from(resource.id()));
    fields.insert(
        DISPLAY_NAME.name.to_owned(),
        Value::from(resource.display_name()),
    );
    fields.insert(
        "resource".to_owned(),
        Value::Object(resource.graph().clone()),
    );
    fields.insert(
        "document".to_owned(),
        Value::Object(resource.document().clone()),
    );
    Record {
        fields,
        version: Some(resource.version()),
    }
}
