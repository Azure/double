//! Issues a managed identity token from a running instance, moves the service clock past the
//! token's lifetime with `azure-double time`, and checks that a route which checks token lifetimes
//! refuses it, without waiting for the hour the token lasts.
//!
//! The example provider stands in for any provider that issues or checks tokens: it takes the
//! instance's one service clock, so the token's `iat`, `nbf`, and `exp` and the check agree on
//! the time. A refused token gets `401` with the `invalid_token` error that
//! [RFC 6750 section 3.1](https://www.rfc-editor.org/rfc/rfc6750#section-3.1) defines. Released
//! clients keep their own clocks, so after `azure-double time synchronize` new tokens are dated
//! near the host's time again.

#[expect(dead_code, reason = "these tests use only part of the process helper")]
#[path = "../../azure-double/tests/support/child.rs"]
mod child;
#[path = "../../azure-double/tests/support/instance.rs"]
#[expect(
    dead_code,
    reason = "these tests use only part of the shared instance helper"
)]
mod instance;
#[path = "../../azure-double/tests/support/unseeded.rs"]
mod unseeded;

use std::time::{SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use instance::{Answer, Instance};
use serde_json::Value;

const BIN: &str = env!("CARGO_BIN_EXE_azure-double-example");
/// The managed identity token the example issues lasts this many seconds.
const LIFETIME: u64 = 3599;
const IMDS: &str = "/metadata/identity/oauth2/token?api-version=2018-02-01&resource=https%3A%2F%2Fgraph.microsoft.com";
const PROTECTED: &str = "/example/v1.0/protected";

#[expect(
    clippy::disallowed_methods,
    reason = "the test checks the server's clock against the host's"
)]
fn host_seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("the host is after 1970")
        .as_secs()
}

fn start() -> Instance {
    Instance::start(BIN, &["--managed-identity-origin", "http://127.0.0.1:0"])
}

/// Requests a token from the IMDS endpoint and returns the answer and the token's claims.
fn issue(server: &Instance) -> (Value, Value) {
    let answer = instance::send(
        server.port("managedIdentity"),
        "GET",
        IMDS,
        &[("Metadata", "true")],
        b"",
    );
    assert_eq!(answer.status, 200, "{}", answer.text());
    let token = answer.json();
    let access = token["access_token"].as_str().expect("an access token");
    let payload = access.split('.').nth(1).expect("a JWT has a payload");
    let claims = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(payload).expect("base64url"))
        .expect("the claims are JSON");
    (token, claims)
}

/// Calls the route that checks the token's lifetime.
fn call_protected(server: &Instance, token: &Value) -> Answer {
    let authorization = format!(
        "Bearer {}",
        token["access_token"].as_str().expect("an access token")
    );
    instance::send(
        server.port("graph"),
        "GET",
        PROTECTED,
        &[("Authorization", &authorization)],
        b"",
    )
}

fn claim(claims: &Value, name: &str) -> u64 {
    claims[name]
        .as_u64()
        .unwrap_or_else(|| panic!("{name} is a number of seconds: {claims}"))
}

fn instant(seconds: u64) -> String {
    let days = seconds / 86_400;
    // Howard Hinnant's civil_from_days, for days after 1970.
    let shifted = days + 719_468;
    let era = shifted / 146_097;
    let day_of_era = shifted - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + u64::from(month <= 2);
    let rest = seconds % 86_400;
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rest / 3600,
        rest / 60 % 60,
        rest % 60
    )
}

#[test]
fn a_token_expires_when_service_time_passes_its_lifetime() {
    let server = start();
    let (token, claims) = issue(&server);
    let issued = claim(&claims, "iat");
    assert_eq!(claim(&claims, "nbf"), issued);
    assert_eq!(claim(&claims, "exp"), issued + LIFETIME);
    assert_eq!(token["expires_on"], (issued + LIFETIME).to_string());
    let accepted = call_protected(&server, &token);
    assert_eq!(accepted.status, 200, "{}", accepted.text());

    server.run_json(&["time", "stop"]);
    server.run_json(&["time", "set", "--instant", &instant(issued + LIFETIME)]);
    let refused = call_protected(&server, &token);
    assert_eq!(
        refused.status,
        401,
        "a token is expired at its exp: {}",
        refused.text()
    );
    let challenge = refused.header("www-authenticate").expect("a challenge");
    assert!(challenge.starts_with("Bearer "), "{challenge}");
    assert!(
        challenge.contains(r#"error="invalid_token""#),
        "{challenge}"
    );

    let (late, late_claims) = issue(&server);
    assert_eq!(
        claim(&late_claims, "iat"),
        issued + LIFETIME,
        "new tokens use service time"
    );
    assert_eq!(call_protected(&server, &late).status, 200);

    let before = host_seconds();
    server.run_json(&["time", "synchronize"]);
    let (fresh, fresh_claims) = issue(&server);
    let after = host_seconds();
    for name in ["iat", "nbf"] {
        let at = claim(&fresh_claims, name);
        assert!(
            (before..=after).contains(&at),
            "{name} {at} is not between {before} and {after}"
        );
    }
    assert_eq!(call_protected(&server, &fresh).status, 200);
    assert_eq!(
        call_protected(&server, &token).status,
        200,
        "the first token is valid again"
    );
}

#[test]
fn a_token_is_not_valid_before_its_nbf() {
    let server = start();
    server.run_json(&["time", "stop"]);
    server.run_json(&["time", "set", "--instant", "2030-01-02T03:04:05Z"]);
    let (token, _) = issue(&server);
    server.run_json(&["time", "set", "--instant", "2030-01-02T03:04:04Z"]);
    let refused = call_protected(&server, &token);
    assert_eq!(refused.status, 401, "{}", refused.text());
}

/// A lifetime past the latest instant the service clock can hold gets the same refusal as a token
/// with no lifetime, rather than failing the request.
#[test]
fn a_lifetime_out_of_range_is_refused() {
    let server = start();
    for (nbf, exp) in [(0, u64::MAX), (u64::MAX, u64::MAX), (u64::MAX, 0)] {
        let claims = serde_json::json!({ "aud": "https://graph.microsoft.com", "iat": 0, "nbf": nbf, "exp": exp });
        let token = format!(
            "{}.{}.",
            URL_SAFE_NO_PAD.encode(r#"{"alg":"none","typ":"JWT"}"#),
            URL_SAFE_NO_PAD.encode(claims.to_string())
        );
        let refused = call_protected(&server, &serde_json::json!({ "access_token": token }));
        assert_eq!(refused.status, 401, "{claims}: {}", refused.text());
        assert_eq!(
            refused.header("www-authenticate"),
            Some(r#"Bearer error="invalid_token", error_description="The token has no lifetime""#),
            "{claims}"
        );
    }
}

/// Without a clock operation, tokens are dated in host time, as before the clock existed.
#[test]
fn tokens_follow_the_host_by_default() {
    let server = start();
    let before = host_seconds();
    let (token, claims) = issue(&server);
    let after = host_seconds();
    let issued = claim(&claims, "iat");
    assert!(
        (before..=after).contains(&issued),
        "{issued} is not between {before} and {after}"
    );
    assert_eq!(call_protected(&server, &token).status, 200);
    let missing = instance::send(server.port("graph"), "GET", PROTECTED, &[], b"");
    assert_eq!(missing.status, 401, "{}", missing.text());
    let shown = server.call("GET", "/api/management/time", None, None);
    assert_eq!(shown.json()["mode"], "systemSynchronized");
}
