//! The connections of a listener that speaks a provider's own protocol instead of HTTP.
//!
//! A provider declares the listener with
//! [`Protocol::Stream`](crate::registry::Protocol::Stream) and returns its [`StreamHandler`] from
//! [`Provider::stream_handler`](crate::Provider::stream_handler). The server binds the listener,
//! completes the TLS handshake, and gives the handler each [`Connection`]. It reads and writes
//! nothing on the connection itself, so fault rules, the request log, and the body limit don't
//! apply to one.

use std::fmt;
use std::pin::Pin;
use std::sync::Arc;

use tokio::io::{AsyncRead, AsyncWrite};

use crate::{Host, Origins};

/// The bytes of a connection in both directions, after decryption when the listener has TLS.
pub trait Stream: AsyncRead + AsyncWrite + Send + Unpin {}

impl<T: AsyncRead + AsyncWrite + Send + Unpin> Stream for T {}

/// One connection that a client opened to a stream listener.
#[non_exhaustive]
pub struct Connection {
    /// The host of the listener that accepted the connection.
    pub host: Host,
    /// The connection's bytes. Call `shutdown` on it to end the connection. Dropping it closes the
    /// connection too, but sends no TLS closing alert, so a client can report that the connection
    /// was cut short.
    pub stream: Box<dyn Stream>,
    /// The server name the client sent in its TLS handshake, or `None` for a connection without
    /// TLS or without a name.
    pub server_name: Option<String>,
    /// The origin of every running host.
    pub origins: Arc<Origins>,
}

impl Connection {
    /// A connection to the listener of `host`.
    #[must_use]
    pub fn new(
        host: Host,
        stream: Box<dyn Stream>,
        server_name: Option<String>,
        origins: Arc<Origins>,
    ) -> Self {
        Self {
            host,
            stream,
            server_name,
            origins,
        }
    }
}

impl fmt::Debug for Connection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Connection")
            .field("host", &self.host)
            .field("server_name", &self.server_name)
            .field("origins", &self.origins)
            .finish_non_exhaustive()
    }
}

/// The work of serving one connection, which ends when the connection does.
pub type Serving = Pin<Box<dyn Future<Output = ()> + Send>>;

/// Serves the connections of a provider's stream listener.
pub trait StreamHandler: Send + Sync {
    /// Serves `connection` until it closes. The server runs the returned work beside every other
    /// connection on one thread, so the work must wait only with `await` and never block. When the
    /// server stops, it drops unfinished work, which closes the connection.
    fn serve(&self, connection: Connection) -> Serving;
}
