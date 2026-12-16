//! Certificate key credentials: the public certificate an application proves it holds when it signs
//! in with a signed assertion instead of a secret.
//!
//! Microsoft Graph's [keyCredential](https://learn.microsoft.com/en-us/graph/api/resources/keycredential)
//! holds the certificate in `key`, "the certificate's raw data in byte array converted to Base64
//! string", and its `customKeyIdentifier` "defaults to the thumbprint of the certificate". Both are
//! `Edm.Binary`, which Graph writes as standard base64. A caller may give `key` as PEM text, as a
//! certificate file holds it, or as base64 of the DER bytes. The directory stores base64 DER either
//! way.

use base64::Engine as _;
use base64::engine::general_purpose::{
    STANDARD, STANDARD_PAD_INDIFFERENT, URL_SAFE_PAD_INDIFFERENT,
};
use ring::digest::{SHA1_FOR_LEGACY_USE_ONLY, digest};
use serde_json::{Map, Value};

use crate::Problem;

/// One certificate key credential of an application, as a sign-in authority needs it to check a
/// client assertion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyCredential {
    /// The credential's `keyId`, or an empty string when it has none.
    pub key_id: String,
    /// The credential's `usage`, such as `Verify`, or an empty string when it has none.
    pub usage: String,
    /// The public certificate's DER bytes.
    pub der: Vec<u8>,
    /// The SHA-1 hash of [`der`](Self::der): the certificate's thumbprint, which an assertion's
    /// `x5t` header carries in base64url.
    pub sha1_thumbprint: [u8; 20],
}

impl KeyCredential {
    /// Reads a stored Graph keyCredential, or `None` when its `key` isn't a certificate.
    pub(crate) fn from_graph(credential: &Value) -> Option<Self> {
        let der = STANDARD.decode(credential.get("key")?.as_str()?).ok()?;
        let text = |name: &str| {
            credential
                .get(name)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned()
        };
        Some(Self {
            key_id: text("keyId"),
            usage: text("usage"),
            sha1_thumbprint: thumbprint(&der),
            der,
        })
    }
}

/// Checks one `keyCredentials` entry at `at`, such as `applications[0].keyCredentials[0]`, and
/// returns it with `key` as base64 DER and `customKeyIdentifier` filled with the thumbprint when
/// the caller left it out.
pub(crate) fn normalize(entry: &Value, at: &str) -> Result<Map<String, Value>, Problem> {
    let Value::Object(entry) = entry else {
        return Err(Problem::at(
            at,
            "needs to be a Graph keyCredential object, such as {\"type\": \"AsymmetricX509Cert\", \"usage\": \"Verify\", \"key\": \"-----BEGIN CERTIFICATE-----...\"}.",
        ));
    };
    let how = "Give the public certificate as PEM text (-----BEGIN CERTIFICATE-----) or as its DER bytes in base64.";
    let key_at = || format!("{at}.key");
    let Some(Value::String(key)) = entry.get("key") else {
        return Err(Problem::at(
            key_at(),
            format!("is missing or isn't text. {how}"),
        ));
    };
    let der = decode(key).map_err(|problem| Problem::at(key_at(), problem))?;
    if !is_certificate(&der) {
        return Err(Problem::at(
            key_at(),
            format!("isn't an X.509 certificate. {how}"),
        ));
    }
    let mut entry = entry.clone();
    if entry.get("customKeyIdentifier").is_none_or(Value::is_null) {
        entry.insert(
            "customKeyIdentifier".to_owned(),
            Value::String(STANDARD.encode(thumbprint(&der))),
        );
    }
    entry.insert("key".to_owned(), Value::String(STANDARD.encode(&der)));
    Ok(entry)
}

/// The SHA-1 thumbprint of a certificate's DER bytes. `ring` offers SHA-1 for legacy use only,
/// because it no longer resists collisions. Here it only names a certificate, as Microsoft Graph
/// and the `x5t` header do; a signed assertion is checked with the certificate's public key.
pub(crate) fn thumbprint(der: &[u8]) -> [u8; 20] {
    let mut thumbprint = [0; 20];
    thumbprint.copy_from_slice(digest(&SHA1_FOR_LEGACY_USE_ONLY, der).as_ref());
    thumbprint
}

/// Decodes a certificate given as PEM text or as base64, or says what is wrong with it.
fn decode(key: &str) -> Result<Vec<u8>, String> {
    let key = key.trim();
    let Some(rest) = key.strip_prefix("-----BEGIN ") else {
        let compact: String = key.split_whitespace().collect();
        return STANDARD_PAD_INDIFFERENT
            .decode(&compact)
            .or_else(|_| URL_SAFE_PAD_INDIFFERENT.decode(&compact))
            .map_err(|error| {
                format!("isn't PEM text or base64 ({error}). Give the public certificate as PEM text (-----BEGIN CERTIFICATE-----) or as its DER bytes in base64.")
            });
    };
    let label = rest.split("-----").next().unwrap_or_default();
    if label.contains("PRIVATE KEY") {
        return Err(
            "holds a private key. Give the public certificate only, and keep the private key with the client.".to_owned(),
        );
    }
    if label != "CERTIFICATE" {
        return Err(format!(
            "is a PEM block labelled {label:?}, not CERTIFICATE. Give the public certificate."
        ));
    }
    let body = rest
        .strip_prefix("CERTIFICATE-----")
        .and_then(|body| body.split_once("-----END CERTIFICATE-----"))
        .map(|(body, after)| (body, after.trim()));
    match body {
        Some((body, "")) => {
            let compact: String = body.split_whitespace().collect();
            STANDARD_PAD_INDIFFERENT.decode(&compact).map_err(|error| {
                format!("has a CERTIFICATE block that isn't valid base64 ({error}). Copy the certificate file's text unchanged.")
            })
        }
        Some(_) => Err(
            "holds more than one PEM block. Give exactly one certificate, without its chain or key.".to_owned(),
        ),
        None => Err(
            "has no -----END CERTIFICATE----- line. Copy the certificate file's text unchanged.".to_owned(),
        ),
    }
}

/// Reports whether `der` is shaped like a DER-encoded X.509 certificate: one SEQUENCE that spans
/// every byte and starts with another SEQUENCE, the certificate's signed part.
fn is_certificate(der: &[u8]) -> bool {
    let Some((&0x30, rest)) = der.split_first() else {
        return false;
    };
    let Some((&first, rest)) = rest.split_first() else {
        return false;
    };
    let (length, content) = if first < 0x80 {
        (usize::from(first), rest)
    } else {
        let count = usize::from(first & 0x7f);
        if count == 0 || count > 4 || rest.len() < count {
            return false;
        }
        let (length, content) = rest.split_at(count);
        let length = length
            .iter()
            .fold(0_usize, |total, byte| (total << 8) | usize::from(*byte));
        (length, content)
    };
    length == content.len() && content.first() == Some(&0x30)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_sequence_that_spans_the_bytes_is_a_certificate() {
        assert!(is_certificate(&[0x30, 0x02, 0x30, 0x00]));
        assert!(is_certificate(&[0x30, 0x81, 0x02, 0x30, 0x00]));
        assert!(!is_certificate(&[0x30, 0x03, 0x30, 0x00]));
        assert!(!is_certificate(&[0x30, 0x02, 0x02, 0x00]));
        assert!(!is_certificate(&[0x31, 0x02, 0x30, 0x00]));
        assert!(!is_certificate(&[]));
    }

    #[test]
    fn pem_problems_name_the_fix() {
        let problem = |key: &str| decode(key).expect_err(key);
        assert!(
            problem("-----BEGIN RSA PRIVATE KEY-----\nAA==\n-----END RSA PRIVATE KEY-----")
                .contains("private key")
        );
        assert!(
            problem("-----BEGIN PUBLIC KEY-----\nAA==\n-----END PUBLIC KEY-----")
                .contains("\"PUBLIC KEY\"")
        );
        assert!(
            problem("-----BEGIN CERTIFICATE-----\nAA==\n").contains("no -----END CERTIFICATE-----")
        );
        assert!(
            problem("-----BEGIN CERTIFICATE-----\nAA==\n-----END CERTIFICATE-----\n-----BEGIN CERTIFICATE-----")
                .contains("more than one")
        );
        assert!(problem("not base64!").contains("isn't PEM text or base64"));
        assert_eq!(
            decode("-----BEGIN CERTIFICATE-----\r\nMAA=\r\n-----END CERTIFICATE-----\r\n"),
            Ok(vec![0x30, 0x00])
        );
        assert_eq!(decode("MA A="), Ok(vec![0x30, 0x00]));
    }
}
