//! `GET /example/v1.0/own-client?url=<url>` on the Resource Manager listener. It reads `url` with
//! the provider's own HTTP client, as a provider reads the signing keys of an issuer that an
//! override names, such as a test issuer outside Azure Double, which [`Origins::fetch`] doesn't
//! reach. Over HTTPS the client uses [`Origins::tls_client_config`], so it trusts what Azure
//! Double trusts, with no setting of its own. It connects only to this machine: to `localhost`, a
//! name under it, or a loopback address, which it maps to loopback addresses itself. It refuses
//! any other host without asking a resolver.
//!
//! [`Origins::fetch`]: azure_double_provider::Origins::fetch
//! [`Origins::tls_client_config`]: azure_double_provider::Origins::tls_client_config

use std::io::{ErrorKind, Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream};
use std::time::Duration;

use azure_double_provider::http::header::{CONTENT_TYPE, HeaderValue};
use azure_double_provider::http::{Method, StatusCode};
use azure_double_provider::rustls::pki_types::ServerName;
use azure_double_provider::rustls::{ClientConnection, StreamOwned};
use azure_double_provider::{Bytes, Call, Host, Response, Route};

/// The route's id.
pub(crate) const READ: &str = "own-client";

/// How long the client waits to connect, and for each read and write.
const TIMEOUT: Duration = Duration::from_secs(5);

/// The most bytes the client reads.
const LIMIT: u64 = 1024 * 1024;

pub(crate) fn route() -> Route {
    Route {
        id: READ,
        host: Host::ResourceManager,
        method: Method::GET,
        path: "/example/v1.0/own-client",
        operation: None,
    }
}

/// Answers with the status and body that `url` answered, or `502` and the problem.
pub(crate) fn read(call: &Call<'_>) -> Response {
    let (status, body) = match get(call, &crate::query_param(call, "url")) {
        Ok(answered) => answered,
        Err(problem) => (StatusCode::BAD_GATEWAY, problem.into_bytes()),
    };
    let mut response = Response::new(Bytes::from(body));
    *response.status_mut() = status;
    response.headers_mut().insert(
        CONTENT_TYPE,
        HeaderValue::from_static("text/plain; charset=utf-8"),
    );
    response
}

fn get(call: &Call<'_>, url: &str) -> Result<(StatusCode, Vec<u8>), String> {
    let failed = |problem: &dyn std::fmt::Display| format!("can't read {url}: {problem}");
    let (https, rest) = match (url.strip_prefix("https://"), url.strip_prefix("http://")) {
        (Some(rest), _) => (true, rest),
        (None, Some(rest)) => (false, rest),
        (None, None) => return Err(failed(&"it isn't an http or https URL")),
    };
    let (authority, path) = rest.find('/').map_or((rest, "/"), |at| rest.split_at(at));
    let (host, port) = authority
        .rsplit_once(':')
        .and_then(|(host, port)| Some((host, port.parse::<u16>().ok()?)))
        .unwrap_or((authority, if https { 443 } else { 80 }));
    let host = host
        .strip_prefix('[')
        .and_then(|bracketed| bracketed.strip_suffix(']'))
        .unwrap_or(host);
    // The host decides the addresses before anything else, and no resolver is asked.
    let addresses = local_addresses(host, port).ok_or_else(|| {
        failed(&"its host isn't localhost, a name under localhost, or a loopback address")
    })?;
    // The TLS client comes next, so a client that trusts nothing never connects.
    let tls = if https {
        let config = call
            .origins
            .tls_client_config()
            .map_err(|error| failed(&error))?;
        let name = ServerName::try_from(host.to_owned()).map_err(|error| failed(&error))?;
        Some(ClientConnection::new(config, name).map_err(|error| failed(&error))?)
    } else {
        None
    };
    let socket = addresses
        .iter()
        .find_map(|address| TcpStream::connect_timeout(address, TIMEOUT).ok())
        .ok_or_else(|| failed(&"nothing answers at a loopback address"))?;
    socket
        .set_read_timeout(Some(TIMEOUT))
        .and_then(|()| socket.set_write_timeout(Some(TIMEOUT)))
        .map_err(|error| failed(&error))?;
    let head = format!("GET {path} HTTP/1.1\r\nHost: {authority}\r\nConnection: close\r\n\r\n");
    let received = match tls {
        Some(connection) => exchange(StreamOwned::new(connection, socket), &head),
        None => exchange(socket, &head),
    }
    .map_err(|error| failed(&error))?;
    let end = received
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .ok_or_else(|| failed(&"the response has no header block"))?;
    let status = std::str::from_utf8(&received[..end])
        .ok()
        .and_then(|head| head.split(' ').nth(1))
        .and_then(|code| code.parse::<u16>().ok())
        .and_then(|code| StatusCode::from_u16(code).ok())
        .ok_or_else(|| failed(&"the response has no status"))?;
    Ok((status, received[end + 4..].to_vec()))
}

/// The loopback addresses for `host`: the address itself for a loopback IP address, and both
/// loopback addresses for `localhost` or a name under it, which resolve only to this machine
/// (RFC 6761, section 6.3). `None` for any other host.
fn local_addresses(host: &str, port: u16) -> Option<Vec<SocketAddr>> {
    if let Ok(address) = host.parse::<IpAddr>() {
        return address
            .is_loopback()
            .then(|| vec![SocketAddr::new(address, port)]);
    }
    let name = host.strip_suffix('.').unwrap_or(host).to_ascii_lowercase();
    (name == "localhost" || name.ends_with(".localhost")).then(|| {
        vec![
            SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port),
            SocketAddr::new(IpAddr::V6(Ipv6Addr::LOCALHOST), port),
        ]
    })
}

/// Sends `head` and reads until the server closes the connection.
fn exchange(mut stream: impl Read + Write, head: &str) -> std::io::Result<Vec<u8>> {
    stream.write_all(head.as_bytes())?;
    stream.flush()?;
    let mut received = Vec::new();
    match stream.take(LIMIT).read_to_end(&mut received) {
        // A server may close the connection without a TLS close_notify once it has answered.
        Err(error) if error.kind() == ErrorKind::UnexpectedEof && !received.is_empty() => {}
        Err(error) => return Err(error),
        Ok(_) => {}
    }
    Ok(received)
}
