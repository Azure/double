//! Certificates an operator supplies for named hosts such as `graph.microsoft.com` or `localhost`.
//!
//! Azure Double never creates certificates for names outside its root's constraints. The operator
//! supplies them from a certificate authority of their own. An operator can also supply one for a
//! name under `localhost`, so that several local emulators present certificates from one
//! certificate authority.

use std::path::Path;
use std::sync::Arc;

use rustls::client::verify_server_name;
use rustls::pki_types::pem::{self, PemObject as _};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, ServerName};
use rustls::server::ParsedCertificate;
use rustls::sign::CertifiedKey;
use rustls::{Error as TlsError, InconsistentKeys};
use webpki::EndEntityCert;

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
    /// is a DNS name, not an IP address, the certificate file loads and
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

    /// The host name in lowercase, such as `graph.microsoft.com` or `*.vault.azure.net`.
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

    /// The certificates that follow the first in the file, DER encoded, in file order: the
    /// issuers of the certificate, which an operator adds so that Azure Double trusts them too.
    #[must_use]
    pub fn issuers_der(&self) -> &[CertificateDer<'static>] {
        &self.key.cert[1..]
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
    use super::{HostCertificate, HostCertificateError};
    use crate::test_support::{OperatorAuthority, ScratchDirectory};

    const GRAPH: &str = "graph.microsoft.com";
    const VAULTS: &str = "*.vault.azure.net";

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

    /// An operator who runs several emulators on `localhost` gives each one certificate from one
    /// certificate authority, so an operator's certificate for a name under `localhost` loads too.
    #[test]
    fn loads_a_certificate_for_localhost_or_a_name_under_it() {
        let directory = ScratchDirectory::new("host-local");
        let authority = OperatorAuthority::new();
        for name in ["localhost", "LocalHost", "login.localhost", "localhost."] {
            let issued = authority.issue(&[&name.trim_end_matches('.').to_ascii_lowercase()]);
            let host = load(&directory, name, &issued.certificate, &issued.key)
                .unwrap_or_else(|error| panic!("{name}: {error}"));
            assert_eq!(host.name(), name.trim_end_matches('.').to_ascii_lowercase());
            assert_eq!(host.certificate_der(), &issued.der);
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
    fn loads_a_wildcard_certificate_for_every_vault_under_localhost() {
        let directory = ScratchDirectory::new("host-wildcard-local");
        let issued = OperatorAuthority::new().issue(&["localhost", "*.vault.localhost"]);
        let host = load(
            &directory,
            "*.vault.localhost",
            &issued.certificate,
            &issued.key,
        )
        .unwrap();
        assert_eq!(host.name(), "*.vault.localhost");
        assert_eq!(host.certificate_der(), &issued.der);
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
    }
}
