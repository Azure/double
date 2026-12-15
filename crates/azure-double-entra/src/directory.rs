//! Read-only snapshots of the shared directory.

use std::collections::BTreeSet;
use std::sync::Arc;

use azure_double_directory::{Directory, Resource, Tenant};
use serde_json::{Map, Value};

pub use azure_double_directory::KeyCredential;

/// Read-only access to tenant snapshots.
pub trait DirectoryRead: Send + Sync {
    /// The immutable tenant snapshot.
    type Tenant: TenantRead;
    /// Finds a tenant by ID.
    fn tenant(&self, id: &str) -> Option<Arc<Self::Tenant>>;
    /// Finds a tenant by verified domain.
    fn tenant_by_domain(&self, name: &str) -> Option<Arc<Self::Tenant>>;
    /// Lists every imported tenant.
    fn tenants(&self) -> Vec<Arc<Self::Tenant>>;
}

/// The authority's read surface for one request's tenant snapshot.
pub trait TenantRead: Send + Sync {
    /// The organization's Graph object.
    fn graph(&self) -> &Map<String, Value>;
    /// Finds a user by ID.
    fn user(&self, id: &str) -> Option<&Resource>;
    /// Finds a user by principal name.
    fn user_by_principal_name(&self, upn: &str) -> Option<&Resource>;
    /// Lists every user.
    fn users(&self) -> Vec<&Resource>;
    /// Reads the imported test password.
    fn password(&self, user_id: &str) -> Option<&str>;
    /// Reads the guest's home tenant ID.
    fn home_tenant(&self, user_id: &str) -> Option<&str>;
    /// Finds an application by app ID.
    fn application_by_app_id(&self, app_id: &str) -> Option<&Resource>;
    /// Verifies an imported credential at the request's time.
    fn verify_client_secret(&self, app_id: &str, secret: &str, now: Option<&str>) -> bool;
    /// Reads only public certificate credentials.
    fn key_credentials(&self, app_id: &str) -> Vec<KeyCredential>;
    /// Finds a service principal by app ID.
    fn service_principal_by_app_id(&self, app_id: &str) -> Option<&Resource>;
    /// Finds a service principal by object ID.
    fn service_principal(&self, id: &str) -> Option<&Resource>;
    /// Finds a service principal by a registered name.
    fn service_principal_by_name(&self, name: &str) -> Option<&Resource>;
    /// Reads direct and transitive-group assignments.
    fn app_role_assignments_for(&self, principal_id: &str, resource_id: &str) -> Vec<&Resource>;
    /// Reads delegated grants.
    fn grants_for(&self, client_sp_id: &str) -> Vec<&Resource>;
    /// Reads transitive group IDs.
    fn transitive_groups(&self, object_id: &str) -> BTreeSet<&str>;
}

impl DirectoryRead for Directory {
    type Tenant = Tenant;
    fn tenant(&self, id: &str) -> Option<Arc<Tenant>> {
        self.tenant(id)
    }
    fn tenant_by_domain(&self, name: &str) -> Option<Arc<Tenant>> {
        self.tenant_by_domain(name)
    }
    fn tenants(&self) -> Vec<Arc<Tenant>> {
        self.tenants()
    }
}

impl TenantRead for Tenant {
    fn graph(&self) -> &Map<String, Value> {
        self.resources(azure_double_directory::Collection::Organization)
            .next()
            .expect("a tenant has an organization")
            .graph()
    }
    fn user(&self, id: &str) -> Option<&Resource> {
        self.user(id)
    }
    fn user_by_principal_name(&self, upn: &str) -> Option<&Resource> {
        self.user_by_principal_name(upn)
    }
    fn users(&self) -> Vec<&Resource> {
        self.resources(azure_double_directory::Collection::Users)
            .collect()
    }
    fn password(&self, user_id: &str) -> Option<&str> {
        self.password(user_id)
    }
    fn home_tenant(&self, user_id: &str) -> Option<&str> {
        self.home_tenant(user_id)
    }
    fn application_by_app_id(&self, app_id: &str) -> Option<&Resource> {
        self.application_by_app_id(app_id)
    }
    fn verify_client_secret(&self, app_id: &str, secret: &str, now: Option<&str>) -> bool {
        self.verify_client_secret(app_id, secret, now)
    }
    fn key_credentials(&self, app_id: &str) -> Vec<KeyCredential> {
        self.key_credentials(app_id)
    }
    fn service_principal_by_app_id(&self, app_id: &str) -> Option<&Resource> {
        self.service_principal_by_app_id(app_id)
    }
    fn service_principal(&self, id: &str) -> Option<&Resource> {
        self.resource(azure_double_directory::Collection::ServicePrincipals, id)
    }
    fn service_principal_by_name(&self, name: &str) -> Option<&Resource> {
        self.service_principal_by_name(name)
    }
    fn app_role_assignments_for(&self, principal_id: &str, resource_id: &str) -> Vec<&Resource> {
        self.app_role_assignments_for(principal_id, resource_id)
    }
    fn grants_for(&self, client_sp_id: &str) -> Vec<&Resource> {
        self.grants_for(client_sp_id)
    }
    fn transitive_groups(&self, object_id: &str) -> BTreeSet<&str> {
        self.transitive_groups(object_id)
    }
}
