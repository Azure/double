//! Route declarations and request dispatch for the secrets data plane: maps each declared
//! [`Route`] id to the [`crate::store`], [`crate::paging`] or [`crate::backup`] function that
//! serves it, after [`crate::authentication`] authorizes the call.

use azure_double_provider::{Ask, Call, Decision, Host, Plane, Response, Route, http::Method};

use crate::{KeyVault, authentication, backup, paging, store};

pub(crate) fn routes() -> Vec<Route> {
    let mut routes = secret_routes();
    routes.extend(deleted_secret_routes());
    routes.sort_by_key(|route| route.path.matches('{').count());
    routes
}

/// The routes of live secrets and their versions.
fn secret_routes() -> Vec<Route> {
    vec![
        Route {
            id: "set-secret",
            host: Host::KeyVault,
            method: Method::PUT,
            path: "/secrets/{name}",
            operation: Some("SetSecret"),
        },
        Route {
            id: "get-secret",
            host: Host::KeyVault,
            method: Method::GET,
            path: "/secrets/{name}",
            operation: Some("GetSecret"),
        },
        // `Azure.Security.KeyVault.Secrets` 4.12.0's `RestClient.CreateGetSecretRequest` never
        // sends this shape (it appends a version segment only `if (secretVersion != null)`), but
        // the pinned `azure-keyvault-secrets` 4.12.0 Python client does: `SecretClient.get_secret`
        // calls `self._client.get_secret(secret_version=version or "", ...)`, and the generated
        // `build_key_vault_get_secret_request` always formats
        // `_url = "/secrets/{secret-name}/{secret-version}"`, so an unset version collapses to a
        // literal trailing slash. Keep this route so that client's "get latest version" call does
        // not 405.
        Route {
            id: "get-secret",
            host: Host::KeyVault,
            method: Method::GET,
            path: "/secrets/{name}/",
            operation: Some("GetSecret"),
        },
        Route {
            id: "get-secret-version",
            host: Host::KeyVault,
            method: Method::GET,
            path: "/secrets/{name}/{version}",
            operation: Some("GetSecret"),
        },
        Route {
            id: "update-secret",
            host: Host::KeyVault,
            method: Method::PATCH,
            path: "/secrets/{name}/{version}",
            operation: Some("UpdateSecret"),
        },
        Route {
            id: "update-secret",
            host: Host::KeyVault,
            method: Method::PATCH,
            path: "/secrets/{name}/",
            operation: Some("UpdateSecret"),
        },
        Route {
            id: "list-secrets",
            host: Host::KeyVault,
            method: Method::GET,
            path: "/secrets",
            operation: Some("GetSecrets"),
        },
        Route {
            id: "list-secret-versions",
            host: Host::KeyVault,
            method: Method::GET,
            path: "/secrets/{name}/versions",
            operation: Some("GetSecretVersions"),
        },
        Route {
            id: "delete-secret",
            host: Host::KeyVault,
            method: Method::DELETE,
            path: "/secrets/{name}",
            operation: Some("DeleteSecret"),
        },
        Route {
            id: "backup-secret",
            host: Host::KeyVault,
            method: Method::POST,
            path: "/secrets/{name}/backup",
            operation: Some("BackupSecret"),
        },
        Route {
            id: "restore-secret",
            host: Host::KeyVault,
            method: Method::POST,
            path: "/secrets/restore",
            operation: Some("RestoreSecret"),
        },
    ]
}

/// The routes of deleted secrets, which soft delete keeps until they are recovered or purged.
fn deleted_secret_routes() -> Vec<Route> {
    vec![
        Route {
            id: "list-deleted",
            host: Host::KeyVault,
            method: Method::GET,
            path: "/deletedsecrets",
            operation: Some("GetDeletedSecrets"),
        },
        Route {
            id: "get-deleted",
            host: Host::KeyVault,
            method: Method::GET,
            path: "/deletedsecrets/{name}",
            operation: Some("GetDeletedSecret"),
        },
        Route {
            id: "recover-secret",
            host: Host::KeyVault,
            method: Method::POST,
            path: "/deletedsecrets/{name}/recover",
            operation: Some("RecoverDeletedSecret"),
        },
        Route {
            id: "purge-secret",
            host: Host::KeyVault,
            method: Method::DELETE,
            path: "/deletedsecrets/{name}",
            operation: Some("PurgeDeletedSecret"),
        },
    ]
}

pub(crate) fn handle(vault: &KeyVault, call: &Call<'_>) -> Response {
    let configuration = vault.configuration.get("vault");
    let configuration = configuration
        .as_ref()
        .map_or(&serde_json::Value::Null, |entry| &*entry.value);
    let (action, verdict) = authentication::judge(vault, call, configuration, vault.now());
    if let Decision::Deny { response, .. } = call.gate.decide(Ask {
        plane: Plane::Data,
        host: Host::KeyVault,
        request: call.request,
        action,
        scope: call.request.uri().path(),
        verdict,
    }) {
        return response;
    }
    let name = call.param("name").unwrap_or_default();
    match call.route {
        "set-secret" => store::set(vault, call, name),
        "get-secret" => store::get(vault, call, name, None),
        "get-secret-version" => store::get(vault, call, name, call.param("version")),
        "update-secret" => store::update(vault, call, name),
        "list-secrets" => paging::list(vault, call, false, None),
        "list-secret-versions" => paging::list(vault, call, true, Some(name)),
        "delete-secret" => store::delete(vault, call, name),
        "backup-secret" => backup::backup(vault, name),
        "restore-secret" => backup::restore(vault, call),
        "list-deleted" => store::deleted(vault, call, None),
        "get-deleted" => store::deleted(vault, call, Some(name)),
        "recover-secret" => store::recover(vault, call, name),
        "purge-secret" => store::purge(vault, name),
        _ => vault.response(
            azure_double_provider::http::StatusCode::NOT_FOUND,
            &serde_json::json!({"error":{"code":"NotFound"}}),
        ),
    }
}

#[cfg(test)]
mod tests {
    /// Each secrets route names the operation of the secrets specification that its method and
    /// path answer, including the trailing-slash and versioned aliases of `GetSecret` and
    /// `UpdateSecret`.
    #[test]
    fn each_route_names_the_operation_of_its_method_and_path() {
        let mut named: Vec<(String, &str, &str)> = super::routes()
            .iter()
            .map(|route| {
                (
                    route.method.to_string(),
                    route.path,
                    route
                        .operation
                        .expect("each secrets route names its operation"),
                )
            })
            .collect();
        named.sort();
        let mut expected = vec![
            ("DELETE", "/deletedsecrets/{name}", "PurgeDeletedSecret"),
            ("DELETE", "/secrets/{name}", "DeleteSecret"),
            ("GET", "/deletedsecrets", "GetDeletedSecrets"),
            ("GET", "/deletedsecrets/{name}", "GetDeletedSecret"),
            ("GET", "/secrets", "GetSecrets"),
            ("GET", "/secrets/{name}", "GetSecret"),
            ("GET", "/secrets/{name}/", "GetSecret"),
            ("GET", "/secrets/{name}/versions", "GetSecretVersions"),
            ("GET", "/secrets/{name}/{version}", "GetSecret"),
            ("PATCH", "/secrets/{name}/", "UpdateSecret"),
            ("PATCH", "/secrets/{name}/{version}", "UpdateSecret"),
            (
                "POST",
                "/deletedsecrets/{name}/recover",
                "RecoverDeletedSecret",
            ),
            ("POST", "/secrets/restore", "RestoreSecret"),
            ("POST", "/secrets/{name}/backup", "BackupSecret"),
            ("PUT", "/secrets/{name}", "SetSecret"),
        ];
        expected.sort_unstable();
        let expected: Vec<(String, &str, &str)> = expected
            .into_iter()
            .map(|(method, path, operation)| (method.to_owned(), path, operation))
            .collect();
        assert_eq!(named, expected);
    }
}
