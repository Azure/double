//! The Azure Key Vault secrets data-plane provider.

use std::collections::BTreeMap;

use azure_double_provider::{
    Bytes, Call, Host, Provider, Response, Route, http::StatusCode, http::header::CONTENT_TYPE,
};
use azure_double_state::{Precondition, Store};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Debug, Clone, Serialize, Deserialize)]
struct SecretVersion {
    version: String,
    value: String,
    content_type: Option<String>,
    enabled: bool,
    not_before: Option<i64>,
    expires: Option<i64>,
    tags: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Secret {
    name: String,
    versions: Vec<SecretVersion>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct DeletedSecret {
    secret: Secret,
    recovery_id: String,
    deleted_date: i64,
    scheduled_purge_date: i64,
}

/// A stateful Key Vault secrets provider.
#[derive(Debug, Default)]
pub struct KeyVault {
    secrets: Store<Secret>,
    deleted: Store<DeletedSecret>,
}

impl KeyVault {
    fn response(status: StatusCode, body: Value) -> Response {
        azure_double_provider::http::Response::builder()
            .status(status)
            .header(CONTENT_TYPE, "application/json")
            .body(Bytes::from(body.to_string()))
            .expect("static response builder is valid")
    }

    fn empty(status: StatusCode) -> Response {
        azure_double_provider::http::Response::builder()
            .status(status)
            .body(Bytes::new())
            .expect("static response builder is valid")
    }

    fn origin<'a>(call: &'a Call<'_>) -> &'a str {
        call.origins
            .get(Host::KeyVault)
            .unwrap_or("http://127.0.0.1/")
    }

    fn uri(call: &Call<'_>, name: &str, version: &str) -> String {
        format!("{}secrets/{name}/{version}", Self::origin(call))
    }

    fn deleted_uri(call: &Call<'_>, name: &str) -> String {
        format!("{}deletedsecrets/{name}", Self::origin(call))
    }

    fn input(call: &Call<'_>) -> Result<Value, Response> {
        serde_json::from_slice(call.request.body()).map_err(|_| {
            Self::response(
                StatusCode::BAD_REQUEST,
                json!({"error":{"code":"InvalidRequest"}}),
            )
        })
    }

    fn tags(value: Option<&Value>) -> BTreeMap<String, String> {
        value
            .and_then(Value::as_object)
            .into_iter()
            .flat_map(|object| object.iter())
            .filter_map(|(key, value)| Some((key.clone(), value.as_str()?.to_owned())))
            .collect()
    }

    fn item(
        call: &Call<'_>,
        secret: &Secret,
        version: &SecretVersion,
        include_value: bool,
    ) -> Value {
        let mut item = json!({
            "id": Self::uri(call, &secret.name, &version.version),
            "attributes": {
                "enabled": version.enabled,
                "nbf": version.not_before,
                "exp": version.expires
            },
            "contentType": version.content_type,
            "tags": version.tags
        });
        if include_value {
            item["value"] = Value::String(version.value.clone());
        }
        item
    }

    fn query(call: &Call<'_>, name: &str) -> Option<String> {
        call.request.uri().query().and_then(|query| {
            query.split('&').find_map(|part| {
                let (key, value) = part.split_once('=')?;
                (key == name).then(|| value.to_owned())
            })
        })
    }

    fn page(call: &Call<'_>, items: Vec<Value>) -> Response {
        let offset = Self::query(call, "continuation")
            .and_then(|value| value.parse::<usize>().ok())
            .unwrap_or(0);
        let max = Self::query(call, "maxresults")
            .and_then(|value| value.parse::<usize>().ok())
            .unwrap_or(items.len())
            .max(1);
        let total = items.len();
        let page = items
            .into_iter()
            .skip(offset)
            .take(max)
            .collect::<Vec<_>>();
        let has_next = offset.saturating_add(page.len()) < total;
        let mut body = json!({"value": page});
        if has_next {
            body["nextLink"] = Value::String(format!(
                "{}{}?maxresults={max}&continuation={}",
                Self::origin(call),
                call.request.uri().path().trim_start_matches('/'),
                offset + max
            ));
        }
        Self::response(StatusCode::OK, body)
    }

    fn secret(&self, name: &str) -> Option<Secret> {
        self.secrets.get(name).map(|entry| (*entry.value).clone())
    }

    fn set(&self, call: &Call<'_>, name: &str) -> Response {
        let input = match Self::input(call) {
            Ok(input) => input,
            Err(response) => return response,
        };
        let Some(value) = input.get("value").and_then(Value::as_str) else {
            return Self::response(
                StatusCode::BAD_REQUEST,
                json!({"error":{"code":"InvalidRequest"}}),
            );
        };
        let current = self.secret(name);
        let version = self
            .secrets
            .get(name)
            .map_or(1, |entry| entry.version.get() + 1);
        let mut versions = current.map_or_else(Vec::new, |secret| secret.versions);
        let attributes = input.get("attributes");
        versions.push(SecretVersion {
            version: version.to_string(),
            value: value.to_owned(),
            content_type: input
                .get("contentType")
                .and_then(Value::as_str)
                .map(str::to_owned),
            enabled: attributes
                .and_then(|v| v.get("enabled"))
                .and_then(Value::as_bool)
                .unwrap_or(true),
            not_before: attributes
                .and_then(|v| v.get("nbf"))
                .and_then(Value::as_i64),
            expires: attributes
                .and_then(|v| v.get("exp"))
                .and_then(Value::as_i64),
            tags: Self::tags(input.get("tags")),
        });
        let secret = Secret {
            name: name.to_owned(),
            versions,
        };
        self.secrets
            .put(name, secret.clone(), Precondition::None)
            .expect("unconditional put");
        let latest = secret.versions.last().expect("set creates a version");
        Self::response(StatusCode::OK, Self::item(call, &secret, latest, true))
    }

    fn find<'a>(secret: &'a Secret, version: Option<&str>) -> Option<&'a SecretVersion> {
        version
            .and_then(|version| secret.versions.iter().find(|item| item.version == version))
            .or_else(|| secret.versions.last())
    }

    fn get(&self, call: &Call<'_>, name: &str, version: Option<&str>) -> Response {
        let Some(secret) = self.secret(name) else {
            return Self::response(
                StatusCode::NOT_FOUND,
                json!({"error":{"code":"SecretNotFound"}}),
            );
        };
        let Some(version) = Self::find(&secret, version) else {
            return Self::response(
                StatusCode::NOT_FOUND,
                json!({"error":{"code":"SecretNotFound"}}),
            );
        };
        Self::response(StatusCode::OK, Self::item(call, &secret, version, true))
    }

    fn update(&self, call: &Call<'_>, name: &str) -> Response {
        let input = match Self::input(call) {
            Ok(input) => input,
            Err(response) => return response,
        };
        let Some(mut secret) = self.secret(name) else {
            return Self::response(
                StatusCode::NOT_FOUND,
                json!({"error":{"code":"SecretNotFound"}}),
            );
        };
        let version = call
            .param("version")
            .map(str::to_owned)
            .or_else(|| secret.versions.last().map(|v| v.version.clone()));
        let Some(version) = version else {
            return Self::response(
                StatusCode::NOT_FOUND,
                json!({"error":{"code":"SecretNotFound"}}),
            );
        };
        let Some(item) = secret
            .versions
            .iter_mut()
            .find(|item| item.version == version)
        else {
            return Self::response(
                StatusCode::NOT_FOUND,
                json!({"error":{"code":"SecretNotFound"}}),
            );
        };
        if let Some(tags) = input.get("tags") {
            item.tags = Self::tags(Some(tags));
        }
        if let Some(content_type) = input.get("contentType").and_then(Value::as_str) {
            item.content_type = Some(content_type.to_owned());
        }
        if let Some(enabled) = input
            .get("attributes")
            .and_then(|v| v.get("enabled"))
            .and_then(Value::as_bool)
        {
            item.enabled = enabled;
        }
        let result = item.clone();
        let _ = self.secrets.put(name, secret.clone(), Precondition::None);
        Self::response(StatusCode::OK, Self::item(call, &secret, &result, true))
    }

    fn list(&self, call: &Call<'_>, versions: bool, name: Option<&str>) -> Response {
        let items = self
            .secrets
            .snapshot()
            .iter()
            .flat_map(|(_, entry)| {
                let secret = &entry.value;
                if versions && name != Some(secret.name.as_str()) {
                    return Vec::new();
                }
                if versions {
                    secret
                        .versions
                        .iter()
                        .map(|version| Self::item(call, secret, version, false))
                        .collect::<Vec<_>>()
                } else {
                    secret
                        .versions
                        .last()
                        .map(|version| vec![Self::item(call, secret, version, false)])
                        .unwrap_or_default()
                }
            })
            .collect();
        Self::page(call, items)
    }

    fn delete(&self, call: &Call<'_>, name: &str) -> Response {
        let Some(secret) = self.secret(name) else {
            return Self::response(
                StatusCode::NOT_FOUND,
                json!({"error":{"code":"SecretNotFound"}}),
            );
        };
        let deleted = DeletedSecret {
            secret,
            recovery_id: format!("{}deletedsecrets/{name}", Self::origin(call)),
            deleted_date: 1893456000,
            scheduled_purge_date: 1894060800,
        };
        let _ = self.deleted.put(name, deleted.clone(), Precondition::None);
        let _ = self.secrets.delete(name, Precondition::None);
        Self::response(
            StatusCode::OK,
            json!({
                "recoveryId": deleted.recovery_id,
                "deletedDate": deleted.deleted_date,
                "scheduledPurgeDate": deleted.scheduled_purge_date
            }),
        )
    }

    fn deleted(&self, call: &Call<'_>, name: Option<&str>) -> Response {
        if let Some(name) = name {
            return self.deleted.get(name).map_or_else(
                || {
                    Self::response(
                        StatusCode::NOT_FOUND,
                        json!({"error":{"code":"SecretNotFound"}}),
                    )
                },
                |entry| {
                    Self::response(
                        StatusCode::OK,
                        json!({
                            "id": Self::deleted_uri(call, name),
                            "recoveryId": entry.value.recovery_id,
                            "deletedDate": entry.value.deleted_date,
                            "scheduledPurgeDate": entry.value.scheduled_purge_date
                        }),
                    )
                },
            );
        }
        let items = self
            .deleted
            .snapshot()
            .iter()
            .map(|(name, entry)| {
                json!({
                    "id": Self::deleted_uri(call, name),
                    "recoveryId": entry.value.recovery_id,
                    "deletedDate": entry.value.deleted_date,
                    "scheduledPurgeDate": entry.value.scheduled_purge_date
                })
            })
            .collect();
        Self::page(call, items)
    }

    fn backup(&self, _call: &Call<'_>, name: &str) -> Response {
        let Some(secret) = self.secret(name) else {
            return Self::response(
                StatusCode::NOT_FOUND,
                json!({"error":{"code":"SecretNotFound"}}),
            );
        };
        let bytes = serde_json::to_vec(&secret).expect("secret is serializable");
        Self::response(
            StatusCode::OK,
            json!({"value": URL_SAFE_NO_PAD.encode(bytes)}),
        )
    }

    fn restore(&self, call: &Call<'_>) -> Response {
        let input = match Self::input(call) {
            Ok(input) => input,
            Err(response) => return response,
        };
        let Some(encoded) = input.get("value").and_then(Value::as_str) else {
            return Self::response(
                StatusCode::BAD_REQUEST,
                json!({"error":{"code":"InvalidRequest"}}),
            );
        };
        let Ok(bytes) = URL_SAFE_NO_PAD.decode(encoded) else {
            return Self::response(
                StatusCode::BAD_REQUEST,
                json!({"error":{"code":"InvalidRequest"}}),
            );
        };
        let Ok(secret) = serde_json::from_slice::<Secret>(&bytes) else {
            return Self::response(
                StatusCode::BAD_REQUEST,
                json!({"error":{"code":"InvalidRequest"}}),
            );
        };
        let name = secret.name.clone();
        let _ = self.secrets.put(&name, secret, Precondition::None);
        Self::response(StatusCode::OK, json!({}))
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
                id: "update-secret",
                host: Host::KeyVault,
                method: "PATCH".parse().unwrap(),
                path: "/secrets/{name}/{version}",
            },
            Route {
                id: "list-secrets",
                host: Host::KeyVault,
                method: "GET".parse().unwrap(),
                path: "/secrets",
            },
            Route {
                id: "list-secret-versions",
                host: Host::KeyVault,
                method: "GET".parse().unwrap(),
                path: "/secrets/{name}/versions",
            },
            Route {
                id: "delete-secret",
                host: Host::KeyVault,
                method: "DELETE".parse().unwrap(),
                path: "/secrets/{name}",
            },
            Route {
                id: "backup-secret",
                host: Host::KeyVault,
                method: "POST".parse().unwrap(),
                path: "/secrets/{name}/backup",
            },
            Route {
                id: "restore-secret",
                host: Host::KeyVault,
                method: "POST".parse().unwrap(),
                path: "/secrets/restore",
            },
            Route {
                id: "list-deleted",
                host: Host::KeyVault,
                method: "GET".parse().unwrap(),
                path: "/deletedsecrets",
            },
            Route {
                id: "get-deleted",
                host: Host::KeyVault,
                method: "GET".parse().unwrap(),
                path: "/deletedsecrets/{name}",
            },
            Route {
                id: "recover-secret",
                host: Host::KeyVault,
                method: "POST".parse().unwrap(),
                path: "/deletedsecrets/{name}/recover",
            },
            Route {
                id: "purge-secret",
                host: Host::KeyVault,
                method: "DELETE".parse().unwrap(),
                path: "/deletedsecrets/{name}",
            },
        ]
    }

    fn handle(&self, call: &Call<'_>) -> Response {
        let name = call.param("name").unwrap_or_default();
        match call.route {
            "set-secret" => self.set(call, name),
            "get-secret" => self.get(call, name, None),
            "get-secret-version" => self.get(call, name, call.param("version")),
            "update-secret" => self.update(call, name),
            "list-secrets" => self.list(call, false, None),
            "list-secret-versions" => self.list(call, true, Some(name)),
            "delete-secret" => self.delete(call, name),
            "backup-secret" => self.backup(call, name),
            "restore-secret" => self.restore(call),
            "list-deleted" => self.deleted(call, None),
            "get-deleted" => self.deleted(call, Some(name)),
            "recover-secret" => self.deleted.get(name).map_or_else(
                || {
                    Self::response(
                        StatusCode::NOT_FOUND,
                        json!({"error":{"code":"SecretNotFound"}}),
                    )
                },
                |entry| {
                    let secret = &entry.value.secret;
                    let latest = secret
                        .versions
                        .last()
                        .expect("a deleted secret has a version");
                    let _ = self
                        .secrets
                        .put(name, secret.clone(), Precondition::None);
                    let _ = self.deleted.delete(name, Precondition::None);
                    Self::response(StatusCode::OK, Self::item(call, secret, latest, true))
                },
            ),
            "purge-secret" => {
                if self.deleted.delete(name, Precondition::None).is_ok() {
                    Self::empty(StatusCode::NO_CONTENT)
                } else {
                    Self::response(
                        StatusCode::NOT_FOUND,
                        json!({"error":{"code":"SecretNotFound"}}),
                    )
                }
            }
            _ => Self::response(StatusCode::NOT_FOUND, json!({"error":{"code":"NotFound"}})),
        }
    }
}
