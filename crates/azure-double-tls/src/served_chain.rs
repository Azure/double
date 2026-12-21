//! Whether a running HTTPS listener presents a certificate that chains to a given root, as a
//! client that trusts only that root sees it.

use std::fmt;
use std::io;
use std::net::{SocketAddr, TcpStream};
use std::sync::Arc;
use std::time::Duration;

use rustls::pki_types::{CertificateDer, ServerName};
use rustls::{ClientConfig, ClientConnection, RootCertStore};

use crate::resolver::ring_provider;

/// Why a listener's certificate wasn't shown to chain to the root.
#[derive(Debug)]
pub enum ServedChainError {
    /// No listener accepted a connection at any of the addresses, or the connection failed
    /// before the handshake finished.
    Unreachable(io::Error),
    /// The handshake failed for a TLS reason, such as a certificate that doesn't chain to the
    /// root or doesn't cover the name.
    Refused(rustls::Error),
    /// The root or the name can't be used to check a handshake.
    Unusable(String),
}

impl fmt::Display for ServedChainError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreachable(error) => write!(f, "no TLS handshake: {error}"),
            Self::Refused(error) => write!(f, "the handshake failed: {error}"),
            Self::Unusable(why) => f.write_str(why),
        }
    }
}

impl std::error::Error for ServedChainError {}

/// Finishes a TLS handshake for `name` that trusts only `root`, at the first of `addresses`
/// that accepts.
///
/// It succeeds only when the listener's certificate chains to `root` and covers `name`. Nothing
/// is sent after the handshake.
///
/// # Errors
///
/// Returns [`ServedChainError::Refused`] when the handshake fails for a TLS reason,
/// [`ServedChainError::Unreachable`] when no address accepts or the connection fails, and
/// [`ServedChainError::Unusable`] when `root` or `name` can't be used.
pub fn verify_served_chain(
    root: &CertificateDer<'static>,
    addresses: &[SocketAddr],
    name: &str,
    timeout: Duration,
) -> Result<(), ServedChainError> {
    let mut store = RootCertStore::empty();
    store
        .add(root.clone())
        .map_err(|error| ServedChainError::Unusable(format!("the root can't be used: {error}")))?;
    let config = Arc::new(
        ClientConfig::builder_with_provider(Arc::new(ring_provider()))
            .with_safe_default_protocol_versions()
            .map_err(ServedChainError::Refused)?
            .with_root_certificates(store)
            .with_no_client_auth(),
    );
    let server_name = ServerName::try_from(name.to_owned()).map_err(|error| {
        ServedChainError::Unusable(format!("{name} isn't a server name: {error}"))
    })?;
    let mut last = io::Error::new(io::ErrorKind::NotFound, "no address to connect to");
    for address in addresses {
        let mut stream = match TcpStream::connect_timeout(address, timeout) {
            Ok(stream) => stream,
            Err(error) => {
                last = error;
                continue;
            }
        };
        stream
            .set_read_timeout(Some(timeout))
            .and_then(|()| stream.set_write_timeout(Some(timeout)))
            .map_err(ServedChainError::Unreachable)?;
        let mut connection = ClientConnection::new(Arc::clone(&config), server_name.clone())
            .map_err(ServedChainError::Refused)?;
        while connection.is_handshaking() {
            if let Err(error) = connection.complete_io(&mut stream) {
                let tls = error
                    .get_ref()
                    .and_then(|inner| inner.downcast_ref::<rustls::Error>())
                    .cloned();
                return Err(tls.map_or(
                    ServedChainError::Unreachable(error),
                    ServedChainError::Refused,
                ));
            }
        }
        return Ok(());
    }
    Err(ServedChainError::Unreachable(last))
}
