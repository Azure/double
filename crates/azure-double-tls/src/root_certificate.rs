//! An installation root certificate without its key, as `azure-double certificate export`
//! prints it, read from a file someone supplies.

use std::error::Error;
use std::fmt;
use std::time::SystemTime;

use ring::digest::{SHA256, digest};
use rustls::pki_types::CertificateDer;

use crate::der;
use crate::key::EcdsaPublicKey;
use crate::root::{BACKDATE, ROOT_LIFETIME, TBS_FIELDS, certificate_parts, check_is_root_for, hex};

/// An installation root certificate without its key.
///
/// It is a certificate Azure Double could have generated: every field but the serial number and
/// validity is the one [`crate::InstallationRoot::generate`] sets for its key, its own key signed
/// it, it is valid now, and it is valid for no longer than a generated root. It can't certify
/// more than an installation root does.
#[derive(Debug, Clone)]
pub struct RootCertificate {
    certificate: CertificateDer<'static>,
}

/// Why a file doesn't hold exactly one installation root certificate.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum RootCertificateError {
    /// The file holds a private key.
    PrivateKey,
    /// The file holds this many certificates, not one.
    CertificateCount(usize),
    /// The file holds something other than a PEM or DER certificate.
    NotCertificate,
    /// The certificate isn't an installation root, for this reason.
    NotRoot(String),
}

impl RootCertificate {
    /// Reads the certificate in `contents`, one PEM `CERTIFICATE` block with optional
    /// surrounding whitespace, or one DER certificate with no extra bytes, and checks that
    /// it is an installation root valid at `now`.
    ///
    /// # Errors
    ///
    /// Returns a [`RootCertificateError`] when `contents` holds a private key, anything but
    /// exactly one certificate, or a certificate that isn't an installation root.
    pub fn from_file_contents(
        contents: &[u8],
        now: SystemTime,
    ) -> Result<Self, RootCertificateError> {
        if holds_private_key(contents) {
            return Err(RootCertificateError::PrivateKey);
        }
        let text = contents.trim_ascii();
        let certificate = if text.starts_with(b"-----BEGIN ") {
            read_pem(text)?
        } else if text.is_empty() {
            return Err(RootCertificateError::CertificateCount(0));
        } else {
            contents.to_vec()
        };
        if certificate_parts(&certificate).is_none() {
            return Err(RootCertificateError::NotCertificate);
        }
        check_is_root(&certificate, now).map_err(RootCertificateError::NotRoot)?;
        Ok(Self {
            certificate: CertificateDer::from(certificate),
        })
    }

    /// The certificate in DER form.
    #[must_use]
    pub fn certificate_der(&self) -> &CertificateDer<'static> {
        &self.certificate
    }

    /// The public certificate in PEM form, as client CA bundles read it.
    #[must_use]
    pub fn certificate_pem(&self) -> String {
        pem::encode_config(
            &pem::Pem::new("CERTIFICATE", self.certificate.as_ref()),
            crate::root::pem_config(),
        )
    }

    /// The SHA-256 fingerprint of the certificate, written as
    /// [`crate::InstallationRoot::fingerprint`] writes it.
    #[must_use]
    pub fn fingerprint(&self) -> String {
        hex(digest(&SHA256, &self.certificate).as_ref(), ":")
    }
}

impl fmt::Display for RootCertificateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::PrivateKey => write!(f, "it holds a private key"),
            Self::CertificateCount(0) => write!(f, "it holds no certificate"),
            Self::CertificateCount(count) => {
                write!(f, "it holds {count} certificates, not one")
            }
            Self::NotCertificate => write!(f, "it isn't exactly one PEM or DER certificate"),
            Self::NotRoot(reason) => {
                write!(f, "it isn't an Azure Double installation root: {reason}")
            }
        }
    }
}

impl Error for RootCertificateError {}

/// Whether `contents` has a line that begins a PEM private key block, such as `-----BEGIN
/// PRIVATE KEY-----` or `-----BEGIN EC PRIVATE KEY-----`. Only a block's label shows a key: the
/// bytes of a DER certificate, such as its serial number, may spell anything, and the DER parser
/// refuses a file with bytes after the certificate.
fn holds_private_key(contents: &[u8]) -> bool {
    contents.split(|&byte| byte == b'\n').any(|line| {
        line.trim_ascii()
            .strip_prefix(b"-----BEGIN ")
            .and_then(|rest| rest.strip_suffix(b"-----"))
            .is_some_and(|label| label.ends_with(b"PRIVATE KEY"))
    })
}

/// Reads one certificate block, checking the framing and payload that the PEM decoder can skip.
fn read_pem(contents: &[u8]) -> Result<Vec<u8>, RootCertificateError> {
    let invalid = RootCertificateError::NotCertificate;
    let Ok(text) = std::str::from_utf8(contents) else {
        return Err(invalid);
    };
    let Ok(blocks) = pem::parse_many(text) else {
        return Err(invalid);
    };
    if blocks.iter().any(|block| block.tag() != "CERTIFICATE") {
        return Err(invalid);
    }
    let [only] = blocks.as_slice() else {
        return Err(if blocks.is_empty() {
            invalid
        } else {
            RootCertificateError::CertificateCount(blocks.len())
        });
    };
    let mut lines = text.lines();
    if lines.next() != Some("-----BEGIN CERTIFICATE-----")
        || lines.next_back() != Some("-----END CERTIFICATE-----")
        || only.headers().iter().next().is_some()
        || !lines.flat_map(str::bytes).all(|byte| {
            byte.is_ascii_alphanumeric() || byte.is_ascii_whitespace() || b"+/=".contains(&byte)
        })
    {
        return Err(invalid);
    }
    Ok(only.contents().to_vec())
}

/// Checks that `certificate` is an installation root valid at `now`, or says why it isn't.
fn check_is_root(certificate: &[u8], now: SystemTime) -> Result<(), String> {
    let field = |name| {
        let (tbs, _, _) = certificate_parts(certificate)?;
        let position = TBS_FIELDS.iter().position(|field| *field == name)?;
        der::sequence(tbs.encoded)?.get(position).copied()
    };
    let point = field("subject public key")
        .and_then(|key| match der::sequence(key.encoded)?.as_slice() {
            [_, bits] if bits.tag == der::BIT_STRING => match bits.contents.split_first() {
                Some((&0, point)) => Some(point),
                _ => None,
            },
            _ => None,
        })
        .ok_or("its public key can't be read")?;
    check_is_root_for(&EcdsaPublicKey(point), certificate)?;
    let validity = field("validity")
        .and_then(
            |validity| match der::sequence(validity.encoded)?.as_slice() {
                [not_before, not_after] => Some((
                    x509_time(not_before.tag, not_before.contents)?,
                    x509_time(not_after.tag, not_after.contents)?,
                )),
                _ => None,
            },
        )
        .ok_or("its validity can't be read")?;
    let (not_before, not_after) = validity;
    if now < not_before {
        let (date, time) = utc(not_before);
        return Err(format!("it isn't valid until {date}T{time}Z"));
    }
    if now > not_after {
        return Err(format!("it expired on {}", utc(not_after).0));
    }
    match not_after.duration_since(not_before) {
        Ok(lifetime) if lifetime <= BACKDATE + ROOT_LIFETIME => Ok(()),
        _ => Err(format!(
            "it's valid for longer than the {} days of a root Azure Double creates",
            ROOT_LIFETIME.as_secs() / 86_400
        )),
    }
}

/// The UTC date, as `YYYY-MM-DD`, and time of day, as `HH:MM:SS`, of `instant`.
fn utc(instant: SystemTime) -> (String, String) {
    let at = time::OffsetDateTime::from(instant);
    (
        format!(
            "{:04}-{:02}-{:02}",
            at.year(),
            u8::from(at.month()),
            at.day()
        ),
        format!("{:02}:{:02}:{:02}", at.hour(), at.minute(), at.second()),
    )
}

/// Reads an X.509 `Time` from its DER tag `tag` and value `contents`.
///
/// The time is a `UTCTime` (tag 0x17) or a `GeneralizedTime` (tag 0x18) in the form RFC 5280
/// section 4.1.2.5 requires, with seconds, no fraction, and `Z`. Returns `None` for any other tag
/// or form, or a field out of range.
pub fn x509_time(tag: u8, contents: &[u8]) -> Option<SystemTime> {
    const UTC_TIME: u8 = 0x17;
    const GENERALIZED_TIME: u8 = 0x18;
    let digits = contents.strip_suffix(b"Z")?;
    if !digits.iter().all(u8::is_ascii_digit) {
        return None;
    }
    let number = |range: std::ops::Range<usize>| {
        std::str::from_utf8(digits.get(range)?)
            .ok()?
            .parse::<u16>()
            .ok()
    };
    let (year, rest) = match (tag, digits.len()) {
        (UTC_TIME, 12) => {
            let year = number(0..2)?;
            (if year >= 50 { 1900 + year } else { 2000 + year }, 2)
        }
        (GENERALIZED_TIME, 14) => (number(0..4)?, 4),
        _ => return None,
    };
    let part = |at: usize| u8::try_from(number(rest + at..rest + at + 2)?).ok();
    let date = time::Date::from_calendar_date(
        i32::from(year),
        time::Month::try_from(part(0)?).ok()?,
        part(2)?,
    )
    .ok()?;
    let at = date.with_hms(part(4)?, part(6)?, part(8)?).ok()?;
    Some(at.assume_utc().into())
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::{RootCertificate, RootCertificateError, x509_time};
    use crate::InstallationRoot;
    use crate::test_support::{OperatorAuthority, now, pem_text};

    #[test]
    fn a_generated_root_reads_back_in_pem_and_der_form() {
        let root = InstallationRoot::generate(now()).unwrap();
        let pem = root.certificate_pem();
        for contents in [
            pem.clone().into_bytes(),
            format!("\r\n{}\r\n", pem.replace('\n', "\r\n")).into_bytes(),
            root.certificate_der().to_vec(),
        ] {
            let read = RootCertificate::from_file_contents(&contents, now()).unwrap();
            assert_eq!(read.certificate_der(), root.certificate_der());
            assert_eq!(read.fingerprint(), root.fingerprint());
        }
    }

    #[test]
    fn a_root_is_valid_only_from_an_hour_before_it_was_made_for_ten_years() {
        let root = InstallationRoot::generate(now()).unwrap();
        let pem = root.certificate_pem();
        let at = |time| RootCertificate::from_file_contents(pem.as_bytes(), time).map(|_| ());
        let day = Duration::from_hours(24);
        assert_eq!(at(now() - Duration::from_hours(1)), Ok(()));
        assert_eq!(at(now() + 3650 * day), Ok(()));
        let invalid = |reason: &str| Err(RootCertificateError::NotRoot(reason.to_owned()));
        let second = Duration::from_secs(1);
        assert_eq!(
            at(now() - Duration::from_hours(1) - second),
            invalid("it isn't valid until 2027-01-15T07:00:00Z")
        );
        assert_eq!(
            at(now() + 3650 * day + second),
            invalid("it expired on 2037-01-12")
        );
    }

    #[test]
    fn another_authority_is_not_a_root() {
        let authority = OperatorAuthority::new();
        let pem = pem_text("CERTIFICATE", authority.certificate());
        assert!(matches!(
            RootCertificate::from_file_contents(pem.as_bytes(), now()),
            Err(RootCertificateError::NotRoot(_))
        ));
    }

    #[test]
    fn reads_utc_and_generalized_times() {
        let read = x509_time;
        let seconds = |time: std::time::SystemTime| {
            time.duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_secs()
        };
        assert_eq!(read(0x17, b"700101000001Z").map(seconds), Some(1));
        assert_eq!(
            read(0x17, b"491231235959Z").map(seconds),
            Some(2_524_607_999)
        );
        assert_eq!(
            read(0x18, b"20500101000000Z").map(seconds),
            Some(2_524_608_000)
        );
        for (tag, text) in [
            (0x17, &b"700101000001"[..]),
            (0x17, b"7001010000+1Z"),
            (0x17, b"7001010000001Z"),
            (0x18, b"19700101000000.5Z"),
            (0x18, b"19700101000000+0100"),
            (0x17, b"701301000000Z"),
            (0x17, b"700101240000Z"),
            (0x18, b"700101000000Z"),
            (0x04, b"700101000000Z"),
        ] {
            assert_eq!(read(tag, text), None, "{}", String::from_utf8_lossy(text));
        }
    }
}
