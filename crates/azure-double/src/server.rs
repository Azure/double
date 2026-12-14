//! Azure Double's server. It runs each listener it's given on the addresses it's given, usually
//! the loopback address, each serving one host over plain HTTP, or one or more hosts that share
//! its port over HTTPS, and serves the portal, the management API, and every provider's routes on
//! them until a stop request, such as Ctrl+C, arrives.

use std::convert::Infallible;
use std::future;
use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;
use std::task::Poll;
use std::time::Duration;

use azure_double_provider::{Authorizer, Host, Origins, Provider};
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

mod assets;
#[cfg(test)]
mod dispatch;
mod hosts;
mod manage;
#[cfg(test)]
mod observed;
#[cfg(test)]
mod overlap;
mod pending;
mod query;
mod respond;
mod routes;
mod stop;

use hosts::{choose, normalize, refused_by, target_name};
use pending::Pending;
pub(crate) use respond::BODY_LIMIT;
use respond::Served;
use routes::Routes;
use stop::Stop;

use crate::faults::Faults;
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
    /// The fault rules, which answer a matching request before any provider route does.
    pub(crate) faults: Arc<Faults>,
    /// The request log, which records each answered request.
    pub(crate) requests: Arc<Requests>,
    /// The one authorization point. Each provider call receives a gate over it.
    pub(crate) authorizer: Arc<dyn Authorizer>,
}

/// One listener the server runs.
pub(crate) struct Listener {
    /// The port, the same on every address. Port 0 lets the operating system pick a free port.
    pub(crate) port: u16,
    /// The addresses it listens on. It needs at least one, and each must be free on `port`.
    pub(crate) addresses: Vec<IpAddr>,
    /// Whether it also listens on `::1`, on the same port, when this machine has that address.
    pub(crate) ipv6_loopback: bool,
    pub(crate) transport: Transport,
}

/// How clients connect to a listener, and the hosts it serves.
pub(crate) enum Transport {
    /// Plain HTTP for one host, whose origin is `http://<address>:<port>/` for the listener's
    /// first address, as [`http_name`] writes it.
    Http(Host),
    /// HTTPS for each host in `hosts`, which clients reach at the name given with it and resolve
    /// to one of the listener's addresses. A host can be listed with more than one name; its
    /// origin is `https://<name>:<port>/` for the first. A name may be a wildcard, such as
    /// `*.vault.azure.net`, for every name one label under it. A listener whose hosts are all one
    /// host answers every request with it. A listener with more chooses by the name each request
    /// targets. `tls` presents an operator's certificate only for the names in `hosts`. `roots`
    /// holds the DER of the installation root that the listener's own certificates chain to, and of
    /// each root an operator added after a certificate, which every provider trusts when it calls a
    /// host with [`Origins::fetch`] or its own client. `certificates` holds each
    /// operator's certificate, DER encoded, with its name, which a provider trusts for that name.
    Https {
        hosts: Vec<(Host, String)>,
        tls: TlsAcceptor,
        roots: Vec<Vec<u8>>,
        certificates: Vec<(String, Vec<u8>)>,
    },
}

/// The TLS acceptor for HTTPS listeners. Clients that negotiate an application protocol get
/// HTTP/1.1, the only one the server speaks.
pub(crate) fn tls_acceptor(mut config: ServerConfig) -> TlsAcceptor {
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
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
/// [`Host::Portal`], on each of `listeners`, until a stop request arrives. The fault rules in
/// `services` answer matching requests before any provider route does, each answered request is
/// recorded in its request log, and each provider call receives a gate over its authorizer.
/// `identity_header` is the App Service secret that the managed identity listener checks, or
/// `None` when it isn't running.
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
    ready: impl FnOnce(&Origins, &[Vec<SocketAddr>]) -> io::Result<()>,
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
        ready,
    ));
    // Provider calls run on the blocking pool, and dropping the runtime would wait for each one
    // still running, however long it takes.
    runtime.shutdown_timeout(DRAIN_LIMIT);
    result
}

/// The distinct roots, each DER encoded, that the HTTPS listeners trust: the installation root and
/// each root an operator added.
fn roots(listeners: &[Listener]) -> Vec<Vec<u8>> {
    let mut roots: Vec<Vec<u8>> = Vec::new();
    for listener in listeners {
        if let Transport::Https { roots: added, .. } = &listener.transport {
            for root in added {
                if !roots.contains(root) {
                    roots.push(root.clone());
                }
            }
        }
    }
    roots
}

/// The distinct operator's certificates, each DER encoded with its name, that the HTTPS listeners
/// present.
fn certificates(listeners: &[Listener]) -> Vec<(String, Vec<u8>)> {
    let mut all: Vec<(String, Vec<u8>)> = Vec::new();
    for listener in listeners {
        if let Transport::Https { certificates, .. } = &listener.transport {
            for certificate in certificates {
                if !all.contains(certificate) {
                    all.push(certificate.clone());
                }
            }
        }
    }
    all
}

/// A bound socket, the hosts its listener serves, and its TLS acceptor if it serves HTTPS.
struct Bound {
    socket: TcpListener,
    hosts: Hosts,
    tls: Option<TlsAcceptor>,
}

async fn serve(
    listeners: Vec<Listener>,
    providers: &[Arc<dyn Provider>],
    catalog: Catalog,
    services: Services,
    identity_header: Option<String>,
    ready: impl FnOnce(&Origins, &[Vec<SocketAddr>]) -> io::Result<()>,
) -> Result<(), Failure> {
    let roots = roots(&listeners);
    let certificates = certificates(&listeners);
    let mut bound = Vec::with_capacity(listeners.len());
    let mut addresses = Vec::with_capacity(listeners.len());
    let mut origins = Vec::with_capacity(listeners.len());
    let mut reached = Vec::with_capacity(listeners.len());
    for (index, listener) in listeners.into_iter().enumerate() {
        let sockets = bind(index, &listener)?;
        let local = sockets
            .iter()
            .map(TcpListener::local_addr)
            .collect::<io::Result<Vec<_>>>()?;
        let Some(first) = local.first() else {
            return Err(
                io::Error::new(io::ErrorKind::InvalidInput, "a listener has no address").into(),
            );
        };
        let (scheme, hosts, tls) = match listener.transport {
            Transport::Http(host) => ("http", vec![(host, http_name(first.ip()))], None),
            Transport::Https { hosts, tls, .. } => ("https", hosts, Some(tls)),
        };
        for (host, name) in &hosts {
            if !origins.iter().any(|(running, _)| running == host) {
                origins.push((*host, origin(scheme, name, first.port())));
                reached.push((*host, reached_from(&local)));
            }
        }
        let hosts: Hosts = hosts.into();
        for socket in sockets {
            bound.push(Bound {
                socket,
                hosts: Arc::clone(&hosts),
                tls: tls.clone(),
            });
        }
        addresses.push(local);
    }
    let mut stop = Stop::register()?;
    let served = Arc::new(Served::new(
        Routes::new(providers),
        catalog,
        Origins::new(origins)
            .with_addresses(reached)
            .with_roots(roots)
            .with_certificates(certificates),
        services,
        identity_header,
    ));
    ready(served.origins(), &addresses)?;
    let connections = GracefulShutdown::new();
    // Each accept starts with a different listener, so a busy one can't starve the others.
    let mut first = 0;
    loop {
        let accepted = future::poll_fn(|context| {
            if stop.poll(context).is_ready() {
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
        .await;
        let Some((index, accepted)) = accepted else {
            break;
        };
        first = (first + 1) % bound.len();
        let listener = &bound[index];
        let hosts = Arc::clone(&listener.hosts);
        let served = Arc::clone(&served);
        match (accepted, &listener.tls) {
            (Ok((stream, _)), None) => {
                tokio::spawn(serve_connection(
                    TokioIo::new(stream),
                    hosts,
                    None,
                    served,
                    connections.watcher(),
                ));
            }
            (Ok((stream, _)), Some(tls)) => {
                tokio::spawn(serve_tls(
                    tls.clone(),
                    stream,
                    hosts,
                    served,
                    connections.watcher(),
                ));
            }
            (Err(_), _) => time::sleep(ACCEPT_RETRY).await,
        }
    }

    // Closing the listeners first releases the ports while open connections drain.
    drop(bound);
    let _ = time::timeout(DRAIN_LIMIT, connections.shutdown()).await;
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
fn reached_at(address: IpAddr) -> IpAddr {
    match address {
        IpAddr::V4(address) if address.is_unspecified() => IpAddr::V4(Ipv4Addr::LOCALHOST),
        IpAddr::V6(address) if address.is_unspecified() => IpAddr::V6(Ipv6Addr::LOCALHOST),
        address => address,
    }
}

/// The address at which a client on this machine reaches a listener bound to the addresses
/// `local`, for a hosts file entry: the first one [reached at](reached_at) a loopback address,
/// since `azure-double hosts` writes only loopback addresses, or else the first one. A listener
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

/// The name in the origin of a plain-HTTP listener bound to `address`: the address it's
/// [reached at](reached_at). An IPv6 address is in brackets, as a URL writes it.
pub(crate) fn http_name(address: IpAddr) -> String {
    match reached_at(address) {
        IpAddr::V4(address) => address.to_string(),
        IpAddr::V6(address) => format!("[{address}]"),
    }
}

/// Writes the origin `<scheme>://<name>:<port>/`. It leaves out the port when it's the scheme's
/// default, 80 for `http` or 443 for `https`, as URL parsers do when they write a URL back out.
fn origin(scheme: &str, name: &str, port: u16) -> String {
    let default = if scheme == "https" { 443 } else { 80 };
    if port == default {
        format!("{scheme}://{name}/")
    } else {
        format!("{scheme}://{name}:{port}/")
    }
}

/// Completes a TLS handshake, then serves HTTP/1.1 over it for the server name the client sent.
async fn serve_tls(
    tls: TlsAcceptor,
    stream: TcpStream,
    hosts: Hosts,
    served: Arc<Served>,
    watcher: Watcher,
) {
    // A handshake that fails or stalls affects only its own connection.
    let Ok(Ok(stream)) = time::timeout(HANDSHAKE_LIMIT, tls.accept(stream)).await else {
        return;
    };
    let server_name = stream.get_ref().1.server_name().map(normalize);
    serve_connection(TokioIo::new(stream), hosts, server_name, served, watcher).await;
}

/// Serves HTTP/1.1 on one connection until it closes or the server stops. Each request goes to
/// the host [`choose`] picks from `hosts`, or gets 421 (Misdirected Request) when the connection
/// can't serve the name it targets.
///
/// The connection is any byte stream, so a listener that adds TLS hands over the stream its
/// handshake produces, with the server name the client sent, and requests are answered the same
/// way on every listener.
async fn serve_connection<I>(
    io: I,
    hosts: Hosts,
    server_name: Option<String>,
    served: Arc<Served>,
    watcher: Watcher,
) where
    I: Read + Write + Unpin + Send + 'static,
{
    let service = service_fn(move |request: Request<Incoming>| {
        let served = Arc::clone(&served);
        let target = target_name(&request);
        let host = choose(&hosts, server_name.as_deref(), target.as_deref())
            .ok_or_else(|| refused_by(&hosts, server_name.as_deref()));
        // The place the request holds in the request log lives as long as this future, so a
        // request that never gets a status is recorded when the future drops.
        let (Ok(row_host) | Err(row_host)) = host;
        let pending = Pending::begin(&served, row_host, &request);
        async move {
            Ok::<_, Infallible>(match host {
                Ok(host) => served.respond(host, pending, request).await,
                Err(_) => served.misdirected(pending, request).await,
            })
        }
    });
    let connection = http1::Builder::new().serve_connection(io, service);
    // A client that disconnects mid-request affects only its own connection.
    let _ = watcher.watch(connection).await;
}

#[cfg(test)]
mod tests {
    use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};

    use super::{http_name, origin, reached_from};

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

    /// A hosts file entry names a loopback address that the listener listens on when it has one,
    /// whatever order `--bind` gave, since `azure-double hosts` writes only loopback addresses.
    #[test]
    fn a_host_name_maps_to_a_loopback_address_the_listener_listens_on() {
        let reached = |addresses: &[&str]| {
            let local: Vec<SocketAddr> = addresses
                .iter()
                .map(|address| address.parse().expect("a socket address"))
                .collect();
            reached_from(&local).to_string()
        };
        assert_eq!(reached(&["127.0.0.1:443"]), "127.0.0.1");
        assert_eq!(reached(&["127.0.0.2:443"]), "127.0.0.2");
        assert_eq!(reached(&["10.1.2.3:443", "127.0.0.1:443"]), "127.0.0.1");
        assert_eq!(reached(&["[fd00::1]:443", "[::1]:443"]), "::1");
        assert_eq!(reached(&["10.1.2.3:443", "0.0.0.0:443"]), "127.0.0.1");
        assert_eq!(reached(&["[::]:443", "0.0.0.0:443"]), "::1");
        // With no loopback address, the entry names the first address, which the command refuses.
        assert_eq!(reached(&["10.1.2.3:443", "10.1.2.4:443"]), "10.1.2.3");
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
            origin("https", "*.vault.azure.net", 443),
            "https://*.vault.azure.net/"
        );
        assert_eq!(origin("https", "localhost", 80), "https://localhost:80/");
    }
}
