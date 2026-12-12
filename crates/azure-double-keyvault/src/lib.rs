//! The documented Azure Key Vault secrets data-plane operations used by Azure Double scenarios.

use azure_double_provider::{
    Bytes, Call, Host, Provider, Response, Route, http::StatusCode, http::header::CONTENT_TYPE,
};
use azure_double_state::{Precondition, Store};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Secret {
    name: String,
    value: String,
    content_type: Option<String>,
    enabled: Option<bool>,
    tags: Option<Value>,
}

/// A stateful Key Vault secrets provider.
#[derive(Debug, Default)]
pub struct KeyVault {
    secrets: Store<Secret>,
}

impl KeyVault {
    fn response(status: StatusCode, body: Value) -> Response {
        azure_double_provider::http::Response::builder()
            .status(status)
            .header(CONTENT_TYPE, "application/json")
            .body(Bytes::from(body.to_string()))
            .expect("static response builder is valid")
    }

    fn uri(call: &Call<'_>, name: &str, version: &str) -> String {
        format!(
            "{}secrets/{name}/{version}",
            call.origins
                .get(Host::KeyVault)
                .unwrap_or("http://127.0.0.1/")
        )
    }
}

impl Provider for KeyVault {
    fn routes(&self) -> Vec<Route> {
        vec![
            Route {
                id: "set-secret",
                host: Host::KeyVault,
                method: "PUT".parse().unwrap(),
                path: "/secrets/{name}",
            },
            Route {
                id: "get-secret",
                host: Host::KeyVault,
                method: "GET".parse().unwrap(),
                path: "/secrets/{name}",
            },
            Route {
                id: "get-secret-version",
                host: Host::KeyVault,
                method: "GET".parse().unwrap(),
                path: "/secrets/{name}/{version}",
            },
            Route {
                id: "list-secrets",
                host: Host::KeyVault,
                method: "GET".parse().unwrap(),
                path: "/secrets",
            },
        ]
    }

    fn handle(&self, call: &Call<'_>) -> Response {
        let name = call.param("name").unwrap_or_default();
        match call.route {
            "set-secret" => {
                let Ok(input) = serde_json::from_slice::<Value>(call.request.body()) else {
                    return Self::response(
                        StatusCode::BAD_REQUEST,
                        json!({"error":{"code":"InvalidRequest"}}),
                    );
                };
                let Some(value) = input.get("value").and_then(Value::as_str) else {
                    return Self::response(
                        StatusCode::BAD_REQUEST,
                        json!({"error":{"code":"InvalidRequest"}}),
                    );
                };
                let secret = Secret {
                    name: name.to_owned(),
                    value: value.to_owned(),
                    content_type: input
                        .get("contentType")
                        .and_then(Value::as_str)
                        .map(str::to_owned),
                    enabled: input
                        .get("attributes")
                        .and_then(|v| v.get("enabled"))
                        .and_then(Value::as_bool),
                    tags: input.get("tags").cloned(),
                };
                let version = self
                    .secrets
                    .put(name, secret, Precondition::None)
                    .expect("unconditional put cannot fail");
                Self::response(
                    StatusCode::OK,
                    json!({"value":value,"id":Self::uri(call,name,&version.to_string()),"attributes":{"enabled":true}}),
                )
            }
            "get-secret" | "get-secret-version" => {
                let version = call.param("version");
                let entry = if let Some(version) = version {
                    self.secrets.get(version)
                } else {
                    self.secrets.get(name)
                };
                let Some(entry) = entry else {
                    return Self::response(
                        StatusCode::NOT_FOUND,
                        json!({"error":{"code":"SecretNotFound"}}),
                    );
                };
                Self::response(
                    StatusCode::OK,
                    json!({"value":entry.value.value,"id":Self::uri(call,name,&entry.version.to_string()),"attributes":{"enabled":entry.value.enabled.unwrap_or(true)},"contentType":entry.value.content_type,"tags":entry.value.tags}),
                )
            }
            "list-secrets" => {
                let value = self.secrets.snapshot().iter().map(|(_, v)| json!({"id":Self::uri(call,&v.value.name,&v.version.to_string()),"attributes":{"enabled":v.value.enabled.unwrap_or(true)}})).collect::<Vec<_>>();
                Self::response(StatusCode::OK, json!({"value":value}))
            }
            _ => Self::response(StatusCode::NOT_FOUND, json!({"error":{"code":"NotFound"}})),
        }
    }
}

