//! Resource Manager's in-process dispatch, through a running server: a test provider dispatches
//! to a test type that no core file names through [`Call::resource_manager`], and each answer
//! arrives over HTTP.

use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::Duration;

use azure_double_ambient::ServiceClock;
use azure_double_provider::cloud::CloudProfile;
use azure_double_provider::http::{Method, StatusCode};
use azure_double_provider::registry::{Built, Declaration, Handles, Registry};
use azure_double_provider::resources::{Resources, Scopes, is_under};
use azure_double_provider::response::json;
use azure_double_provider::{
    Ask, Bytes, Call, Decision, Dispatch, Host, Plane, Principal, Provider, Response, Route,
    Standard, Verdict,
};
use serde_json::{Value, json as value};

use crate::management::Catalog;
use crate::requests::Requests;
use crate::server::{Listener, Services, Transport, run};

/// The longest a test waits for any one step before it fails.
const STEP_LIMIT: Duration = Duration::from_secs(10);

const WIDGET: &str = "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.Example/widgets/{widgetName}";
const WIDGET_PATH: &str = "/subscriptions/aaaaaaaa-0000-4000-8000-000000000001/resourceGroups/g/providers/Microsoft.Example/widgets/w";

/// A resource type that only this test declares, `Microsoft.Example/widgets`. Each handler
/// answers with what it received, and counts its calls.
#[derive(Default)]
struct Widgets {
    handled: AtomicUsize,
}

impl Provider for Widgets {
    fn routes(&self) -> Vec<Route> {
        [
            ("widget-put", Method::PUT),
            ("widget-get", Method::GET),
            ("widget-delete", Method::DELETE),
        ]
        .into_iter()
        .map(|(id, method)| Route {
            id,
            host: Host::ResourceManager,
            method,
            path: WIDGET,
            operation: None,
        })
        .collect()
    }

    fn handle(&self, call: &Call<'_>) -> Response {
        self.handled.fetch_add(1, Ordering::SeqCst);
        let status = if call.route == "widget-put" {
            StatusCode::CREATED
        } else {
            StatusCode::OK
        };
        let mut response = json(
            status,
            &value!({
                "route": call.route,
                "widgetName": call.param("widgetName"),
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

/// A provider that dispatches through Resource Manager: `POST /relay` reads a method, a path, an
/// optional `If-Match` and a body from its JSON body, dispatches them, and answers with the
/// dispatched answer as it is. It serves `POST /relay` on its host.
struct Relay(Host);

impl Provider for Relay {
    fn routes(&self) -> Vec<Route> {
        vec![Route {
            id: "relay",
            host: self.0,
            method: Method::POST,
            path: "/relay",
            operation: None,
        }]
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
            body: Bytes::from(sent["body"].as_str().unwrap_or_default().to_owned()),
            if_match: sent["ifMatch"].as_str(),
        })
    }
}

/// A fault rule: it answers every `PUT` to a Resource Manager path that ends in `/faulted` before
/// any route does.
struct Faulty;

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

/// A resource type that only this test declares, `Microsoft.Example/gadgets`, whose `PUT` handler
/// runs its own checks: it asks its gate whether the caller may write, and answers `201` when the
/// gate lets the write through.
struct Gadgets;

impl Provider for Gadgets {
    fn routes(&self) -> Vec<Route> {
        vec![Route {
            id: "gadget-put",
            host: Host::ResourceManager,
            method: Method::PUT,
            path: GADGET,
            operation: None,
        }]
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

/// The running server, and the widget type it serves.
struct Server {
    manager: SocketAddr,
    authority: SocketAddr,
    widgets: Arc<Widgets>,
}

impl Server {
    /// Starts the server with the widget and gadget types, the relay, the fault rule and the scope
    /// of [`CLOSING`] on plain-HTTP Resource Manager and authority listeners.
    fn start() -> Self {
        let widgets = Arc::new(Widgets::default());
        let providers: Vec<Arc<dyn Provider>> = vec![
            Arc::new(Faulty),
            Arc::clone(&widgets) as Arc<dyn Provider>,
            Arc::new(Gadgets),
            Arc::new(Relay(Host::ResourceManager)),
        ];
        let catalog = Catalog::new(&providers).expect("the providers declare no operations");
        Self::serving(providers, catalog, widgets)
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
        let providers: Vec<Arc<dyn Provider>> = started.into_iter().map(Arc::from).collect();
        let catalog = Catalog::new(&providers)
            .expect("the relay declares no operations")
            .with_roster(roster);
        Self::serving(providers, catalog, Arc::new(Widgets::default()))
    }

    fn serving(providers: Vec<Arc<dyn Provider>>, catalog: Catalog, widgets: Arc<Widgets>) -> Self {
        let resources = Resources::default();
        resources.govern("closing", Arc::new(Closing));
        let (sender, receiver) = mpsc::channel();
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
            run(
                listeners,
                &providers,
                catalog,
                Services {
                    service_clock: ServiceClock::new(),
                    requests: Arc::new(Requests::default()),
                    authorizer: Arc::new(Standard),
                    resources,
                },
                None,
                CloudProfile::public(),
                ready,
            )
        });
        let (manager, authority) = receiver
            .recv_timeout(STEP_LIMIT)
            .expect("the server reports it's ready");
        Self {
            manager,
            authority,
            widgets,
        }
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

    fn handled(&self) -> usize {
        self.widgets.handled.load(Ordering::SeqCst)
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

/// A dispatched `PUT`, `GET` and `DELETE` each reach the test type's handler with the method,
/// path parameters, body and `If-Match` sent, and the relay returns the handler's answer with its
/// status, headers and body unchanged.
#[test]
fn a_dispatched_put_get_and_delete_reach_a_test_type() {
    let server = Server::start();
    for (method, route, status) in [
        ("PUT", "widget-put", 201),
        ("GET", "widget-get", 200),
        ("DELETE", "widget-delete", 200),
    ] {
        let answer = server.dispatch(method, WIDGET_PATH, r#"{"size":1}"#, Some("\"v1\""));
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
            value!({"route": route, "widgetName": "w", "ifMatch": "\"v1\"",
                "body": r#"{"size":1}"#}),
            "{method}"
        );
    }
    assert_eq!(server.handled(), 3);
}

/// A fault rule answers a dispatched call before any route, as it answers a request on the
/// Resource Manager listener, and the handler never runs.
#[test]
fn a_fault_rule_answers_a_dispatched_call() {
    let server = Server::start();
    let path = WIDGET_PATH.replace("/widgets/w", "/widgets/faulted");
    let answer = server.dispatch("PUT", &path, "{}", None);
    assert_eq!(answer.status, 503, "{}", answer.body);
    assert_eq!(answer.json(), value!("the fault's answer"));
    assert_eq!(server.handled(), 0);
}

/// A dispatch that no route serves gets the answer the listener gives: `405` with the methods the
/// path serves, or Azure Double's `501` for a path no route serves.
#[test]
fn a_dispatch_no_route_serves_gets_the_listeners_answer() {
    let server = Server::start();
    let other = server.dispatch("PATCH", WIDGET_PATH, "{}", None);
    let direct = server.send("PATCH", WIDGET_PATH, "{}");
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
    let unrouted = server.dispatch("GET", "/nothing/here", "", None);
    assert_eq!(unrouted.status, 501, "{}", unrouted.body);
    assert_eq!(unrouted.json()["error"]["code"], "NotImplemented");
    assert_eq!(server.handled(), 0);
}

/// A write into a resource group whose scope refuses writes, as a group whose delete is in
/// progress does, gets the scope's answer when it is dispatched, as it does on the listener: the
/// gate of a dispatched call asks the instance's resource index, as a listener call's gate does.
#[test]
fn a_dispatched_write_gets_the_scopes_refusal_the_listener_gets() {
    let server = Server::start();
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
    let server = Server::start();
    let answer = server.dispatch("PUT", WIDGET_PATH, "{}", Some("\"v1\"\r\nX-Injected: 1"));
    assert_eq!(answer.status, 400, "{}", answer.body);
    assert_eq!(
        answer.json(),
        value!({"error": {"code": "InvalidDispatch", "message": format!(
            "Azure Double can't form a request from the dispatch of PUT {WIDGET_PATH}."
        )}})
    );
    assert_eq!(server.handled(), 0);
}
