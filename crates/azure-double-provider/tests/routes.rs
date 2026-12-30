//! The `routes!` macro from another crate, as a provider uses it.

use azure_double_provider::routes::{captures, matched};
use azure_double_provider::{Bytes, Call, Gate, Host, Origins, Principal, Request, Route, routes};
use http::Method;

routes! {
    #[derive(Debug, PartialEq, Eq)]
    enum Widgets<'a> on ResourceManager {
        #[route(GET, "/subscriptions/{subscriptionId}/widgets", operation = "Widgets_List")]
        #[route(GET, "/subscriptions/{subscriptionId}/widgets/")]
        List { subscriptionId } = "widget-list",
        #[route(GET, "/subscriptions/{subscriptionId}/widgets/{widgetName}")]
        #[route(PUT, "/subscriptions/{subscriptionId}/widgets/{widgetName}")]
        Widget { subscriptionId, widgetName } = "widget",
        #[route(POST, "/widgets:count(color={color})")]
        Count { color } = "widget-count",
        #[route(GET, "/widgets")]
        All = "widget-all",
    }
}

routes! {
    #[derive(Debug, PartialEq, Eq)]
    enum Health on KeyVault {
        #[route(GET, "/health")]
        Live = "health-live",
    }
}

routes! {
    #[derive(Debug, PartialEq, Eq)]
    enum Messages<'a> on Named("example") {
        #[route(GET, "/messages/{messageName}")]
        Get { messageName } = "message-get",
    }
}

#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "the expected list doesn't come from the macro that the test checks"
)]
fn the_list_has_each_declared_method_and_path_in_order() {
    let route = |id, method, path, operation| {
        Route::new(id, Host::ResourceManager, method, path, operation)
    };
    let list = "/subscriptions/{subscriptionId}/widgets";
    let widget = "/subscriptions/{subscriptionId}/widgets/{widgetName}";
    assert_eq!(
        Widgets::routes(),
        [
            route("widget-list", Method::GET, list, Some("Widgets_List")),
            route(
                "widget-list",
                Method::GET,
                "/subscriptions/{subscriptionId}/widgets/",
                None
            ),
            route("widget", Method::GET, widget, None),
            route("widget", Method::PUT, widget, None),
            route(
                "widget-count",
                Method::POST,
                "/widgets:count(color={color})",
                None
            ),
            route("widget-all", Method::GET, "/widgets", None),
        ]
    );
}

#[test]
fn a_call_gives_its_route_with_the_text_that_the_client_sent() {
    let params = [
        ("subscriptionId", "Dev%20Test".to_owned()),
        ("widgetName", "Blue".to_owned()),
    ];
    let request = Request::new(Bytes::new());
    let (origins, gate) = (Origins::new(Vec::new()), Gate::standard());
    let route = |id| Widgets::of(&Call::new(id, &params, &request, &origins, &gate));
    assert_eq!(
        route("widget"),
        Some(Widgets::Widget {
            subscriptionId: "Dev%20Test",
            widgetName: "Blue"
        })
    );
    assert_eq!(route("widget-all"), Some(Widgets::All));
    assert_eq!(route("another-route"), None);
}

#[test]
fn a_call_with_other_params_keeps_its_route_and_its_caller() {
    let named = [
        ("subscriptionId", "dev".to_owned()),
        ("widgetName", "Blue".to_owned()),
    ];
    let request = Request::new(Bytes::new());
    let (origins, gate) = (Origins::new(Vec::new()), Gate::standard());
    let caller = Principal::verified("caller".to_owned(), None);
    let call = Call::new("widget", &named, &request, &origins, &gate).with_admitted(caller.clone());
    let mut numbered = named.clone();
    numbered[1].1 = "7".to_owned();
    let call = call.with_params(&numbered);
    assert_eq!(
        Widgets::of(&call),
        Some(Widgets::Widget {
            subscriptionId: "dev",
            widgetName: "7"
        })
    );
    assert_eq!(call.admitted, Some(caller));
}

#[test]
fn an_enum_whose_paths_capture_nothing_takes_no_lifetime() {
    let request = Request::new(Bytes::new());
    let (origins, gate) = (Origins::new(Vec::new()), Gate::standard());
    let call = Call::new("health-live", &[], &request, &origins, &gate);
    assert_eq!(Health::of(&call), Some(Health::Live));
    assert_eq!(Health::routes()[0].host, Host::KeyVault);
}

/// The attribute fails the lint if Clippy allows `matched`, with which a provider could read the ID
/// of its route as text.
#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "the test shows that Clippy refuses `matched` outside the macro"
)]
fn clippy_refuses_to_read_the_id_of_the_matched_route() {
    let request = Request::new(Bytes::new());
    let (origins, gate) = (Origins::new(Vec::new()), Gate::standard());
    let call = Call::new("health-live", &[], &request, &origins, &gate);
    assert_eq!(matched(&call), "health-live");
}

#[test]
fn a_route_on_a_named_listener_gives_its_captures() {
    let routes = Messages::routes();
    assert_eq!(routes.len(), 1);
    assert_eq!(routes[0].host, Host::Named("example"));
    assert_eq!(routes[0].id, "message-get");
    let params = [("messageName", "Hello%20World".to_owned())];
    let request = Request::new(Bytes::new());
    let (origins, gate) = (Origins::new(Vec::new()), Gate::standard());
    let call = Call::new(routes[0].id, &params, &request, &origins, &gate);
    assert_eq!(
        Messages::of(&call),
        Some(Messages::Get {
            messageName: "Hello%20World"
        })
    );
}

#[test]
fn a_variant_gives_its_id() {
    let red = Widgets::Count { color: "red" }.id();
    #[expect(
        clippy::disallowed_methods,
        reason = "the test reads the text of an ID"
    )]
    let text = red.text();
    assert_eq!(text, "widget-count");
    assert_eq!(red, Widgets::Count { color: "blue" }.id());
    assert_ne!(red, Widgets::All.id());
}

#[test]
fn the_debug_output_of_a_call_or_an_id_leaves_out_the_id() {
    let request = Request::new(Bytes::new());
    let (origins, gate) = (Origins::new(Vec::new()), Gate::standard());
    let call = Call::new("health-live", &[], &request, &origins, &gate);
    let id = Health::Live.id();
    for output in [format!("{call:?}"), format!("{id:?}")] {
        assert!(!output.contains("health-live"), "{output}");
    }
}

#[test]
fn the_fields_are_the_captures_of_every_path_in_order() {
    let cases: [(&[&str], &[&str], bool); 10] = [
        (&["/a"], &[], true),
        (&["/{first}/a({second})"], &["first", "second"], true),
        (&["/{first}", "/{first}/"], &["first"], true),
        (&["/{first}", "/{second}"], &["first"], false),
        (&["/{first}/{second}"], &["second", "first"], false),
        (&["/{first}/{second}"], &["first"], false),
        (&["/{first}"], &["first", "second"], false),
        (&["/{first}"], &["First"], false),
        (&["/{first}"], &["fir"], false),
        (&["/{first}"], &["firsts"], false),
    ];
    for (paths, fields, expected) in cases {
        assert_eq!(captures(paths, fields), expected, "{paths:?} {fields:?}");
    }
}
