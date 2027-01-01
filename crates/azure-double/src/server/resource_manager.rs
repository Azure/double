//! Calls a provider's route, for a request from a listener and for one a provider dispatches
//! through Resource Manager in-process. A route that declares [`Access`] passes Resource Manager's
//! checks first, and its handler receives the admitted caller; any other route's handler receives
//! the call as before.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Weak};
use std::time::Duration;

use azure_double_provider::http::header::IF_MATCH;
use azure_double_provider::http::{HeaderMap, Method, Request, StatusCode};
use azure_double_provider::resources::Resources;
use azure_double_provider::response::json;
use azure_double_provider::serde_json::json as value;
use azure_double_provider::{
    Admission, Authorizer, Call, Dispatch, Gate, Host, Origins, Principal, Provider,
    ResourceManager, Response,
};

use super::respond;
use super::routes::{Found, Routes};
use crate::faults::FaultName;
use crate::management::Catalog;

/// What a provider call needs, shared by every listener and every dispatched call.
pub(super) struct Dispatcher {
    pub(super) routes: Routes,
    /// Every provider, in the order their interceptors are asked.
    pub(super) providers: Vec<Arc<dyn Provider>>,
    /// The management operations and the roster of services, which says whether a service that
    /// isn't running declares a host.
    pub(super) catalog: Catalog,
    pub(super) origins: Arc<Origins>,
    /// The one authorization point, which each provider call reaches through its gate.
    pub(super) authorizer: Arc<dyn Authorizer>,
    /// The instance's resource index, which each gate asks about Resource Manager writes.
    pub(super) resources: Resources,
    /// Resource Manager's checks, when the Resource Manager service runs.
    pub(super) admission: Option<Arc<dyn Admission>>,
    /// The dispatcher itself, which the Resource Manager of each call reaches without keeping it
    /// alive.
    pub(super) this: Weak<Dispatcher>,
    /// Whether the server has stopped, which it marks once its connections have drained. A
    /// dispatch that starts after that, or whose latency hold ends after it, reaches no
    /// interceptor or route.
    pub(super) stopped: AtomicBool,
}

impl std::fmt::Debug for Dispatcher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Dispatcher").finish_non_exhaustive()
    }
}

impl Dispatcher {
    /// Calls the route `id` of `provider`, whose path template is `template`, with the segments
    /// `params` captured, for `request`, on the calling thread. A route that declares access first
    /// passes Resource Manager's checks, with `dispatched` as the caller of a dispatched call, and
    /// its handler receives the admitted caller in [`Call::admitted`]. A route that declares none
    /// receives the call as before.
    pub(super) fn call(
        &self,
        provider: &dyn Provider,
        id: &'static str,
        template: &str,
        params: &[(&'static str, String)],
        request: &azure_double_provider::Request,
        dispatched: Option<Principal>,
    ) -> Response {
        let gate = Gate::new(Arc::clone(&self.authorizer)).with_resources(self.resources.clone());
        let reach = Reach {
            dispatcher: Weak::clone(&self.this),
        };
        let call = Call::new(id, params, request, &self.origins, &gate)
            .with_resource_manager(Arc::new(reach));
        let Some(access) = provider.access(&call) else {
            return provider.handle(&call);
        };
        let Some(admission) = &self.admission else {
            return without_resource_manager(request.method(), request.uri().path());
        };
        match admission.admit(&call, &access, template, dispatched) {
            Ok(principal) => provider.handle(&call.with_admitted(principal)),
            Err(refused) => refused,
        }
    }

    /// The answer of the first provider, in order, that intercepts a request for `host`, such as
    /// a fault rule, for a request from a listener and a dispatched one alike.
    pub(super) fn intercept(
        &self,
        host: Host,
        method: &Method,
        path: &str,
        headers: &HeaderMap,
    ) -> Option<Response> {
        self.providers
            .iter()
            .find_map(|provider| provider.intercept(host, method, path, headers))
    }

    /// How long the first provider, in order, that holds a request for `host` holds it, such as
    /// a latency fault rule, for a request from a listener and a dispatched one alike.
    pub(super) fn delay(
        &self,
        host: Host,
        method: &Method,
        path: &str,
        headers: &HeaderMap,
    ) -> Option<Duration> {
        self.providers
            .iter()
            .find_map(|provider| provider.delay(host, method, path, headers))
    }

    /// The answer to a request for `host` that no route serves, for a request from a listener and
    /// a dispatched one alike: `503 ServiceNotStarted` when no running service serves `host` and
    /// one that isn't running declares it, and otherwise `501 NotImplemented`.
    pub(super) fn unrouted(&self, host: Host, method: &Method, path: &str) -> Response {
        match self.catalog.roster().not_started_on(host) {
            Some(service) => respond::service_not_started(&service.message()),
            None => respond::not_implemented(method, path),
        }
    }
}

impl Dispatcher {
    /// Marks the server stopped: from now on, each dispatch that starts, or whose latency hold
    /// ends, answers `503 ServerStopping` without reaching an interceptor or a route. A dispatch
    /// already past those points goes on to its route.
    pub(super) fn stop(&self) {
        self.stopped.store(true, Ordering::Release);
    }

    /// Whether the server has stopped.
    fn has_stopped(&self) -> bool {
        self.stopped.load(Ordering::Acquire)
    }

    /// Sends `dispatch` through the interceptors to the route on the Resource Manager host that
    /// serves it, on the calling thread, unless the server has stopped, before the dispatch or
    /// while a latency rule held it.
    fn dispatch(&self, dispatch: Dispatch<'_>) -> Response {
        if self.has_stopped() {
            return stopping(&dispatch.method, dispatch.path_and_query);
        }
        let mut request = Request::builder()
            .method(dispatch.method.clone())
            .uri(dispatch.path_and_query);
        if let Some(tag) = dispatch.if_match {
            request = request.header(IF_MATCH, tag);
        }
        let Ok(request) = request.body(dispatch.body) else {
            return invalid(&dispatch.method, dispatch.path_and_query);
        };
        let path = request.uri().path();
        if let Some(wait) = self.delay(
            Host::ResourceManager,
            request.method(),
            path,
            request.headers(),
        ) {
            // A dispatch runs on the thread of the provider that asked for it, never on a
            // listener's, and holds no lock, so dispatches held at the same time wait side by side.
            std::thread::sleep(wait);
            if self.has_stopped() {
                return stopping(request.method(), dispatch.path_and_query);
            }
        }
        let intercepted = self.intercept(
            Host::ResourceManager,
            request.method(),
            path,
            request.headers(),
        );
        if let Some(mut intercepted) = intercepted {
            // The fault's name marks the answer for the request log, which records only requests
            // that arrive on a listener.
            intercepted.extensions_mut().remove::<FaultName>();
            return intercepted;
        }
        match self
            .routes
            .find(Host::ResourceManager, request.method(), path)
        {
            Found::Route {
                provider,
                id,
                template,
                params,
                ..
            } => self.call(
                &*provider,
                id,
                template,
                &params,
                &request,
                Some(dispatch.principal),
            ),
            Found::OtherMethods(methods) => respond::method_not_allowed(&methods),
            Found::Nothing => self.unrouted(Host::ResourceManager, request.method(), path),
        }
    }
}

/// Resource Manager as one provider call reaches it. The provider can keep it after its handler
/// returns and dispatch from any thread. It reaches the dispatcher without keeping it alive, so
/// the providers the dispatcher holds never keep it, or themselves, alive.
#[derive(Debug)]
struct Reach {
    dispatcher: Weak<Dispatcher>,
}

impl ResourceManager for Reach {
    fn dispatch(&self, dispatch: Dispatch<'_>) -> Response {
        match self.dispatcher.upgrade() {
            Some(dispatcher) => dispatcher.dispatch(dispatch),
            None => stopping(&dispatch.method, dispatch.path_and_query),
        }
    }
}

/// Azure Double's `503` for a dispatch once the server has stopped.
fn stopping(method: &Method, path_and_query: &str) -> Response {
    json(
        StatusCode::SERVICE_UNAVAILABLE,
        &value!({"error": {"code": "ServerStopping", "message": format!(
            "Azure Double is stopping, so it doesn't dispatch {method} {path_and_query}."
        )}}),
    )
}

/// Azure Double's `501` for a route that declares access while the Resource Manager service,
/// which runs the checks, doesn't run.
fn without_resource_manager(method: &Method, path: &str) -> Response {
    json(
        StatusCode::NOT_IMPLEMENTED,
        &value!({"error": {"code": "NotImplemented", "message": format!(
            "Azure Double serves {method} {path} only with the arm service, which isn't running."
        )}}),
    )
}

/// Azure Double's `400` for a dispatch whose method, path or `If-Match` can't form a request.
fn invalid(method: &Method, path_and_query: &str) -> Response {
    json(
        StatusCode::BAD_REQUEST,
        &value!({"error": {"code": "InvalidDispatch", "message": format!(
            "Azure Double can't form a request from the dispatch of {method} {path_and_query}."
        )}}),
    )
}

#[cfg(test)]
mod tests;
