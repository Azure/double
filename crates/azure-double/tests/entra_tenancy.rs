//! Exercises sign-in and client authentication across tenants on the real host.
//!
//! The Microsoft identity platform's multitenant guide says the application object and its
//! credentials stay in the tenant that registered it, and that consent in another tenant creates a
//! service principal there, which holds that tenant's consent and app role assignments.

#[path = "support/authority.rs"]
mod authority;
#[expect(dead_code, reason = "these tests use only part of the process helper")]
#[path = "support/child.rs"]
mod child;
#[path = "support/tenancy.rs"]
mod tenancy;
#[path = "support/unseeded.rs"]
mod unseeded;

use authority::{CertificateKey, form, no_tokens, parameter, send};
use serde_json::json;
use tenancy::{
    CALLBACK, CLIENT, GUEST, GUEST_ACCOUNT, GUEST_HOME, GUEST_NAME, HOME, HOME_CLIENT_SP, MEMBER,
    MEMBER_NAME, REGISTRATION, SINGLE, Server, UNKNOWN, account, not_found, posted, session,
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
    // The error code reference says AADSTS700016 can mean the request went to the wrong tenant.
    not_found(&server.application_token(HOME, SINGLE, &server.key));

    let issued = server.application_token(REGISTRATION, SINGLE, &server.key);
    assert_eq!(issued.status, 200, "{}", issued.body);
    assert_eq!(
        server.claims(REGISTRATION, &issued.json()["access_token"])["tid"],
        REGISTRATION
    );
}

#[test]
fn a_tenant_that_holds_no_service_principal_doesnt_find_a_multitenant_client() {
    let server = Server::start();
    // The error code reference says AADSTS700016 can mean no administrator or user in the tenant
    // installed or consented to the application, so the tenant holds no service principal for it.
    let bare = "dddddddd-dddd-4ddd-8ddd-dddddddddddd";
    server.import(&json!({
        "organization":{"id":bare,"verifiedDomains":[{"name":"bare.example","isDefault":true}]}
    }));
    not_found(&server.application_token(bare, CLIENT, &server.key));
    not_found(&server.application_token(HOME, UNKNOWN, &server.key));

    let issued = server.application_token(HOME, CLIENT, &server.key);
    assert_eq!(issued.status, 200, "{}", issued.body);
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
fn organizations_explains_an_unregistered_redirect_only_for_document_navigation() {
    check_unregistered_redirect("organizations");
}

#[test]
fn common_explains_an_unregistered_redirect_only_for_document_navigation() {
    check_unregistered_redirect("common");
}

fn check_unregistered_redirect(alias: &str) {
    let server = Server::start();
    let path = Server::authorize(alias, CLIENT, &[]).replace(
        &form(&[("redirect_uri", CALLBACK)]),
        &form(&[("redirect_uri", "http://127.0.0.1:5381/unregistered")]),
    );
    let protocol = send(&server.authority, "GET", &path, "", &[]);
    assert_eq!(protocol.status, 400);
    assert_eq!(protocol.header("location"), None);
    assert_eq!(protocol.header("content-type"), Some("application/json"));
    assert_eq!(protocol.header("cache-control"), Some("no-store"));
    assert_eq!(protocol.json()["error"], "invalid_request");

    let fetched = send(
        &server.authority,
        "GET",
        &path,
        "",
        &[("Sec-Fetch-Dest", "empty")],
    );
    assert_eq!(fetched.status, 400);
    assert_eq!(fetched.header("location"), None);
    assert_eq!(fetched.header("content-type"), Some("application/json"));
    assert_eq!(fetched.header("cache-control"), Some("no-store"));
    assert_eq!(fetched.json()["error"], "invalid_request");

    let page = send(
        &server.authority,
        "GET",
        &path,
        "",
        &[("Sec-Fetch-Dest", "document")],
    );
    assert_eq!(page.status, 400);
    assert_eq!(page.header("location"), None);
    assert_eq!(
        page.header("content-type"),
        Some("text/html; charset=utf-8")
    );
    assert!(
        page.body
            .contains(r#"<p role="alert">The redirect URI is not registered.</p>"#)
    );
    assert!(page.body.contains(REGISTRATION));

    let submitted = send(
        &server.authority,
        "POST",
        &path,
        &form(&[("username", "member@contoso.example")]),
        &[("Sec-Fetch-Dest", "document")],
    );
    assert_eq!(submitted.status, 400);
    assert_eq!(submitted.header("location"), None);
    assert_eq!(submitted.header("content-type"), Some("application/json"));
    assert_eq!(submitted.header("cache-control"), Some("no-store"));
    assert_eq!(submitted.json()["error"], "invalid_request");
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

#[test]
fn a_guest_signs_in_at_the_inviting_tenant_with_its_home_account() {
    let server = Server::start();
    let callback = server.sign_in_by_name(HOME, &[("client_info", "1")], GUEST_NAME);
    check_guest(&server, &callback);
}

#[test]
fn picking_a_guest_preserves_its_home_account() {
    let server = Server::start();
    let path = Server::authorize(HOME, CLIENT, &[("client_info", "1")]);
    let page = send(&server.authority, "GET", &path, "", &[]);
    assert_eq!(page.status, 200);
    let guest = "guest_fabrikam.example#EXT#@contoso.example";
    assert!(
        page.body
            .contains(&format!(r#"name="username" value="{guest}""#))
    );
    let choice = posted(&page.body, "path").expect("picker action");
    let body = form(&[("path", &choice), ("username", guest)]);
    let callback = send(&server.authority, "POST", &path, &body, &[]);
    check_guest(&server, &callback);
}

#[test]
fn picking_a_guest_requires_a_matching_home_and_aliases_offer_the_home_member() {
    let server = Server::start();
    for (tenant, guest) in [
        (GUEST_HOME, "member_contoso.example#EXT#@fabrikam.example"),
        ("common", "guest_fabrikam.example#EXT#@contoso.example"),
        (
            "organizations",
            "guest_fabrikam.example#EXT#@contoso.example",
        ),
    ] {
        let path = Server::authorize(tenant, CLIENT, &[("client_info", "1")]);
        let page = send(&server.authority, "GET", &path, "", &[]);
        assert_eq!(page.status, 200);
        let body = form(&[("path", "pick"), ("username", guest)]);
        let refused = send(&server.authority, "POST", &path, &body, &[]);
        assert_eq!(refused.status, 400);
        assert!(refused.header("location").is_none());
        assert!(refused.header("set-cookie").is_none());
        assert!(!page.body.contains(guest));
        assert!(page.body.contains(GUEST_NAME));
        let body = form(&[("path", "pick"), ("username", GUEST_NAME)]);
        let callback = send(&server.authority, "POST", &path, &body, &[]);
        assert_eq!(callback.status, 302);
        let location = callback.header("location").expect("callback");
        assert_eq!(
            account(&json!(parameter(location, "client_info"))),
            json!({"uid":GUEST_ACCOUNT,"utid":GUEST_HOME})
        );
    }
}

fn check_guest(server: &Server, callback: &authority::Answer) {
    let home = json!({"uid":GUEST_ACCOUNT,"utid":GUEST_HOME});
    assert_eq!(callback.status, 302, "{}", callback.body);
    let location = callback.header("location").expect("callback");
    assert!(location.starts_with(CALLBACK), "{location}");
    assert_eq!(account(&json!(parameter(location, "client_info"))), home);

    let redeemed = server.redeem(HOME, &parameter(location, "code"), &[("client_info", "1")]);
    assert_eq!(redeemed.status, 200, "{}", redeemed.body);
    let body = redeemed.json();
    assert_eq!(account(&body["client_info"]), home);
    let identity = server.claims(HOME, &body["id_token"]);
    assert_eq!(identity["iss"], format!("{}{HOME}/v2.0", server.authority));
    assert_eq!(identity["tid"], HOME);
    assert_eq!(identity["oid"], GUEST);
    assert_eq!(
        identity["idp"],
        format!("{}{GUEST_HOME}/v2.0", server.authority)
    );
    let access = server.claims(HOME, &body["access_token"]);
    assert_eq!(access["tid"], HOME);
    assert_eq!(access["oid"], GUEST);
    assert_eq!(access["scp"], "read");
}

#[test]
fn a_guest_is_refused_without_its_home_password_or_where_it_is_not_a_guest() {
    let server = Server::start();
    // The home tenant checks the password; the guest object has none of its own.
    let wrong = server.sign_in_as(HOME, CLIENT, &[], GUEST_NAME, "synthetic-wrong-password");
    assert_eq!(wrong.status, 400, "{}", wrong.body);
    assert_eq!(wrong.header("location"), None);
    let body = wrong.json();
    assert_ne!(body["error_codes"], json!([50020]), "{}", wrong.body);
    no_tokens(&body);

    // A home account is unauthorized where the tenant holds no guest object for it, or holds one
    // naming another home tenant.
    for (tenant, username) in [(REGISTRATION, GUEST_NAME), (GUEST_HOME, MEMBER_NAME)] {
        let refused = server.sign_in_by_name(tenant, &[], username);
        assert_eq!(refused.status, 400, "{}", refused.body);
        assert_eq!(refused.header("location"), None);
        let body = refused.json();
        assert_eq!(body["error_codes"], json!([50020]), "{}", refused.body);
        no_tokens(&body);
    }
}
