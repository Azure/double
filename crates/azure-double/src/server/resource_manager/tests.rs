//! Resource Manager's in-process dispatch and checks, through a running server: a test type that
//! no core file names declares access on its routes, a test provider dispatches to it through
//! [`Call::resource_manager`], and each answer arrives over HTTP.

use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::Duration;

use azure_double_ambient::{ServiceClock, SystemClock};
use azure_double_arm::ResourceManager as Arm;
use azure_double_directory::Directory;
use azure_double_keyvault::KeyVault;
use azure_double_provider::cloud::CloudProfile;
use azure_double_provider::http::{Method, StatusCode};
use azure_double_provider::registry::{Built, Declaration, Handles, Registry};
use azure_double_provider::resources::{Resources, Scopes, is_under};
use azure_double_provider::response::json;
use azure_double_provider::{
    Access, Admission, Ask, Authorizer, Bytes, Call, Decision, Dispatch, Host, Manage, Origins,
    Plane, Principal, Provider, Reason, Refusal, Response, Route, Standard, Verdict, routes,
};
use serde_json::{Value, json as value};

use crate::Faults;
use crate::management::Catalog;
use crate::requests::Requests;
use crate::server::{Listener, Services, Transport, run_until};

/// The longest a test waits for any one step before it fails.
const STEP_LIMIT: Duration = Duration::from_secs(10);

const TENANT: &str = "11111111-1111-4111-8111-111111111111";
const SUBSCRIPTION: &str = "aaaaaaaa-0000-4000-8000-000000000001";
const UNKNOWN_SUBSCRIPTION: &str = "cccccccc-0000-4000-8000-000000000004";
/// A subscription of [`TENANT`] in the `Disabled` state, which refuses writes.
const DISABLED_SUBSCRIPTION: &str = "aaaaaaaa-0000-4000-8000-000000000002";
/// The object ID of the caller the relay dispatches as.
const CALLER: &str = "99999999-9999-4999-8999-999999999999";
/// The one api-version the widget routes serve.
const WIDGET_VERSION: &str = "2030-01-01";
const GROUP_VERSION: &str = "api-version=2024-11-01";
/// How long a resource group's delete runs in service time before the group is gone.
const GROUP_DELETE: Duration = Duration::from_secs(10);

/// The path of the widget `name` in the group `group` of `subscription`, at `query`.
fn widget(subscription: &str, group: &str, name: &str, query: &str) -> String {
    format!(
        "/subscriptions/{subscription}/resourceGroups/{group}/providers/Microsoft.Example/widgets/{name}{query}"
    )
}

/// A resource type that only this test declares, `Microsoft.Example/widgets`, behind Resource
/// Manager's checks. Each handler answers with what it received, and counts its calls.
#[derive(Default)]
struct Widgets {
    handled: AtomicUsize,
}

const WIDGET: &str = "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.Example/widgets/{widgetName}";

routes! {
    /// A request that [`Widgets`] answers. `Plain` declares no access.
    enum WidgetRoute<'a> on ResourceManager {
        #[route(PUT, WIDGET)]
        Put { subscriptionId, resourceGroupName, widgetName } = "widget-put",
        #[route(GET, WIDGET)]
        Get { subscriptionId, resourceGroupName, widgetName } = "widget-get",
        #[route(DELETE, WIDGET)]
        Delete { subscriptionId, resourceGroupName, widgetName } = "widget-delete",
        #[route(GET, "/subscriptions/{subscriptionId}/plain")]
        Plain { subscriptionId } = "plain",
    }
}

impl Provider for Widgets {
    fn routes(&self) -> Vec<Route> {
        WidgetRoute::routes()
    }

    fn access(&self, call: &Call<'_>) -> Option<Access> {
        let action = match WidgetRoute::of(call)? {
            WidgetRoute::Put { .. } => "Microsoft.Example/widgets/write",
            WidgetRoute::Get { .. } => "Microsoft.Example/widgets/read",
            WidgetRoute::Delete { .. } => "Microsoft.Example/widgets/delete",
            WidgetRoute::Plain { .. } => return None,
        };
        Some(Access {
            action,
            api_versions: &[WIDGET_VERSION],
            unsupported_version: unsupported_widget_version,
        })
    }

    fn handle(&self, call: &Call<'_>) -> Response {
        self.handled.fetch_add(1, Ordering::SeqCst);
        let route = WidgetRoute::of(call).expect("one of the widget routes");
        let status = match route {
            WidgetRoute::Put { .. } => StatusCode::CREATED,
            WidgetRoute::Get { .. } | WidgetRoute::Delete { .. } | WidgetRoute::Plain { .. } => {
                StatusCode::OK
            }
        };
        #[expect(
            clippy::disallowed_methods,
            reason = "the answer shows which route matched"
        )]
        let id = route.id().text();
        let mut response = json(
            status,
            &value!({
                "route": id,
                "admitted": call.admitted.as_ref().map(|principal| &principal.object_id),
                "ifMatch": call.request.headers().get("if-match")
                    .and_then(|tag| tag.to_str().ok()),
                "body": String::from_utf8_lossy(call.request.body()),
            }),
        );
        response.headers_mut().insert(
            "x-widget",
            "as the handler wrote it".parse().expect("a header"),
        );
        response
    }
}

/// The widget routes' refusal of an api-version they don't serve, naming every version sent.
fn unsupported_widget_version(sent: &[&str]) -> Response {
    json(
        StatusCode::BAD_REQUEST,
        &value!({"error": {"code": "UnsupportedWidgetVersion", "sent": sent}}),
    )
}

/// A provider that dispatches through Resource Manager: `POST /relay` reads a method, a path, an
/// optional `If-Match` and a body from its JSON body, dispatches them as [`CALLER`] in
/// [`TENANT`], and answers with the dispatched answer as it is. It serves `POST /relay` on its
/// host.
struct Relay(Host);

impl Provider for Relay {
    #[expect(
        clippy::disallowed_methods,
        reason = "`routes!` takes only a host that is known when the test compiles"
    )]
    fn routes(&self) -> Vec<Route> {
        vec![Route::new("relay", self.0, Method::POST, "/relay", None)]
    }

    fn handle(&self, call: &Call<'_>) -> Response {
        let sent: Value = serde_json::from_slice(call.request.body()).expect("a JSON body");
        let method = sent["method"]
            .as_str()
            .and_then(|method| method.parse::<Method>().ok())
            .expect("a method");
        call.resource_manager.dispatch(Dispatch {
            method,
            path_and_query: sent["path"].as_str().expect("a path"),
            principal: Principal::verified(CALLER.to_owned(), Some(TENANT.to_owned())),
            body: Bytes::from(sent["body"].as_str().unwrap_or_default().to_owned()),
            if_match: sent["ifMatch"].as_str(),
        })
    }
}

const DEPLOYMENT: &str = "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.Example/deployments/{deploymentName}";

/// What one write that the deployment type dispatched answered: the status code, the body as
/// JSON, or `null` when it isn't JSON, and when the dispatch returned on the dispatching thread,
/// as the monotonic reading of the host clock the test providers share.
#[derive(Debug)]
struct Child {
    status: u16,
    body: Value,
    finished: Duration,
}

/// A deployment type that only this test declares, `Microsoft.Example/deployments`, behind
/// Resource Manager's checks. Its `PUT` answers `201` with `provisioningState` `Accepted` at once.
/// Once its handler has returned, it dispatches each write its body lists, in order, as the caller
/// the checks admitted, through the clone of [`Call::resource_manager`] that it keeps on a thread
/// of its own, and sends what the writes answered to `deployed`, with when each returned on
/// `clock`.
struct Deployer {
    deployed: mpsc::Sender<Vec<Child>>,
    clock: SystemClock,
}

routes! {
    /// A request that [`Deployer`] answers.
    enum DeploymentRoute<'a> on ResourceManager {
        #[route(PUT, DEPLOYMENT)]
        Put { subscriptionId, resourceGroupName, deploymentName } = "deployment-put",
    }
}

impl Provider for Deployer {
    fn routes(&self) -> Vec<Route> {
        DeploymentRoute::routes()
    }

    fn access(&self, _call: &Call<'_>) -> Option<Access> {
        Some(Access {
            action: "Microsoft.Example/deployments/write",
            api_versions: &[WIDGET_VERSION],
            unsupported_version: unsupported_widget_version,
        })
    }

    fn handle(&self, call: &Call<'_>) -> Response {
        let writes: Vec<Value> = serde_json::from_slice(call.request.body()).expect("an array");
        let resource_manager = Arc::clone(&call.resource_manager);
        let principal = call.admitted.clone().expect("the checks admitted a caller");
        let deployed = self.deployed.clone();
        let clock = self.clock;
        let (_answering, answered) = mpsc::channel::<()>();
        thread::spawn(move || {
            // Nothing is ever sent, so the wait ends when the handler returns and drops its end.
            answered.recv().expect_err("the handler sends nothing");
            let children = writes
                .iter()
                .map(|write| {
                    let answer = resource_manager.dispatch(Dispatch {
                        method: write["method"]
                            .as_str()
                            .and_then(|method| method.parse().ok())
                            .expect("a method"),
                        path_and_query: write["path"].as_str().expect("a path"),
                        principal: principal.clone(),
                        body: Bytes::from(write["body"].to_string()),
                        if_match: None,
                    });
                    let finished = clock.now().monotonic;
                    Child {
                        status: answer.status().as_u16(),
                        body: serde_json::from_slice(answer.body()).unwrap_or(Value::Null),
                        finished,
                    }
                })
                .collect();
            // A test that has finished no longer waits.
            let _delivered = deployed.send(children);
        });
        json(
            StatusCode::CREATED,
            &value!({"properties": {"provisioningState": "Accepted"}}),
        )
    }
}

const KEEPER: &str = "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.Example/keepers/{keeperName}";

/// What a test holds of the handle [`Keeper`] keeps: the sender that lets the keeper's thread
/// dispatch, and the receiver of what that write answered.
type Kept = (mpsc::Sender<()>, mpsc::Receiver<Child>);

/// A type that only this test declares, `Microsoft.Example/keepers`, without Resource Manager's
/// checks. Its `PUT` answers `201` at once and keeps the clone of [`Call::resource_manager`] on a
/// thread of its own, which waits until the test releases it and then dispatches a `PUT` to the
/// path the request's body names, with when that write returned on `clock`. The keeper alone holds
/// `kept`, so its receiver reports disconnected once the keeper is dropped.
struct Keeper {
    kept: mpsc::Sender<Kept>,
    clock: SystemClock,
}

routes! {
    /// A request that [`Keeper`] answers.
    enum KeeperRoute<'a> on ResourceManager {
        #[route(PUT, KEEPER)]
        Put { subscriptionId, resourceGroupName, keeperName } = "keeper-put",
    }
}

impl Provider for Keeper {
    fn routes(&self) -> Vec<Route> {
        KeeperRoute::routes()
    }

    fn handle(&self, call: &Call<'_>) -> Response {
        let path = String::from_utf8(call.request.body().to_vec()).expect("a path");
        let resource_manager = Arc::clone(&call.resource_manager);
        let clock = self.clock;
        let (release, released) = mpsc::channel::<()>();
        let (answering, answered) = mpsc::channel();
        thread::spawn(move || {
            // The wait ends when the test releases the thread or drops its end.
            let _released = released.recv();
            let answer = resource_manager.dispatch(Dispatch {
                method: Method::PUT,
                path_and_query: &path,
                principal: Principal::verified(CALLER.to_owned(), None),
                body: Bytes::from_static(br#"{"size":1}"#),
                if_match: None,
            });
            let finished = clock.now().monotonic;
            // A test that has finished no longer waits.
            let _delivered = answering.send(Child {
                status: answer.status().as_u16(),
                body: serde_json::from_slice(answer.body()).unwrap_or(Value::Null),
                finished,
            });
        });
        // A test that has finished no longer waits.
        let _kept = self.kept.send((release, answered));
        json(StatusCode::CREATED, &value!("kept"))
    }
}

/// What a test holds of a write [`Latch`] holds: the sender that ends the hold.
type Held = mpsc::Sender<()>;

/// Holds each `PUT` to a Resource Manager path that ends in `/held`, as a latency rule holds a
/// request, until the test ends the hold: it sends the test a [`Held`], waits until the test sends
/// on it or drops it, and then holds the request for no further time.
struct Latch {
    held: mpsc::Sender<Held>,
}

impl Provider for Latch {
    fn routes(&self) -> Vec<Route> {
        Vec::new()
    }

    fn handle(&self, _call: &Call<'_>) -> Response {
        unreachable!("the latch serves no route")
    }

    fn delay(
        &self,
        host: Host,
        method: &Method,
        path: &str,
        _headers: &azure_double_provider::http::HeaderMap,
    ) -> Option<Duration> {
        if host != Host::ResourceManager || method != Method::PUT || !path.ends_with("/held") {
            return None;
        }
        let (release, released) = mpsc::channel::<()>();
        // A test that has finished no longer waits.
        if self.held.send(release).is_ok() {
            // The hold ends when the test sends on, or drops, its end.
            let _released = released.recv();
        }
        Some(Duration::ZERO)
    }
}

/// What a test holds of a write [`Boundary`] stopped: the sender that lets the write go on to its
/// latency rule, and the receiver of when it went on, as the monotonic reading of the host clock
/// the test providers share.
type Reached = (mpsc::Sender<()>, mpsc::Receiver<Duration>);

/// Stops each `PUT` to a Resource Manager path that ends in `/slow` where its latency hold starts,
/// before any latency rule is asked about it, until the test lets it go on: it sends the test a
/// [`Reached`], waits until the test sends on it or drops it, and sends back when the write went
/// on, read on the dispatching thread from `clock`. It holds the request for no time itself, so
/// the latency rule that follows it holds the request as it would without it.
struct Boundary {
    reached: mpsc::Sender<Reached>,
    clock: SystemClock,
}

impl Provider for Boundary {
    fn routes(&self) -> Vec<Route> {
        Vec::new()
    }

    fn handle(&self, _call: &Call<'_>) -> Response {
        unreachable!("the boundary serves no route")
    }

    fn delay(
        &self,
        host: Host,
        method: &Method,
        path: &str,
        _headers: &azure_double_provider::http::HeaderMap,
    ) -> Option<Duration> {
        if host != Host::ResourceManager || method != Method::PUT || !path.ends_with("/slow") {
            return None;
        }
        let (proceed, proceeding) = mpsc::channel::<()>();
        let (resuming, resumed) = mpsc::channel();
        // A test that has finished no longer waits.
        if self.reached.send((proceed, resumed)).is_ok() {
            // The wait ends when the test sends on, or drops, its end.
            let _proceeding = proceeding.recv();
            // A test that has finished no longer waits.
            let _sent = resuming.send(self.clock.now().monotonic);
        }
        None
    }
}

/// A fault rule: it answers every `PUT` to a Resource Manager path that ends in `/faulted` before
/// any route does. It counts each request it is asked about in `asked`, and it is the first
/// interceptor, so `asked` counts every request that reaches the interceptors.
struct Faulty {
    asked: Arc<AtomicUsize>,
}

impl Provider for Faulty {
    fn routes(&self) -> Vec<Route> {
        Vec::new()
    }

    fn handle(&self, _call: &Call<'_>) -> Response {
        unreachable!("the fault rule serves no route")
    }

    fn intercept(
        &self,
        host: Host,
        method: &Method,
        path: &str,
        _headers: &azure_double_provider::http::HeaderMap,
    ) -> Option<Response> {
        self.asked.fetch_add(1, Ordering::SeqCst);
        (host == Host::ResourceManager && method == Method::PUT && path.ends_with("/faulted")).then(
            || {
                json(
                    StatusCode::SERVICE_UNAVAILABLE,
                    &value!("the fault's answer"),
                )
            },
        )
    }
}

/// The resource group whose scope refuses every write, as a group whose delete is in progress
/// does.
const CLOSING: &str = "/subscriptions/aaaaaaaa-0000-4000-8000-000000000001/resourceGroups/closing";

/// The scope of the group [`CLOSING`], registered with the instance's resource index.
struct Closing;

impl Scopes for Closing {
    fn refuse_write(&self, path: &str, _resources: &Resources) -> Option<Response> {
        let answer = || json(StatusCode::CONFLICT, &value!("the scope's answer"));
        is_under(path, CLOSING).then(answer)
    }
}

const GADGET: &str = "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.Example/gadgets/{gadgetName}";

routes! {
    /// A request that [`Gadgets`] answers.
    enum GadgetRoute<'a> on ResourceManager {
        #[route(PUT, GADGET)]
        Put { subscriptionId, resourceGroupName, gadgetName } = "gadget-put",
    }
}

/// A resource type that only this test declares, `Microsoft.Example/gadgets`, whose `PUT` handler
/// runs its own checks: it asks its gate whether the caller may write, and answers `201` when the
/// gate lets the write through.
struct Gadgets;

impl Provider for Gadgets {
    fn routes(&self) -> Vec<Route> {
        GadgetRoute::routes()
    }

    fn handle(&self, call: &Call<'_>) -> Response {
        let ask = Ask {
            plane: Plane::Control,
            host: Host::ResourceManager,
            request: call.request,
            action: "Microsoft.Example/gadgets/write",
            scope: call.request.uri().path(),
            verdict: Verdict::Accepted(Principal::verified("caller".to_owned(), None)),
        };
        match call.gate.decide(ask) {
            Decision::Allow { .. } => json(StatusCode::CREATED, &value!("written")),
            Decision::Deny { response, .. } => response,
        }
    }
}

/// Lets each refusal that offers an identity through, as that identity, and keeps every other
/// verdict.
#[derive(Debug)]
struct LetsRefusalsThrough;

impl Authorizer for LetsRefusalsThrough {
    fn decide(&self, ask: Ask<'_>) -> Decision {
        match ask.verdict {
            Verdict::Refused(Refusal {
                stage,
                accept_all: Some(principal),
                ..
            }) => Decision::Allow {
                principal,
                reason: Reason::AcceptAll { overridden: stage },
            },
            verdict => Standard.decide(Ask { verdict, ..ask }),
        }
    }
}

/// A caller with no role on any widget: it lets resource group and deployment writes through as
/// [`LetsRefusalsThrough`] does, so a test can create a group and start a deployment, and refuses
/// everything else with one fixed `403`.
#[derive(Debug)]
struct NoWidgetRole;

impl Authorizer for NoWidgetRole {
    fn decide(&self, ask: Ask<'_>) -> Decision {
        if matches!(
            ask.action,
            "Microsoft.Resources/subscriptions/resourceGroups/write"
                | "Microsoft.Example/deployments/write"
        ) {
            return LetsRefusalsThrough.decide(ask);
        }
        Decision::Deny {
            response: json(
                StatusCode::FORBIDDEN,
                &value!({"error": {"code": "AuthorizationFailed", "message": "no role"}}),
            ),
            reason: Reason::Provider,
        }
    }
}

/// Lets each request through as [`LetsRefusalsThrough`] does, and sends the action and scope of
/// each widget decision to the test.
#[derive(Debug)]
struct SendsScopes(mpsc::Sender<(String, String)>);

impl Authorizer for SendsScopes {
    fn decide(&self, ask: Ask<'_>) -> Decision {
        if ask.action.starts_with("Microsoft.Example/widgets/") {
            self.0
                .send((ask.action.to_owned(), ask.scope.to_owned()))
                .expect("the test receives each scope");
        }
        LetsRefusalsThrough.decide(ask)
    }
}

/// The Key Vault service, which counts the calls its handler receives.
struct CountedVaults {
    vault: KeyVault,
    handled: Arc<AtomicUsize>,
}

impl Provider for CountedVaults {
    fn routes(&self) -> Vec<Route> {
        self.vault.routes()
    }

    fn access(&self, call: &Call<'_>) -> Option<Access> {
        self.vault.access(call)
    }

    fn handle(&self, call: &Call<'_>) -> Response {
        self.handled.fetch_add(1, Ordering::SeqCst);
        self.vault.handle(call)
    }
}

/// The running server, the widget type it serves, the number of calls its Key Vault handler
/// received, and the service clock that the server and its Resource Manager read.
struct Server {
    manager: SocketAddr,
    authority: SocketAddr,
    widgets: Arc<Widgets>,
    vaults_handled: Arc<AtomicUsize>,
    /// The instance's fault rules, which the Resource Manager listener and every dispatch pass.
    faults: Arc<Faults>,
    clock: ServiceClock,
    /// Asks the server to stop.
    stop: mpsc::Sender<()>,
}

/// What a test learns from the server's own threads, which only the test's thread reads, so the
/// [`Server`] stays shareable between threads.
struct Watch {
    /// What the writes of each deployment answered, once the deployment type has dispatched them
    /// all.
    deployed: mpsc::Receiver<Vec<Child>>,
    /// What the test holds of each handle the keeper type keeps; it reports disconnected once the
    /// keeper type is dropped.
    kept: mpsc::Receiver<Kept>,
    /// What the test holds of each write the latch holds, once the latch holds it.
    held: mpsc::Receiver<Held>,
    /// What the test holds of each write the boundary stopped, once the boundary stops it.
    reached: mpsc::Receiver<Reached>,
    /// How many requests have reached the interceptors, listener and dispatched alike.
    intercepted: Arc<AtomicUsize>,
    /// Receives whether the server ran without a failure, once it has stopped.
    stopped: mpsc::Receiver<bool>,
}

impl Watch {
    /// What the writes of the next deployment answered, once the deployment type has dispatched
    /// them all.
    fn writes(&self) -> Vec<Child> {
        self.deployed
            .recv_timeout(STEP_LIMIT)
            .expect("the deployment dispatches its writes")
    }
}

impl Server {
    /// Starts the server with the Resource Manager service, the widget and gadget types, the relay
    /// and the fault rule on plain-HTTP Resource Manager and authority listeners, with `authorizer`
    /// as its authorization point, a tenant that holds [`SUBSCRIPTION`] and
    /// [`DISABLED_SUBSCRIPTION`], and the scope of [`CLOSING`] in its resource index.
    fn start(authorizer: Arc<dyn Authorizer>) -> Self {
        Self::watched(authorizer).0
    }

    /// Starts the server as [`Server::start`] does, and returns what the test watches with it.
    fn watched(authorizer: Arc<dyn Authorizer>) -> (Self, Watch) {
        Self::with_tenant(authorizer, true, false)
    }

    /// Starts the server as [`Server::start`] does, without the Resource Manager service.
    fn without_resource_manager() -> Self {
        Self::with_tenant(Arc::new(LetsRefusalsThrough), false, false).0
    }

    /// Starts the server as [`Server::start`] does, with the Key Vault service as well, sharing
    /// Resource Manager's directory and resource index.
    fn with_vaults(authorizer: Arc<dyn Authorizer>) -> Self {
        Self::with_tenant(authorizer, true, true).0
    }

    /// Starts the server with the widget and gadget types, the relay, the fault rule and
    /// `authorizer`, with the Resource Manager service and its checks when `resource_manager` is
    /// set, and with the Key Vault service, counting its handler's calls, when `vaults` is set.
    fn with_tenant(
        authorizer: Arc<dyn Authorizer>,
        resource_manager: bool,
        vaults: bool,
    ) -> (Self, Watch) {
        let directory = Directory::new();
        let tenant = value!({
            "organization": {"id": TENANT, "displayName": "Contoso",
                "verifiedDomains": [{"name": "contoso.example"}]},
            "subscriptions": [{"subscriptionId": SUBSCRIPTION, "displayName": "First",
                "state": "Enabled"},
                {"subscriptionId": DISABLED_SUBSCRIPTION, "displayName": "Disabled",
                "state": "Disabled"}]
        });
        directory
            .import(tenant.as_object().expect("an object"), None)
            .expect("the tenant imports");
        let resources = Resources::default();
        let directory = Arc::new(directory);
        let widgets = Arc::new(Widgets::default());
        let faults = Arc::new(Faults::default());
        let (sending, deployed) = mpsc::channel();
        let (keeping, kept) = mpsc::channel();
        let (holding, held) = mpsc::channel();
        let (reaching, reached) = mpsc::channel();
        let intercepted = Arc::new(AtomicUsize::new(0));
        // The test providers that read the host's clock share one origin, so their readings
        // compare.
        let host_clock = SystemClock::new();
        let mut providers: Vec<Arc<dyn Provider>> = vec![
            Arc::new(Faulty {
                asked: Arc::clone(&intercepted),
            }),
            Arc::new(Boundary {
                reached: reaching,
                clock: host_clock,
            }),
            Arc::clone(&faults) as Arc<dyn Provider>,
            Arc::new(Latch { held: holding }),
            Arc::clone(&widgets) as Arc<dyn Provider>,
            Arc::new(Gadgets),
            Arc::new(Relay(Host::ResourceManager)),
            Arc::new(Deployer {
                deployed: sending,
                clock: host_clock,
            }),
            Arc::new(Keeper {
                kept: keeping,
                clock: host_clock,
            }),
        ];
        let clock = ServiceClock::new();
        let mut admission = None;
        if resource_manager {
            let arm =
                Arm::new(Arc::clone(&directory), clock.clone()).with_resources(resources.clone());
            admission = Some(arm.admission());
            providers.insert(1, Arc::new(arm));
        }
        let vaults_handled = Arc::new(AtomicUsize::new(0));
        if vaults {
            let vault = KeyVault::with_clock(directory, ServiceClock::new());
            providers.push(Arc::new(CountedVaults {
                vault: vault.with_resources(resources.clone()),
                handled: Arc::clone(&vaults_handled),
            }));
        }
        let catalog = Catalog::new(&providers).expect("the providers' operations are valid");
        let (mut server, stopped) = Self::serving(
            providers,
            catalog,
            (widgets, faults),
            authorizer,
            admission,
            resources,
            clock,
        );
        server.vaults_handled = vaults_handled;
        let watch = Watch {
            deployed,
            kept,
            held,
            reached,
            intercepted,
            stopped,
        };
        (server, watch)
    }

    /// Starts the server with only the relay, on the authority listener, as the running service
    /// `relay`, and a service `manager` that declares the Resource Manager host and isn't
    /// running, so no running service serves that host.
    fn without_a_resource_manager_service() -> Self {
        let registry = Registry::new(vec![
            Declaration::new("relay", "The relay on the authority host.", |_| {
                Ok(Built::new().provider(Box::new(Relay(Host::Authority))))
            })
            .hosts(&[Host::Authority]),
            Declaration::new("manager", "A Resource Manager that isn't running.", |_| {
                Ok(Built::new())
            })
            .hosts(&[Host::ResourceManager]),
        ]);
        let (started, roster) = registry
            .start(&["relay"], Handles::new())
            .expect("the relay starts")
            .into_parts();
        let providers: Vec<Arc<dyn Provider>> = started
            .into_iter()
            .map(|(_, provider)| Arc::from(provider))
            .collect();
        let catalog = Catalog::new(&providers)
            .expect("the relay declares no operations")
            .with_roster(roster);
        Self::serving(
            providers,
            catalog,
            (Arc::new(Widgets::default()), Arc::new(Faults::default())),
            Arc::new(Standard),
            None,
            Resources::default(),
            ServiceClock::new(),
        )
        .0
    }

    /// Starts the listeners for `providers`, `catalog` and `authorizer`, with `admission` as
    /// Resource Manager's checks when the Resource Manager service runs, `resources` as the
    /// instance's resource index, with the scope of [`CLOSING`] in it, and `clock` as the service
    /// clock. The tests read the widget type and the fault rules in `(widgets, faults)`. The server
    /// stops once the test sends on, or drops, [`Server::stop`], and then drops its providers and
    /// reports whether it ran without a failure on the receiver this returns.
    fn serving(
        providers: Vec<Arc<dyn Provider>>,
        catalog: Catalog,
        (widgets, faults): (Arc<Widgets>, Arc<Faults>),
        authorizer: Arc<dyn Authorizer>,
        admission: Option<Arc<dyn Admission>>,
        resources: Resources,
        clock: ServiceClock,
    ) -> (Self, mpsc::Receiver<bool>) {
        resources.govern("closing", Arc::new(Closing));
        let service_clock = clock.clone();
        let (sender, receiver) = mpsc::channel();
        let (stop, stopping) = mpsc::channel::<()>();
        let (stopped_sender, stopped) = mpsc::channel();
        thread::spawn(move || {
            let listener = |host| Listener {
                port: 0,
                addresses: vec![IpAddr::V4(Ipv4Addr::LOCALHOST)],
                ipv6_loopback: false,
                localhost_name: false,
                transport: Transport::Http(host),
            };
            let listeners = vec![listener(Host::ResourceManager), listener(Host::Authority)];
            let ready = |_: &_, addresses: &[Vec<SocketAddr>]| {
                sender
                    .send((addresses[0][0], addresses[1][0]))
                    .map_err(|_stopped| std::io::Error::other("the test stopped waiting"))
            };
            let until = async move {
                // The wait ends when the test asks the server to stop or drops its end.
                let _requested = tokio::task::spawn_blocking(move || stopping.recv()).await;
            };
            let ran = run_until(
                listeners,
                &providers,
                catalog,
                Services {
                    service_clock,
                    requests: Arc::new(Requests::default()),
                    authorizer,
                    resources,
                    admission,
                    streams: Vec::new(),
                    service_names: Vec::new(),
                },
                None,
                CloudProfile::public(),
                ready,
                until,
            );
            drop(providers);
            // A test that has finished no longer waits.
            let _reported = stopped_sender.send(ran.is_ok());
        });
        let (manager, authority) = receiver
            .recv_timeout(STEP_LIMIT)
            .expect("the server reports it's ready");
        let server = Self {
            manager,
            authority,
            widgets,
            vaults_handled: Arc::default(),
            faults,
            clock,
            stop,
        };
        (server, stopped)
    }

    /// Sends `method path` with `body` and no token to the Resource Manager listener, and returns
    /// the answer.
    fn send(&self, method: &str, path: &str, body: &str) -> Answer {
        Self::send_to(self.manager, method, path, body)
    }

    /// Sends `method path` with `body` and no token to the listener at `address`, and returns the
    /// answer.
    fn send_to(address: SocketAddr, method: &str, path: &str, body: &str) -> Answer {
        let mut stream = TcpStream::connect(address).expect("the listener accepts");
        stream
            .set_read_timeout(Some(STEP_LIMIT * 2))
            .expect("the timeout is valid");
        let request = format!(
            "{method} {path} HTTP/1.1\r\nHost: {address}\r\nContent-Type: application/json\r\n\
             Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        stream
            .write_all(request.as_bytes())
            .expect("the request is sent");
        let mut response = String::new();
        stream
            .read_to_string(&mut response)
            .expect("the response is text");
        let (head, body) = response
            .split_once("\r\n\r\n")
            .expect("the response has a header block");
        let mut lines = head.lines();
        Answer {
            status: lines
                .next()
                .and_then(|line| line.split(' ').nth(1))
                .and_then(|code| code.parse().ok())
                .expect("a status line"),
            headers: lines.map(str::to_ascii_lowercase).collect(),
            body: body.to_owned(),
        }
    }

    /// Dispatches `method path` with `body` and `if_match` through the relay.
    fn dispatch(&self, method: &str, path: &str, body: &str, if_match: Option<&str>) -> Answer {
        let relayed = value!({"method": method, "path": path, "body": body, "ifMatch": if_match});
        self.send("POST", "/relay", &relayed.to_string())
    }

    /// Creates the group `name` in [`SUBSCRIPTION`] over HTTP, without a token, which the
    /// authorizers of these tests let through as the tenant's synthetic principal.
    fn create_group(&self, name: &str) {
        let created = self.send(
            "PUT",
            &format!("/subscriptions/{SUBSCRIPTION}/resourcegroups/{name}?{GROUP_VERSION}"),
            r#"{"location":"westus"}"#,
        );
        assert_eq!(created.status, 201, "{}", created.body);
    }

    fn handled(&self) -> usize {
        self.widgets.handled.load(Ordering::SeqCst)
    }

    /// Starts the deployment `name` in the group `g` of [`SUBSCRIPTION`] over HTTP, without a
    /// token, to dispatch `writes`, and returns the answer.
    fn deploy(&self, name: &str, writes: &Value) -> Answer {
        let path = format!(
            "/subscriptions/{SUBSCRIPTION}/resourceGroups/g/providers/Microsoft.Example/deployments/{name}?api-version={WIDGET_VERSION}"
        );
        self.send("PUT", &path, &writes.to_string())
    }

    /// Sets the latency rule `name`, which holds the next `PUT` on the Resource Manager host to a
    /// path that `path` matches for `delay`.
    fn hold(&self, name: &str, path: &str, delay: Duration) {
        let input = serde_json::Map::from_iter([
            ("name".to_owned(), value!(name)),
            ("host".to_owned(), value!("resourceManager")),
            ("method".to_owned(), value!("PUT")),
            ("path".to_owned(), value!(path)),
            (
                "latencyMs".to_owned(),
                value!(u64::try_from(delay.as_millis()).expect("a short delay")),
            ),
            ("count".to_owned(), value!(1)),
        ]);
        self.faults
            .manage(&Manage {
                operation: "fault-set",
                input: &input,
                if_match: None,
                origins: &Origins::default(),
            })
            .expect("the latency rule is set");
    }
}

/// An answer: the status code, each header line in lowercase, and the body.
struct Answer {
    status: u16,
    headers: Vec<String>,
    body: String,
}

impl Answer {
    fn json(&self) -> Value {
        serde_json::from_str(&self.body).expect("a JSON body")
    }
}

/// A dispatched `PUT`, `GET` and `DELETE` each reach the test type's handler, through Resource
/// Manager's checks, as the dispatched caller, with the method, body and `If-Match` sent, and
/// the relay returns the handler's answer with its status, headers and body unchanged.
#[test]
fn a_dispatched_put_get_and_delete_reach_a_test_type_as_the_dispatched_caller() {
    let server = Server::start(Arc::new(LetsRefusalsThrough));
    server.create_group("g");
    let path = widget(
        SUBSCRIPTION,
        "g",
        "w",
        &format!("?api-version={WIDGET_VERSION}"),
    );
    for (method, route, status) in [
        ("PUT", "widget-put", 201),
        ("GET", "widget-get", 200),
        ("DELETE", "widget-delete", 200),
    ] {
        let answer = server.dispatch(method, &path, r#"{"size":1}"#, Some("\"v1\""));
        assert_eq!(answer.status, status, "{method}: {}", answer.body);
        assert!(
            answer
                .headers
                .contains(&"x-widget: as the handler wrote it".to_owned()),
            "{method}: {:?}",
            answer.headers
        );
        assert_eq!(
            answer.json(),
            value!({"route": route, "admitted": CALLER, "ifMatch": "\"v1\"",
                "body": r#"{"size":1}"#}),
            "{method}"
        );
    }
    assert_eq!(server.handled(), 3);
}

/// A request from a client to a route that declares access passes the same checks, and its
/// handler receives the caller the authorization point admitted: here the tenant's synthetic
/// principal, since the request carries no token and the point lets that refusal through.
#[test]
fn a_request_from_a_listener_passes_the_checks_and_the_handler_receives_the_admitted_caller() {
    let server = Server::start(Arc::new(LetsRefusalsThrough));
    server.create_group("g");
    let path = widget(
        SUBSCRIPTION,
        "g",
        "w",
        &format!("?api-version={WIDGET_VERSION}"),
    );
    let answer = server.send("PUT", &path, "{}");
    assert_eq!(answer.status, 201, "{}", answer.body);
    assert_eq!(
        answer.json()["admitted"],
        Principal::accept_all(Some(TENANT.to_owned())).object_id
    );
}

/// A fault rule answers a dispatched call before any route, as it answers a request on the
/// Resource Manager listener, and the handler never runs.
#[test]
fn a_fault_rule_answers_a_dispatched_call() {
    let server = Server::start(Arc::new(LetsRefusalsThrough));
    server.create_group("g");
    let path = widget(
        SUBSCRIPTION,
        "g",
        "faulted",
        &format!("?api-version={WIDGET_VERSION}"),
    );
    let answer = server.dispatch("PUT", &path, "{}", None);
    assert_eq!(answer.status, 503, "{}", answer.body);
    assert_eq!(answer.json(), value!("the fault's answer"));
    assert_eq!(server.handled(), 0);
}

/// A caller with no role gets the authorization point's `403`, the same answer whether the group
/// exists, the group doesn't, or no tenant holds the subscription, so it learns nothing about the
/// scope. A request without a token gets the same `403` for an existing and a missing group.
/// The handler never runs. With a role, the scope checks then answer for a missing group and an
/// unknown subscription.
#[test]
fn authorization_comes_before_the_scope_and_reveals_nothing_about_it() {
    let refusing = Server::start(Arc::new(NoWidgetRole));
    refusing.create_group("present");
    let query = format!("?api-version={WIDGET_VERSION}");
    let dispatched: Vec<(u16, String)> = [
        widget(SUBSCRIPTION, "present", "w", &query),
        widget(SUBSCRIPTION, "absent", "w", &query),
        widget(UNKNOWN_SUBSCRIPTION, "absent", "w", &query),
    ]
    .iter()
    .map(|path| {
        let answer = refusing.dispatch("PUT", path, "{}", None);
        (answer.status, answer.body)
    })
    .collect();
    let forbidden = (
        403,
        r#"{"error":{"code":"AuthorizationFailed","message":"no role"}}"#.to_owned(),
    );
    assert_eq!(dispatched, vec![forbidden.clone(); 3]);
    let direct: Vec<(u16, String)> = ["present", "absent"]
        .iter()
        .map(|group| {
            let answer = refusing.send("PUT", &widget(SUBSCRIPTION, group, "w", &query), "{}");
            (answer.status, answer.body)
        })
        .collect();
    assert_eq!(direct, vec![forbidden; 2]);
    assert_eq!(refusing.handled(), 0);

    let allowed = Server::start(Arc::new(LetsRefusalsThrough));
    let absent = allowed.dispatch(
        "PUT",
        &widget(SUBSCRIPTION, "absent", "w", &query),
        "{}",
        None,
    );
    assert_eq!(absent.status, 404, "{}", absent.body);
    assert_eq!(absent.json()["error"]["code"], "ResourceGroupNotFound");
    let unknown = allowed.dispatch(
        "PUT",
        &widget(UNKNOWN_SUBSCRIPTION, "absent", "w", &query),
        "{}",
        None,
    );
    assert_eq!(unknown.status, 404, "{}", unknown.body);
    assert_eq!(unknown.json()["error"]["code"], "SubscriptionNotFound");
    assert_eq!(allowed.handled(), 0);
}

/// The authorization point decides a widget's action on the resource ID Resource Manager builds
/// from the route's template, for a request from a listener and a dispatched one alike: the
/// template's literal segments in their own case, and each captured segment percent-decoded, not
/// the path as sent.
#[test]
fn the_authorization_point_receives_the_resource_id_not_the_path_as_sent() {
    let (sender, scopes) = mpsc::channel();
    let server = Server::start(Arc::new(SendsScopes(sender)));
    server.create_group("My%28Group%29");
    let sent = format!(
        "/SUBSCRIPTIONS/{SUBSCRIPTION}/RESOURCEGROUPS/My%28Group%29/PROVIDERS/MICROSOFT.EXAMPLE/WIDGETS/w%31?api-version={WIDGET_VERSION}"
    );

    let listened = server.send("GET", &sent, "");
    let dispatched = server.dispatch("GET", &sent, "", None);

    assert_eq!(listened.status, 200, "{}", listened.body);
    assert_eq!(dispatched.status, 200, "{}", dispatched.body);
    let id = format!(
        "/subscriptions/{SUBSCRIPTION}/resourceGroups/My(Group)/providers/Microsoft.Example/widgets/w1"
    );
    let read = ("Microsoft.Example/widgets/read".to_owned(), id);
    let asked: Vec<_> = scopes.try_iter().collect();
    assert_eq!(asked, [read.clone(), read]);
}

/// Without the Resource Manager service, a route that declares access gets Azure Double's `501`
/// naming the request, from a listener and from a dispatch, and its handler never runs: no
/// service is there to run the checks the route asks for.
#[test]
fn a_route_that_declares_access_answers_501_without_resource_manager() {
    let server = Server::without_resource_manager();
    let path = widget(SUBSCRIPTION, "g", "w", "");
    let query = format!("?api-version={WIDGET_VERSION}");
    let expected = value!({"error": {"code": "NotImplemented", "message": format!(
        "Azure Double serves PUT {path} only with the arm service, which isn't running."
    )}});
    let direct = server.send("PUT", &format!("{path}{query}"), "{}");
    assert_eq!(direct.status, 501, "{}", direct.body);
    assert_eq!(direct.json(), expected);
    let dispatched = server.dispatch("PUT", &format!("{path}{query}"), "{}", None);
    assert_eq!(dispatched.status, 501, "{}", dispatched.body);
    assert_eq!(dispatched.json(), expected);
    assert_eq!(server.handled(), 0);
}

/// Resource Manager's checks treat `PUT` and `DELETE` as writes: in a subscription whose state
/// refuses writes, each gets `409 ReadOnlyDisabledSubscription`, from a listener and from a
/// dispatch, while a `GET` passes the state check and reaches the group check. No handler runs.
#[test]
fn a_disabled_subscription_refuses_a_widget_write_and_lets_a_read_pass() {
    let server = Server::start(Arc::new(LetsRefusalsThrough));
    let path = widget(
        DISABLED_SUBSCRIPTION,
        "g",
        "w",
        &format!("?api-version={WIDGET_VERSION}"),
    );
    let read_only = value!({"error": {"code": "ReadOnlyDisabledSubscription", "message": format!(
        "The subscription '{DISABLED_SUBSCRIPTION}' is disabled and therefore marked as read \
         only. You cannot perform any write actions on this subscription until it is re-enabled."
    )}});
    for method in ["PUT", "DELETE"] {
        for answer in [
            server.send(method, &path, "{}"),
            server.dispatch(method, &path, "{}", None),
        ] {
            assert_eq!(answer.status, 409, "{method}: {}", answer.body);
            assert_eq!(answer.json(), read_only, "{method}");
        }
    }
    let group_not_found = value!({"error": {"code": "ResourceGroupNotFound",
        "message": "Resource group 'g' could not be found."}});
    for answer in [
        server.send("GET", &path, ""),
        server.dispatch("GET", &path, "", None),
    ] {
        assert_eq!(answer.status, 404, "{}", answer.body);
        assert_eq!(answer.json(), group_not_found);
    }
    assert_eq!(server.handled(), 0);
}

/// Resource Manager's group check settles a group's delete itself. While the delete of an empty
/// group is pending, a widget read through a route that declares access reaches the handler, since
/// a pending delete still counts as present, and a widget write gets the group's `409
/// ResourceGroupBeingDeleted`. Once the stopped service clock moves past the delete's end, a read
/// sent before anything polls the group gets the gateway's `404 ResourceGroupNotFound` without
/// calling the handler, and so does each later `GET`, `PUT` and `DELETE`, sent or dispatched.
#[test]
fn a_pending_group_delete_counts_as_present_and_a_finished_one_answers_404() {
    let server = Server::start(Arc::new(LetsRefusalsThrough));
    server.create_group("gone");
    let start = server
        .clock
        .stop(None)
        .expect("the clock stops")
        .reading
        .instant;
    let group = format!("/subscriptions/{SUBSCRIPTION}/resourcegroups/gone?{GROUP_VERSION}");
    let path = widget(
        SUBSCRIPTION,
        "gone",
        "w",
        &format!("?api-version={WIDGET_VERSION}"),
    );
    let deleting = server.send("DELETE", &group, "");
    assert_eq!(deleting.status, 202, "{}", deleting.body);
    for read in [
        server.send("GET", &path, ""),
        server.dispatch("GET", &path, "", None),
    ] {
        assert_eq!(read.status, 200, "{}", read.body);
        assert_eq!(read.json()["route"], "widget-get");
    }
    assert_eq!(server.handled(), 2);
    for write in [
        server.send("PUT", &path, "{}"),
        server.dispatch("PUT", &path, "{}", None),
    ] {
        assert_eq!(write.status, 409, "{}", write.body);
        assert_eq!(write.json()["error"]["code"], "ResourceGroupBeingDeleted");
    }
    assert_eq!(server.handled(), 2);

    server
        .clock
        .set(start + GROUP_DELETE + Duration::from_secs(1), None)
        .expect("the clock moves past the delete's end");
    let gone = |answer: &Answer, what: &str| {
        assert_eq!(answer.status, 404, "{what}: {}", answer.body);
        assert_eq!(
            answer.json()["error"]["code"],
            "ResourceGroupNotFound",
            "{what}"
        );
        assert!(
            answer
                .headers
                .contains(&"x-ms-failure-cause: gateway".to_owned()),
            "{what}: {:?}",
            answer.headers
        );
    };
    // A read is the first request after the end, and the gate asks the group's scope only about
    // a `PUT`, so only the group check can settle the delete here.
    gone(&server.send("GET", &path, ""), "the first read");
    assert_eq!(server.handled(), 2);
    for method in ["GET", "PUT", "DELETE"] {
        gone(&server.send(method, &path, "{}"), method);
        gone(&server.dispatch(method, &path, "{}", None), method);
    }
    assert_eq!(server.handled(), 2);
    let polled = server.send("GET", &group, "");
    assert_eq!(polled.status, 404, "the delete finished: {}", polled.body);
}

/// A Key Vault vault request passes the same checks: a caller the authorization point refuses
/// gets its `403` for an existing and a missing group alike, and the vault handler never runs.
/// With the refusal let through, a missing group is Resource Manager's `404`.
#[test]
fn a_refused_vault_caller_learns_nothing_about_the_group() {
    let refusing = Server::with_vaults(Arc::new(NoWidgetRole));
    refusing.create_group("present");
    let vault = |group: &str| {
        format!(
            "/subscriptions/{SUBSCRIPTION}/resourceGroups/{group}/providers/Microsoft.KeyVault/vaults/v?api-version=2026-05-15"
        )
    };
    let body = value!({"location": "eastus", "properties": {"tenantId": TENANT,
        "sku": {"family": "A", "name": "standard"}, "accessPolicies": []}})
    .to_string();
    let answers: Vec<(u16, String)> = ["present", "absent"]
        .iter()
        .map(|group| {
            let answer = refusing.send("PUT", &vault(group), &body);
            (answer.status, answer.body)
        })
        .collect();
    let forbidden = (
        403,
        r#"{"error":{"code":"AuthorizationFailed","message":"no role"}}"#.to_owned(),
    );
    assert_eq!(answers, vec![forbidden; 2]);
    assert_eq!(
        refusing.vaults_handled.load(Ordering::SeqCst),
        0,
        "the vault handler never runs for a refused caller"
    );

    let allowed = Server::with_vaults(Arc::new(LetsRefusalsThrough));
    let absent = allowed.send("PUT", &vault("absent"), &body);
    assert_eq!(absent.status, 404, "{}", absent.body);
    assert_eq!(
        absent.json(),
        value!({"error": {"code": "ResourceGroupNotFound",
            "message": "Resource group 'absent' could not be found."}})
    );
}

/// An api-version the route doesn't declare, or a repeated one, gets the route's declared
/// refusal, with every version sent, before the token check and the authorization point. A
/// missing one gets it after both. The handler never runs. A request with neither a token nor a
/// version gets Azure Double's `501`, as the resource group routes answer it.
#[test]
fn an_undeclared_api_version_gets_the_declared_refusal_before_the_handler_runs() {
    let server = Server::start(Arc::new(NoWidgetRole));
    server.create_group("g");
    let path = |query: &str| widget(SUBSCRIPTION, "g", "w", query);
    let refusal =
        |sent: &[&str]| value!({"error": {"code": "UnsupportedWidgetVersion", "sent": sent}});
    let unserved = server.dispatch("PUT", &path("?api-version=1999-01-01"), "{}", None);
    assert_eq!(unserved.status, 400, "{}", unserved.body);
    assert_eq!(unserved.json(), refusal(&["1999-01-01"]));
    let repeated = server.send(
        "PUT",
        &path(&format!(
            "?api-version={WIDGET_VERSION}&api-version={WIDGET_VERSION}"
        )),
        "{}",
    );
    assert_eq!(repeated.status, 400, "{}", repeated.body);
    assert_eq!(repeated.json(), refusal(&[WIDGET_VERSION, WIDGET_VERSION]));
    let direct = server.send("PUT", &path("?api-version=1999-01-01"), "{}");
    assert_eq!(direct.status, 400, "{}", direct.body);
    assert_eq!(direct.json(), refusal(&["1999-01-01"]));
    let neither = server.send("PUT", &path(""), "{}");
    assert_eq!(neither.status, 501, "{}", neither.body);
    assert_eq!(neither.json()["error"]["code"], "NotImplemented");
    // A missing version, unlike the others, waits for the authorization point.
    let denied = server.dispatch("PUT", &path(""), "{}", None);
    assert_eq!(denied.status, 403, "{}", denied.body);
    assert_eq!(denied.json()["error"]["code"], "AuthorizationFailed");
    assert_eq!(server.handled(), 0);

    let allowed = Server::start(Arc::new(LetsRefusalsThrough));
    // No tenant holds the subscription, so the refusal also comes before the scope checks.
    let missing = allowed.dispatch(
        "PUT",
        &widget(UNKNOWN_SUBSCRIPTION, "absent", "w", ""),
        "{}",
        None,
    );
    assert_eq!(missing.status, 400, "{}", missing.body);
    assert_eq!(missing.json(), refusal(&[]));
    assert_eq!(allowed.handled(), 0);
}

/// A route that declares no access receives a dispatched call without Resource Manager's checks
/// and without an admitted caller, as it receives a request from a client, and a dispatch to a
/// path no route serves gets the listener's `501`.
#[test]
fn a_route_without_access_receives_a_dispatched_call_as_before() {
    let server = Server::start(Arc::new(NoWidgetRole));
    let plain = server.dispatch(
        "GET",
        &format!("/subscriptions/{SUBSCRIPTION}/plain"),
        "",
        None,
    );
    assert_eq!(plain.status, 200, "{}", plain.body);
    assert_eq!(plain.json()["admitted"], Value::Null);
    let unrouted = server.dispatch("GET", "/nothing/here", "", None);
    assert_eq!(unrouted.status, 501, "{}", unrouted.body);
    assert_eq!(unrouted.json()["error"]["code"], "NotImplemented");
}

/// A dispatch to a path that only other methods serve gets the listener's `405`, with the same
/// body and `Allow` header, and the handler never runs.
#[test]
fn a_dispatch_to_another_method_gets_the_listeners_405() {
    let server = Server::start(Arc::new(Standard));
    let path = widget(SUBSCRIPTION, "g", "w", "");
    let other = server.dispatch("PATCH", &path, "{}", None);
    let direct = server.send("PATCH", &path, "{}");
    let allow = |answer: &Answer| {
        answer
            .headers
            .iter()
            .find(|line| line.starts_with("allow:"))
            .cloned()
    };
    assert_eq!(other.status, 405, "{}", other.body);
    assert!(allow(&other).is_some(), "{:?}", other.headers);
    assert_eq!(
        (other.status, &other.body, allow(&other)),
        (direct.status, &direct.body, allow(&direct))
    );
    assert_eq!(server.handled(), 0);
}

/// A write into a resource group whose scope refuses writes, as a group whose delete is in
/// progress does, gets the scope's answer when it is dispatched, as it does on the listener: the
/// gate of a dispatched call asks the instance's resource index, as a listener call's gate does.
#[test]
fn a_dispatched_write_gets_the_scopes_refusal_the_listener_gets() {
    let server = Server::start(Arc::new(Standard));
    let closing = format!("{CLOSING}/providers/Microsoft.Example/gadgets/g");
    let dispatched = server.dispatch("PUT", &closing, "{}", None);
    let direct = server.send("PUT", &closing, "{}");
    for (how, answer) in [("dispatched", &dispatched), ("on the listener", &direct)] {
        assert_eq!(answer.status, 409, "{how}: {}", answer.body);
        assert_eq!(answer.json(), value!("the scope's answer"), "{how}");
    }
    let open = closing.replace("/closing/", "/open/");
    let written = server.dispatch("PUT", &open, "{}", None);
    assert_eq!(written.status, 201, "{}", written.body);
}

/// A dispatch of a path no route serves gets the listener's answer when no running service serves
/// the Resource Manager host: `503 ServiceNotStarted`, naming the service that declares the host,
/// as the listener answers the same request.
#[test]
fn a_dispatch_gets_the_listeners_503_when_no_service_serves_the_host() {
    let server = Server::without_a_resource_manager_service();
    let relayed = value!({"method": "GET", "path": "/nothing/here", "body": ""});
    let dispatched = Server::send_to(server.authority, "POST", "/relay", &relayed.to_string());
    let direct = server.send("GET", "/nothing/here", "");
    assert_eq!(dispatched.status, 503, "{}", dispatched.body);
    assert_eq!(
        dispatched.json(),
        value!({"error": {"code": "ServiceNotStarted", "message": "The service 'manager' is not \
            running in this Azure Double. Start Azure Double with --service manager to run it."}})
    );
    assert_eq!(
        (dispatched.status, &dispatched.body),
        (direct.status, &direct.body)
    );
}

/// A dispatch whose `If-Match` can't be a header value, such as one with a line break, can't form
/// a request: it gets Azure Double's `400 InvalidDispatch`, naming the method and path, and no
/// handler runs.
#[test]
fn a_dispatch_that_cant_form_a_request_gets_400_invalid_dispatch() {
    let server = Server::start(Arc::new(Standard));
    let path = widget(
        SUBSCRIPTION,
        "g",
        "w",
        &format!("?api-version={WIDGET_VERSION}"),
    );
    let answer = server.dispatch("PUT", &path, "{}", Some("\"v1\"\r\nX-Injected: 1"));
    assert_eq!(answer.status, 400, "{}", answer.body);
    assert_eq!(
        answer.json(),
        value!({"error": {"code": "InvalidDispatch", "message": format!(
            "Azure Double can't form a request from the dispatch of PUT {path}."
        )}})
    );
    assert_eq!(server.handled(), 0);
}

/// A latency rule on the Resource Manager host holds each write a provider dispatches in-process
/// that it matches for its delay, and then the write reaches its route, which answers as it always
/// does. Writes it holds at the same time wait side by side, so a test can check that independent
/// writes overlap. Once the rule's count runs out, a dispatched write doesn't wait.
#[test]
fn a_latency_rule_holds_dispatched_writes_side_by_side() {
    const DELAY: Duration = Duration::from_millis(1_000);
    let server = Server::start(Arc::new(LetsRefusalsThrough));
    server.create_group("g");
    let input = serde_json::Map::from_iter([
        ("name".to_owned(), value!("slow-widgets")),
        ("host".to_owned(), value!("resourceManager")),
        ("method".to_owned(), value!("PUT")),
        (
            "path".to_owned(),
            value!("/subscriptions/*/resourceGroups/*/providers/Microsoft.Example/widgets/*"),
        ),
        ("latencyMs".to_owned(), value!(1_000)),
        ("count".to_owned(), value!(2)),
    ]);
    server
        .faults
        .manage(&Manage {
            operation: "fault-set",
            input: &input,
            if_match: None,
            origins: &Origins::default(),
        })
        .expect("the latency rule is set");

    let clock = SystemClock::new();
    let put = |name: &str| {
        let path = widget(
            SUBSCRIPTION,
            "g",
            name,
            &format!("?api-version={WIDGET_VERSION}"),
        );
        let sent = clock.now().monotonic;
        let answer = server.dispatch("PUT", &path, r#"{"size":1}"#, None);
        (answer, sent, clock.now().monotonic)
    };
    let started = clock.now().monotonic;
    let writes: Vec<(Answer, Duration, Duration)> = thread::scope(|scope| {
        let writes: Vec<_> = ["a", "b"]
            .into_iter()
            .map(|name| scope.spawn(move || put(name)))
            .collect();
        writes
            .into_iter()
            .map(|write| write.join().expect("no panic"))
            .collect()
    });
    let total = clock.now().monotonic.saturating_sub(started);
    for (answer, sent, read) in &writes {
        assert!(
            read.saturating_sub(*sent) >= DELAY,
            "each write waits: {:?}",
            read.saturating_sub(*sent)
        );
        assert_eq!(answer.status, 201, "{}", answer.body);
        assert_eq!(
            answer.json(),
            value!({"route": "widget-put", "admitted": CALLER, "ifMatch": null,
                "body": r#"{"size":1}"#})
        );
    }
    let first_read = writes.iter().map(|(_, _, read)| *read).min();
    let last_read = writes.iter().map(|(_, _, read)| *read).max();
    let spread = last_read
        .zip(first_read)
        .map(|(last, first)| last.saturating_sub(first));
    assert!(
        spread < Some(DELAY),
        "the answers arrive together, not one delay apart: {spread:?}"
    );
    assert!(total < DELAY * 2, "the waits run side by side: {total:?}");
    assert_eq!(server.handled(), 2);

    let (after, sent, read) = put("c");
    assert!(
        read.saturating_sub(sent) < DELAY,
        "a spent rule holds nothing: {:?}",
        read.saturating_sub(sent)
    );
    assert_eq!(after.status, 201, "{}", after.body);
}

/// The path of the resource group `child` in [`SUBSCRIPTION`], which a deployment creates.
fn child_group() -> String {
    format!("/subscriptions/{SUBSCRIPTION}/resourcegroups/child?{GROUP_VERSION}")
}

/// The resource group that [`Boundary`] stops where its latency hold starts.
fn slow_group() -> String {
    format!("/subscriptions/{SUBSCRIPTION}/resourcegroups/slow?{GROUP_VERSION}")
}

/// A write for a deployment to dispatch: a `PUT` of `body` to `path`.
fn put(path: &str, body: &Value) -> Value {
    value!({"method": "PUT", "path": path, "body": body})
}

/// A provider keeps its Resource Manager after its handler returns and goes on dispatching: the
/// deployment answers `201 Created` with `provisioningState` `Accepted`, and the writes it then
/// dispatches on a thread of its own land as the caller Resource Manager's checks admitted for the
/// deployment, so a later `GET` finds the resource group one of them created.
#[test]
fn a_provider_dispatches_after_its_handler_returns_as_the_admitted_caller() {
    let (server, watch) = Server::watched(Arc::new(LetsRefusalsThrough));
    server.create_group("g");
    let before = server.send("GET", &child_group(), "");
    assert_eq!(before.status, 404, "{}", before.body);
    let widget = widget(
        SUBSCRIPTION,
        "g",
        "w",
        &format!("?api-version={WIDGET_VERSION}"),
    );
    let accepted = server.deploy(
        "d",
        &Value::Array(vec![
            put(&child_group(), &value!({"location": "westus"})),
            put(&widget, &value!({"size": 1})),
        ]),
    );
    assert_eq!(accepted.status, 201, "{}", accepted.body);
    assert_eq!(
        accepted.json(),
        value!({"properties": {"provisioningState": "Accepted"}})
    );
    let children = watch.writes();
    let statuses: Vec<u16> = children.iter().map(|child| child.status).collect();
    assert_eq!(statuses, [201, 201], "{children:?}");
    assert_eq!(
        children[1].body["admitted"],
        Principal::accept_all(Some(TENANT.to_owned())).object_id
    );
    assert_eq!(server.handled(), 1);
    let after = server.send("GET", &child_group(), "");
    assert_eq!(after.status, 200, "{}", after.body);
}

/// A write a provider dispatches after its handler returns passes Resource Manager's checks as the
/// deployment's caller: a caller that may deploy but has no role on any widget gets the
/// authorization point's `403` for the widget it deploys, and the widget's handler never runs.
#[test]
fn a_write_dispatched_after_the_handler_returns_keeps_the_callers_checks() {
    let (server, watch) = Server::watched(Arc::new(NoWidgetRole));
    server.create_group("g");
    let widget = widget(
        SUBSCRIPTION,
        "g",
        "w",
        &format!("?api-version={WIDGET_VERSION}"),
    );
    let accepted = server.deploy("d", &Value::Array(vec![put(&widget, &value!({"size": 1}))]));
    assert_eq!(accepted.status, 201, "{}", accepted.body);
    let children = watch.writes();
    let answers: Vec<(u16, &Value)> = children
        .iter()
        .map(|child| (child.status, &child.body))
        .collect();
    assert_eq!(
        answers,
        [(
            403,
            &value!({"error": {"code": "AuthorizationFailed", "message": "no role"}})
        )]
    );
    assert_eq!(server.handled(), 0);
}

/// A latency rule holds a write a provider dispatches after its handler returns, as it holds one
/// on the listener. The write stops where its hold starts until the test lets it go on, so the
/// deployment has answered `201` and a `GET` finds no group while the write waits there, however
/// long the test's own steps take. The dispatching thread then measures the time from the start
/// of the hold until its dispatch returns, which is at least the rule's delay, and the write lands.
#[test]
fn a_latency_rule_holds_a_write_dispatched_after_the_handler_returns() {
    const DELAY: Duration = Duration::from_millis(1_000);
    let (server, watch) = Server::watched(Arc::new(LetsRefusalsThrough));
    server.create_group("g");
    server.hold("slow-child", "/subscriptions/*/resourceGroups/slow", DELAY);
    let accepted = server.deploy(
        "d",
        &Value::Array(vec![put(&slow_group(), &value!({"location": "westus"}))]),
    );
    assert_eq!(accepted.status, 201, "{}", accepted.body);
    assert_eq!(
        accepted.json(),
        value!({"properties": {"provisioningState": "Accepted"}})
    );
    let (proceed, resumed) = watch
        .reached
        .recv_timeout(STEP_LIMIT)
        .expect("the write reaches the start of its hold");
    let waiting = server.send("GET", &slow_group(), "");
    assert_eq!(
        waiting.status, 404,
        "the write waits where its hold starts: {}",
        waiting.body
    );
    proceed
        .send(())
        .expect("the write waits where its hold starts");
    let started = resumed
        .recv_timeout(STEP_LIMIT)
        .expect("the write goes on to its hold");
    let children = watch.writes();
    assert_eq!(children.len(), 1, "{children:?}");
    assert_eq!(children[0].status, 201, "{children:?}");
    let held = children[0].finished.saturating_sub(started);
    assert!(held >= DELAY, "the rule holds the write: {held:?}");
    let after = server.send("GET", &slow_group(), "");
    assert_eq!(after.status, 200, "{}", after.body);
}

/// The server stops without waiting for a provider's background work, and once it stops, no
/// write a provider dispatches reaches an interceptor or a route. A worker that kept its handle
/// from before the stop dispatches a write after the stop, while the latch still holds another
/// write and so keeps the dispatcher alive: the worker's handle still reaches the dispatcher, and
/// its write answers Azure Double's `503 ServerStopping` at once, without reaching an interceptor
/// or the widget's handler. The held write then answers the same `503` once its hold ends. The
/// test ends the hold itself, only after the worker's write has answered, so the hold outlasts the
/// stop and the worker's write however long each takes.
#[test]
fn a_write_dispatched_once_the_server_stops_answers_503_and_reaches_no_route() {
    let (server, watch) = Server::watched(Arc::new(LetsRefusalsThrough));
    server.create_group("g");
    let query = format!("?api-version={WIDGET_VERSION}");
    let (held, later) = (
        widget(SUBSCRIPTION, "g", "held", &query),
        widget(SUBSCRIPTION, "g", "later", &query),
    );
    let keeper = format!(
        "/subscriptions/{SUBSCRIPTION}/resourceGroups/g/providers/Microsoft.Example/keepers/k"
    );
    let kept = server.send("PUT", &keeper, &later);
    assert_eq!(kept.status, 201, "{}", kept.body);
    let (worker, answered) = watch
        .kept
        .recv_timeout(STEP_LIMIT)
        .expect("the keeper's worker keeps its handle");
    let accepted = server.deploy("d", &Value::Array(vec![put(&held, &value!({"size": 1}))]));
    assert_eq!(accepted.status, 201, "{}", accepted.body);
    let release = watch
        .held
        .recv_timeout(STEP_LIMIT)
        .expect("the latch holds the deployment's write");

    server.stop.send(()).expect("the server is running");
    let ran = watch
        .stopped
        .recv_timeout(STEP_LIMIT)
        .expect("the server stops");
    assert!(ran, "the server ran without a failure");
    assert!(
        matches!(watch.kept.try_recv(), Err(mpsc::TryRecvError::Empty)),
        "the held write keeps the dispatcher, and the keeper it holds, alive"
    );
    let intercepted = watch.intercepted.load(Ordering::SeqCst);
    worker.send(()).expect("the keeper's worker waits");
    let child = answered
        .recv_timeout(STEP_LIMIT)
        .expect("the keeper's worker dispatches");
    let stopping = |path: &str| {
        value!({"error": {"code": "ServerStopping", "message": format!(
            "Azure Double is stopping, so it doesn't dispatch PUT {path}."
        )}})
    };
    assert_eq!((child.status, &child.body), (503, &stopping(&later)));
    assert_eq!(
        watch.intercepted.load(Ordering::SeqCst),
        intercepted,
        "the worker's write reaches no interceptor"
    );
    assert_eq!(server.handled(), 0);

    release
        .send(())
        .expect("the latch still holds the deployment's write");
    let children = watch.writes();
    let answers: Vec<(u16, &Value)> = children
        .iter()
        .map(|child| (child.status, &child.body))
        .collect();
    assert_eq!(answers, [(503, &stopping(&held))]);
    assert_eq!(
        watch.intercepted.load(Ordering::SeqCst),
        intercepted,
        "the held write reaches no interceptor"
    );
    assert_eq!(server.handled(), 0);
}

/// A handle a provider's thread keeps reaches the server without keeping it alive: the server
/// stops and drops its providers while the thread still holds the handle, and the write the
/// thread dispatches once the test releases it answers Azure Double's `503 ServerStopping`
/// without reaching a route.
#[test]
fn a_handle_kept_past_the_stop_keeps_no_provider_alive_and_answers_503() {
    let (server, watch) = Server::watched(Arc::new(LetsRefusalsThrough));
    let widget = widget(
        SUBSCRIPTION,
        "g",
        "w",
        &format!("?api-version={WIDGET_VERSION}"),
    );
    let keeper = format!(
        "/subscriptions/{SUBSCRIPTION}/resourceGroups/g/providers/Microsoft.Example/keepers/k"
    );
    let accepted = server.send("PUT", &keeper, &widget);
    assert_eq!(accepted.status, 201, "{}", accepted.body);
    let (release, answered) = watch
        .kept
        .recv_timeout(STEP_LIMIT)
        .expect("the keeper keeps its handle");

    server.stop.send(()).expect("the server is running");
    let ran = watch
        .stopped
        .recv_timeout(STEP_LIMIT)
        .expect("the server stops");
    assert!(ran, "the server ran without a failure");
    let dropped = watch.kept.recv_timeout(STEP_LIMIT);
    assert!(
        matches!(dropped, Err(mpsc::RecvTimeoutError::Disconnected)),
        "the server drops its providers while a thread keeps a handle: {dropped:?}"
    );

    release.send(()).expect("the keeper's thread waits");
    let child = answered
        .recv_timeout(STEP_LIMIT)
        .expect("the keeper's thread dispatches");
    assert_eq!(child.status, 503, "{child:?}");
    assert_eq!(
        child.body,
        value!({"error": {"code": "ServerStopping", "message": format!(
            "Azure Double is stopping, so it doesn't dispatch PUT {widget}."
        )}})
    );
    assert_eq!(server.handled(), 0);
}
