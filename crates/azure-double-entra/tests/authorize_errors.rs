//! Once the application and its redirect URI are registered, the authority returns a refused
//! authorization request to that redirect URI, as RFC 6749 section 4.1.2.1 defines. In
//! `form_post`, the page posts the refusal to the redirect URI and escapes the state it echoes.

use std::sync::Arc;

use azure_double_directory::Directory;
use azure_double_entra::Entra;
use azure_double_provider::{Bytes, Call, Gate, Host, Origins, Provider, Response, http};
use serde_json::json;

const TENANT: &str = "11111111-1111-4111-8111-111111111111";
const CLIENT: &str = "22222222-2222-4222-8222-222222222222";
const CALLBACK: &str = "http://localhost/callback";
/// `CALLBACK`, percent-encoded.
const ENCODED_CALLBACK: &str = "http%3A%2F%2Flocalhost%2Fcallback";
/// The claims challenge `{"access_token":{"acrs":{"essential":true,"value":"c1"}}}`,
/// percent-encoded. The authority refuses a claims challenge.
const ENCODED_CLAIMS: &str = "%7B%22access_token%22%3A%7B%22acrs%22%3A%7B%22essential%22%3Atrue%2C%22value%22%3A%22c1%22%7D%7D%7D";
/// The state `"><script>alert(1)</script>`, percent-encoded.
const ENCODED_STATE: &str = "%22%3E%3Cscript%3Ealert(1)%3C%2Fscript%3E";
/// The S256 code challenge from RFC 7636 appendix B.
const CODE_CHALLENGE: &str = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";
/// A registered redirect URI that would run script instead of reaching an application.
const SCRIPT: &str = "javascript:alert(1)";
/// `SCRIPT`, percent-encoded.
const ENCODED_SCRIPT: &str = "javascript%3Aalert(1)";

/// The authority's answer at `TENANT` to an authorization request from `CLIENT`, whose only
/// redirect URI is `callback`, that sends `encoded_callback` and then `parameters`.
fn authorize(callback: &str, encoded_callback: &str, parameters: &str) -> Response {
    let directory = Arc::new(Directory::new());
    let document = json!({
        "organization": {"id": TENANT, "verifiedDomains": [{"name": "tenant.example"}]},
        "applications": [{"id": CLIENT, "appId": CLIENT,
            "publicClient": {"redirectUris": [callback]}}],
        "servicePrincipals": [{"id": "55555555-5555-4555-8555-555555555555", "appId": CLIENT}]
    });
    directory
        .import(document.as_object().expect("tenant document"), None)
        .expect("import");
    let entra = Entra::new(directory);
    let uri = format!(
        "/{TENANT}/oauth2/v2.0/authorize?client_id={CLIENT}&redirect_uri={encoded_callback}&scope=openid&{parameters}&state={ENCODED_STATE}"
    );
    let request = http::Request::builder()
        .uri(uri)
        .body(Bytes::new())
        .expect("request");
    entra.handle(&Call::new(
        "authorize",
        &[("tenant", TENANT.to_owned())],
        &request,
        &Origins::new(vec![(Host::Authority, "https://localhost/".to_owned())]),
        &Gate::standard(),
    ))
}

#[test]
fn a_refused_form_post_request_posts_the_escaped_state_to_the_callback() {
    let response = authorize(
        CALLBACK,
        ENCODED_CALLBACK,
        &format!(
            "response_type=code&code_challenge={CODE_CHALLENGE}&code_challenge_method=S256&response_mode=form_post&claims={ENCODED_CLAIMS}"
        ),
    );
    assert_eq!(response.status(), http::StatusCode::OK);
    assert!(!response.headers().contains_key(http::header::LOCATION));
    assert_eq!(
        response.headers()["cache-control"]
            .to_str()
            .expect("policy"),
        "no-store"
    );
    let html = String::from_utf8(response.body().to_vec()).expect("page");
    for expected in [
        format!("<form method=\"post\" action=\"{CALLBACK}\">"),
        "<input type=\"hidden\" name=\"error\" value=\"unsupported_operation\">".to_owned(),
        "<input type=\"hidden\" name=\"state\" value=\"&quot;&gt;&lt;script&gt;alert(1)&lt;/script&gt;\">".to_owned(),
    ] {
        assert!(html.contains(&expected), "{expected} missing from {html}");
    }
    assert!(!html.contains("<script>alert") && !html.contains("name=\"code\""));
}

/// A registered redirect URI whose scheme runs script is never a redirect target, so a refusal
/// stays on the authority's origin as it does for an unregistered redirect URI.
#[test]
fn a_registered_script_redirect_uri_gets_no_redirect_or_form() {
    for parameters in [
        "response_type=token&response_mode=form_post".to_owned(),
        "response_type=code".to_owned(),
        format!("response_type=code&code_challenge={CODE_CHALLENGE}&code_challenge_method=S256"),
    ] {
        let response = authorize(SCRIPT, ENCODED_SCRIPT, &parameters);
        assert_eq!(
            response.status(),
            http::StatusCode::BAD_REQUEST,
            "{parameters}"
        );
        assert!(
            !response.headers().contains_key(http::header::LOCATION),
            "{parameters}"
        );
        let body = String::from_utf8(response.body().to_vec()).expect("body");
        assert!(!body.contains("<form"), "{parameters}: {body}");
        let refusal: serde_json::Value = serde_json::from_str(&body).expect("JSON");
        assert_eq!(refusal["error"], "invalid_request", "{parameters}");
        assert_eq!(
            refusal["error_description"],
            "The redirect URI has a fragment or a javascript, data, vbscript, or file scheme, so \
             it can't be a redirect target.",
            "{parameters}"
        );
    }
}
