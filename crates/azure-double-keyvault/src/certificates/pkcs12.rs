//! PKCS #12 files (RFC 7292): the ones a certificate's secret holds, and the ones a caller imports.
//!
//! A file this module writes holds the certificate and its PKCS #8 key in unencrypted bags, with an
//! HMAC-SHA-256 integrity check under the empty password, as a released client reads a certificate
//! downloaded without a password. A file it reads may encrypt its bags with PBES2 (RFC 8018
//! section 6.2), PBKDF2 and AES-CBC, the form .NET's `Pkcs12ExportPbeParameters.Pbes2Aes256Sha256`
//! writes, and checks its HMAC-SHA-1 or HMAC-SHA-256 integrity value against the password.

use std::num::NonZeroU32;

use aws_lc_rs::cipher::{
    AES_128, AES_256, DecryptionContext, PaddedBlockDecryptingKey, UnboundCipherKey,
};
use aws_lc_rs::iv::FixedLength;
use ring::digest::{self, Algorithm, SHA1_FOR_LEGACY_USE_ONLY, SHA256};
use ring::{hmac, pbkdf2};

use super::Refusal;
use crate::der::{self, Reader};

const DATA: [u64; 7] = [1, 2, 840, 113_549, 1, 7, 1];
const ENCRYPTED_DATA: [u64; 7] = [1, 2, 840, 113_549, 1, 7, 6];
const KEY_BAG: [u64; 9] = [1, 2, 840, 113_549, 1, 12, 10, 1, 1];
const SHROUDED_KEY_BAG: [u64; 9] = [1, 2, 840, 113_549, 1, 12, 10, 1, 2];
const CERT_BAG: [u64; 9] = [1, 2, 840, 113_549, 1, 12, 10, 1, 3];
const X509_CERTIFICATE: [u64; 8] = [1, 2, 840, 113_549, 1, 9, 22, 1];
const LOCAL_KEY_ID: [u64; 7] = [1, 2, 840, 113_549, 1, 9, 21];
const SHA1: [u64; 6] = [1, 3, 14, 3, 2, 26];
const SHA256_OID: [u64; 9] = [2, 16, 840, 1, 101, 3, 4, 2, 1];
const PBES2: [u64; 7] = [1, 2, 840, 113_549, 1, 5, 13];
const PBKDF2: [u64; 7] = [1, 2, 840, 113_549, 1, 5, 12];
const HMAC_WITH_SHA1: [u64; 6] = [1, 2, 840, 113_549, 2, 7];
const HMAC_WITH_SHA256: [u64; 6] = [1, 2, 840, 113_549, 2, 9];
const AES128_CBC: [u64; 9] = [2, 16, 840, 1, 101, 3, 4, 1, 2];
const AES256_CBC: [u64; 9] = [2, 16, 840, 1, 101, 3, 4, 1, 42];

/// The iteration count of the integrity key this module derives.
const MAC_ITERATIONS: u32 = 2048;
/// The most key derivation iterations that one file may ask for in all, so that a request can't
/// hold a thread for long. OpenSSL 3 writes 2048 for each of a file's derivations, and .NET's
/// callers choose the count.
const MAX_ITERATIONS: u32 = 1_000_000;

/// The certificates and the private key a PKCS #12 file holds.
#[derive(Debug, Default)]
pub(crate) struct Contents {
    pub(crate) certificates: Vec<Vec<u8>>,
    /// The PKCS #8 `PrivateKeyInfo` of the file's key, when it has one.
    pub(crate) key: Option<Vec<u8>>,
}

fn content_info(kind: &[u64], inner: &[u8]) -> Vec<u8> {
    der::sequence(&[&der::oid(kind), &der::explicit_0(inner)])
}

/// A PKCS #12 file that holds the DER `certificates`, the leaf first, and `key`, the leaf's PKCS #8
/// key, with `salt` for the integrity key. A file without a key is the form a secret takes when
/// the certificate's policy doesn't let its key leave the vault.
pub(crate) fn encode(certificates: &[Vec<u8>], key: Option<&[u8]>, salt: &[u8]) -> Vec<u8> {
    let attributes = certificates.first().map_or_else(Vec::new, |leaf| {
        let key_id = digest::digest(&SHA1_FOR_LEGACY_USE_ONLY, leaf);
        der::set(&[&der::sequence(&[
            &der::oid(&LOCAL_KEY_ID),
            &der::set(&[&der::octet_string(key_id.as_ref())]),
        ])])
    });
    let bags: Vec<Vec<u8>> = certificates
        .iter()
        .enumerate()
        .map(|(index, certificate)| {
            der::sequence(&[
                &der::oid(&CERT_BAG),
                &der::explicit_0(&der::sequence(&[
                    &der::oid(&X509_CERTIFICATE),
                    &der::explicit_0(&der::octet_string(certificate)),
                ])),
                if index == 0 { &attributes } else { &[] },
            ])
        })
        .collect();
    let safe = |bags: &[u8]| content_info(&DATA, &der::octet_string(&der::sequence(&[bags])));
    let mut safes = vec![safe(&bags.concat())];
    if let Some(key) = key {
        safes.push(safe(&der::sequence(&[
            &der::oid(&KEY_BAG),
            &der::explicit_0(key),
            &attributes,
        ])));
    }
    let authenticated = der::sequence(&[&safes.concat()]);
    let mac_key = derive(&SHA256, 3, &bmp_password(""), salt, MAC_ITERATIONS, 32);
    let tag = hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256, &mac_key), &authenticated);
    let mac = der::sequence(&[
        &der::sequence(&[
            &der::algorithm_with_null(&SHA256_OID),
            &der::octet_string(tag.as_ref()),
        ]),
        &der::octet_string(salt),
        &der::integer(MAC_ITERATIONS),
    ]);
    der::sequence(&[
        &der::integer(3),
        &content_info(&DATA, &der::octet_string(&authenticated)),
        &mac,
    ])
}

/// A password as the `BMPString` with a terminating zero that the PKCS #12 key derivation reads
/// (RFC 7292 appendix B.1).
fn bmp_password(password: &str) -> Vec<u8> {
    let mut bytes: Vec<u8> = password.encode_utf16().flat_map(u16::to_be_bytes).collect();
    bytes.extend_from_slice(&[0, 0]);
    bytes
}

/// The PKCS #12 key derivation of RFC 7292 appendix B.2, for purpose `id`, of `length` bytes.
fn derive(
    algorithm: &'static Algorithm,
    id: u8,
    password: &[u8],
    salt: &[u8],
    iterations: u32,
    length: usize,
) -> Vec<u8> {
    let block = algorithm.block_len();
    let stretch = |input: &[u8]| -> Vec<u8> {
        if input.is_empty() {
            return Vec::new();
        }
        let size = block * input.len().div_ceil(block);
        input.iter().copied().cycle().take(size).collect()
    };
    let mut joined = stretch(salt);
    joined.extend(stretch(password));
    let mut output = Vec::with_capacity(length);
    while output.len() < length {
        let mut hashed = [vec![id; block], joined.clone()].concat();
        for _ in 0..iterations {
            hashed = digest::digest(algorithm, &hashed).as_ref().to_vec();
        }
        output.extend_from_slice(&hashed);
        let filler: Vec<u8> = hashed.iter().copied().cycle().take(block).collect();
        for chunk in joined.chunks_mut(block) {
            let mut carry = 1_u16;
            for (byte, add) in chunk.iter_mut().zip(&filler).rev() {
                let sum = u16::from(*byte) + u16::from(*add) + carry;
                *byte = sum.to_be_bytes()[1];
                carry = sum >> 8;
            }
        }
    }
    output.truncate(length);
    output
}

/// Reads PKCS #12 file `file` with `password`. The error says why the file can't be read.
pub(crate) fn decode(file: &[u8], password: &str) -> Result<Contents, Refusal> {
    let malformed = || Refusal::invalid("The certificate isn't a PKCS #12 file.");
    let mut budget = MAX_ITERATIONS;
    // X.690 section 8.1.3.6: a length of 0x80 means that an end marker follows the contents.
    if file.starts_with(&[der::SEQUENCE, 0x80]) {
        return Err(Refusal::unserved(
            "Azure Double doesn't read a PKCS #12 file with indefinite lengths (BER), only one in DER.",
        ));
    }
    let mut outer = Reader::new(file);
    let mut pfx = outer.nested(der::SEQUENCE).ok_or_else(malformed)?;
    pfx.expect(der::INTEGER).ok_or_else(malformed)?;
    let mut info = pfx.nested(der::SEQUENCE).ok_or_else(malformed)?;
    if info.expect(der::OID).ok_or_else(malformed)? != der::oid_content(&DATA).as_slice() {
        return Err(Refusal::unserved(
            "Azure Double doesn't read a PKCS #12 file that a signature protects.",
        ));
    }
    let authenticated = info
        .nested(der::CONTEXT_0)
        .and_then(|mut wrapped| wrapped.expect(der::OCTET_STRING))
        .ok_or_else(malformed)?;
    if !pfx.is_empty() {
        let mut mac = pfx.nested(der::SEQUENCE).ok_or_else(malformed)?;
        verify_mac(&mut mac, authenticated, password, &mut budget)?;
    }
    let mut contents = Contents::default();
    let mut safes = Reader::new(authenticated)
        .nested(der::SEQUENCE)
        .ok_or_else(malformed)?;
    while !safes.is_empty() {
        let mut safe = safes.nested(der::SEQUENCE).ok_or_else(malformed)?;
        let kind = safe.expect(der::OID).ok_or_else(malformed)?;
        let mut wrapped = safe.nested(der::CONTEXT_0).ok_or_else(malformed)?;
        let bags = if kind == der::oid_content(&DATA).as_slice() {
            wrapped
                .expect(der::OCTET_STRING)
                .ok_or_else(malformed)?
                .to_vec()
        } else if kind == der::oid_content(&ENCRYPTED_DATA).as_slice() {
            let mut encrypted = wrapped.nested(der::SEQUENCE).ok_or_else(malformed)?;
            encrypted.expect(der::INTEGER).ok_or_else(malformed)?;
            let mut content = encrypted.nested(der::SEQUENCE).ok_or_else(malformed)?;
            content.expect(der::OID).ok_or_else(malformed)?;
            let algorithm = content.expect(der::SEQUENCE).ok_or_else(malformed)?;
            let ciphertext = content.expect(der::IMPLICIT_0).ok_or_else(malformed)?;
            decrypt(algorithm, ciphertext, password, &mut budget)?
        } else {
            return Err(Refusal::unserved(
                "Azure Double doesn't read a PKCS #12 file that is encrypted to a public key.",
            ));
        };
        read_bags(&bags, password, &mut budget, &mut contents)?;
    }
    Ok(contents)
}

fn too_many_iterations() -> Refusal {
    Refusal::unserved(format!(
        "Azure Double reads a PKCS #12 file whose key derivations take 1 to {MAX_ITERATIONS} iterations in all."
    ))
}

/// Takes the `count` iterations of one derivation from `budget`.
fn spend(count: NonZeroU32, budget: &mut u32) -> Result<(), Refusal> {
    *budget = budget
        .checked_sub(count.get())
        .ok_or_else(too_many_iterations)?;
    Ok(())
}

/// Takes the iteration count of the INTEGER content `count` from `budget`.
fn iterations(count: &[u8], budget: &mut u32) -> Result<NonZeroU32, Refusal> {
    let count = der::small_unsigned(count)
        .and_then(NonZeroU32::new)
        .ok_or_else(too_many_iterations)?;
    spend(count, budget)?;
    Ok(count)
}

/// Checks the file's integrity value `mac` over `authenticated` under `password`.
fn verify_mac(
    mac: &mut Reader<'_>,
    authenticated: &[u8],
    password: &str,
    budget: &mut u32,
) -> Result<(), Refusal> {
    let malformed = || Refusal::invalid("The PKCS #12 file's integrity check is malformed.");
    let mut digest_info = mac.nested(der::SEQUENCE).ok_or_else(malformed)?;
    let mut algorithm = digest_info.nested(der::SEQUENCE).ok_or_else(malformed)?;
    let oid = algorithm.expect(der::OID).ok_or_else(malformed)?;
    let expected = digest_info
        .expect(der::OCTET_STRING)
        .ok_or_else(malformed)?;
    let salt = mac.expect(der::OCTET_STRING).ok_or_else(malformed)?;
    let count = match mac.optional(der::INTEGER) {
        Some(element) => iterations(element.content, budget)?,
        None => NonZeroU32::MIN,
    };
    let (hash, hmac_algorithm, length) = if oid == der::oid_content(&SHA1).as_slice() {
        (
            &SHA1_FOR_LEGACY_USE_ONLY,
            hmac::HMAC_SHA1_FOR_LEGACY_USE_ONLY,
            20,
        )
    } else if oid == der::oid_content(&SHA256_OID).as_slice() {
        (&SHA256, hmac::HMAC_SHA256, 32)
    } else {
        return Err(Refusal::unserved(
            "Azure Double checks a PKCS #12 file's integrity with HMAC-SHA-1 or HMAC-SHA-256.",
        ));
    };
    // An empty password is written either as the bare terminator or as no bytes at all.
    let mut candidates = vec![bmp_password(password)];
    if password.is_empty() {
        spend(count, budget)?;
        candidates.push(Vec::new());
    }
    candidates
        .iter()
        .any(|candidate| {
            let key = derive(hash, 3, candidate, salt, count.get(), length);
            hmac::verify(
                &hmac::Key::new(hmac_algorithm, &key),
                authenticated,
                expected,
            )
            .is_ok()
        })
        .then_some(())
        .ok_or_else(wrong_password)
}

/// Refuses a file that `pwd` doesn't open.
fn wrong_password() -> Refusal {
    Refusal::invalid("The specified PKCS #12 file can't be opened with the password in pwd.")
}

/// Reads the certificates and the key of the safe contents `bags` into `contents`.
fn read_bags(
    bags: &[u8],
    password: &str,
    budget: &mut u32,
    contents: &mut Contents,
) -> Result<(), Refusal> {
    let malformed = || Refusal::invalid("The PKCS #12 file holds a malformed bag.");
    let mut list = Reader::new(bags)
        .nested(der::SEQUENCE)
        .ok_or_else(malformed)?;
    while !list.is_empty() {
        let mut bag = list.nested(der::SEQUENCE).ok_or_else(malformed)?;
        let kind = bag.expect(der::OID).ok_or_else(malformed)?;
        let mut value = bag.nested(der::CONTEXT_0).ok_or_else(malformed)?;
        let key = if kind == der::oid_content(&KEY_BAG).as_slice() {
            value.any().ok_or_else(malformed)?.whole.to_vec()
        } else if kind == der::oid_content(&SHROUDED_KEY_BAG).as_slice() {
            let mut shrouded = value.nested(der::SEQUENCE).ok_or_else(malformed)?;
            let algorithm = shrouded.expect(der::SEQUENCE).ok_or_else(malformed)?;
            let ciphertext = shrouded.expect(der::OCTET_STRING).ok_or_else(malformed)?;
            decrypt(algorithm, ciphertext, password, budget)?
        } else if kind == der::oid_content(&CERT_BAG).as_slice() {
            let mut certificate = value.nested(der::SEQUENCE).ok_or_else(malformed)?;
            if certificate.expect(der::OID).ok_or_else(malformed)?
                == der::oid_content(&X509_CERTIFICATE).as_slice()
            {
                let der = certificate
                    .nested(der::CONTEXT_0)
                    .and_then(|mut wrapped| wrapped.expect(der::OCTET_STRING))
                    .ok_or_else(malformed)?;
                contents.certificates.push(der.to_vec());
            }
            continue;
        } else {
            continue;
        };
        if contents.key.replace(key).is_some() {
            return Err(Refusal::invalid(
                "The PKCS #12 file holds more than one private key.",
            ));
        }
    }
    Ok(())
}

/// Decrypts `ciphertext` under the `AlgorithmIdentifier` content `algorithm` with `password`.
fn decrypt(
    algorithm: &[u8],
    ciphertext: &[u8],
    password: &str,
    budget: &mut u32,
) -> Result<Vec<u8>, Refusal> {
    let unsupported = || {
        Refusal::unserved(
            "Azure Double decrypts a PKCS #12 file with PBES2, PBKDF2 and AES-128-CBC or AES-256-CBC only.",
        )
    };
    let mut fields = Reader::new(algorithm);
    if fields.expect(der::OID).ok_or_else(unsupported)? != der::oid_content(&PBES2).as_slice() {
        return Err(unsupported());
    }
    let mut parameters = fields.nested(der::SEQUENCE).ok_or_else(unsupported)?;
    let mut derivation = parameters.nested(der::SEQUENCE).ok_or_else(unsupported)?;
    if derivation.expect(der::OID).ok_or_else(unsupported)? != der::oid_content(&PBKDF2).as_slice()
    {
        return Err(unsupported());
    }
    let mut pbkdf2_parameters = derivation.nested(der::SEQUENCE).ok_or_else(unsupported)?;
    let salt = pbkdf2_parameters
        .expect(der::OCTET_STRING)
        .ok_or_else(unsupported)?;
    let count = pbkdf2_parameters
        .expect(der::INTEGER)
        .ok_or_else(unsupported)?;
    let count = iterations(count, budget)?;
    let stated_length = pbkdf2_parameters.optional(der::INTEGER);
    let prf = match pbkdf2_parameters.optional(der::SEQUENCE) {
        None => pbkdf2::PBKDF2_HMAC_SHA1,
        Some(element) => {
            let oid = Reader::new(element.content)
                .expect(der::OID)
                .ok_or_else(unsupported)?;
            if oid == der::oid_content(&HMAC_WITH_SHA256).as_slice() {
                pbkdf2::PBKDF2_HMAC_SHA256
            } else if oid == der::oid_content(&HMAC_WITH_SHA1).as_slice() {
                pbkdf2::PBKDF2_HMAC_SHA1
            } else {
                return Err(unsupported());
            }
        }
    };
    let mut scheme = parameters.nested(der::SEQUENCE).ok_or_else(unsupported)?;
    let cipher = scheme.expect(der::OID).ok_or_else(unsupported)?;
    let (cipher, key_length) = if cipher == der::oid_content(&AES256_CBC).as_slice() {
        (&AES_256, 32)
    } else if cipher == der::oid_content(&AES128_CBC).as_slice() {
        (&AES_128, 16)
    } else {
        return Err(unsupported());
    };
    if stated_length.is_some_and(|length| {
        der::small_unsigned(length.content).and_then(|length| usize::try_from(length).ok())
            != Some(key_length)
    }) {
        return Err(Refusal::invalid(
            "The PKCS #12 file states a key length that its cipher doesn't have.",
        ));
    }
    let iv: [u8; 16] = scheme
        .expect(der::OCTET_STRING)
        .and_then(|iv| iv.try_into().ok())
        .ok_or_else(unsupported)?;
    let mut key = vec![0; key_length];
    pbkdf2::derive(prf, count, salt, password.as_bytes(), &mut key);
    let key = UnboundCipherKey::new(cipher, &key).map_err(|_unspecified| wrong_password())?;
    let decrypting =
        PaddedBlockDecryptingKey::cbc_pkcs7(key).map_err(|_unspecified| wrong_password())?;
    let mut buffer = ciphertext.to_vec();
    let plain = decrypting
        .decrypt(&mut buffer, DecryptionContext::Iv128(FixedLength::from(iv)))
        .map_err(|_unspecified| wrong_password())?;
    Ok(plain.to_vec())
}

#[cfg(test)]
mod tests;
