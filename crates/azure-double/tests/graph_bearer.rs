//! Exercises the bearer check in front of Microsoft Graph with tokens from the instance's own
//! authority, so a change to where the check lives can be compared on the same requests.
//!
//! A resource server accepts an access token only when its signature verifies with a key from the
//! issuer's discovery document, its `aud` names the resource, and the current time falls between
//! `nbf` and `exp`, as the
//! [access tokens](https://learn.microsoft.com/en-us/entra/identity-platform/access-tokens)
//! page describes. Microsoft Graph then needs an application role or a delegated user. Every
//! refusal is the 401 `InvalidAuthenticationToken` error that
//! [Microsoft Graph errors](https://learn.microsoft.com/en-us/graph/errors) lists.

#[path = "support/authority.rs"]
#[expect(dead_code, reason = "these tests need only the request helpers")]
mod authority;
#[path = "support/instance.rs"]
#[expect(
    dead_code,
    reason = "these tests need only the process and its commands"
)]
mod instance;
#[path = "support/unseeded.rs"]
mod unseeded;

use authority::{Answer, decode, form, parameter, random, send};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use instance::Instance;
use ring::digest;
use serde_json::{Value, json};

const BIN: &str = env!("CARGO_BIN_EXE_azure-double");
const TENANT: &str = "11111111-1111-4111-8111-111111111111";
const CLIENT: &str = "33333333-3333-4333-8333-333333333333";
const CLIENT_SP: &str = "77777777-7777-4777-8777-777777777777";
/// A second client that holds no Microsoft Graph application role.
const UNASSIGNED: &str = "88888888-8888-4888-8888-888888888888";
const UNASSIGNED_SP: &str = "99999999-9999-4999-8999-999999999999";
const USER: &str = "44444444-4444-4444-8444-444444444444";
/// Microsoft Graph's application ID and its `User.Read.All` application permission.
const GRAPH: &str = "00000003-0000-0000-c000-000000000000";
const GRAPH_SP: &str = "55555555-5555-4555-8555-555555555555";
const USER_READ_ALL: &str = "df021288-bdef-4463-88db-98f22de89214";
/// A resource other than Microsoft Graph, with a role the first client holds.
const OTHER: &str = "https://other.example";
const OTHER_APP: &str = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
const OTHER_SP: &str = "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb";
const OTHER_ROLE: &str = "cccccccc-cccc-4ccc-8ccc-cccccccccccc";
const CALLBACK: &str = "http://127.0.0.1:5381/callback";
const VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
/// The stopped service time every token here is issued at.
const SELECTED: &str = "2030-01-02T03:04:05Z";
/// `SELECTED` in seconds since 1970.
const SELECTED_SECONDS: u64 = 1_893_553_445;

/// A running instance with one tenant whose first client may read Microsoft Graph as itself.
struct Server {
    instance: Instance,
    password: String,
    secret: String,
    unassigned_secret: String,
}

impl Server {
    fn start() -> Self {
        let server = Self {
            instance: Instance::start(BIN, &[]),
            password: random(),
            secret: random(),
            unassigned_secret: random(),
        };
        let credential = |secret: &str| {
            json!([{"keyId":"66666666-6666-4666-8666-666666666666","secretText":secret,
                "startDateTime":"2020-01-01T00:00:00Z","endDateTime":"2099-01-01T00:00:00Z"}])
        };
        let document = json!({
            "organization":{"id":TENANT,"verifiedDomains":[{"name":"tenant.example"}]},
            "users":[{"id":USER,"accountEnabled":true,"userType":"Member",
                "displayName":"Synthetic Member","userPrincipalName":"member@tenant.example",
                "passwordProfile":{"password":server.password}}],
            "applications":[
                {"id":CLIENT,"appId":CLIENT,"web":{"redirectUris":[CALLBACK]},
                    "passwordCredentials":credential(&server.secret)},
                {"id":UNASSIGNED,"appId":UNASSIGNED,
                    "passwordCredentials":credential(&server.unassigned_secret)}],
            "servicePrincipals":[{"id":CLIENT_SP,"appId":CLIENT},
                {"id":UNASSIGNED_SP,"appId":UNASSIGNED},
                {"id":GRAPH_SP,"appId":GRAPH,"servicePrincipalNames":
                    [GRAPH,"https://graph.microsoft.com","https://graph.microsoft.com/"],
                    "appRoles":[{"id":USER_READ_ALL,"value":"User.Read.All","isEnabled":true,
                        "allowedMemberTypes":["Application"]}]},
                {"id":OTHER_SP,"appId":OTHER_APP,"servicePrincipalNames":[OTHER],
                    "appRoles":[{"id":OTHER_ROLE,"value":"Other.Read","isEnabled":true,
                        "allowedMemberTypes":["Application"]}]}],
            "appRoleAssignments":[
                {"id":"graph-reader","principalId":CLIENT_SP,"resourceId":GRAPH_SP,
                    "appRoleId":USER_READ_ALL},
                {"id":"other-reader","principalId":CLIENT_SP,"resourceId":OTHER_SP,
                    "appRoleId":OTHER_ROLE}],
            "oauth2PermissionGrants":[{"id":"graph-consent","clientId":CLIENT_SP,
                "resourceId":GRAPH_SP,"consentType":"AllPrincipals","scope":"User.Read"}]
        });
        let imported = send(
            server.instance.endpoint("portal"),
            "POST",
            "/api/management/tenants",
            &json!({"document":document}).to_string(),
            &[],
        );
        assert_eq!(imported.status, 200, "{}", imported.body);
        server.instance.run_json(&["time", "stop"]);
        server.set(SELECTED);
        server
    }

    fn set(&self, instant: &str) {
        self.instance
            .run_json(&["time", "set", "--instant", instant]);
    }

    /// An app-only token from `client` for the resource that `resource` names.
    fn app_token(&self, client: &str, secret: &str, resource: &str) -> String {
        let issued = send(
            self.instance.endpoint("authority"),
            "POST",
            &format!("/{TENANT}/oauth2/v2.0/token"),
            &form(&[
                ("grant_type", "client_credentials"),
                ("client_id", client),
                ("client_secret", secret),
                ("scope", &format!("{resource}/.default")),
            ]),
            &[],
        );
        assert_eq!(issued.status, 200, "{}", issued.body);
        issued.json()["access_token"]
            .as_str()
            .expect("an access token")
            .to_owned()
    }

    /// The first client's token for Microsoft Graph's `resource` identifier.
    fn graph_token(&self, resource: &str) -> String {
        self.app_token(CLIENT, &self.secret, resource)
    }

    /// A delegated token for the member, signed in through the authorization-code flow.
    fn member_token(&self) -> String {
        let challenge =
            URL_SAFE_NO_PAD.encode(digest::digest(&digest::SHA256, VERIFIER.as_bytes()));
        let path = format!(
            "/{TENANT}/oauth2/v2.0/authorize?{}",
            form(&[
                ("client_id", CLIENT),
                ("redirect_uri", CALLBACK),
                ("response_type", "code"),
                ("scope", "https://graph.microsoft.com/User.Read"),
                ("code_challenge", &challenge),
                ("code_challenge_method", "S256"),
            ])
        );
        let credentials = form(&[
            ("username", "member@tenant.example"),
            ("password", &self.password),
        ]);
        let authority = self.instance.endpoint("authority");
        let signed_in = send(authority, "POST", &path, &credentials, &[]);
        assert_eq!(signed_in.status, 302, "{}", signed_in.body);
        let code = parameter(signed_in.header("location").expect("callback"), "code");
        let redeemed = send(
            authority,
            "POST",
            &format!("/{TENANT}/oauth2/v2.0/token"),
            &form(&[
                ("grant_type", "authorization_code"),
                ("client_id", CLIENT),
                ("client_secret", &self.secret),
                ("redirect_uri", CALLBACK),
                ("code", &code),
                ("code_verifier", VERIFIER),
            ]),
            &[],
        );
        assert_eq!(redeemed.status, 200, "{}", redeemed.body);
        redeemed.json()["access_token"]
            .as_str()
            .expect("an access token")
            .to_owned()
    }

    /// Microsoft Graph's answer to `GET path` with the `Authorization` header `authorization`,
    /// or with none.
    fn read(&self, path: &str, authorization: Option<&str>) -> Answer {
        let mut headers = vec![("Accept", "application/json")];
        if let Some(value) = authorization {
            headers.push(("Authorization", value));
        }
        send(self.instance.endpoint("graph"), "GET", path, "", &headers)
    }

    /// Reads the member with `authorization` and checks Microsoft Graph returned the member.
    fn reads_member(&self, authorization: &str) {
        let answer = self.read(&format!("/v1.0/users/{USER}"), Some(authorization));
        assert_eq!(answer.status, 200, "{}", answer.body);
        let user = answer.json();
        assert_eq!(user["id"], USER);
        assert_eq!(user["displayName"], "Synthetic Member");
        assert_eq!(user["userPrincipalName"], "member@tenant.example");
    }

    /// Reads the member with `authorization` and checks Microsoft Graph refused the token.
    fn refuses(&self, authorization: Option<&str>) {
        let answer = self.read(&format!("/v1.0/users/{USER}"), authorization);
        assert_eq!(answer.status, 401, "{}", answer.body);
        assert_eq!(
            answer.json()["error"]["code"],
            "InvalidAuthenticationToken",
            "{}",
            answer.body
        );
    }
}

/// The claims of a token, read without checking its signature.
fn claims(token: &str) -> Value {
    let payload = token.split('.').nth(1).expect("a JWS payload");
    serde_json::from_slice(&decode(payload)).expect("claims")
}

/// `token` with its header or claims replaced, keeping the original signature.
fn altered(token: &str, part: usize, change: impl FnOnce(&mut Value)) -> String {
    let mut parts: Vec<String> = token.split('.').map(str::to_owned).collect();
    let mut value: Value = serde_json::from_slice(&decode(&parts[part])).expect("JSON part");
    change(&mut value);
    parts[part] = URL_SAFE_NO_PAD.encode(value.to_string());
    parts.join(".")
}

/// Microsoft Graph accepts a token for each of its three resource identifiers, with the scheme
/// in any case, and refuses one whose `aud` differs from them in case.
#[test]
fn graph_accepts_each_of_its_audiences() {
    let server = Server::start();
    for resource in [
        "https://graph.microsoft.com",
        "https://graph.microsoft.com/",
        GRAPH,
    ] {
        let token = server.graph_token(resource);
        let claims = claims(&token);
        assert_eq!(claims["aud"], resource);
        assert_eq!(claims["roles"], json!(["User.Read.All"]));
        server.reads_member(&format!("Bearer {token}"));
    }
    let token = server.graph_token("https://graph.microsoft.com");
    server.reads_member(&format!("bearer {token}"));
    server.reads_member(&format!("BEARER {token}"));

    let shouted = server.graph_token("HTTPS://GRAPH.MICROSOFT.COM");
    assert_eq!(claims(&shouted)["aud"], "HTTPS://GRAPH.MICROSOFT.COM");
    server.refuses(Some(&format!("Bearer {shouted}")));
}

/// A valid token for another resource is refused even though it carries a role, and a valid
/// Microsoft Graph token that carries neither a role nor a delegated scope is denied the read with
/// Graph's 403 `Authorization_RequestDenied`.
#[test]
fn graph_refuses_other_audiences_and_callers_without_a_role() {
    let server = Server::start();
    let other = server.graph_token(OTHER);
    assert_eq!(claims(&other)["aud"], OTHER);
    assert_eq!(claims(&other)["roles"], json!(["Other.Read"]));
    server.refuses(Some(&format!("Bearer {other}")));

    let roleless = server.app_token(
        UNASSIGNED,
        &server.unassigned_secret,
        "https://graph.microsoft.com",
    );
    let roleless_claims = claims(&roleless);
    assert_eq!(roleless_claims["aud"], "https://graph.microsoft.com");
    assert_eq!(roleless_claims.get("roles"), None);
    assert_eq!(roleless_claims.get("scp"), None);
    let denied = server.read(
        &format!("/v1.0/users/{USER}"),
        Some(&format!("Bearer {roleless}")),
    );
    assert_eq!(denied.status, 403, "{}", denied.body);
    assert_eq!(
        denied.json()["error"]["code"],
        "Authorization_RequestDenied",
        "{}",
        denied.body
    );
}

/// A missing, malformed or altered token is refused, while the same token unaltered is accepted.
#[test]
fn graph_refuses_malformed_and_altered_tokens() {
    let server = Server::start();
    let token = server.graph_token("https://graph.microsoft.com");
    server.reads_member(&format!("Bearer {token}"));

    server.refuses(None);
    server.refuses(Some(&format!("Basic {token}")));
    server.refuses(Some("Bearer"));
    server.refuses(Some(&format!("Bearer{token}")));
    server.refuses(Some(&format!("Bearer {token}.extra")));
    let (unsigned, _) = token.rsplit_once('.').expect("a signature");
    server.refuses(Some(&format!("Bearer {unsigned}")));
    server.refuses(Some(&format!("Bearer {unsigned}.")));
    server.refuses(Some(&format!(
        "Bearer {}",
        altered(&token, 0, |header| header["alg"] = json!("none"))
    )));
    server.refuses(Some(&format!(
        "Bearer {}",
        altered(&token, 0, |header| header["kid"] = json!("absent-key"))
    )));
    server.refuses(Some(&format!(
        "Bearer {}",
        altered(&token, 1, |claims| claims["exp"] =
            json!(SELECTED_SECONDS + 7200))
    )));
    server.refuses(Some(&format!(
        "Bearer {}",
        altered(&token, 1, |claims| claims["aud"] = json!(GRAPH))
    )));
}

/// The token's lifetime is checked on the service clock: it's accepted from `nbf` until the
/// second before `exp`.
#[test]
fn graph_checks_the_token_lifetime_on_the_service_clock() {
    let server = Server::start();
    let token = server.graph_token("https://graph.microsoft.com");
    let claims = claims(&token);
    assert_eq!(claims["nbf"], SELECTED_SECONDS);
    assert_eq!(claims["exp"], SELECTED_SECONDS + 3600);
    let bearer = format!("Bearer {token}");

    server.reads_member(&bearer);
    server.set("2030-01-02T03:04:04Z");
    server.refuses(Some(&bearer));
    server.set("2030-01-02T04:04:04Z");
    server.reads_member(&bearer);
    server.set("2030-01-02T04:04:05Z");
    server.refuses(Some(&bearer));
}

/// A signed-in member's delegated token reads the member's own profile.
#[test]
fn graph_accepts_a_delegated_member_token() {
    let server = Server::start();
    let token = server.member_token();
    let claims = claims(&token);
    assert_eq!(claims["oid"], USER);
    assert!(
        claims["scp"]
            .as_str()
            .is_some_and(|scope| !scope.is_empty())
    );

    let me = server.read("/v1.0/me", Some(&format!("Bearer {token}")));
    assert_eq!(me.status, 200, "{}", me.body);
    assert_eq!(me.json()["id"], USER);
    assert_eq!(me.json()["userPrincipalName"], "member@tenant.example");
}
