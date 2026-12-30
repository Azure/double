//! Runs an executable that adds the example provider through the documented contract, the way the
//! `azure-double` executable adds its providers, and checks that the provider's command group and
//! versioned routes work without any change to the command line or the server.

#[expect(dead_code, reason = "these tests use only part of the process helper")]
#[path = "../../azure-double/tests/support/child.rs"]
mod child;
#[path = "support/http_endpoint.rs"]
mod http_endpoint;
#[path = "../../azure-double/tests/support/unseeded.rs"]
mod unseeded;

use std::io::{Read, Write};
use std::net::{Shutdown, TcpStream};
use std::process::{Command, Output, Stdio};
use std::thread;
use std::time::Duration;

use child::{Child, HANG_LIMIT};
use serde_json::Value;

const BIN: &str = env!("CARGO_BIN_EXE_azure-double-example");
const MIB: usize = 1024 * 1024;
/// The largest request body the server reads, in bytes.
const BODY_LIMIT: usize = 16 * MIB;

fn run(args: &[&str]) -> Output {
    Command::new(BIN)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .expect("azure-double-example starts")
}

#[test]
fn help_lists_the_provider_command_group() {
    let output = run(&["--help"]);
    assert_eq!(output.status.code(), Some(0));
    let help = String::from_utf8(output.stdout).expect("UTF-8");
    assert!(help.contains("Command groups:"), "{help}");
    assert!(
        help.lines()
            .any(|line| line.trim_start().starts_with("portal ")),
        "{help}"
    );
    assert!(
        help.lines()
            .any(|line| line.trim_start().starts_with("example ")
                && line.contains("Exercise the provider contract.")),
        "{help}"
    );
}

#[test]
fn provider_command_runs_with_the_shared_usage_errors() {
    let output = run(&["example", "greet"]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(output.stdout, b"Hello from the example provider.\n");

    let output = run(&["example", "--help"]);
    assert_eq!(output.status.code(), Some(0));
    assert!(
        String::from_utf8(output.stdout)
            .expect("UTF-8")
            .contains("greet")
    );

    let output = run(&["example", "nonesuch"]);
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(output.stdout, b"");
    assert_eq!(
        String::from_utf8(output.stderr).expect("UTF-8"),
        "Unknown example command or option \"nonesuch\". Run 'azure-double example --help' for \
         usage.\n"
    );
}

#[test]
fn provider_routes_answer_over_http() {
    let server = Server::start();
    let port = server.port();

    let (status, head, body) = request(port, "GET", "/example/v1.0/echo/hello", b"");
    assert_eq!(status, 200, "{head}");
    assert!(
        head.contains("content-type: text/plain; charset=utf-8"),
        "{head}"
    );
    assert_eq!(body, b"hello");

    let (status, head, body) = request(port, "POST", "/example/v1.0/echo", b"ping");
    assert_eq!(status, 200, "{head}");
    assert_eq!(body, b"ping");

    let (status, head, _) = request(port, "DELETE", "/example/v1.0/echo", b"");
    assert_eq!(status, 405, "{head}");
    assert!(head.contains("allow: post"), "{head}");

    // The provider declares only v1.0, so another version is not a route.
    let (status, head, _) = request(port, "GET", "/example/v2.0/echo/hello", b"");
    assert_eq!(status, 404, "{head}");

    let too_large = vec![b'x'; BODY_LIMIT + 1];
    let (status, head, _) = request(port, "POST", "/example/v1.0/echo", &too_large);
    assert_eq!(status, 413, "{head}");

    let (status, head, _) = request(port, "GET", "/", b"");
    assert_eq!(status, 200, "the portal still serves its pages: {head}");
}

/// The widget routes, whose resource type the example's manifest lists, answer a PUT and a GET on
/// Resource Manager with the widget's name.
#[test]
fn widget_routes_answer_a_put_and_a_get_with_the_widget_name() {
    let mut args = vec!["start"];
    for option in [
        "--portal-port",
        "--resource-manager-port",
        "--authority-port",
        "--graph-port",
        "--key-vault-port",
    ] {
        args.extend([option, "0"]);
    }
    args.extend(["--output", "json"]);
    let mut child = Child::spawn(unseeded::command(BIN).args(&args));
    let port = http_endpoint::port_of(&child.ready()["endpoints"]["resourceManager"]);

    let path = "/subscriptions/00000000-0000-0000-0000-000000000000/resourceGroups/rg1\
                /providers/Contoso.Example/widgets/widget-7";
    for (method, body) in [("PUT", &b"{}"[..]), ("GET", b"")] {
        let (status, head, answer) = request(port, method, path, body);
        assert_eq!(status, 200, "{method}: {head}");
        assert_eq!(answer, b"widget-7", "{method}");
    }
}

/// A route whose provider declares a 32 MiB body limit receives a body over 16 MiB and refuses
/// one over 32 MiB, and a route that declares none keeps the 16 MiB limit.
#[test]
fn only_the_route_that_declares_a_larger_body_limit_receives_a_larger_body() {
    let server = Server::start();
    let port = server.port();

    let body = vec![b'x'; BODY_LIMIT + 1];
    let (status, head, _) = request(port, "POST", "/example/v1.0/echo", &body);
    assert_eq!(status, 413, "{head}");
    let (status, head, echoed) = request(port, "POST", "/example/v1.0/large-echo", &body);
    assert_eq!(status, 200, "{head}");
    assert_eq!(echoed.len(), body.len());

    let body = vec![b'x'; 2 * BODY_LIMIT + 1];
    let (status, head, _) = request(port, "POST", "/example/v1.0/large-echo", &body);
    assert_eq!(status, 413, "{head}");
}

/// A route that declares a larger body limit asks for an announced body up to that limit with
/// `100 Continue`, and answers 413 to a larger one before the client sends it.
#[test]
fn a_larger_body_limit_applies_to_a_client_that_waits_for_100_continue() {
    let server = Server::start();
    let port = server.port();

    for (length, expected) in [
        (BODY_LIMIT + 1, "HTTP/1.1 100"),
        (2 * BODY_LIMIT, "HTTP/1.1 100"),
        (2 * BODY_LIMIT + 1, "HTTP/1.1 413"),
    ] {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("the server accepts");
        stream
            .set_read_timeout(Some(HANG_LIMIT))
            .expect("the timeout is valid");
        let head = format!(
            "POST /example/v1.0/large-echo HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\
             Content-Length: {length}\r\nExpect: 100-continue\r\nConnection: close\r\n\r\n"
        );
        stream.write_all(head.as_bytes()).expect("the head is sent");
        let mut status_line = [0; 12];
        stream
            .read_exact(&mut status_line)
            .expect("the server answers before the body");
        assert_eq!(
            String::from_utf8_lossy(&status_line),
            expected,
            "{length} bytes"
        );
    }
}

/// Azure Resource Manager documents a limit of 4 MB for a template and another 4 MB for its
/// parameter file (<https://learn.microsoft.com/azure/azure-resource-manager/templates/best-practices#template-limits>),
/// and the Azure CLI sends both in the body of one deployment request. A body that size reaches
/// the provider, so the provider, not the server, decides how its service answers it.
#[test]
fn a_body_of_a_documented_azure_size_reaches_the_provider() {
    let server = Server::start();
    let port = server.port();

    let body = vec![b'x'; 8 * MIB + 64 * 1024];
    let (status, head, echoed) = request(port, "POST", "/example/v1.0/echo", &body);
    assert_eq!(status, 200, "{head}");
    assert_eq!(echoed.len(), body.len());
}

/// A provider whose service sends its API version as a query parameter reads it from the request
/// and answers with its own status, headers, and error body. The names include values no fixture
/// uses elsewhere, sent percent-encoded, and the provider receives them as sent.
#[test]
fn query_versioned_route_answers_with_the_provider_response_and_error() {
    let server = Server::start();
    let port = server.port();

    for name in ["item-7f3a", "a%20b", "%C3%A9t%C3%A9", "UPPER.lower_1"] {
        let path = format!("/example/items/{name}?api-version=2026-01-01");
        let (status, head, body) = request(port, "GET", &path, b"");
        assert_eq!(status, 200, "{head}");
        assert!(head.contains("content-type: application/json"), "{head}");
        assert_eq!(body, format!("{{\"name\":\"{name}\"}}").as_bytes());
    }

    let (status, head, body) = request(port, "GET", "/example/items/x?api-version=1999-01-01", b"");
    assert_eq!(status, 400, "{head}");
    assert!(head.contains("content-type: application/json"), "{head}");
    assert_eq!(
        String::from_utf8(body).expect("UTF-8"),
        "{\"error\":{\"code\":\"UnsupportedApiVersion\",\"message\":\"The example provider \
         doesn't support api-version '1999-01-01'. Use '2026-01-01'.\"}}"
    );

    let (status, head, body) = request(port, "GET", "/example/items/x", b"");
    assert_eq!(status, 400, "{head}");
    assert_eq!(
        String::from_utf8(body).expect("UTF-8"),
        "{\"error\":{\"code\":\"MissingApiVersion\",\"message\":\"The api-version query \
         parameter is required.\"}}"
    );
}

/// A provider's status code and headers, such as the `Location` and `Retry-After` of an accepted
/// long-running request, reach the client as the provider set them.
#[test]
fn provider_status_and_headers_reach_the_client_unchanged() {
    let server = Server::start();
    let port = server.port();

    let (status, head, body) = request(
        port,
        "PUT",
        "/example/items/q-91?api-version=2026-01-01",
        b"{}",
    );
    assert_eq!(status, 202, "{head}");
    assert!(
        has_line(
            &head,
            "location: /example/items/q-91?api-version=2026-01-01"
        ),
        "{head}"
    );
    assert!(has_line(&head, "retry-after: 1"), "{head}");
    assert_eq!(body, b"");
}

/// Requests that match no route exactly get the responses the contract documents.
#[test]
fn near_misses_get_the_documented_responses() {
    let server = Server::start();
    let port = server.port();

    // Literal segments match only with the same case.
    let (status, head, _) = request(port, "GET", "/EXAMPLE/v1.0/echo/x", b"");
    assert_eq!(status, 404, "{head}");

    // A {name} segment never matches an empty segment.
    let (status, head, _) = request(port, "GET", "/example/v1.0/echo/", b"");
    assert_eq!(status, 404, "{head}");

    // A GET route doesn't answer HEAD.
    let (status, head, _) = request(port, "HEAD", "/example/v1.0/echo/x", b"");
    assert_eq!(status, 405, "{head}");
    assert!(has_line(&head, "allow: get"), "{head}");

    // The Allow header lists the method of every route on the path, in declaration order.
    let (status, head, body) = request(port, "DELETE", "/example/items/x", b"");
    assert_eq!(status, 405, "{head}");
    assert!(has_line(&head, "allow: get, put"), "{head}");
    assert_eq!(body, b"Method not allowed.\n");
}

/// A request that no route serves gets its 404 or 405 even when its body arrives after the
/// headers, the way a client that streams its body sends it. The server reads the body before it
/// answers, so the connection isn't reset with the body unread.
#[test]
fn a_late_body_to_an_unserved_route_gets_the_error_answer() {
    let server = Server::start();
    let port = server.port();

    let cases = [
        ("GET", "/example/v2.0/echo/hello", "HTTP/1.1 404 Not Found"),
        (
            "PATCH",
            "/example/v1.0/echo",
            "HTTP/1.1 405 Method Not Allowed",
        ),
        ("POST", "/", "HTTP/1.1 405 Method Not Allowed"),
    ];
    let mut answers = Vec::new();
    for (method, path, _) in cases {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("the server accepts");
        stream
            .set_read_timeout(Some(HANG_LIMIT))
            .expect("the timeout is valid");
        let body = b"{\"late\":true}";
        let head = format!(
            "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Length: {}\r\n\
             Connection: close\r\n\r\n",
            body.len()
        );
        stream.write_all(head.as_bytes()).expect("the head is sent");
        thread::sleep(Duration::from_millis(300));
        stream.write_all(body).expect("the body is sent");
        let mut response = Vec::new();
        let answer = match stream.read_to_end(&mut response) {
            Ok(_) => String::from_utf8_lossy(&response)
                .lines()
                .next()
                .unwrap_or_default()
                .to_owned(),
            Err(error) => format!("no answer: {error}"),
        };
        answers.push(format!("{method} {path}: {answer}"));
    }
    let expected: Vec<_> = cases
        .iter()
        .map(|(method, path, status)| format!("{method} {path}: {status}"))
        .collect();
    assert_eq!(answers, expected);
}

/// A body that ends before its declared length gets 400 without a call to the provider.
#[test]
fn unreadable_body_gets_400() {
    let server = Server::start();
    let port = server.port();

    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("the server accepts");
    stream
        .set_read_timeout(Some(HANG_LIMIT))
        .expect("the timeout is valid");
    let head = format!(
        "POST /example/v1.0/echo HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Length: 10\r\n\r\n"
    );
    stream.write_all(head.as_bytes()).expect("the head is sent");
    stream.write_all(b"abc").expect("part of the body is sent");
    stream
        .shutdown(Shutdown::Write)
        .expect("the client stops sending");
    let (status, head, body) = read_response(&mut stream);
    assert_eq!(status, 400, "{head}");
    assert_eq!(body, b"The request body could not be read.\n");
}

/// A body far over the limit is read to its end before the 413, so a client that sends the
/// whole body before reading the answer gets the 413 instead of a reset connection.
#[test]
fn a_body_far_over_the_limit_gets_413_after_it_is_sent() {
    /// The body's size in MiB: 47 MiB over the limit, within the 64 MiB the server discards.
    const CHUNKS: usize = BODY_LIMIT / MIB + 47;
    let server = Server::start();
    let port = server.port();

    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("the server accepts");
    stream
        .set_read_timeout(Some(HANG_LIMIT))
        .expect("the timeout is valid");
    let mut writer = stream.try_clone().expect("the stream can be shared");
    let sending = thread::spawn(move || {
        let head = format!(
            "POST /example/v1.0/echo HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Length: {}\r\n\
             Connection: close\r\n\r\n",
            CHUNKS * MIB
        );
        writer.write_all(head.as_bytes())?;
        let chunk = vec![b'x'; MIB];
        for _ in 0..CHUNKS {
            writer.write_all(&chunk)?;
        }
        writer.flush()
    });
    let (status, head, body) = read_response(&mut stream);
    let sent = sending.join().expect("the sending thread doesn't panic");
    assert!(
        sent.is_ok(),
        "the server stopped reading the body: {sent:?}"
    );
    assert_eq!(status, 413, "{head}");
    assert_eq!(body, b"Request body too large.\n");
}

/// A client that announces a body over the limit and waits for `100 Continue` gets the 413
/// instead, so it never sends the body.
#[test]
fn an_announced_body_over_the_limit_gets_413_before_it_is_sent() {
    let server = Server::start();
    let port = server.port();

    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("the server accepts");
    stream
        .set_read_timeout(Some(HANG_LIMIT))
        .expect("the timeout is valid");
    let head = format!(
        "POST /example/v1.0/echo HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Length: {}\r\n\
         Expect: 100-continue\r\nConnection: close\r\n\r\n",
        BODY_LIMIT + 1
    );
    stream.write_all(head.as_bytes()).expect("the head is sent");
    let mut status_line = [0; 12];
    stream
        .read_exact(&mut status_line)
        .expect("the server answers before the body");
    assert_eq!(
        String::from_utf8_lossy(&status_line),
        "HTTP/1.1 413",
        "the server asked for the body instead of refusing it"
    );
    let mut rest = Vec::new();
    stream.read_to_end(&mut rest).expect("the server closes");
    assert!(
        rest.ends_with(b"\r\n\r\nRequest body too large.\n"),
        "{}",
        String::from_utf8_lossy(&rest)
    );
}

/// A server started by a test. Dropping it kills and reaps the process.
struct Server {
    _child: Child,
    first_line: String,
}

impl Server {
    fn start() -> Self {
        let mut child = Child::spawn(
            Command::new(BIN).args(["portal", "start", "--port", "0", "--output", "json"]),
        );
        let first_line = child.line();
        Self {
            _child: child,
            first_line,
        }
    }

    fn port(&self) -> u16 {
        let value: Value = serde_json::from_str(&self.first_line)
            .unwrap_or_else(|error| panic!("{error}: {:?}", self.first_line));
        value["url"]
            .as_str()
            .and_then(|url| url.strip_prefix("http://127.0.0.1:"))
            .and_then(|rest| rest.strip_suffix('/'))
            .and_then(|port| port.parse().ok())
            .unwrap_or_else(|| panic!("no port in {:?}", self.first_line))
    }
}

/// Sends one HTTP/1.1 request and returns the status code, the lowercase header block, and the
/// body.
fn request(port: u16, method: &str, path: &str, body: &[u8]) -> (u16, String, Vec<u8>) {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("the server accepts");
    stream
        .set_read_timeout(Some(HANG_LIMIT))
        .expect("the timeout is valid");
    let head = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Length: {}\r\n\
         Connection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes()).expect("the head is sent");
    stream.write_all(body).expect("the body is sent");
    read_response(&mut stream)
}

/// Reports whether the lowercase header block has `line` as one whole line.
fn has_line(head: &str, line: &str) -> bool {
    head.lines().any(|candidate| candidate == line)
}

/// Reads one response until the server closes the connection and returns the status code, the
/// lowercase header block, and the body.
fn read_response(stream: &mut TcpStream) -> (u16, String, Vec<u8>) {
    let mut response = Vec::new();
    stream
        .read_to_end(&mut response)
        .expect("the server answers");
    let end = response
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .expect("the response has a header block");
    let head = String::from_utf8(response[..end].to_vec())
        .expect("the header block is text")
        .to_lowercase();
    let status = head
        .split(' ')
        .nth(1)
        .and_then(|code| code.parse().ok())
        .expect("the response has a status code");
    (status, head, response[end + 4..].to_vec())
}
