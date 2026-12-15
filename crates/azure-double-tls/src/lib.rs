//! The installation root and authority certificate for Azure Double's HTTPS listener.
//!
//! - [`InstallationRoot`] is a certificate authority unique to one installation. Its X.509 name
//!   constraints limit it to `localhost` and the loopback addresses, and its key comes from the
//!   operating system's random source.
//! - [`InstallationRoot::issue_authority_leaf`] issues the server certificate for the authority
//!   host.
//!
//! Nothing here adds the root to a trust store.

mod der;
mod key;
mod local_names;
mod root;
#[cfg(test)]
mod test_support;

pub use root::{InstallationRoot, ROOT_FILE_NAME, RootError};
