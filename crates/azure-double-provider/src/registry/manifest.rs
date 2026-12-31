//! The provider manifest: the part of a provider's Resource Manager control plane that its routes
//! can't say. Resource Manager reads each type's scope, methods and API versions from the routes
//! and the access they declare, so a manifest repeats none of them.
//!
//! A service hands its manifest to the registry with
//! [`Declaration::manifest`](super::Declaration::manifest).
//! [`Registry::start`](super::Registry::start) checks each running service's manifest against the
//! [`ResourceTypes`] that the routes serve, and refuses one that disagrees with them.

use http::Method;

use super::{RegistryError, ResourceTypes, Scope, Target};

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
