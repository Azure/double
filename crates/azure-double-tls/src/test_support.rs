//! Helpers for root tests: a fixed clock, certificate verification, and a scratch directory.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use std::{fs, process};

use rustls::RootCertStore;
use rustls::client::WebPkiServerVerifier;
use rustls::client::danger::ServerCertVerifier as _;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};

/// The time every unit test runs at: 2027-01-15T08:00:00Z.
pub(crate) fn now() -> SystemTime {
    UNIX_EPOCH + Duration::from_hours(500_000)
}

/// Verifies a server certificate for a name as a TLS client would, at a given time.
pub(crate) fn verify_server_certificate(
    roots: &[&CertificateDer<'static>],
    end_entity: &CertificateDer<'_>,
    name: &str,
    at: SystemTime,
) -> Result<(), rustls::Error> {
    let mut store = RootCertStore::empty();
    for root in roots {
        store
            .add((*root).clone())
            .expect("a usable root certificate");
    }
    #[expect(
        deprecated,
        reason = "the certificates use ring, and local TLS traffic needs no post-quantum protection"
    )]
    let provider = rustls::crypto::ring::default_provider();
    let verifier = WebPkiServerVerifier::builder_with_provider(Arc::new(store), Arc::new(provider))
        .build()
        .expect("a server certificate verifier");
    let name = ServerName::try_from(name.to_owned()).expect("a server name");
    verifier
        .verify_server_cert(
            end_entity,
            &[],
            &name,
            &[],
            UnixTime::since_unix_epoch(at.duration_since(UNIX_EPOCH).expect("a time after 1970")),
        )
        .map(|_verified| ())
}

/// A directory under the system's temporary directory, removed when dropped.
#[derive(Debug)]
pub(crate) struct ScratchDirectory(PathBuf);

impl ScratchDirectory {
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
}

impl Drop for ScratchDirectory {
    fn drop(&mut self) {
        // A leftover directory under the temporary directory does no harm.
        drop(fs::remove_dir_all(&self.0));
    }
}
