//! Route declarations and request dispatch for the secrets, keys and certificates data plane: maps each
//! [`SecretRoute`] to the [`crate::store`], [`crate::paging`] or [`crate::backup`] function that
//! serves it, each [`KeyRoute`] to [`crate::keys`] and each [`CertificateRoute`] to
//! [`crate::certificates`], after it checks that the request names the instance's vault, [`crate::authentication`] authorizes the call, and its `api-version` is one
//! the provider serves.

use azure_double_provider::authority::{misdirected, misdirected_serving, target_name};
use azure_double_provider::http::StatusCode;
use azure_double_provider::{Ask, Call, Decision, Host, Plane, Response, Route, routes};

use crate::certificates::{self, CertificateRoute};
use crate::keys::KeyRoute;
use crate::vaults::VaultRoute;
use crate::{KeyVault, authentication, backup, keys, paging, store, vault_origin, vaults, wire};

pub(crate) fn routes() -> Vec<Route> {
    let mut routes = SecretRoute::routes();
    routes.extend(KeyRoute::routes());
    routes.extend(CertificateRoute::routes());
    routes.extend(VaultRoute::routes());
    routes.sort_by_key(|route| route.path.matches('{').count());
    routes
}

routes! {
    /// A request for the vault's live secrets and their versions, or for its deleted secrets, which
    /// soft delete keeps until they are recovered or purged.
    #[derive(Clone, Copy, Debug)]
    pub(crate) enum SecretRoute<'a> on KeyVault {
        #[route(PUT, "/secrets/{name}", operation = "SetSecret")]
        Set { name } = "set-secret",
        #[route(GET, "/secrets/{name}", operation = "GetSecret")]
        // `Azure.Security.KeyVault.Secrets` 4.12.0's `RestClient.CreateGetSecretRequest` never
        // sends this shape (it appends a version segment only `if (secretVersion != null)`), but
        // the pinned `azure-keyvault-secrets` 4.12.0 Python client does: `SecretClient.get_secret`
        // calls `self._client.get_secret(secret_version=version or "", ...)`, and the generated
        // `build_key_vault_get_secret_request` always formats
        // `_url = "/secrets/{secret-name}/{secret-version}"`, so an unset version collapses to a
        // literal trailing slash. Keep this route so that client's "get latest version" call does
        // not 405.
        #[route(GET, "/secrets/{name}/", operation = "GetSecret")]
        Get { name } = "get-secret",
        #[route(GET, "/secrets/{name}/{version}", operation = "GetSecret")]
        GetVersion { name, version } = "get-secret-version",
        #[route(PATCH, "/secrets/{name}/", operation = "UpdateSecret")]
        Update { name } = "update-secret",
        #[route(PATCH, "/secrets/{name}/{version}", operation = "UpdateSecret")]
        UpdateVersion { name, version } = "update-secret-version",
        #[route(GET, "/secrets", operation = "GetSecrets")]
        List = "list-secrets",
        #[route(GET, "/secrets/{name}/versions", operation = "GetSecretVersions")]
        ListVersions { name } = "list-secret-versions",
        #[route(DELETE, "/secrets/{name}", operation = "DeleteSecret")]
        Delete { name } = "delete-secret",
        #[route(POST, "/secrets/{name}/backup", operation = "BackupSecret")]
        Backup { name } = "backup-secret",
        #[route(POST, "/secrets/restore", operation = "RestoreSecret")]
        Restore = "restore-secret",
        #[route(GET, "/deletedsecrets", operation = "GetDeletedSecrets")]
        ListDeleted = "list-deleted",
        #[route(GET, "/deletedsecrets/{name}", operation = "GetDeletedSecret")]
        GetDeleted { name } = "get-deleted",
        #[route(POST, "/deletedsecrets/{name}/recover", operation = "RecoverDeletedSecret")]
        Recover { name } = "recover-secret",
        #[route(DELETE, "/deletedsecrets/{name}", operation = "PurgeDeletedSecret")]
        Purge { name } = "purge-secret",
    }
}

/// A request to a vault's data plane.
#[derive(Clone, Copy, Debug)]
pub(crate) enum DataRoute<'a> {
    Secret(SecretRoute<'a>),
    Key(KeyRoute<'a>),
    Certificate(CertificateRoute<'a>),
}

impl<'a> DataRoute<'a> {
    /// The data-plane route that `call` matched, or `None` when it matched another one.
    fn of(call: &Call<'a>) -> Option<Self> {
        SecretRoute::of(call)
            .map(Self::Secret)
            .or_else(|| KeyRoute::of(call).map(Self::Key))
            .or_else(|| CertificateRoute::of(call).map(Self::Certificate))
    }
}

pub(crate) fn handle(vault: &KeyVault, call: &Call<'_>) -> Response {
    if let Some(route) = VaultRoute::of(call) {
        return vaults::handle(vault, call, route);
    }
    let Some(route) = DataRoute::of(call) else {
        return vault.response(
            StatusCode::NOT_FOUND,
            &serde_json::json!({"error":{"code":"NotFound"}}),
        );
    };
    // A request to a created vault's own name goes to that vault.
    if vault.home.is_none()
        && let Some(child) = vaults::created(vault, call)
    {
        return serve(&child, call, route);
    }
    serve(vault, call, route)
}

/// Answers a request to `vault`'s secrets, keys and certificates, with the headers every such answer carries.
fn serve(vault: &KeyVault, call: &Call<'_>, route: DataRoute<'_>) -> Response {
    // One snapshot serves the vault-name check, authorization and the response, so a configuration
    // change during the request can't pair one configuration's name with another's grants.
    let configuration = vault.settings().unwrap_or_default();
    let mut response = answer(vault, call, route, &configuration);
    if !response.headers().contains_key("x-ms-request-id") {
        response.headers_mut().insert(
            "x-ms-request-id",
            vault
                .request_id()
                .parse()
                .expect("request identifiers are valid header values"),
        );
    }
    wire::headers(call, &vault.space, &configuration, &mut response);
    response
}

fn answer(
    vault: &KeyVault,
    call: &Call<'_>,
    route: DataRoute<'_>,
    configuration: &serde_json::Value,
) -> Response {
    // A created vault answers only at its own name, which `vaults::created` already matched.
    if vault.home.is_none()
        && let Some(response) = other_vault(call, configuration)
    {
        return response;
    }
    #[cfg(test)]
    tests::between_the_name_check_and_authorization();
    let (action, verdict, grant) =
        authentication::judge(vault, call, route, configuration, vault.now());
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
    let mut response = unsupported_version(vault, call).unwrap_or_else(|| match route {
        DataRoute::Secret(route) => dispatch(vault, call, route, configuration),
        DataRoute::Key(route) => keys::serve(vault, call, route, configuration),
        DataRoute::Certificate(route) => certificates::serve(vault, call, route, configuration),
    });
    wire::allowed_by(grant.as_deref(), &mut response);
    response
}

/// Answers a request for secrets that the vault allowed, by its route.
fn dispatch(
    vault: &KeyVault,
    call: &Call<'_>,
    route: SecretRoute<'_>,
    configuration: &serde_json::Value,
) -> Response {
    match route {
        SecretRoute::Set { name } => store::set(vault, call, configuration, name),
        SecretRoute::Get { name } => store::get(vault, call, configuration, name, None),
        SecretRoute::GetVersion { name, version } => {
            store::get(vault, call, configuration, name, Some(version))
        }
        SecretRoute::Update { name } => store::update(vault, call, configuration, name, None),
        SecretRoute::UpdateVersion { name, version } => {
            store::update(vault, call, configuration, name, Some(version))
        }
        SecretRoute::List => paging::list(vault, call, configuration, false, None),
        SecretRoute::ListVersions { name } => {
            paging::list(vault, call, configuration, true, Some(name))
        }
        SecretRoute::Delete { name } => store::delete(vault, call, configuration, name),
        SecretRoute::Backup { name } => backup::backup(vault, name),
        SecretRoute::Restore => backup::restore(vault, call, configuration),
        SecretRoute::ListDeleted => store::deleted(vault, call, configuration, None),
        SecretRoute::GetDeleted { name } => store::deleted(vault, call, configuration, Some(name)),
        SecretRoute::Recover { name } => store::recover(vault, call, configuration, name),
        SecretRoute::Purge { name } => store::purge(vault, configuration, name),
    }
}

/// The API versions the provider serves, the ones its documentation lists, oldest first.
const API_VERSIONS: [&str; 3] = ["7.4", "7.5", "2026-04-01"];

/// Answers a request whose `api-version` the provider doesn't serve, or that has none, before it
/// reaches an operation, so it reads and changes nothing. The pinned Secrets specification marks
/// `api-version` required with a minimum length of 1 and gives no error for either case, so the
/// status, code and message are Azure Double's own. The message names the requested version and
/// the versions the provider serves, newest last. [`paging::query`] percent-decodes the parameter's
/// name and value, so `api%2Dversion=7%2E5` asks for the served `7.5`.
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

/// Answers a request for a vault other than the instance's one vault with Azure Double's own
/// [`misdirected`] 421 before the request is authorized or reaches an operation, so it reads and
/// changes nothing. The body names the requested host and, once the instance has one, the vault
/// host it serves, so the client knows which URL to use. [`vault_origin::serves`] says which
/// names the vault answers. 421 says that this server can't answer for the request's target (RFC
/// 9110, section 15.5.20), as a listener says for a name it doesn't serve.
fn other_vault(call: &Call<'_>, configuration: &serde_json::Value) -> Option<Response> {
    let target = target_name(call.request)?;
    let origin = call.origins.get(Host::KeyVault)?;
    let vault_name = configuration
        .get("vaultName")
        .and_then(serde_json::Value::as_str);
    if vault_origin::serves(origin, vault_name, &target) {
        return None;
    }
    Some(match vault_origin::served_host(origin, vault_name) {
        Some(served) => misdirected_serving(&target, &served),
        None => misdirected(Some(&target)),
    })
}

#[cfg(test)]
mod tests;
