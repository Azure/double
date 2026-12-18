//! Route declarations and request dispatch for the secrets data plane: maps each declared
//! [`Route`] id to the [`crate::store`], [`crate::paging`] or [`crate::backup`] function that
//! serves it, after it checks that the request names the instance's vault,
//! [`crate::authentication`] authorizes the call, and its `api-version` is one the provider
//! serves.

use std::net::IpAddr;

use azure_double_provider::authority::{normalize_name, target_name, wildcard_target_matches};
use azure_double_provider::http::header::CONTENT_TYPE;
use azure_double_provider::http::{self, Method, StatusCode};
use azure_double_provider::{Ask, Bytes, Call, Decision, Host, Plane, Response, Route};

use crate::{KeyVault, authentication, backup, paging, store};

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
    if let Some(response) = other_vault(call) {
        return response;
    }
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
    if let Some(response) = unsupported_version(vault, call) {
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
            StatusCode::NOT_FOUND,
            &serde_json::json!({"error":{"code":"NotFound"}}),
        ),
    }
}

/// The API versions the provider serves, the ones its documentation lists, oldest first.
const API_VERSIONS: [&str; 3] = ["7.4", "7.5", "2026-04-01"];

/// Answers a request whose `api-version` the provider doesn't serve, or that has none, before it
/// reaches an operation, so it reads and changes nothing. The pinned Secrets specification marks
/// `api-version` required with a minimum length of 1 and gives no error for either case, so the
/// status, code and message are Azure Double's own. The message names the requested version and
/// the versions the provider serves, newest last.
fn unsupported_version(vault: &KeyVault, call: &Call<'_>) -> Option<Response> {
    let requested = paging::query(call, "api-version").filter(|version| !version.is_empty());
    if requested
        .as_deref()
        .is_some_and(|version| API_VERSIONS.contains(&version))
    {
        return None;
    }
    let [oldest, middle, newest] = API_VERSIONS;
    let served = format!("{oldest}, {middle} and {newest}, the newest");
    let message = requested.map_or_else(
        || format!("The request has no api-version. Azure Double serves {served}."),
        |version| format!("Azure Double doesn't serve api-version {version}. It serves {served}."),
    );
    Some(vault.response(
        StatusCode::BAD_REQUEST,
        &serde_json::json!({"error":{"code": "BadParameter", "message": message}}),
    ))
}

/// Answers a request for a vault other than the instance's one vault with 421 (Misdirected
/// Request), before it is authorized or reaches an operation, so it reads and changes nothing.
/// The Key Vault listener's origin names the vault: a concrete origin by its host, and a wildcard
/// origin such as `https://*.vault.localhost/` by each name it matches, which are aliases for the
/// one vault. A request also reaches the vault when it targets an IP address or names no host.
/// In Azure a name that no vault has doesn't resolve, so no answer reaches the client; 421 says
/// this server can't answer for the target (RFC 9110, section 15.5.20), as the listener says for
/// a name it doesn't serve.
fn other_vault(call: &Call<'_>) -> Option<Response> {
    let target = target_name(call.request)?;
    let origin = call.origins.get(Host::KeyVault)?;
    let authority = origin.split_once("://")?.1.split('/').next()?;
    let host = match authority.strip_prefix('[') {
        Some(bracketed) => bracketed.split(']').next()?,
        None => authority.split(':').next()?,
    };
    let vault = normalize_name(host);
    if target == vault
        || wildcard_target_matches(&vault, &target)
        || target.parse::<IpAddr>().is_ok()
    {
        return None;
    }
    Some(
        http::Response::builder()
            .status(StatusCode::MISDIRECTED_REQUEST)
            .header(CONTENT_TYPE, "text/plain; charset=utf-8")
            .body(Bytes::from_static(b"Misdirected request.\n"))
            .expect("static response builder is valid"),
    )
}
