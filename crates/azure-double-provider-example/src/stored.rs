//! The `/example/v1.0/stored/{name}` routes on the Resource Manager listener, which create and
//! read items in the store the management operations keep, the way a service's create and read
//! requests change and read its data. Azure Double can run calls to them at the same time, so a
//! test can see that concurrent creates and reads keep every item and that a create can't
//! overwrite an item another create made first.

use azure_double_provider::http::Method;
use azure_double_provider::http::StatusCode;
use azure_double_provider::http::header::{ETAG, HeaderValue};
use azure_double_provider::{Call, Host, Response, Route};
use azure_double_state::{Precondition, Store, Version};
use serde_json::json;

use crate::items::json_response;
use crate::manage::valid_name;

/// The route that creates an item.
pub(crate) const CREATE: &str = "stored-create";

/// The route that reads an item.
pub(crate) const READ: &str = "stored-read";

/// The path both routes share.
const PATH: &str = "/example/v1.0/stored/{name}";

/// The routes, on Resource Manager, that create and read items in the store the management
/// operations keep, so a test can send calls that change and read the provider's data at the same
/// time.
pub(crate) fn routes() -> [Route; 2] {
    [
        Route {
            id: CREATE,
            host: Host::ResourceManager,
            method: Method::PUT,
            path: PATH,
        },
        Route {
            id: READ,
            host: Host::ResourceManager,
            method: Method::GET,
            path: PATH,
        },
    ]
}

/// Creates the item named in the path, with the request body as its value, if it doesn't exist:
/// `201` with the item, `409` when it exists already, or `400` for a name or value that isn't
/// valid.
pub(crate) fn create(items: &Store<String>, call: &Call<'_>) -> Response {
    let name = name(call);
    if !valid_name(name) {
        return invalid(name);
    }
    let Ok(value) = std::str::from_utf8(call.request.body()) else {
        return error(
            StatusCode::BAD_REQUEST,
            "InvalidValue",
            "The value isn't UTF-8 text.",
        );
    };
    match items.put(name, value.to_owned(), Precondition::Absent) {
        Ok(version) => item(StatusCode::CREATED, name, value, version),
        Err(_) => error(
            StatusCode::CONFLICT,
            "Conflict",
            &format!("Item '{name}' exists already."),
        ),
    }
}

/// Answers with the item named in the path: `200` with the item, or `404` when it doesn't exist.
pub(crate) fn read(items: &Store<String>, call: &Call<'_>) -> Response {
    let name = name(call);
    match items.get(name) {
        Some(found) => item(StatusCode::OK, name, &found.value, found.version),
        None => error(
            StatusCode::NOT_FOUND,
            "NotFound",
            &format!("Item '{name}' doesn't exist."),
        ),
    }
}

fn name<'c>(call: &'c Call<'_>) -> &'c str {
    call.param("name").expect("the route captures {name}")
}

/// The item as JSON, with its version as the `ETag`.
fn item(status: StatusCode, name: &str, value: &str, version: Version) -> Response {
    let mut response = json_response(status, &json!({ "name": name, "value": value }));
    response.headers_mut().insert(
        ETAG,
        HeaderValue::from_str(&format!("\"{version}\"")).expect("a number is valid header text"),
    );
    response
}

fn invalid(name: &str) -> Response {
    error(
        StatusCode::BAD_REQUEST,
        "InvalidName",
        &format!("Item name '{name}' isn't valid. Use 1 to 63 letters, digits, and hyphens."),
    )
}

fn error(status: StatusCode, code: &str, message: &str) -> Response {
    json_response(
        status,
        &json!({ "error": { "code": code, "message": message } }),
    )
}
