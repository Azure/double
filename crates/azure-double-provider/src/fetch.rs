//! [`Origins::fetch`]: a blocking `GET` from one of Azure Double's own running listeners, over
//! HTTPS that trusts what Azure Double trusts, or over plain HTTP. [`Origins::fetch_metadata`]:
//! the same request for a sign-in authority's JSON metadata, from a listener or from a local
//! issuer outside Azure Double, with the same trust.
//!
//! A provider that checks a token from the emulated sign-in authority reads the authority's
//! signing keys from its `jwks_uri`, an address on another of Azure Double's listeners. In HTTPS
//! mode that listener's certificate chains to the installation root, which no system trust store
//! needs to hold, so the host hands every provider the roots it serves with, and a provider needs
//! no setting or environment variable of its own to reach it.

use std::error::Error;
use std::fmt::{self, Display};
use std::io::{self, BufRead, BufReader, ErrorKind, Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream};
use std::sync::Arc;
use std::time::Duration;

use azure_double_tls::host_matches;
use bytes::Bytes;
use http::{HeaderName, HeaderValue, StatusCode};
use rustls::pki_types::ServerName;
use rustls::{ClientConfig, ClientConnection, StreamOwned};

use crate::{Host, Origins, Response, TrustError};

/// The largest response body [`Origins::fetch`] reads. A discovery document or a key set is a few
/// kilobytes, so a larger body is an error rather than something to hold in memory.
pub const FETCH_LIMIT: usize = 1024 * 1024;

/// How long [`Origins::fetch`] waits to connect, and for each read and write, before it gives up.
pub const FETCH_TIMEOUT: Duration = Duration::from_secs(5);

/// The most bytes the response's status line and headers may take.
const HEAD_LIMIT: usize = 64 * 1024;

/// The most bytes one chunk-size line of a chunked body may take, with its line end.
const CHUNK_LINE_LIMIT: u64 = 4 * 1024;

/// The most bytes a chunked body's framing may take in total: its chunk-size lines with their
/// line ends, and the line end after each chunk. This is 64 KiB plus eight times
/// [`FETCH_LIMIT`]: sixteen-byte chunks of a body at the limit take well under it, and one-byte
/// chunks with long extensions don't.
const FRAMING_LIMIT: u64 = 64 * 1024 + 8 * 1024 * 1024;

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
    /// HTTPS needs something to trust, and the host recorded nothing, or a recorded root can't
    /// be used.
    Trust(TrustError),
    /// The TLS connection couldn't be set up.
    Tls(rustls::Error),
    /// Connecting, the handshake, or the exchange failed, or timed out.
    Io(io::Error),
    /// The response isn't HTTP/1.1 that this function can read.
    Response(&'static str),
    /// The body is larger than [`FETCH_LIMIT`].
    TooLarge,
    /// [`Origins::fetch_metadata`] got a status other than `200 OK`.
    Status(StatusCode),
    /// [`Origins::fetch_metadata`] got a body that isn't JSON.
    Json(serde_json::Error),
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
            Problem::Trust(error) => write!(f, "{error}"),
            Problem::Tls(error) => write!(f, "TLS: {error}"),
            Problem::Io(error) => write!(f, "{error}"),
            Problem::Response(problem) => write!(f, "the response {problem}"),
            Problem::TooLarge => write!(f, "the body is over {FETCH_LIMIT} bytes"),
            Problem::Status(status) => write!(f, "the response status is {status}, not 200 OK"),
            Problem::Json(error) => write!(f, "the body isn't JSON: {error}"),
        }
    }
}

impl Error for FetchError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match &self.problem {
            Problem::Trust(error) => Some(error),
            Problem::Tls(error) => Some(error),
            Problem::Io(error) => Some(error),
            Problem::Json(error) => Some(error),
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
            let digits = &authority[colon + 1..];
            let port = digits
                .bytes()
                .all(|byte| byte.is_ascii_digit())
                .then(|| digits.parse().ok())
                .flatten()
                .ok_or("its port isn't a number from 0 to 65535")?;
            (&authority[..colon], port)
        }
        _ => (authority, if https { 443 } else { 80 }),
    };
    if name.is_empty() {
        return Err("it has no host");
    }
    // The authority and the path go into the request head as they are, so each must be one that
    // a request line and a `Host` header can carry, with no space or control character.
    if authority.parse::<http::uri::Authority>().is_err() {
        return Err("its host and port can't be sent in a request");
    }
    let path = if path.is_empty() { "/" } else { path };
    if path.parse::<http::uri::PathAndQuery>().is_err() {
        return Err("its path or query can't be sent in a request");
    }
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
    /// origin with a wildcard, such as `https://*.vault.azure-double.localhost:7404/`, matches a host one label
    /// under it.
    fn is_at(&self, origin: &str) -> bool {
        let Ok(origin) = split(origin) else {
            return false;
        };
        if origin.https != self.https || origin.port != self.port {
            return false;
        }
        host_matches(origin.name, self.name)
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
    /// Over HTTPS it trusts what the listener presents for the URL's host. For a name an operator
    /// gave a certificate with `--host-certificate`, it trusts exactly that certificate and no
    /// root; when the operator gave one for the exact name and one for a wildcard that covers it,
    /// it expects the exact name's, as the listener does. For any other name it trusts the roots
    /// Azure Double recorded, which `azure-double start` sets to the installation root and each
    /// root an operator names with `--trust-root`, and no operator's certificate. So the
    /// listener's certificate needs no entry in a system trust store and the provider needs no
    /// setting of its own. Over plain HTTP it sends the request as it is. Either way it connects
    /// to the address the host recorded for the listener, so the URL's host needs no hosts file
    /// entry.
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
            .listener(&target)
            .ok_or_else(|| failed(Problem::NotAzureDouble))?;
        let address = self
            .address(host)
            .ok_or_else(|| failed(Problem::NoAddress(host)))?;
        let tls = if target.https {
            Some(
                self.fetch_config(target.name)
                    .map_err(|error| failed(Problem::Trust(error)))?,
            )
        } else {
            None
        };
        send(&target, address, tls).map_err(failed)
    }

    /// Reads the JSON document at `url`, such as a sign-in authority's discovery document or its
    /// key set, for a provider that checks a token. It is the one way a provider reads authority
    /// metadata, so every provider reaches an authority with the same trust.
    ///
    /// When the URL is a running Azure Double listener's, it sends the request as
    /// [`Origins::fetch`] does. Otherwise the URL names an issuer outside Azure Double that runs
    /// on this machine: it connects to IPv4 loopback at the URL's port, and keeps the URL's host
    /// for the `Host` header and the TLS server name, so a name with no hosts file entry and a
    /// name such as `login.microsoftonline.com` reach the local issuer and nothing else. Over
    /// HTTPS it trusts what [`Origins::tls_client_config`] trusts, which `azure-double start`
    /// sets to the installation root, each `--host-certificate`, and each `--trust-root`, and
    /// nothing else. A provider has no trust setting of its own.
    ///
    /// # Errors
    ///
    /// Returns an error that names the URL and the problem when [`Origins::fetch`] would, when
    /// HTTPS has nothing to trust, as in plain-HTTP mode, before it connects, when the status
    /// isn't `200 OK`, or when the body isn't JSON.
    pub fn fetch_metadata(&self, url: &str) -> Result<serde_json::Value, FetchError> {
        let failed = |problem| FetchError {
            url: url.to_owned(),
            problem,
        };
        let response = if split(url)
            .ok()
            .and_then(|target| self.listener(&target))
            .is_some()
        {
            self.fetch(url)?
        } else {
            let target = split(url).map_err(|problem| failed(Problem::Url(problem)))?;
            let tls = if target.https {
                Some(
                    self.tls_client_config()
                        .map_err(|error| failed(Problem::Trust(error)))?,
                )
            } else {
                None
            };
            send(&target, Ipv4Addr::LOCALHOST.into(), tls).map_err(failed)?
        };
        if response.status() != StatusCode::OK {
            return Err(failed(Problem::Status(response.status())));
        }
        serde_json::from_slice(response.body()).map_err(|error| failed(Problem::Json(error)))
    }

    /// The running host whose listener has `target`'s scheme, host, and port.
    fn listener(&self, target: &Target<'_>) -> Option<Host> {
        self.entries
            .iter()
            .chain(&self.aliases)
            .find(|(_, origin)| target.is_at(origin))
            .map(|&(host, _)| host)
    }
}

/// Sends `GET` for `target` to `address`, over TLS with `tls` when the target is HTTPS, and
/// reads the response. The TLS client is set up before the connection opens, so a fetch that
/// can't trust the server never connects.
fn send(
    target: &Target<'_>,
    address: IpAddr,
    tls: Option<Arc<ClientConfig>>,
) -> Result<Response, Problem> {
    let tls = match tls {
        Some(config) => {
            let name = server_name(target.name).map_err(Problem::Url)?;
            Some(ClientConnection::new(config, name).map_err(Problem::Tls)?)
        }
        None => None,
    };
    let socket = connect(SocketAddr::new(address, target.port)).map_err(Problem::Io)?;
    let head = format!(
        "GET {} HTTP/1.1\r\nHost: {}\r\nAccept: application/json\r\nConnection: close\r\n\r\n",
        target.request_path(),
        target.authority,
    );
    match tls {
        Some(connection) => exchange(StreamOwned::new(connection, socket), &head),
        None => exchange(socket, &head),
    }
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

/// Sends `head`, then reads the response as it arrives.
fn exchange(mut stream: impl Read + Write, head: &str) -> Result<Response, Problem> {
    stream.write_all(head.as_bytes()).map_err(Problem::Io)?;
    stream.flush().map_err(Problem::Io)?;
    parse(BufReader::new(stream))
}

/// The problem for a read that failed: the stream ending early is a response that `ended`, and
/// anything else is the read's own error.
fn read_failed(error: io::Error, ended: &'static str) -> Problem {
    if error.kind() == ErrorKind::UnexpectedEof {
        Problem::Response(ended)
    } else {
        Problem::Io(error)
    }
}

/// Reads an HTTP/1.1 response: its head, of at most [`HEAD_LIMIT`] bytes with any number of fields,
/// then a body framed by `Content-Length`, by chunks, or by the end of the connection. The body is
/// read as its framing says, and only the body itself counts against [`FETCH_LIMIT`]. A
/// `Transfer-Encoding` other than `chunked` alone is refused, because the reader can't decode it.
fn parse(mut reader: impl BufRead) -> Result<Response, Problem> {
    let mut received = Vec::new();
    let mut lines = 0;
    loop {
        let room = HEAD_LIMIT + 1 - received.len();
        let start = received.len();
        let read = reader
            .by_ref()
            .take(u64::try_from(room).unwrap_or(u64::MAX))
            .read_until(b'\n', &mut received)
            .map_err(|error| read_failed(error, "ended before its head did"))?;
        if received.len() > HEAD_LIMIT {
            return Err(Problem::Response("has a head over 64 KiB"));
        }
        if read == 0 || !received.ends_with(b"\n") {
            return Err(Problem::Response("ended before its head did"));
        }
        let line = &received[start..];
        if line == b"\r\n" || line == b"\n" {
            break;
        }
        lines += 1;
    }
    // Only the head's bytes are limited, so there is room for as many fields as it has lines.
    let mut headers = vec![httparse::EMPTY_HEADER; lines];
    let mut parsed = httparse::Response::new(&mut headers);
    match parsed.parse(&received) {
        Ok(httparse::Status::Complete(_)) => {}
        Ok(httparse::Status::Partial) => {
            return Err(Problem::Response("ended before its head did"));
        }
        Err(_) => return Err(Problem::Response("isn't HTTP/1.1")),
    }
    let status = parsed
        .code
        .and_then(|code| StatusCode::from_u16(code).ok())
        .ok_or(Problem::Response("has no valid status"))?;
    let mut response = Response::new(Bytes::new());
    *response.status_mut() = status;
    let mut length = None;
    let mut encoded = false;
    let mut codings = Vec::new();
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
            encoded = true;
            codings.extend(
                header
                    .value
                    .split(|byte| *byte == b',')
                    .map(<[u8]>::trim_ascii)
                    .filter(|coding| !coding.is_empty()),
            );
        }
        response.headers_mut().append(name, value);
    }
    // A body is read only as it was sent: chunked alone is the one coding this reader decodes, so
    // any other list, an empty one included, is refused rather than read by its length or to the
    // end.
    if encoded && !(codings.len() == 1 && codings[0].eq_ignore_ascii_case(b"chunked")) {
        return Err(Problem::Response(
            "has a transfer encoding other than chunked",
        ));
    }
    let body = if encoded {
        dechunk(&mut reader)?
    } else if let Some(length) = length {
        if length > FETCH_LIMIT {
            return Err(Problem::TooLarge);
        }
        let mut body = vec![0; length];
        reader
            .read_exact(&mut body)
            .map_err(|error| read_failed(error, "ended before its body did"))?;
        body
    } else {
        let mut body = Vec::new();
        let read = reader
            .take(u64::try_from(FETCH_LIMIT + 1).unwrap_or(u64::MAX))
            .read_to_end(&mut body);
        match read {
            // A server may close the connection without a TLS close_notify once it has answered.
            Err(error) if error.kind() == ErrorKind::UnexpectedEof => {}
            Err(error) => return Err(Problem::Io(error)),
            Ok(_) => {}
        }
        if body.len() > FETCH_LIMIT {
            return Err(Problem::TooLarge);
        }
        body
    };
    *response.body_mut() = Bytes::from(body);
    Ok(response)
}

/// Reads a chunked body's chunks, up to the last, empty one. Each chunk-size line may take at
/// most [`CHUNK_LINE_LIMIT`] bytes, all the framing together at most [`FRAMING_LIMIT`], and the
/// joined chunks at most [`FETCH_LIMIT`].
fn dechunk(reader: &mut impl BufRead) -> Result<Vec<u8>, Problem> {
    const OVER: Problem = Problem::Response("has more chunk framing than it allows");
    let mut body = Vec::new();
    let mut line = Vec::new();
    let mut framing = FRAMING_LIMIT;
    loop {
        line.clear();
        reader
            .by_ref()
            .take(CHUNK_LINE_LIMIT.min(framing))
            .read_until(b'\n', &mut line)
            .map_err(|error| read_failed(error, "ended inside a chunk size"))?;
        let taken = u64::try_from(line.len()).unwrap_or(u64::MAX);
        let Some(size) = line.strip_suffix(b"\r\n") else {
            return Err(if taken >= framing {
                OVER
            } else if taken >= CHUNK_LINE_LIMIT {
                Problem::Response("has an invalid chunk size")
            } else {
                Problem::Response("ended inside a chunk size")
            });
        };
        framing = framing.saturating_sub(taken);
        let size = std::str::from_utf8(size)
            .ok()
            .map(|line| line.split(';').next().unwrap_or_default().trim())
            .and_then(|size| usize::from_str_radix(size, 16).ok())
            .ok_or(Problem::Response("has an invalid chunk size"))?;
        if size == 0 {
            return Ok(body);
        }
        if size > FETCH_LIMIT - body.len() {
            return Err(Problem::TooLarge);
        }
        let start = body.len();
        body.resize(start + size, 0);
        reader
            .read_exact(&mut body[start..])
            .map_err(|error| read_failed(error, "ended inside a chunk"))?;
        let mut end = [0; 2];
        reader
            .read_exact(&mut end)
            .map_err(|error| read_failed(error, "has a chunk without its line end"))?;
        if &end != b"\r\n" {
            return Err(Problem::Response("has a chunk without its line end"));
        }
        framing = framing.checked_sub(2).ok_or(OVER)?;
    }
}
#[cfg(test)]
mod tests;
