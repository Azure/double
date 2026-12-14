//! The Azure Key Vault secrets data-plane provider.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

use azure_double_ambient::ServiceClock;
use azure_double_directory::Directory;
use azure_double_provider::{
    Ask, Bytes, Call, Decision, Field, Host, Kind, Manage, ManagementError, Operation, Output,
    Plane, Provider, Record, Reply, Response, Route,
    http::{Method, StatusCode, header::CONTENT_TYPE},
};
use azure_double_state::{Precondition, Store};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use serde_json::{Value, json};

mod authentication;
mod authority;
mod declaration;

pub use declaration::declaration;

const DOCUMENT: Field = Field {
    name: "document",
    kind: Kind::Document,
    required: true,
    summary: "The local vault's tenant, authority, grants and optional clock override.",
};
static REQUEST_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone)]
struct SecretVersion {
    version: String,
    value: String,
    content_type: Option<String>,
    enabled: bool,
    not_before: Option<i64>,
    expires: Option<i64>,
    created: i64,
    updated: i64,
    tags: BTreeMap<String, String>,
}

#[derive(Debug, Clone)]
struct Secret {
    name: String,
    versions: Vec<SecretVersion>,
}

#[derive(Debug, Clone)]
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
    directory: Arc<Directory>,
    configuration: Store<Value>,
    clock: ServiceClock,
}

impl KeyVault {
    /// Creates a provider that reads the runtime's shared tenant store, on its own clock that
    /// follows the host.
    #[must_use]
    pub fn new(directory: Arc<Directory>) -> Self {
        Self::with_clock(directory, ServiceClock::new())
    }

    /// Creates a provider that reads the runtime's shared tenant store on the instance's service
    /// clock, which dates secret versions and deletions and checks token lifetimes.
    #[must_use]
    pub fn with_clock(directory: Arc<Directory>, clock: ServiceClock) -> Self {
        Self {
            secrets: Store::new(),
            deleted: Store::new(),
            directory,
            configuration: Store::new(),
            clock,
        }
    }

    fn now(&self) -> i64 {
        let configuration = self.configuration.get("vault");
        configuration
            .as_ref()
            .and_then(|entry| entry.value["time"].as_i64())
            .unwrap_or_else(|| {
                i64::try_from(
                    self.clock
                        .now()
                        .duration_since(SystemTime::UNIX_EPOCH)
                        .expect("the host clock is after the Unix epoch")
                        .as_secs(),
                )
                .expect("the host time fits an epoch integer")
            })
    }

    fn response(status: StatusCode, body: &Value) -> Response {
        azure_double_provider::http::Response::builder()
            .status(status)
            .header(
                "x-ms-request-id",
                format!("local-{}", REQUEST_ID.fetch_add(1, Ordering::Relaxed)),
            )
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

    fn input(call: &Call<'_>) -> Result<Value, Response> {
        serde_json::from_slice(call.request.body()).map_err(|_error| {
            Self::response(
                StatusCode::BAD_REQUEST,
                &json!({"error":{"code":"InvalidRequest"}}),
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
                "created": version.created,
                "updated": version.updated,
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
            .unwrap_or(25)
            .max(1);
        let total = items.len();
        let page = items.into_iter().skip(offset).take(max).collect::<Vec<_>>();
        let has_next = offset.saturating_add(page.len()) < total;
        let mut body = json!({"value": page});
        if has_next {
            let page_size = Self::query(call, "maxresults")
                .map_or_else(String::new, |size| format!("&maxresults={size}"));
            body["nextLink"] = Value::String(format!(
                "{}{}?api-version={}{page_size}&continuation={}",
                Self::origin(call),
                call.request.uri().path().trim_start_matches('/'),
                Self::query(call, "api-version").unwrap_or_default(),
                offset + max
            ));
        }
        Self::response(StatusCode::OK, &body)
    }

    fn secret(&self, name: &str) -> Option<Secret> {
        self.secrets.get(name).map(|entry| (*entry.value).clone())
    }

    fn purge_protected(&self) -> bool {
        self.configuration
            .get("vault")
            .as_ref()
            .and_then(|entry| entry.value["purgeProtection"].as_bool())
            .unwrap_or(false)
    }

    fn set(&self, call: &Call<'_>, name: &str) -> Response {
        let input = match Self::input(call) {
            Ok(input) => input,
            Err(response) => return response,
        };
        let Some(value) = input.get("value").and_then(Value::as_str) else {
            return Self::response(
                StatusCode::BAD_REQUEST,
                &json!({"error":{"code":"InvalidRequest"}}),
            );
        };
        let current = self.secret(name);
        let version = self
            .secrets
            .get(name)
            .map_or(1, |entry| entry.version.get() + 1);
        let mut versions = current.map_or_else(Vec::new, |secret| secret.versions);
        let attributes = input.get("attributes");
        let now = self.now();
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
            created: now,
            updated: now,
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
        Self::response(StatusCode::OK, &Self::item(call, &secret, latest, true))
    }

    fn find<'a>(secret: &'a Secret, version: Option<&str>) -> Option<&'a SecretVersion> {
        match version {
            Some(version) => secret.versions.iter().find(|item| item.version == version),
            None => secret.versions.last(),
        }
    }

    fn get(&self, call: &Call<'_>, name: &str, version: Option<&str>) -> Response {
        let Some(secret) = self.secret(name) else {
            return Self::response(
                StatusCode::NOT_FOUND,
                &json!({"error":{"code":"SecretNotFound","message":"The requested secret was not found."}}),
            );
        };
        let Some(version) = Self::find(&secret, version) else {
            return Self::response(
                StatusCode::NOT_FOUND,
                &json!({"error":{"code":"SecretNotFound","message":"The requested secret version was not found."}}),
            );
        };
        if !version.enabled {
            return Self::response(
                StatusCode::FORBIDDEN,
                &json!({"error":{"code":"Forbidden","message":"The secret is disabled."}}),
            );
        }
        Self::response(StatusCode::OK, &Self::item(call, &secret, version, true))
    }

    fn update(&self, call: &Call<'_>, name: &str) -> Response {
        let input = match Self::input(call) {
            Ok(input) => input,
            Err(response) => return response,
        };
        let Some(mut secret) = self.secret(name) else {
            return Self::response(
                StatusCode::NOT_FOUND,
                &json!({"error":{"code":"SecretNotFound"}}),
            );
        };
        let version = call
            .param("version")
            .map(str::to_owned)
            .or_else(|| secret.versions.last().map(|v| v.version.clone()));
        let Some(version) = version else {
            return Self::response(
                StatusCode::NOT_FOUND,
                &json!({"error":{"code":"SecretNotFound"}}),
            );
        };
        let Some(item) = secret
            .versions
            .iter_mut()
            .find(|item| item.version == version)
        else {
            return Self::response(
                StatusCode::NOT_FOUND,
                &json!({"error":{"code":"SecretNotFound"}}),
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
        if let Some(not_before) = input["attributes"]["nbf"].as_i64() {
            item.not_before = Some(not_before);
        }
        if let Some(expires) = input["attributes"]["exp"].as_i64() {
            item.expires = Some(expires);
        }
        item.updated = self.now();
        let result = item.clone();
        self.secrets
            .put(name, secret.clone(), Precondition::None)
            .expect("unconditional update");
        Self::response(StatusCode::OK, &Self::item(call, &secret, &result, true))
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
                &json!({"error":{"code":"SecretNotFound"}}),
            );
        };
        let deleted = DeletedSecret {
            secret,
            recovery_id: format!("{}deletedsecrets/{name}", Self::origin(call)),
            deleted_date: self.now(),
            scheduled_purge_date: self.now() + 90 * 86_400,
        };
        let _ = self.deleted.put(name, deleted.clone(), Precondition::None);
        let _ = self.secrets.delete(name, Precondition::None);
        Self::response(StatusCode::OK, &Self::deleted_item(call, &deleted, true))
    }

    fn deleted_item(call: &Call<'_>, deleted: &DeletedSecret, include_value: bool) -> Value {
        let version = deleted
            .secret
            .versions
            .last()
            .expect("a secret has a version");
        let mut item = Self::item(call, &deleted.secret, version, include_value);
        item["recoveryId"] = json!(deleted.recovery_id);
        item["deletedDate"] = json!(deleted.deleted_date);
        item["scheduledPurgeDate"] = json!(deleted.scheduled_purge_date);
        item
    }

    fn deleted(&self, call: &Call<'_>, name: Option<&str>) -> Response {
        if let Some(name) = name {
            return self.deleted.get(name).map_or_else(
                || {
                    Self::response(
                        StatusCode::NOT_FOUND,
                        &json!({"error":{"code":"SecretNotFound"}}),
                    )
                },
                |entry| {
                    Self::response(
                        StatusCode::OK,
                        &Self::deleted_item(call, &entry.value, true),
                    )
                },
            );
        }
        let items = self
            .deleted
            .snapshot()
            .iter()
            .map(|(_, entry)| Self::deleted_item(call, &entry.value, false))
            .collect();
        Self::page(call, items)
    }

    fn backup(&self, _call: &Call<'_>, name: &str) -> Response {
        let Some(secret) = self.secret(name) else {
            return Self::response(
                StatusCode::NOT_FOUND,
                &json!({"error":{"code":"SecretNotFound"}}),
            );
        };
        let versions = secret
            .versions
            .iter()
            .map(|version| {
                json!({
                    "version": version.version,
                    "value": version.value,
                    "content_type": version.content_type,
                    "enabled": version.enabled,
                    "not_before": version.not_before,
                    "expires": version.expires,
                    "created": version.created,
                    "updated": version.updated,
                    "tags": version.tags
                })
            })
            .collect::<Vec<_>>();
        let bytes = json!({"name": secret.name, "versions": versions}).to_string();
        Self::response(
            StatusCode::OK,
            &json!({"value": URL_SAFE_NO_PAD.encode(bytes)}),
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
                &json!({"error":{"code":"InvalidRequest"}}),
            );
        };
        let Ok(bytes) = URL_SAFE_NO_PAD.decode(encoded) else {
            return Self::response(
                StatusCode::BAD_REQUEST,
                &json!({"error":{"code":"Malformed backup blob","message":"The backup blob is malformed."}}),
            );
        };
        let Some(secret) = Self::read_backup(&bytes) else {
            return Self::response(
                StatusCode::BAD_REQUEST,
                &json!({"error":{"code":"Malformed backup blob","message":"The backup blob is malformed."}}),
            );
        };
        let name = secret.name.clone();
        let Some(latest) = secret.versions.last() else {
            return Self::response(
                StatusCode::BAD_REQUEST,
                &json!({"error":{"code":"InvalidRequest","message":"The backup has no secret versions."}}),
            );
        };
        let item = Self::item(call, &secret, latest, true);
        self.secrets
            .put(&name, secret, Precondition::None)
            .expect("unconditional restore");
        Self::response(StatusCode::OK, &item)
    }

    fn read_backup(bytes: &[u8]) -> Option<Secret> {
        let document: Value = serde_json::from_slice(bytes).ok()?;
        let versions = document
            .get("versions")?
            .as_array()?
            .iter()
            .map(|item| {
                let optional_text = |name| match item.get(name).unwrap_or(&Value::Null) {
                    Value::Null => Some(None),
                    Value::String(value) => Some(Some(value.clone())),
                    _ => None,
                };
                let optional_integer = |name| match item.get(name).unwrap_or(&Value::Null) {
                    Value::Null => Some(None),
                    value => Some(Some(value.as_i64()?)),
                };
                let tags = item
                    .get("tags")?
                    .as_object()?
                    .iter()
                    .map(|(key, value)| Some((key.clone(), value.as_str()?.to_owned())))
                    .collect::<Option<BTreeMap<_, _>>>()?;
                Some(SecretVersion {
                    version: item.get("version")?.as_str()?.to_owned(),
                    value: item.get("value")?.as_str()?.to_owned(),
                    content_type: optional_text("content_type")?,
                    enabled: item.get("enabled")?.as_bool()?,
                    not_before: optional_integer("not_before")?,
                    expires: optional_integer("expires")?,
                    created: item.get("created")?.as_i64()?,
                    updated: item.get("updated")?.as_i64()?,
                    tags,
                })
            })
            .collect::<Option<Vec<_>>>()?;
        Some(Secret {
            name: document.get("name")?.as_str()?.to_owned(),
            versions,
        })
    }
}

impl Provider for KeyVault {
    fn management(&self) -> Vec<Operation> {
        vec![
            Operation {
                id: "key-vault-configure",
                summary: "Configure the local Key Vault listener.",
                noun: "key vault",
                verb: "configure",
                method: Method::PUT,
                path: "/key-vault/configuration",
                input: &[DOCUMENT],
                output: Output::Item(&[DOCUMENT]),
            },
            Operation {
                id: "key-vault-show",
                summary: "Show the local Key Vault configuration.",
                noun: "key vault",
                verb: "show",
                method: Method::GET,
                path: "/key-vault/configuration",
                input: &[],
                output: Output::Item(&[DOCUMENT]),
            },
        ]
    }

    fn manage(&self, call: &Manage<'_>) -> Result<Reply, ManagementError> {
        if call.operation == "key-vault-configure" {
            let document = call
                .document("document")
                .expect("checked configuration document");
            let valid = document.keys().all(|key| {
                matches!(
                    key.as_str(),
                    "tenant"
                        | "authority"
                        | "authorityCertificate"
                        | "grants"
                        | "time"
                        | "purgeProtection"
                )
            }) && document
                .get("tenant")
                .and_then(Value::as_str)
                .is_some_and(|tenant| self.directory.tenant(tenant).is_some())
                && document
                    .get("authority")
                    .and_then(Value::as_str)
                    .is_some_and(|url| {
                        authority::local_uri(url)
                            .is_some_and(|uri| uri.path() == "/" && uri.query().is_none())
                    })
                && document
                    .get("authorityCertificate")
                    .is_none_or(Value::is_string)
                && document
                    .get("grants")
                    .and_then(Value::as_object)
                    .is_some_and(|grants| {
                        grants.values().all(|permissions| {
                            permissions.as_array().is_some_and(|permissions| {
                                permissions.iter().all(|permission| {
                                    matches!(
                                        permission.as_str(),
                                        Some(
                                            "set"
                                                | "get"
                                                | "list"
                                                | "delete"
                                                | "recover"
                                                | "purge"
                                                | "backup"
                                                | "restore"
                                        )
                                    )
                                })
                            })
                        })
                    })
                && document.get("time").is_none_or(Value::is_i64)
                && document
                    .get("purgeProtection")
                    .is_none_or(Value::is_boolean);
            if !valid {
                return Err(ManagementError::invalid_input(
                    "The vault configuration is invalid. Supply an imported tenant, a loopback authority origin and operation grants.",
                ));
            }
            let precondition = call.if_match.map_or(Precondition::Absent, |version| {
                Precondition::Matches(azure_double_state::Version::new(version))
            });
            self.configuration
                .put("vault", Value::Object(document.clone()), precondition)
                .map_err(|_failed| {
                    ManagementError::stale(
                        "Key Vault configuration",
                        call.if_match,
                        self.configuration
                            .get("vault")
                            .map(|entry| entry.version.get()),
                    )
                })?;
        }
        let entry = self.configuration.get("vault").ok_or_else(|| {
            ManagementError::not_found(
                "The vault is not configured. Run azure-double key vault configure.",
            )
        })?;
        Ok(Reply::Item(Record {
            fields: serde_json::Map::from_iter([("document".to_owned(), (*entry.value).clone())]),
            version: Some(entry.version.get()),
        }))
    }

    fn routes(&self) -> Vec<Route> {
        let mut routes = vec![
            Route {
                id: "set-secret",
                host: Host::KeyVault,
                method: Method::PUT,
                path: "/secrets/{name}",
            },
            Route {
                id: "get-secret",
                host: Host::KeyVault,
                method: Method::GET,
                path: "/secrets/{name}",
            },
            Route {
                id: "get-secret",
                host: Host::KeyVault,
                method: Method::GET,
                path: "/secrets/{name}/",
            },
            Route {
                id: "get-secret-version",
                host: Host::KeyVault,
                method: Method::GET,
                path: "/secrets/{name}/{version}",
            },
            Route {
                id: "update-secret",
                host: Host::KeyVault,
                method: Method::PATCH,
                path: "/secrets/{name}/{version}",
            },
            Route {
                id: "update-secret",
                host: Host::KeyVault,
                method: Method::PATCH,
                path: "/secrets/{name}/",
            },
            Route {
                id: "list-secrets",
                host: Host::KeyVault,
                method: Method::GET,
                path: "/secrets",
            },
            Route {
                id: "list-secret-versions",
                host: Host::KeyVault,
                method: Method::GET,
                path: "/secrets/{name}/versions",
            },
            Route {
                id: "delete-secret",
                host: Host::KeyVault,
                method: Method::DELETE,
                path: "/secrets/{name}",
            },
            Route {
                id: "backup-secret",
                host: Host::KeyVault,
                method: Method::POST,
                path: "/secrets/{name}/backup",
            },
            Route {
                id: "restore-secret",
                host: Host::KeyVault,
                method: Method::POST,
                path: "/secrets/restore",
            },
            Route {
                id: "list-deleted",
                host: Host::KeyVault,
                method: Method::GET,
                path: "/deletedsecrets",
            },
            Route {
                id: "get-deleted",
                host: Host::KeyVault,
                method: Method::GET,
                path: "/deletedsecrets/{name}",
            },
            Route {
                id: "recover-secret",
                host: Host::KeyVault,
                method: Method::POST,
                path: "/deletedsecrets/{name}/recover",
            },
            Route {
                id: "purge-secret",
                host: Host::KeyVault,
                method: Method::DELETE,
                path: "/deletedsecrets/{name}",
            },
        ];
        routes.sort_by_key(|route| route.path.matches('{').count());
        routes
    }

    fn handle(&self, call: &Call<'_>) -> Response {
        let configuration = self.configuration.get("vault");
        let configuration = configuration
            .as_ref()
            .map_or(&Value::Null, |entry| &*entry.value);
        let (action, verdict) =
            authentication::judge(&self.directory, call, configuration, self.now());
        let decision = call.gate.decide(Ask {
            plane: Plane::Data,
            host: Host::KeyVault,
            request: call.request,
            action,
            scope: call.request.uri().path(),
            verdict,
        });
        if let Decision::Deny { response, .. } = decision {
            return response;
        }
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
                        &json!({"error":{"code":"SecretNotFound"}}),
                    )
                },
                |entry| {
                    let secret = &entry.value.secret;
                    let latest = secret
                        .versions
                        .last()
                        .expect("a deleted secret has a version");
                    let _ = self.secrets.put(name, secret.clone(), Precondition::None);
                    let _ = self.deleted.delete(name, Precondition::None);
                    Self::response(StatusCode::OK, &Self::item(call, secret, latest, true))
                },
            ),
            "purge-secret" => {
                if self.purge_protected() {
                    return Self::response(
                        StatusCode::FORBIDDEN,
                        &json!({"error":{"code":"Forbidden","message":"Purge protection is enabled."}}),
                    );
                }
                if self.deleted.delete(name, Precondition::None).is_ok() {
                    Self::empty(StatusCode::NO_CONTENT)
                } else {
                    Self::response(
                        StatusCode::NOT_FOUND,
                        &json!({"error":{"code":"SecretNotFound"}}),
                    )
                }
            }
            _ => Self::response(StatusCode::NOT_FOUND, &json!({"error":{"code":"NotFound"}})),
        }
    }
}
