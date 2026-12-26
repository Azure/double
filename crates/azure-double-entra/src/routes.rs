//! The sign-in authority's routes, declared once as an enum.
//!
//! Microsoft's [Routerama](https://github.com/microsoft/oxidizer/tree/main/crates/routerama) reads
//! the enum when the crate compiles and writes the code that finds a request's variant. Each
//! `match` on [`SignIn`] lists every route, so the crate doesn't compile while a route has no
//! handler.

#![expect(
    clippy::redundant_field_names,
    reason = "Routerama's generated code writes `tenant: tenant` where Clippy asks for `tenant`"
)]

use azure_double_provider::{Host, Request, Route, http::Method};
use routerama::resolver;

/// Declares the enum in Routerama's own syntax, and `routes`, which lists the same routes for the
/// server. Routerama can't list an enum's routes, so this macro writes both from one declaration.
/// The text after a variant's `=` is the ID of its routes, which the request log shows.
macro_rules! routes {
    (
        $(#[$meta:meta])*
        pub(super) enum $name:ident<$life:lifetime> {
            $(
                $(#[route($method:ident, $path:tt)])+
                $variant:ident $({ $($fields:tt)* })? = $id:literal,
            )*
        }
    ) => {
        #[resolver]
        $(#[$meta])*
        pub(super) enum $name<$life> {
            $(
                $(#[route($method, $path)])+
                $variant $({ $($fields)* })?,
            )*
        }

        /// The routes of the enum, in declaration order.
        pub(super) fn routes() -> Vec<Route> {
            vec![$($(
                Route {
                    method: Method::$method,
                    id: $id,
                    path: $path,
                    host: Host::Authority,
                    operation: None,
                },
            )+)*]
        }
    };
}

routes! {
    /// A request that the authority serves, with the tenant or alias from its path.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(super) enum SignIn<'p> {
        #[route(GET, "/{tenant}/v2.0/.well-known/openid-configuration")]
        Discovery { tenant: &'p str } = "discovery",
        #[route(GET, "/{tenant}/discovery/v2.0/keys")]
        Keys { tenant: &'p str } = "keys",
        #[route(GET, "/{tenant}/oauth2/v2.0/authorize")]
        #[route(POST, "/{tenant}/oauth2/v2.0/authorize")]
        Authorize { tenant: &'p str } = "authorize",
        #[route(POST, "/{tenant}/oauth2/v2.0/token")]
        Token { tenant: &'p str } = "token",
        #[route(GET, "/{tenant}/oauth2/v2.0/logout")]
        Logout { tenant: &'p str } = "logout",
        #[route(GET, "/common/discovery/instance")]
        Instance = "instance",
        #[route(GET, "/{tenant}/.well-known/openid-configuration")]
        DiscoveryV1 { tenant: &'p str } = "discovery-v1",
        #[route(GET, "/{tenant}/discovery/keys")]
        KeysV1 { tenant: &'p str } = "keys",
        // The v1.0 authorize and token endpoints appear in the metadata so that libraries reading
        // it find every required field, but they answer `unsupported_operation`: clients in scope
        // use the v2.0 endpoints.
        #[route(GET, "/{tenant}/oauth2/authorize")]
        #[route(POST, "/{tenant}/oauth2/authorize")]
        AuthorizeV1 { tenant: &'p str } = "authorize-v1",
        #[route(POST, "/{tenant}/oauth2/token")]
        TokenV1 { tenant: &'p str } = "token-v1",
    }
}

impl<'p> SignIn<'p> {
    /// The route that matches the request's method and path, or `None` when no route does.
    pub(super) fn of(request: &'p Request) -> Option<Self> {
        SignIn::resolver()
            .resolve(request.method(), request.uri().path())
            .ok()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use azure_double_directory::Directory;
    use azure_double_provider::{Bytes, Call, Gate, Origins, Provider as _, http::StatusCode};

    use super::{Method, Request, SignIn, routes};
    use crate::Entra;

    fn request(method: Method, path: &str) -> Request {
        azure_double_provider::http::Request::builder()
            .method(method)
            .uri(path)
            .body(Bytes::new())
            .expect("request builds")
    }

    #[test]
    fn each_listed_route_has_its_id_and_resolves_to_its_variant() {
        let tenant = "contoso.com";
        let expected = [
            ("discovery", SignIn::Discovery { tenant }),
            ("keys", SignIn::Keys { tenant }),
            ("authorize", SignIn::Authorize { tenant }),
            ("authorize", SignIn::Authorize { tenant }),
            ("token", SignIn::Token { tenant }),
            ("logout", SignIn::Logout { tenant }),
            ("instance", SignIn::Instance),
            ("discovery-v1", SignIn::DiscoveryV1 { tenant }),
            ("keys", SignIn::KeysV1 { tenant }),
            ("authorize-v1", SignIn::AuthorizeV1 { tenant }),
            ("authorize-v1", SignIn::AuthorizeV1 { tenant }),
            ("token-v1", SignIn::TokenV1 { tenant }),
        ];
        let routes = routes();
        assert_eq!(routes.len(), expected.len());
        for (route, (id, variant)) in routes.into_iter().zip(expected) {
            let path = route.path.replace("{tenant}", tenant);
            let request = request(route.method, &path);
            assert_eq!(route.id, id, "{path}");
            assert_eq!(SignIn::of(&request), Some(variant), "{path}");
        }
    }

    #[test]
    fn the_tenant_keeps_the_characters_the_client_sent() {
        for tenant in ["contoso.com", "Contoso.COM", "a:b", "*", "~", "%20", "%2F"] {
            let request = request(Method::GET, &format!("/{tenant}/discovery/keys"));
            assert_eq!(SignIn::of(&request), Some(SignIn::KeysV1 { tenant }));
        }
    }

    #[test]
    fn a_request_outside_the_list_is_unsupported() {
        let entra = Entra::new(Arc::new(Directory::new()));
        for (method, path) in [
            (Method::GET, "/contoso.com"),
            (Method::GET, "//discovery/keys"),
            (Method::GET, "/contoso.com/discovery/keys/"),
            (Method::GET, "/contoso.com/DISCOVERY/keys"),
            (Method::POST, "/contoso.com/discovery/keys"),
        ] {
            let request = request(method, path);
            assert_eq!(SignIn::of(&request), None, "{path}");
            let (origins, gate) = (Origins::new(Vec::new()), Gate::standard());
            let response = entra.handle(&Call::new("", &[], &request, &origins, &gate));
            assert_eq!(response.status(), StatusCode::BAD_REQUEST, "{path}");
            let body = String::from_utf8_lossy(response.body());
            assert!(body.contains("unsupported_operation"), "{path}: {body}");
        }
    }
}
