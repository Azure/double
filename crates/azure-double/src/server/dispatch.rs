//! How the server dispatches a provider call: a provider can call another provider in the same
//! process, a slow provider doesn't hold up unrelated requests, and a plain call stays within the
//! response time the values set.

use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use azure_double_provider::http::{Method, StatusCode};
use azure_double_provider::{Bytes, Call, Host, Provider, Response, Route};

use super::{Listener, Transport, run};
use crate::management::Catalog;
use crate::requests::Requests;

/// The longest a test waits for any one step before it fails.
const STEP_LIMIT: Duration = Duration::from_secs(10);

/// How often a waiting thread looks again.
const LOOK: Duration = Duration::from_millis(10);

/// The response time over which an answer is undesirable, from the "Ease and speed" row of
/// `docs/design/values.md`.
const DESIRABLE: Duration = Duration::from_millis(500);

/// How many plain calls the latency test measures.
const SAMPLES: usize = 100;

/// A sign-in authority stand-in: `GET /keys` answers a signing key document at once, and
/// `GET /slow-keys` answers it only once the test calls [`Authority::release`].
#[derive(Default)]
struct Authority {
    slow_call_waiting: AtomicBool,
    released: AtomicBool,
}

impl Authority {
    const KEYS: &'static [u8] = br#"{"keys":[]}"#;

    fn release(&self) {
        self.released.store(true, Ordering::SeqCst);
    }
}

impl Provider for Authority {
    fn routes(&self) -> Vec<Route> {
        vec![
            route("keys", Host::Authority, "/keys"),
            route("slow-keys", Host::Authority, "/slow-keys"),
        ]
    }

    fn handle(&self, call: &Call<'_>) -> Response {
        if call.route == "slow-keys" {
            self.slow_call_waiting.store(true, Ordering::SeqCst);
            if !wait_for(|| self.released.load(Ordering::SeqCst)) {
                return answer(StatusCode::GATEWAY_TIMEOUT, "never released");
            }
        }
        Response::new(Bytes::from_static(Self::KEYS))
    }
}

/// A Resource Manager stand-in: `GET /relay` and `GET /relay-slow` fetch the authority's keys from
/// its own listener with `Origins::fetch` and answer with them, as a provider fetches signing keys
/// to check a token; `GET /plain` answers at once.
struct Manager;

impl Provider for Manager {
    fn routes(&self) -> Vec<Route> {
        vec![
            route("relay", Host::ResourceManager, "/relay"),
            route("relay-slow", Host::ResourceManager, "/relay-slow"),
            route("plain", Host::ResourceManager, "/plain"),
        ]
    }

    fn handle(&self, call: &Call<'_>) -> Response {
        let path = match call.route {
            "relay" => "keys",
            "relay-slow" => "slow-keys",
            _ => return answer(StatusCode::OK, "plain"),
        };
        let Some(authority) = call.origins.get(Host::Authority) else {
            return answer(StatusCode::INTERNAL_SERVER_ERROR, "no authority origin");
        };
        match call.origins.fetch(&format!("{authority}{path}")) {
            Ok(fetched) => Response::new(fetched.into_body()),
            Err(error) => answer(StatusCode::BAD_GATEWAY, &error.to_string()),
        }
    }
}

fn route(id: &'static str, host: Host, path: &'static str) -> Route {
    Route {
        id,
        host,
        method: Method::GET,
        path,
    }
}

fn answer(status: StatusCode, body: &str) -> Response {
    let mut response = Response::new(Bytes::copy_from_slice(body.as_bytes()));
    *response.status_mut() = status;
    response
}

/// Looks at `done` every [`LOOK`] until it holds, and returns `false` if [`STEP_LIMIT`] passes
/// first.
fn wait_for(done: impl Fn() -> bool) -> bool {
    let looks = STEP_LIMIT.as_millis() / LOOK.as_millis();
    (0..looks).any(|_| {
        if done() {
            return true;
        }
        thread::sleep(LOOK);
        false
    })
}

/// The running server's Resource Manager address.
struct Server {
    manager: SocketAddr,
}

/// Starts the server with `providers` on plain-HTTP Resource Manager and authority listeners, on
/// a thread of its own that the test leaves running.
fn start(providers: Vec<Arc<dyn Provider>>) -> Server {
    let catalog = Catalog::new(&providers).expect("the providers declare no operations");
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let listener = |host| Listener {
            port: 0,
            addresses: vec![IpAddr::V4(Ipv4Addr::LOCALHOST)],
            ipv6_loopback: false,
            localhost_name: false,
            transport: Transport::Http(host),
        };
        let listeners = vec![listener(Host::ResourceManager), listener(Host::Authority)];
        let ready = |_: &_, addresses: &[Vec<SocketAddr>]| {
            sender
                .send(addresses[0][0])
                .map_err(|_stopped| std::io::Error::other("the test stopped waiting"))
        };
        run(
            listeners,
            &providers,
            catalog,
            Arc::new(Requests::default()),
            None,
            ready,
        )
    });
    let manager = receiver
        .recv_timeout(STEP_LIMIT)
        .expect("the server reports it's ready");
    Server { manager }
}

/// Sends `GET path` on a connection of its own and returns the status line and body.
fn get(address: SocketAddr, path: &str) -> (String, String) {
    let mut stream = TcpStream::connect(address).expect("the listener accepts");
    stream
        .set_read_timeout(Some(STEP_LIMIT * 2))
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
        .expect("the response is text");
    let (head, body) = response
        .split_once("\r\n\r\n")
        .expect("the response has a header block");
    let status = head.lines().next().unwrap_or_default().to_owned();
    (status, body.to_owned())
}

/// A provider's call fetches from another provider on another listener of the same server, and
/// both calls complete: the first call waiting on the second doesn't stop the server answering it.
#[test]
fn a_provider_call_completes_a_call_to_another_provider_in_the_same_process() {
    let server = start(vec![Arc::new(Manager), Arc::new(Authority::default())]);
    let (status, body) = get(server.manager, "/relay");
    assert_eq!(status, "HTTP/1.1 200 OK", "{body}");
    assert_eq!(body.as_bytes(), Authority::KEYS);
}

/// While a provider call waits on a slow authority, a request for another route on the same
/// listener completes, and the slow call still completes once the authority answers.
#[test]
fn an_unrelated_request_completes_while_the_authority_is_slow() {
    let authority = Arc::new(Authority::default());
    let server = start(vec![
        Arc::new(Manager),
        Arc::clone(&authority) as Arc<dyn Provider>,
    ]);
    let manager = server.manager;
    let slow = thread::spawn(move || get(manager, "/relay-slow"));
    assert!(
        wait_for(|| authority.slow_call_waiting.load(Ordering::SeqCst)),
        "the slow authority call arrives"
    );

    let (status, body) = get(server.manager, "/plain");
    assert_eq!(
        (status.as_str(), body.as_str()),
        ("HTTP/1.1 200 OK", "plain")
    );
    assert!(!slow.is_finished(), "the slow call is still waiting");

    authority.release();
    let (status, body) = slow.join().expect("the slow call's thread finishes");
    assert_eq!(status, "HTTP/1.1 200 OK", "{body}");
    assert_eq!(body.as_bytes(), Authority::KEYS);
}

/// Every one of [`SAMPLES`] plain provider calls, each on a new connection, answers within the
/// [`DESIRABLE`] response time, and the test prints the median, 90th percentile, and slowest.
#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "The test measures the server's real response time, which no injected clock models."
)]
fn a_plain_provider_call_answers_within_the_desirable_response_time() {
    let server = start(vec![Arc::new(Manager), Arc::new(Authority::default())]);
    let mut times: Vec<Duration> = (0..SAMPLES)
        .map(|_| {
            let started = Instant::now();
            let (status, _) = get(server.manager, "/plain");
            let took = started.elapsed();
            assert_eq!(status, "HTTP/1.1 200 OK");
            took
        })
        .collect();
    times.sort_unstable();
    let at = |percent: usize| times[(SAMPLES * percent / 100).min(SAMPLES - 1)];
    let _ = writeln!(
        std::io::stderr(),
        "plain-call-us median {} p90 {} max {}",
        at(50).as_micros(),
        at(90).as_micros(),
        at(100).as_micros()
    );
    assert!(at(100) < DESIRABLE, "slowest plain call took {:?}", at(100));
}

/// A provider that reports each [`Provider::serving`] call it gets.
struct Told(mpsc::Sender<Vec<Host>>);

impl Provider for Told {
    fn routes(&self) -> Vec<Route> {
        Vec::new()
    }

    fn handle(&self, _call: &Call<'_>) -> Response {
        answer(StatusCode::NOT_FOUND, "no route")
    }

    fn serving(&self, hosts: &[Host]) {
        let _ = self.0.send(hosts.to_vec());
    }
}

#[test]
fn a_provider_is_told_once_which_hosts_the_server_serves_before_the_first_request() {
    let (sender, receiver) = mpsc::channel();
    let server = start(vec![Arc::new(Manager), Arc::new(Told(sender))]);

    // The server accepts a connection only after it has told every provider.
    let (status, _) = get(server.manager, "/plain");

    assert_eq!(status, "HTTP/1.1 200 OK");

    assert_eq!(
        receiver.try_iter().collect::<Vec<_>>(),
        [vec![Host::ResourceManager, Host::Authority]]
    );
}
