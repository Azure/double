//! Narrow read-only directory contracts used by the authority.

use std::sync::Arc;

use serde_json::Value;

/// The public certificate data needed for client assertion verification.
#[derive(Debug, Clone)]
pub struct KeyCredential {
    /// The caller-chosen key identifier.
    pub key_id: String,
    /// The certificate usage.
    pub usage: String,
    /// The DER-encoded public certificate.
    pub der: Vec<u8>,
    /// The SHA-1 certificate thumbprint.
    pub sha1_thumbprint: [u8; 20],
}

/// Read-only access to tenants.
pub trait DirectoryRead: Send + Sync {
    /// The tenant type.
    type Tenant: TenantRead;
    /// Finds a tenant by ID.
    fn tenant(&self, id: &str) -> Option<Arc<Self::Tenant>>;
    /// Finds a tenant by verified domain.
    fn tenant_by_domain(&self, name: &str) -> Option<Arc<Self::Tenant>>;
}

/// Read-only access to one Graph-shaped tenant.
pub trait TenantRead: Send + Sync {
    /// The tenant type returned for guest home relationships.
    type Tenant: TenantRead;
    /// Reads the tenant's Graph object.
    fn graph(&self) -> &Value;
    /// Reads a user by ID.
    fn user(&self, id: &str) -> Option<Value>;
    /// Reads a user by principal name.
    fn user_by_principal_name(&self, upn: &str) -> Option<Value>;
    /// Reads a user's password.
    fn password(&self, user_id: &str) -> Option<String>;
    /// Reads a guest user's home tenant.
    fn home_tenant(&self, user_id: &str) -> Option<Arc<Self::Tenant>>;
    /// Reads an application by app ID.
    fn application_by_app_id(&self, app_id: &str) -> Option<Value>;
    /// Verifies an application secret at an optional scenario time.
    fn verify_client_secret(&self, app_id: &str, secret: &str, now: Option<&str>) -> bool;
    /// Reads an application's public key credentials.
    fn key_credentials(&self, app_id: &str) -> Vec<KeyCredential>;
    /// Reads a service principal by app ID.
    fn service_principal_by_app_id(&self, app_id: &str) -> Option<Value>;
    /// Reads a service principal by name.
    fn service_principal_by_name(&self, name: &str) -> Option<Value>;
    /// Reads direct and transitive app-role assignments.
    fn app_role_assignments_for(&self, principal_id: &str, resource_id: &str) -> Vec<Value>;
    /// Reads delegated grants for a service principal.
    fn grants_for(&self, client_sp_id: &str) -> Vec<Value>;
    /// Reads transitive groups for an object.
    fn transitive_groups(&self, object_id: &str) -> Vec<Value>;
}
