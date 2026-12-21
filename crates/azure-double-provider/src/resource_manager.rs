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
