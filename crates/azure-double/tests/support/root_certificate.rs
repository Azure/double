//! Certificates for the `trust --browser-profile --certificate` tests: one that matches the
//! installation root `crates/azure-double-tls/src/root.rs` generates, field for field, and
//! variants that differ from it in one way each. The Key Vault certificate tests share its keys
//! and PEM blocks.

use std::fmt::Write as _;
use std::net::Ipv6Addr;
use std::time::SystemTime;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use rcgen::{
    BasicConstraints, CertificateParams, CidrSubnet, DistinguishedName, DnType,
    ExtendedKeyUsagePurpose, GeneralSubtree, IsCa, KeyIdMethod, KeyUsagePurpose, NameConstraints,
    PKCS_ECDSA_P256_SHA256, PublicKeyData, SerialNumber, SignatureAlgorithm, SigningKey,
};
use ring::digest::{SHA256, digest};
use ring::rand::SystemRandom;
use ring::signature::{ECDSA_P256_SHA256_ASN1_SIGNING, EcdsaKeyPair, KeyPair as _};

/// An ECDSA P-256 key, the kind the installation root has.
pub struct Key {
    pair: EcdsaKeyPair,
    pkcs8: Vec<u8>,
    random: SystemRandom,
}

impl Key {
    #[expect(
        clippy::disallowed_methods,
        reason = "the test harness makes keys from the operating system's random source"
    )]
    pub fn new() -> Self {
        let random = SystemRandom::new();
        let pkcs8 = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, &random)
            .expect("a key")
            .as_ref()
            .to_vec();
        let pair = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, &pkcs8, &random)
            .expect("a P-256 key");
        Self {
            pair,
            pkcs8,
            random,
        }
    }

    /// The private key as a PKCS #8 document.
    pub fn pkcs8(&self) -> &[u8] {
        &self.pkcs8
    }
}

impl PublicKeyData for Key {
    fn der_bytes(&self) -> &[u8] {
        self.pair.public_key().as_ref()
    }

    fn algorithm(&self) -> &'static SignatureAlgorithm {
        &PKCS_ECDSA_P256_SHA256
    }
}

impl SigningKey for Key {
    fn sign(&self, msg: &[u8]) -> Result<Vec<u8>, rcgen::Error> {
        let signature = self
            .pair
            .sign(&self.random, msg)
            .map_err(|ring::error::Unspecified| rcgen::Error::RingUnspecified)?;
        Ok(signature.as_ref().to_vec())
    }
}

/// The fields of the installation root for `key`, valid from `not_before` to `not_after`, as
/// `root_params` and `issuer_params` in `crates/azure-double-tls/src/root.rs` set them.
pub fn root_params(key: &Key, not_before: SystemTime, not_after: SystemTime) -> CertificateParams {
    let key_identifier = digest(&SHA256, key.der_bytes()).as_ref()[..20].to_vec();
    let mut name = DistinguishedName::new();
    name.push(DnType::OrganizationName, "Azure Double");
    let mut common_name = "Azure Double Local Root ".to_owned();
    for byte in &key_identifier[..4] {
        write!(common_name, "{byte:02X}").expect("writes to a String");
    }
    name.push(DnType::CommonName, common_name);
    let mut params = CertificateParams::default();
    params.distinguished_name = name;
    params.key_identifier_method = KeyIdMethod::PreSpecified(key_identifier);
    params.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
    params.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
    params.name_constraints = Some(NameConstraints {
        permitted_subtrees: vec![
            GeneralSubtree::DnsName("localhost".to_owned()),
            GeneralSubtree::IpAddress(CidrSubnet::from_v4_prefix([127, 0, 0, 0], 8)),
            GeneralSubtree::IpAddress(CidrSubnet::from_v6_prefix(
                Ipv6Addr::LOCALHOST.octets(),
                128,
            )),
        ],
        excluded_subtrees: Vec::new(),
    });
    params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
    params.serial_number = Some(SerialNumber::from_slice(&[0x01, 0x02, 0x03]));
    params.not_before = not_before.into();
    params.not_after = not_after.into();
    params
}

/// `contents` as one PEM block labeled `label`.
pub fn pem(label: &str, contents: &[u8]) -> String {
    let encoded = STANDARD.encode(contents);
    let mut text = format!("-----BEGIN {label}-----\n");
    for line in encoded.as_bytes().chunks(64) {
        text.push_str(std::str::from_utf8(line).expect("base64 is ASCII"));
        text.push('\n');
    }
    text.push_str("-----END ");
    text.push_str(label);
    text.push_str("-----\n");
    text
}

/// `certificate`, which `key` signed, with the contents of its serial number replaced by
/// `serial` and signed again, so that the serial number is the only thing wrong with it.
pub fn with_serial_number(certificate: &[u8], serial: &[u8], key: &Key) -> Vec<u8> {
    let (_, outer, rest) = split(certificate);
    assert!(rest.is_empty(), "one certificate");
    let (_, tbs, after_tbs) = split(outer);
    let (algorithm, _, _) = split(after_tbs);
    let (version, _, after_version) = split(tbs);
    let (_, _, after_serial) = split(after_version);
    let tbs = der(0x30, &[version, &der(0x02, serial), after_serial].concat());
    let signature = key.sign(&tbs).expect("a signature");
    let bits = der(0x03, &[&[0][..], &signature].concat());
    der(0x30, &[tbs.as_slice(), algorithm, &bits].concat())
}

/// Splits the first DER element of `input` into its whole encoding, its contents, and the bytes
/// after it.
fn split(input: &[u8]) -> (&[u8], &[u8], &[u8]) {
    let first = usize::from(input[1]);
    let (header, length) = if first < 0x80 {
        (2, first)
    } else {
        let count = first & 0x7F;
        let length = input[2..2 + count]
            .iter()
            .fold(0, |length, &byte| (length << 8) | usize::from(byte));
        (2 + count, length)
    };
    let end = header + length;
    (&input[..end], &input[header..end], &input[end..])
}

/// One DER element with `tag` and `contents`.
fn der(tag: u8, contents: &[u8]) -> Vec<u8> {
    let length = contents.len();
    let mut encoded = vec![tag];
    if length < 0x80 {
        encoded.push(u8::try_from(length).expect("a short length"));
    } else {
        let bytes = length.to_be_bytes();
        let first = bytes.iter().position(|&byte| byte != 0).expect("a length");
        encoded.push(0x80 | u8::try_from(bytes.len() - first).expect("a length size"));
        encoded.extend_from_slice(&bytes[first..]);
    }
    encoded.extend_from_slice(contents);
    encoded
}
