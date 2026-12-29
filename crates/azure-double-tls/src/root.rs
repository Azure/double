//! The installation root: a certificate authority unique to one installation, limited by X.509
//! name constraints to local names, and the leaves it issues.

use std::error::Error;
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use rcgen::{
    BasicConstraints, CertificateParams, DistinguishedName, DnType, ExtendedKeyUsagePurpose, IsCa,
    Issuer, KeyIdMethod, KeyUsagePurpose, PublicKeyData, SerialNumber,
};
use ring::digest::{SHA256, digest};
use ring::signature::{ECDSA_P256_SHA256_ASN1, UnparsedPublicKey};
use rustls::pki_types::pem::PemObject as _;
use rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer};
use rustls::sign::CertifiedKey;

use crate::der;
use crate::key::{EcdsaKey, random_bytes};
use crate::local_names::{leaf_names, name_constraints};
#[cfg(any(unix, windows))]
use crate::storage::StateDirectory;

/// The file in the state directory that holds the root's private key and certificate.
pub const ROOT_FILE_NAME: &str = "installation-root.pem";

/// How far before `now` certificates become valid, so a client whose clock runs slightly behind
/// still accepts them.
pub(crate) const BACKDATE: Duration = Duration::from_hours(1);

/// How long after `now` the root stays valid: 3,650 days.
pub(crate) const ROOT_LIFETIME: Duration = Duration::from_hours(3650 * 24);

/// How long after `now` a leaf stays valid: 397 days, under the 825-day limit that Apple
/// platforms set for every TLS server certificate, including those from roots a person adds.
const LEAF_LIFETIME: Duration = Duration::from_hours(397 * 24);

/// A certificate authority unique to one installation.
///
/// Its name constraints permit only DNS `localhost` and its subdomains, IPv4 127.0.0.0/8, and
/// IPv6 `::1`, and its extended key usage lists only TLS server authentication. A verifier that
/// enforces name constraints rejects any certificate it signs for another DNS name or IP address.
/// The constraints don't limit email addresses, URIs, or other name forms, which a TLS client
/// doesn't check against the server's name.
pub struct InstallationRoot {
    key: EcdsaKey,
    certificate: CertificateDer<'static>,
}

impl InstallationRoot {
    /// Generates a root with a new key from the operating system's random source. The root is
    /// valid from one hour before `now` for ten years.
    ///
    /// # Errors
    ///
    /// Returns [`RootError::Certificate`] when the operating system's random source or signing
    /// fails.
    pub fn generate(now: SystemTime) -> Result<Self, RootError> {
        let key = EcdsaKey::generate().map_err(RootError::Certificate)?;
        let mut params = root_params(&key);
        params.not_before = (now - BACKDATE).into();
        params.not_after = (now + ROOT_LIFETIME).into();
        params.serial_number = Some(random_serial()?);
        let certificate = params
            .self_signed(&key)
            .map_err(RootError::Certificate)?
            .der()
            .clone();
        Ok(Self { key, certificate })
    }

    /// Loads the root from [`ROOT_FILE_NAME`] in `directory`, or generates it and stores it there
    /// when the file does not exist. When two processes create the root at once, both get the
    /// one that reached the file first.
    ///
    /// The directory, and any missing parent this creates, is openable only by its owner. The
    /// root is read from and written to it only when both belong to the current user and no other
    /// user can read the file or change the directory. Symbolic links are refused rather than
    /// followed. The folders above the directory aren't checked, so it must not sit under a
    /// folder another user can change.
    ///
    /// On Windows, the counterpart of owner-only is an access list that grants access only to
    /// the current user, `SYSTEM`, and Administrators, the way Unix lets the owner and the
    /// superuser in. Junctions are refused too. Only Unix and Windows systems keep a root.
    /// Elsewhere this returns [`RootError::Unsupported`], because the crate can't check who can
    /// read or change a file there.
    ///
    /// # Errors
    ///
    /// Returns [`RootError::NotPrivate`] when the directory or the file fails those checks,
    /// [`RootError::Io`] when either cannot be read or written, [`RootError::Malformed`] when
    /// the file does not hold a root, and [`RootError::Unsupported`] on a system that is neither
    /// Unix nor Windows.
    #[cfg(any(unix, windows))]
    pub fn load_or_create(directory: &Path, now: SystemTime) -> Result<Self, RootError> {
        let state = StateDirectory::open(directory)?;
        match state.read(ROOT_FILE_NAME)? {
            Some(contents) => Self::from_file_contents(&state.path_of(ROOT_FILE_NAME), &contents),
            None => Self::create(&state, now),
        }
    }

    /// Loads the root from [`ROOT_FILE_NAME`] in `directory`, or returns `None` when the
    /// directory or the file does not exist. Creates nothing, so a command that only needs an
    /// existing root leaves the state directory as it found it.
    ///
    /// The checks [`InstallationRoot::load_or_create`] makes apply.
    ///
    /// # Errors
    ///
    /// Returns the errors [`InstallationRoot::load_or_create`] returns.
    #[cfg(any(unix, windows))]
    pub fn load(directory: &Path) -> Result<Option<Self>, RootError> {
        let Some(state) = StateDirectory::open_existing(directory)? else {
            return Ok(None);
        };
        state
            .read(ROOT_FILE_NAME)?
            .map(|contents| Self::from_file_contents(&state.path_of(ROOT_FILE_NAME), &contents))
            .transpose()
    }

    /// Generates a root and stores it in `directory` in place of the root there, if any. The
    /// file is replaced in one step, so a reader sees the old root or the new one. The old key
    /// is gone afterward.
    ///
    /// The checks [`InstallationRoot::load_or_create`] makes on the directory apply.
    ///
    /// # Errors
    ///
    /// Returns [`RootError::NotPrivate`] when the directory fails those checks,
    /// [`RootError::Io`] when the file can't be written, and [`RootError::Certificate`] when
    /// generating the root fails.
    #[cfg(any(unix, windows))]
    pub fn replace(directory: &Path, now: SystemTime) -> Result<Self, RootError> {
        let state = StateDirectory::open(directory)?;
        let root = Self::generate(now)?;
        state.replace(
            &temporary_name(ROOT_FILE_NAME)?,
            &state,
            ROOT_FILE_NAME,
            root.file_contents().as_bytes(),
        )?;
        Ok(root)
    }

    /// Returns [`RootError::Unsupported`]: only Unix and Windows systems keep a root.
    ///
    /// # Errors
    ///
    /// Always returns [`RootError::Unsupported`] for `directory`.
    #[cfg(not(any(unix, windows)))]
    pub fn load_or_create(directory: &Path, now: SystemTime) -> Result<Self, RootError> {
        let _ = now;
        Err(RootError::Unsupported {
            path: directory.to_owned(),
        })
    }

    /// Generates a root and publishes it in `state` without replacing a root file that is
    /// already there. When another process published one first, returns that root instead.
    #[cfg(any(unix, windows))]
    fn create(state: &StateDirectory, now: SystemTime) -> Result<Self, RootError> {
        let root = Self::generate(now)?;
        let temporary = temporary_name(ROOT_FILE_NAME)?;
        if state.publish(ROOT_FILE_NAME, &temporary, root.file_contents().as_bytes())? {
            return Ok(root);
        }
        let path = state.path_of(ROOT_FILE_NAME);
        let Some(contents) = state.read(ROOT_FILE_NAME)? else {
            return Err(RootError::Io {
                path,
                source: io::ErrorKind::NotFound.into(),
            });
        };
        Self::from_file_contents(&path, &contents)
    }

    /// Reads a root from the contents of its file. The certificate must be one that
    /// [`InstallationRoot::generate`] makes for the stored key, so a planted file can't widen what
    /// the root certifies. The issuer name is derived from the key, so the loaded root signs leaves
    /// that chain to the stored certificate.
    #[cfg_attr(
        all(not(unix), not(windows), not(test)),
        expect(dead_code, reason = "only Unix and Windows systems keep a root file")
    )]
    fn from_file_contents(path: &Path, contents: &[u8]) -> Result<Self, RootError> {
        let malformed = |reason: String| RootError::Malformed {
            path: path.to_owned(),
            reason,
        };
        let pkcs8 = PrivatePkcs8KeyDer::from_pem_slice(contents)
            .map_err(|error| malformed(format!("no PKCS #8 private key: {error}")))?;
        let certificate = CertificateDer::from_pem_slice(contents)
            .map_err(|error| malformed(format!("no certificate: {error}")))?;
        let key = EcdsaKey::from_pkcs8(pkcs8.secret_pkcs8_der())
            .map_err(|error| malformed(format!("the key is not ECDSA P-256: {error}")))?;
        check_is_root_for(&key, &certificate).map_err(malformed)?;
        Ok(Self { key, certificate })
    }

    /// The root file's contents: the private key, then the certificate, in PEM form.
    #[cfg_attr(
        not(any(unix, windows)),
        expect(dead_code, reason = "only Unix and Windows systems keep a root file")
    )]
    fn file_contents(&self) -> String {
        let key = pem::Pem::new("PRIVATE KEY", self.key.pkcs8());
        format!(
            "{}{}",
            pem::encode_config(&key, pem_config()),
            self.certificate_pem()
        )
    }

    /// The root certificate in DER form.
    #[must_use]
    pub fn certificate_der(&self) -> &CertificateDer<'static> {
        &self.certificate
    }

    /// The root certificate in PEM form, as trust stores and `SSL_CERT_DIR` read it.
    #[must_use]
    pub fn certificate_pem(&self) -> String {
        let certificate = pem::Pem::new("CERTIFICATE", self.certificate.as_ref());
        pem::encode_config(&certificate, pem_config())
    }

    /// Whether `bundle`, a PEM file of certificates such as a system trust store's bundle, holds
    /// this root certificate. It compares each certificate's DER, so line wrapping and the text
    /// between blocks don't matter. `None` means `bundle` isn't PEM.
    #[must_use]
    pub fn is_in_pem_bundle(&self, bundle: &str) -> Option<bool> {
        let blocks = pem::parse_many(bundle).ok()?;
        Some(blocks.iter().any(|block| {
            block.tag() == "CERTIFICATE" && block.contents() == self.certificate.as_ref()
        }))
    }

    /// The SHA-256 fingerprint of the root certificate, as uppercase hexadecimal byte pairs
    /// separated by colons.
    #[must_use]
    pub fn fingerprint(&self) -> String {
        hex(digest(&SHA256, &self.certificate).as_ref(), ":")
    }

    /// Issues the leaf a run's listeners present: a server certificate for `localhost`, 127.0.0.1,
    /// `::1` and each name in `served`, as [`crate::leaf_names`] lists them, with a new key, valid
    /// from one hour before `now` for 397 days. The caller passes only names the root's constraints
    /// cover, such as those [`crate::is_served_name`] accepts; a client's verifier rejects any
    /// other.
    ///
    /// # Errors
    ///
    /// Returns [`RootError::Certificate`] when key generation or signing fails, and
    /// [`RootError::Key`] when rustls rejects the new key.
    pub fn issue_leaf<'a>(
        &self,
        served: impl IntoIterator<Item = &'a str>,
        now: SystemTime,
    ) -> Result<CertifiedKey, RootError> {
        let names = leaf_names(served);
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let (certificate, key) = self.issue_unchecked(&names, now)?;
        let signing_key = key.rustls_signing_key().map_err(RootError::Key)?;
        Ok(CertifiedKey::new(vec![certificate], signing_key))
    }

    /// Issues a server certificate with a new key for the given names. Nothing here checks the
    /// names against the root's name constraints; verifiers enforce them.
    fn issue_unchecked(
        &self,
        names: &[&str],
        now: SystemTime,
    ) -> Result<(CertificateDer<'static>, EcdsaKey), RootError> {
        let key = EcdsaKey::generate().map_err(RootError::Certificate)?;
        let subject_names: Vec<String> = names.iter().map(|name| (*name).to_owned()).collect();
        let mut params = CertificateParams::new(subject_names).map_err(RootError::Certificate)?;
        let mut subject = DistinguishedName::new();
        if let Some(first) = names.first() {
            subject.push(DnType::CommonName, *first);
        }
        params.distinguished_name = subject;
        params.is_ca = IsCa::ExplicitNoCa;
        params.key_usages = vec![KeyUsagePurpose::DigitalSignature];
        params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
        params.use_authority_key_identifier_extension = true;
        params.key_identifier_method = KeyIdMethod::PreSpecified(key.key_identifier());
        params.not_before = (now - BACKDATE).into();
        params.not_after = (now + LEAF_LIFETIME).into();
        params.serial_number = Some(random_serial()?);
        let issuer_params = issuer_params(&self.key);
        let issuer = Issuer::from_params(&issuer_params, &self.key);
        let certificate = params
            .signed_by(&key, &issuer)
            .map_err(RootError::Certificate)?;
        Ok((certificate.der().clone(), key))
    }
}

/// The parts of the root's certificate that an issuer needs: its name, key identifier, and key
/// usages. All three derive from the key, so a root loaded from its file issues the same way as
/// the root that wrote it.
fn issuer_params(key: &impl PublicKeyData) -> CertificateParams {
    let key_identifier = crate::key::key_identifier(key);
    let mut name = DistinguishedName::new();
    name.push(DnType::OrganizationName, "Azure Double");
    name.push(
        DnType::CommonName,
        format!("Azure Double Local Root {}", hex(&key_identifier[..4], "")),
    );
    let mut params = CertificateParams::default();
    params.distinguished_name = name;
    params.key_identifier_method = KeyIdMethod::PreSpecified(key_identifier);
    params.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
    params
}

/// The root certificate's fields except its serial number and validity. All of them derive from
/// the key.
fn root_params(key: &impl PublicKeyData) -> CertificateParams {
    let mut params = issuer_params(key);
    params.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
    params.name_constraints = Some(name_constraints());
    params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
    params
}

/// The names of a certificate's `TBSCertificate` fields, in order, as RFC 5280 section 4.1 lists
/// them. The root has no unique identifiers.
pub(crate) const TBS_FIELDS: [&str; 8] = [
    "version",
    "serial number",
    "signature algorithm",
    "issuer",
    "validity",
    "subject",
    "subject public key",
    "extensions",
];

/// The fields that may differ between two roots for the same key.
const FREE_FIELDS: [&str; 2] = ["serial number", "validity"];

/// Checks that `certificate` is a root that [`InstallationRoot::generate`] makes for `key`: each
/// field matches the root rebuilt from the public key except the serial number and validity,
/// the serial number is one RFC 5280 allows, and `key` signed it. A change to the root's fields
/// makes older roots fail this check.
///
/// The rebuilt root is signed with a new key, because only its fields are compared, and the
/// signature algorithm in them depends only on the kind of key.
pub(crate) fn check_is_root_for(
    key: &impl PublicKeyData,
    certificate: &[u8],
) -> Result<(), String> {
    let mut params = root_params(key);
    params.serial_number = Some(SerialNumber::from(1_u64));
    let rebuild_failed = |error| format!("cannot rebuild the root for the key: {error}");
    let signer = EcdsaKey::generate().map_err(rebuild_failed)?;
    let issuer = Issuer::from_params(&params, &signer);
    let expected = params.signed_by(key, &issuer).map_err(rebuild_failed)?;
    let (expected_tbs, expected_algorithm, _) =
        certificate_parts(expected.der()).ok_or("the rebuilt root is not DER")?;
    let (tbs, algorithm, signature) =
        certificate_parts(certificate).ok_or("the certificate is not DER")?;
    let expected_fields =
        der::sequence(expected_tbs.encoded).ok_or("the rebuilt root is not DER")?;
    let fields = der::sequence(tbs.encoded).ok_or("the certificate is not DER")?;
    if fields.len() != expected_fields.len() || expected_fields.len() != TBS_FIELDS.len() {
        return Err(format!(
            "the certificate has {} fields; the installation root has {}",
            fields.len(),
            TBS_FIELDS.len()
        ));
    }
    for ((field, expected), name) in fields.iter().zip(&expected_fields).zip(TBS_FIELDS) {
        let matches = if FREE_FIELDS.contains(&name) {
            field.tag == expected.tag
        } else {
            field.encoded == expected.encoded
        };
        if !matches {
            return Err(format!(
                "the certificate field '{name}' differs from the installation root's"
            ));
        }
        if name == "serial number" && !is_serial_number(field.contents) {
            return Err(format!(
                "the certificate field '{name}' isn't a positive DER INTEGER in its shortest \
                 form of at most {MAX_SERIAL_NUMBER_LENGTH} bytes, as RFC 5280 section 4.1.2.2 \
                 requires"
            ));
        }
    }
    if algorithm.encoded != expected_algorithm.encoded {
        return Err("its signature algorithm differs from the installation root's".to_owned());
    }
    let Some((&0, signature)) = signature.contents.split_first() else {
        return Err("its signature is not a whole number of bytes".to_owned());
    };
    UnparsedPublicKey::new(&ECDSA_P256_SHA256_ASN1, key.der_bytes())
        .verify(tbs.encoded, signature)
        .map_err(|ring::error::Unspecified| "its key didn't sign it".to_owned())
}

/// The longest serial number RFC 5280 section 4.1.2.2 allows, in bytes.
const MAX_SERIAL_NUMBER_LENGTH: usize = 20;

/// Whether `contents`, the contents of a DER INTEGER, is a serial number RFC 5280 section 4.1.2.2
/// allows: positive, in the shortest form DER requires, and at most 20 bytes long.
fn is_serial_number(contents: &[u8]) -> bool {
    let positive = contents.first().is_some_and(|first| first & 0x80 == 0)
        && contents.iter().any(|&byte| byte != 0);
    let shortest = !matches!(contents, [0x00, second, ..] if second & 0x80 == 0);
    positive && shortest && contents.len() <= MAX_SERIAL_NUMBER_LENGTH
}

/// A certificate's three parts: `tbsCertificate`, `signatureAlgorithm`, and `signatureValue`.
pub(crate) fn certificate_parts(
    certificate: &[u8],
) -> Option<(der::Element<'_>, der::Element<'_>, der::Element<'_>)> {
    match der::sequence(certificate)?.as_slice() {
        [tbs, algorithm, signature]
            if tbs.tag == der::SEQUENCE
                && algorithm.tag == der::SEQUENCE
                && signature.tag == der::BIT_STRING =>
        {
            Some((*tbs, *algorithm, *signature))
        }
        _ => None,
    }
}

/// A random positive serial number of 16 bytes whose first byte is not zero, as RFC 5280 section
/// 4.1.2.2 requires.
fn random_serial() -> Result<SerialNumber, RootError> {
    let mut bytes = random_bytes::<16>().map_err(RootError::Certificate)?;
    bytes[0] = (bytes[0] & 0x7F) | 0x01;
    Ok(SerialNumber::from_slice(&bytes))
}

/// A random name for the temporary file that becomes `name`.
#[cfg(any(unix, windows))]
pub(crate) fn temporary_name(name: &str) -> Result<String, RootError> {
    let suffix = hex(&random_bytes::<8>().map_err(RootError::Certificate)?, "");
    Ok(format!(".{name}.{suffix}.tmp"))
}

/// PEM with LF line endings on every platform.
pub(crate) fn pem_config() -> pem::EncodeConfig {
    pem::EncodeConfig::new().set_line_ending(pem::LineEnding::LF)
}

/// Uppercase hexadecimal byte pairs joined by `separator`.
pub(crate) fn hex(bytes: &[u8], separator: &str) -> String {
    bytes
        .iter()
        .map(|byte| format!("{byte:02X}"))
        .collect::<Vec<_>>()
        .join(separator)
}

impl fmt::Debug for InstallationRoot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("InstallationRoot")
            .field("fingerprint", &self.fingerprint())
            .finish_non_exhaustive()
    }
}

/// Why the installation root could not be loaded, created, or used.
#[derive(Debug)]
#[non_exhaustive]
pub enum RootError {
    /// Reading or writing a file or directory failed.
    Io {
        /// The file or directory.
        path: PathBuf,
        /// The underlying error.
        source: io::Error,
    },
    /// The root file does not hold a PKCS #8 ECDSA P-256 private key and the installation root
    /// certificate for that key.
    Malformed {
        /// The root file.
        path: PathBuf,
        /// What is wrong with it.
        reason: String,
    },
    /// Another user could read or change the root file, or the directory that holds it, so
    /// Azure Double neither reads nor writes it.
    NotPrivate {
        /// The file or directory.
        path: PathBuf,
        /// What makes it unsafe.
        reason: String,
    },
    /// The system is neither Unix nor Windows, so Azure Double can't check who can read or
    /// change the root file, and keeps no root.
    Unsupported {
        /// The state directory.
        path: PathBuf,
    },
    /// Generating a key or signing a certificate failed.
    Certificate(rcgen::Error),
    /// rustls rejected a generated key.
    Key(rustls::Error),
}

impl fmt::Display for RootError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { path, source } => {
                write!(f, "cannot access {}: {source}", path.display())
            }
            Self::Malformed { path, reason } => write!(
                f,
                "{} does not hold an installation root: {reason}. Azure Double leaves the file \
                 unchanged.",
                path.display()
            ),
            Self::NotPrivate { path, reason } => write!(
                f,
                "{} is not private: {reason}. Azure Double keeps the installation root only where \
                 no other user can read or change it, and leaves {} unchanged.",
                path.display(),
                path.display()
            ),
            Self::Unsupported { path } => write!(
                f,
                "Azure Double keeps an installation root only on Unix systems, such as Linux and \
                 macOS, and on Windows, where it can check that no other user can read or change \
                 it. It leaves {} unchanged.",
                path.display()
            ),
            Self::Certificate(source) => {
                write!(f, "cannot create a certificate: {source}")
            }
            Self::Key(source) => write!(f, "cannot use a generated key: {source}"),
        }
    }
}

impl Error for RootError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            Self::Malformed { .. } | Self::NotPrivate { .. } | Self::Unsupported { .. } => None,
            Self::Certificate(source) => Some(source),
            Self::Key(source) => Some(source),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::time::{Duration, SystemTime};

    use azure_double_cloud::KEY_VAULT_WILDCARD;
    use rcgen::{BasicConstraints, Certificate, CertificateParams, IsCa, Issuer, SerialNumber};
    use ring::signature::{ECDSA_P384_SHA384_ASN1_SIGNING, EcdsaKeyPair};
    use rustls::{CertificateError, Error as TlsError};

    use super::{
        BACKDATE, InstallationRoot, ROOT_FILE_NAME, ROOT_LIFETIME, RootError, certificate_parts,
        is_serial_number, issuer_params, pem_config, root_params,
    };
    use crate::der;
    use crate::key::EcdsaKey;
    #[cfg(any(unix, windows))]
    use crate::storage::StateDirectory;
    use crate::test_support::{
        ScratchDirectory, now, pem_text, signed_certificate, verify_server_certificate,
        with_serial_number,
    };
    use crate::{RootCertificate, RootCertificateError};

    const DAY: Duration = Duration::from_hours(24);

    /// Gives params a serial number, which rcgen needs when the key identifier is given.
    fn with_serial(mut params: CertificateParams) -> CertificateParams {
        params.serial_number = Some(SerialNumber::from(1_u64));
        params
    }

    #[test]
    fn a_pem_bundle_holds_the_root_however_its_lines_wrap() {
        let root = InstallationRoot::generate(now()).unwrap();
        let other = InstallationRoot::generate(now()).unwrap();
        let pem = root.certificate_pem();
        let body: String = pem
            .lines()
            .filter(|line| !line.starts_with("-----"))
            .collect();
        let rewrapped = body
            .as_bytes()
            .chunks(76)
            .map(|chunk| String::from_utf8_lossy(chunk).into_owned())
            .collect::<Vec<_>>()
            .join("\r\n");
        let bundle = format!(
            "# Other\n{}\n# Azure Double Local Root\n-----BEGIN CERTIFICATE-----\r\n{rewrapped}\r\n\
             -----END CERTIFICATE-----\r\n",
            other.certificate_pem()
        );
        assert_eq!(root.is_in_pem_bundle(&bundle), Some(true));
        assert_eq!(root.is_in_pem_bundle(&other.certificate_pem()), Some(false));
        assert_eq!(root.is_in_pem_bundle(""), Some(false));
        assert_eq!(
            root.is_in_pem_bundle("-----BEGIN CERTIFICATE-----\n!!!!\n-----END CERTIFICATE-----\n"),
            None
        );
    }

    #[test]
    fn a_public_root_may_not_outlast_a_generated_root() {
        let at = now();
        let key = EcdsaKey::generate().unwrap();
        let read = |extra: Duration| {
            let mut params = with_serial(root_params(&key));
            params.not_before = (at - BACKDATE).into();
            params.not_after = (at + ROOT_LIFETIME + extra).into();
            let certificate = params.self_signed(&key).unwrap();
            RootCertificate::from_file_contents(certificate.der().as_ref(), at).map(|_| ())
        };
        assert_eq!(read(Duration::ZERO), Ok(()));
        assert_eq!(
            read(Duration::from_secs(1)),
            Err(RootCertificateError::NotRoot(
                "it's valid for longer than the 3650 days of a root Azure Double creates"
                    .to_owned()
            ))
        );
    }

    /// A root for `key` with serial number 1, valid at `at` for as long as a generated root, as
    /// DER.
    fn public_root(key: &EcdsaKey, at: SystemTime) -> Vec<u8> {
        let mut params = with_serial(root_params(key));
        params.not_before = (at - BACKDATE).into();
        params.not_after = (at + ROOT_LIFETIME).into();
        params.self_signed(key).unwrap().der().to_vec()
    }

    /// A private key is found by its PEM label, not by bytes anywhere in the file, so a root whose
    /// serial number spells `PRIVATE KEY` reads the same in PEM and in DER form.
    #[test]
    fn a_root_whose_serial_number_spells_private_key_reads_in_pem_and_der_form() {
        let at = now();
        let key = EcdsaKey::generate().unwrap();
        let der = with_serial_number(&public_root(&key, at), b"PRIVATE KEY", &key);
        for contents in [pem_text("CERTIFICATE", &der).into_bytes(), der.clone()] {
            let read = RootCertificate::from_file_contents(&contents, at);
            assert_eq!(
                read.map(|root| root.certificate_der().to_vec()),
                Ok(der.clone())
            );
        }
        let with_key = |label: &str| {
            let contents = pem_text("CERTIFICATE", &der) + &pem_text(label, key.pkcs8());
            RootCertificate::from_file_contents(contents.as_bytes(), at).map(|_| ())
        };
        for label in ["PRIVATE KEY", "EC PRIVATE KEY", "ENCRYPTED PRIVATE KEY"] {
            assert_eq!(
                with_key(label),
                Err(RootCertificateError::PrivateKey),
                "{label}"
            );
        }
        let der_and_key = [
            der.as_slice(),
            pem_text("PRIVATE KEY", key.pkcs8()).as_bytes(),
        ]
        .concat();
        RootCertificate::from_file_contents(&der_and_key, at).unwrap_err();
    }

    /// A positive serial number of three bytes, as the CLI's fixture has, reads from a file at a
    /// fixed time, so the check doesn't depend on the host's clock.
    #[test]
    fn a_root_with_a_short_positive_serial_number_reads_at_a_fixed_time() {
        let at = now();
        let key = EcdsaKey::generate().unwrap();
        let der = with_serial_number(&public_root(&key, at), &[0x01, 0x02, 0x03], &key);
        for contents in [pem_text("CERTIFICATE", &der).into_bytes(), der.clone()] {
            let read = RootCertificate::from_file_contents(&contents, at);
            assert_eq!(
                read.map(|root| root.certificate_der().to_vec()),
                Ok(der.clone())
            );
        }
    }

    /// Loads a root file that holds `key` and `certificate`.
    fn load(key: &EcdsaKey, certificate: &Certificate) -> Result<InstallationRoot, RootError> {
        let key = pem::Pem::new("PRIVATE KEY", key.pkcs8());
        let certificate = pem::Pem::new("CERTIFICATE", certificate.der().as_ref());
        let contents = format!(
            "{}{}",
            pem::encode_config(&key, pem_config()),
            pem::encode_config(&certificate, pem_config())
        );
        InstallationRoot::from_file_contents(Path::new(ROOT_FILE_NAME), contents.as_bytes())
    }

    /// Makes a certificate for a key.
    type Certify<'a> = &'a dyn Fn(&EcdsaKey) -> Certificate;

    /// A root file can't widen what the root certifies. Its certificate must be the one
    /// `generate` makes for its key, apart from the serial number and validity.
    #[test]
    fn refuses_a_stored_certificate_that_is_not_the_installation_root() {
        let unconstrained = |key: &EcdsaKey| {
            let mut params = with_serial(issuer_params(key));
            params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
            params.self_signed(key).unwrap()
        };
        let without_extended_key_usage = |key: &EcdsaKey| {
            let mut params = with_serial(root_params(key));
            params.extended_key_usages.clear();
            params.self_signed(key).unwrap()
        };
        let signed_by_another_key = |key: &EcdsaKey| {
            let other = EcdsaKey::generate().unwrap();
            let issuer_params = root_params(key);
            let issuer = Issuer::from_params(&issuer_params, &other);
            with_serial(root_params(key))
                .signed_by(key, &issuer)
                .unwrap()
        };
        let variants: [(&str, Certify<'_>); 3] = [
            ("unconstrained", &unconstrained),
            ("without extended key usage", &without_extended_key_usage),
            ("signed by another key", &signed_by_another_key),
        ];
        let mut accepted = Vec::new();
        for (variant, certify) in variants {
            let key = EcdsaKey::generate().unwrap();
            let certificate = certify(&key);
            match load(&key, &certificate) {
                Err(RootError::Malformed { .. }) => {}
                other => accepted.push(format!("{variant}: {other:?}")),
            }
        }
        assert!(accepted.is_empty(), "{accepted:#?}");
    }

    /// A root file needs a P-256 key and a certificate, and the error says which one is missing or
    /// has another kind.
    #[test]
    #[expect(
        clippy::disallowed_methods,
        reason = "the test makes its key from the operating system's random source"
    )]
    fn a_root_file_without_a_usable_key_and_certificate_says_what_it_lacks() {
        let key = EcdsaKey::generate().unwrap();
        let certificate = pem_text("CERTIFICATE", &public_root(&key, now()));
        let p384 = EcdsaKeyPair::generate_pkcs8(
            &ECDSA_P384_SHA384_ASN1_SIGNING,
            &ring::rand::SystemRandom::new(),
        )
        .unwrap();
        for (contents, expected) in [
            (certificate.clone(), "no PKCS #8 private key: "),
            (pem_text("PRIVATE KEY", key.pkcs8()), "no certificate: "),
            (
                pem_text("PRIVATE KEY", p384.as_ref()) + &certificate,
                "the key is not ECDSA P-256: ",
            ),
        ] {
            let reason = malformed_reason(contents.as_bytes());
            assert!(reason.starts_with(expected), "{expected}: {reason}");
        }
    }

    /// A stored certificate has three parts: its fields, the algorithm of its signature, and the
    /// signature. Each certificate here has one thing wrong with them. The key signs changed
    /// fields again, so that only their number is wrong.
    #[test]
    fn a_stored_certificate_whose_parts_differ_from_a_root_is_refused() {
        let key = EcdsaKey::generate().unwrap();
        let root = public_root(&key, now());
        let (tbs, algorithm, signature) = certificate_parts(&root).unwrap();
        let certificate = |parts: &[&[u8]]| der::encode(der::SEQUENCE, &parts.concat());
        let without_extensions = {
            let fields = der::sequence(tbs.encoded).unwrap();
            let kept: Vec<_> = fields[..7].iter().map(|field| field.encoded).collect();
            kept.concat()
        };
        // An `issuerUniqueID`, at the end so that the first eight fields still match the root's.
        let with_unique_id = [tbs.contents, &der::encode(0x81, &[0, 1])].concat();
        // `ecdsa-with-SHA384`, 1.2.840.10045.4.3.3.
        let sha384 = der::encode(
            der::SEQUENCE,
            &der::encode(0x06, &[0x2A, 0x86, 0x48, 0xCE, 0x3D, 0x04, 0x03, 0x03]),
        );
        let mut unused_bits = signature.contents.to_vec();
        unused_bits[0] = 1;
        for (contents, expected) in [
            (
                signed_certificate(&without_extensions, algorithm.encoded, &key),
                "the certificate has 7 fields; the installation root has 8",
            ),
            (
                signed_certificate(&with_unique_id, algorithm.encoded, &key),
                "the certificate has 9 fields; the installation root has 8",
            ),
            (
                certificate(&[tbs.encoded, &sha384, signature.encoded]),
                "its signature algorithm differs from the installation root's",
            ),
            (
                certificate(&[tbs.encoded, algorithm.encoded]),
                "the certificate is not DER",
            ),
            (
                certificate(&[
                    tbs.encoded,
                    algorithm.encoded,
                    &der::encode(der::BIT_STRING, &unused_bits),
                ]),
                "its signature is not a whole number of bytes",
            ),
            (
                certificate(&[
                    tbs.encoded,
                    algorithm.encoded,
                    &der::encode(der::BIT_STRING, &[]),
                ]),
                "its signature is not a whole number of bytes",
            ),
        ] {
            let contents =
                pem_text("PRIVATE KEY", key.pkcs8()) + &pem_text("CERTIFICATE", &contents);
            assert_eq!(malformed_reason(contents.as_bytes()), expected);
        }
    }

    /// Why a root file with `contents` is malformed.
    #[track_caller]
    fn malformed_reason(contents: &[u8]) -> String {
        match InstallationRoot::from_file_contents(Path::new(ROOT_FILE_NAME), contents) {
            Err(RootError::Malformed { reason, .. }) => reason,
            other => panic!("{other:?}"),
        }
    }

    /// The validity of a stored root can be anything, and its serial number any one RFC 5280
    /// allows, so a root still loads after the code that made it changes those.
    #[test]
    fn loads_a_stored_root_with_any_valid_serial_number_and_validity() {
        let key = EcdsaKey::generate().unwrap();
        let certificate = with_serial(root_params(&key)).self_signed(&key).unwrap();
        let loaded = load(&key, &certificate).unwrap();
        assert_eq!(loaded.certificate_der(), certificate.der());
    }

    /// A stored root's serial number must be one RFC 5280 section 4.1.2.2 allows, as a file's
    /// must, so a signed root with another serial number doesn't load, and the file stays as it
    /// was.
    #[cfg(unix)]
    #[test]
    fn load_refuses_a_stored_root_whose_serial_number_is_invalid() {
        use std::os::unix::fs::PermissionsExt as _;

        let mut too_long = [0x01; 21];
        too_long[0] = 0x7F;
        for serial in [&[][..], &[0x00, 0x01], &[0x80], &[0xFF, 0x01], &too_long] {
            let key = EcdsaKey::generate().unwrap();
            let certificate = with_serial_number(&public_root(&key, now()), serial, &key);
            let contents =
                pem_text("PRIVATE KEY", key.pkcs8()) + &pem_text("CERTIFICATE", &certificate);
            let directory = ScratchDirectory::new("root-invalid-serial");
            std::fs::set_permissions(directory.path(), std::fs::Permissions::from_mode(0o700))
                .unwrap();
            let path = directory.write(ROOT_FILE_NAME, &contents);
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
            let loaded = InstallationRoot::load(directory.path());
            match &loaded {
                Err(RootError::Malformed { reason, .. }) => assert!(
                    reason.contains("'serial number' isn't a positive DER INTEGER"),
                    "{serial:02X?}: {reason}"
                ),
                other => panic!("{serial:02X?}: {other:?}"),
            }
            assert_eq!(std::fs::read_to_string(&path).unwrap(), contents);
            let names: Vec<_> = std::fs::read_dir(directory.path())
                .unwrap()
                .map(|entry| entry.unwrap().file_name())
                .collect();
            assert_eq!(names, [ROOT_FILE_NAME], "{serial:02X?}");
        }
    }

    #[test]
    fn serial_numbers_are_positive_minimal_and_at_most_20_bytes() {
        let mut twenty = [0x7F; 20];
        twenty[0] = 0x01;
        for allowed in [&[0x01][..], &[0x7F], &[0x00, 0x80], &[0x01, 0x00], &twenty] {
            assert!(is_serial_number(allowed), "{allowed:02X?}");
        }
        for refused in [
            &[][..],
            &[0x00],
            &[0x00, 0x01],
            &[0x00, 0x00, 0x80],
            &[0x80],
            &[0xFF, 0x01],
            &[0x01; 21],
            &[
                0x00, 0x80, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
            ],
        ] {
            assert!(!is_serial_number(refused), "{refused:02X?}");
        }
    }

    #[test]
    fn generated_roots_differ() {
        let first = InstallationRoot::generate(now()).unwrap();
        let second = InstallationRoot::generate(now()).unwrap();
        assert_ne!(first.fingerprint(), second.fingerprint());
        assert_ne!(first.key.key_identifier(), second.key.key_identifier());
    }

    #[test]
    fn fingerprint_is_colon_separated_uppercase_sha256() {
        let root = InstallationRoot::generate(now()).unwrap();
        let fingerprint = root.fingerprint();
        assert_eq!(fingerprint.len(), 32 * 3 - 1, "{fingerprint}");
        assert!(
            fingerprint.split(':').all(|pair| pair.len() == 2
                && pair
                    .chars()
                    .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_lowercase())),
            "{fingerprint}"
        );
    }

    #[test]
    fn certificate_pem_holds_only_the_certificate() {
        let root = InstallationRoot::generate(now()).unwrap();
        let pem = root.certificate_pem();
        assert!(pem.starts_with("-----BEGIN CERTIFICATE-----\n"), "{pem}");
        assert!(pem.ends_with("-----END CERTIFICATE-----\n"), "{pem}");
        assert!(!pem.contains("PRIVATE KEY"));
        assert!(!pem.contains('\r'));
    }

    #[test]
    fn a_leaf_verifies_for_localhost_and_the_loopback_addresses() {
        let root = InstallationRoot::generate(now()).unwrap();
        let leaf = root.issue_leaf([KEY_VAULT_WILDCARD], now()).unwrap();
        leaf.keys_match().unwrap();
        assert_eq!(leaf.cert.len(), 1, "the chain holds only the leaf");
        for name in ["localhost", "127.0.0.1", "::1"] {
            verify_server_certificate(&[root.certificate_der()], &leaf.cert[0], name, now())
                .unwrap_or_else(|error| panic!("{name}: {error}"));
        }
    }

    /// A Key Vault client reaches a vault at `<vault>.vault.azure-double.localhost`, so the Key
    /// Vault listener's leaf covers one label under `vault.azure-double.localhost`, and no other name.
    #[test]
    fn the_key_vault_leaf_verifies_for_each_vault_name_under_vault_azure_double_localhost() {
        let root = InstallationRoot::generate(now()).unwrap();
        let leaf = root.issue_leaf([KEY_VAULT_WILDCARD], now()).unwrap();
        let roots = [root.certificate_der()];
        for name in [
            "contoso.vault.azure-double.localhost",
            "fabrikam.vault.azure-double.localhost",
        ] {
            verify_server_certificate(&roots, &leaf.cert[0], name, now())
                .unwrap_or_else(|error| panic!("{name}: {error}"));
        }
        for name in [
            "vault.azure-double.localhost",
            "a.contoso.vault.azure-double.localhost",
            "login.azure-double.localhost",
        ] {
            let refused = verify_server_certificate(&roots, &leaf.cert[0], name, now());
            assert!(
                matches!(
                    refused,
                    Err(TlsError::InvalidCertificate(
                        CertificateError::NotValidForName
                            | CertificateError::NotValidForNameContext { .. }
                    ))
                ),
                "{name}: {refused:?}"
            );
        }
    }

    #[test]
    fn a_leaf_is_valid_for_397_days() {
        let root = InstallationRoot::generate(now()).unwrap();
        let leaf = root.issue_leaf([KEY_VAULT_WILDCARD], now()).unwrap();
        let roots = [root.certificate_der()];
        verify_server_certificate(&roots, &leaf.cert[0], "localhost", now() + 396 * DAY).unwrap();
        let expired =
            verify_server_certificate(&roots, &leaf.cert[0], "localhost", now() + 398 * DAY);
        assert!(
            matches!(
                expired,
                Err(TlsError::InvalidCertificate(
                    CertificateError::Expired | CertificateError::ExpiredContext { .. }
                ))
            ),
            "{expired:?}"
        );
    }

    #[test]
    fn each_leaf_has_a_new_key() {
        let root = InstallationRoot::generate(now()).unwrap();
        let first = root.issue_leaf([KEY_VAULT_WILDCARD], now()).unwrap();
        let second = root.issue_leaf([KEY_VAULT_WILDCARD], now()).unwrap();
        assert_ne!(first.cert[0], second.cert[0]);
    }

    /// A run's leaf covers the loopback names and each name the run serves, under any suffix the
    /// root's constraint covers, and nothing else.
    #[test]
    fn a_leaf_verifies_for_the_loopback_names_and_each_served_name() {
        let root = InstallationRoot::generate(now()).unwrap();
        let leaf = root
            .issue_leaf(
                ["management.other.localhost", "*.vault.other.localhost"],
                now(),
            )
            .unwrap();
        leaf.keys_match().unwrap();
        let roots = [root.certificate_der()];
        for name in [
            "localhost",
            "127.0.0.1",
            "::1",
            "management.other.localhost",
            "contoso.vault.other.localhost",
        ] {
            verify_server_certificate(&roots, &leaf.cert[0], name, now())
                .unwrap_or_else(|error| panic!("{name}: {error}"));
        }
        for name in [
            "login.other.localhost",
            "contoso.vault.azure-double.localhost",
        ] {
            assert!(
                verify_server_certificate(&roots, &leaf.cert[0], name, now()).is_err(),
                "{name}"
            );
        }
    }

    #[test]
    fn verifier_rejects_a_root_signed_leaf_for_a_name_outside_the_constraints() {
        let root = InstallationRoot::generate(now()).unwrap();
        let (outside, _key) = root
            .issue_unchecked(&["graph.microsoft.com"], now())
            .unwrap();
        let refused = verify_server_certificate(
            &[root.certificate_der()],
            &outside,
            "graph.microsoft.com",
            now(),
        );
        let error = refused.expect_err("a name outside the constraints must not verify");
        assert!(
            format!("{error:?}").contains("NameConstraintViolation"),
            "{error:?}"
        );

        let (inside, _key) = root.issue_unchecked(&["localhost"], now()).unwrap();
        verify_server_certificate(&[root.certificate_der()], &inside, "localhost", now()).unwrap();
    }

    /// A second process that loses the race to link the root file gets the first process's root
    /// and leaves no temporary file behind.
    #[cfg(any(unix, windows))]
    #[test]
    fn create_returns_the_root_another_process_linked_first() {
        let directory = ScratchDirectory::new("root-linked-first");
        let path = directory.path().join(ROOT_FILE_NAME);
        let state = StateDirectory::open(directory.path()).unwrap();
        let first = InstallationRoot::create(&state, now()).unwrap();
        let second = InstallationRoot::create(&state, now()).unwrap();
        assert_eq!(first.fingerprint(), second.fingerprint());
        assert_eq!(
            first.file_contents(),
            std::fs::read_to_string(&path).unwrap()
        );
        let names: Vec<_> = std::fs::read_dir(directory.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(names, [ROOT_FILE_NAME]);
    }

    /// A system that is neither Unix nor Windows keeps no root, and the state directory stays as it was.
    #[cfg(not(any(unix, windows)))]
    #[test]
    fn load_or_create_keeps_no_root_on_a_system_that_is_neither_unix_nor_windows() {
        let directory = ScratchDirectory::new("root-unsupported");
        let refused = InstallationRoot::load_or_create(directory.path(), now());
        assert!(
            matches!(refused, Err(RootError::Unsupported { .. })),
            "{refused:?}"
        );
        assert!(!directory.path().join(ROOT_FILE_NAME).exists());
    }
}
