//! The resource and permissions a delegated scope request names, and whether consent covers them.
//!
//! The Microsoft identity platform's scopes and permissions reference
//! (<https://learn.microsoft.com/entra/identity-platform/scopes-oidc>) says a scope without a
//! resource identifier is a Microsoft Graph permission, and that Microsoft Graph also hosts the
//! OIDC sign-in scopes. Microsoft Graph's resource ID comes from the cloud profile, so under Azure
//! Double's own cloud such a scope asks for `graph.<suffix>`.

use azure_double_provider::cloud::CloudProfile;

use super::{TenantRead, text};

/// The sign-in scopes OIDC defines. Microsoft Graph hosts them.
const OIDC_SCOPES: [&str; 4] = ["openid", "profile", "email", "offline_access"];

/// The resource a delegated request is for, and the permissions it asks that resource for.
///
/// A scope without a resource identifier is a permission on `graph`, Microsoft Graph's resource
/// ID as [`CloudProfile::default_scope_resource`] gives it. A request for
/// sign-in scopes alone is a request to Microsoft Graph for them; `offline_access`
/// asks for a refresh token, not a permission. A request naming two resources has none.
pub(super) fn delegated<'a>(scopes: &'a str, graph: &'a str) -> Option<(&'a str, Vec<&'a str>)> {
    let mut resource = None;
    let mut permissions = Vec::new();
    for scope in scopes.split_whitespace() {
        if OIDC_SCOPES.contains(&scope) {
            continue;
        }
        let (name, permission) = scope.rsplit_once('/').unwrap_or((graph, scope));
        if *resource.get_or_insert(name) != name {
            return None;
        }
        permissions.push(permission);
    }
    match resource {
        Some(name) => Some((name, permissions)),
        None if !scopes.trim().is_empty() => Some((
            graph,
            scopes
                .split_whitespace()
                .filter(|scope| *scope != "offline_access")
                .collect(),
        )),
        None => None,
    }
}

/// Whether an imported delegated grant lets the client act for the user on every permission the
/// request names, in `cloud`.
pub(super) fn consented(
    tenant: &impl TenantRead,
    client: &str,
    user: &str,
    scopes: &str,
    cloud: &CloudProfile,
) -> bool {
    let Some((name, requested)) = delegated(scopes, cloud.default_scope_resource()) else {
        return false;
    };
    let Some(resource) = tenant.service_principal_by_name(name) else {
        return false;
    };
    let Some(principal) = tenant.service_principal_by_app_id(client) else {
        return false;
    };
    tenant.grants_for(principal.id()).iter().any(|grant| {
        let graph = grant.graph();
        text(graph, "resourceId") == resource.id()
            && (text(graph, "consentType") == "AllPrincipals" || text(graph, "principalId") == user)
            && requested.iter().all(|scope| {
                text(graph, "scope")
                    .split_whitespace()
                    .any(|allowed| allowed == *scope)
            })
    })
}

#[cfg(test)]
mod tests {
    use super::delegated;

    const GRAPH: &str = "https://graph.microsoft.com";

    #[test]
    fn a_scope_without_a_resource_is_a_graph_permission() {
        assert_eq!(
            delegated("User.Read openid profile offline_access", GRAPH),
            Some(("https://graph.microsoft.com", vec!["User.Read"]))
        );
        assert_eq!(
            delegated("User.Read https://graph.microsoft.com/Mail.Read", GRAPH),
            Some((
                "https://graph.microsoft.com",
                vec!["User.Read", "Mail.Read"]
            ))
        );
    }

    #[test]
    fn sign_in_scopes_alone_ask_graph_for_them() {
        assert_eq!(
            delegated("openid profile offline_access", GRAPH),
            Some(("https://graph.microsoft.com", vec!["openid", "profile"]))
        );
        assert_eq!(
            delegated("openid email", GRAPH),
            Some(("https://graph.microsoft.com", vec!["openid", "email"]))
        );
    }

    #[test]
    fn sign_in_scopes_beside_a_resource_do_not_change_it() {
        assert_eq!(
            delegated(
                "openid profile offline_access api://5f2c/access_as_user",
                GRAPH
            ),
            Some(("api://5f2c", vec!["access_as_user"]))
        );
    }

    #[test]
    fn a_request_names_one_resource_or_none() {
        assert_eq!(
            delegated("api://5f2c/access_as_user User.Read", GRAPH),
            None
        );
        assert_eq!(delegated("", GRAPH), None);
        assert_eq!(delegated("   ", GRAPH), None);
    }
}
