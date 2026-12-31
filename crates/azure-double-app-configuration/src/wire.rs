//! App Configuration's wire format: the media types of its bodies, its empty answers, its
//! `application/problem+json` errors, and the times it writes.

use std::time::SystemTime;

use azure_double_provider::http::StatusCode;
use azure_double_provider::http::header::{CONTENT_TYPE, HeaderValue};
pub(crate) use azure_double_provider::resources::decode;
use azure_double_provider::response::json as json_response;
use azure_double_provider::{Bytes, Response};
use serde_json::{Value, json};
use time::{OffsetDateTime, UtcOffset};

/// The media type of one key-value, which the specification's key-value operations produce.
pub(crate) const KEY_VALUE: &str = "application/vnd.microsoft.appconfig.kv+json; charset=utf-8";
/// The media type of a page of key-values or revisions.
pub(crate) const KEY_VALUE_SET: &str =
    "application/vnd.microsoft.appconfig.kvset+json; charset=utf-8";
/// The media type of the specification's `Error` schema.
const PROBLEM: &str = "application/problem+json; charset=utf-8";

/// A response with `status`, the media type `media`, and `body`: the provider's JSON response
/// with App Configuration's media type in place of `application/json`.
pub(crate) fn body(status: StatusCode, media: &'static str, body: &Value) -> Response {
    let mut response = json_response(status, body);
    response
        .headers_mut()
        .insert(CONTENT_TYPE, HeaderValue::from_static(media));
    response
}

/// A response with `status` and no body. The documentation gives `304`, `404`, and `412` as a
/// status alone.
pub(crate) fn empty(status: StatusCode) -> Response {
    let mut response = Response::new(Bytes::new());
    *response.status_mut() = status;
    response
}

/// An `application/problem+json` error with the fields of the specification's `Error` schema.
pub(crate) fn problem(
    status: StatusCode,
    kind: &str,
    title: &str,
    name: &str,
    detail: &str,
) -> Response {
    body(
        status,
        PROBLEM,
        &json!({
            "type": kind,
            "title": title,
            "name": name,
            "detail": detail,
            "status": status.as_u16(),
        }),
    )
}

/// The `400` for a request parameter the service can't read, with the error type that
/// [Key-value](https://learn.microsoft.com/en-us/azure/azure-app-configuration/rest-api-key-value)
/// documents for an invalid argument.
pub(crate) fn invalid_argument(name: &str, detail: &str) -> Response {
    problem(
        StatusCode::BAD_REQUEST,
        "https://azconfig.io/errors/invalid-argument",
        &format!("Invalid request parameter '{name}'"),
        name,
        detail,
    )
}

/// The `400` for an `api-version` the service doesn't serve, as
/// [Versioning](https://learn.microsoft.com/en-us/azure/azure-app-configuration/rest-api-versioning)
/// documents it.
pub(crate) fn invalid_version(title: &str, detail: &str) -> Response {
    problem(
        StatusCode::BAD_REQUEST,
        "https://azconfig.io/errors/invalid-argument",
        title,
        "api-version",
        detail,
    )
}

/// Sets the header `name`, which must be written in lowercase, when `value` is a valid header
/// value.
pub(crate) fn set_header(response: &mut Response, name: &'static str, value: &str) {
    if let Ok(value) = HeaderValue::from_str(value) {
        response.headers_mut().insert(name, value);
    }
}

/// `time` as ISO 8601 in UTC with a `+00:00` offset, to the second, as the service writes
/// `last_modified`. The time crate reads the calendar date.
pub(crate) fn iso8601(time: SystemTime) -> String {
    let moment = OffsetDateTime::from(time).to_offset(UtcOffset::UTC);
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}+00:00",
        moment.year(),
        u8::from(moment.month()),
        moment.day(),
        moment.hour(),
        moment.minute(),
        moment.second()
    )
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, UNIX_EPOCH};

    use super::iso8601;

    #[test]
    fn writes_utc_times_with_an_offset() {
        assert_eq!(iso8601(UNIX_EPOCH), "1970-01-01T00:00:00+00:00");
        // 2017-12-05T02:41:26Z, the time in the specification's PutKeyValue example.
        assert_eq!(
            iso8601(UNIX_EPOCH + Duration::from_secs(1_512_441_686)),
            "2017-12-05T02:41:26+00:00"
        );
        // A leap day.
        assert_eq!(
            iso8601(UNIX_EPOCH + Duration::from_secs(1_709_164_801)),
            "2024-02-29T00:00:01+00:00"
        );
    }
}
