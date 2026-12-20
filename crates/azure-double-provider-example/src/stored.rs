//! The `/example/v1.0/stored/{name}` routes on the Resource Manager listener, which create and
//! read items in the store the management operations keep, the way a service's create and read
//! requests change and read its data. Azure Double can run calls to them at the same time, so a
//! test can see that concurrent creates and reads keep every item and that a create can't
//! overwrite an item another create made first. The `/example/v1.0/stored/{name}/wait` route
//! holds a call until an item exists, so a test can see what runs while a call is held.

use std::thread;
use std::time::Duration;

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

/// The route that waits for an item to exist.
pub(crate) const WAIT: &str = "stored-wait";

/// The path the create and read routes share.
const PATH: &str = "/example/v1.0/stored/{name}";

/// How long the wait route waits between looks for its item.
const WAIT_STEP: Duration = Duration::from_millis(10);

/// How many times the wait route looks for its item, 10 seconds in all, before it answers `504`.
const WAIT_LOOKS: u32 = 1000;

/// The routes, on Resource Manager, that create and read items in the store the management
/// operations keep, so a test can send calls that change and read the provider's data at the same
/// time.
pub(crate) fn routes() -> [Route; 3] {
    [
        Route {
            id: CREATE,
            host: Host::ResourceManager,
            method: Method::PUT,
            path: PATH,
            operation: None,
        },
        Route {
            id: READ,
            host: Host::ResourceManager,
            method: Method::GET,
            path: PATH,
            operation: None,
        },
        Route {
            id: WAIT,
            host: Host::ResourceManager,
            method: Method::POST,
            path: "/example/v1.0/stored/{name}/wait",
            operation: None,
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

/// Creates the item `waiting-<name>`, then holds the call until the item named in the path
/// exists: `200` with that item, or `504` after [`WAIT_LOOKS`] looks. A test holds a call in the
/// provider this way, sees from the first item that the call has started, and releases it by
/// creating the second, so it can check what else runs while a call is held.
pub(crate) fn wait(items: &Store<String>, call: &Call<'_>) -> Response {
    let name = name(call);
    let waiting = format!("waiting-{name}");
    if !valid_name(name) || !valid_name(&waiting) {
        return invalid(name);
    }
    if items
        .put(&waiting, String::new(), Precondition::Absent)
        .is_err()
    {
        return error(
            StatusCode::CONFLICT,
            "Conflict",
            &format!("Item '{waiting}' exists already."),
        );
    }
    for _ in 0..WAIT_LOOKS {
        if let Some(found) = items.get(name) {
            return item(StatusCode::OK, name, &found.value, found.version);
        }
        thread::sleep(WAIT_STEP);
    }
    error(
        StatusCode::GATEWAY_TIMEOUT,
        "Timeout",
        &format!("Item '{name}' didn't appear."),
    )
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
