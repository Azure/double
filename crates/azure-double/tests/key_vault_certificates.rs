//! Public HTTP tests for the Key Vault provider's certificates: how one is issued, imported,
//! changed, deleted and refused, and the key and the secret that come with it. Callers sign in
//! through the product's own authority.

use std::time::{Duration, UNIX_EPOCH};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use rcgen::{
    CertificateParams, DnType, Issuer, PKCS_ECDSA_P256_SHA256, PublicKeyData, SignatureAlgorithm,
};
use ring::digest::{SHA1_FOR_LEGACY_USE_ONLY, SHA256, digest};
use serde_json::{Value, json};

use crate::key_vault_authorization::{
    KEY_PERMISSIONS, PRINCIPAL, configure, decode, encode, start,
};
use crate::support::instance::{Answer, Instance, send};
use crate::support::root_certificate::{Key, pem};

const CERTIFICATE_PERMISSIONS: [&str; 8] = [
    "certificates/get",
    "certificates/list",
    "certificates/create",
    "certificates/import",
    "certificates/update",
    "certificates/delete",
    "certificates/recover",
    "certificates/purge",
];

const SECRET_PERMISSIONS: [&str; 7] =
    ["get", "set", "list", "delete", "recover", "purge", "backup"];

/// An instance and a token for a caller that holds grants in its vault.
struct Session {
    server: Instance,
    token: String,
}

/// Every permission for secrets, keys and certificates.
fn every_grant() -> Value {
    let grants: Vec<&str> = SECRET_PERMISSIONS
        .into_iter()
        .chain(KEY_PERMISSIONS)
        .chain(CERTIFICATE_PERMISSIONS)
        .chain(["certificates/managecontacts", "certificates/backup"])
        .chain(["certificates/restore", "certificates/manageissuers"])
        .chain(["certificates/getissuers", "certificates/listissuers"])
        .chain(["certificates/setissuers", "certificates/deleteissuers"])
        .collect();
    json!({PRINCIPAL: grants})
}

impl Session {
    fn start() -> Self {
        Self::with_grants(&every_grant())
    }

    fn with_grants(grants: &Value) -> Self {
        let (server, token) = start(grants);
        Self { server, token }
    }

    /// Calls `path`, which can have a query, with `body` as JSON.
    fn call(&self, method: &str, path: &str, body: Option<&Value>) -> Answer {
        let separator = if path.contains('?') { '&' } else { '?' };
        let authorization = format!("Bearer {}", self.token);
        send(
            self.server.port("keyVault"),
            method,
            &format!("{path}{separator}api-version=2026-04-01"),
            &[
                ("Content-Type", "application/json"),
                ("Authorization", &authorization),
            ],
            body.map(Value::to_string).unwrap_or_default().as_bytes(),
        )
    }

    /// As [`Self::call`], and the JSON of an answer that must have `status`.
    #[track_caller]
    fn ok(&self, status: u16, method: &str, path: &str, body: Option<&Value>) -> Value {
        let answer = self.call(method, path, body);
        assert_eq!(answer.status, status, "{method} {path}: {}", answer.text());
        answer.json()
    }

    #[track_caller]
    fn get(&self, path: &str) -> Value {
        self.ok(200, "GET", path, None)
    }

    /// Asserts that the call fails with `status`, `code` and a message that contains `message`.
    #[track_caller]
    fn refused(
        &self,
        (method, path, body): (&str, &str, Option<&Value>),
        (status, code, message): (u16, &str, &str),
    ) {
        let error = self.ok(status, method, path, body)["error"].clone();
        assert_eq!(error["code"], code, "{method} {path}: {error}");
        let text = error["message"].as_str().expect("a message");
        assert!(text.contains(message), "{method} {path}: {text}");
    }

    /// Creates a version of the certificate `name`, which the vault issues itself, and returns the
    /// bundle of it.
    #[track_caller]
    fn issue(&self, name: &str) -> Value {
        let policy = json!({"policy": policy("Self")});
        self.ok(
            202,
            "POST",
            &format!("/certificates/{name}/create"),
            Some(&policy),
        );
        self.get(&format!("/certificates/{name}"))
    }
}

/// A policy for an elliptic curve certificate in PEM from `issuer`.
fn policy(issuer: &str) -> Value {
    json!({
        "issuer": {"name": issuer},
        "key_props": {"kty": "EC", "crv": "P-256", "exportable": true},
        "secret_props": {"contentType": "application/x-pem-file"},
        "x509_props": {"subject": "CN=synthetic.test"},
    })
}

/// The last segment of the identifier `id`.
fn version(id: &Value) -> &str {
    id.as_str()
        .and_then(|id| id.rsplit('/').next())
        .expect("an identifier")
}

/// The path of the identifier `id`, without the vault's origin.
fn path(id: &Value) -> String {
    let id = id.as_str().expect("an identifier");
    let rest = id.split_once("://").expect("an absolute URL").1;
    rest[rest.find('/').expect("a path")..].to_owned()
}

fn from_base64(value: &Value) -> Vec<u8> {
    STANDARD
        .decode(value.as_str().expect("base64 text"))
        .expect("base64")
}

/// The contents of each PEM block `label` in `text`.
fn blocks(text: &str, label: &str) -> Vec<Vec<u8>> {
    text.split(&format!("-----BEGIN {label}-----"))
        .skip(1)
        .map(|rest| {
            let end = rest
                .find(&format!("-----END {label}-----"))
                .expect("the end of the block");
            let encoded: String = rest[..end].split_whitespace().collect();
            STANDARD.decode(encoded).expect("base64")
        })
        .collect()
}

/// The P-256 public key in a certificate request or a certificate.
struct Point(Vec<u8>);

impl Point {
    fn of(document: &[u8]) -> Self {
        // A BIT STRING of 66 bytes that holds an uncompressed point.
        let start = document
            .windows(4)
            .position(|window| window == [0x03, 0x42, 0x00, 0x04])
            .expect("a P-256 public key")
            + 3;
        Self(document[start..start + 65].to_vec())
    }
}

impl PublicKeyData for Point {
    fn der_bytes(&self) -> &[u8] {
        &self.0
    }

    fn algorithm(&self) -> &'static SignatureAlgorithm {
        &PKCS_ECDSA_P256_SHA256
    }
}

/// 2026-01-01T00:00:00Z.
const NOT_BEFORE: Duration = Duration::from_hours(490_896);
/// 2027-01-01T00:00:00Z.
const NOT_AFTER: Duration = Duration::from_hours(499_656);

/// What a certificate for `subject` says, valid for the year 2026.
fn params(subject: &str) -> CertificateParams {
    let mut params = CertificateParams::default();
    params.distinguished_name = rcgen::DistinguishedName::new();
    params.distinguished_name.push(DnType::CommonName, subject);
    params.serial_number = Some(vec![1, 2, 3].into());
    params.not_before = (UNIX_EPOCH + NOT_BEFORE).into();
    params.not_after = (UNIX_EPOCH + NOT_AFTER).into();
    params
}

/// A certificate authority outside the vault.
struct Authority {
    key: Key,
    params: CertificateParams,
    certificate: Vec<u8>,
}

impl Authority {
    fn new() -> Self {
        let mut params = params("Synthetic Authority");
        params.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
        let key = Key::new();
        let certificate = params.self_signed(&key).expect("a certificate");
        Self {
            certificate: certificate.der().to_vec(),
            key,
            params,
        }
    }

    fn sign(&self, public: &impl PublicKeyData) -> Vec<u8> {
        self.sign_params(&params("signed.test"), public)
    }

    fn sign_params(&self, params: &CertificateParams, public: &impl PublicKeyData) -> Vec<u8> {
        params
            .signed_by(public, &Issuer::from_params(&self.params, &self.key))
            .expect("a certificate")
            .der()
            .to_vec()
    }
}

/// Creating a certificate answers `202` with the operation, which the next read finds completed.
/// The certificate then has the policy it was created with, and a thumbprint of its contents.
// covers: key-vault CreateCertificate
// covers: key-vault GetCertificateOperation
// covers: key-vault GetCertificate
// covers: key-vault GetCertificatePolicy
#[test]
fn a_certificate_is_issued_after_its_operation_completes() {
    let session = Session::start();
    let asked = json!({
        "policy": policy("Self"), "attributes": {"enabled": true}, "tags": {"purpose": "synthetic"},
    });
    let created = session.call("POST", "/certificates/issued/create", Some(&asked));
    assert_eq!(created.status, 202, "{}", created.text());
    assert_eq!(created.header("retry-after"), Some("10"));
    let operation = created.json();
    assert_eq!(operation["status"], "inProgress");
    assert_eq!(operation["issuer"], json!({"name": "Self"}));
    assert_eq!(operation["cancellation_requested"], false);
    let location = created.header("location").expect("a location");
    let request_id = operation["request_id"].as_str().expect("a request ID");
    assert!(
        location.ends_with(&format!("&request_id={request_id}")),
        "{location}"
    );
    assert!(
        location.contains("/certificates/issued/pending?api-version=2026-04-01"),
        "{location}"
    );

    let polled = session.get(&format!(
        "/certificates/issued/pending?request_id={request_id}"
    ));
    assert_eq!(polled["status"], "completed");
    assert!(
        polled["target"]
            .as_str()
            .is_some_and(|target| target.ends_with("/certificates/issued")),
        "{polled}"
    );

    let bundle = session.get("/certificates/issued/");
    let certificate = from_base64(&bundle["cer"]);
    assert_eq!(
        bundle["x5t"],
        encode(digest(&SHA1_FOR_LEGACY_USE_ONLY, &certificate).as_ref())
    );
    assert_eq!(bundle["tags"], json!({"purpose": "synthetic"}));
    let attributes = &bundle["attributes"];
    assert_eq!(attributes["enabled"], true);
    assert_eq!(attributes["recoveryLevel"], "Recoverable+Purgeable");
    assert_eq!(attributes["recoverableDays"], 90);
    let created = attributes["created"].as_i64().expect("a time");
    assert_eq!(attributes["nbf"], created - 600);
    assert_eq!(
        Point::of(&certificate).0,
        Point::of(&from_base64(&operation["csr"])).0
    );

    let stored = session.get("/certificates/issued/policy");
    assert_eq!(stored, bundle["policy"]);
    assert_eq!(
        stored["key_props"],
        json!({"exportable": true, "kty": "EC", "key_size": 256, "crv": "P-256", "reuse_key": false})
    );
    assert_eq!(stored["x509_props"]["subject"], "CN=synthetic.test");
    assert_eq!(stored["x509_props"]["validity_months"], 12);
    assert_eq!(
        stored["lifetime_actions"],
        json!([{"trigger": {"lifetime_percentage": 80}, "action": {"action_type": "AutoRenew"}}])
    );

    // A read by version has neither the policy nor the operation, as Azure's has neither.
    let by_version = session.get(&path(&bundle["id"]));
    assert_eq!(by_version["cer"], bundle["cer"]);
    assert_eq!(by_version.get("policy"), None);
    assert_eq!(by_version.get("pending"), None);
}

/// The certificate's key signs with the private key that its secret holds, and both share the
/// certificate's version.
#[test]
fn a_certificate_comes_with_a_key_and_a_secret() {
    let session = Session::start();
    let bundle = session.issue("paired");
    let issued = version(&bundle["id"]).to_owned();
    assert_eq!(version(&bundle["kid"]), issued);
    assert_eq!(version(&bundle["sid"]), issued);

    let secret = session.get(&path(&bundle["sid"]));
    assert_eq!(secret["managed"], true);
    assert_eq!(secret["contentType"], "application/x-pem-file");
    assert_eq!(secret["kid"], bundle["kid"]);
    let value = secret["value"].as_str().expect("a value");
    assert_eq!(blocks(value, "CERTIFICATE"), [from_base64(&bundle["cer"])]);
    let private = blocks(value, "PRIVATE KEY");
    assert_eq!(private.len(), 1);

    let key = session.get(&path(&bundle["kid"]));
    assert_eq!(key["managed"], true);
    assert_eq!(key["key"]["kid"], bundle["kid"]);
    assert_eq!(key["key"]["key_ops"], json!(["sign", "verify"]));
    let mut point = vec![4];
    point.extend(decode(&key["key"]["x"]));
    point.extend(decode(&key["key"]["y"]));
    assert_eq!(point, Point::of(&from_base64(&bundle["cer"])).0);
    // The PKCS #8 document of an elliptic curve key ends with its public key.
    assert!(private[0].ends_with(&point), "the secret holds another key");

    let message = digest(&SHA256, b"synthetic");
    let signed = session.ok(
        200,
        "POST",
        &format!("{}/sign", path(&bundle["kid"])),
        Some(&json!({"alg": "ES256", "value": encode(message.as_ref())})),
    );
    ring::signature::UnparsedPublicKey::new(&ring::signature::ECDSA_P256_SHA256_FIXED, &point)
        .verify(b"synthetic", &decode(&signed["value"]))
        .expect("the certificate's public key verifies the signature");

    for (list, managed) in [("/keys", "kid"), ("/secrets", "id")] {
        let listed = session.get(list)["value"].clone();
        assert_eq!(listed[0]["managed"], true, "{list}: {listed}");
        assert!(
            listed[0][managed]
                .as_str()
                .is_some_and(|id| id.ends_with("/paired")),
            "{list}: {listed}"
        );
    }
}

/// A key that can't be exported stays out of the secret, and a disabled certificate has neither a
/// readable secret nor a usable key.
#[test]
fn the_policy_and_the_attributes_govern_the_secret_and_the_key() {
    let session = Session::start();
    let mut kept = policy("Self");
    kept["key_props"]["exportable"] = json!(false);
    session.ok(
        202,
        "POST",
        "/certificates/kept/create",
        Some(&json!({"policy": kept})),
    );
    let value = session.get("/secrets/kept")["value"].clone();
    let value = value.as_str().expect("a value");
    assert_eq!(blocks(value, "CERTIFICATE").len(), 1);
    assert_eq!(blocks(value, "PRIVATE KEY"), [] as [Vec<u8>; 0]);

    let disabled = json!({"attributes": {"enabled": false}});
    let updated = session.ok(200, "PATCH", "/certificates/kept/", Some(&disabled));
    assert_eq!(updated["attributes"]["enabled"], false);
    session.refused(("GET", "/secrets/kept", None), (403, "Forbidden", ""));
    let signature = json!({"alg": "ES256", "value": encode(&[0; 32])});
    session.refused(
        (
            "POST",
            &format!("{}/sign", path(&updated["kid"])),
            Some(&signature),
        ),
        (403, "Forbidden", ""),
    );
}

/// Each create adds a version. The latest one answers a read without a version, and the lists page.
// covers: key-vault GetCertificates
// covers: key-vault GetCertificateVersions
#[test]
fn versions_and_certificates_are_listed_in_pages() {
    let session = Session::start();
    let first = session.issue("listed");
    let second = session.issue("listed");
    session.issue("other");
    assert_ne!(first["id"], second["id"]);
    assert_ne!(first["cer"], second["cer"]);
    assert_eq!(session.get(&path(&first["id"]))["cer"], first["cer"]);

    for (list, expected) in [
        ("/certificates/listed/versions", 2),
        ("/certificates", 2),
        ("/keys/listed/versions", 2),
        ("/secrets/listed/versions", 2),
    ] {
        let mut ids = Vec::new();
        let mut next = Some(format!("{list}?maxresults=1"));
        while let Some(link) = next {
            let page = session.get(&link);
            let items = page["value"].as_array().expect("a page").clone();
            assert_eq!(items.len(), 1, "{link}");
            ids.extend(items);
            next = page["nextLink"].as_str().map(|_| {
                path(&page["nextLink"])
                    .replace("api-version=2026-04-01&", "")
                    .replace("&api-version=2026-04-01", "")
            });
        }
        assert_eq!(ids.len(), expected, "{list}");
    }
    let listed = session.get("/certificates/listed/versions")["value"].clone();
    for item in listed.as_array().expect("a list") {
        assert!(item["x5t"].is_string(), "{item}");
        assert_eq!(item.get("cer"), None, "{item}");
    }
    // A certificate that the vault doesn't hold has no versions.
    assert_eq!(
        session.get("/certificates/missing/versions")["value"],
        json!([])
    );
}

/// Names and versions compare without regard to case, in every collection.
#[test]
fn names_and_versions_ignore_case() {
    let session = Session::start();
    let bundle = session.issue("MixedCase");
    let issued = version(&bundle["id"]).to_ascii_uppercase();
    for collection in ["certificates", "keys", "secrets"] {
        session.get(&format!("/{collection}/mixedcase/{issued}"));
        session.get(&format!("/{collection}/MIXEDCASE"));
    }
    let again = session.issue("mixedcase");
    assert!(
        again["id"]
            .as_str()
            .is_some_and(|id| id.contains("/certificates/MixedCase/")),
        "{again}"
    );
    assert_eq!(
        session.get("/certificates")["value"]
            .as_array()
            .map(Vec::len),
        Some(1)
    );
    session.refused(
        ("PUT", "/secrets/MIXEDCASE", Some(&json!({"value": "text"}))),
        (403, "Forbidden", "a secret that a certificate manages"),
    );
    session.ok(200, "DELETE", "/certificates/mIxEdCaSe", None);
    session.get("/deletedcertificates/MIXEDCASE");
}

/// An update keeps what it doesn't name, and changing the policy changes the next version only.
// covers: key-vault UpdateCertificate
// covers: key-vault UpdateCertificatePolicy
#[test]
fn updates_change_only_what_they_name() {
    let session = Session::start();
    let first = session.issue("changed");
    let tags = json!({"tags": {"team": "synthetic"}});
    let tagged = session.ok(200, "PATCH", &path(&first["id"]), Some(&tags));
    assert_eq!(tagged["tags"], tags["tags"]);
    assert_eq!(tagged["attributes"]["enabled"], true);
    let disabled = json!({"attributes": {"enabled": false}});
    let disabled = session.ok(200, "PATCH", &path(&first["id"]), Some(&disabled));
    assert_eq!(disabled["tags"], tags["tags"]);

    let asked = json!({"x509_props": {"validity_months": 24, "sans": {"dns_names": ["a.test"]}}});
    let updated = session.ok(200, "PATCH", "/certificates/changed/policy", Some(&asked));
    assert_eq!(updated["x509_props"]["validity_months"], 24);
    assert_eq!(updated["x509_props"]["subject"], "CN=synthetic.test");
    assert_eq!(
        updated["x509_props"]["sans"]["dns_names"],
        json!(["a.test"])
    );
    assert_eq!(updated["issuer"]["name"], "Self");

    // A new version without a policy takes the stored one.
    session.ok(
        202,
        "POST",
        "/certificates/changed/create",
        Some(&json!({})),
    );
    let second = session.get("/certificates/changed");
    assert_ne!(second["id"], first["id"]);
    let years = |bundle: &Value| {
        let attributes = &bundle["attributes"];
        let seconds = attributes["exp"].as_i64().expect("a time")
            - attributes["created"].as_i64().expect("a time");
        seconds / (365 * 86_400)
    };
    assert_eq!((years(&first), years(&second)), (1, 2));
    let certificate = from_base64(&second["cer"]);
    assert!(
        certificate.windows(6).any(|window| window == b"a.test"),
        "the certificate has the policy's name"
    );
}

/// A certificate from an issuer the vault doesn't know waits for a merge, which takes the signed
/// certificate and its chain in any order.
// covers: key-vault MergeCertificate
#[test]
fn a_merge_completes_a_request_that_another_authority_signed() {
    let session = Session::start();
    let asked = json!({"policy": policy("Unknown")});
    let operation = session.ok(202, "POST", "/certificates/merged/create", Some(&asked));
    let waiting = session.get("/certificates/merged");
    assert_eq!(waiting["attributes"]["enabled"], false);
    for field in ["cer", "kid", "sid", "x5t"] {
        assert_eq!(waiting.get(field), None, "{field}");
    }
    session.refused(
        ("GET", "/secrets/merged", None),
        (404, "SecretNotFound", ""),
    );
    session.refused(("GET", "/keys/merged", None), (404, "KeyNotFound", ""));
    assert_eq!(session.get("/certificates")["value"], json!([]));
    let pending = session.get("/certificates?includePending=true")["value"].clone();
    assert_eq!(pending.as_array().map(Vec::len), Some(1));
    session.refused(
        ("POST", "/certificates/merged/create", Some(&asked)),
        (409, "Conflict", "status is inProgress"),
    );

    let authority = Authority::new();
    let other = json!({"x5c": [STANDARD.encode(&authority.certificate)]});
    session.refused(
        ("POST", "/certificates/merged/pending/merge", Some(&other)),
        (400, "BadParameter", "matches the private key"),
    );

    let signed = authority.sign(&Point::of(&from_base64(&operation["csr"])));
    let chain = json!({
        "x5c": [STANDARD.encode(&authority.certificate), STANDARD.encode(&signed)],
        "tags": {"merged": "yes"},
    });
    let merged = session.call("POST", "/certificates/merged/pending/merge", Some(&chain));
    assert_eq!(merged.status, 201, "{}", merged.text());
    assert!(
        merged.header("location").is_some_and(|location| {
            location.ends_with("/certificates/merged?api-version=2026-04-01")
        }),
        "{:?}",
        merged.header("location")
    );
    let merged = merged.json();
    assert_eq!(from_base64(&merged["cer"]), signed);
    assert_eq!(merged["tags"], json!({"merged": "yes"}));
    assert_eq!(merged["attributes"]["nbf"], NOT_BEFORE.as_secs());
    assert_eq!(merged["attributes"]["exp"], NOT_AFTER.as_secs());
    assert_eq!(version(&merged["id"]), version(&waiting["id"]));

    let secret = session.get("/secrets/merged")["value"].clone();
    assert_eq!(
        blocks(secret.as_str().expect("a value"), "CERTIFICATE"),
        [signed, authority.certificate]
    );
    assert_eq!(
        session.get("/certificates/merged/pending")["status"],
        "completed"
    );
    session.refused(
        ("POST", "/certificates/merged/pending/merge", Some(&chain)),
        (409, "Conflict", "isn't in progress"),
    );
}

/// A cancelled operation stays, and a deleted one is gone. Either lets a new one start.
// covers: key-vault UpdateCertificateOperation
// covers: key-vault DeleteCertificateOperation
#[test]
fn an_operation_can_be_cancelled_and_deleted() {
    let session = Session::start();
    let asked = json!({"policy": policy("Unknown")});
    let pending = "/certificates/stopped/pending";
    session.ok(202, "POST", "/certificates/stopped/create", Some(&asked));
    session.refused(
        (
            "PATCH",
            pending,
            Some(&json!({"cancellation_requested": false})),
        ),
        (400, "BadParameter", "cancellation_requested must be true"),
    );
    let cancel = json!({"cancellation_requested": true});
    let cancelling = session.ok(200, "PATCH", pending, Some(&cancel));
    assert_eq!(cancelling["cancellation_requested"], true);
    assert_eq!(cancelling["status"], "inProgress");
    assert_eq!(session.get(pending)["status"], "cancelled");
    session.refused(
        ("PATCH", pending, Some(&cancel)),
        (409, "Conflict", "can't be cancelled"),
    );

    session.ok(202, "POST", "/certificates/stopped/create", Some(&asked));
    session.ok(200, "DELETE", pending, None);
    session.refused(
        ("GET", pending, None),
        (404, "PendingCertificateNotFound", "stopped"),
    );
    session.refused(
        ("DELETE", pending, None),
        (404, "PendingCertificateNotFound", "stopped"),
    );
    session.ok(202, "POST", "/certificates/stopped/create", Some(&asked));
    session.refused(
        ("GET", &format!("{pending}?request_id=another"), None),
        (404, "PendingCertificateNotFound", "stopped"),
    );
}

/// An import takes PEM with a chain, and a PKCS #12 file as a certificate's secret holds it.
// covers: key-vault ImportCertificate
#[test]
fn an_import_takes_pem_and_pkcs12() {
    let session = Session::start();
    let authority = Authority::new();
    let key = Key::new();
    let signed = authority.sign(&key);
    let value = pem("CERTIFICATE", &authority.certificate)
        + &pem("PRIVATE KEY", key.pkcs8())
        + &pem("CERTIFICATE", &signed);
    let asked = json!({
        "value": value,
        "policy": {"secret_props": {"contentType": "application/x-pem-file"}},
    });
    let imported = session.ok(200, "POST", "/certificates/pem/import", Some(&asked));
    assert_eq!(from_base64(&imported["cer"]), signed);
    assert_eq!(imported.get("pending"), None);
    assert_eq!(imported["policy"]["issuer"]["name"], "Unknown");
    assert_eq!(
        imported["policy"]["x509_props"]["subject"],
        "CN=signed.test"
    );
    assert_eq!(imported["attributes"]["exp"], NOT_AFTER.as_secs());
    let secret = session.get("/secrets/pem")["value"].clone();
    let secret = secret.as_str().expect("a value");
    assert_eq!(
        blocks(secret, "CERTIFICATE"),
        [signed, authority.certificate]
    );
    assert_eq!(blocks(secret, "PRIVATE KEY"), [key.pkcs8().to_vec()]);

    let rsa = json!({"policy": {
        "issuer": {"name": "Self"}, "x509_props": {"subject": "CN=rsa.test"},
    }});
    session.ok(202, "POST", "/certificates/rsa/create", Some(&rsa));
    let source = session.get("/secrets/rsa");
    assert_eq!(source["contentType"], "application/x-pkcs12");
    let file = json!({"value": source["value"]});
    let imported = session.ok(200, "POST", "/certificates/pfx/import", Some(&file));
    assert_eq!(imported["cer"], session.get("/certificates/rsa")["cer"]);
    assert_eq!(imported["policy"]["key_props"]["kty"], "RSA");
    let public = |name: &str| session.get(&format!("/keys/{name}"))["key"]["n"].clone();
    assert_eq!(public("pfx"), public("rsa"));

    let protected = json!({"value": source["value"], "pwd": "wrong"});
    session.refused(
        ("POST", "/certificates/wrong/import", Some(&protected)),
        (400, "BadParameter", ""),
    );
}

/// An imported certificate can have a subject that Azure Double can't issue. Its policy still
/// takes other changes, and the policy the vault returned.
// covers: key-vault ImportCertificate
// covers: key-vault UpdateCertificatePolicy
// covers: key-vault UpdateCertificate
#[test]
fn an_imported_subject_does_not_block_other_policy_changes() {
    let session = Session::start();
    let authority = Authority::new();
    let mut repeated = params("first.test");
    repeated
        .distinguished_name
        .push(DnType::CustomDnType(vec![2, 5, 4, 3]), "second.test");
    let mut empty = params("unused");
    empty.distinguished_name = rcgen::DistinguishedName::new();
    for (name, params, status, code) in [
        ("repeated", repeated, 501, "NotImplemented"),
        ("empty", empty, 400, "BadParameter"),
    ] {
        let key = Key::new();
        let value = pem("CERTIFICATE", &authority.sign_params(&params, &key))
            + &pem("PRIVATE KEY", key.pkcs8());
        let asked = json!({
            "value": value,
            "policy": {"secret_props": {"contentType": "application/x-pem-file"}},
        });
        let import = format!("/certificates/{name}/import");
        session.ok(200, "POST", &import, Some(&asked));
        let path = format!("/certificates/{name}/policy");
        let reuse = json!({"key_props": {"reuse_key": true}});
        let changed = session.ok(200, "PATCH", &path, Some(&reuse));
        assert_eq!(changed["key_props"]["reuse_key"], true);
        let certificate = format!("/certificates/{name}");
        let reuse = json!({"policy": {"key_props": {"reuse_key": false}}});
        session.ok(200, "PATCH", &certificate, Some(&reuse));
        let policy = session.get(&path);
        assert_eq!(policy["key_props"]["reuse_key"], false);
        let unchanged = session.ok(200, "PATCH", &path, Some(&policy));
        assert_eq!(unchanged["x509_props"], policy["x509_props"]);

        // Azure Double still can't issue a new version for that subject.
        let create = format!("/certificates/{name}/create");
        let again = json!({"policy": {
            "issuer": {"name": "Self"},
            "x509_props": {"subject": policy["x509_props"]["subject"]},
        }});
        session.refused(("POST", &create, Some(&again)), (status, code, ""));
    }
}

/// A deleted certificate keeps its name until a purge. A recovery brings back its key and secret.
// covers: key-vault DeleteCertificate
// covers: key-vault GetDeletedCertificate
// covers: key-vault GetDeletedCertificates
// covers: key-vault RecoverDeletedCertificate
// covers: key-vault PurgeDeletedCertificate
#[test]
fn a_deleted_certificate_can_be_recovered_or_purged() {
    let session = Session::start();
    let bundle = session.issue("gone");
    let deleted = session.ok(200, "DELETE", "/certificates/gone", None);
    assert_eq!(path(&deleted["recoveryId"]), "/deletedcertificates/gone");
    assert_eq!(
        deleted["scheduledPurgeDate"].as_i64().expect("a time")
            - deleted["deletedDate"].as_i64().expect("a time"),
        90 * 86_400
    );
    assert_eq!(deleted["id"], bundle["id"]);
    for (gone, code) in [
        ("/certificates/gone", "CertificateNotFound"),
        ("/keys/gone", "KeyNotFound"),
        ("/secrets/gone", "SecretNotFound"),
    ] {
        session.refused(("GET", gone, None), (404, code, "gone"));
    }
    assert_eq!(session.get("/deletedcertificates/gone"), deleted);
    let listed = session.get("/deletedcertificates")["value"].clone();
    assert_eq!(listed[0]["recoveryId"], deleted["recoveryId"]);

    let create = json!({"policy": policy("Self")});
    let answer = session.ok(409, "POST", "/certificates/gone/create", Some(&create));
    assert_eq!(
        answer["error"]["innererror"]["code"],
        "ObjectIsDeletedButRecoverable"
    );
    let secret = json!({"value": "text"});
    session.refused(
        ("PUT", "/secrets/gone", Some(&secret)),
        (409, "Conflict", ""),
    );
    let key = json!({"kty": "EC"});
    session.refused(
        ("POST", "/keys/gone/create", Some(&key)),
        (409, "Conflict", ""),
    );

    let recovered = session.ok(200, "POST", "/deletedcertificates/gone/recover", None);
    assert_eq!(recovered["cer"], bundle["cer"]);
    session.get("/keys/gone");
    session.get("/secrets/gone");

    session.ok(200, "DELETE", "/certificates/gone", None);
    let purged = session.call("DELETE", "/deletedcertificates/gone", None);
    assert_eq!(
        (purged.status, purged.body.len()),
        (204, 0),
        "{}",
        purged.text()
    );
    session.refused(
        ("DELETE", "/deletedcertificates/gone", None),
        (404, "CertificateNotFound", "gone"),
    );
    session.refused(
        ("POST", "/deletedcertificates/gone/recover", None),
        (404, "CertificateNotFound", "gone"),
    );
    session.ok(200, "PUT", "/secrets/gone", Some(&secret));
}

/// A vault with purge protection keeps a deleted certificate.
#[test]
fn purge_protection_keeps_a_deleted_certificate() {
    let session = Session::start();
    session.issue("protected");
    let read = session
        .server
        .call("GET", "/api/management/key-vault/configuration", None, None);
    let version = read.header("etag").expect("a version").to_owned();
    configure(&session.server, Some(&version), &every_grant(), true);
    session.ok(200, "DELETE", "/certificates/protected", None);
    session.refused(
        ("DELETE", "/deletedcertificates/protected", None),
        (403, "Forbidden", "Purge protection is enabled."),
    );
    let kept = session.get("/deletedcertificates/protected");
    assert_eq!(kept["attributes"]["recoveryLevel"], "Recoverable");
}

/// A name belongs to one object, and the key and the secret of a certificate change only with it.
#[test]
fn a_certificate_manages_its_key_and_its_secret() {
    let session = Session::start();
    let secret = json!({"value": "text"});
    let key = json!({"kty": "EC"});
    let create = json!({"policy": policy("Self")});
    session.ok(200, "PUT", "/secrets/text", Some(&secret));
    session.ok(200, "POST", "/keys/signer/create", Some(&key));
    for name in ["text", "signer"] {
        session.refused(
            (
                "POST",
                &format!("/certificates/{name}/create"),
                Some(&create),
            ),
            (409, "Conflict", "already in use"),
        );
    }

    let bundle = session.issue("owner");
    let (kid, sid) = (path(&bundle["kid"]), path(&bundle["sid"]));
    let tags = json!({"tags": {"a": "b"}});
    for (method, target, body, kind) in [
        ("PUT", "/secrets/owner", Some(&secret), "secret"),
        ("PATCH", sid.as_str(), Some(&tags), "secret"),
        ("DELETE", "/secrets/owner", None, "secret"),
        ("POST", "/keys/owner/create", Some(&key), "key"),
        ("PATCH", kid.as_str(), Some(&tags), "key"),
        ("DELETE", "/keys/owner", None, "key"),
    ] {
        session.refused(
            (method, target, body),
            (
                403,
                "Forbidden",
                &format!("a {kind} that a certificate manages"),
            ),
        );
    }
    assert_eq!(session.get("/certificates/owner")["cer"], bundle["cer"]);
}

/// Each certificate operation needs its own permission, which a permission for keys or secrets
/// doesn't stand in for.
#[test]
fn each_operation_needs_its_certificate_permission() {
    let others: Vec<&str> = SECRET_PERMISSIONS
        .into_iter()
        .chain(KEY_PERMISSIONS)
        .collect();
    let none = Session::with_grants(&json!({PRINCIPAL: others}));
    let body = json!({});
    for (method, target) in [
        ("GET", "/certificates"),
        ("GET", "/certificates/a"),
        ("GET", "/certificates/a/policy"),
        ("GET", "/certificates/a/pending"),
        ("GET", "/certificates/a/versions"),
        ("POST", "/certificates/a/create"),
        ("POST", "/certificates/a/import"),
        ("POST", "/certificates/a/pending/merge"),
        ("PATCH", "/certificates/a"),
        ("PATCH", "/certificates/a/policy"),
        ("PATCH", "/certificates/a/pending"),
        ("DELETE", "/certificates/a/pending"),
        ("DELETE", "/certificates/a"),
        ("GET", "/deletedcertificates"),
        ("GET", "/deletedcertificates/a"),
        ("POST", "/deletedcertificates/a/recover"),
        ("DELETE", "/deletedcertificates/a"),
        ("GET", "/certificates/contacts"),
        ("GET", "/certificates/issuers"),
        ("POST", "/certificates/a/backup"),
    ] {
        none.refused(
            (method, target, Some(&body)),
            (403, "Forbidden", "lacks the operation permission"),
        );
    }

    let reader = Session::with_grants(&json!({PRINCIPAL: ["certificates/get"]}));
    reader.refused(
        ("GET", "/certificates/a", None),
        (404, "CertificateNotFound", "a"),
    );
    reader.refused(("GET", "/certificates", None), (403, "Forbidden", ""));
}

/// A request that Key Vault rejects gets `400`, and one that only Azure Double doesn't serve gets
/// `501` with the setting's name. Neither takes the name.
#[test]
fn a_refused_request_names_the_setting() {
    let session = Session::start();
    let with = |pointer: &str, value: Value| {
        let mut policy = policy("Self");
        let (group, field) = pointer.split_once('/').unwrap_or((pointer, ""));
        if field.is_empty() {
            policy[group] = value;
        } else {
            policy[group][field] = value;
        }
        json!({"policy": policy})
    };
    let bad = (400, "BadParameter");
    let unserved = (501, "NotImplemented");
    for (body, (status, code), message) in [
        (json!({}), bad, "policy"),
        (json!({"policy": "text"}), bad, "policy"),
        (with("issuer/name", json!("missing")), bad, "missing"),
        (with("issuer/name", json!(7)), bad, "issuer.name"),
        (with("key_props/kty", json!("DSA")), bad, "kty"),
        (with("key_props/key_size", json!(1024)), bad, "key_size"),
        (
            with("key_props/exportable", json!("yes")),
            bad,
            "exportable",
        ),
        (with("key_props/kty", json!("RSA-HSM")), unserved, "kty"),
        (with("key_props/crv", json!("P-384")), unserved, "crv"),
        (
            with("x509_props/subject", json!("synthetic")),
            bad,
            "subject",
        ),
        (with("x509_props/ekus", json!(["text"])), bad, "ekus"),
        (
            with("x509_props/key_usage", json!(["text"])),
            bad,
            "key_usage",
        ),
        (with("x509_props/other", json!(1)), unserved, "other"),
        (
            with("secret_props/contentType", json!("text/plain")),
            bad,
            "contentType",
        ),
        (
            with("lifetime_actions", json!([{}])),
            bad,
            "lifetime_actions",
        ),
        (
            json!({"policy": policy("Self"), "attributes": {"exp": 1_900_000_000}}),
            unserved,
            "attributes.exp",
        ),
    ] {
        session.refused(
            ("POST", "/certificates/refused/create", Some(&body)),
            (status, code, message),
        );
    }
    session.refused(
        (
            "POST",
            "/certificates/not_valid/create",
            Some(&json!({"policy": policy("Self")})),
        ),
        (400, "BadParameter", "certificateName"),
    );
    for body in [
        json!({}),
        json!({"value": "text"}),
        json!({"value": pem("CERTIFICATE", b"x")}),
    ] {
        session.refused(
            ("POST", "/certificates/refused/import", Some(&body)),
            (400, "BadParameter", ""),
        );
    }
    session.refused(
        ("GET", "/certificates?includePending=maybe", None),
        (400, "BadParameter", "includePending"),
    );
    session.ok(
        200,
        "PUT",
        "/secrets/refused",
        Some(&json!({"value": "text"})),
    );
}

/// Contacts, issuers, backup and restore get `501`, and a missing certificate gets `404`.
#[test]
fn unserved_operations_and_missing_certificates_are_told_apart() {
    let session = Session::start();
    let body = json!({});
    for (method, target, feature) in [
        ("GET", "/certificates/contacts", "contacts"),
        ("PUT", "/certificates/contacts", "contacts"),
        ("DELETE", "/certificates/contacts", "contacts"),
        ("GET", "/certificates/issuers", "issuers"),
        ("GET", "/certificates/issuers/a", "issuers"),
        ("PUT", "/certificates/issuers/a", "issuers"),
        ("PATCH", "/certificates/issuers/a", "issuers"),
        ("DELETE", "/certificates/issuers/a", "issuers"),
        ("POST", "/certificates/a/backup", "backup"),
        ("POST", "/certificates/restore", "restore"),
    ] {
        session.refused(
            (method, target, Some(&body)),
            (501, "NotImplemented", feature),
        );
    }
    for (method, target, code) in [
        ("GET", "/certificates/absent", "CertificateNotFound"),
        ("GET", "/certificates/absent/0123", "CertificateNotFound"),
        ("GET", "/certificates/absent/policy", "CertificateNotFound"),
        ("PATCH", "/certificates/absent", "CertificateNotFound"),
        (
            "PATCH",
            "/certificates/absent/policy",
            "CertificateNotFound",
        ),
        ("DELETE", "/certificates/absent", "CertificateNotFound"),
        (
            "GET",
            "/certificates/absent/pending",
            "PendingCertificateNotFound",
        ),
        (
            "DELETE",
            "/certificates/absent/pending",
            "PendingCertificateNotFound",
        ),
        ("GET", "/deletedcertificates/absent", "CertificateNotFound"),
        (
            "POST",
            "/deletedcertificates/absent/recover",
            "CertificateNotFound",
        ),
    ] {
        session.refused((method, target, Some(&body)), (404, code, "absent"));
    }
}
