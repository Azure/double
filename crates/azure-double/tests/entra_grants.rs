//! Exercises the refusals of authorization codes and refresh tokens on the real host, where the
//! management API changes the tenant between sign-in and redemption.

use crate::support::authority;
use crate::support::tenancy;
use authority::{Answer, no_tokens, parameter, send};
use serde_json::{Value, json};
use tenancy::{CLIENT, HOME, MEMBER, Server};

/// The endpoints that redeem a grant of the users' tenant: its own and both aliases.
const ENDPOINTS: [&str; 3] = [HOME, "organizations", "common"];

/// Signs the member in at the users' tenant and returns the authorization code.
fn code(server: &Server) -> String {
    let signed_in = server.sign_in(HOME, CLIENT, &[]);
    assert_eq!(signed_in.status, 302, "{}", signed_in.body);
    parameter(signed_in.header("location").expect("callback"), "code")
}

/// Signs the member in and returns the refresh token.
fn refresh_token(server: &Server) -> String {
    let redeemed = server.redeem(HOME, &code(server), &[]);
    let body = granted(&redeemed);
    body["refresh_token"].as_str().expect("refresh").to_owned()
}

fn refresh(server: &Server, tenant: &str, token: &str, extra: &[(&str, &str)]) -> Answer {
    let mut fields = vec![("grant_type", "refresh_token"), ("refresh_token", token)];
    fields.extend_from_slice(extra);
    server.token(tenant, CLIENT, &server.key, &fields)
}

#[track_caller]
fn granted(answer: &Answer) -> Value {
    assert_eq!(answer.status, 200, "{}", answer.body);
    let body = answer.json();
    assert!(body["access_token"].is_string(), "{body}");
    body
}

/// Checks a refusal's status, code, and message, and that it carries no tokens.
#[track_caller]
fn refused(answer: &Answer, code: &str, message: &str) {
    assert_eq!(answer.status, 400, "{}", answer.body);
    let body = answer.json();
    assert_eq!(body["error"], code);
    assert_eq!(body["error_description"], message);
    no_tokens(&body);
}

/// Reads what the management API holds at `path`, below the users' tenant.
fn show(server: &Server, path: &str) -> (Value, String) {
    let path = format!("/api/management/tenants/{HOME}{path}");
    let shown = send(&server.portal, "GET", &path, "", &[]);
    assert_eq!(shown.status, 200, "{}", shown.body);
    let version = shown.header("etag").expect("version").to_owned();
    (shown.json(), version)
}

/// Replaces or deletes what the management API holds at `path`, at the version it has.
fn change(server: &Server, method: &str, path: &str, body: &Value) {
    let (_, version) = show(server, path);
    let path = format!("/api/management/tenants/{HOME}{path}");
    let body = if body.is_null() {
        String::new()
    } else {
        body.to_string()
    };
    let headers = [("If-Match", version.as_str())];
    let changed = send(&server.portal, method, &path, &body, &headers);
    assert!(matches!(changed.status, 200 | 204), "{}", changed.body);
}

#[test]
fn a_grant_type_that_is_not_implemented_is_refused() {
    let server = Server::start();
    for tenant in ENDPOINTS {
        for grant in [
            "",
            "password",
            "urn:ietf:params:oauth:grant-type:device_code",
        ] {
            let answer = server.token(tenant, CLIENT, &server.key, &[("grant_type", grant)]);
            let message = "This grant is unsupported. Use authorization_code or refresh_token.";
            refused(&answer, "unsupported_operation", message);
        }
    }
}

#[test]
fn a_refresh_for_a_scope_outside_the_grant_is_refused() {
    let server = Server::start();
    let token = refresh_token(&server);
    for tenant in ENDPOINTS {
        for scope in [
            "api://synthetic/write",
            "api://synthetic/read api://synthetic/write",
        ] {
            let answer = refresh(&server, tenant, &token, &[("scope", scope)]);
            let message = "The requested scope exceeds the grant.";
            refused(&answer, "invalid_scope", message);
            assert_eq!(answer.json()["error_codes"], json!([70_011]));
        }
        let within = [("scope", "api://synthetic/read")];
        granted(&refresh(&server, tenant, &token, &within));
    }
}

/// A grant is refused while the tenant has no consent for the client, and works again after the
/// consent returns, so the refusal doesn't use up the code.
#[test]
fn a_grant_whose_consent_was_deleted_is_refused() {
    let server = Server::start();
    let (code, token) = (code(&server), refresh_token(&server));
    let consent = "/oauth2PermissionGrants/client-consent";
    let (shown, _) = show(&server, consent);
    change(&server, "DELETE", consent, &Value::Null);
    for tenant in ENDPOINTS {
        let message = "The delegated consent is no longer available.";
        refused(&server.redeem(tenant, &code, &[]), "invalid_grant", message);
        let refreshed = refresh(&server, tenant, &token, &[]);
        refused(&refreshed, "invalid_grant", message);
    }

    let path = format!("/api/management/tenants/{HOME}{consent}");
    let body = json!({"resource":shown["resource"]}).to_string();
    let restored = send(&server.portal, "PUT", &path, &body, &[]);
    assert_eq!(restored.status, 200, "{}", restored.body);
    granted(&server.redeem(HOME, &code, &[]));
    granted(&refresh(&server, HOME, &token, &[]));
}

/// A grant is refused while its user's account is disabled, and works again after the account is
/// enabled.
#[test]
fn a_grant_whose_user_is_disabled_is_refused() {
    let server = Server::start();
    let (code, token) = (code(&server), refresh_token(&server));
    let user = format!("/users/{MEMBER}");
    let enable = |enabled: bool| {
        let (mut shown, _) = show(&server, &user);
        shown["resource"]["accountEnabled"] = json!(enabled);
        let body = json!({"resource":shown["resource"]});
        change(&server, "PUT", &user, &body);
    };
    enable(false);
    for tenant in ENDPOINTS {
        let message = "The grant binding or lifetime is invalid.";
        refused(&server.redeem(tenant, &code, &[]), "invalid_grant", message);
        let refreshed = refresh(&server, tenant, &token, &[]);
        refused(&refreshed, "invalid_grant", message);
    }
    enable(true);
    granted(&server.redeem(HOME, &code, &[]));
    granted(&refresh(&server, HOME, &token, &[]));
}

/// An alias finds the grant's tenant from the grant, so it refuses the grant when that tenant is
/// gone. The tenant's own endpoint refuses every request.
#[test]
fn a_grant_whose_tenant_was_deleted_is_refused() {
    let server = Server::start();
    let (code, token) = (code(&server), refresh_token(&server));
    change(&server, "DELETE", "", &Value::Null);
    for (tenant, error, message) in [
        (
            "organizations",
            "invalid_grant",
            "The grant's tenant is no longer imported.",
        ),
        (
            "common",
            "invalid_grant",
            "The grant's tenant is no longer imported.",
        ),
        (HOME, "invalid_request", "The tenant is not imported."),
    ] {
        refused(&server.redeem(tenant, &code, &[]), error, message);
        refused(&refresh(&server, tenant, &token, &[]), error, message);
    }
}
