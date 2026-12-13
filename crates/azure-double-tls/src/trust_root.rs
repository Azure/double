//! Roots an operator names with `azure-double start --trust-root`, which every provider trusts
//! along with the installation root.
//!
//! Naming a root is the only way to add one. A certificate that follows the first in a
//! `--host-certificate` file, such as an intermediate, is part of the chain the listener presents
//! and nothing more.

use std::error::Error;
use std::fmt;
use std::path::{Path, PathBuf};

use rustls::pki_types::CertificateDer;
use rustls::pki_types::pem::{self, PemObject as _};

/// Why a file `--trust-root` names was refused.
#[derive(Debug)]
#[non_exhaustive]
pub enum TrustRootError {
    /// The file could not be read or does not hold valid PEM.
    Unreadable {
        /// The file.
        path: PathBuf,
        /// The underlying error.
        source: pem::Error,
    },
    /// The file holds no PEM certificate.
    NoCertificate {
        /// The file.
        path: PathBuf,
    },
    /// A certificate in the file can't serve as a root, for example because it doesn't parse.
    Unusable {
        /// The file.
        path: PathBuf,
        /// The certificate's position in the file, counting from 1.
        index: usize,
        /// Why it can't be a root.
        source: webpki::Error,
    },
}

impl fmt::Display for TrustRootError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreadable { path, source } => {
                write!(f, "trust root {}: cannot read it: {source}", path.display())
            }
            Self::NoCertificate { path } => {
                write!(f, "trust root {}: holds no PEM certificate", path.display())
            }
            Self::Unusable {
                path,
                index,
                source,
            } => write!(
                f,
                "trust root {}: certificate {index} in the file can't be a root: {source}",
                path.display()
            ),
        }
    }
}

impl Error for TrustRootError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Unreadable { source, .. } => Some(source),
            Self::NoCertificate { .. } => None,
            Self::Unusable { source, .. } => Some(source),
        }
    }
}

/// Reads every PEM certificate in the file at `path`, in file order, each a root to trust.
///
/// # Errors
///
/// Returns a [`TrustRootError`] when the file can't be read, doesn't hold valid PEM, holds no
/// certificate, or holds a certificate that can't serve as a root.
pub fn load_trust_roots(path: &Path) -> Result<Vec<CertificateDer<'static>>, TrustRootError> {
    let unreadable = |source| TrustRootError::Unreadable {
        path: path.to_owned(),
        source,
    };
    let roots = CertificateDer::pem_file_iter(path)
        .map_err(unreadable)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(unreadable)?;
    if roots.is_empty() {
        return Err(TrustRootError::NoCertificate {
            path: path.to_owned(),
        });
    }
    for (position, root) in roots.iter().enumerate() {
        webpki::anchor_from_trusted_cert(root).map_err(|source| TrustRootError::Unusable {
            path: path.to_owned(),
            index: position + 1,
            source,
        })?;
    }
    Ok(roots)
}

#[cfg(test)]
mod tests {
    use super::{TrustRootError, load_trust_roots};
    use crate::test_support::{OperatorAuthority, ScratchDirectory, pem_text};

    #[test]
    fn every_certificate_in_the_file_is_a_root() {
        let directory = ScratchDirectory::new("trust-root-every");
        let first = OperatorAuthority::new();
        let second = OperatorAuthority::new();
        let pem = format!(
            "{}{}",
            pem_text("CERTIFICATE", first.certificate()),
            pem_text("CERTIFICATE", second.certificate())
        );
        let path = directory.write("roots.pem", &pem);

        let roots = load_trust_roots(&path).expect("two roots");

        assert_eq!(roots.len(), 2);
        assert_eq!(&roots[0], first.certificate());
        assert_eq!(&roots[1], second.certificate());
    }

    #[test]
    fn a_file_without_a_certificate_is_refused() {
        let directory = ScratchDirectory::new("trust-root-none");
        let path = directory.write("empty.pem", "no PEM here\n");

        let error = load_trust_roots(&path).expect_err("no certificate");

        assert!(
            matches!(&error, TrustRootError::NoCertificate { path: refused } if *refused == path),
            "{error:?}"
        );
        assert_eq!(
            error.to_string(),
            format!("trust root {}: holds no PEM certificate", path.display())
        );
    }

    #[test]
    fn a_certificate_that_cant_be_a_root_is_refused_by_its_position() {
        let directory = ScratchDirectory::new("trust-root-unusable");
        let root = OperatorAuthority::new();
        let pem = format!(
            "{}{}",
            pem_text("CERTIFICATE", root.certificate()),
            pem_text("CERTIFICATE", b"not a certificate")
        );
        let path = directory.write("roots.pem", &pem);

        let error = load_trust_roots(&path).expect_err("the second can't be a root");

        assert!(
            matches!(&error, TrustRootError::Unusable { index: 2, .. }),
            "{error:?}"
        );
        assert!(
            error.to_string().starts_with(&format!(
                "trust root {}: certificate 2 in the file can't be a root: ",
                path.display()
            )),
            "{error}"
        );
    }

    #[test]
    fn a_missing_file_is_refused() {
        let directory = ScratchDirectory::new("trust-root-missing");
        let path = directory.path().join("missing.pem");

        let error = load_trust_roots(&path).expect_err("no file");

        assert!(
            error
                .to_string()
                .starts_with(&format!("trust root {}: cannot read it: ", path.display())),
            "{error}"
        );
    }
}
