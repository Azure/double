//! The key and the secret that each issued version of a certificate is, read from the certificate.

use azure_double_provider::{Response, http::StatusCode};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::json;

use super::state::{self, Certificate, CertificateVersion};
use super::{CertificateState, ContentType, error, pkcs12, x509};
use crate::keys::{Key, KeyVersion, Material};
use crate::{KeyVault, Secret, SecretVersion};

fn live(vault: &KeyVault, name: &str) -> Option<Certificate> {
    match state::settled(vault, name)? {
        CertificateState::Live(certificate) => Some(certificate),
        CertificateState::Deleted { .. } => None,
    }
}

/// The key of the live certificate `name`, once a version is issued.
pub(crate) fn key(vault: &KeyVault, name: &str) -> Option<Key> {
    let certificate = live(vault, name)?;
    certificate.issued()?;
    Some(Key {
        managed: true,
        versions: certificate
            .versions()
            .filter(|item| item.issued())
            .map(|item| KeyVersion {
                version: item.version.clone(),
                material: item.material.clone(),
                operations: item.operations.clone(),
                enabled: item.enabled,
                not_before: Some(item.not_before),
                expires: Some(item.expires),
                created: item.created,
                updated: item.updated,
                tags: item.tags.clone(),
            })
            .collect(),
        name: certificate.name,
    })
}

/// The secret of the live certificate `name`, once a version is issued. Its values are empty
/// unless `values` asks for them, because a list doesn't show them.
pub(crate) fn secret(vault: &KeyVault, name: &str, values: bool) -> Option<Secret> {
    let certificate = live(vault, name)?;
    certificate.issued()?;
    Some(Secret {
        managed: true,
        versions: certificate
            .versions()
            .filter(|item| item.issued())
            .map(|item| SecretVersion {
                version: item.version.clone(),
                value: if values { value(item) } else { String::new() },
                content_type: Some(item.content_type.name().to_owned()),
                enabled: item.enabled,
                not_before: Some(item.not_before),
                expires: Some(item.expires),
                created: item.created,
                updated: item.updated,
                tags: item.tags.clone(),
            })
            .collect(),
        name: certificate.name,
    })
}

/// The certificate and its chain in the version's content type, with the private key when it is
/// exportable. The recorded exchanges put an RSA key before the certificates and an EC key after
/// them.
fn value(item: &CertificateVersion) -> String {
    let key = item.exportable.then(|| item.material.private_key());
    match item.content_type {
        ContentType::Pkcs12 => STANDARD.encode(pkcs12::encode(
            &item.certificates,
            key,
            item.version.as_bytes(),
        )),
        ContentType::Pem => {
            let certificates: String = item
                .certificates
                .iter()
                .map(|certificate| x509::pem("CERTIFICATE", certificate))
                .collect();
            let key = key.map_or_else(String::new, |key| x509::pem("PRIVATE KEY", key));
            match item.material {
                Material::Rsa { .. } => key + &certificates,
                Material::Ec { .. } => certificates + &key,
            }
        }
    }
}

/// Refuses `operation` on the `kind`, a key or a secret, whose name a certificate holds.
pub(crate) fn refused(vault: &KeyVault, kind: &str, name: &str, operation: &str) -> Response {
    match state::settled(vault, name) {
        Some(CertificateState::Live(_)) => error(
            vault,
            StatusCode::FORBIDDEN,
            "Forbidden",
            &format!(
                "Operation {operation} is not allowed on a {kind} that a certificate manages."
            ),
        ),
        Some(CertificateState::Deleted { .. }) => deleted(vault),
        None => taken(vault),
    }
}

/// `409` for a name whose certificate is deleted but recoverable, as the vault answers for a
/// secret.
pub(super) fn deleted(vault: &KeyVault) -> Response {
    vault.response(
        StatusCode::CONFLICT,
        &json!({"error":{"code":"Conflict","message":"The certificate is currently in a deleted but recoverable state, and its name cannot be reused; in this state, the certificate can only be recovered or purged.","innererror":{"code":"ObjectIsDeletedButRecoverable"}}}),
    )
}

/// `409` for a name that another object in the vault has.
pub(super) fn taken(vault: &KeyVault) -> Response {
    error(
        vault,
        StatusCode::CONFLICT,
        "Conflict",
        "The name is already in use by a key, a secret or a certificate in this key vault.",
    )
}
