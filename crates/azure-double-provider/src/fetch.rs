//! [`Origins::fetch`]: a blocking `GET` from one of Azure Double's own running listeners, over
//! HTTPS that trusts the roots the host recorded, or over plain HTTP.
//!
//! A provider that checks a token from the emulated sign-in authority reads the authority's
//! signing keys from its `jwks_uri`, an address on another of Azure Double's listeners. In HTTPS
//! mode that listener's certificate chains to the installation root, which no system trust store
//! needs to hold, so the host hands every provider the roots it serves with, and a provider needs
//! no setting or environment variable of its own to reach it.

use std::error::Error;
use std::fmt::{self, Display};
use std::io::{self, ErrorKind, Read, Write};
use std::net::{IpAddr, SocketAddr, TcpStream};
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use http::{HeaderName, HeaderValue, StatusCode};
use rustls::pki_types::{CertificateDer, ServerName};
use rustls::{ClientConfig, ClientConnection, RootCertStore, StreamOwned};

use crate::{Host, Origins, Response};

/// The largest response body [`Origins::fetch`] reads. A discovery document or a key set is a few
/// kilobytes, so a larger body is an error rather than something to hold in memory.
pub const FETCH_LIMIT: usize = 1024 * 1024;

/// How long [`Origins::fetch`] waits to connect, and for each read and write, before it gives up.
pub const FETCH_TIMEOUT: Duration = Duration::from_secs(5);

/// The most response header lines [`Origins::fetch`] reads.
const MAX_HEADERS: usize = 64;

/// How much more than [`FETCH_LIMIT`] the response head and chunk framing may take.
const HEAD_ALLOWANCE: usize = 64 * 1024;

/// Why [`Origins::fetch`] returned no response. Its message names the URL and the problem.
#[derive(Debug)]
pub struct FetchError {
    url: String,
    problem: Problem,
}

#[derive(Debug)]
enum Problem {
    /// The URL isn't an absolute `http` or `https` URL that this function can send.
    Url(&'static str),
    /// No running listener has the URL's scheme, host, and port.
    NotAzureDouble,
    /// The listener's host has no recorded address.
    NoAddress(Host),
    /// HTTPS needs a root, and the host recorded none.
    NoRoots,
    /// The TLS setup failed, such as for a recorded root that isn't a certificate.
    Tls(rustls::Error),
    /// Connecting, the handshake, or the exchange failed, or timed out.
    Io(io::Error),
    /// The response isn't HTTP/1.1 that this function can read.
    Response(&'static str),
    /// The body is larger than [`FETCH_LIMIT`].
    TooLarge,
}

impl Display for FetchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "can't fetch {}: ", self.url)?;
        match &self.problem {
            Problem::Url(problem) => f.write_str(problem),
            Problem::NotAzureDouble => f.write_str(
                "its scheme, host, and port aren't the origin of a running Azure Double listener",
            ),
            Problem::NoAddress(host) => {
                write!(f, "no address is recorded for the {} host", host.name())
            }
            Problem::NoRoots => f.write_str("Azure Double recorded no root to trust"),
            Problem::Tls(error) => write!(f, "TLS: {error}"),
            Problem::Io(error) => write!(f, "{error}"),
            Problem::Response(problem) => write!(f, "the response {problem}"),
            Problem::TooLarge => write!(f, "the body is over {FETCH_LIMIT} bytes"),
        }
    }
}

impl Error for FetchError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match &self.problem {
            Problem::Tls(error) => Some(error),
            Problem::Io(error) => Some(error),
            _ => None,
        }
    }
}

/// The parts of an absolute `http` or `https` URL that a request needs.
struct Target<'a> {
    https: bool,
    /// The host and port as written, such as `localhost:7402`, for the `Host` header.
    authority: &'a str,
    /// The host, with an IPv6 address still in brackets.
    name: &'a str,
    port: u16,
    /// The path and query, `/` when the URL has neither, or only the query when it has no path.
    path: &'a str,
}

/// Splits `url`. A URL with user information, an empty host, or an invalid port is refused.
fn split(url: &str) -> Result<Target<'_>, &'static str> {
    let (https, rest) = if let Some(rest) = strip_prefix_ignore_case(url, "https://") {
        (true, rest)
    } else if let Some(rest) = strip_prefix_ignore_case(url, "http://") {
        (false, rest)
    } else {
        return Err("it isn't an http or https URL");
    };
    let rest = rest.split_once('#').map_or(rest, |(before, _)| before);
    let end = rest.find(['/', '?']).unwrap_or(rest.len());
    let (authority, path) = rest.split_at(end);
    if authority.contains('@') {
        return Err("it has user information");
    }
    let (name, port) = match authority.rfind(':') {
        Some(colon) if !authority[colon..].contains(']') => {
            let port = authority[colon + 1..]
                .parse()
                .map_err(|_error| "its port isn't a number from 0 to 65535")?;
            (&authority[..colon], port)
        }
        _ => (authority, if https { 443 } else { 80 }),
    };
    if name.is_empty() {
        return Err("it has no host");
    }
    let path = if path.is_empty() { "/" } else { path };
    Ok(Target {
        https,
        authority,
        name,
        port,
        path,
    })
}

impl Target<'_> {
    /// The request line's target. A URL with a query but no path, such as `http://host?a=b`,
    /// gets the path `/` before its query.
    fn request_path(&self) -> String {
        if self.path.starts_with('?') {
            format!("/{}", self.path)
        } else {
            self.path.to_owned()
        }
    }

    /// Whether `origin`, as [`Origins`] records it, has this target's scheme, host, and port. An
    /// origin with a wildcard, such as `https://*.vault.localhost:7404/`, matches a host one label
    /// under it.
    fn is_at(&self, origin: &str) -> bool {
        let Ok(origin) = split(origin) else {
            return false;
        };
        if origin.https != self.https || origin.port != self.port {
            return false;
        }
        match origin.name.strip_prefix("*.") {
            Some(suffix) => self.name.split_once('.').is_some_and(|(label, rest)| {
                !label.is_empty() && rest.eq_ignore_ascii_case(suffix)
            }),
            None => origin.name.eq_ignore_ascii_case(self.name),
        }
    }
}

fn strip_prefix_ignore_case<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    text.get(..prefix.len())
        .filter(|start| start.eq_ignore_ascii_case(prefix))
        .map(|_| &text[prefix.len()..])
}

impl Origins {
    /// Sends `GET url` to the running Azure Double listener whose origin has the URL's scheme,
    /// host, and port, and returns its response with the body read in full.
    ///
    /// Over HTTPS it trusts only the roots that Azure Double recorded with [`Origins::with_roots`],
    /// which `azure-double start` sets to the installation root, so the listener's certificate
    /// needs no entry in a system trust store and the provider needs no setting of its own. Over
    /// plain HTTP it sends the request as it is. Either way it connects to the address the host
    /// recorded for the listener, so the URL's host needs no hosts file entry.
    ///
    /// It blocks the calling thread for up to [`FETCH_TIMEOUT`] for each step. The server runs
    /// [`Provider::handle`](crate::Provider::handle) off its network thread, so a provider can call
    /// this from `handle`, even for a route on its own listener.
    ///
    /// # Errors
    ///
    /// Returns an error that names the URL and the problem when the URL isn't the address of a
    /// running listener, when the connection, the handshake, or the exchange fails or times out,
    /// or when the response isn't HTTP/1.1 or has a body over [`FETCH_LIMIT`] bytes. A response
    /// with any status, such as `404`, is `Ok`.
    pub fn fetch(&self, url: &str) -> Result<Response, FetchError> {
        let failed = |problem| FetchError {
            url: url.to_owned(),
            problem,
        };
        let target = split(url).map_err(|problem| failed(Problem::Url(problem)))?;
        let host = self
            .entries
            .iter()
            .find(|(_, origin)| target.is_at(origin))
            .map(|&(host, _)| host)
            .ok_or_else(|| failed(Problem::NotAzureDouble))?;
        let address = self
            .address(host)
            .ok_or_else(|| failed(Problem::NoAddress(host)))?;
        // The TLS client comes first, so a fetch that can't trust the listener never connects.
        let tls = if target.https {
            let config = self.client_config().map_err(failed)?;
            let name = server_name(target.name).map_err(|problem| failed(Problem::Url(problem)))?;
            let connection =
                ClientConnection::new(config, name).map_err(|error| failed(Problem::Tls(error)))?;
            Some(connection)
        } else {
            None
        };
        let socket = connect(SocketAddr::new(address, target.port))
            .map_err(|error| failed(Problem::Io(error)))?;
        let head = format!(
            "GET {} HTTP/1.1\r\nHost: {}\r\nAccept: application/json\r\nConnection: close\r\n\r\n",
            target.request_path(),
            target.authority,
        );
        let received = match tls {
            Some(connection) => exchange(StreamOwned::new(connection, socket), &head),
            None => exchange(socket, &head),
        };
        parse(&received.map_err(failed)?).map_err(failed)
    }

    /// A TLS client configuration that trusts only the recorded roots.
    fn client_config(&self) -> Result<Arc<ClientConfig>, Problem> {
        if self.roots.is_empty() {
            return Err(Problem::NoRoots);
        }
        let mut store = RootCertStore::empty();
        for root in &self.roots {
            store
                .add(CertificateDer::from(root.clone()))
                .map_err(Problem::Tls)?;
        }
        let config = ClientConfig::builder_with_provider(Arc::new(ring_provider()))
            .with_safe_default_protocol_versions()
            .map_err(Problem::Tls)?
            .with_root_certificates(store)
            .with_no_client_auth();
        Ok(Arc::new(config))
    }
}

fn ring_provider() -> rustls::crypto::CryptoProvider {
    #[expect(
        deprecated,
        reason = "rustls 0.23.48 deprecates the ring provider, which Azure Double's listeners use"
    )]
    rustls::crypto::ring::default_provider()
}

/// The server name to check the certificate against: the URL's host, or its IP address.
fn server_name(name: &str) -> Result<ServerName<'static>, &'static str> {
    let bare = name
        .strip_prefix('[')
        .and_then(|inner| inner.strip_suffix(']'))
        .unwrap_or(name);
    if let Ok(address) = bare.parse::<IpAddr>() {
        return Ok(ServerName::IpAddress(address.into()));
    }
    ServerName::try_from(bare.to_owned()).map_err(|_error| "its host isn't a valid DNS name")
}

fn connect(address: SocketAddr) -> io::Result<TcpStream> {
    let socket = TcpStream::connect_timeout(&address, FETCH_TIMEOUT)?;
    socket.set_read_timeout(Some(FETCH_TIMEOUT))?;
    socket.set_write_timeout(Some(FETCH_TIMEOUT))?;
    Ok(socket)
}

/// Sends `head` and reads until the server closes the connection, up to the limit.
fn exchange(mut stream: impl Read + Write, head: &str) -> Result<Vec<u8>, Problem> {
    stream.write_all(head.as_bytes()).map_err(Problem::Io)?;
    stream.flush().map_err(Problem::Io)?;
    let limit = FETCH_LIMIT + HEAD_ALLOWANCE;
    let mut received = Vec::new();
    let read = stream
        .take(u64::try_from(limit + 1).unwrap_or(u64::MAX))
        .read_to_end(&mut received);
    match read {
        // A server may close the connection without a TLS close_notify once it has answered.
        Err(error) if error.kind() == ErrorKind::UnexpectedEof && !received.is_empty() => {}
        Err(error) => return Err(Problem::Io(error)),
        Ok(_) => {}
    }
    if received.len() > limit {
        return Err(Problem::TooLarge);
    }
    Ok(received)
}

/// Reads an HTTP/1.1 response: its head, then a body framed by `Content-Length`, by chunks, or
/// by the end of the connection.
fn parse(received: &[u8]) -> Result<Response, Problem> {
    let mut headers = [httparse::EMPTY_HEADER; MAX_HEADERS];
    let mut parsed = httparse::Response::new(&mut headers);
    let end = match parsed.parse(received) {
        Ok(httparse::Status::Complete(end)) => end,
        Ok(httparse::Status::Partial) => {
            return Err(Problem::Response("ended before its head did"));
        }
        Err(_) => return Err(Problem::Response("isn't HTTP/1.1")),
    };
    let status = parsed
        .code
        .and_then(|code| StatusCode::from_u16(code).ok())
        .ok_or(Problem::Response("has no valid status"))?;
    let mut response = Response::new(Bytes::new());
    *response.status_mut() = status;
    let mut length = None;
    let mut chunked = false;
    for header in parsed.headers.iter() {
        let (Ok(name), Ok(value)) = (
            HeaderName::from_bytes(header.name.as_bytes()),
            HeaderValue::from_bytes(header.value),
        ) else {
            return Err(Problem::Response("has an invalid header"));
        };
        if name == http::header::CONTENT_LENGTH {
            length = Some(
                std::str::from_utf8(header.value)
                    .ok()
                    .and_then(|value| value.trim().parse::<usize>().ok())
                    .ok_or(Problem::Response("has an invalid Content-Length"))?,
            );
        }
        if name == http::header::TRANSFER_ENCODING {
            chunked = header.value.eq_ignore_ascii_case(b"chunked");
        }
        response.headers_mut().append(name, value);
    }
    let rest = &received[end..];
    let body = if chunked {
        dechunk(rest)?
    } else if let Some(length) = length {
        rest.get(..length)
            .ok_or(Problem::Response("ended before its body did"))?
            .to_vec()
    } else {
        rest.to_vec()
    };
    if body.len() > FETCH_LIMIT {
        return Err(Problem::TooLarge);
    }
    *response.body_mut() = Bytes::from(body);
    Ok(response)
}

/// Joins a chunked body's chunks, up to the last, empty one.
fn dechunk(mut rest: &[u8]) -> Result<Vec<u8>, Problem> {
    let mut body = Vec::new();
    loop {
        let line_end = rest
            .windows(2)
            .position(|pair| pair == b"\r\n")
            .ok_or(Problem::Response("ended inside a chunk size"))?;
        let size = std::str::from_utf8(&rest[..line_end])
            .ok()
            .map(|line| line.split(';').next().unwrap_or_default().trim())
            .and_then(|size| usize::from_str_radix(size, 16).ok())
            .ok_or(Problem::Response("has an invalid chunk size"))?;
        rest = &rest[line_end + 2..];
        if size == 0 {
            return Ok(body);
        }
        if body.len() + size > FETCH_LIMIT {
            return Err(Problem::TooLarge);
        }
        let chunk = rest
            .get(..size)
            .ok_or(Problem::Response("ended inside a chunk"))?;
        body.extend_from_slice(chunk);
        rest = rest
            .get(size..)
            .and_then(|after| after.strip_prefix(b"\r\n"))
            .ok_or(Problem::Response("has a chunk without its line end"))?;
    }
}

#[cfg(test)]
mod tests {
    use std::net::Ipv4Addr;

    use super::{FETCH_LIMIT, Problem, dechunk, parse, split};
    use crate::{Host, Origins};

    fn origins() -> Origins {
        Origins::new(vec![
            (Host::Authority, "https://localhost:7402/".to_owned()),
            (Host::KeyVault, "https://*.vault.localhost:7404/".to_owned()),
            (Host::Graph, "http://127.0.0.1:7403/".to_owned()),
        ])
    }

    #[test]
    fn a_url_splits_into_what_the_request_needs() {
        let target = split("https://LocalHost:7402/contoso/v2.0?x=1#top").expect("a URL");
        assert!(target.https);
        assert_eq!(target.authority, "LocalHost:7402");
        assert_eq!(target.port, 7402);
        assert_eq!(target.request_path(), "/contoso/v2.0?x=1");
        let target = split("http://[::1]?a=b").expect("a URL");
        assert_eq!((target.name, target.port), ("[::1]", 80));
        assert_eq!(target.request_path(), "/?a=b");
        assert_eq!(
            split("https://graph.microsoft.com").map(|t| t.port),
            Ok(443)
        );
        for url in [
            "ftp://localhost/",
            "https://user@localhost:7402/",
            "https://:7402/",
            "https://localhost:99999/",
        ] {
            assert!(split(url).is_err(), "{url}");
        }
    }

    #[test]
    fn only_an_origin_with_the_same_scheme_host_and_port_is_fetched() {
        let target = |url| split(url).expect("a URL");
        let origins = origins();
        let at = |url| {
            origins
                .entries
                .iter()
                .find(|(_, origin)| target(url).is_at(origin))
                .map(|&(host, _)| host)
        };
        assert_eq!(
            at("https://localhost:7402/common/discovery/keys"),
            Some(Host::Authority)
        );
        assert_eq!(
            at("https://contoso.vault.localhost:7404/keys"),
            Some(Host::KeyVault)
        );
        assert_eq!(at("http://127.0.0.1:7403/v1.0/me"), Some(Host::Graph));
        // Another scheme, port, or host, or a name more than one label under a wildcard.
        assert_eq!(at("http://localhost:7402/"), None);
        assert_eq!(at("https://localhost:7403/"), None);
        assert_eq!(at("https://login.microsoftonline.com:7402/"), None);
        assert_eq!(at("https://a.b.vault.localhost:7404/"), None);
        assert_eq!(at("https://vault.localhost:7404/"), None);
    }

    #[test]
    fn a_url_that_isnt_a_running_listener_is_refused_without_a_connection() {
        let origins = origins().with_addresses(vec![(Host::Authority, Ipv4Addr::LOCALHOST.into())]);
        let error = origins
            .fetch("https://example.com/keys")
            .expect_err("no listener is at example.com");
        assert!(matches!(error.problem, Problem::NotAzureDouble), "{error}");
        assert_eq!(
            error.to_string(),
            "can't fetch https://example.com/keys: its scheme, host, and port aren't the origin \
             of a running Azure Double listener"
        );
        let error = origins
            .fetch("https://localhost:7402/keys")
            .expect_err("HTTPS needs a root");
        assert!(matches!(error.problem, Problem::NoRoots), "{error}");
        let error = origins
            .fetch("http://127.0.0.1:7403/keys")
            .expect_err("Graph has no address");
        assert!(
            matches!(error.problem, Problem::NoAddress(Host::Graph)),
            "{error}"
        );
    }

    #[test]
    fn a_response_is_read_by_length_by_chunks_or_to_the_end() {
        let response = parse(b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 2\r\n\r\n{}extra")
            .expect("a response");
        assert_eq!(response.status(), 200);
        assert_eq!(response.headers()["content-type"], "application/json");
        assert_eq!(response.body().as_ref(), b"{}");
        let response = parse(b"HTTP/1.1 404 Not Found\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n2;x=y\r\nde\r\n0\r\n\r\n")
            .expect("a response");
        assert_eq!(response.status(), 404);
        assert_eq!(response.body().as_ref(), b"abcde");
        let response = parse(b"HTTP/1.1 200 OK\r\n\r\nto the end").expect("a response");
        assert_eq!(response.body().as_ref(), b"to the end");
        parse(b"HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\nshort").unwrap_err();
        parse(b"not http\r\n\r\n").unwrap_err();
        let oversized = format!("{:x}\r\n", FETCH_LIMIT + 1);
        assert!(matches!(
            dechunk(oversized.as_bytes()),
            Err(Problem::TooLarge)
        ));
    }
}
