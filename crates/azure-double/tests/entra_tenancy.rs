//! Exercises sign-in and client authentication across tenants on the real host.
//!
//! The Microsoft identity platform's multitenant guide says the application object and its
//! credentials stay in the tenant that registered it, and that consent in another tenant creates a
//! service principal there, which holds that tenant's consent and app role assignments.

#[path = "support/authority.rs"]
mod authority;

use std::ops::Deref;

use authority::{
    Answer, CertificateKey, Host, decode, form, keyed, no_tokens, parameter, random, send,
};
use base64::{
    Engine as _,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
use ring::digest;
use serde_json::{Value, json};

/// The tenant that registered the applications.
const REGISTRATION: &str = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
/// The users' tenant, which holds only the applications' service principals.
const HOME: &str = "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb";
/// A multitenant application (`AzureADMultipleOrgs`).
const CLIENT: &str = "33333333-3333-4333-8333-333333333333";
/// A single-tenant application (`AzureADMyOrg`, the default audience).
const SINGLE: &str = "34343434-3434-4434-8434-343434343434";
const HOME_CLIENT_SP: &str = "77777777-7777-4777-8777-777777777777";
const MEMBER: &str = "44444444-4444-4444-8444-444444444444";
const RESOURCE: &str = "55555555-5555-4555-8555-555555555555";
const ROLE: &str = "56565656-5656-4656-8656-565656565656";
const CALLBACK: &str = "http://127.0.0.1:5381/callback?application=test";
const VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";

struct Server {
    host: Host,
    key: CertificateKey,
    password: String,
}

impl Deref for Server {
    type Target = Host;
    fn deref(&self) -> &Host {
        &self.host
    }
}

impl Server {
    fn start() -> Self {
        let server = Self {
            host: Host::start(),
            key: CertificateKey::generate(),
            password: random(),
        };
        server.import(&server.registration());
        server.import(&server.home());
        server
    }

    /// The registering tenant: both application objects, with their certificate and redirect URI.
    fn registration(&self) -> Value {
        let application = |id: &str, app_id: &str, audience: &str| {
            json!({"id":id,"appId":app_id,"signInAudience":audience,
                "web":{"redirectUris":[CALLBACK]},
                "keyCredentials":[{"keyId":"12121212-1212-4212-8212-121212121212",
                    "type":"AsymmetricX509Cert","usage":"Verify",
                    "key":STANDARD.encode(&self.key.certificate)}]})
        };
        json!({
            "organization":{"id":REGISTRATION,
                "verifiedDomains":[{"name":"registration.example","isDefault":true}]},
            "applications":[
                application("81818181-8181-4181-8181-818181818181", CLIENT, "AzureADMultipleOrgs"),
                application("82828282-8282-4282-8282-828282828282", SINGLE, "AzureADMyOrg")],
            "servicePrincipals":[
                {"id":"91919191-9191-4191-8191-919191919191","appId":CLIENT},
                {"id":"92929292-9292-4292-8292-929292929292","appId":SINGLE},
                {"id":"93939393-9393-4393-8393-939393939393","appId":RESOURCE,
                    "servicePrincipalNames":["api://synthetic"]}]
        })
    }

    /// The users' tenant: a member, both clients' service principals with no application object,
    /// and the resource's app role, assignments and delegated consent.
    fn home(&self) -> Value {
        json!({
            "organization":{"id":HOME,"verifiedDomains":[{"name":"contoso.example","isDefault":true}]},
            "users":[{"id":MEMBER,"accountEnabled":true,"userType":"Member",
                "displayName":"Synthetic Member","userPrincipalName":"member@contoso.example",
                "passwordProfile":{"password":self.password}}],
            "servicePrincipals":[
                {"id":HOME_CLIENT_SP,"appId":CLIENT},
                {"id":"78787878-7878-4878-8878-787878787878","appId":SINGLE},
                {"id":"58585858-5858-4858-8858-585858585858","appId":RESOURCE,
                    "servicePrincipalNames":["api://synthetic"],
                    "appRoles":[{"id":ROLE,"value":"Data.Read.All","isEnabled":true,
                        "allowedMemberTypes":["Application"],"displayName":"Read data",
                        "description":"Read all data"}]}],
            "appRoleAssignments":[
                {"id":"client-role","principalId":HOME_CLIENT_SP,
                    "resourceId":"58585858-5858-4858-8858-585858585858","appRoleId":ROLE},
                {"id":"single-role","principalId":"78787878-7878-4878-8878-787878787878",
                    "resourceId":"58585858-5858-4858-8858-585858585858","appRoleId":ROLE}],
            "oauth2PermissionGrants":[{"id":"client-consent","clientId":HOME_CLIENT_SP,
                "resourceId":"58585858-5858-4858-8858-585858585858",
                "consentType":"AllPrincipals","scope":"read"}]
        })
    }

    /// Sends a token request at `tenant` authenticated with a PS256 assertion from `key`, which
    /// names that tenant's token endpoint as its audience.
    fn token(
        &self,
        tenant: &str,
        client: &str,
        key: &CertificateKey,
        fields: &[(&str, &str)],
    ) -> Answer {
        let assertion = key.assertion(
            client,
            &format!("{}{tenant}/oauth2/v2.0/token", self.authority),
        );
        let mut fields = fields.to_vec();
        fields.extend([
            ("client_id", client),
            (
                "client_assertion_type",
                "urn:ietf:params:oauth:client-assertion-type:jwt-bearer",
            ),
            ("client_assertion", &assertion),
        ]);
        send(
            &self.authority,
            "POST",
            &format!("/{tenant}/oauth2/v2.0/token"),
            &form(&fields),
            &[],
        )
    }

    fn application_token(&self, tenant: &str, client: &str, key: &CertificateKey) -> Answer {
        self.token(
            tenant,
            client,
            key,
            &[
                ("grant_type", "client_credentials"),
                ("scope", "api://synthetic/.default"),
            ],
        )
    }

    /// The claims of a token `tenant` signed, checked with that tenant's published keys.
    fn claims(&self, tenant: &str, token: &Value) -> Value {
        let keys = send(
            &self.authority,
            "GET",
            &format!("/{tenant}/discovery/v2.0/keys"),
            "",
            &[],
        );
        assert_eq!(keys.status, 200, "{}", keys.body);
        keyed(token.as_str().expect("token"), &keys.json()).0
    }

    fn authorize(tenant: &str, client: &str, extra: &[(&str, &str)]) -> String {
        let challenge =
            URL_SAFE_NO_PAD.encode(digest::digest(&digest::SHA256, VERIFIER.as_bytes()));
        let mut fields = vec![
            ("client_id", client),
            ("redirect_uri", CALLBACK),
            ("response_type", "code"),
            ("scope", "openid offline_access api://synthetic/read"),
            ("code_challenge", &challenge),
            ("code_challenge_method", "S256"),
            ("state", "synthetic-state"),
            ("nonce", "synthetic-nonce"),
        ];
        fields.extend_from_slice(extra);
        format!("/{tenant}/oauth2/v2.0/authorize?{}", form(&fields))
    }

    /// Signs the member in at `tenant` and returns the callback response.
    fn sign_in(&self, tenant: &str, client: &str, extra: &[(&str, &str)]) -> Answer {
        let path = Self::authorize(tenant, client, extra);
        let page = send(&self.authority, "GET", &path, "", &[]);
        assert_eq!(page.status, 200, "{}", page.body);
        let body = form(&[
            ("username", "member@contoso.example"),
            ("password", &self.password),
        ]);
        send(&self.authority, "POST", &path, &body, &[])
    }

    /// Redeems `code` at `tenant` with the registered certificate.
    fn redeem(&self, tenant: &str, code: &str, extra: &[(&str, &str)]) -> Answer {
        let mut fields = vec![
            ("grant_type", "authorization_code"),
            ("redirect_uri", CALLBACK),
            ("code", code),
            ("code_verifier", VERIFIER),
        ];
        fields.extend_from_slice(extra);
        self.token(tenant, CLIENT, &self.key, &fields)
    }
}

/// The home account a `client_info` value names, as MSAL.NET's `ClientInfo` reads it.
fn account(client_info: &Value) -> Value {
    serde_json::from_slice(&decode(client_info.as_str().expect("client_info"))).expect("JSON")
}

/// The value of the hidden `form_post` field `name`.
fn posted(page: &str, name: &str) -> Option<String> {
    let marker = format!("name=\"{name}\" value=\"");
    let start = page.find(&marker)? + marker.len();
    Some(page[start..start + page[start..].find('"')?].to_owned())
}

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
    let session = callback
        .header("set-cookie")
        .expect("session cookie")
        .split(';')
        .next()
        .expect("cookie pair")
        .to_owned();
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
