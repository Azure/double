//! Resource Manager as a provider reaches it in-process: the [`ResourceManager`] a provider calls
//! to send a request to another provider's route on the Resource Manager host without a socket,
//! as the deployment engine does for each resource in a template.
//!
//! The design is
//! [Provider dispatch through Resource Manager](https://github.com/Azure/double/blob/main/docs/design/arm-provider-dispatch.md).

use std::fmt;

use crate::http::{Method, StatusCode};
use crate::serde_json::json;
use crate::{Bytes, Response};

/// A request a provider sends through Resource Manager in-process.
#[derive(Debug)]
pub struct Dispatch<'a> {
    /// The method, such as `PUT`.
    pub method: Method,
    /// The path and query on the Resource Manager host, such as
    /// `/subscriptions/{id}/resourceGroups/{name}/providers/Microsoft.KeyVault/vaults/{name}?api-version=2026-05-15`.
    pub path_and_query: &'a str,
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
    /// as a request on the Resource Manager listener, and runs on the calling thread.
    fn dispatch(&self, dispatch: Dispatch<'_>) -> Response;
}

/// The Resource Manager of a [`Call`](crate::Call) built without the server, such as in a
/// provider's unit test.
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
    use crate::{Bytes, Call, Gate, Origins, Request, Standard};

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
