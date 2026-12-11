//! Certificates and TLS configuration for Azure Double's HTTPS listener.
//!
//! - [`InstallationRoot`] is a certificate authority unique to one installation. Its X.509 name
//!   constraints limit it to `localhost` and the loopback addresses, and its key comes from the
//!   operating system's random source.
//! - [`InstallationRoot::issue_authority_leaf`] issues the server certificate for the authority
//!   host.
//! - [`HostCertificate`] loads a certificate an operator supplies for a named host, such as
//!   `graph.microsoft.com`. Azure Double never creates certificates for those names.
//! - [`HostResolver`] picks the certificate for each handshake from the server name, and
//!   [`server_config`] builds the rustls server configuration around it.
//!
//! Nothing here adds the root to a trust store.

mod der;
mod host_certificate;
mod key;
mod local_names;
mod resolver;
mod root;
#[cfg(test)]
mod test_support;

pub use host_certificate::{HostCertificate, HostCertificateError};
pub use resolver::{HostResolver, server_config};
pub use root::{InstallationRoot, ROOT_FILE_NAME, RootError};
