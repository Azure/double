//! What the request log holds for the requests that end without a plain answer: one whose client
//! leaves while a provider works, one whose client leaves while it sends the body, and one for a
//! name the connection can't serve. A request that gets a status is a row of the answered ring,
//! and one that doesn't is a row of the aborted ring. Each request leaves exactly one of them.

use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, Shutdown, SocketAddr, TcpStream};
use std::sync::Arc;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use azure_double_monitor::{Capture, Entry};
use azure_double_provider::http::header::{HeaderName, HeaderValue};
use azure_double_provider::http::{Method, Request, StatusCode};
use azure_double_provider::{Bytes, Call, Host, Origins, Provider, Response, Route, Standard};
use hyper_util::rt::TokioIo;
use hyper_util::server::graceful::GracefulShutdown;

use super::pending::Pending;
use super::respond::Served;
use super::routes::Routes;
use super::{Hosts, Listener, Services, Transport, run, serve_connection};
use crate::faults::Faults;
use crate::management::Catalog;
use crate::requests::Requests;

/// The longest a test waits for the log to hold a row before it fails.
const STEP_LIMIT: Duration = Duration::from_secs(10);

/// How often a waiting test looks at the log again.
const LOOK: Duration = Duration::from_millis(10);

/// The correlation ID the `correlated` route answers with.
const CORRELATION: &str = "9b2d6c52-0000-4000-8000-000000000042";

/// A provider that serves `POST /upload`, `GET /hello`, `GET /slow`, `GET /correlated`, and `GET
/// /malformed` on the Resource Manager listener.
struct Examples;

impl Examples {
    /// How long the slow route works before it answers.
    const SLOW: Duration = Duration::from_millis(300);
}

impl Provider for Examples {
    fn routes(&self) -> Vec<Route> {
        let route = |id, method, path| Route {
            id,
            host: Host::ResourceManager,
            method,
            path,
        };
        vec![
            route("upload", Method::POST, "/upload"),
            route("hello", Method::GET, "/hello"),
            route("slow", Method::GET, "/slow"),
            route("correlated", Method::GET, "/correlated"),
            route("malformed", Method::GET, "/malformed"),
        ]
    }

    fn handle(&self, call: &Call<'_>) -> Response {
        let mut response = Response::new(Bytes::from_static(b"hello"));
        let correlation = match call.route {
            "slow" => {
                thread::sleep(Self::SLOW);
                None
            }
            "correlated" => Some(CORRELATION),
            "malformed" => Some("not a guid"),
            _ => None,
        };
        if let Some(value) = correlation {
            response.headers_mut().insert(
                HeaderName::from_static("x-ms-correlation-request-id"),
                HeaderValue::from_static(value),
            );
        }
        response
    }
}

/// A log with the example provider's server running on a thread of its own, which the test leaves
/// running, and the address of its Resource Manager listener.
fn start() -> (Arc<Requests>, SocketAddr) {
    let providers: Vec<Arc<dyn Provider>> = vec![Arc::new(Examples)];
    let catalog = Catalog::new(&providers).expect("the provider declares no operations");
    let requests = Arc::new(Requests::default());
    let log = Arc::clone(&requests);
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let listeners = vec![Listener {
            port: 0,
            addresses: vec![IpAddr::V4(Ipv4Addr::LOCALHOST)],
            ipv6_loopback: false,
            transport: Transport::Http(Host::ResourceManager),
        }];
        let ready = |_: &_, addresses: &[Vec<SocketAddr>]| {
            sender
                .send(addresses[0][0])
                .map_err(|_stopped| std::io::Error::other("the test stopped waiting"))
        };
        run(
            listeners,
            &providers,
            catalog,
            Services {
                faults: Arc::new(Faults::default()),
                requests: log,
                authorizer: Arc::new(Standard),
            },
            None,
            ready,
        )
    });
    let address = receiver
        .recv_timeout(STEP_LIMIT)
        .expect("the server reports it's ready");
    (requests, address)
}

/// Sends `GET path` on a connection of its own and returns the whole response.
fn get(address: SocketAddr, path: &str) -> String {
    let mut stream = TcpStream::connect(address).expect("the listener accepts");
    stream
        .set_read_timeout(Some(STEP_LIMIT))
        .expect("the timeout is valid");
    stream
        .write_all(
            format!("GET {path} HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\n\r\n")
                .as_bytes(),
        )
        .expect("the request is sent");
    let mut response = String::new();
    stream
        .read_to_string(&mut response)
        .expect("the server answers");
    response
}

/// What the log holds for each request, oldest first: its path, and its status, or `None` for a
/// request that ended without one.
fn rows(requests: &Requests) -> Vec<(String, Option<u16>)> {
    Capture::entries(requests)
        .iter()
        .map(|entry| {
            (
                entry.path().to_owned(),
                entry.status().map(|status| status.as_u16()),
            )
        })
        .collect()
}

/// The rows of the log once it holds `count`, or when [`STEP_LIMIT`] passes with fewer.
fn rows_until(requests: &Requests, count: usize) -> Vec<(String, Option<u16>)> {
    let looks = STEP_LIMIT.as_millis() / LOOK.as_millis();
    for _ in 0..looks {
        let held = rows(requests);
        if held.len() >= count {
            return held;
        }
        thread::sleep(LOOK);
    }
    rows(requests)
}

fn row(path: &str, status: Option<u16>) -> (String, Option<u16>) {
    (path.to_owned(), status)
}

/// A client that leaves while a provider still works on its request gets no status, so the log
/// holds the request once, as aborted, and the provider's late answer adds nothing.
#[test]
fn a_client_that_leaves_while_a_provider_works_leaves_one_aborted_row() {
    let (requests, address) = start();
    let mut stream = TcpStream::connect(address).expect("the listener accepts");
    stream
        .write_all(format!("GET /slow HTTP/1.1\r\nHost: {address}\r\n\r\n").as_bytes())
        .expect("the request is sent");
    stream
        .shutdown(Shutdown::Both)
        .expect("the connection closes");
    drop(stream);

    assert_eq!(rows_until(&requests, 1), [row("/slow", None)]);

    assert!(get(address, "/hello").starts_with("HTTP/1.1 200"));
    // Wait out the slow route, whose answer the server no longer has anyone to give.
    thread::sleep(Examples::SLOW * 2);
    assert_eq!(
        rows(&requests),
        [row("/slow", None), row("/hello", Some(200))]
    );
}

/// A client that leaves while the server still reads its body leaves one row. Whether the server
/// sees the body fail and answers 400 first, or sees the connection end first, depends on which
/// the connection reports first, so the row is either of the two, and never both.
#[test]
fn a_client_that_leaves_while_it_sends_the_body_leaves_one_row() {
    let (requests, address) = start();
    let mut stream = TcpStream::connect(address).expect("the listener accepts");
    stream
        .write_all(
            format!("POST /upload HTTP/1.1\r\nHost: {address}\r\nContent-Length: 10\r\n\r\nabc")
                .as_bytes(),
        )
        .expect("the head and part of the body are sent");
    stream
        .shutdown(Shutdown::Both)
        .expect("the connection closes");
    drop(stream);

    let first = rows_until(&requests, 1);
    assert!(
        first == [row("/upload", None)] || first == [row("/upload", Some(400))],
        "{first:?}"
    );

    assert!(get(address, "/hello").starts_with("HTTP/1.1 200"));
    let held = rows(&requests);
    assert_eq!(held.len(), 2, "{held:?}");
    assert_eq!(held[0], first[0]);
    assert_eq!(held[1], row("/hello", Some(200)));
}

/// A request for a name that its connection can't serve gets 421, and the log holds it once, as
/// answered, under the host whose name the client sent in its handshake.
#[test]
fn a_request_for_a_name_the_connection_cannot_serve_leaves_one_answered_row() {
    let providers: Vec<Arc<dyn Provider>> = vec![Arc::new(Examples)];
    let requests = Arc::new(Requests::default());
    let served = Arc::new(shared(&providers, &requests));
    let hosts: Hosts = vec![
        (Host::Authority, "first".to_owned()),
        (Host::Graph, "second".to_owned()),
    ]
    .into();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("a runtime");

    let response = runtime.block_on(async {
        let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .await
            .expect("a free port");
        let address = listener.local_addr().expect("an address");
        let client = tokio::task::spawn_blocking(move || {
            let mut stream = TcpStream::connect(address).expect("the listener accepts");
            stream
                .set_read_timeout(Some(STEP_LIMIT))
                .expect("the timeout is valid");
            stream
                .write_all(b"GET /anything HTTP/1.1\r\nHost: second\r\nConnection: close\r\n\r\n")
                .expect("the request is sent");
            let mut response = String::new();
            stream
                .read_to_string(&mut response)
                .expect("the server answers");
            response
        });
        let (stream, _) = listener.accept().await.expect("the client connects");
        // The client names `first` in its handshake and asks for `second`, which the connection
        // can't serve.
        serve_connection(
            TokioIo::new(stream),
            hosts,
            Some("first".to_owned()),
            served,
            GracefulShutdown::new().watcher(),
        )
        .await;
        client.await.expect("the client finishes")
    });

    assert!(response.starts_with("HTTP/1.1 421"), "{response}");
    let entries = Capture::entries(requests.as_ref());
    assert_eq!(entries.len(), 1, "{entries:?}");
    assert_eq!(entries[0].host(), Host::Authority);
    assert_eq!(entries[0].path(), "/anything");
    assert_eq!(entries[0].status(), Some(StatusCode::MISDIRECTED_REQUEST));
    assert_eq!(entries[0].answered_by(), Some("misdirected"));
}

/// The correlation header of an answer reaches the log only as a GUID, and the client still gets
/// the header as the provider wrote it.
#[test]
fn an_answers_correlation_id_is_kept_only_when_it_is_a_guid() {
    let (requests, address) = start();

    let correlated = get(address, "/correlated");
    let malformed = get(address, "/malformed");

    assert!(
        correlated.contains(&format!("x-ms-correlation-request-id: {CORRELATION}")),
        "{correlated}"
    );
    assert!(
        malformed.contains("x-ms-correlation-request-id: not a guid"),
        "{malformed}"
    );
    let entries: Vec<Entry> = Capture::entries(requests.as_ref());
    assert_eq!(entries.len(), 2, "{entries:?}");
    assert_eq!(entries[0].correlation_id().as_deref(), Some(CORRELATION));
    assert_eq!(entries[1].correlation_id(), None);
}

/// A request is recorded once: a request whose status was recorded leaves nothing for its drop to
/// record, and one dropped before that leaves a single aborted row.
#[test]
fn a_pending_request_is_recorded_once() {
    let providers: Vec<Arc<dyn Provider>> = vec![Arc::new(Examples)];
    let requests = Arc::new(Requests::default());
    let served = Arc::new(shared(&providers, &requests));
    let request = Request::new(());

    let mut finished = Pending::begin(&served, Host::Graph, &request);
    assert!(finished.finish().is_some());
    assert!(finished.finish().is_none(), "a request finishes once");
    drop(finished);
    assert!(
        rows(&requests).is_empty(),
        "a finished request leaves no abort"
    );

    drop(Pending::begin(&served, Host::Graph, &request));
    assert_eq!(rows(&requests), [row("/", None)]);
}

/// The server's shared state over `providers`, recording in `requests`.
fn shared(providers: &[Arc<dyn Provider>], requests: &Arc<Requests>) -> Served {
    Served::new(
        Routes::new(providers),
        Catalog::new(providers).expect("the provider declares no operations"),
        Origins::new(Vec::new()),
        Services {
            faults: Arc::new(Faults::default()),
            requests: Arc::clone(requests),
            authorizer: Arc::new(Standard),
        },
        None,
    )
}
