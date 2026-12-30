//! The provider manifest: the part of a provider's Resource Manager control plane that its routes
//! can't say. Resource Manager reads each type's scope, methods and API versions from the routes
//! and the access they declare, so a manifest repeats none of them.
//!
//! A service hands its manifest to the registry with [`Declaration::manifest`](super::Declaration::manifest).

/// One resource provider namespace and the resource types a service serves in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Manifest {
    /// The namespace, such as `Microsoft.KeyVault`.
    pub namespace: &'static str,
    /// The namespace's resource types that the service serves.
    pub resource_types: &'static [ResourceType],
    /// The resource that a fresh environment holds in the default resource group, when the
    /// service supplies one.
    pub default_resource: Option<DefaultResource>,
}

/// What
/// [Providers - Get](https://learn.microsoft.com/rest/api/resources/providers/get) reports about
/// one resource type that its routes can't say.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResourceType {
    /// The type below the namespace, such as `vaults` or `vaults/secrets`.
    pub name: &'static str,
    /// The locations where a resource of the type can be created, by display name, such as
    /// `East US`.
    pub locations: &'static [&'static str],
    /// The `capabilities` string, such as `SupportsTags, SupportsLocation`, or `None` for a type
    /// with none.
    pub capabilities: &'static str,
}

/// A resource in the default resource group.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DefaultResource {
    /// The resource's type below the manifest's namespace, such as `vaults`.
    pub resource_type: &'static str,
    /// The resource's name.
    pub name: &'static str,
}
