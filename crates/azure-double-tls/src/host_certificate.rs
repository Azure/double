//! Certificates an operator supplies for named hosts.

use std::path::Path;
use std::sync::Arc;

use rustls::client::verify_server_name;
use rustls::pki_types::pem::{self, PemObject as _};
use rustls::pki_types::{CertificateDer, DnsName, PrivateKeyDer, ServerName};
use rustls::server::ParsedCertificate;
use rustls::sign::CertifiedKey;
use rustls::{Error as TlsError, InconsistentKeys};
use webpki::EndEntityCert;

use crate::local_names::{covers_dns_name, is_local_wildcard_name, is_served_name};

mod error;

pub use error::HostCertificateError;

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
    /// The name is a DNS name, or `*.` and a DNS name for every name one label under it, such as
    /// `*.vault.azure.net` for every vault. A wildcard name needs a certificate that lists the same
    /// wildcard.
    ///
    /// # Errors
    ///
    /// Returns the [`HostCertificateError`] for the first check that fails, in this order: the name
    /// is a DNS name outside the installation root's constraints, the certificate file loads and
    /// holds a certificate, the key file loads and holds a private key, the key is a supported RSA,
    /// ECDSA, or Ed25519 key, the first certificate parses, the key matches the certificate, and the
    /// certificate's subject alternative names cover the name.
    pub fn load(name: &str, certificate: &Path, key: &Path) -> Result<Self, HostCertificateError> {
        let given = name;
        // A wildcard name is `*.` and a DNS name, and covers each name one label under it.
        let (wildcard, rest) = match given.strip_prefix("*.") {
            Some(suffix) => (true, suffix),
            None => (false, given),
        };
        // Parsing drops a trailing dot, as it does for the name a client sends, so the stored name
        // is the one the resolver compares.
        let dns = match ServerName::try_from(rest) {
            Ok(ServerName::DnsName(dns)) => dns.to_lowercase_owned(),
            _ => {
                return Err(HostCertificateError::NotADnsName {
                    name: given.to_owned(),
                });
            }
        };
        let name = if wildcard {
            format!("*.{}", dns.as_ref())
        } else {
            dns.as_ref().to_owned()
        };
        if covers_dns_name(&name) {
            return Err(HostCertificateError::LocalName { name });
        }
        Self::load_dns(name, dns, wildcard, certificate, key)
    }

    /// Loads an explicit certificate for a name Azure Double serves under the name suffix
    /// `suffix`, as [`crate::is_served_name`] decides: `localhost`, a concrete name below
    /// `.<suffix>`, or one leading `*.` label before such a name, such as
    /// `*.vault.azure-double.localhost` for every vault. A wildcard name needs a certificate that
    /// lists the same wildcard.
    ///
    /// # Errors
    ///
    /// Refuses other names before reading files. The certificate and key checks are the same as
    /// in [`Self::load`].
    pub fn load_local(
        name: &str,
        suffix: &str,
        certificate: &Path,
        key: &Path,
    ) -> Result<Self, HostCertificateError> {
        if !is_served_name(name, suffix) {
            return Err(HostCertificateError::NonLocalName {
                name: name.to_owned(),
                suffix: suffix.to_owned(),
            });
        }
        let wildcard = is_local_wildcard_name(name);
        let dns = Self::dns_name(name.strip_prefix("*.").unwrap_or(name))?;
        Self::load_dns(name.to_ascii_lowercase(), dns, wildcard, certificate, key)
    }

    fn load_dns(
        name: String,
        dns: DnsName<'static>,
        wildcard: bool,
        certificate: &Path,
        key: &Path,
    ) -> Result<Self, HostCertificateError> {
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
        let covered = if wildcard {
            // A client checks a vault's name against the certificate's wildcard, so the
            // certificate must list the wildcard itself, not only names it matches.
            EndEntityCert::try_from(&certified.cert[0]).is_ok_and(|leaf| {
                leaf.valid_dns_names()
                    .any(|listed| listed.eq_ignore_ascii_case(&name))
            })
        } else {
            verify_server_name(&parsed, &server_name).is_ok()
        };
        if !covered {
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

    /// The certificate the listener presents for the name, DER encoded: the first in the chain.
    #[must_use]
    pub fn certificate_der(&self) -> &CertificateDer<'static> {
        &self.key.cert[0]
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

#[cfg(test)]
mod tests {
    use std::error::Error as _;

    use super::{HostCertificate, HostCertificateError};
    use crate::test_support::{OperatorAuthority, ScratchDirectory};

    const GRAPH: &str = "graph.microsoft.com";
    const VAULTS: &str = "*.vault.azure.net";
    const SUFFIX: &str = "azure-double.localhost";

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

    /// Checks that the message is `problem` followed by the underlying error, which the error also
    /// returns as its source.
    fn assert_explains(error: &HostCertificateError, problem: &str) {
        let source = error.source().expect("the underlying error");
        assert_eq!(error.to_string(), format!("{problem}: {source}"));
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
        let error = refused.unwrap_err();
        assert!(error.source().is_none(), "{error:?}");
        assert_eq!(
            error.to_string(),
            "host certificate for 10.0.0.1: the name is not a DNS name"
        );
    }

    #[test]
    fn refuses_names_the_root_covers() {
        let directory = ScratchDirectory::new("host-local");
        let authority = OperatorAuthority::new();
        for name in ["localhost", "login.azure-double.localhost", "localhost."] {
            let issued = authority.issue(&[name.trim_end_matches('.')]);
            let refused = load(&directory, name, &issued.certificate, &issued.key);
            assert!(
                matches!(refused, Err(HostCertificateError::LocalName { .. })),
                "{name}: {refused:?}"
            );
            assert_eq!(
                refused.unwrap_err().to_string(),
                format!(
                    "host certificate for {}: only the installation root certifies local names",
                    name.trim_end_matches('.')
                )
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
        assert_explains(
            &refused.unwrap_err(),
            &format!(
                "host certificate for {GRAPH}: cannot read {}",
                directory.path().join("missing.pem").display()
            ),
        );
    }

    #[test]
    fn refuses_a_key_file_that_does_not_exist() {
        let directory = ScratchDirectory::new("host-missing-key");
        let issued = OperatorAuthority::new().issue(&[GRAPH]);
        let certificate = directory.write("certificate.pem", &issued.certificate);
        let key = directory.path().join("missing-key.pem");
        let refused = HostCertificate::load(GRAPH, &certificate, &key);
        assert!(
            matches!(refused, Err(HostCertificateError::Unreadable { .. })),
            "{refused:?}"
        );
        assert_explains(
            &refused.unwrap_err(),
            &format!(
                "host certificate for {GRAPH}: cannot read {}",
                key.display()
            ),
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
        assert_eq!(
            refused.unwrap_err().to_string(),
            format!(
                "host certificate for {GRAPH}: {} holds no PEM certificate",
                directory.path().join("certificate.pem").display()
            )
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
        assert_eq!(
            refused.unwrap_err().to_string(),
            format!(
                "host certificate for {GRAPH}: {} holds no PEM private key",
                directory.path().join("key.pem").display()
            )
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
        assert_explains(
            &refused.unwrap_err(),
            &format!(
                "host certificate for {GRAPH}: the key in {} is not a supported RSA, ECDSA, or \
                 Ed25519 key",
                directory.path().join("key.pem").display()
            ),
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
        assert_explains(
            &refused.unwrap_err(),
            &format!(
                "host certificate for {GRAPH}: the certificate in {} cannot be parsed",
                directory.path().join("certificate.pem").display()
            ),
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
        assert_eq!(
            refused.unwrap_err().to_string(),
            format!(
                "host certificate for {GRAPH}: the key in {} does not match the certificate in {}",
                directory.path().join("key.pem").display(),
                directory.path().join("certificate.pem").display()
            )
        );
    }

    /// A Key Vault client reaches each vault at its own name under `vault.azure.net`, so one
    /// wildcard certificate serves every vault.
    #[test]
    fn loads_a_wildcard_certificate_for_a_wildcard_name() {
        let directory = ScratchDirectory::new("host-wildcard");
        let issued = OperatorAuthority::new().issue(&[VAULTS]);
        let host = load(
            &directory,
            "*.Vault.Azure.net.",
            &issued.certificate,
            &issued.key,
        )
        .unwrap();
        assert_eq!(host.name(), VAULTS);
    }

    #[test]
    fn refuses_a_wildcard_name_under_a_local_name() {
        let directory = ScratchDirectory::new("host-wildcard-local");
        let issued = OperatorAuthority::new().issue(&["*.vault.azure-double.localhost"]);
        let refused = load(
            &directory,
            "*.vault.azure-double.localhost",
            &issued.certificate,
            &issued.key,
        );
        assert!(
            matches!(refused, Err(HostCertificateError::LocalName { .. })),
            "{refused:?}"
        );
        assert_eq!(
            refused.unwrap_err().to_string(),
            "host certificate for *.vault.azure-double.localhost: only the installation root \
             certifies local names"
        );
    }

    /// The local loader accepts the local wildcard that `load` refuses, and like `load` it needs a
    /// certificate that lists the wildcard itself.
    #[test]
    fn loads_a_local_wildcard_certificate_only_when_it_lists_the_wildcard() {
        let directory = ScratchDirectory::new("host-wildcard-load-local");
        let wildcard = OperatorAuthority::new().issue(&["*.vault.azure-double.localhost"]);
        let certificate = directory.write("certificate.pem", &wildcard.certificate);
        let key = directory.write("key.pem", &wildcard.key);
        let host = HostCertificate::load_local(
            "*.Vault.azure-double.localhost",
            SUFFIX,
            &certificate,
            &key,
        )
        .unwrap();
        assert_eq!(host.name(), "*.vault.azure-double.localhost");

        let one = OperatorAuthority::new().issue(&["contoso.vault.azure-double.localhost"]);
        let certificate = directory.write("one.pem", &one.certificate);
        let key = directory.write("one-key.pem", &one.key);
        let refused = HostCertificate::load_local(
            "*.vault.azure-double.localhost",
            SUFFIX,
            &certificate,
            &key,
        );
        assert!(
            matches!(refused, Err(HostCertificateError::NameNotCovered { .. })),
            "{refused:?}"
        );
        assert_eq!(
            refused.unwrap_err().to_string(),
            format!(
                "host certificate for *.vault.azure-double.localhost: the certificate in {} does \
                 not list *.vault.azure-double.localhost in its subject alternative names",
                directory.path().join("one.pem").display()
            )
        );
        for name in [
            "*.localhost",
            "*.vault.localhost",
            "*.vault.azure.net",
            "*.*.vault.azure-double.localhost",
        ] {
            let refused = HostCertificate::load_local(name, SUFFIX, &certificate, &key);
            assert!(
                matches!(refused, Err(HostCertificateError::NonLocalName { .. })),
                "{name}: {refused:?}"
            );
            assert_eq!(
                refused.unwrap_err().to_string(),
                format!(
                    "host certificate for {name}: the name must be localhost or a name under \
                     {SUFFIX}, the name suffix"
                )
            );
        }
    }

    /// A certificate for one vault doesn't cover every vault, even though it covers a name the
    /// wildcard matches.
    #[test]
    fn refuses_a_wildcard_name_whose_certificate_lacks_the_wildcard() {
        let directory = ScratchDirectory::new("host-wildcard-not-covered");
        let issued = OperatorAuthority::new().issue(&["contoso.vault.azure.net"]);
        let refused = load(&directory, VAULTS, &issued.certificate, &issued.key);
        assert!(
            matches!(refused, Err(HostCertificateError::NameNotCovered { .. })),
            "{refused:?}"
        );
        assert_eq!(
            refused.unwrap_err().to_string(),
            format!(
                "host certificate for {VAULTS}: the certificate in {} does not list {VAULTS} in its \
                 subject alternative names",
                directory.path().join("certificate.pem").display()
            )
        );
    }

    #[test]
    fn refuses_a_wildcard_that_isnt_the_whole_leftmost_label() {
        let directory = ScratchDirectory::new("host-wildcard-malformed");
        let issued = OperatorAuthority::new().issue(&[VAULTS]);
        for name in [
            "*",
            "*.",
            "*.*.azure.net",
            "contoso*.vault.azure.net",
            "contoso.*.azure.net",
        ] {
            let refused = load(&directory, name, &issued.certificate, &issued.key);
            assert!(
                matches!(refused, Err(HostCertificateError::NotADnsName { .. })),
                "{name}: {refused:?}"
            );
            assert_eq!(
                refused.unwrap_err().to_string(),
                format!("host certificate for {name}: the name is not a DNS name")
            );
        }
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
        assert_eq!(
            refused.unwrap_err().to_string(),
            format!(
                "host certificate for {GRAPH}: the certificate in {} does not list {GRAPH} in its \
                 subject alternative names",
                directory.path().join("certificate.pem").display()
            )
        );
    }
}
