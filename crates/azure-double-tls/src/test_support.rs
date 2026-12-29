//! Helpers for the crate's unit tests: a fixed clock, an operator's certificate authority, a
//! scratch directory, and an in-memory TLS handshake.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use std::{fs, process};

use rcgen::{
    BasicConstraints, CertificateParams, DistinguishedName, DnType, ExtendedKeyUsagePurpose, IsCa,
    Issuer, KeyIdMethod, KeyUsagePurpose, SerialNumber,
};
use rustls::client::WebPkiServerVerifier;
use rustls::client::danger::ServerCertVerifier as _;
use rustls::crypto::CryptoProvider;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::time_provider::TimeProvider;
use rustls::{ClientConfig, ClientConnection, RootCertStore, ServerConfig, ServerConnection};

use crate::der;
use crate::key::EcdsaKey;

/// The time every unit test runs at: 2027-01-15T08:00:00Z.
pub(crate) fn now() -> SystemTime {
    UNIX_EPOCH + Duration::from_hours(500_000)
}

/// The ring crypto provider, as the crate's server configuration uses.
pub(crate) fn provider() -> Arc<CryptoProvider> {
    Arc::new(crate::resolver::ring_provider())
}

/// A clock for rustls that always reads one time.
#[derive(Debug)]
struct FixedTime(UnixTime);

impl TimeProvider for FixedTime {
    fn current_time(&self) -> Option<UnixTime> {
        Some(self.0)
    }
}

fn root_store(roots: &[&CertificateDer<'static>]) -> Arc<RootCertStore> {
    let mut store = RootCertStore::empty();
    for root in roots {
        store
            .add((*root).clone())
            .expect("a usable root certificate");
    }
    Arc::new(store)
}

/// Verifies a server certificate for a name as a TLS client would, at a given time.
pub(crate) fn verify_server_certificate(
    roots: &[&CertificateDer<'static>],
    end_entity: &CertificateDer<'_>,
    name: &str,
    at: SystemTime,
) -> Result<(), rustls::Error> {
    let verifier = WebPkiServerVerifier::builder_with_provider(root_store(roots), provider())
        .build()
        .expect("a server certificate verifier");
    let name = ServerName::try_from(name.to_owned()).expect("a server name");
    verifier
        .verify_server_cert(
            end_entity,
            &[],
            &name,
            &[],
            UnixTime::since_unix_epoch(since_epoch(at)),
        )
        .map(|_verified| ())
}

fn since_epoch(at: SystemTime) -> Duration {
    at.duration_since(UNIX_EPOCH).expect("a time after 1970")
}

/// A client configuration that recognizes the given roots and reads the time from `now()`.
pub(crate) fn client_config(roots: &[&CertificateDer<'static>]) -> Arc<ClientConfig> {
    let time = UnixTime::since_unix_epoch(since_epoch(now()));
    let config = ClientConfig::builder_with_details(provider(), Arc::new(FixedTime(time)))
        .with_safe_default_protocol_versions()
        .expect("the default protocol versions")
        .with_root_certificates(root_store(roots))
        .with_no_client_auth();
    Arc::new(config)
}

/// Runs a TLS handshake in memory and returns the certificate the server presented, or the
/// client's error.
pub(crate) fn handshake(
    server: Arc<ServerConfig>,
    client: Arc<ClientConfig>,
    name: &str,
) -> Result<CertificateDer<'static>, rustls::Error> {
    let name = ServerName::try_from(name.to_owned()).expect("a server name");
    let mut client = ClientConnection::new(client, name).expect("a client connection");
    let mut server = ServerConnection::new(server).expect("a server connection");
    while client.is_handshaking() || server.is_handshaking() {
        let mut moved = false;
        while client.wants_write() {
            let mut bytes = Vec::new();
            client.write_tls(&mut bytes).expect("client bytes");
            server
                .read_tls(&mut bytes.as_slice())
                .expect("server reads");
            server.process_new_packets()?;
            moved = true;
        }
        while server.wants_write() {
            let mut bytes = Vec::new();
            server.write_tls(&mut bytes).expect("server bytes");
            client
                .read_tls(&mut bytes.as_slice())
                .expect("client reads");
            client.process_new_packets()?;
            moved = true;
        }
        assert!(moved, "the handshake stalled");
    }
    let presented = client.peer_certificates().expect("a server certificate");
    Ok(presented[0].clone().into_owned())
}

/// A certificate and its key in PEM form, as an operator supplies them.
#[derive(Debug)]
pub(crate) struct PemPair {
    pub(crate) certificate: String,
    pub(crate) key: String,
    pub(crate) der: CertificateDer<'static>,
}

/// An operator's own certificate authority, with no name constraints, as the acceptance harness
/// creates for `graph.microsoft.com`.
#[derive(Debug)]
pub(crate) struct OperatorAuthority {
    key: EcdsaKey,
    params: CertificateParams,
    certificate: CertificateDer<'static>,
}

impl OperatorAuthority {
    pub(crate) fn new() -> Self {
        let key = EcdsaKey::generate().expect("a key");
        let mut params = CertificateParams::default();
        let mut name = DistinguishedName::new();
        name.push(DnType::CommonName, "Operator Test Root");
        params.distinguished_name = name;
        params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        params.key_usages = vec![KeyUsagePurpose::KeyCertSign];
        params.key_identifier_method = KeyIdMethod::PreSpecified(key.key_identifier());
        params.serial_number = Some(SerialNumber::from_slice(&[1]));
        params.not_before = (now() - Duration::from_hours(1)).into();
        params.not_after = (now() + Duration::from_hours(24)).into();
        let certificate = params.self_signed(&key).expect("a root").der().clone();
        Self {
            key,
            params,
            certificate,
        }
    }

    pub(crate) fn certificate(&self) -> &CertificateDer<'static> {
        &self.certificate
    }

    /// Issues a server certificate for the given subject alternative names.
    pub(crate) fn issue(&self, names: &[&str]) -> PemPair {
        let key = EcdsaKey::generate().expect("a key");
        let names: Vec<String> = names.iter().map(|name| (*name).to_owned()).collect();
        let mut params = CertificateParams::new(names).expect("valid names");
        params.is_ca = IsCa::ExplicitNoCa;
        params.key_usages = vec![KeyUsagePurpose::DigitalSignature];
        params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
        params.key_identifier_method = KeyIdMethod::PreSpecified(key.key_identifier());
        params.serial_number = Some(SerialNumber::from_slice(&[2]));
        params.not_before = (now() - Duration::from_hours(1)).into();
        params.not_after = (now() + Duration::from_hours(24)).into();
        let issuer = Issuer::from_params(&self.params, &self.key);
        let certificate = params.signed_by(&key, &issuer).expect("a leaf");
        PemPair {
            certificate: pem_text("CERTIFICATE", certificate.der()),
            key: pem_text("PRIVATE KEY", key.pkcs8()),
            der: certificate.der().clone(),
        }
    }
}

/// Encodes bytes as one PEM block.
pub(crate) fn pem_text(tag: &str, contents: &[u8]) -> String {
    pem::encode(&pem::Pem::new(tag, contents))
}

/// `certificate`, which `key` signed, with the contents of its serial number replaced by
/// `serial` and signed again, so that the serial number is the only thing that changed.
pub(crate) fn with_serial_number(certificate: &[u8], serial: &[u8], key: &EcdsaKey) -> Vec<u8> {
    let parts = der::sequence(certificate).expect("a certificate");
    let [tbs, algorithm, _] = parts.as_slice() else {
        panic!("a certificate has three parts");
    };
    let mut fields = Vec::new();
    for (index, field) in der::sequence(tbs.encoded)
        .expect("certificate fields")
        .iter()
        .enumerate()
    {
        if index == 1 {
            fields.extend(der::encode(0x02, serial));
        } else {
            fields.extend_from_slice(field.encoded);
        }
    }
    signed_certificate(&fields, algorithm.encoded, key)
}

/// A certificate with `fields`, which `key` signs, and `algorithm`, both in DER.
pub(crate) fn signed_certificate(fields: &[u8], algorithm: &[u8], key: &EcdsaKey) -> Vec<u8> {
    let tbs = der::encode(der::SEQUENCE, fields);
    let signature = rcgen::SigningKey::sign(key, &tbs).expect("a signature");
    let bits = der::encode(der::BIT_STRING, &[&[0][..], &signature].concat());
    der::encode(der::SEQUENCE, &[tbs.as_slice(), algorithm, &bits].concat())
}

/// A directory under the system's temporary directory, removed when dropped.
#[derive(Debug)]
pub(crate) struct ScratchDirectory(PathBuf);

impl ScratchDirectory {
    #[expect(
        clippy::disallowed_methods,
        reason = "the test harness keeps its scratch directories in the system's temporary directory"
    )]
    pub(crate) fn new(test: &str) -> Self {
        let path = std::env::temp_dir().join(format!("azure-double-tls-{}-{test}", process::id()));
        if path.exists() {
            fs::remove_dir_all(&path).expect("a removable directory");
        }
        fs::create_dir_all(&path).expect("a new directory");
        Self(path)
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }

    /// Writes a file in the directory and returns its path.
    pub(crate) fn write(&self, name: &str, contents: &str) -> PathBuf {
        let path = self.0.join(name);
        fs::write(&path, contents).expect("a writable file");
        path
    }
}

impl Drop for ScratchDirectory {
    fn drop(&mut self) {
        // A leftover directory under the temporary directory does no harm.
        drop(fs::remove_dir_all(&self.0));
    }
}
