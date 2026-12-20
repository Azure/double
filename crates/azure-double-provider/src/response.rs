//! Shared HTTP response constructors for providers.

use crate::http::StatusCode;
use crate::http::header::{CONTENT_TYPE, HeaderValue};
use crate::serde_json::Value;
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

#[cfg(test)]
mod tests {
    use super::json;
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
}
