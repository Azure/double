//! The data roles a store grants, and what each one allows.
//!
//! [Microsoft Entra authorization](https://learn.microsoft.com/en-us/azure/azure-app-configuration/rest-api-authorization-azure-ad)
//! lists each role's actions, and
//! [Azure built-in roles](https://learn.microsoft.com/en-us/azure/role-based-access-control/built-in-roles/integration)
//! gives its name and ID. Azure Double has no role assignments, so a store carries its own grants:
//! each gives one user, group, or service principal of the store's tenant a role on that store.

use azure_double_directory::{Collection, Tenant};

/// A built-in role for the App Configuration data plane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Role {
    /// Reads, writes, and deletes.
    DataOwner,
    /// Only reads.
    DataReader,
}

impl Role {
    const ALL: [Self; 2] = [Self::DataOwner, Self::DataReader];

    /// The role's name in Azure.
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::DataOwner => "App Configuration Data Owner",
            Self::DataReader => "App Configuration Data Reader",
        }
    }

    /// The role definition's ID, the same in every subscription.
    const fn id(self) -> &'static str {
        match self {
            Self::DataOwner => "5ae67dd6-50cb-40e7-96ff-dc2bfa4b606b",
            Self::DataReader => "516239f1-63e1-4d78-a4de-a74fb236a071",
        }
    }

    /// The role that `text` names or whose ID it is, in any letter case.
    pub(crate) fn find(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|role| {
            text.eq_ignore_ascii_case(role.name()) || text.eq_ignore_ascii_case(role.id())
        })
    }

    /// Whether the role holds `action`, a data action on
    /// `Microsoft.AppConfiguration/configurationStores`.
    fn allows(self, action: &str) -> bool {
        match self {
            Self::DataOwner => true,
            Self::DataReader => action.ends_with("/read"),
        }
    }
}

/// Who may use a store with a Microsoft Entra token: principals of one tenant, by their roles.
pub(crate) struct Access {
    /// The ID of the tenant the store belongs to.
    pub(crate) tenant: String,
    /// The object ID, in lowercase, and the role of each grant.
    pub(crate) grants: Vec<(String, Role)>,
}

impl Access {
    /// Whether a grant to `object`, or to a group of `tenant` it is in directly or through other
    /// groups, holds `action`. Azure role assignments to a group
    /// [apply the same way](https://learn.microsoft.com/en-us/azure/role-based-access-control/overview).
    pub(crate) fn allows(&self, tenant: &Tenant, object: &str, action: &str) -> bool {
        let groups = tenant.transitive_groups(object);
        self.grants.iter().any(|(principal, role)| {
            role.allows(action)
                && (principal.eq_ignore_ascii_case(object) || groups.contains(principal.as_str()))
        })
    }
}

/// Whether `object` is the object ID of a user or service principal of `tenant`, which can hold a
/// token.
pub(crate) fn is_caller(tenant: &Tenant, object: &str) -> bool {
    [Collection::Users, Collection::ServicePrincipals]
        .into_iter()
        .any(|collection| tenant.resource(collection, object).is_some())
}

/// Whether a store of `tenant` can grant `object` a role: a caller or a group.
pub(crate) fn is_grantee(tenant: &Tenant, object: &str) -> bool {
    is_caller(tenant, object) || tenant.resource(Collection::Groups, object).is_some()
}

#[cfg(test)]
mod tests {
    use super::Role;

    #[test]
    fn a_role_is_found_by_its_name_or_id_in_any_case() {
        for role in Role::ALL {
            assert_eq!(Role::find(role.name()), Some(role));
            assert_eq!(Role::find(&role.name().to_lowercase()), Some(role));
            assert_eq!(Role::find(&role.id().to_uppercase()), Some(role));
        }
        assert_eq!(Role::find("Contributor"), None);
    }
}
