//! The example's routes, in an enum for each host that serves them. `Example::handle` in `lib.rs`
//! answers the requests that match them.

use azure_double_provider::{APP_SERVICE_TOKEN_PATH, IMDS_TOKEN_PATH, routes};

const DISCOVERY: &str = "/{tenant}/discovery/instance";
const RESOURCE_GROUP: &str = "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}";
const STORED: &str = "/example/v1.0/stored/{name}";
const WIDGET: &str = "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Contoso.Example/widgets/{widgetName}";

routes! {
    /// A request to the portal listener.
    #[derive(Clone, Copy, Debug)]
    pub(crate) enum PortalRoute<'p> on Portal {
        #[route(GET, "/example/v1.0/echo/{word}")]
        EchoWord { word } = "echo-word",
        #[route(POST, "/example/v1.0/echo")]
        EchoBody = "echo-body",
        #[route(POST, "/example/v1.0/large-echo")]
        EchoLargeBody = "echo-large-body",
        #[route(GET, "/example/items/{name}")]
        ItemGet { name } = "item-get",
        #[route(PUT, "/example/items/{name}")]
        ItemPut { name } = "item-put",
    }
}

routes! {
    /// A request to the Resource Manager listener.
    #[derive(Clone, Copy, Debug)]
    pub(crate) enum ManagerRoute<'p> on ResourceManager {
        #[route(GET, "/example/v1.0/origins")]
        Origins = "origins",
        // The path of a resource group, registered as Resource Manager writes it
        // (`resourceGroups`). It answers with the `resourceGroupName` it captured, so a test can
        // see a client's other casing (`resourcegroups`) reach it and the captured name keep its
        // case.
        #[route(GET, RESOURCE_GROUP)]
        ResourceGroup { subscriptionId, resourceGroupName } = "resource-group",
        // The same path as a write, so a test can see a write that a provider serves in the
        // Activity Log.
        #[route(PUT, RESOURCE_GROUP)]
        ResourceGroupPut { subscriptionId, resourceGroupName } = "resource-group-put",
        #[route(GET, IMDS_TOKEN_PATH)]
        ImdsToken = "imds-token",
        #[route(GET, "/example/v1.0/fetch")]
        Fetch = "fetch",
        #[route(GET, "/example/v1.0/own-client")]
        OwnClient = "own-client",
        #[route(PUT, STORED)]
        StoredCreate { name } = "stored-create",
        #[route(GET, STORED)]
        StoredRead { name } = "stored-read",
        #[route(POST, "/example/v1.0/stored/{name}/wait")]
        StoredWait { name } = "stored-wait",
        // A resource type of the example's manifest, which startup checks against these routes.
        // Both answer with the `widgetName` they captured.
        #[route(PUT, WIDGET)]
        WidgetPut { subscriptionId, resourceGroupName, widgetName } = "widget-put",
        #[route(GET, WIDGET)]
        WidgetGet { subscriptionId, resourceGroupName, widgetName } = "widget-get",
    }
}

routes! {
    /// A request to the managed identity listener.
    #[derive(Clone, Copy, Debug)]
    pub(crate) enum IdentityRoute on ManagedIdentity {
        #[route(GET, IMDS_TOKEN_PATH)]
        ImdsToken = "managed-identity-imds-token",
        #[route(GET, APP_SERVICE_TOKEN_PATH)]
        AppServiceToken = "app-service-token",
    }
}

routes! {
    /// A request to the Key Vault listener.
    #[derive(Clone, Copy, Debug)]
    pub(crate) enum VaultRoute on KeyVault {
        #[route(GET, "/example/v1.0/host")]
        HostName = "host-name",
    }
}

routes! {
    /// A request to the sign-in authority listener.
    #[derive(Clone, Copy, Debug)]
    pub(crate) enum AuthorityRoute<'p> on Authority {
        #[route(GET, "/example/v1.0/authority/host")]
        HostName = "authority-host-name",
        #[route(GET, DISCOVERY)]
        Discovery { tenant } = "authority-discovery",
    }
}

routes! {
    /// A request to the Microsoft Graph listener.
    #[derive(Clone, Copy, Debug)]
    pub(crate) enum GraphRoute<'p> on Graph {
        #[route(GET, "/example/v1.0/graph/host")]
        HostName = "graph-host-name",
        #[route(GET, DISCOVERY)]
        Discovery { tenant } = "graph-discovery",
        #[route(GET, "/example/v1.0/protected")]
        Protected = "protected",
    }
}

routes! {
    /// A request to the listener that the example declares itself.
    #[derive(Clone, Copy, Debug)]
    pub(crate) enum ListenerRoute on Named("example") {
        #[route(GET, "/example/v1.0/listener")]
        Listener = "listener",
    }
}
