//! Azure Double's server. It runs one listener on the loopback address for each host it's given,
//! each serving plain HTTP or HTTPS, and serves the portal, the management API, and every
//! provider's routes on them until a stop request, such as Ctrl+C, arrives.

use std::convert::Infallible;
use std::future;
use std::io;
use std::net::Ipv4Addr;
use std::sync::Arc;
use std::task::Poll;
use std::time::Duration;

use azure_double_provider::{Host, Origins, Provider};
use hyper::rt::{Read, Write};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper_util::rt::TokioIo;
use hyper_util::server::graceful::{GracefulShutdown, Watcher};
use tokio::net::{TcpListener, TcpStream};
use tokio::runtime;
use tokio::time;
use tokio_rustls::TlsAcceptor;
use tokio_rustls::rustls::ServerConfig;

mod assets;
mod manage;
mod query;
mod respond;
mod routes;
mod stop;

pub(crate) use respond::BODY_LIMIT;
use respond::Served;
use routes::Routes;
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

/// One listener the server runs.
pub(crate) struct Listener {
    /// The host whose routes the listener serves.
    pub(crate) host: Host,
    /// The port on `127.0.0.1`. Port 0 lets the operating system pick a free port.
    pub(crate) port: u16,
    pub(crate) transport: Transport,
}

/// How clients connect to a listener.
pub(crate) enum Transport {
    /// Plain HTTP, advertised on `localhost` for services and `127.0.0.1` for the portal.
    Http,
    /// HTTPS, for clients that reach the listener at `name` and resolve it to `127.0.0.1`. The
    /// listener's origin is `https://<name>:<port>/`.
    Https { name: String, tls: TlsAcceptor },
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
    /// The listener for `host` couldn't listen on `port`.
    Bind {
        host: Host,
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
/// [`Host::Portal`], on each of `listeners`, all on `127.0.0.1`, until a stop request arrives. Port 0 lets
/// the operating system pick a free port. Before any provider's route is tried, each provider's
/// [`Provider::intercept`] gets a chance to answer the request, such as a fault rule that
/// answers with `429 Too Many Requests`. Each answered request is recorded in `requests`.
///
/// Every listener is bound before anything else happens, so when one can't be, nothing has been
/// reported ready. `ready` then receives the origin of each host, once the stop requests are
/// registered too, so a client that reads the origins can connect at once. Every provider call
/// receives the same origins.
pub(crate) fn run(
    listeners: Vec<Listener>,
    providers: &[Arc<dyn Provider>],
    catalog: Catalog,
    requests: Arc<Requests>,
    ready: impl FnOnce(&Origins) -> io::Result<()>,
) -> Result<(), Failure> {
    runtime::Builder::new_current_thread()
        .enable_io()
        .enable_time()
        .build()?
        .block_on(serve(listeners, providers, catalog, requests, ready))
}

/// A bound listener, the host it serves, and its transport.
struct Bound {
    host: Host,
    socket: TcpListener,
    transport: Transport,
}

async fn serve(
    listeners: Vec<Listener>,
    providers: &[Arc<dyn Provider>],
    catalog: Catalog,
    requests: Arc<Requests>,
    ready: impl FnOnce(&Origins) -> io::Result<()>,
) -> Result<(), Failure> {
    let mut bound = Vec::with_capacity(listeners.len());
    for Listener {
        host,
        port,
        transport,
    } in listeners
    {
        match TcpListener::bind((Ipv4Addr::LOCALHOST, port)).await {
            Ok(socket) => bound.push(Bound {
                host,
                socket,
                transport,
            }),
            Err(source) => return Err(Failure::Bind { host, port, source }),
        }
    }
    let mut stop = Stop::register()?;
    let mut origins = Vec::with_capacity(bound.len());
    for listener in &bound {
        let port = listener.socket.local_addr()?.port();
        origins.push((
            listener.host,
            origin(listener.host, &listener.transport, port),
        ));
    }
    let served = Arc::new(Served::new(
        Routes::new(providers),
        catalog,
        Origins::new(origins),
        providers.to_vec(),
        requests,
    ));
    ready(served.origins())?;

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
        let served = Arc::clone(&served);
        match (accepted, &listener.transport) {
            (Ok((stream, _)), Transport::Http) => {
                tokio::spawn(serve_connection(
                    TokioIo::new(stream),
                    listener.host,
                    served,
                    connections.watcher(),
                ));
            }
            (Ok((stream, _)), Transport::Https { tls, .. }) => {
                tokio::spawn(serve_tls(
                    tls.clone(),
                    stream,
                    listener.host,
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

/// Advertises HTTP services on `localhost`, the HTTP portal on `127.0.0.1`, and HTTPS
/// services on their configured names. Omits the port when it is the scheme's default.
fn origin(host: Host, transport: &Transport, port: u16) -> String {
    let (scheme, name, default) = match transport {
        Transport::Http if host == Host::Portal => ("http", "127.0.0.1", 80),
        Transport::Http => ("http", "localhost", 80),
        Transport::Https { name, .. } => ("https", name.as_str(), 443),
    };
    if port == default {
        format!("{scheme}://{name}/")
    } else {
        format!("{scheme}://{name}:{port}/")
    }
}

/// Completes a TLS handshake, then serves HTTP/1.1 over it.
async fn serve_tls(
    tls: TlsAcceptor,
    stream: TcpStream,
    host: Host,
    served: Arc<Served>,
    watcher: Watcher,
) {
    // A handshake that fails or stalls affects only its own connection.
    let Ok(Ok(stream)) = time::timeout(HANDSHAKE_LIMIT, tls.accept(stream)).await else {
        return;
    };
    serve_connection(TokioIo::new(stream), host, served, watcher).await;
}

/// Serves HTTP/1.1 on one connection until it closes or the server stops.
///
/// The connection is any byte stream, so a listener that adds TLS hands over the stream its
/// handshake produces, and requests are answered the same way on every listener.
async fn serve_connection<I>(io: I, host: Host, served: Arc<Served>, watcher: Watcher)
where
    I: Read + Write + Unpin + Send + 'static,
{
    let service = service_fn(move |request| {
        let served = Arc::clone(&served);
        async move { Ok::<_, Infallible>(served.respond(host, request).await) }
    });
    let connection = http1::Builder::new().serve_connection(io, service);
    // A client that disconnects mid-request affects only its own connection.
    let _ = watcher.watch(connection).await;
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::{Duration, UNIX_EPOCH};

    use azure_double_provider::Host;
    use azure_double_tls::{HostResolver, InstallationRoot, server_config};

    use super::{Transport, origin, tls_acceptor};

    #[test]
    fn origins_end_in_a_slash_and_leave_out_the_default_port() {
        let http = &Transport::Http;
        assert_eq!(
            origin(Host::ResourceManager, http, 7401),
            "http://localhost:7401/"
        );
        assert_eq!(origin(Host::KeyVault, http, 443), "http://localhost:443/");
        assert_eq!(origin(Host::KeyVault, http, 80), "http://localhost/");
        assert_eq!(origin(Host::Portal, http, 80), "http://127.0.0.1/");

        let now = UNIX_EPOCH + Duration::from_hours(500_000);
        let root = InstallationRoot::generate(now).expect("a root");
        let leaf = root.issue_authority_leaf(now).expect("a leaf");
        let resolver = HostResolver::new(leaf, Vec::new()).expect("a resolver");
        let tls = tls_acceptor(server_config(Arc::new(resolver)).expect("a configuration"));
        let https = |name: &str| Transport::Https {
            name: name.to_owned(),
            tls: tls.clone(),
        };
        assert_eq!(
            origin(Host::Authority, &https("localhost"), 18443),
            "https://localhost:18443/"
        );
        assert_eq!(
            origin(Host::Graph, &https("graph.localhost"), 443),
            "https://graph.localhost/"
        );
        assert_eq!(
            origin(Host::Authority, &https("localhost"), 80),
            "https://localhost:80/"
        );
    }
}
