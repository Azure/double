//! Every provider's routes, and the lookup that picks the route a request is for.

use std::sync::Arc;

use azure_double_provider::{Host, Provider, Route};
use hyper::Method;

/// Every provider's routes, read once when the server starts, each with the provider that
/// declares it and the name of that provider's service, if it belongs to one, in the order the
/// providers are listed and then the order each declares them.
pub(super) struct Routes {
    entries: Vec<(Route, Arc<dyn Provider>, Option<&'static str>)>,
}

/// What a request's host, method, and path select.
pub(super) enum Found<'a> {
    /// A route matched; its provider answers the request.
    Route {
        provider: Arc<dyn Provider>,
        /// The name of the provider's service, if it belongs to one.
        service: Option<&'static str>,
        id: &'static str,
        params: Vec<(&'static str, String)>,
    },
    /// The path matches routes on this host, but only for these other methods.
    OtherMethods(Vec<&'a Method>),
    /// No route on this host has this path.
    Nothing,
}

impl Routes {
    /// Reads each provider's routes. `services` names the service of each of the first
    /// providers, in order; a provider past its end belongs to no service.
    pub(super) fn new(providers: &[Arc<dyn Provider>], services: &[&'static str]) -> Self {
        let entries = providers
            .iter()
            .enumerate()
            .flat_map(|(index, provider)| {
                let service = services.get(index).copied();
                provider
                    .routes()
                    .into_iter()
                    .map(|route| (route, Arc::clone(provider), service))
                    .collect::<Vec<_>>()
            })
            .collect();
        Self { entries }
    }

    /// The service whose route [`find`](Self::find) picks for `host`, `method` and `path`, if a
    /// route matches and its provider belongs to a service.
    pub(super) fn service(&self, host: Host, method: &Method, path: &str) -> Option<&'static str> {
        self.entries
            .iter()
            .find(|(route, ..)| {
                route.host == host && route.method == *method && route.capture(path).is_some()
            })
            .and_then(|&(_, _, service)| service)
    }

    /// Finds the first route on `host` whose path template and method match.
    pub(super) fn find(&self, host: Host, method: &Method, path: &str) -> Found<'_> {
        let mut other_methods = Vec::new();
        for (route, provider, service) in
            self.entries.iter().filter(|(route, ..)| route.host == host)
        {
            let Some(params) = route.capture(path) else {
                continue;
            };
            if route.method != *method {
                other_methods.push(&route.method);
                continue;
            }
            return Found::Route {
                provider: Arc::clone(provider),
                service: *service,
                id: route.id,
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
