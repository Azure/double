//! Every provider's routes, and the lookup that picks the route a request is for.

use std::sync::Arc;

use azure_double_provider::{Host, Provider, Route};
use hyper::Method;

use crate::router::{Match, Router};

/// A route, the provider that declares it, and the name of that provider's service, if it
/// belongs to one.
type Entry = (Route, Arc<dyn Provider>, Option<&'static str>);

/// Every provider's routes, read once when the server starts.
pub(super) struct Routes {
    hosts: Vec<HostRoutes>,
}

/// The routes on one host.
struct HostRoutes {
    host: Host,
    /// The routes, in the order the providers are listed and then the order each declares them.
    entries: Vec<Entry>,
    /// Finds the position in `entries` of the route that a request is for.
    router: Router,
}

/// What a request's host, method, and path select.
pub(super) enum Found<'a> {
    /// A route matched; its provider answers the request.
    Route {
        provider: Arc<dyn Provider>,
        /// The name of the provider's service, if it belongs to one.
        service: Option<&'static str>,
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
    /// Reads each provider's routes. `services` names the service of each of the first
    /// providers, in order; a provider past its end belongs to no service.
    ///
    /// # Errors
    ///
    /// Returns a message that names a route whose path the server can't match.
    pub(super) fn new(
        providers: &[Arc<dyn Provider>],
        services: &[&'static str],
    ) -> Result<Self, String> {
        let mut hosts: Vec<(Host, Vec<Entry>)> = Vec::new();
        for (index, provider) in providers.iter().enumerate() {
            let service = services.get(index).copied();
            for route in provider.routes() {
                let host = route.host;
                let entry = (route, Arc::clone(provider), service);
                match hosts.iter_mut().find(|(known, _)| *known == host) {
                    Some((_, entries)) => entries.push(entry),
                    None => hosts.push((host, vec![entry])),
                }
            }
        }
        let hosts = hosts
            .into_iter()
            .map(|(host, entries)| HostRoutes::new(host, entries))
            .collect::<Result<_, _>>()?;
        Ok(Self { hosts })
    }

    /// The service whose route [`find`](Self::find) picks for `host`, `method` and `path`, if a
    /// route matches and its provider belongs to a service.
    pub(super) fn service(&self, host: Host, method: &Method, path: &str) -> Option<&'static str> {
        match self.find(host, method, path) {
            Found::Route { service, .. } => service,
            Found::OtherMethods(_) | Found::Nothing => None,
        }
    }

    /// Finds the first route on `host` whose path template and method match.
    pub(super) fn find(&self, host: Host, method: &Method, path: &str) -> Found<'_> {
        self.hosts
            .iter()
            .find(|routes| routes.host == host)
            .map_or(Found::Nothing, |routes| routes.find(method, path))
    }
}

impl HostRoutes {
    fn new(host: Host, entries: Vec<Entry>) -> Result<Self, String> {
        // On these hosts, literal text matches in any case, for the reasons in
        // [Routes](https://github.com/Azure/double/blob/main/docs/providers.md#routes).
        let any_case = matches!(host, Host::ResourceManager | Host::DevOps);
        let templates = entries
            .iter()
            .map(|(route, ..)| (route.method.clone(), route.path));
        let router = Router::new(templates, any_case).map_err(|problem| {
            format!(
                "Azure Double can't serve the routes on the {} host: {problem}",
                host.name()
            )
        })?;
        Ok(Self {
            host,
            entries,
            router,
        })
    }

    fn find(&self, method: &Method, path: &str) -> Found<'_> {
        match self.router.find(method, path) {
            Match::Template { index, captured } => {
                let (route, provider, service) = &self.entries[index];
                Found::Route {
                    provider: Arc::clone(provider),
                    service: *service,
                    id: route.id,
                    template: route.path,
                    params: captured
                        .into_iter()
                        .map(|(name, value)| (name, value.to_owned()))
                        .collect(),
                }
            }
            Match::OtherMethods(others) => Found::OtherMethods(
                others
                    .into_iter()
                    .map(|index| &self.entries[index].0.method)
                    .collect(),
            ),
            Match::Nothing => Found::Nothing,
        }
    }
}

#[cfg(test)]
mod tests {
    use azure_double_provider::{Bytes, Call, Response};

    use super::*;

    const RESOURCE_GROUP: &str =
        "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}";

    /// Declares one route, which answers `GET` on this host at this path.
    struct Declares(Host, &'static str);

    impl Provider for Declares {
        #[expect(
            clippy::disallowed_methods,
            reason = "`routes!` takes only a host and a path that are known when the test compiles"
        )]
        fn routes(&self) -> Vec<Route> {
            vec![Route::new("declared", self.0, Method::GET, self.1, None)]
        }

        fn handle(&self, _call: &Call<'_>) -> Response {
            Response::new(Bytes::new())
        }
    }

    /// The values that the route `template` on `host` captures from `path`, or `None` if it
    /// doesn't match.
    fn capture(
        host: Host,
        template: &'static str,
        path: &str,
    ) -> Option<Vec<(&'static str, String)>> {
        let providers: [Arc<dyn Provider>; 1] = [Arc::new(Declares(host, template))];
        let routes = Routes::new(&providers, &[]).expect("the router takes the path");
        match routes.find(host, &Method::GET, path) {
            Found::Route { params, .. } => Some(params),
            Found::OtherMethods(_) | Found::Nothing => None,
        }
    }

    #[test]
    fn a_resource_manager_literal_matches_in_any_case_and_a_captured_value_keeps_its_case() {
        let captured = capture(
            Host::ResourceManager,
            RESOURCE_GROUP,
            "/SUBSCRIPTIONS/Sub-A/resourcegroups/MyGroup",
        );
        assert_eq!(
            captured,
            Some(vec![
                ("subscriptionId", "Sub-A".to_owned()),
                ("resourceGroupName", "MyGroup".to_owned())
            ])
        );
    }

    #[test]
    fn an_azure_devops_literal_matches_in_any_case_and_a_captured_value_keeps_its_case() {
        let captured = capture(
            Host::DevOps,
            "/{organization}/{projectId}/_apis/git/pullRequests/{pullRequestId}",
            "/Fabrikam/Review%20Sandbox/_apis/git/pullrequests/101",
        );
        assert_eq!(
            captured,
            Some(vec![
                ("organization", "Fabrikam".to_owned()),
                ("projectId", "Review%20Sandbox".to_owned()),
                ("pullRequestId", "101".to_owned())
            ])
        );
    }

    #[test]
    fn a_literal_on_another_host_matches_only_its_own_case() {
        let capture = |path| capture(Host::Graph, RESOURCE_GROUP, path);
        assert_eq!(capture("/subscriptions/s/resourcegroups/g"), None);
        assert!(capture("/subscriptions/s/resourceGroups/g").is_some());
    }
}
