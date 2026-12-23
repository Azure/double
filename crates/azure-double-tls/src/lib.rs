//! Certificates and TLS configuration for Azure Double's HTTPS listener.
//!
//! - [`InstallationRoot`] is a certificate authority unique to one installation. Its X.509 name
//!   constraints limit it to `localhost` and the loopback addresses, and its key comes from the
//!   operating system's random source.
//! - [`InstallationRoot::issue_leaf`] issues the server certificate a listener presents for
//!   `localhost`, the loopback addresses, and the names it serves.
//! - [`HostCertificate`] loads a certificate an operator supplies. Service startup uses its
//!   local DNS loader.
//! - [`HostResolver`] picks the certificate for each handshake from the server name, and
//!   [`server_config`] builds the rustls server configuration around it.
//! - [`load_trust_roots`] reads the roots an operator names for every provider to trust.
//! - [`RootCertificate`] reads an installation root certificate without its key, and checks that
//!   it certifies no more than a root Azure Double generates.
//! - [`verify_served_chain`] checks that a running listener presents a certificate that chains
//!   to a root, as a client that trusts only that root does.
//!
//! [`InstallationRoot::load_or_create`] keeps the root in a state directory only when no other
//! user can read the root file or change the directory. Unix and Windows systems keep a root;
//! on any other system it returns [`RootError::Unsupported`].
#![cfg_attr(
    any(unix, windows),
    doc = "[`InstallationRoot::load`] reads it without creating anything, and \
           [`InstallationRoot::replace`] replaces it with a new root. \
           [`InstallationRoot::publish_certificate`] writes the root certificate, without its \
           key, where programs that read `SSL_CERT_DIR` or `NODE_EXTRA_CA_CERTS` find it."
)]
//! Nothing here adds the root to a trust store.
//!
//! The [certificates design](https://github.com/Azure/double/blob/main/docs/design/certificates.md) describes the root, the host certificates, and the
//! certificate selection. The
//! [CLI guide](https://github.com/Azure/double/blob/main/docs/cli.md#manage-the-installation-root) shows the commands that manage the root.

mod der;
mod host_certificate;
mod host_name;
mod key;
mod local_names;
mod powershell;
#[cfg(any(unix, windows))]
mod published;
mod resolver;
mod root;
mod root_certificate;
mod served_chain;
#[cfg(unix)]
mod storage;
#[cfg(windows)]
#[path = "windows_storage.rs"]
mod storage;
#[cfg(any(unix, windows))]
mod subject_hash;
#[cfg(test)]
mod test_support;
mod trust_root;

pub use host_certificate::{HostCertificate, HostCertificateError};
pub use host_name::{host_matches, preferred_for};
pub use local_names::{is_local_dns_name, is_local_wildcard_name, is_served_name, leaf_names};
pub use powershell::powershell_string;
#[cfg(any(unix, windows))]
pub use published::{CERTIFICATE_DIRECTORY_NAME, CERTIFICATE_FILE_NAME, PublishedCertificate};
pub use resolver::{HostResolver, server_config};
pub use root::{InstallationRoot, ROOT_FILE_NAME, RootError};
pub use root_certificate::{RootCertificate, RootCertificateError, x509_time};
pub use served_chain::{ServedChainError, verify_served_chain};
pub use trust_root::{TrustRootError, load_trust_roots};
