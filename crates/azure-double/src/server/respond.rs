//! Answers one request: the matching provider route on the listener's host answers it, or, on the
//! portal, the management API, an embedded file, or the status report does, or it gets an error.
//! A provider that intercepts the request, such as a fault rule, answers it before any route
//! does. Each answered request is recorded in the request log.

use std::sync::Arc;

use azure_double_ambient::SystemClock;
use azure_double_provider::{Call, Host, Origins, Provider};
use http_body_util::{BodyExt, Full, LengthLimitError, Limited};
use hyper::body::{Bytes, Incoming};
use hyper::header::{ALLOW, CONTENT_LENGTH, CONTENT_TYPE, EXPECT, HeaderMap, HeaderValue};
use hyper::{Method, Request, Response, StatusCode};

use super::routes::{Found, Routes};
use super::{assets, manage};
use crate::cli;
use crate::faults::FaultName;
use crate::management::Catalog;
use crate::requests::{Answerer, Arrival, Requests};

/// The largest request body a provider or a management operation receives. A larger body gets
/// 413.
///
/// The limit only bounds the memory a request can take. It is above the request sizes that
/// Microsoft documents for Azure Resource Manager deployments and Microsoft Graph profile photos,
/// so a provider receives those requests and answers an oversized one with its service's own
/// error. Azure Resource Manager accepts a template and a parameter file of up to 4 MB each, which
/// the Azure CLI sends in one deployment request, and Microsoft Graph accepts a profile photo of up
/// to 4 MB. A route whose service accepts a larger body, such as a Microsoft Graph file upload of
/// up to 250 MB, gets this 413 above 16 MiB.
pub(crate) const BODY_LIMIT: usize = 16 * 1024 * 1024;

/// How much more of a body over [`BODY_LIMIT`] the server reads and discards before the 413. A
/// client that sends its whole body before it reads the answer then gets the 413; closing the
/// connection with the body unread would reset it instead.
const DISCARD_LIMIT: usize = 64 * 1024 * 1024;

/// What every listener serves, built once when the server starts.
pub(super) struct Served {
    routes: Routes,
    catalog: Catalog,
    origins: Origins,
    providers: Vec<Arc<dyn Provider>>,
    requests: Arc<Requests>,
    /// The reader of the host's clocks, which dates and times each request for the log.
    clock: SystemClock,
}

impl Served {
    pub(super) fn new(
        routes: Routes,
        catalog: Catalog,
        origins: Origins,
        providers: Vec<Arc<dyn Provider>>,
        requests: Arc<Requests>,
    ) -> Self {
        Self {
            routes,
            catalog,
            origins,
            providers,
            requests,
            clock: SystemClock::new(),
        }
    }

    pub(super) fn origins(&self) -> &Origins {
        &self.origins
    }

    /// Answers a request that arrived on the listener for `host`, and records it in the request
    /// log before the client can see the answer.
    pub(super) async fn respond(
        &self,
        host: Host,
        request: Request<Incoming>,
    ) -> Response<Full<Bytes>> {
        let arrival = self.arrival(host, &request);
        let (response, by) = self.answer(host, request).await;
        self.requests
            .record(arrival, self.clock.now(), response.status(), &by);
        response
    }

    /// Answers a request for a name the connection can't serve with 421 (Misdirected Request),
    /// which tells the client to retry on a new connection (RFC 9110, sections 7.4 and 15.5.20),
    /// and records it in the request log under `host`. Like every answer no provider gives, it
    /// comes after the body is read, unless the client waits for `100 Continue`.
    pub(super) async fn misdirected(
        &self,
        host: Host,
        request: Request<Incoming>,
    ) -> Response<Full<Bytes>> {
        let arrival = self.arrival(host, &request);
        let response = answer_unread(
            request,
            text(StatusCode::MISDIRECTED_REQUEST, "Misdirected request.\n"),
        )
        .await;
        self.requests.record(
            arrival,
            self.clock.now(),
            response.status(),
            &Answerer::Misdirected,
        );
        response
    }

    /// The request as it arrived on the listener for `host`, for the request log.
    fn arrival<B>(&self, host: Host, request: &Request<B>) -> Arrival {
        Arrival {
            host,
            method: request.method().clone(),
            path: request.uri().path().to_owned(),
            query: request.uri().query().map(str::to_owned),
            at: self.clock.now(),
        }
    }

    /// Answers a request that arrived on the listener for `host`, and says what answered it.
    async fn answer(
        &self,
        host: Host,
        request: Request<Incoming>,
    ) -> (Response<Full<Bytes>>, Answerer) {
        if host == Host::Portal && manage::is_management(request.uri().path()) {
            let portal = self.origins.get(Host::Portal).unwrap_or_default();
            let response = manage::respond(&self.catalog, portal, request).await;
            return (response, Answerer::Management);
        }
        let intercepted = self.providers.iter().find_map(|provider| {
            provider.intercept(
                host,
                request.method(),
                request.uri().path(),
                request.headers(),
            )
        });
        if let Some(mut intercepted) = intercepted {
            // Reading the body keeps the connection open for the client's retry.
            discard(request.into_body()).await;
            let by = intercepted
                .extensions_mut()
                .remove::<FaultName>()
                .map_or(Answerer::Interceptor, |name| Answerer::Fault(name.0));
            return (intercepted.map(Full::new), by);
        }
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
                Found::OtherMethods(methods) => {
                    let response = answer_unread(request, method_not_allowed(&methods)).await;
                    return (response, Answerer::Unrouted);
                }
                Found::Nothing if host == Host::Portal => {
                    let (response, by) = self.portal(request.method(), request.uri().path());
                    return (answer_unread(request, response).await, by);
                }
                Found::Nothing => {
                    let response = not_implemented(request.method(), request.uri().path());
                    let response = answer_unread(request, response).await;
                    return (response, Answerer::Unrouted);
                }
            };
        let by = Answerer::Route(id);
        let (parts, mut body) = request.into_parts();
        if waits_to_send_too_much(&parts.headers) {
            // Hyper asks for the body only when it is read, so answering now means the client
            // never sends it.
            return (too_large(), by);
        }
        let body = match Limited::new(&mut body, BODY_LIMIT).collect().await {
            Ok(collected) => collected.to_bytes(),
            Err(error) if error.is::<LengthLimitError>() => {
                discard(body).await;
                return (too_large(), by);
            }
            Err(_) => {
                let response = text(
                    StatusCode::BAD_REQUEST,
                    "The request body could not be read.\n",
                );
                return (response, by);
            }
        };
        let request = Request::from_parts(parts, body);
        let call = Call {
            route: id,
            params: &params,
            request: &request,
            origins: &self.origins,
        };
        (provider.handle(&call).map(Full::new), by)
    }

    /// Answers a portal request that no provider route matched: the status report or an embedded
    /// file.
    fn portal(&self, method: &Method, path: &str) -> (Response<Full<Bytes>>, Answerer) {
        // Hyper sends HEAD with the response headers and no body.
        if method != Method::GET && method != Method::HEAD {
            let mut response = text(StatusCode::METHOD_NOT_ALLOWED, "Method not allowed.\n");
            response
                .headers_mut()
                .insert(ALLOW, HeaderValue::from_static("GET, HEAD"));
            return (response, Answerer::Portal);
        }
        if path == "/api/status" {
            let response = status(self.origins.get(Host::Portal).unwrap_or_default());
            return (response, Answerer::Portal);
        }
        let Some(asset) = assets::find(path) else {
            return (not_found(), Answerer::Unrouted);
        };
        let mut response = Response::new(Full::new(Bytes::from_static(asset.body)));
        response
            .headers_mut()
            .insert(CONTENT_TYPE, HeaderValue::from_static(asset.content_type));
        (response, Answerer::Portal)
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

/// Reports whether the request announces a body over [`BODY_LIMIT`] and waits for
/// `100 Continue` before it sends it.
pub(super) fn waits_to_send_too_much(headers: &HeaderMap) -> bool {
    let expects_continue = waits_to_continue(headers);
    let announced = headers
        .get(CONTENT_LENGTH)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<u64>().ok());
    expects_continue && announced.is_some_and(|length| length > BODY_LIMIT as u64)
}

/// Returns `response` for a request that no provider receives, after reading and discarding its
/// body. A client may send the body after the headers, and closing the connection with the body
/// unread would reset it before the client reads the answer. A client that waits for
/// `100 Continue` gets the answer without sending the body.
pub(super) async fn answer_unread(
    request: Request<Incoming>,
    response: Response<Full<Bytes>>,
) -> Response<Full<Bytes>> {
    if !waits_to_continue(request.headers()) {
        discard(request.into_body()).await;
    }
    response
}

/// Reports whether the request waits for `100 Continue` before it sends its body.
fn waits_to_continue(headers: &HeaderMap) -> bool {
    headers
        .get(EXPECT)
        .is_some_and(|value| value.as_bytes().eq_ignore_ascii_case(b"100-continue"))
}

/// Reads and discards the rest of a body, up to [`DISCARD_LIMIT`] bytes.
pub(super) async fn discard(mut body: Incoming) {
    let mut discarded = 0;
    while discarded < DISCARD_LIMIT {
        match body.frame().await {
            Some(Ok(frame)) => discarded += frame.data_ref().map_or(0, Bytes::len),
            Some(Err(_)) | None => return,
        }
    }
}

fn too_large() -> Response<Full<Bytes>> {
    text(StatusCode::PAYLOAD_TOO_LARGE, "Request body too large.\n")
}

fn not_found() -> Response<Full<Bytes>> {
    text(StatusCode::NOT_FOUND, "Not found.\n")
}

/// Answers a request on a service listener that no route serves: `501` with an error in the
/// format that Azure services use, `{"error":{"code":...,"message":...}}`, naming the method and
/// path. A `404` would tell a client that the resource doesn't exist, and some clients act on
/// that: `az group exists` prints `false`. azure-core doesn't retry `501`, so a client reports it
/// at once.
fn not_implemented(method: &Method, path: &str) -> Response<Full<Bytes>> {
    let body = serde_json::json!({
        "error": {
            "code": "NotImplemented",
            "message": format!("Azure Double doesn't emulate {method} {path}."),
        }
    });
    let mut response = Response::new(Full::new(Bytes::from(body.to_string())));
    *response.status_mut() = StatusCode::NOT_IMPLEMENTED;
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
