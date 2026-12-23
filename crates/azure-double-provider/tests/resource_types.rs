//! The resource type table through the registry's public API: which service serves each Resource
//! Manager resource type, read from the routes test providers declare, with no other declaration.

use azure_double_provider::registry::{
    Built, Declaration, Handles, Registry, RegistryError, ResourceTypes, Running, Scope, Target,
};
use azure_double_provider::{Call, Host, Provider, Response, Route};
use http::Method;

const WIDGET: &str = "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Contoso.Widgets/widgets/{widgetName}";
const COLLECTION: &str = "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Contoso.Widgets/widgets";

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
/// in the group and the subscription (spelling `Providers` in another case), a nested type, and
/// the namespace's operations at the tenant.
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
            "/subscriptions/{subscriptionId}/Providers/Contoso.Widgets/widgets",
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
            route(
                "captured-type",
                Method::GET,
                "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Contoso.Widgets/{type}",
            ),
            route(
                "extension-after-resource",
                Method::GET,
                "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Contoso.Widgets/widgets/{widgetName}/providers/Microsoft.Authorization/roleAssignments/{roleAssignmentName}",
            ),
            route(
                "providers-after-resource",
                Method::GET,
                "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Contoso.Widgets/widgets/{widgetName}/providers",
            ),
            route(
                "management-group-providers",
                Method::GET,
                "/providers/Microsoft.Management/managementGroups/{groupId}/PROVIDERS",
            ),
            route("collection-put", Method::PUT, COLLECTION),
            route("collection-patch", Method::PATCH, COLLECTION),
            route("collection-delete", Method::DELETE, COLLECTION),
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

/// Resource Manager APIs send an action as a `POST`, so a `GET` to a literal after a resource's
/// name lists a nested type, and `listKeys` reads as the collection of
/// `Contoso.Widgets/widgets/listKeys`.
#[test]
fn a_get_to_a_literal_after_a_resource_lists_a_nested_type() {
    let running = start(vec![service(
        "widgets",
        vec![route(
            "list-keys",
            Method::GET,
            "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Contoso.Widgets/widgets/{widgetName}/listKeys",
        )],
    )])
    .expect("one service serves the nested type");

    assert_eq!(
        entries(running.resource_types()),
        [(
            "Contoso.Widgets/widgets/listKeys".to_owned(),
            Scope::ResourceGroup,
            Target::Collection,
            Method::GET,
            "widgets",
            vec!["list-keys"],
        )]
    );
}

/// Starts two services, `widgets` and `other-widgets`, and returns the refusal.
fn refused(first: Vec<Route>, second: Vec<Route>) -> String {
    start(vec![
        service("widgets", first),
        service("other-widgets", second),
    ])
    .expect_err("one service owns each resource type")
    .message()
    .to_owned()
}

/// Asserts that `message` names both services and the widget type.
fn names_both(message: &str) {
    assert!(message.contains("'widgets'"), "{message}");
    assert!(message.contains("'other-widgets'"), "{message}");
    assert!(message.contains("'Contoso.Widgets/widgets'"), "{message}");
}

#[test]
fn two_services_on_one_method_of_one_type_fail_naming_both() {
    let message = refused(
        vec![route("widget-get", Method::GET, WIDGET)],
        vec![route(
            "other-get-slash",
            Method::GET,
            "/subscriptions/{subscriptionId}/resourcegroups/{resourceGroupName}/providers/contoso.widgets/WIDGETS/{widgetName}/",
        )],
    );
    names_both(&message);
}

#[test]
fn two_services_split_by_method_on_one_type_fail_naming_both() {
    let message = refused(
        vec![route("read", Method::GET, WIDGET)],
        vec![route("write", Method::PUT, WIDGET)],
    );
    names_both(&message);
}

#[test]
fn two_services_split_by_target_on_one_type_fail_naming_both() {
    let message = refused(
        vec![route("read", Method::GET, WIDGET)],
        vec![route(
            "list",
            Method::GET,
            "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Contoso.Widgets/widgets",
        )],
    );
    names_both(&message);
}

#[test]
fn two_services_split_by_scope_on_one_type_fail_naming_both() {
    let message = refused(
        vec![route(
            "list-subscription",
            Method::GET,
            "/subscriptions/{subscriptionId}/providers/Contoso.Widgets/widgets",
        )],
        vec![route(
            "list-group",
            Method::GET,
            "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Contoso.Widgets/widgets",
        )],
    );
    names_both(&message);
}

#[test]
fn one_service_may_serve_its_type_at_two_scopes_and_both_targets() {
    let running = start(vec![service(
        "widgets",
        vec![
            route("read", Method::GET, WIDGET),
            route(
                "list-group",
                Method::GET,
                "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Contoso.Widgets/widgets",
            ),
            route(
                "read-subscription",
                Method::GET,
                "/subscriptions/{subscriptionId}/providers/Contoso.Widgets/widgets/{widgetName}",
            ),
            route(
                "list-subscription",
                Method::GET,
                "/subscriptions/{subscriptionId}/providers/Contoso.Widgets/widgets",
            ),
        ],
    )])
    .expect("one service owns the type everywhere it appears");

    let owner = |scope, target| {
        running
            .resource_types()
            .find("Contoso.Widgets/widgets", scope, target, &Method::GET)
            .map(|entry| (entry.service, entry.routes.clone()))
    };
    assert_eq!(
        owner(Scope::ResourceGroup, Target::Resource),
        Some(("widgets", vec!["read"]))
    );
    assert_eq!(
        owner(Scope::ResourceGroup, Target::Collection),
        Some(("widgets", vec!["list-group"]))
    );
    assert_eq!(
        owner(Scope::Subscription, Target::Resource),
        Some(("widgets", vec!["read-subscription"]))
    );
    assert_eq!(
        owner(Scope::Subscription, Target::Collection),
        Some(("widgets", vec!["list-subscription"]))
    );
}

/// A service that lists a resource type with `.resource_types()` but serves no route for it in a
/// resource group fails at startup, naming itself and the type. While it isn't running, the roster
/// names it for the type it lists, in any ASCII case, so `resource list` of the type can say how to
/// start it.
#[test]
fn a_listed_resource_type_must_be_served_and_names_its_service_while_stopped() {
    let operations = route(
        "operations",
        Method::GET,
        "/providers/Contoso.Widgets/operations",
    );
    let error = start(vec![
        service("widgets", vec![operations]).resource_types(&["Contoso.Widgets/widgets"]),
    ])
    .expect_err("a listed type needs a route in a resource group");
    assert!(
        error.message().contains("'widgets'")
            && error.message().contains("'Contoso.Widgets/widgets'"),
        "{}",
        error.message()
    );
    start(vec![
        service("widgets", widget_routes()).resource_types(&["contoso.widgets/WIDGETS"]),
    ])
    .expect("the service serves the type it lists");

    let running = Registry::new(vec![
        service("widgets", widget_routes()).resource_types(&["Contoso.Widgets/widgets"]),
        Declaration::new("other", "", |_| Ok(Built::new())),
    ])
    .start(&["other"], Handles::new())
    .expect("other starts alone");
    let roster = running.roster();
    assert_eq!(
        roster
            .not_started_serving("CONTOSO.WIDGETS/widgets")
            .map(|service| service.name),
        Some("widgets")
    );
    assert!(
        roster
            .not_started_serving("Contoso.Widgets/gadgets")
            .is_none()
    );
}
