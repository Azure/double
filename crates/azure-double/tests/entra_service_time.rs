//! Exercises the sign-in authority on the instance's service clock, set with the `azure-double
//! time` commands the way a test harness sets it.
//!
//! The clock operations are the ones
//! [ambient conditions](https://github.com/Azure/double/blob/main/docs/design/ambient-conditions.md#clock-operations)
//! defines. Every provider reads the one clock, so a token the authority issues after a test sets
//! the time is dated in that time, and Microsoft Graph checks its lifetime in the same time. An
//! authorization code expires 60 seconds after it's issued, which the
//! [authorization-code documentation](https://learn.microsoft.com/en-us/entra/identity-platform/v2-oauth2-auth-code-flow#successful-response)
//! describes as "about 1 minute", so a test can expire one by moving the clock.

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

use authority::{Answer, decode, form, no_tokens, parameter, random, send};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use instance::Instance;
use ring::digest;
use serde_json::{Value, json};

const BIN: &str = env!("CARGO_BIN_EXE_azure-double");
const TENANT: &str = "11111111-1111-4111-8111-111111111111";
const CLIENT: &str = "33333333-3333-4333-8333-333333333333";
const CLIENT_SP: &str = "77777777-7777-4777-8777-777777777777";
const USER: &str = "44444444-4444-4444-8444-444444444444";
/// Microsoft Graph's application ID and its `User.Read.All` application permission.
const GRAPH: &str = "00000003-0000-0000-c000-000000000000";
const GRAPH_SP: &str = "55555555-5555-4555-8555-555555555555";
const USER_READ_ALL: &str = "df021288-bdef-4463-88db-98f22de89214";
const CALLBACK: &str = "http://127.0.0.1:5381/callback";
const VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
/// An instant past the lifetime of any token issued at the time of a host running these tests.
const SELECTED: &str = "2030-01-02T03:04:05Z";
/// `SELECTED` in seconds since 1970.
const SELECTED_SECONDS: u64 = 1_893_553_445;

/// A running instance with one tenant: a confidential client that may read Microsoft Graph as
/// itself, and a member who has consented to it signing in.
struct Server {
    instance: Instance,
    password: String,
    secret: String,
}

impl Server {
    fn start() -> Self {
        let server = Self {
            instance: Instance::start(BIN, &[]),
            password: random(),
            secret: random(),
        };
        let document = json!({
            "organization":{"id":TENANT,"verifiedDomains":[{"name":"tenant.example"}]},
            "users":[{"id":USER,"accountEnabled":true,"userType":"Member",
                "displayName":"Synthetic Member","userPrincipalName":"member@tenant.example",
                "mail":"member+tag@tenant.example",
                "passwordProfile":{"password":server.password}}],
            "applications":[{"id":CLIENT,"appId":CLIENT,"web":{"redirectUris":[CALLBACK]},
                "passwordCredentials":[{"keyId":"66666666-6666-4666-8666-666666666666",
                    "secretText":server.secret,"startDateTime":"2020-01-01T00:00:00Z",
                    "endDateTime":"2099-01-01T00:00:00Z"}]}],
            "servicePrincipals":[{"id":CLIENT_SP,"appId":CLIENT},
                {"id":GRAPH_SP,"appId":GRAPH,
                    "servicePrincipalNames":[GRAPH,"https://graph.microsoft.com"],
                    "appRoles":[{"id":USER_READ_ALL,"value":"User.Read.All","isEnabled":true,
                        "allowedMemberTypes":["Application"]}]}],
            "appRoleAssignments":[{"id":"graph-reader","principalId":CLIENT_SP,
                "resourceId":GRAPH_SP,"appRoleId":USER_READ_ALL}],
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
        server
    }

    /// Stops the service clock at `instant`.
    fn stop_at(&self, instant: &str) {
        self.instance.run_json(&["time", "stop"]);
        self.set(instant);
    }

    fn set(&self, instant: &str) {
        self.instance
            .run_json(&["time", "set", "--instant", instant]);
    }

    fn token(&self, fields: &[(&str, &str)]) -> Answer {
        send(
            self.instance.endpoint("authority"),
            "POST",
            &format!("/{TENANT}/oauth2/v2.0/token"),
            &form(fields),
            &[],
        )
    }

    /// Signs the member in for Microsoft Graph and returns the authorization code.
    fn login(&self) -> String {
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
        let signed_in = send(
            self.instance.endpoint("authority"),
            "POST",
            &path,
            &credentials,
            &[],
        );
        assert_eq!(signed_in.status, 302, "{}", signed_in.body);
        parameter(signed_in.header("location").expect("callback"), "code")
    }

    fn redeem(&self, code: &str) -> Answer {
        self.token(&[
            ("grant_type", "authorization_code"),
            ("client_id", CLIENT),
            ("client_secret", &self.secret),
            ("redirect_uri", CALLBACK),
            ("code", code),
            ("code_verifier", VERIFIER),
        ])
    }
}

/// The claims of a token, read without checking its signature.
fn claims(token: &str) -> Value {
    let payload = token.split('.').nth(1).expect("a JWS payload");
    serde_json::from_slice(&decode(payload)).expect("claims")
}

fn graph_token(server: &Server) -> String {
    let issued = server.token(&[
        ("grant_type", "client_credentials"),
        ("client_id", CLIENT),
        ("client_secret", &server.secret),
        ("scope", "https://graph.microsoft.com/.default"),
    ]);
    assert_eq!(issued.status, 200, "{}", issued.body);
    issued.json()["access_token"]
        .as_str()
        .expect("an access token")
        .to_owned()
}

#[test]
fn graph_users_filter_distinguishes_spaces_from_encoded_plus() {
    let server = Server::start();
    server.stop_at(SELECTED);
    let authorization = format!("Bearer {}", graph_token(&server));
    let get = |path: &str| {
        send(
            server.instance.endpoint("graph"),
            "GET",
            path,
            "",
            &[("Authorization", &authorization)],
        )
    };
    for filter in [
        "userPrincipalName%20eq%20'member@tenant.example'",
        "mail%20eq%20'member%2Btag@tenant.example'",
        "mail+eq+'member%2Btag@tenant.example'",
        "userPrincipalName+eq+'member@tenant.example'",
        "displayName+eq+'Synthetic+Member'",
    ] {
        let users = get(&format!("/v1.0/users?$filter={filter}&$select=id"));
        assert_eq!(users.status, 200, "{filter}: {}", users.body);
        let body = users.json();
        assert_eq!(body["value"].as_array().expect("user list").len(), 1);
        assert_eq!(body["value"][0]["id"], USER);
    }
    let absent = get("/v1.0/users?$filter=mail+eq+'member+tag@tenant.example'");
    assert_eq!(absent.status, 200);
    assert_eq!(absent.json()["value"], json!([]));
    for path in [
        "/v1.0/users?$filter=mail+eq+'bad%2G'",
        "/v1.0/users/member@tenant.example?$filter=displayName+eq+'Synthetic+Member'",
    ] {
        assert_eq!(get(path).status, 501, "{path}");
    }
}

/// A test that sets the service time past the lifetime of a token issued at the host's time
/// still gets a token Microsoft Graph accepts, because the authority dates it in service time.
#[test]
fn graph_accepts_a_token_issued_in_service_time() {
    let server = Server::start();
    server.stop_at(SELECTED);
    let token = graph_token(&server);
    let users = send(
        server.instance.endpoint("graph"),
        "GET",
        "/v1.0/users",
        "",
        &[
            ("Accept", "application/json"),
            ("Authorization", &format!("Bearer {token}")),
        ],
    );
    assert_eq!(users.status, 200, "{}", users.body);
    assert_eq!(users.json()["value"][0]["id"], USER);

    let claims = claims(&token);
    assert_eq!(claims["nbf"], SELECTED_SECONDS);
    assert_eq!(claims["exp"], SELECTED_SECONDS + 3600);
}

/// An authorization code redeems 59 seconds after it's issued in service time, and is refused
/// 61 seconds after, without any wait on the host.
#[test]
fn an_authorization_code_expires_in_service_time() {
    let server = Server::start();
    server.stop_at(SELECTED);
    let fresh = server.login();
    server.set("2030-01-02T03:05:04Z");
    let redeemed = server.redeem(&fresh);
    assert_eq!(redeemed.status, 200, "{}", redeemed.body);
    assert!(redeemed.json()["access_token"].is_string());

    let stale = server.login();
    server.set("2030-01-02T03:06:05Z");
    let refused = server.redeem(&stale);
    assert_eq!(refused.status, 400, "{}", refused.body);
    let body = refused.json();
    assert_eq!(body["error"], "invalid_grant");
    no_tokens(&body);
}
