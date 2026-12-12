//! Answers one request: the matching provider route on the listener's host answers it, or, on the
//! portal, an embedded file or the status report does, or it gets an error.

use azure_double_provider::{Call, Host, Origins};
use http_body_util::{BodyExt, Full, LengthLimitError, Limited};
use hyper::body::{Bytes, Incoming};
use hyper::header::{ALLOW, CONTENT_TYPE, HeaderValue};
use hyper::{Method, Request, Response, StatusCode};

use super::assets;
use super::routes::{Found, Routes};
use crate::cli;

/// The largest request body a provider receives. A larger body gets 413.
const BODY_LIMIT: usize = 1024 * 1024;

/// What every listener serves, built once when the server starts.
pub(super) struct Served {
    routes: Routes,
    origins: Origins,
}

impl Served {
    pub(super) fn new(routes: Routes, origins: Origins) -> Self {
        Self { routes, origins }
    }

    pub(super) fn origins(&self) -> &Origins {
        &self.origins
    }

    /// Answers a request that arrived on the listener for `host`.
    pub(super) async fn respond(
        &self,
        host: Host,
        request: Request<Incoming>,
    ) -> Response<Full<Bytes>> {
        let (provider, id, params) =
            match self
                .routes
                .find(host, request.method(), request.uri().path())
            {
                Found::Route {
                    provider,
                    id,
                    params,
                } => (provider, id, params),
                Found::OtherMethods(methods) => return method_not_allowed(&methods),
                Found::Nothing if host == Host::Portal => {
                    return self.portal(request.method(), request.uri().path());
                }
                Found::Nothing => return not_found(),
            };
        let (parts, body) = request.into_parts();
        let body = match Limited::new(body, BODY_LIMIT).collect().await {
            Ok(collected) => collected.to_bytes(),
            Err(error) if error.is::<LengthLimitError>() => {
                return text(StatusCode::PAYLOAD_TOO_LARGE, "Request body too large.\n");
            }
            Err(_) => {
                return text(
                    StatusCode::BAD_REQUEST,
                    "The request body could not be read.\n",
                );
            }
        };
        let request = Request::from_parts(parts, body);
        let call = Call {
            route: id,
            params: &params,
            request: &request,
            origins: &self.origins,
        };
        provider.handle(&call).map(Full::new)
    }

    /// Answers a portal request that no provider route matched: the status report or an embedded
    /// file.
    fn portal(&self, method: &Method, path: &str) -> Response<Full<Bytes>> {
        // Hyper sends HEAD with the response headers and no body.
        if method != Method::GET && method != Method::HEAD {
            let mut response = text(StatusCode::METHOD_NOT_ALLOWED, "Method not allowed.\n");
            response
                .headers_mut()
                .insert(ALLOW, HeaderValue::from_static("GET, HEAD"));
            return response;
        }
        if path == "/api/status" {
            return status(self.origins.get(Host::Portal).unwrap_or_default());
        }
        let Some(asset) = assets::find(path) else {
            return not_found();
        };
        let mut response = Response::new(Full::new(Bytes::from_static(asset.body)));
        response
            .headers_mut()
            .insert(CONTENT_TYPE, HeaderValue::from_static(asset.content_type));
        response
    }
}

fn status(portal: &str) -> Response<Full<Bytes>> {
    let body = format!(
        "{{\"status\":\"ready\",\"version\":\"{}\",\"portal\":{{\"status\":\"running\",\"address\":\"{portal}\"}},\"capabilities\":{}}}\n",
        env!("CARGO_PKG_VERSION"),
        serde_json::Value::from(cli::CAPABILITIES),
    );
    let mut response = Response::new(Full::new(Bytes::from(body)));
    response
        .headers_mut()
        .insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    response
}

/// Answers 405 with an `Allow` header that lists `methods` in the order their routes are
/// declared.
fn method_not_allowed(methods: &[&Method]) -> Response<Full<Bytes>> {
    let allow = methods
        .iter()
        .map(|method| method.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    let mut response = text(StatusCode::METHOD_NOT_ALLOWED, "Method not allowed.\n");
    response.headers_mut().insert(
        ALLOW,
        HeaderValue::from_str(&allow).expect("method names are valid header text"),
    );
    response
}

fn not_found() -> Response<Full<Bytes>> {
    text(StatusCode::NOT_FOUND, "Not found.\n")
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
