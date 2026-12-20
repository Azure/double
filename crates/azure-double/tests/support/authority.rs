//! The HTTP client, host process and certificate key that the authority tests share.

use std::{
    fmt::Write as _,
    io::{BufRead as _, BufReader, Read as _, Write as _},
    net::TcpStream,
    process::{Child, Stdio},
    sync::mpsc,
    thread,
    time::Duration,
};

use aws_lc_rs::encoding::{AsDer, Pkcs8V1Der};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use ring::{
    digest,
    rand::{SecureRandom as _, SystemRandom},
    signature,
};
use serde_json::{Value, json};

use super::unseeded;

/// How long the tests wait for the host to start or answer.
pub const LIMIT: Duration = Duration::from_secs(60);

/// A running `azure-double start` with every listener on a free port.
pub struct Host {
    child: Child,
    /// The management and portal origin.
    pub portal: String,
    /// The authority origin.
    pub authority: String,
}

impl Drop for Host {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Host {
    /// Starts the host and waits for its readiness line.
    pub fn start() -> Self {
        let mut child = unseeded::command(env!("CARGO_BIN_EXE_azure-double"))
            .args([
                "start",
                "--portal-port",
                "0",
                "--resource-manager-port",
                "0",
                "--authority-port",
                "0",
                "--graph-port",
                "0",
                "--key-vault-port",
                "0",
                "--output",
                "json",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("host starts");
        let stdout = child.stdout.take().expect("stdout");
        let (sender, receiver) = mpsc::channel();
        thread::spawn(move || {
            let mut line = String::new();
            let result = BufReader::new(stdout).read_line(&mut line).map(|_| line);
            let _ = sender.send(result);
        });
        let line = match receiver.recv_timeout(LIMIT) {
            Ok(Ok(line)) if !line.is_empty() => line,
            other => {
                let _ = child.kill();
                let _ = child.wait();
                panic!("host readiness failed: {other:?}");
            }
        };
        let ready: Value = serde_json::from_str(&line).expect("startup JSON");
        Self {
            child,
            portal: ready["endpoints"]["portal"]
                .as_str()
                .expect("portal")
                .to_owned(),
            authority: ready["endpoints"]["authority"]
                .as_str()
                .expect("authority")
                .to_owned(),
        }
    }

    /// Imports a tenant document through the management API.
    pub fn import(&self, document: &Value) {
        let body = json!({"document":document}).to_string();
        let imported = send(&self.portal, "POST", "/api/management/tenants", &body, &[]);
        assert_eq!(imported.status, 200, "{}", imported.body);
    }
}

/// A synthetic RSA key and the self-signed certificate that carries it.
pub struct CertificateKey {
    pair: signature::RsaKeyPair,
    /// The DER certificate.
    pub certificate: Vec<u8>,
}

impl CertificateKey {
    #[expect(
        clippy::disallowed_methods,
        reason = "the test harness makes keys from the operating system's random source"
    )]
    pub fn generate() -> Self {
        let private =
            aws_lc_rs::rsa::KeyPair::generate(aws_lc_rs::rsa::KeySize::Rsa2048).expect("RSA key");
        let pkcs8 = AsDer::<Pkcs8V1Der<'_>>::as_der(&private).expect("PKCS #8");
        let pair = signature::RsaKeyPair::from_pkcs8(pkcs8.as_ref()).expect("key pair");
        // RFC 5280 section 4.1, with sha256WithRSAEncryption and rsaEncryption from RFC 4055.
        let sha256_rsa = der(
            0x30,
            &[
                der(
                    0x06,
                    &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x0b],
                ),
                der(0x05, &[]),
            ]
            .concat(),
        );
        let name = der(
            0x30,
            &der(
                0x31,
                &der(
                    0x30,
                    &[
                        der(0x06, &[0x55, 0x04, 0x03]),
                        der(0x0c, b"synthetic-client"),
                    ]
                    .concat(),
                ),
            ),
        );
        let validity = der(
            0x30,
            &[der(0x17, b"200101000000Z"), der(0x17, b"491231000000Z")].concat(),
        );
        let public = der(
            0x30,
            &[
                der(
                    0x30,
                    &[
                        der(
                            0x06,
                            &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x01],
                        ),
                        der(0x05, &[]),
                    ]
                    .concat(),
                ),
                der(0x03, &[&[0][..], pair.public().as_ref()].concat()),
            ]
            .concat(),
        );
        let tbs = der(
            0x30,
            &[
                der(0xa0, &der(0x02, &[2])),
                der(0x02, &[1]),
                sha256_rsa.clone(),
                name.clone(),
                validity,
                name,
                public,
            ]
            .concat(),
        );
        let mut signed = vec![0; pair.public().modulus_len()];
        pair.sign(
            &signature::RSA_PKCS1_SHA256,
            &SystemRandom::new(),
            &tbs,
            &mut signed,
        )
        .expect("certificate signature");
        let certificate = der(
            0x30,
            &[tbs, sha256_rsa, der(0x03, &[&[0][..], &signed].concat())].concat(),
        );
        Self { pair, certificate }
    }

    /// A PS256 client assertion with the `x5t#S256` header that MSAL.NET sends to Microsoft Entra
    /// authorities, from `client` for the token endpoint `audience`.
    pub fn assertion(&self, client: &str, audience: &str) -> String {
        let now = azure_double_ambient::SystemClock::new()
            .now()
            .system
            .duration_since(std::time::UNIX_EPOCH)
            .expect("epoch")
            .as_secs();
        self.signed(
            &json!({"alg":"PS256","typ":"JWT","x5t#S256":self.thumbprint()}),
            &json!({"aud":audience,"iss":client,"sub":client,"jti":random(),
                "nbf":now - 5,"exp":now + 300}),
        )
    }

    /// The certificate's base64url SHA-256 thumbprint, for the `x5t#S256` header.
    pub fn thumbprint(&self) -> String {
        URL_SAFE_NO_PAD.encode(digest::digest(&digest::SHA256, &self.certificate))
    }

    /// A JWT with `header` and `claims`, signed with this key and SHA-256: PKCS #1 v1.5 padding when
    /// the header's `alg` is RS256, and PSS padding otherwise.
    #[expect(
        clippy::disallowed_methods,
        reason = "the test harness makes keys from the operating system's random source"
    )]
    pub fn signed(&self, header: &Value, claims: &Value) -> String {
        let input = format!(
            "{}.{}",
            URL_SAFE_NO_PAD.encode(header.to_string()),
            URL_SAFE_NO_PAD.encode(claims.to_string())
        );
        let padding: &'static dyn signature::RsaEncoding = if header["alg"] == "RS256" {
            &signature::RSA_PKCS1_SHA256
        } else {
            &signature::RSA_PSS_SHA256
        };
        let mut signed = vec![0; self.pair.public().modulus_len()];
        self.pair
            .sign(padding, &SystemRandom::new(), input.as_bytes(), &mut signed)
            .expect("assertion signature");
        format!("{input}.{}", URL_SAFE_NO_PAD.encode(signed))
    }
}

/// A DER tag, length and content.
fn der(tag: u8, content: &[u8]) -> Vec<u8> {
    let mut encoded = vec![tag];
    let length = content.len().to_be_bytes();
    let significant: Vec<u8> = length.into_iter().skip_while(|byte| *byte == 0).collect();
    match significant.as_slice() {
        [] => encoded.push(0),
        [short] if *short < 0x80 => encoded.push(*short),
        long => {
            encoded.push(0x80 | u8::try_from(long.len()).expect("length octets"));
            encoded.extend_from_slice(long);
        }
    }
    encoded.extend_from_slice(content);
    encoded
}

/// Checks the token's RS256 signature with the key whose `kid` it names, then returns the claims
/// and that key.
pub fn keyed(token: &str, keys: &Value) -> (Value, Value) {
    let parts: Vec<_> = token.split('.').collect();
    assert_eq!(parts.len(), 3);
    let header: Value = serde_json::from_slice(&decode(parts[0])).expect("JWS header");
    assert_eq!(header["alg"], "RS256");
    let key = keys["keys"]
        .as_array()
        .expect("keys")
        .iter()
        .find(|key| key["kid"] == header["kid"])
        .expect("served signing key");
    signature::RsaPublicKeyComponents {
        n: decode(key["n"].as_str().expect("modulus")),
        e: decode(key["e"].as_str().expect("exponent")),
    }
    .verify(
        &signature::RSA_PKCS1_2048_8192_SHA256,
        format!("{}.{}", parts[0], parts[1]).as_bytes(),
        &decode(parts[2]),
    )
    .expect("signature verifies with discovered key");
    let claims = serde_json::from_slice(&decode(parts[1])).expect("claims");
    (claims, key.clone())
}

pub fn no_tokens(body: &Value) {
    for field in ["access_token", "id_token", "refresh_token"] {
        assert_eq!(body.get(field), None);
    }
}

#[expect(
    clippy::disallowed_methods,
    reason = "the test harness makes keys from the operating system's random source"
)]
pub fn random() -> String {
    let mut bytes = [0; 32];
    SystemRandom::new()
        .fill(&mut bytes)
        .expect("test random bytes");
    URL_SAFE_NO_PAD.encode(bytes)
}

pub fn decode(value: &str) -> Vec<u8> {
    URL_SAFE_NO_PAD.decode(value).expect("base64url")
}

pub fn encode(value: &str) -> String {
    value
        .bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                char::from(byte).to_string()
            }
            byte => format!("%{byte:02X}"),
        })
        .collect()
}

pub fn form(fields: &[(&str, &str)]) -> String {
    fields
        .iter()
        .map(|(key, value)| format!("{key}={}", encode(value)))
        .collect::<Vec<_>>()
        .join("&")
}

pub fn parameter(uri: &str, name: &str) -> String {
    let encoded = uri
        .split_once('?')
        .expect("query")
        .1
        .split('&')
        .find_map(|part| part.strip_prefix(&format!("{name}=")))
        .expect("parameter");
    let mut output = Vec::new();
    let mut bytes = encoded.as_bytes().iter().copied();
    while let Some(byte) = bytes.next() {
        if byte == b'%' {
            let hex = [bytes.next().expect("hex"), bytes.next().expect("hex")];
            output.push(
                u8::from_str_radix(std::str::from_utf8(&hex).expect("hex"), 16).expect("hex"),
            );
        } else {
            output.push(byte);
        }
    }
    String::from_utf8(output).expect("query text")
}

/// A response's status, headers and body.
pub struct Answer {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

impl Answer {
    pub fn json(&self) -> Value {
        serde_json::from_str(&self.body).expect("JSON response")
    }
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }
}

pub fn send(
    origin: &str,
    method: &str,
    path: &str,
    body: &str,
    headers: &[(&str, &str)],
) -> Answer {
    let address = origin
        .strip_prefix("http://")
        .expect("HTTP base")
        .trim_end_matches('/');
    send_as(address, address, method, path, body, headers)
}

/// Sends a request to the listener at `address` that names `host` in its `Host` header.
pub fn send_as(
    address: &str,
    host: &str,
    method: &str,
    path: &str,
    body: &str,
    headers: &[(&str, &str)],
) -> Answer {
    let mut stream = TcpStream::connect(address).expect("host accepts");
    stream.set_read_timeout(Some(LIMIT)).expect("read timeout");
    stream
        .set_write_timeout(Some(LIMIT))
        .expect("write timeout");
    let mut request = format!(
        "{method} {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\nContent-Length: {}\r\nContent-Type: application/x-www-form-urlencoded\r\n",
        body.len()
    );
    if path.starts_with("/api/management/") {
        request = request.replace("application/x-www-form-urlencoded", "application/json");
    }
    for (key, value) in headers {
        write!(request, "{key}: {value}\r\n").expect("request header formats");
    }
    request.push_str("\r\n");
    request.push_str(body);
    stream.write_all(request.as_bytes()).expect("request sent");
    let mut response = String::new();
    stream.read_to_string(&mut response).expect("host responds");
    let (head, body) = response.split_once("\r\n\r\n").expect("HTTP response");
    let status = head
        .split_whitespace()
        .nth(1)
        .expect("status")
        .parse()
        .expect("number");
    let headers = head
        .lines()
        .skip(1)
        .filter_map(|line| line.split_once(": "))
        .map(|(key, value)| (key.to_owned(), value.to_owned()))
        .collect();
    Answer {
        status,
        headers,
        body: body.to_owned(),
    }
}
