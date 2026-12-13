//! An HTTPS server outside Azure Double, such as the separate test issuer that a test run names
//! with an override, so a test can see whom a provider's own client trusts.

use std::io::{BufRead as _, BufReader, Write as _};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::Duration;

use crate::support::HANG_LIMIT;

use rustls::pki_types::pem::PemObject as _;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use rustls::{ServerConfig, ServerConnection, StreamOwned};

/// The body every request gets.
pub const DOCUMENT: &str = r#"{"issuer":"outside"}"#;

/// A server on `127.0.0.1` that presents one certificate chain and answers every request it
/// reads with [`DOCUMENT`]. It runs until the test process ends.
pub struct Outside {
    pub port: u16,
    answered: Arc<AtomicUsize>,
    /// The client address of each connection the server accepted, in order.
    accepted: mpsc::Receiver<SocketAddr>,
}

impl Outside {
    /// Serves the PEM chain in `certificate`, leaf first, with the PEM key in `key`.
    pub fn start(certificate: &Path, key: &Path) -> Self {
        let chain = CertificateDer::pem_file_iter(certificate)
            .expect("a readable chain")
            .collect::<Result<Vec<_>, _>>()
            .expect("PEM certificates");
        let key = PrivateKeyDer::from_pem_file(key).expect("a PEM key");
        let config = ServerConfig::builder_with_provider(Arc::new(ring_provider()))
            .with_safe_default_protocol_versions()
            .expect("the default protocol versions")
            .with_no_client_auth()
            .with_single_cert(chain, key)
            .expect("a usable certificate and key");
        let config = Arc::new(config);
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("a free port");
        let port = listener.local_addr().expect("an address").port();
        let answered = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&answered);
        let (peers, accepted) = mpsc::channel();
        thread::spawn(move || {
            for socket in listener.incoming().map_while(Result::ok) {
                if let Ok(peer) = socket.peer_addr() {
                    // The test that owns the receiver may have ended.
                    let _ = peers.send(peer);
                }
                drop(socket.set_read_timeout(Some(Duration::from_secs(10))));
                let connection =
                    ServerConnection::new(Arc::clone(&config)).expect("a server connection");
                let mut stream = BufReader::new(StreamOwned::new(connection, socket));
                // A client that refuses the certificate ends the handshake, and the read fails.
                let mut line = String::new();
                while stream.read_line(&mut line).is_ok_and(|read| read > 2) {
                    line.clear();
                }
                if line != "\r\n" {
                    continue;
                }
                count.fetch_add(1, Ordering::SeqCst);
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\
                     Connection: close\r\n\r\n{DOCUMENT}",
                    DOCUMENT.len()
                );
                let mut stream = stream.into_inner();
                drop(stream.write_all(response.as_bytes()));
                stream.conn.send_close_notify();
                drop(stream.flush());
            }
        });
        Self {
            port,
            answered,
            accepted,
        }
    }

    /// How many requests the server read and answered.
    pub fn answered(&self) -> usize {
        self.answered.load(Ordering::SeqCst)
    }

    /// How many clients connected to the server since the last call, whether or not they
    /// finished a handshake. It connects once itself and waits until the server accepts that
    /// connection, which comes after every earlier one, and doesn't count it.
    pub fn connections(&self) -> usize {
        let probe = TcpStream::connect(("127.0.0.1", self.port)).expect("the server accepts");
        let own = probe.local_addr().expect("an address");
        let mut others = 0;
        loop {
            match self.accepted.recv_timeout(HANG_LIMIT) {
                Ok(peer) if peer == own => return others,
                Ok(_) => others += 1,
                Err(error) => panic!("the server accepted no connection from {own}: {error}"),
            }
        }
    }
}

fn ring_provider() -> rustls::crypto::CryptoProvider {
    #[expect(
        deprecated,
        reason = "rustls 0.23.48 deprecates the ring provider, which Azure Double's listeners use"
    )]
    rustls::crypto::ring::default_provider()
}
