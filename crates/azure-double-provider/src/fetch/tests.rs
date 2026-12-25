//! Unit tests for splitting a URL, choosing the listener, and reading the response.

use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, TcpListener};
use std::thread;

use super::{FETCH_LIMIT, HEAD_LIMIT, Problem, dechunk, parse, split};
use crate::{Host, Origins};

fn origins() -> Origins {
    Origins::new(vec![
        (Host::Authority, "https://localhost:7402/".to_owned()),
        (
            Host::KeyVault,
            "https://*.vault.azure-double.localhost:7404/".to_owned(),
        ),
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
        at("https://contoso.vault.azure-double.localhost:7404/keys"),
        Some(Host::KeyVault)
    );
    assert_eq!(at("http://127.0.0.1:7403/v1.0/me"), Some(Host::Graph));
    // Another scheme, port, or host, or a name more than one label under a wildcard.
    assert_eq!(at("http://localhost:7402/"), None);
    assert_eq!(at("https://localhost:7403/"), None);
    assert_eq!(at("https://login.microsoftonline.com:7402/"), None);
    assert_eq!(at("https://a.b.vault.azure-double.localhost:7404/"), None);
    assert_eq!(at("https://vault.azure-double.localhost:7404/"), None);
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
        .expect_err("HTTPS needs something to trust");
    assert!(matches!(error.problem, Problem::Trust(_)), "{error}");
    assert_eq!(
        error.to_string(),
        "can't fetch https://localhost:7402/keys: Azure Double recorded no root or certificate to \
         trust"
    );
    let error = origins
        .fetch("http://127.0.0.1:7403/keys")
        .expect_err("Graph has no address");
    assert!(
        matches!(error.problem, Problem::NoAddress(Host::Graph)),
        "{error}"
    );
}

/// With no recorded root, a fetch to a name that no operator's certificate was given for has
/// nothing to trust, even when a certificate was given for another name, and connects to nothing.
#[test]
fn a_name_without_a_certificate_or_a_root_has_nothing_to_trust() {
    let origins = origins()
        .with_addresses(vec![(Host::Authority, Ipv4Addr::LOCALHOST.into())])
        .with_certificates(vec![("graph.microsoft.com".to_owned(), vec![0x30])]);
    let error = origins
        .fetch("https://localhost:7402/keys")
        .expect_err("nothing is trusted for localhost");
    assert!(matches!(error.problem, Problem::Trust(_)), "{error}");
    assert_eq!(
        error.to_string(),
        "can't fetch https://localhost:7402/keys: Azure Double recorded no root, and no \
         operator's certificate for localhost"
    );
}

/// A name that a running listener also serves for its host is fetched like the host's origin,
/// and the host's origin stays the one `get` returns.
#[test]
fn a_name_a_listener_also_serves_is_fetched_like_its_origin() {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("a port is free");
    let port = listener.local_addr().expect("a bound address").port();
    let answer = thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("fetch connects");
        let mut head = [0; 1024];
        let read = stream.read(&mut head).expect("fetch sends a request");
        stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n")
            .expect("the answer is sent");
        String::from_utf8_lossy(&head[..read]).into_owned()
    });
    let origin = format!("http://127.0.0.1:{port}/");
    let alias = format!("http://localhost:{port}/");
    let origins = Origins::new(vec![(Host::Graph, origin.clone())])
        .with_addresses(vec![(Host::Graph, Ipv4Addr::LOCALHOST.into())]);
    let error = origins
        .fetch(&format!("{alias}keys"))
        .expect_err("the name isn't recorded");
    assert!(matches!(error.problem, Problem::NotAzureDouble), "{error}");

    let origins = origins.with_aliases(vec![(Host::Graph, alias.clone())]);
    let response = origins
        .fetch(&format!("{alias}keys"))
        .expect("the listener serves the alias");
    assert_eq!(response.status(), 200);
    let head = answer.join().expect("the listener answers");
    assert!(head.starts_with("GET /keys HTTP/1.1\r\n"), "{head}");
    assert!(
        head.contains(&format!("Host: localhost:{port}\r\n")),
        "{head}"
    );
    assert_eq!(origins.get(Host::Graph), Some(origin.as_str()));
}
/// A URL whose path, query, or port can't be sent in a request line is refused before a
/// connection opens, even when its scheme, host, and port are a running listener's origin.
#[test]
fn a_url_that_cant_be_a_request_target_is_refused_without_a_connection() {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("a port is free");
    listener
        .set_nonblocking(true)
        .expect("the listener can stop waiting");
    let port = listener.local_addr().expect("a bound address").port();
    let origins = Origins::new(vec![(Host::Graph, format!("http://127.0.0.1:{port}/"))])
        .with_addresses(vec![(Host::Graph, Ipv4Addr::LOCALHOST.into())]);
    for url in [
        format!("http://127.0.0.1:{port}/keys HTTP/1.1\r\nX-Injected: yes"),
        format!("http://127.0.0.1:{port}/a b"),
        format!("http://127.0.0.1:{port}/keys?q=\n"),
        format!("http://127.0.0.1:+{port}/keys"),
    ] {
        let error = origins.fetch(&url).expect_err("the URL can't be sent");
        assert!(matches!(error.problem, Problem::Url(_)), "{url:?}: {error}");
        match listener.accept() {
            Err(error) if error.kind() == ErrorKind::WouldBlock => {}
            Err(error) => panic!("{url:?}: the listener failed: {error}"),
            Ok((_, from)) => panic!("{url:?}: fetch connected from {from}"),
        }
    }
}

#[test]
fn a_response_is_read_by_length_by_chunks_or_to_the_end() {
    let response = parse(
        &b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 2\r\n\r\n{}extra"[..],
    )
    .expect("a response");
    assert_eq!(response.status(), 200);
    assert_eq!(response.headers()["content-type"], "application/json");
    assert_eq!(response.body().as_ref(), b"{}");
    let response = parse(&b"HTTP/1.1 404 Not Found\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n2;x=y\r\nde\r\n0\r\n\r\n"[..])
        .expect("a response");
    assert_eq!(response.status(), 404);
    assert_eq!(response.body().as_ref(), b"abcde");
    let response = parse(&b"HTTP/1.1 200 OK\r\n\r\nto the end"[..]).expect("a response");
    assert_eq!(response.body().as_ref(), b"to the end");
    parse(&b"HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\nshort"[..]).unwrap_err();
    parse(&b"not http\r\n\r\n"[..]).unwrap_err();
    let oversized = format!("{:x}\r\n", FETCH_LIMIT + 1);
    assert!(matches!(
        dechunk(&mut oversized.as_bytes()),
        Err(Problem::TooLarge)
    ));
}

/// Chunk framing has a total allowance as well as a per-line one: an issuer that sends one-byte
/// chunks with long extensions can't make one fetch read far more framing than body.
#[test]
fn chunk_framing_has_a_total_allowance() {
    let extension = "x".repeat(4000);
    let chunk = format!("1;{extension}\r\na\r\n");
    let chunks = 2200;
    // The decoded body is 2,200 bytes, far under the body limit; only the framing is too long.
    let body = format!("{}0\r\n\r\n", chunk.repeat(chunks));
    assert!(body.len() > 64 * 1024 + 8 * FETCH_LIMIT);
    assert!(matches!(
        dechunk(&mut body.as_bytes()),
        Err(Problem::Response("has more chunk framing than it allows"))
    ));
}

/// A chunk-size line may take 4 KiB with its line end, and not one byte more, even when the
/// decoded body and the framing in total stay far under their own limits.
#[test]
fn a_chunk_size_line_may_take_four_kibibytes() {
    let line = |length: usize| format!("1;{}\r\n", "x".repeat(length - "1;\r\n".len()));
    let at_limit = line(4 * 1024);
    assert_eq!(at_limit.len(), 4 * 1024);
    let body = format!("{at_limit}a\r\n0\r\n\r\n");
    assert_eq!(
        dechunk(&mut body.as_bytes()).expect("a chunk-size line at the limit"),
        b"a"
    );
    let over = format!("{}a\r\n0\r\n\r\n", line(4 * 1024 + 1));
    assert!(matches!(
        dechunk(&mut over.as_bytes()),
        Err(Problem::Response("has an invalid chunk size"))
    ));
}

/// Answers one request on a loopback port with `answer`, and returns the port and the request
/// head the client sent.
fn answer_once(answer: impl AsRef<[u8]> + Send + 'static) -> (u16, thread::JoinHandle<String>) {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("a port is free");
    let port = listener.local_addr().expect("a bound address").port();
    let request = thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("the client connects");
        let mut head = [0; 1024];
        let read = stream.read(&mut head).expect("the client sends a request");
        // A client that refuses the answer part way through closes the connection, so the rest
        // of the answer may not be sent.
        let _ = stream.write_all(answer.as_ref());
        String::from_utf8_lossy(&head[..read]).into_owned()
    });
    (port, request)
}

/// A `200 OK` chunked answer whose JSON body is `size` bytes long, sent in 16-byte chunks, so
/// the chunk framing adds more than a third to what the body takes on the wire.
fn chunked_metadata(size: usize) -> Vec<u8> {
    let open = b"{\"keys\":[],\"padding\":\"";
    let close = b"\"}";
    let mut body = open.to_vec();
    body.resize(size - close.len(), b'a');
    body.extend_from_slice(close);
    let mut answer =
        b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nTransfer-Encoding: chunked\r\n\r\n"
            .to_vec();
    for chunk in body.chunks(16) {
        answer.extend_from_slice(format!("{:x}\r\n", chunk.len()).as_bytes());
        answer.extend_from_slice(chunk);
        answer.extend_from_slice(b"\r\n");
    }
    answer.extend_from_slice(b"0\r\n\r\n");
    answer
}

/// The body limit applies to the decoded body, not to the chunk framing around it: a chunked
/// key set of exactly [`FETCH_LIMIT`] bytes is read, however many bytes its framing takes, and
/// one byte more is refused as too large.
#[test]
fn chunk_framing_doesnt_count_against_the_body_limit() {
    let answer = chunked_metadata(FETCH_LIMIT);
    assert!(answer.len() > FETCH_LIMIT + FETCH_LIMIT / 4);
    let (port, request) = answer_once(answer);
    let metadata = Origins::default()
        .fetch_metadata(&format!(
            "http://localhost:{port}/tenant/discovery/v2.0/keys"
        ))
        .expect("a key set within the body limit is read");
    request.join().expect("the issuer answers");
    assert_eq!(metadata["keys"], serde_json::json!([]));
    assert_eq!(
        metadata["padding"].as_str().map(str::len),
        Some(FETCH_LIMIT - 24)
    );

    let (port, request) = answer_once(chunked_metadata(FETCH_LIMIT + 1));
    let error = Origins::default()
        .fetch_metadata(&format!(
            "http://localhost:{port}/tenant/discovery/v2.0/keys"
        ))
        .expect_err("a key set over the body limit is refused");
    request.join().expect("the issuer answers");
    assert!(matches!(error.problem, Problem::TooLarge), "{error}");
}

/// An issuer outside Azure Double is reached on IPv4 loopback at the URL's port, whatever host
/// the URL names, and the URL's host is the one the request carries.
#[test]
fn metadata_from_an_issuer_outside_azure_double_is_read_on_loopback() {
    let (port, request) = answer_once(
        b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nTransfer-Encoding: chunked\r\n\r\n\
          e\r\n{\"issuer\":\"x\"}\r\n0\r\n\r\n",
    );
    let url =
        format!("http://login.example.test:{port}/tenant/v2.0/.well-known/openid-configuration");
    let metadata = origins()
        .fetch_metadata(&url)
        .expect("the local issuer answers");
    assert_eq!(metadata["issuer"], "x");
    let head = request.join().expect("the issuer answers");
    assert!(
        head.starts_with("GET /tenant/v2.0/.well-known/openid-configuration HTTP/1.1\r\n"),
        "{head}"
    );
    assert!(
        head.contains(&format!("Host: login.example.test:{port}\r\n")),
        "{head}"
    );
}

/// In plain-HTTP mode Azure Double records nothing to trust, so metadata from an HTTPS issuer
/// outside Azure Double fails closed before a connection opens. No provider can add trust of its
/// own.
#[test]
fn metadata_over_https_with_nothing_trusted_fails_before_connecting() {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("a port is free");
    listener
        .set_nonblocking(true)
        .expect("the listener can stop waiting");
    let port = listener.local_addr().expect("a bound address").port();
    let url = format!("https://localhost:{port}/tenant/v2.0/.well-known/openid-configuration");
    let error = Origins::new(Vec::new())
        .fetch_metadata(&url)
        .expect_err("nothing is trusted");
    assert!(matches!(error.problem, Problem::Trust(_)), "{error}");
    assert_eq!(
        error.to_string(),
        format!("can't fetch {url}: Azure Double recorded no root or certificate to trust")
    );
    match listener.accept() {
        Err(error) if error.kind() == ErrorKind::WouldBlock => {}
        Err(error) => panic!("the listener failed: {error}"),
        Ok((_, from)) => panic!("the client connected from {from} before it checked trust"),
    }
}

/// Metadata is a `200 OK` JSON document; any other status or body is an error that says which.
#[test]
fn metadata_needs_a_200_json_answer() {
    let (port, request) = answer_once(b"HTTP/1.1 404 Not Found\r\nContent-Length: 2\r\n\r\n{}");
    let error = Origins::default()
        .fetch_metadata(&format!("http://localhost:{port}/keys"))
        .expect_err("a 404 isn't metadata");
    request.join().expect("the issuer answers");
    assert!(matches!(error.problem, Problem::Status(_)), "{error}");
    assert!(
        error
            .to_string()
            .ends_with("the response status is 404 Not Found, not 200 OK"),
        "{error}"
    );
    let (port, request) = answer_once(b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\nkeys");
    let error = Origins::default()
        .fetch_metadata(&format!("http://localhost:{port}/keys"))
        .expect_err("text isn't metadata");
    request.join().expect("the issuer answers");
    assert!(matches!(error.problem, Problem::Json(_)), "{error}");
}

/// An answer that ends early, breaks its framing or has too large a body isn't metadata, and the
/// error says what is wrong with it.
#[test]
fn metadata_in_a_broken_answer_is_refused_with_its_problem() {
    let too_large = "x".repeat(FETCH_LIMIT + 1);
    let chunked = |body: &str| format!("Transfer-Encoding: chunked\r\n\r\n{body}");
    for (rest, problem) in [
        (
            "not a header\r\n\r\n".to_owned(),
            "the response isn't HTTP/1.1",
        ),
        // The head ends after a whole line, then inside one.
        (String::new(), "the response ended before its head did"),
        (
            "Content-Le".to_owned(),
            "the response ended before its head did",
        ),
        (
            "Content-Length: two\r\n\r\n{}".to_owned(),
            "the response has an invalid Content-Length",
        ),
        (
            "Content-Length: 3\r\n\r\n{}".to_owned(),
            "the response ended before its body did",
        ),
        (
            format!("Content-Length: {}\r\n\r\n{{}}", FETCH_LIMIT + 1),
            "the body is over 1048576 bytes",
        ),
        (format!("\r\n{too_large}"), "the body is over 1048576 bytes"),
        (chunked("2"), "the response ended inside a chunk size"),
        (
            chunked("two\r\n{}\r\n0\r\n\r\n"),
            "the response has an invalid chunk size",
        ),
        (chunked("3\r\n{}"), "the response ended inside a chunk"),
        (
            chunked("2\r\n{}"),
            "the response has a chunk without its line end",
        ),
        (
            chunked("2\r\n{}0\r\n\r\n"),
            "the response has a chunk without its line end",
        ),
    ] {
        let (port, request) = answer_once(format!("HTTP/1.1 200 OK\r\n{rest}"));
        let url = format!("http://localhost:{port}/keys");
        let error = Origins::default().fetch_metadata(&url).expect_err(problem);
        request.join().expect("the issuer answers");
        assert_eq!(error.to_string(), format!("can't fetch {url}: {problem}"));
    }
}

/// Metadata at a running listener's origin is fetched as [`Origins::fetch`] fetches it: at the
/// address recorded for the listener, with the trust it uses for that name.
#[test]
fn metadata_at_a_listener_is_fetched_from_its_recorded_address() {
    let origins = origins().with_addresses(vec![(Host::Authority, Ipv4Addr::LOCALHOST.into())]);
    let error = origins
        .fetch_metadata("http://127.0.0.1:7403/keys")
        .expect_err("Graph has no address");
    assert!(
        matches!(error.problem, Problem::NoAddress(Host::Graph)),
        "{error}"
    );
}

/// Metadata framed by a transfer encoding other than `chunked` alone is refused, whatever else
/// the response says about its length: the reader never returns a body it hasn't decoded.
#[test]
fn metadata_with_a_transfer_encoding_it_cant_decode_is_refused() {
    let answers: [&[u8]; 4] = [
        b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nTransfer-Encoding: gzip\r\nContent-Length: 2\r\n\r\n{}",
        b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nTransfer-Encoding: gzip, chunked\r\n\r\n2\r\n{}\r\n0\r\n\r\n",
        b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nTransfer-Encoding: gzip\r\nTransfer-Encoding: chunked\r\n\r\n2\r\n{}\r\n0\r\n\r\n",
        b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nTransfer-Encoding: \r\nContent-Length: 2\r\n\r\n{}",
    ];
    for answer in answers {
        let (port, request) = answer_once(answer);
        let error = Origins::default()
            .fetch_metadata(&format!("http://localhost:{port}/keys"))
            .expect_err("an encoding the reader can't decode isn't metadata");
        request.join().expect("the issuer answers");
        assert!(
            matches!(
                error.problem,
                Problem::Response("has a transfer encoding other than chunked")
            ),
            "{error}"
        );
    }
}

/// The head has a byte limit and no field limit of its own: a key set whose head carries more
/// than 64 short fields, well within 16 KiB, is read.
#[test]
fn metadata_with_many_short_header_fields_is_read() {
    let fields = (0..200)
        .map(|n| format!("X-Field-{n}: {n}\r\n"))
        .collect::<Vec<_>>()
        .concat();
    let answer = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n{fields}Content-Length: 11\r\n\r\n{{\"keys\":[]}}"
    );
    assert!(answer.len() < 16 * 1024);
    let (port, request) = answer_once(answer.into_bytes());
    let metadata = Origins::default()
        .fetch_metadata(&format!("http://localhost:{port}/keys"))
        .expect("a head of many short fields within the byte limit is read");
    request.join().expect("the issuer answers");
    assert_eq!(metadata["keys"], serde_json::json!([]));
}

/// A `200 OK` answer with a two-byte JSON body whose head, from the status line through the blank
/// line that ends it, is exactly `size` bytes: three fixed fields, one of them padded to fit.
fn metadata_with_head(size: usize) -> Vec<u8> {
    let open =
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 2\r\nX-Padding: ";
    let close = "\r\n\r\n";
    let mut head = open.to_owned();
    head.push_str(&"a".repeat(size - open.len() - close.len()));
    head.push_str(close);
    assert_eq!(head.len(), size);
    let mut answer = head.into_bytes();
    answer.extend_from_slice(b"{}");
    answer
}

/// The head may take exactly 64 KiB, and a head one byte larger is refused, whatever its field
/// count: both heads below carry the same three fields and a two-byte body.
#[test]
fn metadata_with_a_head_of_exactly_64_kibibytes_is_read_and_one_byte_more_is_refused() {
    assert_eq!(HEAD_LIMIT, 64 * 1024);
    let (port, request) = answer_once(metadata_with_head(HEAD_LIMIT));
    let metadata = Origins::default()
        .fetch_metadata(&format!("http://localhost:{port}/keys"))
        .expect("a head of exactly the limit is read");
    request.join().expect("the issuer answers");
    assert_eq!(metadata, serde_json::json!({}));

    let (port, request) = answer_once(metadata_with_head(HEAD_LIMIT + 1));
    let error = Origins::default()
        .fetch_metadata(&format!("http://localhost:{port}/keys"))
        .expect_err("a head one byte over the limit is refused");
    request.join().expect("the issuer answers");
    assert!(
        matches!(error.problem, Problem::Response("has a head over 64 KiB")),
        "{error}"
    );
}
