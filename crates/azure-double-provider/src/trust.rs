//! [`Origins::tls_client_config`]: the TLS client configuration that trusts what Azure Double
//! trusts, for any HTTPS client a provider runs.
//!
//! Azure Double trusts the roots its HTTPS listeners' certificates chain to, which `azure-double
//! start` sets to the installation root and every root an operator names with `--trust-root`,
//! and exactly the certificates an operator gave with
//! `--host-certificate`, for the names each lists. A provider that calls an issuer outside Azure
//! Double, such as a test issuer that an override names, builds its client from this
//! configuration, so it needs no setting of its own.
//!
//! [`Origins::fetch`] calls only Azure Double's own listeners, so it trusts less: for each name,
//! what the listener presents for it. That is the operator's certificate for a name an operator
//! gave one, and otherwise a certificate that chains to a recorded root.
//!
//! [`Origins::fetch_metadata`] reads a sign-in authority's metadata for every provider that checks
//! a token: like [`Origins::fetch`] from a running listener, and with this configuration from a
//! local issuer outside Azure Double.

use std::error::Error;
use std::fmt::{self, Display};
use std::sync::Arc;

use rustls::client::WebPkiServerVerifier;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, verify_tls12_signature, verify_tls13_signature};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::server::ParsedCertificate;
use rustls::{
    CertificateError, ClientConfig, DigitallySignedStruct, RootCertStore, SignatureScheme,
};

use azure_double_tls::preferred_for;

use crate::Origins;

/// A key that signs test certificates through `ring` directly, so the crate's tests need no
/// crypto-backend feature of `rcgen` (its `ring` feature pulls `x509-parser` into the lock file
/// for `cargo clippy`'s `multiple_crate_versions` lint to see, even though nothing in the
/// workspace activates it). `azure-double-tls` and `azure-double-provider-example` already keep
/// `rcgen` free of that feature the same way; this mirrors their key type for this crate's own
/// tests.
#[cfg(test)]
mod test_support {
    use rcgen::{
        PKCS_ECDSA_P256_SHA256, PublicKeyData, SerialNumber, SignatureAlgorithm, SigningKey,
    };
    use ring::rand::SystemRandom;
    use ring::signature::{ECDSA_P256_SHA256_ASN1_SIGNING, EcdsaKeyPair, KeyPair as _};

    pub(crate) struct EcdsaKey {
        pair: EcdsaKeyPair,
        random: SystemRandom,
    }

    impl EcdsaKey {
        pub(crate) fn generate() -> Self {
            let random = SystemRandom::new();
            let pkcs8 = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, &random)
                .expect("a new key");
            let pair =
                EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, pkcs8.as_ref(), &random)
                    .expect("a usable key");
            Self { pair, random }
        }

        /// A fixed, positive serial number: rcgen needs one to sign without its own random
        /// source, and these tests don't need it to vary.
        pub(crate) fn serial_number() -> SerialNumber {
            SerialNumber::from_slice(&[1])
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
}

/// Why [`Origins::tls_client_config`] returned no configuration.
#[derive(Debug)]
pub struct TrustError(Problem);

#[derive(Debug)]
enum Problem {
    /// Azure Double recorded no root and no certificate, as in plain-HTTP mode.
    Nothing,
    /// Azure Double recorded no root, and no operator's certificate for the name.
    NothingFor(String),
    /// The TLS setup failed, such as for a recorded root that isn't a certificate.
    Tls(rustls::Error),
}

impl Display for TrustError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            Problem::Nothing => {
                f.write_str("Azure Double recorded no root or certificate to trust")
            }
            Problem::NothingFor(name) => write!(
                f,
                "Azure Double recorded no root, and no operator's certificate for {name}"
            ),
            Problem::Tls(error) => write!(f, "TLS: {error}"),
        }
    }
}

impl Error for TrustError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match &self.0 {
            Problem::Nothing | Problem::NothingFor(_) => None,
            Problem::Tls(error) => Some(error),
        }
    }
}

impl Origins {
    /// A TLS client configuration that trusts what Azure Double trusts: a server whose
    /// certificate chains to a root recorded with [`Origins::with_roots`], or whose certificate is
    /// one recorded with [`Origins::with_certificates`] and lists the name the client connects to.
    /// It refuses any other server during the handshake, before a request is sent.
    ///
    /// `azure-double start` records the installation root, each certificate an operator gave with
    /// `--host-certificate`, and each root an operator names with `--trust-root`, so a provider
    /// that builds its HTTPS client from this configuration needs no trust setting of its own.
    /// Use [`Origins::fetch`] to call Azure Double's own listeners, and
    /// [`Origins::fetch_metadata`] to read an authority's metadata; use this for another request
    /// to an issuer outside Azure Double. Building it is cheap; a provider can build one per request.
    ///
    /// # Errors
    ///
    /// Returns an error when Azure Double recorded no root and no certificate, as when it serves
    /// plain HTTP, so an HTTPS client fails closed, or when a recorded root can't be used.
    pub fn tls_client_config(&self) -> Result<Arc<ClientConfig>, TrustError> {
        if self.roots.is_empty() && self.certificates.is_empty() {
            return Err(TrustError(Problem::Nothing));
        }
        let mut certificates: Vec<CertificateDer<'static>> = Vec::new();
        for (_, certificate) in &self.certificates {
            if !certificates
                .iter()
                .any(|known| known.as_ref() == certificate.as_slice())
            {
                certificates.push(CertificateDer::from(certificate.clone()));
            }
        }
        client_config(certificates, &self.roots)
    }

    /// The TLS client configuration [`Origins::fetch`] uses for `name`, which trusts what the
    /// listener presents for it. For a name an operator gave a certificate, chosen as the
    /// listener chooses it, it trusts exactly that certificate and no root. For any other name it
    /// trusts the recorded roots and no operator's certificate.
    pub(crate) fn fetch_config(&self, name: &str) -> Result<Arc<ClientConfig>, TrustError> {
        if let Some((_, certificate)) =
            preferred_for(&self.certificates, name, |(pattern, _)| pattern)
        {
            return client_config(vec![CertificateDer::from(certificate.clone())], &[]);
        }
        if self.roots.is_empty() {
            return Err(TrustError(if self.certificates.is_empty() {
                Problem::Nothing
            } else {
                Problem::NothingFor(name.to_owned())
            }));
        }
        client_config(Vec::new(), &self.roots)
    }
}

/// A client configuration that accepts a server presenting one of `certificates` for a name it
/// lists, or a certificate that chains to one of `roots`.
fn client_config(
    certificates: Vec<CertificateDer<'static>>,
    roots: &[Vec<u8>],
) -> Result<Arc<ClientConfig>, TrustError> {
    let provider = Arc::new(ring_provider());
    let mut store = RootCertStore::empty();
    for root in roots {
        store
            .add(CertificateDer::from(root.clone()))
            .map_err(|error| TrustError(Problem::Tls(error)))?;
    }
    let roots = if store.is_empty() {
        None
    } else {
        let verifier =
            WebPkiServerVerifier::builder_with_provider(Arc::new(store), Arc::clone(&provider))
                .build()
                .map_err(|error| {
                    TrustError(Problem::Tls(rustls::Error::General(error.to_string())))
                })?;
        Some(verifier)
    };
    let verifier = Trusted {
        certificates,
        roots,
        provider: Arc::clone(&provider),
    };
    let config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|error| TrustError(Problem::Tls(error)))?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(verifier))
        .with_no_client_auth();
    Ok(Arc::new(config))
}
/// Accepts a server whose certificate is one an operator gave, byte for byte, when it lists the
/// name the client connects to, or whose certificate chains to a recorded root. It refuses any
/// other, and checks either way that the server holds the certificate's key.
#[derive(Debug)]
struct Trusted {
    certificates: Vec<CertificateDer<'static>>,
    roots: Option<Arc<WebPkiServerVerifier>>,
    provider: Arc<CryptoProvider>,
}

impl ServerCertVerifier for Trusted {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp_response: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        if self
            .certificates
            .iter()
            .any(|certificate| certificate.as_ref() == end_entity.as_ref())
        {
            let parsed = ParsedCertificate::try_from(end_entity)?;
            rustls::client::verify_server_name(&parsed, server_name)?;
            check_validity(end_entity, now)?;
            return Ok(ServerCertVerified::assertion());
        }
        match &self.roots {
            Some(roots) => {
                roots.verify_server_cert(end_entity, intermediates, server_name, ocsp_response, now)
            }
            None => Err(rustls::Error::InvalidCertificate(
                CertificateError::UnknownIssuer,
            )),
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls12_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}

/// Checks `now` against `end_entity`'s validity period. The exact-leaf match above only checks
/// the certificate's name, since it never calls `WebPKI`'s path validation, which is where that
/// check otherwise happens; without this, an operator's certificate would stay trusted after it
/// expires, or before it's valid.
fn check_validity(end_entity: &CertificateDer<'_>, now: UnixTime) -> Result<(), rustls::Error> {
    let bad_encoding = || rustls::Error::InvalidCertificate(CertificateError::BadEncoding);
    let validity = der::leaf_validity(end_entity.as_ref()).ok_or_else(bad_encoding)?;
    if now.as_secs() < validity.not_before.as_secs() {
        return Err(rustls::Error::InvalidCertificate(
            CertificateError::NotValidYetContext {
                time: now,
                not_before: validity.not_before,
            },
        ));
    }
    if now.as_secs() > validity.not_after.as_secs() {
        return Err(rustls::Error::InvalidCertificate(
            CertificateError::ExpiredContext {
                time: now,
                not_after: validity.not_after,
            },
        ));
    }
    Ok(())
}

/// Reads only the `Validity` field (RFC 5280 section 4.1.2.5) out of a DER-encoded X.509
/// certificate, which is all [`check_validity`] needs. This is deliberately narrow rather than a
/// general certificate parser: it walks past the fields that come before `Validity` in
/// `TBSCertificate` without interpreting them, then reads the two `Time` values `Validity` holds.
mod der {
    use std::time::Duration;

    use rustls::pki_types::UnixTime;

    const SEQUENCE: u8 = 0x30;
    const INTEGER: u8 = 0x02;
    const CONTEXT_0: u8 = 0xA0;
    const UTC_TIME: u8 = 0x17;
    const GENERALIZED_TIME: u8 = 0x18;

    /// `notBefore` and `notAfter`, read from a certificate's `Validity` field.
    pub(super) struct Validity {
        pub(super) not_before: UnixTime,
        pub(super) not_after: UnixTime,
    }

    /// The `Validity` field of the leaf certificate `der` encodes, or `None` if `der` doesn't
    /// decode as DER shaped the way RFC 5280 requires up to that field.
    pub(super) fn leaf_validity(der: &[u8]) -> Option<Validity> {
        let (certificate, _) = tlv(der, SEQUENCE)?;
        let (mut tbs, _) = tlv(certificate, SEQUENCE)?;
        if tbs.first() == Some(&CONTEXT_0) {
            // version [0] EXPLICIT INTEGER, present only for a v2 or v3 certificate.
            let (_, rest) = tlv(tbs, CONTEXT_0)?;
            tbs = rest;
        }
        let (_serial, tbs) = tlv(tbs, INTEGER)?;
        let (_signature_algorithm, tbs) = tlv(tbs, SEQUENCE)?;
        let (_issuer, tbs) = tlv(tbs, SEQUENCE)?;
        let (validity, _tbs) = tlv(tbs, SEQUENCE)?;
        let (not_before, rest) = time(validity)?;
        let (not_after, rest) = time(rest)?;
        if !rest.is_empty() {
            return None;
        }
        Some(Validity {
            not_before,
            not_after,
        })
    }

    /// Reads one DER tag-length-value from the front of `input`, checking that its tag equals
    /// `expected_tag`. Returns the value's bytes and the remaining input after it, or `None` for
    /// a tag mismatch, a length that overflows, or a value that runs past the end of `input`.
    fn tlv(input: &[u8], expected_tag: u8) -> Option<(&[u8], &[u8])> {
        let (&tag, rest) = input.split_first()?;
        if tag != expected_tag {
            return None;
        }
        let (&first_length_byte, rest) = rest.split_first()?;
        let (length, rest) = if first_length_byte & 0x80 == 0 {
            (usize::from(first_length_byte), rest)
        } else {
            let count = usize::from(first_length_byte & 0x7F);
            if count == 0 || count > size_of::<usize>() {
                return None;
            }
            let (length_bytes, rest) = rest.split_at_checked(count)?;
            let mut length: usize = 0;
            for &byte in length_bytes {
                length = length.checked_mul(256)?.checked_add(usize::from(byte))?;
            }
            (length, rest)
        };
        rest.split_at_checked(length)
    }

    /// Reads one `Time` (a `UTCTime` or `GeneralizedTime`, RFC 5280 section 4.1.2.5.1/.2) from
    /// the front of `input` and returns it with the remaining input. Refuses any `Time` with
    /// fractional seconds or a UTC offset rather than the `Z` suffix RFC 5280 requires, since
    /// this parser only needs to handle what a certificate is allowed to carry.
    fn time(input: &[u8]) -> Option<(UnixTime, &[u8])> {
        let is_utc = input.first() == Some(&UTC_TIME);
        let (value, rest) = tlv(input, if is_utc { UTC_TIME } else { GENERALIZED_TIME })?;
        let digits = value.strip_suffix(b"Z")?;
        if digits.is_empty() || !digits.iter().all(u8::is_ascii_digit) {
            return None;
        }
        let (year, digits) = if is_utc {
            let (yy, digits) = digits.split_at_checked(2)?;
            let yy = parse_digits(yy)?;
            (if yy < 50 { 2000 + yy } else { 1900 + yy }, digits)
        } else {
            let (yyyy, digits) = digits.split_at_checked(4)?;
            (parse_digits(yyyy)?, digits)
        };
        let (month, digits) = digits.split_at_checked(2)?;
        let (day, digits) = digits.split_at_checked(2)?;
        let (hour, digits) = digits.split_at_checked(2)?;
        let (minute, digits) = digits.split_at_checked(2)?;
        let (second, digits) = digits.split_at_checked(2)?;
        if !digits.is_empty() {
            return None;
        }
        let seconds = unix_seconds(
            year,
            parse_digits(month)?,
            parse_digits(day)?,
            parse_digits(hour)?,
            parse_digits(minute)?,
            parse_digits(second)?,
        )?;
        Some((
            UnixTime::since_unix_epoch(Duration::from_secs(seconds)),
            rest,
        ))
    }

    /// The decimal value of `digits`, which [`time`] has already checked are ASCII digits.
    fn parse_digits(digits: &[u8]) -> Option<u32> {
        std::str::from_utf8(digits).ok()?.parse().ok()
    }

    /// Seconds since the Unix epoch for a UTC calendar date and time, or `None` for a date
    /// before the epoch, or a month, day, hour, minute, or second out of range.
    fn unix_seconds(
        year: u32,
        month: u32,
        day: u32,
        hour: u32,
        minute: u32,
        second: u32,
    ) -> Option<u64> {
        if year < 1970 || hour > 23 || minute > 59 || second > 59 || day == 0 {
            return None;
        }
        let days_in_month = match month {
            1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
            4 | 6 | 9 | 11 => 30,
            2 if is_leap_year(year) => 29,
            2 => 28,
            _ => return None,
        };
        if day > days_in_month {
            return None;
        }
        let days_before_month: u64 = match month {
            1 => 0,
            2 => 31,
            3 => 59,
            4 => 90,
            5 => 120,
            6 => 151,
            7 => 181,
            8 => 212,
            9 => 243,
            10 => 273,
            11 => 304,
            12 => 334,
            _ => unreachable!("month is 1..=12, checked above"),
        };
        let leap_day_before_march = u64::from(month > 2 && is_leap_year(year));
        let days_since_epoch = (days_before_civil_year(year) - days_before_civil_year(1970))
            + days_before_month
            + leap_day_before_march
            + u64::from(day - 1);
        Some(
            days_since_epoch * 86_400
                + u64::from(hour) * 3_600
                + u64::from(minute) * 60
                + u64::from(second),
        )
    }

    fn is_leap_year(year: u32) -> bool {
        (year.is_multiple_of(4) && !year.is_multiple_of(100)) || year.is_multiple_of(400)
    }

    /// Days from the start of year 1 (proleptic Gregorian) up to the start of `year`.
    fn days_before_civil_year(year: u32) -> u64 {
        let y = u64::from(year) - 1;
        y * 365 + y / 4 - y / 100 + y / 400
    }

    #[cfg(test)]
    mod tests {
        use std::time::{Duration, UNIX_EPOCH};

        use rcgen::{CertificateParams, IsCa};

        use super::leaf_validity;
        use crate::trust::test_support::EcdsaKey;

        #[test]
        fn reads_the_validity_a_certificate_was_built_with() {
            let not_before = UNIX_EPOCH + Duration::from_hours(500_000);
            let not_after = not_before + Duration::from_hours(1);
            let mut params =
                CertificateParams::new(vec!["example.test".to_owned()]).expect("a valid name");
            params.is_ca = IsCa::ExplicitNoCa;
            params.not_before = not_before.into();
            params.not_after = not_after.into();
            params.serial_number = Some(EcdsaKey::serial_number());
            let key = EcdsaKey::generate();
            let certificate = params.self_signed(&key).expect("a self-signed certificate");

            let validity = leaf_validity(certificate.der()).expect("a parseable validity");

            assert_eq!(
                validity.not_before.as_secs(),
                not_before
                    .duration_since(UNIX_EPOCH)
                    .expect("a time after 1970")
                    .as_secs()
            );
            assert_eq!(
                validity.not_after.as_secs(),
                not_after
                    .duration_since(UNIX_EPOCH)
                    .expect("a time after 1970")
                    .as_secs()
            );
        }

        #[test]
        fn refuses_input_too_short_to_hold_a_certificate() {
            assert!(leaf_validity(&[]).is_none());
            assert!(leaf_validity(&[0x30]).is_none());
            assert!(leaf_validity(&[0x30, 0x02, 0x30]).is_none());
        }

        #[test]
        fn refuses_a_length_that_runs_past_the_input() {
            // A SEQUENCE claiming a 0x7F-byte body when none follows.
            assert!(leaf_validity(&[0x30, 0x7F]).is_none());
        }

        #[test]
        fn refuses_a_length_prefix_with_no_length_bytes() {
            // A SEQUENCE whose length byte claims the long form with zero following bytes.
            assert!(leaf_validity(&[0x30, 0x80]).is_none());
        }
    }
}

fn ring_provider() -> CryptoProvider {
    #[expect(
        deprecated,
        reason = "rustls 0.23.48 deprecates the ring provider, which Azure Double's listeners use"
    )]
    rustls::crypto::ring::default_provider()
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    use rcgen::{CertificateParams, IsCa};
    use rustls::client::danger::ServerCertVerifier as _;

    use super::{CertificateDer, CertificateError, ServerName, Trusted, UnixTime, ring_provider};
    use crate::trust::test_support::EcdsaKey;

    /// A self-signed certificate for `name`, valid from `not_before` to `not_after`.
    fn self_signed(
        name: &str,
        not_before: SystemTime,
        not_after: SystemTime,
    ) -> CertificateDer<'static> {
        let mut params = CertificateParams::new(vec![name.to_owned()]).expect("a valid name");
        params.is_ca = IsCa::ExplicitNoCa;
        params.not_before = not_before.into();
        params.not_after = not_after.into();
        params.serial_number = Some(EcdsaKey::serial_number());
        let key = EcdsaKey::generate();
        params
            .self_signed(&key)
            .expect("a self-signed certificate")
            .der()
            .clone()
    }

    /// The exact-leaf verifier that trusts only `certificate`, for the name it lists.
    fn exact_leaf(certificate: CertificateDer<'static>) -> Trusted {
        Trusted {
            certificates: vec![certificate],
            roots: None,
            provider: std::sync::Arc::new(ring_provider()),
        }
    }

    fn unix_time(at: SystemTime) -> UnixTime {
        UnixTime::since_unix_epoch(at.duration_since(UNIX_EPOCH).expect("a time after 1970"))
    }

    /// A fixed instant every test in this module runs "now" at, so a test controls every input
    /// instead of reading the real clock.
    fn now() -> SystemTime {
        UNIX_EPOCH + Duration::from_hours(500_000)
    }

    #[test]
    fn exact_leaf_match_refuses_an_expired_certificate() {
        let now = now();
        let certificate = self_signed(
            "example.test",
            now - Duration::from_secs(7200),
            now - Duration::from_secs(3600),
        );
        let verifier = exact_leaf(certificate.clone());
        let name = ServerName::try_from("example.test").expect("a server name");
        let result = verifier.verify_server_cert(&certificate, &[], &name, &[], unix_time(now));
        assert!(
            matches!(
                result,
                Err(rustls::Error::InvalidCertificate(
                    CertificateError::ExpiredContext { .. }
                ))
            ),
            "{result:?}"
        );
    }

    #[test]
    fn exact_leaf_match_refuses_a_certificate_not_yet_valid() {
        let now = now();
        let certificate = self_signed(
            "example.test",
            now + Duration::from_secs(3600),
            now + Duration::from_secs(7200),
        );
        let verifier = exact_leaf(certificate.clone());
        let name = ServerName::try_from("example.test").expect("a server name");
        let result = verifier.verify_server_cert(&certificate, &[], &name, &[], unix_time(now));
        assert!(
            matches!(
                result,
                Err(rustls::Error::InvalidCertificate(
                    CertificateError::NotValidYetContext { .. }
                ))
            ),
            "{result:?}"
        );
    }

    #[test]
    fn exact_leaf_match_accepts_a_certificate_within_its_validity_period() {
        let now = now();
        let certificate = self_signed(
            "example.test",
            now - Duration::from_secs(3600),
            now + Duration::from_secs(3600),
        );
        let verifier = exact_leaf(certificate.clone());
        let name = ServerName::try_from("example.test").expect("a server name");
        let result = verifier.verify_server_cert(&certificate, &[], &name, &[], unix_time(now));
        assert!(result.is_ok(), "{result:?}");
    }
}
