//! Certificates an operator supplies for named hosts.

use std::error::Error;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use rustls::client::verify_server_name;
use rustls::pki_types::pem::{self, PemObject as _};
use rustls::pki_types::{CertificateDer, DnsName, PrivateKeyDer, ServerName};
use rustls::server::ParsedCertificate;
use rustls::sign::CertifiedKey;
use rustls::{Error as TlsError, InconsistentKeys};

use crate::local_names::{covers_dns_name, is_local_dns_name};

/// A certificate and key that the HTTPS listener presents for one named host.
#[derive(Debug)]
pub struct HostCertificate {
    name: String,
    key: Arc<CertifiedKey>,
}

impl HostCertificate {
    /// Loads a PEM certificate chain and a PEM private key for a host name, and checks that the
    /// listener can serve them for that name.
    ///
    /// # Errors
    ///
    /// Returns the [`HostCertificateError`] for the first check that fails, in this order: the name
    /// is a DNS name outside the installation root's constraints, the certificate file loads and
    /// holds a certificate, the key file loads and holds a private key, the key is a supported RSA,
    /// ECDSA, or Ed25519 key, the first certificate parses, the key matches the certificate, and the
    /// certificate's subject alternative names cover the name.
    pub fn load(name: &str, certificate: &Path, key: &Path) -> Result<Self, HostCertificateError> {
        let dns = Self::dns_name(name)?;
        if covers_dns_name(dns.as_ref()) {
            return Err(HostCertificateError::LocalName {
                name: name.to_owned(),
            });
        }
        Self::load_dns(dns, certificate, key)
    }

    /// Loads an explicit certificate for `localhost` or a concrete name below `.localhost`.
    ///
    /// # Errors
    ///
    /// Refuses other names before reading files. The certificate and key checks are the same as
    /// in [`Self::load`].
    pub fn load_local(
        name: &str,
        certificate: &Path,
        key: &Path,
    ) -> Result<Self, HostCertificateError> {
        if !is_local_dns_name(name) {
            return Err(HostCertificateError::NonLocalName {
                name: name.to_owned(),
            });
        }
        Self::load_dns(Self::dns_name(name)?, certificate, key)
    }

    fn load_dns(
        dns: DnsName<'static>,
        certificate: &Path,
        key: &Path,
    ) -> Result<Self, HostCertificateError> {
        let name = dns.as_ref().to_owned();
        let server_name = ServerName::DnsName(dns);

        let chain = load_chain(&name, certificate)?;
        let private_key = load_key(&name, key)?;
        let signing_key =
            rustls::crypto::ring::sign::any_supported_type(&private_key).map_err(|source| {
                HostCertificateError::UnsupportedKey {
                    name: name.clone(),
                    path: key.to_owned(),
                    source,
                }
            })?;
        let invalid = |source| HostCertificateError::InvalidCertificate {
            name: name.clone(),
            path: certificate.to_owned(),
            source,
        };
        let certified = CertifiedKey::new(chain, signing_key);
        let parsed = ParsedCertificate::try_from(&certified.cert[0]).map_err(invalid)?;
        match certified.keys_match() {
            Ok(()) => {}
            Err(TlsError::InconsistentKeys(InconsistentKeys::KeyMismatch)) => {
                return Err(HostCertificateError::KeyMismatch {
                    name,
                    certificate: certificate.to_owned(),
                    key: key.to_owned(),
                });
            }
            Err(source) => return Err(invalid(source)),
        }
        if verify_server_name(&parsed, &server_name).is_err() {
            return Err(HostCertificateError::NameNotCovered {
                name,
                path: certificate.to_owned(),
            });
        }
        Ok(Self {
            name,
            key: Arc::new(certified),
        })
    }

    fn dns_name(name: &str) -> Result<DnsName<'static>, HostCertificateError> {
        match ServerName::try_from(name) {
            Ok(ServerName::DnsName(dns)) => Ok(dns.to_lowercase_owned()),
            _ => Err(HostCertificateError::NotADnsName {
                name: name.to_owned(),
            }),
        }
    }

    /// The host name in lowercase.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The certificate chain and signing key.
    pub(crate) fn certified_key(&self) -> &Arc<CertifiedKey> {
        &self.key
    }
}

/// Reads every PEM certificate in a file, leaf first.
fn load_chain(
    name: &str,
    path: &Path,
) -> Result<Vec<CertificateDer<'static>>, HostCertificateError> {
    let unreadable = |source| HostCertificateError::Unreadable {
        name: name.to_owned(),
        path: path.to_owned(),
        source,
    };
    let chain = CertificateDer::pem_file_iter(path)
        .map_err(unreadable)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(unreadable)?;
    if chain.is_empty() {
        return Err(HostCertificateError::NoCertificate {
            name: name.to_owned(),
            path: path.to_owned(),
        });
    }
    Ok(chain)
}

/// Reads the first PEM private key in a file.
fn load_key(name: &str, path: &Path) -> Result<PrivateKeyDer<'static>, HostCertificateError> {
    PrivateKeyDer::from_pem_file(path).map_err(|source| match source {
        pem::Error::NoItemsFound => HostCertificateError::NoKey {
            name: name.to_owned(),
            path: path.to_owned(),
        },
        source => HostCertificateError::Unreadable {
            name: name.to_owned(),
            path: path.to_owned(),
            source,
        },
    })
}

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
    /// An explicit local certificate did not name `localhost` or one of its subdomains.
    NonLocalName {
        /// The name as given.
        name: String,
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
                "host certificate for {name}: use the local certificate loader for local names"
            ),
            Self::NonLocalName { name } => write!(
                f,
                "host certificate for {name}: the name must use localhost or a .localhost subdomain"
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

#[cfg(test)]
mod tests {
    use super::{HostCertificate, HostCertificateError};
    use crate::test_support::{OperatorAuthority, ScratchDirectory};

    const GRAPH: &str = "graph.microsoft.com";

    fn load(
        directory: &ScratchDirectory,
        name: &str,
        certificate: &str,
        key: &str,
    ) -> Result<HostCertificate, HostCertificateError> {
        let certificate = directory.write("certificate.pem", certificate);
        let key = directory.write("key.pem", key);
        HostCertificate::load(name, &certificate, &key)
    }

    #[test]
    fn loads_a_certificate_whose_names_cover_the_host() {
        let directory = ScratchDirectory::new("host-loads");
        let issued = OperatorAuthority::new().issue(&[GRAPH]);
        let host = load(
            &directory,
            "Graph.Microsoft.com",
            &issued.certificate,
            &issued.key,
        )
        .unwrap();
        assert_eq!(host.name(), GRAPH);
        assert_eq!(host.certified_key().cert[0], issued.der);
    }

    #[test]
    fn refuses_an_ip_address() {
        let directory = ScratchDirectory::new("host-ip");
        let issued = OperatorAuthority::new().issue(&["10.0.0.1"]);
        let refused = load(&directory, "10.0.0.1", &issued.certificate, &issued.key);
        assert!(
            matches!(refused, Err(HostCertificateError::NotADnsName { .. })),
            "{refused:?}"
        );
    }

    #[test]
    fn refuses_names_the_root_covers() {
        let directory = ScratchDirectory::new("host-local");
        let authority = OperatorAuthority::new();
        for name in ["localhost", "login.localhost", "localhost."] {
            let issued = authority.issue(&[name.trim_end_matches('.')]);
            let refused = load(&directory, name, &issued.certificate, &issued.key);
            assert!(
                matches!(refused, Err(HostCertificateError::LocalName { .. })),
                "{name}: {refused:?}"
            );
        }
    }

    #[test]
    fn a_name_with_a_trailing_dot_is_stored_without_it() {
        let directory = ScratchDirectory::new("host-trailing-dot");
        let issued = OperatorAuthority::new().issue(&[GRAPH]);
        let host = load(
            &directory,
            "Graph.Microsoft.com.",
            &issued.certificate,
            &issued.key,
        )
        .unwrap();
        assert_eq!(host.name(), GRAPH);
    }

    #[test]
    fn refuses_files_that_do_not_exist() {
        let directory = ScratchDirectory::new("host-missing");
        let refused = HostCertificate::load(
            GRAPH,
            &directory.path().join("missing.pem"),
            &directory.path().join("missing-key.pem"),
        );
        assert!(
            matches!(refused, Err(HostCertificateError::Unreadable { .. })),
            "{refused:?}"
        );
        let message = refused.unwrap_err().to_string();
        assert!(
            message.contains(GRAPH) && message.contains("missing.pem"),
            "{message}"
        );
    }

    #[test]
    fn refuses_a_certificate_file_without_a_certificate() {
        let directory = ScratchDirectory::new("host-no-certificate");
        let issued = OperatorAuthority::new().issue(&[GRAPH]);
        let refused = load(&directory, GRAPH, &issued.key, &issued.key);
        assert!(
            matches!(refused, Err(HostCertificateError::NoCertificate { .. })),
            "{refused:?}"
        );
    }

    #[test]
    fn refuses_a_key_file_without_a_key() {
        let directory = ScratchDirectory::new("host-no-key");
        let issued = OperatorAuthority::new().issue(&[GRAPH]);
        let refused = load(&directory, GRAPH, &issued.certificate, &issued.certificate);
        assert!(
            matches!(refused, Err(HostCertificateError::NoKey { .. })),
            "{refused:?}"
        );
    }

    #[test]
    fn refuses_a_key_it_cannot_use() {
        let directory = ScratchDirectory::new("host-unsupported-key");
        let issued = OperatorAuthority::new().issue(&[GRAPH]);
        let garbage = "-----BEGIN PRIVATE KEY-----\nAAAA\n-----END PRIVATE KEY-----\n";
        let refused = load(&directory, GRAPH, &issued.certificate, garbage);
        assert!(
            matches!(refused, Err(HostCertificateError::UnsupportedKey { .. })),
            "{refused:?}"
        );
    }

    #[test]
    fn refuses_a_certificate_it_cannot_parse() {
        let directory = ScratchDirectory::new("host-invalid-certificate");
        let issued = OperatorAuthority::new().issue(&[GRAPH]);
        let garbage = "-----BEGIN CERTIFICATE-----\nAAAA\n-----END CERTIFICATE-----\n";
        let refused = load(&directory, GRAPH, garbage, &issued.key);
        assert!(
            matches!(
                refused,
                Err(HostCertificateError::InvalidCertificate { .. })
            ),
            "{refused:?}"
        );
    }

    #[test]
    fn refuses_a_key_that_belongs_to_another_certificate() {
        let directory = ScratchDirectory::new("host-mismatch");
        let authority = OperatorAuthority::new();
        let issued = authority.issue(&[GRAPH]);
        let other = authority.issue(&[GRAPH]);
        let refused = load(&directory, GRAPH, &issued.certificate, &other.key);
        assert!(
            matches!(refused, Err(HostCertificateError::KeyMismatch { .. })),
            "{refused:?}"
        );
    }

    #[test]
    fn refuses_a_certificate_for_other_names() {
        let directory = ScratchDirectory::new("host-not-covered");
        let issued = OperatorAuthority::new().issue(&["login.microsoftonline.com"]);
        let refused = load(&directory, GRAPH, &issued.certificate, &issued.key);
        assert!(
            matches!(refused, Err(HostCertificateError::NameNotCovered { .. })),
            "{refused:?}"
        );
    }
}
