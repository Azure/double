//! A client that reaches Azure Double's HTTPS listeners trusting only the installation root, as a
//! client set up from `azure-double certificate export` does, and the state directory that holds
//! that root.

use std::ffi::OsStr;
use std::fmt::Write as _;
use std::fs;
use std::io::{ErrorKind, Read as _, Write as _};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process;
use std::sync::Arc;

use rustls::pki_types::pem::PemObject as _;
use rustls::pki_types::{CertificateDer, ServerName};
use rustls::{ClientConfig, ClientConnection, RootCertStore, StreamOwned};

use super::child::HANG_LIMIT;
use super::unseeded;

/// A state directory of the test's own, for `XDG_STATE_HOME`, removed when dropped.
pub struct StateHome(PathBuf);

impl StateHome {
    /// An empty directory named for `name` and this process under the test target directory.
    pub fn new(name: &str) -> Self {
        let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}-{}", process::id()));
        if path.exists() {
            fs::remove_dir_all(&path).expect("the old test directory is removable");
        }
        fs::create_dir_all(&path).expect("the test directory is created");
        Self(path)
    }

    /// The `XDG_STATE_HOME` variable that points a process at this directory.
    pub fn variable(&self) -> (&'static str, &OsStr) {
        ("XDG_STATE_HOME", self.0.as_os_str())
    }

    /// The directory, where a test may also keep files of its own that it removes with it.
    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for StateHome {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// The directory and the files in it go when the test that holds them fails.
#[test]
fn a_failed_test_leaves_no_state_home() {
    let state = StateHome::new("state-home-failed");
    let file = state.path().join("file");
    fs::write(&file, "").expect("a file is written");
    let path = state.path().to_owned();
    assert!(file.is_file(), "the file exists before the failure");
    let failed = std::panic::catch_unwind(move || {
        let _held = state;
        panic!("the test fails while it holds the directory");
    });
    assert!(failed.is_err());
    let gone = fs::metadata(&path).expect_err("the directory is gone");
    assert_eq!(gone.kind(), ErrorKind::NotFound, "{gone}");
}

/// Writes the installation root in `state`, as `azure-double certificate export` prints it, to a
/// file in the same directory, and returns the file's path.
pub fn export_root_file(bin: &str, state: &StateHome) -> PathBuf {
    let (name, value) = state.variable();
    let output = unseeded::command(bin)
        .args(["certificate", "export"])
        .env(name, value)
        .output()
        .expect("azure-double runs");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let root = state.path().join("root.pem");
    fs::write(&root, output.stdout).expect("the root certificate is written");
    root
}

/// The installation root in `state`, read from the file that [`export_root_file`] writes.
pub fn export_root(bin: &str, state: &StateHome) -> CertificateDer<'static> {
    CertificateDer::from_pem_file(export_root_file(bin, state))
        .expect("the export is one PEM certificate")
}

/// A TLS client configuration that trusts only `root`.
pub fn client(root: &CertificateDer<'static>) -> Arc<ClientConfig> {
    let mut store = RootCertStore::empty();
    store.add(root.clone()).expect("a usable root");
    #[expect(
        deprecated,
        reason = "rustls 0.23.48 deprecates the ring provider, which Azure Double's listeners use"
    )]
    let provider = rustls::crypto::ring::default_provider();
    let config = ClientConfig::builder_with_provider(Arc::new(provider))
        .with_safe_default_protocol_versions()
        .expect("the default protocol versions")
        .with_root_certificates(store)
        .with_no_client_auth();
    Arc::new(config)
}

/// Sends `GET path` over TLS to `localhost` on `port`, and returns the status code and the body.
pub fn get(client: &Arc<ClientConfig>, port: u16, path: &str) -> (u16, Vec<u8>) {
    get_at(client, "localhost", port, path)
}

/// Sends `GET path` over TLS to `name` on `port`, connecting to 127.0.0.1, as a client that
/// resolves `name` to loopback does, and returns the status code and the body.
pub fn get_at(client: &Arc<ClientConfig>, name: &str, port: u16, path: &str) -> (u16, Vec<u8>) {
    let (status, _, body) = exchange_at(client, name, port, path);
    (status, body)
}

/// Sends `GET path` as [`get_at`] does, and returns the status code, the header block and the
/// body.
pub fn exchange_at(
    client: &Arc<ClientConfig>,
    name: &str,
    port: u16,
    path: &str,
) -> (u16, String, Vec<u8>) {
    request_at(client, name, port, "GET", path, &[], &[])
}

/// Sends `method path` with `headers` and `body` over TLS to `name` on `port`, connecting to
/// 127.0.0.1, as a client that resolves `name` to loopback does, and returns the status code, the
/// header block and the body.
pub fn request_at(
    client: &Arc<ClientConfig>,
    name: &str,
    port: u16,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: &[u8],
) -> (u16, String, Vec<u8>) {
    let server_name = ServerName::try_from(name.to_owned()).expect("a server name");
    let connection =
        ClientConnection::new(Arc::clone(client), server_name).expect("a client connection");
    let socket = TcpStream::connect(("127.0.0.1", port)).expect("the listener accepts");
    socket
        .set_read_timeout(Some(HANG_LIMIT))
        .expect("the timeout is valid");
    let mut stream = StreamOwned::new(connection, socket);
    let mut head = format!("{method} {path} HTTP/1.1\r\nHost: {name}:{port}\r\n");
    for (header, value) in headers {
        write!(head, "{header}: {value}\r\n").expect("a String takes any text");
    }
    if !body.is_empty() {
        write!(head, "Content-Length: {}\r\n", body.len()).expect("a String takes any text");
    }
    head.push_str("Connection: close\r\n\r\n");
    stream
        .write_all(head.as_bytes())
        .and_then(|()| stream.write_all(body))
        .unwrap_or_else(|error| panic!("{path}: the TLS request is sent: {error}"));
    let mut response = Vec::new();
    match stream.read_to_end(&mut response) {
        // A server may close the connection without a TLS close_notify once it has answered.
        Err(error) if error.kind() == ErrorKind::UnexpectedEof && !response.is_empty() => {}
        Err(error) => panic!("{path}: the TLS response is read: {error}"),
        Ok(_) => {}
    }
    let end = response
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .unwrap_or_else(|| panic!("{path}: a header block"));
    let head = String::from_utf8_lossy(&response[..end]).into_owned();
    let status = head
        .split(' ')
        .nth(1)
        .and_then(|code| code.parse().ok())
        .unwrap_or_else(|| panic!("{path}: a status code"));
    (status, head, response[end + 4..].to_vec())
}
