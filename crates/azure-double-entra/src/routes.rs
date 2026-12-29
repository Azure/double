//! The sign-in authority's routes.

use azure_double_provider::routes;

routes! {
    /// A request that the authority serves, with the tenant or alias from its path.
    #[derive(Clone, Copy, Debug)]
    pub(super) enum SignIn<'p> on Authority {
        #[route(GET, "/{tenant}/v2.0/.well-known/openid-configuration")]
        Discovery { tenant } = "discovery",
        #[route(GET, "/{tenant}/discovery/v2.0/keys")]
        Keys { tenant } = "keys",
        #[route(GET, "/{tenant}/oauth2/v2.0/authorize")]
        #[route(POST, "/{tenant}/oauth2/v2.0/authorize")]
        Authorize { tenant } = "authorize",
        #[route(POST, "/{tenant}/oauth2/v2.0/token")]
        Token { tenant } = "token",
        #[route(GET, "/{tenant}/oauth2/v2.0/logout")]
        Logout { tenant } = "logout",
        #[route(GET, "/common/discovery/instance")]
        Instance = "instance",
        #[route(GET, "/{tenant}/.well-known/openid-configuration")]
        DiscoveryV1 { tenant } = "discovery-v1",
        #[route(GET, "/{tenant}/discovery/keys")]
        KeysV1 { tenant } = "keys-v1",
        // The v1.0 authorize and token endpoints appear in the metadata so that libraries reading
        // it find every required field, but they answer `unsupported_operation`: clients in scope
        // use the v2.0 endpoints.
        #[route(GET, "/{tenant}/oauth2/authorize")]
        #[route(POST, "/{tenant}/oauth2/authorize")]
        AuthorizeV1 { tenant } = "authorize-v1",
        #[route(POST, "/{tenant}/oauth2/token")]
        TokenV1 { tenant } = "token-v1",
    }
}
