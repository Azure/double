//! The contract between Azure Double and the providers that emulate Azure services.
//!
//! A provider is a crate that implements [`Provider`]. It declares its versioned HTTP routes,
//! optionally a listener for a protocol of its own ([`stream`]), optionally one command group for
//! the `azure-double` command line, and the management operations that let a person or an agent
//! manage its configuration and data. A provider crate also declares itself in the [`registry`],
//! with what it needs, integrates with, and offers, and the executable starts the providers the
//! registry resolves and passes them to the command line and the server, which serve every
//! provider the same way. Adding a provider changes neither of them.
//!
//! The contract also covers hosts and the authorization gate, and the registry decides the order in
//! which providers start. [Providers](https://github.com/Azure/double/blob/main/docs/providers.md) describes the contract. The
//! [control plane design](https://github.com/Azure/double/blob/main/docs/design/arm-control-plane.md) proposes how providers declare
//! resource types.

use std::ffi::{OsStr, OsString};
use std::fmt;
use std::io::{self, Write};
use std::net::IpAddr;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use azure_double_cloud::CloudProfile;

pub use azure_double_cloud as cloud;
pub use azure_double_portal_extension as portal_extension;
pub use bytes::Bytes;
pub use http;
pub use rustls;
pub use serde_json;

pub mod authority;
mod authorization;
mod fetch;
pub mod form;
mod management;
pub mod namespaces;
pub mod registry;
mod resource_manager;
pub mod resources;
pub mod response;
pub mod routes;
pub mod secret;
pub mod stream;
mod trust;

pub use authorization::{
    Ask, Authorizer, Decision, Gate, Plane, Principal, Reason, Refusal, Stage, Standard, Verdict,
};
pub use fetch::{FETCH_LIMIT, FETCH_TIMEOUT, FetchError};
pub use management::{
    Field, Kind, MANAGEMENT_PREFIX, Manage, ManagementError, Operation, Output, Record, Reply,
};
pub use resource_manager::{
    ADMISSION, Access, Admission, Dispatch, ResourceManager, Unreachable, api_versions,
};
pub use trust::TrustError;

/// The largest request body, in bytes, that a route or a management operation receives, unless its
/// provider declares a larger one. A larger body gets 413.
///
/// A provider declares a larger one with [`Provider::body_limit`] for a route and with
/// [`Provider::operation_body_limit`] for a management operation.
///
/// The limit only bounds the memory a request can take. It is above the request sizes that
/// Microsoft documents for Azure Resource Manager deployments and Microsoft Graph profile photos,
/// so a provider receives those requests and answers an oversized one with its service's own
/// error. Azure Resource Manager accepts a template and a parameter file of up to 4 MB each, which
/// the Azure CLI sends in one deployment request, and Microsoft Graph accepts a profile photo of up
/// to 4 MB.
pub const BODY_LIMIT: usize = 16 * 1024 * 1024;

/// A request whose body the server has read in full.
pub type Request = http::Request<Bytes>;

/// A provider's complete response.
pub type Response = http::Response<Bytes>;

/// The address a request's connection comes from.
///
/// The server adds it to each request it reads, as an extension of the request. A provider whose
/// service names the caller's address passes this one to `Space::network_address`, which applies
/// the environment's override. A request built any other way carries none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Peer(pub std::net::SocketAddr);

/// A service emulated by Azure Double.
pub trait Provider: Send + Sync {
    /// The routes this provider serves. The server reads them once, when it starts.
    fn routes(&self) -> Vec<Route>;

    /// Answers a request that matched one of this provider's routes.
    fn handle(&self, call: &Call<'_>) -> Response;

    /// The [`Access`] that the route `call` matched declares, which puts it behind Resource
    /// Manager's checks: the server runs them before [`Provider::handle`], answers a request that
    /// fails one without calling it, and sets [`Call::admitted`] for one that passes. The default
    /// declares none, so each route keeps its own checks.
    ///
    /// The answer depends only on the route, because the registry also asks for it at startup,
    /// with a call that holds no request from a client, to list the api-versions of the types in
    /// the service's [`Manifest`](registry::Manifest).
    fn access(&self, _call: &Call<'_>) -> Option<Access> {
        None
    }

    /// The largest request body, in bytes, that `route` receives. The server reads a body up to
    /// this size into memory, answers a larger one with 413, and reads a value below
    /// [`BODY_LIMIT`] as [`BODY_LIMIT`], the default.
    fn body_limit(&self, _route: routes::RouteId) -> usize {
        BODY_LIMIT
    }

    /// The largest request body, in bytes, that the management operation whose [`Operation::id`]
    /// is `operation` receives, as [`Provider::body_limit`] declares it for a route.
    fn operation_body_limit(&self, _operation: &str) -> usize {
        BODY_LIMIT
    }

    /// Answers a request before the server matches it to any provider's route, such as a fault
    /// rule that answers before the matching route does. Returns `None` to let routing continue
    /// normally. The server asks every registered provider, in the order they're listed, and
    /// uses the first answer. The default never intercepts.
    fn intercept(
        &self,
        _host: Host,
        _method: &http::Method,
        _path: &str,
        _headers: &http::HeaderMap,
    ) -> Option<Response> {
        None
    }

    /// How long to hold a request before the server asks the interceptors and matches it to any
    /// provider's route, such as a fault rule that slows requests down. The server asks every
    /// registered provider, in the order they're listed, and holds the request for the first
    /// answer without blocking other requests; then the request goes on as usual. A request that
    /// a provider dispatches through Resource Manager waits on the dispatching thread. Returns
    /// `None` to go on at once. The default never holds a request.
    fn delay(
        &self,
        _host: Host,
        _method: &http::Method,
        _path: &str,
        _headers: &http::HeaderMap,
    ) -> Option<Duration> {
        None
    }

    /// Serves the connections of `host`, a listener this provider declares with
    /// [`Protocol::Stream`](registry::Protocol::Stream). Azure Double asks only the
    /// provider that declares the listener, when it starts, and refuses to start when it returns no
    /// handler. The default has none.
    fn stream_handler(&self, _host: Host) -> Option<Arc<dyn stream::StreamHandler>> {
        None
    }

    /// Tells the provider that the server is about to serve `hosts`, the hosts of its bound
    /// listeners. The server calls this once, after it reports that it's ready and before it
    /// accepts a connection, so the work started here doesn't delay readiness. Work that only
    /// a serving provider needs, such as a background thread, starts here and not when the
    /// provider is created, because commands that serve nothing, such as `--help`, create every
    /// provider too. The default does nothing.
    fn serving(&self, _hosts: &[Host]) {}

    /// The command group this provider adds to the `azure-double` command line, if any.
    fn command_group(&self) -> Option<CommandGroup> {
        None
    }

    /// What this provider adds to the portal, with the provider's name: tabs on a resource's
    /// panel, pages, a header action, places for search to look, and the built files that draw
    /// them. Azure Double reads it once, when it starts, and lists and serves it only for a
    /// provider that is part of the executable. A declaration that breaks a rule is left out and
    /// its problem is written to standard error and shown in the portal; it never stops the
    /// executable or another provider. The default adds nothing.
    fn portal(&self) -> Option<(&'static str, portal_extension::PortalExtension)> {
        None
    }

    /// The management operations this provider declares. Azure Double reads them once, when it
    /// starts, and serves each one as an HTTP request under [`MANAGEMENT_PREFIX`], an
    /// `azure-double <noun> <verb>` command, and a portal form. It refuses to start when a
    /// declaration is invalid, and names the operation and the problem.
    fn management(&self) -> Vec<Operation> {
        Vec::new()
    }

    /// The [`Operation::id`] of each of this provider's management operations that keeps no
    /// version, such as one that only creates or one whose store has no version to read. Azure
    /// Double reads this once, with [`Provider::management`], when it starts. The server, the
    /// command line, and the portal all leave `If-Match` out for a named operation's command and
    /// form, and the server answers `400 InvalidInput` to a request that sends the header to it
    /// anyway, so no caller believes a check protects a write that it doesn't. A provider whose
    /// writes all keep versions needs no declaration: the default list is empty, and an
    /// [`Operation`] has no field for this, so a declaration that names the eight fields of an
    /// `Operation` compiles as it is.
    fn unversioned_operations(&self) -> &'static [&'static str] {
        &[]
    }

    /// Runs one of this provider's management operations, whose input the server has checked
    /// against the declaration.
    ///
    /// # Errors
    ///
    /// Returns a [`ManagementError`] that says what failed, why, and what to do next.
    fn manage(&self, call: &Manage<'_>) -> Result<Reply, ManagementError> {
        Err(ManagementError::new(
            http::StatusCode::NOT_FOUND,
            "UnknownOperation",
            format!(
                "The provider declares the management operation '{}' but doesn't run it.",
                call.operation
            ),
        ))
    }
}

/// One HTTP route: a method and a path template on one host.
///
/// A provider declares its routes with [`routes!`], so that it doesn't compile while a route has no
/// handler. It doesn't compile when it writes a `Route` itself:
///
/// ```compile_fail
/// use azure_double_provider::http::Method;
/// use azure_double_provider::{Host, Route};
///
/// let list = Route {
///     id: "item-list",
///     host: Host::Graph,
///     method: Method::GET,
///     path: "/items",
///     operation: None,
/// };
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Route {
    /// Names the route in the request log. The enum that [`routes!`] writes tells a provider which
    /// of its routes matched.
    pub id: &'static str,
    /// The listener and host name that serve the route.
    pub host: Host,
    /// The method the route answers. Another method on a matching path gets 405.
    pub method: http::Method,
    /// The path template. Segments are separated by `/`. A segment written `{name}` captures any
    /// non-empty segment, and one written with literal text around the capture, such as
    /// `items(key={key})`, captures the non-empty text between that literal text. Every other
    /// segment and the literal text around a capture match only themselves. At most two captures
    /// in a template can have literal text next to them. Literal text matches
    /// without regard to ASCII case on the [`Host::ResourceManager`] and [`Host::DevOps`] hosts and
    /// in its own case on every other host. See [Routes](https://github.com/Azure/double/blob/main/docs/providers.md#routes) for why. The query string is not part of the match. When a service puts its API version in the path, the version is a literal
    /// segment, such as `v1.0` in `/v1.0/groups`, so a version the provider doesn't declare is not
    /// a route. When a service sends the version as a query parameter, the provider reads it from
    /// the request and answers an unsupported version itself.
    pub path: &'static str,
    /// The `operationId` in the service's REST specification that the route answers, or `None`
    /// for a route that answers no operation of such a specification or whose `operationId` more
    /// than one of the service's pinned files define. Several routes can answer one operation,
    /// such as a path and its trailing-slash alias.
    pub operation: Option<&'static str>,
}

impl Route {
    /// The route with these fields, for the list that [`routes!`] writes.
    #[doc(hidden)]
    #[must_use]
    pub fn new(
        id: &'static str,
        host: Host,
        method: http::Method,
        path: &'static str,
        operation: Option<&'static str>,
    ) -> Self {
        Self {
            id,
            host,
            method,
            path,
            operation,
        }
    }
}

/// Whether the literal template segments `first` and `second` match the same request segment. With
/// `any_case`, two that differ only by ASCII case do, as on the hosts that
/// [Routes](https://github.com/Azure/double/blob/main/docs/providers.md#routes) names.
fn literal_matches(first: &str, second: &str, any_case: bool) -> bool {
    if any_case {
        first.eq_ignore_ascii_case(second)
    } else {
        first == second
    }
}

/// Where a route is served.
///
/// Each host is one service on its own listener. Every listener but the managed identity
/// listener listens on the loopback address `127.0.0.1`; the managed identity listener listens on
/// the address in its origin, a loopback address or `169.254.169.254`. A client reaches each
/// Azure service at its own endpoint, so each service has its own listener, and a route is served
/// only for its host. HTTPS services whose origins give the same port share one listener, which
/// sends each request to the host whose name the request targets. `azure-double start` runs every
/// platform listener except [`Host::ManagedIdentity`]. Managed identity and provider-declared
/// endpoints require an explicit listener option;
/// `azure-double portal start` runs only [`Host::Portal`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Host {
    /// The portal: Azure Double's own pages and its `/api/status` endpoint.
    Portal,
    /// Azure Resource Manager, the control plane that creates and manages resources. The Azure
    /// CLI calls this endpoint `--endpoint-resource-manager`.
    ResourceManager,
    /// The Microsoft Entra sign-in authority, which signs users and applications in and issues
    /// their tokens. The Azure CLI calls this endpoint `--endpoint-active-directory`.
    Authority,
    /// Microsoft Graph, the API for directory objects such as users, groups, and applications.
    /// The Azure CLI calls this endpoint `--endpoint-microsoft-graph-resource-id`.
    Graph,
    /// Azure Key Vault, which stores secrets, keys, and certificates. `azure-double start`
    /// reports the local service listener, not an individual vault. It adds
    /// `--suffix-keyvault-dns` to the printed Azure CLI registration command only for a wildcard
    /// Key Vault origin, and leaves it out otherwise.
    KeyVault,
    /// Azure DevOps. Its listener runs only with `--devops-port` or `--devops-origin`.
    DevOps,
    /// Azure Blob Storage's data plane, which stores containers and blobs. Its listener runs only
    /// with `--blob-port` or `--blob-origin`. A client reaches each public storage account's Blob
    /// service at `<account>.blob.core.windows.net`.
    Blob,
    /// Azure Queue Storage's data plane, which stores queues and their messages. Its listener runs
    /// only with `--queue-port` or `--queue-origin`. A client reaches each public storage account's
    /// Queue service at `<account>.queue.core.windows.net`.
    Queue,
    /// Azure App Configuration's data plane, which stores key-values. Its listener runs only with
    /// `--app-configuration-port` or `--app-configuration-origin`.
    AppConfiguration,
    /// The managed identity endpoint, which gives code running in Azure tokens for the identity
    /// Azure assigns it. It serves the Azure Instance Metadata Service (IMDS) token path,
    /// [`IMDS_TOKEN_PATH`], which released clients reach at `http://169.254.169.254`, and the
    /// App Service token path, [`APP_SERVICE_TOKEN_PATH`], which they reach at the URL in
    /// `IDENTITY_ENDPOINT`. Before a provider sees a token request, the listener checks that an
    /// App Service request's `X-IDENTITY-HEADER` header carries the `IDENTITY_HEADER` secret and
    /// that an IMDS request carries the `Metadata: true` header.
    ManagedIdentity,
    /// An endpoint declared by a provider under its own name.
    Named(&'static str),
}

/// The path of the IMDS token endpoint, which Microsoft documents at
/// `http://169.254.169.254/metadata/identity/oauth2/token`.
pub const IMDS_TOKEN_PATH: &str = "/metadata/identity/oauth2/token";

/// The path of the App Service token endpoint that `azure-double start` reports in
/// `IDENTITY_ENDPOINT`: `/MSI/token`, as App Service's REST endpoint reference shows it.
pub const APP_SERVICE_TOKEN_PATH: &str = "/MSI/token";

impl Host {
    /// The built-in host names, in their reporting order. Provider declarations can add more.
    pub const ALL: &'static [Self] = &[
        Self::Portal,
        Self::ResourceManager,
        Self::Authority,
        Self::Graph,
        Self::KeyVault,
        Self::DevOps,
        Self::Blob,
        Self::Queue,
        Self::AppConfiguration,
        Self::ManagedIdentity,
    ];

    /// The host's name, as `azure-double start --output json` names its endpoint and as
    /// management input names the host, such as `resourceManager`.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Portal => "portal",
            Self::ResourceManager => "resourceManager",
            Self::Authority => "authority",
            Self::Graph => "graph",
            Self::KeyVault => "keyVault",
            Self::DevOps => "devOps",
            Self::Blob => "blob",
            Self::Queue => "queue",
            Self::AppConfiguration => "appConfiguration",
            Self::ManagedIdentity => "managedIdentity",
            Self::Named(name) => name,
        }
    }

    /// The built-in host that [`Host::name`] names `name`, ignoring ASCII letter case, or `None`.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .copied()
            .find(|host| host.name().eq_ignore_ascii_case(name))
    }

    /// Platform hosts and declared built-in listeners in reporting order, followed by the
    /// declared named listeners.
    pub fn including(declared: impl Iterator<Item = Self> + Clone) -> impl Iterator<Item = Self> {
        Self::ALL
            .iter()
            .copied()
            .filter({
                let declared = declared.clone();
                move |host| !host.is_dedicated() || declared.clone().any(|entry| entry == *host)
            })
            .chain(declared.filter(|host| matches!(host, Self::Named(_))))
    }

    /// Whether one provider must declare this endpoint before serving routes on it.
    #[must_use]
    pub const fn is_dedicated(self) -> bool {
        matches!(
            self,
            Self::DevOps | Self::Blob | Self::Queue | Self::AppConfiguration | Self::Named(_)
        )
    }
}

/// The origin at which each running host is reached, such as `http://127.0.0.1:7401/`.
///
/// Azure services put their own and each other's addresses in responses: a sign-in authority names
/// its token endpoint in its discovery document, and a list response links to its next page. A
/// provider builds those addresses from these origins, which are the addresses the listeners
/// actually bound, rather than from a request's `Host` header. A wildcard origin keeps its
/// wildcard, such as `https://*.keys.azure-double.localhost/`, and a provider puts a name such as
/// the vault's in place of the `*`.
///
/// The origins also carry the root certificates that Azure Double trusts, and the certificates an
/// operator gave for host names, so that a provider can call another host with [`Origins::fetch`],
/// read a sign-in authority's metadata with [`Origins::fetch_metadata`], or build an HTTPS client
/// with [`Origins::tls_client_config`], and no setting of its own.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Origins {
    entries: Vec<(Host, String)>,
    aliases: Vec<(Host, String)>,
    addresses: Vec<(Host, IpAddr)>,
    roots: Vec<Vec<u8>>,
    certificates: Vec<(String, Vec<u8>)>,
    cloud: CloudProfile,
}

impl Origins {
    /// Records the origin of each running host. Each origin is a scheme, host, and port that ends
    /// with `/`.
    #[must_use]
    pub fn new(entries: Vec<(Host, String)>) -> Self {
        Self {
            entries,
            aliases: Vec::new(),
            addresses: Vec::new(),
            roots: Vec::new(),
            certificates: Vec::new(),
            cloud: CloudProfile::default(),
        }
    }

    /// Records the cloud whose identities the running hosts serve: the audiences they accept and
    /// the values the cloud metadata publishes. Without it, the hosts serve
    /// [`CloudProfile::public`].
    #[must_use]
    pub fn with_cloud(mut self, cloud: CloudProfile) -> Self {
        self.cloud = cloud;
        self
    }

    /// The cloud whose identities the running hosts serve.
    #[must_use]
    pub fn cloud(&self) -> &CloudProfile {
        &self.cloud
    }

    /// The Key Vault DNS suffix that a client puts after a vault's name to reach it, with the
    /// listener's port when its origin names one, such as `vault.azure-double.localhost:7404` for
    /// the wildcard origin `https://*.vault.azure-double.localhost:7404/`.
    ///
    /// Only a wildcard origin locates its one configured vault by a name under a suffix, so any
    /// other Key Vault origin, or none, has no suffix.
    #[must_use]
    pub fn key_vault_dns_suffix(&self) -> Option<String> {
        let origin = self.get(Host::KeyVault)?;
        let (_, rest) = origin.split_once("://")?;
        let authority = rest.trim_end_matches('/');
        let suffix = authority.strip_prefix("*.")?;
        (!suffix.is_empty() && !suffix.contains(['/', '*'])).then(|| suffix.to_ascii_lowercase())
    }

    /// The name every vault created through Resource Manager is a label under, with the Key Vault
    /// listener's port when it isn't the scheme's default, such as
    /// `vault.azure-double.localhost:7404` under the default.
    ///
    /// It's the cloud's [`CloudProfile::vault_parent`], where the Key Vault provider serves each
    /// created vault, and only when the Key Vault listener routes names under it to Key Vault, as
    /// [`Origins::key_vault_routes`] decides. A listener that shares its port under concrete names,
    /// or a wildcard origin under another name, such as `https://*.keys.localhost:7404/`, serves
    /// only the configured vault, so the provider refuses to create vaults and there's none. It
    /// can differ from [`Origins::key_vault_dns_suffix`], the suffix a client registers, which is
    /// where the configured vault is.
    #[must_use]
    pub fn vault_host_suffix(&self) -> Option<String> {
        let (scheme, _, port) = origin_parts(self.get(Host::KeyVault)?);
        let parent = self.cloud().vault_parent();
        if !self.key_vault_routes(&format!("vault-name.{parent}")) {
            return None;
        }
        let default = if scheme == "https" { 443 } else { 80 };
        Some(if port == default {
            parent.to_owned()
        } else {
            format!("{parent}:{port}")
        })
    }

    /// Whether the Key Vault listener answers a request for `host`, a lowercase host name sent as
    /// both the TLS server name and the request target, with the Key Vault host.
    #[must_use]
    pub fn key_vault_routes(&self, host: &str) -> bool {
        authority::listener_host(&self.listener_names(Host::KeyVault), Some(host), Some(host))
            == Some(Host::KeyVault)
    }

    /// Records the other origins at which a running host's listener serves it, such as
    /// `https://authority.azure-double.localhost:7402/` for an authority whose origin is
    /// `https://localhost:7402/`. [`Origins::fetch`] calls these too; [`Origins::get`] still
    /// returns each host's own origin.
    #[must_use]
    pub fn with_aliases(mut self, aliases: Vec<(Host, String)>) -> Self {
        self.aliases = aliases;
        self
    }

    /// Records the address at which a client on this machine connects to each running host's
    /// listener, such as `127.0.0.1`.
    #[must_use]
    pub fn with_addresses(mut self, addresses: Vec<(Host, IpAddr)>) -> Self {
        self.addresses = addresses;
        self
    }

    /// Records the root certificates, each DER encoded, that Azure Double trusts: the roots the
    /// HTTPS listeners' certificates chain to and any an operator names.
    /// [`Origins::tls_client_config`] trusts these roots and the recorded certificates, and no
    /// others. [`Origins::fetch`] trusts these roots for a name with no recorded certificate.
    #[must_use]
    pub fn with_roots(mut self, roots: Vec<Vec<u8>>) -> Self {
        self.roots = roots;
        self
    }

    /// Records the certificates, each DER encoded, that an operator gave the HTTPS listeners for
    /// host names, each with its name, such as `graph.microsoft.com` or `*.vault.azure.net`.
    /// [`Origins::tls_client_config`] trusts exactly these certificates, each for the names it
    /// lists, as well as the roots. [`Origins::fetch`] trusts the certificate recorded for the
    /// name it calls, chosen as the listener chooses it, and nothing else for that name.
    #[must_use]
    pub fn with_certificates(mut self, certificates: Vec<(String, Vec<u8>)>) -> Self {
        self.certificates = certificates;
        self
    }

    /// Returns the origin of `host`, or `None` if that host isn't running.
    #[must_use]
    pub fn get(&self, host: Host) -> Option<&str> {
        self.entries
            .iter()
            .find(|(running, _)| *running == host)
            .map(|(_, origin)| origin.as_str())
    }

    /// Every bound host and its advertised origin.
    pub fn iter(&self) -> impl Iterator<Item = (Host, &str)> {
        self.entries
            .iter()
            .map(|(host, origin)| (*host, origin.as_str()))
    }

    /// Each host, with each name it's reached at, that the listener serving `host` serves: every
    /// origin and alias with the scheme and port of `host`'s origin, since each listener has its
    /// own port. Empty if `host` isn't running.
    #[must_use]
    pub fn listener_names(&self, host: Host) -> Vec<(Host, String)> {
        let Some(own) = self.get(host).map(origin_parts) else {
            return Vec::new();
        };
        self.entries
            .iter()
            .chain(&self.aliases)
            .filter_map(|(served, origin)| {
                let (scheme, name, port) = origin_parts(origin);
                (scheme == own.0 && port == own.2).then(|| (*served, name.to_owned()))
            })
            .collect()
    }
    /// Returns the recorded address at which a client reaches this host's listener, or
    /// `None` if none was recorded.
    #[must_use]
    pub fn address(&self, host: Host) -> Option<IpAddr> {
        self.addresses
            .iter()
            .find(|(running, _)| *running == host)
            .map(|&(_, address)| address)
    }
}

/// The scheme, host name and port of an origin.
///
/// For example, `https://*.vault.azure-double.localhost:7404/`. The port is the scheme's
/// default, 80 for `http` or 443 for `https`, when the origin leaves it out. An IPv6 host keeps
/// its brackets, as in `[::1]`.
#[must_use]
pub fn origin_parts(origin: &str) -> (&str, &str, u16) {
    let (scheme, rest) = origin.split_once("://").unwrap_or(("http", origin));
    let authority = rest.split('/').next().unwrap_or_default();
    let default = if scheme == "https" { 443 } else { 80 };
    match authority.rsplit_once(':') {
        Some((name, port)) if !port.contains(']') => {
            (scheme, name, port.parse().unwrap_or(default))
        }
        _ => (scheme, authority, default),
    }
}
/// A request matched to one of a provider's routes.
///
/// A new field can be added without breaking a provider: the struct is `#[non_exhaustive]`, so a
/// provider reads its fields and builds one, in a test, with [`Call::new`].
#[non_exhaustive]
pub struct Call<'a> {
    /// The [`Route::id`] of the matched route, which a provider gets as a variant of the enum that
    /// [`routes!`] writes.
    route: &'static str,
    /// The segments captured by the route's `{name}` segments, in template order.
    pub params: &'a [(&'static str, String)],
    /// The request, with its body read in full.
    pub request: &'a Request,
    /// The origin of every running host.
    pub origins: &'a Origins,
    /// The one authorization point. A provider that decides who may call it hands the [`Gate`]
    /// what its own checks found, and answers as the decision says.
    pub gate: &'a Gate,
    /// Resource Manager, through which the provider sends a request to another provider's route
    /// in-process with [`ResourceManager::dispatch`]. A provider can keep a clone of it after its
    /// handler returns, such as on a thread it starts to go on dispatching once it has answered.
    pub resource_manager: Arc<dyn ResourceManager>,
    /// The caller Resource Manager's checks admitted, for a route that declares [`Access`], and
    /// `None` for any other route. The server sets it after the checks pass, with
    /// [`Call::with_admitted`]; no header of the request can.
    pub admitted: Option<Principal>,
}

/// Shows every field but the ID of the route, which a provider gets as a variant of the enum that
/// [`routes!`] writes.
impl fmt::Debug for Call<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Call")
            .field("params", &self.params)
            .field("request", &self.request)
            .field("origins", &self.origins)
            .field("gate", &self.gate)
            .field("resource_manager", &self.resource_manager)
            .field("admitted", &self.admitted)
            .finish_non_exhaustive()
    }
}

impl<'a> Call<'a> {
    /// A call to `route` with the segments `params` captured, for `request`, with the origins of
    /// the running hosts and the gate for this request.
    ///
    /// The server builds each call this way. A test that calls a provider without the server
    /// does the same, and passes [`Gate::standard`] to get the provider's own checks. The call
    /// reaches Resource Manager as [`Unreachable`] and has no [`admitted`](Self::admitted)
    /// caller.
    #[must_use]
    pub fn new(
        route: &'static str,
        params: &'a [(&'static str, String)],
        request: &'a Request,
        origins: &'a Origins,
        gate: &'a Gate,
    ) -> Self {
        Self {
            route,
            params,
            request,
            origins,
            gate,
            resource_manager: Arc::new(Unreachable),
            admitted: None,
        }
    }

    /// The call, reaching Resource Manager through `resource_manager`.
    #[must_use]
    pub fn with_resource_manager(mut self, resource_manager: Arc<dyn ResourceManager>) -> Self {
        self.resource_manager = resource_manager;
        self
    }

    /// The call, with `principal` as the caller Resource Manager's checks admitted.
    #[must_use]
    pub fn with_admitted(mut self, principal: Principal) -> Self {
        self.admitted = Some(principal);
        self
    }

    /// The same call with `params` as its captured segments, as when a provider has replaced a
    /// name in the path with its ID.
    #[must_use]
    pub fn with_params<'b>(&self, params: &'b [(&'static str, String)]) -> Call<'b>
    where
        'a: 'b,
    {
        Call {
            params,
            admitted: self.admitted.clone(),
            resource_manager: Arc::clone(&self.resource_manager),
            ..*self
        }
    }

    /// Returns the segment captured by `{name}`, or `None` if the route has no such segment.
    #[must_use]
    pub fn param(&self, name: &str) -> Option<&'a str> {
        self.params
            .iter()
            .find(|(captured, _)| *captured == name)
            .map(|(_, value)| value.as_str())
    }
}

/// A command group that a provider adds to the `azure-double` command line.
#[derive(Debug, Clone, Copy)]
pub struct CommandGroup {
    /// The group's name, as typed after `azure-double`.
    pub name: &'static str,
    /// One line for the list of command groups in `azure-double --help`.
    pub summary: &'static str,
    /// Runs the group with the arguments that follow its name and returns the exit status. A
    /// group answers `--help` itself and reports argument problems with [`usage_error`].
    pub run: fn(&[OsString]) -> io::Result<ExitCode>,
}

/// Reports a command-line argument problem the way every `azure-double` command does, and
/// returns exit status 2.
///
/// The message names the problem, the argument that caused it, and the help command that shows
/// the correct syntax, such as `azure-double portal --help`.
///
/// # Errors
///
/// Returns an error if standard error can't be written.
pub fn usage_error(problem: &str, argument: &OsStr, help: &str) -> io::Result<ExitCode> {
    let argument = argument.to_string_lossy();
    writeln!(
        io::stderr().lock(),
        "{problem} \"{}\". Run '{help}' for usage.",
        argument.escape_debug()
    )?;
    Ok(ExitCode::from(2))
}

#[cfg(test)]
mod tests {
    use super::Host;

    #[test]
    fn the_vault_host_suffix_is_the_cloud_vault_parent_when_the_listener_routes_it() {
        use super::{Origins, cloud::CloudProfile};
        let origins = |origin: &str, cloud: CloudProfile| {
            Origins::new(vec![(Host::KeyVault, origin.to_owned())]).with_cloud(cloud)
        };
        let team = CloudProfile::azure_double("team.localhost").expect("a valid suffix");
        let wildcard = origins("https://*.vault.team.localhost:7404/", team.clone());
        assert_eq!(
            wildcard.vault_host_suffix(),
            wildcard.key_vault_dns_suffix(),
            "a wildcard origin gives one suffix both ways"
        );
        assert_eq!(
            wildcard.vault_host_suffix().as_deref(),
            Some("vault.team.localhost:7404")
        );
        let default = origins("https://localhost:7404/", CloudProfile::public());
        assert_eq!(default.key_vault_dns_suffix(), None);
        assert_eq!(
            default.vault_host_suffix().as_deref(),
            Some("vault.azure-double.localhost:7404"),
            "under the default, created vaults are under vault.azure-double.localhost"
        );
        assert_eq!(
            origins("https://localhost/", team)
                .vault_host_suffix()
                .as_deref(),
            Some("vault.team.localhost")
        );
        assert_eq!(Origins::new(Vec::new()).vault_host_suffix(), None);
        let other = origins("https://*.keys.localhost:7404/", CloudProfile::public());
        assert_eq!(
            other.key_vault_dns_suffix().as_deref(),
            Some("keys.localhost:7404"),
            "a client registers the configured vault's suffix"
        );
        assert_eq!(
            other.vault_host_suffix(),
            None,
            "the listener routes no created vault's name"
        );
        let shared = Origins::new(vec![
            (Host::KeyVault, "https://keys.localhost:7404/".to_owned()),
            (Host::Graph, "https://graph.localhost:7404/".to_owned()),
        ]);
        assert_eq!(shared.vault_host_suffix(), None);
    }
}
