//! Calls a provider's route, for a request from a listener and for one a provider dispatches
//! through Resource Manager in-process. A dispatched call reaches the route's handler as a request
//! from a client does.

use std::sync::Arc;

use azure_double_provider::http::header::IF_MATCH;
use azure_double_provider::http::{Method, Request, StatusCode};
use azure_double_provider::resources::Resources;
use azure_double_provider::response::json;
use azure_double_provider::serde_json::json as value;
use azure_double_provider::{
    Authorizer, Call, Dispatch, Gate, Host, Origins, Provider, ResourceManager, Response,
};

use super::respond;
use super::routes::{Found, Routes};
use crate::faults::FaultName;

/// What a provider call needs, shared by every listener and every dispatched call.
pub(super) struct Dispatcher {
    pub(super) routes: Routes,
    /// Every provider, in the order their interceptors are asked.
    pub(super) providers: Vec<Arc<dyn Provider>>,
    pub(super) origins: Arc<Origins>,
    /// The one authorization point, which each provider call reaches through its gate.
    pub(super) authorizer: Arc<dyn Authorizer>,
    /// The instance's resource index, which each gate asks about Resource Manager writes.
    pub(super) resources: Resources,
}

impl std::fmt::Debug for Dispatcher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Dispatcher").finish_non_exhaustive()
    }
}

impl Dispatcher {
    /// Calls the route `id` of `provider`, with the segments `params` captured, for `request`, on
    /// the calling thread. The call reaches Resource Manager through this dispatcher.
    pub(super) fn call(
        &self,
        provider: &dyn Provider,
        id: &'static str,
        params: &[(&'static str, String)],
        request: &azure_double_provider::Request,
    ) -> Response {
        let gate = Gate::new(Arc::clone(&self.authorizer)).with_resources(self.resources.clone());
        let call = Call::new(id, params, request, &self.origins, &gate).with_resource_manager(self);
        provider.handle(&call)
    }
}

impl ResourceManager for Dispatcher {
    fn dispatch(&self, dispatch: Dispatch<'_>) -> Response {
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
        let intercepted = self.providers.iter().find_map(|provider| {
            provider.intercept(
                Host::ResourceManager,
                request.method(),
                path,
                request.headers(),
            )
        });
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
                params,
            } => self.call(&*provider, id, &params, &request),
            Found::OtherMethods(methods) => respond::method_not_allowed(&methods),
            Found::Nothing => respond::not_implemented(request.method(), path),
        }
    }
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
