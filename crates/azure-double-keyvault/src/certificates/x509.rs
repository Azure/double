//! X.509 certificates (RFC 5280) and certificate requests (RFC 2986): the ones a policy asks for,
//! which `rcgen` writes, and the ones a caller imports or merges, which this module reads.

use std::net::IpAddr;
use std::time::{Duration, SystemTime};

use aws_lc_rs::digest::{SHA256, digest};
use azure_double_tls::x509_time;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use rcgen::string::Ia5String;
use rcgen::{
    BasicConstraints, CertificateParams, DistinguishedName, DnType, DnValue,
    ExtendedKeyUsagePurpose, IsCa, KeyIdMethod, KeyUsagePurpose, OtherNameValue, PublicKeyData,
    SanType, SerialNumber, SignatureAlgorithm, SigningKey,
};

use super::Refusal;
use super::policy::{Policy, Sans};
use crate::der::{self, Reader};
use crate::keys::Material;

const COMMON_NAME: [u64; 4] = [2, 5, 4, 3];
const EMAIL_ADDRESS: [u64; 7] = [1, 2, 840, 113_549, 1, 9, 1];
const DOMAIN_COMPONENT: [u64; 7] = [0, 9, 2342, 19_200_300, 100, 1, 25];
const COUNTRY: [u64; 4] = [2, 5, 4, 6];
/// The attribute types a subject can name, each with the short name that Azure writes, as the
/// recorded `VerifyImportCertificatePfx` exchange shows with `E=` and `S=`, and the other names a
/// request may write for it.
const ATTRIBUTES: [(&[u64], &[&str]); 12] = [
    (&COMMON_NAME, &["CN"]),
    (&[2, 5, 4, 10], &["O"]),
    (&[2, 5, 4, 11], &["OU"]),
    (&[2, 5, 4, 7], &["L"]),
    (&[2, 5, 4, 8], &["S", "ST"]),
    (&COUNTRY, &["C"]),
    (&EMAIL_ADDRESS, &["E", "EMAILADDRESS", "EMAIL"]),
    (&DOMAIN_COMPONENT, &["DC"]),
    (&[2, 5, 4, 9], &["STREET"]),
    (&[2, 5, 4, 5], &["SERIALNUMBER"]),
    (&[2, 5, 4, 12], &["T", "TITLE"]),
    (&[2, 5, 4, 42], &["G", "GIVENNAME"]),
];

const SUBJECT_ALTERNATIVE_NAME: [u64; 4] = [2, 5, 29, 17];
const KEY_USAGE: [u64; 4] = [2, 5, 29, 15];
const EXTENDED_KEY_USAGE: [u64; 4] = [2, 5, 29, 37];
const BASIC_CONSTRAINTS: [u64; 4] = [2, 5, 29, 19];
/// The type of a Microsoft user principal name among a certificate's alternative names.
const USER_PRINCIPAL_NAME: [u64; 10] = [1, 3, 6, 1, 4, 1, 311, 20, 2, 3];

/// The key usages a policy can name, in the order of the bits of RFC 5280 section 4.2.1.3.
pub(crate) const KEY_USAGES: [&str; 9] = [
    "digitalSignature",
    "nonRepudiation",
    "keyEncipherment",
    "dataEncipherment",
    "keyAgreement",
    "keyCertSign",
    "cRLSign",
    "encipherOnly",
    "decipherOnly",
];

fn key_usage(name: &str) -> Option<KeyUsagePurpose> {
    Some(match name {
        "digitalSignature" => KeyUsagePurpose::DigitalSignature,
        "nonRepudiation" => KeyUsagePurpose::ContentCommitment,
        "keyEncipherment" => KeyUsagePurpose::KeyEncipherment,
        "dataEncipherment" => KeyUsagePurpose::DataEncipherment,
        "keyAgreement" => KeyUsagePurpose::KeyAgreement,
        "keyCertSign" => KeyUsagePurpose::KeyCertSign,
        "cRLSign" => KeyUsagePurpose::CrlSign,
        "encipherOnly" => KeyUsagePurpose::EncipherOnly,
        "decipherOnly" => KeyUsagePurpose::DecipherOnly,
        _ => return None,
    })
}

/// The arcs of the dotted object identifier `text`, such as `1.3.6.1.5.5.7.3.1`.
pub(crate) fn arcs(text: &str) -> Option<Vec<u64>> {
    let arcs = text
        .split('.')
        .map(|arc| {
            let digits = !arc.is_empty() && arc.bytes().all(|byte| byte.is_ascii_digit());
            let canonical = arc == "0" || !arc.starts_with('0');
            (digits && canonical)
                .then(|| arc.parse::<u32>().ok().map(u64::from))
                .flatten()
        })
        .collect::<Option<Vec<_>>>()?;
    match arcs.as_slice() {
        [0 | 1, 0..=39, ..] | [2, _, ..] => Some(arcs),
        _ => None,
    }
}

/// The dotted text of an OBJECT IDENTIFIER's content.
fn dotted(content: &[u8]) -> Option<String> {
    let mut numbers = Vec::new();
    let mut value = 0_u64;
    let mut open = false;
    for byte in content {
        value = value.checked_mul(128)? + u64::from(byte & 0x7f);
        open = byte & 0x80 != 0;
        if !open {
            numbers.push(value);
            value = 0;
        }
    }
    let (first, rest) = numbers.split_first().filter(|_| !open)?;
    let root = (first / 40).min(2);
    let second = first - root * 40;
    Some(
        [root, second]
            .iter()
            .chain(rest)
            .map(u64::to_string)
            .collect::<Vec<_>>()
            .join("."),
    )
}

/// The attributes that subject `text` names, in the order written. The text is a list of
/// `name=value` with commas between them. A value may stand in double quotes, where two of them
/// write one, and outside quotes a backslash takes the next character as it is.
fn subject_attributes(text: &str) -> Result<Vec<(Vec<u64>, String)>, Refusal> {
    let invalid =
        || Refusal::invalid("The policy's subject isn't a valid X.500 distinguished name.");
    let mut attributes = Vec::new();
    let mut rest = text.chars().peekable();
    if text.trim().is_empty() {
        return Ok(attributes);
    }
    loop {
        let mut name = String::new();
        loop {
            match rest.next() {
                Some('=') => break,
                Some(character) => name.push(character),
                None => return Err(invalid()),
            }
        }
        while rest.next_if(|next| next.is_whitespace()).is_some() {}
        let mut value = String::new();
        let mut next;
        if rest.next_if_eq(&'"').is_some() {
            loop {
                match rest.next() {
                    Some('"') if rest.next_if_eq(&'"').is_some() => value.push('"'),
                    Some('"') => break,
                    Some(character) => value.push(character),
                    None => return Err(invalid()),
                }
            }
            while rest.next_if(|next| next.is_whitespace()).is_some() {}
            next = rest.next();
            if !matches!(next, None | Some(',' | '+')) {
                return Err(invalid());
            }
        } else {
            let mut kept = 0;
            loop {
                next = rest.next();
                match next {
                    None | Some(',' | '+') => break,
                    Some('\\') => {
                        value.push(rest.next().ok_or_else(invalid)?);
                        kept = value.len();
                    }
                    Some('"') => return Err(invalid()),
                    Some(character) => {
                        value.push(character);
                        if !character.is_whitespace() {
                            kept = value.len();
                        }
                    }
                }
            }
            value.truncate(kept);
        }
        if next == Some('+') {
            return Err(Refusal::unserved(
                "Azure Double doesn't serve a subject with several attributes in one relative distinguished name.",
            ));
        }
        attributes.push((attribute_type(name.trim()).ok_or_else(invalid)?, value));
        if next.is_none() {
            return Ok(attributes);
        }
    }
}

/// The object identifier of the attribute that a subject writes as `name`.
fn attribute_type(name: &str) -> Option<Vec<u64>> {
    let dotted = name
        .get(..4)
        .filter(|prefix| prefix.eq_ignore_ascii_case("OID."))
        .and_then(|_| name.get(4..))
        .unwrap_or(name);
    ATTRIBUTES
        .iter()
        .find(|(_, names)| names.iter().any(|known| known.eq_ignore_ascii_case(name)))
        .map(|(oid, _)| oid.to_vec())
        .or_else(|| arcs(dotted))
}

fn ia5(text: &str, what: &str) -> Result<Ia5String, Refusal> {
    Ia5String::try_from(text)
        .ok()
        .filter(|_| !text.trim().is_empty())
        .ok_or_else(|| Refusal::invalid(format!("The policy's {what} '{text}' isn't valid.")))
}

/// The distinguished name of subject `text`. A certificate holds the attributes in the opposite
/// order, as the recorded `VerifyImportCertificatePfx` exchange shows, where the policy's subject
/// reads `E=..., CN=..., C=US` and the certificate begins with the country.
fn distinguished_name(text: &str) -> Result<DistinguishedName, Refusal> {
    let mut name = DistinguishedName::new();
    for (oid, value) in subject_attributes(text)?.into_iter().rev() {
        let kind = DnType::from_oid(&oid);
        if name.get(&kind).is_some() {
            return Err(Refusal::unserved(
                "Azure Double doesn't serve a subject that names one attribute more than once.",
            ));
        }
        let value = if oid == COUNTRY {
            value
                .as_str()
                .try_into()
                .ok()
                .filter(|_| value.len() == 2)
                .map(DnValue::PrintableString)
                .ok_or_else(|| {
                    Refusal::invalid("The policy's subject must name a country by two letters.")
                })?
        } else if oid == EMAIL_ADDRESS || oid == DOMAIN_COMPONENT {
            DnValue::Ia5String(ia5(&value, "subject value")?)
        } else if value.is_empty() {
            return Err(Refusal::invalid(
                "The policy's subject names an attribute without a value.",
            ));
        } else {
            DnValue::Utf8String(value)
        };
        name.push(kind, value);
    }
    Ok(name)
}

fn alternative_names(sans: &Sans) -> Result<Vec<SanType>, Refusal> {
    let mut names = Vec::new();
    for email in &sans.emails {
        names.push(SanType::Rfc822Name(ia5(email, "email")?));
    }
    for name in &sans.dns_names {
        names.push(SanType::DnsName(ia5(name, "DNS name")?));
    }
    for upn in &sans.upns {
        if upn.trim().is_empty() {
            return Err(Refusal::invalid("The policy's upns holds an empty name."));
        }
        names.push(SanType::OtherName((
            USER_PRINCIPAL_NAME.to_vec(),
            OtherNameValue::Utf8String(upn.clone()),
        )));
    }
    for uri in &sans.uris {
        names.push(SanType::URI(ia5(uri, "URI")?));
    }
    for address in &sans.ip_addresses {
        names.push(SanType::IpAddress(address.parse().map_err(|_error| {
            Refusal::invalid(format!("The policy's IP address '{address}' isn't valid."))
        })?));
    }
    Ok(names)
}

/// What a certificate or a request for `policy` holds besides its key, validity and serial number.
/// Building it also checks the policy's names.
pub(crate) fn parameters(policy: &Policy) -> Result<CertificateParams, Refusal> {
    let mut parameters = CertificateParams::default();
    parameters.distinguished_name = distinguished_name(&policy.subject)?;
    parameters.subject_alt_names = policy
        .sans
        .as_ref()
        .map_or_else(|| Ok(Vec::new()), alternative_names)?;
    if parameters.subject_alt_names.is_empty() && policy.subject.trim().is_empty() {
        return Err(Refusal::invalid(
            "The policy's x509_props must name a subject or a subject alternative name.",
        ));
    }
    parameters.is_ca = if policy.ca {
        IsCa::Ca(BasicConstraints::Unconstrained)
    } else {
        IsCa::ExplicitNoCa
    };
    parameters.key_usages = policy
        .key_usage
        .iter()
        .filter_map(|name| key_usage(name))
        .collect();
    parameters.extended_key_usages = policy
        .ekus
        .iter()
        .filter_map(|text| arcs(text))
        .map(ExtendedKeyUsagePurpose::Other)
        .collect();
    Ok(parameters)
}

/// Signs as `rcgen` asks with a key that the vault holds.
struct Signer<'a> {
    material: &'a Material,
    public: Vec<u8>,
}

impl<'a> Signer<'a> {
    fn new(material: &'a Material) -> Self {
        Self {
            material,
            public: material.public(),
        }
    }
}

impl PublicKeyData for Signer<'_> {
    fn der_bytes(&self) -> &[u8] {
        &self.public
    }

    fn algorithm(&self) -> &'static SignatureAlgorithm {
        match self.material {
            Material::Rsa { .. } => &rcgen::PKCS_RSA_SHA256,
            Material::Ec { .. } => &rcgen::PKCS_ECDSA_P256_SHA256,
        }
    }
}

impl SigningKey for Signer<'_> {
    fn sign(&self, msg: &[u8]) -> Result<Vec<u8>, rcgen::Error> {
        self.material
            .sign_x509(digest(&SHA256, msg).as_ref())
            .map_err(|_message| rcgen::Error::RemoteKeyError)
    }
}

fn failed(error: &rcgen::Error) -> Refusal {
    Refusal::invalid(format!("The policy's certificate can't be built: {error}."))
}

/// The time `seconds` after the Unix epoch.
fn system_time(seconds: i64) -> Option<SystemTime> {
    SystemTime::UNIX_EPOCH.checked_add(Duration::from_secs(u64::try_from(seconds).ok()?))
}

/// A certificate for `policy` that `material` signs itself, as the `Self` issuer's are, valid from
/// `not_before` to `not_after`, both in seconds since the Unix epoch.
pub(crate) fn self_signed(
    policy: &Policy,
    material: &Material,
    serial: [u8; 16],
    not_before: i64,
    not_after: i64,
) -> Result<Vec<u8>, Refusal> {
    let time = |seconds| {
        // RFC 5280 section 4.1.2.5 ends at the year 9999.
        system_time(seconds)
            .filter(|_| seconds < 253_402_300_800)
            .map(time::OffsetDateTime::from)
            .ok_or_else(|| Refusal::invalid("The policy's validity_months is out of range."))
    };
    let signer = Signer::new(material);
    let mut parameters = parameters(policy)?;
    parameters.not_before = time(not_before)?;
    parameters.not_after = time(not_after)?;
    let [first, rest @ ..] = serial;
    // A serial number is positive, and its first byte isn't zero so that it keeps its length.
    let serial: Vec<u8> = std::iter::once((first & 0x7f) | 0x40).chain(rest).collect();
    parameters.serial_number = Some(SerialNumber::from(serial));
    let identifier = digest(&SHA256, &signer.public);
    // RFC 7093 section 2, method 1: the leftmost 160 bits of the public key's SHA-256 digest.
    let identifier = identifier.as_ref().iter().copied().take(20).collect();
    parameters.key_identifier_method = KeyIdMethod::PreSpecified(identifier);
    parameters.use_authority_key_identifier_extension = true;
    parameters
        .self_signed(&signer)
        .map(|certificate| certificate.der().to_vec())
        .map_err(|error| failed(&error))
}

/// The certificate request for `policy` with the public key of `material`.
pub(crate) fn request(policy: &Policy, material: &Material) -> Result<Vec<u8>, Refusal> {
    parameters(policy)?
        .serialize_request(&Signer::new(material))
        .map(|request| request.der().to_vec())
        .map_err(|error| failed(&error))
}

/// What the vault reads from a certificate.
#[derive(Debug)]
pub(crate) struct Parsed {
    pub(crate) subject: String,
    /// The alternative names, when the certificate has the extension.
    pub(crate) sans: Option<Sans>,
    pub(crate) ekus: Vec<String>,
    pub(crate) key_usage: Vec<&'static str>,
    pub(crate) ca: bool,
    pub(crate) not_before: i64,
    pub(crate) not_after: i64,
    /// The bytes of the public key, as [`Material::public`] gives them.
    pub(crate) public: Vec<u8>,
}

/// Reads the DER certificate `certificate`, which must be the whole input.
pub(crate) fn parse(certificate: &[u8]) -> Result<Parsed, Refusal> {
    parsed(certificate)
        .ok_or_else(|| Refusal::invalid("The value isn't a valid X.509 certificate."))
}

fn parsed(certificate: &[u8]) -> Option<Parsed> {
    let mut outer = Reader::new(certificate);
    let mut fields = outer.nested(der::SEQUENCE).filter(|_| outer.is_empty())?;
    let mut signed = fields.nested(der::SEQUENCE)?;
    fields.expect(der::SEQUENCE)?;
    fields.expect(der::BIT_STRING)?;
    signed.optional(der::CONTEXT_0);
    signed.expect(der::INTEGER)?;
    signed.expect(der::SEQUENCE)?;
    signed.expect(der::SEQUENCE)?;
    let mut validity = signed.nested(der::SEQUENCE)?;
    let (not_before, not_after) = (read_time(&mut validity)?, read_time(&mut validity)?);
    let subject = subject_text(signed.nested(der::SEQUENCE)?)?;
    let mut key = signed.nested(der::SEQUENCE)?;
    key.expect(der::SEQUENCE)?;
    let public = key.expect(der::BIT_STRING)?.strip_prefix(&[0])?.to_vec();
    let mut parsed = Parsed {
        subject,
        sans: None,
        ekus: Vec::new(),
        key_usage: Vec::new(),
        ca: false,
        not_before,
        not_after,
        public,
    };
    while !signed.is_empty() {
        let element = signed.any()?;
        if element.tag == der::CONTEXT_3 {
            let mut extensions = Reader::new(element.content).nested(der::SEQUENCE)?;
            while !extensions.is_empty() {
                read_extension(extensions.nested(der::SEQUENCE)?, &mut parsed)?;
            }
        }
    }
    Some(parsed)
}

fn read_time(validity: &mut Reader<'_>) -> Option<i64> {
    let element = validity.any()?;
    let time = x509_time(element.tag, element.content)?;
    match time.duration_since(SystemTime::UNIX_EPOCH) {
        Ok(after) => i64::try_from(after.as_secs()).ok(),
        Err(before) => i64::try_from(before.duration().as_secs())
            .ok()
            .map(|seconds| -seconds),
    }
}

fn read_extension(mut extension: Reader<'_>, parsed: &mut Parsed) -> Option<()> {
    let oid = extension.expect(der::OID)?;
    extension.optional(der::BOOLEAN);
    let mut value = Reader::new(extension.expect(der::OCTET_STRING)?);
    let is = |arcs: &[u64]| oid == der::oid_content(arcs).as_slice();
    if is(&SUBJECT_ALTERNATIVE_NAME) {
        parsed.sans = Some(read_sans(value.nested(der::SEQUENCE)?)?);
    } else if is(&KEY_USAGE) {
        let bits = value.expect(der::BIT_STRING)?.get(1..)?;
        let set = |index: usize| {
            bits.get(index / 8)
                .is_some_and(|byte| byte & (0x80 >> (index % 8)) != 0)
        };
        parsed.key_usage = KEY_USAGES
            .into_iter()
            .enumerate()
            .filter_map(|(index, name)| set(index).then_some(name))
            .collect();
    } else if is(&EXTENDED_KEY_USAGE) {
        let mut purposes = value.nested(der::SEQUENCE)?;
        while !purposes.is_empty() {
            parsed.ekus.push(dotted(purposes.expect(der::OID)?)?);
        }
    } else if is(&BASIC_CONSTRAINTS) {
        let mut constraints = value.nested(der::SEQUENCE)?;
        parsed.ca = constraints
            .optional(der::BOOLEAN)
            .is_some_and(|element| element.content == [0xff]);
    }
    Some(())
}

fn read_sans(mut names: Reader<'_>) -> Option<Sans> {
    let text = |content: &[u8]| std::str::from_utf8(content).ok().map(str::to_owned);
    let mut sans = Sans::default();
    while !names.is_empty() {
        let name = names.any()?;
        match name.tag {
            0x81 => sans.emails.push(text(name.content)?),
            0x82 => sans.dns_names.push(text(name.content)?),
            0x86 => sans.uris.push(text(name.content)?),
            0x87 => {
                let address = match *name.content {
                    [a, b, c, d] => IpAddr::from([a, b, c, d]),
                    _ => IpAddr::from(<[u8; 16]>::try_from(name.content).ok()?),
                };
                sans.ip_addresses.push(address.to_string());
            }
            der::CONTEXT_0 => {
                let mut other = Reader::new(name.content);
                if other.expect(der::OID)? == der::oid_content(&USER_PRINCIPAL_NAME).as_slice() {
                    let mut value = other.nested(der::CONTEXT_0)?;
                    sans.upns.push(text(value.expect(der::UTF8_STRING)?)?);
                }
            }
            _ => {}
        }
    }
    Some(sans)
}

/// The text of a distinguished name, whose attributes read in the opposite order.
fn subject_text(mut name: Reader<'_>) -> Option<String> {
    let mut parts = Vec::new();
    while !name.is_empty() {
        let mut attributes = name.nested(der::SET)?;
        let mut joined = Vec::new();
        while !attributes.is_empty() {
            let mut attribute = attributes.nested(der::SEQUENCE)?;
            let oid = attribute.expect(der::OID)?;
            let value = attribute.any()?;
            let text = match value.tag {
                der::BMP_STRING => {
                    let units = value.content.chunks(2).map(|pair| match *pair {
                        [high, low] => Some(u16::from_be_bytes([high, low])),
                        _ => None,
                    });
                    String::from_utf16(&units.collect::<Option<Vec<_>>>()?).ok()?
                }
                _ => String::from_utf8_lossy(value.content).into_owned(),
            };
            let known = ATTRIBUTES
                .iter()
                .find(|(arcs, _)| oid == der::oid_content(arcs).as_slice())
                .and_then(|(_, names)| names.first());
            let label = match known {
                Some(label) => (*label).to_owned(),
                None => format!("OID.{}", dotted(oid)?),
            };
            joined.push(format!("{label}={}", quoted(&text)));
        }
        parts.push(joined.join(" + "));
    }
    parts.reverse();
    Some(parts.join(", "))
}

/// A subject value, in double quotes when it holds a character that separates values.
fn quoted(value: &str) -> String {
    let special = value.contains([',', '+', '"', '\\', '=', '<', '>', '#', ';', '\n']);
    if special || value.trim() != value || value.is_empty() {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value.to_owned()
    }
}

/// The PEM block (RFC 7468) of `bytes` under `label`, with lines of 64 characters that end in a
/// line feed.
pub(crate) fn pem(label: &str, bytes: &[u8]) -> String {
    let mut text = format!("-----BEGIN {label}-----\n");
    for (index, character) in STANDARD.encode(bytes).chars().enumerate() {
        if index > 0 && index % 64 == 0 {
            text.push('\n');
        }
        text.push(character);
    }
    text + &format!("\n-----END {label}-----\n")
}

/// The label and bytes of every PEM block in `text`, which may hold other text between them.
pub(crate) fn read_pem(text: &str) -> Result<Vec<(String, Vec<u8>)>, Refusal> {
    let malformed = || Refusal::invalid("The PEM text holds a malformed block.");
    let mut blocks = Vec::new();
    let mut rest = text;
    while let Some((_, after)) = rest.split_once("-----BEGIN ") {
        let (label, after) = after.split_once("-----").ok_or_else(malformed)?;
        let (body, after) = after
            .split_once(&format!("-----END {label}-----"))
            .ok_or_else(malformed)?;
        let body: String = body
            .chars()
            .filter(|character| !character.is_ascii_whitespace())
            .collect();
        let bytes = STANDARD.decode(body).map_err(|_error| malformed())?;
        blocks.push((label.to_owned(), bytes));
        rest = after;
    }
    Ok(blocks)
}

#[cfg(test)]
mod tests;
