//! The resource type table: which service serves each Resource Manager resource type, read from
//! the routes the services already declare.
//!
//! Resource Manager addresses a resource as
//! `/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/{resourceProviderNamespace}/{resourceType}/{resourceName}`
//! (<https://learn.microsoft.com/azure/azure-resource-manager/templates/template-functions-resource#resourceid>),
//! and lists a collection of one type at its parent, the same path without its last name
//! (<https://github.com/Azure/typespec-azure/blob/b076b74d949ab415fff993dee63963287224be3d/website/src/content/docs/docs/howtos/ARM/resource-operations.md#resource-list-operations-get>).
//! A [`Route`] on [`Host::ResourceManager`] whose template has that form names its resource type in
//! its literal segments: the vault routes name `Microsoft.KeyVault/vaults`. [`ResourceTypes`]
//! reads those templates when the services start, so a service that adds a type declares it once,
//! as a route, and edits no other file.
//!
//! A template enters the table when, on the Resource Manager host:
//!
//! - its segments before `providers` are none (the tenant), `subscriptions/{id}` (a subscription),
//!   or `subscriptions/{id}/resourceGroups/{name}` (a resource group), with each capture a whole
//!   segment;
//! - the segment after `providers` is a literal namespace;
//! - the rest alternates a literal type segment and a whole-segment name capture, so a nested type
//!   such as `Microsoft.KeyVault/vaults/secrets` keeps every type segment, and no type segment is
//!   `providers` in any letter case. A template that ends with a name capture addresses one
//!   resource, and one that ends with a type segment addresses the collection of that type;
//! - a template that addresses a collection has the method `GET`, which lists it.
//!
//! Resource Manager APIs send an action on a resource, such as one that manages its credentials,
//! as a `POST`
//! (<https://github.com/Azure/typespec-azure/blob/b076b74d949ab415fff993dee63963287224be3d/website/src/content/docs/docs/howtos/ARM/resource-operations.md#resource-actions-post>),
//! so a `GET` to a literal after a resource's name lists a nested type:
//! `GET .../widgets/{widgetName}/listKeys` reads as the collection of
//! `Contoso.Widgets/widgets/listKeys`.
//!
//! One trailing empty segment, as in a trailing-slash alias, addresses what the template without it
//! addresses. Every other route stays out of the table and keeps its route. That includes cloud
//! metadata, subscriptions, resource groups, routes on another host, a `PUT`, `PATCH`, `DELETE` or
//! `POST` that ends with a type segment, and a template with a second `providers` after the
//! namespace, such as an extension scope on a resource or `.../managementGroups/{groupId}/providers`
//! (<https://learn.microsoft.com/azure/azure-resource-manager/templates/template-functions-resource#extensionresourceid>).

use std::fmt;

use http::Method;

use super::RegistryError;
use crate::{Host, Route};

/// Where a resource type lives in the Resource Manager hierarchy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    /// Under `/providers`, outside any subscription.
    Tenant,
    /// Under `/subscriptions/{subscriptionId}`.
    Subscription,
    /// Under `/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}`.
    ResourceGroup,
}

impl fmt::Display for Scope {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Tenant => "tenant",
            Self::Subscription => "subscription",
            Self::ResourceGroup => "resource group",
        })
    }
}

/// What a route addresses: one resource, or the collection of its type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// One resource, named by the template's last capture.
    Resource,
    /// Every resource of the type in the scope.
    Collection,
}

impl fmt::Display for Target {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Resource => "resource",
            Self::Collection => "collection",
        })
    }
}

/// One method on one resource type in one scope, and the service that serves it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Served {
    /// The resource type as the first route spells it, such as `Microsoft.KeyVault/vaults`.
    pub resource_type: String,
    /// Where the type lives.
    pub scope: Scope,
    /// Whether the routes address one resource or the collection.
    pub target: Target,
    /// The method the routes answer.
    pub method: Method,
    /// The service that declares the routes.
    pub service: &'static str,
    /// The [`Route::id`] of each route that serves it, in declaration order. A path and its
    /// trailing-slash alias are two routes.
    pub routes: Vec<&'static str>,
}

/// Every resource type the running services serve on the Resource Manager host.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ResourceTypes {
    served: Vec<Served>,
}

impl ResourceTypes {
    /// Reads the table from each service's name and routes.
    ///
    /// # Errors
    ///
    /// Returns an error naming both services and the type when two services serve one resource
    /// type, whatever the method, the target or the scope of each route. One service owns each
    /// type, as one resource provider owns the types of its namespace, and it may serve the type
    /// at several scopes and targets.
    pub fn new(services: &[(&'static str, Vec<Route>)]) -> Result<Self, RegistryError> {
        let mut served: Vec<Served> = Vec::new();
        for (service, routes) in services {
            for route in routes {
                let Some(form) = Form::of(route) else {
                    continue;
                };
                if let Some(owner) = served.iter().find(|entry| {
                    entry.service != *service
                        && entry
                            .resource_type
                            .eq_ignore_ascii_case(&form.resource_type)
                }) {
                    return Err(RegistryError::new(format!(
                        "The services '{}' and '{service}' both serve the resource type '{}' ('{}' with the route '{}', '{service}' with '{}'). One service owns each resource type, at every scope and for every method.",
                        owner.service,
                        owner.resource_type,
                        owner.service,
                        owner.routes[0],
                        route.id
                    )));
                }
                match served
                    .iter_mut()
                    .find(|entry| form.same_as(entry) && entry.method == route.method)
                {
                    Some(entry) => entry.routes.push(route.id),
                    None => served.push(Served {
                        resource_type: form.resource_type,
                        scope: form.scope,
                        target: form.target,
                        method: route.method.clone(),
                        service,
                        routes: vec![route.id],
                    }),
                }
            }
        }
        Ok(Self { served })
    }

    /// The entry for `method` on `target` of `resource_type` at `scope`. The type matches in any
    /// ASCII case, as Resource Manager routes match their literals. See [Routes](https://github.com/Azure/double/blob/main/docs/providers.md#routes) for why.
    #[must_use]
    pub fn find(
        &self,
        resource_type: &str,
        scope: Scope,
        target: Target,
        method: &Method,
    ) -> Option<&Served> {
        self.served.iter().find(|entry| {
            entry.resource_type.eq_ignore_ascii_case(resource_type)
                && entry.scope == scope
                && entry.target == target
                && entry.method == method
        })
    }

    /// Every entry, in the order the services and their routes are declared.
    pub fn served(&self) -> impl Iterator<Item = &Served> {
        self.served.iter()
    }

    /// The top-level types `service` serves resources of in resource groups, such as
    /// `Microsoft.ServiceBus/namespaces` and not its `namespaces/queues`, each once in the ASCII
    /// case of its first route, in the order its routes are declared. These are the types a
    /// provider holds in the resource index, which lists the top-level resources providers
    /// register.
    #[must_use]
    pub fn in_groups(&self, service: &str) -> Vec<&str> {
        let mut kinds: Vec<&str> = Vec::new();
        for entry in &self.served {
            if entry.service == service
                && entry.target == Target::Resource
                && entry.scope == Scope::ResourceGroup
                && entry.resource_type.matches('/').count() == 1
                && !kinds
                    .iter()
                    .any(|kind| kind.eq_ignore_ascii_case(&entry.resource_type))
            {
                kinds.push(&entry.resource_type);
            }
        }
        kinds
    }

    /// Whether no running service serves a resource type.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.served.is_empty()
    }
}

/// The resource type, scope and target a route's template addresses.
struct Form {
    resource_type: String,
    scope: Scope,
    target: Target,
}

impl Form {
    /// Reads the form of `route`, or `None` when the route isn't a resource or collection route
    /// on the Resource Manager host.
    fn of(route: &Route) -> Option<Self> {
        if route.host != Host::ResourceManager {
            return None;
        }
        let mut segments: Vec<&str> = route.path.strip_prefix('/')?.split('/').collect();
        if segments.len() > 1 && segments.last() == Some(&"") {
            segments.pop();
        }
        let providers = segments
            .iter()
            .position(|segment| segment.eq_ignore_ascii_case("providers"))?;
        let scope = match segments[..providers] {
            [] => Scope::Tenant,
            [subscriptions, id] if any_case("subscriptions", subscriptions) && whole(id) => {
                Scope::Subscription
            }
            [subscriptions, id, groups, name]
                if any_case("subscriptions", subscriptions)
                    && whole(id)
                    && any_case("resourceGroups", groups)
                    && whole(name) =>
            {
                Scope::ResourceGroup
            }
            _ => return None,
        };
        let (namespace, rest) = segments[providers + 1..].split_first()?;
        if !plain(namespace) || rest.is_empty() {
            return None;
        }
        let mut types = vec![*namespace];
        let mut target = Target::Collection;
        for (index, segment) in rest.iter().enumerate() {
            if index % 2 == 0 {
                // A second `providers` starts an extension scope, such as a role assignment on a
                // resource or the providers under a management group, which no service's type
                // names.
                if !plain(segment) || any_case("providers", segment) {
                    return None;
                }
                types.push(*segment);
                target = Target::Collection;
            } else {
                if !whole(segment) {
                    return None;
                }
                target = Target::Resource;
            }
        }
        // A collection is only listed. A `POST` to a literal is an action, and Resource Manager
        // writes and deletes one resource at a time.
        if target == Target::Collection && route.method != Method::GET {
            return None;
        }
        Some(Self {
            resource_type: types.join("/"),
            scope,
            target,
        })
    }

    fn same_as(&self, entry: &Served) -> bool {
        entry
            .resource_type
            .eq_ignore_ascii_case(&self.resource_type)
            && entry.scope == self.scope
            && entry.target == self.target
    }
}

/// Whether the template segment `segment` is the literal `word`, in any ASCII case, as Resource
/// Manager's routes match their literals ([Routes](https://github.com/Azure/double/blob/main/docs/providers.md#routes)).
fn any_case(word: &str, segment: &str) -> bool {
    crate::literal_matches(word, segment, true)
}

/// Whether `segment` is one capture that takes the whole segment, such as `{vaultName}`. It is
/// stricter than the capture test in `templates_overlap`, which only looks at the first and last
/// characters: a segment such as `{a}-{b}` names no single resource, so it keeps a template out
/// of the table.
fn whole(segment: &str) -> bool {
    segment
        .strip_prefix('{')
        .and_then(|rest| rest.strip_suffix('}'))
        .is_some_and(|name| !name.is_empty() && !name.contains(['{', '}']))
}

/// Whether `segment` is a nonempty literal with no capture.
fn plain(segment: &str) -> bool {
    !segment.is_empty() && !segment.contains(['{', '}'])
}
