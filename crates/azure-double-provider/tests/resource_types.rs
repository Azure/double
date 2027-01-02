//! The resource type table through the registry's public API: which service serves each Resource
//! Manager resource type, read from the routes test providers declare, with no other declaration.

use azure_double_provider::registry::{
    Built, Declaration, Handles, Manifest, ManifestType, Registry, RegistryError, ResourceTypes,
    Running, Scope, Target,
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
    route_on(Host::ResourceManager, id, method, path)
}

#[expect(
    clippy::disallowed_methods,
    reason = "each test passes the routes that it declares as values"
)]
fn route_on(host: Host, id: &'static str, method: Method, path: &'static str) -> Route {
    Route::new(id, host, method, path, None)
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
            route_on(
                Host::Graph,
                "graph",
                Method::GET,
                "/subscriptions/{subscriptionId}/providers/Contoso.Widgets/widgets",
            ),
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

/// While a service isn't running, the roster names it for each resource type its manifest lists,
/// in any ASCII case, so a request for the type's resources can say how to start it.
#[test]
fn a_stopped_service_is_named_for_each_type_its_manifest_lists() {
    const WIDGETS: Manifest = Manifest {
        namespace: "Contoso.Widgets",
        resource_types: &[ManifestType {
            name: "widgets",
            locations: &["East US"],
            capabilities: "SupportsTags, SupportsLocation",
        }],
        default_resource: None,
    };
    let running = Registry::new(vec![
        service("widgets", widget_routes()).manifest(WIDGETS),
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
    assert!(roster.not_started_serving("Contoso.Widgets").is_none());
}

/// A service without a manifest that lists a type with `.resource_types()` is named for it while it
/// isn't running, in any ASCII case.
#[test]
fn a_stopped_service_is_named_for_each_type_it_lists_without_a_manifest() {
    let running = Registry::new(vec![
        service("widgets", widget_routes()).resource_types(&["Contoso.Widgets/widgets"]),
        Declaration::new("other", "", |_| Ok(Built::new())),
    ])
    .start(&["other"], Handles::new())
    .expect("other starts alone");
    let roster = running.roster();
    assert_eq!(
        roster
            .not_started_serving("contoso.widgets/WIDGETS")
            .map(|service| service.name),
        Some("widgets")
    );
    assert!(
        roster
            .not_started_serving("Contoso.Widgets/widgets/parts")
            .is_none()
    );
}

/// A running service refuses to start when it lists a type that its routes don't serve as a
/// top-level resource in a resource group, such as a nested type.
#[test]
fn a_listed_type_that_no_route_serves_in_a_group_is_refused() {
    let message = start(vec![
        service("widgets", widget_routes()).resource_types(&["Contoso.Widgets/widgets/parts"]),
    ])
    .expect_err("the nested type isn't a top-level type")
    .message()
    .to_owned();
    assert!(message.contains("'widgets'"), "{message}");
    assert!(
        message.contains("'Contoso.Widgets/widgets/parts'"),
        "{message}"
    );
}
