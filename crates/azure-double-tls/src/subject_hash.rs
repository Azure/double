//! OpenSSL's subject name hash, which names the files in a certificate directory such as the one
//! `SSL_CERT_DIR` points at.
//!
//! OpenSSL looks a certificate up by the file name `<hash>.<n>`, where `<hash>` is the
//! `X509_NAME_hash_ex` value of the certificate's subject: the first four bytes of the SHA-1
//! digest of the name's canonical encoding, read as a little-endian number and written as eight
//! lowercase hexadecimal digits. See `X509_LOOKUP_hash_dir(3)` and `crypto/x509/x_name.c` in
//! OpenSSL 3.0.

use ring::digest::{SHA1_FOR_LEGACY_USE_ONLY, digest};

use crate::der;

/// The tag of a constructed SET.
const SET: u8 = 0x31;
/// The tag of an OBJECT IDENTIFIER.
const OBJECT_IDENTIFIER: u8 = 0x06;
/// The tag of a `TBSCertificate`'s optional version field.
const VERSION: u8 = 0xA0;
/// The tag of a `UTF8String`.
const UTF8_STRING: u8 = 0x0C;
/// The tags of the string types OpenSSL reads one byte per character: `PrintableString`,
/// `TeletexString`, `IA5String`, and `VisibleString`.
const ONE_BYTE_STRINGS: [u8; 4] = [0x13, 0x14, 0x16, 0x1A];
/// The tags of `UniversalString` and `BMPString`, which OpenSSL also converts but this module
/// doesn't.
const WIDE_STRINGS: [u8; 2] = [0x1C, 0x1E];

/// The subject hash of `certificate`, a DER certificate, or `None` when the certificate can't be
/// read or its subject uses a string type this module doesn't convert.
pub(crate) fn subject_hash(certificate: &[u8]) -> Option<String> {
    let parts = der::sequence(certificate)?;
    let tbs = parts.first().filter(|tbs| tbs.tag == der::SEQUENCE)?;
    let fields = der::sequence(tbs.encoded)?;
    // RFC 5280 section 4.1: version, serial number, signature algorithm, issuer, validity,
    // subject. Without the optional version, the subject is the fifth field.
    let index = if fields.first()?.tag == VERSION { 5 } else { 4 };
    let subject = fields
        .get(index)
        .filter(|subject| subject.tag == der::SEQUENCE)?;
    name_hash(subject.encoded).map(|hash| format!("{hash:08x}"))
}

/// The hash of `name`, a DER `Name`: SHA-1 over each relative distinguished name's canonical
/// encoding, concatenated without the outer SEQUENCE, as `x509_name_canon` builds it.
fn name_hash(name: &[u8]) -> Option<u32> {
    let mut canonical = Vec::new();
    for set in der::sequence(name)? {
        if set.tag != SET {
            return None;
        }
        let mut attributes = Vec::new();
        for attribute in der::elements(set.contents)? {
            if attribute.tag != der::SEQUENCE {
                return None;
            }
            let [kind, value] = der::elements(attribute.contents)?[..] else {
                return None;
            };
            if kind.tag != OBJECT_IDENTIFIER {
                return None;
            }
            let mut encoded = kind.encoded.to_vec();
            encoded.extend(canonical_value(value.tag, value.contents, value.encoded)?);
            attributes.push(der::encode(der::SEQUENCE, &encoded));
        }
        // DER orders the members of a SET OF by their encodings.
        attributes.sort();
        canonical.extend(der::encode(SET, &attributes.concat()));
    }
    let digest = digest(&SHA1_FOR_LEGACY_USE_ONLY, &canonical);
    let first: [u8; 4] = digest.as_ref().get(..4)?.try_into().ok()?;
    Some(u32::from_le_bytes(first))
}

/// The canonical encoding of an attribute value, as `asn1_string_canon` makes it: a string
/// becomes a `UTF8String` with ASCII letters in lowercase, leading and trailing whitespace
/// removed, and each run of whitespace inside replaced by one space. Other values stay as they
/// are.
fn canonical_value(tag: u8, contents: &[u8], encoded: &[u8]) -> Option<Vec<u8>> {
    let text = if tag == UTF8_STRING {
        std::str::from_utf8(contents).ok()?.to_owned()
    } else if ONE_BYTE_STRINGS.contains(&tag) {
        // OpenSSL reads each byte of these types as the Unicode code point of the same value.
        contents.iter().map(|&byte| char::from(byte)).collect()
    } else if WIDE_STRINGS.contains(&tag) {
        return None;
    } else {
        return Some(encoded.to_vec());
    };
    let bytes = text.as_bytes();
    let start = bytes
        .iter()
        .position(|&byte| !is_space(byte))
        .unwrap_or(bytes.len());
    let end = bytes
        .iter()
        .rposition(|&byte| !is_space(byte))
        .map_or(start, |last| last + 1);
    let mut canonical = Vec::with_capacity(end - start);
    let mut after_space = false;
    for &byte in &bytes[start..end] {
        if is_space(byte) {
            if !after_space {
                canonical.push(b' ');
            }
            after_space = true;
        } else {
            canonical.push(byte.to_ascii_lowercase());
            after_space = false;
        }
    }
    Some(der::encode(UTF8_STRING, &canonical))
}

/// Whether `byte` is whitespace as OpenSSL's `ossl_isspace` sees it: space, tab, line feed,
/// vertical tab, form feed, or carriage return.
fn is_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | 0x0B | 0x0C | b'\r')
}

#[cfg(test)]
mod tests {
    use rcgen::{CertificateParams, DistinguishedName, DnType, DnValue, SerialNumber};

    use super::{name_hash, subject_hash};
    use crate::key::EcdsaKey;

    const COMMON_NAME: [u8; 3] = [0x55, 0x04, 0x03];
    const ORGANIZATION: [u8; 3] = [0x55, 0x04, 0x0A];
    const UTF8_STRING: u8 = 0x0C;
    const PRINTABLE_STRING: u8 = 0x13;
    const IA5_STRING: u8 = 0x16;

    fn encode(tag: u8, contents: &[u8]) -> Vec<u8> {
        crate::der::encode(tag, contents)
    }

    /// A DER `Name` whose relative distinguished names hold the given attributes, each an object
    /// identifier, a string tag, and the string.
    fn name(names: &[&[(&[u8], u8, &str)]]) -> Vec<u8> {
        let mut sets = Vec::new();
        for attributes in names {
            let mut set = Vec::new();
            for (oid, tag, value) in *attributes {
                let mut attribute = encode(0x06, oid);
                attribute.extend(encode(*tag, value.as_bytes()));
                set.extend(encode(0x30, &attribute));
            }
            sets.extend(encode(0x31, &set));
        }
        encode(0x30, &sets)
    }

    fn hash(names: &[&[(&[u8], u8, &str)]]) -> Option<String> {
        name_hash(&name(names)).map(|hash| format!("{hash:08x}"))
    }

    // The expected values are what `openssl x509 -noout -subject_hash` printed, with OpenSSL
    // 3.0.22, for certificates that `openssl req -x509 -subj <name>` made with those names.

    #[test]
    fn matches_openssl_for_a_common_name() {
        assert_eq!(
            hash(&[&[(&COMMON_NAME, UTF8_STRING, "localhost")]]).as_deref(),
            Some("ce275665")
        );
    }

    #[test]
    fn matches_openssl_for_the_installation_roots_kind_of_name() {
        assert_eq!(
            hash(&[
                &[(&ORGANIZATION, UTF8_STRING, "Azure Double")],
                &[(
                    &COMMON_NAME,
                    UTF8_STRING,
                    "Azure Double Local Root 0A1B2C3D"
                )],
            ])
            .as_deref(),
            Some("968a4f78")
        );
    }

    /// OpenSSL compares names ignoring ASCII case and leading, trailing, and repeated whitespace.
    #[test]
    fn ignores_ascii_case_and_extra_whitespace_as_openssl_does() {
        assert_eq!(
            hash(&[
                &[(&ORGANIZATION, UTF8_STRING, "  Azure   DOUBLE ")],
                &[(
                    &COMMON_NAME,
                    UTF8_STRING,
                    "azure double\tlocal root 0a1b2c3d  "
                )],
            ])
            .as_deref(),
            Some("968a4f78")
        );
    }

    /// Only ASCII letters change case, so `Ü` and `ü` give different hashes.
    #[test]
    fn keeps_the_case_of_letters_outside_ascii() {
        assert_eq!(
            hash(&[&[(&COMMON_NAME, UTF8_STRING, "Ünïcode Name")]]).as_deref(),
            Some("b05b8a53")
        );
        assert_eq!(
            hash(&[&[(&COMMON_NAME, UTF8_STRING, "ünïcode name\r")]]).as_deref(),
            Some("2663dd4a")
        );
    }

    /// The canonical form re-encodes every string as `UTF8String`, so the string type doesn't
    /// change the hash.
    #[test]
    fn printable_and_ia5_strings_hash_like_utf8_strings() {
        for tag in [PRINTABLE_STRING, IA5_STRING] {
            assert_eq!(
                hash(&[&[(&COMMON_NAME, tag, "localhost")]]).as_deref(),
                Some("ce275665"),
                "tag {tag:#04x}"
            );
        }
    }

    /// DER sorts the attributes of a relative distinguished name, so their order doesn't change
    /// the hash. `openssl req -multivalue-rdn` gave the same value for both orders.
    #[test]
    fn matches_openssl_for_a_multi_valued_name_in_either_order() {
        let both = [
            (&COMMON_NAME[..], UTF8_STRING, "a"),
            (&ORGANIZATION[..], UTF8_STRING, "b"),
        ];
        let reversed = [both[1], both[0]];
        assert_eq!(hash(&[&both]).as_deref(), Some("d84763ce"));
        assert_eq!(hash(&[&reversed]).as_deref(), Some("d84763ce"));
    }

    #[test]
    fn reads_the_subject_from_a_certificate() {
        let key = EcdsaKey::generate().unwrap();
        let mut params = CertificateParams::default();
        let mut subject = DistinguishedName::new();
        subject.push(
            DnType::CommonName,
            DnValue::PrintableString("localhost".try_into().unwrap()),
        );
        params.distinguished_name = subject;
        params.serial_number = Some(SerialNumber::from(1_u64));
        let certificate = params.self_signed(&key).unwrap();
        assert_eq!(subject_hash(certificate.der()).as_deref(), Some("ce275665"));
    }

    #[test]
    fn refuses_what_it_cannot_read() {
        assert_eq!(subject_hash(&[0x30, 0x00]), None);
        assert_eq!(name_hash(&[0x31, 0x00]), None);
        let bmp_string = 0x1E;
        assert_eq!(hash(&[&[(&COMMON_NAME, bmp_string, "ab")]]), None);
    }
}
