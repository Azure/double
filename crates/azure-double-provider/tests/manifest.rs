//! Provider manifests through the registry's public API: `Registry::start` checks each running
//! service's manifest against the `ResourceTypes` that the routes serve, and refuses one that
//! disagrees with them.

use azure_double_provider::registry::{
    Built, Declaration, DefaultResource, Handles, Manifest, ManifestType, Registry, RegistryError,
    Running,
};
use azure_double_provider::{Call, Host, Provider, Response, Route};
use http::Method;

const WIDGET: &str = "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Contoso.Widgets/widgets/{widgetName}";
const GADGET: &str = "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Contoso.Widgets/gadgets/{gadgetName}";
const SUBSCRIPTION_GADGET: &str =
    "/subscriptions/{subscriptionId}/providers/Contoso.Widgets/gadgets/{gadgetName}";

const fn types(name: &'static str) -> ManifestType {
    ManifestType {
        name,
        locations: &["East US"],
        capabilities: "SupportsTags, SupportsLocation",
    }
}

const fn manifest(
    resource_types: &'static [ManifestType],
    default_type: Option<&'static str>,
) -> Manifest {
    Manifest {
        namespace: "Contoso.Widgets",
        resource_types,
        default_resource: match default_type {
            Some(resource_type) => Some(DefaultResource {
                resource_type,
                name: "example",
            }),
            None => None,
        },
    }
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
    .hosts(&[Host::ResourceManager])
}

fn start(declarations: Vec<Declaration>) -> Result<Running, RegistryError> {
    Registry::new(declarations).start(&[], Handles::new())
}

fn refusal(declarations: Vec<Declaration>) -> String {
    start(declarations)
        .expect_err("startup refuses the manifest")
        .to_string()
}

#[test]
fn a_manifest_that_matches_its_routes_starts() {
    const WIDGETS: Manifest = manifest(&[types("Widgets")], Some("widgets"));
    let running = start(vec![
        service(
            "widgets",
            vec![
                route("widget-put", Method::PUT, WIDGET),
                route("widget-get", Method::GET, WIDGET),
            ],
        )
        .manifest(WIDGETS),
        service("quiet", Vec::new()),
    ])
    .expect("the routes serve the manifest's types");

    assert_eq!(running.manifests(), [("widgets", WIDGETS)]);
}

#[test]
fn a_manifest_type_that_no_route_of_its_service_serves_stops_startup() {
    const UNSERVED: Manifest = manifest(&[types("widgets"), types("sprockets")], None);
    const BORROWED: Manifest = manifest(&[types("widgets")], None);
    let unserved = refusal(vec![
        service("widgets", vec![route("widget-put", Method::PUT, WIDGET)]).manifest(UNSERVED),
    ]);
    assert!(
        unserved.contains("'widgets'") && unserved.contains("'Contoso.Widgets/sprockets'"),
        "{unserved}"
    );

    // Another service's routes don't serve the type for this one.
    let borrowed = refusal(vec![
        service("widgets", vec![route("widget-put", Method::PUT, WIDGET)]),
        service("copycat", Vec::new()).manifest(BORROWED),
    ]);
    assert!(
        borrowed.contains("'copycat'") && borrowed.contains("'Contoso.Widgets/widgets'"),
        "{borrowed}"
    );
}

#[test]
fn a_default_resource_whose_type_the_manifest_does_not_list_stops_startup() {
    const UNLISTED: Manifest = manifest(&[types("widgets")], Some("gadgets"));
    // The routes serve the default resource's type, so only the manifest leaves it out.
    let unlisted = refusal(vec![
        service(
            "widgets",
            vec![
                route("widget-put", Method::PUT, WIDGET),
                route("gadget-put", Method::PUT, GADGET),
            ],
        )
        .manifest(UNLISTED),
    ]);
    assert!(
        unlisted.contains("'widgets'") && unlisted.contains("'Contoso.Widgets/gadgets'"),
        "{unlisted}"
    );
}

#[test]
fn a_default_resource_whose_type_has_no_resource_group_put_stops_startup() {
    const WIDGETS: Manifest = manifest(&[types("widgets")], Some("widgets"));
    const GADGETS: Manifest = manifest(&[types("gadgets")], Some("gadgets"));
    let read_only = refusal(vec![
        service("widgets", vec![route("widget-get", Method::GET, WIDGET)]).manifest(WIDGETS),
    ]);
    assert!(
        read_only.contains("'widgets'") && read_only.contains("'Contoso.Widgets/widgets'"),
        "{read_only}"
    );

    // A resource group can't hold a resource that is only written at the subscription.
    let subscription = refusal(vec![
        service(
            "gadgets",
            vec![route("gadget-put", Method::PUT, SUBSCRIPTION_GADGET)],
        )
        .manifest(GADGETS),
    ]);
    assert!(
        subscription.contains("'gadgets'") && subscription.contains("'Contoso.Widgets/gadgets'"),
        "{subscription}"
    );
}
