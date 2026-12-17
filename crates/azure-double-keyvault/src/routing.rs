//! Route declarations and request dispatch for the secrets data plane: maps each declared
//! [`Route`] id to the [`crate::store`], [`crate::paging`] or [`crate::backup`] function that
//! serves it, after [`crate::authentication`] authorizes the call.

use azure_double_provider::{Call, Host, Response, Route, http::Method};

use crate::{KeyVault, backup, paging, store};

pub(crate) fn routes() -> Vec<Route> {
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

pub(crate) fn handle(vault: &KeyVault, call: &Call<'_>) -> Response {
    // A request to one vault's own name goes to the vault created with that name, or is refused
    // when there is none. Any other name reaches the configured vault.
    if vault.endpoint.is_none()
        && let Some(name) = crate::vaults::Domain::of(call.origins).vault_name(call)
    {
        return match vault.vaults.get(&name) {
            Some(entry) => serve(&entry.value.child, call),
            None => vault.response(
                azure_double_provider::http::StatusCode::NOT_FOUND,
                &serde_json::json!({"error":{"code":"VaultNotFound","message":format!("No vault named '{name}' exists in Azure Double. Create it through the Resource Manager first.")}}),
            ),
        };
    }
    serve(vault, call)
}

fn serve(vault: &KeyVault, call: &Call<'_>) -> Response {
    let configuration = vault.configuration.get("vault");
    let configuration = configuration
        .as_ref()
        .map_or(&serde_json::Value::Null, |entry| &*entry.value);
    if let Err(response) = crate::authentication::authorize(vault, call, configuration, vault.now())
    {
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
