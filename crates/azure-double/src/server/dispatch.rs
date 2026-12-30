//! How the server dispatches a provider call: a provider can call another provider in the same
//! process, a slow provider doesn't hold up unrelated requests, a plain call stays within the
//! response time the values set, and a declared body limit never goes below the default.

use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use azure_double_ambient::ServiceClock;
use azure_double_provider::cloud::CloudProfile;
use azure_double_provider::http::{Method, StatusCode};
use azure_double_provider::routes::RouteId;
use azure_double_provider::{
    Ask, Authorizer, BODY_LIMIT, Bytes, Call, Decision, Host, Plane, Principal, Provider, Reason,
    Refusal, Response, Route, Stage, Standard, Verdict, routes,
};

use super::{Listener, Services, Transport, run};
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

routes! {
    /// A request for the signing keys of [`Authority`].
    enum AuthorityRoute on Authority {
        #[route(GET, "/keys")]
        Keys = "keys",
        #[route(GET, "/slow-keys")]
        SlowKeys = "slow-keys",
    }
}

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
        AuthorityRoute::routes()
    }

    fn handle(&self, call: &Call<'_>) -> Response {
        match AuthorityRoute::of(call).expect("one of the authority's routes") {
            AuthorityRoute::Keys => {}
            AuthorityRoute::SlowKeys => {
                self.slow_call_waiting.store(true, Ordering::SeqCst);
                if !wait_for(|| self.released.load(Ordering::SeqCst)) {
                    return answer(StatusCode::GATEWAY_TIMEOUT, "never released");
                }
            }
        }
        Response::new(Bytes::from_static(Self::KEYS))
    }
}

routes! {
    /// A request that [`Manager`] answers.
    enum ManagerRoute on ResourceManager {
        #[route(GET, "/relay")]
        Relay = "relay",
        #[route(GET, "/relay-slow")]
        RelaySlow = "relay-slow",
        #[route(GET, "/plain")]
        Plain = "plain",
    }
}

/// A Resource Manager stand-in: `GET /relay` and `GET /relay-slow` fetch the authority's keys from
/// its own listener with `Origins::fetch` and answer with them, as a provider fetches signing keys
/// to check a token; `GET /plain` answers at once.
struct Manager;

impl Provider for Manager {
    fn routes(&self) -> Vec<Route> {
        ManagerRoute::routes()
    }

    fn handle(&self, call: &Call<'_>) -> Response {
        let path = match ManagerRoute::of(call).expect("one of the manager's routes") {
            ManagerRoute::Relay => "keys",
            ManagerRoute::RelaySlow => "slow-keys",
            ManagerRoute::Plain => return answer(StatusCode::OK, "plain"),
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

routes! {
    /// A request that [`Guarded`] answers.
    enum GuardedRoute on ResourceManager {
        #[route(GET, "/guarded")]
        Guarded = "guarded",
        #[route(GET, "/fresh")]
        Fresh = "fresh",
    }
}

/// A Resource Manager stand-in that asks the authorization point: `GET /guarded` hands the point
/// a refusal that the point may override, and answers as its decision says; `GET /fresh` says
/// whether the call's gate already holds an override before anything asked it.
struct Guarded;

impl Provider for Guarded {
    fn routes(&self) -> Vec<Route> {
        GuardedRoute::routes()
    }

    fn handle(&self, call: &Call<'_>) -> Response {
        match GuardedRoute::of(call).expect("one of the guarded routes") {
            GuardedRoute::Guarded => {}
            GuardedRoute::Fresh => {
                return answer(StatusCode::OK, &call.gate.overridden().to_string());
            }
        }
        let refusal = Refusal {
            response: answer(StatusCode::UNAUTHORIZED, "refused"),
            stage: Stage::Authentication,
            accept_all: Some(Principal::accept_all(None)),
        };
        let decision = call.gate.decide(Ask {
            plane: Plane::Control,
            host: Host::ResourceManager,
            request: call.request,
            action: "guarded",
            scope: call.request.uri().path(),
            verdict: Verdict::Refused(refusal),
        });
        match decision {
            Decision::Allow { principal, .. } => answer(StatusCode::OK, &principal.object_id),
            Decision::Deny { response, .. } => response,
        }
    }
}

routes! {
    /// A request that [`Small`] answers.
    enum SmallRoute on ResourceManager {
        #[route(GET, "/small")]
        Small = "small",
    }
}

/// A provider that declares a body limit of 0 for its one route, `GET /small`.
struct Small;

impl Provider for Small {
    fn routes(&self) -> Vec<Route> {
        SmallRoute::routes()
    }

    fn handle(&self, call: &Call<'_>) -> Response {
        answer(StatusCode::OK, &call.request.body().len().to_string())
    }

    fn body_limit(&self, _route: RouteId) -> usize {
        0
    }
}

/// A provider that declares one route, `GET` at this path.
struct Declared(&'static str);

impl Provider for Declared {
    #[expect(
        clippy::disallowed_methods,
        reason = "`routes!` takes only a path that is known when the test compiles"
    )]
    fn routes(&self) -> Vec<Route> {
        let host = Host::ResourceManager;
        vec![Route::new("declared", host, Method::GET, self.0, None)]
    }

    fn handle(&self, _call: &Call<'_>) -> Response {
        Response::new(Bytes::new())
    }
}

/// An authorization point that lets through every request a provider refused and offered an
/// identity for, as the provider's refusal says, and applies the provider's verdict otherwise.
#[derive(Debug)]
struct Overrides;

impl Authorizer for Overrides {
    fn decide(&self, ask: Ask<'_>) -> Decision {
        match ask.verdict {
            Verdict::Refused(Refusal {
                stage,
                accept_all: Some(principal),
                ..
            }) => Decision::Allow {
                principal,
                reason: Reason::AcceptAll { overridden: stage },
            },
            Verdict::Refused(refusal) => Decision::Deny {
                response: refusal.response,
                reason: Reason::Provider,
            },
            Verdict::Accepted(principal) => Decision::Allow {
                principal,
                reason: Reason::Provider,
            },
        }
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
    start_with(providers, Arc::new(Standard))
}

/// Starts the server as [`start`] does, with `authorizer` as its authorization point.
fn start_with(providers: Vec<Arc<dyn Provider>>, authorizer: Arc<dyn Authorizer>) -> Server {
    try_start(providers, authorizer).expect("the server starts")
}

/// Starts the server as [`start_with`] does, or returns the failure that stopped it before it was
/// ready.
fn try_start(
    providers: Vec<Arc<dyn Provider>>,
    authorizer: Arc<dyn Authorizer>,
) -> Result<Server, String> {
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
                .send(Ok(addresses[0][0]))
                .map_err(|_stopped| std::io::Error::other("the test stopped waiting"))
        };
        let stopped = run(
            listeners,
            &providers,
            catalog,
            Services {
                service_clock: ServiceClock::new(),
                requests: Arc::new(Requests::default()),
                authorizer,
                resources: azure_double_provider::resources::Resources::default(),
                admission: None,
                streams: Vec::new(),
                service_names: Vec::new(),
            },
            None,
            CloudProfile::public(),
            ready,
        );
        if let Err(failure) = stopped {
            let _ = sender.send(Err(format!("{failure:?}")));
        }
    });
    let manager = receiver
        .recv_timeout(STEP_LIMIT)
        .expect("the server reports it's ready or can't run")?;
    Ok(Server { manager })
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

/// A route whose path the router can't match stops the server before it's ready, with a message
/// that names the path, so the route can't go unanswered.
#[test]
fn a_path_that_the_router_cannot_match_stops_the_server() {
    for (path, problem) in [
        (
            "/a({first})/b({second})/c({third})",
            "The path '/a({first})/b({second})/c({third})' has more than two captures with literal text next to them",
        ),
        ("//", "The router can't match the path '//'."),
    ] {
        let Err(failure) = try_start(vec![Arc::new(Declared(path))], Arc::new(Standard)) else {
            panic!("the server started with '{path}'");
        };

        let problem =
            format!("Azure Double can't serve the routes on the resourceManager host: {problem}");
        assert!(failure.contains(&problem), "{failure}");
    }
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

/// A provider that declares less than the default body limit still receives a body of up to the
/// default, and a larger one gets 413.
#[test]
fn a_declared_body_limit_below_the_default_counts_as_the_default() {
    let server = start(vec![Arc::new(Small)]);
    let send = |length: usize| {
        let mut stream = TcpStream::connect(server.manager).expect("the listener accepts");
        stream
            .set_read_timeout(Some(STEP_LIMIT))
            .expect("the timeout is valid");
        let head = format!(
            "GET /small HTTP/1.1\r\nHost: {}\r\nContent-Length: {length}\r\n\
             Connection: close\r\n\r\n",
            server.manager
        );
        stream.write_all(head.as_bytes()).expect("the head is sent");
        stream
            .write_all(&vec![b'x'; length])
            .expect("the body is sent");
        let mut response = String::new();
        stream
            .read_to_string(&mut response)
            .expect("the response is text");
        response
    };

    let response = send(BODY_LIMIT);
    assert!(response.starts_with("HTTP/1.1 200 "), "{response}");
    assert!(response.ends_with(&BODY_LIMIT.to_string()), "{response}");
    let response = send(BODY_LIMIT + 1);
    assert!(response.starts_with("HTTP/1.1 413 "), "{response}");
}

/// The server gives each provider call a gate over the instance's authorization point. The
/// standard point returns the provider's refusal as the provider wrote it, an overriding point
/// lets the same request through as the identity the provider offered, and the override belongs
/// to its own request, because the next call's gate is new.
#[test]
fn each_provider_call_gets_a_gate_over_the_instances_authorizer() {
    let standard = start(vec![Arc::new(Guarded)]);
    let (status, body) = get(standard.manager, "/guarded");
    assert_eq!(
        (status.as_str(), body.as_str()),
        ("HTTP/1.1 401 Unauthorized", "refused")
    );

    let overriding = start_with(vec![Arc::new(Guarded)], Arc::new(Overrides));
    let (status, body) = get(overriding.manager, "/guarded");
    assert_eq!(status, "HTTP/1.1 200 OK", "{body}");
    assert_eq!(body, Principal::accept_all(None).object_id);
    let (status, body) = get(overriding.manager, "/fresh");
    assert_eq!(status, "HTTP/1.1 200 OK", "{body}");
    assert_eq!(body, "false", "a gate belongs to one request");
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
