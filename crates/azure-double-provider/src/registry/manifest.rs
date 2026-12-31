//! The provider manifest: the part of a provider's Resource Manager control plane that its routes
//! can't say. Resource Manager reads each type's scope, methods and API versions from the routes
//! and the access they declare, so a manifest repeats none of them.
//!
//! A service hands its manifest to the registry with
//! [`Declaration::manifest`](super::Declaration::manifest).
//! [`Registry::start`](super::Registry::start) checks each running service's manifest against the
//! [`ResourceTypes`] that the routes serve, and refuses one that disagrees with them. A service
//! reads the running services' manifests through [`MANIFESTS`].

use std::sync::Arc;

use azure_double_state::{Precondition, Store};
use http::Method;

use super::{Handle, RegistryError, ResourceTypes, Scope, Target};
use crate::{Bytes, Call, Gate, Origins, Provider, Request, Route};

/// The platform's handle to the running services' manifests. A service declares that it needs
/// it, and reads it when a request arrives.
pub const MANIFESTS: Handle<Manifests> = Handle::new("platform.manifests");

/// The running services' manifests and their resource types' api-versions, read-only.
///
/// It's empty while the services are built, and [`Registry::start`](super::Registry::start)
/// fills it once every manifest agrees with its routes.
#[derive(Clone, Debug, Default)]
pub struct Manifests(Arc<Store<Published>>);

/// The key of the one entry in the store of [`Manifests`].
const PUBLISHED: &str = "manifests";

#[derive(Debug, Default)]
struct Published {
    manifests: Vec<Manifest>,
    /// The api-versions of each manifest's resource types, by the type's full name.
    api_versions: Vec<(String, Vec<&'static str>)>,
}

impl Manifests {
    /// Each running service's manifest, in build order. Two services can list one namespace,
    /// each with its own resource types.
    #[must_use]
    pub fn list(&self) -> Vec<Manifest> {
        self.published()
            .map_or_else(Vec::new, |published| published.manifests.clone())
    }

    /// The api-versions that the routes of a listed resource type declare with
    /// [`Provider::access`], newest first. `namespace` and `resource_type` match in any ASCII
    /// case. It's empty for a type that no manifest lists, and for a listed type whose routes
    /// declare no access.
    #[must_use]
    pub fn api_versions(&self, namespace: &str, resource_type: &str) -> Vec<&'static str> {
        let name = format!("{namespace}/{resource_type}");
        self.published()
            .and_then(|published| {
                published
                    .api_versions
                    .iter()
                    .find(|(listed, _)| listed.eq_ignore_ascii_case(&name))
                    .map(|(_, versions)| versions.clone())
            })
            .unwrap_or_default()
    }

    fn published(&self) -> Option<Arc<Published>> {
        self.0.get(PUBLISHED).map(|entry| entry.value)
    }

    /// Fills the handle from manifests that passed [`check`]. `routes` and `providers` hold each
    /// running provider's service name, routes and provider, at the same index.
    pub(super) fn publish(
        &self,
        manifests: &[(&'static str, Manifest)],
        types: &ResourceTypes,
        routes: &[(&'static str, Vec<Route>)],
        providers: &[Box<dyn Provider>],
    ) {
        let mut published = Published::default();
        for &(service, manifest) in manifests {
            published.manifests.push(manifest);
            let Some((provider, (_, routes))) = providers
                .iter()
                .zip(routes)
                .find(|(_, (name, _))| *name == service)
            else {
                continue;
            };
            for resource_type in manifest.resource_types {
                let name = format!("{}/{}", manifest.namespace, resource_type.name);
                let mut versions: Vec<&'static str> = types
                    .served()
                    .filter(|entry| entry.resource_type.eq_ignore_ascii_case(&name))
                    .flat_map(|entry| &entry.routes)
                    .filter_map(|id| routes.iter().find(|route| route.id == *id))
                    .flat_map(|route| route_api_versions(provider.as_ref(), route))
                    .copied()
                    .collect();
                versions.sort_unstable_by(|a, b| b.cmp(a));
                versions.dedup();
                published.api_versions.push((name, versions));
            }
        }
        // Each start makes its own handle, so nothing was stored under the key before.
        let _ = self.0.put(PUBLISHED, published, Precondition::Absent);
    }
}

/// The api-versions `route` declares. [`Provider::access`] takes a call, so this makes one to
/// the route with a placeholder for each capture.
fn route_api_versions(provider: &dyn Provider, route: &Route) -> &'static [&'static str] {
    let params: Vec<(&'static str, String)> = route
        .path
        .split('/')
        .filter_map(|segment| segment.strip_prefix('{')?.strip_suffix('}'))
        .map(|name| (name, "placeholder".to_owned()))
        .collect();
    let mut request = Request::new(Bytes::new());
    *request.method_mut() = route.method.clone();
    let (origins, gate) = (Origins::default(), Gate::standard());
    provider
        .access(&Call::new(route.id, &params, &request, &origins, &gate))
        .map_or(&[], |access| access.api_versions)
}

/// One resource provider namespace and the resource types a service serves in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Manifest {
    /// The namespace, such as `Microsoft.KeyVault`.
    pub namespace: &'static str,
    /// The namespace's resource types that the service serves.
    pub resource_types: &'static [ManifestType],
    /// The resource for the default resource group, when the service supplies one.
    pub default_resource: Option<DefaultResource>,
}

/// What
/// [Providers - Get](https://learn.microsoft.com/rest/api/resources/providers/get) reports about
/// one resource type that its routes can't say.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ManifestType {
    /// The type below the namespace, such as `vaults` or `vaults/secrets`.
    pub name: &'static str,
    /// The locations where a resource of the type can be created, by display name, such as
    /// `East US`.
    pub locations: &'static [&'static str],
    /// The `capabilities` string, such as `SupportsTags, SupportsLocation`.
    pub capabilities: &'static str,
}

/// A resource for the default resource group.
///
/// Startup checks only that the manifest lists its type and that one of the service's routes
/// answers `PUT` on a resource of that type in a resource group. It doesn't read the name or
/// create the resource.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DefaultResource {
    /// The resource's type below the manifest's namespace, one of its `resource_types`, such as
    /// `vaults`.
    pub resource_type: &'static str,
    /// The resource's name.
    pub name: &'static str,
}

/// Checks each service's manifest against the types its own routes serve.
pub(super) fn check(
    manifests: &[(&'static str, Manifest)],
    types: &ResourceTypes,
) -> Result<(), RegistryError> {
    for &(service, manifest) in manifests {
        let namespace = manifest.namespace;
        for resource_type in manifest.resource_types {
            let name = format!("{namespace}/{}", resource_type.name);
            if !types.served().any(|entry| {
                entry.service == service && entry.resource_type.eq_ignore_ascii_case(&name)
            }) {
                return Err(RegistryError::new(format!(
                    "The service '{service}' lists the resource type '{name}' in its manifest, but none of its routes serves it. Add the type's routes or remove it from the manifest."
                )));
            }
        }
        if let Some(default) = manifest.default_resource {
            let name = format!("{namespace}/{}", default.resource_type);
            if !manifest
                .resource_types
                .iter()
                .any(|listed| listed.name.eq_ignore_ascii_case(default.resource_type))
            {
                return Err(RegistryError::new(format!(
                    "The service '{service}' declares a default resource of type '{name}', but its manifest doesn't list that type. Add the type to the manifest or remove the default resource."
                )));
            }
            if types
                .find(&name, Scope::ResourceGroup, Target::Resource, &Method::PUT)
                .is_none_or(|entry| entry.service != service)
            {
                return Err(RegistryError::new(format!(
                    "The service '{service}' declares a default resource of type '{name}', but none of its routes answers PUT on one in a resource group. Add the PUT route or remove the default resource."
                )));
            }
        }
    }
    Ok(())
}
