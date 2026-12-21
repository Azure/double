//! A small HTTP/1.1 client for the running instance's management API, on the standard library
//! alone. It sends one request on a new connection and reads the whole answer.

use std::io::{self, Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream};
use std::time::Duration;

/// How long the client waits for a connection.
const CONNECT_LIMIT: Duration = Duration::from_secs(5);

/// How long the client waits for the instance to answer.
const ANSWER_LIMIT: Duration = Duration::from_secs(60);

/// The portal address a command calls, from `--portal`.
pub(in crate::cli) struct Portal {
    /// The address as given, for messages.
    pub(in crate::cli) url: String,
    /// The host and port, as sent in the `Host` header.
    authority: String,
    /// The loopback addresses to connect to, in order. `localhost` is never looked up, so
    /// reaching the portal sends no lookup off the machine.
    addresses: Vec<IpAddr>,
    pub(in crate::cli) port: u16,
}

impl Portal {
    /// Reads an `http://` address on a loopback host name, with an optional port and an optional
    /// trailing slash, such as `http://127.0.0.1:7400/`. Returns `None` for any other address.
    pub(in crate::cli) fn parse(url: &str) -> Option<Self> {
        let scheme = url.get(..7)?;
        if !scheme.eq_ignore_ascii_case("http://") {
            return None;
        }
        let rest = &url[7..];
        let authority = rest.strip_suffix('/').unwrap_or(rest);
        let (host, port) = match authority.rfind(':') {
            Some(colon) if !authority[colon..].contains(']') => {
                (&authority[..colon], authority[colon + 1..].parse().ok()?)
            }
            _ => (authority, 80),
        };
        let v4 = IpAddr::V4(Ipv4Addr::LOCALHOST);
        let v6 = IpAddr::V6(Ipv6Addr::LOCALHOST);
        let addresses = match host {
            "127.0.0.1" => vec![v4],
            "[::1]" => vec![v6],
            name if name.eq_ignore_ascii_case("localhost") => vec![v4, v6],
            _ => return None,
        };
        Some(Self {
            url: url.to_owned(),
            authority: authority.to_owned(),
            addresses,
            port,
        })
    }
}

/// One HTTP request to the management API.
pub(in crate::cli) struct Request<'a> {
    pub(in crate::cli) method: &'a str,
    /// The path, already percent-encoded.
    pub(in crate::cli) path: &'a str,
    pub(in crate::cli) if_match: Option<&'a str>,
    /// The JSON body, sent with `Content-Type: application/json`, or `None` for a read.
    pub(in crate::cli) body: Option<&'a str>,
}

/// The instance's answer: the status code and the body.
pub(in crate::cli) struct Answer {
    pub(in crate::cli) status: u16,
    pub(in crate::cli) body: Vec<u8>,
}

/// Why a request got no answer.
pub(in crate::cli) enum Failure {
    /// Nothing accepted the connection.
    Unreachable(io::Error),
    /// The connection failed, or the answer isn't HTTP.
    NoAnswer(io::Error),
}

/// Sends `request` to `portal` and reads the answer.
pub(in crate::cli) fn send(portal: &Portal, request: &Request<'_>) -> Result<Answer, Failure> {
    let stream = connect(portal).map_err(Failure::Unreachable)?;
    exchange(stream, portal, request).map_err(Failure::NoAnswer)
}

/// Sends the request on a connected stream and reads the whole answer.
fn exchange(mut stream: TcpStream, portal: &Portal, request: &Request<'_>) -> io::Result<Answer> {
    stream.set_read_timeout(Some(ANSWER_LIMIT))?;
    stream.set_write_timeout(Some(ANSWER_LIMIT))?;
    let mut head = vec![
        format!("{} {} HTTP/1.1", request.method, request.path),
        format!("Host: {}", portal.authority),
        "Accept: application/json".to_owned(),
    ];
    if let Some(body) = request.body {
        head.push("Content-Type: application/json".to_owned());
        head.push(format!("Content-Length: {}", body.len()));
    }
    if let Some(version) = request.if_match {
        head.push(format!("If-Match: {version}"));
    }
    head.push("Connection: close\r\n\r\n".to_owned());
    let mut message = head.join("\r\n").into_bytes();
    message.extend_from_slice(request.body.unwrap_or_default().as_bytes());
    stream.write_all(&message)?;
    let mut answer = Vec::new();
    stream.read_to_end(&mut answer)?;
    parse(&answer).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "the answer isn't an HTTP response",
        )
    })
}

/// Connects to the first of the portal's loopback addresses that accepts.
fn connect(portal: &Portal) -> io::Result<TcpStream> {
    let mut failure = io::Error::new(io::ErrorKind::NotFound, "the host name has no address");
    for &address in &portal.addresses {
        match TcpStream::connect_timeout(&SocketAddr::new(address, portal.port), CONNECT_LIMIT) {
            Ok(stream) => return Ok(stream),
            Err(error) => failure = error,
        }
    }
    Err(failure)
}

/// Reads the status code and the body of a whole HTTP/1.1 response.
fn parse(answer: &[u8]) -> Option<Answer> {
    let end = answer.windows(4).position(|window| window == b"\r\n\r\n")?;
    let head = std::str::from_utf8(&answer[..end]).ok()?;
    let mut lines = head.split("\r\n");
    let status = lines
        .next()?
        .strip_prefix("HTTP/1.")?
        .get(2..5)?
        .parse()
        .ok()?;
    let mut chunked = false;
    let mut length = None;
    for line in lines {
        let (name, value) = line.split_once(':')?;
        let value = value.trim();
        if name.eq_ignore_ascii_case("transfer-encoding") {
            chunked = value.eq_ignore_ascii_case("chunked");
        } else if name.eq_ignore_ascii_case("content-length") {
            length = value.parse::<usize>().ok();
        }
    }
    let rest = &answer[end + 4..];
    let body = if chunked {
        dechunk(rest)?
    } else {
        rest[..length.unwrap_or(rest.len()).min(rest.len())].to_vec()
    };
    Some(Answer { status, body })
}

/// Decodes a body sent with `Transfer-Encoding: chunked`.
fn dechunk(mut rest: &[u8]) -> Option<Vec<u8>> {
    let mut body = Vec::new();
    loop {
        let line_end = rest.windows(2).position(|window| window == b"\r\n")?;
        let size = std::str::from_utf8(&rest[..line_end]).ok()?;
        let size = size.split(';').next()?.trim();
        let size = usize::from_str_radix(size, 16).ok()?;
        rest = &rest[line_end + 2..];
        if size == 0 {
            return Some(body);
        }
        body.extend_from_slice(rest.get(..size)?);
        rest = rest.get(size + 2..)?;
    }
}

#[cfg(test)]
mod tests {
    use super::{Portal, parse};

    #[test]
    fn only_loopback_http_addresses_are_portals() {
        let v4 = "127.0.0.1";
        let v6 = "::1";
        for (url, authority, addresses, port) in [
            ("http://127.0.0.1:7400/", "127.0.0.1:7400", &[v4][..], 7400),
            ("http://localhost:1", "localhost:1", &[v4, v6], 1),
            ("HTTP://LOCALHOST/", "LOCALHOST", &[v4, v6], 80),
            ("http://[::1]:7400/", "[::1]:7400", &[v6], 7400),
        ] {
            let portal = Portal::parse(url).unwrap_or_else(|| panic!("{url}"));
            let found: Vec<String> = portal.addresses.iter().map(ToString::to_string).collect();
            assert_eq!(
                (portal.authority.as_str(), portal.port),
                (authority, port),
                "{url}"
            );
            assert_eq!(found, addresses, "localhost is never looked up: {url}");
        }
        for url in [
            "https://127.0.0.1:7400/",
            "http://192.0.2.1:7400/",
            "http://127.0.0.1:7400/path",
            "http://127.0.0.1:x/",
            "http://localhost.example/",
            "127.0.0.1:7400",
        ] {
            assert!(Portal::parse(url).is_none(), "{url}");
        }
    }

    #[test]
    fn answers_are_read_with_either_framing() {
        let plain = parse(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}").expect("HTTP");
        assert_eq!((plain.status, plain.body.as_slice()), (200, &b"{}"[..]));
        let chunked = parse(
            b"HTTP/1.1 412 Precondition Failed\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n2;x=y\r\nde\r\n0\r\n\r\n",
        )
        .expect("HTTP");
        assert_eq!(
            (chunked.status, chunked.body.as_slice()),
            (412, &b"abcde"[..])
        );
        let empty = parse(b"HTTP/1.1 204 No Content\r\n\r\n").expect("HTTP");
        assert_eq!((empty.status, empty.body.len()), (204, 0));
        assert!(parse(b"SSH-2.0-OpenSSH\r\n\r\n").is_none());
    }
}
