//! The Resource Manager operations on user-assigned identities, as the pinned specification
//! `Microsoft.ManagedIdentity/ManagedIdentity/stable/2024-11-30` defines them. An identity's
//! principal ID and client ID are generated when it's created and last until it's deleted.
//!
//! The answers also carry `tags`, `isolationScope` and, at 2025-05-31-preview,
//! `assignmentRestrictions`, as
//! [this recording of Azure CLI](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/identity/tests/latest/recordings/test_identity_management.yaml#L127-L149)
//! shows them.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Weak};

use azure_double_ambient::Randomness;
use azure_double_provider::http::{Method, StatusCode};
use azure_double_provider::namespaces::{
    Neutral, invalid_content, is_properties, not_found, not_implemented, unserved,
};
use azure_double_provider::resources::{self, Admission, Holdings, Resources, decode};
use azure_double_provider::response::{error, json as answer};
use azure_double_provider::serde_json::{self, Value, json};
use azure_double_provider::{Access, Call, Host, Response, api_versions, routes};
use azure_double_state::{Precondition, Store, Version};

mod federated;

use federated::Credential;
pub(crate) use federated::{CredentialRoute, access as credential_access};

/// The pinned stable version, and the one that `az identity` sends.
const API_VERSIONS: [&str; 2] = ["2024-11-30", PREVIEW];
const PREVIEW: &str = "2025-05-31-preview";
const TYPE: &str = "Microsoft.ManagedIdentity/userAssignedIdentities";
/// The most identities one page of a list holds. Azure Double's own size: no published source
/// gives Azure's.
const PAGE: usize = 100;

routes! {
    /// Resource Manager requests for user-assigned identities.
    #[derive(Clone, Copy, Debug)]
    pub(crate) enum IdentityRoute<'a> on ResourceManager {
        #[route(PUT, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.ManagedIdentity/userAssignedIdentities/{resourceName}", operation = "UserAssignedIdentities_CreateOrUpdate")]
        Put { subscriptionId, resourceGroupName, resourceName } = "managed-identity-put",
        #[route(GET, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.ManagedIdentity/userAssignedIdentities/{resourceName}", operation = "UserAssignedIdentities_Get")]
        Get { subscriptionId, resourceGroupName, resourceName } = "managed-identity-get",
        #[route(PATCH, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.ManagedIdentity/userAssignedIdentities/{resourceName}", operation = "UserAssignedIdentities_Update")]
        Patch { subscriptionId, resourceGroupName, resourceName } = "managed-identity-patch",
        #[route(DELETE, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.ManagedIdentity/userAssignedIdentities/{resourceName}", operation = "UserAssignedIdentities_Delete")]
        Delete { subscriptionId, resourceGroupName, resourceName } = "managed-identity-delete",
        #[route(GET, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.ManagedIdentity/userAssignedIdentities", operation = "UserAssignedIdentities_ListByResourceGroup")]
        ListByGroup { subscriptionId, resourceGroupName } = "managed-identity-list-group",
        #[route(GET, "/subscriptions/{subscriptionId}/providers/Microsoft.ManagedIdentity/userAssignedIdentities", operation = "UserAssignedIdentities_ListBySubscription")]
        ListBySubscription { subscriptionId } = "managed-identity-list-subscription",
    }
}

/// The checks Resource Manager runs before [`Identities::handle`] answers `route`.
pub(crate) fn access(route: IdentityRoute<'_>) -> Access {
    let action = match route {
        IdentityRoute::Put { .. } | IdentityRoute::Patch { .. } => {
            "Microsoft.ManagedIdentity/userAssignedIdentities/write"
        }
        IdentityRoute::Delete { .. } => "Microsoft.ManagedIdentity/userAssignedIdentities/delete",
        IdentityRoute::Get { .. }
        | IdentityRoute::ListByGroup { .. }
        | IdentityRoute::ListBySubscription { .. } => {
            "Microsoft.ManagedIdentity/userAssignedIdentities/read"
        }
    };
    checks(action)
}

/// The checks for a request that needs `action`, on an identity or on one of its credentials.
fn checks(action: &'static str) -> Access {
    Access {
        action,
        api_versions: &API_VERSIONS,
        unsupported_version: |_| {
            error(
                StatusCode::BAD_REQUEST,
                "UnsupportedApiVersion",
                &format!(
                    "Azure Double requires one api-version, {}, for {TYPE}.",
                    API_VERSIONS.join(" or ")
                ),
            )
        },
    }
}

#[derive(Clone, Debug)]
struct Identity {
    id: String,
    name: String,
    location: String,
    tags: Value,
    tenant: String,
    principal: String,
    client: String,
    /// The order of creation, which lists follow.
    sequence: u64,
    admission: Admission,
    /// The federated identity credentials, in the order they were created.
    credentials: Vec<Credential>,
}

impl Identity {
    /// The identity as `api_version` returns it.
    fn document(&self, api_version: &str) -> Value {
        let mut document = json!({
            "id": self.id,
            "name": self.name,
            "type": TYPE,
            "location": self.location,
            "tags": self.tags,
            "properties": {
                "tenantId": self.tenant,
                "principalId": self.principal,
                "clientId": self.client,
                "isolationScope": "None",
            },
        });
        if api_version == PREVIEW {
            document["properties"]["assignmentRestrictions"] = no_restrictions();
        }
        document
    }
}

/// `assignmentRestrictions` without a restriction, the only value Azure Double serves.
fn no_restrictions() -> Value {
    json!({"providers": []})
}

/// The request's query parameter `wanted`, decoded.
fn query(call: &Call<'_>, wanted: &str) -> Option<String> {
    let query = call.request.uri().query().unwrap_or_default();
    query.split('&').find_map(|field| {
        let (name, value) = field.split_once('=')?;
        (decode(name) == wanted).then(|| decode(value))
    })
}

/// The request's `api-version`, read as Resource Manager's checks read it. They admit a request
/// only when it sends exactly one.
fn api_version<'a>(call: &Call<'a>) -> &'a str {
    api_versions(call.request.uri().query().unwrap_or_default())
        .first()
        .copied()
        .unwrap_or_default()
}

/// The identities of one instance, by lowercase resource ID.
#[derive(Default)]
struct Table(Store<Identity>);

struct Held(Weak<Table>);

impl Holdings for Held {
    fn under(&self, scope: &str) -> Vec<Admission> {
        self.0.upgrade().map_or_else(Vec::new, |table| {
            table
                .0
                .snapshot()
                .iter()
                .filter(|(_, entry)| resources::is_under(&entry.value.id, scope))
                .map(|(_, entry)| entry.value.admission)
                .collect()
        })
    }
}

/// The status, code and message of a refused write.
type Refusal = (StatusCode, &'static str, String);

/// A write of one identity: the identity as stored, its version and whether it replaced one.
type Written = Result<(Identity, Version, bool), Refusal>;

/// What a `PUT` or `PATCH` body asks for.
struct Change {
    /// Required by a `PUT`.
    location: Option<String>,
    /// `None` keeps the identity's tags.
    tags: Option<Value>,
}

/// The user-assigned identities, which Resource Manager sees in their resource groups.
pub(crate) struct Identities {
    table: Arc<Table>,
    resources: Resources,
    /// The seed of the generated IDs, and the number of identities created so far.
    seed: u64,
    created: AtomicU64,
}

impl Identities {
    pub(crate) fn new(resources: Resources) -> Self {
        let table = Arc::new(Table::default());
        resources.register("managed-identity", Arc::new(Held(Arc::downgrade(&table))));
        Self {
            table,
            resources,
            seed: Randomness::new().seed(),
            created: AtomicU64::new(0),
        }
    }

    /// Answers a request that passed the checks [`access`] declares.
    pub(crate) fn handle(&self, call: &Call<'_>, route: IdentityRoute<'_>) -> Response {
        let param = |name| decode(call.param(name).unwrap_or_default());
        let mut scope = format!("/subscriptions/{}", param("subscriptionId"));
        if call.param("resourceGroupName").is_some() {
            scope = format!("{scope}/resourceGroups/{}", param("resourceGroupName"));
        }
        let name = param("resourceName");
        let id = format!("{scope}/providers/{TYPE}/{name}");
        let missing = || not_found(&format!("{TYPE}/{name}"));
        let version = api_version(call);
        match route {
            IdentityRoute::Put { .. } | IdentityRoute::Patch { .. } => {
                self.write(call, &id, &name, version)
            }
            IdentityRoute::Get { .. } => match self.find(&id) {
                Some((identity, _)) => answer(StatusCode::OK, &identity.document(version)),
                None => missing(),
            },
            IdentityRoute::Delete { .. } => self.delete(&id),
            IdentityRoute::ListByGroup { .. } | IdentityRoute::ListBySubscription { .. } => {
                self.list(call, &scope)
            }
        }
    }

    /// The identity with resource ID `id`, when its resource group still holds it.
    fn find(&self, id: &str) -> Option<(Identity, Version)> {
        let entry = self.table.0.get(&id.to_ascii_lowercase())?;
        let identity = &*entry.value;
        self.resources
            .reachable(&identity.id, &identity.admission)
            .then(|| (identity.clone(), entry.version))
    }

    /// `UserAssignedIdentities_CreateOrUpdate` and `UserAssignedIdentities_Update`.
    fn write(&self, call: &Call<'_>, id: &str, name: &str, api_version: &str) -> Response {
        let creates = call.request.method() == Method::PUT;
        let change = match change(call.request.body(), creates, api_version) {
            Ok(change) => change,
            Err(refused) => return refused,
        };
        if creates && !is_name(name) {
            // The naming rules are Azure's; the code is Azure Double's own.
            return error(
                StatusCode::BAD_REQUEST,
                "InvalidResourceName",
                &format!(
                    "The identity name '{name}' isn't 3 to 128 letters, digits, hyphens and underscores that start with a letter or a digit."
                ),
            );
        }
        let Some(tenant) = call
            .admitted
            .as_ref()
            .and_then(|principal| principal.tenant_id.as_deref())
        else {
            return not_implemented(
                "Azure Double writes an identity only for a caller whose tenant it knows.",
            );
        };
        let key = id.to_ascii_lowercase();
        let published = self.resources.commit(
            id,
            |admission| self.store(id, name, tenant, &change, creates, admission),
            |written: &Written| {
                written.clone().map(|(mut sealed, version, existed)| {
                    sealed.admission.confirmed = true;
                    let version = self
                        .table
                        .0
                        .put(&key, sealed.clone(), Precondition::Matches(version))
                        .unwrap_or(version);
                    (sealed, version, existed)
                })
            },
            |written: &Written| {
                if let Ok((_, version, _)) = written {
                    let _ = self.table.0.delete(&key, Precondition::Matches(*version));
                }
            },
        );
        match published {
            Ok(Ok((identity, _, existed))) => {
                let status = if existed {
                    StatusCode::OK
                } else {
                    StatusCode::CREATED
                };
                answer(status, &identity.document(api_version))
            }
            Ok(Err((status, code, message))) => error(status, code, &message),
            Err(refused) => refused,
        }
    }

    /// Stores what `change` makes of the identity at `id`, and returns it with its admission.
    /// Only a `PUT`, which `creates`, makes an identity that doesn't exist.
    fn store(
        &self,
        id: &str,
        name: &str,
        tenant: &str,
        change: &Change,
        creates: bool,
        admission: Admission,
    ) -> (Written, Admission) {
        let key = id.to_ascii_lowercase();
        let entry = self.table.0.get(&key);
        let current = entry.as_ref().map(|entry| &*entry.value);
        let refuse = |status, code, message| (Err((status, code, message)), admission);
        if current.is_some_and(|current| admission.predates(&current.admission)) {
            return refuse(
                StatusCode::NOT_FOUND,
                "ResourceGroupNotFound",
                "The resource group could not be found.".to_owned(),
            );
        }
        if let (Some(current), Some(location)) = (current, &change.location)
            && region(&current.location) != region(location)
        {
            // The pinned specification lets a client set `location` only on create, and no
            // published source gives the answer to a write that changes it.
            let operation = operation(creates);
            return refuse(
                StatusCode::NOT_IMPLEMENTED,
                "NotImplemented",
                format!(
                    "Azure Double doesn't implement {operation} with location set to \"{location}\" for an identity in \"{}\".",
                    current.location
                ),
            );
        }
        let stored = admission.replacing(current.map(|current| &current.admission));
        let mut identity = match current {
            Some(current) => current.clone(),
            None if creates => {
                let sequence = self.created.fetch_add(1, Ordering::Relaxed) + 1;
                let guid = |position| Randomness::guid_at(self.seed, position).to_string();
                Identity {
                    id: id.to_owned(),
                    name: name.to_owned(),
                    location: change.location.clone().unwrap_or_default(),
                    tags: json!({}),
                    tenant: tenant.to_owned(),
                    principal: guid(2 * sequence),
                    client: guid(2 * sequence + 1),
                    sequence,
                    admission: stored,
                    credentials: Vec::new(),
                }
            }
            None => {
                return refuse(
                    StatusCode::NOT_FOUND,
                    "ResourceNotFound",
                    format!("The Resource '{TYPE}/{name}' was not found."),
                );
            }
        };
        if let Some(tags) = &change.tags {
            identity.tags = tags.clone();
        }
        identity.admission = stored;
        let precondition = entry.as_ref().map_or(Precondition::Absent, |entry| {
            Precondition::Matches(entry.version)
        });
        let Ok(version) = self.table.0.put(&key, identity.clone(), precondition) else {
            return refuse(
                StatusCode::CONFLICT,
                "Conflict",
                format!("Another request changed the identity '{name}'. Try again."),
            );
        };
        (Ok((identity, version, entry.is_some())), stored)
    }

    /// `UserAssignedIdentities_Delete`: `200` when the identity existed, and `204` when not. A
    /// delete that loses to another write of the identity tries again.
    fn delete(&self, id: &str) -> Response {
        let mut status = StatusCode::NO_CONTENT;
        while let Some((_, version)) = self.find(id) {
            let key = id.to_ascii_lowercase();
            if self
                .table
                .0
                .delete(&key, Precondition::Matches(version))
                .is_ok()
            {
                status = StatusCode::OK;
                break;
            }
        }
        let mut response = Response::default();
        *response.status_mut() = status;
        response
    }

    /// The identities under `scope`, in the order they were created, [`PAGE`] at a time. The
    /// `$skiptoken` of a `nextLink` is the sequence number of the last identity of its page.
    fn list(&self, call: &Call<'_>, scope: &str) -> Response {
        let token = query(call, "$skiptoken");
        let Ok(after) = token.map_or(Ok(0), |token| token.parse::<u64>()) else {
            return not_implemented(
                "Azure Double doesn't implement a list with a $skiptoken that it didn't return.",
            );
        };
        let mut identities: Vec<Arc<Identity>> = self
            .table
            .0
            .snapshot()
            .iter()
            .map(|(_, entry)| Arc::clone(&entry.value))
            .filter(|identity| {
                identity.sequence > after
                    && resources::is_under(&identity.id, scope)
                    && self.resources.reachable(&identity.id, &identity.admission)
            })
            .collect();
        identities.sort_unstable_by_key(|identity| identity.sequence);
        let page = &identities[..identities.len().min(PAGE)];
        let version = api_version(call);
        let mut body = json!({
            "value": page.iter().map(|identity| identity.document(version)).collect::<Vec<_>>(),
        });
        if let Some(last) = page.last()
            && identities.len() > PAGE
        {
            let origin = call.origins.get(Host::ResourceManager).unwrap_or_default();
            body["nextLink"] = format!(
                "{}{}?api-version={version}&$skiptoken={}",
                origin.trim_end_matches('/'),
                call.request.uri().path(),
                last.sequence
            )
            .into();
        }
        answer(StatusCode::OK, &body)
    }
}

/// Whether `name` follows the
/// [naming rules](https://learn.microsoft.com/azure/azure-resource-manager/management/resource-name-rules#microsoftmanagedidentity)
/// of an identity.
fn is_name(name: &str) -> bool {
    (3..=128).contains(&name.len())
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
        && name.starts_with(|first: char| first.is_ascii_alphanumeric())
}

/// A location's region name, which both `West US 2` and `westus2` name.
fn region(location: &str) -> String {
    location.replace(' ', "").to_ascii_lowercase()
}

/// The operation of a `PUT`, which `creates`, or of a `PATCH`.
fn operation(creates: bool) -> &'static str {
    if creates {
        "UserAssignedIdentities_CreateOrUpdate"
    } else {
        "UserAssignedIdentities_Update"
    }
}

/// Reads the body of a `PUT`, which `creates`, or of a `PATCH`.
fn change(body: &[u8], creates: bool, api_version: &str) -> Result<Change, Response> {
    let body: Value = serde_json::from_slice(body)
        .ok()
        .filter(Value::is_object)
        .ok_or_else(|| invalid_content("The request body must be a JSON object."))?;
    let properties = &body["properties"];
    if !is_properties(properties) {
        return Err(invalid_content("properties must be an object."));
    }
    let mut known = vec!["tenantId", "principalId", "clientId"];
    if api_version == PREVIEW && properties["assignmentRestrictions"] == no_restrictions() {
        known.push("assignmentRestrictions");
    }
    if let Some(refused) = unserved(
        operation(creates),
        properties,
        &[("isolationScope", Neutral::Text("None"))],
        &known,
    ) {
        return Err(refused);
    }
    let location = match &body["location"] {
        Value::Null if !creates => None,
        // The code is listed in
        // https://github.com/MicrosoftDocs/azure-docs/blob/8818b5f6c4906805fb8bdc8a514306759890b8d1/articles/azure-resource-manager/troubleshooting/common-deployment-errors.md
        Value::Null => {
            return Err(error(
                StatusCode::BAD_REQUEST,
                "LocationRequired",
                "The location property is required for this definition.",
            ));
        }
        Value::String(location) => Some(check_location(location)?),
        _ => return Err(invalid_content("location must be a string.")),
    };
    let tags = match body.get("tags") {
        // A PUT without tags removes them, and a PATCH without them keeps them.
        None => creates.then(|| json!({})),
        Some(Value::Null) => Some(json!({})),
        Some(tags)
            if tags
                .as_object()
                .is_some_and(|tags| tags.values().all(Value::is_string)) =>
        {
            Some(tags.clone())
        }
        Some(_) => return Err(invalid_content("tags must be an object of strings.")),
    };
    Ok(Change { location, tags })
}

/// The status, code and wording of the message are those in
/// [this recording of Azure PowerShell](https://github.com/Azure/azure-powershell/blob/3106774b82c859dc6445f7e1dc0f0f99ff6bd69f/src/FileShare/FileShare.Autorest/test/FileShare-Negative.Recording.json#L338-L372),
/// where Resource Manager refuses a location for another resource type.
fn check_location(location: &str) -> Result<String, Response> {
    let wanted = region(location);
    if crate::LOCATIONS.iter().any(|name| region(name) == wanted) {
        return Ok(location.to_owned());
    }
    let available: Vec<String> = crate::LOCATIONS.iter().map(|name| region(name)).collect();
    Err(error(
        StatusCode::BAD_REQUEST,
        "LocationNotAvailableForResourceType",
        &format!(
            "The provided location '{location}' is not available for resource type '{TYPE}'. List of available regions for the resource type is '{}'.",
            available.join(",")
        ),
    ))
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicBool;

    use azure_double_provider::resources::Scopes;

    use super::*;

    const ID: &str = "/subscriptions/s/resourceGroups/g/providers/Microsoft.ManagedIdentity/userAssignedIdentities/builder";

    /// Writes the identity again right after a request first reads it, as a concurrent `PATCH`
    /// would between a delete's read and its removal.
    struct Racer {
        table: Arc<Table>,
        raced: AtomicBool,
    }

    impl Scopes for Racer {
        fn refuse_write(&self, _path: &str, _resources: &Resources) -> Option<Response> {
            None
        }

        fn reachable(&self, id: &str, _: &Admission, _: &Resources) -> bool {
            if !self.raced.swap(true, Ordering::Relaxed) {
                let key = id.to_ascii_lowercase();
                let entry = self.table.0.get(&key).expect("the identity");
                self.table
                    .0
                    .put(
                        &key,
                        (*entry.value).clone(),
                        Precondition::Matches(entry.version),
                    )
                    .expect("the other write");
            }
            true
        }
    }

    #[test]
    fn a_delete_removes_an_identity_that_changes_while_it_runs() {
        let resources = Resources::default();
        let identities = Identities::new(resources.clone());
        let change = Change {
            location: Some("westus".to_owned()),
            tags: None,
        };
        let (written, _) =
            identities.store(ID, "builder", "tenant", &change, true, Admission::default());
        written.expect("a new identity");
        resources.govern(
            "racer",
            Arc::new(Racer {
                table: Arc::clone(&identities.table),
                raced: AtomicBool::new(false),
            }),
        );

        assert_eq!(identities.delete(ID).status(), StatusCode::OK);
        assert!(identities.table.0.get(&ID.to_ascii_lowercase()).is_none());
    }

    /// An identity in a scope where another write changes it right after the next request reads
    /// it, once `prepare` has run.
    fn raced(prepare: impl FnOnce(&Identities)) -> Identities {
        let resources = Resources::default();
        let identities = Identities::new(resources.clone());
        let change = Change {
            location: Some("westus".to_owned()),
            tags: None,
        };
        let (written, _) =
            identities.store(ID, "builder", "tenant", &change, true, Admission::default());
        written.expect("a new identity");
        prepare(&identities);
        resources.govern(
            "racer",
            Arc::new(Racer {
                table: Arc::clone(&identities.table),
                raced: AtomicBool::new(false),
            }),
        );
        identities
    }

    const CREDENTIAL: &[u8] =
        br#"{"properties":{"issuer":"https://issuer.example","subject":"s","audiences":["a"]}}"#;

    #[test]
    fn a_credential_write_that_loses_to_another_write_conflicts() {
        let identities = raced(|_| {});

        let lost = identities.put_credential(CREDENTIAL, ID, "first");

        assert_eq!(lost.status(), StatusCode::CONFLICT);
        assert_eq!(
            identities.get_credential(ID, "first").status(),
            StatusCode::NOT_FOUND
        );
    }

    #[test]
    fn a_delete_removes_a_credential_of_an_identity_that_changes_while_it_runs() {
        let identities = raced(|identities| {
            let created = identities.put_credential(CREDENTIAL, ID, "first");
            assert_eq!(created.status(), StatusCode::CREATED);
        });

        assert_eq!(
            identities.delete_credential(ID, "first").status(),
            StatusCode::OK
        );
        assert_eq!(
            identities.get_credential(ID, "first").status(),
            StatusCode::NOT_FOUND
        );
    }
}
