//! The example's managed identity tokens, and a route that checks their lifetimes.
//!
//! A token is an unsigned JWT whose `iat`, `nbf`, and `exp` claims are seconds of service time,
//! as [RFC 7519 section 4.1](https://www.rfc-editor.org/rfc/rfc7519#section-4.1) defines them. The
//! check reads the same service clock, so a test that moves the clock past `exp` sees the token
//! refused without waiting. A refused token gets `401` with the `invalid_token` challenge that
//! [RFC 6750 section 3.1](https://www.rfc-editor.org/rfc/rfc6750#section-3.1) defines.

use std::time::{Duration, UNIX_EPOCH};

use azure_double_ambient::{Deadline, ServiceClock};
use azure_double_provider::http::header::{AUTHORIZATION, HeaderValue, WWW_AUTHENTICATE};
use azure_double_provider::http::{Method, StatusCode};
use azure_double_provider::{Bytes, Call, Host, Response, Route};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde_json::{Value, json};

/// The route that answers only a request with a token in its lifetime.
pub(crate) const PROTECTED: &str = "protected";

/// The route that checks a token's lifetime, on the Graph listener.
pub(crate) fn route() -> Route {
    Route {
        id: PROTECTED,
        host: Host::Graph,
        method: Method::GET,
        path: "/example/v1.0/protected",
        operation: None,
    }
}

/// How long the example token lasts, in seconds.
pub(crate) const LIFETIME: u64 = 3599;

/// The service time in seconds since the Unix epoch.
pub(crate) fn now(clock: &ServiceClock) -> u64 {
    clock
        .now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

/// An unsigned JWT for `audience`, issued at `issued` and lasting [`LIFETIME`].
pub(crate) fn issue(audience: &str, issued: u64) -> String {
    let header = json!({ "alg": "none", "typ": "JWT" });
    let claims = json!({
        "aud": audience,
        "iat": issued,
        "nbf": issued,
        "exp": issued + LIFETIME,
    });
    format!(
        "{}.{}.",
        URL_SAFE_NO_PAD.encode(header.to_string()),
        URL_SAFE_NO_PAD.encode(claims.to_string())
    )
}

/// Answers `200` when the request's bearer token is one the example issued and its lifetime
/// holds at the service time, and `401` with an `invalid_token` challenge otherwise. A token whose
/// `nbf` or `exp` isn't a whole number of seconds that the service clock can hold has no lifetime.
pub(crate) fn protected(call: &Call<'_>, clock: &ServiceClock) -> Response {
    let Some(claims) = bearer_claims(call) else {
        return refuse("Bearer");
    };
    let at = |name: &str| {
        claims[name]
            .as_u64()
            .and_then(|seconds| UNIX_EPOCH.checked_add(Duration::from_secs(seconds)))
    };
    let (Some(not_before), Some(expires)) = (at("nbf"), at("exp")) else {
        return refuse(
            r#"Bearer error="invalid_token", error_description="The token has no lifetime""#,
        );
    };
    let now = clock.now();
    if !Deadline::at(not_before).is_reached(now) {
        return refuse(
            r#"Bearer error="invalid_token", error_description="The token is not valid yet""#,
        );
    }
    if Deadline::at(expires).is_reached(now) {
        return refuse(r#"Bearer error="invalid_token", error_description="The token expired""#);
    }
    Response::new(Bytes::from_static(b"ok"))
}

/// The claims of the request's bearer token, or `None` without a readable one.
fn bearer_claims(call: &Call<'_>) -> Option<Value> {
    let header = call.request.headers().get(AUTHORIZATION)?.to_str().ok()?;
    let token = header.strip_prefix("Bearer ")?;
    let payload = token.split('.').nth(1)?;
    serde_json::from_slice(&URL_SAFE_NO_PAD.decode(payload).ok()?).ok()
}

fn refuse(challenge: &'static str) -> Response {
    let mut response = Response::new(Bytes::new());
    *response.status_mut() = StatusCode::UNAUTHORIZED;
    response
        .headers_mut()
        .insert(WWW_AUTHENTICATE, HeaderValue::from_static(challenge));
    response
}
