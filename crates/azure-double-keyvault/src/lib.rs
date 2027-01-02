//! The Azure Key Vault secrets, keys and certificates data-plane provider.
//!
//! The [Key Vault provider](https://github.com/Azure/double/blob/main/docs/services/key-vault/README.md)
//! keeps versioned secret and key state, performs the cryptographic operations of its keys, and
//! serves local authority discovery and bearer validation. It reads the runtime's shared directory
//! to resolve callers and declares its listener configuration through the management contract.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

use azure_double_ambient::{Randomness, ServiceClock, Space};
use azure_double_directory::Directory;
use azure_double_provider::resources::Resources;
use azure_double_provider::{
    Access, Bytes, Call, Field, Host, Kind, Manage, ManagementError, Operation, Output, Provider,
    Record, Reply, Response, Route, http::Method, http::StatusCode,
};
use azure_double_state::{Precondition, Store};
use serde_json::{Value, json};

mod authentication;
mod authority;
mod backup;
mod certificates;
mod declaration;
mod der;
mod keys;
mod paging;
mod routing;
mod store;
mod vault_origin;
mod vaults;
mod wire;

pub use declaration::declaration;
pub use vaults::vault_host;

const DOCUMENT: Field = Field {
    name: "document",
    kind: Kind::Document,
    required: true,
    summary: "The local vault's tenant, authority, grants and `vaultName`, the one vault name the instance serves; `vaultName` is required under a wildcard Key Vault origin.",
};
/// The published pattern the REST spec's `SetSecret` operation requires of `secret-name`
/// (`specification/keyvault/data-plane/Secrets/stable/7.5/secrets.json`).
const SECRET_NAME_PATTERN: &str = "^[0-9a-zA-Z-]+$";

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
    /// Whether a certificate manages the secret.
    managed: bool,
}

#[derive(Debug, Clone)]
struct DeletedSecret {
    secret: Secret,
    deleted_date: i64,
    scheduled_purge_date: i64,
}

#[derive(Debug, Clone)]
enum SecretState {
    Live(Secret),
    Deleted(DeletedSecret),
    /// The name belongs to a certificate, whose secret [`certificates::managed::secret`] reads.
    Certificate,
}

/// A stateful Key Vault secrets, keys and certificates provider.
#[derive(Debug)]
pub struct KeyVault {
    secrets: Store<SecretState>,
    /// The vault's keys, live or deleted, by name.
    keys: Store<keys::KeyState>,
    /// The vault's certificates, live or deleted, by name.
    certificates: Store<certificates::CertificateState>,
    directory: Arc<Directory>,
    configuration: Store<Value>,
    /// Cached OIDC discovery documents and JWKS, keyed by their metadata URL, alongside the
    /// instant (shared service clock seconds) each entry expires at. Uses the same lock-free,
    /// optimistic-concurrency [`Store`] every other piece of shared state in this provider uses,
    /// per this codebase's no-locks rule: a cache has no reason to be the one exception.
    authority_cache: Store<(Value, i64)>,
    clock: ServiceClock,
    /// Where the environment's callers are, which an answer reports.
    space: Space,
    seed: u64,
    identifiers: AtomicU64,
    request_ids: AtomicU64,
    /// The vaults created through the Resource Manager, by lowercase name. Each one is a vault of
    /// its own, served at its own local name.
    vaults: Arc<Store<vaults::Vault>>,
    /// Where a vault created through the Resource Manager finds its settings, or `None` for the
    /// vault the `key-vault-configure` operation configures.
    home: Option<vaults::Home>,
    /// The instance's resource index, which every vault the Resource Manager creates is
    /// published through, so the group that holds it agrees with the write.
    resources: Resources,
}

impl KeyVault {
    /// Creates a provider that reads the runtime's shared tenant store on the instance's service
    /// clock, which dates secret versions and deletions and checks token lifetimes.
    ///
    /// This is the only constructor. A host that embeds the vault passes the same
    /// [`ServiceClock`] its other services read, so moving that clock moves the vault's dates too:
    ///
    /// ```
    /// use std::sync::Arc;
    ///
    /// use azure_double_ambient::ServiceClock;
    /// use azure_double_directory::Directory;
    /// use azure_double_keyvault::KeyVault;
    ///
    /// let clock = ServiceClock::new();
    /// let vault = KeyVault::with_clock(Arc::new(Directory::new()), clock.clone());
    /// ```
    ///
    /// There is no constructor that makes a private clock, so a vault can't fall off the
    /// instance's clock:
    ///
    /// ```compile_fail
    /// use std::sync::Arc;
    ///
    /// use azure_double_directory::Directory;
    /// use azure_double_keyvault::KeyVault;
    ///
    /// let vault = KeyVault::new(Arc::new(Directory::new()));
    /// ```
    ///
    /// ```compile_fail
    /// use azure_double_keyvault::KeyVault;
    ///
    /// let vault = KeyVault::default();
    /// ```
    #[must_use]
    pub fn with_clock(directory: Arc<Directory>, clock: ServiceClock) -> Self {
        Self {
            secrets: Store::new(),
            keys: Store::new(),
            certificates: Store::new(),
            directory,
            configuration: Store::new(),
            authority_cache: Store::new(),
            clock,
            space: Space::default(),
            seed: Randomness::new().seed(),
            identifiers: AtomicU64::new(0),
            request_ids: AtomicU64::new(0),
            vaults: Arc::new(Store::new()),
            home: None,
            resources: Resources::default(),
        }
    }

    /// This provider in the environment's `space`, whose network address its answers report as the
    /// caller's. Without this, they report the address of each request's connection.
    #[must_use]
    pub fn with_space(self, space: Space) -> Self {
        Self { space, ..self }
    }

    /// This provider, registering its vaults with the instance's resource index `resources` and
    /// publishing each vault the Resource Manager creates through it, so a vault never publishes
    /// into a group whose delete is in progress or has finished.
    #[must_use]
    pub fn with_resources(self, resources: Resources) -> Self {
        resources.register("key-vault", self.holdings());
        Self { resources, ..self }
    }

    /// Returns the next version identifier: 32 lowercase hexadecimal digits, as Azure's version
    /// identifiers are. Each identifier draws from the vault's seed at its own position, so one
    /// seed and one request order give the same identifiers.
    fn version_identifier(&self) -> String {
        let position = self.identifiers.fetch_add(1, Ordering::Relaxed);
        Randomness::from_seed(self.seed.wrapping_add(position))
            .next_guid()
            .to_string()
            .replace('-', "")
    }

    /// The `recoveryLevel` of every secret and key in a response, from `configuration`, the vault settings
    /// the request was authorized with.
    fn recovery_level(configuration: &Value) -> &'static str {
        if configuration["purgeProtection"].as_bool() == Some(true) {
            "Recoverable"
        } else {
            "Recoverable+Purgeable"
        }
    }

    fn recoverable_conflict(&self) -> Response {
        self.response(
            StatusCode::CONFLICT,
            &json!({"error":{"code":"Conflict","message":"The secret is currently in a deleted but recoverable state, and its name cannot be reused; in this state, the secret can only be recovered or purged.","innererror":{"code":"ObjectIsDeletedButRecoverable"}}}),
        )
    }

    /// Reports a collision between a Restore target and an existing live secret of the same
    /// name (see `backup::restore`). The live
    /// service's documented behavior for this family of operation is a conflict, not an
    /// overwrite (`Restore-AzKeyVaultSecret`: "If the key vault already has a secret by the same
    /// name, this cmdlet fails instead of overwriting the original secret",
    /// <https://learn.microsoft.com/en-us/powershell/module/az.keyvault/restore-azkeyvaultsecret>),
    /// and a recorded live-service response for the analogous key collision uses `code: Conflict`
    /// (<https://learn.microsoft.com/en-us/answers/questions/1328126/key-restoration-from-backup>).
    /// No secret-specific message text is independently sourced, so only `code` is asserted by
    /// tests of this path.
    fn live_secret_conflict(&self) -> Response {
        self.response(
            StatusCode::CONFLICT,
            &json!({"error":{"code":"Conflict","message":"A secret with this name already exists in this key vault. To restore this specific backup, it is necessary to first remove or rename the existing live secret."}}),
        )
    }

    /// Returns the current time from the instance's shared service clock. The vault has no clock
    /// override of its own; `azure-double time set` (and the other shared clock commands) are the
    /// only way to change what this returns, the same as every other provider.
    fn now(&self) -> i64 {
        i64::try_from(
            self.clock
                .now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .expect("the host clock is after the Unix epoch")
                .as_secs(),
        )
        .expect("the host time fits an epoch integer")
    }

    /// Returns the next request id: a lowercase hyphenated GUID, as `x-ms-request-id` carries in
    /// the real service. Draws from a sequence distinct from `version_identifier`'s (offset by a
    /// fixed constant) so the two never collide, but is just as deterministic: one seed and one
    /// request order give the same request ids.
    fn request_id(&self) -> String {
        let position = self.request_ids.fetch_add(1, Ordering::Relaxed);
        Randomness::from_seed(
            self.seed
                .wrapping_add(0x5245_5155_4553_5449)
                .wrapping_add(position),
        )
        .next_guid()
        .to_string()
    }

    fn response(&self, status: StatusCode, body: &Value) -> Response {
        let mut response = Response::new(Bytes::from(wire::text(body)));
        *response.status_mut() = status;
        response.headers_mut().insert(
            azure_double_provider::http::header::CONTENT_TYPE,
            azure_double_provider::http::HeaderValue::from_static(
                "application/json; charset=utf-8",
            ),
        );
        response.headers_mut().insert(
            "x-ms-request-id",
            self.request_id()
                .parse()
                .expect("request identifiers are valid header values"),
        );
        response
    }

    fn empty(status: StatusCode) -> Response {
        azure_double_provider::http::Response::builder()
            .status(status)
            .body(Bytes::new())
            .expect("static response builder is valid")
    }

    /// The origin of the vault the request reaches: a created vault's `vaultUri`, or else the Key
    /// Vault listener's origin, such as `https://contoso.vault.azure-double.localhost/` under the
    /// wildcard origin `https://*.vault.azure-double.localhost/`.
    fn origin<'a>(&'a self, call: &'a Call<'_>) -> Cow<'a, str> {
        if let Some(home) = &self.home {
            return Cow::Borrowed(home.endpoint());
        }
        let origin = call
            .origins
            .get(Host::KeyVault)
            .unwrap_or("http://127.0.0.1/");
        vault_origin::vault_origin(origin, call)
    }

    fn uri(&self, call: &Call<'_>, name: &str, version: &str) -> String {
        format!("{}secrets/{name}/{version}", self.origin(call))
    }

    /// The unversioned identifier `ListSecrets` uses for each secret: no version segment, as the
    /// published REST spec's example shows (`GetSecrets-example.json`, whose `value[].id` carries
    /// no version segment, unlike `GetSecret-example.json`'s single-item response).
    fn unversioned_uri(&self, call: &Call<'_>, name: &str) -> String {
        format!("{}secrets/{name}", self.origin(call))
    }

    /// The scheme and host, with the origin's port when it has one, that this vault's bearer
    /// challenge names as its `resource` and that the vault accepts as a token audience. It
    /// derives from `call.origins` rather than any fixed string, so it matches whatever loopback
    /// host the client used (`localhost`, `127.0.0.1`, or any other host the product binds).
    ///
    /// Under a wildcard origin every vault shares the parent resource that
    /// [`vault_origin::wildcard_resource`] gives, as public-cloud vaults share
    /// `https://vault.azure.net`. Any other vault under the cloud profile's suffix
    /// (`DEFAULT_SUFFIX` under the public profile) challenges for its own name without its first
    /// label the same way, so a vault at `<vault>.vault.<suffix>` challenges for `vault.<suffix>`,
    /// as a public vault at `<vault>.vault.azure.net` does for `vault.azure.net`; a vault created
    /// through the Resource Manager is one of them. That is the DNS suffix a client registers for
    /// the wildcard origin, and Azure PowerShell asks for Key Vault tokens for it. Released clients
    /// accept a challenge resource only when the vault's host ends with a dot followed by the
    /// resource's host. Python compares the two with their ports
    /// ([`_validate_challenge_resource`](https://github.com/Azure/azure-sdk-for-python/blob/3ccd4b2c0c59326bd139347a9c969b53614c2420/sdk/keyvault/azure-keyvault-secrets/azure/keyvault/secrets/_shared/challenge_auth_policy.py#L155-L167)),
    /// so the resource keeps the origin's port.
    pub(crate) fn audience(&self, call: &Call<'_>) -> String {
        if let Some(resource) = call
            .origins
            .get(Host::KeyVault)
            .and_then(vault_origin::wildcard_resource)
        {
            return resource;
        }
        let origin: azure_double_provider::http::Uri = self
            .origin(call)
            .parse()
            .expect("the vault's own configured/bound origin is a valid URI");
        let host = origin.host().unwrap_or("localhost");
        let suffix = call
            .origins
            .cloud()
            .suffix
            .as_deref()
            .unwrap_or(azure_double_provider::cloud::DEFAULT_SUFFIX);
        let under_suffix = host
            .strip_suffix(suffix)
            .and_then(|name| name.strip_suffix('.'))
            .is_some_and(|name| !name.is_empty());
        let scheme = origin.scheme_str().unwrap_or("https");
        match host.split_once('.') {
            Some((_, parent)) if under_suffix => format!(
                "{scheme}://{parent}{}",
                origin
                    .port_u16()
                    .map_or_else(String::new, |port| format!(":{port}")),
            ),
            _ => format!("{scheme}://{host}"),
        }
    }

    /// The request's JSON body, or the answer that `operation` needs one.
    fn input(&self, call: &Call<'_>, operation: &str) -> Result<Value, Response> {
        serde_json::from_slice(call.request.body()).map_err(|_error| {
            self.response(
                StatusCode::BAD_REQUEST,
                &json!({"error":{"code":"InvalidRequest","message":format!("The {operation} request body must be valid JSON.")}}),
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

    /// Checks `name` against the published secret-name pattern (`SECRET_NAME_PATTERN`), without a
    /// regex engine: every character must be an ASCII letter, digit or hyphen, and there must be
    /// at least one of them.
    fn valid_secret_name(name: &str) -> bool {
        !name.is_empty()
            && name
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    }

    /// Builds one secret's JSON representation. The id carries a version segment unless `versioned`
    /// is `false`, which only `ListSecrets` sets: the published REST spec's examples carry a bare
    /// `id` for `ListSecrets` and a versioned one everywhere else. Fields the spec's examples omit
    /// when unset (`contentType`, `nbf`, `exp`, `tags` with none set, and `value` unless `include_value`
    /// is set) are left out of the body entirely rather than sent as explicit `null`s.
    fn item(
        &self,
        call: &Call<'_>,
        configuration: &Value,
        secret: &Secret,
        version: &SecretVersion,
        include_value: bool,
        versioned: bool,
    ) -> Value {
        let id = if versioned {
            self.uri(call, &secret.name, &version.version)
        } else {
            self.unversioned_uri(call, &secret.name)
        };
        let mut attributes = serde_json::Map::new();
        attributes.insert("enabled".to_owned(), json!(version.enabled));
        attributes.insert("created".to_owned(), json!(version.created));
        attributes.insert("updated".to_owned(), json!(version.updated));
        if let Some(not_before) = version.not_before {
            attributes.insert("nbf".to_owned(), json!(not_before));
        }
        if let Some(expires) = version.expires {
            attributes.insert("exp".to_owned(), json!(expires));
        }
        attributes.insert(
            "recoveryLevel".to_owned(),
            json!(Self::recovery_level(configuration)),
        );
        attributes.insert("recoverableDays".to_owned(), json!(90));
        let mut item = serde_json::Map::new();
        item.insert("id".to_owned(), json!(id));
        item.insert("attributes".to_owned(), Value::Object(attributes));
        if let Some(content_type) = &version.content_type {
            item.insert("contentType".to_owned(), json!(content_type));
        }
        if !version.tags.is_empty() {
            item.insert("tags".to_owned(), json!(version.tags));
        }
        if include_value {
            item.insert("value".to_owned(), json!(version.value));
        }
        if secret.managed {
            item.insert("managed".to_owned(), json!(true));
            if include_value {
                let key = keys::identifier(&secret.name, Some(&version.version));
                item.insert(
                    "kid".to_owned(),
                    json!(format!("{}keys/{key}", self.origin(call))),
                );
                item.insert("isPlatformManaged".to_owned(), json!(false));
            }
        }
        Value::Object(item)
    }

    /// The name that the vault's stores hold an object by, because Key Vault compares names without
    /// regard to letter case. The object keeps the name it was created with.
    fn stored(name: &str) -> String {
        name.to_ascii_lowercase()
    }

    fn secret(&self, name: &str) -> Option<Secret> {
        self.secrets
            .get(&Self::stored(name))
            .and_then(|entry| match &*entry.value {
                SecretState::Live(secret) => Some(secret.clone()),
                SecretState::Deleted(_) => None,
                SecretState::Certificate => certificates::managed::secret(self, name, true),
            })
    }

    /// The vault's settings: its tenant, grants and purge protection. A vault created through the
    /// Resource Manager reads them from its entry in the vault registry, which publishes them in
    /// the same write as the vault's resource. The configured vault reads what the
    /// `key-vault-configure` operation stored.
    fn settings(&self) -> Option<Value> {
        match &self.home {
            Some(home) => home.settings(self),
            None => self
                .configuration
                .get("vault")
                .map(|entry| (*entry.value).clone()),
        }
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
            // Key Vault reads authority metadata with the instance's trust, which has one home:
            // `azure-double start`. A certificate here would be a second home, and ignoring it
            // would accept a setting that does nothing, so the error names the setting to use.
            if document.contains_key("authorityCertificate") {
                return Err(ManagementError::invalid_input(
                    "The vault configuration is invalid. authorityCertificate isn't a vault setting: Key Vault trusts what Azure Double trusts. Remove authorityCertificate, and start Azure Double with --trust-root <file> naming the root that the authority's certificate chains to. --trust-root needs at least one HTTPS listener, so also choose one with an origin option, such as --key-vault-origin, when every listener serves HTTP.",
                ));
            }
            let valid = document.keys().all(|key| {
                matches!(
                    key.as_str(),
                    "tenant" | "authority" | "grants" | "purgeProtection" | "vaultName"
                )
            }) && document
                .get("tenant")
                .and_then(Value::as_str)
                .is_some_and(|tenant| self.directory.tenant(tenant).is_some())
                && document
                    .get("authority")
                    .and_then(Value::as_str)
                    .is_some_and(|url| {
                        authority::local_uri(url, call.origins.get(Host::Authority))
                            .is_some_and(|uri| uri.path() == "/" && uri.query().is_none())
                    })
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
                                    ) || permission.as_str().is_some_and(|name| {
                                        keys::PERMISSIONS.contains(&name)
                                            || certificates::PERMISSIONS.contains(&name)
                                    })
                                })
                            })
                        })
                    })
                && document
                    .get("purgeProtection")
                    .is_none_or(Value::is_boolean);
            if !valid {
                return Err(ManagementError::invalid_input(
                    "The vault configuration is invalid. Supply an imported tenant, an authority origin at localhost, 127.0.0.1 or the sign-in authority Azure Double serves, and operation grants: secret permissions such as get, key permissions such as keys/get, and certificate permissions such as certificates/get.",
                ));
            }
            if !vault_origin::accepts_vault_name(
                call.origins.get(Host::KeyVault),
                document.get("vaultName"),
            ) {
                return Err(ManagementError::invalid_input(
                    "The vault name is invalid. Under a wildcard Key Vault origin, name the vault with vaultName: 3 to 24 letters, digits and hyphens that start with a letter, end with a letter or digit, and have no consecutive hyphens. Under any other origin, vaultName is optional and equals the first label of the origin's host.",
                ));
            }
            // A created vault keeps its endpoint, so the configured vault can't take its host.
            if let Some(served) = call.origins.get(Host::KeyVault).and_then(|origin| {
                vault_origin::served_host(origin, document.get("vaultName").and_then(Value::as_str))
            }) && vaults::holds_host(self, call.origins, &served)
            {
                return Err(ManagementError::invalid_input(format!(
                    "The vault name is already in use: a vault created through the Resource Manager serves {served}. Choose another vaultName, or delete that vault first."
                )));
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
        routing::routes()
    }

    /// The vault routes declare access, so Resource Manager's checks run before them. The data
    /// plane routes and the configured vault keep their own checks.
    fn access(&self, call: &Call<'_>) -> Option<Access> {
        vaults::VaultRoute::of(call).map(vaults::access)
    }

    fn handle(&self, call: &Call<'_>) -> Response {
        routing::handle(self, call)
    }
}
