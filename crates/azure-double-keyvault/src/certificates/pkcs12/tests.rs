//! PKCS #12 files read back, and the files the reader refuses.

use aws_lc_rs::cipher::PaddedBlockEncryptingKey;

use super::*;

const LEAF: &[u8] = b"leaf certificate";
const ISSUER: &[u8] = b"issuer certificate";
/// An empty SEQUENCE stands for the PKCS #8 key, which this module doesn't look into.
const KEY: [u8; 2] = [0x30, 0x00];

fn refused(file: &[u8], password: &str) -> Refusal {
    decode(file, password).expect_err("the file is refused")
}

/// How a test file's parts are protected.
struct Protection {
    password: &'static str,
    iterations: u32,
    cipher: [u64; 9],
    sha256: bool,
    key_length: Option<u32>,
}

impl Protection {
    /// The `AlgorithmIdentifier` content of PBES2 and the ciphertext of `plain`.
    fn encrypt(&self, plain: &[u8]) -> (Vec<u8>, Vec<u8>) {
        let salt = [7; 8];
        let (cipher, length) = if self.cipher == AES256_CBC {
            (&AES_256, 32)
        } else {
            (&AES_128, 16)
        };
        let (prf, prf_field) = if self.sha256 {
            (
                pbkdf2::PBKDF2_HMAC_SHA256,
                der::algorithm_with_null(&HMAC_WITH_SHA256),
            )
        } else {
            // HMAC-SHA-1 is the default, which DER leaves out.
            (pbkdf2::PBKDF2_HMAC_SHA1, Vec::new())
        };
        let mut key = vec![0; length];
        let count = NonZeroU32::new(self.iterations).expect("a positive count");
        pbkdf2::derive(prf, count, &salt, self.password.as_bytes(), &mut key);
        let key = UnboundCipherKey::new(cipher, &key).expect("a key of the cipher's length");
        let key = PaddedBlockEncryptingKey::cbc_pkcs7(key).expect("a CBC key");
        let mut buffer = plain.to_vec();
        let DecryptionContext::Iv128(iv) = key.encrypt(&mut buffer).expect("a ciphertext") else {
            panic!("CBC has a 128-bit initialization vector");
        };
        let parameters = der::sequence(&[
            &der::octet_string(&salt),
            &der::integer(self.iterations),
            &self.key_length.map(der::integer).unwrap_or_default(),
            &prf_field,
        ]);
        let content = [
            der::oid(&PBES2),
            der::sequence(&[
                &der::sequence(&[&der::oid(&PBKDF2), &parameters]),
                &der::sequence(&[&der::oid(&self.cipher), &der::octet_string(iv.as_ref())]),
            ]),
        ]
        .concat();
        (content, buffer)
    }

    /// A file with an encrypted certificate and a shrouded key, without an integrity check.
    fn file(&self) -> Vec<u8> {
        let certificate = der::sequence(&[
            &der::oid(&CERT_BAG),
            &der::explicit_0(&der::sequence(&[
                &der::oid(&X509_CERTIFICATE),
                &der::explicit_0(&der::octet_string(LEAF)),
            ])),
        ]);
        let (algorithm, ciphertext) = self.encrypt(&der::sequence(&[&certificate]));
        let encrypted = der::sequence(&[
            &der::integer(0),
            &der::sequence(&[
                &der::oid(&DATA),
                &der::sequence(&[&algorithm]),
                &der::tlv(der::IMPLICIT_0, &ciphertext),
            ]),
        ]);
        let (algorithm, ciphertext) = self.encrypt(&KEY);
        let key = der::sequence(&[
            &der::oid(&SHROUDED_KEY_BAG),
            &der::explicit_0(&der::sequence(&[
                &der::sequence(&[&algorithm]),
                &der::octet_string(&ciphertext),
            ])),
        ]);
        let safes = der::sequence(&[
            &content_info(&ENCRYPTED_DATA, &encrypted),
            &content_info(&DATA, &der::octet_string(&der::sequence(&[&key]))),
        ]);
        der::sequence(&[
            &der::integer(3),
            &content_info(&DATA, &der::octet_string(&safes)),
        ])
    }
}

const PROTECTION: Protection = Protection {
    password: "synthetic",
    iterations: 1000,
    cipher: AES256_CBC,
    sha256: true,
    key_length: None,
};

/// A file this module writes opens with an empty password and holds its certificates in order.
#[test]
fn a_written_file_reads_back() {
    let certificates = vec![LEAF.to_vec(), ISSUER.to_vec()];
    let contents = decode(&encode(&certificates, Some(&KEY), b"salt"), "").expect("a file");
    assert_eq!(contents.certificates, certificates);
    assert_eq!(contents.key.as_deref(), Some(KEY.as_slice()));

    let contents = decode(&encode(&certificates, None, b"salt"), "").expect("a file");
    assert_eq!(contents.certificates, certificates);
    assert_eq!(contents.key, None);
}

/// The bags carry the identifiers that RFC 7292 gives them, so other readers and writers agree on them.
#[test]
fn the_bags_have_their_registered_identifiers() {
    let bag = |kind: u8| {
        [
            0x06, 0x0b, 0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 1, 12, 10, 1, kind,
        ]
    };
    assert_eq!(der::oid(&KEY_BAG), bag(1));
    assert_eq!(der::oid(&SHROUDED_KEY_BAG), bag(2));
    assert_eq!(der::oid(&CERT_BAG), bag(3));
    let file = encode(&[LEAF.to_vec()], Some(&KEY), b"salt");
    for kind in [1, 3] {
        assert!(
            file.windows(13).any(|part| part == bag(kind)),
            "bag {kind} is missing"
        );
    }
}

/// The integrity check refuses another password and a changed file.
#[test]
fn a_wrong_password_and_a_changed_file_are_refused() {
    let file = encode(&[LEAF.to_vec()], Some(&KEY), b"salt");
    assert_eq!(refused(&file, "wrong"), wrong_password());

    let at = file
        .windows(LEAF.len())
        .position(|bytes| bytes == LEAF)
        .expect("the certificate's bytes");
    let mut changed = file;
    changed[at] ^= 1;
    assert_eq!(refused(&changed, ""), wrong_password());
}

/// PBES2 opens with each cipher and hash the reader serves, and not with another password.
#[test]
fn an_encrypted_file_opens_with_its_password() {
    for (cipher, sha256) in [
        (AES256_CBC, true),
        (AES256_CBC, false),
        (AES128_CBC, true),
        (AES128_CBC, false),
    ] {
        let file = Protection {
            cipher,
            sha256,
            ..PROTECTION
        }
        .file();
        let contents = decode(&file, PROTECTION.password).expect("a file");
        assert_eq!(contents.certificates, [LEAF.to_vec()]);
        assert_eq!(contents.key.as_deref(), Some(KEY.as_slice()));
        decode(&file, "wrong").expect_err("another password");
    }
}

/// A file can state its key's length, which has to be the cipher's.
#[test]
fn a_stated_key_length_matches_the_cipher() {
    let file = |key_length| {
        Protection {
            key_length: Some(key_length),
            ..PROTECTION
        }
        .file()
    };
    let contents = decode(&file(32), PROTECTION.password).expect("a file");
    assert_eq!(contents.certificates, [LEAF.to_vec()]);
    assert!(matches!(
        refused(&file(16), PROTECTION.password),
        Refusal::Invalid(message) if message.contains("key length")
    ));
}

/// The derivations of one file share a limit, and a count of zero isn't one.
#[test]
fn a_file_that_asks_for_too_many_iterations_is_refused() {
    let file = Protection {
        iterations: MAX_ITERATIONS / 2 + 1,
        ..PROTECTION
    }
    .file();
    assert!(matches!(
        refused(&file, PROTECTION.password),
        Refusal::Unserved(message) if message.contains("1000000 iterations")
    ));

    // An empty password is derived in two forms, and each counts.
    let count = der::integer(MAX_ITERATIONS / 2 + 1);
    let mac = [
        der::sequence(&[
            &der::algorithm_with_null(&SHA256_OID),
            &der::octet_string(&[0; 32]),
        ]),
        der::octet_string(b"salt"),
        count,
    ]
    .concat();
    let check = |password| {
        verify_mac(&mut Reader::new(&mac), b"", password, &mut {
            MAX_ITERATIONS
        })
    };
    assert!(matches!(check(""), Err(Refusal::Unserved(_))));
    assert!(matches!(check("synthetic"), Err(Refusal::Invalid(_))));

    let mut budget = 10;
    assert!(matches!(
        iterations(&[0], &mut budget),
        Err(Refusal::Unserved(_))
    ));
    assert!(matches!(
        iterations(&[11], &mut budget),
        Err(Refusal::Unserved(_))
    ));
    assert_eq!(iterations(&[10], &mut budget).map(NonZeroU32::get), Ok(10));
    assert_eq!(budget, 0);
}

/// Text, a cut file and a cipher the reader doesn't serve each get a refusal.
#[test]
fn a_file_the_reader_cannot_read_is_refused() {
    let file = encode(&[LEAF.to_vec()], Some(&KEY), b"salt");
    for length in 0..file.len() {
        decode(&file[..length], "").expect_err("a cut file");
    }
    assert!(matches!(
        refused(b"not a file", ""),
        Refusal::Invalid(message) if message == "The certificate isn't a PKCS #12 file."
    ));
    assert!(matches!(
        refused(&[0x30, 0x80, 0x02, 0x01, 0x03, 0x00, 0x00], ""),
        Refusal::Unserved(message) if message.contains("BER")
    ));
    // AES-192-CBC.
    let other = Protection {
        cipher: [2, 16, 840, 1, 101, 3, 4, 1, 22],
        ..PROTECTION
    }
    .file();
    assert!(matches!(
        refused(&other, PROTECTION.password),
        Refusal::Unserved(message) if message.contains("AES-256-CBC")
    ));
}

/// The key derivation gives each length, the longer one starting with the shorter one.
#[test]
fn the_key_derivation_gives_the_length_asked_for() {
    let password = bmp_password("smeg");
    let short = derive(&SHA256, 1, &password, b"salt", 1, 24);
    let long = derive(&SHA256, 1, &password, b"salt", 1, 100);
    assert_eq!(short.len(), 24);
    assert_eq!(long.len(), 100);
    assert_eq!(long[..24], short);
    assert_ne!(derive(&SHA256, 3, &password, b"salt", 1, 24), short);
}

/// The published SHA-1 vector for password `smeg` that OpenSSL and Bouncy Castle both test.
#[test]
fn the_key_derivation_matches_the_published_vector() {
    let salt = [0x0A, 0x58, 0xCF, 0x64, 0x53, 0x0D, 0x82, 0x3F];
    let key = derive(
        &SHA1_FOR_LEGACY_USE_ONLY,
        1,
        &bmp_password("smeg"),
        &salt,
        1,
        24,
    );
    assert_eq!(
        key,
        [
            0x8A, 0xAA, 0xE6, 0x29, 0x7B, 0x6C, 0xB0, 0x46, 0x42, 0xAB, 0x5B, 0x07, 0x78, 0x51,
            0x28, 0x4E, 0xB7, 0x12, 0x8F, 0x1A, 0x2A, 0x7F, 0xBC, 0xA3
        ]
    );
}
