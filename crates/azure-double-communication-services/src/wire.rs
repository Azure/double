//! The parts of a data-plane exchange that every operation shares: the API version and the error
//! response.
//!
//! The pinned specification declares only a `default` error response for both operations, with
//! no status code and no error code. So every refusal answers `501 NotImplemented`, which says
//! what Azure Double didn't do and why, instead of an error code that no source shows.

use azure_double_provider::http::{HeaderMap, HeaderValue, StatusCode};
use azure_double_provider::serde_json::json;
use azure_double_provider::{Request, Response, response};

/// The API version that `Azure.Communication.Email` 1.1.0 sends by default,
/// `EmailClientOptions.ServiceVersion.V2025_09_01`, and the version of the pinned specification.
pub(crate) const API_VERSION: &str = "2025-09-01";

/// The error code of every refusal.
const NOT_IMPLEMENTED: &str = "NotImplemented";

/// The answer to a request whose Azure answer no source settles: `501 NotImplemented`. The
/// [common error codes](https://learn.microsoft.com/en-us/rest/api/communication/errorcodes)
/// page gives Communication Services statuses in general, such as `401` for a request that can't be
/// authenticated, but no error code of the email service. The answer has the form that the
/// specification's `default` response declares, the `x-ms-error-code` header and the
/// common-types `ErrorResponse` body, `{"error": {"code", "message"}}`. `message` says what
/// Azure Double didn't do and why.
pub(crate) fn not_implemented(message: &str) -> Response {
    let mut answer = response::json(
        StatusCode::NOT_IMPLEMENTED,
        &json!({"error": {"code": NOT_IMPLEMENTED, "message": message}}),
    );
    answer
        .headers_mut()
        .insert("x-ms-error-code", HeaderValue::from_static(NOT_IMPLEMENTED));
    answer
}

/// The refusal of a request whose `api-version` isn't [`API_VERSION`], or `None` when it is.
/// The specification requires the parameter on both operations.
pub(crate) fn api_version(request: &Request) -> Option<Response> {
    let versions: Vec<&str> = request
        .uri()
        .query()
        .unwrap_or_default()
        .split('&')
        .filter_map(|pair| pair.strip_prefix("api-version="))
        .collect();
    if versions == [API_VERSION] {
        return None;
    }
    Some(not_implemented(&format!(
        "Azure Double serves Communication Services email at api-version={API_VERSION} only, and no Microsoft source documents what Azure answers to another version or a missing one. Send api-version={API_VERSION} exactly once."
    )))
}

/// The value of the header `name`, or an empty string when the request has none or it isn't
/// text.
pub(crate) fn header<'a>(headers: &'a HeaderMap, name: &str) -> &'a str {
    headers
        .get(name)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
}
