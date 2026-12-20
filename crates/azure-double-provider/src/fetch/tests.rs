//! Unit tests for splitting a URL, choosing the listener, and reading the response.

use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, TcpListener};
use std::thread;

use super::{FETCH_LIMIT, Problem, dechunk, parse, split};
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
        b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 2\r\n\r\n{}extra",
    )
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
