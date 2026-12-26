//! Every provider's routes, and the lookup that picks the route a request is for.

use std::sync::Arc;

use azure_double_provider::{Host, Provider, Route};
use hyper::Method;

/// Every provider's routes, read once when the server starts, each with the provider that
/// declares it, in the order the providers are listed and then the order each declares them.
pub(super) struct Routes {
    entries: Vec<(Route, Arc<dyn Provider>)>,
}

/// What a request's host, method, and path select.
pub(super) enum Found<'a> {
    /// A route matched; its provider answers the request.
    Route {
        provider: Arc<dyn Provider>,
        id: &'static str,
        /// The route's path template, from which Resource Manager builds a resource ID.
        template: &'static str,
        params: Vec<(&'static str, String)>,
    },
    /// The path matches routes on this host, but only for these other methods.
    OtherMethods(Vec<&'a Method>),
    /// No route on this host has this path.
    Nothing,
}

impl Routes {
    /// Reads each provider's routes.
    pub(super) fn new(providers: &[Arc<dyn Provider>]) -> Self {
        let entries = providers
            .iter()
            .flat_map(|provider| {
                provider
                    .routes()
                    .into_iter()
                    .map(|route| (route, Arc::clone(provider)))
                    .collect::<Vec<_>>()
            })
            .collect();
        Self { entries }
    }

    /// Finds the first route on `host` whose path template and method match.
    pub(super) fn find(&self, host: Host, method: &Method, path: &str) -> Found<'_> {
        let mut other_methods = Vec::new();
        for (route, provider) in self.entries.iter().filter(|(route, _)| route.host == host) {
            let Some(params) = route.capture(path) else {
                continue;
            };
            if route.method != *method {
                other_methods.push(&route.method);
                continue;
            }
            return Found::Route {
                provider: Arc::clone(provider),
                id: route.id,
                template: route.path,
                params: params
                    .into_iter()
                    .map(|(name, value)| (name, value.to_owned()))
                    .collect(),
            };
        }
        if other_methods.is_empty() {
            Found::Nothing
        } else {
            Found::OtherMethods(other_methods)
        }
    }
}
