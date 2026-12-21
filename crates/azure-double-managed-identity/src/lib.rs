//! Managed identity token endpoints for applications running in Azure. The wire shapes follow
//! Microsoft's [IMDS token documentation](https://learn.microsoft.com/en-us/entra/identity/managed-identities-azure-resources/how-to-use-vm-token)
//! and [App Service endpoint reference](https://learn.microsoft.com/en-us/azure/app-service/overview-managed-identity#rest-endpoint-reference).
//!
//! [Run the managed identity listener](https://github.com/Azure/double/blob/main/docs/start-azure-double.md#run-the-managed-identity-listener)
//! describes the listener.

use std::sync::Arc;
use std::time::UNIX_EPOCH;

use azure_double_ambient::ServiceClock;
use azure_double_directory::{Collection, DIRECTORY, Directory};
use azure_double_entra::{APP_TOKEN_ISSUER, AppTokenIssuer, AppTokenRequest, IssueError};
use azure_double_provider::registry::{Built, CLOCK, Declaration};
use azure_double_provider::{
    Call, Field, Host, Kind, Manage, ManagementError, Operation, Output, Provider, Record, Reply,
    Response, Route,
    http::{Method, StatusCode},
    response,
};
use azure_double_state::{Precondition, Store};
use percent_encoding::percent_decode_str;
use serde_json::{Map, Value, json};

const DOCUMENT: Field = Field {
    name: "document",
    kind: Kind::Document,
    required: true,
    summary: "The tenant and managed identities assigned to the local host.",
};

/// The service's registered declaration.
#[must_use]
pub fn declaration() -> Declaration {
    Declaration::new(
        "managed-identity",
        "Managed identities for Azure resources.",
        |handles| {
            let directory = handles.require(&DIRECTORY)?;
            let clock = handles.require(&CLOCK)?;
            let issuer = handles.get(&APP_TOKEN_ISSUER);
            Ok(Built::new().provider(Box::new(ManagedIdentity::new(directory, clock, issuer))))
        },
    )
    .needs(&DIRECTORY)
    .needs(&CLOCK)
    .integrates(&APP_TOKEN_ISSUER)
    .hosts(&[Host::ManagedIdentity])
    .management(&["managed-identity"])
}

#[derive(Debug, Clone)]
struct Configuration {
    tenant: String,
    system_assigned: String,
    user_assigned: Vec<String>,
}

struct ManagedIdentity {
    directory: Arc<Directory>,
    clock: ServiceClock,
    issuer: Option<Arc<dyn AppTokenIssuer>>,
    configuration: Store<Configuration>,
}

impl ManagedIdentity {
    fn new(
        directory: Arc<Directory>,
        clock: ServiceClock,
        issuer: Option<Arc<dyn AppTokenIssuer>>,
    ) -> Self {
        Self {
            directory,
            clock,
            issuer,
            configuration: Store::new(),
        }
    }

    fn now(&self) -> u64 {
        self.clock
            .now()
            .duration_since(UNIX_EPOCH)
            .expect("the service clock is after the Unix epoch")
            .as_secs()
    }

    fn response(status: StatusCode, body: &Value) -> Response {
        response::json(status, body)
    }

    fn error(status: StatusCode, message: impl Into<String>) -> Response {
        Self::response(
            status,
            &json!({"error":"invalid_request","error_description":message.into()}),
        )
    }

    fn not_implemented(call: &Call<'_>) -> Response {
        Self::response(
            StatusCode::NOT_IMPLEMENTED,
            &json!({
                "error": {
                    "code": "NotImplemented",
                    "message": format!(
                        "Azure Double doesn't emulate {} {}.",
                        call.request.method(),
                        call.request.uri().path()
                    ),
                }
            }),
        )
    }

    fn query(call: &Call<'_>, name: &str) -> Option<String> {
        call.request
            .uri()
            .query()
            .unwrap_or_default()
            .split('&')
            .filter_map(|pair| pair.split_once('='))
            .find(|(key, _)| percent_decode_str(key).decode_utf8_lossy() == name)
            .map(|(_, value)| percent_decode_str(value).decode_utf8_lossy().into_owned())
    }

    fn assigned_identity(
        &self,
        configuration: &Configuration,
        client_id: Option<&str>,
    ) -> Option<String> {
        let tenant = self.directory.tenant(&configuration.tenant)?;
        match client_id {
            None => Some(configuration.system_assigned.clone()),
            Some(client_id) => configuration.user_assigned.iter().find_map(|object_id| {
                let principal = tenant.resource(Collection::ServicePrincipals, object_id)?;
                (principal
                    .graph()
                    .get("appId")
                    .and_then(Value::as_str)
                    .is_some_and(|app_id| app_id.eq_ignore_ascii_case(client_id)))
                .then(|| object_id.clone())
            }),
        }
    }

    fn token(&self, call: &Call<'_>, app_service: bool) -> Response {
        let Some(configuration) = self
            .configuration
            .get("host")
            .map(|entry| (*entry.value).clone())
        else {
            return Self::not_implemented(call);
        };
        let Some(resource) = Self::query(call, "resource") else {
            return Self::error(
                StatusCode::BAD_REQUEST,
                "The resource query parameter is required.",
            );
        };
        let Some(identity) =
            self.assigned_identity(&configuration, Self::query(call, "client_id").as_deref())
        else {
            return Self::error(
                StatusCode::BAD_REQUEST,
                "The requested managed identity is not assigned to this host.",
            );
        };
        let Some(issuer) = &self.issuer else {
            return Self::error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "The Microsoft Entra authority is not running.",
            );
        };
        let Some(authority) = call.origins.get(Host::Authority) else {
            return Self::error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "The Microsoft Entra authority has no local origin.",
            );
        };
        let token = issuer.issue_app_token(&AppTokenRequest {
            authority,
            cloud: call.origins.cloud(),
            tenant_id: &configuration.tenant,
            service_principal_id: &identity,
            resource: &resource,
            now: self.now(),
        });
        let token = match token {
            Ok(token) => token,
            Err(error) => return issue_error(error),
        };
        let mut fields = Map::new();
        fields.insert("access_token".to_owned(), Value::String(token.access_token));
        fields.insert(
            "token_type".to_owned(),
            Value::String(token.token_type.to_owned()),
        );
        fields.insert("resource".to_owned(), Value::String(token.resource));
        fields.insert("client_id".to_owned(), Value::String(token.client_id));
        fields.insert(
            "expires_on".to_owned(),
            Value::String(token.expires_on.to_string()),
        );
        if app_service {
            fields.insert(
                "expires_in".to_owned(),
                Value::String(token.expires_in.to_string()),
            );
        } else {
            fields.insert(
                "expires_in".to_owned(),
                Value::String(token.expires_in.to_string()),
            );
            fields.insert(
                "ext_expires_in".to_owned(),
                Value::String(token.ext_expires_in.to_string()),
            );
            fields.insert(
                "not_before".to_owned(),
                Value::String(token.not_before.to_string()),
            );
        }
        Self::response(StatusCode::OK, &Value::Object(fields))
    }

    fn valid_configuration(
        &self,
        document: &Map<String, Value>,
    ) -> Result<Configuration, &'static str> {
        if document
            .keys()
            .any(|key| !matches!(key.as_str(), "tenant" | "systemAssigned" | "userAssigned"))
        {
            return Err("The managed identity configuration contains an unknown field.");
        }
        let tenant = document
            .get("tenant")
            .and_then(Value::as_str)
            .ok_or("The tenant is required.")?;
        let system_assigned = document
            .get("systemAssigned")
            .and_then(Value::as_str)
            .ok_or("systemAssigned is required.")?;
        let user_assigned = document
            .get("userAssigned")
            .and_then(Value::as_array)
            .ok_or("userAssigned is required and must be an array.")?
            .iter()
            .map(|value| {
                value
                    .as_str()
                    .ok_or("userAssigned must contain object IDs.")
            })
            .collect::<Result<Vec<_>, _>>()?
            .into_iter()
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let tenant_value = self
            .directory
            .tenant(tenant)
            .ok_or("The configured tenant does not exist.")?;
        for object_id in
            std::iter::once(system_assigned).chain(user_assigned.iter().map(String::as_str))
        {
            let principal = tenant_value
                .resource(Collection::ServicePrincipals, object_id)
                .ok_or(
                    "Every assigned identity must be a service principal in the configured tenant.",
                )?;
            if principal
                .graph()
                .get("servicePrincipalType")
                .and_then(Value::as_str)
                != Some("ManagedIdentity")
            {
                return Err(
                    "Every assigned identity must be a managed identity service principal.",
                );
            }
        }
        Ok(Configuration {
            tenant: tenant.to_owned(),
            system_assigned: system_assigned.to_owned(),
            user_assigned,
        })
    }
}

impl Provider for ManagedIdentity {
    fn routes(&self) -> Vec<Route> {
        vec![
            Route {
                id: "imds-token",
                host: Host::ManagedIdentity,
                method: Method::GET,
                path: "/metadata/identity/oauth2/token",
                operation: None,
            },
            Route {
                id: "app-service-token",
                host: Host::ManagedIdentity,
                method: Method::GET,
                path: "/MSI/token",
                operation: None,
            },
        ]
    }

    fn handle(&self, call: &Call<'_>) -> Response {
        self.token(call, call.route == "app-service-token")
    }

    fn management(&self) -> Vec<Operation> {
        vec![
            Operation {
                id: "managed-identity-configure",
                summary: "Configure the local managed identity host.",
                noun: "managed identity",
                verb: "configure",
                method: Method::PUT,
                path: "/managed-identity/configuration",
                input: &[DOCUMENT],
                output: Output::Item(&[DOCUMENT]),
            },
            Operation {
                id: "managed-identity-show",
                summary: "Show the local managed identity host configuration.",
                noun: "managed identity",
                verb: "show",
                method: Method::GET,
                path: "/managed-identity/configuration",
                input: &[],
                output: Output::Item(&[DOCUMENT]),
            },
        ]
    }

    fn manage(&self, call: &Manage<'_>) -> Result<Reply, ManagementError> {
        if call.operation == "managed-identity-configure" {
            let document = call
                .document("document")
                .expect("checked configuration document");
            let configuration = self
                .valid_configuration(document)
                .map_err(ManagementError::invalid_input)?;
            let precondition = call.if_match.map_or(Precondition::Absent, |version| {
                Precondition::Matches(azure_double_state::Version::new(version))
            });
            self.configuration
                .put("host", configuration, precondition)
                .map_err(|failed| {
                    ManagementError::stale(
                        "managed identity configuration",
                        call.if_match,
                        failed.current.map(azure_double_state::Version::get),
                    )
                })?;
        }
        let entry = self.configuration.get("host").ok_or_else(|| {
            ManagementError::not_found(
                "The managed identity host is not configured. Run azure-double managed identity configure.",
            )
        })?;
        let document = json!({
            "tenant": entry.value.tenant.clone(),
            "systemAssigned": entry.value.system_assigned.clone(),
            "userAssigned": entry.value.user_assigned.clone(),
        });
        Ok(Reply::Item(Record {
            fields: Map::from_iter([("document".to_owned(), document)]),
            version: Some(entry.version.get()),
        }))
    }
}

fn issue_error(error: IssueError) -> Response {
    ManagedIdentity::error(StatusCode::BAD_REQUEST, error.to_string())
}
