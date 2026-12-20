//! What the HTTPS tests share: a server started with `start` options, the installation root it
//! exports, a rustls client that trusts only the roots a test names, and an operator's own
//! certificate authority, as the acceptance harness creates for the Microsoft host names.

#[path = "../../../azure-double/tests/support/unseeded.rs"]
mod unseeded;

use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, mpsc};
use std::time::{Duration, SystemTime};
use std::{env, fs, process, thread};

use rcgen::{
    BasicConstraints, CertificateParams, DistinguishedName, DnType, ExtendedKeyUsagePurpose, IsCa,
    Issuer, KeyUsagePurpose, PKCS_ECDSA_P256_SHA256, PublicKeyData, SerialNumber,
    SignatureAlgorithm, SigningKey,
};
use ring::rand::{SecureRandom as _, SystemRandom};
use ring::signature::{ECDSA_P256_SHA256_ASN1_SIGNING, EcdsaKeyPair, KeyPair as _};
use rustls::pki_types::pem::PemObject as _;
use rustls::pki_types::{CertificateDer, ServerName};
use rustls::{ClientConfig, ClientConnection, RootCertStore, StreamOwned};
use serde_json::Value;

/// The example executable, which adds the example provider to Azure Double.
pub const BIN: &str = env!("CARGO_BIN_EXE_azure-double-example");
/// Bounds every wait, so a hung server fails the test instead of stalling the run.
pub const HANG_LIMIT: Duration = Duration::from_secs(10);
/// A server started by a test, with the JSON object from its first line. Dropping it kills and
/// reaps the process.
pub struct Server {
    child: Child,
    pub ready: Value,
}

impl Server {
    /// Starts a server whose options ask for HTTPS, as [`Server::start`] does, on a system where
    /// Azure Double serves HTTPS. Elsewhere it checks the documented refusal with
    /// [`refuses_https`] and returns `None`, so the test ends having checked what `start` does
    /// there.
    pub fn start_https(state: &Scratch, args: &[&str]) -> Option<Self> {
        Self::start_https_with(BIN, state, args)
    }

    pub fn start_https_with(bin: &str, state: &Scratch, args: &[&str]) -> Option<Self> {
        if refuses_https_with(bin, state, args) {
            None
        } else {
            Some(Self::try_start_with(bin, state, args).unwrap_or_else(|error| panic!("{error}")))
        }
    }

    pub fn start(state: &Scratch, args: &[&str]) -> Self {
        Self::try_start(state, args).unwrap_or_else(|error| panic!("{error}"))
    }

    /// Starts a server, or returns what it wrote to standard error when it stopped before it
    /// printed its first line.
    pub fn try_start(state: &Scratch, args: &[&str]) -> Result<Self, String> {
        Self::try_start_with(BIN, state, args)
    }

    fn try_start_with(bin: &str, state: &Scratch, args: &[&str]) -> Result<Self, String> {
        let mut child = unseeded::command(bin)
            .args(args)
            .env("XDG_STATE_HOME", state.path())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("azure-double-example starts");
        let stdout = child.stdout.take().expect("standard output is piped");
        let (sender, receiver) = mpsc::channel();
        thread::spawn(move || {
            let mut line = String::new();
            let read = BufReader::new(stdout).read_line(&mut line).map(|_| line);
            let _ = sender.send(read);
        });
        let line = match receiver.recv_timeout(HANG_LIMIT) {
            Ok(Ok(line)) if !line.is_empty() => line,
            other => {
                let _ = child.kill();
                let _ = child.wait();
                let mut stderr = String::new();
                if let Some(mut pipe) = child.stderr.take() {
                    let _ = pipe.read_to_string(&mut stderr);
                }
                return Err(format!(
                    "the server printed no first line ({other:?}); standard error: {stderr}"
                ));
            }
        };
        let ready = serde_json::from_str(&line).unwrap_or_else(|error| panic!("{error}: {line:?}"));
        Ok(Self { child, ready })
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Whether `start` with `args`, which ask for HTTPS, refuses to serve it. Azure Double keeps an
/// installation root only on Unix and Windows, where it can check that no other user can read or
/// change it, so it serves HTTPS only there: on other systems, `start` "names the problem on
/// standard error before any listener binds, and exits with status `1`" (docs/cli.md, "Serve a
/// listener over HTTPS" and "Manage the installation root"; docs/design/certificates.md). On a
/// supported system this returns `false` without running anything. Elsewhere it runs `start`, checks
/// that refusal, that standard output is empty, and that the state directory is as it was, then
/// returns `true`.
pub fn refuses_https(state: &Scratch, args: &[&str]) -> bool {
    refuses_https_with(BIN, state, args)
}

fn refuses_https_with(bin: &str, state: &Scratch, args: &[&str]) -> bool {
    if cfg!(any(unix, windows)) {
        return false;
    }
    let root = state.path().join("azure-double");
    let root_existed = root.exists();
    let mut child = unseeded::command(bin)
        .args(args)
        .env("XDG_STATE_HOME", state.path())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("azure-double-example starts");
    let mut stdout = child.stdout.take().expect("standard output is piped");
    let mut stderr = child.stderr.take().expect("standard error is piped");
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let mut out = Vec::new();
        let mut err = String::new();
        let _ = stdout.read_to_end(&mut out);
        let _ = stderr.read_to_string(&mut err);
        let _ = sender.send((out, err));
    });
    let Ok((stdout, stderr)) = receiver.recv_timeout(HANG_LIMIT) else {
        let _ = child.kill();
        let _ = child.wait();
        panic!("start kept running instead of refusing HTTPS on a system that keeps no root");
    };
    let status = child.wait().expect("the server's status");
    assert_eq!(status.code(), Some(1), "{stderr}");
    assert!(
        stderr.starts_with(
            "Azure Double can't serve HTTPS: Azure Double keeps an installation root only on Unix \
             systems"
        ),
        "{stderr}"
    );
    assert!(stdout.is_empty(), "{stdout:?}");
    assert_eq!(root.exists(), root_existed, "{}", root.display());
    true
}

/// The port of an endpoint written `https://<name>:<port>/`. Port 0 means the server reported
/// the port it was asked for, not the one it's bound to.
pub fn https_port(endpoint: &Value, name: &str) -> u16 {
    endpoint
        .as_str()
        .and_then(|url| url.strip_prefix(&format!("https://{name}:")))
        .and_then(|rest| rest.strip_suffix('/'))
        .and_then(|port| port.parse().ok())
        .filter(|port| *port != 0)
        .unwrap_or_else(|| panic!("{endpoint} is https://{name}:<bound port>/"))
}

/// The installation root, as `azure-double certificate export` prints it.
pub fn export_root(state: &Scratch) -> CertificateDer<'static> {
    let output = Command::new(BIN)
        .args(["certificate", "export"])
        .env("XDG_STATE_HOME", state.path())
        .output()
        .expect("azure-double-example runs");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    CertificateDer::from_pem_slice(&output.stdout).expect("the export is one PEM certificate")
}

/// Runs the management command `args` against the instance whose portal is at `portal`, as a
/// person or an agent would, and returns its `--output json` result.
pub fn manage(state: &Scratch, portal: &str, args: &[&str]) -> Value {
    let output = Command::new(BIN)
        .args(args)
        .args(["--portal", portal, "--output", "json"])
        .env("XDG_STATE_HOME", state.path())
        .stdin(Stdio::null())
        .output()
        .expect("azure-double-example runs");
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("the command printed JSON")
}

/// A TLS client configuration that trusts only `roots`.
pub fn client(roots: &[&CertificateDer<'static>]) -> Arc<ClientConfig> {
    let mut store = RootCertStore::empty();
    for root in roots {
        store.add((*root).clone()).expect("a usable root");
    }
    let config = ClientConfig::builder_with_provider(Arc::new(ring_provider()))
        .with_safe_default_protocol_versions()
        .expect("the default protocol versions")
        .with_root_certificates(store)
        .with_no_client_auth();
    Arc::new(config)
}

/// The host's current time, since an expired or not-yet-valid certificate for
/// [`OperatorAuthority::issue_expired`] and [`OperatorAuthority::issue_not_yet_valid`] must really
/// be outside its validity period for the running server's own clock, which isn't a clock a test
/// can inject.
#[expect(
    clippy::disallowed_methods,
    reason = "the test issues a certificate the running server's own clock must see as expired or not yet valid"
)]
fn host_now() -> SystemTime {
    SystemTime::now()
}

fn ring_provider() -> rustls::crypto::CryptoProvider {
    #[expect(
        deprecated,
        reason = "rustls 0.23.48 deprecates the ring provider, which Azure Double's listeners use"
    )]
    rustls::crypto::ring::default_provider()
}

/// Sends one HTTP/1.1 request over TLS, with `server_name` as the server name and `host` as the
/// `Host` header, to the listener on `port`. Returns the status code, the lowercase header block,
/// and the body, or the error that stopped the handshake or the exchange.
pub fn https_request(
    config: &Arc<ClientConfig>,
    port: u16,
    server_name: &str,
    host: &str,
    path: &str,
) -> std::io::Result<(u16, String, Vec<u8>)> {
    https_send(config, port, server_name, host, "GET", path)
}

/// [`https_request`] with the method of the request.
pub fn https_send(
    config: &Arc<ClientConfig>,
    port: u16,
    server_name: &str,
    host: &str,
    method: &str,
    path: &str,
) -> std::io::Result<(u16, String, Vec<u8>)> {
    let name = ServerName::try_from(server_name.to_owned()).expect("a server name");
    let connection = ClientConnection::new(Arc::clone(config), name).expect("a client connection");
    let socket = TcpStream::connect(("127.0.0.1", port))?;
    socket.set_read_timeout(Some(HANG_LIMIT))?;
    let mut stream = StreamOwned::new(connection, socket);
    let head = format!(
        "{method} {path} HTTP/1.1\r\nHost: {host}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
    );
    stream.write_all(head.as_bytes())?;
    let mut response = Vec::new();
    match stream.read_to_end(&mut response) {
        // A server may close the connection without a TLS close_notify once it has answered.
        Err(error) if error.kind() == ErrorKind::UnexpectedEof && !response.is_empty() => {}
        other => {
            other?;
        }
    }
    let end = response
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .expect("the response has a header block");
    let head = String::from_utf8(response[..end].to_vec())
        .expect("the header block is text")
        .to_lowercase();
    let status = head
        .split(' ')
        .nth(1)
        .and_then(|code| code.parse().ok())
        .expect("the response has a status code");
    Ok((status, head, response[end + 4..].to_vec()))
}

/// An operator's own certificate authority, with no name constraints, as the acceptance harness
/// creates for the Microsoft host names.
pub struct OperatorAuthority {
    key: EcdsaKey,
    params: CertificateParams,
    certificate: CertificateDer<'static>,
}

impl OperatorAuthority {
    pub fn new() -> Self {
        let key = EcdsaKey::generate();
        let mut params = CertificateParams::default();
        let mut name = DistinguishedName::new();
        name.push(DnType::CommonName, "Operator Test Root");
        params.distinguished_name = name;
        params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        params.key_usages = vec![KeyUsagePurpose::KeyCertSign];
        params.serial_number = Some(key.serial_number());
        let certificate = params.self_signed(&key).expect("a root").der().clone();
        Self {
            key,
            params,
            certificate,
        }
    }

    pub fn certificate(&self) -> &CertificateDer<'static> {
        &self.certificate
    }

    /// An intermediate authority that this authority issued, as an operator's certificate
    /// authority uses to issue server certificates.
    pub fn intermediate(&self) -> Self {
        let key = EcdsaKey::generate();
        let mut params = CertificateParams::default();
        let mut name = DistinguishedName::new();
        name.push(DnType::CommonName, "Operator Test Intermediate");
        params.distinguished_name = name;
        params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        params.key_usages = vec![KeyUsagePurpose::KeyCertSign];
        params.serial_number = Some(key.serial_number());
        let issuer = Issuer::from_params(&self.params, &self.key);
        let certificate = params
            .signed_by(&key, &issuer)
            .expect("an intermediate")
            .der()
            .clone();
        Self {
            key,
            params,
            certificate,
        }
    }

    /// Writes this authority's own certificate to the PEM file `name` in `scratch`, and returns
    /// its path.
    pub fn write_certificate(&self, scratch: &Scratch, name: &str) -> PathBuf {
        scratch.write(
            name,
            &pem::encode(&pem::Pem::new("CERTIFICATE", self.certificate.to_vec())),
        )
    }

    /// Issues a server certificate for `name`, writes it and its key to PEM files in `scratch`,
    /// and returns the `--host-certificate` value that names them.
    pub fn issue_files(&self, scratch: &Scratch, name: &str) -> String {
        let (certificate_file, key_file) = self.issue(scratch, &[name], false);
        format!(
            "{name}={},{}",
            certificate_file.display(),
            key_file.display()
        )
    }

    /// Issues a server certificate for `names`, and writes it to a PEM file in `scratch`,
    /// followed by this authority's own certificate when `with_root` is set, as a chain file
    /// holds an intermediate, and its key to another. Returns the certificate file and the key
    /// file.
    pub fn issue(&self, scratch: &Scratch, names: &[&str], with_root: bool) -> (PathBuf, PathBuf) {
        self.issue_valid_between(scratch, names, with_root, None)
    }

    /// Issues a server certificate for `names` whose validity period is expired as of now, an
    /// operator's root can still have issued it, but a client checking `now` must refuse it.
    pub fn issue_expired(&self, scratch: &Scratch, names: &[&str]) -> (PathBuf, PathBuf) {
        let now = host_now();
        self.issue_valid_between(
            scratch,
            names,
            false,
            Some((
                now - Duration::from_secs(7200),
                now - Duration::from_secs(3600),
            )),
        )
    }

    /// Issues a server certificate for `names` whose validity period doesn't start until an hour
    /// from now.
    pub fn issue_not_yet_valid(&self, scratch: &Scratch, names: &[&str]) -> (PathBuf, PathBuf) {
        let now = host_now();
        self.issue_valid_between(
            scratch,
            names,
            false,
            Some((
                now + Duration::from_secs(3600),
                now + Duration::from_secs(7200),
            )),
        )
    }

    /// Issues a server certificate for `names`, valid between `validity` when given, or for an
    /// ordinary test lifetime otherwise, and writes it to a PEM file in `scratch`, followed by
    /// this authority's own certificate when `with_root` is set, as a chain file holds an
    /// intermediate, and its key to another. Returns the certificate file and the key file.
    fn issue_valid_between(
        &self,
        scratch: &Scratch,
        names: &[&str],
        with_root: bool,
        validity: Option<(SystemTime, SystemTime)>,
    ) -> (PathBuf, PathBuf) {
        let key = EcdsaKey::generate();
        let listed: Vec<String> = names.iter().map(|&name| name.to_owned()).collect();
        let mut params = CertificateParams::new(listed).expect("valid names");
        params.is_ca = IsCa::ExplicitNoCa;
        params.key_usages = vec![KeyUsagePurpose::DigitalSignature];
        params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
        params.serial_number = Some(key.serial_number());
        if let Some((not_before, not_after)) = validity {
            params.not_before = not_before.into();
            params.not_after = not_after.into();
        }
        let issuer = Issuer::from_params(&self.params, &self.key);
        let certificate = params.signed_by(&key, &issuer).expect("a leaf");
        let mut chain = pem::encode(&pem::Pem::new("CERTIFICATE", certificate.der().to_vec()));
        if with_root {
            chain.push_str(&pem::encode(&pem::Pem::new(
                "CERTIFICATE",
                self.certificate.to_vec(),
            )));
        }
        // `*` can't be part of a file name on Windows. The serial number keeps apart the files of
        // two certificates for one name.
        let serial = params
            .serial_number
            .as_ref()
            .map(SerialNumber::to_bytes)
            .unwrap_or_default()
            .iter()
            .take(4)
            .fold(0_u32, |number, &byte| number << 8 | u32::from(byte));
        let stem = format!("{}-{serial:08x}", names[0].replace('*', "wildcard"));
        let certificate_file = scratch.write(&format!("{stem}.pem"), &chain);
        let key_file = scratch.write(
            &format!("{stem}-key.pem"),
            &pem::encode(&pem::Pem::new("PRIVATE KEY", key.pkcs8.clone())),
        );
        (certificate_file, key_file)
    }
}

/// An ECDSA P-256 key that signs certificates through ring.
struct EcdsaKey {
    pair: EcdsaKeyPair,
    pkcs8: Vec<u8>,
    random: SystemRandom,
}

impl EcdsaKey {
    #[expect(
        clippy::disallowed_methods,
        reason = "the test harness makes keys from the operating system's random source"
    )]
    fn generate() -> Self {
        let random = SystemRandom::new();
        let pkcs8 = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, &random)
            .expect("a new key")
            .as_ref()
            .to_vec();
        let pair = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, &pkcs8, &random)
            .expect("a usable key");
        Self {
            pair,
            pkcs8,
            random,
        }
    }

    /// A random, positive 16-byte certificate serial number. rcgen needs one to sign without its
    /// own random source.
    fn serial_number(&self) -> SerialNumber {
        let mut serial = [0; 16];
        self.random.fill(&mut serial).expect("random bytes");
        serial[0] = (serial[0] & 0x7f) | 0x01;
        SerialNumber::from_slice(&serial)
    }
}

impl PublicKeyData for EcdsaKey {
    fn der_bytes(&self) -> &[u8] {
        self.pair.public_key().as_ref()
    }

    fn algorithm(&self) -> &'static SignatureAlgorithm {
        &PKCS_ECDSA_P256_SHA256
    }
}

impl SigningKey for EcdsaKey {
    fn sign(&self, msg: &[u8]) -> Result<Vec<u8>, rcgen::Error> {
        let signature = self
            .pair
            .sign(&self.random, msg)
            .map_err(|ring::error::Unspecified| rcgen::Error::RingUnspecified)?;
        Ok(signature.as_ref().to_vec())
    }
}

/// A directory under the system's temporary directory, removed when dropped. It holds the
/// state directory and the operator's files.
pub struct Scratch(PathBuf);

impl Scratch {
    #[expect(
        clippy::disallowed_methods,
        reason = "the test harness owns its environment, arguments, and scratch directories"
    )]
    pub fn new(test: &str) -> Self {
        let path = env::temp_dir().join(format!("azure-double-https-{}-{test}", process::id()));
        if path.exists() {
            fs::remove_dir_all(&path).expect("a removable directory");
        }
        fs::create_dir_all(&path).expect("a new directory");
        Self(path)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    fn write(&self, name: &str, contents: &str) -> PathBuf {
        let path = self.0.join(name);
        fs::write(&path, contents).expect("a writable file");
        path
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        // A leftover directory under the temporary directory does no harm.
        drop(fs::remove_dir_all(&self.0));
    }
}
