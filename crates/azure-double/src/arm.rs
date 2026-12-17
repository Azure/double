//! The local Resource Manager: the cloud metadata `az cloud register` reads before sign-in, and
//! the `Microsoft.KeyVault` vaults a caller creates, reads and deletes.

use std::sync::Arc;

use azure_double_ambient::ServiceClock;
use azure_double_directory::{Collection, Directory};
use azure_double_keyvault::{Vaults, VaultsReply};
use azure_double_provider::http::{self, Method, StatusCode, Uri};
use azure_double_provider::{Call, Host, Origins, Provider, Response, Route};
use serde_json::{Value, json};

use crate::bearer;

/// The one `Microsoft.KeyVault` api-version the vault routes serve, the version the released
/// `Azure.ResourceManager.KeyVault` 1.5.0 client sends.
const KEY_VAULT_API_VERSION: &str = "2026-05-15";

/// The application ID of Azure Resource Manager, an audience its tokens may carry.
const RESOURCE_MANAGER_APPLICATION: &str = "797f4846-ba00-4fd7-ba43-dac1f8f63013";

const VAULT: &str = "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.KeyVault/vaults/{vaultName}";

pub struct ResourceManager {
    directory: Arc<Directory>,
    clock: ServiceClock,
    vaults: Vaults,
}

impl ResourceManager {
    pub fn new(directory: Arc<Directory>, clock: ServiceClock, vaults: Vaults) -> Self {
        Self {
            directory,
            clock,
            vaults,
        }
    }

    /// Answers a vault request: the caller needs a token for the Resource Manager from a tenant
    /// that owns the subscription, at the one supported api-version.
    fn vault(&self, call: &Call<'_>) -> Response {
        let origin = call.origins.get(Host::ResourceManager).unwrap_or_default();
        let audiences = [
            origin,
            origin.trim_end_matches('/'),
            RESOURCE_MANAGER_APPLICATION,
        ];
        let Some(verified) = bearer::verify(
            call,
            &self.directory,
            &self.clock,
            || call.origins.get(Host::Authority).map(str::to_owned),
            &audiences,
            "Resource Manager",
        ) else {
            return reply(&VaultsReply {
                status: StatusCode::UNAUTHORIZED,
                body: Some(json!({"error": {
                    "code": "InvalidAuthenticationToken",
                    "message": "The access token is missing or invalid. Supply a token for the Resource Manager from the local sign-in authority."
                }})),
            });
        };
        if !api_version_is(call, KEY_VAULT_API_VERSION) {
            return reply(&VaultsReply {
                status: StatusCode::BAD_REQUEST,
                body: Some(json!({"error": {
                    "code": "UnsupportedApiVersion",
                    "message": format!("Azure Double requires api-version={KEY_VAULT_API_VERSION} exactly once for Microsoft.KeyVault/vaults.")
                }})),
            });
        }
        let subscription = call.param("subscriptionId").unwrap_or_default();
        let group = call.param("resourceGroupName").unwrap_or_default();
        let name = call.param("vaultName").unwrap_or_default();
        if verified
            .tenant
            .resource(Collection::Subscriptions, subscription)
            .is_none()
        {
            return reply(&VaultsReply {
                status: StatusCode::NOT_FOUND,
                body: Some(json!({"error": {
                    "code": "SubscriptionNotFound",
                    "message": format!("The subscription '{subscription}' could not be found.")
                }})),
            });
        }
        let id = format!(
            "/subscriptions/{subscription}/resourceGroups/{group}/providers/Microsoft.KeyVault/vaults/{name}"
        );
        let answer = match *call.request.method() {
            Method::PUT => self.vaults.put(
                call.origins,
                &id,
                verified.tenant.id(),
                name,
                call.request.body(),
            ),
            Method::DELETE => self.vaults.delete(&id, name),
            _ => self.vaults.get(&id, name),
        };
        reply(&answer)
    }
}

fn api_version_is(call: &Call<'_>, version: &str) -> bool {
    let query = call.request.uri().query().unwrap_or_default();
    let mut versions = query
        .split('&')
        .filter(|field| field.split('=').next() == Some("api-version"));
    versions.next() == Some(&format!("api-version={version}")) && versions.next().is_none()
}

fn reply(answer: &VaultsReply) -> Response {
    let builder = http::Response::builder().status(answer.status);
    match &answer.body {
        Some(body) => builder
            .header("content-type", "application/json; charset=utf-8")
            .body(body.to_string().into()),
        None => builder.body(azure_double_provider::Bytes::new()),
    }
    .expect("static response headers are valid")
}

impl Provider for ResourceManager {
    fn routes(&self) -> Vec<Route> {
        let vault = |id, method| Route {
            id,
            host: Host::ResourceManager,
            method,
            path: VAULT,
        };
        vec![
            Route {
                id: "metadata",
                host: Host::ResourceManager,
                method: Method::GET,
                path: "/metadata/endpoints",
            },
            vault("vault-create-or-update", Method::PUT),
            vault("vault-get", Method::GET),
            vault("vault-delete", Method::DELETE),
        ]
    }

    fn handle(&self, call: &Call<'_>) -> Response {
        if call.route != "metadata" {
            return self.vault(call);
        }
        let query = call.request.uri().query().unwrap_or_default();
        let versions = query
            .split('&')
            .filter(|field| field.split('=').next() == Some("api-version"));
        let (status, body) = if !versions.eq(["api-version=2022-09-01"]) {
            (
                StatusCode::BAD_REQUEST,
                json!({"error": {
                    "code": "UnsupportedApiVersion",
                    "message": "Azure Double requires api-version=2022-09-01 exactly once for GET /metadata/endpoints."
                }}),
            )
        } else if let Some(document) = metadata(call.origins) {
            (StatusCode::OK, document)
        } else {
            (
                StatusCode::SERVICE_UNAVAILABLE,
                json!({"error": {
                    "code": "ServiceUnavailable",
                    "message": "Azure Double needs complete local service addresses for GET /metadata/endpoints."
                }}),
            )
        };
        http::Response::builder()
            .status(status)
            .header("content-type", "application/json; charset=utf-8")
            .body(body.to_string().into())
            .expect("static response headers are valid")
    }
}

fn metadata(origins: &Origins) -> Option<Value> {
    let resource_manager = origins.get(Host::ResourceManager)?;
    let vault = origins.get(Host::KeyVault)?.parse::<Uri>().ok()?;
    let default_port = match vault.scheme_str()? {
        "https" => 443,
        "http" => 80,
        _ => return None,
    };
    let port = vault.port_u16().unwrap_or(default_port);
    Some(json!({
        "name": "AzureDouble",
        "resourceManager": resource_manager,
        "microsoftGraphResourceId": origins.get(Host::Graph)?,
        "authentication": {
            "loginEndpoint": origins.get(Host::Authority)?,
            "audiences": [resource_manager]
        },
        "suffixes": {"keyVaultDns": format!("vault.localhost:{port}")}
    }))
}
