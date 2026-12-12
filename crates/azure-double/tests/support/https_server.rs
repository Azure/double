//! A small HTTPS server for client tests. It serves the authority leaf issued by the
//! installation root in a state directory and answers every request with `200 OK` and the body
//! `ok`.

use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, TcpListener};
use std::path::Path;
use std::sync::Arc;
use std::thread;
use std::time::SystemTime;

use azure_double_tls::{HostResolver, InstallationRoot, server_config};
use rustls::{ServerConnection, StreamOwned};

/// Starts the server on a free port of 127.0.0.1 and returns the port. The server runs until the
/// test process exits.
pub fn serve(state: &Path) -> u16 {
    #[expect(
        clippy::disallowed_methods,
        reason = "the clients under test check validity against the host clock"
    )]
    let now = SystemTime::now();
    let root = InstallationRoot::load(state)
        .expect("a readable installation root")
        .expect("certificate env created the installation root");
    let leaf = root.issue_authority_leaf(now).expect("an authority leaf");
    let resolver = HostResolver::new(leaf, Vec::new()).expect("a resolver");
    let config = Arc::new(server_config(Arc::new(resolver)).expect("a server configuration"));
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("a free port");
    let port = listener.local_addr().expect("a bound address").port();
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let Ok(connection) = ServerConnection::new(Arc::clone(&config)) else {
                continue;
            };
            // A client that rejects the certificate ends the handshake, and with it this
            // exchange.
            let _ = respond(&mut StreamOwned::new(connection, stream));
        }
    });
    port
}

fn respond(stream: &mut StreamOwned<ServerConnection, std::net::TcpStream>) -> io::Result<()> {
    let mut request = Vec::new();
    let mut buffer = [0; 1024];
    while !request.windows(4).any(|window| window == b"\r\n\r\n") {
        let read = stream.read(&mut buffer)?;
        if read == 0 {
            return Ok(());
        }
        request.extend_from_slice(&buffer[..read]);
    }
    stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok")?;
    stream.conn.send_close_notify();
    stream.flush()
}
