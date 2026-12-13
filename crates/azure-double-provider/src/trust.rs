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
    /// Use [`Origins::fetch`] to call Azure Double's own listeners; use this for an issuer
    /// outside Azure Double. Building it is cheap; a provider can build one per request.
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

fn ring_provider() -> CryptoProvider {
    #[expect(
        deprecated,
        reason = "rustls 0.23.48 deprecates the ring provider, which Azure Double's listeners use"
    )]
    rustls::crypto::ring::default_provider()
}
