//! A configuration change that lands between the vault-name check and authorization.

use std::cell::RefCell;
use std::collections::HashMap;
use std::io::{BufRead as _, BufReader, Write as _};
use std::net::TcpListener;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};

use aws_lc_rs::encoding::{AsDer, Pkcs8V1Der};
use aws_lc_rs::rsa::{KeyPair, KeySize};
use azure_double_ambient::ServiceClock;
use azure_double_directory::Directory;
use azure_double_provider::{
    Ask, Authorizer, Bytes, Call, Decision, Gate, Host, Manage, Origins, Provider as _, Reason,
    Verdict, http,
};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use ring::{rand::SystemRandom, signature};
use serde_json::{Map, Value, json};

use crate::KeyVault;

thread_local! {
    static BETWEEN: RefCell<Option<Box<dyn FnOnce()>>> = const { RefCell::new(None) };
}

/// Runs the change a test scheduled for the window between the vault-name check and
/// authorization, on the request's own thread, once.
pub(super) fn between_the_name_check_and_authorization() {
    if let Some(change) = BETWEEN.with_borrow_mut(Option::take) {
        change();
    }
}

const TENANT: &str = "11111111-1111-4111-8111-111111111111";
const PRINCIPAL: &str = "33333333-3333-4333-8333-333333333333";
/// The audience every Key Vault accepts, whatever its host.
const AUDIENCE: &str = "cfa8b339-82a2-471a-a3c9-0fc0be7a4093";

/// An RS256 signing key and its public JSON Web Key.
struct Signer {
    pair: signature::RsaKeyPair,
    jwk: Value,
}

impl Signer {
    fn generate() -> Self {
        let private = KeyPair::generate(KeySize::Rsa2048).expect("an RSA key");
        let der = AsDer::<Pkcs8V1Der<'_>>::as_der(&private).expect("PKCS #8");
        let pair = signature::RsaKeyPair::from_pkcs8(der.as_ref()).expect("a signing key");
        let public = signature::RsaPublicKeyComponents::<Vec<u8>>::from(pair.public());
        let unsigned =
            |bytes: &[u8]| URL_SAFE_NO_PAD.encode(bytes.strip_prefix(&[0]).unwrap_or(bytes));
        let jwk = json!({"kty": "RSA", "use": "sig", "kid": "k1",
            "n": unsigned(&public.n), "e": unsigned(&public.e)});
        Self { pair, jwk }
    }

    fn token(&self, claims: &Value) -> String {
        let input = format!(
            "{}.{}",
            URL_SAFE_NO_PAD.encode(json!({"alg": "RS256", "typ": "JWT", "kid": "k1"}).to_string()),
            URL_SAFE_NO_PAD.encode(claims.to_string())
        );
        let mut signed = vec![0; self.pair.public().modulus_len()];
        #[expect(
            clippy::disallowed_methods,
            reason = "Ring uses operating system randomness to blind the RSA signing operation."
        )]
        let random = SystemRandom::new();
        self.pair
            .sign(
                &signature::RSA_PKCS1_SHA256,
                &random,
                input.as_bytes(),
                &mut signed,
            )
            .expect("a signature");
        format!("{input}.{}", URL_SAFE_NO_PAD.encode(signed))
    }
}

/// A loopback sign-in authority that serves distinct v1.0 and v2.0 discovery documents for
/// [`TENANT`], each naming its own issuer and its own key set, and records the path of every
/// request it answers.
struct Authority {
    /// The authority's origin, with a final `/`, as a vault's configuration names it.
    origin: String,
    v1_issuer: String,
    v2_issuer: String,
    requests: Receiver<String>,
}

impl Authority {
    /// Serves `v1_jwk` at the v1.0 document's `jwks_uri` and `v2_jwk` at the v2.0 document's.
    fn serve(v1_jwk: &Value, v2_jwk: &Value) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a loopback listener");
        let origin = format!("http://{}", listener.local_addr().expect("an address"));
        let v1_issuer = format!("{origin}/{TENANT}/");
        let v2_issuer = format!("{origin}/{TENANT}/v2.0");
        let bodies: HashMap<String, String> = [
            (
                format!("/{TENANT}/.well-known/openid-configuration"),
                json!({"issuer": v1_issuer, "jwks_uri": format!("{origin}/{TENANT}/discovery/keys")}),
            ),
            (
                format!("/{TENANT}/v2.0/.well-known/openid-configuration"),
                json!({"issuer": v2_issuer, "jwks_uri": format!("{origin}/{TENANT}/discovery/v2.0/keys")}),
            ),
            (
                format!("/{TENANT}/discovery/keys"),
                json!({"keys": [v1_jwk]}),
            ),
            (
                format!("/{TENANT}/discovery/v2.0/keys"),
                json!({"keys": [v2_jwk]}),
            ),
        ]
        .into_iter()
        .map(|(path, body)| (path, body.to_string()))
        .collect();
        let (recorded, requests) = channel();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                let mut reader = BufReader::new(&stream);
                let mut line = String::new();
                if reader.read_line(&mut line).is_err() {
                    continue;
                }
                while reader
                    .read_line(&mut String::new())
                    .is_ok_and(|read| read > 2)
                {}
                let path = line.split(' ').nth(1).unwrap_or_default().to_owned();
                let (status, body) = bodies
                    .get(&path)
                    .map_or(("404 Not Found", "{}"), |body| ("200 OK", body.as_str()));
                let _ = recorded.send(path);
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.shutdown(std::net::Shutdown::Write);
            }
        });
        Self {
            origin: format!("{origin}/"),
            v1_issuer,
            v2_issuer,
            requests,
        }
    }

    /// Takes the paths the authority answered since the last call.
    fn take_requests(&self) -> Vec<String> {
        self.requests.try_iter().collect()
    }
}

/// Serves the tenant's discovery documents with the signer's keys on loopback, and returns the
/// authority origin and the issuer the v2.0 discovery document names.
fn authority(jwk: &Value) -> (String, String) {
    let authority = Authority::serve(jwk, jwk);
    (authority.origin, authority.v2_issuer)
}

/// Sets secret `s1` in vault `name` with `token`, through the vault's routing and `gate`.
fn set_secret(
    vault: &KeyVault,
    origins: &Origins,
    gate: &Gate,
    name: &str,
    token: &str,
) -> http::Response<Bytes> {
    let params = [("name", "s1".to_owned())];
    let request = http::Request::builder()
        .method(http::Method::PUT)
        .uri(format!(
            "https://{name}.vault.azure-double.localhost:7404/secrets/s1?api-version=7.5"
        ))
        .header("authorization", format!("Bearer {token}"))
        .body(Bytes::from_static(br#"{"value":"x"}"#))
        .expect("a valid request");
    super::handle(
        vault,
        &Call::new("set-secret", &params, &request, origins, gate),
    )
}

/// Lets the vault's own verdict decide.
#[derive(Debug)]
struct Verdicts;

impl Authorizer for Verdicts {
    fn decide(&self, ask: Ask<'_>) -> Decision {
        match ask.verdict {
            Verdict::Refused(refusal) => Decision::Deny {
                response: refusal.response,
                reason: Reason::Provider,
            },
            Verdict::Accepted(principal) => Decision::Allow {
                principal,
                reason: Reason::Provider,
            },
        }
    }
}

fn configure(vault: &KeyVault, document: Value, if_match: Option<u64>) {
    vault
        .manage(&Manage {
            operation: "key-vault-configure",
            input: &Map::from_iter([("document".to_owned(), document)]),
            if_match,
            origins: &Origins::new(Vec::new()),
        })
        .expect("the vault configures");
}

/// The configuration of the request's vault, `contoso`, grants the caller nothing. A change that
/// lands after the request passes the name check renames the vault to `fabrikam` and grants the
/// caller `set`. Authorizing against that change would pair `contoso`'s name with `fabrikam`'s
/// grants and store the secret; reading the configuration once refuses the request. The same
/// token then sets a secret in `fabrikam`, so the refusal isn't the token's.
#[test]
fn a_change_between_the_name_check_and_authorization_does_not_grant_the_request() {
    let directory = Arc::new(Directory::new());
    let tenant = json!({"organization": {"id": TENANT, "verifiedDomains": [{"name": "tenant.example"}]},
        "users": [{"id": PRINCIPAL, "accountEnabled": true, "userType": "Member",
            "displayName": "Caller", "userPrincipalName": "caller@tenant.example"}]});
    directory
        .import(tenant.as_object().expect("an object"), None)
        .expect("the tenant imports");
    let vault = Arc::new(KeyVault::with_clock(directory, ServiceClock::new()));
    let signer = Signer::generate();
    let (authority, issuer) = authority(&signer.jwk);
    let document = |name: &str, grants: Value| json!({"tenant": TENANT, "authority": authority, "vaultName": name, "grants": grants});
    configure(&vault, document("contoso", json!({})), None);
    let now = vault.now();
    let token = signer.token(&json!({"tid": TENANT, "aud": AUDIENCE, "iss": issuer,
        "ver": "2.0", "oid": PRINCIPAL, "nbf": now - 60, "exp": now + 600}));
    let origins = Origins::new(vec![(
        Host::KeyVault,
        "https://*.vault.azure-double.localhost:7404/".to_owned(),
    )]);
    let gate = Gate::new(Arc::new(Verdicts));
    let set = |name: &str| set_secret(&vault, &origins, &gate, name, &token);

    let changed = Arc::clone(&vault);
    let grants = json!({(PRINCIPAL): ["set"]});
    let replacement = document("fabrikam", grants);
    BETWEEN.with_borrow_mut(|slot| {
        *slot = Some(Box::new(move || configure(&changed, replacement, Some(1))));
    });
    let overlapped = set("contoso");
    assert!(
        BETWEEN.with_borrow(Option::is_none),
        "the change ran inside the window"
    );
    assert_eq!(
        overlapped.status(),
        http::StatusCode::FORBIDDEN,
        "contoso's grants decide a request that passed contoso's name check: {}",
        String::from_utf8_lossy(overlapped.body())
    );

    let granted = set("fabrikam");
    assert_eq!(
        granted.status(),
        http::StatusCode::OK,
        "the token is valid and the replacement grants it `set`: {}",
        String::from_utf8_lossy(granted.body())
    );
}

/// A token's signing keys come from the discovery document for its own `ver`. The authority
/// publishes different key sets at its v1.0 and v2.0 documents, so a v1.0 token signed with the
/// v1.0 key and a v2.0 token signed with the v2.0 key each set a secret, and each is refused when
/// it is signed with the other document's key. Each token reads only its own version's document
/// and that document's keys, once, and cached metadata answers the second request.
#[test]
fn each_token_version_takes_its_issuer_and_signing_keys_from_its_own_discovery_document() {
    let directory = Arc::new(Directory::new());
    let tenant = json!({"organization": {"id": TENANT, "verifiedDomains": [{"name": "tenant.example"}]},
        "users": [{"id": PRINCIPAL, "accountEnabled": true, "userType": "Member",
            "displayName": "Caller", "userPrincipalName": "caller@tenant.example"}]});
    directory
        .import(tenant.as_object().expect("an object"), None)
        .expect("the tenant imports");
    let vault = KeyVault::with_clock(directory, ServiceClock::new());
    let (v1_signer, v2_signer) = (Signer::generate(), Signer::generate());
    let authority = Authority::serve(&v1_signer.jwk, &v2_signer.jwk);
    configure(
        &vault,
        json!({"tenant": TENANT, "authority": authority.origin, "vaultName": "contoso",
            "grants": {(PRINCIPAL): ["set"]}}),
        None,
    );
    let origins = Origins::new(vec![(
        Host::KeyVault,
        "https://*.vault.azure-double.localhost:7404/".to_owned(),
    )]);
    let gate = Gate::new(Arc::new(Verdicts));
    let now = vault.now();
    let claims = |ver: &str, iss: &str| {
        json!({"tid": TENANT, "aud": AUDIENCE, "iss": iss, "ver": ver, "oid": PRINCIPAL,
            "nbf": now - 60, "exp": now + 600})
    };
    let v1 = claims("1.0", &authority.v1_issuer);
    let v2 = claims("2.0", &authority.v2_issuer);
    let v1_document = format!("/{TENANT}/.well-known/openid-configuration");
    let v2_document = format!("/{TENANT}/v2.0/.well-known/openid-configuration");
    let v1_keys = format!("/{TENANT}/discovery/keys");
    let v2_keys = format!("/{TENANT}/discovery/v2.0/keys");
    let status = |token: &str| {
        let response = set_secret(&vault, &origins, &gate, "contoso", token);
        (
            response.status(),
            String::from_utf8_lossy(response.body()).into_owned(),
        )
    };

    let (accepted, body) = status(&v1_signer.token(&v1));
    assert_eq!(
        accepted,
        http::StatusCode::OK,
        "a v1.0 token signed with the v1.0 document's key: {body}"
    );
    assert_eq!(
        authority.take_requests(),
        [v1_document, v1_keys],
        "a v1.0 token reads the v1.0 document and its keys, and nothing else"
    );
    let (accepted, body) = status(&v2_signer.token(&v2));
    assert_eq!(
        accepted,
        http::StatusCode::OK,
        "a v2.0 token signed with the v2.0 document's key: {body}"
    );
    assert_eq!(
        authority.take_requests(),
        [v2_document, v2_keys],
        "a v2.0 token reads the v2.0 document and its keys, and nothing else"
    );

    let (refused, body) = status(&v2_signer.token(&v1));
    assert_eq!(
        refused,
        http::StatusCode::UNAUTHORIZED,
        "a v1.0 token signed with a key only the v2.0 document lists: {body}"
    );
    let (refused, body) = status(&v1_signer.token(&v2));
    assert_eq!(
        refused,
        http::StatusCode::UNAUTHORIZED,
        "a v2.0 token signed with a key only the v1.0 document lists: {body}"
    );
    assert_eq!(
        authority.take_requests(),
        Vec::<String>::new(),
        "cached metadata answers the later requests"
    );
}

/// A call to a route outside [`SecretRoute`](super::SecretRoute) and
/// [`VaultRoute`](super::VaultRoute) gets `404`.
#[test]
fn a_call_to_an_undeclared_route_is_not_found() {
    let vault = KeyVault::with_clock(Arc::new(Directory::new()), ServiceClock::new());
    let request = http::Request::builder()
        .uri("/undeclared?api-version=7.5")
        .body(Bytes::new())
        .expect("a valid request");
    let answer = super::handle(
        &vault,
        &Call::new(
            "undeclared",
            &[],
            &request,
            &Origins::default(),
            &Gate::standard(),
        ),
    );
    assert_eq!(answer.status(), http::StatusCode::NOT_FOUND);
    let body: Value = serde_json::from_slice(answer.body()).expect("a JSON body");
    assert_eq!(body, json!({"error": {"code": "NotFound"}}));
}

/// The certificate routes, each with the operation it answers. The contacts, issuers, backup and
/// restore routes name none, because Azure Double refuses them.
const CERTIFICATE_ROUTES: [(&str, &str, Option<&str>); 32] = [
    ("GET", "/certificates/contacts", None),
    ("PUT", "/certificates/contacts", None),
    ("DELETE", "/certificates/contacts", None),
    ("GET", "/certificates/issuers", None),
    ("GET", "/certificates/issuers/{issuer}", None),
    ("PUT", "/certificates/issuers/{issuer}", None),
    ("PATCH", "/certificates/issuers/{issuer}", None),
    ("DELETE", "/certificates/issuers/{issuer}", None),
    ("POST", "/certificates/restore", None),
    ("POST", "/certificates/{name}/backup", None),
    ("GET", "/certificates", Some("GetCertificates")),
    ("GET", "/certificates/", None),
    (
        "POST",
        "/certificates/{name}/create",
        Some("CreateCertificate"),
    ),
    (
        "POST",
        "/certificates/{name}/import",
        Some("ImportCertificate"),
    ),
    (
        "GET",
        "/certificates/{name}/versions",
        Some("GetCertificateVersions"),
    ),
    (
        "GET",
        "/certificates/{name}/policy",
        Some("GetCertificatePolicy"),
    ),
    (
        "PATCH",
        "/certificates/{name}/policy",
        Some("UpdateCertificatePolicy"),
    ),
    (
        "GET",
        "/certificates/{name}/pending",
        Some("GetCertificateOperation"),
    ),
    (
        "PATCH",
        "/certificates/{name}/pending",
        Some("UpdateCertificateOperation"),
    ),
    (
        "DELETE",
        "/certificates/{name}/pending",
        Some("DeleteCertificateOperation"),
    ),
    (
        "POST",
        "/certificates/{name}/pending/merge",
        Some("MergeCertificate"),
    ),
    ("GET", "/certificates/{name}/", Some("GetCertificate")),
    ("GET", "/certificates/{name}", None),
    (
        "GET",
        "/certificates/{name}/{version}",
        Some("GetCertificate"),
    ),
    ("PATCH", "/certificates/{name}/", Some("UpdateCertificate")),
    ("PATCH", "/certificates/{name}", None),
    (
        "PATCH",
        "/certificates/{name}/{version}",
        Some("UpdateCertificate"),
    ),
    ("DELETE", "/certificates/{name}", Some("DeleteCertificate")),
    (
        "GET",
        "/deletedcertificates",
        Some("GetDeletedCertificates"),
    ),
    (
        "GET",
        "/deletedcertificates/{name}",
        Some("GetDeletedCertificate"),
    ),
    (
        "POST",
        "/deletedcertificates/{name}/recover",
        Some("RecoverDeletedCertificate"),
    ),
    (
        "DELETE",
        "/deletedcertificates/{name}",
        Some("PurgeDeletedCertificate"),
    ),
];

/// Each route names the operation of the pinned specification that its method and path answer:
/// the secrets, keys and certificates routes, including the trailing-slash and versioned aliases of `GetSecret`,
/// `UpdateSecret`, `GetKey` and `UpdateKey`, and the vault routes on the Resource Manager. A route
/// for a shape the released client sends but no pinned file defines names no operation.
#[test]
fn each_route_names_the_operation_of_its_method_and_path() {
    let mut named: Vec<(String, &str, Option<&str>)> = super::routes()
        .iter()
        .map(|route| (route.method.to_string(), route.path, route.operation))
        .collect();
    named.sort();
    let vault = "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.KeyVault/vaults/{vaultName}";
    let mut expected = vec![
        ("DELETE", vault, Some("Vaults_Delete")),
        ("GET", vault, Some("Vaults_Get")),
        ("PUT", vault, Some("Vaults_CreateOrUpdate")),
        (
            "DELETE",
            "/deletedsecrets/{name}",
            Some("PurgeDeletedSecret"),
        ),
        ("DELETE", "/secrets/{name}", Some("DeleteSecret")),
        ("GET", "/deletedsecrets", Some("GetDeletedSecrets")),
        ("GET", "/deletedsecrets/{name}", Some("GetDeletedSecret")),
        ("GET", "/secrets", Some("GetSecrets")),
        ("GET", "/secrets/{name}", Some("GetSecret")),
        ("GET", "/secrets/{name}/", Some("GetSecret")),
        ("GET", "/secrets/{name}/versions", Some("GetSecretVersions")),
        ("GET", "/secrets/{name}/{version}", Some("GetSecret")),
        ("PATCH", "/secrets/{name}/", Some("UpdateSecret")),
        ("PATCH", "/secrets/{name}/{version}", Some("UpdateSecret")),
        (
            "POST",
            "/deletedsecrets/{name}/recover",
            Some("RecoverDeletedSecret"),
        ),
        ("POST", "/secrets/restore", Some("RestoreSecret")),
        ("POST", "/secrets/{name}/backup", Some("BackupSecret")),
        ("PUT", "/secrets/{name}", Some("SetSecret")),
        ("POST", "/keys/{name}/create", Some("CreateKey")),
        ("PUT", "/keys/{name}", Some("ImportKey")),
        ("GET", "/keys/{name}/", Some("GetKey")),
        ("GET", "/keys/{name}", None),
        ("GET", "/keys/{name}/{version}", Some("GetKey")),
        ("PATCH", "/keys/{name}/", Some("UpdateKey")),
        ("PATCH", "/keys/{name}/{version}", Some("UpdateKey")),
        ("GET", "/keys", Some("GetKeys")),
        ("GET", "/keys/", None),
        ("GET", "/keys/{name}/versions", Some("GetKeyVersions")),
        ("DELETE", "/keys/{name}", Some("DeleteKey")),
        ("GET", "/deletedkeys/{name}", Some("GetDeletedKey")),
        (
            "POST",
            "/deletedkeys/{name}/recover",
            Some("RecoverDeletedKey"),
        ),
        ("DELETE", "/deletedkeys/{name}", Some("PurgeDeletedKey")),
        ("POST", "/keys/{name}/{version}/sign", Some("sign")),
        ("POST", "/keys/{name}/{version}/verify", Some("verify")),
        ("POST", "/keys/{name}/{version}/wrapkey", Some("wrapKey")),
        ("POST", "/keys/{name}/{version}/wrapKey", None),
        (
            "POST",
            "/keys/{name}/{version}/unwrapkey",
            Some("unwrapKey"),
        ),
        ("POST", "/keys/{name}/{version}/unwrapKey", None),
        ("POST", "/keys/{name}/{version}/encrypt", Some("encrypt")),
        ("POST", "/keys/{name}/{version}/decrypt", Some("decrypt")),
    ];
    expected.extend(CERTIFICATE_ROUTES);
    expected.sort_unstable();
    let expected: Vec<(String, &str, Option<&str>)> = expected
        .into_iter()
        .map(|(method, path, operation)| (method.to_owned(), path, operation))
        .collect();
    assert_eq!(named, expected);
}
