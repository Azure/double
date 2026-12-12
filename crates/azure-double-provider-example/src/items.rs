//! The `/example/items/{name}` routes. Their service sends its API version as the `api-version`
//! query parameter, so the template has no version segment and the provider checks the version
//! and answers an unsupported one with its own error.

use azure_double_provider::http::StatusCode;
use azure_double_provider::http::header::{CONTENT_TYPE, HeaderValue, LOCATION, RETRY_AFTER};
use azure_double_provider::{Bytes, Call, Response};
use serde_json::{Value, json};

/// The only `api-version` the routes accept.
const VERSION: &str = "2026-01-01";

/// Answers `GET` with the item's name as captured, still percent-encoded.
pub(crate) fn get(call: &Call<'_>) -> Response {
    if let Err(response) = check_version(call) {
        return response;
    }
    json_response(StatusCode::OK, &json!({ "name": name(call) }))
}

/// Accepts `PUT` as a long-running request: `202` with the `Location` to poll and the
/// `Retry-After` delay in seconds.
pub(crate) fn put(call: &Call<'_>) -> Response {
    if let Err(response) = check_version(call) {
        return response;
    }
    let location = format!("/example/items/{}?api-version={VERSION}", name(call));
    let mut response = Response::new(Bytes::new());
    *response.status_mut() = StatusCode::ACCEPTED;
    let headers = response.headers_mut();
    headers.insert(
        LOCATION,
        HeaderValue::from_str(&location).expect("a request path is valid header text"),
    );
    headers.insert(RETRY_AFTER, HeaderValue::from_static("1"));
    response
}

fn name<'c>(call: &'c Call<'_>) -> &'c str {
    call.param("name").expect("the route captures {name}")
}

fn check_version(call: &Call<'_>) -> Result<(), Response> {
    let version = call
        .request
        .uri()
        .query()
        .into_iter()
        .flat_map(|query| query.split('&'))
        .find_map(|pair| pair.strip_prefix("api-version="));
    match version {
        Some(VERSION) => Ok(()),
        Some(other) => Err(error(
            "UnsupportedApiVersion",
            &format!(
                "The example provider doesn't support api-version '{other}'. Use '{VERSION}'."
            ),
        )),
        None => Err(error(
            "MissingApiVersion",
            "The api-version query parameter is required.",
        )),
    }
}

fn error(code: &str, message: &str) -> Response {
    json_response(
        StatusCode::BAD_REQUEST,
        &json!({ "error": { "code": code, "message": message } }),
    )
}

pub(crate) fn json_response(status: StatusCode, body: &Value) -> Response {
    let mut response = Response::new(Bytes::from(body.to_string()));
    *response.status_mut() = status;
    response
        .headers_mut()
        .insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    response
}
