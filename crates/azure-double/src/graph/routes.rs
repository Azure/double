//! Microsoft Graph's routes, with the query options and the caller check of each.

use azure_double_provider::routes;

use super::query::{DIRECTORY_FIELDS, SERVICE_PRINCIPAL_FIELDS, Scope};

routes! {
    /// A request that Graph serves, with the object's ID from its path.
    #[derive(Clone, Copy, Debug)]
    pub(super) enum GraphRoute<'p> on Graph {
        #[route(GET, "/v1.0/users")]
        Users = "users",
        #[route(GET, "/v1.0/groups")]
        Groups = "groups",
        #[route(GET, "/v1.0/users/{id}")]
        User { id } = "user",
        #[route(GET, "/v1.0/groups/{id}")]
        Group { id } = "group",
        #[route(GET, "/v1.0/directoryObjects/{id}")]
        Object { id } = "object",
        #[route(GET, "/v1.0/servicePrincipals")]
        ServicePrincipals = "service-principals",
        #[route(GET, "/v1.0/servicePrincipals/{id}")]
        ServicePrincipal { id } = "service-principal",
        #[route(GET, "/v1.0/servicePrincipals(appId={id})")]
        ServicePrincipalApp { id } = "service-principal-app",
        #[route(GET, "/v1.0/me")]
        Me = "me",
        #[route(GET, "/v1.0/me/memberOf")]
        MeMember = "me-member",
        #[route(POST, "/v1.0/me/checkMemberGroups")]
        MeCheck = "me-check",
        #[route(POST, "/v1.0/me/getMemberGroups")]
        MeGet = "me-get",
        #[route(GET, "/v1.0/users/{id}/memberOf")]
        UserMember { id } = "user-member",
        #[route(GET, "/v1.0/users/{id}/transitiveMemberOf")]
        UserTransitive { id } = "user-transitive",
        #[route(GET, "/v1.0/groups/{id}/memberOf")]
        GroupMember { id } = "group-member",
        #[route(GET, "/v1.0/groups/{id}/transitiveMemberOf")]
        GroupTransitive { id } = "group-transitive",
        #[route(POST, "/v1.0/users/{id}/checkMemberGroups")]
        UserCheck { id } = "user-check",
        #[route(POST, "/v1.0/groups/{id}/checkMemberGroups")]
        GroupCheck { id } = "group-check",
        #[route(POST, "/v1.0/directoryObjects/{id}/checkMemberGroups")]
        ObjectCheck { id } = "object-check",
        #[route(POST, "/v1.0/users/{id}/getMemberGroups")]
        UserGet { id } = "user-get",
        #[route(POST, "/v1.0/groups/{id}/getMemberGroups")]
        GroupGet { id } = "group-get",
        #[route(POST, "/v1.0/directoryObjects/{id}/getMemberGroups")]
        ObjectGet { id } = "object-get",
    }
}

/// The query options that `route` takes.
pub(super) fn scope(route: GraphRoute<'_>) -> Scope {
    match route {
        GraphRoute::ServicePrincipals => Scope::Collection(SERVICE_PRINCIPAL_FIELDS),
        GraphRoute::Users
        | GraphRoute::Groups
        | GraphRoute::MeMember
        | GraphRoute::UserMember { .. }
        | GraphRoute::UserTransitive { .. }
        | GraphRoute::GroupMember { .. }
        | GraphRoute::GroupTransitive { .. } => Scope::Collection(DIRECTORY_FIELDS),
        GraphRoute::User { .. }
        | GraphRoute::Group { .. }
        | GraphRoute::Object { .. }
        | GraphRoute::ServicePrincipal { .. }
        | GraphRoute::ServicePrincipalApp { .. }
        | GraphRoute::Me => Scope::Single,
        GraphRoute::MeCheck
        | GraphRoute::MeGet
        | GraphRoute::UserCheck { .. }
        | GraphRoute::GroupCheck { .. }
        | GraphRoute::ObjectCheck { .. }
        | GraphRoute::UserGet { .. }
        | GraphRoute::GroupGet { .. }
        | GraphRoute::ObjectGet { .. } => Scope::None,
    }
}

/// Whether `route` checks the caller while it answers: a service principal read compares the
/// caller with what it finds, and a `/me` route refuses an app-only token whatever its roles.
/// Every other route denies a caller limited to its own service principal before it answers.
pub(super) fn checks_caller(route: GraphRoute<'_>) -> bool {
    match route {
        GraphRoute::ServicePrincipals
        | GraphRoute::ServicePrincipal { .. }
        | GraphRoute::ServicePrincipalApp { .. }
        | GraphRoute::Me
        | GraphRoute::MeMember
        | GraphRoute::MeCheck
        | GraphRoute::MeGet => true,
        GraphRoute::Users
        | GraphRoute::Groups
        | GraphRoute::User { .. }
        | GraphRoute::Group { .. }
        | GraphRoute::Object { .. }
        | GraphRoute::UserMember { .. }
        | GraphRoute::UserTransitive { .. }
        | GraphRoute::GroupMember { .. }
        | GraphRoute::GroupTransitive { .. }
        | GraphRoute::UserCheck { .. }
        | GraphRoute::GroupCheck { .. }
        | GraphRoute::ObjectCheck { .. }
        | GraphRoute::UserGet { .. }
        | GraphRoute::GroupGet { .. }
        | GraphRoute::ObjectGet { .. } => false,
    }
}
