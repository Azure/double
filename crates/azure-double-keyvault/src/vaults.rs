//! Vaults created through the Resource Manager, each served at a local name of its own.
//!
//! The Resource Manager provider creates, reads and deletes vaults here as `Microsoft.KeyVault`'s
//! `Vaults_CreateOrUpdate`, `Vaults_Get` and `Vaults_Delete` do at api-version 2026-05-15
//! (<https://learn.microsoft.com/en-us/rest/api/keyvault/keyvault/vaults>). Each vault is a
//! [`KeyVault`] of its own, with its own secrets, reached at the `vaultUri` its resource reports:
//! a single label under a local name, such as `https://sample-vault.vault.localhost:8443/`.
//! Deleting a vault drops it, its secrets and its name together, so a vault created later with
//! the same name starts empty.

use std::sync::Arc;
use std::sync::atomic::AtomicU64;

use azure_double_ambient::{Randomness, ServiceClock};
use azure_double_directory::Directory;
use azure_double_provider::{Call, Host, Origins, http::StatusCode};
use azure_double_state::{Precondition, Store};
use serde_json::{Map, Value, json};

use crate::KeyVault;

/// The resource type of a vault.
const TYPE: &str = "Microsoft.KeyVault/vaults";

/// The secret permissions an access policy can name, apart from `all`, in the published
/// `SecretPermissions` enum.
const SECRET_PERMISSIONS: [&str; 8] = [
    "get", "list", "set", "delete", "backup", "restore", "recover", "purge",
];

/// One vault created through the Resource Manager.
#[derive(Debug)]
pub(crate) struct Vault {
    /// The vault's resource, as `Vaults_Get` returns it.
    resource: Value,
    /// The vault that serves the vault's secrets at its `vaultUri`.
    pub(crate) child: Arc<KeyVault>,
}

/// The answer to one vault request: a status and, unless it has none, a JSON body.
#[derive(Debug, Clone, PartialEq)]
pub struct VaultsReply {
    /// The HTTP status.
    pub status: StatusCode,
    /// The JSON body, or `None` for an empty one.
    pub body: Option<Value>,
}

impl VaultsReply {
    fn json(status: StatusCode, body: Value) -> Self {
        Self {
            status,
            body: Some(body),
        }
    }

    fn error(status: StatusCode, code: &str, message: &str) -> Self {
        Self::json(status, json!({"error": {"code": code, "message": message}}))
    }
}

/// The vaults created through the Resource Manager, shared by the Resource Manager provider,
/// which manages them, and the Key Vault provider, which serves them.
#[derive(Debug, Clone)]
pub struct Vaults {
    store: Arc<Store<Vault>>,
    directory: Arc<Directory>,
    clock: ServiceClock,
}

impl Vaults {
    pub(crate) fn new(
        store: Arc<Store<Vault>>,
        directory: Arc<Directory>,
        clock: ServiceClock,
    ) -> Self {
        Self {
            store,
            directory,
            clock,
        }
    }

    /// Creates or updates vault `name` at resource ID `id` in `tenant`, the tenant that owns the
    /// subscription in `id`, from the request body `body`. A new vault answers 201 and an updated
    /// one 200, each with the vault's resource. A vault name names one vault across every
    /// subscription, so a name another resource ID holds answers 409, as does a name whose endpoint
    /// would be the Key Vault listener's own host.
    #[must_use]
    pub fn put(
        &self,
        origins: &Origins,
        id: &str,
        tenant: &str,
        name: &str,
        body: &[u8],
    ) -> VaultsReply {
        if !valid_name(name) {
            return VaultsReply::error(
                StatusCode::BAD_REQUEST,
                "BadRequest",
                "The vault name must be 3 to 24 letters, digits and hyphens, start with a letter, end with a letter or digit, and have no consecutive hyphens.",
            );
        }
        let Ok(input) = serde_json::from_slice::<Value>(body) else {
            return VaultsReply::error(
                StatusCode::BAD_REQUEST,
                "BadRequest",
                "The request body must be a JSON vault.",
            );
        };
        let key = name.to_ascii_lowercase();
        let domain = Domain::of(origins);
        if domain.is_own(&key) {
            return VaultsReply::error(
                StatusCode::CONFLICT,
                "Conflict",
                &format!(
                    "The vault name '{name}' is already in use: {key}.{PARENT} is the Key Vault listener's own host."
                ),
            );
        }
        let vault_uri = domain.vault_uri(&key);
        loop {
            let current = self.store.get(&key);
            if let Some(entry) = &current
                && !entry.value.resource["id"]
                    .as_str()
                    .is_some_and(|existing| existing.eq_ignore_ascii_case(id))
            {
                return VaultsReply::error(
                    StatusCode::CONFLICT,
                    "Conflict",
                    &format!("The vault name '{name}' is already in use."),
                );
            }
            let existing = current
                .as_ref()
                .map(|entry| &entry.value.resource["properties"]);
            let (resource, configuration) =
                match document(&input, id, name, tenant, &vault_uri, existing) {
                    Ok(built) => built,
                    Err(message) => {
                        return VaultsReply::error(StatusCode::BAD_REQUEST, "BadRequest", &message);
                    }
                };
            let (child, precondition, status) = match &current {
                Some(entry) => (
                    Arc::clone(&entry.value.child),
                    Precondition::Matches(entry.version),
                    StatusCode::OK,
                ),
                None => (
                    Arc::new(self.child(vault_uri.clone())),
                    Precondition::Absent,
                    StatusCode::CREATED,
                ),
            };
            let _ = child
                .configuration
                .put("vault", configuration, Precondition::None);
            let vault = Vault {
                resource: resource.clone(),
                child,
            };
            if self.store.put(&key, vault, precondition).is_ok() {
                return VaultsReply::json(status, resource);
            }
        }
    }

    /// Returns vault `name` at resource ID `id`, or 404 when no vault has both.
    #[must_use]
    pub fn get(&self, id: &str, name: &str) -> VaultsReply {
        match self.find(id, name) {
            Some(entry) => VaultsReply::json(StatusCode::OK, entry.value.resource.clone()),
            None => VaultsReply::error(
                StatusCode::NOT_FOUND,
                "ResourceNotFound",
                &format!("The Resource '{TYPE}/{name}' was not found."),
            ),
        }
    }

    /// Deletes vault `name` at resource ID `id`, with its secrets: 200 when it existed, 204 when
    /// it didn't.
    #[must_use]
    pub fn delete(&self, id: &str, name: &str) -> VaultsReply {
        loop {
            let Some(entry) = self.find(id, name) else {
                return VaultsReply {
                    status: StatusCode::NO_CONTENT,
                    body: None,
                };
            };
            if matches!(
                self.store.delete(
                    &name.to_ascii_lowercase(),
                    Precondition::Matches(entry.version)
                ),
                Ok(true)
            ) {
                return VaultsReply {
                    status: StatusCode::OK,
                    body: None,
                };
            }
        }
    }

    fn find(&self, id: &str, name: &str) -> Option<azure_double_state::Versioned<Vault>> {
        self.store.get(&name.to_ascii_lowercase()).filter(|entry| {
            entry.value.resource["id"]
                .as_str()
                .is_some_and(|existing| existing.eq_ignore_ascii_case(id))
        })
    }

    /// A new, empty vault served at `endpoint`.
    fn child(&self, endpoint: String) -> KeyVault {
        KeyVault {
            secrets: Store::new(),
            directory: Arc::clone(&self.directory),
            configuration: Store::new(),
            authority_cache: Store::new(),
            clock: self.clock.clone(),
            seed: Randomness::new().seed(),
            identifiers: AtomicU64::new(0),
            request_ids: AtomicU64::new(0),
            vaults: Arc::new(Store::new()),
            endpoint: Some(endpoint),
        }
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

/// Builds a vault's resource and the configuration of the vault that serves it from a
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
    let mut properties = input["properties"]
        .as_object()
        .cloned()
        .ok_or("The vault needs properties.")?;
    let vault_tenant = properties
        .get("tenantId")
        .and_then(Value::as_str)
        .ok_or("The vault needs properties.tenantId.")?
        .to_owned();
    if !vault_tenant.eq_ignore_ascii_case(tenant) {
        return Err(
            "properties.tenantId must be the tenant that owns the vault's subscription.".to_owned(),
        );
    }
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
    let policies = properties
        .get("accessPolicies")
        .cloned()
        .unwrap_or_else(|| json!([]));
    let policies = policies
        .as_array()
        .ok_or("properties.accessPolicies must be an array.")?;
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
    let grants = secret_grants(policies, &vault_tenant, rbac)?;
    properties.insert("accessPolicies".to_owned(), Value::Array(policies.clone()));
    properties.insert("enableRbacAuthorization".to_owned(), json!(rbac));
    properties.insert("enableSoftDelete".to_owned(), json!(true));
    properties
        .entry("softDeleteRetentionInDays")
        .or_insert_with(|| json!(90));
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
    let configuration = json!({
        "tenant": vault_tenant,
        "grants": grants,
        "purgeProtection": purge_protection,
    });
    Ok((resource, configuration))
}

/// The secret permissions each object ID holds from a vault's access policies. Azure RBAC ignores
/// access policies, and a policy for another tenant grants nothing here.
fn secret_grants(
    policies: &[Value],
    vault_tenant: &str,
    rbac: bool,
) -> Result<Map<String, Value>, String> {
    let mut grants = Map::new();
    for policy in policies {
        let (Some(policy_tenant), Some(object), Some(permissions)) = (
            policy["tenantId"].as_str(),
            policy["objectId"].as_str(),
            policy["permissions"].as_object(),
        ) else {
            return Err("Each access policy needs tenantId, objectId and permissions.".to_owned());
        };
        let secrets = match permissions.get("secrets") {
            None => Vec::new(),
            Some(Value::Array(secrets)) => secrets.clone(),
            Some(_) => return Err("permissions.secrets must be an array.".to_owned()),
        };
        if rbac || !policy_tenant.eq_ignore_ascii_case(vault_tenant) {
            continue;
        }
        let entry = grants
            .entry(object.to_owned())
            .or_insert_with(|| json!([]))
            .as_array_mut()
            .expect("grants are arrays");
        for permission in secrets {
            let permission = permission
                .as_str()
                .ok_or("Each secret permission must be a string.")?
                .to_ascii_lowercase();
            let named: Vec<&str> = if permission == "all" {
                SECRET_PERMISSIONS.to_vec()
            } else {
                SECRET_PERMISSIONS
                    .into_iter()
                    .filter(|known| *known == permission)
                    .collect()
            };
            for permission in named {
                if !entry.iter().any(|granted| granted == permission) {
                    entry.push(json!(permission));
                }
            }
        }
    }
    Ok(grants)
}

/// The local name every created vault's name is a label under: `vault.localhost`, on the Key Vault
/// listener's scheme and port. Every such name resolves to the loopback address without a
/// hosts-file entry (RFC 6761, section 6.3), so a vault's endpoint never names a real Azure host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Domain {
    scheme: String,
    port: Option<u16>,
    /// The host of the listener's own origin, which keeps reaching the configured vault even when
    /// it is a name under `vault.localhost`, such as `contoso.vault.localhost`.
    own: String,
}

/// The parent of every created vault's name.
const PARENT: &str = "vault.localhost";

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
            own: host.to_ascii_lowercase(),
        }
    }

    fn port(&self) -> String {
        self.port
            .map_or_else(String::new, |port| format!(":{port}"))
    }

    /// The challenge resource and token audience of every created vault, such as
    /// `https://vault.localhost:8443`.
    pub(crate) fn resource(&self) -> String {
        format!("{}://{PARENT}{}", self.scheme, self.port())
    }

    /// The `vaultUri` of the vault named `name`, such as `https://sample-vault.vault.localhost:8443/`.
    pub(crate) fn vault_uri(&self, name: &str) -> String {
        format!("{}://{name}.{PARENT}{}/", self.scheme, self.port())
    }

    /// Whether vault `name`'s endpoint would be the listener's own host, which keeps reaching the
    /// configured vault, so the vault could never be reached there.
    pub(crate) fn is_own(&self, name: &str) -> bool {
        self.own == format!("{name}.{PARENT}")
    }

    /// The vault name a request targets, when its host is one label under this name.
    pub(crate) fn vault_name(&self, call: &Call<'_>) -> Option<String> {
        let authority = match call.request.uri().authority() {
            Some(authority) => authority.as_str().to_owned(),
            None => call
                .request
                .headers()
                .get(azure_double_provider::http::header::HOST)?
                .to_str()
                .ok()?
                .to_owned(),
        };
        let host = authority
            .rsplit_once(':')
            .filter(|(_, port)| port.parse::<u16>().is_ok())
            .map_or(authority.as_str(), |(host, _)| host)
            .trim_end_matches('.')
            .to_ascii_lowercase();
        let label = host.strip_suffix(&format!(".{PARENT}"))?;
        (!label.is_empty() && !label.contains('.') && host != self.own).then(|| label.to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::valid_name;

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
}
