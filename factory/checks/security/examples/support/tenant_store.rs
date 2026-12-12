//! A tenant-scoped item store that serves HTTP on loopback. The security check's tests start it
//! as a stand-in for a built package.
//!
//! `PUT /items/<name>` stores the request body and `GET /items/<name>` returns it. `HEAD` answers
//! like `GET`, with the same `content-length` and no body, as HTTP requires. Each request
//! carries `Authorization: Bearer <token>`, and the token names a tenant and a role. Readers can
//! read their tenant's items; writers can also store them.

use std::{
    collections::BTreeMap,
    io::{self, BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Role {
    Reader,
    Writer,
}

const TOKENS: [(&str, &str, Role); 4] = [
    ("tenant-a-writer", "a", Role::Writer),
    ("tenant-a-reader", "a", Role::Reader),
    ("tenant-b-writer", "b", Role::Writer),
    ("tenant-b-reader", "b", Role::Reader),
];

struct Request {
    method: String,
    path: String,
    token: Option<String>,
    body: String,
}

/// Binds a loopback port, prints `{"url":"http://127.0.0.1:<port>/","ready":true}`, and serves
/// one request per connection until the process is stopped.
pub fn serve() -> io::Result<()> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let port = listener.local_addr()?.port();
    let mut stdout = io::stdout().lock();
    writeln!(
        stdout,
        "{{\"url\":\"http://127.0.0.1:{port}/\",\"ready\":true}}"
    )?;
    stdout.flush()?;
    drop(stdout);
    let mut items = BTreeMap::new();
    for stream in listener.incoming() {
        let mut stream = stream?;
        let (head, (status, body)) = match read(&stream) {
            Ok(request) => (request.method == "HEAD", handle(&mut items, request)),
            Err(_) => (false, (400, String::new())),
        };
        let sent = if head { "" } else { body.as_str() };
        // A client that has gone away doesn't stop the store.
        let _ = write!(
            stream,
            "HTTP/1.1 {status} {}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{sent}",
            reason(status),
            body.len()
        );
    }
    Ok(())
}

fn read(stream: &TcpStream) -> io::Result<Request> {
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line)?;
    let mut parts = line.split_whitespace();
    let (Some(method), Some(path)) = (parts.next(), parts.next()) else {
        return Err(io::Error::other("malformed request line"));
    };
    let (method, path) = (method.to_owned(), path.to_owned());
    let (mut token, mut length) = (None, 0);
    loop {
        line.clear();
        reader.read_line(&mut line)?;
        let header = line.trim_end();
        if header.is_empty() {
            break;
        }
        let Some((name, value)) = header.split_once(':') else {
            return Err(io::Error::other("malformed header"));
        };
        let value = value.trim();
        if name.eq_ignore_ascii_case("authorization") {
            token = value.strip_prefix("Bearer ").map(str::to_owned);
        } else if name.eq_ignore_ascii_case("content-length") {
            length = value.parse().map_err(io::Error::other)?;
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body)?;
    let body = String::from_utf8(body).map_err(io::Error::other)?;
    Ok(Request {
        method,
        path,
        token,
        body,
    })
}

fn handle(items: &mut BTreeMap<(String, String), String>, request: Request) -> (u16, String) {
    let Some(name) = request.path.strip_prefix("/items/") else {
        return (404, String::new());
    };
    let caller = request
        .token
        .as_deref()
        .and_then(|token| TOKENS.iter().find(|(known, ..)| *known == token));
    let Some(&(_, tenant, role)) = caller else {
        return (401, String::new());
    };
    let key = (tenant.to_owned(), name.to_owned());
    match (request.method.as_str(), role) {
        ("GET" | "HEAD", _) => items
            .get(&key)
            .map_or((404, String::new()), |value| (200, value.clone())),
        ("PUT", Role::Writer) => {
            items.insert(key, request.body);
            (204, String::new())
        }
        ("PUT", Role::Reader) => (403, String::new()),
        _ => (405, String::new()),
    }
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        204 => "No Content",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        _ => "Method Not Allowed",
    }
}
