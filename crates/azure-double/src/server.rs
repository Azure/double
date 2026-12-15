//! Azure Double's server. It runs each listener it's given on its address, usually the loopback
//! address, each serving one host over plain HTTP, or one or more hosts that share its port over HTTPS, and serves the
//! portal, the management API, and every provider's routes on them until a stop request, such as
//! Ctrl+C, arrives.

use std::convert::Infallible;
use std::future;
use std::io;
use std::net::Ipv4Addr;
use std::sync::Arc;
use std::task::Poll;
use std::time::Duration;

use azure_double_provider::{Host, Origins, Provider};
use hyper::Request;
use hyper::body::Incoming;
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
mod hosts;
mod manage;
mod query;
mod respond;
mod routes;
mod stop;

use hosts::{choose, normalize, refused_by, target_name};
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

/// The name in the origin of a plain-HTTP listener.
pub(crate) fn http_name(host: Host) -> &'static str {
    if host == Host::Portal {
        "127.0.0.1"
    } else {
        "localhost"
    }
}

/// The hosts a listener serves, each with the name clients reach it at.
type Hosts = Arc<[(Host, String)]>;

/// One listener the server runs.
pub(crate) struct Listener {
    /// The address it listens on: `127.0.0.1` for every listener but one whose origin names
    /// another address, such as the managed identity listener at `169.254.169.254`.
    pub(crate) address: Ipv4Addr,
    /// The port on `address`. Port 0 lets the operating system pick a free port.
    pub(crate) port: u16,
    pub(crate) transport: Transport,
}

/// How clients connect to a listener, and the hosts it serves.
pub(crate) enum Transport {
    /// Plain HTTP for one host, whose origin is `http://<address>:<port>/`.
    Http(Host),
    /// HTTPS for each host in `hosts`, which clients reach at the name given with it and resolve
    /// to `127.0.0.1`. A host can be listed with more than one name; its origin is
    /// `https://<name>:<port>/` for the first. A name may be a wildcard, such as
    /// `*.keys.localhost`, for every name one label under it. A listener whose hosts are all one
    /// host answers every request with it. A listener with more chooses by the name each request
    /// targets. `tls` presents an operator's certificate only for the names in `hosts`.
    Https {
        hosts: Vec<(Host, String)>,
        tls: TlsAcceptor,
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
    /// The listener at index `listener` couldn't listen on `port`.
    Bind {
        listener: usize,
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
/// answers with `429 Too Many Requests`. Each answered request is recorded in `requests`. `identity_header` is the App Service secret, if enabled.
///
/// Every listener is bound before anything else happens, so when one can't be, nothing has been
/// reported ready. `ready` then receives the origin of each host and the port each listener is
/// bound to, in the order of `listeners`, once the stop requests are registered too, so a client
/// that reads the origins can connect at once. Every provider call receives the same origins.
pub(crate) fn run(
    listeners: Vec<Listener>,
    providers: &[Arc<dyn Provider>],
    catalog: Catalog,
    requests: Arc<Requests>,
    identity_header: Option<String>,
    ready: impl FnOnce(&Origins, &[u16]) -> io::Result<()>,
) -> Result<(), Failure> {
    runtime::Builder::new_current_thread()
        .enable_io()
        .enable_time()
        .build()?
        .block_on(serve(
            listeners,
            providers,
            catalog,
            requests,
            identity_header,
            ready,
        ))
}

/// Binds each of `listeners`, in order, or names the first that can't be bound.
async fn bind(listeners: Vec<Listener>) -> Result<Vec<Bound>, Failure> {
    let mut bound = Vec::with_capacity(listeners.len());
    for (
        listener,
        Listener {
            address,
            port,
            transport,
        },
    ) in listeners.into_iter().enumerate()
    {
        let socket = TcpListener::bind((address, port))
            .await
            .map_err(|source| Failure::Bind {
                listener,
                port,
                source,
            })?;
        let (hosts, tls) = match transport {
            Transport::Http(host) => {
                let name = if host == Host::ManagedIdentity {
                    address.to_string()
                } else {
                    http_name(host).to_owned()
                };
                (vec![(host, name)], None)
            }
            Transport::Https { hosts, tls } => (hosts, Some(tls)),
        };
        bound.push(Bound {
            socket,
            hosts: hosts.into(),
            tls,
        });
    }
    Ok(bound)
}

/// A bound listener, the hosts it serves, and its TLS acceptor if it serves HTTPS.
struct Bound {
    socket: TcpListener,
    hosts: Hosts,
    tls: Option<TlsAcceptor>,
}

async fn serve(
    listeners: Vec<Listener>,
    providers: &[Arc<dyn Provider>],
    catalog: Catalog,
    requests: Arc<Requests>,
    identity_header: Option<String>,
    ready: impl FnOnce(&Origins, &[u16]) -> io::Result<()>,
) -> Result<(), Failure> {
    let bound = bind(listeners).await?;
    let mut stop = Stop::register()?;
    let mut origins = Vec::with_capacity(bound.len());
    let mut ports = Vec::with_capacity(bound.len());
    for listener in &bound {
        let port = listener.socket.local_addr()?.port();
        let scheme = if listener.tls.is_some() {
            "https"
        } else {
            "http"
        };
        for (host, name) in listener.hosts.iter() {
            if !origins.iter().any(|(running, _)| running == host) {
                origins.push((*host, origin(scheme, name, port)));
            }
        }
        ports.push(port);
    }
    let served = Arc::new(Served::new(
        Routes::new(providers),
        catalog,
        Origins::new(origins),
        providers.to_vec(),
        requests,
        identity_header,
    ));
    ready(served.origins(), &ports)?;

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
    use super::origin;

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
            origin("https", "*.keys.localhost", 443),
            "https://*.keys.localhost/"
        );
        assert_eq!(origin("https", "localhost", 80), "https://localhost:80/");
    }
}
