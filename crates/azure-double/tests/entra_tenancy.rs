//! Exercises sign-in and client authentication across tenants on the real host.
//!
//! The Microsoft identity platform's multitenant guide says the application object and its
//! credentials stay in the tenant that registered it, and that consent in another tenant creates a
//! service principal there, which holds that tenant's consent and app role assignments.

#[path = "support/authority.rs"]
mod authority;
#[path = "support/tenancy.rs"]
mod tenancy;

use authority::{CertificateKey, form, no_tokens, parameter, send};
use serde_json::json;
use tenancy::{
    CALLBACK, CLIENT, HOME, HOME_CLIENT_SP, MEMBER, REGISTRATION, SINGLE, Server, account, posted,
    session,
};
#[test]
fn a_consenting_tenant_issues_app_only_tokens_to_a_multitenant_client_registered_elsewhere() {
    let server = Server::start();
    let issued = server.application_token(HOME, CLIENT, &server.key);
    assert_eq!(issued.status, 200, "{}", issued.body);
    let claims = server.claims(HOME, &issued.json()["access_token"]);
    assert_eq!(claims["tid"], HOME);
    assert_eq!(claims["oid"], HOME_CLIENT_SP);
    assert_eq!(claims["roles"], json!(["Data.Read.All"]));

    // The credential is the registered certificate; another key is refused.
    let stranger = CertificateKey::generate();
    let refused = server.application_token(HOME, CLIENT, &stranger);
    assert_eq!(refused.status, 401, "{}", refused.body);
    no_tokens(&refused.json());
}

#[test]
fn a_single_tenant_client_is_unknown_outside_its_tenant() {
    let server = Server::start();
    let refused = server.application_token(HOME, SINGLE, &server.key);
    assert_ne!(refused.status, 200, "{}", refused.body);
    let body = refused.json();
    assert!(body["error"].is_string(), "{body}");
    no_tokens(&body);

    let issued = server.application_token(REGISTRATION, SINGLE, &server.key);
    assert_eq!(issued.status, 200, "{}", issued.body);
    assert_eq!(
        server.claims(REGISTRATION, &issued.json()["access_token"])["tid"],
        REGISTRATION
    );
}

#[test]
fn a_consenting_tenant_signs_its_members_in_to_a_multitenant_client_registered_elsewhere() {
    let server = Server::start();
    let callback = server.sign_in(HOME, CLIENT, &[]);
    assert_eq!(callback.status, 302, "{}", callback.body);
    let location = callback.header("location").expect("callback");
    assert!(location.starts_with(CALLBACK), "{location}");
    let code = parameter(location, "code");
    let redeemed = server.redeem(HOME, &code, &[]);
    assert_eq!(redeemed.status, 200, "{}", redeemed.body);
    let body = redeemed.json();
    let identity = server.claims(HOME, &body["id_token"]);
    assert_eq!(identity["iss"], format!("{}{HOME}/v2.0", server.authority));
    assert_eq!(identity["tid"], HOME);
    assert_eq!(identity["oid"], MEMBER);
    assert_eq!(identity["aud"], CLIENT);
    assert_eq!(identity["nonce"], "synthetic-nonce");
    let access = server.claims(HOME, &body["access_token"]);
    assert_eq!(access["tid"], HOME);
    assert_eq!(access["scp"], "read");

    // Sign-out returns to a URI the application object registers.
    let session = session(&callback);

    let signed_out = send(
        &server.authority,
        "GET",
        &format!(
            "/{HOME}/oauth2/v2.0/logout?{}",
            form(&[("post_logout_redirect_uri", CALLBACK)])
        ),
        "",
        &[("Cookie", &session)],
    );
    assert_eq!(signed_out.status, 302, "{}", signed_out.body);
    assert_eq!(signed_out.header("location"), Some(CALLBACK));
}

#[test]
fn a_single_tenant_client_cannot_sign_in_other_tenants_members() {
    let server = Server::start();
    let path = Server::authorize(HOME, SINGLE, &[]);
    let refused = send(&server.authority, "GET", &path, "", &[]);
    assert_eq!(refused.status, 400, "{}", refused.body);
    assert_eq!(refused.header("location"), None);
    no_tokens(&refused.json());
}

#[test]
fn client_info_names_the_home_account_only_when_the_client_asks() {
    let server = Server::start();
    let home = json!({"uid":MEMBER,"utid":HOME});
    let callback = server.sign_in(HOME, CLIENT, &[("client_info", "1")]);
    assert_eq!(callback.status, 302, "{}", callback.body);
    let location = callback.header("location").expect("callback");
    assert_eq!(account(&json!(parameter(location, "client_info"))), home);

    let redeemed = server.redeem(HOME, &parameter(location, "code"), &[("client_info", "1")]);
    assert_eq!(redeemed.status, 200, "{}", redeemed.body);
    let body = redeemed.json();
    assert_eq!(account(&body["client_info"]), home);
    let refresh = body["refresh_token"].as_str().expect("refresh token");
    let refreshed = server.token(
        HOME,
        CLIENT,
        &server.key,
        &[
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh),
            ("client_info", "1"),
        ],
    );
    assert_eq!(refreshed.status, 200, "{}", refreshed.body);
    assert_eq!(account(&refreshed.json()["client_info"]), home);

    let unasked = server.sign_in(HOME, CLIENT, &[]);
    let location = unasked.header("location").expect("callback");
    assert!(!location.contains("client_info"), "{location}");
    let redeemed = server.redeem(HOME, &parameter(location, "code"), &[]);
    assert_eq!(redeemed.status, 200, "{}", redeemed.body);
    assert_eq!(redeemed.json().get("client_info"), None);
}

#[test]
fn form_post_carries_client_info_beside_the_code() {
    let server = Server::start();
    let page = server.sign_in(
        HOME,
        CLIENT,
        &[("response_mode", "form_post"), ("client_info", "1")],
    );
    assert_eq!(page.status, 200, "{}", page.body);
    let code = posted(&page.body, "code").expect("posted code");
    let info = posted(&page.body, "client_info").expect("posted client_info");
    assert_eq!(account(&json!(info)), json!({"uid":MEMBER,"utid":HOME}));
    let redeemed = server.redeem(HOME, &code, &[]);
    assert_eq!(redeemed.status, 200, "{}", redeemed.body);
}
