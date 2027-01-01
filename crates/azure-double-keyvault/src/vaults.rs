//! Vaults created through the Resource Manager, each served at a local name of its own.
//!
//! The Key Vault provider creates, reads and deletes vaults as `Microsoft.KeyVault`'s
//! `Vaults_CreateOrUpdate`, `Vaults_Get` and `Vaults_Delete` do at api-version 2026-05-15
//! (<https://learn.microsoft.com/en-us/rest/api/keyvault/keyvault/vaults>), on the Resource
//! Manager listener. Each vault is a [`KeyVault`] of its own, with its own secrets, reached at the
//! `vaultUri` its resource reports: a single label under the cloud's vault name, [`vault_host`],
//! such as `https://sample-vault.vault.azure-double.localhost:8443/`. Deleting a vault drops it, its
//! secrets and its name together, so a vault created later with the same name starts empty.
//!
//! A vault's resource and the settings that its secrets are served with live in one registry
//! entry, so one conditional write publishes both, and a request never sees the settings of one
//! write with the resource of another.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Weak};

use azure_double_ambient::Randomness;
use azure_double_provider::authority::target_name;
use azure_double_provider::resources::{self, Admission, Holdings, Resources};
use azure_double_provider::{
    Access, Bytes, Call, Host, Origins, Response,
    cloud::CloudProfile,
    http::{HeaderValue, StatusCode, header::CONTENT_TYPE},
    routes,
};
use azure_double_state::{Precondition, Store, Version, Versioned};
use serde_json::{Map, Value, json};

use crate::{KeyVault, vault_origin};

/// The resource type of a vault.
const TYPE: &str = "Microsoft.KeyVault/vaults";

/// The one `Microsoft.KeyVault` api-version the vault routes serve, the version the released
/// `Azure.ResourceManager.KeyVault` 1.5.0 client sends.
const API_VERSION: &str = "2026-05-15";

/// The secret permissions an access policy can name, apart from `all`, in the published
/// `SecretPermissions` enum.
const SECRET_PERMISSIONS: [&str; 8] = [
    "get", "list", "set", "delete", "backup", "restore", "recover", "purge",
];

/// The soft-delete retention every vault here keeps deleted secrets for, in days.
const RETENTION_DAYS: u64 = 90;

/// The published `VaultProperties` describes `accessPolicies` as "an array of 0 to 1024 identities".
const MAX_ACCESS_POLICIES: usize = 1024;

/// One vault created through the Resource Manager.
#[derive(Clone, Debug)]
pub(crate) struct Vault {
    /// The vault's resource, as `Vaults_Get` returns it.
    resource: Value,
    /// The settings the vault's secrets are served with: its tenant, grants and purge protection.
    settings: Value,
    /// The vault that serves the vault's secrets at its `vaultUri`.
    child: Arc<KeyVault>,
    /// The incarnation of the group that admitted the write that published the vault, which
    /// write it was, and whether the write confirmed it.
    admission: Admission,
}

/// Where a vault created through the Resource Manager finds its endpoint and its settings.
#[derive(Debug)]
pub(crate) struct Home {
    /// The vault's `vaultUri`.
    endpoint: String,
    /// The vault's key in the registry: its name in lowercase.
    key: String,
    /// The registry of created vaults.
    registry: Weak<Store<Vault>>,
}

impl Home {
    pub(crate) fn endpoint(&self) -> &str {
        &self.endpoint
    }

    /// The settings the registry publishes for `vault`, or `None` once the vault is deleted.
    pub(crate) fn settings(&self, vault: &KeyVault) -> Option<Value> {
        let registry = self.registry.upgrade()?;
        let entry = registry.get(&self.key)?;
        std::ptr::eq(Arc::as_ptr(&entry.value.child), vault).then(|| entry.value.settings.clone())
    }
}

/// The vaults one provider holds, as the Resource Manager's resource index reads them.
#[derive(Debug)]
struct Held(Weak<Store<Vault>>);

impl Holdings for Held {
    fn under(&self, scope: &str) -> Vec<Admission> {
        self.0.upgrade().map_or_else(Vec::new, |registry| {
            registry
                .snapshot()
                .iter()
                .filter(|(_, entry)| {
                    entry.value.resource["id"]
                        .as_str()
                        .is_some_and(|id| resources::is_under(id, scope))
                })
                .map(|(_, entry)| entry.value.admission)
                .collect()
        })
    }
}

impl KeyVault {
    /// The vaults this provider holds, for the instance's
    /// [`Resources`] index, so the Resource Manager
    /// sees a vault in a group it's asked to delete.
    #[must_use]
    pub fn holdings(&self) -> Arc<dyn Holdings> {
        Arc::new(Held(Arc::downgrade(&self.vaults)))
    }
}

/// The answer to one vault request: a status and, unless it has none, a JSON body.
#[derive(Debug, Clone, PartialEq)]
struct Answer {
    status: StatusCode,
    body: Option<Value>,
}

impl Answer {
    fn json(status: StatusCode, body: Value) -> Self {
        Self {
            status,
            body: Some(body),
        }
    }

    fn error(status: StatusCode, code: &str, message: &str) -> Self {
        Self::json(status, json!({"error": {"code": code, "message": message}}))
    }

    fn response(&self) -> Response {
        if let Some(body) = &self.body {
            let mut response = azure_double_provider::response::json(self.status, body);
            response.headers_mut().insert(
                CONTENT_TYPE,
                HeaderValue::from_static("application/json; charset=utf-8"),
            );
            response
        } else {
            let mut response = Response::new(Bytes::new());
            *response.status_mut() = self.status;
            response
        }
    }
}

routes! {
    /// A request for a vault on the Resource Manager. Each route names its operation in the Key
    /// Vault resource-manager specification that `docs/services/services.yaml` pins at 2026-05-15.
    #[derive(Clone, Copy, Debug)]
    pub(crate) enum VaultRoute<'a> on ResourceManager {
        #[route(PUT, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.KeyVault/vaults/{vaultName}", operation = "Vaults_CreateOrUpdate")]
        CreateOrUpdate { subscriptionId, resourceGroupName, vaultName } = "vault-create-or-update",
        #[route(GET, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.KeyVault/vaults/{vaultName}", operation = "Vaults_Get")]
        Get { subscriptionId, resourceGroupName, vaultName } = "vault-get",
        #[route(DELETE, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.KeyVault/vaults/{vaultName}", operation = "Vaults_Delete")]
        Delete { subscriptionId, resourceGroupName, vaultName } = "vault-delete",
    }
}

/// The access each vault route declares, which puts it behind Resource Manager's checks: the
/// route's action, the one api-version it serves, and the refusal of any other.
pub(crate) fn access(route: VaultRoute<'_>) -> Access {
    let action = match route {
        VaultRoute::CreateOrUpdate { .. } => "Microsoft.KeyVault/vaults/write",
        VaultRoute::Get { .. } => "Microsoft.KeyVault/vaults/read",
        VaultRoute::Delete { .. } => "Microsoft.KeyVault/vaults/delete",
    };
    Access {
        action,
        api_versions: &[API_VERSION],
        unsupported_version,
    }
}

/// The answer to a vault request whose api-version isn't [`API_VERSION`] sent once.
fn unsupported_version(_sent: &[&str]) -> Response {
    Answer::error(
        StatusCode::BAD_REQUEST,
        "UnsupportedApiVersion",
        &format!("Azure Double requires api-version={API_VERSION} exactly once for {TYPE}."),
    )
    .response()
}

/// Answers a vault request on the Resource Manager, as the caller Resource Manager's checks
/// admitted: they have checked the api-version, the caller's token, the authorization point, the
/// subscription and the resource group, so the caller's tenant holds the subscription.
pub(crate) fn handle(vault: &KeyVault, call: &Call<'_>, route: VaultRoute<'_>) -> Response {
    let Some(tenant) = call
        .admitted
        .as_ref()
        .and_then(|principal| principal.tenant_id.as_deref())
    else {
        return Answer::error(
            StatusCode::NOT_IMPLEMENTED,
            "NotImplemented",
            "Azure Double answers a vault request only after Resource Manager's checks admit a caller in a tenant.",
        )
        .response();
    };
    let (VaultRoute::CreateOrUpdate {
        subscriptionId: subscription,
        resourceGroupName: group,
        vaultName: name,
    }
    | VaultRoute::Get {
        subscriptionId: subscription,
        resourceGroupName: group,
        vaultName: name,
    }
    | VaultRoute::Delete {
        subscriptionId: subscription,
        resourceGroupName: group,
        vaultName: name,
    }) = route;
    let id =
        format!("/subscriptions/{subscription}/resourceGroups/{group}/providers/{TYPE}/{name}");
    let answer = match route {
        VaultRoute::CreateOrUpdate { .. } => {
            match put(vault, call.origins, &id, tenant, name, call.request.body()) {
                Ok(answer) => answer,
                Err(refused) => return refused,
            }
        }
        VaultRoute::Get { .. } => get(vault, &id, name),
        VaultRoute::Delete { .. } => delete(vault, &id, name),
    };
    answer.response()
}

/// A request for a vault, checked and ready to write.
struct Request<'a> {
    id: &'a str,
    name: &'a str,
    key: String,
    tenant: &'a str,
    input: Value,
    vault_uri: String,
}

/// Creates or updates vault `name` at resource ID `id` in `tenant`, the tenant that owns the
/// subscription in `id`, from the request body `body`. A new vault answers 201 and an updated one
/// 200, each with the vault's resource. A vault name names one vault across every subscription, so
/// a name another resource ID holds answers 409 `VaultAlreadyExists`, as does a name whose endpoint
/// would be the Key Vault listener's own host or the configured vault's host, which never moves.
/// A vault whose endpoint the Key Vault listener can't route, because
/// the listener shares its port under concrete names or its wildcard origin isn't
/// `*.vault.<suffix>`, answers 400 and isn't written.
///
/// The write publishes through the instance's resource index, so the group that holds the vault
/// agrees with it: a group whose delete is in progress or has finished refuses the write with its
/// answer, which this returns as the error, and nothing is published. When the group that
/// admitted the write is gone by the time the write asks again, after the publish or after it
/// marks the vault confirmed, the write takes back exactly the entry it wrote, so the vault is
/// never readable. A write that would replace a vault published under a later incarnation of the
/// group writes nothing, and the group's refusal is the answer, so that vault stays.
fn put(
    parent: &KeyVault,
    origins: &Origins,
    id: &str,
    tenant: &str,
    name: &str,
    body: &[u8],
) -> Result<Answer, Response> {
    let request = match checked(parent, origins, id, tenant, name, body) {
        Ok(request) => request,
        Err(answer) => return Ok(answer),
    };
    let published = parent.resources.commit(
        id,
        |admission| loop {
            if let Some((answer, version, stored)) = attempt(
                parent,
                &request,
                parent.vaults.get(&request.key).as_ref(),
                admission,
            ) {
                return ((answer, version), stored);
            }
        },
        |(answer, version)| {
            (
                answer.clone(),
                version.and_then(|version| seal(parent, &request.key, version)),
            )
        },
        |(_, version)| {
            if let Some(version) = version {
                let _ = parent
                    .vaults
                    .delete(&request.key, Precondition::Matches(*version));
            }
        },
    )?;
    Ok(published.0)
}

fn checked<'a>(
    parent: &KeyVault,
    origins: &Origins,
    id: &'a str,
    tenant: &'a str,
    name: &'a str,
    body: &[u8],
) -> Result<Request<'a>, Answer> {
    if !valid_name(name) {
        return Err(Answer::error(
            StatusCode::BAD_REQUEST,
            "BadRequest",
            "The vault name must be 3 to 24 letters, digits and hyphens, start with a letter, end with a letter or digit, and have no consecutive hyphens.",
        ));
    }
    let Ok(input) = serde_json::from_slice::<Value>(body) else {
        return Err(Answer::error(
            StatusCode::BAD_REQUEST,
            "BadRequest",
            "The request body must be a JSON vault.",
        ));
    };
    let key = name.to_ascii_lowercase();
    let domain = Domain::of(origins);
    let host = vault_host(origins.cloud(), &key);
    if domain.is_own(&key) {
        return Err(taken(&format!(
            "The vault name '{name}' is already in use: {host} is the Key Vault listener's own host."
        )));
    }
    if configured_host(parent, origins).as_deref() == Some(host.as_str()) {
        return Err(taken(&format!(
            "The vault name '{name}' is already in use: the configured vault serves {host}."
        )));
    }
    let vault_uri = domain.vault_uri(&key);
    if !origins.key_vault_routes(&host) {
        return Err(Answer::error(
            StatusCode::BAD_REQUEST,
            "BadRequest",
            &format!(
                "The Key Vault listener can't serve the vault's endpoint, {vault_uri}, so the vault isn't created. Give the Key Vault listener a port of its own, or the wildcard origin *.{}.",
                domain.parent
            ),
        ));
    }
    Ok(Request {
        id,
        name,
        key,
        tenant,
        input,
        vault_uri,
    })
}

/// The host the configured vault serves under the Key Vault listener's origin and its configured
/// `vaultName`, as its name check reads them, or `None` when it serves no host yet.
fn configured_host(parent: &KeyVault, origins: &Origins) -> Option<String> {
    let origin = origins.get(Host::KeyVault)?;
    let settings = parent.settings().unwrap_or_default();
    let name = settings.get("vaultName").and_then(Value::as_str);
    vault_origin::served_host(origin, name)
}

/// Whether a vault created through the Resource Manager holds `host`, a lowercase host name, as
/// its endpoint, so the configured vault can't take that host.
pub(crate) fn holds_host(parent: &KeyVault, origins: &Origins, host: &str) -> bool {
    host.to_ascii_lowercase()
        .strip_suffix(&format!(".{}", origins.cloud().vault_parent()))
        .is_some_and(|label| parent.vaults.get(label).is_some())
}

/// The 409 for a vault name that is already in use, with the code Azure Key Vault uses for it
/// (<https://learn.microsoft.com/en-us/azure/key-vault/general/common-error-codes>).
fn taken(message: &str) -> Answer {
    Answer::error(StatusCode::CONFLICT, "VaultAlreadyExists", message)
}

/// Marks the vault entry `key` confirmed if it is still the one written at `version`, and returns
/// the version of the mark, or `None` when a newer write replaced the entry, which then isn't
/// this write's to take back.
fn seal(parent: &KeyVault, key: &str, version: Version) -> Option<Version> {
    let current = parent
        .vaults
        .get(key)
        .filter(|entry| entry.version == version)?;
    let mut sealed = Vault::clone(&current.value);
    sealed.admission.confirmed = true;
    parent
        .vaults
        .put(key, sealed, Precondition::Matches(version))
        .ok()
}

/// Writes `request` over `current`, the registry entry it read, under `admission`, and returns
/// the answer, the version it wrote or no version when it wrote nothing, and the admission it
/// stored the vault under, as [`Admission::replacing`] chooses it from `current`'s, or
/// `admission` when it wrote nothing. It returns `None` when another write changed the entry
/// first, and the caller reads the entry again and retries, so each retry checks the entry it
/// reads.
///
/// A write admitted under an earlier incarnation of the group than the vault it read was
/// published under writes nothing: the group was deleted and created again after the write's
/// admission, so the group refuses the write when it asks after this, and the vault from the
/// later incarnation stays.
fn attempt(
    parent: &KeyVault,
    request: &Request<'_>,
    current: Option<&Versioned<Vault>>,
    admission: Admission,
) -> Option<(Answer, Option<Version>, Admission)> {
    if let Some(entry) = current
        && !same_id(&entry.value.resource, request.id)
    {
        return Some((
            taken(&format!(
                "The vault name '{}' is already in use.",
                request.name
            )),
            None,
            admission,
        ));
    }
    if let Some(entry) = current
        && admission.predates(&entry.value.admission)
    {
        let group = resources::group_of(request.id).map_or_else(String::new, |(_, name)| name);
        return Some((
            Answer::error(
                StatusCode::NOT_FOUND,
                "ResourceGroupNotFound",
                &format!("Resource group '{group}' could not be found."),
            ),
            None,
            admission,
        ));
    }
    let existing = current.map(|entry| &entry.value.resource["properties"]);
    let (resource, settings) = match document(
        &request.input,
        request.id,
        request.name,
        request.tenant,
        &request.vault_uri,
        existing,
    ) {
        Ok(built) => built,
        Err(message) => {
            return Some((
                Answer::error(StatusCode::BAD_REQUEST, "BadRequest", &message),
                None,
                admission,
            ));
        }
    };
    // An update keeps the vault that serves the secrets, so its secrets stay. A new vault is
    // reachable only once the write below publishes it.
    let (child, precondition, status) = match current {
        Some(entry) => (
            Arc::clone(&entry.value.child),
            Precondition::Matches(entry.version),
            StatusCode::OK,
        ),
        None => (
            Arc::new(child(parent, request)),
            Precondition::Absent,
            StatusCode::CREATED,
        ),
    };
    let stored = admission.replacing(current.map(|entry| &entry.value.admission));
    let vault = Vault {
        resource: resource.clone(),
        settings,
        child,
        admission: stored,
    };
    parent
        .vaults
        .put(&request.key, vault, precondition)
        .ok()
        .map(|version| (Answer::json(status, resource), Some(version), stored))
}

/// Returns vault `name` at resource ID `id`, or 404 when no reachable vault has both.
fn get(parent: &KeyVault, id: &str, name: &str) -> Answer {
    match find(parent, id, name) {
        Some(entry) => Answer::json(StatusCode::OK, entry.value.resource.clone()),
        None => Answer::error(
            StatusCode::NOT_FOUND,
            "ResourceNotFound",
            &format!("The Resource '{TYPE}/{name}' was not found."),
        ),
    }
}

/// Deletes vault `name` at resource ID `id`, with its secrets: 200 when it existed, 204 when it
/// didn't.
fn delete(parent: &KeyVault, id: &str, name: &str) -> Answer {
    let registry = &parent.vaults;
    loop {
        let Some(entry) = find(parent, id, name) else {
            return Answer {
                status: StatusCode::NO_CONTENT,
                body: None,
            };
        };
        if matches!(
            registry.delete(
                &name.to_ascii_lowercase(),
                Precondition::Matches(entry.version)
            ),
            Ok(true)
        ) {
            return Answer {
                status: StatusCode::OK,
                body: None,
            };
        }
    }
}

/// The vault `name` at resource ID `id`, unless its write hasn't confirmed it or the group
/// incarnation that admitted it is gone.
fn find(parent: &KeyVault, id: &str, name: &str) -> Option<Versioned<Vault>> {
    parent
        .vaults
        .get(&name.to_ascii_lowercase())
        .filter(|entry| {
            same_id(&entry.value.resource, id)
                && parent.resources.reachable(id, &entry.value.admission)
        })
}

fn same_id(resource: &Value, id: &str) -> bool {
    resource["id"]
        .as_str()
        .is_some_and(|existing| existing.eq_ignore_ascii_case(id))
}

/// A new, empty vault served at the request's `vaultUri`, which reads its settings from the
/// registry entry that publishes it. Its identifiers come from the parent's seed and the number
/// of vaults the parent has made, so a vault made again under a name repeats none.
fn child(parent: &KeyVault, request: &Request<'_>) -> KeyVault {
    let made = parent.vaults_created.fetch_add(1, Ordering::Relaxed);
    KeyVault {
        secrets: Store::new(),
        directory: Arc::clone(&parent.directory),
        configuration: Store::new(),
        authority_cache: Store::new(),
        clock: parent.clock.clone(),
        space: parent.space.clone(),
        seed: Randomness::from_seed(parent.seed)
            .stream(&format!("vault/{made}"))
            .seed(),
        vaults_created: AtomicU64::new(0),
        identifiers: AtomicU64::new(0),
        request_ids: AtomicU64::new(0),
        vaults: Arc::new(Store::new()),
        resources: Resources::default(),
        home: Some(Home {
            endpoint: request.vault_uri.clone(),
            key: request.key.clone(),
            registry: Arc::downgrade(&parent.vaults),
        }),
    }
}

/// Checks a vault name against the published naming rules for `Microsoft.KeyVault/vaults`
/// (<https://learn.microsoft.com/en-us/azure/azure-resource-manager/management/resource-name-rules#microsoftkeyvault>):
/// 3 to 24 letters, digits and hyphens, starting with a letter, ending with a letter or digit, with
/// no consecutive hyphens. A valid name is also one DNS label, so it can name a local host.
fn valid_name(name: &str) -> bool {
    (3..=24).contains(&name.len())
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        && name
            .bytes()
            .next()
            .is_some_and(|byte| byte.is_ascii_alphabetic())
        && name
            .bytes()
            .last()
            .is_some_and(|byte| byte.is_ascii_alphanumeric())
        && !name.contains("--")
}

/// Refuses a property whose value asks for behavior this vault doesn't have: deployment and disk
/// encryption access, network restrictions, recovery of a deleted vault, a managed HSM pool, or a
/// soft-delete setting other than the one every vault here keeps. The vault then stays as it was.
/// A property no rule here names is refused too, so a vault never reports a setting it ignores.
fn check_property(name: &str, value: &Value) -> Result<(), String> {
    let honored = match name {
        // The vault reports its own value of the read-only vaultUri, provisioningState,
        // privateEndpointConnections and hsmPoolResourceId.
        "tenantId"
        | "sku"
        | "accessPolicies"
        | "enableRbacAuthorization"
        | "enablePurgeProtection"
        | "vaultUri"
        | "provisioningState"
        | "privateEndpointConnections"
        | "hsmPoolResourceId" => true,
        "enabledForDeployment" | "enabledForDiskEncryption" | "enabledForTemplateDeployment" => {
            matches!(value, Value::Bool(false) | Value::Null)
        }
        "enableSoftDelete" => matches!(value, Value::Bool(true) | Value::Null),
        "softDeleteRetentionInDays" => value.is_null() || value.as_u64() == Some(RETENTION_DAYS),
        "createMode" => value.is_null() || value.as_str() == Some("default"),
        "publicNetworkAccess" => {
            value.is_null()
                || value
                    .as_str()
                    .is_some_and(|access| access.eq_ignore_ascii_case("enabled"))
        }
        "networkAcls" => {
            value.is_null()
                || value.as_object().is_some_and(|acls| {
                    acls.iter().all(|(field, setting)| match field.as_str() {
                        "defaultAction" => setting
                            .as_str()
                            .is_some_and(|action| action.eq_ignore_ascii_case("allow")),
                        "ipRules" | "virtualNetworkRules" => {
                            setting.is_null() || setting.as_array().is_some_and(Vec::is_empty)
                        }
                        // Which services bypass a rule doesn't matter while no rule applies.
                        "bypass" => true,
                        _ => false,
                    })
                })
        }
        _ => {
            return Err(format!(
                "properties.{name} isn't supported. Azure Double accepts tenantId, sku, accessPolicies, enableRbacAuthorization, enablePurgeProtection and the settings its documentation lists."
            ));
        }
    };
    if honored {
        Ok(())
    } else {
        Err(format!(
            "properties.{name} asks for behavior Azure Double doesn't provide, so the vault is unchanged. Its documentation lists the values each setting accepts."
        ))
    }
}

/// The body's vault properties, once each passes [`check_property`], without the read-only ones
/// the vault doesn't report and without null values.
fn honored_properties(input: &Value) -> Result<Map<String, Value>, String> {
    let mut properties = input["properties"]
        .as_object()
        .cloned()
        .ok_or("The vault needs properties.")?;
    for (property, value) in &properties {
        check_property(property, value)?;
    }
    properties.retain(|property, value| {
        !value.is_null()
            && !matches!(
                property.as_str(),
                "privateEndpointConnections" | "hsmPoolResourceId"
            )
    });
    Ok(properties)
}

/// Builds a vault's resource and the settings its secrets are served with from a
/// `VaultCreateOrUpdateParameters` body. `existing` is the current vault's properties for an
/// update. When the body omits `enableRbacAuthorization`, a new vault uses `true`, as vaults
/// created at api-version 2026-02-01 and later default to Azure RBAC
/// (<https://learn.microsoft.com/en-us/azure/key-vault/general/access-control-default>), and an
/// update keeps the existing value. Purge protection, once on, stays on: the published
/// `enablePurgeProtection` "does not accept false" after it's enabled, so `false` is refused and an
/// omitted value keeps it on.
fn document(
    input: &Value,
    id: &str,
    name: &str,
    tenant: &str,
    vault_uri: &str,
    existing: Option<&Value>,
) -> Result<(Value, Value), String> {
    let rbac = existing
        .and_then(|properties| properties["enableRbacAuthorization"].as_bool())
        .unwrap_or(true);
    let protected = existing
        .is_some_and(|properties| properties["enablePurgeProtection"].as_bool() == Some(true));
    let location = input["location"]
        .as_str()
        .filter(|location| !location.is_empty())
        .ok_or("The vault needs a location.")?;
    let tags = match input.get("tags") {
        None => json!({}),
        Some(tags)
            if tags
                .as_object()
                .is_some_and(|tags| tags.values().all(Value::is_string)) =>
        {
            tags.clone()
        }
        Some(_) => return Err("The vault's tags must be an object of strings.".to_owned()),
    };
    let mut properties = honored_properties(input)?;
    if !properties
        .get("tenantId")
        .and_then(Value::as_str)
        .ok_or("The vault needs properties.tenantId.")?
        .eq_ignore_ascii_case(tenant)
    {
        return Err(
            "properties.tenantId must be the tenant that owns the vault's subscription.".to_owned(),
        );
    }
    // The directory's spelling of the tenant ID, which every token for the tenant carries.
    let vault_tenant = tenant.to_owned();
    properties.insert("tenantId".to_owned(), json!(vault_tenant));
    let sku = &properties.get("sku").cloned().unwrap_or(Value::Null);
    if sku["family"].as_str().is_none_or(|family| family != "A")
        || !sku["name"].as_str().is_some_and(|sku| {
            sku.eq_ignore_ascii_case("standard") || sku.eq_ignore_ascii_case("premium")
        })
    {
        return Err(
            "The vault needs properties.sku with family A and name standard or premium.".to_owned(),
        );
    }
    // The published VaultProperties requires accessPolicies except in recovery, which this vault
    // doesn't serve, so an omitted or null value is refused rather than read as no policies.
    let policies = properties
        .get("accessPolicies")
        .and_then(Value::as_array)
        .cloned()
        .ok_or("properties.accessPolicies must be an array, [] for none.")?;
    if policies.len() > MAX_ACCESS_POLICIES {
        return Err(format!(
            "properties.accessPolicies holds {} policies; a vault takes at most {MAX_ACCESS_POLICIES}.",
            policies.len()
        ));
    }
    let rbac = match properties.get("enableRbacAuthorization") {
        None => rbac,
        Some(Value::Bool(rbac)) => *rbac,
        Some(_) => return Err("properties.enableRbacAuthorization must be a boolean.".to_owned()),
    };
    let purge_protection = match properties.get("enablePurgeProtection") {
        None => protected,
        Some(Value::Bool(false)) if protected => {
            return Err(
                "Purge protection is on for this vault and can't be turned off, so \
                 properties.enablePurgeProtection can't be false."
                    .to_owned(),
            );
        }
        Some(Value::Bool(enabled)) => *enabled,
        Some(_) => return Err("properties.enablePurgeProtection must be a boolean.".to_owned()),
    };
    if purge_protection {
        properties.insert("enablePurgeProtection".to_owned(), json!(true));
    }
    let grants = secret_grants(&policies, &vault_tenant, rbac)?;
    properties.insert("accessPolicies".to_owned(), Value::Array(policies));
    properties.insert("enableRbacAuthorization".to_owned(), json!(rbac));
    properties.insert("enableSoftDelete".to_owned(), json!(true));
    properties.insert(
        "softDeleteRetentionInDays".to_owned(),
        json!(RETENTION_DAYS),
    );
    properties.insert("vaultUri".to_owned(), json!(vault_uri));
    properties.insert("provisioningState".to_owned(), json!("Succeeded"));
    let resource = json!({
        "id": id,
        "name": name,
        "type": TYPE,
        "location": location,
        "tags": tags,
        "properties": properties,
    });
    let settings = json!({
        "tenant": vault_tenant,
        "grants": grants,
        "purgeProtection": purge_protection,
        "location": location,
    });
    Ok((resource, settings))
}

/// The secret permissions each object ID holds from a vault's access policies, keyed by the ID in
/// lowercase, because object IDs are GUIDs and any letter case names the same object. The published
/// `AccessPolicyEntry` requires every policy to use the vault's tenant and each object ID to appear
/// in one policy only, so a policy that breaks either rule is refused, even while Azure RBAC
/// ignores the policies.
fn secret_grants(
    policies: &[Value],
    vault_tenant: &str,
    rbac: bool,
) -> Result<Map<String, Value>, String> {
    let mut grants = Map::new();
    let mut objects = Vec::new();
    for policy in policies {
        let (Some(policy_tenant), Some(object), Some(permissions)) = (
            policy["tenantId"].as_str(),
            policy["objectId"].as_str(),
            policy["permissions"].as_object(),
        ) else {
            return Err("Each access policy needs tenantId, objectId and permissions.".to_owned());
        };
        if !policy_tenant.eq_ignore_ascii_case(vault_tenant) {
            return Err(format!(
                "The access policy for {object} has tenantId {policy_tenant}, but every access \
                 policy must use the vault's tenant {vault_tenant}, so the vault is unchanged."
            ));
        }
        let key = object.to_ascii_lowercase();
        if objects.contains(&key) {
            return Err(format!(
                "The object ID {object} appears in more than one access policy, but each object \
                 ID must be unique in the vault's access policies, so the vault is unchanged."
            ));
        }
        objects.push(key.clone());
        // A policy with an applicationId grants a compound identity: the user only through that
        // application. Secret requests here check the object ID alone, so they can't honor it.
        if !policy["applicationId"].is_null() {
            return Err(
                "An access policy with an applicationId isn't supported, so the vault is unchanged."
                    .to_owned(),
            );
        }
        let mut secrets = Vec::new();
        for (family, listed) in permissions {
            match (family.as_str(), listed) {
                ("secrets", Value::Array(listed)) => {
                    for permission in listed {
                        secrets.push(secret_permission(permission)?);
                    }
                }
                ("secrets", _) => return Err("permissions.secrets must be an array.".to_owned()),
                // The vault serves no keys, certificates or storage accounts, so it can only keep
                // a policy that grants none of them.
                (_, Value::Null) => {}
                (_, Value::Array(listed)) if listed.is_empty() => {}
                (family, _) => {
                    return Err(format!(
                        "This vault serves only secrets, so permissions.{family} must be empty, \
                         and the vault is unchanged."
                    ));
                }
            }
        }
        if rbac {
            continue;
        }
        let mut granted: Vec<&str> = Vec::new();
        for permission in secrets {
            let named: Vec<&str> = if permission == "all" {
                SECRET_PERMISSIONS.to_vec()
            } else {
                vec![permission]
            };
            for permission in named {
                if !granted.contains(&permission) {
                    granted.push(permission);
                }
            }
        }
        grants.insert(key, json!(granted));
    }
    Ok(grants)
}

/// The published name of one secret permission in an access policy, `all` or one of
/// [`SECRET_PERMISSIONS`] in any letter case. Any other entry is refused rather than kept, so the
/// stored policy never names a permission the vault doesn't apply.
fn secret_permission(permission: &Value) -> Result<&'static str, String> {
    let permission = permission
        .as_str()
        .ok_or("Each secret permission must be a string.")?;
    if permission.eq_ignore_ascii_case("all") {
        return Ok("all");
    }
    SECRET_PERMISSIONS
        .into_iter()
        .find(|known| known.eq_ignore_ascii_case(permission))
        .ok_or_else(|| {
            format!(
                "The secret permission {permission} isn't one of all, {}, so the vault is unchanged.",
                SECRET_PERMISSIONS.join(", ")
            )
        })
}

/// The created vault that serves a request on the Key Vault listener: the vault created with the
/// name under the cloud's vault parent, `vault.<suffix>`, that the request targets. Any other request, including
/// one for a name that no created vault holds, goes to the configured vault, which answers only the
/// names it serves and 421 (Misdirected Request) for the rest (RFC 9110, section 15.5.20).
pub(crate) fn created(parent: &KeyVault, call: &Call<'_>) -> Option<Arc<KeyVault>> {
    let name = Domain::of(call.origins).vault_name(call)?;
    let entry = parent.vaults.get(&name)?;
    let reachable = entry.value.resource["id"]
        .as_str()
        .is_some_and(|id| parent.resources.reachable(id, &entry.value.admission));
    reachable.then(|| Arc::clone(&entry.value.child))
}

/// The local name every created vault's name is a label under, `vault.<suffix>`, on the Key Vault
/// listener's scheme and port. Every such name resolves to the loopback address without a
/// hosts-file entry (RFC 6761, section 6.3), so a vault's endpoint never names a real Azure host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Domain {
    scheme: String,
    port: Option<u16>,
    /// The name every created vault's name is a label under, [`CloudProfile::vault_parent`].
    parent: String,
    /// The host of the listener's own origin, which keeps reaching the configured vault even when
    /// it is a name under the vault parent, such as `contoso.vault.azure-double.localhost`. A
    /// wildcard origin keeps its `*.` prefix.
    own: String,
}

/// The host that vault `name` is served at under `cloud`, `<name>.vault.<suffix>`.
///
/// It's the host of the `vaultUri` a vault created through the Resource Manager reports, and the
/// name its secrets are reached at on the Key Vault listener.
#[must_use]
pub fn vault_host(cloud: &CloudProfile, name: &str) -> String {
    format!("{name}.{}", cloud.vault_parent())
}

impl Domain {
    pub(crate) fn of(origins: &Origins) -> Self {
        let origin = origins.get(Host::KeyVault).unwrap_or("http://127.0.0.1/");
        let (scheme, rest) = origin.split_once("://").unwrap_or(("https", origin));
        let authority = rest.split('/').next().unwrap_or_default();
        let (host, port) = match authority.rsplit_once(':') {
            Some((host, port)) if port.parse::<u16>().is_ok() => (host, port.parse().ok()),
            _ => (authority, None),
        };
        let default = if scheme == "http" { 80 } else { 443 };
        Self {
            scheme: scheme.to_owned(),
            port: port.filter(|port| *port != default),
            parent: origins.cloud().vault_parent().to_owned(),
            own: host.to_ascii_lowercase(),
        }
    }

    fn port(&self) -> String {
        self.port
            .map_or_else(String::new, |port| format!(":{port}"))
    }

    /// The `vaultUri` of the vault named `name`, such as
    /// `https://sample-vault.vault.azure-double.localhost:8443/`.
    fn vault_uri(&self, name: &str) -> String {
        format!("{}://{name}.{}{}/", self.scheme, self.parent, self.port())
    }

    /// Whether vault `name`'s endpoint would be the listener's own host, which keeps reaching the
    /// configured vault, so the vault could never be reached there.
    fn is_own(&self, name: &str) -> bool {
        self.own == format!("{name}.{}", self.parent)
    }

    /// The vault name a request targets, when its host is one label under
    /// the vault parent and isn't the listener's own host.
    fn vault_name(&self, call: &Call<'_>) -> Option<String> {
        let host = target_name(call.request)?;
        let label = host.strip_suffix(&format!(".{}", self.parent))?;
        (!label.is_empty() && !label.contains('.') && host != self.own).then(|| label.to_owned())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use azure_double_ambient::ServiceClock;
    use azure_double_directory::Directory;
    use azure_double_provider::http::{self, StatusCode, header::HOST};
    use azure_double_provider::registry::{ResourceTypes, Scope, Target};
    use azure_double_provider::{Bytes, Call, Gate, Host, Origins, Provider as _};
    use serde_json::{Value, json};

    use super::{Request, attempt, checked, delete, put, valid_name};
    use crate::KeyVault;

    const TENANT: &str = "00000000-0000-0000-0000-0000000000aa";
    const ID: &str =
        "/subscriptions/s/resourceGroups/g/providers/Microsoft.KeyVault/vaults/sample-vault";

    fn origins(entries: &[(Host, &str)]) -> Origins {
        Origins::new(
            entries
                .iter()
                .map(|(host, origin)| (*host, (*origin).to_owned()))
                .collect(),
        )
    }

    /// A Key Vault listener on an HTTPS port of its own.
    fn own_port() -> Origins {
        origins(&[(Host::KeyVault, "https://keys.localhost:7404/")])
    }

    fn body(object: &str) -> Vec<u8> {
        json!({
            "location": "eastus",
            "properties": {
                "tenantId": TENANT,
                "sku": {"family": "A", "name": "standard"},
                "enableRbacAuthorization": false,
                "accessPolicies": [{
                    "tenantId": TENANT,
                    "objectId": object,
                    "permissions": {"secrets": ["get"]},
                }],
            },
        })
        .to_string()
        .into_bytes()
    }

    fn request<'a>(parent: &KeyVault, origins: &Origins, body: &[u8]) -> Request<'a> {
        let Ok(request) = checked(parent, origins, ID, TENANT, "sample-vault", body) else {
            panic!("a valid vault request");
        };
        request
    }

    fn granted(vault: &KeyVault) -> (Value, Value) {
        let entry = vault.vaults.get("sample-vault").expect("the vault");
        let resource = entry.value.resource["properties"]["accessPolicies"][0]["objectId"].clone();
        let settings = entry
            .value
            .child
            .settings()
            .expect("the vault's own settings");
        (resource, settings["grants"].clone())
    }

    #[test]
    fn a_stale_update_never_publishes_its_settings_over_a_newer_write() {
        let origins = own_port();
        let vault = KeyVault::with_clock(Arc::new(Directory::new()), ServiceClock::new());
        let created = put(&vault, &origins, ID, TENANT, "sample-vault", &body("first"))
            .expect("no scope refuses the write");
        assert_eq!(created.status, 201, "{created:?}");
        let child = Arc::clone(
            &vault
                .vaults
                .get("sample-vault")
                .expect("created")
                .value
                .child,
        );

        // Update A reads the vault, then update B writes before A does.
        let a = request(&vault, &origins, &body("a"));
        let read_by_a = vault.vaults.get("sample-vault");
        let b = put(&vault, &origins, ID, TENANT, "sample-vault", &body("b"))
            .expect("no scope refuses the write");
        assert_eq!(b.status, 200, "{b:?}");

        // A's write fails, and leaves B's resource and settings published together.
        assert!(attempt(&vault, &a, read_by_a.as_ref(), super::Admission::default()).is_none());
        assert_eq!(granted(&vault), (json!("b"), json!({"b": ["get"]})));

        // A retries over B, and its resource and settings land together.
        let read_again = vault.vaults.get("sample-vault");
        let (retried, _, _) = attempt(&vault, &a, read_again.as_ref(), super::Admission::default())
            .expect("the retry lands");
        assert_eq!(retried.status, 200, "{retried:?}");
        assert_eq!(granted(&vault), (json!("a"), json!({"a": ["get"]})));

        // Every update kept the vault that holds the secrets.
        let served = &vault
            .vaults
            .get("sample-vault")
            .expect("the vault")
            .value
            .child;
        assert!(Arc::ptr_eq(served, &child));
    }

    /// A vault is created only when the Key Vault listener routes the host of the `vaultUri` the
    /// create answers with to the Key Vault host. Otherwise the create answers 400 and leaves no
    /// vault.
    #[test]
    fn a_vault_whose_endpoint_the_listener_cant_route_is_refused_and_not_written() {
        let shared = [
            (Host::KeyVault, "https://keys.localhost:7404/"),
            (Host::Graph, "https://graph.localhost:7404/"),
        ];
        let other_wildcard = [(Host::KeyVault, "https://*.keys.localhost:7404/")];
        for (layout, routed) in [
            (&own_port(), true),
            (
                &origins(&[(Host::KeyVault, "http://127.0.0.1:7404/")]),
                true,
            ),
            (
                &origins(&[
                    (
                        Host::KeyVault,
                        "https://*.vault.azure-double.localhost:7404/",
                    ),
                    (Host::Graph, "https://graph.localhost:7404/"),
                ]),
                true,
            ),
            (&origins(&shared), false),
            (&origins(&other_wildcard), false),
            (&Origins::default(), false),
        ] {
            let vault = KeyVault::with_clock(Arc::new(Directory::new()), ServiceClock::new());
            let answer = put(&vault, layout, ID, TENANT, "sample-vault", &body("first"))
                .expect("no scope refuses the write");
            if routed {
                assert_eq!(answer.status, StatusCode::CREATED, "{layout:?}: {answer:?}");
                assert!(vault.vaults.get("sample-vault").is_some(), "{layout:?}");
            } else {
                assert_eq!(
                    answer.status,
                    StatusCode::BAD_REQUEST,
                    "{layout:?}: {answer:?}"
                );
                assert!(
                    answer
                        .body
                        .as_ref()
                        .is_some_and(|body| body["error"]["message"]
                            .as_str()
                            .is_some_and(|message| message
                                .contains("sample-vault.vault.azure-double.localhost"))),
                    "{answer:?}"
                );
                assert!(vault.vaults.get("sample-vault").is_none(), "{layout:?}");
            }
        }
    }

    /// Answers a secret request with no token that targets `host`, as the Key Vault listener at
    /// `origins` hands it to `vault`.
    fn answer_at(vault: &KeyVault, origins: &Origins, host: &str) -> StatusCode {
        let request = http::Request::builder()
            .uri("/secrets/s1?api-version=7.5")
            .header(HOST, host)
            .body(Bytes::new())
            .expect("a valid request");
        let params = [("name", "s1".to_owned())];
        let gate = Gate::standard();
        vault
            .handle(&Call::new("get-secret", &params, &request, origins, &gate))
            .status()
    }

    /// After a vault is deleted, a request to its name answers 421 under a concrete origin, since
    /// no vault on the listener serves it, and under a wildcard origin that matches the name, since
    /// the configured vault serves only its own `vaultName` there.
    #[test]
    fn a_deleted_vaults_name_is_misdirected_under_either_origin() {
        let host = "sample-vault.vault.azure-double.localhost:7404";
        for (layout, after) in [
            (own_port(), StatusCode::MISDIRECTED_REQUEST),
            (
                origins(&[(
                    Host::KeyVault,
                    "https://*.vault.azure-double.localhost:7404/",
                )]),
                StatusCode::MISDIRECTED_REQUEST,
            ),
        ] {
            let vault = KeyVault::with_clock(Arc::new(Directory::new()), ServiceClock::new());
            let created = put(&vault, &layout, ID, TENANT, "sample-vault", &body("first"))
                .expect("no scope refuses the write");
            assert_eq!(created.status, StatusCode::CREATED, "{created:?}");
            assert_eq!(answer_at(&vault, &layout, host), StatusCode::UNAUTHORIZED);
            let deleted = delete(&vault, ID, "sample-vault");
            assert_eq!(deleted.status, StatusCode::OK, "{deleted:?}");
            assert_eq!(answer_at(&vault, &layout, host), after, "{layout:?}");
        }
    }

    #[test]
    fn vault_names_follow_the_published_rules() {
        for name in [
            "abc",
            "sample-vault",
            "a1-b2-c3",
            "abcdefghijklmnopqrstuvwx",
        ] {
            assert!(valid_name(name), "{name}");
        }
        for name in [
            "ab",
            "abcdefghijklmnopqrstuvwxy",
            "1vault",
            "vault-",
            "va--ult",
            "vault.name",
            "vault_name",
        ] {
            assert!(!valid_name(name), "{name}");
        }
    }

    /// The resource type table reads the vault routes as Microsoft.KeyVault/vaults in a resource
    /// group, with no declaration besides the routes.
    #[test]
    fn the_vault_routes_serve_the_vault_type_in_a_resource_group() {
        let types =
            ResourceTypes::new(&[("key-vault", super::VaultRoute::routes())]).expect("one service");
        let served = types
            .served()
            .map(|entry| {
                (
                    entry.resource_type.as_str(),
                    entry.scope,
                    entry.target,
                    entry.method.clone(),
                    entry.service,
                    entry.routes.clone(),
                )
            })
            .collect::<Vec<_>>();
        let vault = |method, route| {
            (
                "Microsoft.KeyVault/vaults",
                Scope::ResourceGroup,
                Target::Resource,
                method,
                "key-vault",
                vec![route],
            )
        };
        assert_eq!(
            served,
            [
                vault(http::Method::PUT, "vault-create-or-update"),
                vault(http::Method::GET, "vault-get"),
                vault(http::Method::DELETE, "vault-delete"),
            ]
        );
    }

    /// Each vault route declares the Resource Manager action of its operation. The compiler checks
    /// that each route declares access, and this test checks the action.
    #[test]
    fn each_vault_route_declares_its_action() {
        let vault = KeyVault::with_clock(Arc::new(Directory::new()), ServiceClock::new());
        let request = http::Request::new(Bytes::new());
        let params = [
            ("subscriptionId", "s".to_owned()),
            ("resourceGroupName", "g".to_owned()),
            ("vaultName", "sample-vault".to_owned()),
        ];
        let (origins, gate) = (own_port(), Gate::standard());
        let actions = super::VaultRoute::routes()
            .iter()
            .map(|route| {
                let call = Call::new(route.id, &params, &request, &origins, &gate);
                (route.id, vault.access(&call).map(|access| access.action))
            })
            .collect::<Vec<_>>();
        assert_eq!(
            actions,
            [
                (
                    "vault-create-or-update",
                    Some("Microsoft.KeyVault/vaults/write")
                ),
                ("vault-get", Some("Microsoft.KeyVault/vaults/read")),
                ("vault-delete", Some("Microsoft.KeyVault/vaults/delete")),
            ]
        );
    }
}
