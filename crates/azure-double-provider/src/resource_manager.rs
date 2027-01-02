//! Resource Manager's in-process contract: the [`Access`] a route declares to put itself behind
//! Resource Manager's checks, the [`Admission`] that runs those checks once, and the
//! [`ResourceManager`] a provider calls to send a request to another provider's route without a
//! socket, as the deployment engine does for each resource in a template.
//!
//! A route that declares no access keeps its own checks, and the server answers it exactly as
//! before. The design is
//! [Dispatch through Resource Manager](https://github.com/Azure/double/blob/main/docs/design/arm-control-plane.md#dispatch-through-resource-manager).

use std::fmt;
use std::sync::Arc;

use crate::http::{Method, StatusCode};
use crate::registry::Handle;
use crate::serde_json::json;
use crate::{Bytes, Call, Principal, Response};

/// What a route declares to put itself behind Resource Manager's checks.
///
/// The checks run before the route's handler, once, for a request from a client and for a
/// dispatched one alike.
#[derive(Clone, Copy, Debug)]
pub struct Access {
    /// The Azure role-based access control action the route performs, such as
    /// `Microsoft.KeyVault/vaults/write`, which Resource Manager asks the authorization point for.
    pub action: &'static str,
    /// The api-versions the route serves. Resource Manager answers a request for another version
    /// with [`Access::unsupported_version`] and never calls the handler.
    pub api_versions: &'static [&'static str],
    /// The provider's answer to a request whose api-version the route doesn't serve, written with
    /// its service's status, code and message. It receives every `api-version` the request sent:
    /// none when it sent none, and more than one when it repeated the field.
    pub unsupported_version: fn(&[&str]) -> Response,
}

/// The values of the `api-version` fields in `query`, in the order sent.
///
/// A field counts with or without a value: `api-version` alone sends an empty one. Only the
/// literal name counts, so a field whose name is percent-encoded isn't one of them. [`Admission`]
/// and the route's handler read the version this way, so both read the same one.
#[must_use]
pub fn api_versions(query: &str) -> Vec<&str> {
    query
        .split('&')
        .map(|field| field.split_once('=').unwrap_or((field, "")))
        .filter_map(|(name, value)| (name == "api-version").then_some(value))
        .collect()
}

/// Runs Resource Manager's checks for a route that declares [`Access`].
///
/// The checks are the api-version, the caller's token, the authorization point, and the scope, in
/// that order. The Resource Manager service offers them under [`ADMISSION`], and the server asks
/// them before such a route's handler.
pub trait Admission: fmt::Debug + Send + Sync {
    /// Checks `call` for the route's `access`. `template` is the route's path template, from which
    /// Resource Manager builds the resource ID that the authorization point decides the route's
    /// action on. `dispatched` is the caller of a dispatched call, which skips the token check; a
    /// request from a client passes `None`.
    ///
    /// # Errors
    ///
    /// Returns the answer of the first check that fails, which the server sends instead of
    /// calling the handler.
    fn admit(
        &self,
        call: &Call<'_>,
        access: &Access,
        template: &str,
        dispatched: Option<Principal>,
    ) -> Result<Principal, Response>;
}

/// The [`Admission`] the Resource Manager service offers.
pub const ADMISSION: Handle<Arc<dyn Admission>> = Handle::new("arm.admission");

/// A request a provider sends through Resource Manager in-process, as `principal`.
#[derive(Debug)]
pub struct Dispatch<'a> {
    /// The method, such as `PUT`.
    pub method: Method,
    /// The path and query on the Resource Manager host, such as
    /// `/subscriptions/{id}/resourceGroups/{name}/providers/Microsoft.KeyVault/vaults/{name}?api-version=2026-05-15`.
    pub path_and_query: &'a str,
    /// The caller the request runs as, which Resource Manager's checks authorize in place of a
    /// token.
    pub principal: Principal,
    /// The request body.
    pub body: Bytes,
    /// The `If-Match` header to send, if any.
    pub if_match: Option<&'a str>,
}

/// Resource Manager as a provider reaches it in-process, through
/// [`Call::resource_manager`](crate::Call::resource_manager).
pub trait ResourceManager: fmt::Debug + Send + Sync {
    /// Sends `dispatch` to the route on the Resource Manager host that serves it, and returns that
    /// route's answer unchanged. The request passes the same interceptors, such as fault rules,
    /// as a request on the Resource Manager listener, and Resource Manager's checks for a route
    /// that declares [`Access`], with the dispatched principal as the caller. It runs on the
    /// calling thread, which can be one the provider started after its handler returned. A
    /// dispatch that starts once the server has stopped answers `503 ServerStopping` without
    /// reaching a route.
    fn dispatch(&self, dispatch: Dispatch<'_>) -> Response;
}

/// The Resource Manager of a [`Call`] built without the server, such as in a provider's unit test.
///
/// It reaches no route, so each dispatch answers `501 NotImplemented`.
#[derive(Clone, Copy, Debug, Default)]
pub struct Unreachable;

impl ResourceManager for Unreachable {
    fn dispatch(&self, dispatch: Dispatch<'_>) -> Response {
        crate::response::json(
            StatusCode::NOT_IMPLEMENTED,
            &json!({"error": {"code": "NotImplemented", "message": format!(
                "No Resource Manager serves this call, so {} {} isn't dispatched.",
                dispatch.method, dispatch.path_and_query
            )}}),
        )
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::Dispatch;
    use crate::http::{Method, StatusCode};
    use crate::{Bytes, Call, Gate, Origins, Principal, Request, Standard};

    /// A call built without the server reaches no route: each dispatch through its Resource
    /// Manager answers `501 NotImplemented`, naming the method and the path.
    #[test]
    fn a_call_built_without_the_server_answers_a_dispatch_with_501() {
        let request = Request::new(Bytes::new());
        let origins = Origins::default();
        let gate = Gate::new(Arc::new(Standard));
        let call = Call::new("a-route", &[], &request, &origins, &gate);

        let answer = call.resource_manager.dispatch(Dispatch {
            method: Method::PUT,
            path_and_query: "/subscriptions/s/resourceGroups/g?api-version=2025-04-01",
            principal: Principal::verified("caller".to_owned(), None),
            body: Bytes::new(),
            if_match: None,
        });

        assert_eq!(answer.status(), StatusCode::NOT_IMPLEMENTED);
        let body: serde_json::Value = serde_json::from_slice(answer.body()).expect("a JSON body");
        assert_eq!(body["error"]["code"], "NotImplemented");
        assert_eq!(
            body["error"]["message"],
            "No Resource Manager serves this call, so PUT \
             /subscriptions/s/resourceGroups/g?api-version=2025-04-01 isn't dispatched."
        );
    }
}
