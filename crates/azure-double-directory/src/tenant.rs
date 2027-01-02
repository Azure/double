//! One immutable version of a tenant, and what the identity providers read from it.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde_json::{Map, Value};

use crate::Collection;
use crate::certificate::KeyCredential;
use crate::role_assignment;

/// One resource in a tenant, such as one user.
#[derive(Clone, PartialEq)]
pub struct Resource {
    pub(crate) id: String,
    pub(crate) graph: Map<String, Value>,
    pub(crate) document: Map<String, Value>,
    pub(crate) version: u64,
}

impl Resource {
    /// The resource's id: a lowercase GUID for a directory object, the caller's text for an app
    /// role assignment or a delegated permission grant, and the lowercase `subscriptionId` for a
    /// subscription, whose ARM resource id is `/subscriptions/{subscriptionId}`.
    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }

    /// The resource as Microsoft Graph returns it: without passwords, client secrets, Azure
    /// Double's annotations, or `members@odata.bind`, and, for an app role assignment, with the
    /// read-only `principalType`, `principalDisplayName`, and `resourceDisplayName` filled in.
    /// A subscription is in the shape of the ARM Subscription model, with its `id`, `tenantId`, and `state` filled in.
    #[must_use]
    pub fn graph(&self) -> &Map<String, Value> {
        &self.graph
    }

    /// The resource as a tenant document holds it. Importing it gives the same resource back, so
    /// it includes the passwords and client secrets that [`Resource::graph`] leaves out.
    #[must_use]
    pub fn document(&self) -> &Map<String, Value> {
        &self.document
    }

    /// The resource's version, which a change to it names in `If-Match`. A change that leaves
    /// the resource's import form as it was keeps the version.
    #[must_use]
    pub fn version(&self) -> u64 {
        self.version
    }

    /// The resource's `displayName`, or an empty string when it has none.
    #[must_use]
    pub fn display_name(&self) -> &str {
        self.graph
            .get("displayName")
            .and_then(Value::as_str)
            .unwrap_or_default()
    }
}

/// Shows the id and the version, but not the content, which may hold a password.
impl fmt::Debug for Resource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Resource")
            .field("id", &self.id)
            .field("version", &self.version)
            .finish_non_exhaustive()
    }
}

/// A client secret of an application, kept to check a client's `client_secret`.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct ClientSecret {
    pub(crate) secret: String,
    pub(crate) start: Option<String>,
    pub(crate) end: Option<String>,
    /// The `keyId` of a secret the directory generated, which no document holds.
    pub(crate) generated: Option<String>,
}

/// One version of a tenant: everything in it at one moment. A change to the directory makes a new
/// `Tenant` and leaves this one as it was.
#[derive(PartialEq)]
pub struct Tenant {
    pub(crate) id: String,
    pub(crate) domains: Vec<String>,
    pub(crate) resources: [BTreeMap<String, Resource>; Collection::ALL.len()],
    pub(crate) passwords: BTreeMap<String, String>,
    pub(crate) home_tenants: BTreeMap<String, String>,
    pub(crate) members: BTreeMap<String, Vec<String>>,
    pub(crate) member_of: BTreeMap<String, Vec<String>>,
    pub(crate) client_secrets: BTreeMap<String, Vec<ClientSecret>>,
}

impl Tenant {
    /// The tenant's id, which is its organization's id: a lowercase GUID.
    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }

    /// The organization's `displayName`, or an empty string when it has none.
    #[must_use]
    pub fn display_name(&self) -> &str {
        self.resources[Collection::Organization.index()]
            .values()
            .next()
            .map_or("", Resource::display_name)
    }

    /// The names in the organization's `verifiedDomains`, as the document gives them.
    pub fn domains(&self) -> impl Iterator<Item = &str> {
        self.domains.iter().map(String::as_str)
    }

    /// The resource with this id in `collection`, or `None`. A GUID matches in any case.
    #[must_use]
    pub fn resource(&self, collection: Collection, id: &str) -> Option<&Resource> {
        let resources = &self.resources[collection.index()];
        resources
            .get(id)
            .or_else(|| resources.get(&id.to_ascii_lowercase()))
    }

    /// The resources in `collection`, in id order.
    pub fn resources(&self, collection: Collection) -> impl Iterator<Item = &Resource> {
        self.resources[collection.index()].values()
    }

    /// The user with this object id, or `None`.
    #[must_use]
    pub fn user(&self, id: &str) -> Option<&Resource> {
        self.resource(Collection::Users, id)
    }

    /// The user whose `userPrincipalName` is `name`, ignoring case, or `None`.
    #[must_use]
    pub fn user_by_principal_name(&self, name: &str) -> Option<&Resource> {
        let name = name.to_lowercase();
        self.resources(Collection::Users).find(|user| {
            user.graph
                .get("userPrincipalName")
                .and_then(Value::as_str)
                .is_some_and(|upn| upn.to_lowercase() == name)
        })
    }

    /// The password the document gives the user in `passwordProfile.password`, or `None`.
    #[must_use]
    pub fn password(&self, user_id: &str) -> Option<&str> {
        self.passwords
            .get(&user_id.to_ascii_lowercase())
            .map(String::as_str)
    }

    /// The id of a guest user's home tenant, from the document's
    /// `@azureDouble.homeTenantId`, or `None`.
    #[must_use]
    pub fn home_tenant(&self, user_id: &str) -> Option<&str> {
        self.home_tenants
            .get(&user_id.to_ascii_lowercase())
            .map(String::as_str)
    }

    /// The ids of a group's direct members, in the document's order.
    #[must_use]
    pub fn members(&self, group_id: &str) -> &[String] {
        self.members
            .get(&group_id.to_ascii_lowercase())
            .map_or(&[], Vec::as_slice)
    }

    /// The ids of every group that `object_id` is a member of, directly or through other
    /// groups, in id order. A membership cycle ends the walk instead of looping.
    #[must_use]
    pub fn transitive_groups(&self, object_id: &str) -> BTreeSet<&str> {
        let mut found = BTreeSet::new();
        let mut pending: Vec<&str> = self
            .member_of
            .get(&object_id.to_ascii_lowercase())
            .map(|groups| groups.iter().map(String::as_str).collect())
            .unwrap_or_default();
        while let Some(group) = pending.pop() {
            if found.insert(group)
                && let Some(parents) = self.member_of.get(group)
            {
                pending.extend(parents.iter().map(String::as_str));
            }
        }
        found
    }

    /// The application whose `appId` is `app_id`, or `None`.
    #[must_use]
    pub fn application_by_app_id(&self, app_id: &str) -> Option<&Resource> {
        by_app_id(self.resources(Collection::Applications), app_id)
    }

    /// The service principal whose `appId` is `app_id`, or `None`.
    #[must_use]
    pub fn service_principal_by_app_id(&self, app_id: &str) -> Option<&Resource> {
        by_app_id(self.resources(Collection::ServicePrincipals), app_id)
    }

    /// The service principal a request names, such as the resource of a scope like
    /// `https://monitor.azure.com/.default` without the `/.default`. It looks, ignoring case, in
    /// each service principal's `servicePrincipalNames`, then at its `appId`, and then at the
    /// `identifierUris` of the application with the same `appId`.
    #[must_use]
    pub fn service_principal_by_name(&self, name: &str) -> Option<&Resource> {
        let listed = |resource: &Resource, property: &str| {
            resource
                .graph
                .get(property)
                .and_then(Value::as_array)
                .is_some_and(|names| {
                    names
                        .iter()
                        .filter_map(Value::as_str)
                        .any(|listed| listed.eq_ignore_ascii_case(name))
                })
        };
        self.resources(Collection::ServicePrincipals)
            .find(|principal| listed(principal, "servicePrincipalNames"))
            .or_else(|| self.service_principal_by_app_id(name))
            .or_else(|| {
                self.resources(Collection::Applications)
                    .filter(|application| listed(application, "identifierUris"))
                    .find_map(|application| {
                        let app_id = application.graph.get("appId")?.as_str()?;
                        self.service_principal_by_app_id(app_id)
                    })
            })
    }

    /// The app role assignments of resource service principal `resource_id` that apply to
    /// `principal_id`: those whose `principalId` is the principal itself or any group it is in,
    /// directly or through other groups. They give the `roles` claim of a token for that
    /// resource. In id order.
    #[must_use]
    pub fn app_role_assignments_for(
        &self,
        principal_id: &str,
        resource_id: &str,
    ) -> Vec<&Resource> {
        let principal_id = principal_id.to_ascii_lowercase();
        let resource_id = resource_id.to_ascii_lowercase();
        let groups = self.transitive_groups(&principal_id);
        self.resources(Collection::AppRoleAssignments)
            .filter(|assignment| {
                let text = |name: &str| assignment.graph.get(name).and_then(Value::as_str);
                text("resourceId") == Some(resource_id.as_str())
                    && text("principalId")
                        .is_some_and(|id| id == principal_id || groups.contains(id))
            })
            .collect()
    }

    /// The delegated permission grants whose `clientId` is the service principal `client_id`, in
    /// id order.
    #[must_use]
    pub fn grants_for(&self, client_id: &str) -> Vec<&Resource> {
        let client_id = client_id.to_ascii_lowercase();
        self.resources(Collection::PermissionGrants)
            .filter(|grant| {
                grant.graph.get("clientId").and_then(Value::as_str) == Some(client_id.as_str())
            })
            .collect()
    }

    /// The certificate key credentials of the application whose `appId` is `app_id`.
    #[must_use]
    pub fn key_credentials(&self, app_id: &str) -> Vec<KeyCredential> {
        self.application_by_app_id(app_id)
            .and_then(|application| application.graph.get("keyCredentials"))
            .and_then(Value::as_array)
            .map(|credentials| {
                credentials
                    .iter()
                    .filter_map(KeyCredential::from_graph)
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Keeps each generated secret of `previous` whose `keyId` the application with the same
    /// object id still has without a `secretText`, with the dates the application has now. The
    /// application's `appId` may differ from the one it had.
    pub(crate) fn keep_generated_secrets(&mut self, previous: &Tenant) {
        for (old_app_id, secrets) in &previous.client_secrets {
            let application = previous
                .application_by_app_id(old_app_id)
                .and_then(|old| self.resource(Collection::Applications, old.id()));
            let Some(application) = application else {
                continue;
            };
            let Some(app_id) = application.graph.get("appId").and_then(Value::as_str) else {
                continue;
            };
            let app_id = app_id.to_ascii_lowercase();
            let kept: Vec<ClientSecret> = secrets
                .iter()
                .filter_map(|secret| {
                    let key_id = secret.generated.as_deref()?;
                    let credential = application
                        .document
                        .get("passwordCredentials")?
                        .as_array()?
                        .iter()
                        .find(|credential| {
                            credential["keyId"] == key_id && credential["secretText"].is_null()
                        })?;
                    let text = |name: &str| credential[name].as_str().map(str::to_owned);
                    Some(ClientSecret {
                        secret: secret.secret.clone(),
                        start: text("startDateTime"),
                        end: text("endDateTime"),
                        generated: secret.generated.clone(),
                    })
                })
                .collect();
            if !kept.is_empty() {
                self.client_secrets.entry(app_id).or_default().extend(kept);
            }
        }
    }

    /// Reports whether `secret` is one of the `secretText` values the document gives the
    /// application whose `appId` is `app_id`, or one the directory generated for it. When `now`
    /// is an RFC 3339 UTC time, such as `2026-12-12T02:42:30Z`, a credential counts only from its
    /// `startDateTime` to its `endDateTime`; the times compare as text, so give them in UTC with
    /// a `Z`. The comparison takes the same time wherever the secrets differ.
    #[must_use]
    pub fn verify_client_secret(&self, app_id: &str, secret: &str, now: Option<&str>) -> bool {
        let Some(secrets) = self.client_secrets.get(&app_id.to_ascii_lowercase()) else {
            return false;
        };
        secrets.iter().fold(false, |found, candidate| {
            let current = now.is_none_or(|now| {
                candidate.start.as_deref().is_none_or(|start| start <= now)
                    && candidate.end.as_deref().is_none_or(|end| now <= end)
            });
            found | (same(candidate.secret.as_bytes(), secret.as_bytes()) && current)
        })
    }

    /// The tenant as a tenant document, with each collection's resources in id order. Importing
    /// it gives the same tenant, except for the secrets the directory generated, which no
    /// document holds.
    #[must_use]
    pub fn document(&self) -> Map<String, Value> {
        let mut document = Map::new();
        for collection in Collection::ALL {
            let mut resources = self
                .resources(collection)
                .map(|resource| Value::Object(resource.document.clone()));
            let value = if collection == Collection::Organization {
                resources.next().unwrap_or(Value::Null)
            } else {
                Value::Array(resources.collect())
            };
            document.insert(collection.name().to_owned(), value);
        }
        document
    }

    /// Names a resource for a message, such as `user 'Riley Reader' (ded2...)`.
    pub(crate) fn describe(&self, collection: Collection, id: &str) -> String {
        let name = self
            .resource(collection, id)
            .map(Resource::display_name)
            .unwrap_or_default();
        if name.is_empty() {
            format!("{} {id}", collection.singular())
        } else {
            format!("{} '{name}' ({id})", collection.singular())
        }
    }

    /// Says how each other resource refers to the subscription or the directory object `id`.
    /// Nothing refers to a resource of another collection, even one whose ID is also an object's.
    pub(crate) fn references(&self, collection: Collection, id: &str) -> Vec<String> {
        let assignments = self.resources(Collection::RoleAssignments);
        if collection == Collection::Subscriptions {
            return assignments
                .filter(|assignment| {
                    assignment.graph["properties"]["scope"]
                        .as_str()
                        .and_then(role_assignment::subscription)
                        == Some(id)
                })
                .map(|assignment| format!("role assignment {} is at a scope in it", assignment.id))
                .collect();
        }
        if !collection.is_directory_object() {
            return Vec::new();
        }
        let mut found: Vec<String> = self
            .member_of
            .get(id)
            .into_iter()
            .flatten()
            .map(|group| {
                format!(
                    "it's a member of {}",
                    self.describe(Collection::Groups, group)
                )
            })
            .collect();
        let uses = [
            (
                Collection::AppRoleAssignments,
                "principalId",
                "gives it a role",
            ),
            (
                Collection::AppRoleAssignments,
                "resourceId",
                "gives a role of it",
            ),
            (
                Collection::PermissionGrants,
                "clientId",
                "names it as the client",
            ),
            (
                Collection::PermissionGrants,
                "resourceId",
                "names it as the resource",
            ),
            (
                Collection::PermissionGrants,
                "principalId",
                "names it as the user who consented",
            ),
        ];
        for (collection, property, how) in uses {
            for resource in self.resources(collection) {
                if resource.graph.get(property).and_then(Value::as_str) == Some(id) {
                    found.push(format!("{} {} {how}", collection.singular(), resource.id));
                }
            }
        }
        found.extend(
            assignments
                .filter(|assignment| assignment.graph["properties"]["principalId"] == id)
                .map(|assignment| {
                    format!("role assignment {} gives it an Azure role", assignment.id)
                }),
        );
        found
    }
}

/// Shows the id and how many resources of each kind it has, but no content, which may hold a
/// password.
impl fmt::Debug for Tenant {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut debug = f.debug_struct("Tenant");
        debug.field("id", &self.id);
        for collection in Collection::ALL {
            debug.field(collection.name(), &self.resources[collection.index()].len());
        }
        debug.finish_non_exhaustive()
    }
}

fn by_app_id<'a>(
    mut resources: impl Iterator<Item = &'a Resource>,
    app_id: &str,
) -> Option<&'a Resource> {
    resources.find(|resource| {
        resource
            .graph
            .get("appId")
            .and_then(Value::as_str)
            .is_some_and(|id| id.eq_ignore_ascii_case(app_id))
    })
}

/// Compares two byte strings without stopping at the first difference.
fn same(one: &[u8], other: &[u8]) -> bool {
    one.len() == other.len()
        && one
            .iter()
            .zip(other)
            .fold(0_u8, |difference, (a, b)| difference | (a ^ b))
            == 0
}
