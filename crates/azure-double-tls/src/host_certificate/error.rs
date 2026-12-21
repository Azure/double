//! Why a host certificate was refused.

use std::error::Error;
use std::fmt;
use std::path::PathBuf;

use rustls::pki_types::pem;

/// Why a host certificate was refused.
#[derive(Debug)]
#[non_exhaustive]
pub enum HostCertificateError {
    /// The name is not a DNS name. TLS clients do not send IP addresses as server names.
    NotADnsName {
        /// The name as given.
        name: String,
    },
    /// The installation root's constraints cover the name, and only the installation root certifies
    /// those names.
    LocalName {
        /// The name as given.
        name: String,
    },
    /// The name is not one Azure Double serves under the name suffix.
    NonLocalName {
        /// The name as given.
        name: String,
        /// The name suffix of the run.
        suffix: String,
    },
    /// A file could not be read or does not hold valid PEM.
    Unreadable {
        /// The host name.
        name: String,
        /// The file.
        path: PathBuf,
        /// The underlying error.
        source: pem::Error,
    },
    /// The certificate file holds no PEM certificate.
    NoCertificate {
        /// The host name.
        name: String,
        /// The certificate file.
        path: PathBuf,
    },
    /// The key file holds no PEM private key.
    NoKey {
        /// The host name.
        name: String,
        /// The key file.
        path: PathBuf,
    },
    /// The private key is not a supported RSA, ECDSA, or Ed25519 key.
    UnsupportedKey {
        /// The host name.
        name: String,
        /// The key file.
        path: PathBuf,
        /// The underlying error.
        source: rustls::Error,
    },
    /// The first certificate in the file cannot be parsed.
    InvalidCertificate {
        /// The host name.
        name: String,
        /// The certificate file.
        path: PathBuf,
        /// The underlying error.
        source: rustls::Error,
    },
    /// The private key does not belong to the certificate.
    KeyMismatch {
        /// The host name.
        name: String,
        /// The certificate file.
        certificate: PathBuf,
        /// The key file.
        key: PathBuf,
    },
    /// The certificate's subject alternative names do not cover the host name.
    NameNotCovered {
        /// The host name.
        name: String,
        /// The certificate file.
        path: PathBuf,
    },
    /// The same host name was given more than once.
    Duplicate {
        /// The host name.
        name: String,
    },
}

impl fmt::Display for HostCertificateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotADnsName { name } => {
                write!(f, "host certificate for {name}: the name is not a DNS name")
            }
            Self::LocalName { name } => write!(
                f,
                "host certificate for {name}: only the installation root certifies local names"
            ),
            Self::NonLocalName { name, suffix } => write!(
                f,
                "host certificate for {name}: the name must be localhost or a name under {suffix}, the name suffix"
            ),
            Self::Unreadable { name, path, source } => write!(
                f,
                "host certificate for {name}: cannot read {}: {source}",
                path.display()
            ),
            Self::NoCertificate { name, path } => write!(
                f,
                "host certificate for {name}: {} holds no PEM certificate",
                path.display()
            ),
            Self::NoKey { name, path } => write!(
                f,
                "host certificate for {name}: {} holds no PEM private key",
                path.display()
            ),
            Self::UnsupportedKey { name, path, source } => write!(
                f,
                "host certificate for {name}: the key in {} is not a supported RSA, ECDSA, or \
                 Ed25519 key: {source}",
                path.display()
            ),
            Self::InvalidCertificate { name, path, source } => write!(
                f,
                "host certificate for {name}: the certificate in {} cannot be parsed: {source}",
                path.display()
            ),
            Self::KeyMismatch {
                name,
                certificate,
                key,
            } => write!(
                f,
                "host certificate for {name}: the key in {} does not match the certificate in {}",
                key.display(),
                certificate.display()
            ),
            Self::NameNotCovered { name, path } => write!(
                f,
                "host certificate for {name}: the certificate in {} does not list {name} in its \
                 subject alternative names",
                path.display()
            ),
            Self::Duplicate { name } => write!(
                f,
                "host certificate for {name}: the name is given more than once"
            ),
        }
    }
}

impl Error for HostCertificateError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Unreadable { source, .. } => Some(source),
            Self::UnsupportedKey { source, .. } | Self::InvalidCertificate { source, .. } => {
                Some(source)
            }
            _ => None,
        }
    }
}
