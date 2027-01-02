//! Storage accounts and their keys, which Resource Manager creates and lists. An account exists
//! only after a request creates it, and creating it generates two keys from the operating system's
//! random source, as Azure does. Nothing configures an account or a key at startup, and no key is
//! built in.

use std::sync::{Arc, Weak};
use std::time::SystemTime;

use azure_double_provider::Access;
use azure_double_provider::http::{HeaderMap, Method, StatusCode};
use azure_double_provider::resources::{self, Admission, Holdings, Resources};
use azure_double_provider::{
    Ask, Call, Decision, Field, Host, Kind, Manage, ManagementError, Operation, Origins, Output,
    Plane, Principal, Record, Refusal, Reply, Response, Stage, Verdict, response, routes, secret,
};
use azure_double_state::{Precondition, Store, Version, Versioned};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Map, Value, json};

use super::sas::ServiceSas;
use super::wire::{self, Account, Query};
use super::{blob, queue};

/// The `api-version` that Azure CLI 2.94.1 and `Azure.ResourceManager.Storage` 1.9.0 send.
const API_VERSION: &str = "2026-09-01";
const TYPE: &str = "Microsoft.Storage/storageAccounts";
const KIND: &str = "StorageV2";
/// The standard SKUs, the ones that serve Queue Storage.
const SKUS: [&str; 6] = [
    "Standard_LRS",
    "Standard_GRS",
    "Standard_RAGRS",
    "Standard_ZRS",
    "Standard_GZRS",
    "Standard_RAGZRS",
];
/// The bytes in each generated key, which Azure Storage also uses: 512 bits.
const KEY_BYTES: usize = 64;

routes! {
    /// A request for storage accounts on Resource Manager.
    #[derive(Clone, Copy, Debug)]
    pub(super) enum AccountRoute<'a> on ResourceManager {
        #[route(POST, "/subscriptions/{subscriptionId}/providers/Microsoft.Storage/checkNameAvailability")]
        CheckName { subscriptionId } = "storage-account-check-name",
        #[route(PUT, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.Storage/storageAccounts/{accountName}")]
        Create { subscriptionId, resourceGroupName, accountName } = "storage-account-create",
        #[route(GET, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.Storage/storageAccounts/{accountName}")]
        Get { subscriptionId, resourceGroupName, accountName } = "storage-account-get",
        #[route(PATCH, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.Storage/storageAccounts/{accountName}")]
        Update { subscriptionId, resourceGroupName, accountName } = "storage-account-update",
        #[route(DELETE, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.Storage/storageAccounts/{accountName}")]
        Delete { subscriptionId, resourceGroupName, accountName } = "storage-account-delete",
        #[route(POST, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.Storage/storageAccounts/{accountName}/listKeys")]
        KeyList { subscriptionId, resourceGroupName, accountName } = "storage-account-key-list",
        #[route(GET, "/subscriptions/{subscriptionId}/providers/Microsoft.Storage/storageAccounts")]
        List { subscriptionId } = "storage-account-list",
        #[route(GET, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.Storage/storageAccounts")]
        ListByGroup { subscriptionId, resourceGroupName } = "storage-account-list-by-group",
    }
}

/// The checks Resource Manager runs before [`Accounts::handle`] answers `route`.
pub(super) fn access(route: AccountRoute<'_>) -> Access {
    let action = match route {
        AccountRoute::CheckName { .. } => "Microsoft.Storage/checkNameAvailability/read",
        AccountRoute::Create { .. } | AccountRoute::Update { .. } => {
            "Microsoft.Storage/storageAccounts/write"
        }
        AccountRoute::Get { .. } | AccountRoute::List { .. } | AccountRoute::ListByGroup { .. } => {
            "Microsoft.Storage/storageAccounts/read"
        }
        AccountRoute::Delete { .. } => "Microsoft.Storage/storageAccounts/delete",
        AccountRoute::KeyList { .. } => "Microsoft.Storage/storageAccounts/listKeys/action",
    };
    Access {
        action,
        api_versions: &[API_VERSION],
        unsupported_version: |_| {
            error(
                StatusCode::BAD_REQUEST,
                "UnsupportedApiVersion",
                &format!(
                    "Azure Double requires api-version={API_VERSION} exactly once for {TYPE}."
                ),
            )
        },
    }
}

#[derive(Clone)]
pub(super) struct Accounts {
    store: Arc<Store<Created>>,
    resources: Resources,
    show_secrets: bool,
}

/// One storage account: its Resource Manager ID and location, its keys, and the incarnation of the
/// resource group that admitted the write that published it.
#[derive(Clone)]
struct Created {
    id: String,
    location: String,
    document: Arc<Value>,
    incarnation: Arc<Incarnation>,
    /// The tenant of the caller that created the account, when Resource Manager knew one.
    tenant: Option<String>,
    admission: Admission,
}

/// The keys and data of one account lifetime. Requests already using a deleted account
/// can finish against this state without writing to a replacement account.
pub(super) struct Incarnation {
    account: Account,
    values: [String; 2],
    pub(super) blobs: blob::Contents,
    pub(super) queues: queue::Contents,
    pub(super) tables: super::table::Contents,
}

/// The parts of a create request that the account keeps.
struct Input {
    location: String,
    /// The tenant of the caller, when Resource Manager knew one.
    tenant: Option<String>,
    sku: &'static str,
    tags: Option<Value>,
}

struct Held(Weak<Store<Created>>);

impl Holdings for Held {
    fn under(&self, scope: &str) -> Vec<Admission> {
        self.0.upgrade().map_or_else(Vec::new, |store| {
            store
                .snapshot()
                .iter()
                .filter(|(_, entry)| resources::is_under(&entry.value.id, scope))
                .map(|(_, entry)| entry.value.admission)
                .collect()
        })
    }
}

impl Accounts {
    /// No accounts, registered with the instance's resource index, so Resource Manager sees an
    /// account in a resource group it's asked to delete.
    /// `show_secrets` turns off the redaction of secrets in a refused signature's answer.
    pub(super) fn new(resources: Resources, show_secrets: bool) -> Self {
        let store = Arc::new(Store::new());
        resources.register("storage", Arc::new(Held(Arc::downgrade(&store))));
        Self {
            store,
            resources,
            show_secrets,
        }
    }

    /// The account `name`, unless its resource group is deleted.
    fn held(&self, name: &str) -> Option<Versioned<Created>> {
        self.store.get(name).filter(|entry| {
            self.resources
                .reachable(&entry.value.id, &entry.value.admission)
        })
    }

    /// Verifies the signature and returns the same account incarnation for the data request.
    pub(super) fn authorize(
        &self,
        call: &Call<'_>,
        host: Host,
        action: &str,
        account: &str,
        query: &Query,
    ) -> Result<Arc<Incarnation>, Response> {
        let entry = self.held(account);
        let result = entry
            .as_ref()
            .filter(|entry| {
                entry
                    .value
                    .incarnation
                    .account
                    .verifies(call.request, host, account, query)
            })
            .map(|entry| Arc::clone(&entry.value.incarnation))
            .ok_or_else(|| {
                if call.request.headers().contains_key("authorization") {
                    // Without the account, no signature was compared.
                    let compared = entry.as_ref().and_then(|_| {
                        wire::compared(call.request, host, account, query, self.show_secrets)
                    });
                    self.refused_signature(host, call.request.headers(), compared)
                } else {
                    let tenant = entry
                        .as_ref()
                        .and_then(|entry| entry.value.tenant.as_deref());
                    unsigned(call, host, tenant)
                }
            })
            .map_err(|response| (Stage::Authentication, response));
        decide(call, host, action, account, result)
    }

    /// Verifies the shared access signature `sas` of a Blob Storage request for `blob` of
    /// `container` at `now`, and that it permits `action`. Returns what
    /// [`authorize`](Self::authorize) does.
    pub(super) fn authorize_signed(
        &self,
        call: &Call<'_>,
        action: &str,
        [account, container, blob]: [&str; 3],
        sas: &ServiceSas<'_>,
        now: SystemTime,
    ) -> Result<Arc<Incarnation>, Response> {
        let refused = |detail| (Stage::Authentication, unauthenticated(detail));
        let result = self
            .held(account)
            // Without the account, no signature was compared.
            .ok_or_else(|| refused(None))
            .and_then(|entry| {
                let incarnation = Arc::clone(&entry.value.incarnation);
                sas.verify(&incarnation.account, container, blob, now)
                    .map_err(|detail| refused(Some(detail)))?;
                sas.permit(action)
                    .map_err(|response| (Stage::Authorization, response))?;
                Ok(incarnation)
            });
        decide(call, Host::Blob, action, account, result)
    }

    /// Refuses a request whose `Authorization` header doesn't verify, with the message Azure
    /// sends. A Shared Key signature for an account that doesn't exist is refused for the
    /// account. `compared` is what [`wire::compared`] says of the comparison, if the listener made
    /// one. The answer then has both texts, as the recorded answers in `tests/acceptance/storage`
    /// show. Table Storage gives no detail, because no recording holds its answer.
    fn refused_signature(
        &self,
        host: Host,
        headers: &HeaderMap,
        compared: Option<String>,
    ) -> Response {
        if host == super::table::HOST {
            return super::table::error(
                StatusCode::FORBIDDEN,
                "AuthenticationFailed",
                "Server failed to authenticate the request. Make sure the Authorization header is formed correctly.",
            );
        }
        let claimed = wire::header(headers, "authorization")
            .strip_prefix("SharedKey ")
            .and_then(|value| value.split_once(':'))
            .map(|(name, _)| name);
        let detail = match claimed {
            Some(name) if self.held(name).is_none() => Some(format!(
                "Cannot find the claimed account when trying to GetProperties for the account {name}."
            )),
            _ => compared,
        };
        unauthenticated(detail)
    }

    /// Answers a request that passed the checks [`access`] declares.
    pub(super) fn handle(&self, call: &Call<'_>, route: AccountRoute<'_>) -> Response {
        let path = call.request.uri().path();
        match route {
            AccountRoute::CheckName { .. } => self.check_name(call.request.body()),
            AccountRoute::Create {
                accountName: name, ..
            } => {
                let tenant = call
                    .admitted
                    .as_ref()
                    .and_then(|caller| caller.tenant_id.clone());
                self.create(path, name, call.request.body(), call.origins, tenant)
            }
            AccountRoute::Update {
                accountName: name, ..
            } => self.update(path, name, call.request.body(), wire::query(call.request)),
            AccountRoute::Get {
                accountName: name, ..
            } => self.read(path, name, wire::query(call.request)),
            AccountRoute::Delete {
                accountName: name, ..
            } => self.delete(path, name),
            AccountRoute::List { .. } | AccountRoute::ListByGroup { .. } => {
                self.list(path.rsplitn(4, '/').nth(3).expect(
                    "a collection route ends in /providers/Microsoft.Storage/storageAccounts",
                ))
            }
            AccountRoute::KeyList {
                accountName: name, ..
            } => self.keys(path.rsplit_once('/').map_or(path, |(id, _)| id), name),
        }
    }

    fn check_name(&self, body: &[u8]) -> Response {
        let body: Value = serde_json::from_slice(body).unwrap_or_default();
        let (Some(name), Some(kind)) = (body["name"].as_str(), body["type"].as_str()) else {
            return invalid_content("Send a JSON object with the strings name and type.");
        };
        if !kind.eq_ignore_ascii_case(TYPE) {
            return invalid_content(&format!("The type must be {TYPE}."));
        }
        let unavailable = |reason: &str, message: String| {
            response::json(
                StatusCode::OK,
                &json!({"nameAvailable": false, "reason": reason, "message": message}),
            )
        };
        if !valid_name(name) {
            unavailable("AccountNameInvalid", invalid_name(name))
        } else if self.store.get(name).is_some() {
            unavailable("AlreadyExists", taken(name))
        } else {
            response::json(StatusCode::OK, &json!({"nameAvailable": true}))
        }
    }

    /// Creates the account `name` at resource ID `id`, or updates its SKU and tags and keeps its
    /// keys and queues. An account name names one account across every subscription.
    fn create(
        &self,
        id: &str,
        name: &str,
        body: &[u8],
        origins: &Origins,
        tenant: Option<String>,
    ) -> Response {
        if !valid_name(name) {
            return error(
                StatusCode::BAD_REQUEST,
                "AccountNameInvalid",
                &invalid_name(name),
            );
        }
        let input = match input(body) {
            Ok(input) => Input { tenant, ..input },
            Err(refused) => return refused,
        };
        let incarnation = match generate(name) {
            Ok(generated) => Arc::new(generated),
            Err(refused) => return refused,
        };
        let published = self.commit(id, name, |admission| {
            loop {
                if let Some(written) =
                    self.attempt(id, name, &input, origins, &incarnation, admission)
                {
                    return written;
                }
            }
        });
        match published {
            Ok((Ok(resource), _)) => response::json(StatusCode::OK, &resource),
            Ok((Err((status, code, message)), _)) => error(status, code, &message),
            Err(refused) => refused,
        }
    }

    fn commit<T: Clone>(
        &self,
        id: &str,
        name: &str,
        publish: impl FnOnce(Admission) -> Publication<T>,
    ) -> Result<(T, Option<Version>), Response> {
        self.resources.commit(
            id,
            publish,
            |(answer, version)| {
                (
                    answer.clone(),
                    version.and_then(|version| self.seal(name, version)),
                )
            },
            |(_, version)| {
                if let Some(version) = version {
                    let _ = self.store.delete(name, Precondition::Matches(*version));
                }
            },
        )
    }

    /// Writes the account over the entry it reads under `name`, and returns what [`Resources::commit`]
    /// publishes, or `None` when another write changed the entry first and the caller retries.
    fn attempt(
        &self,
        id: &str,
        name: &str,
        input: &Input,
        origins: &Origins,
        incarnation: &Arc<Incarnation>,
        admission: Admission,
    ) -> Option<Publication<Written>> {
        let current = self.store.get(name);
        let refused =
            |status, code, message| Some(((Err((status, code, message)), None), admission));
        if let Some(entry) = &current {
            if !entry.value.id.eq_ignore_ascii_case(id) {
                return refused(
                    StatusCode::CONFLICT,
                    "StorageAccountAlreadyTaken",
                    taken(name),
                );
            }
            if admission.predates(&entry.value.admission) {
                return refused(
                    StatusCode::NOT_FOUND,
                    "ResourceGroupNotFound",
                    "The resource group could not be found.".to_owned(),
                );
            }
            if !entry.value.location.eq_ignore_ascii_case(&input.location) {
                return refused(
                    StatusCode::CONFLICT,
                    "InvalidResourceLocation",
                    format!(
                        "Storage account '{name}' is in {}, and an account can't move.",
                        entry.value.location
                    ),
                );
            }
        }
        let document = Arc::new(document(id, name, input, origins));
        let stored = admission.replacing(current.as_ref().map(|entry| &entry.value.admission));
        let precondition = current.as_ref().map_or(Precondition::Absent, |entry| {
            Precondition::Matches(entry.version)
        });
        let account = Created {
            id: id.to_owned(),
            location: input.location.clone(),
            document: Arc::clone(&document),
            tenant: current
                .as_ref()
                .and_then(|entry| entry.value.tenant.clone())
                .or_else(|| input.tenant.clone()),
            incarnation: current.map_or_else(
                || Arc::clone(incarnation),
                |entry| Arc::clone(&entry.value.incarnation),
            ),
            admission: stored,
        };
        let version = self.store.put(name, account, precondition).ok()?;
        Some(((Ok(document), Some(version)), stored))
    }

    /// Marks the account `name` confirmed if it is still the one written at `version`, and returns
    /// the version of the mark.
    fn seal(&self, name: &str, version: Version) -> Option<Version> {
        let current = self
            .store
            .get(name)
            .filter(|entry| entry.version == version)?;
        let mut sealed = Created::clone(&current.value);
        sealed.admission.confirmed = true;
        self.store
            .put(name, sealed, Precondition::Matches(version))
            .ok()
    }

    fn find(&self, id: &str, name: &str) -> Option<Versioned<Created>> {
        self.store.get(name).filter(|entry| {
            entry.value.id.eq_ignore_ascii_case(id)
                && self.resources.reachable(id, &entry.value.admission)
        })
    }

    fn read(&self, id: &str, name: &str, query: Option<Query>) -> Response {
        let Some(query) = query else {
            return invalid_content("Send query parameters exactly once as name=value pairs.");
        };
        if let Some(parameter) = query.keys().find(|name| name.as_str() != "api-version") {
            return error(
                StatusCode::NOT_IMPLEMENTED,
                "NotImplemented",
                &format!(
                    "Azure Double doesn't implement StorageAccounts_GetProperties with {parameter}."
                ),
            );
        }
        self.find(id, name).map_or_else(
            || missing(name),
            |entry| response::json(StatusCode::OK, &entry.value.document),
        )
    }

    fn update(&self, id: &str, name: &str, body: &[u8], query: Option<Query>) -> Response {
        let Some(query) = query else {
            return invalid_content("Send query parameters exactly once as name=value pairs.");
        };
        if let Some(parameter) = query.keys().find(|name| name.as_str() != "api-version") {
            return unsupported_update(parameter);
        }
        let patch = match AccountPatch::parse(body) {
            Ok(patch) => patch,
            Err(refused) => return refused,
        };
        let published = self.commit(id, name, |admission| {
            while let Some(entry) = self.find(id, name) {
                if admission.predates(&entry.value.admission) {
                    break;
                }
                let document = match patch.apply(&entry.value.document) {
                    Ok(document) => document,
                    Err(refused) => return ((Err(refused), None), entry.value.admission),
                };
                if document == *entry.value.document {
                    return (
                        (Ok(Arc::clone(&entry.value.document)), None),
                        entry.value.admission,
                    );
                }
                let mut updated = Created::clone(&entry.value);
                let stored = admission.replacing(Some(&entry.value.admission));
                updated.admission = stored;
                let document = Arc::new(document);
                updated.document = Arc::clone(&document);
                if let Ok(version) =
                    self.store
                        .put(name, updated, Precondition::Matches(entry.version))
                {
                    return ((Ok(document), Some(version)), stored);
                }
            }
            ((Err(missing(name)), None), admission)
        });
        match published {
            Ok((Ok(document), _)) => response::json(StatusCode::OK, &document),
            Ok((Err(refused), _)) | Err(refused) => refused,
        }
    }

    /// Data store versions start over when a name is reused. Check the account version before
    /// handing a management operation the stores for that account lifetime.
    pub(super) fn data(&self, call: &Manage<'_>) -> Result<Arc<Incarnation>, ManagementError> {
        let name = call.text(NAME.name).unwrap_or_default();
        let version = call.text(ACCOUNT_VERSION.name).unwrap_or_default();
        let account = self.held(name).ok_or_else(|| {
            ManagementError::not_found("Storage account not found. Refresh the account list.")
        })?;
        if version != account.version.get().to_string() {
            return Err(ManagementError::new(
                StatusCode::PRECONDITION_FAILED,
                "AccountChanged",
                "The storage account changed. Reopen it to read the current version.",
            ));
        }
        Ok(Arc::clone(&account.value.incarnation))
    }

    pub(super) fn manage(&self, call: &Manage<'_>) -> Result<Reply, ManagementError> {
        if call.operation == LIST {
            let snapshot = self.store.snapshot();
            let records = snapshot
                .iter()
                .map(|(_, entry)| entry)
                .filter(|entry| {
                    self.resources
                        .reachable(&entry.value.id, &entry.value.admission)
                })
                .map(|entry| record(&entry.value.document, entry.version))
                .collect();
            return Ok(Reply::List(records));
        }
        if !matches!(call.operation, DELETE | SET_TAGS | SET_REPLICATION) {
            return Err(ManagementError::invalid_input(
                "Use storage account list, delete, set-tags or set-replication.",
            ));
        }
        let name = call.text("name").unwrap_or_default();
        if !valid_name(name) {
            return Err(ManagementError::invalid_input(invalid_name(name)));
        }
        let target = format!("Storage account '{name}'");
        let current = self.held(name).ok_or_else(|| {
            ManagementError::not_found(format!(
                "{target} doesn't exist. Run 'azure-double storage account list' to see the accounts."
            ))
        })?;
        let Some(version) = call.if_match else {
            return Err(ManagementError::stale(
                &target,
                None,
                Some(current.version.get()),
            ));
        };
        if matches!(call.operation, SET_TAGS | SET_REPLICATION) {
            if version != current.version.get() || !current.value.admission.confirmed {
                return Err(ManagementError::stale(
                    &target,
                    call.if_match,
                    Some(current.version.get()),
                ));
            }
            // Only change a confirmed entry, retaining the admission that owns its data.
            let mut updated = Created::clone(&current.value);
            if call.operation == SET_TAGS {
                let Some(tags) = call.input.get("tags").cloned().and_then(update_tags) else {
                    return Err(ManagementError::invalid_input(
                        "Send up to 15 tags with names up to 128 characters and text values up to 256 characters.",
                    ));
                };
                Arc::make_mut(&mut updated.document)["tags"] = Value::Object(tags);
            } else {
                let patch = AccountPatch {
                    sku: call.text("sku").map(str::to_owned),
                    tags: None,
                    properties: None,
                };
                let Ok(document) = patch.apply(&current.value.document) else {
                    return Err(ManagementError::invalid_input(
                        "Only transitions between Standard_LRS and Standard_GRS are available.",
                    ));
                };
                updated.document = Arc::new(document);
            }
            let document = Arc::clone(&updated.document);
            let saved = self
                .store
                .put(name, updated, Precondition::Matches(current.version))
                .map_err(|failed| {
                    ManagementError::stale(&target, call.if_match, failed.current.map(Version::get))
                })?;
            return Ok(Reply::Item(record(&document, saved)));
        }
        self.store
            .delete(name, Precondition::Matches(Version::new(version)))
            .map_err(|failed| {
                ManagementError::stale(&target, call.if_match, failed.current.map(Version::get))
            })?;
        Ok(Reply::Nothing)
    }

    fn list(&self, scope: &str) -> Response {
        let snapshot = self.store.snapshot();
        let accounts: Vec<&Value> = snapshot
            .iter()
            .map(|(_, entry)| &entry.value)
            .filter(|account| {
                resources::is_under(&account.id, scope)
                    && self.resources.reachable(&account.id, &account.admission)
            })
            .map(|account| account.document.as_ref())
            .collect();
        response::json(StatusCode::OK, &json!({"value": accounts}))
    }

    fn delete(&self, id: &str, name: &str) -> Response {
        while let Some(entry) = self.find(id, name) {
            if self
                .store
                .delete(name, Precondition::Matches(entry.version))
                .is_ok()
            {
                return wire::empty(StatusCode::OK);
            }
        }
        wire::empty(StatusCode::NO_CONTENT)
    }

    fn keys(&self, id: &str, name: &str) -> Response {
        let Some(entry) = self.find(id, name) else {
            return missing(name);
        };
        let keys: Vec<_> = ["key1", "key2"]
            .into_iter()
            .zip(&entry.value.incarnation.values)
            .map(|(key_name, value)| {
                json!({"keyName": key_name, "value": value, "permissions": "FULL"})
            })
            .collect();
        response::json(StatusCode::OK, &json!({ "keys": keys }))
    }
}

/// Asks the gate about a data request by `account`, and returns `result` unless the gate refuses
/// the request. An error in `result` has the check that failed.
fn decide(
    call: &Call<'_>,
    host: Host,
    action: &str,
    account: &str,
    result: Result<Arc<Incarnation>, (Stage, Response)>,
) -> Result<Arc<Incarnation>, Response> {
    let verdict = match &result {
        Ok(_) => Verdict::Accepted(Principal::verified(account.to_owned(), None)),
        Err((stage, response)) => Verdict::Refused(Refusal {
            response: response.clone(),
            stage: *stage,
            accept_all: None,
        }),
    };
    match call.gate.decide(Ask {
        plane: Plane::Data,
        host,
        request: call.request,
        action,
        scope: call.request.uri().path(),
        verdict,
    }) {
        Decision::Deny { response, .. } => Err(response),
        Decision::Allow { .. } => result.map_err(|(_, response)| response),
    }
}

/// The answer to a Blob or Queue Storage request whose signature doesn't verify, with the
/// `AuthenticationErrorDetail` that says why.
fn unauthenticated(detail: Option<String>) -> Response {
    let mut response = wire::error(
        StatusCode::FORBIDDEN,
        "AuthenticationFailed",
        "Server failed to authenticate the request. Make sure the value of Authorization header is formed correctly including the signature.",
    );
    if let Some(failure) = response.extensions_mut().get_mut::<wire::Failure>() {
        failure.detail = detail;
    }
    response
}

/// Refuses a request without an `Authorization` header as Azure does, with where a caller
/// signs in to the account's tenant. Azure Double doesn't accept that sign-in for Storage, and
/// knows the tenant of an account whose creator signed in. For any other account it sends no
/// `WWW-Authenticate` header, and its message says to use Shared Key instead. Table Storage
/// always answers so, because no recording holds its answer.
fn unsigned(call: &Call<'_>, host: Host, tenant: Option<&str>) -> Response {
    const SHARED_KEY: &str = "Server failed to authenticate the request. Sign it with Shared Key.";
    if host == super::table::HOST {
        return super::table::error(
            StatusCode::UNAUTHORIZED,
            "NoAuthenticationInformation",
            SHARED_KEY,
        );
    }
    let refused = |message| {
        wire::error(
            StatusCode::UNAUTHORIZED,
            "NoAuthenticationInformation",
            message,
        )
    };
    let (Some(tenant), Some(authority)) = (tenant, call.origins.get(Host::Authority)) else {
        return refused(SHARED_KEY);
    };
    let mut response = refused(
        "Server failed to authenticate the request. Please refer to the information in the www-authenticate header.",
    );
    wire::set_header(
        &mut response,
        "www-authenticate",
        &format!(
            "Bearer authorization_uri={}/{tenant}/oauth2/authorize resource_id={}",
            authority.trim_end_matches('/'),
            call.origins.cloud().storage_audience
        ),
    );
    response
}

/// The answer to one create: the account's document, or an error's status, code and message.
type Written = Result<Arc<Value>, (StatusCode, &'static str, String)>;

type Publication<T> = ((T, Option<Version>), Admission);

struct AccountPatch {
    sku: Option<String>,
    tags: Option<Value>,
    properties: Option<Value>,
}

impl AccountPatch {
    fn parse(body: &[u8]) -> Result<Self, Response> {
        let Ok(Value::Object(mut body)) = serde_json::from_slice(body) else {
            return Err(invalid_content("The update body must be a JSON object."));
        };
        let sku = match body.remove("sku") {
            None => None,
            Some(Value::Object(mut sku)) if sku.len() == 1 => match sku.remove("name") {
                Some(Value::String(name)) => Some(name),
                _ => return Err(unsupported_update("a SKU without a name")),
            },
            Some(_) => return Err(unsupported_update("this SKU object")),
        };
        let tags = match body.remove("tags") {
            None => None,
            Some(value) => {
                let Some(tags) = update_tags(value) else {
                    return Err(unsupported_update("tags outside the supported map limits"));
                };
                Some(Value::Object(tags))
            }
        };
        let properties = body.remove("properties");
        if let Some(name) = body.keys().next() {
            return Err(unsupported_update(&format!("the property {name}")));
        }
        Ok(Self {
            sku,
            tags,
            properties,
        })
    }

    fn apply(&self, current: &Value) -> Result<Value, Response> {
        if let Some(properties) = &self.properties {
            match properties {
                Value::Object(properties)
                    if properties.iter().all(|(name, value)| {
                        name == "encryption" && current["properties"].get(name) == Some(value)
                    }) => {}
                _ => return Err(unsupported_update("changes to account properties")),
            }
        }
        let mut document = current.clone();
        if let Some(sku) = &self.sku {
            let old = current["sku"]["name"]
                .as_str()
                .expect("an account has a SKU");
            if old != sku
                && !matches!(
                    (old, sku.as_str()),
                    ("Standard_LRS", "Standard_GRS") | ("Standard_GRS", "Standard_LRS")
                )
            {
                return Err(unsupported_update(&format!(
                    "a transition from {old} to {sku}"
                )));
            }
            document["sku"]["name"] = Value::String(sku.clone());
        }
        if let Some(tags) = &self.tags {
            document["tags"] = tags.clone();
        }
        Ok(document)
    }
}

/// Reads a create request. A property that would change how the account behaves, which the account
/// can't honor, gets `501` and names it.
fn input(body: &[u8]) -> Result<Input, Response> {
    let Ok(Value::Object(mut body)) = serde_json::from_slice(body) else {
        return Err(invalid_content(
            "The request body must be a JSON storage account.",
        ));
    };
    if let Some(name) = body
        .keys()
        .find(|name| !["sku", "kind", "location", "tags", "properties"].contains(&name.as_str()))
    {
        return Err(unsupported(&format!("the property {name}")));
    }
    let location = body.get("location").and_then(Value::as_str);
    let kind = body.get("kind").and_then(Value::as_str);
    let sku = body.get("sku").and_then(|sku| sku["name"].as_str());
    let (Some(location), Some(kind), Some(sku)) = (location, kind, sku) else {
        return Err(invalid_content(
            "A storage account needs the strings location, kind and sku.name.",
        ));
    };
    if location.is_empty() {
        return Err(invalid_content("The location is empty."));
    }
    if kind != KIND {
        return Err(unsupported(&format!("the kind {kind}; use {KIND}")));
    }
    let Some(sku) = SKUS.into_iter().find(|served| *served == sku) else {
        return Err(unsupported(&format!(
            "the SKU {sku}; use one of {}",
            SKUS.join(", ")
        )));
    };
    // Azure CLI 2.94.1 names the platform's own encryption keys on every create, which is what an
    // account without the property has.
    let platform_encryption = json!({"keySource": "Microsoft.Storage", "services": {"blob": {}}});
    match body.get("properties") {
        None => {}
        Some(Value::Object(properties)) => {
            if let Some((name, _)) = properties
                .iter()
                .find(|(name, value)| *name != "encryption" || **value != platform_encryption)
            {
                return Err(unsupported(&format!("the property properties.{name}")));
            }
        }
        Some(_) => return Err(invalid_content("The properties must be an object.")),
    }
    Ok(Input {
        location: location.to_owned(),
        tenant: None,
        sku,
        tags: tags(body.remove("tags"))?,
    })
}

/// The request's tags: an object with a string for each name. `null` means no tags.
fn tags(value: Option<Value>) -> Result<Option<Value>, Response> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(value) => string_tags(value)
            .map(|tags| Some(Value::Object(tags)))
            .ok_or_else(|| invalid_content("The tags must be an object of string values.")),
    }
}

fn update_tags(value: Value) -> Option<Map<String, Value>> {
    string_tags(value).filter(|tags| {
        tags.len() <= 15
            && tags.iter().all(|(name, value)| {
                name.chars().count() <= 128
                    && value
                        .as_str()
                        .is_some_and(|text| text.chars().count() <= 256)
            })
    })
}

fn string_tags(value: Value) -> Option<Map<String, Value>> {
    match value {
        Value::Object(tags) if tags.values().all(Value::is_string) => Some(tags),
        _ => None,
    }
}

fn document(id: &str, name: &str, input: &Input, origins: &Origins) -> Value {
    let mut endpoints = Map::new();
    if let Some(origin) = origins.get(Host::Queue) {
        endpoints.insert("queue".to_owned(), Value::from(format!("{origin}{name}/")));
    }
    if let Some(origin) = origins.get(super::table::HOST) {
        endpoints.insert("table".to_owned(), Value::from(format!("{origin}{name}/")));
    }
    let mut resource = json!({
        "id": id,
        "name": name,
        "type": TYPE,
        "location": input.location,
        "kind": KIND,
        "sku": {"name": input.sku, "tier": "Standard"},
        "properties": {
            "encryption": {"keySource": "Microsoft.Storage"},
            "provisioningState": "Succeeded",
            "primaryLocation": input.location,
            "primaryEndpoints": endpoints,
        },
    });
    if let Some(tags) = &input.tags {
        resource["tags"] = tags.clone();
    }
    resource
}

const LIST: &str = "storage-account-list";
const DELETE: &str = "storage-account-delete";
const SET_TAGS: &str = "storage-account-set-tags";
const SET_REPLICATION: &str = "storage-account-set-replication";
pub(super) const ACCOUNT_VERSION: Field = Field {
    name: "accountVersion",
    kind: Kind::Text,
    required: true,
    summary: "The number inside the account's etag from storage account list.",
};
pub(super) const NAME: Field = Field {
    name: "name",
    kind: Kind::Text,
    required: true,
    summary: "The storage account name, from 3 to 24 lowercase letters and digits.",
};
const ACCOUNT: &[Field] = &[Field {
    name: "account",
    kind: Kind::Document,
    required: true,
    summary: "The Resource Manager account, including its tags but not its keys.",
}];

fn record(document: &Value, version: Version) -> Record {
    Record {
        fields: Map::from_iter([("account".to_owned(), document.clone())]),
        version: Some(version.get()),
    }
}

pub(super) fn management() -> Vec<Operation> {
    vec![
        Operation {
            id: LIST,
            summary: "List storage accounts across local subscriptions.",
            noun: "storage account",
            verb: "list",
            method: Method::GET,
            path: "/storage/accounts",
            input: &[],
            output: Output::List(ACCOUNT),
        },
        Operation {
            id: DELETE,
            summary: "Delete a storage account and its data at the version you read.",
            noun: "storage account",
            verb: "delete",
            method: Method::DELETE,
            path: "/storage/accounts/{name}",
            input: &[NAME],
            output: Output::Nothing,
        },
        Operation {
            id: SET_TAGS,
            summary: "Replace the tags on a storage account at the version you read.",
            noun: "storage account",
            verb: "set-tags",
            method: Method::PUT,
            path: "/storage/accounts/{name}/tags",
            input: &[
                NAME,
                Field {
                    name: "tags",
                    kind: Kind::Document,
                    required: true,
                    summary: "Up to 15 names and text values, or an empty object to clear the tags.",
                },
            ],
            output: Output::Item(ACCOUNT),
        },
        Operation {
            id: SET_REPLICATION,
            summary: "Change the replication setting reported by a storage account.",
            noun: "storage account",
            verb: "set-replication",
            method: Method::PUT,
            path: "/storage/accounts/{name}/replication",
            input: &[
                NAME,
                Field {
                    name: "sku",
                    kind: Kind::Text,
                    required: true,
                    summary: "Change Standard_LRS to Standard_GRS or the reverse. No data is replicated.",
                },
            ],
            output: Output::Item(ACCOUNT),
        },
    ]
}

fn valid_name(name: &str) -> bool {
    (3..=24).contains(&name.len())
        && name
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
}

fn invalid_name(name: &str) -> String {
    format!(
        "'{name}' isn't a storage account name. Use 3 to 24 lowercase letters and digits, such as contosoqueues."
    )
}

fn taken(name: &str) -> String {
    format!("The storage account named '{name}' is already taken.")
}

/// Generates the two keys of the account `name`.
fn generate(name: &str) -> Result<Incarnation, Response> {
    let mut keys = [[0; KEY_BYTES]; 2];
    for key in &mut keys {
        *key = secret::bytes().map_err(|failure| {
            error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "InternalError",
                &format!("The operating system's random source failed: {failure}."),
            )
        })?;
    }
    Ok(Incarnation {
        account: Account::new(name, [&keys[0], &keys[1]]),
        values: keys.map(|key| STANDARD.encode(key)),
        blobs: blob::Contents::new(),
        queues: queue::Contents::new(),
        tables: super::table::Contents::new(),
    })
}

fn missing(name: &str) -> Response {
    error(
        StatusCode::NOT_FOUND,
        "ResourceNotFound",
        &format!("The Resource '{TYPE}/{name}' was not found."),
    )
}

fn invalid_content(message: &str) -> Response {
    error(StatusCode::BAD_REQUEST, "InvalidRequestContent", message)
}

fn unsupported(case: &str) -> Response {
    error(
        StatusCode::NOT_IMPLEMENTED,
        "NotImplemented",
        &format!("Azure Double doesn't implement StorageAccounts_Create with {case}."),
    )
}

fn unsupported_update(case: &str) -> Response {
    error(
        StatusCode::NOT_IMPLEMENTED,
        "NotImplemented",
        &format!("Azure Double doesn't implement StorageAccounts_Update with {case}."),
    )
}

fn error(status: StatusCode, code: &str, message: &str) -> Response {
    response::json(
        status,
        &json!({"error": {"code": code, "message": message}}),
    )
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use azure_double_provider::http::HeaderValue;
    use azure_double_provider::resources::Scopes;

    use super::*;

    #[derive(Default)]
    struct Group {
        confirmations: AtomicUsize,
    }

    impl Scopes for Group {
        fn refuse_write(&self, _: &str, _: &Resources) -> Option<Response> {
            None
        }

        fn enter(&self, _: &str, _: &Resources) -> Result<Option<u64>, Response> {
            Ok(Some(1))
        }

        fn confirm(&self, _: &str, admission: &Admission, _: &Resources) -> Result<(), Response> {
            let confirmation = self.confirmations.fetch_add(1, Ordering::Relaxed);
            if confirmation >= 2 {
                assert!(admission.confirmed);
                assert_eq!(admission.write, 1);
            }
            if confirmation == 3 {
                return Err(error(
                    StatusCode::NOT_FOUND,
                    "ResourceGroupNotFound",
                    "The resource group could not be found.",
                ));
            }
            Ok(())
        }
    }

    #[test]
    fn patch_retracts_its_version_when_the_group_refuses_confirmation() {
        let resources = Resources::default();
        resources.govern("arm", Arc::new(Group::default()));
        let accounts = Accounts::new(resources, false);
        let name = "contosoqueues";
        let id = "/subscriptions/s/resourceGroups/g/providers/Microsoft.Storage/storageAccounts/contosoqueues";
        let created = accounts.create(
            id,
            name,
            br#"{"location":"eastus","kind":"StorageV2","sku":{"name":"Standard_LRS"}}"#,
            &Origins::default(),
            None,
        );
        assert_eq!(created.status(), StatusCode::OK);

        let patched = accounts.update(id, name, br#"{"tags":{"team":"ops"}}"#, Some(Query::new()));
        assert_eq!(patched.status(), StatusCode::NOT_FOUND);
        assert!(accounts.store.get(name).is_none());
    }

    #[test]
    fn an_account_keeps_the_tenant_of_its_creator() {
        let accounts = Accounts::new(Resources::default(), false);
        let name = "contosoqueues";
        let id = "/subscriptions/s/resourceGroups/g/providers/Microsoft.Storage/storageAccounts/contosoqueues";
        let put = |tenant: Option<&str>| {
            let body = br#"{"location":"eastus","kind":"StorageV2","sku":{"name":"Standard_LRS"}}"#;
            let tenant = tenant.map(str::to_owned);
            accounts.create(id, name, body, &Origins::default(), tenant)
        };
        let tenant = || {
            let entry = accounts.store.get(name).expect("an account");
            entry.value.tenant.clone()
        };
        for caller in [Some("creator"), Some("another"), None] {
            assert_eq!(put(caller).status(), StatusCode::OK);
            assert_eq!(tenant().as_deref(), Some("creator"), "{caller:?}");
        }
        let patched = accounts.update(id, name, br#"{"tags":{"team":"ops"}}"#, Some(Query::new()));
        assert_eq!(patched.status(), StatusCode::OK);
        assert_eq!(tenant().as_deref(), Some("creator"));
    }

    /// A group whose delete finished after it admitted an account.
    struct Gone;

    impl Scopes for Gone {
        fn refuse_write(&self, _: &str, _: &Resources) -> Option<Response> {
            None
        }

        fn reachable(&self, _: &str, _: &Admission, _: &Resources) -> bool {
            false
        }
    }

    #[test]
    fn an_account_of_a_deleted_group_is_refused_as_unknown() {
        let name = "contosoqueues";
        let id = "/subscriptions/s/resourceGroups/g/providers/Microsoft.Storage/storageAccounts/contosoqueues";
        let mut headers = HeaderMap::new();
        headers.insert(
            "authorization",
            HeaderValue::from_static("SharedKey contosoqueues:c2lnbmF0dXJl"),
        );
        for gone in [false, true] {
            let resources = Resources::default();
            if gone {
                resources.govern("arm", Arc::new(Gone));
            }
            let accounts = Accounts::new(resources, false);
            let body = br#"{"location":"eastus","kind":"StorageV2","sku":{"name":"Standard_LRS"}}"#;
            accounts.create(id, name, body, &Origins::default(), None);
            assert!(accounts.store.get(name).is_some());
            assert_eq!(accounts.held(name).is_none(), gone);
            let refused = accounts.refused_signature(Host::Queue, &headers, None);
            let failure = refused.extensions().get::<wire::Failure>();
            let detail = failure.expect("a failure").detail.as_deref();
            let unknown = detail.is_some_and(|text| text.starts_with("Cannot find the claimed"));
            assert_eq!(unknown, gone, "{detail:?}");
        }
    }
}
