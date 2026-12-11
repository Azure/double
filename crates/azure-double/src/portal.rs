//! The portal's loopback HTTP server and its embedded assets.

use std::convert::Infallible;
use std::future;
use std::io;
use std::net::{Ipv4Addr, SocketAddr};
use std::task::Poll;
use std::time::Duration;

use http_body_util::Full;
use hyper::body::Bytes;
use hyper::header::{ALLOW, CONTENT_TYPE, HeaderValue};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Method, Response, StatusCode};
use hyper_util::rt::TokioIo;
use hyper_util::server::graceful::GracefulShutdown;
use tokio::net::TcpListener;
use tokio::runtime;
use tokio::signal::unix::{SignalKind, signal};
use tokio::time;

mod assets;

const DRAIN_LIMIT: Duration = Duration::from_secs(1);
const ACCEPT_RETRY: Duration = Duration::from_millis(50);

/// Serves the embedded portal on loopback until SIGINT or SIGTERM arrives.
pub(crate) fn run(port: u16, ready: impl FnOnce(&str) -> io::Result<()>) -> io::Result<()> {
    runtime::Builder::new_current_thread()
        .enable_io()
        .enable_time()
        .build()?
        .block_on(serve(port, ready))
}

async fn serve(port: u16, ready: impl FnOnce(&str) -> io::Result<()>) -> io::Result<()> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port)).await?;
    let mut interrupt = signal(SignalKind::interrupt())?;
    let mut terminate = signal(SignalKind::terminate())?;
    let address = listener.local_addr()?;
    ready(&format!("http://{address}/"))?;

    let connections = GracefulShutdown::new();
    loop {
        let accepted = future::poll_fn(|context| {
            if interrupt.poll_recv(context).is_ready() || terminate.poll_recv(context).is_ready() {
                return Poll::Ready(None);
            }
            listener.poll_accept(context).map(Some)
        })
        .await;
        match accepted {
            None => break,
            Some(Ok((stream, _))) => {
                let service = service_fn(move |request| {
                    future::ready(Ok::<_, Infallible>(respond(
                        request.method(),
                        request.uri().path(),
                        address,
                    )))
                });
                let connection =
                    http1::Builder::new().serve_connection(TokioIo::new(stream), service);
                let connection = connections.watch(connection);
                tokio::spawn(async move {
                    let _ = connection.await;
                });
            }
            Some(Err(_)) => time::sleep(ACCEPT_RETRY).await,
        }
    }

    drop(listener);
    let _ = time::timeout(DRAIN_LIMIT, connections.shutdown()).await;
    Ok(())
}

fn respond(method: &Method, path: &str, address: SocketAddr) -> Response<Full<Bytes>> {
    if method != Method::GET {
        let mut response = text(StatusCode::METHOD_NOT_ALLOWED, "Method not allowed.\n");
        response
            .headers_mut()
            .insert(ALLOW, HeaderValue::from_static("GET"));
        return response;
    }
    if path == "/api/status" {
        return status(address);
    }
    let Some(asset) = assets::find(path) else {
        return text(StatusCode::NOT_FOUND, "Not found.\n");
    };
    let mut response = Response::new(Full::new(Bytes::from_static(asset.body)));
    response
        .headers_mut()
        .insert(CONTENT_TYPE, HeaderValue::from_static(asset.content_type));
    response
}

fn status(address: SocketAddr) -> Response<Full<Bytes>> {
    let body = format!(
        "{{\"status\":\"ready\",\"version\":\"{}\",\"portal\":{{\"status\":\"running\",\"address\":\"http://{address}/\"}},\"capabilities\":[\"directory check\"]}}\n",
        env!("CARGO_PKG_VERSION")
    );
    let mut response = Response::new(Full::new(Bytes::from(body)));
    response
        .headers_mut()
        .insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    response
}

fn text(status: StatusCode, body: &'static str) -> Response<Full<Bytes>> {
    let mut response = Response::new(Full::new(Bytes::from_static(body.as_bytes())));
    *response.status_mut() = status;
    response.headers_mut().insert(
        CONTENT_TYPE,
        HeaderValue::from_static("text/plain; charset=utf-8"),
    );
    response
}
