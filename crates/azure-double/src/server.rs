//! Azure Double's server. It runs each listener it's given on the addresses it's given, usually
//! the loopback address, each serving one host over plain HTTP, one or more hosts that share its
//! port over HTTPS, or one host over a protocol of its provider's own. It serves the portal, the
//! management API, and every provider's routes on them until a stop request, such as Ctrl+C,
//! arrives.

use std::convert::Infallible;
use std::future;
use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::pin::{Pin, pin};
use std::sync::Arc;
use std::task::Poll;
use std::time::Duration;

use azure_double_ambient::ServiceClock;
use azure_double_provider::cloud::CloudProfile;
use azure_double_provider::portal_extension::PortalExtensions;
use azure_double_provider::registry::StreamHandlers;
use azure_double_provider::resources::Resources;
use azure_double_provider::stream::{Connection, StreamHandler};
use azure_double_provider::{Admission, Authorizer, Host, Origins, Peer, Provider};
use hyper::Request;
use hyper::body::Incoming;
use hyper::rt::{Read, Write};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper_util::rt::TokioIo;
use hyper_util::server::graceful::{GracefulShutdown, Watcher};
use socket2::SockRef;
use tokio::net::{TcpListener, TcpSocket, TcpStream};
use tokio::runtime;
use tokio::time;
use tokio_rustls::TlsAcceptor;
use tokio_rustls::rustls::ServerConfig;
use tokio_rustls::server::TlsStream;

mod assets;
#[cfg(test)]
mod dispatch;
mod hosts;
mod manage;
#[cfg(test)]
mod overlap;
mod query;
mod resource_manager;
mod respond;
mod routes;
mod stop;

use azure_double_provider::authority::{normalize_name, target_name};
use hosts::{choose, refused_by};
use respond::Served;
use stop::Stop;

use crate::management::Catalog;
use crate::requests::Requests;

/// Open connections get this long to finish after a stop request. The server then exits anyway,
/// so it stops promptly even when a browser holds a connection open.
const DRAIN_LIMIT: Duration = Duration::from_secs(1);

/// A failed accept, such as one caused by running out of file descriptors, repeats until a
/// connection closes, so the accept loop waits this long instead of spinning.
const ACCEPT_RETRY: Duration = Duration::from_millis(50);

/// A client that hasn't finished the TLS handshake in this time is disconnected, so a stalled
/// client can't hold a connection open without sending a request.
const HANDSHAKE_LIMIT: Duration = Duration::from_secs(10);

/// The connections a socket can queue before the server accepts them, as for the sockets that
/// `std` and tokio bind.
const BACKLOG: u32 = 128;

/// How many ports a listener on more than one address and port 0 tries. The operating system
/// picks a port free on the first address, and another program can hold it on another.
const PORT_ATTEMPTS: usize = 8;

/// The hosts a listener serves, each with the name clients reach it at.
type Hosts = Arc<[(Host, String)]>;

/// The core services every request reaches, whichever listener it arrives on.
pub(crate) struct Services {
    /// The shared service clock used to date Activity Log events.
    pub(crate) service_clock: ServiceClock,
    /// The request log, which records each answered request.
    pub(crate) requests: Arc<Requests>,
    /// The one authorization point. Each provider call receives a gate over it.
    pub(crate) authorizer: Arc<dyn Authorizer>,
    /// The instance's resource index, whose scopes each gate asks about Resource Manager writes.
    pub(crate) resources: Resources,
    /// Resource Manager's checks, which the Resource Manager service offers, for the routes that
    /// declare access. `None` when that service doesn't run.
    pub(crate) admission: Option<Arc<dyn Admission>>,
    /// The handlers of the stream listeners that the running services declare.
    pub(crate) streams: StreamHandlers,
    /// The name of the service each of the first providers belongs to, in the order [`run`]
    /// receives them. The providers past its end, such as the request log, belong to none.
    pub(crate) service_names: Vec<&'static str>,
}

/// One listener the server runs.
pub(crate) struct Listener {
    /// The port, the same on every address. Port 0 lets the operating system pick a free port.
    pub(crate) port: u16,
    /// The addresses it listens on. It needs at least one, and each must be free on `port`.
    pub(crate) addresses: Vec<IpAddr>,
    /// Whether it also listens on `::1`, on the same port, when this machine has that address.
    pub(crate) ipv6_loopback: bool,
    /// Whether a default service without TLS advertises localhost instead of the bound IP.
    pub(crate) localhost_name: bool,
    pub(crate) transport: Transport,
}

/// How clients connect to a listener, and the hosts it serves.
pub(crate) enum Transport {
    /// Plain HTTP for one host, whose origin is `http://<address>:<port>/` for the listener's
    /// first address, as [`advertised_http_name`] writes it.
    Http(Host),
    /// HTTPS for each host in `hosts`, which clients reach at the name given with it and resolve to
    /// one of the listener's addresses. A host can be listed with more than one name; its origin is
    /// `https://<name>:<port>/` for the first. A name may be a wildcard, such as
    /// `*.keys.azure-double.localhost`, for every name one label under it. A listener whose hosts
    /// are all one host answers every request with it. A listener with more chooses by the name
    /// each request targets. `tls` presents an operator's certificate only for the names in
    /// `hosts`. `roots` holds the DER of the installation root that the listener's own certificates
    /// chain to, and of each root an operator named with `--trust-root`, which every provider
    /// trusts when it calls a host with [`Origins::fetch`] or its own client. `certificates` holds
    /// each operator's certificate, DER encoded, with its name, which a provider trusts for that
    /// name.
    Https {
        hosts: Vec<(Host, String)>,
        tls: TlsAcceptor,
        roots: Vec<Vec<u8>>,
        certificates: Vec<(String, Vec<u8>)>,
    },
    /// The protocol of one host's provider, without TLS. The origin is
    /// `<scheme>://<address>:<port>/`, as for [`Transport::Http`]. The provider's
    /// [`StreamHandler`] gets each connection.
    Stream { host: Host, scheme: String },
    /// The protocol of one host's provider, over TLS. The origin is `<scheme>://<name>:<port>/`.
    /// `tls`, `roots`, and `certificates` are as for [`Transport::Https`].
    StreamTls {
        host: Host,
        scheme: String,
        name: String,
        tls: TlsAcceptor,
        roots: Vec<Vec<u8>>,
        certificates: Vec<(String, Vec<u8>)>,
    },
}

/// What the server takes from a [`Transport`] to run its listener.
struct Parts {
    /// The scheme of the listener's origins.
    scheme: String,
    /// Each host, with the name in its origin.
    hosts: Vec<(Host, String)>,
    tls: Option<TlsAcceptor>,
    /// The host of a stream listener, or `None` for an HTTP listener.
    stream: Option<Host>,
}

impl Transport {
    /// The parts of this transport, for a listener whose name without TLS is `plain_name`.
    fn into_parts(self, plain_name: String) -> Parts {
        match self {
            Self::Http(host) => Parts {
                scheme: "http".to_owned(),
                hosts: vec![(host, plain_name)],
                tls: None,
                stream: None,
            },
            Self::Https { hosts, tls, .. } => Parts {
                scheme: "https".to_owned(),
                hosts,
                tls: Some(tls),
                stream: None,
            },
            Self::Stream { host, scheme } => Parts {
                scheme,
                hosts: vec![(host, plain_name)],
                tls: None,
                stream: Some(host),
            },
            Self::StreamTls {
                host,
                scheme,
                name,
                tls,
                ..
            } => Parts {
                scheme,
                hosts: vec![(host, name)],
                tls: Some(tls),
                stream: Some(host),
            },
        }
    }
}

/// The TLS acceptor for HTTPS listeners. Clients that negotiate an application protocol get
/// HTTP/1.1, the only one the server speaks.
pub(crate) fn tls_acceptor(mut config: ServerConfig) -> TlsAcceptor {
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    TlsAcceptor::from(Arc::new(config))
}

/// The TLS acceptor for a stream listener. It selects no application protocol, because the
/// provider's protocol isn't HTTP.
pub(crate) fn stream_tls_acceptor(config: ServerConfig) -> TlsAcceptor {
    TlsAcceptor::from(Arc::new(config))
}

/// Why the server couldn't run.
#[derive(Debug)]
pub(crate) enum Failure {
    /// The listener at index `listener` couldn't listen on `port` at `address`.
    Bind {
        listener: usize,
        address: IpAddr,
        port: u16,
        source: io::Error,
    },
    /// Another error, such as one registering the stop requests or reporting readiness.
    Io(io::Error),
}

impl From<io::Error> for Failure {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

/// Serves the providers' routes, and the portal and the management operations in `catalog` on
/// [`Host::Portal`], on each of `listeners`, until a stop request arrives. Port 0 lets
/// the operating system pick a free port. Before any provider's route is tried, each provider's
/// [`Provider::intercept`] gets a chance to answer the request, such as a fault rule that
/// answers with `429 Too Many Requests`. `services` supplies the request log and the authorizer
/// used by each provider call. `identity_header` is the App Service secret, if enabled. `cloud`
/// is the cloud profile every provider call reads, such as the audiences a token must name.
///
/// Every listener is bound before anything else happens, so when one can't be, nothing has been
/// reported ready. `ready` then receives the origin of each host and, for each listener in the
/// order of `listeners`, the address and port of each socket it's bound to, once the stop requests
/// are registered too, so a client that reads the origins can connect at once. Every provider call
/// receives the same origins.
pub(crate) fn run(
    listeners: Vec<Listener>,
    providers: &[Arc<dyn Provider>],
    catalog: Catalog,
    services: Services,
    identity_header: Option<String>,
    cloud: CloudProfile,
    ready: impl FnOnce(&Origins, &[Vec<SocketAddr>]) -> io::Result<()>,
) -> Result<(), Failure> {
    run_until(
        listeners,
        providers,
        catalog,
        services,
        identity_header,
        cloud,
        ready,
        future::pending(),
    )
}

/// Runs the server as [`run`] does, and also stops it once `until` completes, as a test that runs
/// a server in its own process stops it without a signal.
#[expect(
    clippy::too_many_arguments,
    reason = "run's arguments, and the stop request that replaces a signal"
)]
pub(crate) fn run_until(
    listeners: Vec<Listener>,
    providers: &[Arc<dyn Provider>],
    catalog: Catalog,
    services: Services,
    identity_header: Option<String>,
    cloud: CloudProfile,
    ready: impl FnOnce(&Origins, &[Vec<SocketAddr>]) -> io::Result<()>,
    until: impl Future<Output = ()>,
) -> Result<(), Failure> {
    let runtime = runtime::Builder::new_current_thread()
        .enable_io()
        .enable_time()
        .build()?;
    let result = runtime.block_on(serve(
        listeners,
        providers,
        catalog,
        services,
        identity_header,
        cloud,
        ready,
        until,
    ));
    // Provider calls run on the blocking pool, and dropping the runtime would wait for each one
    // still running, however long it takes.
    runtime.shutdown_timeout(DRAIN_LIMIT);
    result
}

/// What providers add to the portal, gathered once before anything listens. Each provider whose
/// declaration breaks a rule is left out, and its problem is written to `refusals` as one line;
/// the other providers are unaffected. Writing the line is best effort: the refusal stays in the
/// portal descriptor, so startup goes on when `refusals` can't be written.
fn extensions(providers: &[Arc<dyn Provider>], refusals: &mut impl io::Write) -> PortalExtensions {
    let extensions =
        PortalExtensions::gather(providers.iter().filter_map(|provider| provider.portal()));
    for (_, problem) in extensions.refused() {
        let _ = writeln!(
            refusals,
            "The portal leaves out a provider's additions: {problem}"
        );
    }
    extensions
}

/// The distinct roots, each DER encoded, that the listeners with TLS trust: the installation root
/// and each root an operator named.
fn roots(listeners: &[Listener]) -> Vec<Vec<u8>> {
    let mut roots: Vec<Vec<u8>> = Vec::new();
    for listener in listeners {
        if let Transport::Https { roots: added, .. } | Transport::StreamTls { roots: added, .. } =
            &listener.transport
        {
            for root in added {
                if !roots.contains(root) {
                    roots.push(root.clone());
                }
            }
        }
    }
    roots
}

/// The distinct operator's certificates, each DER encoded with its name, that the listeners with
/// TLS present.
fn certificates(listeners: &[Listener]) -> Vec<(String, Vec<u8>)> {
    let mut all: Vec<(String, Vec<u8>)> = Vec::new();
    for listener in listeners {
        if let Transport::Https { certificates, .. } | Transport::StreamTls { certificates, .. } =
            &listener.transport
        {
            for certificate in certificates {
                if !all.contains(certificate) {
                    all.push(certificate.clone());
                }
            }
        }
    }
    all
}

/// A bound socket, what its listener serves, and its TLS acceptor if it uses TLS.
struct Bound {
    socket: TcpListener,
    serves: Serves,
    tls: Option<TlsAcceptor>,
}

impl Bound {
    /// Starts serving a connection this listener accepted from `peer`. `watcher` lets an HTTP
    /// connection drain when the server stops.
    fn spawn(
        &self,
        stream: TcpStream,
        peer: SocketAddr,
        served: &Arc<Served>,
        origins: &Arc<Origins>,
        watcher: Watcher,
    ) {
        match (&self.serves, &self.tls) {
            (Serves::Requests(hosts), None) => {
                tokio::spawn(serve_connection(
                    TokioIo::new(stream),
                    peer,
                    Arc::clone(hosts),
                    None,
                    Arc::clone(served),
                    watcher,
                ));
            }
            (Serves::Requests(hosts), Some(tls)) => {
                tokio::spawn(serve_tls(
                    tls.clone(),
                    stream,
                    peer,
                    Arc::clone(hosts),
                    Arc::clone(served),
                    watcher,
                ));
            }
            (Serves::Stream(host, Some(handler)), tls) => {
                tokio::spawn(serve_stream(
                    tls.clone(),
                    stream,
                    *host,
                    Arc::clone(handler),
                    Arc::clone(origins),
                ));
            }
            (Serves::Stream(_, None), _) => drop(stream),
        }
    }
}

/// What a listener serves on each connection.
#[derive(Clone)]
enum Serves {
    /// HTTP requests for these hosts.
    Requests(Hosts),
    /// The connection itself, which goes to the host's handler. Without one, because the service
    /// that declares the listener doesn't run, the server closes the connection.
    Stream(Host, Option<Arc<dyn StreamHandler>>),
}

/// Waits for the next connection, checking listeners from `first` until a stop request arrives or
/// `until` completes.
async fn accept(
    bound: &[Bound],
    stop: &mut Stop,
    mut until: Pin<&mut impl Future<Output = ()>>,
    first: usize,
) -> Option<(usize, io::Result<(TcpStream, SocketAddr)>)> {
    future::poll_fn(|context| {
        if stop.poll(context).is_ready() || until.as_mut().poll(context).is_ready() {
            return Poll::Ready(None);
        }
        for offset in 0..bound.len() {
            let index = (first + offset) % bound.len();
            if let Poll::Ready(accepted) = bound[index].socket.poll_accept(context) {
                return Poll::Ready(Some((index, accepted)));
            }
        }
        Poll::Pending
    })
    .await
}

#[expect(
    clippy::too_many_arguments,
    reason = "run's arguments, and the stop request that replaces a signal"
)]
async fn serve(
    listeners: Vec<Listener>,
    providers: &[Arc<dyn Provider>],
    catalog: Catalog,
    services: Services,
    identity_header: Option<String>,
    cloud: CloudProfile,
    ready: impl FnOnce(&Origins, &[Vec<SocketAddr>]) -> io::Result<()>,
    until: impl Future<Output = ()>,
) -> Result<(), Failure> {
    let mut until = pin!(until);
    let extensions = extensions(providers, &mut io::stderr().lock());
    let (roots, certificates) = (roots(&listeners), certificates(&listeners));
    let mut bound = Vec::with_capacity(listeners.len());
    let mut addresses = Vec::with_capacity(listeners.len());
    let mut served = Vec::with_capacity(listeners.len());
    let mut hosts_by_listener = Vec::with_capacity(listeners.len());
    for (index, listener) in listeners.into_iter().enumerate() {
        let sockets = bind(index, &listener)?;
        let local = sockets
            .iter()
            .map(TcpListener::local_addr)
            .collect::<io::Result<Vec<_>>>()?;
        let first = local.first().ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "a listener has no address")
        })?;
        let plain_name = advertised_http_name(first.ip(), listener.localhost_name);
        let Parts {
            scheme,
            hosts,
            tls,
            stream,
        } = listener.transport.into_parts(plain_name);
        let reached = reached_from(&local);
        served.extend(
            hosts
                .iter()
                .map(|&(host, ref name)| (host, origin(&scheme, name, first.port()), reached)),
        );
        let hosts: Hosts = hosts.into();
        hosts_by_listener.push(Arc::clone(&hosts));
        let content = match stream {
            Some(host) => Serves::Stream(
                host,
                services
                    .streams
                    .iter()
                    .find(|&&(declared, _)| declared == host)
                    .map(|(_, handler)| Arc::clone(handler)),
            ),
            None => Serves::Requests(hosts),
        };
        for socket in sockets {
            bound.push(Bound {
                socket,
                serves: content.clone(),
                tls: tls.clone(),
            });
        }
        addresses.push(local);
    }
    let mut stop = Stop::register()?;
    let hosts: Vec<Host> = served.iter().map(|&(host, ..)| host).collect();
    let served = Served::new(
        catalog,
        origins(served)
            .with_cloud(cloud)
            .with_roots(roots)
            .with_certificates(certificates),
        providers.to_vec(),
        services,
        identity_header,
        respond::Listening::new(hosts_by_listener, addresses),
        extensions,
    )
    .map_err(|problem| io::Error::new(io::ErrorKind::InvalidInput, problem))?;
    let served = Arc::new(served);
    let origins = Arc::new(served.origins().clone());
    ready(&origins, served.addresses())?;
    // Readiness doesn't wait for work a provider starts here.
    for provider in providers {
        provider.serving(&hosts);
    }
    let connections = GracefulShutdown::new();
    // Each accept starts with a different listener, so a busy one can't starve the others.
    let mut first = 0;
    loop {
        let Some((index, accepted)) = accept(&bound, &mut stop, until.as_mut(), first).await else {
            break;
        };
        first = (first + 1) % bound.len();
        let Ok((stream, peer)) = accepted else {
            time::sleep(ACCEPT_RETRY).await;
            continue;
        };
        bound[index].spawn(stream, peer, &served, &origins, connections.watcher());
    }

    // Closing the listeners first releases the ports while open HTTP connections drain. The
    // connections of stream listeners close when the runtime drops their work.
    drop(bound);
    let _ = time::timeout(DRAIN_LIMIT, connections.shutdown()).await;
    // The server doesn't wait for work a provider goes on with after its handler returns; from
    // here, each dispatch that work starts, or whose latency hold ends, answers 503 without
    // reaching a route.
    served.stop();
    Ok(())
}

/// Binds a listener's sockets: one on each of its addresses, then one on `::1` if it asks for that
/// and this machine has it, all on one port. With port 0, the operating system picks a port that's
/// free on the first address. When another program holds that port on a later address, this tries
/// again with a new port, up to [`PORT_ATTEMPTS`] times.
fn bind(index: usize, listener: &Listener) -> Result<Vec<TcpListener>, Failure> {
    let mut attempt = 1;
    loop {
        let (address, port, source) = match bind_once(listener) {
            Ok(sockets) => return Ok(sockets),
            Err(failure) => failure,
        };
        let chosen = listener.port == 0 && port != 0;
        if !(chosen && source.kind() == io::ErrorKind::AddrInUse && attempt < PORT_ATTEMPTS) {
            return Err(Failure::Bind {
                listener: index,
                address,
                port,
                source,
            });
        }
        attempt += 1;
    }
}

/// One attempt for [`bind`]. An `Err` holds the address and port that couldn't be bound, and why.
fn bind_once(listener: &Listener) -> Result<Vec<TcpListener>, (IpAddr, u16, io::Error)> {
    let mut port = listener.port;
    let mut sockets = Vec::with_capacity(listener.addresses.len() + 1);
    for &address in &listener.addresses {
        let socket = listen(SocketAddr::new(address, port))
            .map_err(move |source| (address, port, source))?;
        port = socket
            .local_addr()
            .map_err(move |source| (address, port, source))?
            .port();
        sockets.push(socket);
    }
    if listener.ipv6_loopback {
        let address = IpAddr::V6(Ipv6Addr::LOCALHOST);
        match listen(SocketAddr::new(address, port)) {
            Ok(socket) => sockets.push(socket),
            // Without `::1`, no client on this machine can connect to it either.
            Err(_) if !has_ipv6_loopback() => {}
            Err(source) => return Err((address, port, source)),
        }
    }
    Ok(sockets)
}

/// Listens on `address`, as tokio's `TcpListener::bind` does, except that an IPv6 socket accepts
/// only IPv6 connections. Linux otherwise lets a socket on `::` take its port on every IPv4
/// address too, so a listener couldn't listen on both `0.0.0.0` and `::`. Windows already accepts
/// only IPv6 connections on an IPv6 socket by default.
fn listen(address: SocketAddr) -> io::Result<TcpListener> {
    let socket = match address {
        SocketAddr::V4(_) => TcpSocket::new_v4()?,
        SocketAddr::V6(_) => {
            let socket = TcpSocket::new_v6()?;
            SockRef::from(&socket).set_only_v6(true)?;
            socket
        }
    };
    // Lets the server start again at once on a port whose old connections are still closing. On
    // Windows the same option would let another program take a port in use, so tokio leaves it
    // off there too.
    #[cfg(not(windows))]
    socket.set_reuseaddr(true)?;
    socket.bind(address)?;
    socket.listen(BACKLOG)
}

/// Whether this machine has the IPv6 loopback address, `::1`. A machine or container with IPv6
/// turned off doesn't.
fn has_ipv6_loopback() -> bool {
    std::net::TcpListener::bind((Ipv6Addr::LOCALHOST, 0)).is_ok()
}

/// The address at which a client on this machine reaches a listener bound to `address`. An
/// unspecified address, such as `0.0.0.0`, includes its family's loopback address, which every
/// client on this machine reaches, so it's reached there.
pub(crate) fn reached_at(address: IpAddr) -> IpAddr {
    match address {
        IpAddr::V4(address) if address.is_unspecified() => IpAddr::V4(Ipv4Addr::LOCALHOST),
        IpAddr::V6(address) if address.is_unspecified() => IpAddr::V6(Ipv6Addr::LOCALHOST),
        address => address,
    }
}

/// The origins of the running hosts from each name a listener serves for a host, in order, with
/// its origin and the address a client reaches the listener at. A host's first name gives its
/// origin and its address; any other name it serves is an alias of it.
fn origins(served: Vec<(Host, String, IpAddr)>) -> Origins {
    let mut origins: Vec<(Host, String)> = Vec::with_capacity(served.len());
    let mut aliases = Vec::new();
    let mut reached = Vec::with_capacity(served.len());
    for (host, origin, address) in served {
        if origins.iter().any(|&(running, _)| running == host) {
            aliases.push((host, origin));
        } else {
            origins.push((host, origin));
            reached.push((host, address));
        }
    }
    Origins::new(origins)
        .with_aliases(aliases)
        .with_addresses(reached)
}

/// The address at which a client on this machine reaches a listener bound to the addresses
/// `local`: the first loopback address, or else the first reported bound address. A listener
/// always has an address; with none, this gives `127.0.0.1`.
fn reached_from(local: &[SocketAddr]) -> IpAddr {
    let mut reached = local.iter().map(|address| reached_at(address.ip()));
    let first = reached.next().unwrap_or(IpAddr::V4(Ipv4Addr::LOCALHOST));
    if first.is_loopback() {
        first
    } else {
        reached.find(IpAddr::is_loopback).unwrap_or(first)
    }
}

/// The name in the origin of a plain-HTTP listener bound to `address`. An unspecified address,
/// such as `0.0.0.0`, includes its family's loopback address, which every client on this machine
/// reaches, so the origin names that. An IPv6 address is in brackets, as a URL writes it.
pub(crate) fn advertised_http_name(address: IpAddr, localhost_name: bool) -> String {
    if localhost_name {
        "localhost".to_owned()
    } else {
        http_name(address)
    }
}

fn http_name(address: IpAddr) -> String {
    match address {
        IpAddr::V4(address) if address.is_unspecified() => Ipv4Addr::LOCALHOST.to_string(),
        IpAddr::V4(address) => address.to_string(),
        IpAddr::V6(address) if address.is_unspecified() => format!("[{}]", Ipv6Addr::LOCALHOST),
        IpAddr::V6(address) => format!("[{address}]"),
    }
}

/// Writes the origin `<scheme>://<name>:<port>/`. It leaves out the port when it's the scheme's
/// default, 80 for `http` or 443 for `https`, as URL parsers do when they write a URL back out.
/// They know no default for a stream listener's scheme, so its origin always has the port.
fn origin(scheme: &str, name: &str, port: u16) -> String {
    if matches!((scheme, port), ("http", 80) | ("https", 443)) {
        format!("{scheme}://{name}/")
    } else {
        format!("{scheme}://{name}:{port}/")
    }
}

/// Completes a TLS handshake, then serves HTTP/1.1 over it for the server name the client sent.
async fn serve_tls(
    tls: TlsAcceptor,
    stream: TcpStream,
    peer: SocketAddr,
    hosts: Hosts,
    served: Arc<Served>,
    watcher: Watcher,
) {
    if let Some((stream, server_name)) = handshake(&tls, stream).await {
        serve_connection(
            TokioIo::new(stream),
            peer,
            hosts,
            server_name,
            served,
            watcher,
        )
        .await;
    }
}

/// Completes a TLS handshake, and returns the decrypted stream and the server name the client
/// sent. A handshake that fails or stalls gives `None` and affects only its own connection.
async fn handshake(
    tls: &TlsAcceptor,
    stream: TcpStream,
) -> Option<(TlsStream<TcpStream>, Option<String>)> {
    let stream = time::timeout(HANDSHAKE_LIMIT, tls.accept(stream))
        .await
        .ok()?
        .ok()?;
    let server_name = stream.get_ref().1.server_name().map(normalize_name);
    Some((stream, server_name))
}

/// Gives a stream listener's connection to its provider, after the TLS handshake if the listener
/// uses TLS, until the provider is done with it.
async fn serve_stream(
    tls: Option<TlsAcceptor>,
    stream: TcpStream,
    host: Host,
    handler: Arc<dyn StreamHandler>,
    origins: Arc<Origins>,
) {
    let connection = match tls {
        None => Connection::new(host, Box::new(stream), None, origins),
        Some(tls) => {
            let Some((stream, server_name)) = handshake(&tls, stream).await else {
                return;
            };
            Connection::new(host, Box::new(stream), server_name, origins)
        }
    };
    handler.serve(connection).await;
}

/// Serves HTTP/1.1 on one connection until it closes or the server stops. Each request goes to
/// the host [`choose`] picks from `hosts`, or gets 421 (Misdirected Request) when the connection
/// can't serve the name it targets.
///
/// The connection is any byte stream, so a listener that adds TLS hands over the stream its
/// handshake produces, with the server name the client sent, and requests are answered the same
/// way on every listener. Each request carries `peer`, the address the connection comes from.
async fn serve_connection<I>(
    io: I,
    peer: SocketAddr,
    hosts: Hosts,
    server_name: Option<String>,
    served: Arc<Served>,
    watcher: Watcher,
) where
    I: Read + Write + Unpin + Send + 'static,
{
    let service = service_fn(move |mut request: Request<Incoming>| {
        request.extensions_mut().insert(Peer(peer));
        let served = Arc::clone(&served);
        let target = target_name(&request);
        let host = choose(&hosts, server_name.as_deref(), target.as_deref())
            .ok_or_else(|| refused_by(&hosts, server_name.as_deref()));
        async move {
            Ok::<_, Infallible>(match host {
                Ok(host) => served.respond(host, request).await,
                Err(refused) => served.misdirected(refused, request).await,
            })
        }
    });
    let connection = http1::Builder::new().serve_connection(io, service);
    // A client that disconnects mid-request affects only its own connection.
    let _ = watcher.watch(connection).await;
}

#[cfg(test)]
mod tests {
    use std::io;
    use std::net::{Ipv4Addr, Ipv6Addr};

    use std::sync::Arc;

    use azure_double_provider::portal_extension::{HeaderAction, PortalExtension};
    use azure_double_provider::{Call, Provider, Response, Route};

    use super::{extensions, http_name, origin};

    /// A provider that adds a header action whose module isn't among its files.
    struct Broken;

    impl Provider for Broken {
        fn routes(&self) -> Vec<Route> {
            Vec::new()
        }

        fn handle(&self, _call: &Call<'_>) -> Response {
            unreachable!("the provider has no routes")
        }

        fn portal(&self) -> Option<(&'static str, PortalExtension)> {
            Some((
                "broken",
                PortalExtension {
                    title: "Broken",
                    summary: "A provider whose header action has no module file.",
                    resource_views: &[],
                    header: Some(HeaderAction {
                        id: "open",
                        label: "Open",
                        module: "open.js",
                    }),
                    pages: &[],
                    search: &[],
                    files: &[],
                },
            ))
        }
    }

    #[test]
    fn a_refused_portal_declaration_is_reported_and_left_out() {
        let providers: Vec<Arc<dyn Provider>> = vec![Arc::new(Broken)];
        let mut refusals = Vec::new();
        let gathered = extensions(&providers, &mut refusals);
        assert_eq!(gathered.providers().count(), 0);
        let refusals = String::from_utf8(refusals).expect("the refusal is text");
        assert_eq!(refusals.lines().count(), 1, "{refusals}");
        assert!(
            refusals.starts_with("The portal leaves out a provider's additions: broken: "),
            "{refusals}"
        );
        assert!(refusals.contains("open.js"), "{refusals}");
    }

    /// A diagnostic stream that refuses every write, as a closed standard error does.
    struct Closed;

    impl io::Write for Closed {
        fn write(&mut self, _buf: &[u8]) -> io::Result<usize> {
            Err(io::ErrorKind::BrokenPipe.into())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_refusal_that_cannot_be_written_still_leaves_the_provider_out() {
        let providers: Vec<Arc<dyn Provider>> = vec![Arc::new(Broken)];
        let gathered = extensions(&providers, &mut Closed);
        assert_eq!(gathered.providers().count(), 0);
        assert_eq!(gathered.refused().count(), 1);
    }

    #[test]
    fn a_plain_http_origin_names_an_address_clients_on_this_machine_reach() {
        assert_eq!(http_name(Ipv4Addr::LOCALHOST.into()), "127.0.0.1");
        assert_eq!(http_name(Ipv4Addr::new(127, 0, 0, 2).into()), "127.0.0.2");
        assert_eq!(http_name(Ipv4Addr::new(10, 1, 2, 3).into()), "10.1.2.3");
        // Every address includes loopback, which every client on this machine reaches.
        assert_eq!(http_name(Ipv4Addr::UNSPECIFIED.into()), "127.0.0.1");
        assert_eq!(http_name(Ipv6Addr::UNSPECIFIED.into()), "[::1]");
        // A URL writes an IPv6 address in brackets (RFC 3986, section 3.2.2).
        assert_eq!(http_name(Ipv6Addr::LOCALHOST.into()), "[::1]");
        let unique_local = Ipv6Addr::new(0xfd00, 0, 0, 0, 0, 0, 0, 1);
        assert_eq!(http_name(unique_local.into()), "[fd00::1]");
    }

    #[test]
    fn origins_end_in_a_slash_and_leave_out_the_default_port() {
        assert_eq!(origin("http", "127.0.0.1", 7401), "http://127.0.0.1:7401/");
        assert_eq!(origin("http", "127.0.0.1", 443), "http://127.0.0.1:443/");
        assert_eq!(origin("http", "127.0.0.1", 80), "http://127.0.0.1/");
        assert_eq!(
            origin("https", "localhost", 18443),
            "https://localhost:18443/"
        );
        assert_eq!(
            origin("https", "graph.microsoft.com", 443),
            "https://graph.microsoft.com/"
        );
        assert_eq!(
            origin("https", "*.keys.azure-double.localhost", 443),
            "https://*.keys.azure-double.localhost/"
        );
        assert_eq!(origin("https", "localhost", 80), "https://localhost:80/");
        assert_eq!(origin("amqp", "localhost", 80), "amqp://localhost:80/");
        assert_eq!(origin("amqps", "localhost", 443), "amqps://localhost:443/");
    }
}
