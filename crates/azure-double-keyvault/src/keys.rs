//! Keys and deleted keys of the Key Vault data plane: `CreateKey`, `ImportKey`, `GetKey`,
//! `UpdateKey`, `GetKeys`, `GetKeyVersions`, `DeleteKey`, `GetDeletedKey`, `RecoverDeletedKey`
//! and `PurgeDeletedKey`, and the `sign`, `verify`, `wrapKey`, `unwrapKey`, `encrypt` and
//! `decrypt` operations, as the pinned Keys specification defines them
//! (`specification/keyvault/data-plane/Keys/stable/2026-04-01/keys.json` at commit
//! `fa06e2af4f58983b56fcafb486e902eb36601b8d`).
//!
//! A key is an RSA key or an elliptic curve key on P-256. The vault keeps each version's private
//! key and returns only its public parameters, as the specification's `JsonWebKey` shows for a
//! key created in a vault. The cryptographic operations run with that private key, so a signature
//! verifies against the public key the vault returned.

use std::collections::BTreeMap;
use std::fmt;

use aws_lc_rs::digest::{self, Digest};
use aws_lc_rs::encoding::{AsDer, Pkcs8V1Der};
use aws_lc_rs::rsa::{
    KeyPair as RsaKeyPair, KeyPairComponents, KeySize, OAEP_SHA1_MGF1SHA1,
    OaepPrivateDecryptingKey, OaepPublicEncryptingKey, PrivateDecryptingKey, PublicKeyComponents,
};
use aws_lc_rs::signature::{self, EcdsaKeyPair, KeyPair as _, UnparsedPublicKey};
use azure_double_provider::{Call, Response, http::StatusCode, routes};
use azure_double_state::Precondition;
use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};
use base64::{Engine as _, alphabet};
use serde_json::{Map, Value, json};

use crate::certificates::{KeyKind, Refusal, managed};
use crate::der::{self, Reader};
use crate::vaults::RETENTION_DAYS;
use crate::{KeyVault, paging};

/// The key permissions a vault grant can name, each as the pinned Keys specification names the
/// permission an operation requires, such as "This operation requires the keys/get permission."
pub(crate) const PERMISSIONS: [&str; 14] = [
    "keys/create",
    "keys/import",
    "keys/get",
    "keys/list",
    "keys/update",
    "keys/delete",
    "keys/recover",
    "keys/purge",
    "keys/sign",
    "keys/verify",
    "keys/wrapKey",
    "keys/unwrapKey",
    "keys/encrypt",
    "keys/decrypt",
];

/// A private key as a PKCS #8 document. Its debug output never shows the key.
#[derive(Clone)]
pub(crate) struct Private(Vec<u8>);

impl fmt::Debug for Private {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Private(..)")
    }
}

/// The key material of one key version: the private key, and the public parameters a response
/// carries, each as big-endian bytes.
#[derive(Debug, Clone)]
pub(crate) enum Material {
    /// An RSA key with its modulus `n` and public exponent `e`.
    Rsa {
        private: Private,
        n: Vec<u8>,
        e: Vec<u8>,
    },
    /// An elliptic curve key on P-256 with the coordinates `x` and `y` of its public point.
    Ec {
        private: Private,
        x: Vec<u8>,
        y: Vec<u8>,
    },
}

/// One version of a key.
#[derive(Debug, Clone)]
pub(crate) struct KeyVersion {
    pub(crate) version: String,
    pub(crate) material: Material,
    /// The operations the key permits, its `key_ops`.
    pub(crate) operations: Vec<String>,
    pub(crate) enabled: bool,
    pub(crate) not_before: Option<i64>,
    pub(crate) expires: Option<i64>,
    pub(crate) created: i64,
    pub(crate) updated: i64,
    pub(crate) tags: BTreeMap<String, String>,
}

/// A key and its versions, oldest first.
#[derive(Debug, Clone)]
pub(crate) struct Key {
    pub(crate) name: String,
    pub(crate) versions: Vec<KeyVersion>,
    /// Whether a certificate manages the key.
    pub(crate) managed: bool,
}

/// A key that is live, or deleted and kept until it is recovered or purged.
#[derive(Debug, Clone)]
pub(crate) enum KeyState {
    Live(Key),
    Deleted {
        key: Key,
        deleted_date: i64,
        scheduled_purge_date: i64,
    },
    /// The name belongs to a certificate, whose key [`managed::key`] reads.
    Certificate,
}

routes! {
    /// A request for the vault's live keys and their versions, for its deleted keys, which soft
    /// delete keeps until they are recovered or purged, or for a cryptographic operation with a
    /// key.
    ///
    /// `Azure.Security.KeyVault.Keys` 4.11.0 sends a few shapes the specification doesn't list, so
    /// those routes name no operation (commit `dc4e478610ecbcf10a7235664a3000d770f9d7d9`):
    /// `GetPropertiesOfKeys` sends `GET /keys/` with a trailing slash (`KeyClient.cs#L623-L625`),
    /// `RecoverDeletedKeyOperation` polls `GET /keys/{name}`
    /// (`RecoverDeletedKeyOperation.cs#L88-L105`), and `RemoteCryptographyClient` writes
    /// `/wrapKey` and `/unwrapKey` where the specification writes `/wrapkey` and `/unwrapkey`
    /// (`RemoteCryptographyClient.cs#L160` and `#L206`).
    #[derive(Clone, Copy, Debug)]
    pub(crate) enum KeyRoute<'a> on KeyVault {
        #[route(POST, "/keys/{name}/create", operation = "CreateKey")]
        Create { name } = "create-key",
        #[route(PUT, "/keys/{name}", operation = "ImportKey")]
        Import { name } = "import-key",
        #[route(GET, "/keys/{name}/", operation = "GetKey")]
        #[route(GET, "/keys/{name}")]
        Get { name } = "get-key",
        #[route(GET, "/keys/{name}/{version}", operation = "GetKey")]
        GetVersion { name, version } = "get-key-version",
        #[route(PATCH, "/keys/{name}/", operation = "UpdateKey")]
        Update { name } = "update-key",
        #[route(PATCH, "/keys/{name}/{version}", operation = "UpdateKey")]
        UpdateVersion { name, version } = "update-key-version",
        #[route(GET, "/keys", operation = "GetKeys")]
        #[route(GET, "/keys/")]
        List = "list-keys",
        #[route(GET, "/keys/{name}/versions", operation = "GetKeyVersions")]
        ListVersions { name } = "list-key-versions",
        #[route(DELETE, "/keys/{name}", operation = "DeleteKey")]
        Delete { name } = "delete-key",
        #[route(GET, "/deletedkeys/{name}", operation = "GetDeletedKey")]
        GetDeleted { name } = "get-deleted-key",
        #[route(POST, "/deletedkeys/{name}/recover", operation = "RecoverDeletedKey")]
        Recover { name } = "recover-key",
        #[route(DELETE, "/deletedkeys/{name}", operation = "PurgeDeletedKey")]
        Purge { name } = "purge-key",
        #[route(POST, "/keys/{name}/{version}/sign", operation = "sign")]
        Sign { name, version } = "key-sign",
        #[route(POST, "/keys/{name}/{version}/verify", operation = "verify")]
        Verify { name, version } = "key-verify",
        #[route(POST, "/keys/{name}/{version}/wrapkey", operation = "wrapKey")]
        #[route(POST, "/keys/{name}/{version}/wrapKey")]
        Wrap { name, version } = "key-wrap",
        #[route(POST, "/keys/{name}/{version}/unwrapkey", operation = "unwrapKey")]
        #[route(POST, "/keys/{name}/{version}/unwrapKey")]
        Unwrap { name, version } = "key-unwrap",
        #[route(POST, "/keys/{name}/{version}/encrypt", operation = "encrypt")]
        Encrypt { name, version } = "key-encrypt",
        #[route(POST, "/keys/{name}/{version}/decrypt", operation = "decrypt")]
        Decrypt { name, version } = "key-decrypt",
    }
}

/// The permission that a vault grant names for `route`.
pub(crate) fn permission_for(route: KeyRoute<'_>) -> &'static str {
    match route {
        KeyRoute::Create { .. } => "keys/create",
        KeyRoute::Import { .. } => "keys/import",
        KeyRoute::Get { .. } | KeyRoute::GetVersion { .. } | KeyRoute::GetDeleted { .. } => {
            "keys/get"
        }
        KeyRoute::List | KeyRoute::ListVersions { .. } => "keys/list",
        KeyRoute::Update { .. } | KeyRoute::UpdateVersion { .. } => "keys/update",
        KeyRoute::Delete { .. } => "keys/delete",
        KeyRoute::Recover { .. } => "keys/recover",
        KeyRoute::Purge { .. } => "keys/purge",
        KeyRoute::Sign { .. } => "keys/sign",
        KeyRoute::Verify { .. } => "keys/verify",
        KeyRoute::Wrap { .. } => "keys/wrapKey",
        KeyRoute::Unwrap { .. } => "keys/unwrapKey",
        KeyRoute::Encrypt { .. } => "keys/encrypt",
        KeyRoute::Decrypt { .. } => "keys/decrypt",
    }
}

/// Serves the key `route` of an authorized `call` under `configuration`, the vault settings it was
/// authorized with.
pub(crate) fn serve(
    vault: &KeyVault,
    call: &Call<'_>,
    route: KeyRoute<'_>,
    configuration: &Value,
) -> Response {
    match route {
        KeyRoute::Create { name } => create(vault, call, configuration, name),
        KeyRoute::Import { name } => import(vault, call, configuration, name),
        KeyRoute::Get { name } => get(vault, call, configuration, name, None),
        KeyRoute::GetVersion { name, version } => {
            get(vault, call, configuration, name, Some(version))
        }
        KeyRoute::Update { name } => update(vault, call, configuration, name, None),
        KeyRoute::UpdateVersion { name, version } => {
            update(vault, call, configuration, name, Some(version))
        }
        KeyRoute::List => list(vault, call, configuration, None),
        KeyRoute::ListVersions { name } => list(vault, call, configuration, Some(name)),
        KeyRoute::Delete { name } => delete(vault, call, configuration, name),
        KeyRoute::GetDeleted { name } => deleted(vault, call, configuration, name),
        KeyRoute::Recover { name } => recover(vault, call, configuration, name),
        KeyRoute::Purge { name } => purge(vault, configuration, name),
        KeyRoute::Sign { name, version } => operate(vault, call, Operation::Sign, name, version),
        KeyRoute::Verify { name, version } => {
            operate(vault, call, Operation::Verify, name, version)
        }
        KeyRoute::Wrap { name, version } => operate(vault, call, Operation::Wrap, name, version),
        KeyRoute::Unwrap { name, version } => {
            operate(vault, call, Operation::Unwrap, name, version)
        }
        KeyRoute::Encrypt { name, version } => {
            operate(vault, call, Operation::Encrypt, name, version)
        }
        KeyRoute::Decrypt { name, version } => {
            operate(vault, call, Operation::Decrypt, name, version)
        }
    }
}

/// A cryptographic operation with a key.
#[derive(Clone, Copy, Debug)]
enum Operation {
    Sign,
    Verify,
    Wrap,
    Unwrap,
    Encrypt,
    Decrypt,
}

impl Operation {
    /// Every operation a key can permit.
    const ALL: [Self; 6] = [
        Self::Encrypt,
        Self::Decrypt,
        Self::Sign,
        Self::Verify,
        Self::Wrap,
        Self::Unwrap,
    ];

    /// The name that the specification's `JsonWebKeyOperation` gives the operation, which `key_ops`
    /// lists and Azure's refusals use.
    const fn name(self) -> &'static str {
        match self {
            Self::Sign => "sign",
            Self::Verify => "verify",
            Self::Wrap => "wrapKey",
            Self::Unwrap => "unwrapKey",
            Self::Encrypt => "encrypt",
            Self::Decrypt => "decrypt",
        }
    }
}

/// The key vault error body with the status `status`, the code `code` and the message `message`.
fn error(vault: &KeyVault, status: StatusCode, code: &str, message: &str) -> Response {
    vault.response(status, &json!({"error":{"code": code, "message": message}}))
}

/// `404` with the code `KeyNotFound` for `identifier`, a key's name or its name and version, in the
/// words of the recorded `GetKeyNonExisting`, `DeleteKeyNonExisting`, `GetDeletedKeyNonExisting`
/// and `RecoverDeletedKeyNonExisting` exchanges of `Azure.Security.KeyVault.Keys`
/// (Azure/azure-sdk-assets at commit `cc9d54ed836f9129df63e6c73f02aedac8c20d61`).
fn not_found(vault: &KeyVault, identifier: &str) -> Response {
    error(
        vault,
        StatusCode::NOT_FOUND,
        "KeyNotFound",
        &format!(
            "A key with (name/id) {identifier} was not found in this key vault. If you recently deleted this key you may be able to recover it using the correct recovery command. For help resolving this issue, please see https://go.microsoft.com/fwlink/?linkid=2125182"
        ),
    )
}

/// How a request names version `version` of key `name`: the name alone without a version, or with
/// the empty one that a client sends for the latest.
pub(crate) fn identifier(name: &str, version: Option<&str>) -> String {
    match version {
        None | Some("") => name.to_owned(),
        Some(version) => format!("{name}/{version}"),
    }
}

/// Refuses `operation` with a disabled key, or with a key whose `key_ops` don't name it.
///
/// Azure's answer for a disabled key is in its support article on the error
/// (`articles/apollo/16b14503-756a-4048-bbde-89fd051952ea.md` in Azure/SelfHelpContent at commit
/// `1a8c3632f1744628abd9330b85fb9c0251026b0a`), and its answer for an operation that the key
/// doesn't permit is in the .NET client's `sdk/keyvault/TROUBLESHOOTING.md`
/// (Azure/azure-sdk-for-net at commit `beb3c185ad8170f7459f53e51564f755995965d0`).
fn refused(vault: &KeyVault, item: &KeyVersion, operation: Operation) -> Option<Response> {
    let operation = operation.name();
    let (message, code) = if !item.enabled {
        (
            format!("Operation {operation} is not allowed on a disabled key."),
            "KeyDisabled",
        )
    } else if !item.operations.iter().any(|named| named == operation) {
        (
            format!("Operation {operation} is not permitted on this key."),
            "KeyOperationForbidden",
        )
    } else {
        return None;
    };
    Some(vault.response(
        StatusCode::FORBIDDEN,
        &json!({"error":{"code":"Forbidden","message":message,"innererror":{"code":code}}}),
    ))
}

/// `400` with the code `BadParameter`. The specification gives no error for a request this
/// provider can't serve, so the status and code are Azure Double's own, as for an unsupported
/// `api-version`.
fn bad_parameter(vault: &KeyVault, message: &str) -> Response {
    error(vault, StatusCode::BAD_REQUEST, "BadParameter", message)
}

/// Base64url, written without `=` padding and read with or without it.
const BASE64URL: GeneralPurpose = GeneralPurpose::new(
    &alphabet::URL_SAFE,
    GeneralPurposeConfig::new()
        .with_encode_padding(false)
        .with_decode_padding_mode(DecodePaddingMode::Indifferent),
);

fn encode(bytes: &[u8]) -> String {
    BASE64URL.encode(bytes)
}

fn decode(text: &str) -> Option<Vec<u8>> {
    BASE64URL.decode(text).ok()
}

fn without_leading_zeros(bytes: &[u8]) -> Vec<u8> {
    let start = bytes
        .iter()
        .position(|byte| *byte != 0)
        .unwrap_or(bytes.len());
    bytes[start..].to_vec()
}

/// The material of an RSA key from its PKCS #8 document, with the modulus and exponent read from
/// the RFC 8017 `RSAPublicKey`, `SEQUENCE { modulus INTEGER, publicExponent INTEGER }`, that
/// aws-lc-rs encodes as the key pair's public key.
fn rsa_material(pkcs8: Vec<u8>) -> Result<Material, String> {
    let pair = RsaKeyPair::from_pkcs8(&pkcs8).map_err(|error| error.to_string())?;
    let parameters = || {
        let mut sequence = Reader::new(pair.public_key().as_ref()).nested(der::SEQUENCE)?;
        Some((
            sequence.expect(der::INTEGER)?,
            sequence.expect(der::INTEGER)?,
        ))
    };
    let (n, e) = parameters().ok_or_else(|| "The RSA public key isn't valid DER.".to_owned())?;
    let (n, e) = (without_leading_zeros(n), without_leading_zeros(e));
    Ok(Material::Rsa {
        private: Private(pkcs8),
        n,
        e,
    })
}

/// The material of a private key that a certificate's import brings, by its algorithm. The RFC 5208
/// `PrivateKeyInfo` is `SEQUENCE { version, algorithm SEQUENCE { OID, parameters }, key }`.
pub(crate) fn material(pkcs8: Vec<u8>) -> Result<Material, Refusal> {
    const RSA: [u64; 7] = [1, 2, 840, 113_549, 1, 1, 1];
    const EC: [u64; 6] = [1, 2, 840, 10045, 2, 1];
    const P_256: [u64; 7] = [1, 2, 840, 10045, 3, 1, 7];
    let invalid = || Refusal::invalid("The private key isn't an unencrypted PKCS #8 key.");
    let algorithm = |document: &[u8]| {
        let mut key = Reader::new(document).nested(der::SEQUENCE)?;
        key.expect(der::INTEGER)?;
        let mut algorithm = key.nested(der::SEQUENCE)?;
        let name = algorithm.expect(der::OID)?.to_vec();
        let parameters = algorithm
            .optional(der::OID)
            .map(|element| element.content.to_vec());
        Some((name, parameters))
    };
    let (name, parameters) = algorithm(&pkcs8).ok_or_else(invalid)?;
    if name == der::oid_content(&RSA) {
        let material = rsa_material(pkcs8).map_err(|_message| invalid())?;
        return match material.kind() {
            KeyKind::Rsa(2048 | 3072 | 4096) => Ok(material),
            _ => Err(Refusal::unserved(
                "Azure Double serves RSA keys of 2048, 3072 or 4096 bits.",
            )),
        };
    }
    if name != der::oid_content(&EC) {
        return Err(Refusal::invalid(
            "The private key must be an RSA or EC key.",
        ));
    }
    if parameters != Some(der::oid_content(&P_256)) {
        return Err(Refusal::unserved(
            "Azure Double serves elliptic curve keys on P-256.",
        ));
    }
    let pair = EcdsaKeyPair::from_pkcs8(&signature::ECDSA_P256_SHA256_FIXED_SIGNING, &pkcs8)
        .map_err(|_error| invalid())?;
    ec_material(&pair).map_err(|_message| invalid())
}

/// A new key of `kind`, or why there is none.
pub(crate) fn generate(kind: KeyKind) -> Result<Material, String> {
    match kind {
        KeyKind::Rsa(2048) => generate_rsa(KeySize::Rsa2048),
        KeyKind::Rsa(3072) => generate_rsa(KeySize::Rsa3072),
        KeyKind::Rsa(4096) => generate_rsa(KeySize::Rsa4096),
        KeyKind::Rsa(bits) => Err(format!("The vault makes no RSA key of {bits} bits.")),
        KeyKind::Ec => generate_ec(),
    }
}

impl Material {
    /// The type and size of the key.
    pub(crate) fn kind(&self) -> KeyKind {
        match self {
            Self::Rsa { n, .. } => {
                KeyKind::Rsa(u32::try_from(n.len().saturating_mul(8)).unwrap_or(u32::MAX))
            }
            Self::Ec { .. } => KeyKind::Ec,
        }
    }

    /// The private key as a PKCS #8 document.
    pub(crate) fn private_key(&self) -> &[u8] {
        match self {
            Self::Rsa { private, .. } | Self::Ec { private, .. } => &private.0,
        }
    }

    /// The public key as the bits of an X.509 `SubjectPublicKeyInfo`: the RFC 8017 `RSAPublicKey`,
    /// or the uncompressed point.
    pub(crate) fn public(&self) -> Vec<u8> {
        match self {
            Self::Rsa { n, e, .. } => der::sequence(&[&der::unsigned(n), &der::unsigned(e)]),
            Self::Ec { x, y, .. } => [&[4], x.as_slice(), y].concat(),
        }
    }

    /// Signs a SHA-256 digest as an X.509 certificate carries the signature: for an EC key, the
    /// RFC 3279 `Ecdsa-Sig-Value`, `SEQUENCE { r, s }`.
    pub(crate) fn sign_x509(&self, hashed: &[u8]) -> Result<Vec<u8>, String> {
        match self {
            Self::Rsa { .. } => sign(self, "RS256", hashed),
            Self::Ec { .. } => {
                let signed = sign(self, "ES256", hashed)?;
                let (r, s) = signed.split_at(signed.len() / 2);
                Ok(der::sequence(&[&der::unsigned(r), &der::unsigned(s)]))
            }
        }
    }
}

/// A new RSA key of `size`.
fn generate_rsa(size: KeySize) -> Result<Material, String> {
    let pair = RsaKeyPair::generate(size).map_err(|error| error.to_string())?;
    let pkcs8 = AsDer::<Pkcs8V1Der<'_>>::as_der(&pair).map_err(|error| error.to_string())?;
    rsa_material(pkcs8.as_ref().to_vec())
}

/// A new elliptic curve key on P-256. Its public key is the uncompressed point, `0x04` followed by
/// `x` and `y` of 32 bytes each.
fn generate_ec() -> Result<Material, String> {
    let pair = EcdsaKeyPair::generate(&signature::ECDSA_P256_SHA256_FIXED_SIGNING)
        .map_err(|error| error.to_string())?;
    ec_material(&pair)
}

fn ec_material(pair: &EcdsaKeyPair) -> Result<Material, String> {
    let point = pair.public_key().as_ref();
    let (Some(x), Some(y)) = (point.get(1..33), point.get(33..65)) else {
        return Err("The public point isn't uncompressed P-256.".to_owned());
    };
    let (x, y) = (x.to_vec(), y.to_vec());
    let pkcs8 = pair.to_pkcs8v1().map_err(|error| error.to_string())?;
    Ok(Material::Ec {
        private: Private(pkcs8.as_ref().to_vec()),
        x,
        y,
    })
}

/// Refuses a create, import or update whose body `input` asks for a key feature that Azure Double
/// doesn't serve, because a success would say that the key has it. The specification names the
/// hardware flag of an import `Hsm`, and `Azure.Security.KeyVault.Keys` 4.11.0 writes `hsm`
/// (`ImportKeyOptions.cs#L17`).
fn unserved_option(vault: &KeyVault, input: &Value) -> Option<Response> {
    let attributes = &input["attributes"];
    let set = |value: &Value| !matches!(value, Value::Null | Value::Bool(false));
    let message = if !input["release_policy"].is_null() {
        "Azure Double doesn't serve release_policy."
    } else if set(&attributes["exportable"]) {
        "Azure Double doesn't serve exportable keys."
    } else if !attributes["external_key"].is_null() {
        "Azure Double doesn't serve external_key."
    } else if set(&input["Hsm"]) || set(&input["hsm"]) {
        "Azure Double doesn't serve HSM-protected keys."
    } else if !matches!(input["public_exponent"].as_u64(), Some(65537))
        && !input["public_exponent"].is_null()
    {
        "Azure Double creates RSA keys with the public exponent 65537."
    } else if !input["crv"].is_null() && input["kty"] == "RSA" {
        "An RSA key has no crv."
    } else if !input["key_size"].is_null()
        && input["key_size"].as_u64() != Some(256)
        && input["kty"] == "EC"
    {
        "Azure Double creates elliptic curve keys of 256 bits."
    } else {
        return None;
    };
    Some(bad_parameter(vault, message))
}

/// The material that a `CreateKey` request body `input` asks for, or the `400` that refuses it.
/// The specification's `KeyCreateParameters` describes `key_size` as "For example: 2048, 3072, or
/// 4096 for RSA". Without `key_size` an RSA key has 2048 bits, and without `crv` an elliptic curve
/// key is on P-256, which is Azure Double's choice.
fn requested_material(vault: &KeyVault, input: &Value) -> Result<Material, Response> {
    let generated = match input["kty"].as_str() {
        Some("RSA") => {
            let size = match (&input["key_size"], input["key_size"].as_u64()) {
                (Value::Null, _) | (_, Some(2048)) => KeySize::Rsa2048,
                (_, Some(3072)) => KeySize::Rsa3072,
                (_, Some(4096)) => KeySize::Rsa4096,
                _ => {
                    return Err(bad_parameter(
                        vault,
                        "Azure Double creates RSA keys of 2048, 3072 or 4096 bits.",
                    ));
                }
            };
            generate_rsa(size)
        }
        Some("EC") => match (&input["crv"], input["crv"].as_str()) {
            (Value::Null, _) | (_, Some("P-256")) => generate_ec(),
            _ => {
                return Err(bad_parameter(
                    vault,
                    "Azure Double creates elliptic curve keys on P-256.",
                ));
            }
        },
        _ => {
            return Err(bad_parameter(
                vault,
                "Azure Double creates keys of the type RSA or EC.",
            ));
        }
    };
    generated.map_err(|message| {
        error(
            vault,
            StatusCode::INTERNAL_SERVER_ERROR,
            "InternalError",
            &message,
        )
    })
}

/// The material of the RSA JSON Web Key `jwk` that an `ImportKey` request carries, with its
/// private parameters, or the `400` that refuses it.
fn imported_material(vault: &KeyVault, jwk: &Value) -> Result<Material, Response> {
    if jwk["kty"].as_str() != Some("RSA") {
        return Err(bad_parameter(vault, "Azure Double imports RSA keys."));
    }
    if !jwk["key_hsm"].is_null() {
        return Err(bad_parameter(
            vault,
            "Azure Double doesn't serve HSM-protected keys.",
        ));
    }
    let part = |field: &str| jwk[field].as_str().and_then(decode);
    let (
        Some(modulus),
        Some(exponent),
        Some(private_exponent),
        Some(first_prime),
        Some(second_prime),
        Some(first_remainder),
        Some(second_remainder),
        Some(coefficient),
    ) = (
        part("n"),
        part("e"),
        part("d"),
        part("p"),
        part("q"),
        part("dp"),
        part("dq"),
        part("qi"),
    )
    else {
        return Err(bad_parameter(
            vault,
            "An imported RSA key needs n, e, d, p, q, dp, dq and qi.",
        ));
    };
    let modulus = without_leading_zeros(&modulus);
    let exponent = without_leading_zeros(&exponent);
    if !matches!(modulus.len(), 256 | 384 | 512) {
        return Err(bad_parameter(
            vault,
            "Azure Double imports RSA keys of 2048, 3072 or 4096 bits.",
        ));
    }
    if exponent != [1, 0, 1] {
        return Err(bad_parameter(
            vault,
            "Azure Double imports RSA keys with the public exponent 65537.",
        ));
    }
    let components = KeyPairComponents {
        public_key: PublicKeyComponents {
            n: modulus.as_slice(),
            e: exponent.as_slice(),
        },
        d: private_exponent.as_slice(),
        p: first_prime.as_slice(),
        q: second_prime.as_slice(),
        dP: first_remainder.as_slice(),
        dQ: second_remainder.as_slice(),
        qInv: coefficient.as_slice(),
    };
    let invalid = || bad_parameter(vault, "The imported key isn't a valid RSA private key.");
    let pair = RsaKeyPair::from_components(&components).map_err(|_error| invalid())?;
    let pkcs8 = AsDer::<Pkcs8V1Der<'_>>::as_der(&pair).map_err(|_error| invalid())?;
    rsa_material(pkcs8.as_ref().to_vec()).map_err(|_error| invalid())
}

/// The permitted operations a request names in `value`, its `key_ops`, or `None` when it has none.
/// Anything but a list of the operations Azure Double serves is refused, so that a mistake in it
/// can't leave the key with other operations than the request meant.
fn operations(vault: &KeyVault, value: Option<&Value>) -> Result<Option<Vec<String>>, Response> {
    let Some(value) = value.filter(|value| !value.is_null()) else {
        return Ok(None);
    };
    value
        .as_array()
        .and_then(|operations| {
            operations
                .iter()
                .map(|operation| {
                    Operation::ALL
                        .into_iter()
                        .map(Operation::name)
                        .find(|name| operation.as_str() == Some(name))
                        .map(str::to_owned)
                })
                .collect::<Option<Vec<_>>>()
        })
        .map(Some)
        .ok_or_else(|| {
            bad_parameter(
                vault,
                "key_ops must be a list of encrypt, decrypt, sign, verify, wrapKey or unwrapKey.",
            )
        })
}

/// The operations that a key of `material` permits when the request names none, as the recorded
/// `CreateRsaKey` and `CreateEcKey` exchanges show.
fn default_operations(material: &Material) -> Vec<String> {
    let operations: &[Operation] = match material {
        Material::Rsa { .. } => &[
            Operation::Encrypt,
            Operation::Decrypt,
            Operation::Sign,
            Operation::Verify,
            Operation::Wrap,
            Operation::Unwrap,
        ],
        Material::Ec { .. } => &[Operation::Sign, Operation::Verify],
    };
    operations
        .iter()
        .map(|operation| operation.name().to_owned())
        .collect()
}

/// A new version from a request body's `attributes` and `tags`, with `material` and `operations`.
/// Without `operations`, or with an empty list, as the recorded `CreateEcKey` exchange sends, the
/// key permits the default ones.
fn version(
    vault: &KeyVault,
    input: &Value,
    material: Material,
    operations: Option<Vec<String>>,
) -> KeyVersion {
    let attributes = &input["attributes"];
    let now = vault.now();
    KeyVersion {
        version: vault.version_identifier(),
        operations: operations
            .filter(|operations| !operations.is_empty())
            .unwrap_or_else(|| default_operations(&material)),
        material,
        enabled: attributes["enabled"].as_bool().unwrap_or(true),
        not_before: attributes["nbf"].as_i64(),
        expires: attributes["exp"].as_i64(),
        created: now,
        updated: now,
        tags: KeyVault::tags(input.get("tags")),
    }
}

/// The key ID of version `version` of key `name`: `{vault-uri}/keys/{name}/{version}`.
fn key_id(vault: &KeyVault, call: &Call<'_>, name: &str, version: &str) -> String {
    format!("{}keys/{name}/{version}", vault.origin(call))
}

/// The `KeyAttributes` of `item`. The recorded exchanges show `key_size` for an RSA key only, and
/// `exportable` and `hsmPlatform` with these values for a key that the vault's software protects.
fn attributes(configuration: &Value, item: &KeyVersion, managed: bool) -> Value {
    let mut attributes = Map::new();
    attributes.insert("enabled".to_owned(), json!(item.enabled));
    if let Material::Rsa { n, .. } = &item.material {
        attributes.insert("key_size".to_owned(), json!(n.len() * 8));
    }
    if let Some(not_before) = item.not_before {
        attributes.insert("nbf".to_owned(), json!(not_before));
    }
    if let Some(expires) = item.expires {
        attributes.insert("exp".to_owned(), json!(expires));
    }
    attributes.insert("created".to_owned(), json!(item.created));
    attributes.insert("updated".to_owned(), json!(item.updated));
    attributes.insert(
        "recoveryLevel".to_owned(),
        json!(KeyVault::recovery_level(configuration)),
    );
    attributes.insert("recoverableDays".to_owned(), json!(RETENTION_DAYS));
    if !managed {
        attributes.insert("exportable".to_owned(), json!(false));
    }
    attributes.insert("hsmPlatform".to_owned(), json!("0"));
    Value::Object(attributes)
}

/// The `KeyBundle` of version `item` of key `name`: its public JSON Web Key, attributes and tags.
fn bundle(
    vault: &KeyVault,
    call: &Call<'_>,
    configuration: &Value,
    owner: &Key,
    item: &KeyVersion,
) -> Map<String, Value> {
    let mut key = Map::new();
    key.insert(
        "kid".to_owned(),
        json!(key_id(vault, call, &owner.name, &item.version)),
    );
    match &item.material {
        Material::Rsa { n, e, .. } => {
            key.insert("kty".to_owned(), json!("RSA"));
            key.insert("n".to_owned(), json!(encode(n)));
            key.insert("e".to_owned(), json!(encode(e)));
        }
        Material::Ec { x, y, .. } => {
            key.insert("kty".to_owned(), json!("EC"));
            key.insert("crv".to_owned(), json!("P-256"));
            key.insert("x".to_owned(), json!(encode(x)));
            key.insert("y".to_owned(), json!(encode(y)));
        }
    }
    key.insert("key_ops".to_owned(), json!(item.operations));
    let mut bundle = Map::new();
    bundle.insert("key".to_owned(), Value::Object(key));
    bundle.insert(
        "attributes".to_owned(),
        attributes(configuration, item, owner.managed),
    );
    if !item.tags.is_empty() {
        bundle.insert("tags".to_owned(), json!(item.tags));
    }
    if owner.managed {
        bundle.insert("managed".to_owned(), json!(true));
    }
    bundle
}

/// The `DeletedKeyBundle` of key `key`, whose latest version the bundle shows.
fn deleted_bundle(
    vault: &KeyVault,
    call: &Call<'_>,
    configuration: &Value,
    key: &Key,
    deleted_date: i64,
    scheduled_purge_date: i64,
) -> Option<Value> {
    let latest = key.versions.last()?;
    let mut item = bundle(vault, call, configuration, key, latest);
    item.insert(
        "recoveryId".to_owned(),
        json!(format!("{}deletedkeys/{}", vault.origin(call), key.name)),
    );
    item.insert("deletedDate".to_owned(), json!(deleted_date));
    item.insert("scheduledPurgeDate".to_owned(), json!(scheduled_purge_date));
    Some(Value::Object(item))
}

/// The `KeyItem` of version `item` of key `name`. `GetKeys` lists each key's `kid` without a
/// version, as the specification's `GetKeys-example.json` shows, and `GetKeyVersions` lists each
/// version's `kid`.
fn list_item(
    vault: &KeyVault,
    call: &Call<'_>,
    configuration: &Value,
    key: &Key,
    item: &KeyVersion,
    versioned: bool,
) -> Value {
    let kid = if versioned {
        key_id(vault, call, &key.name, &item.version)
    } else {
        format!("{}keys/{}", vault.origin(call), key.name)
    };
    let mut listed = Map::new();
    listed.insert("kid".to_owned(), json!(kid));
    listed.insert(
        "attributes".to_owned(),
        attributes(configuration, item, key.managed),
    );
    if !item.tags.is_empty() {
        listed.insert("tags".to_owned(), json!(item.tags));
    }
    if key.managed {
        listed.insert("managed".to_owned(), json!(true));
    }
    Value::Object(listed)
}

/// The live key `name`, if the vault holds one.
fn live(vault: &KeyVault, name: &str) -> Option<Key> {
    vault
        .keys
        .get(&KeyVault::stored(name))
        .and_then(|entry| match &*entry.value {
            KeyState::Live(key) => Some(key.clone()),
            KeyState::Deleted { .. } => None,
            KeyState::Certificate => managed::key(vault, name),
        })
}

/// `409` for a name whose key is deleted but recoverable, as the vault answers for a secret.
fn recoverable_conflict(vault: &KeyVault) -> Response {
    vault.response(
        StatusCode::CONFLICT,
        &json!({"error":{"code":"Conflict","message":"The key is currently in a deleted but recoverable state, and its name cannot be reused; in this state, the key can only be recovered or purged.","innererror":{"code":"ObjectIsDeletedButRecoverable"}}}),
    )
}

/// Adds `item` as the newest version of key `name`, creating the key when the vault holds none.
fn add_version(
    vault: &KeyVault,
    call: &Call<'_>,
    configuration: &Value,
    name: &str,
    item: &KeyVersion,
) -> Response {
    loop {
        let entry = vault.keys.get(&KeyVault::stored(name));
        let mut key = match entry.as_ref().map(|entry| &*entry.value) {
            Some(KeyState::Live(key)) => key.clone(),
            Some(KeyState::Deleted { .. }) => return recoverable_conflict(vault),
            Some(KeyState::Certificate) => return managed::refused(vault, "key", name, "create"),
            None => Key {
                name: name.to_owned(),
                versions: Vec::new(),
                managed: false,
            },
        };
        let precondition = entry.as_ref().map_or(Precondition::Absent, |entry| {
            Precondition::Matches(entry.version)
        });
        key.versions.push(item.clone());
        if vault
            .keys
            .put(
                &KeyVault::stored(name),
                KeyState::Live(key.clone()),
                precondition,
            )
            .is_err()
        {
            continue;
        }
        return vault.response(
            StatusCode::OK,
            &Value::Object(bundle(vault, call, configuration, &key, item)),
        );
    }
}

/// Refuses a key name outside the pattern the specification's `CreateKey` and `ImportKey` require
/// of `key-name`, `^[0-9a-zA-Z-]+$`.
fn invalid_name(vault: &KeyVault, name: &str) -> Option<Response> {
    (!KeyVault::valid_secret_name(name)).then(|| {
        bad_parameter(
            vault,
            "'keyName' does not match expected pattern '^[0-9a-zA-Z-]+$'.",
        )
    })
}

fn create(vault: &KeyVault, call: &Call<'_>, configuration: &Value, name: &str) -> Response {
    let input = match vault.input(call, "create-key") {
        Ok(input) => input,
        Err(response) => return response,
    };
    if let Some(response) = invalid_name(vault, name) {
        return response;
    }
    let operations = match operations(vault, input.get("key_ops")) {
        Ok(operations) => operations,
        Err(response) => return response,
    };
    if let Some(response) = unserved_option(vault, &input) {
        return response;
    }
    let material = match requested_material(vault, &input) {
        Ok(material) => material,
        Err(response) => return response,
    };
    let item = version(vault, &input, material, operations);
    add_version(vault, call, configuration, name, &item)
}

fn import(vault: &KeyVault, call: &Call<'_>, configuration: &Value, name: &str) -> Response {
    let input = match vault.input(call, "import-key") {
        Ok(input) => input,
        Err(response) => return response,
    };
    if let Some(response) = invalid_name(vault, name) {
        return response;
    }
    let jwk = &input["key"];
    let operations = match operations(vault, jwk.get("key_ops")) {
        Ok(operations) => operations,
        Err(response) => return response,
    };
    if let Some(response) = unserved_option(vault, &input) {
        return response;
    }
    let material = match imported_material(vault, jwk) {
        Ok(material) => material,
        Err(response) => return response,
    };
    let item = version(vault, &input, material, operations);
    add_version(vault, call, configuration, name, &item)
}

/// The version `version` of `key`, or its latest version when `version` is `None` or empty, as a
/// client that sends the empty segment asks for.
fn find<'a>(key: &'a Key, version: Option<&str>) -> Option<&'a KeyVersion> {
    match version.filter(|version| !version.is_empty()) {
        Some(version) => key
            .versions
            .iter()
            .find(|item| item.version.eq_ignore_ascii_case(version)),
        None => key.versions.last(),
    }
}

fn get(
    vault: &KeyVault,
    call: &Call<'_>,
    configuration: &Value,
    name: &str,
    version: Option<&str>,
) -> Response {
    let Some(key) = live(vault, name) else {
        return not_found(vault, &identifier(name, version));
    };
    let Some(item) = find(&key, version) else {
        return not_found(vault, &identifier(name, version));
    };
    vault.response(
        StatusCode::OK,
        &Value::Object(bundle(vault, call, configuration, &key, item)),
    )
}

/// Changes the permitted operations, attributes and tags that the request names, and keeps the
/// rest, on the version the path names or else the latest one. An empty `key_ops` is refused,
/// because no source says whether Azure removes every operation or keeps them.
fn update(
    vault: &KeyVault,
    call: &Call<'_>,
    configuration: &Value,
    name: &str,
    version: Option<&str>,
) -> Response {
    let input = match vault.input(call, "update-key") {
        Ok(input) => input,
        Err(response) => return response,
    };
    let operations = match operations(vault, input.get("key_ops")) {
        Ok(operations) => operations,
        Err(response) => return response,
    };
    if operations.as_ref().is_some_and(Vec::is_empty) {
        return bad_parameter(vault, "An update's key_ops must name an operation.");
    }
    if let Some(response) = unserved_option(vault, &input) {
        return response;
    }
    let missing = || not_found(vault, &identifier(name, version));
    loop {
        let Some(entry) = vault.keys.get(&KeyVault::stored(name)) else {
            return missing();
        };
        let mut key = match &*entry.value {
            KeyState::Live(key) => key.clone(),
            KeyState::Deleted { .. } => return missing(),
            KeyState::Certificate => return managed::refused(vault, "key", name, "update"),
        };
        let found = match version.filter(|version| !version.is_empty()) {
            Some(version) => key
                .versions
                .iter_mut()
                .find(|item| item.version.eq_ignore_ascii_case(version)),
            None => key.versions.last_mut(),
        };
        let Some(item) = found else {
            return missing();
        };
        if let Some(operations) = &operations {
            item.operations.clone_from(operations);
        }
        let attributes = &input["attributes"];
        if let Some(enabled) = attributes["enabled"].as_bool() {
            item.enabled = enabled;
        }
        if let Some(not_before) = attributes["nbf"].as_i64() {
            item.not_before = Some(not_before);
        }
        if let Some(expires) = attributes["exp"].as_i64() {
            item.expires = Some(expires);
        }
        if let Some(tags) = input.get("tags").filter(|tags| tags.is_object()) {
            item.tags = KeyVault::tags(Some(tags));
        }
        item.updated = vault.now();
        let updated = item.clone();
        if vault
            .keys
            .put(
                &KeyVault::stored(name),
                KeyState::Live(key.clone()),
                Precondition::Matches(entry.version),
            )
            .is_err()
        {
            continue;
        }
        return vault.response(
            StatusCode::OK,
            &Value::Object(bundle(vault, call, configuration, &key, &updated)),
        );
    }
}

/// Lists the live keys, each by its latest version, or the versions of key `name`. A key the vault
/// doesn't hold has no versions, as the recorded `GetPropertiesOfKeyVersionsNonExisting` exchange
/// shows with `200` and an empty `value`.
fn list(vault: &KeyVault, call: &Call<'_>, configuration: &Value, name: Option<&str>) -> Response {
    let items = vault
        .keys
        .snapshot()
        .iter()
        .flat_map(|(stored, _)| {
            if name.is_some_and(|name| !stored.eq_ignore_ascii_case(name)) {
                return Vec::new();
            }
            let Some(key) = live(vault, stored) else {
                return Vec::new();
            };
            match name {
                Some(_) => key
                    .versions
                    .iter()
                    .map(|item| list_item(vault, call, configuration, &key, item, true))
                    .collect::<Vec<_>>(),
                None => key
                    .versions
                    .last()
                    .map(|item| vec![list_item(vault, call, configuration, &key, item, false)])
                    .unwrap_or_default(),
            }
        })
        .collect();
    paging::page(vault, call, items)
}

/// Replaces the live key with its deleted state in one compare-and-swap, which completes the
/// deletion at once.
fn delete(vault: &KeyVault, call: &Call<'_>, configuration: &Value, name: &str) -> Response {
    loop {
        let Some(entry) = vault.keys.get(&KeyVault::stored(name)) else {
            return not_found(vault, name);
        };
        let key = match &*entry.value {
            KeyState::Live(key) => key.clone(),
            KeyState::Deleted { .. } => return not_found(vault, name),
            KeyState::Certificate => return managed::refused(vault, "key", name, "delete"),
        };
        let deleted_date = vault.now();
        let scheduled_purge_date = deleted_date.saturating_add_unsigned(RETENTION_DAYS * 86_400);
        let Some(body) = deleted_bundle(
            vault,
            call,
            configuration,
            &key,
            deleted_date,
            scheduled_purge_date,
        ) else {
            return not_found(vault, name);
        };
        let state = KeyState::Deleted {
            key,
            deleted_date,
            scheduled_purge_date,
        };
        if vault
            .keys
            .put(
                &KeyVault::stored(name),
                state,
                Precondition::Matches(entry.version),
            )
            .is_ok()
        {
            return vault.response(StatusCode::OK, &body);
        }
    }
}

fn deleted(vault: &KeyVault, call: &Call<'_>, configuration: &Value, name: &str) -> Response {
    let body = vault
        .keys
        .get(&KeyVault::stored(name))
        .and_then(|entry| match &*entry.value {
            KeyState::Deleted {
                key,
                deleted_date,
                scheduled_purge_date,
            } => deleted_bundle(
                vault,
                call,
                configuration,
                key,
                *deleted_date,
                *scheduled_purge_date,
            ),
            KeyState::Live(_) | KeyState::Certificate => None,
        });
    match body {
        Some(body) => vault.response(StatusCode::OK, &body),
        None => not_found(vault, name),
    }
}

/// Makes the deleted key `name` live again with all its versions, and returns its latest version.
fn recover(vault: &KeyVault, call: &Call<'_>, configuration: &Value, name: &str) -> Response {
    loop {
        let Some(entry) = vault.keys.get(&KeyVault::stored(name)) else {
            return not_found(vault, name);
        };
        let key = match &*entry.value {
            KeyState::Deleted { key, .. } => key.clone(),
            KeyState::Live(_) => return not_found(vault, name),
            KeyState::Certificate => return managed::refused(vault, "key", name, "recover"),
        };
        let Some(latest) = key.versions.last().cloned() else {
            return not_found(vault, name);
        };
        if vault
            .keys
            .put(
                &KeyVault::stored(name),
                KeyState::Live(key.clone()),
                Precondition::Matches(entry.version),
            )
            .is_err()
        {
            continue;
        }
        return vault.response(
            StatusCode::OK,
            &Value::Object(bundle(vault, call, configuration, &key, &latest)),
        );
    }
}

/// Purges the deleted key `name`, unless the vault's purge protection keeps it.
fn purge(vault: &KeyVault, configuration: &Value, name: &str) -> Response {
    if configuration["purgeProtection"].as_bool() == Some(true) {
        return error(
            vault,
            StatusCode::FORBIDDEN,
            "Forbidden",
            "Purge protection is enabled.",
        );
    }
    loop {
        let Some(entry) = vault.keys.get(&KeyVault::stored(name)) else {
            return not_found(vault, name);
        };
        match &*entry.value {
            KeyState::Deleted { .. } => {}
            KeyState::Live(_) => return not_found(vault, name),
            KeyState::Certificate => return managed::refused(vault, "key", name, "purge"),
        }
        if vault
            .keys
            .delete(
                &KeyVault::stored(name),
                Precondition::Matches(entry.version),
            )
            .is_ok()
        {
            return KeyVault::empty(StatusCode::NO_CONTENT);
        }
    }
}

/// The SHA-256 digest `hashed`, as the `RS256` and `ES256` signatures sign it.
fn sha256(hashed: &[u8]) -> Result<Digest, String> {
    Digest::import_less_safe(hashed, &digest::SHA256)
        .map_err(|_error| "The digest isn't a SHA-256 digest of 32 bytes.".to_owned())
}

fn unsupported(algorithm: &str) -> String {
    format!("Azure Double doesn't perform {algorithm} with this key.")
}

/// Signs the digest `hashed` with `RS256` on an RSA key or `ES256` on a P-256 key. `RS256` is
/// RSASSA-PKCS1-v1_5 with SHA-256, and `ES256` gives the 64-byte `r` and `s`, as RFC 7518, section
/// 3.4, defines a JSON Web Signature.
fn sign(material: &Material, algorithm: &str, hashed: &[u8]) -> Result<Vec<u8>, String> {
    match (material, algorithm) {
        (Material::Rsa { private, .. }, "RS256") => {
            let pair = RsaKeyPair::from_pkcs8(&private.0).map_err(|error| error.to_string())?;
            let mut signed = vec![0; pair.public_modulus_len()];
            pair.sign_digest(&signature::RSA_PKCS1_SHA256, &sha256(hashed)?, &mut signed)
                .map_err(|error| error.to_string())?;
            Ok(signed)
        }
        (Material::Ec { private, .. }, "ES256") => {
            let pair =
                EcdsaKeyPair::from_pkcs8(&signature::ECDSA_P256_SHA256_FIXED_SIGNING, &private.0)
                    .map_err(|error| error.to_string())?;
            let signed = pair
                .sign_digest(&sha256(hashed)?)
                .map_err(|error| error.to_string())?;
            Ok(signed.as_ref().to_vec())
        }
        _ => Err(unsupported(algorithm)),
    }
}

/// Whether `signed` is a signature of the digest `hashed` by the key. An `RS256` signature is
/// deterministic, so it verifies when the key's own signature of the digest is the same bytes.
fn verify(
    material: &Material,
    algorithm: &str,
    hashed: &[u8],
    signed: &[u8],
) -> Result<bool, String> {
    match (material, algorithm) {
        (Material::Rsa { .. }, "RS256") => Ok(sign(material, algorithm, hashed)? == signed),
        (Material::Ec { x, y, .. }, "ES256") => {
            let mut point = Vec::with_capacity(1 + x.len() + y.len());
            point.push(4);
            point.extend_from_slice(x);
            point.extend_from_slice(y);
            let public =
                UnparsedPublicKey::new(&signature::ECDSA_P256_SHA256_FIXED, point.as_slice());
            Ok(public.verify_digest(&sha256(hashed)?, signed).is_ok())
        }
        _ => Err(unsupported(algorithm)),
    }
}

/// Encrypts `plaintext` with `RSA-OAEP`, which RFC 7518, section 4.3, defines as RSAES-OAEP with
/// SHA-1 and MGF1 with SHA-1. `wrapKey` wraps a key the same way.
fn encrypt(material: &Material, algorithm: &str, plaintext: &[u8]) -> Result<Vec<u8>, String> {
    let (Material::Rsa { private, .. }, "RSA-OAEP") = (material, algorithm) else {
        return Err(unsupported(algorithm));
    };
    let key = PrivateDecryptingKey::from_pkcs8(&private.0).map_err(|error| error.to_string())?;
    let public =
        OaepPublicEncryptingKey::new(key.public_key()).map_err(|error| error.to_string())?;
    let mut ciphertext = vec![0; public.ciphertext_size()];
    let written = public
        .encrypt(&OAEP_SHA1_MGF1SHA1, plaintext, &mut ciphertext, None)
        .map_err(|_error| "The plaintext is too long for this key.".to_owned())?
        .len();
    ciphertext.truncate(written);
    Ok(ciphertext)
}

/// Decrypts `ciphertext` that `RSA-OAEP` encrypted. `unwrapKey` unwraps a key the same way.
fn decrypt(material: &Material, algorithm: &str, ciphertext: &[u8]) -> Result<Vec<u8>, String> {
    let (Material::Rsa { private, .. }, "RSA-OAEP") = (material, algorithm) else {
        return Err(unsupported(algorithm));
    };
    let key = PrivateDecryptingKey::from_pkcs8(&private.0).map_err(|error| error.to_string())?;
    let key = OaepPrivateDecryptingKey::new(key).map_err(|error| error.to_string())?;
    let mut plaintext = vec![0; key.min_output_size()];
    let written = key
        .decrypt(&OAEP_SHA1_MGF1SHA1, ciphertext, &mut plaintext, None)
        .map_err(|_error| "The value isn't a ciphertext of this key.".to_owned())?
        .len();
    plaintext.truncate(written);
    Ok(plaintext)
}

/// Runs `operation` with version `version` of key `name`. The body's `alg` names the algorithm and
/// `value` holds the base64url input; `verify` also sends the `digest`. The result is the
/// specification's `KeyOperationResult` with the versioned `kid`, or `KeyVerifyResult` for
/// `verify`.
fn operate(
    vault: &KeyVault,
    call: &Call<'_>,
    operation: Operation,
    name: &str,
    version: &str,
) -> Response {
    let input = match vault.input(call, operation.name()) {
        Ok(input) => input,
        Err(response) => return response,
    };
    let Some(key) = live(vault, name) else {
        return not_found(vault, &identifier(name, Some(version)));
    };
    let Some(item) = find(&key, Some(version)) else {
        return not_found(vault, &identifier(name, Some(version)));
    };
    if let Some(response) = refused(vault, item, operation) {
        return response;
    }
    let Some(algorithm) = input["alg"].as_str() else {
        return bad_parameter(vault, "The request needs alg.");
    };
    let Some(value) = input["value"].as_str().and_then(decode) else {
        return bad_parameter(vault, "The request needs value, as base64url.");
    };
    let result = match operation {
        Operation::Sign => sign(&item.material, algorithm, &value),
        Operation::Wrap | Operation::Encrypt => encrypt(&item.material, algorithm, &value),
        Operation::Unwrap | Operation::Decrypt => decrypt(&item.material, algorithm, &value),
        Operation::Verify => {
            let Some(hashed) = input["digest"].as_str().and_then(decode) else {
                return bad_parameter(vault, "The request needs digest, as base64url.");
            };
            return match verify(&item.material, algorithm, &hashed, &value) {
                Ok(valid) => vault.response(StatusCode::OK, &json!({"value": valid})),
                Err(message) => bad_parameter(vault, &message),
            };
        }
    };
    match result {
        Ok(bytes) => vault.response(
            StatusCode::OK,
            &json!({"kid": key_id(vault, call, &key.name, &item.version), "value": encode(&bytes)}),
        ),
        Err(message) => bad_parameter(vault, &message),
    }
}
