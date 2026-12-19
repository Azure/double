//! ECDSA P-256 keys that sign certificates through ring.

use std::fmt;
use std::sync::Arc;

use rcgen::{PKCS_ECDSA_P256_SHA256, PublicKeyData, SignatureAlgorithm, SigningKey};
use ring::digest::{SHA256, digest};
use ring::rand::{SecureRandom as _, SystemRandom};
use ring::signature::{ECDSA_P256_SHA256_ASN1_SIGNING, EcdsaKeyPair, KeyPair as _};
use rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};

/// The length of a key identifier: the first 160 bits of the SHA-256 hash of the public key, as
/// RFC 7093 section 2 method 1 describes.
const KEY_IDENTIFIER_LENGTH: usize = 20;

/// Bytes from the operating system's random source.
#[expect(
    clippy::disallowed_methods,
    reason = "keys and secrets come from the operating system's random source, never a seeded one"
)]
pub(crate) fn random_bytes<const N: usize>() -> Result<[u8; N], rcgen::Error> {
    let mut bytes = [0; N];
    SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|ring::error::Unspecified| rcgen::Error::RingUnspecified)?;
    Ok(bytes)
}

/// An ECDSA P-256 key pair. Its private key comes from the operating system's random source.
pub(crate) struct EcdsaKey {
    pair: EcdsaKeyPair,
    pkcs8: Vec<u8>,
    random: SystemRandom,
}

impl EcdsaKey {
    /// Generates a key pair from the operating system's random source.
    #[expect(
        clippy::disallowed_methods,
        reason = "keys and secrets come from the operating system's random source, never a seeded one"
    )]
    pub(crate) fn generate() -> Result<Self, rcgen::Error> {
        let random = SystemRandom::new();
        let pkcs8 = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, &random)
            .map_err(|ring::error::Unspecified| rcgen::Error::RingUnspecified)?;
        Self::from_pkcs8(pkcs8.as_ref())
    }

    /// Reads a PKCS #8 document that holds an ECDSA P-256 key pair.
    #[expect(
        clippy::disallowed_methods,
        reason = "ECDSA signing draws its nonces from the operating system's random source"
    )]
    pub(crate) fn from_pkcs8(pkcs8: &[u8]) -> Result<Self, rcgen::Error> {
        let random = SystemRandom::new();
        let pair = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, pkcs8, &random)
            .map_err(|rejected| rcgen::Error::RingKeyRejected(rejected.to_string()))?;
        Ok(Self {
            pair,
            pkcs8: pkcs8.to_vec(),
            random,
        })
    }

    /// The key pair as a PKCS #8 document.
    pub(crate) fn pkcs8(&self) -> &[u8] {
        &self.pkcs8
    }

    /// The key identifier that certificates use to name this key.
    pub(crate) fn key_identifier(&self) -> Vec<u8> {
        key_identifier(self)
    }

    /// The key in the form rustls signs handshakes with.
    pub(crate) fn rustls_signing_key(
        &self,
    ) -> Result<Arc<dyn rustls::sign::SigningKey>, rustls::Error> {
        let pkcs8 = PrivatePkcs8KeyDer::from(self.pkcs8.clone());
        rustls::crypto::ring::sign::any_ecdsa_type(&PrivateKeyDer::Pkcs8(pkcs8))
    }
}

/// The key identifier that certificates use to name `key`.
pub(crate) fn key_identifier(key: &impl PublicKeyData) -> Vec<u8> {
    let hash = digest(&SHA256, key.der_bytes());
    hash.as_ref()[..KEY_IDENTIFIER_LENGTH].to_vec()
}

/// The public half of an ECDSA P-256 key: the uncompressed point a certificate holds.
pub(crate) struct EcdsaPublicKey<'a>(pub(crate) &'a [u8]);

impl PublicKeyData for EcdsaPublicKey<'_> {
    fn der_bytes(&self) -> &[u8] {
        self.0
    }

    fn algorithm(&self) -> &'static SignatureAlgorithm {
        &PKCS_ECDSA_P256_SHA256
    }
}

impl PublicKeyData for EcdsaKey {
    fn der_bytes(&self) -> &[u8] {
        self.pair.public_key().as_ref()
    }

    fn algorithm(&self) -> &'static SignatureAlgorithm {
        &PKCS_ECDSA_P256_SHA256
    }
}

impl SigningKey for EcdsaKey {
    fn sign(&self, msg: &[u8]) -> Result<Vec<u8>, rcgen::Error> {
        let signature = self
            .pair
            .sign(&self.random, msg)
            .map_err(|ring::error::Unspecified| rcgen::Error::RingUnspecified)?;
        Ok(signature.as_ref().to_vec())
    }
}

impl fmt::Debug for EcdsaKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EcdsaKey")
            .field("public_key", &self.pair.public_key())
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use rcgen::PublicKeyData as _;
    use ring::digest::{SHA256, digest};

    use super::EcdsaKey;

    #[test]
    fn key_identifier_hashes_only_the_subject_public_key_bits() {
        let key = EcdsaKey::generate().unwrap();
        let info = key.subject_public_key_info();
        // A P-256 SubjectPublicKeyInfo ends with the uncompressed point its BIT STRING holds.
        let point = &info[info.len() - 65..];
        assert_eq!(point[0], 0x04, "{info:02X?}");
        assert_eq!(key.key_identifier(), &digest(&SHA256, point).as_ref()[..20]);
    }
}
