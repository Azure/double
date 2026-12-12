//! Exercises the authority on the real host, seeded through its management API.

use std::{
    fmt::Write as _,
    io::{BufRead as _, BufReader, Read as _, Write as _},
    net::TcpStream,
    process::{Child, Command, Stdio},
    sync::mpsc,
    thread,
    time::Duration,
};

use aws_lc_rs::encoding::{AsDer, Pkcs8V1Der};
use base64::{
    Engine as _,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
use ring::{
    digest,
    rand::{SecureRandom as _, SystemRandom},
    signature,
};
use serde_json::{Value, json};

const TENANT: &str = "11111111-1111-4111-8111-111111111111";
const OTHER: &str = "22222222-2222-4222-8222-222222222222";
const CLIENT: &str = "33333333-3333-4333-8333-333333333333";
const CLIENT_SP: &str = "77777777-7777-4777-8777-777777777777";
const USER: &str = "44444444-4444-4444-8444-444444444444";
const RESOURCE: &str = "55555555-5555-4555-8555-555555555555";
const LEGACY: &str = "99999999-9999-4999-8999-999999999999";
const LEGACY_NAME: &str = "https://legacy.example";
const CALLBACK: &str = "http://127.0.0.1:5381/callback?application=test";
const VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
const SCOPE: &str = "api://synthetic/read";
const LIMIT: Duration = Duration::from_secs(60);

struct Server {
    child: Child,
    portal: String,
    authority: String,
    password: String,
    secret: String,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Server {
    fn start() -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_azure-double"))
            .args([
                "start",
                "--portal-port",
                "0",
                "--resource-manager-port",
                "0",
                "--authority-port",
                "0",
                "--graph-port",
                "0",
                "--key-vault-port",
                "0",
                "--output",
                "json",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("host starts");
        let stdout = child.stdout.take().expect("stdout");
        let (sender, receiver) = mpsc::channel();
        thread::spawn(move || {
            let mut line = String::new();
            let result = BufReader::new(stdout).read_line(&mut line).map(|_| line);
            let _ = sender.send(result);
        });
        let line = match receiver.recv_timeout(LIMIT) {
            Ok(Ok(line)) if !line.is_empty() => line,
            other => {
                let _ = child.kill();
                let _ = child.wait();
                panic!("host readiness failed: {other:?}");
            }
        };
        let ready: Value = serde_json::from_str(&line).expect("startup JSON");
        let server = Self {
            child,
            portal: ready["endpoints"]["portal"]
                .as_str()
                .expect("portal")
                .to_owned(),
            authority: ready["endpoints"]["authority"]
                .as_str()
                .expect("authority")
                .to_owned(),
            password: random(),
            secret: random(),
        };
        for tenant in [TENANT, OTHER] {
            let body = json!({"document":server.document(tenant)}).to_string();
            let imported = send(
                &server.portal,
                "POST",
                "/api/management/tenants",
                &body,
                &[],
            );
            assert_eq!(imported.status, 200, "{}", imported.body);
        }
        server
    }

    fn document(&self, tenant: &str) -> Value {
        json!({
            "organization":{"id":tenant,"verifiedDomains":[{"name":format!("{tenant}.example")}]},
            "users":[{"id":USER,"accountEnabled":true,"userType":"Member",
                      "displayName":"Synthetic Member",
                      "userPrincipalName":format!("member@{tenant}.example"),
                      "passwordProfile":{"password":self.password}}],
            "applications":[{"id":CLIENT,"appId":CLIENT,
                "web":{"redirectUris":[CALLBACK]},
                "passwordCredentials":[{"keyId":"66666666-6666-4666-8666-666666666666",
                    "secretText":self.secret,"startDateTime":"2020-01-01T00:00:00Z",
                    "endDateTime":"2099-01-01T00:00:00Z"}]},
                {"id":"88888888-8888-4888-8888-888888888888","appId":RESOURCE,
                    "api":{"requestedAccessTokenVersion":2}}],
            "servicePrincipals":[{"id":CLIENT_SP,"appId":CLIENT},
                {"id":RESOURCE,"appId":RESOURCE,"servicePrincipalNames":["api://synthetic"]},
                {"id":LEGACY,"appId":LEGACY,"servicePrincipalNames":[LEGACY_NAME]}],
            "oauth2PermissionGrants":[{"id":"delegated-consent","clientId":CLIENT_SP,
                "resourceId":RESOURCE,"consentType":"AllPrincipals","scope":"read"},
                {"id":"legacy-consent","clientId":CLIENT_SP,
                "resourceId":LEGACY,"consentType":"AllPrincipals","scope":"read"}]
        })
    }

    fn discovery(&self, path: &str) -> Value {
        let answer = send(&self.authority, "GET", path, "", &[]);
        assert_eq!(answer.status, 200, "{}", answer.body);
        answer.json()
    }

    /// Reads the key set at the document's `jwks_uri`.
    fn keys(&self, discovery: &Value) -> Value {
        let uri = discovery["jwks_uri"].as_str().expect("JWKS URI");
        let path = format!(
            "/{}",
            uri.strip_prefix(&self.authority).expect("local JWKS")
        );
        let answer = send(&self.authority, "GET", &path, "", &[]);
        assert_eq!(answer.status, 200, "{}", answer.body);
        answer.json()
    }

    /// Checks the token's signature with the keys at the document's `jwks_uri` and its issuer
    /// against the document's `issuer`, then returns the claims.
    fn signed(&self, token: &str, discovery: &Value) -> Value {
        let (claims, _) = keyed(token, &self.keys(discovery));
        assert_eq!(claims["iss"], discovery["issuer"]);
        claims
    }

    fn authorize(tenant: &str, scopes: &str, callback: &str) -> String {
        let challenge =
            URL_SAFE_NO_PAD.encode(digest::digest(&digest::SHA256, VERIFIER.as_bytes()));
        format!(
            "/{tenant}/oauth2/v2.0/authorize?{}",
            form(&[
                ("client_id", CLIENT),
                ("redirect_uri", callback),
                ("response_type", "code"),
                ("scope", scopes),
                ("code_challenge", &challenge),
                ("code_challenge_method", "S256"),
                ("state", "reserved + &=?/%"),
                ("nonce", "request-specific-nonce")
            ])
        )
    }

    fn login(&self, tenant: &str, scopes: &str) -> Answer {
        let path = Self::authorize(tenant, scopes, CALLBACK);
        let page = send(&self.authority, "GET", &path, "", &[]);
        assert_eq!(page.status, 200);
        assert_eq!(
            page.header("location"),
            None,
            "no code before authentication"
        );
        let body = form(&[
            ("username", &format!("member@{tenant}.example")),
            ("password", &self.password),
        ]);
        let result = send(&self.authority, "POST", &path, &body, &[]);
        assert_eq!(result.status, 302, "{}", result.body);
        assert_eq!(
            parameter(result.header("location").expect("callback"), "state"),
            "reserved + &=?/%"
        );
        result
    }

    fn redeem(&self, tenant: &str, code: &str, verifier: &str, secret: &str) -> Answer {
        self.token(
            tenant,
            &[
                ("grant_type", "authorization_code"),
                ("client_id", CLIENT),
                ("client_secret", secret),
                ("redirect_uri", CALLBACK),
                ("code", code),
                ("code_verifier", verifier),
            ],
        )
    }

    fn token(&self, tenant: &str, fields: &[(&str, &str)]) -> Answer {
        send(
            &self.authority,
            "POST",
            &format!("/{tenant}/oauth2/v2.0/token"),
            &form(fields),
            &[],
        )
    }

    fn verify(&self, token: &str, tenant: &str, audience: &str, nonce: Option<&str>) -> Value {
        let discovery = self.discovery(&format!("/{tenant}/v2.0/.well-known/openid-configuration"));
        for (field, path) in [
            ("issuer", format!("{tenant}/v2.0")),
            (
                "authorization_endpoint",
                format!("{tenant}/oauth2/v2.0/authorize"),
            ),
            ("token_endpoint", format!("{tenant}/oauth2/v2.0/token")),
            ("jwks_uri", format!("{tenant}/discovery/v2.0/keys")),
            (
                "end_session_endpoint",
                format!("{tenant}/oauth2/v2.0/logout"),
            ),
        ] {
            assert_eq!(discovery[field], format!("{}{path}", self.authority));
        }
        let claims = self.signed(token, &discovery);
        assert_eq!(claims["ver"], "2.0");
        assert_eq!(claims["aud"], audience);
        assert_eq!(claims["tid"], tenant);
        assert_eq!(claims["oid"], USER);
        assert_eq!(
            claims["sub"],
            URL_SAFE_NO_PAD.encode(digest::digest(
                &digest::SHA256,
                format!("{tenant}:{CLIENT}:{USER}").as_bytes()
            ))
        );
        let now = azure_double_ambient::SystemClock::new()
            .now()
            .system
            .duration_since(std::time::UNIX_EPOCH)
            .expect("epoch")
            .as_secs();
        assert!(claims["nbf"].as_u64().expect("nbf") <= now);
        assert!(claims["exp"].as_u64().expect("exp") > now);
        if let Some(nonce) = nonce {
            assert_eq!(claims["nonce"], nonce);
        }
        claims
    }
}

#[test]
fn mismatched_pkce_rejects_without_issuing_tokens() {
    let server = Server::start();
    let login = server.login(TENANT, &format!("{SCOPE} openid offline_access"));
    let code = parameter(login.header("location").expect("callback"), "code");
    let rejected = server.redeem(TENANT, &code, &"z".repeat(43), &server.secret);
    assert_eq!(rejected.status, 400);
    let body = rejected.json();
    assert_eq!(body["error"], "invalid_grant");
    no_tokens(&body);
    // A valid redemption proves that the negative case did not fail on another input.
    let success = server.redeem(TENANT, &code, VERIFIER, &server.secret);
    assert_eq!(success.status, 200, "{}", success.body);
    let tokens = success.json();
    server.verify(
        tokens["access_token"].as_str().expect("access"),
        TENANT,
        RESOURCE,
        None,
    );
    server.verify(
        tokens["id_token"].as_str().expect("ID"),
        TENANT,
        CLIENT,
        Some("request-specific-nonce"),
    );
    assert!(tokens["refresh_token"].as_str().is_some());
}

#[test]
fn unregistered_redirect_receives_no_code() {
    let server = Server::start();
    let path = Server::authorize(TENANT, SCOPE, "http://127.0.0.1:5382/unregistered");
    let rejected = send(&server.authority, "GET", &path, "", &[]);
    assert_eq!(rejected.status, 400);
    assert_eq!(rejected.header("location"), None);
    no_tokens(&rejected.json());
    assert_eq!(rejected.json().get("code"), None);
    let registered = send(
        &server.authority,
        "GET",
        &Server::authorize(TENANT, SCOPE, CALLBACK),
        "",
        &[],
    );
    assert_eq!(registered.status, 200);
}

#[test]
fn unrequested_identity_and_refresh_tokens_are_absent() {
    let server = Server::start();
    let login = server.login(TENANT, SCOPE);
    let code = parameter(login.header("location").expect("callback"), "code");
    let response = server.redeem(TENANT, &code, VERIFIER, &server.secret);
    assert_eq!(response.status, 200, "{}", response.body);
    let tokens = response.json();
    assert_eq!(tokens.get("id_token"), None);
    assert_eq!(tokens.get("refresh_token"), None);
    assert_eq!(tokens["token_type"], "Bearer");
    assert!(tokens["expires_in"].as_u64().expect("expiry") > 0);
    let claims = server.verify(
        tokens["access_token"].as_str().expect("access"),
        TENANT,
        RESOURCE,
        None,
    );
    assert_eq!(claims["scp"], "read");
    let reused = server.redeem(TENANT, &code, VERIFIER, &server.secret);
    assert_eq!(reused.status, 400);
    no_tokens(&reused.json());
}

#[test]
fn grants_are_tenant_bound_and_refresh_requires_registered_credentials() {
    let server = Server::start();
    let login = server.login(TENANT, &format!("{SCOPE} offline_access"));
    let code = parameter(login.header("location").expect("callback"), "code");
    let foreign = server.redeem(OTHER, &code, VERIFIER, &server.secret);
    assert_eq!(foreign.status, 400);
    no_tokens(&foreign.json());
    let invalid = server.redeem(TENANT, &code, VERIFIER, &random());
    assert_eq!(invalid.status, 401);
    let body = invalid.json();
    assert_eq!(body["error"], "invalid_client");
    assert_eq!(body["error_codes"], json!([7_000_215]));
    for field in [
        "error_description",
        "timestamp",
        "trace_id",
        "correlation_id",
    ] {
        assert_ne!(body[field].as_str().expect("error field"), "");
    }
    no_tokens(&body);
    let tokens = server
        .redeem(TENANT, &code, VERIFIER, &server.secret)
        .json();
    server.verify(
        tokens["access_token"].as_str().expect("access"),
        TENANT,
        RESOURCE,
        None,
    );
    let refresh = tokens["refresh_token"].as_str().expect("refresh");
    let fields = |secret| {
        [
            ("grant_type", "refresh_token"),
            ("client_id", CLIENT),
            ("client_secret", secret),
            ("refresh_token", refresh),
        ]
    };
    let incorrect = random();
    let refused = server.token(TENANT, &fields(&incorrect));
    assert_eq!(refused.status, 401);
    no_tokens(&refused.json());
    let mut challenge = fields(&server.secret).to_vec();
    challenge.push(("claims", "{}"));
    let unsupported = server.token(TENANT, &challenge);
    assert_eq!(unsupported.status, 400);
    assert_eq!(unsupported.json()["error"], "unsupported_operation");
    no_tokens(&unsupported.json());
    let refreshed = server.token(TENANT, &fields(&server.secret));
    assert_eq!(refreshed.status, 200, "{}", refreshed.body);
    server.verify(
        refreshed.json()["access_token"].as_str().expect("access"),
        TENANT,
        RESOURCE,
        None,
    );
    let replay = server.token(TENANT, &fields(&server.secret));
    assert_eq!(replay.status, 200);
    server.verify(
        replay.json()["access_token"].as_str().expect("access"),
        TENANT,
        RESOURCE,
        None,
    );
}

#[test]
fn logout_returns_encoded_state_without_client_id_and_clears_session() {
    let server = Server::start();
    let login = server.login(TENANT, SCOPE);
    let cookie = login
        .header("set-cookie")
        .expect("session")
        .split(';')
        .next()
        .expect("cookie");
    let state = "protected + &=?/%";
    let path = format!(
        "/{TENANT}/oauth2/v2.0/logout?{}",
        form(&[("post_logout_redirect_uri", CALLBACK), ("state", state)])
    );
    let response = send(&server.authority, "GET", &path, "", &[("Cookie", cookie)]);
    assert_eq!(response.status, 302, "{}", response.body);
    assert_eq!(
        parameter(response.header("location").expect("callback"), "state"),
        state
    );
    assert!(
        response
            .header("set-cookie")
            .expect("clear cookie")
            .contains("Max-Age=0")
    );
    let replay = send(
        &server.authority,
        "GET",
        &Server::authorize(TENANT, SCOPE, CALLBACK),
        "",
        &[("Cookie", cookie)],
    );
    assert_eq!(replay.status, 200);
    assert_eq!(replay.header("location"), None);
}

#[test]
fn shared_directory_updates_and_deletion_change_authority_responses() {
    let server = Server::start();
    let path = format!("/api/management/tenants/{TENANT}/applications/{CLIENT}");
    let read = send(&server.portal, "GET", &path, "", &[]);
    assert_eq!(read.status, 200);
    let mut resource = read.json()["document"].clone();
    let updated_secret = random();
    resource["passwordCredentials"][0]["secretText"] = json!(updated_secret);
    let update = send(
        &server.portal,
        "PUT",
        &path,
        &json!({"resource":resource}).to_string(),
        &[(
            "If-Match",
            read.header("etag").expect("application version"),
        )],
    );
    assert_eq!(update.status, 200);
    let listed = send(
        &server.portal,
        "GET",
        &format!("/api/management/tenants/{TENANT}/applications"),
        "",
        &[],
    );
    assert_eq!(listed.status, 200);
    let reread = send(&server.portal, "GET", &path, "", &[]);
    assert_eq!(
        reread.json()["document"]["passwordCredentials"][0]["secretText"],
        updated_secret
    );
    let login = server.login(TENANT, SCOPE);
    let code = parameter(login.header("location").expect("callback"), "code");
    let previous = server.redeem(TENANT, &code, VERIFIER, &server.secret);
    assert_eq!(previous.status, 401);
    no_tokens(&previous.json());
    let current = server.redeem(TENANT, &code, VERIFIER, &updated_secret);
    assert_eq!(current.status, 200);
    server.verify(
        current.json()["access_token"].as_str().expect("access"),
        TENANT,
        RESOURCE,
        None,
    );

    let path = format!("/api/management/tenants/{TENANT}");
    let tenant = send(&server.portal, "GET", &path, "", &[]);
    let deleted = send(
        &server.portal,
        "DELETE",
        &path,
        "",
        &[("If-Match", tenant.header("etag").expect("tenant version"))],
    );
    assert_eq!(deleted.status, 204);
    assert_eq!(send(&server.portal, "GET", &path, "", &[]).status, 404);
    let missing = send(
        &server.authority,
        "GET",
        &format!("/{TENANT}/v2.0/.well-known/openid-configuration"),
        "",
        &[],
    );
    assert_eq!(missing.status, 400);
    let other = send(
        &server.authority,
        "GET",
        &format!("/{OTHER}/v2.0/.well-known/openid-configuration"),
        "",
        &[],
    );
    assert_eq!(other.status, 200);
}

#[test]
fn version_one_discovery_publishes_the_sts_issuer_and_the_shared_keys() {
    let server = Server::start();
    let current = server.discovery(&format!("/{TENANT}/v2.0/.well-known/openid-configuration"));
    let current_keys = send(
        &server.authority,
        "GET",
        &format!("/{TENANT}/discovery/v2.0/keys"),
        "",
        &[],
    )
    .json();
    for selector in [TENANT.to_owned(), format!("{TENANT}.example")] {
        let document = server.discovery(&format!("/{selector}/.well-known/openid-configuration"));
        assert_eq!(
            document["issuer"],
            format!("https://sts.windows.net/{TENANT}/")
        );
        for (field, path) in [
            ("authorization_endpoint", "oauth2/authorize"),
            ("token_endpoint", "oauth2/token"),
            ("jwks_uri", "discovery/keys"),
        ] {
            assert_eq!(
                document[field],
                format!("{}{TENANT}/{path}", server.authority)
            );
        }
        assert_eq!(document["response_types_supported"], json!(["code"]));
        assert_eq!(document["subject_types_supported"], json!(["pairwise"]));
        assert_eq!(
            document["id_token_signing_alg_values_supported"],
            json!(["RS256"])
        );
        assert_ne!(document["issuer"], current["issuer"]);
        let keys = send(
            &server.authority,
            "GET",
            &format!("/{selector}/discovery/keys"),
            "",
            &[],
        );
        assert_eq!(keys.status, 200);
        assert_eq!(keys.json(), current_keys);
    }
    let authorize = send(
        &server.authority,
        "GET",
        &format!(
            "/{TENANT}/oauth2/authorize?{}",
            form(&[("client_id", CLIENT), ("response_type", "code")])
        ),
        "",
        &[],
    );
    assert_eq!(authorize.status, 400);
    assert_eq!(authorize.json()["error"], "unsupported_operation");
    assert_eq!(authorize.header("location"), None);
    let token = send(
        &server.authority,
        "POST",
        &format!("/{TENANT}/oauth2/token"),
        &form(&[
            ("grant_type", "client_credentials"),
            ("client_id", CLIENT),
            ("client_secret", &server.secret),
            ("resource", LEGACY_NAME),
        ]),
        &[],
    );
    assert_eq!(token.status, 400);
    assert_eq!(token.json()["error"], "unsupported_operation");
    no_tokens(&token.json());
}

#[test]
fn client_credentials_follow_the_resource_token_version() {
    let server = Server::start();
    let credentials = |scope: &str| {
        let answer = server.token(
            TENANT,
            &[
                ("grant_type", "client_credentials"),
                ("client_id", CLIENT),
                ("client_secret", &server.secret),
                ("scope", scope),
            ],
        );
        assert_eq!(answer.status, 200, "{}", answer.body);
        answer.json()["access_token"]
            .as_str()
            .expect("access")
            .to_owned()
    };
    let legacy = server.signed(
        &credentials(&format!("{LEGACY_NAME}/.default")),
        &server.discovery(&format!("/{TENANT}/.well-known/openid-configuration")),
    );
    assert_eq!(legacy["iss"], format!("https://sts.windows.net/{TENANT}/"));
    assert_eq!(legacy["ver"], "1.0");
    assert_eq!(legacy["aud"], LEGACY_NAME);
    assert_eq!(legacy["appid"], CLIENT);
    assert_eq!(legacy.get("azp"), None);
    assert_eq!(legacy["oid"], CLIENT_SP);
    assert_eq!(legacy["tid"], TENANT);
    let current = server.signed(
        &credentials("api://synthetic/.default"),
        &server.discovery(&format!("/{TENANT}/v2.0/.well-known/openid-configuration")),
    );
    assert_eq!(current["ver"], "2.0");
    assert_eq!(current["aud"], RESOURCE);
    assert_eq!(current["azp"], CLIENT);
    assert_eq!(current.get("appid"), None);
}

#[test]
fn delegated_version_one_access_tokens_keep_a_version_two_identity_token() {
    let server = Server::start();
    let login = server.login(TENANT, &format!("{LEGACY_NAME}/read openid"));
    let code = parameter(login.header("location").expect("callback"), "code");
    let response = server.redeem(TENANT, &code, VERIFIER, &server.secret);
    assert_eq!(response.status, 200, "{}", response.body);
    let tokens = response.json();
    let access = server.signed(
        tokens["access_token"].as_str().expect("access"),
        &server.discovery(&format!("/{TENANT}/.well-known/openid-configuration")),
    );
    assert_eq!(access["ver"], "1.0");
    assert_eq!(access["aud"], LEGACY_NAME);
    assert_eq!(access["appid"], CLIENT);
    assert_eq!(access["scp"], "read");
    assert_eq!(access["oid"], USER);
    let identity = server.verify(
        tokens["id_token"].as_str().expect("ID"),
        TENANT,
        CLIENT,
        Some("request-specific-nonce"),
    );
    assert_eq!(identity.get("scp"), None);
    assert_eq!(identity.get("appid"), None);
}

/// The ID token claims reference requires the `profile` scope for `name` and
/// `preferred_username`. Identity.Web reads the signed-in user's name from `preferred_username`,
/// and MSAL.NET reads the account's username from it.
#[test]
fn profile_scope_adds_the_user_names_to_the_identity_token() {
    let server = Server::start();
    for (scopes, profile) in [
        (format!("{SCOPE} openid profile"), true),
        (format!("{SCOPE} openid"), false),
    ] {
        let login = server.login(TENANT, &scopes);
        let code = parameter(login.header("location").expect("callback"), "code");
        let response = server.redeem(TENANT, &code, VERIFIER, &server.secret);
        assert_eq!(response.status, 200, "{}", response.body);
        let tokens = response.json();
        let identity = server.verify(
            tokens["id_token"].as_str().expect("ID"),
            TENANT,
            CLIENT,
            Some("request-specific-nonce"),
        );
        if profile {
            assert_eq!(identity["name"], "Synthetic Member");
            assert_eq!(
                identity["preferred_username"],
                format!("member@{TENANT}.example")
            );
        } else {
            assert_eq!(identity.get("name"), None);
            assert_eq!(identity.get("preferred_username"), None);
        }
    }
}

/// The access-token page publishes tenant-independent v2.0 metadata whose issuer is the
/// `{tenantid}` template, and keys whose `issuer` scopes each key to the tokens it may validate.
/// Microsoft.Identity.Web reads it for an `organizations` or `common` authority.
#[test]
fn tenant_independent_metadata_validates_each_tenants_tokens() {
    let server = Server::start();
    for alias in ["organizations", "common"] {
        let discovery =
            server.discovery(&format!("/{alias}/v2.0/.well-known/openid-configuration"));
        let template = format!("{}{{tenantid}}/v2.0", server.authority);
        assert_eq!(discovery["issuer"], template);
        for (field, path) in [
            ("authorization_endpoint", "oauth2/v2.0/authorize"),
            ("token_endpoint", "oauth2/v2.0/token"),
            ("jwks_uri", "discovery/v2.0/keys"),
            ("end_session_endpoint", "oauth2/v2.0/logout"),
        ] {
            assert_eq!(
                discovery[field],
                format!("{}{alias}/{path}", server.authority)
            );
        }
        let keys = server.keys(&discovery);
        let mut kids = Vec::new();
        for tenant in [TENANT, OTHER] {
            let answer = server.token(
                tenant,
                &[
                    ("grant_type", "client_credentials"),
                    ("client_id", CLIENT),
                    ("client_secret", &server.secret),
                    ("scope", "api://synthetic/.default"),
                ],
            );
            assert_eq!(answer.status, 200, "{}", answer.body);
            let token = answer.json()["access_token"]
                .as_str()
                .expect("access")
                .to_owned();
            let (claims, key) = keyed(&token, &keys);
            let issuer = template.replace("{tenantid}", tenant);
            assert_eq!(claims["tid"], tenant);
            assert_eq!(claims["iss"], issuer);
            assert_eq!(key["issuer"], issuer);
            kids.push(key["kid"].clone());
        }
        assert_ne!(kids[0], kids[1]);
    }
    for path in [
        "/consumers/v2.0/.well-known/openid-configuration".to_owned(),
        "/organizations/.well-known/openid-configuration".to_owned(),
        "/common/discovery/keys".to_owned(),
        Server::authorize("organizations", &format!("{SCOPE} openid"), CALLBACK),
    ] {
        let answer = send(&server.authority, "GET", &path, "", &[]);
        assert_eq!(answer.status, 400, "{path}: {}", answer.body);
        assert_eq!(answer.json()["error"], "unsupported_operation", "{path}");
    }
}

/// The certificate-credentials page names the token endpoint as an assertion's `aud`. MSAL.NET
/// signs the endpoint it called, so a client configured with `localhost` for a listener bound at
/// `127.0.0.1` names `localhost`.
#[test]
fn client_assertions_name_the_token_endpoint_the_client_called() {
    let server = Server::start();
    let key = CertificateKey::generate();
    let path = format!("/api/management/tenants/{TENANT}/applications/{CLIENT}");
    let read = send(&server.portal, "GET", &path, "", &[]);
    assert_eq!(read.status, 200);
    let mut application = read.json()["document"].clone();
    application["keyCredentials"] = json!([{"keyId":"12121212-1212-4212-8212-121212121212",
        "type":"AsymmetricX509Cert","usage":"Verify","key":STANDARD.encode(&key.certificate)}]);
    let update = send(
        &server.portal,
        "PUT",
        &path,
        &json!({"resource":application}).to_string(),
        &[(
            "If-Match",
            read.header("etag").expect("application version"),
        )],
    );
    assert_eq!(update.status, 200, "{}", update.body);

    let bound = server
        .authority
        .strip_prefix("http://")
        .expect("HTTP authority")
        .trim_end_matches('/');
    let port: u16 = bound
        .rsplit_once(':')
        .expect("port")
        .1
        .parse()
        .expect("port number");
    let named = format!("localhost:{port}");
    let elsewhere = format!("localhost:{}", port.wrapping_add(1));
    let token = |host: &str, origin: &str| {
        let assertion = key.assertion(&format!("{origin}{TENANT}/oauth2/v2.0/token"));
        send_as(
            bound,
            host,
            "POST",
            &format!("/{TENANT}/oauth2/v2.0/token"),
            &form(&[
                ("grant_type", "client_credentials"),
                ("client_id", CLIENT),
                ("scope", "api://synthetic/.default"),
                (
                    "client_assertion_type",
                    "urn:ietf:params:oauth:client-assertion-type:jwt-bearer",
                ),
                ("client_assertion", &assertion),
            ]),
            &[],
        )
    };
    let discovery = server.discovery(&format!("/{TENANT}/v2.0/.well-known/openid-configuration"));
    for (host, origin) in [
        (bound, server.authority.clone()),
        (named.as_str(), server.authority.clone()),
        (named.as_str(), format!("http://{named}/")),
    ] {
        let answer = token(host, &origin);
        assert_eq!(answer.status, 200, "{host} {origin}: {}", answer.body);
        let claims = server.signed(
            answer.json()["access_token"].as_str().expect("access"),
            &discovery,
        );
        assert_eq!(claims["aud"], RESOURCE);
        assert_eq!(claims["azp"], CLIENT);
    }
    for (host, origin) in [
        (named.as_str(), format!("http://{elsewhere}/")),
        (named.as_str(), format!("http://example.invalid:{port}/")),
        (elsewhere.as_str(), format!("http://{elsewhere}/")),
    ] {
        let answer = token(host, &origin);
        assert_eq!(answer.status, 401, "{host} {origin}: {}", answer.body);
        let body = answer.json();
        assert_eq!(body["error"], "invalid_client");
        no_tokens(&body);
    }
}

/// A synthetic RSA key and the self-signed certificate that carries it.
struct CertificateKey {
    pair: signature::RsaKeyPair,
    certificate: Vec<u8>,
}

impl CertificateKey {
    fn generate() -> Self {
        let private =
            aws_lc_rs::rsa::KeyPair::generate(aws_lc_rs::rsa::KeySize::Rsa2048).expect("RSA key");
        let pkcs8 = AsDer::<Pkcs8V1Der<'_>>::as_der(&private).expect("PKCS #8");
        let pair = signature::RsaKeyPair::from_pkcs8(pkcs8.as_ref()).expect("key pair");
        // RFC 5280 section 4.1, with sha256WithRSAEncryption and rsaEncryption from RFC 4055.
        let sha256_rsa = der(
            0x30,
            &[
                der(
                    0x06,
                    &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x0b],
                ),
                der(0x05, &[]),
            ]
            .concat(),
        );
        let name = der(
            0x30,
            &der(
                0x31,
                &der(
                    0x30,
                    &[
                        der(0x06, &[0x55, 0x04, 0x03]),
                        der(0x0c, b"synthetic-client"),
                    ]
                    .concat(),
                ),
            ),
        );
        let validity = der(
            0x30,
            &[der(0x17, b"200101000000Z"), der(0x17, b"491231000000Z")].concat(),
        );
        let public = der(
            0x30,
            &[
                der(
                    0x30,
                    &[
                        der(
                            0x06,
                            &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x01],
                        ),
                        der(0x05, &[]),
                    ]
                    .concat(),
                ),
                der(0x03, &[&[0][..], pair.public().as_ref()].concat()),
            ]
            .concat(),
        );
        let tbs = der(
            0x30,
            &[
                der(0xa0, &der(0x02, &[2])),
                der(0x02, &[1]),
                sha256_rsa.clone(),
                name.clone(),
                validity,
                name,
                public,
            ]
            .concat(),
        );
        let mut signed = vec![0; pair.public().modulus_len()];
        pair.sign(
            &signature::RSA_PKCS1_SHA256,
            &SystemRandom::new(),
            &tbs,
            &mut signed,
        )
        .expect("certificate signature");
        let certificate = der(
            0x30,
            &[tbs, sha256_rsa, der(0x03, &[&[0][..], &signed].concat())].concat(),
        );
        Self { pair, certificate }
    }

    /// A PS256 client assertion with the `x5t#S256` header that MSAL.NET sends to Microsoft Entra
    /// authorities, for the token endpoint `audience`.
    fn assertion(&self, audience: &str) -> String {
        let now = azure_double_ambient::SystemClock::new()
            .now()
            .system
            .duration_since(std::time::UNIX_EPOCH)
            .expect("epoch")
            .as_secs();
        let header = json!({"alg":"PS256","typ":"JWT",
            "x5t#S256":URL_SAFE_NO_PAD.encode(digest::digest(&digest::SHA256, &self.certificate))});
        let claims = json!({"aud":audience,"iss":CLIENT,"sub":CLIENT,"jti":random(),
            "nbf":now - 5,"exp":now + 300});
        let input = format!(
            "{}.{}",
            URL_SAFE_NO_PAD.encode(header.to_string()),
            URL_SAFE_NO_PAD.encode(claims.to_string())
        );
        let mut signed = vec![0; self.pair.public().modulus_len()];
        self.pair
            .sign(
                &signature::RSA_PSS_SHA256,
                &SystemRandom::new(),
                input.as_bytes(),
                &mut signed,
            )
            .expect("assertion signature");
        format!("{input}.{}", URL_SAFE_NO_PAD.encode(signed))
    }
}

/// A DER tag, length and content.
fn der(tag: u8, content: &[u8]) -> Vec<u8> {
    let mut encoded = vec![tag];
    let length = content.len().to_be_bytes();
    let significant: Vec<u8> = length.into_iter().skip_while(|byte| *byte == 0).collect();
    match significant.as_slice() {
        [] => encoded.push(0),
        [short] if *short < 0x80 => encoded.push(*short),
        long => {
            encoded.push(0x80 | u8::try_from(long.len()).expect("length octets"));
            encoded.extend_from_slice(long);
        }
    }
    encoded.extend_from_slice(content);
    encoded
}

/// Checks the token's RS256 signature with the key whose `kid` it names, then returns the claims
/// and that key.
fn keyed(token: &str, keys: &Value) -> (Value, Value) {
    let parts: Vec<_> = token.split('.').collect();
    assert_eq!(parts.len(), 3);
    let header: Value = serde_json::from_slice(&decode(parts[0])).expect("JWS header");
    assert_eq!(header["alg"], "RS256");
    let key = keys["keys"]
        .as_array()
        .expect("keys")
        .iter()
        .find(|key| key["kid"] == header["kid"])
        .expect("served signing key");
    signature::RsaPublicKeyComponents {
        n: decode(key["n"].as_str().expect("modulus")),
        e: decode(key["e"].as_str().expect("exponent")),
    }
    .verify(
        &signature::RSA_PKCS1_2048_8192_SHA256,
        format!("{}.{}", parts[0], parts[1]).as_bytes(),
        &decode(parts[2]),
    )
    .expect("signature verifies with discovered key");
    let claims = serde_json::from_slice(&decode(parts[1])).expect("claims");
    (claims, key.clone())
}

fn no_tokens(body: &Value) {
    for field in ["access_token", "id_token", "refresh_token"] {
        assert_eq!(body.get(field), None);
    }
}

fn random() -> String {
    let mut bytes = [0; 32];
    SystemRandom::new()
        .fill(&mut bytes)
        .expect("test random bytes");
    URL_SAFE_NO_PAD.encode(bytes)
}

fn decode(value: &str) -> Vec<u8> {
    URL_SAFE_NO_PAD.decode(value).expect("base64url")
}

fn encode(value: &str) -> String {
    value
        .bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                char::from(byte).to_string()
            }
            byte => format!("%{byte:02X}"),
        })
        .collect()
}

fn form(fields: &[(&str, &str)]) -> String {
    fields
        .iter()
        .map(|(key, value)| format!("{key}={}", encode(value)))
        .collect::<Vec<_>>()
        .join("&")
}

fn parameter(uri: &str, name: &str) -> String {
    let encoded = uri
        .split_once('?')
        .expect("query")
        .1
        .split('&')
        .find_map(|part| part.strip_prefix(&format!("{name}=")))
        .expect("parameter");
    let mut output = Vec::new();
    let mut bytes = encoded.as_bytes().iter().copied();
    while let Some(byte) = bytes.next() {
        if byte == b'%' {
            let hex = [bytes.next().expect("hex"), bytes.next().expect("hex")];
            output.push(
                u8::from_str_radix(std::str::from_utf8(&hex).expect("hex"), 16).expect("hex"),
            );
        } else {
            output.push(byte);
        }
    }
    String::from_utf8(output).expect("query text")
}

struct Answer {
    status: u16,
    headers: Vec<(String, String)>,
    body: String,
}

impl Answer {
    fn json(&self) -> Value {
        serde_json::from_str(&self.body).expect("JSON response")
    }
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }
}

fn send(origin: &str, method: &str, path: &str, body: &str, headers: &[(&str, &str)]) -> Answer {
    let address = origin
        .strip_prefix("http://")
        .expect("HTTP base")
        .trim_end_matches('/');
    send_as(address, address, method, path, body, headers)
}

/// Sends a request to the listener at `address` that names `host` in its `Host` header.
fn send_as(
    address: &str,
    host: &str,
    method: &str,
    path: &str,
    body: &str,
    headers: &[(&str, &str)],
) -> Answer {
    let mut stream = TcpStream::connect(address).expect("host accepts");
    stream.set_read_timeout(Some(LIMIT)).expect("read timeout");
    stream
        .set_write_timeout(Some(LIMIT))
        .expect("write timeout");
    let mut request = format!(
        "{method} {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\nContent-Length: {}\r\nContent-Type: application/x-www-form-urlencoded\r\n",
        body.len()
    );
    if path.starts_with("/api/management/") {
        request = request.replace("application/x-www-form-urlencoded", "application/json");
    }
    for (key, value) in headers {
        write!(request, "{key}: {value}\r\n").expect("request header formats");
    }
    request.push_str("\r\n");
    request.push_str(body);
    stream.write_all(request.as_bytes()).expect("request sent");
    let mut response = String::new();
    stream.read_to_string(&mut response).expect("host responds");
    let (head, body) = response.split_once("\r\n\r\n").expect("HTTP response");
    let status = head
        .split_whitespace()
        .nth(1)
        .expect("status")
        .parse()
        .expect("number");
    let headers = head
        .lines()
        .skip(1)
        .filter_map(|line| line.split_once(": "))
        .map(|(key, value)| (key.to_owned(), value.to_owned()))
        .collect();
    Answer {
        status,
        headers,
        body: body.to_owned(),
    }
}
