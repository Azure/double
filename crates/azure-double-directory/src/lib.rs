//! Azure Double's Microsoft Entra directory: tenants, and the users, groups, applications, service
//! principals, app role assignments, and delegated permission grants in each one, with the Azure
//! subscriptions each tenant owns and the Azure role assignments in it.
//!
//! One [`Directory`] lives in each `azure-double start` process. A person or an agent fills the
//! directory through the management API, the command line, or the portal, which [`Management`]
//! serves:
//!
//! ```text
//! azure-double tenant import --document tenant.json
//! ```
//!
//! A tenant document holds each resource in the shape Microsoft Graph v1.0 publishes for it,
//! with the IDs the caller chooses, plus the few things Graph never returns, such as a user's
//! password. Its subscriptions and role assignments are in the shape of Azure Resource Manager's
//! published models, and a provider reads them from a [`Tenant`] like any other resource. [`Tenant`] is one immutable version of a tenant: a provider takes one with
//! [`Directory::tenant`] per request, so the request sees one consistent state even while another
//! request changes the directory.
//!
//! Every change is conditional, like an HTTP request with `If-Match`: it names the version it
//! read, and fails without changing anything when the tenant or the resource has moved on. The
//! directory takes no lock; each change publishes a new tenant with one compare-and-swap.
//!
//! [Manage Azure Double](https://github.com/Azure/double/blob/main/docs/management.md#tenants) describes the tenants and the `tenant`
//! management commands.

mod add_password;
mod build;
mod certificate;
mod declaration;
mod federated;
mod manage;
mod role_assignment;
mod subscription;
mod tenant;

use std::sync::Arc;
use std::sync::atomic::AtomicU64;

use azure_double_guid::Guid;
use azure_double_provider::ManagementError;
use azure_double_provider::http::StatusCode;
use azure_double_state::{Precondition, PreconditionFailed, PutRefused, Snapshot, Store, Version};
use serde_json::{Map, Value};

pub use build::changes;
pub use certificate::KeyCredential;
pub use declaration::{DIRECTORY, declaration};
pub use manage::Management;
pub use role_assignment::{ROLES, RoleLookup};
pub use tenant::{Resource, Tenant};

/// One kind of resource in a tenant, named as the tenant document names it: as Microsoft Graph
/// names it, or, for subscriptions and role assignments, as ARM does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Collection {
    /// The tenant's one [organization](https://learn.microsoft.com/en-us/graph/api/resources/organization),
    /// whose id is the tenant's id.
    Organization,
    /// [Users](https://learn.microsoft.com/en-us/graph/api/resources/user), members and guests.
    Users,
    /// [Groups](https://learn.microsoft.com/en-us/graph/api/resources/group), which may contain
    /// other groups.
    Groups,
    /// [Applications](https://learn.microsoft.com/en-us/graph/api/resources/application): app
    /// registrations.
    Applications,
    /// [Service principals](https://learn.microsoft.com/en-us/graph/api/resources/serviceprincipal):
    /// an application's identity in this tenant.
    ServicePrincipals,
    /// [App role assignments](https://learn.microsoft.com/en-us/graph/api/resources/approleassignment),
    /// which give a principal an app role of a resource service principal.
    AppRoleAssignments,
    /// [Delegated permission grants](https://learn.microsoft.com/en-us/graph/api/resources/oauth2permissiongrant),
    /// which record consent for a client to act for users.
    PermissionGrants,
    /// [Subscriptions](https://learn.microsoft.com/en-us/rest/api/resources/subscriptions/get?view=rest-resources-2022-12-01),
    /// in the shape of ARM's `Microsoft.Resources` 2022-12-01 Subscription model and keyed by their
    /// `subscriptionId`. A subscription belongs to one tenant in the whole directory.
    Subscriptions,
    /// [Role assignments](https://learn.microsoft.com/en-us/azure/role-based-access-control/role-assignments),
    /// which give a principal an Azure role at a scope, as Resource Manager returns them. Each is
    /// named by its `name`.
    RoleAssignments,
}

impl Collection {
    /// Every collection, in the order a tenant document lists them.
    pub const ALL: [Self; 9] = [
        Self::Organization,
        Self::Users,
        Self::Groups,
        Self::Applications,
        Self::ServicePrincipals,
        Self::AppRoleAssignments,
        Self::PermissionGrants,
        Self::Subscriptions,
        Self::RoleAssignments,
    ];

    /// The collection's key in a tenant document, such as `servicePrincipals`.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Organization => "organization",
            Self::Users => "users",
            Self::Groups => "groups",
            Self::Applications => "applications",
            Self::ServicePrincipals => "servicePrincipals",
            Self::AppRoleAssignments => "appRoleAssignments",
            Self::PermissionGrants => "oauth2PermissionGrants",
            Self::Subscriptions => "subscriptions",
            Self::RoleAssignments => "roleAssignments",
        }
    }

    /// The collection with this name, or `None`.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|collection| collection.name() == name)
    }

    /// One resource of the collection in words, such as `service principal`.
    #[must_use]
    pub const fn singular(self) -> &'static str {
        match self {
            Self::Organization => "organization",
            Self::Users => "user",
            Self::Groups => "group",
            Self::Applications => "application",
            Self::ServicePrincipals => "service principal",
            Self::AppRoleAssignments => "app role assignment",
            Self::PermissionGrants => "delegated permission grant",
            Self::Subscriptions => "subscription",
            Self::RoleAssignments => "role assignment",
        }
    }

    /// The published reference for the collection's resource type: the Microsoft Graph v1.0
    /// reference page, or, for subscriptions and role assignments, ARM's `Microsoft.Resources` or
    /// `Microsoft.Authorization` specification at the commit Azure Double follows.
    #[must_use]
    pub const fn reference(self) -> &'static str {
        match self {
            Self::Organization => {
                "https://learn.microsoft.com/en-us/graph/api/resources/organization"
            }
            Self::Users => "https://learn.microsoft.com/en-us/graph/api/resources/user",
            Self::Groups => "https://learn.microsoft.com/en-us/graph/api/resources/group",
            Self::Applications => {
                "https://learn.microsoft.com/en-us/graph/api/resources/application"
            }
            Self::ServicePrincipals => {
                "https://learn.microsoft.com/en-us/graph/api/resources/serviceprincipal"
            }
            Self::AppRoleAssignments => {
                "https://learn.microsoft.com/en-us/graph/api/resources/approleassignment"
            }
            Self::PermissionGrants => {
                "https://learn.microsoft.com/en-us/graph/api/resources/oauth2permissiongrant"
            }
            Self::Subscriptions => SUBSCRIPTION_REFERENCE,
            Self::RoleAssignments => ROLE_ASSIGNMENT_REFERENCE,
        }
    }

    /// Reports whether the collection holds directory objects, whose ids are GUIDs that are
    /// unique across users, groups, applications, and service principals.
    pub(crate) const fn is_directory_object(self) -> bool {
        matches!(
            self,
            Self::Users | Self::Groups | Self::Applications | Self::ServicePrincipals
        )
    }

    /// The property that names a resource of the collection: `subscriptionId` for a
    /// subscription and `name` for a role assignment, whose `id` is an ARM resource id, and `id`
    /// for everything else.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Subscriptions => "subscriptionId",
            Self::RoleAssignments => "name",
            _ => "id",
        }
    }

    const fn index(self) -> usize {
        self as usize
    }
}

/// ARM's published Subscription model: `Microsoft.Resources` API version 2022-12-01 in
/// azure-rest-api-specs, at the commit Azure Double follows.
const SUBSCRIPTION_REFERENCE: &str = "https://github.com/Azure/azure-rest-api-specs/blob/66d4f18b07af5a38c8841c9e9494e97573f928b2/specification/resources/resource-manager/Microsoft.Resources/subscriptions/stable/2022-12-01/subscriptions.json";

/// ARM's published role assignments: `Microsoft.Authorization` API version 2022-04-01 in
/// azure-rest-api-specs.
const ROLE_ASSIGNMENT_REFERENCE: &str = "https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/authorization/resource-manager/Microsoft.Authorization/Authorization/stable/2022-04-01/authorization-RoleAssignmentsCalls.json";

/// The page that describes the tenant document as a whole: the tenant section of the management
/// guide.
pub const DOCUMENT_REFERENCE: &str =
    "https://github.com/Azure/double/blob/main/docs/management.md#tenants";

/// How many references a refused delete lists before it only counts the others.
const REFERENCES_SHOWN: usize = 10;

/// The pages that describe the properties a problem names more precisely than its resource type,
/// by property name: a Microsoft Graph v1.0 reference page, or [`DOCUMENT_REFERENCE`] for
/// `registeredProviders`, which Azure Double adds.
const PROPERTY_REFERENCES: [(&str, &str); 7] = [
    ("registeredProviders", DOCUMENT_REFERENCE),
    (
        "members@odata.bind",
        "https://learn.microsoft.com/en-us/graph/api/group-post-members",
    ),
    (
        "federatedIdentityCredentials",
        "https://learn.microsoft.com/en-us/graph/api/resources/federatedidentitycredential",
    ),
    (
        "keyCredentials",
        "https://learn.microsoft.com/en-us/graph/api/resources/keycredential",
    ),
    (
        "passwordCredentials",
        "https://learn.microsoft.com/en-us/graph/api/resources/passwordcredential",
    ),
    (
        "passwordProfile",
        "https://learn.microsoft.com/en-us/graph/api/resources/passwordprofile",
    ),
    (
        "verifiedDomains",
        "https://learn.microsoft.com/en-us/graph/api/resources/verifieddomain",
    ),
];

/// What is wrong with a tenant document: the field to fix, how to fix it, and the published page
/// that describes the field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    /// Where the field is, such as `users[1].userPrincipalName`, or the document key, such as
    /// `organization`.
    pub path: String,
    /// What is wrong and how to fix it, as [`Directory::import`] reports it. It never repeats a
    /// password or a client secret.
    pub message: String,
    /// The page that describes the field. A path that names a property with its own Microsoft
    /// Graph v1.0 reference here, such as `passwordProfile`, links to that reference, even inside
    /// a subscription. Otherwise it links to the reference for its resource type, which is ARM's
    /// specification for a subscription or a role assignment, or [`DOCUMENT_REFERENCE`] for the
    /// document's own keys.
    /// `registeredProviders`, which Azure Double adds, links to the Tenants page.
    pub reference: &'static str,
}

impl Problem {
    /// The problem with the field at `path`, whose message is the path followed by `rest`, such as
    /// `users[1].id` and `is "alex", which isn't a GUID.`
    pub(crate) fn at(path: impl Into<String>, rest: impl std::fmt::Display) -> Self {
        let path = path.into();
        let message = format!("{path} {rest}");
        Self::new(path, message)
    }

    /// The problem with the document's own key `path`, described by `message`.
    pub(crate) fn new(path: impl Into<String>, message: String) -> Self {
        let path = path.into();
        let reference = reference(&path);
        Self {
            path,
            message,
            reference,
        }
    }
}

impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

/// The page that describes the field at `path`: the reference for the property in
/// [`PROPERTY_REFERENCES`] that the path names, else its collection's resource type, else the
/// tenant document's.
fn reference(path: &str) -> &'static str {
    let names = |property: &str| {
        path.match_indices(property).any(|(start, _)| {
            path[..start].ends_with('.')
                && matches!(
                    path[start + property.len()..].chars().next(),
                    None | Some('.' | '[')
                )
        })
    };
    if let Some((_, page)) = PROPERTY_REFERENCES
        .iter()
        .find(|(property, _)| names(property))
    {
        return page;
    }
    let first = path.split(['.', '[']).next().unwrap_or_default();
    Collection::from_name(first).map_or(DOCUMENT_REFERENCE, Collection::reference)
}

/// Checks a tenant document with the same check [`Directory::import`] makes.
///
/// Returns the tenant the document describes without storing it. `azure-double directory check`
/// runs it, so a document that passes imports into an empty directory.
///
/// # Errors
///
/// The first problem in the document, as the import reports it, with the field's path and the
/// page that describes the field.
pub fn check(document: &Map<String, Value>, roles: RoleLookup) -> Result<Tenant, Problem> {
    build::build(document, None, &AtomicU64::new(0), Some(roles))
}

/// The tenants of one Azure Double environment.
#[derive(Debug, Default)]
pub struct Directory {
    /// Each tenant, shared so a change can hand back the tenant it published.
    tenants: Store<Arc<Tenant>>,
    /// The last resource version handed out. Resource versions are unique across the directory.
    versions: AtomicU64,
    /// The roles an assignment can name. Without them the directory takes no role assignment.
    roles: Option<RoleLookup>,
}

impl Directory {
    /// Creates a directory with no tenants.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The directory with `roles` as the roles an assignment can name.
    #[must_use]
    pub fn with_roles(mut self, roles: RoleLookup) -> Self {
        self.roles = Some(roles);
        self
    }

    /// Creates a directory with no tenants whose store calls `yield_point` wherever two changes
    /// can interleave.
    ///
    /// This constructor is a scheduling hook for concurrency tests, like
    /// [`Store::with_yield_point`]. Production code uses [`Directory::new`].
    #[must_use]
    pub fn with_yield_point(yield_point: fn()) -> Self {
        Self {
            tenants: Store::with_yield_point(yield_point),
            versions: AtomicU64::new(0),
            roles: None,
        }
    }

    /// The tenant with this id, ignoring case, or `None`.
    #[must_use]
    pub fn tenant(&self, id: &str) -> Option<Arc<Tenant>> {
        self.tenants
            .get(&id.to_ascii_lowercase())
            .map(|entry| Arc::clone(&*entry.value))
    }

    /// The tenant that `hint` names, ignoring case, else the directory's only tenant, else
    /// `None`. A hint that names no tenant falls back to the only tenant, and with more than one
    /// tenant and no match there is no answer.
    ///
    /// The hint is not verified. A caller uses this to choose among the tenants an operator has
    /// already imported, never to learn of one, and never to trust a name for who the caller is.
    #[must_use]
    pub fn tenant_or_only(&self, hint: Option<&str>) -> Option<Arc<Tenant>> {
        if let Some(tenant) = hint.and_then(|id| self.tenant(id)) {
            return Some(tenant);
        }
        let snapshot = self.tenants.snapshot();
        let mut tenants = snapshot.iter();
        let (_, only) = tenants.next()?;
        tenants.next().is_none().then(|| Arc::clone(&*only.value))
    }

    /// The tenant whose organization lists `domain` in its `verifiedDomains`, ignoring case, or
    /// `None`. A sign-in authority uses it for a tenant named by domain, and for the domain of a
    /// user principal name.
    #[must_use]
    pub fn tenant_by_domain(&self, domain: &str) -> Option<Arc<Tenant>> {
        self.tenants
            .snapshot()
            .iter()
            .map(|(_, entry)| &*entry.value)
            .find(|tenant| {
                tenant
                    .domains()
                    .any(|name| name.eq_ignore_ascii_case(domain))
            })
            .cloned()
    }

    /// Every tenant, in id order.
    #[must_use]
    pub fn tenants(&self) -> Vec<Arc<Tenant>> {
        self.versioned()
            .into_iter()
            .map(|(tenant, _)| tenant)
            .collect()
    }

    /// The version of the tenant with this id, which a whole-tenant change names in `If-Match`,
    /// or `None` when there is no such tenant.
    #[must_use]
    pub fn version(&self, id: &str) -> Option<u64> {
        self.tenants
            .get(&id.to_ascii_lowercase())
            .map(|entry| entry.version.get())
    }

    /// Creates a tenant from a tenant document, or replaces one at the version `if_match` names.
    /// The tenant's id is the id of the document's organization.
    ///
    /// The import is all or nothing: an invalid document changes nothing. A resource whose import
    /// form is the same as before keeps its version.
    ///
    /// # Errors
    ///
    /// `400 InvalidInput` names the first problem in the document and how to fix it.
    /// `428 VersionRequired` or `412 PreconditionFailed` means the version check failed.
    pub fn import(
        &self,
        document: &Map<String, Value>,
        if_match: Option<u64>,
    ) -> Result<Arc<Tenant>, ManagementError> {
        self.import_versioned(document, if_match)
            .map(|(tenant, _)| tenant)
    }

    /// Creates or replaces one resource in a tenant. Without `if_match` it only creates; with
    /// `if_match` it replaces the resource at that version. `resource` is in the form a tenant
    /// document holds; its `id`, if any, must be `id`.
    ///
    /// # Errors
    ///
    /// `404 NotFound` when the tenant doesn't exist, `400 InvalidInput` when the resource is
    /// invalid or would leave the tenant invalid, and `428` or `412` when the version check
    /// fails.
    pub fn set_resource(
        &self,
        tenant: &str,
        collection: Collection,
        id: &str,
        resource: &Map<String, Value>,
        if_match: Option<u64>,
    ) -> Result<Resource, ManagementError> {
        let id = resource_id(collection, id)?;
        let key = collection.key();
        let mut resource = resource.clone();
        match resource.get(key) {
            None | Some(Value::Null) => {}
            Some(Value::String(given))
                if resource_id(collection, given).ok() == Some(id.clone()) => {}
            Some(given) => {
                return Err(ManagementError::invalid_input(format!(
                    "The resource's {key} is {given}, but the path names {id}. Leave {key} out of the resource, or make it match the path."
                )));
            }
        }
        resource.insert(key.to_owned(), Value::String(id.clone()));
        self.change(tenant, |current| {
            if collection == Collection::Organization && id != current.id() {
                return Err(ManagementError::invalid_input(format!(
                    "The organization's id is the tenant's id, {}. To change the organization, use that id.",
                    current.id()
                )));
            }
            let existing = current.resource(collection, &id).map(Resource::version);
            check_version(&resource_target(collection, &id), if_match, existing)?;
            let mut document = current.document();
            if collection == Collection::Organization {
                document.insert(collection.name().to_owned(), Value::Object(resource.clone()));
            } else if let Some(Value::Array(items)) = document.get_mut(collection.name()) {
                let resource = Value::Object(resource.clone());
                match items.iter_mut().find(|item| named(item, key, &id)) {
                    Some(item) => *item = resource,
                    None => items.push(resource),
                }
            }
            Ok(document)
        })
        .and_then(|stored| {
            stored
                .resource(collection, &id)
                .cloned()
                .ok_or_else(|| missing_resource(tenant, collection, &id))
        })
    }

    /// Deletes one resource from a tenant at the version `if_match` names.
    ///
    /// # Errors
    ///
    /// `404 NotFound` when the tenant or the resource doesn't exist, `409 InUse` when another
    /// resource still refers to it, `400 InvalidInput` for the organization, which only goes with
    /// its tenant, and `428` or `412` when the version check fails.
    pub fn delete_resource(
        &self,
        tenant: &str,
        collection: Collection,
        id: &str,
        if_match: Option<u64>,
    ) -> Result<(), ManagementError> {
        let id = resource_id(collection, id)?;
        self.change(tenant, |current| {
            if collection == Collection::Organization {
                return Err(ManagementError::invalid_input(format!(
                    "The organization is the tenant itself, so it can't be deleted on its own. To delete the whole tenant, run 'azure-double tenant delete --tenant {} --if-match <etag>'.",
                    current.id()
                )));
            }
            let Some(resource) = current.resource(collection, &id) else {
                return Err(missing_resource(current.id(), collection, &id));
            };
            check_version(
                &resource_target(collection, &id),
                if_match,
                Some(resource.version()),
            )?;
            let mut references = current.references(collection, &id);
            if !references.is_empty() {
                let more = references.len().saturating_sub(REFERENCES_SHOWN);
                if more > 0 {
                    references.truncate(REFERENCES_SHOWN);
                    references.push(format!("and {more} more"));
                }
                return Err(ManagementError::new(
                    StatusCode::CONFLICT,
                    "InUse",
                    format!(
                        "The {} is still in use: {}. Remove those references first, then delete it again.",
                        current.describe(collection, &id),
                        references.join("; ")
                    ),
                ));
            }
            let mut document = current.document();
            if let Some(Value::Array(items)) = document.get_mut(collection.name()) {
                items.retain(|item| !named(item, collection.key(), &id));
            }
            Ok(document)
        })
        .map(|_| ())
    }

    /// Deletes a tenant at the version `if_match` names.
    ///
    /// # Errors
    ///
    /// `404 NotFound` when the tenant doesn't exist, and `428` or `412` when the version check
    /// fails.
    pub fn delete_tenant(
        &self,
        tenant: &str,
        if_match: Option<u64>,
    ) -> Result<(), ManagementError> {
        let id = tenant.to_ascii_lowercase();
        let Some(version) = if_match else {
            let current = self.version(&id).ok_or_else(|| missing_tenant(&id))?;
            return Err(ManagementError::stale(
                &tenant_target(&id),
                None,
                Some(current),
            ));
        };
        match self
            .tenants
            .delete(&id, Precondition::Matches(Version::new(version)))
        {
            Ok(_) => Ok(()),
            Err(PreconditionFailed { current: None }) => Err(missing_tenant(&id)),
            Err(failed) => Err(ManagementError::stale(
                &tenant_target(&id),
                if_match,
                failed.current.map(Version::get),
            )),
        }
    }

    /// Every tenant with its version, in id order.
    fn versioned(&self) -> Vec<(Arc<Tenant>, u64)> {
        self.tenants
            .snapshot()
            .iter()
            .map(|(_, entry)| (Arc::clone(&*entry.value), entry.version.get()))
            .collect()
    }

    /// [`Directory::import`], with the tenant's new version.
    fn import_versioned(
        &self,
        document: &Map<String, Value>,
        if_match: Option<u64>,
    ) -> Result<(Arc<Tenant>, u64), ManagementError> {
        let id = build::tenant_id(document)
            .map_err(|problem| ManagementError::invalid_input(problem.message))?;
        loop {
            let current = self.tenants.get(&id);
            check_version(
                &tenant_target(&id),
                if_match,
                current.as_ref().map(|entry| entry.version.get()),
            )?;
            let previous = current.as_ref().map(|entry| &**entry.value);
            let tenant = Arc::new(
                build::build(document, previous, &self.versions, self.roles)
                    .map_err(|problem| ManagementError::invalid_input(problem.message))?,
            );
            let precondition = current.as_ref().map_or(Precondition::Absent, |entry| {
                Precondition::Matches(entry.version)
            });
            match self
                .tenants
                .put_checked(&id, Arc::clone(&tenant), precondition, |others| {
                    check_subscriptions(others, &tenant, document)
                }) {
                Ok(version) => return Ok((tenant, version.get())),
                Err(PutRefused::Check(error)) => return Err(error),
                // Another change to this tenant won the race: check the version again.
                Err(PutRefused::Precondition(_)) => {}
            }
        }
    }

    /// Changes a tenant: `edit` reads the current tenant and returns its next document, which
    /// replaces the tenant if nothing else changed it meanwhile. Otherwise `edit` runs again on
    /// the newer tenant.
    fn change(
        &self,
        tenant: &str,
        edit: impl Fn(&Tenant) -> Result<Map<String, Value>, ManagementError>,
    ) -> Result<Arc<Tenant>, ManagementError> {
        self.change_amended(tenant, edit, |_| {})
    }

    /// [`Directory::change`], where `amend` also gives the next tenant what no document holds.
    fn change_amended(
        &self,
        tenant: &str,
        edit: impl Fn(&Tenant) -> Result<Map<String, Value>, ManagementError>,
        amend: impl Fn(&mut Tenant),
    ) -> Result<Arc<Tenant>, ManagementError> {
        let id = tenant.to_ascii_lowercase();
        loop {
            let current = self.tenants.get(&id).ok_or_else(|| missing_tenant(&id))?;
            let document = edit(&current.value)?;
            let mut next = build::build(
                &document,
                Some(&**current.value),
                &self.versions,
                self.roles,
            )
            .map_err(|problem| ManagementError::invalid_input(problem.message))?;
            amend(&mut next);
            let next = Arc::new(next);
            match self.tenants.put_checked(
                &id,
                Arc::clone(&next),
                Precondition::Matches(current.version),
                |others| check_subscriptions(others, &next, &document),
            ) {
                Ok(_) => return Ok(next),
                Err(PutRefused::Check(error)) => return Err(error),
                // Another change to this tenant won the race: edit the newer tenant.
                Err(PutRefused::Precondition(_)) => {}
            }
        }
    }
}

/// Refuses `next` when another tenant in `others` already has one of its subscriptions.
/// `document` is the document `next` was built from, which gives the index a message names.
///
/// A change runs this check on the very tenants its compare-and-swap replaces, and again on the
/// newer tenants whenever another change publishes first, so two changes that race can't both
/// add the same subscription.
fn check_subscriptions(
    others: &Snapshot<Arc<Tenant>>,
    next: &Tenant,
    document: &Map<String, Value>,
) -> Result<(), ManagementError> {
    if next.resources(Collection::Subscriptions).next().is_none() {
        return Ok(());
    }
    let items = document
        .get(Collection::Subscriptions.name())
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice);
    for (index, item) in items.iter().enumerate() {
        let Some(id) = item
            .get(Collection::Subscriptions.key())
            .and_then(Value::as_str)
            .map(str::to_ascii_lowercase)
        else {
            continue;
        };
        if let Some(other) = others.iter().map(|(_, entry)| &*entry.value).find(|other| {
            other.id() != next.id() && other.resource(Collection::Subscriptions, &id).is_some()
        }) {
            return Err(ManagementError::invalid_input(format!(
                "{}[{index}].{} is {id}, which tenant {} already has. A subscription belongs to one tenant: remove it from that tenant first, or give this one another subscriptionId.",
                Collection::Subscriptions.name(),
                Collection::Subscriptions.key(),
                other.id()
            )));
        }
    }
    Ok(())
}
/// Checks a change's `If-Match` against the current version of its target.
fn check_version(
    target: &str,
    if_match: Option<u64>,
    current: Option<u64>,
) -> Result<(), ManagementError> {
    match (if_match, current) {
        (None, None) => Ok(()),
        (Some(sent), Some(current)) if sent == current => Ok(()),
        (sent, current) => Err(ManagementError::stale(target, sent, current)),
    }
}

/// Checks and normalizes a resource id from a path: a GUID in lowercase for a directory object,
/// the organization, a subscription, or a role assignment, and any text without `/` for an app
/// role assignment or a grant.
fn resource_id(collection: Collection, id: &str) -> Result<String, ManagementError> {
    if collection.is_directory_object()
        || matches!(
            collection,
            Collection::Organization | Collection::Subscriptions | Collection::RoleAssignments
        )
    {
        if id.parse::<Guid>().is_ok() {
            return Ok(id.to_ascii_lowercase());
        }
        return Err(ManagementError::invalid_input(format!(
            "'{id}' isn't a GUID, so it isn't the id of any {}. Run 'azure-double tenant resource list --tenant <tenant> --collection {}' to see the ids.",
            collection.singular(),
            collection.name()
        )));
    }
    if id.is_empty() || id.contains('/') {
        return Err(ManagementError::invalid_input(format!(
            "'{id}' isn't a valid {} id. An id is text without '/'.",
            collection.singular()
        )));
    }
    Ok(id.to_owned())
}

/// Reports whether a document item's `key` property names the resource `id`. A tenant's own
/// document holds each GUID in lowercase, as `id` is.
fn named(item: &Value, key: &str, id: &str) -> bool {
    item[key] == id
}

fn tenant_target(id: &str) -> String {
    format!("Tenant {id}")
}

fn resource_target(collection: Collection, id: &str) -> String {
    let singular = collection.singular();
    let mut title = singular[..1].to_ascii_uppercase();
    title.push_str(&singular[1..]);
    format!("{title} {id}")
}

fn missing_tenant(id: &str) -> ManagementError {
    ManagementError::not_found(format!(
        "Tenant {id} doesn't exist. Run 'azure-double tenant list' to see the tenants, or create it with 'azure-double tenant import --document <file>'."
    ))
}

fn missing_resource(tenant: &str, collection: Collection, id: &str) -> ManagementError {
    ManagementError::not_found(format!(
        "{} doesn't exist in tenant {tenant}. Run 'azure-double tenant resource list --tenant {tenant} --collection {}' to see the {}.",
        resource_target(collection, id),
        collection.name(),
        collection.name()
    ))
}
