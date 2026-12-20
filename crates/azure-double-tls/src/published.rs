//! Publishes the installation root's certificate, without its key, where programs that read
//! `SSL_CERT_DIR` or `NODE_EXTRA_CA_CERTS` find it.

use std::path::{Path, PathBuf};

use crate::RootCertificate;
use crate::root::{InstallationRoot, ROOT_FILE_NAME, RootError, temporary_name};
use crate::storage::StateDirectory;
use crate::subject_hash::subject_hash;

/// The directory in the state directory that holds the root certificate under its OpenSSL
/// subject-hash name, `<hash>.0`, for `SSL_CERT_DIR`.
pub const CERTIFICATE_DIRECTORY_NAME: &str = "certificates";

/// The file in the state directory that holds the root certificate in PEM form, for
/// `NODE_EXTRA_CA_CERTS`.
pub const CERTIFICATE_FILE_NAME: &str = "installation-root-certificate.pem";

/// Where [`InstallationRoot::publish_certificate`] put the root certificate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublishedCertificate {
    directory: PathBuf,
    file: PathBuf,
}

impl PublishedCertificate {
    /// The certificate directory, which holds only the root certificate, named `<hash>.0`.
    #[must_use]
    pub fn directory(&self) -> &Path {
        &self.directory
    }

    /// The certificate file.
    #[must_use]
    pub fn file(&self) -> &Path {
        &self.file
    }
}

impl InstallationRoot {
    /// Publishes the root certificate, without its key, in `directory`, the state directory, as
    /// [`CERTIFICATE_FILE_NAME`] and as `<hash>.0` in [`CERTIFICATE_DIRECTORY_NAME`].
    ///
    /// `<hash>` is OpenSSL's subject name hash, the name OpenSSL looks a certificate up by in an
    /// `SSL_CERT_DIR` directory. Any other file in that directory is removed, because .NET on
    /// Linux reads every file there. The paths don't depend on the root, so they stay the same
    /// after the root is replaced and published again. Each file is replaced in one step and
    /// only its owner can read it.
    ///
    /// The checks [`InstallationRoot::load_or_create`] makes on the state directory apply to it
    /// and to the certificate directory.
    ///
    /// # Errors
    ///
    /// Returns [`RootError::NotPrivate`] when a directory fails those checks, and
    /// [`RootError::Io`] when a file can't be written or removed.
    pub fn publish_certificate(&self, directory: &Path) -> Result<PublishedCertificate, RootError> {
        publish(
            self.certificate_der().as_ref(),
            &self.certificate_pem(),
            directory,
        )
    }
}

impl RootCertificate {
    /// Publishes this public root using the same private-directory checks, atomic replacement,
    /// and certificate paths as [`InstallationRoot::publish_certificate`].
    ///
    /// # Errors
    ///
    /// Returns [`RootError::NotPrivate`] for an unsafe directory and [`RootError::Io`] when a
    /// file can't be written or removed.
    pub fn publish_certificate(&self, directory: &Path) -> Result<PublishedCertificate, RootError> {
        publish(
            self.certificate_der().as_ref(),
            &self.certificate_pem(),
            directory,
        )
    }
}

fn publish(
    certificate: &[u8],
    pem: &str,
    directory: &Path,
) -> Result<PublishedCertificate, RootError> {
    let state = StateDirectory::open(directory)?;
    let hash = subject_hash(certificate).ok_or_else(|| RootError::Malformed {
        path: state.path_of(ROOT_FILE_NAME),
        reason: "its certificate's subject has no OpenSSL subject hash".to_owned(),
    })?;
    let certificates = state.child(CERTIFICATE_DIRECTORY_NAME)?;
    let hashed = format!("{hash}.0");
    state.replace(
        &temporary_name(&hashed)?,
        &certificates,
        &hashed,
        pem.as_bytes(),
    )?;
    certificates.remove_all_but(&hashed)?;
    state.replace(
        &temporary_name(CERTIFICATE_FILE_NAME)?,
        &state,
        CERTIFICATE_FILE_NAME,
        pem.as_bytes(),
    )?;
    Ok(PublishedCertificate {
        directory: state.path_of(CERTIFICATE_DIRECTORY_NAME),
        file: state.path_of(CERTIFICATE_FILE_NAME),
    })
}
