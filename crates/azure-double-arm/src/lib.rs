//! The Azure Resource Manager provider: the public cloud metadata that `az cloud register`
//! reads before sign-in.

use azure_double_provider::http::{self, Method, StatusCode, Uri};
use azure_double_provider::registry::{Built, Declaration};
use azure_double_provider::{Call, Host, Origins, Provider, Response, Route};
use serde_json::{Value, json};

/// Declares the Resource Manager provider. It needs no shared handle.
#[must_use]
pub fn declaration() -> Declaration {
    Declaration::new(
        "arm",
        "Azure Resource Manager cloud metadata.",
        |_handles| Ok(Built::new().provider(Box::new(ResourceManager))),
    )
    .hosts(&[Host::ResourceManager])
}

/// Serves the cloud metadata document at the Resource Manager listener.
#[derive(Debug)]
pub struct ResourceManager;

impl Provider for ResourceManager {
    fn routes(&self) -> Vec<Route> {
        vec![Route {
            id: "metadata",
            host: Host::ResourceManager,
            method: Method::GET,
            path: "/metadata/endpoints",
        }]
    }

    fn handle(&self, call: &Call<'_>) -> Response {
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
