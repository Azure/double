//! Exercises sign-in at the `organizations` and `common` aliases on the real host.
//!
//! The multitenant guide says a multitenant application sends its requests to `/common`, or to
//! `/organizations` when it admits only work and school accounts. Neither alias is a tenant: the
//! platform signs the user in, discovers which tenant the user is from, and issues tokens whose
//! issuer is that tenant's. Error AADSTS50194 refuses `/common` to an application that isn't
//! multitenant.

use crate::support::authority;
use crate::support::tenancy;
use authority::{form, no_tokens, parameter, send};
use serde_json::json;
use tenancy::{
    CALLBACK, CLIENT, GUEST, GUEST_ACCOUNT, GUEST_HOME, GUEST_NAME, HOME, HOME_CLIENT_SP, MEMBER,
    MEMBER_NAME, REGISTRATION, SINGLE, Server, UNKNOWN, account, not_found, posted, session,
};

#[test]
fn organizations_signs_a_member_in_as_their_home_tenant() {
    let server = Server::start();
    let page = server.sign_in(
        "organizations",
        CLIENT,
        &[("response_mode", "form_post"), ("client_info", "1")],
    );
    assert_eq!(page.status, 200, "{}", page.body);
    let home = json!({"uid":MEMBER,"utid":HOME});
    let info = posted(&page.body, "client_info").expect("posted client_info");
    assert_eq!(account(&json!(info)), home);
    assert_eq!(
        posted(&page.body, "state").as_deref(),
        Some("synthetic-state")
    );
    let code = posted(&page.body, "code").expect("posted code");

    // MSAL.NET redeems the code at the authority it was configured with.
    let redeemed = server.redeem("organizations", &code, &[("client_info", "1")]);
    assert_eq!(redeemed.status, 200, "{}", redeemed.body);
    let body = redeemed.json();
    assert_eq!(account(&body["client_info"]), home);
    // A multitenant validator reads the alias's keys and matches each key's issuer to `iss`.
    let (identity, key) = server.verified("organizations", &body["id_token"]);
    assert_eq!(identity["iss"], format!("{}{HOME}/v2.0", server.authority));
    assert_eq!(key["issuer"], identity["iss"]);
    assert_eq!(identity["tid"], HOME);
    assert_eq!(identity["oid"], MEMBER);
    assert_eq!(identity["aud"], CLIENT);
    assert_eq!(identity["nonce"], "synthetic-nonce");
    let access = server.claims(HOME, &body["access_token"]);
    assert_eq!(access["tid"], HOME);
    assert_eq!(access["scp"], "read");

    let refresh = body["refresh_token"].as_str().expect("refresh token");
    let refreshed = server.token(
        "organizations",
        CLIENT,
        &server.key,
        &[
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh),
            ("client_info", "1"),
        ],
    );
    assert_eq!(refreshed.status, 200, "{}", refreshed.body);
    let refreshed = refreshed.json();
    assert_eq!(account(&refreshed["client_info"]), home);
    assert_eq!(server.claims(HOME, &refreshed["access_token"])["tid"], HOME);
}

#[test]
fn common_signs_a_member_in_and_redeems_the_code_once() {
    let server = Server::start();
    let callback = server.sign_in("common", CLIENT, &[]);
    assert_eq!(callback.status, 302, "{}", callback.body);
    let location = callback.header("location").expect("callback");
    assert!(location.starts_with(CALLBACK), "{location}");
    assert_eq!(parameter(location, "state"), "synthetic-state");
    let code = parameter(location, "code");

    let redeemed = server.redeem("common", &code, &[]);
    assert_eq!(redeemed.status, 200, "{}", redeemed.body);
    let identity = server.claims(HOME, &redeemed.json()["id_token"]);
    assert_eq!(identity["iss"], format!("{}{HOME}/v2.0", server.authority));
    assert_eq!(identity["oid"], MEMBER);

    let replayed = server.redeem("common", &code, &[]);
    assert_eq!(replayed.status, 400, "{}", replayed.body);
    no_tokens(&replayed.json());
}

#[test]
fn the_aliases_refuse_a_single_tenant_application() {
    let server = Server::start();
    for alias in ["organizations", "common"] {
        let path = Server::authorize(alias, SINGLE, &[]);
        let refused = send(&server.authority, "GET", &path, "", &[]);
        assert_eq!(refused.status, 400, "{alias}: {}", refused.body);
        assert_eq!(refused.header("location"), None);
        let body = refused.json();
        assert_eq!(body["error_codes"], json!([50194]), "{body}");
        no_tokens(&body);

        let redeemed = server.token(
            alias,
            SINGLE,
            &server.key,
            &[
                ("grant_type", "authorization_code"),
                ("redirect_uri", CALLBACK),
                ("code", "synthetic-code"),
                ("code_verifier", "synthetic-verifier"),
            ],
        );
        assert_ne!(redeemed.status, 200, "{alias}: {}", redeemed.body);
        no_tokens(&redeemed.json());
    }
    // The tenant-specific endpoint AADSTS50194 points to still serves the application.
    let path = Server::authorize(REGISTRATION, SINGLE, &[]);
    let page = send(&server.authority, "GET", &path, "", &[]);
    assert_eq!(page.status, 200, "{}", page.body);
}

/// The aliases validate the client and its redirect URI before they refuse a flow they don't
/// implement, so the refusal returns to the registered callback in the requested response mode.
/// AADSTS50194 refuses a single-tenant application before its redirect URI is validated, so it
/// stays a JSON error.
#[test]
fn the_aliases_return_refusals_to_the_registered_callback() {
    let server = Server::start();
    let challenge = r#"{"access_token":{"acrs":{"essential":true,"value":"c25"}}}"#;
    for alias in ["organizations", "common"] {
        let path = Server::authorize(alias, CLIENT, &[("claims", challenge)]);
        let refused = send(&server.authority, "GET", &path, "", &[]);
        assert_eq!(refused.status, 302, "{alias}: {}", refused.body);
        let location = refused.header("location").expect("callback");
        assert!(location.starts_with(&format!("{CALLBACK}&")), "{location}");
        assert_eq!(parameter(location, "error"), "unsupported_operation");
        assert_eq!(parameter(location, "state"), "synthetic-state");
        assert!(!location.contains("code="), "{location}");

        let path = Server::authorize(
            alias,
            CLIENT,
            &[("claims", challenge), ("response_mode", "form_post")],
        );
        let page = send(&server.authority, "GET", &path, "", &[]);
        assert_eq!(page.status, 200, "{alias}: {}", page.body);
        assert_eq!(page.header("location"), None);
        assert!(
            page.body
                .contains(&format!(r#"<form method="post" action="{CALLBACK}">"#)),
            "{}",
            page.body
        );
        assert_eq!(
            posted(&page.body, "error").as_deref(),
            Some("unsupported_operation")
        );
        assert_eq!(
            posted(&page.body, "state").as_deref(),
            Some("synthetic-state")
        );
        assert_eq!(posted(&page.body, "code"), None);

        let path = Server::authorize(alias, SINGLE, &[("claims", challenge)]);
        let single = send(&server.authority, "GET", &path, "", &[]);
        assert_eq!(single.status, 400, "{alias}: {}", single.body);
        assert_eq!(single.header("location"), None);
        assert_eq!(single.json()["error_codes"], json!([50194]));
    }
}

#[test]
fn the_aliases_refuse_the_version_one_authorize_and_token_endpoints() {
    let server = Server::start();
    for alias in ["organizations", "common"] {
        for (method, endpoint) in [
            ("GET", "authorize"),
            ("POST", "authorize"),
            ("POST", "token"),
        ] {
            let path = format!("/{alias}/oauth2/{endpoint}");
            let refused = send(&server.authority, method, &path, "", &[]);
            assert_eq!(refused.status, 400, "{method} {path}: {}", refused.body);
            assert_eq!(refused.header("location"), None);
            let body = refused.json();
            assert_eq!(body["error"], "unsupported_operation", "{method} {path}");
            no_tokens(&body);
        }
    }
}

#[test]
fn consumers_signs_nobody_in() {
    let server = Server::start();
    let path = Server::authorize("consumers", CLIENT, &[]);
    let refused = send(&server.authority, "GET", &path, "", &[]);
    assert_eq!(refused.status, 400, "{}", refused.body);
    assert_eq!(refused.header("location"), None);
    no_tokens(&refused.json());
}

#[test]
fn the_alias_token_endpoint_asks_a_client_without_a_credential_for_one() {
    let server = Server::start();
    let signed_in = server.sign_in("organizations", CLIENT, &[]);
    assert_eq!(signed_in.status, 302, "{}", signed_in.body);
    let code = parameter(signed_in.header("location").expect("callback"), "code");
    let redeemed = server.redeem("organizations", &code, &[]);
    assert_eq!(redeemed.status, 200, "{}", redeemed.body);
    let refresh = redeemed.json()["refresh_token"]
        .as_str()
        .expect("refresh token")
        .to_owned();
    let refused = send(
        &server.authority,
        "POST",
        "/organizations/oauth2/v2.0/token",
        &form(&[
            ("grant_type", "refresh_token"),
            ("client_id", CLIENT),
            ("refresh_token", &refresh),
        ]),
        &[],
    );
    assert_eq!(refused.status, 401, "{}", refused.body);
    let body = refused.json();
    assert_eq!(body["error"], "invalid_client");
    // The error code reference's AADSTS7000218.
    assert_eq!(body["error_codes"], json!([7_000_218]));
    no_tokens(&body);
}

#[test]
fn the_alias_token_endpoint_doesnt_find_an_application_no_tenant_registers() {
    let server = Server::start();
    let signed_in = server.sign_in("organizations", CLIENT, &[]);
    assert_eq!(signed_in.status, 302, "{}", signed_in.body);
    let code = parameter(signed_in.header("location").expect("callback"), "code");
    for alias in ["organizations", "common"] {
        not_found(&server.token(
            alias,
            UNKNOWN,
            &server.key,
            &[
                ("grant_type", "authorization_code"),
                ("redirect_uri", CALLBACK),
                ("code", &code),
            ],
        ));
    }
    // Refusing the unknown client left the code for the client it was issued to.
    let redeemed = server.redeem("organizations", &code, &[]);
    assert_eq!(redeemed.status, 200, "{}", redeemed.body);
}

#[test]
fn an_alias_session_signs_in_again_without_a_form_until_sign_out_at_the_alias() {
    let server = Server::start();
    let first = server.sign_in("organizations", CLIENT, &[]);
    assert_eq!(first.status, 302, "{}", first.body);
    let cookie = session(&first);
    let path = Server::authorize("organizations", CLIENT, &[]);
    let silent = send(&server.authority, "GET", &path, "", &[("Cookie", &cookie)]);
    assert_eq!(silent.status, 302, "{}", silent.body);
    let code = parameter(silent.header("location").expect("callback"), "code");
    let redeemed = server.redeem("organizations", &code, &[]);
    assert_eq!(redeemed.status, 200, "{}", redeemed.body);
    assert_eq!(
        server.claims(HOME, &redeemed.json()["id_token"])["oid"],
        MEMBER
    );
    // The session belongs to the member's home tenant, so its own endpoint reuses it too.
    let home = Server::authorize(HOME, CLIENT, &[]);
    let reused = send(&server.authority, "GET", &home, "", &[("Cookie", &cookie)]);
    assert_eq!(reused.status, 302, "{}", reused.body);

    let signed_out = send(
        &server.authority,
        "GET",
        &format!(
            "/organizations/oauth2/v2.0/logout?{}",
            form(&[("post_logout_redirect_uri", CALLBACK), ("state", "bye")])
        ),
        "",
        &[("Cookie", &cookie)],
    );
    assert_eq!(signed_out.status, 302, "{}", signed_out.body);
    assert_eq!(
        signed_out.header("location"),
        Some(format!("{CALLBACK}&state=bye").as_str())
    );
    let again = send(&server.authority, "GET", &path, "", &[("Cookie", &cookie)]);
    assert_eq!(again.status, 200, "{}", again.body);
}

/// An alias session signs the member in again without a form, so a scope no imported delegated
/// grant covers is refused on the authorization request itself and returns to the registered
/// callback with the request's state.
#[test]
fn an_alias_session_without_a_grant_returns_to_the_registered_callback() {
    let server = Server::start();
    let first = server.sign_in("organizations", CLIENT, &[]);
    assert_eq!(first.status, 302, "{}", first.body);
    let cookie = session(&first);
    let consented = form(&[("scope", "openid offline_access api://synthetic/read")]);
    let unconsented = form(&[("scope", "openid offline_access api://synthetic/write")]);
    let path = Server::authorize("organizations", CLIENT, &[]).replace(&consented, &unconsented);
    assert!(path.contains(&unconsented), "{path}");
    let refused = send(&server.authority, "GET", &path, "", &[("Cookie", &cookie)]);
    assert_eq!(refused.status, 302, "{}", refused.body);
    let location = refused.header("location").expect("callback");
    assert!(location.starts_with(&format!("{CALLBACK}&")), "{location}");
    assert_eq!(parameter(location, "error"), "unsupported_operation");
    assert_eq!(parameter(location, "state"), "synthetic-state");
    assert!(!location.contains("code="), "{location}");
    assert_eq!(refused.header("set-cookie"), None);
}

#[test]
fn client_credentials_name_a_tenant_rather_than_an_alias() {
    let server = Server::start();
    for alias in ["organizations", "common"] {
        let refused = server.application_token(alias, CLIENT, &server.key);
        assert_eq!(refused.status, 400, "{alias}: {}", refused.body);
        no_tokens(&refused.json());
    }
    let issued = server.application_token(HOME, CLIENT, &server.key);
    assert_eq!(issued.status, 200, "{}", issued.body);
    assert_eq!(
        server.claims(HOME, &issued.json()["access_token"])["oid"],
        HOME_CLIENT_SP
    );
}

#[test]
fn the_aliases_refuse_a_wrong_password_and_an_unknown_domain() {
    let server = Server::start();
    for (username, password) in [
        (MEMBER_NAME, "synthetic-wrong-password"),
        ("member@unknown.example", "synthetic-wrong-password"),
    ] {
        let refused = server.sign_in_as("organizations", CLIENT, &[], username, password);
        assert_eq!(refused.status, 400, "{username}: {}", refused.body);
        assert_eq!(refused.header("location"), None);
        no_tokens(&refused.json());
    }
}

#[test]
fn organizations_signs_a_guest_in_at_its_home_tenant_rather_than_the_inviting_one() {
    let server = Server::start();
    let callback = server.sign_in_by_name("organizations", &[("client_info", "1")], GUEST_NAME);
    assert_eq!(callback.status, 302, "{}", callback.body);
    let location = callback.header("location").expect("callback");
    assert_eq!(
        account(&json!(parameter(location, "client_info"))),
        json!({"uid":GUEST_ACCOUNT,"utid":GUEST_HOME})
    );
    let redeemed = server.redeem("organizations", &parameter(location, "code"), &[]);
    assert_eq!(redeemed.status, 200, "{}", redeemed.body);
    let identity = server.claims(GUEST_HOME, &redeemed.json()["id_token"]);
    assert_eq!(identity["tid"], GUEST_HOME);
    assert_eq!(identity["oid"], GUEST_ACCOUNT);
    assert_ne!(identity["oid"], GUEST);
}
