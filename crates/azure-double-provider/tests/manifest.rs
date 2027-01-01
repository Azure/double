//! Provider manifests through the registry's public API: `Registry::start` checks each running
//! service's manifest against the `ResourceTypes` that the routes serve, and refuses one that
//! disagrees with them.

use azure_double_provider::registry::{
    Built, Declaration, DefaultResource, Handle, Handles, MANIFESTS, Manifest, ManifestType,
    Manifests, Registry, RegistryError, Running,
};
use azure_double_provider::{Access, Bytes, Call, Host, Provider, Response, Route, routes};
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
        Response::new(Bytes::new())
    }
}

#[expect(
    clippy::disallowed_methods,
    reason = "each test passes the routes that it declares as values"
)]
fn route(id: &'static str, method: Method, path: &'static str) -> Route {
    Route::new(id, Host::ResourceManager, method, path, None)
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

routes! {
    /// Widget routes that each declare their own api-versions.
    #[derive(Clone, Copy)]
    enum Versioned<'a> on ResourceManager {
        #[route(PUT, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Contoso.Widgets/widgets/{widgetName}")]
        Put { subscriptionId, resourceGroupName, widgetName } = "versioned-put",
        #[route(GET, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Contoso.Widgets/widgets/{widgetName}")]
        Get { subscriptionId, resourceGroupName, widgetName } = "versioned-get",
    }
}

/// A provider whose routes declare access.
#[derive(Debug)]
struct Versions;

impl Provider for Versions {
    fn routes(&self) -> Vec<Route> {
        Versioned::routes()
    }

    fn handle(&self, _call: &Call<'_>) -> Response {
        Response::new(Bytes::new())
    }

    fn access(&self, call: &Call<'_>) -> Option<Access> {
        let api_versions: &'static [&'static str] = match Versioned::of(call)? {
            Versioned::Put { .. } => &["2026-01-01"],
            Versioned::Get { .. } => &["2025-01-01", "2026-01-01"],
        };
        Some(Access {
            action: "Contoso.Widgets/widgets/read",
            api_versions,
            unsupported_version: |_| Response::new(Bytes::new()),
        })
    }
}

#[test]
fn the_manifests_handle_gives_each_manifest_and_the_api_versions_of_its_routes() {
    const WIDGETS: Manifest = manifest(&[types("Widgets")], None);
    const COPY: Handle<Manifests> = Handle::new("reader.manifests");
    // Built before the service whose manifest it reads.
    let reader = Declaration::new("reader", "", |handles| {
        let manifests = handles.require(&MANIFESTS)?;
        assert_eq!(manifests.list(), [], "filled only after the checks");
        Ok(Built::new().offer(&COPY, manifests))
    })
    .needs(&MANIFESTS)
    .offers(&COPY);
    let widgets = Declaration::new("widgets", "", |_| {
        Ok(Built::new().provider(Box::new(Versions)))
    })
    .hosts(&[Host::ResourceManager])
    .manifest(WIDGETS);

    let running = start(vec![reader, widgets]).expect("the manifest matches its routes");

    let manifests = running.handles().get(&COPY).expect("the reader offers it");
    assert_eq!(manifests.list(), [WIDGETS]);
    assert_eq!(
        manifests.api_versions("contoso.widgets", "WIDGETS"),
        ["2026-01-01", "2025-01-01"]
    );
    assert_eq!(
        manifests.api_versions("Contoso.Widgets", "gadgets"),
        Vec::<&str>::new()
    );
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
