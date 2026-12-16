//! A minimal HTTP/1.1 client for the case requests. Each request uses its own connection and
//! asks the package to close it, so one response never runs into the next.

use crate::case;
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{TcpStream, ToSocketAddrs},
    time::Duration,
};

/// Where the package listens, read from the URL on its ready line.
#[derive(Debug)]
pub struct Base {
    /// The `host:port` to connect to and send as the `Host` header.
    authority: String,
    /// The URL path, without a trailing `/`, that each case path is appended to.
    path: String,
}

/// The parts of a response a case compares.
#[derive(Debug)]
pub struct Response {
    /// The HTTP status code.
    pub status: u16,
    /// The body, decoded as UTF-8 with invalid bytes replaced.
    pub body: String,
}

/// Reads an `http://host[:port][/path]` URL.
pub fn base(url: &str) -> Result<Base, String> {
    let rest = url
        .strip_prefix("http://")
        .ok_or_else(|| format!("the package URL `{url}` doesn't start with `http://`"))?;
    let (authority, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    if authority.is_empty() {
        return Err(format!("the package URL `{url}` has no host"));
    }
    let has_port = !authority.ends_with(']')
        && authority
            .rsplit_once(':')
            .is_some_and(|(_, port)| !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()));
    let authority = if has_port {
        authority.to_owned()
    } else {
        format!("{authority}:80")
    };
    Ok(Base {
        authority,
        path: path.trim_end_matches('/').to_owned(),
    })
}

/// Sends one request and reads its response. Connecting, writing, and each read wait at most
/// `timeout`.
pub fn send(base: &Base, request: &case::Request, timeout: Duration) -> Result<Response, String> {
    let fields = [
        Some(&request.method),
        Some(&request.path),
        request.token.as_ref(),
    ];
    if fields
        .into_iter()
        .flatten()
        .any(|field| field.contains(['\r', '\n']))
    {
        return Err("the request has a line break in its method, path, or token".to_owned());
    }
    if !request.path.starts_with('/') {
        return Err(format!(
            "the path `{}` doesn't start with `/`",
            request.path
        ));
    }
    let stream = connect(&base.authority, timeout)?;
    let body = request.body.as_deref().unwrap_or_default();
    let authorization = request
        .token
        .as_ref()
        .map(|token| format!("Authorization: Bearer {token}\r\n"))
        .unwrap_or_default();
    let text = format!(
        "{} {}{} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\nContent-Length: {}\r\n{authorization}\r\n{body}",
        request.method,
        base.path,
        request.path,
        base.authority,
        body.len()
    );
    (&stream)
        .write_all(text.as_bytes())
        .and_then(|()| (&stream).flush())
        .map_err(|error| format!("cannot send the request: {error}"))?;
    let head = request.method.eq_ignore_ascii_case("HEAD");
    read(&stream, head).map_err(|error| format!("cannot read the response: {error}"))
}

fn connect(authority: &str, timeout: Duration) -> Result<TcpStream, String> {
    let addresses = authority
        .to_socket_addrs()
        .map_err(|error| format!("cannot resolve `{authority}`: {error}"))?;
    let mut last = format!("`{authority}` has no address");
    for address in addresses {
        match TcpStream::connect_timeout(&address, timeout) {
            Ok(stream) => {
                stream
                    .set_read_timeout(Some(timeout))
                    .and_then(|()| stream.set_write_timeout(Some(timeout)))
                    .map_err(|error| format!("cannot set a timeout: {error}"))?;
                return Ok(stream);
            }
            Err(error) => last = format!("cannot connect to `{authority}`: {error}"),
        }
    }
    Err(last)
}

/// Reads the status line, the headers, and a body framed by `Content-Length`, by chunked
/// encoding, or by the end of the connection. A response to `HEAD` has no body, whatever its
/// headers say, so `head` skips it.
fn read(stream: &TcpStream, head: bool) -> std::io::Result<Response> {
    let mut reader = BufReader::new(stream);
    let status_line = line(&mut reader)?;
    let status = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse::<u16>().ok())
        .ok_or_else(|| invalid(format!("malformed status line `{status_line}`")))?;
    let (mut length, mut chunked) = (None, false);
    loop {
        let header = line(&mut reader)?;
        if header.is_empty() {
            break;
        }
        let (name, value) = header
            .split_once(':')
            .ok_or_else(|| invalid(format!("malformed header `{header}`")))?;
        let value = value.trim();
        if name.eq_ignore_ascii_case("content-length") {
            length = Some(value.parse::<u64>().map_err(invalid)?);
        } else if name.eq_ignore_ascii_case("transfer-encoding") {
            chunked = value.to_ascii_lowercase().ends_with("chunked");
        }
    }
    let mut body = Vec::new();
    if head || (100..200).contains(&status) || status == 204 || status == 304 {
        // These responses have no body.
    } else if chunked {
        loop {
            let size_line = line(&mut reader)?;
            let size = size_line.split(';').next().unwrap_or_default().trim();
            let size = u64::from_str_radix(size, 16).map_err(invalid)?;
            if size == 0 {
                while !line(&mut reader)?.is_empty() {}
                break;
            }
            exact(&mut reader, size, &mut body)?;
            line(&mut reader)?;
        }
    } else if let Some(length) = length {
        exact(&mut reader, length, &mut body)?;
    } else {
        reader.read_to_end(&mut body)?;
    }
    Ok(Response {
        status,
        body: String::from_utf8_lossy(&body).into_owned(),
    })
}

/// Appends the next `size` bytes to `body`. The package states the size, so the body grows only
/// as bytes arrive, and a stream that ends early is an error.
fn exact(reader: &mut impl Read, size: u64, body: &mut Vec<u8>) -> std::io::Result<()> {
    let read = reader.by_ref().take(size).read_to_end(body)?;
    if u64::try_from(read).is_ok_and(|read| read == size) {
        Ok(())
    } else {
        Err(std::io::ErrorKind::UnexpectedEof.into())
    }
}

/// Reads one line without its line ending. The end of the stream is an error.
fn line(reader: &mut impl BufRead) -> std::io::Result<String> {
    let mut text = String::new();
    if reader.read_line(&mut text)? == 0 {
        return Err(std::io::ErrorKind::UnexpectedEof.into());
    }
    Ok(text.trim_end_matches(['\r', '\n']).to_owned())
}

fn invalid(error: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, error)
}

#[cfg(test)]
mod tests {
    use super::read;
    use std::{
        io::{ErrorKind, Write},
        net::{TcpListener, TcpStream},
        thread,
    };

    /// Reads a response that a local listener sends before it closes the connection.
    fn answer(response: &'static str) -> std::io::Result<super::Response> {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let address = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream.write_all(response.as_bytes()).unwrap();
        });
        let stream = TcpStream::connect(address).unwrap();
        server.join().unwrap();
        read(&stream, false)
    }

    #[test]
    fn a_body_of_the_stated_length_is_read() {
        let response = answer("HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nfirst").unwrap();
        assert_eq!((response.status, response.body.as_str()), (200, "first"));
        let response = answer(
            "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nfir\r\n2\r\nst\r\n0\r\n\r\n",
        )
        .unwrap();
        assert_eq!(response.body, "first");
    }

    #[test]
    fn a_length_the_package_never_sends_is_an_error() {
        for response in [
            "HTTP/1.1 200 OK\r\nContent-Length: 18446744073709551615\r\n\r\nfirst",
            "HTTP/1.1 200 OK\r\nContent-Length: 900000000000000\r\n\r\nfirst",
            "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nffffffffffffffff\r\nfirst",
            "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n1\r\na\r\nffffffffffffffff\r\nb",
        ] {
            let error = answer(response).unwrap_err();
            assert_eq!(error.kind(), ErrorKind::UnexpectedEof, "{response}");
        }
    }
}
