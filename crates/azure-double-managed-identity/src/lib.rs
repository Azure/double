//! Managed identity token endpoints for applications running in Azure. The wire shapes follow
//! Microsoft's [IMDS token documentation](https://learn.microsoft.com/en-us/entra/identity/managed-identities-azure-resources/how-to-use-vm-token)
//! and [App Service endpoint reference](https://learn.microsoft.com/en-us/azure/app-service/overview-managed-identity#rest-endpoint-reference).
//!
//! The provider serves the Instance Metadata Service and App Service token paths on the managed
//! identity listener, and issues tokens through the Microsoft Entra authority for the managed
//! identities configured for the host.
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
use azure_double_state::{Precondition, Store, Version};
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
    /// `None` only for a host with no assigned identity at all.
    system_assigned: Option<String>,
    user_assigned: Vec<String>,
}

/// A token endpoint's documented query parameters and the error it gives for an identity that
/// isn't there.
struct Endpoint {
    /// The `api-version` released clients send, the only one served.
    api_version: &'static str,
    /// Documented identity selectors that no released client has exercised here, so they're
    /// refused. `client_id` is served wherever it isn't listed.
    unsupported: &'static [&'static str],
    /// The other endpoint's selector names. A request that sends one is refused, so it never gets
    /// the system-assigned identity's token for a selector that wasn't applied.
    refused: &'static [&'static str],
    /// Whether this is IMDS, whose response adds `ext_expires_in` and `not_before`.
    imds: bool,
}

/// The [IMDS token endpoint](https://learn.microsoft.com/en-us/entra/identity/managed-identities-azure-resources/how-to-use-vm-token#get-a-token-using-http).
const IMDS: Endpoint = Endpoint {
    api_version: "2018-02-01",
    unsupported: &["object_id", "msi_res_id"],
    refused: &["principal_id", "mi_res_id"],
    imds: true,
};

/// The [App Service token endpoint](https://learn.microsoft.com/en-us/azure/app-service/overview-managed-identity#rest-endpoint-reference),
/// where `object_id` is an alias of `principal_id`.
const APP_SERVICE: Endpoint = Endpoint {
    api_version: "2019-08-01",
    unsupported: &["client_id", "principal_id", "object_id", "mi_res_id"],
    refused: &["msi_res_id"],
    imds: false,
};

/// Every identity selector either token endpoint documents.
const SELECTORS: [&str; 5] = [
    "client_id",
    "object_id",
    "principal_id",
    "msi_res_id",
    "mi_res_id",
];

/// The resource and, if it selects a user-assigned identity, the client ID a valid token request
/// names.
struct TokenRequest<'a> {
    resource: &'a str,
    client_id: Option<&'a str>,
}

impl Endpoint {
    /// Reads a token request's query parameters, or says which parameter can't be served.
    /// Microsoft documents `invalid_request` for a missing parameter, an invalid value, and a
    /// parameter sent more than once.
    fn read<'a>(&self, parameters: &'a [(String, String)]) -> Result<TokenRequest<'a>, String> {
        for name in ["api-version", "resource", "client_id"] {
            if values(parameters, name).len() > 1 {
                return Err(format!(
                    "The {name} query parameter appears more than once."
                ));
            }
        }
        match values(parameters, "api-version").first() {
            Some(&version) if version == self.api_version => {}
            Some(_) => {
                return Err(format!(
                    "The api-version query parameter must be {}.",
                    self.api_version
                ));
            }
            None => {
                return Err(format!(
                    "The api-version query parameter is required. Use {}.",
                    self.api_version
                ));
            }
        }
        // A selector without a value is a malformed selection, never the absence of one.
        if let Some(name) = SELECTORS
            .into_iter()
            .find(|name| values(parameters, name).contains(&""))
        {
            return Err(format!("The {name} query parameter needs a value."));
        }
        if let Some(name) = self
            .refused
            .iter()
            .copied()
            .find(|name| !values(parameters, name).is_empty())
        {
            return Err(format!(
                "This endpoint doesn't take the {name} query parameter."
            ));
        }
        if let Some(name) = self
            .unsupported
            .iter()
            .copied()
            .find(|name| !values(parameters, name).is_empty())
        {
            return Err(format!(
                "Azure Double doesn't yet support the {name} query parameter on this endpoint."
            ));
        }
        let resource = values(parameters, "resource")
            .first()
            .copied()
            .filter(|resource| !resource.is_empty())
            .ok_or_else(|| "The resource query parameter is required.".to_owned())?;
        Ok(TokenRequest {
            resource,
            client_id: values(parameters, "client_id").first().copied(),
        })
    }

    /// The answer when the host has no identity that a request asks for. Microsoft documents
    /// neither body, and neither is verified against Azure: each comes from a public client report
    /// of an identity Azure didn't find,
    /// <https://github.com/Azure/azure-sdk-for-net/issues/46308> for IMDS and
    /// <https://github.com/Azure/logicapps/issues/1497> for App Service.
    /// <https://github.com/Azure/double/issues/1321> tracks the check.
    fn unmatched(&self) -> Response {
        let body = if self.imds {
            json!({"error":"invalid_request","error_description":"Identity not found"})
        } else {
            json!({"statusCode":400,"message":"Unable to load the proper Managed Identity."})
        };
        response::json(StatusCode::BAD_REQUEST, &body)
    }
}

/// The values of every query parameter named `name`, in order.
fn values<'a>(parameters: &'a [(String, String)], name: &str) -> Vec<&'a str> {
    parameters
        .iter()
        .filter(|(key, _)| key.as_str() == name)
        .map(|(_, value)| value.as_str())
        .collect()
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

    /// The request's query parameters, percent-decoded, in order.
    fn parameters(call: &Call<'_>) -> Vec<(String, String)> {
        call.request
            .uri()
            .query()
            .unwrap_or_default()
            .split('&')
            .filter(|pair| !pair.is_empty())
            .map(|pair| pair.split_once('=').unwrap_or((pair, "")))
            .map(|(key, value)| {
                (
                    percent_decode_str(key).decode_utf8_lossy().into_owned(),
                    percent_decode_str(value).decode_utf8_lossy().into_owned(),
                )
            })
            .collect()
    }

    /// The object ID of the identity a request selects: the system-assigned identity without a
    /// client ID, and otherwise the user-assigned identity with that client ID, whatever its case.
    /// A client ID never falls back to the system-assigned identity.
    fn assigned_identity(
        &self,
        configuration: &Configuration,
        client_id: Option<&str>,
    ) -> Option<String> {
        let tenant = self.directory.tenant(&configuration.tenant)?;
        let Some(client_id) = client_id else {
            return configuration.system_assigned.clone();
        };
        configuration
            .user_assigned
            .iter()
            .find(|object_id| {
                tenant
                    .resource(Collection::ServicePrincipals, object_id)
                    .and_then(|principal| principal.graph().get("appId"))
                    .and_then(Value::as_str)
                    .is_some_and(|app_id| app_id.eq_ignore_ascii_case(client_id))
            })
            .cloned()
    }

    fn token(&self, call: &Call<'_>, endpoint: &Endpoint) -> Response {
        let parameters = Self::parameters(call);
        let request = match endpoint.read(&parameters) {
            Ok(request) => request,
            Err(message) => return Self::error(StatusCode::BAD_REQUEST, message),
        };
        let Some(configuration) = self
            .configuration
            .get("host")
            .map(|entry| (*entry.value).clone())
        else {
            return endpoint.unmatched();
        };
        let Some(identity) = self.assigned_identity(&configuration, request.client_id) else {
            return endpoint.unmatched();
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
            resource: request.resource,
            now: self.now(),
        });
        let token = match token {
            Ok(token) => token,
            Err(IssueError::UnknownResource) if endpoint.imds => {
                return unknown_resource(request.resource, &configuration.tenant);
            }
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
        fields.insert(
            "expires_in".to_owned(),
            Value::String(token.expires_in.to_string()),
        );
        if endpoint.imds {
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
        let system_assigned = match document.get("systemAssigned") {
            Some(Value::String(object_id)) => Some(object_id.as_str()),
            Some(Value::Null) => None,
            _ => return Err("systemAssigned is required."),
        };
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
        if system_assigned.is_none() && !user_assigned.is_empty() {
            return Err("systemAssigned can be null only when userAssigned is empty.");
        }
        let tenant_value = self
            .directory
            .tenant(tenant)
            .ok_or("The configured tenant does not exist.")?;
        for object_id in system_assigned
            .into_iter()
            .chain(user_assigned.iter().map(String::as_str))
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
            system_assigned: system_assigned.map(str::to_owned),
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
                operation: Some("Identity_GetToken"),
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
        let endpoint = if call.route == "app-service-token" {
            &APP_SERVICE
        } else {
            &IMDS
        };
        self.token(call, endpoint)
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
            return self.replace(&configuration, call.if_match, || {});
        }
        let entry = self.configuration.get("host").ok_or_else(|| {
            ManagementError::not_found(
                "The managed identity host is not configured. Run azure-double managed identity configure.",
            )
        })?;
        Ok(configuration_reply(&entry.value, entry.version))
    }
}

impl ManagedIdentity {
    /// Writes the host configuration. `committed` runs once the write is visible to other callers
    /// and before the reply is built, so a test can make another write at that point.
    fn replace(
        &self,
        configuration: &Configuration,
        if_match: Option<u64>,
        committed: impl FnOnce(),
    ) -> Result<Reply, ManagementError> {
        let precondition = if_match.map_or(Precondition::Absent, |version| {
            Precondition::Matches(Version::new(version))
        });
        let version = self
            .configuration
            .put("host", configuration.clone(), precondition)
            .map_err(|failed| {
                ManagementError::stale(
                    "managed identity configuration",
                    if_match,
                    failed.current.map(Version::get),
                )
            })?;
        committed();
        Ok(configuration_reply(configuration, version))
    }
}

fn configuration_reply(configuration: &Configuration, version: Version) -> Reply {
    let document = json!({
        "tenant": configuration.tenant,
        "systemAssigned": configuration.system_assigned,
        "userAssigned": configuration.user_assigned,
    });
    Reply::Item(Record {
        fields: Map::from_iter([("document".to_owned(), document)]),
        version: Some(version.get()),
    })
}

/// The error the IMDS
/// [HTTP response reference](https://learn.microsoft.com/en-us/entra/identity/managed-identities-azure-resources/how-to-use-vm-token#http-response-reference)
/// documents for a resource the tenant doesn't have.
fn unknown_resource(resource: &str, tenant: &str) -> Response {
    let description = format!(
        "AADSTS50001: The application named {resource} wasn't found in the tenant named {tenant}. \
         This message shows if the tenant administrator hasn't installed the application or no \
         tenant user consented to it. You might have sent your authentication request to the \
         wrong tenant."
    );
    response::json(
        StatusCode::BAD_REQUEST,
        &json!({"error":"invalid_resource","error_description":description}),
    )
}

fn issue_error(error: IssueError) -> Response {
    ManagedIdentity::error(StatusCode::BAD_REQUEST, error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn configuration(system_assigned: &str) -> Configuration {
        Configuration {
            tenant: "11111111-1111-4111-8111-111111111111".to_owned(),
            system_assigned: Some(system_assigned.to_owned()),
            user_assigned: Vec::new(),
        }
    }

    #[test]
    fn a_write_replies_with_what_it_wrote_when_another_write_follows_it() {
        let identity = ManagedIdentity::new(Arc::new(Directory::new()), ServiceClock::new(), None);
        let reply = identity.replace(&configuration("first"), None, || {
            identity
                .replace(&configuration("second"), Some(1), || {})
                .expect("the replacement is accepted");
        });
        let Ok(Reply::Item(record)) = reply else {
            panic!("the first write is accepted");
        };
        assert_eq!(record.fields["document"]["systemAssigned"], "first");
        assert_eq!(record.version, Some(1));
    }
}
