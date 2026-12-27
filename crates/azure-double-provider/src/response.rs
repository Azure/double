//! Shared HTTP response constructors for providers.

use crate::http::StatusCode;
use crate::http::header::{CONTENT_TYPE, HeaderValue};
use crate::serde_json::{self, Value};
use crate::{Bytes, Response};

/// Builds a JSON response with `status` and the standard JSON content type.
pub fn json(status: StatusCode, body: &Value) -> Response {
    let mut response = Response::new(Bytes::from(body.to_string()));
    *response.status_mut() = status;
    response
        .headers_mut()
        .insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    response
}

/// Builds the answer to an Azure request that fails with `code` and `message`.
#[must_use]
pub fn error(status: StatusCode, code: &str, message: &str) -> Response {
    json(
        status,
        &serde_json::json!({"error": {"code": code, "message": message}}),
    )
}

#[cfg(test)]
mod tests {
    use super::{error, json};
    use crate::http::StatusCode;
    use crate::serde_json::{self, json};

    #[test]
    fn json_sets_status_body_and_content_type() {
        let body = json!({"count": 3, "message": "ready"});

        let response = json(StatusCode::CREATED, &body);

        assert_eq!(response.status(), StatusCode::CREATED);
        assert_eq!(response.headers()["content-type"], "application/json");
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(response.body())
                .expect("response body is JSON"),
            body
        );
    }

    #[test]
    fn an_error_holds_its_code_and_message() {
        let response = error(
            StatusCode::NOT_FOUND,
            "ResourceNotFound",
            "Nothing is here.",
        );

        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(response.body())
                .expect("response body is JSON"),
            json!({"error": {"code": "ResourceNotFound", "message": "Nothing is here."}})
        );
    }
}
