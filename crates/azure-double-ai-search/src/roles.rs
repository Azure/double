//! The roles the search service grants, and what each one allows.
//!
//! [Connect using roles](https://learn.microsoft.com/azure/search/search-security-rbac) says what
//! each role is for, and
//! [Azure built-in roles](https://learn.microsoft.com/azure/role-based-access-control/built-in-roles/ai-machine-learning)
//! gives its name, its ID, and its actions. Azure Double has no role assignments, so the service
//! carries its own grants: each gives one user, group, or service principal of the service's
//! tenant one or more roles.

use azure_double_directory::{Collection, Tenant};

/// What an operation does, which a role allows or not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Action {
    /// Reads or lists index definitions.
    ReadIndexes,
    /// Creates an index.
    WriteIndexes,
    /// Deletes an index.
    DeleteIndexes,
    /// Reads, counts, or searches documents.
    ReadDocuments,
    /// Changes documents.
    WriteDocuments,
}

impl Action {
    /// The action's name in Azure.
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::ReadIndexes => "Microsoft.Search/searchServices/indexes/read",
            Self::WriteIndexes => "Microsoft.Search/searchServices/indexes/write",
            Self::DeleteIndexes => "Microsoft.Search/searchServices/indexes/delete",
            Self::ReadDocuments => "Microsoft.Search/searchServices/indexes/documents/read",
            Self::WriteDocuments => "Microsoft.Search/searchServices/indexes/documents/write",
        }
    }
}

/// A built-in role for the search service's data plane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Role {
    /// Manages indexes, and doesn't read or change their documents.
    ServiceContributor,
    /// Reads and changes documents, and doesn't manage indexes.
    IndexDataContributor,
    /// Only reads documents.
    IndexDataReader,
}

impl Role {
    pub(crate) const ALL: [Self; 3] = [
        Self::ServiceContributor,
        Self::IndexDataContributor,
        Self::IndexDataReader,
    ];

    /// The role's name in Azure.
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::ServiceContributor => "Search Service Contributor",
            Self::IndexDataContributor => "Search Index Data Contributor",
            Self::IndexDataReader => "Search Index Data Reader",
        }
    }

    /// The role definition's ID, the same in every subscription.
    const fn id(self) -> &'static str {
        match self {
            Self::ServiceContributor => "7ca78c08-252a-4471-8644-bb5ff32d4ba0",
            Self::IndexDataContributor => "8ebe5a00-799e-43f5-93ac-243d3dce84a7",
            Self::IndexDataReader => "1407120a-92aa-4202-b7e9-c0e197c71c8f",
        }
    }

    /// The role that `text` names or whose ID it is, in any letter case.
    pub(crate) fn find(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|role| {
            text.eq_ignore_ascii_case(role.name()) || text.eq_ignore_ascii_case(role.id())
        })
    }

    /// Whether the role holds `action`.
    const fn allows(self, action: Action) -> bool {
        match action {
            Action::ReadIndexes | Action::WriteIndexes | Action::DeleteIndexes => {
                matches!(self, Self::ServiceContributor)
            }
            Action::ReadDocuments => !matches!(self, Self::ServiceContributor),
            Action::WriteDocuments => matches!(self, Self::IndexDataContributor),
        }
    }
}

/// Who may use the service with a Microsoft Entra token: principals of one tenant, by their roles.
#[derive(Clone, Debug)]
pub(crate) struct Access {
    /// The ID of the tenant the service belongs to.
    pub(crate) tenant: String,
    /// The object ID, in lowercase, and the roles of each grant.
    pub(crate) grants: Vec<(String, Vec<Role>)>,
}

impl Access {
    /// Whether a grant to `object`, or to a group of `tenant` it is in directly or through other
    /// groups, holds `action`. Azure role assignments to a group
    /// [apply the same way](https://learn.microsoft.com/azure/role-based-access-control/overview).
    pub(crate) fn allows(&self, tenant: &Tenant, object: &str, action: Action) -> bool {
        let groups = tenant.transitive_groups(object);
        self.grants.iter().any(|(principal, roles)| {
            roles.iter().any(|role| role.allows(action))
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

/// Whether a service of `tenant` can grant `object` a role: a caller or a group.
pub(crate) fn is_grantee(tenant: &Tenant, object: &str) -> bool {
    is_caller(tenant, object) || tenant.resource(Collection::Groups, object).is_some()
}

#[cfg(test)]
mod tests {
    use super::{Action, Role};

    #[test]
    fn a_role_is_found_by_its_name_or_id_in_any_case() {
        for role in Role::ALL {
            assert_eq!(Role::find(&role.name().to_lowercase()), Some(role));
            assert_eq!(Role::find(&role.id().to_uppercase()), Some(role));
        }
        assert_eq!(Role::find("Contributor"), None);
    }

    #[test]
    fn a_role_manages_indexes_or_uses_their_documents() {
        for (action, allowed) in [
            (Action::ReadIndexes, vec![Role::ServiceContributor]),
            (Action::WriteIndexes, vec![Role::ServiceContributor]),
            (Action::DeleteIndexes, vec![Role::ServiceContributor]),
            (
                Action::ReadDocuments,
                vec![Role::IndexDataContributor, Role::IndexDataReader],
            ),
            (Action::WriteDocuments, vec![Role::IndexDataContributor]),
        ] {
            let roles: Vec<Role> = Role::ALL
                .into_iter()
                .filter(|role| role.allows(action))
                .collect();
            assert_eq!(roles, allowed, "{action:?}");
        }
    }
}
