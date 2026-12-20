//! Which certificate `Origins::fetch` trusts for a name. For a name an operator gave a
//! certificate with `--host-certificate`, it trusts that certificate and nothing else, as the
//! listener presents it for the name. For any other name it trusts the recorded roots and nothing
//! else, so a certificate an operator gave for another name is no reason to trust a server.
//!
//! Each test records what `azure-double start` records, and serves the certificate under test
//! from a TLS server of its own at the recorded address, so it runs wherever rustls does.

use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpListener};
use std::path::Path;
use std::sync::Arc;
use std::thread::{self, JoinHandle};

use azure_double_provider::{Host, Origins};
use rustls::pki_types::pem::PemObject as _;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use rustls::{ServerConfig, ServerConnection, StreamOwned};

#[path = "support/https.rs"]
#[expect(
    dead_code,
    reason = "these tests need an operator's certificate authority, not the server"
)]
mod support;

use support::{HANG_LIMIT, OperatorAuthority, Scratch};

/// A TLS server on a loopback port that presents one certificate and answers one request.
struct Presents {
    port: u16,
    served: JoinHandle<()>,
}

impl Presents {
    fn start(files: &(impl AsRef<Path>, impl AsRef<Path>)) -> Self {
        let chain = CertificateDer::pem_file_iter(files.0.as_ref())
            .expect("a certificate file")
            .collect::<Result<Vec<_>, _>>()
            .expect("PEM certificates");
        let key = PrivateKeyDer::from_pem_file(files.1.as_ref()).expect("a key file");
        let config = ServerConfig::builder_with_provider(Arc::new(ring_provider()))
            .with_safe_default_protocol_versions()
            .expect("the default protocol versions")
            .with_no_client_auth()
            .with_single_cert(chain, key)
            .expect("a usable certificate and key");
        let config = Arc::new(config);
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("a port is free");
        let port = listener.local_addr().expect("a bound address").port();
        let served = thread::spawn(move || {
            let (socket, _) = listener.accept().expect("fetch connects");
            socket
                .set_read_timeout(Some(HANG_LIMIT))
                .expect("the timeout is valid");
            let connection = ServerConnection::new(config).expect("a server connection");
            let mut stream = StreamOwned::new(connection, socket);
            let mut head = [0; 1024];
            // A client that refuses the certificate ends the handshake, and this read with it.
            if stream.read(&mut head).is_ok() {
                let _ = stream.write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                );
                stream.conn.send_close_notify();
                let _ = stream.flush();
            }
        });
        Self { port, served }
    }

    fn url(&self) -> String {
        format!("https://localhost:{}/keys", self.port)
    }

    /// What `azure-double start` records for a Graph listener at this server's port, with the
    /// given roots and operator certificates.
    fn origins(&self, roots: &[&CertificateDer<'_>], certificates: &[(&str, &Path)]) -> Origins {
        let certificates = certificates
            .iter()
            .map(|&(name, file)| {
                let certificate = CertificateDer::from_pem_file(file).expect("a certificate file");
                (name.to_owned(), certificate.to_vec())
            })
            .collect();
        Origins::new(vec![(
            Host::Graph,
            format!("https://localhost:{}/", self.port),
        )])
        .with_addresses(vec![(Host::Graph, Ipv4Addr::LOCALHOST.into())])
        .with_roots(roots.iter().map(|root| root.to_vec()).collect())
        .with_certificates(certificates)
    }

    fn finish(self) {
        self.served.join().expect("the server thread ends");
    }
}

fn ring_provider() -> rustls::crypto::CryptoProvider {
    #[expect(
        deprecated,
        reason = "rustls 0.23.48 deprecates the ring provider, which Azure Double's listeners use"
    )]
    rustls::crypto::ring::default_provider()
}

/// For a name an operator gave a certificate, fetch trusts that certificate alone. A server that
/// presents a certificate a recorded root issued for the name is refused; the operator's
/// certificate is accepted.
#[test]
fn a_fetch_to_a_name_with_an_operators_certificate_trusts_only_that_certificate() {
    let scratch = Scratch::new("fetch-pin-precedence");
    let root = OperatorAuthority::new();
    // An authority whose name differs from the root's, so the root can't be taken for its issuer.
    let operator = OperatorAuthority::new().intermediate();
    let from_root = root.issue(&scratch, &["localhost"], false);
    let operators = operator.issue(&scratch, &["localhost"], false);

    let server = Presents::start(&from_root);
    let origins = server.origins(&[root.certificate()], &[("localhost", &operators.0)]);
    let error = origins
        .fetch(&server.url())
        .expect_err("only the operator's certificate is trusted for localhost");
    assert_eq!(
        error.to_string(),
        format!(
            "can't fetch {}: invalid peer certificate: UnknownIssuer",
            server.url()
        )
    );
    server.finish();

    let server = Presents::start(&operators);
    let origins = server.origins(&[root.certificate()], &[("localhost", &operators.0)]);
    let response = origins
        .fetch(&server.url())
        .expect("the operator's certificate for localhost is trusted");
    assert_eq!(response.status(), 200);
    server.finish();
}

/// For a name no operator gave a certificate, fetch trusts the recorded roots alone. A server
/// that presents a certificate an operator gave for another name is refused, even though the
/// certificate also lists this name; a certificate a recorded root issued is accepted.
#[test]
fn a_fetch_doesnt_trust_a_certificate_an_operator_gave_for_another_name() {
    let scratch = Scratch::new("fetch-pin-scope");
    let root = OperatorAuthority::new();
    // An authority whose name differs from the root's, so the root can't be taken for its issuer.
    let operator = OperatorAuthority::new().intermediate();
    let for_other = operator.issue(
        &scratch,
        &["other.azure-double.localhost", "localhost"],
        false,
    );
    let from_root = root.issue(&scratch, &["localhost"], false);

    let server = Presents::start(&for_other);
    let origins = server.origins(
        &[root.certificate()],
        &[("other.azure-double.localhost", &for_other.0)],
    );
    let error = origins
        .fetch(&server.url())
        .expect_err("the certificate was given for other.azure-double.localhost");
    assert_eq!(
        error.to_string(),
        format!(
            "can't fetch {}: invalid peer certificate: UnknownIssuer",
            server.url()
        )
    );
    server.finish();

    let server = Presents::start(&from_root);
    let origins = server.origins(
        &[root.certificate()],
        &[("other.azure-double.localhost", &for_other.0)],
    );
    let response = origins
        .fetch(&server.url())
        .expect("the root issued the certificate for localhost");
    assert_eq!(response.status(), 200);
    server.finish();
}
