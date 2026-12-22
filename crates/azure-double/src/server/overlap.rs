//! Provider calls that arrive together run together: a call that waits, as a call that fetches
//! from another host does, doesn't hold up calls on other connections.

use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::Duration;

use azure_double_ambient::ServiceClock;
use azure_double_provider::cloud::CloudProfile;
use azure_double_provider::http::Method;
use azure_double_provider::{Bytes, Call, Host, Provider, Response, Route, Standard};

use super::{Listener, Services, Transport, run};
use crate::management::Catalog;
use crate::requests::Requests;

/// How many calls the test sends at once.
const CALLS: usize = 4;

/// How long a call waits for the others before it answers alone.
const WAIT_LIMIT: Duration = Duration::from_secs(3);

/// How often a waiting call looks again.
const LOOK: Duration = Duration::from_millis(10);

/// A provider whose one route waits until [`CALLS`] calls have arrived, and answers `together`
/// if they arrived while it waited or `alone` if [`WAIT_LIMIT`] passed first. A call that arrives
/// while another waits can only have run at the same time as it.
#[derive(Default)]
struct Gathering {
    arrived: AtomicUsize,
}

impl Provider for Gathering {
    fn routes(&self) -> Vec<Route> {
        vec![Route {
            id: "gather",
            host: Host::ResourceManager,
            method: Method::GET,
            path: "/gather",
            operation: None,
        }]
    }

    fn handle(&self, _call: &Call<'_>) -> Response {
        self.arrived.fetch_add(1, Ordering::SeqCst);
        let looks = WAIT_LIMIT.as_millis() / LOOK.as_millis();
        let together = (0..looks).any(|_| {
            if self.arrived.load(Ordering::SeqCst) >= CALLS {
                return true;
            }
            thread::sleep(LOOK);
            false
        });
        let answer = if together { "together" } else { "alone" };
        Response::new(Bytes::from_static(answer.as_bytes()))
    }
}

/// Starts the server with the gathering provider on a plain-HTTP Resource Manager listener, on a
/// thread of its own that the test leaves running, and returns the listener's address.
fn start() -> SocketAddr {
    let providers: Vec<Arc<dyn Provider>> = vec![Arc::new(Gathering::default())];
    let catalog = Catalog::new(&providers).expect("the provider declares no operations");
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let listeners = vec![Listener {
            port: 0,
            addresses: vec![IpAddr::V4(Ipv4Addr::LOCALHOST)],
            ipv6_loopback: false,
            localhost_name: false,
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
                service_clock: ServiceClock::new(),
                requests: Arc::new(Requests::default()),
                authorizer: Arc::new(Standard),
                resources: azure_double_provider::resources::Resources::default(),
                admission: None,
                streams: Vec::new(),
                service_names: Vec::new(),
            },
            None,
            CloudProfile::public(),
            ready,
        )
    });
    receiver
        .recv_timeout(Duration::from_secs(10))
        .expect("the server reports it's ready")
}

/// Sends `GET /gather` on a connection of its own and returns the body.
fn gather(address: SocketAddr) -> String {
    let mut stream = TcpStream::connect(address).expect("the listener accepts");
    stream
        .set_read_timeout(Some(
            WAIT_LIMIT * u32::try_from(CALLS + 1).expect("a few calls"),
        ))
        .expect("the timeout is valid");
    stream
        .write_all(
            format!("GET /gather HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\n\r\n")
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
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    body.to_owned()
}

/// Calls on separate connections run at the same time, so each sees the others arrive. On a
/// server that ran one call at a time, each would wait out [`WAIT_LIMIT`] and answer alone.
#[test]
fn provider_calls_on_separate_connections_run_at_the_same_time() {
    let address = start();
    let answers: Vec<String> = (0..CALLS)
        .map(|_| thread::spawn(move || gather(address)))
        .collect::<Vec<_>>()
        .into_iter()
        .map(|call| call.join().expect("the call's thread finishes"))
        .collect();
    assert_eq!(answers, vec!["together"; CALLS]);
}
