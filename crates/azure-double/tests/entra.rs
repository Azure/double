//! Exercises the authority on the real host, seeded through its management API.

use crate::support::authority;
use std::{collections::BTreeMap, ops::Deref};

use authority::{
    Answer, CertificateKey, Host, form, keyed, no_tokens, parameter, random, send, send_as,
};
use base64::{
    Engine as _,
    engine::general_purpose::{STANDARD, URL_SAFE, URL_SAFE_NO_PAD},
};
use ring::digest;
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
/// A permission on the synthetic resource that no imported delegated grant covers.
const UNCONSENTED: &str = "api://synthetic/write";
/// The state the authorization requests send, with characters the query and HTML both encode.
const STATE: &str = "reserved + &=?/%";
/// A claims challenge, which the authority doesn't evaluate.
const CHALLENGE: &str = r#"{"access_token":{"acrs":{"essential":true,"value":"c25"}}}"#;
/// The authority's refusal of an authorization request for a flow it doesn't implement.
const UNSUPPORTED_REQUEST: &str = "Use the code flow with S256 and query or form_post. The claims \
    parameter may only declare client capabilities and request ID token claims as null, {} or \
    {\"essential\":false}.";
/// The authority's refusal of a sign-in whose scopes no imported delegated grant covers.
const NO_GRANT: &str = "The delegated grant is not imported. Import consent for this resource.";
/// An application whose only registered redirect URI would run script instead of reaching it.
const SCRIPT_CLIENT: &str = "13131313-1313-4313-8313-131313131313";
const SCRIPT_CALLBACK: &str = "javascript:alert(1)";
/// An application whose only registered redirect URI has a fragment, which RFC 6749 section
/// 3.1.2 forbids.
const FRAGMENT_CLIENT: &str = "14141414-1414-4414-8414-141414141414";
const FRAGMENT_CALLBACK: &str = "https://app.example/cb#frag";

/// Changes to an authorization request's parameters: a value replaces or adds a parameter, and
/// `None` removes it.
type Changes = [(&'static str, Option<&'static str>)];

struct Server {
    host: Host,
    password: String,
    secret: String,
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
            password: random(),
            secret: random(),
        };
        for tenant in [TENANT, OTHER] {
            server.import(&server.document(tenant));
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
                    "api":{"requestedAccessTokenVersion":2}},
                {"id":SCRIPT_CLIENT,"appId":SCRIPT_CLIENT,
                    "web":{"redirectUris":[SCRIPT_CALLBACK]}},
                {"id":FRAGMENT_CLIENT,"appId":FRAGMENT_CLIENT,
                    "web":{"redirectUris":[FRAGMENT_CALLBACK]}}],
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
                ("state", STATE),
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
            STATE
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

/// An authorization request from the registered client to the registered callback at `TENANT`,
/// with `changes` applied.
fn requested(changes: &Changes) -> String {
    let challenge = URL_SAFE_NO_PAD.encode(digest::digest(&digest::SHA256, VERIFIER.as_bytes()));
    let mut fields = vec![
        ("client_id", CLIENT),
        ("redirect_uri", CALLBACK),
        ("response_type", "code"),
        ("scope", SCOPE),
        ("code_challenge", challenge.as_str()),
        ("code_challenge_method", "S256"),
        ("state", STATE),
    ];
    for &(name, change) in changes {
        fields.retain(|&(field, _)| field != name);
        fields.extend(change.map(|value| (name, value)));
    }
    format!("/{TENANT}/oauth2/v2.0/authorize?{}", form(&fields))
}

/// Posts the member's name and password to the sign-in page at `path`.
fn password_sign_in(server: &Server, path: &str) -> Answer {
    let body = form(&[
        ("username", &format!("member@{TENANT}.example")),
        ("password", &server.password),
    ]);
    send(&server.authority, "POST", path, &body, &[])
}

/// The parameters RFC 6749 section 4.1.2.1 returns to the client for a refusal: `error`,
/// `error_description`, and `state` when the request had one.
fn refusal(code: &str, message: &str, state: Option<&str>) -> BTreeMap<String, String> {
    [
        ("error", Some(code)),
        ("error_description", Some(message)),
        ("state", state),
    ]
    .into_iter()
    .filter_map(|(name, value)| Some((name.to_owned(), value?.to_owned())))
    .collect()
}

/// The parameters a redirect adds to the registered callback, after checking that it is a `302`
/// to the callback's scheme, host and path that keeps the callback's own query and names each
/// parameter once.
fn returned(answer: &Answer, case: &str) -> BTreeMap<String, String> {
    assert_eq!(answer.status, 302, "{case}: {}", answer.body);
    let location = answer.header("location").expect("redirect");
    let (target, query) = location.split_once('?').expect("query");
    let (registered, own) = CALLBACK.split_once('?').expect("registered query");
    assert_eq!(target, registered, "{case}: {location}");
    let pairs: Vec<(String, String)> = query
        .split('&')
        .map(|pair| {
            let (name, value) = pair.split_once('=').expect("name=value");
            (decoded(name), decoded(value))
        })
        .collect();
    let mut fields: BTreeMap<_, _> = pairs.iter().cloned().collect();
    assert_eq!(fields.len(), pairs.len(), "{case}: {location}");
    let (name, value) = own.split_once('=').expect("registered parameter");
    assert_eq!(fields.remove(name).as_deref(), Some(value), "{case}");
    fields
}

/// Decodes one `application/x-www-form-urlencoded` name or value.
fn decoded(text: &str) -> String {
    let mut bytes = Vec::new();
    let mut rest = text.as_bytes();
    while let Some((&byte, tail)) = rest.split_first() {
        rest = tail;
        match byte {
            b'+' => bytes.push(b' '),
            b'%' => {
                let (hex, tail) = rest.split_at(2);
                let hex = std::str::from_utf8(hex).expect("hex digits");
                bytes.push(u8::from_str_radix(hex, 16).expect("hex digits"));
                rest = tail;
            }
            byte => bytes.push(byte),
        }
    }
    String::from_utf8(bytes).expect("UTF-8")
}

/// The fields a `form_post` page posts, after checking that it is an uncached page whose form
/// posts them to the registered callback.
fn form_posted(answer: &Answer, case: &str) -> BTreeMap<String, String> {
    assert_eq!(answer.status, 200, "{case}: {}", answer.body);
    assert_eq!(answer.header("location"), None, "{case}");
    assert_eq!(answer.header("cache-control"), Some("no-store"), "{case}");
    let (_, form) = answer.body.split_once("<form ").expect("form");
    let (tag, inputs) = form.split_once('>').expect("form tag");
    assert_eq!(attribute(tag, "method"), "post", "{case}");
    assert_eq!(attribute(tag, "action"), CALLBACK, "{case}");
    let mut fields = BTreeMap::new();
    for input in inputs.split("<input ").skip(1) {
        let (tag, _) = input.split_once('>').expect("input tag");
        assert_eq!(attribute(tag, "type"), "hidden", "{case}");
        let name = attribute(tag, "name");
        assert!(
            fields.insert(name, attribute(tag, "value")).is_none(),
            "{case}: {tag}"
        );
    }
    fields
}

/// The unescaped value of the attribute `name` in the text of an HTML start tag.
fn attribute(tag: &str, name: &str) -> String {
    let tag = format!(" {tag}");
    let (_, rest) = tag.split_once(&format!(" {name}=\"")).expect("attribute");
    let (value, _) = rest.split_once('"').expect("closing quote");
    value
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
}

/// RFC 6749 section 4.1.2.1: once the client and its redirect URI are valid, the authorization
/// server tells the client of a refusal at that redirect URI, with `error`, `error_description`,
/// and `state` when the request had one. A `form_post` request gets the same fields as an
/// auto-submitting form.
#[test]
fn a_request_for_an_unsupported_flow_returns_to_the_registered_callback() {
    let server = Server::start();
    let cases: [&Changes; 5] = [
        &[("response_type", Some("none"))],
        &[("code_challenge", None), ("code_challenge_method", None)],
        &[("code_challenge", None)],
        &[("code_challenge_method", Some("plain"))],
        &[("claims", Some(CHALLENGE))],
    ];
    for state in [Some(STATE), None] {
        let expected = refusal("unsupported_operation", UNSUPPORTED_REQUEST, state);
        for changes in cases {
            let mut changes = changes.to_vec();
            changes.push(("state", state));
            let case = format!("{changes:?}");
            let refused = send(&server.authority, "GET", &requested(&changes), "", &[]);
            assert_eq!(returned(&refused, &case), expected, "{case}");
            assert_eq!(refused.header("set-cookie"), None, "{case}");
            changes.push(("response_mode", Some("form_post")));
            let case = format!("{changes:?}");
            let refused = send(&server.authority, "GET", &requested(&changes), "", &[]);
            assert_eq!(form_posted(&refused, &case), expected, "{case}");
        }
    }
}

/// OIDC Core 1.0 section 3.1.2.6: a response mode the authority doesn't implement gets HTTP 400
/// without error response parameters, because the response mode decides how they would return.
/// The authority answers on its own origin and never redirects, even when the request is also
/// refused for its flow or its grant.
#[test]
fn an_unsupported_response_mode_is_refused_on_the_authoritys_own_origin() {
    let server = Server::start();
    let fragment = ("response_mode", Some("fragment"));
    let cases: [&Changes; 5] = [
        &[fragment],
        &[
            fragment,
            ("code_challenge", None),
            ("code_challenge_method", None),
        ],
        &[fragment, ("response_type", Some("token"))],
        &[fragment, ("claims", Some(CHALLENGE))],
        &[fragment, ("scope", Some(UNCONSENTED))],
    ];
    for changes in cases {
        let path = requested(changes);
        for refused in [
            send(&server.authority, "GET", &path, "", &[]),
            send(
                &server.authority,
                "GET",
                &path,
                "",
                &[("sec-fetch-dest", "document")],
            ),
            password_sign_in(&server, &path),
        ] {
            assert_eq!(refused.status, 400, "{changes:?}: {}", refused.body);
            assert_eq!(refused.header("location"), None, "{changes:?}");
            assert_eq!(refused.header("set-cookie"), None, "{changes:?}");
            let body = refused.json();
            assert_eq!(body["error"], "unsupported_operation", "{changes:?}");
            assert_eq!(
                body["error_description"], UNSUPPORTED_REQUEST,
                "{changes:?}"
            );
            no_tokens(&body);
        }
    }
}

/// OAuth 2.0 Multiple Response Types sections 2.1, 3 and 5 make the fragment the default response
/// mode, for errors too, of a response type that holds `token` or `id_token`, and section 7 never
/// encodes those responses in the query. The authority doesn't implement the fragment, so it
/// refuses such a request in the default or the query response mode with HTTP 400 on its own
/// origin, as OIDC Core 1.0 section 3.1.2.6 does for an unsupported response mode. In `form_post`
/// the refusal returns to the registered callback, and a refused response type whose default is
/// the query returns there in the query.
#[test]
fn a_refused_response_type_that_defaults_to_the_fragment_stays_on_the_authoritys_own_origin() {
    let server = Server::start();
    let cases: [&Changes; 4] = [
        &[("response_type", Some("token"))],
        &[("response_type", Some("id_token"))],
        &[("response_type", Some("code id_token"))],
        &[
            ("response_type", Some("token")),
            ("response_mode", Some("query")),
        ],
    ];
    for changes in cases {
        let path = requested(changes);
        for refused in [
            send(&server.authority, "GET", &path, "", &[]),
            password_sign_in(&server, &path),
        ] {
            assert_eq!(refused.status, 400, "{changes:?}: {}", refused.body);
            assert_eq!(refused.header("location"), None, "{changes:?}");
            let body = refused.json();
            assert_eq!(body["error"], "unsupported_operation", "{changes:?}");
            assert_eq!(
                body["error_description"], UNSUPPORTED_REQUEST,
                "{changes:?}"
            );
            no_tokens(&body);
        }
    }
    let expected = refusal("unsupported_operation", UNSUPPORTED_REQUEST, Some(STATE));
    let posted = requested(&[
        ("response_type", Some("token")),
        ("response_mode", Some("form_post")),
    ]);
    let refused = send(&server.authority, "GET", &posted, "", &[]);
    assert_eq!(form_posted(&refused, "token form_post"), expected);
    let unknown = requested(&[("response_type", Some("unknown"))]);
    let refused = send(&server.authority, "GET", &unknown, "", &[]);
    assert_eq!(returned(&refused, "unknown"), expected);
}

/// A sign-in whose scopes no imported delegated grant covers is refused after the client, its
/// redirect URI and the member are all known, so the refusal returns to the registered callback in
/// the requested response mode and starts no session.
#[test]
fn a_missing_delegated_grant_returns_to_the_registered_callback() {
    let server = Server::start();
    for state in [Some(STATE), None] {
        let expected = refusal("unsupported_operation", NO_GRANT, state);
        let query = [("scope", Some(UNCONSENTED)), ("state", state)];
        let refused = password_sign_in(&server, &requested(&query));
        assert_eq!(returned(&refused, "query"), expected, "{state:?}");
        assert_eq!(refused.header("set-cookie"), None);

        let posted = [
            ("scope", Some(UNCONSENTED)),
            ("state", state),
            ("response_mode", Some("form_post")),
        ];
        let refused = password_sign_in(&server, &requested(&posted));
        assert_eq!(form_posted(&refused, "form_post"), expected, "{state:?}");
        assert_eq!(refused.header("set-cookie"), None);
    }
    // The same sign-in for a consented scope gets a code, so the refusals were about the grant.
    let granted = password_sign_in(&server, &requested(&[("response_mode", Some("form_post"))]));
    let fields = form_posted(&granted, "consented");
    assert!(fields.contains_key("code"), "{fields:?}");
    assert_eq!(fields.get("error"), None);
}

/// A browser with a session at `TENANT` signs in again without a form, so a missing grant is
/// refused on the authorization request itself and returns to the registered callback in the
/// requested response mode.
#[test]
fn a_session_sign_in_without_a_grant_returns_to_the_registered_callback() {
    let server = Server::start();
    let login = server.login(TENANT, SCOPE);
    let cookie = login
        .header("set-cookie")
        .expect("session")
        .split(';')
        .next()
        .expect("cookie");
    for state in [Some(STATE), None] {
        let expected = refusal("unsupported_operation", NO_GRANT, state);
        for mode in [None, Some("form_post")] {
            let changes = [
                ("scope", Some(UNCONSENTED)),
                ("state", state),
                ("response_mode", mode),
            ];
            let case = format!("{changes:?}");
            let path = requested(&changes);
            let refused = send(&server.authority, "GET", &path, "", &[("Cookie", cookie)]);
            let fields = if mode.is_some() {
                form_posted(&refused, &case)
            } else {
                returned(&refused, &case)
            };
            assert_eq!(fields, expected, "{case}");
            assert_eq!(refused.header("set-cookie"), None, "{case}");
        }
    }
}

/// RFC 6749 section 3.1.2 forbids a fragment in a redirection endpoint URI, and the authority
/// never sends a browser to a URI whose scheme runs script or reads local data. A registered
/// redirect URI of either kind gets the answer an unregistered one gets, whether the request is
/// refused for its flow or would sign the member in.
#[test]
fn a_registered_redirect_uri_that_is_unsafe_is_never_a_redirect_target() {
    let server = Server::start();
    let cases: [&Changes; 3] = [
        &[
            ("response_type", Some("token")),
            ("response_mode", Some("form_post")),
        ],
        &[("code_challenge", None), ("code_challenge_method", None)],
        &[],
    ];
    for (client, callback) in [
        (SCRIPT_CLIENT, SCRIPT_CALLBACK),
        (FRAGMENT_CLIENT, FRAGMENT_CALLBACK),
    ] {
        for changes in cases {
            let mut changes = changes.to_vec();
            changes.extend([
                ("client_id", Some(client)),
                ("redirect_uri", Some(callback)),
            ]);
            let path = requested(&changes);
            for refused in [
                send(&server.authority, "GET", &path, "", &[]),
                password_sign_in(&server, &path),
            ] {
                assert_eq!(refused.status, 400, "{changes:?}: {}", refused.body);
                assert_eq!(refused.header("location"), None, "{changes:?}");
                assert!(!refused.body.contains("<form"), "{changes:?}");
                let body = refused.json();
                assert_eq!(body["error"], "invalid_request", "{changes:?}");
                assert_eq!(
                    body["error_description"],
                    "The redirect URI has a fragment or a javascript, data, vbscript, or file \
                     scheme, so it can't be a redirect target.",
                    "{changes:?}"
                );
                no_tokens(&body);
            }
            let navigated = send(
                &server.authority,
                "GET",
                &path,
                "",
                &[("sec-fetch-dest", "document")],
            );
            assert_eq!(navigated.status, 400, "{changes:?}: {}", navigated.body);
            assert_eq!(navigated.header("location"), None, "{changes:?}");
            assert!(!navigated.body.contains(callback), "{changes:?}");
            assert!(
                navigated.body.contains(
                    "<p role=\"alert\">The redirect URI has a fragment or a javascript, data, \
                     vbscript, or file scheme, so it can&#39;t be a redirect target.</p>"
                ),
                "{changes:?}: {}",
                navigated.body
            );
        }
    }
}

/// Sign-out applies the same rule to `post_logout_redirect_uri`, even when the application
/// registers the unsafe redirect URI after the session began.
#[test]
fn sign_out_never_returns_to_an_unsafe_registered_redirect_uri() {
    let server = Server::start();
    let login = server.login(TENANT, SCOPE);
    let cookie = login
        .header("set-cookie")
        .expect("session")
        .split(';')
        .next()
        .expect("cookie");
    let path = format!("/api/management/tenants/{TENANT}/applications/{CLIENT}");
    let read = send(&server.portal, "GET", &path, "", &[]);
    assert_eq!(read.status, 200, "{}", read.body);
    let mut resource = read.json()["document"].clone();
    resource["web"]["redirectUris"] = json!([CALLBACK, SCRIPT_CALLBACK, FRAGMENT_CALLBACK]);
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
    assert_eq!(update.status, 200, "{}", update.body);
    let logout = |callback: &str| {
        let path = format!(
            "/{TENANT}/oauth2/v2.0/logout?{}",
            form(&[("post_logout_redirect_uri", callback), ("state", "bye")])
        );
        send(&server.authority, "GET", &path, "", &[("Cookie", cookie)])
    };
    for callback in [SCRIPT_CALLBACK, FRAGMENT_CALLBACK] {
        let refused = logout(callback);
        assert_eq!(refused.status, 400, "{callback}: {}", refused.body);
        assert_eq!(refused.header("location"), None, "{callback}");
        assert_eq!(
            refused.json()["error_description"],
            "The sign-out callback has a fragment or a javascript, data, vbscript, or file \
             scheme, so it can't be a redirect target.",
            "{callback}"
        );
    }
    // The session outlived both refusals, so the registered callback still signs out.
    let signed_out = logout(CALLBACK);
    assert_eq!(signed_out.status, 302, "{}", signed_out.body);
}

/// RFC 6749 section 4.1.2.1: the authority never sends a refusal to a redirect URI it can't trust,
/// even when the request is refused for something else as well. An unregistered client or a
/// missing or unregistered redirect URI gets a JSON error, or a page on the authority's own origin
/// for a browser navigation.
#[test]
fn refusals_never_go_to_an_unregistered_client_or_redirect_uri() {
    let server = Server::start();
    let unregistered = "http://127.0.0.1:5382/unregistered";
    let not_registered = "The redirect URI is not registered.";
    let cases: [(&Changes, &str); 4] = [
        (
            &[
                ("redirect_uri", Some(unregistered)),
                ("code_challenge", None),
            ],
            not_registered,
        ),
        (
            &[
                ("redirect_uri", Some(unregistered)),
                ("response_mode", Some("form_post")),
                ("scope", Some(UNCONSENTED)),
            ],
            not_registered,
        ),
        (
            &[("redirect_uri", None), ("response_mode", Some("fragment"))],
            not_registered,
        ),
        (
            &[
                ("client_id", Some("12121212-1212-4212-8212-121212121212")),
                ("response_mode", Some("form_post")),
                ("claims", Some(CHALLENGE)),
            ],
            "The application is not registered.",
        ),
    ];
    for (changes, message) in cases {
        let path = requested(changes);
        for refused in [
            send(&server.authority, "GET", &path, "", &[]),
            password_sign_in(&server, &path),
        ] {
            assert_eq!(refused.status, 400, "{changes:?}: {}", refused.body);
            assert_eq!(refused.header("location"), None, "{changes:?}");
            let body = refused.json();
            assert_eq!(body["error"], "invalid_request", "{changes:?}");
            assert_eq!(body["error_description"], message, "{changes:?}");
            no_tokens(&body);
        }
        let navigated = send(
            &server.authority,
            "GET",
            &path,
            "",
            &[("sec-fetch-dest", "document")],
        );
        assert_eq!(navigated.status, 400, "{changes:?}: {}", navigated.body);
        assert_eq!(navigated.header("location"), None, "{changes:?}");
    }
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

// The error code reference gives AADSTS7000218 this description.
const NO_CREDENTIAL: &str =
    "The request body must contain the following parameter: 'client_assertion' or 'client_secret'.";

#[test]
fn a_confidential_client_without_a_credential_is_told_which_parameter_is_missing() {
    let server = Server::start();
    let refused = |fields: &[(&str, &str)]| {
        let answer = server.token(TENANT, fields);
        assert_eq!(answer.status, 401, "{}", answer.body);
        let body = answer.json();
        assert_eq!(body["error"], "invalid_client");
        assert_eq!(body["error_codes"], json!([7_000_218]));
        let description = body["error_description"].as_str().expect("description");
        assert!(description.contains(NO_CREDENTIAL), "{description}");
        no_tokens(&body);
    };
    let login = server.login(TENANT, SCOPE);
    let code = parameter(login.header("location").expect("callback"), "code");
    refused(&[
        ("grant_type", "authorization_code"),
        ("client_id", CLIENT),
        ("redirect_uri", CALLBACK),
        ("code", &code),
        ("code_verifier", VERIFIER),
    ]);
    refused(&[
        ("grant_type", "client_credentials"),
        ("client_id", CLIENT),
        ("scope", "api://synthetic/.default"),
    ]);
    let login = server.login(TENANT, &format!("{SCOPE} offline_access"));
    let code = parameter(login.header("location").expect("callback"), "code");
    let tokens = server
        .redeem(TENANT, &code, VERIFIER, &server.secret)
        .json();
    refused(&[
        ("grant_type", "refresh_token"),
        ("client_id", CLIENT),
        (
            "refresh_token",
            tokens["refresh_token"].as_str().expect("refresh"),
        ),
    ]);
}

// The error code reference's description of AADSTS700016, which Azure.Identity's troubleshooting
// guide shows released clients reporting as `unauthorized_client`.
const NOT_FOUND: &str = "The application wasn't found in the directory/tenant.";

#[test]
fn a_client_the_tenant_doesnt_hold_is_told_the_application_wasnt_found() {
    let server = Server::start();
    let unknown = "68686868-6868-4868-8868-686868686868";
    let not_found = |fields: &[(&str, &str)]| {
        let answer = server.token(TENANT, fields);
        assert_eq!(answer.status, 400, "{}", answer.body);
        let body = answer.json();
        assert_eq!(body["error"], "unauthorized_client");
        assert_eq!(body["error_codes"], json!([700_016]));
        let description = body["error_description"].as_str().expect("description");
        assert!(description.contains(NOT_FOUND), "{description}");
        for field in ["timestamp", "trace_id", "correlation_id"] {
            assert_ne!(body[field].as_str().expect("error field"), "");
        }
        no_tokens(&body);
    };
    not_found(&[
        ("grant_type", "client_credentials"),
        ("client_id", unknown),
        ("client_secret", &server.secret),
        ("scope", "api://synthetic/.default"),
    ]);
    let login = server.login(TENANT, SCOPE);
    let code = parameter(login.header("location").expect("callback"), "code");
    not_found(&[
        ("grant_type", "authorization_code"),
        ("client_id", unknown),
        ("client_secret", &server.secret),
        ("redirect_uri", CALLBACK),
        ("code", &code),
        ("code_verifier", VERIFIER),
    ]);

    // The error code reference gives AADSTS900144 to a request that leaves out a parameter.
    let missing = server.token(
        TENANT,
        &[
            ("grant_type", "client_credentials"),
            ("client_secret", &server.secret),
            ("scope", "api://synthetic/.default"),
        ],
    );
    assert_eq!(missing.status, 400, "{}", missing.body);
    let body = missing.json();
    assert_eq!(body["error"], "invalid_request");
    assert_eq!(body["error_codes"], json!([900_144]));
    let description = body["error_description"].as_str().expect("description");
    assert!(
        description.contains("The request body must contain the following parameter: 'client_id'."),
        "{description}"
    );
    no_tokens(&body);

    // Refusing the unknown client left the code for the client it was issued to.
    let redeemed = server.redeem(TENANT, &code, VERIFIER, &server.secret);
    assert_eq!(redeemed.status, 200, "{}", redeemed.body);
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

/// Azure Double answers every client-credentials scope it can't use with AADSTS70011, the error
/// code reference's code for a scope that isn't valid. The reference lists 700022 for two
/// resources and 500011 for a resource that isn't in the tenant.
#[test]
fn client_credentials_need_one_imported_resources_default_scope() {
    let server = Server::start();
    let one_resource = "Use one resource's /.default scope.";
    for (scope, message) in [
        ("", one_resource),
        ("/.default", one_resource),
        (SCOPE, one_resource),
        (
            "api://synthetic/.default https://legacy.example/.default",
            one_resource,
        ),
        (
            "api://not-imported/.default",
            "The resource is not imported.",
        ),
    ] {
        let answer = server.token(
            TENANT,
            &[
                ("grant_type", "client_credentials"),
                ("client_id", CLIENT),
                ("client_secret", &server.secret),
                ("scope", scope),
            ],
        );
        assert_eq!(answer.status, 400, "{scope}: {}", answer.body);
        let body = answer.json();
        assert_eq!(body["error"], "invalid_scope", "{scope}");
        assert_eq!(body["error_codes"], json!([70_011]), "{scope}");
        assert_eq!(body["error_description"], message, "{scope}");
        no_tokens(&body);
    }
}

/// The optional claims reference says `idtyp` is `app` in an app-only token, and that the
/// resource's application requests it for access tokens.
#[test]
fn an_app_token_says_so_when_the_resource_requests_idtyp() {
    let server = Server::start();
    let requesting = "57575757-5757-4757-8757-575757575757";
    let mut document = server.document(requesting);
    document["applications"][1]["optionalClaims"] = json!({"accessToken":[{"name":"idtyp"}]});
    server.import(&document);
    let claims = |tenant: &str| {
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
        server.signed(
            answer.json()["access_token"].as_str().expect("access"),
            &server.discovery(&format!("/{tenant}/v2.0/.well-known/openid-configuration")),
        )
    };
    assert_eq!(claims(requesting)["idtyp"], "app");
    assert_eq!(claims(TENANT).get("idtyp"), None);
}

/// The claims challenge guide says clients declare client capabilities in the `claims` parameter
/// of authorize and token requests, and that a claims challenge such as `acrs` joins that same
/// object. Azure.Identity declares `CP1` whenever a caller enables continuous access evaluation.
#[test]
fn client_capability_declarations_are_accepted_and_claims_challenges_refused() {
    let server = Server::start();
    let declared = r#"{"access_token":{"xms_cc":{"values":["CP1"]}}}"#;
    let challenged =
        r#"{"access_token":{"xms_cc":{"values":["cp1"]},"acrs":{"essential":true,"value":"c25"}}}"#;
    let application = |claims: &str| {
        server.token(
            TENANT,
            &[
                ("grant_type", "client_credentials"),
                ("client_id", CLIENT),
                ("client_secret", &server.secret),
                ("scope", "api://synthetic/.default"),
                ("claims", claims),
            ],
        )
    };
    let issued = application(declared);
    assert_eq!(issued.status, 200, "{}", issued.body);
    let claims = server.signed(
        issued.json()["access_token"].as_str().expect("access"),
        &server.discovery(&format!("/{TENANT}/v2.0/.well-known/openid-configuration")),
    );
    assert_eq!(claims["tid"], TENANT);
    assert_eq!(claims["azp"], CLIENT);
    let refused = application(challenged);
    assert_eq!(refused.status, 400, "{}", refused.body);
    assert_eq!(refused.json()["error"], "unsupported_operation");
    no_tokens(&refused.json());

    let signed_in = |claims: &str| {
        let path = format!(
            "{}&{}",
            Server::authorize(TENANT, &format!("openid {SCOPE}"), CALLBACK),
            form(&[("claims", claims)])
        );
        let page = send(&server.authority, "GET", &path, "", &[]);
        if page.status != 200 {
            return page;
        }
        let body = form(&[
            ("username", &format!("member@{TENANT}.example")),
            ("password", &server.password),
        ]);
        send(&server.authority, "POST", &path, &body, &[])
    };
    let callback = signed_in(declared);
    assert_eq!(callback.status, 302, "{}", callback.body);
    let code = parameter(callback.header("location").expect("callback"), "code");
    let redeemed = server.token(
        TENANT,
        &[
            ("grant_type", "authorization_code"),
            ("client_id", CLIENT),
            ("client_secret", &server.secret),
            ("redirect_uri", CALLBACK),
            ("code", &code),
            ("code_verifier", VERIFIER),
            ("claims", declared),
        ],
    );
    assert_eq!(redeemed.status, 200, "{}", redeemed.body);
    server.verify(
        redeemed.json()["id_token"].as_str().expect("identity"),
        TENANT,
        CLIENT,
        Some("request-specific-nonce"),
    );
    let challenged_sign_in = signed_in(challenged);
    assert_eq!(
        returned(&challenged_sign_in, "claims challenge"),
        refusal("unsupported_operation", UNSUPPORTED_REQUEST, Some(STATE))
    );
}

/// `@azure/msal-common` 16.18.1, the library under MSAL for Node.js, adds an `id_token` member to
/// each `claims` parameter it sends. The member requests `signin_state`, `login_hint` and
/// `tenant_region_sub_scope` with `{"essential":false}`, next to the capabilities Azure Identity
/// declares for continuous access evaluation. [OpenID Connect Core section 5.5.1][voluntary] calls
/// a claim requested that way voluntary, and the authority may leave it out, so the authority
/// accepts the object. A claim requested as essential still returns an explicit refusal.
///
/// [voluntary]: https://openid.net/specs/openid-connect-core-1_0.html#IndividualClaimsRequests
#[test]
fn voluntary_identity_token_claims_are_accepted_and_essential_ones_refused() {
    let server = Server::start();
    let voluntary = concat!(
        r#"{"id_token":{"signin_state":{"essential":false},"login_hint":{"essential":false},"#,
        r#""tenant_region_sub_scope":{"essential":false}},"#,
        r#""access_token":{"xms_cc":{"values":["cp1"]}}}"#
    );
    let essential =
        r#"{"id_token":{"acr":{"essential":true}},"access_token":{"xms_cc":{"values":["cp1"]}}}"#;
    let application = |claims: &str| {
        server.token(
            TENANT,
            &[
                ("grant_type", "client_credentials"),
                ("client_id", CLIENT),
                ("client_secret", &server.secret),
                ("scope", "api://synthetic/.default"),
                ("claims", claims),
            ],
        )
    };
    let issued = application(voluntary);
    assert_eq!(issued.status, 200, "{}", issued.body);
    let claims = server.signed(
        issued.json()["access_token"].as_str().expect("access"),
        &server.discovery(&format!("/{TENANT}/v2.0/.well-known/openid-configuration")),
    );
    assert_eq!(claims["azp"], CLIENT);
    let refused = application(essential);
    assert_eq!(refused.status, 400, "{}", refused.body);
    assert_eq!(refused.json()["error"], "unsupported_operation");
    no_tokens(&refused.json());

    let signed_in = |claims: &str| {
        let path = format!(
            "{}&{}",
            Server::authorize(TENANT, &format!("openid {SCOPE}"), CALLBACK),
            form(&[("claims", claims)])
        );
        let page = send(&server.authority, "GET", &path, "", &[]);
        if page.status != 200 {
            return page;
        }
        let body = form(&[
            ("username", &format!("member@{TENANT}.example")),
            ("password", &server.password),
        ]);
        send(&server.authority, "POST", &path, &body, &[])
    };
    let callback = signed_in(voluntary);
    assert_eq!(callback.status, 302, "{}", callback.body);
    let code = parameter(callback.header("location").expect("callback"), "code");
    let redeemed = server.token(
        TENANT,
        &[
            ("grant_type", "authorization_code"),
            ("client_id", CLIENT),
            ("client_secret", &server.secret),
            ("redirect_uri", CALLBACK),
            ("code", &code),
            ("code_verifier", VERIFIER),
            ("claims", voluntary),
        ],
    );
    assert_eq!(redeemed.status, 200, "{}", redeemed.body);
    let identity = server.verify(
        redeemed.json()["id_token"].as_str().expect("identity"),
        TENANT,
        CLIENT,
        Some("request-specific-nonce"),
    );
    for claim in ["signin_state", "login_hint", "tenant_region_sub_scope"] {
        assert_eq!(identity.get(claim), None, "{identity}");
    }
    let essential_sign_in = signed_in(essential);
    assert_eq!(
        returned(&essential_sign_in, "essential ID token claim"),
        refusal("unsupported_operation", UNSUPPORTED_REQUEST, Some(STATE))
    );
}

/// [OpenID Connect Core section 5.5.1][voluntary] lets a request name an ID token claim as `null`,
/// as `{}`, or as `{"essential":false}`. Each is a voluntary claim with no value constraint, which
/// the authority may leave out of the token, so the authority accepts each. It refuses an essential
/// claim, a claim that asks for a `value` or `values`, and a request that mixes a voluntary claim
/// with an essential one, and the refusal names the forms it accepts.
///
/// [voluntary]: https://openid.net/specs/openid-connect-core-1_0.html#IndividualClaimsRequests
#[test]
fn identity_token_claims_are_accepted_in_each_voluntary_form_and_refused_otherwise() {
    const ACCEPTED: &str = "The claims parameter may only declare client capabilities and request \
                            ID token claims as null, {} or {\"essential\":false}.";
    let server = Server::start();
    let token = |id_token: &str| {
        let claims = format!(
            r#"{{"id_token":{id_token},"access_token":{{"xms_cc":{{"values":["cp1"]}}}}}}"#
        );
        server.token(
            TENANT,
            &[
                ("grant_type", "client_credentials"),
                ("client_id", CLIENT),
                ("client_secret", &server.secret),
                ("scope", "api://synthetic/.default"),
                ("claims", &claims),
            ],
        )
    };
    let refused: Vec<String> = [
        r#"{"auth_time":null}"#,
        r#"{"auth_time":{}}"#,
        r#"{"auth_time":{"essential":false}}"#,
    ]
    .into_iter()
    .filter_map(|id_token| {
        let response = token(id_token);
        (response.status != 200)
            .then(|| format!("{id_token}: {} {}", response.status, response.body))
    })
    .collect();
    assert_eq!(
        refused,
        Vec::<String>::new(),
        "each voluntary form is accepted"
    );

    for id_token in [
        r#"{"acr":{"essential":true}}"#,
        r#"{"sub":{"value":"248289761001"}}"#,
        r#"{"acr":{"values":["urn:mace:incommon:iap:silver"]}}"#,
        r#"{"sub":{"essential":false,"value":"248289761001"}}"#,
        r#"{"auth_time":null,"acr":{"essential":true}}"#,
    ] {
        let response = token(id_token);
        assert_eq!(response.status, 400, "{id_token}: {}", response.body);
        let body = response.json();
        assert_eq!(body["error"], "unsupported_operation", "{id_token}");
        assert_eq!(body["error_description"], ACCEPTED, "{id_token}");
        no_tokens(&body);
    }

    let path = format!(
        "{}&{}",
        Server::authorize(TENANT, &format!("openid {SCOPE}"), CALLBACK),
        form(&[("claims", r#"{"id_token":{"acr":{"essential":true}}}"#)])
    );
    let page = send(&server.authority, "GET", &path, "", &[]);
    assert_eq!(
        returned(&page, "essential ID token claim"),
        refusal("unsupported_operation", UNSUPPORTED_REQUEST, Some(STATE))
    );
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

#[test]
fn v2_discovery_advertises_only_supported_token_endpoint_auth_methods() {
    let server = Server::start();
    for selector in [TENANT, "organizations", "common"] {
        let discovery = server.discovery(&format!(
            "/{selector}/v2.0/.well-known/openid-configuration"
        ));
        assert_eq!(
            discovery["token_endpoint_auth_methods_supported"],
            json!(["client_secret_post", "private_key_jwt"]),
            "{selector}"
        );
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
    // Sign-in at an alias is exercised in `entra_alias.rs`. The personal-account alias and the
    // v1.0 metadata of an alias stay refused.
    for path in [
        "/consumers/v2.0/.well-known/openid-configuration",
        "/organizations/.well-known/openid-configuration",
        "/common/discovery/keys",
    ] {
        let answer = send(&server.authority, "GET", path, "", &[]);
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
    register_certificate(&server, &key);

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
        let assertion = key.assertion(CLIENT, &format!("{origin}{TENANT}/oauth2/v2.0/token"));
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

/// MSAL for Python 1.39.0 signs a PS256 assertion with `x5c` and `x5t#S256` headers when it's
/// given the public certificate without a thumbprint, with `iat` and `exp` in fractional seconds
/// from `time.time()`, and no `nbf` (`JwtAssertionCreator.create_normal_assertion` in
/// `msal/oauth2cli/assertion.py`). RFC 7523 section 3 requires `exp` and makes `nbf` optional,
/// and RFC 7519 section 2 allows a `NumericDate` that isn't an integer.
#[test]
fn an_assertion_without_nbf_and_with_fractional_dates_authenticates_until_it_expires() {
    let server = Server::start();
    let key = CertificateKey::generate();
    register_certificate(&server, &key);
    let now = azure_double_ambient::SystemClock::new()
        .now()
        .system
        .duration_since(std::time::UNIX_EPOCH)
        .expect("epoch")
        .as_secs_f64();
    let audience = format!("{}{TENANT}/oauth2/v2.0/token", server.authority);
    let claims = |exp: f64| json!({"aud":audience,"iss":CLIENT,"sub":CLIENT,"exp":exp,"iat":now,"jti":random()});
    let token = |claims: &Value| {
        present(
            &server,
            &key.signed(
                &json!({"typ":"JWT","alg":"PS256","x5c":[STANDARD.encode(&key.certificate)],
                    "x5t#S256":python_thumbprint(&digest::SHA256, &key.certificate)}),
                claims,
            ),
        )
    };

    let answer = token(&claims(now + 600.0));
    assert_eq!(answer.status, 200, "{}", answer.body);
    let discovery = server.discovery(&format!("/{TENANT}/v2.0/.well-known/openid-configuration"));
    let issued = server.signed(
        answer.json()["access_token"].as_str().expect("access"),
        &discovery,
    );
    assert_eq!(issued["aud"], RESOURCE);
    assert_eq!(issued["azp"], CLIENT);

    let mut early = claims(now + 600.0);
    early["nbf"] = json!(now + 300.5);
    for refused in [claims(now - 0.5), early] {
        let answer = token(&refused);
        assert_eq!(answer.status, 401, "{refused}: {}", answer.body);
        let body = answer.json();
        assert_eq!(body["error"], "invalid_client");
        no_tokens(&body);
    }
}

/// azure-cli 2.94.1 gives MSAL for Python 1.39.0 a certificate credential holding the PEM file and
/// only its SHA-1 `thumbprint` (`ServicePrincipalAuth.get_msal_client_credential` in
/// `azure/cli/core/auth/identity.py`), so MSAL signs RS256 with an `x5t` header and no `x5c`
/// (`ClientApplication._build_client` in `msal/application.py`). That's the assertion
/// `az login --service-principal --certificate` sends.
#[test]
fn the_rs256_assertion_azure_cli_sends_through_msal_for_python_authenticates() {
    let server = Server::start();
    let key = CertificateKey::generate();
    register_certificate(&server, &key);
    let now = azure_double_ambient::SystemClock::new()
        .now()
        .system
        .duration_since(std::time::UNIX_EPOCH)
        .expect("epoch")
        .as_secs_f64();
    let audience = format!("{}{TENANT}/oauth2/v2.0/token", server.authority);
    let claims = json!({"aud":audience,"iss":CLIENT,"sub":CLIENT,"exp":now + 600.0,"iat":now,
        "jti":random()});
    let rs256 = |key: &CertificateKey, certificate: &[u8]| {
        key.signed(
            &json!({"typ":"JWT","alg":"RS256",
                "x5t":python_thumbprint(&digest::SHA1_FOR_LEGACY_USE_ONLY, certificate)}),
            &claims,
        )
    };

    let answer = present(&server, &rs256(&key, &key.certificate));
    assert_eq!(answer.status, 200, "{}", answer.body);
    let discovery = server.discovery(&format!("/{TENANT}/v2.0/.well-known/openid-configuration"));
    let issued = server.signed(
        answer.json()["access_token"].as_str().expect("access"),
        &discovery,
    );
    assert_eq!(issued["aud"], RESOURCE);
    assert_eq!(issued["azp"], CLIENT);

    let unregistered = CertificateKey::generate();
    for (defect, assertion) in [
        (
            "names an unregistered certificate",
            rs256(&unregistered, &unregistered.certificate),
        ),
        (
            "signed by another key",
            rs256(&unregistered, &key.certificate),
        ),
    ] {
        let answer = present(&server, &assertion);
        assert_eq!(answer.status, 401, "{defect}: {}", answer.body);
        let body = answer.json();
        assert_eq!(body["error"], "invalid_client", "{defect}");
        assert_eq!(body["error_codes"], json!([700_027]), "{defect}");
        no_tokens(&body);
    }
}

/// `certificate`'s thumbprint as MSAL for Python 1.39.0 writes it in an assertion header:
/// `_encode_thumbprint` in `msal/oauth2cli/assertion.py` uses `base64.urlsafe_b64encode`, which
/// keeps the `=` padding that RFC 7515 section 2 omits.
fn python_thumbprint(algorithm: &'static digest::Algorithm, certificate: &[u8]) -> String {
    URL_SAFE.encode(digest::digest(algorithm, certificate))
}

/// The error code reference describes AADSTS700027 as "Client assertion failed signature
/// validation." and AADSTS50048 as "Subject mismatches Issuer claim in the client assertion."
#[test]
fn signature_and_subject_defects_in_an_assertion_carry_their_documented_codes() {
    let server = Server::start();
    let key = CertificateKey::generate();
    register_certificate(&server, &key);
    let unregistered = CertificateKey::generate();
    let now = azure_double_ambient::SystemClock::new()
        .now()
        .system
        .duration_since(std::time::UNIX_EPOCH)
        .expect("epoch")
        .as_secs();
    let audience = format!("{}{TENANT}/oauth2/v2.0/token", server.authority);
    let claims = |subject: &str| {
        json!({"aud":audience,"iss":CLIENT,"sub":subject,"jti":random(),
            "nbf":now - 5,"exp":now + 300})
    };
    let registered = json!({"alg":"PS256","typ":"JWT","x5t#S256":key.thumbprint()});
    for (defect, assertion, code) in [
        (
            "signed by another key",
            unregistered.signed(&registered, &claims(CLIENT)),
            700_027,
        ),
        (
            "names an unregistered certificate",
            unregistered.assertion(CLIENT, &audience),
            700_027,
        ),
        (
            "names another subject",
            key.signed(&registered, &claims(CLIENT_SP)),
            50_048,
        ),
    ] {
        let answer = present(&server, &assertion);
        assert_eq!(answer.status, 401, "{defect}: {}", answer.body);
        let body = answer.json();
        assert_eq!(body["error"], "invalid_client", "{defect}");
        assert_eq!(body["error_codes"], json!([code]), "{defect}");
        no_tokens(&body);
    }
    let answer = present(&server, &key.signed(&registered, &claims(CLIENT)));
    assert_eq!(answer.status, 200, "{}", answer.body);
}

/// A client credentials request for `api://synthetic/.default` that authenticates with
/// `assertion`.
fn present(server: &Server, assertion: &str) -> Answer {
    send(
        &server.authority,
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
            ("client_assertion", assertion),
        ]),
        &[],
    )
}

/// Registers `key`'s certificate as the client's only key credential.
fn register_certificate(server: &Server, key: &CertificateKey) {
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
}
