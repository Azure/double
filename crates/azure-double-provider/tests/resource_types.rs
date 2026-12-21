//! The resource type table through the registry's public API: which service serves each Resource
//! Manager resource type, read from the routes test providers declare, with no other declaration.

use azure_double_provider::registry::{
    Built, Declaration, Handles, Registry, RegistryError, ResourceTypes, Running, Scope, Target,
};
use azure_double_provider::{Call, Host, Provider, Response, Route};
use http::Method;

const WIDGET: &str = "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Contoso.Widgets/widgets/{widgetName}";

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

fn route(id: &'static str, method: Method, path: &'static str) -> Route {
    Route {
        id,
        host: Host::ResourceManager,
        method,
        path,
        operation: None,
    }
}

/// A service named `name` that serves `routes` on the Resource Manager host.
fn service(name: &'static str, routes: Vec<Route>) -> Declaration {
    Declaration::new(name, "", move |_| {
        Ok(Built::new().provider(Box::new(Serves(routes))))
    })
    .hosts(&[Host::ResourceManager, Host::Graph])
}

fn start(declarations: Vec<Declaration>) -> Result<Running, RegistryError> {
    Registry::new(declarations).start(&[], Handles::new())
}

/// One entry of the table: the type, scope, target, method, service and route IDs.
type Entry = (
    String,
    Scope,
    Target,
    Method,
    &'static str,
    Vec<&'static str>,
);

fn entries(types: &ResourceTypes) -> Vec<Entry> {
    types
        .served()
        .map(|entry| {
            (
                entry.resource_type.clone(),
                entry.scope,
                entry.target,
                entry.method.clone(),
                entry.service,
                entry.routes.clone(),
            )
        })
        .collect()
}

/// The widget routes: a resource in a resource group with a trailing-slash alias, its collections
/// in the group and the subscription, a nested type, and the namespace's operations at the tenant.
fn widget_routes() -> Vec<Route> {
    vec![
        route("widget-put", Method::PUT, WIDGET),
        route("widget-get", Method::GET, WIDGET),
        route(
            "widget-get-slash",
            Method::GET,
            "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Contoso.Widgets/widgets/{widgetName}/",
        ),
        route("widget-delete", Method::DELETE, WIDGET),
        route(
            "widget-list",
            Method::GET,
            "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Contoso.Widgets/widgets",
        ),
        route(
            "widget-list-subscription",
            Method::GET,
            "/subscriptions/{subscriptionId}/providers/Contoso.Widgets/widgets",
        ),
        route(
            "part-get",
            Method::GET,
            "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Contoso.Widgets/widgets/{widgetName}/parts/{partName}",
        ),
        route(
            "operations",
            Method::GET,
            "/providers/Contoso.Widgets/operations",
        ),
    ]
}

#[test]
fn a_service_that_declares_resource_routes_serves_its_type_with_no_other_declaration() {
    let running =
        start(vec![service("widgets", widget_routes())]).expect("one service serves each method");

    let group = Scope::ResourceGroup;
    let (resource, collection) = (Target::Resource, Target::Collection);
    let widget = |scope, target, method, routes: &[&'static str]| -> Entry {
        let name = "Contoso.Widgets/widgets".to_owned();
        (name, scope, target, method, "widgets", routes.to_vec())
    };
    let other = |name: &str, scope, target, route| -> Entry {
        (
            name.to_owned(),
            scope,
            target,
            Method::GET,
            "widgets",
            vec![route],
        )
    };
    assert_eq!(
        entries(running.resource_types()),
        [
            widget(group, resource, Method::PUT, &["widget-put"]),
            widget(
                group,
                resource,
                Method::GET,
                &["widget-get", "widget-get-slash"]
            ),
            widget(group, resource, Method::DELETE, &["widget-delete"]),
            widget(group, collection, Method::GET, &["widget-list"]),
            widget(
                Scope::Subscription,
                collection,
                Method::GET,
                &["widget-list-subscription"]
            ),
            other("Contoso.Widgets/widgets/parts", group, resource, "part-get"),
            other(
                "Contoso.Widgets/operations",
                Scope::Tenant,
                collection,
                "operations"
            ),
        ]
    );
    let found = running.resource_types().find(
        "contoso.widgets/WIDGETS",
        group,
        Target::Resource,
        &Method::DELETE,
    );
    assert_eq!(
        found.map(|entry| entry.routes.clone()),
        Some(vec!["widget-delete"]),
        "the type matches in any case"
    );
    assert!(
        running
            .resource_types()
            .find(
                "Contoso.Widgets/widgets",
                group,
                Target::Resource,
                &Method::PATCH
            )
            .is_none()
    );
}

#[test]
fn routes_that_address_no_provider_resource_stay_out_of_the_table() {
    let running = start(vec![service(
        "core",
        vec![
            route("metadata", Method::GET, "/metadata/endpoints"),
            route("subscriptions", Method::GET, "/subscriptions"),
            route(
                "group",
                Method::PUT,
                "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}",
            ),
            route(
                "providers",
                Method::GET,
                "/subscriptions/{subscriptionId}/providers",
            ),
            route(
                "action",
                Method::POST,
                "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Contoso.Widgets/widgets/{widgetName}/listKeys",
            ),
            route(
                "captured-namespace",
                Method::GET,
                "/subscriptions/{subscriptionId}/providers/{namespace}/widgets",
            ),
            route(
                "extension",
                Method::GET,
                "/{scope}/providers/Contoso.Widgets/widgets/{widgetName}",
            ),
            route(
                "partial-capture",
                Method::GET,
                "/subscriptions/{subscriptionId}/providers/Contoso.Widgets/widgets/items({name})",
            ),
            Route {
                host: Host::Graph,
                ..route(
                    "graph",
                    Method::GET,
                    "/subscriptions/{subscriptionId}/providers/Contoso.Widgets/widgets",
                )
            },
        ],
    )])
    .expect("the routes don't overlap");

    assert!(
        running.resource_types().is_empty(),
        "{:?}",
        entries(running.resource_types())
    );
}

#[test]
fn two_services_on_one_method_of_one_type_fail_naming_both() {
    let error = start(vec![
        service("widgets", vec![route("widget-get", Method::GET, WIDGET)]),
        service(
            "other-widgets",
            vec![
                route("other-put", Method::PUT, WIDGET),
                route(
                    "other-get-slash",
                    Method::GET,
                    "/subscriptions/{subscriptionId}/resourcegroups/{resourceGroupName}/providers/contoso.widgets/WIDGETS/{widgetName}/",
                ),
            ],
        ),
    ])
    .expect_err("both serve GET on a widget, in two spellings no request matches together");

    let message = error.message();
    assert!(message.contains("'widgets'"), "{message}");
    assert!(message.contains("'other-widgets'"), "{message}");
    assert!(message.contains("GET"), "{message}");
    assert!(message.contains("'Contoso.Widgets/widgets'"), "{message}");
    assert!(message.contains("resource group scope"), "{message}");
}

#[test]
fn two_services_can_serve_different_methods_of_one_type() {
    let running = start(vec![
        service("reader", vec![route("read", Method::GET, WIDGET)]),
        service("writer", vec![route("write", Method::PUT, WIDGET)]),
    ])
    .expect("each method has one service");

    let owner = |method| {
        running
            .resource_types()
            .find(
                "Contoso.Widgets/widgets",
                Scope::ResourceGroup,
                Target::Resource,
                &method,
            )
            .map(|entry| entry.service)
    };
    assert_eq!(owner(Method::GET), Some("reader"));
    assert_eq!(owner(Method::PUT), Some("writer"));
}
