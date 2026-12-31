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

/// What an identity selector matches in a user-assigned identity's service principal.
#[derive(Debug, Clone, Copy)]
enum Selector {
    /// The application (client) ID, `appId`.
    Application,
    /// The service principal's object ID.
    Object,
    /// The Azure resource ID, which Microsoft Graph lists in `alternativeNames`.
    AzureResource,
}

impl Selector {
    /// Whether the service principal `principal`, whose object ID is `object_id`, is the one
    /// `value` names. IDs match whatever their case, as the client ID always has.
    fn names(self, value: &str, object_id: &str, principal: &Map<String, Value>) -> bool {
        match self {
            Self::Application => principal
                .get("appId")
                .and_then(Value::as_str)
                .is_some_and(|app_id| app_id.eq_ignore_ascii_case(value)),
            Self::Object => object_id.eq_ignore_ascii_case(value),
            Self::AzureResource => principal
                .get("alternativeNames")
                .and_then(Value::as_array)
                .is_some_and(|names| {
                    names
                        .iter()
                        .filter_map(Value::as_str)
                        .any(|name| name.starts_with('/') && name.eq_ignore_ascii_case(value))
                }),
        }
    }
}

/// A token endpoint's documented query parameters and the error it gives for an identity that
/// isn't there.
struct Endpoint {
    /// The `api-version` released clients send, the only one served.
    api_version: &'static str,
    /// The identity selectors the endpoint documents, by query parameter name.
    selectors: &'static [(&'static str, Selector)],
    /// The other endpoint's selector names. A request that sends one is refused, so it never gets
    /// the system-assigned identity's token for a selector that wasn't applied.
    refused: &'static [&'static str],
    /// Whether this is IMDS, whose response adds `ext_expires_in` and `not_before`.
    imds: bool,
}

/// The [IMDS token endpoint](https://learn.microsoft.com/en-us/entra/identity/managed-identities-azure-resources/how-to-use-vm-token#get-a-token-using-http).
const IMDS: Endpoint = Endpoint {
    api_version: "2018-02-01",
    selectors: &[
        ("client_id", Selector::Application),
        ("object_id", Selector::Object),
        ("msi_res_id", Selector::AzureResource),
    ],
    refused: &["principal_id", "mi_res_id"],
    imds: true,
};

/// The [App Service token endpoint](https://learn.microsoft.com/en-us/azure/app-service/overview-managed-identity#rest-endpoint-reference),
/// where `object_id` is an alias of `principal_id`.
const APP_SERVICE: Endpoint = Endpoint {
    api_version: "2019-08-01",
    selectors: &[
        ("client_id", Selector::Application),
        ("principal_id", Selector::Object),
        ("object_id", Selector::Object),
        ("mi_res_id", Selector::AzureResource),
    ],
    refused: &["msi_res_id"],
    imds: false,
};

/// The resource and identity selector a valid token request names.
struct TokenRequest<'a> {
    resource: &'a str,
    selector: Option<(Selector, &'a str)>,
}

impl Endpoint {
    /// Reads a token request's query parameters, or says which parameter can't be served.
    /// Microsoft documents `invalid_request` for a missing parameter, an invalid value, and a
    /// parameter sent more than once.
    fn read<'a>(&self, parameters: &'a [(String, String)]) -> Result<TokenRequest<'a>, String> {
        let read = ["api-version", "resource"]
            .into_iter()
            .chain(self.selectors.iter().map(|(name, _)| *name));
        for name in read {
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
        let sent: Vec<(&str, Selector, &str)> = self
            .selectors
            .iter()
            .filter_map(|&(name, selector)| {
                values(parameters, name)
                    .first()
                    .map(|&value| (name, selector, value))
            })
            .collect();
        if sent.len() > 1 {
            let names: Vec<&str> = sent.iter().map(|(name, _, _)| *name).collect();
            return Err(format!(
                "Send one identity selector, not {}.",
                names.join(" and ")
            ));
        }
        let resource = values(parameters, "resource")
            .first()
            .copied()
            .ok_or_else(|| "The resource query parameter is required.".to_owned())?;
        Ok(TokenRequest {
            resource,
            selector: sent.first().map(|&(_, selector, value)| (selector, value)),
        })
    }

    /// Azure's answer when a request's selector names no identity assigned to the host. Neither
    /// body is documented; each is the one released clients log, such as in
    /// <https://github.com/Azure/azure-sdk-for-net/issues/46308> for IMDS and
    /// <https://github.com/Azure/logicapps/issues/1497> for App Service.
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
            .filter_map(|pair| pair.split_once('='))
            .map(|(key, value)| {
                (
                    percent_decode_str(key).decode_utf8_lossy().into_owned(),
                    percent_decode_str(value).decode_utf8_lossy().into_owned(),
                )
            })
            .collect()
    }

    /// The object ID of the identity a request selects: the system-assigned identity without a
    /// selector, and otherwise the user-assigned identity the selector names. A selector never
    /// falls back to the system-assigned identity.
    fn assigned_identity(
        &self,
        configuration: &Configuration,
        selector: Option<(Selector, &str)>,
    ) -> Option<String> {
        let tenant = self.directory.tenant(&configuration.tenant)?;
        let Some((selector, value)) = selector else {
            return Some(configuration.system_assigned.clone());
        };
        configuration
            .user_assigned
            .iter()
            .find(|object_id| {
                tenant
                    .resource(Collection::ServicePrincipals, object_id)
                    .is_some_and(|principal| selector.names(value, object_id, principal.graph()))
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
            return Self::error(
                StatusCode::BAD_REQUEST,
                "The managed identity host is not configured.",
            );
        };
        let Some(identity) = self.assigned_identity(&configuration, request.selector) else {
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
