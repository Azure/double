//! Azure Double's server. It runs one plain-HTTP listener on the loopback address for each host
//! it's given, and serves the portal, the management API, and every provider's routes on them until
//! a stop request, such as Ctrl+C, arrives.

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
use tokio::net::TcpListener;
use tokio::runtime;
use tokio::time;

mod assets;
mod manage;
mod respond;
mod routes;
mod stop;

pub(crate) use respond::BODY_LIMIT;
use respond::Served;
use routes::Routes;
use stop::Stop;

use crate::management::Catalog;

/// Open connections get this long to finish after a stop request. The server then exits anyway,
/// so it stops promptly even when a browser holds a connection open.
const DRAIN_LIMIT: Duration = Duration::from_secs(1);

/// A failed accept, such as one caused by running out of file descriptors, repeats until a
/// connection closes, so the accept loop waits this long instead of spinning.
const ACCEPT_RETRY: Duration = Duration::from_millis(50);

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
/// [`Host::Portal`], on one listener for each
/// `(host, port)` in `listeners`, all on `127.0.0.1`, until a stop request arrives. Port 0 lets
/// the operating system pick a free port. Before any provider's route is tried, each provider's
/// [`Provider::intercept`] gets a chance to answer the request, such as a fault rule that
/// answers with `429 Too Many Requests`.
///
/// Every listener is bound before anything else happens, so when one can't be, nothing has been
/// reported ready. `ready` then receives the origin of each host, once the stop requests are
/// registered too, so a client that reads the origins can connect at once. Every provider call
/// receives the same origins.
pub(crate) fn run(
    listeners: &[(Host, u16)],
    providers: &[Arc<dyn Provider>],
    catalog: Catalog,
    ready: impl FnOnce(&Origins) -> io::Result<()>,
) -> Result<(), Failure> {
    runtime::Builder::new_current_thread()
        .enable_io()
        .enable_time()
        .build()?
        .block_on(serve(listeners, providers, catalog, ready))
}

/// A bound listener and the host it serves.
struct Bound {
    host: Host,
    socket: TcpListener,
}

async fn serve(
    listeners: &[(Host, u16)],
    providers: &[Arc<dyn Provider>],
    catalog: Catalog,
    ready: impl FnOnce(&Origins) -> io::Result<()>,
) -> Result<(), Failure> {
    let mut bound = Vec::with_capacity(listeners.len());
    for &(host, port) in listeners {
        match TcpListener::bind((Ipv4Addr::LOCALHOST, port)).await {
            Ok(socket) => bound.push(Bound { host, socket }),
            Err(source) => return Err(Failure::Bind { host, port, source }),
        }
    }
    let mut stop = Stop::register()?;
    let mut origins = Vec::with_capacity(bound.len());
    for listener in &bound {
        origins.push((
            listener.host,
            origin(listener.host, listener.socket.local_addr()?.port()),
        ));
    }
    let served = Arc::new(Served::new(
        Routes::new(providers),
        catalog,
        Origins::new(origins),
        providers.to_vec(),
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
                let listener = &bound[(first + offset) % bound.len()];
                if let Poll::Ready(accepted) = listener.socket.poll_accept(context) {
                    return Poll::Ready(Some((listener.host, accepted)));
                }
            }
            Poll::Pending
        })
        .await;
        let Some((host, accepted)) = accepted else {
            break;
        };
        first = (first + 1) % bound.len();
        match accepted {
            Ok((stream, _)) => {
                tokio::spawn(serve_connection(
                    TokioIo::new(stream),
                    host,
                    Arc::clone(&served),
                    connections.watcher(),
                ));
            }
            Err(_) => time::sleep(ACCEPT_RETRY).await,
        }
    }

    // Closing the listeners first releases the ports while open connections drain.
    drop(bound);
    let _ = time::timeout(DRAIN_LIMIT, connections.shutdown()).await;
    Ok(())
}

/// Advertises service listeners as `localhost` and keeps the portal on the literal loopback
/// address. All sockets still bind to `127.0.0.1`.
fn origin(host: Host, port: u16) -> String {
    let name = match host {
        Host::Portal => "127.0.0.1",
        _ => "localhost",
    };
    if port == 80 {
        format!("http://{name}/")
    } else {
        format!("http://{name}:{port}/")
    }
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
    use azure_double_provider::Host;

    use super::origin;

    #[test]
    fn origins_end_in_a_slash_and_leave_out_the_default_port() {
        assert_eq!(
            origin(Host::ResourceManager, 7401),
            "http://localhost:7401/"
        );
        assert_eq!(origin(Host::KeyVault, 443), "http://localhost:443/");
        assert_eq!(origin(Host::KeyVault, 80), "http://localhost/");
        assert_eq!(origin(Host::Portal, 80), "http://127.0.0.1/");
    }
}
