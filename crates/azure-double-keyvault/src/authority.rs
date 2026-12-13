//! Fetches signing metadata only from explicitly configured loopback endpoints.

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::Arc;
use std::time::Duration;

use azure_double_provider::http::Uri;
use rustls::pki_types::CertificateDer;
use rustls::pki_types::pem::PemObject as _;
use rustls::{ClientConfig, ClientConnection, RootCertStore, StreamOwned};
use serde_json::Value;

pub(crate) fn local_uri(url: &str) -> Option<Uri> {
    let uri: Uri = url.parse().ok()?;
    if !matches!(uri.scheme_str(), Some("http" | "https"))
        || !matches!(uri.host(), Some("localhost" | "127.0.0.1" | "[::1]"))
        || uri.authority()?.as_str().contains('@')
    {
        return None;
    }
    Some(uri)
}

pub(crate) fn fetch(url: &str, certificate: Option<&str>) -> Result<Value, String> {
    let uri = local_uri(url).ok_or("Authority metadata must use a loopback origin.")?;
    let host = uri.host().ok_or("Missing authority host.")?;
    let port = uri
        .port_u16()
        .unwrap_or(if uri.scheme_str() == Some("https") {
            443
        } else {
            80
        });
    let address = (host.trim_matches(['[', ']']), port)
        .to_socket_addrs()
        .map_err(|error| error.to_string())?
        .find(std::net::SocketAddr::is_ipv4)
        .ok_or("No local authority address.")?;
    let stream = TcpStream::connect_timeout(&address, Duration::from_secs(5))
        .map_err(|error| error.to_string())?;
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .map_err(|error| error.to_string())?;
    stream
        .set_write_timeout(Some(Duration::from_secs(5)))
        .map_err(|error| error.to_string())?;
    if uri.scheme_str() == Some("https") {
        let mut roots = RootCertStore::empty();
        let certificate = certificate.ok_or("HTTPS authority requires authorityCertificate.")?;
        for certificate in CertificateDer::pem_slice_iter(certificate.as_bytes()) {
            roots
                .add(certificate.map_err(|error| error.to_string())?)
                .map_err(|error| error.to_string())?;
        }
        #[expect(
            deprecated,
            reason = "The ring provider is sufficient for loopback TLS in the emulator."
        )]
        let provider = rustls::crypto::ring::default_provider();
        let config = ClientConfig::builder_with_provider(Arc::new(provider))
            .with_safe_default_protocol_versions()
            .map_err(|error| error.to_string())?
            .with_root_certificates(roots)
            .with_no_client_auth();
        let name = host
            .to_owned()
            .try_into()
            .map_err(|_error| "Invalid TLS name.")?;
        let connection =
            ClientConnection::new(Arc::new(config), name).map_err(|error| error.to_string())?;
        exchange(StreamOwned::new(connection, stream), &uri)
    } else {
        exchange(stream, &uri)
    }
}

fn exchange(mut stream: impl Read + Write, uri: &Uri) -> Result<Value, String> {
    write!(
        stream,
        "GET {} HTTP/1.1\r\nHost: {}\r\nAccept: application/json\r\nConnection: close\r\n\r\n",
        uri.path_and_query().map_or("/", |path| path.as_str()),
        uri.authority().ok_or("Missing authority.")?
    )
    .map_err(|error| error.to_string())?;
    stream.flush().map_err(|error| error.to_string())?;
    let mut answer = Vec::new();
    stream
        .take(1_048_577)
        .read_to_end(&mut answer)
        .map_err(|error| error.to_string())?;
    if answer.len() > 1_048_576 {
        return Err("Authority response exceeds 1 MiB.".to_owned());
    }
    let end = answer
        .windows(4)
        .position(|bytes| bytes == b"\r\n\r\n")
        .ok_or("Invalid authority HTTP response.")?;
    let head = std::str::from_utf8(&answer[..end]).map_err(|error| error.to_string())?;
    if head
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        != Some("200")
    {
        return Err("Authority metadata request did not return 200.".to_owned());
    }
    let mut body = answer[end + 4..].to_vec();
    if head.lines().any(|line| {
        line.split_once(':').is_some_and(|(name, value)| {
            name.eq_ignore_ascii_case("transfer-encoding")
                && value.trim().eq_ignore_ascii_case("chunked")
        })
    }) {
        body = dechunk(&body).ok_or("Invalid authority chunk framing.")?;
    }
    serde_json::from_slice(&body).map_err(|error| error.to_string())
}

fn dechunk(mut bytes: &[u8]) -> Option<Vec<u8>> {
    let mut result = Vec::new();
    loop {
        let end = bytes.windows(2).position(|bytes| bytes == b"\r\n")?;
        let size = std::str::from_utf8(&bytes[..end]).ok()?.split(';').next()?;
        let size = usize::from_str_radix(size, 16).ok()?;
        bytes = bytes.get(end + 2..)?;
        if size == 0 {
            return Some(result);
        }
        result.extend_from_slice(bytes.get(..size)?);
        if bytes.get(size..size + 2)? != b"\r\n" {
            return None;
        }
        bytes = bytes.get(size + 2..)?;
    }
}
