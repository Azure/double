//! Answers one request: the matching provider route on the listener's host answers it, or, on the
//! portal, the management API, an embedded file, or the status report does, or it gets an error.
//! A provider that holds the request, such as a latency fault rule, delays it first without
//! blocking other requests, and a provider that intercepts it, such as an error fault rule,
//! answers it before any route does. A managed identity request missing its required header is
//! refused before routing. Each answered request is recorded in the request log.

use std::collections::BTreeMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Weak};

use azure_double_ambient::{ServiceClock, SystemClock};
use azure_double_guid::Guid;
use azure_double_provider::authority;
use azure_double_provider::portal_extension::{File, PortalExtensions};
use azure_double_provider::routes::RouteId;
use azure_double_provider::{
    APP_SERVICE_TOKEN_PATH, BODY_LIMIT, Host, IMDS_TOKEN_PATH, Origins, Provider,
};
use http_body_util::{BodyExt, Full, LengthLimitError, Limited};
use hyper::body::{Bytes, Incoming};
use hyper::header::{
    ALLOW, CACHE_CONTROL, CONTENT_LENGTH, CONTENT_TYPE, EXPECT, HeaderMap, HeaderValue, USER_AGENT,
    X_CONTENT_TYPE_OPTIONS,
};
use hyper::{Method, Request, Response, StatusCode};

use super::resource_manager::Dispatcher;
use super::routes::{Found, Routes};
use super::{Services, assets, manage};
use crate::cli;
use crate::faults::FaultName;
use crate::management::Catalog;
use crate::requests::{self, Answerer, Arrival, CORRELATION_ID, Ending, Requests};
use crate::router::Router;

/// How much more of a body over its limit the server reads and discards before the 413. A
/// client that sends its whole body before it reads the answer then gets the 413; closing the
/// connection with the body unread would reset it instead.
const DISCARD_LIMIT: usize = 64 * 1024 * 1024;

pub(super) struct Listening {
    hosts: Vec<super::Hosts>,
    addresses: Vec<Vec<SocketAddr>>,
}

impl Listening {
    /// Both lists follow the order in which the server binds the listeners.
    pub(super) fn new(hosts: Vec<super::Hosts>, addresses: Vec<Vec<SocketAddr>>) -> Self {
        Self { hosts, addresses }
    }

    fn report(&self) -> BTreeMap<&'static str, Vec<IpAddr>> {
        let mut binds = BTreeMap::new();
        for (hosts, sockets) in self.hosts.iter().zip(&self.addresses) {
            for (host, _) in hosts.iter() {
                binds
                    .entry(host.name())
                    .or_insert_with(|| sockets.iter().map(SocketAddr::ip).collect());
            }
        }
        binds
    }
}

/// What every listener serves, built once when the server starts.
pub(super) struct Served {
    /// The routes, providers, catalog, origins, authorization point, resource index and Resource
    /// Manager checks that each provider call uses, which a dispatched call shares.
    dispatcher: Arc<Dispatcher>,
    /// Finds the operation in the dispatcher's catalog that a management request is for.
    management: Router,
    requests: Arc<Requests>,
    /// The reader of the host's clocks, which dates and times each request for the log.
    clock: SystemClock,
    service_clock: ServiceClock,
    /// The App Service secret that the managed identity listener checks.
    identity_header: Option<String>,
    listening: Listening,
    /// What the installed providers add to the portal, and the providers left out.
    extensions: PortalExtensions,
}

impl Served {
    /// Reads the routes of `providers` and the operations in `catalog`.
    ///
    /// # Errors
    ///
    /// Returns a message that names a route or operation whose path the server can't match.
    pub(super) fn new(
        catalog: Catalog,
        origins: Origins,
        providers: Vec<Arc<dyn Provider>>,
        services: Services,
        identity_header: Option<String>,
        listening: Listening,
        extensions: PortalExtensions,
    ) -> Result<Self, String> {
        let management = catalog.router()?;
        let routes = Routes::new(&providers, &services.service_names)?;
        Ok(Self {
            dispatcher: Arc::new_cyclic(|this| Dispatcher {
                routes,
                providers,
                catalog,
                origins: Arc::new(origins),
                authorizer: services.authorizer,
                resources: services.resources,
                admission: services.admission,
                this: Weak::clone(this),
                stopped: AtomicBool::new(false),
            }),
            management,
            requests: services.requests,
            clock: SystemClock::new(),
            service_clock: services.service_clock,
            identity_header,
            listening,
            extensions,
        })
    }

    pub(super) fn origins(&self) -> &Origins {
        &self.dispatcher.origins
    }

    pub(super) fn addresses(&self) -> &[Vec<SocketAddr>] {
        &self.listening.addresses
    }

    /// Stops each dispatch, from a listener's request or from a provider's own thread, from
    /// reaching an interceptor or a route once the server has stopped serving.
    pub(super) fn stop(&self) {
        self.dispatcher.stop();
    }

    /// Answers a request that arrived on the listener for `host`, and records it in the request
    /// log before the client can see the answer.
    pub(super) async fn respond(
        &self,
        host: Host,
        request: Request<Incoming>,
    ) -> Response<Full<Bytes>> {
        let arrival = self.arrival(host, &request);
        let (response, by, service) = self.answer(host, request).await;
        self.answered(arrival, &response, &by, service);
        response
    }

    /// Answers a request for a name the connection can't serve with the
    /// [`misdirected`](azure_double_provider::authority::misdirected) 421, which names the
    /// request's target, and records it in the request log under `host`. Like every answer no
    /// provider gives, it comes after the body is read, unless the client waits for
    /// `100 Continue`.
    pub(super) async fn misdirected(
        &self,
        host: Host,
        request: Request<Incoming>,
    ) -> Response<Full<Bytes>> {
        let arrival = self.arrival(host, &request);
        let target = authority::target_name(&request);
        let response = answer_unread(
            request,
            authority::misdirected(target.as_deref()).map(Full::new),
        )
        .await;
        self.answered(arrival, &response, &Answerer::Misdirected, None);
        response
    }

    /// Records the request that arrived as `arrival` as answered by `response`, which `by`
    /// produced in front of or on a route of `service`. The log keeps the service time and the
    /// answer's correlation ID for the monitor.
    fn answered(
        &self,
        arrival: Arrival,
        response: &Response<Full<Bytes>>,
        by: &Answerer,
        service: Option<&'static str>,
    ) {
        let correlation_id = response
            .headers()
            .get(CORRELATION_ID)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.parse::<Guid>().ok());
        let ending = Ending {
            done: self.clock.now(),
            service_time: self.service_clock.now(),
            correlation_id,
            service,
        };
        self.requests.record(arrival, ending, response.status(), by);
    }

    /// The request as it arrived on the listener for `host`, for the request log.
    fn arrival<B>(&self, host: Host, request: &Request<B>) -> Arrival {
        Arrival {
            host,
            method: request.method().clone(),
            path: request.uri().path().to_owned(),
            query: request.uri().query().map(str::to_owned),
            client: request
                .headers()
                .get(USER_AGENT)
                .and_then(|agent| requests::client(agent.as_bytes())),
            at: self.clock.now(),
        }
    }

    /// The managed identity listener's answer to a token request without the header its endpoint
    /// requires, or `None` for any other request.
    fn identity_refusal<B>(
        &self,
        host: Host,
        request: &Request<B>,
    ) -> Option<(Response<Full<Bytes>>, Answerer)> {
        if host != Host::ManagedIdentity {
            return None;
        }
        let path = request.uri().path();
        if path == APP_SERVICE_TOKEN_PATH
            && !carries_secret(request.headers(), self.identity_header.as_deref())
        {
            return Some((identity_header_refused(), Answerer::IdentityHeader));
        }
        if path == IMDS_TOKEN_PATH
            && request
                .headers()
                .get("metadata")
                .is_none_or(|value| value.as_bytes() != b"true")
        {
            return Some((metadata_header_missing(), Answerer::MetadataHeader));
        }
        None
    }

    /// The service whose route matches `request` on the listener for `host`, for the log of a
    /// request that was answered in front of that route.
    fn matched_service<B>(&self, host: Host, request: &Request<B>) -> Option<&'static str> {
        self.dispatcher
            .routes
            .service(host, request.method(), request.uri().path())
    }

    /// Sends `intercepted`, an interceptor's answer to `request` on the listener for `host`, with
    /// what answered it and the service whose route the interceptor stands in front of.
    async fn intercepted(
        &self,
        host: Host,
        request: Request<Incoming>,
        mut intercepted: Response<Bytes>,
    ) -> (Response<Full<Bytes>>, Answerer, Option<&'static str>) {
        let service = self.matched_service(host, &request);
        // Reading the body keeps the connection open for the client's retry.
        discard(request.into_body()).await;
        let by = intercepted
            .extensions_mut()
            .remove::<FaultName>()
            .map_or(Answerer::Interceptor, |name| Answerer::Fault(name.0));
        (intercepted.map(Full::new), by, service)
    }

    /// Holds a request that arrived on the listener for `host` for the delay a provider sets, such
    /// as a latency fault rule, and then gives the answer a provider intercepts it with, such as
    /// an error fault rule. The task waits without blocking the server's thread, so requests held
    /// at the same time wait side by side.
    async fn hold_and_intercept(
        &self,
        host: Host,
        request: &Request<Incoming>,
    ) -> Option<Response<Bytes>> {
        let (method, path, headers) = (request.method(), request.uri().path(), request.headers());
        if let Some(wait) = self.dispatcher.delay(host, method, path, headers) {
            tokio::time::sleep(wait).await;
        }
        self.dispatcher.intercept(host, method, path, headers)
    }

    /// Answers a request that arrived on the listener for `host`, and says what answered it and
    /// the service whose route the request matches, if any.
    async fn answer(
        &self,
        host: Host,
        request: Request<Incoming>,
    ) -> (Response<Full<Bytes>>, Answerer, Option<&'static str>) {
        if host == Host::Portal && manage::is_management(request.uri().path()) {
            let (catalog, origins) = (&self.dispatcher.catalog, &self.dispatcher.origins);
            let response = manage::respond(catalog, &self.management, origins, request).await;
            return (response, Answerer::Management, None);
        }
        if let Some(intercepted) = self.hold_and_intercept(host, &request).await {
            return self.intercepted(host, request, intercepted).await;
        }
        if let Some((refused, by)) = self.identity_refusal(host, &request) {
            let service = self.matched_service(host, &request);
            discard(request.into_body()).await;
            return (refused, by, service);
        }
        let (provider, service, id, template, params) =
            match self
                .dispatcher
                .routes
                .find(host, request.method(), request.uri().path())
            {
                Found::Route {
                    provider,
                    service,
                    id,
                    template,
                    params,
                } => (provider, service, id, template, params),
                Found::OtherMethods(methods) => {
                    let response = answer_unread(request, full(method_not_allowed(&methods))).await;
                    return (response, Answerer::Unrouted, None);
                }
                Found::Nothing if host == Host::Portal => {
                    let (response, by) = self.portal(request.method(), request.uri().path());
                    return (answer_unread(request, response).await, by, None);
                }
                Found::Nothing => {
                    let response = full(self.dispatcher.unrouted(
                        host,
                        request.method(),
                        request.uri().path(),
                    ));
                    let response = answer_unread(request, response).await;
                    return (response, Answerer::Unrouted, None);
                }
            };
        let by = Answerer::Route(id);
        let (parts, mut body) = request.into_parts();
        let limit = route_body_limit(&*provider, id);
        if waits_to_send_too_much(&parts.headers, limit) {
            // Hyper asks for the body only when it is read, so answering now means the client
            // never sends it.
            return (too_large(), by, service);
        }
        let body = match Limited::new(&mut body, limit).collect().await {
            Ok(collected) => collected.to_bytes(),
            Err(error) if error.is::<LengthLimitError>() => {
                discard(body).await;
                return (too_large(), by, service);
            }
            Err(_) => {
                let response = full(text(
                    StatusCode::BAD_REQUEST,
                    "The request body could not be read.\n",
                ));
                return (response, by, service);
            }
        };
        let request = Request::from_parts(parts, body);
        let dispatcher = Arc::clone(&self.dispatcher);
        // A provider may call another host, even this server's, while it answers, so it runs on
        // the blocking pool and the server's thread keeps serving.
        let run = move || dispatcher.call(&*provider, id, template, &params, &request, None);
        let handled = tokio::task::spawn_blocking(run).await;
        let response = match handled {
            Ok(response) => response.map(Full::new),
            Err(error) if error.is_panic() => std::panic::resume_unwind(error.into_panic()),
            Err(_) => full(text(
                StatusCode::SERVICE_UNAVAILABLE,
                "The server is stopping.\n",
            )),
        };
        (response, by, service)
    }

    /// Answers a portal request that no provider route matched: the status report, what the
    /// providers add to the portal and their files, or an embedded file.
    fn portal(&self, method: &Method, path: &str) -> (Response<Full<Bytes>>, Answerer) {
        // Hyper sends HEAD with the response headers and no body.
        if method != Method::GET && method != Method::HEAD {
            let mut response = full(text(
                StatusCode::METHOD_NOT_ALLOWED,
                "Method not allowed.\n",
            ));
            response
                .headers_mut()
                .insert(ALLOW, HeaderValue::from_static("GET, HEAD"));
            return (response, Answerer::Portal);
        }
        if path == "/api/status" {
            let response = status(
                &self.dispatcher.origins,
                &self.dispatcher.catalog.roster().report(),
                &self.listening.report(),
            );
            return (response, Answerer::Portal);
        }
        if path == "/api/portal/extensions" {
            return (extension_list(&self.extensions), Answerer::Portal);
        }
        if let Some(file) = path.strip_prefix("/extensions/") {
            return match manage::decode(file).and_then(|file| self.extensions.file(&file)) {
                Some(file) => (extension_file(&file), Answerer::Portal),
                None => (not_found(), Answerer::Unrouted),
            };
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

/// Answers with what the installed providers add to the portal, and the providers whose
/// declarations were left out. The list follows the executable, so no cache keeps it.
fn extension_list(extensions: &PortalExtensions) -> Response<Full<Bytes>> {
    let mut response = full(azure_double_provider::response::json(
        StatusCode::OK,
        &extensions.descriptor(),
    ));
    let headers = response.headers_mut();
    headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    response
}

/// Answers with a file of an installed provider or of the extension host, in the type its
/// extension gives, which a browser never reads as another type.
fn extension_file(file: &File) -> Response<Full<Bytes>> {
    let mut response = Response::new(Full::new(Bytes::from_static(file.bytes)));
    let headers = response.headers_mut();
    headers.insert(CONTENT_TYPE, HeaderValue::from_static(file.content_type()));
    headers.insert(X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    response
}

/// The status report of the hosts at `origins`. `addressing` says how they're named: `named` for
/// Azure Double's own cloud, or `localhost` for the default. `endpoints` gives each running host's
/// origin, as `start --output json` does, and `bindAddresses` gives its listening addresses.
/// `cloud` is the registration of the cloud the running hosts serve, when
/// Resource Manager, the authority, and Microsoft Graph run, which `azure-double cloud register`
/// reads.
fn status(
    origins: &Origins,
    providers: &serde_json::Value,
    binds: &BTreeMap<&str, Vec<IpAddr>>,
) -> Response<Full<Bytes>> {
    let portal = origins.get(Host::Portal).unwrap_or_default();
    let addressing = if origins.cloud().suffix.is_some() {
        "named"
    } else {
        "localhost"
    };
    let mut body = serde_json::json!({
        "status": "ready",
        "version": env!("AZURE_DOUBLE_BUILD_VERSION"),
        "portal": {"status": "running", "address": portal},
        "capabilities": cli::CAPABILITIES,
        "providers": providers,
        "addressing": addressing,
        "endpoints": cli::endpoints(origins),
        "bindAddresses": binds,
    });
    if let Some(cloud) = cli::Registration::of(origins) {
        body["cloud"] = cloud.to_json();
    }
    azure_double_provider::response::json(StatusCode::OK, &body).map(Full::new)
}

/// `response`, with a body the listener sends.
fn full(response: Response<Bytes>) -> Response<Full<Bytes>> {
    response.map(Full::new)
}

/// Answers 405 with an `Allow` header that lists `methods` in the order their routes are
/// declared.
pub(super) fn method_not_allowed(methods: &[&Method]) -> Response<Bytes> {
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

/// Whether a request's `X-IDENTITY-HEADER` header is exactly `secret`, the App Service secret
/// that App Service clients read from `IDENTITY_HEADER`. The comparison takes the same time
/// wherever the values first differ, so the answer's timing doesn't reveal the secret.
fn carries_secret(headers: &HeaderMap, secret: Option<&str>) -> bool {
    let (Some(sent), Some(secret)) = (headers.get("x-identity-header"), secret) else {
        return false;
    };
    let (sent, secret) = (sent.as_bytes(), secret.as_bytes());
    sent.len() == secret.len()
        && sent
            .iter()
            .zip(secret)
            .fold(0, |difference, (a, b)| difference | (a ^ b))
            == 0
}

/// The largest body that the route `id` of `provider` receives.
#[expect(
    clippy::disallowed_methods,
    reason = "the server's table of routes gives the ID"
)]
fn route_body_limit(provider: &dyn Provider, id: &'static str) -> usize {
    body_limit(provider.body_limit(RouteId::new(id)))
}

/// The largest body that a route or management operation receives when its provider declares
/// `declared`: no less than [`BODY_LIMIT`].
pub(super) fn body_limit(declared: usize) -> usize {
    declared.max(BODY_LIMIT)
}

/// Reports whether the request announces a body over `limit` bytes and waits for
/// `100 Continue` before it sends it.
pub(super) fn waits_to_send_too_much(headers: &HeaderMap, limit: usize) -> bool {
    let expects_continue = waits_to_continue(headers);
    let announced = headers
        .get(CONTENT_LENGTH)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<u64>().ok());
    expects_continue && announced.is_some_and(|length| length > limit as u64)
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

/// The `403` with an empty body for an App Service token request without the secret. The REST
/// endpoint reference (<https://learn.microsoft.com/en-us/azure/app-service/overview-managed-identity#rest-endpoint-reference>)
/// gives no error response. App Service on Linux in West US 3 answered this way.
fn identity_header_refused() -> Response<Full<Bytes>> {
    let mut response = Response::new(Full::new(Bytes::new()));
    *response.status_mut() = StatusCode::FORBIDDEN;
    response
}

/// The `400` for an IMDS token request whose `Metadata` header isn't `true` in lowercase: the
/// error `bad_request_102` with the description `Required metadata header not specified`, which
/// IMDS documents for that request
/// (<https://learn.microsoft.com/en-us/entra/identity/managed-identities-azure-resources/how-to-use-vm-token#http-response-reference>),
/// in the `error` and `error_description` fields that the same page gives an error body.
fn metadata_header_missing() -> Response<Full<Bytes>> {
    json_error(
        StatusCode::BAD_REQUEST,
        r#"{"error":"bad_request_102","error_description":"Required metadata header not specified"}"#,
    )
}

fn json_error(status: StatusCode, body: &'static str) -> Response<Full<Bytes>> {
    let mut response = Response::new(Full::new(Bytes::from_static(body.as_bytes())));
    *response.status_mut() = status;
    response
        .headers_mut()
        .insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    response
}

fn too_large() -> Response<Full<Bytes>> {
    full(text(
        StatusCode::PAYLOAD_TOO_LARGE,
        "Request body too large.\n",
    ))
}

fn not_found() -> Response<Full<Bytes>> {
    full(text(StatusCode::NOT_FOUND, "Not found.\n"))
}

/// Answers a request on a service listener that no route serves: `501` with an error in the
/// format that Azure services use, `{"error":{"code":...,"message":...}}`, naming the method and
/// path. A `404` would tell a client that the resource doesn't exist, and some clients act on
/// that: `az group exists` prints `false`. azure-core doesn't retry `501`, so a client reports it
/// at once.
pub(super) fn not_implemented(method: &Method, path: &str) -> Response<Bytes> {
    let body = serde_json::json!({
        "error": {
            "code": "NotImplemented",
            "message": format!("Azure Double doesn't emulate {method} {path}."),
        }
    });
    azure_double_provider::response::json(StatusCode::NOT_IMPLEMENTED, &body)
}

/// Answers 503 for a request to the listener of a service that isn't running, naming the service
/// and the option that starts it.
pub(super) fn service_not_started(message: &str) -> Response<Bytes> {
    let body = serde_json::json!({
        "error": { "code": "ServiceNotStarted", "message": message }
    });
    azure_double_provider::response::json(StatusCode::SERVICE_UNAVAILABLE, &body)
}

/// A plain-text answer with `status` and `body`, which a listener sends through [`full`].
fn text(status: StatusCode, body: &'static str) -> Response<Bytes> {
    let mut response = Response::new(Bytes::from_static(body.as_bytes()));
    *response.status_mut() = status;
    response.headers_mut().insert(
        CONTENT_TYPE,
        HeaderValue::from_static("text/plain; charset=utf-8"),
    );
    response
}
