//! The registry through its public API, with test providers and no real service: what starts for
//! a selection, in what order, why, and the plans it refuses before anything is built.
//!
//! The memo's first-consumer cases use two stand-ins: `mail`, which needs the clock and offers a
//! mailbox handle, and `alert-mail`, which needs the clock and integrates with the mailbox.

use std::sync::Arc;
use std::sync::mpsc::{self, Receiver};

use azure_double_ambient::ServiceClock;
use azure_double_provider::registry::{
    Built, CLOCK, Declaration, Endpoint, Handle, Handles, Protocol, Reason, Registry,
    RegistryError, Running,
};
use azure_double_provider::stream::{Connection, Serving, StreamHandler};
use azure_double_provider::{Call, Host, Provider, Response, Route};

const MAILBOX: Handle<String> = Handle::new("mail.mailbox");
const MAILBOX_AS_NUMBER: Handle<u32> = Handle::new("mail.mailbox");

const OWN_ENDPOINT: Endpoint = Endpoint {
    host: Host::Named("example"),
    label: "Example",
    listener: "example",
    protocol: Protocol::Http,
    port_option: "--example-port",
    origin_option: "--example-origin",
};

#[test]
fn a_listener_claim_cannot_replace_another_providers_even_when_it_does_not_start() {
    const DUPLICATES: &[Endpoint] = &[
        Endpoint {
            host: Host::Named("examplE"),
            port_option: "--other-port",
            origin_option: "--other-origin",
            ..OWN_ENDPOINT
        },
        Endpoint {
            host: Host::Named("other"),
            origin_option: "--other-origin",
            ..OWN_ENDPOINT
        },
        Endpoint {
            host: Host::Named("other"),
            port_option: "--other-port",
            ..OWN_ENDPOINT
        },
    ];
    for duplicate in DUPLICATES.as_chunks::<1>().0 {
        let registry = Registry::new(vec![
            Declaration::new("first", "", |_| panic!("must not build")).endpoints(&[OWN_ENDPOINT]),
            Declaration::new("second", "", |_| panic!("must not build")).endpoints(duplicate),
        ]);
        let err = start(registry, &["first"]).expect_err("the endpoint claims overlap");
        assert!(err.message().contains("'first'"), "{err}");
        assert!(err.message().contains("'second'"), "{err}");
    }
}

#[test]
fn another_provider_cannot_serve_routes_on_a_dedicated_host() {
    let registry = Registry::new(vec![
        Declaration::new("first", "", |_| Ok(Built::new())).endpoints(&[OWN_ENDPOINT]),
        Declaration::new("second", "", |_| {
            let routes = vec![route(
                "read",
                OWN_ENDPOINT.host,
                http::Method::GET,
                "/example",
            )];
            Ok(Built::new().provider(Box::new(Serves(routes))))
        }),
    ]);
    let err = start(registry, &["second"]).expect_err("the second provider cannot serve the host");
    assert!(err.message().contains("'second'"), "{err}");
    assert!(err.message().contains("on the example host"), "{err}");
    assert!(err.message().contains("unused host name"), "{err}");
}

const STREAM_ENDPOINT: Endpoint = Endpoint {
    protocol: Protocol::Stream { scheme: "example" },
    ..OWN_ENDPOINT
};

/// A provider with a stream handler for every host, and routes.
#[derive(Debug)]
struct Streams(Vec<Route>);

impl Provider for Streams {
    fn routes(&self) -> Vec<Route> {
        self.0.clone()
    }

    fn handle(&self, _call: &Call<'_>) -> Response {
        Response::new(azure_double_provider::Bytes::new())
    }

    fn stream_handler(&self, _host: Host) -> Option<Arc<dyn StreamHandler>> {
        Some(Arc::new(Closes))
    }
}

/// Closes each connection at once.
struct Closes;

impl StreamHandler for Closes {
    fn serve(&self, _connection: Connection) -> Serving {
        Box::pin(std::future::ready(()))
    }
}

fn stream_service(provider: Option<Box<dyn Provider>>) -> Registry {
    Registry::new(vec![
        Declaration::new("first", "", move |_| {
            let built = Built::new();
            Ok(match provider {
                Some(provider) => built.provider(provider),
                None => built,
            })
        })
        .endpoints(&[STREAM_ENDPOINT]),
    ])
}

#[test]
fn a_stream_listener_starts_with_a_handler_and_not_without_one() {
    let handled = stream_service(Some(Box::new(Streams(Vec::new()))));
    start(handled, &["first"]).expect("the listener has a handler");

    for provider in [
        None,
        Some(Box::new(Serves(Vec::new())) as Box<dyn Provider>),
    ] {
        let err = start(stream_service(provider), &["first"]).expect_err("no handler");
        for text in [
            "'first'",
            "'example'",
            "without a handler",
            "stream_handler()",
        ] {
            assert!(err.message().contains(text), "{err}");
        }
    }
}

#[test]
fn a_running_service_gives_only_the_handlers_of_the_listeners_it_declares() {
    for (selection, hosts) in [
        (&["first", "second"][..], &[STREAM_ENDPOINT.host][..]),
        (&["second"][..], &[][..]),
    ] {
        let registry = Registry::new(vec![
            Declaration::new("second", "", |_| {
                Ok(Built::new().provider(Box::new(Streams(Vec::new()))))
            }),
            Declaration::new("first", "", |_| {
                Ok(Built::new().provider(Box::new(Streams(Vec::new()))))
            })
            .endpoints(&[STREAM_ENDPOINT]),
        ]);
        let running = start(registry, selection).expect("the listener has a handler");
        let handled: Vec<Host> = running
            .stream_handlers()
            .iter()
            .map(|(host, _)| *host)
            .collect();
        assert_eq!(handled, hosts, "{selection:?}");
    }
}

#[test]
fn a_stream_listener_serves_no_routes() {
    let routes = vec![route(
        "read",
        STREAM_ENDPOINT.host,
        http::Method::GET,
        "/example",
    )];
    let err = start(stream_service(Some(Box::new(Streams(routes)))), &["first"])
        .expect_err("a stream listener reads no request");
    for text in ["'first'", "GET /example", "doesn't speak HTTP"] {
        assert!(err.message().contains(text), "{err}");
    }
}

#[test]
fn a_stream_scheme_is_a_lowercase_word_other_than_http() {
    const fn with_scheme(scheme: &'static str) -> Endpoint {
        Endpoint {
            protocol: Protocol::Stream { scheme },
            ..OWN_ENDPOINT
        }
    }
    const VALID: &[Endpoint] = &[with_scheme("amqp"), with_scheme("redis"), with_scheme("h2")];
    const INVALID: &[Endpoint] = &[
        with_scheme(""),
        with_scheme("http"),
        with_scheme("https"),
        with_scheme("Amqp"),
        with_scheme("2amqp"),
        with_scheme("amqp://"),
        with_scheme("am-qp"),
    ];
    let declared = |endpoint: &'static [Endpoint; 1]| {
        Registry::new(vec![
            Declaration::new("first", "", |_| Ok(Built::new())).endpoints(endpoint),
        ])
        .endpoints()
        .map(<[Endpoint]>::len)
    };
    for endpoint in VALID.as_chunks::<1>().0 {
        assert_eq!(declared(endpoint), Ok(1), "{endpoint:?}");
    }
    for endpoint in INVALID.as_chunks::<1>().0 {
        let err = declared(endpoint).expect_err("the scheme is invalid");
        assert_eq!(
            err.message(),
            format!(
                "The service 'first' declares the scheme '{}' for 'example'. Use a lowercase \
                 letter followed by lowercase letters and digits, and neither http nor https.",
                endpoint[0].protocol.scheme(false)
            )
        );
    }
}

#[test]
fn a_protocol_names_its_scheme_with_and_without_tls() {
    let redis = Protocol::Stream { scheme: "redis" };
    assert_eq!(Protocol::Http.scheme(false), "http");
    assert_eq!(Protocol::Http.scheme(true), "https");
    assert_eq!(redis.scheme(false), "redis");
    assert_eq!(redis.scheme(true), "rediss");
}

/// A provider that only declares routes.
#[derive(Debug)]
struct Serves(Vec<Route>);

impl Provider for Serves {
    fn routes(&self) -> Vec<Route> {
        self.0.clone()
    }

    fn handle(&self, _call: &Call<'_>) -> Response {
        Response::new(azure_double_provider::Bytes::new())
    }
}

#[expect(
    clippy::disallowed_methods,
    reason = "each test passes the routes that it declares as values"
)]
fn route(id: &'static str, host: Host, method: http::Method, path: &'static str) -> Route {
    Route::new(id, host, method, path, None)
}

/// The clock service, as the executable declares it.
fn clock() -> Declaration {
    Declaration::new("clock", "The service clock.", |_| {
        Ok(Built::new().offer(&CLOCK, ServiceClock::new()))
    })
    .core()
    .offers(&CLOCK)
}

/// A stand-in for the mail service. `built` hears each time it is built.
fn mail(built: mpsc::Sender<&'static str>) -> Declaration {
    Declaration::new("mail", "A stand-in mailbox.", move |handles| {
        handles.require(&CLOCK)?;
        built.send("mail").expect("the test listens");
        Ok(Built::new().offer(&MAILBOX, "inbox".to_owned()))
    })
    .needs(&CLOCK)
    .offers(&MAILBOX)
    .management(&["mail"])
}

/// A stand-in for the alert evaluator. It sends what it read for the mailbox.
fn alert_mail(read: mpsc::Sender<Option<String>>) -> Declaration {
    Declaration::new("alert-mail", "A stand-in evaluator.", move |handles| {
        handles.require(&CLOCK)?;
        read.send(handles.get(&MAILBOX)).expect("the test listens");
        Ok(Built::new())
    })
    .needs(&CLOCK)
    .integrates(&MAILBOX)
}

struct Pair {
    registry: Registry,
    built: Receiver<&'static str>,
    read: Receiver<Option<String>>,
}

fn pair() -> Pair {
    let (built_sender, built) = mpsc::channel();
    let (read_sender, read) = mpsc::channel();
    Pair {
        registry: Registry::new(vec![alert_mail(read_sender), mail(built_sender), clock()]),
        built,
        read,
    }
}

fn start(registry: Registry, selection: &[&str]) -> Result<Running, RegistryError> {
    registry.start(selection, Handles::new())
}

#[test]
fn integration_present_builds_mail_before_the_evaluator_and_reports_the_handle_present() {
    let pair = pair();

    let running = start(pair.registry, &["mail", "alert-mail"]).expect("the plan is valid");

    assert_eq!(running.roster().names(), ["clock", "mail", "alert-mail"]);
    assert_eq!(pair.read.try_recv(), Ok(Some("inbox".to_owned())));
    let report = running.roster().report();
    assert_eq!(
        report["integrations"],
        serde_json::json!([{
            "consumer": "alert-mail",
            "handle": "mail.mailbox",
            "present": true,
            "provider": "mail",
        }])
    );
    assert_eq!(report["notStarted"], serde_json::json!([]));
}

#[test]
fn integration_absent_starts_the_evaluator_without_mail_and_reports_the_handle_absent() {
    let pair = pair();

    let running = start(pair.registry, &["alert-mail"]).expect("the plan is valid");

    assert_eq!(running.roster().names(), ["clock", "alert-mail"]);
    assert_eq!(pair.read.try_recv(), Ok(None), "the lookup answers None");
    assert!(pair.built.try_recv().is_err(), "mail is never built");
    let report = running.roster().report();
    assert_eq!(report["integrations"][0]["present"], false, "{report}");
    assert_eq!(
        report["integrations"][0]["provider"],
        serde_json::Value::Null
    );
    assert_eq!(
        report["notStarted"],
        serde_json::json!([{ "name": "mail", "start": "--service mail" }])
    );
    let not_started = running
        .roster()
        .not_started_managing("mail")
        .expect("a management request for mail has a not-started answer");
    assert!(
        not_started.message().contains("mail"),
        "{}",
        not_started.message()
    );
    assert!(
        not_started.message().contains("--service mail"),
        "{}",
        not_started.message()
    );
}

#[test]
fn mail_alone_starts_exactly_mail_and_the_clock() {
    let pair = pair();

    let running = start(pair.registry, &["mail"]).expect("the plan is valid");

    assert_eq!(running.roster().names(), ["clock", "mail"]);
    let reasons: Vec<(&str, Reason)> = running
        .roster()
        .running()
        .iter()
        .map(|service| (service.name, service.reason))
        .collect();
    assert_eq!(reasons, [("clock", Reason::Core), ("mail", Reason::Asked)]);
    assert!(
        pair.read.try_recv().is_err(),
        "the evaluator is never built"
    );
    assert!(running.roster().not_started_managing("mail").is_none());
}

#[test]
fn a_hard_dependency_is_reported_with_the_path_that_brought_it_in() {
    let (sender, _built) = mpsc::channel();
    let declarations = vec![
        clock(),
        mail(sender),
        Declaration::new("needs-mail", "Needs the mailbox.", |_| Ok(Built::new())).needs(&MAILBOX),
    ];

    let running = start(Registry::new(declarations), &["needs-mail"]).expect("valid");

    let mail = running
        .roster()
        .running()
        .iter()
        .find(|service| service.name == "mail")
        .expect("mail started");
    assert_eq!(mail.reason, Reason::Dependency);
    assert_eq!(mail.path, ["needs-mail", "mail"]);
    assert_eq!(running.roster().names(), ["clock", "mail", "needs-mail"]);
}

#[test]
fn with_no_selection_everything_starts() {
    let pair = pair();

    let running = start(pair.registry, &[]).expect("the plan is valid");

    assert_eq!(running.roster().names(), ["clock", "mail", "alert-mail"]);
    assert_eq!(pair.read.try_recv(), Ok(Some("inbox".to_owned())));
    assert_eq!(
        running.roster().report()["notStarted"],
        serde_json::json!([])
    );
}

#[test]
fn an_unknown_name_fails_before_anything_is_built() {
    let pair = pair();

    let error = start(pair.registry, &["post"]).expect_err("post isn't a service");

    assert!(
        error.message().contains("Unknown service 'post'"),
        "{error}"
    );
    assert!(error.message().contains("alert-mail, mail"), "{error}");
    assert!(error.message().contains("--service <name>"), "{error}");
    assert!(pair.built.try_recv().is_err() && pair.read.try_recv().is_err());
}

#[test]
fn a_core_service_isnt_selectable_by_name() {
    let error = start(pair().registry, &["clock"]).expect_err("the clock always starts");

    assert!(
        error.message().contains("Unknown service 'clock'"),
        "{error}"
    );
}

#[test]
fn a_missing_hard_dependency_fails_before_anything_is_built() {
    let (sender, read) = mpsc::channel();
    let registry = Registry::new(vec![alert_mail(sender)]);

    let error = start(registry, &["alert-mail"]).expect_err("no service offers the clock");

    assert!(error.message().contains("alert-mail"), "{error}");
    assert!(error.message().contains("clock.service"), "{error}");
    read.try_recv().unwrap_err();
}

#[test]
fn a_duplicate_handle_name_fails_naming_both_services() {
    let (first, _built) = mpsc::channel();
    let other = Declaration::new("other-mail", "Also offers a mailbox.", |_| {
        Ok(Built::new().offer(&MAILBOX, "other".to_owned()))
    })
    .offers(&MAILBOX);
    let registry = Registry::new(vec![clock(), mail(first), other]);

    let error = start(registry, &[]).expect_err("two services offer mail.mailbox");

    assert!(error.message().contains("'mail'"), "{error}");
    assert!(error.message().contains("'other-mail'"), "{error}");
    assert!(error.message().contains("mail.mailbox"), "{error}");
}

#[test]
fn a_cycle_fails_naming_the_services_in_it() {
    let one: Handle<u8> = Handle::new("one.value");
    let two: Handle<u8> = Handle::new("two.value");
    let registry = Registry::new(vec![
        Declaration::new("one", "", move |_| Ok(Built::new().offer(&one, 1)))
            .needs(&two)
            .offers(&one),
        Declaration::new("two", "", move |_| Ok(Built::new().offer(&two, 2)))
            .needs(&one)
            .offers(&two),
        Declaration::new("bystander", "", |_| Ok(Built::new())).needs(&one),
    ]);

    let error = start(registry, &[]).expect_err("one and two need each other");

    assert!(error.message().contains("cycle: one, two"), "{error}");
    assert!(!error.message().contains("bystander"), "{error}");
}

#[test]
fn a_handle_asked_for_as_another_type_fails() {
    let (sender, _read) = mpsc::channel();
    let wrong =
        Declaration::new("counter", "", |_| Ok(Built::new())).integrates(&MAILBOX_AS_NUMBER);
    let registry = Registry::new(vec![clock(), mail(sender), wrong]);

    let error = start(registry, &[]).expect_err("mail.mailbox is a String, not a u32");

    assert!(error.message().contains("'counter'"), "{error}");
    assert!(error.message().contains("mail.mailbox"), "{error}");
}

#[test]
fn a_service_must_offer_what_it_declares() {
    let registry = Registry::new(vec![
        Declaration::new("forgetful", "", |_| Ok(Built::new())).offers(&MAILBOX),
    ]);

    let error = start(registry, &[]).expect_err("the build didn't offer the handle");

    assert!(error.message().contains("'forgetful'"), "{error}");
    assert!(error.message().contains("didn't offer"), "{error}");
}

#[test]
fn platform_values_satisfy_a_need_without_a_service() {
    let registry = Registry::new(vec![
        Declaration::new("reader", "", |handles| {
            handles.require(&MAILBOX).map(|_| Built::new())
        })
        .needs(&MAILBOX),
    ]);

    let platform = Handles::new().with(&MAILBOX, "given".to_owned());
    let running = registry
        .start(&[], platform)
        .expect("the platform offers it");

    assert_eq!(running.roster().names(), ["reader"]);
}

#[test]
fn two_providers_serve_one_host_with_disjoint_routes() {
    let get = http::Method::GET;
    let registry = Registry::new(vec![
        Declaration::new("graph", "", |_| {
            let routes = vec![route(
                "organization",
                Host::Graph,
                http::Method::GET,
                "/v1.0/organization",
            )];
            Ok(Built::new().provider(Box::new(Serves(routes))))
        })
        .hosts(&[Host::Graph]),
        Declaration::new("entra-sync", "", move |_| {
            let routes = vec![
                route("sync", Host::Graph, get.clone(), "/v1.0/sync/{id}"),
                route(
                    "write",
                    Host::Graph,
                    http::Method::POST,
                    "/v1.0/organization",
                ),
            ];
            Ok(Built::new().provider(Box::new(Serves(routes))))
        })
        .hosts(&[Host::Graph]),
    ]);

    let running = start(registry, &[]).expect("the routes are disjoint");

    let (providers, roster) = running.into_parts();
    let served: Vec<(&str, Vec<&str>)> = providers
        .iter()
        .map(|(service, provider)| {
            (
                *service,
                provider.routes().iter().map(|route| route.id).collect(),
            )
        })
        .collect();
    assert_eq!(
        served,
        [
            ("graph", vec!["organization"]),
            ("entra-sync", vec!["sync", "write"])
        ]
    );
    assert_eq!(roster.names(), ["graph", "entra-sync"]);
}

#[test]
fn overlapping_routes_on_one_host_fail_naming_both_services_and_the_route() {
    let registry = Registry::new(vec![
        Declaration::new("graph", "", |_| {
            let routes = vec![route(
                "users",
                Host::Graph,
                http::Method::GET,
                "/v1.0/users/{id}",
            )];
            Ok(Built::new().provider(Box::new(Serves(routes))))
        })
        .hosts(&[Host::Graph]),
        Declaration::new("entra-sync", "", |_| {
            let routes = vec![route(
                "me",
                Host::Graph,
                http::Method::GET,
                "/v1.0/users/me",
            )];
            Ok(Built::new().provider(Box::new(Serves(routes))))
        })
        .hosts(&[Host::Graph]),
    ]);

    let error = start(registry, &[]).expect_err("GET /v1.0/users/me matches both");

    assert!(error.message().contains("'graph'"), "{error}");
    assert!(error.message().contains("'entra-sync'"), "{error}");
    assert!(error.message().contains("GET /v1.0/users/{id}"), "{error}");
    assert!(error.message().contains("graph host"), "{error}");
}

#[test]
fn the_same_path_on_two_hosts_isnt_an_overlap() {
    let registry = Registry::new(vec![
        Declaration::new("one", "", |_| {
            let routes = vec![route("a", Host::Graph, http::Method::GET, "/status")];
            Ok(Built::new().provider(Box::new(Serves(routes))))
        })
        .hosts(&[Host::Graph]),
        Declaration::new("two", "", |_| {
            let routes = vec![route("b", Host::KeyVault, http::Method::GET, "/status")];
            Ok(Built::new().provider(Box::new(Serves(routes))))
        })
        .hosts(&[Host::KeyVault]),
    ]);

    start(registry, &[]).expect("different hosts");
}

/// Two services that serve `first` and `second` on the Graph host with the same method.
fn two_graph_services(first: &'static str, second: &'static str) -> Registry {
    let get = |id, path| route(id, Host::Graph, http::Method::GET, path);
    Registry::new(vec![
        Declaration::new("one", "", move |_| {
            Ok(Built::new().provider(Box::new(Serves(vec![get("a", first)]))))
        })
        .hosts(&[Host::Graph]),
        Declaration::new("two", "", move |_| {
            Ok(Built::new().provider(Box::new(Serves(vec![get("b", second)]))))
        })
        .hosts(&[Host::Graph]),
    ])
}

#[test]
fn a_capture_overlaps_only_a_literal_that_isnt_empty() {
    start(two_graph_services("/a/", "/a/{x}"), &[]).expect("no request matches both");
    start(two_graph_services("/a/{x}", "/a/b"), &[]).expect_err("/a/b matches both");
}

#[test]
fn the_same_path_with_different_methods_isnt_an_overlap() {
    let registry = Registry::new(vec![
        Declaration::new("reader", "", |_| {
            let routes = vec![route("read", Host::Graph, http::Method::GET, "/v1.0/items")];
            Ok(Built::new().provider(Box::new(Serves(routes))))
        })
        .hosts(&[Host::Graph]),
        Declaration::new("writer", "", |_| {
            let routes = vec![route(
                "write",
                Host::Graph,
                http::Method::POST,
                "/v1.0/items",
            )];
            Ok(Built::new().provider(Box::new(Serves(routes))))
        })
        .hosts(&[Host::Graph]),
    ]);

    start(registry, &[]).expect("each method is served by one service");
}

#[test]
fn resource_manager_routes_that_differ_only_in_case_overlap() {
    let get = |id, path| route(id, Host::ResourceManager, http::Method::GET, path);
    let registry = Registry::new(vec![
        Declaration::new("one", "", move |_| {
            Ok(Built::new().provider(Box::new(Serves(vec![get("a", "/Subscriptions")]))))
        })
        .hosts(&[Host::ResourceManager]),
        Declaration::new("two", "", move |_| {
            Ok(Built::new().provider(Box::new(Serves(vec![get("b", "/subscriptions")]))))
        })
        .hosts(&[Host::ResourceManager]),
    ]);

    start(registry, &[]).expect_err("the Resource Manager host matches paths in any case");
    start(two_graph_services("/Subscriptions", "/subscriptions"), &[])
        .expect("another host matches case exactly");
}

#[test]
fn a_route_on_a_host_the_declaration_doesnt_list_fails_naming_the_service() {
    let registry = Registry::new(vec![
        Declaration::new("graph", "", |_| {
            let routes = vec![route(
                "users",
                Host::Graph,
                http::Method::GET,
                "/v1.0/users",
            )];
            Ok(Built::new().provider(Box::new(Serves(routes))))
        })
        .hosts(&[Host::KeyVault]),
    ]);

    let error = start(registry, &[]).expect_err("the declaration lists another host");

    assert!(error.message().contains("'graph'"), "{error}");
    assert!(error.message().contains(".hosts()"), "{error}");
}

#[test]
fn the_report_gives_a_path_only_for_a_dependency() {
    let (sender, _built) = mpsc::channel();
    let declarations = vec![
        clock(),
        mail(sender),
        Declaration::new("needs-mail", "Needs the mailbox.", |_| Ok(Built::new())).needs(&MAILBOX),
    ];
    let running = start(Registry::new(declarations), &["needs-mail"]).expect("valid");

    let report = running.roster().report();

    let entries = report["running"].as_array().expect("an array");
    for entry in entries {
        let is_dependency = entry["reason"] == "dependency";
        assert_eq!(entry.get("path").is_some(), is_dependency, "{entry}");
    }
    assert!(entries.iter().any(|entry| entry["reason"] == "dependency"));
}

#[test]
fn a_host_with_no_running_service_names_the_one_that_isnt_running() {
    let registry = Registry::new(vec![
        Declaration::new("graph", "", |_| Ok(Built::new())).hosts(&[Host::Graph]),
        Declaration::new("key-vault", "", |_| Ok(Built::new())).hosts(&[Host::KeyVault]),
    ]);

    let running = start(registry, &["key-vault"]).expect("valid");

    let roster = running.roster();
    assert_eq!(
        roster.not_started_on(Host::Graph).map(|s| s.name),
        Some("graph")
    );
    assert!(roster.not_started_on(Host::KeyVault).is_none());
    assert!(roster.not_started_on(Host::Authority).is_none());
}

#[test]
fn the_report_names_the_listeners_each_running_service_serves() {
    let registry = Registry::new(vec![
        Declaration::new("graph", "", |_| Ok(Built::new())).hosts(&[Host::Graph, Host::Authority]),
        Declaration::new("key-vault", "", |_| Ok(Built::new())).hosts(&[Host::KeyVault]),
        Declaration::new("quiet", "", |_| Ok(Built::new())),
    ]);

    let running = start(registry, &["graph", "quiet"]).expect("valid");

    let report = running.roster().report();
    let hosts = |name: &str| {
        report["running"]
            .as_array()
            .and_then(|all| all.iter().find(|entry| entry["name"] == name))
            .map(|entry| entry["hosts"].clone())
    };
    assert_eq!(
        hosts("graph"),
        Some(serde_json::json!(["graph", "authority"]))
    );
    assert_eq!(hosts("quiet"), Some(serde_json::json!([])));
    assert_eq!(
        hosts("key-vault"),
        None,
        "a service that isn't running has no entry"
    );
}
