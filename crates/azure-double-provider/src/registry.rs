//! The provider registry: each provider crate declares itself, and the registry decides what
//! starts and in what order.
//!
//! A crate describes its service once, as a [`Declaration`]: its name, the [`Handle`]s it needs
//! because it can't run without them, the handles it integrates with when they happen to be
//! present, and the handles it offers to others. The registry reads the declarations, never
//! per-provider startup code, so adding a provider adds no entry to a central list.
//!
//! [`Registry::start`] resolves the whole plan before anything runs, and returns an error that
//! names the problem for an unknown service name, a needed handle that nothing offers, a handle
//! offered twice, a cycle, a handle offered as one type and asked for as another, two services
//! that serve overlapping routes on one host, two services that serve one Resource Manager
//! resource type, with any method, on a resource or the collection, at any scope, and a
//! [`Manifest`] that disagrees with its service's routes or leaves out its default resource's type.
//! The caller binds no listener until it succeeds. [`Running::resource_types`] says which service
//! serves each resource type, read from the routes the services declare, and
//! [`Running::manifests`] holds each service's manifest, which adds what those routes can't say.
//! A service that needs [`MANIFESTS`] reads them, with the api-versions the routes declare.
//!
//! A [`Handle`] is a typed key defined once by the crate that owns the value, such as a
//! `Mailbox` handle in the mail crate. The registry stores the value type-erased, so it knows no
//! provider's types, and a lookup of the wrong type doesn't compile.
//!
//! # Examples
//!
//! ```
//! use azure_double_provider::registry::{Built, Declaration, Handle, Handles, Registry};
//!
//! const GREETING: Handle<String> = Handle::new("greeter.greeting");
//!
//! let greeter = Declaration::new("greeter", "Offers a greeting.", |_| {
//!     Ok(Built::new().offer(&GREETING, "hello".to_owned()))
//! })
//! .offers(&GREETING);
//! let listener = Declaration::new("listener", "Reads the greeting if it's there.", |handles| {
//!     assert_eq!(handles.get(&GREETING).as_deref(), Some("hello"));
//!     Ok(Built::new())
//! })
//! .integrates(&GREETING);
//!
//! let running = Registry::new(vec![listener, greeter])
//!     .start(&["listener", "greeter"], Handles::new())
//!     .expect("the plan is valid");
//! // The greeter is built first, because the listener integrates with it.
//! assert_eq!(running.roster().names(), ["greeter", "listener"]);
//! ```

use std::any::{Any, TypeId};
use std::collections::BTreeMap;
use std::error::Error;
use std::fmt;
use std::marker::PhantomData;
use std::sync::Arc;

use azure_double_ambient::{ServiceClock, Space};
use serde_json::{Value, json};

use crate::stream::StreamHandler;
use crate::{Host, Provider, Route};

mod endpoint;
mod manifest;
mod resource_types;

pub use endpoint::{Endpoint, Protocol};
pub use manifest::{DefaultResource, MANIFESTS, Manifest, ManifestType, Manifests};
pub use resource_types::{ResourceTypes, Scope, Served, Target};

/// The instance's one service clock, offered by the clock service that every instance starts.
pub const CLOCK: Handle<ServiceClock> = Handle::new("clock.service");

/// Where the instance's environment and its callers are, which the platform supplies from what
/// `start` is told. A service that reports the caller's address reads it from
/// [`Space::network_address`].
pub const SPACE: Handle<Space> = Handle::new("platform.space");

/// Whether errors show the secrets that a service otherwise redacts, which the platform supplies
/// from what `start` is told.
pub const SHOW_SECRETS: Handle<bool> = Handle::new("platform.show-secrets");

/// A typed key for a value that one service offers and others read.
///
/// The crate that owns the value type defines the handle once, as a constant. A lookup hands out
/// a clone, so every clone reads and writes the same state, as a `Clone` handle such as an `Arc`
/// does.
pub struct Handle<T> {
    name: &'static str,
    value: PhantomData<fn() -> T>,
}

impl<T> Handle<T> {
    /// A handle with this name, written `<service>.<thing>` such as `mail.mailbox`. Two
    /// services can't offer the same name.
    #[must_use]
    pub const fn new(name: &'static str) -> Self {
        Self {
            name,
            value: PhantomData,
        }
    }

    /// The handle's name.
    #[must_use]
    pub const fn name(&self) -> &'static str {
        self.name
    }
}

impl<T> Clone for Handle<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for Handle<T> {}

impl<T> fmt::Debug for Handle<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Handle").field(&self.name).finish()
    }
}

/// A handle's name and value type, as a declaration records them.
#[derive(Debug, Clone, Copy)]
struct Key {
    name: &'static str,
    type_id: TypeId,
    type_name: &'static str,
}

impl Key {
    fn of<T: 'static>(handle: &Handle<T>) -> Self {
        Self {
            name: handle.name,
            type_id: TypeId::of::<T>(),
            type_name: std::any::type_name::<T>(),
        }
    }
}

type Erased = Arc<dyn Any + Send + Sync>;

/// The values the services built so far offer, and the values the platform supplies.
#[derive(Clone, Default)]
pub struct Handles {
    values: BTreeMap<&'static str, (TypeId, Erased)>,
}

impl Handles {
    /// No values.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a value that the platform itself supplies, such as the request recorder, so a
    /// service can need it without another service offering it.
    #[must_use]
    pub fn with<T: Clone + Send + Sync + 'static>(mut self, handle: &Handle<T>, value: T) -> Self {
        self.insert(Key::of(handle), Arc::new(value));
        self
    }

    fn insert(&mut self, key: Key, value: Erased) {
        self.values.insert(key.name, (key.type_id, value));
    }

    /// A clone of the value behind `handle`, or `None` when no running service offers it.
    #[must_use]
    pub fn get<T: Clone + Send + Sync + 'static>(&self, handle: &Handle<T>) -> Option<T> {
        let (type_id, value) = self.values.get(handle.name)?;
        if *type_id != TypeId::of::<T>() {
            return None;
        }
        value.downcast_ref::<T>().cloned()
    }

    /// Like [`Handles::get`], for a handle the service declared it needs.
    ///
    /// # Errors
    ///
    /// Returns a message that names the handle when it isn't there.
    pub fn require<T: Clone + Send + Sync + 'static>(
        &self,
        handle: &Handle<T>,
    ) -> Result<T, String> {
        self.get(handle).ok_or_else(|| {
            format!(
                "the handle '{}' isn't available, though the service declared that it needs it",
                handle.name
            )
        })
    }
}

impl fmt::Debug for Handles {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.values.keys()).finish()
    }
}

/// What a service's build returns: the provider it serves, if any, and the values it offers.
#[derive(Default)]
pub struct Built {
    provider: Option<Box<dyn Provider>>,
    offers: Vec<(Key, Erased)>,
}

impl Built {
    /// A service with no provider and no offers.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The provider that serves this service's routes, commands, and management operations.
    #[must_use]
    pub fn provider(mut self, provider: Box<dyn Provider>) -> Self {
        self.provider = Some(provider);
        self
    }

    /// Offers `value` under `handle`. The service must also declare it with
    /// [`Declaration::offers`].
    #[must_use]
    pub fn offer<T: Clone + Send + Sync + 'static>(mut self, handle: &Handle<T>, value: T) -> Self {
        self.offers.push((Key::of(handle), Arc::new(value)));
        self
    }
}

impl fmt::Debug for Built {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Built")
            .field("provider", &self.provider.is_some())
            .field(
                "offers",
                &self
                    .offers
                    .iter()
                    .map(|(key, _)| key.name)
                    .collect::<Vec<_>>(),
            )
            .finish()
    }
}

type Build = Box<dyn FnOnce(&Handles) -> Result<Built, String> + Send>;

/// One service's declaration: what it is called, what it needs, what it integrates with, what it
/// offers, and how to build it.
pub struct Declaration {
    name: &'static str,
    summary: &'static str,
    title: Option<&'static str>,
    category: Category,
    core: bool,
    hosts: &'static [Host],
    endpoints: &'static [Endpoint],
    management: &'static [&'static str],
    manifest: Option<Manifest>,
    resource_types: &'static [&'static str],
    needs: Vec<Key>,
    integrates: Vec<Key>,
    offers: Vec<Key>,
    build: Option<Build>,
}

impl Declaration {
    /// A service named `name`, the word a person gives `--service`, built by `build`. `build`
    /// reads the handles of the services built before it and returns what the service serves
    /// and offers, or a message that says why it can't start.
    #[must_use]
    pub fn new(
        name: &'static str,
        summary: &'static str,
        build: impl FnOnce(&Handles) -> Result<Built, String> + Send + 'static,
    ) -> Self {
        Self {
            name,
            summary,
            title: None,
            category: Category::Other,
            core: false,
            hosts: &[],
            endpoints: &[],
            management: &[],
            manifest: None,
            resource_types: &[],
            needs: Vec::new(),
            integrates: Vec::new(),
            offers: Vec::new(),
            build: Some(Box::new(build)),
        }
    }

    /// The service's name, the word a person gives `--service`.
    #[must_use]
    pub const fn name(&self) -> &'static str {
        self.name
    }

    /// How the portal's All services page lists the service: by `title`, the name a person
    /// knows it by, such as `Azure Key Vault`, under `category`. Without it the service is listed
    /// by its name under [`Category::Other`].
    #[must_use]
    pub fn listed(mut self, title: &'static str, category: Category) -> Self {
        self.title = Some(title);
        self.category = category;
        self
    }

    /// Marks the service as part of the platform: it starts whatever is selected.
    #[must_use]
    pub fn core(mut self) -> Self {
        self.core = true;
        self
    }

    /// The platform hosts on which this service serves routes. A request to one of them while
    /// the service isn't running gets the not-started error, unless another running service
    /// declares the host. Use [`Self::endpoints`] for a dedicated listener.
    #[must_use]
    pub fn hosts(mut self, hosts: &'static [Host]) -> Self {
        self.hosts = hosts;
        self
    }

    /// The opt-in listeners only this service may declare and serve.
    #[must_use]
    pub fn endpoints(mut self, endpoints: &'static [Endpoint]) -> Self {
        self.endpoints = endpoints;
        self
    }

    fn served_hosts(&self) -> impl Iterator<Item = Host> + '_ {
        self.endpoints
            .iter()
            .map(|endpoint| endpoint.host)
            .chain(self.hosts.iter().copied())
    }

    /// The first path segments, after the management prefix, of this service's management
    /// operations, such as `tenants`. A management request for one of them while the service
    /// isn't running gets the not-started error.
    #[must_use]
    pub fn management(mut self, roots: &'static [&'static str]) -> Self {
        self.management = roots;
        self
    }

    /// What the service's Resource Manager routes can't say about its control plane.
    #[must_use]
    pub fn manifest(mut self, manifest: Manifest) -> Self {
        self.manifest = Some(manifest);
        self
    }

    /// The Resource Manager types the service serves in resource groups that its manifest, if it
    /// has one, doesn't list, such as `Microsoft.Storage/storageAccounts`. A request for the
    /// resources of a type listed here or in the manifest while the service isn't running gets the
    /// not-started error, unless a running service serves the type. A running service must serve
    /// each type it lists here as a top-level type in a resource group.
    #[must_use]
    pub fn resource_types(mut self, types: &'static [&'static str]) -> Self {
        self.resource_types = types;
        self
    }

    /// A hard dependency: the service can't run without `handle`, so the service that offers it
    /// starts too, and is built first.
    #[must_use]
    pub fn needs<T: 'static>(mut self, handle: &Handle<T>) -> Self {
        self.needs.push(Key::of(handle));
        self
    }

    /// An optional integration: when a running service offers `handle`, this service is built
    /// after it and can read it. It never adds that service to what starts.
    #[must_use]
    pub fn integrates<T: 'static>(mut self, handle: &Handle<T>) -> Self {
        self.integrates.push(Key::of(handle));
        self
    }

    /// A handle this service offers. Its build must offer it with [`Built::offer`].
    #[must_use]
    pub fn offers<T: 'static>(mut self, handle: &Handle<T>) -> Self {
        self.offers.push(Key::of(handle));
        self
    }
}

impl fmt::Debug for Declaration {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Declaration")
            .field("name", &self.name)
            .field("core", &self.core)
            .finish_non_exhaustive()
    }
}

/// Why the registry can't start the services.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegistryError(String);

impl RegistryError {
    fn new(message: String) -> Self {
        Self(message)
    }

    /// The message, which says what is wrong and what to do.
    #[must_use]
    pub fn message(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for RegistryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Error for RegistryError {}

/// Why a service is running.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    /// It's part of the platform and starts whatever is selected.
    Core,
    /// A person asked for it, or no selection was made and every service was asked for.
    Asked,
    /// A service that was asked for needs it, directly or through others.
    Dependency,
}

impl Reason {
    /// The reason as the status report writes it.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Core => "core",
            Self::Asked => "asked",
            Self::Dependency => "dependency",
        }
    }
}

/// The group the portal's All services page lists a service under.
///
/// The category names and their order follow the Azure product categories page,
/// <https://azure.microsoft.com/products/category>, as read in December 2026, with
/// [`Category::Other`] last.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Category {
    /// Ingesting and analyzing data, such as Azure Event Hubs.
    Analytics,
    /// Running workloads, such as Virtual Machine Scale Sets.
    Compute,
    /// Tools for building applications, such as App Configuration.
    DeveloperTools,
    /// Planning, source control, and pipelines, such as Azure DevOps.
    DevOps,
    /// Directories, sign-in, and identities, such as Microsoft Entra ID.
    Identity,
    /// Connecting applications and passing messages, such as Azure Service Bus.
    Integration,
    /// Managing and monitoring resources, such as Azure Resource Manager.
    ManagementAndGovernance,
    /// Protecting secrets and keys, such as Azure Key Vault.
    Security,
    /// Storing data, such as Azure Storage.
    Storage,
    /// Anything Azure Double adds that no Azure category names, such as its clock.
    Other,
}

impl Category {
    /// The category's heading, as the portal shows it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Analytics => "Analytics",
            Self::Compute => "Compute",
            Self::DeveloperTools => "Developer tools",
            Self::DevOps => "DevOps",
            Self::Identity => "Identity",
            Self::Integration => "Integration",
            Self::ManagementAndGovernance => "Management and governance",
            Self::Security => "Security",
            Self::Storage => "Storage",
            Self::Other => "Other",
        }
    }
}

/// One declared service as the All services page lists it, running or not.
#[derive(Debug, Clone)]
pub struct Listing {
    /// The service's name, the word a person gives `--service`.
    pub name: &'static str,
    /// The name a person knows the service by.
    pub title: &'static str,
    /// The group it's listed under.
    pub category: Category,
    /// What it does, in one sentence.
    pub summary: &'static str,
    /// Whether it's running.
    pub running: bool,
}

impl Listing {
    /// The option that starts the service, or `None` when it's running.
    #[must_use]
    pub fn start(&self) -> Option<String> {
        (!self.running).then(|| start_option(self.name))
    }
}

/// The `azure-double start` option that starts the service named `name`.
fn start_option(name: &str) -> String {
    format!("--service {name}")
}

/// A service that is running.
#[derive(Debug, Clone)]
pub struct RunningService {
    /// The service's name.
    pub name: &'static str,
    /// What it does, in one sentence.
    pub summary: &'static str,
    /// Why it started.
    pub reason: Reason,
    /// For a dependency, the services from the one asked for to this one. Empty for core, and
    /// just its own name for a service that was asked for.
    pub path: Vec<&'static str>,
    hosts: Vec<Host>,
}

/// One optional integration of a running service, and whether it's present.
#[derive(Debug, Clone)]
pub struct Integration {
    /// The running service that reads the handle.
    pub consumer: &'static str,
    /// The handle's name.
    pub handle: &'static str,
    /// The running service that offers the handle, or `None` when the integration is absent.
    pub provider: Option<&'static str>,
}

/// A declared service that isn't running.
#[derive(Debug, Clone)]
pub struct NotStarted {
    /// The service's name.
    pub name: &'static str,
    hosts: Vec<Host>,
    management: &'static [&'static str],
    manifest: Option<Manifest>,
    resource_types: &'static [&'static str],
}

impl NotStarted {
    /// The option that starts the service.
    #[must_use]
    pub fn option(&self) -> String {
        start_option(self.name)
    }

    /// The not-started error's message: it names the service and how to start it.
    #[must_use]
    pub fn message(&self) -> String {
        format!(
            "The service '{}' is not running in this Azure Double. Start Azure Double with {} to run it.",
            self.name,
            self.option()
        )
    }
}

/// What started and why, for the status report and for the not-started errors.
#[derive(Debug, Clone, Default)]
pub struct Roster {
    running: Vec<RunningService>,
    integrations: Vec<Integration>,
    not_started: Vec<NotStarted>,
    listings: Vec<Listing>,
}

impl Roster {
    /// Every declared service, running or not, ordered by category and then by title, so each
    /// category's services are together.
    #[must_use]
    pub fn listings(&self) -> &[Listing] {
        &self.listings
    }

    /// The running services, in the order they were built.
    #[must_use]
    pub fn running(&self) -> &[RunningService] {
        &self.running
    }

    /// The names of the running services, in the order they were built.
    #[must_use]
    pub fn names(&self) -> Vec<&'static str> {
        self.running.iter().map(|service| service.name).collect()
    }

    /// Each running service's optional integrations, present or absent.
    #[must_use]
    pub fn integrations(&self) -> &[Integration] {
        &self.integrations
    }

    /// The services the build declares that didn't start.
    #[must_use]
    pub fn not_started(&self) -> &[NotStarted] {
        &self.not_started
    }

    /// The service to name when a request reaches `host`, whose listener no running service
    /// serves, and a service that isn't running declares.
    #[must_use]
    pub fn not_started_on(&self, host: Host) -> Option<&NotStarted> {
        if self
            .running
            .iter()
            .any(|service| service.hosts.contains(&host))
        {
            return None;
        }
        self.not_started
            .iter()
            .find(|service| service.hosts.contains(&host))
    }

    /// The service that isn't running and declares `root` as the first path segment of its
    /// management operations.
    #[must_use]
    pub fn not_started_managing(&self, root: &str) -> Option<&NotStarted> {
        self.not_started
            .iter()
            .find(|service| service.management.contains(&root))
    }

    /// The service that isn't running and lists `resource_type`, such as
    /// `Microsoft.KeyVault/vaults`, in its [`Manifest`] or with
    /// [`Declaration::resource_types`], compared without regard to ASCII case.
    #[must_use]
    pub fn not_started_serving(&self, resource_type: &str) -> Option<&NotStarted> {
        let (namespace, name) = resource_type.split_once('/')?;
        self.not_started.iter().find(|service| {
            service
                .resource_types
                .iter()
                .any(|declared| declared.eq_ignore_ascii_case(resource_type))
                || service.manifest.is_some_and(|manifest| {
                    manifest.namespace.eq_ignore_ascii_case(namespace)
                        && manifest
                            .resource_types
                            .iter()
                            .any(|listed| listed.name.eq_ignore_ascii_case(name))
                })
        })
    }

    /// The report: `running`, `integrations`, and `notStarted`, as JSON. Each running service
    /// lists the names of the listeners it serves in `hosts`.
    #[must_use]
    pub fn report(&self) -> Value {
        let running: Vec<Value> = self
            .running
            .iter()
            .map(|service| {
                let mut entry = json!({
                    "name": service.name,
                    "summary": service.summary,
                    "reason": service.reason.name(),
                    "hosts": service.hosts.iter().map(|host| host.name()).collect::<Vec<_>>(),
                });
                // The path only means something for a service another service brought in.
                if service.reason == Reason::Dependency {
                    entry["path"] = json!(service.path);
                }
                entry
            })
            .collect();
        let integrations: Vec<Value> = self
            .integrations
            .iter()
            .map(|integration| {
                json!({
                    "consumer": integration.consumer,
                    "handle": integration.handle,
                    "present": integration.provider.is_some(),
                    "provider": integration.provider,
                })
            })
            .collect();
        let not_started: Vec<Value> = self
            .not_started
            .iter()
            .map(|service| json!({ "name": service.name, "start": service.option() }))
            .collect();
        json!({
            "running": running,
            "integrations": integrations,
            "notStarted": not_started,
        })
    }
}

/// The services that started, in build order, with what started and why.
pub struct Running {
    providers: Vec<Box<dyn Provider>>,
    /// The name of the service each provider belongs to, in the order of `providers`.
    services: Vec<&'static str>,
    roster: Roster,
    handles: Handles,
    resource_types: ResourceTypes,
    manifests: Vec<(&'static str, Manifest)>,
    streams: StreamHandlers,
}

/// The handler of each stream listener that a running service declares, with the listener's host.
pub type StreamHandlers = Vec<(Host, Arc<dyn StreamHandler>)>;

impl fmt::Debug for Running {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Running")
            .field("services", &self.roster.names())
            .finish_non_exhaustive()
    }
}

impl Running {
    /// What started and why.
    #[must_use]
    pub fn roster(&self) -> &Roster {
        &self.roster
    }

    /// The values the running services offer, and the platform's.
    #[must_use]
    pub fn handles(&self) -> &Handles {
        &self.handles
    }

    /// The resource types the running services serve on the Resource Manager host, read from their
    /// routes.
    #[must_use]
    pub fn resource_types(&self) -> &ResourceTypes {
        &self.resource_types
    }

    /// Each running service's manifest, with the service's name, in build order. Each type a
    /// manifest names is served by that service's routes.
    #[must_use]
    pub fn manifests(&self) -> &[(&'static str, Manifest)] {
        &self.manifests
    }

    /// The handler of each stream listener that a running service declares, from the provider of
    /// that service. No other provider can serve the listener.
    #[must_use]
    pub fn stream_handlers(&self) -> &StreamHandlers {
        &self.streams
    }

    /// The providers of the running services, in build order.
    #[must_use]
    pub fn providers(&self) -> &[Box<dyn Provider>] {
        &self.providers
    }

    /// Splits into the providers, each with the name of the service it belongs to, in build
    /// order, and the roster.
    #[must_use]
    pub fn into_parts(self) -> (Vec<Started>, Roster) {
        (
            self.services.into_iter().zip(self.providers).collect(),
            self.roster,
        )
    }
}

/// A provider that started, with the name of the service it belongs to.
pub type Started = (&'static str, Box<dyn Provider>);

/// Every declared service.
#[derive(Debug)]
pub struct Registry {
    declarations: Vec<Declaration>,
    endpoints: Result<Vec<Endpoint>, RegistryError>,
}

/// A service the plan includes, and why.
struct Member {
    index: usize,
    reason: Reason,
    path: Vec<usize>,
}

/// Who offers a handle: a declaration by index, or the platform.
type Offerer = (Key, Option<usize>);

impl Registry {
    /// A registry of these declarations. Their order breaks ties when two services could be built
    /// in either order.
    #[must_use]
    pub fn new(declarations: Vec<Declaration>) -> Self {
        let endpoints = Self::declared_endpoints(&declarations);
        Self {
            declarations,
            endpoints,
        }
    }

    /// The names a person can give `--service`: every declared service that isn't core.
    #[must_use]
    pub fn selectable(&self) -> Vec<&'static str> {
        let mut names: Vec<&'static str> = self
            .declarations
            .iter()
            .filter(|declaration| !declaration.core)
            .map(|declaration| declaration.name)
            .collect();
        names.sort_unstable();
        names
    }

    /// The declared listeners, in reporting order, independently of service selection.
    ///
    /// # Errors
    ///
    /// Returns an error for an invalid or duplicate listener declaration. [`Self::start`]
    /// checks that the routes a provider builds use its declared hosts.
    pub fn endpoints(&self) -> Result<&[Endpoint], RegistryError> {
        self.endpoints.as_deref().map_err(Clone::clone)
    }

    fn declared_endpoints(declarations: &[Declaration]) -> Result<Vec<Endpoint>, RegistryError> {
        let mut endpoints: Vec<(&Declaration, Endpoint)> = Vec::new();
        for declaration in declarations {
            let service = declaration.name;
            for &endpoint in declaration.endpoints {
                let host = endpoint.host.name();
                if !endpoint.valid() {
                    return Err(RegistryError::new(format!(
                        "The service '{service}' declares an invalid listener for '{host}'."
                    )));
                }
                if let Some(scheme) = endpoint.protocol.invalid_scheme() {
                    return Err(RegistryError::new(format!(
                        "The service '{service}' declares the scheme '{scheme}' for '{host}'. Use a lowercase letter followed by lowercase letters and digits, and neither http nor https."
                    )));
                }
                if let Some((other, _)) = endpoints.iter().find(|(_, previous)| {
                    previous.host.name().eq_ignore_ascii_case(host)
                        || previous.port_option == endpoint.port_option
                        || previous.origin_option == endpoint.origin_option
                }) {
                    return Err(RegistryError::new(format!(
                        "The service '{service}' declares listener '{host}' with a name or option already declared by '{}'.",
                        other.name
                    )));
                }
                endpoints.push((declaration, endpoint));
            }
            if let Some(host) = declaration.hosts.iter().find(|host| host.is_dedicated()) {
                return Err(RegistryError::new(format!(
                    "The service '{service}' lists dedicated host '{}' with .hosts(). Declare its listener with .endpoints() instead.",
                    host.name()
                )));
            }
        }
        let mut endpoints: Vec<Endpoint> = endpoints
            .into_iter()
            .map(|(_, endpoint)| endpoint)
            .collect();
        endpoints.sort_unstable_by_key(|endpoint| {
            (
                Host::ALL
                    .iter()
                    .position(|host| *host == endpoint.host)
                    .unwrap_or(Host::ALL.len()),
                endpoint.host.name(),
            )
        });
        Ok(endpoints)
    }

    /// Starts the services named in `selection`, the core services, and what they need, or every
    /// service when `selection` is empty, in an order that builds each after what it needs and
    /// after each present service it integrates with. `platform` holds the values the platform
    /// itself supplies, to which the registry adds [`MANIFESTS`].
    ///
    /// # Errors
    ///
    /// Returns an error before building anything when a listener declaration is invalid, a
    /// service name is unknown, a needed handle has no offerer, two services offer one handle or
    /// one name, or the order has a cycle, and after building when a service fails, offers other
    /// than it declared, declares a stream listener without a handler, serves a route on a stream
    /// listener, serves a route another service serves, serves a Resource Manager resource type
    /// that another service serves, with any method, on a resource or the collection, at any scope
    /// ([`ResourceTypes::new`]), or declares a [`Manifest`] that lists a type none of its routes
    /// serves or a default resource whose type it doesn't list or none of its routes writes with
    /// `PUT` in a resource group.
    pub fn start(
        mut self,
        selection: &[&str],
        platform: Handles,
    ) -> Result<Running, RegistryError> {
        self.endpoints()?;
        let published = Manifests::default();
        let platform = platform.with(&MANIFESTS, published.clone());
        let offerers = self.offerers(&platform)?;
        let members = self.members(selection, &offerers)?;
        let order = self.order(&members, &offerers)?;
        let roster = self.roster(&members, &order, &offerers);
        let mut builds: Vec<Option<Build>> = self
            .declarations
            .iter_mut()
            .map(|declaration| declaration.build.take())
            .collect();
        let mut handles = platform;
        let mut providers = Vec::new();
        let mut streams = StreamHandlers::new();
        let mut services = Vec::new();
        let mut routes: Vec<(&'static str, Vec<Route>)> = Vec::new();
        let mut manifests = Vec::new();
        for &index in &order {
            let declaration = &self.declarations[index];
            if let Some(manifest) = declaration.manifest {
                manifests.push((declaration.name, manifest));
            }
            let construct = builds[index].take().ok_or_else(|| {
                RegistryError::new(format!(
                    "The service '{}' was built twice.",
                    declaration.name
                ))
            })?;
            let built = construct(&handles).map_err(|problem| {
                RegistryError::new(format!(
                    "The service '{}' can't start: {problem}",
                    declaration.name
                ))
            })?;
            offer(declaration, built.offers, &mut handles)?;
            streams.extend(stream_handlers(declaration, built.provider.as_deref())?);
            if let Some(provider) = built.provider {
                let served = provider.routes();
                if let Some(route) = served
                    .iter()
                    .find(|route| !declaration.served_hosts().any(|host| host == route.host))
                {
                    let remedy = if route.host.is_dedicated() {
                        "Use a host this service declares, or declare a listener with an unused host name."
                    } else {
                        "Add the host to .hosts() so the server can report when the service isn't running."
                    };
                    return Err(RegistryError::new(format!(
                        "The service '{}' serves the route {} {} on the {} host, which it doesn't declare. {remedy}",
                        declaration.name,
                        route.method,
                        route.path,
                        route.host.name()
                    )));
                }
                routes.push((declaration.name, served));
                providers.push(provider);
                services.push(declaration.name);
            }
        }
        check_routes(&routes)?;
        let resource_types = ResourceTypes::new(&routes)?;
        for &index in &order {
            let declaration = &self.declarations[index];
            let served = resource_types.in_groups(declaration.name);
            if let Some(missing) = declaration.resource_types.iter().find(|declared| {
                !served
                    .iter()
                    .any(|kind| kind.eq_ignore_ascii_case(declared))
            }) {
                return Err(RegistryError::new(format!(
                    "The service '{}' lists the resource type '{missing}' with .resource_types(), but doesn't serve it as a top-level type in a resource group. List only the top-level types its routes serve.",
                    declaration.name
                )));
            }
        }
        manifest::check(&manifests, &resource_types)?;
        published.publish(&manifests, &resource_types, &routes, &providers);
        Ok(Running {
            providers,
            services,
            roster,
            handles,
            resource_types,
            manifests,
            streams,
        })
    }

    /// Every handle's offerer, checking that names and handles are unique.
    fn offerers(
        &self,
        platform: &Handles,
    ) -> Result<BTreeMap<&'static str, Offerer>, RegistryError> {
        let mut names: Vec<&'static str> = Vec::new();
        let mut offerers: BTreeMap<&'static str, Offerer> = BTreeMap::new();
        for (&name, (type_id, _)) in &platform.values {
            let key = Key {
                name,
                type_id: *type_id,
                type_name: "a type the platform supplies",
            };
            offerers.insert(name, (key, None));
        }
        for (index, declaration) in self.declarations.iter().enumerate() {
            if names.contains(&declaration.name) {
                return Err(RegistryError::new(format!(
                    "Two services are named '{}'. Each service needs its own name.",
                    declaration.name
                )));
            }
            names.push(declaration.name);
            for key in &declaration.offers {
                if let Some((_, earlier)) = offerers.get(key.name) {
                    let first =
                        earlier.map_or("the platform", |earlier| self.declarations[earlier].name);
                    return Err(RegistryError::new(format!(
                        "The services '{first}' and '{}' both offer the handle '{}'. A handle has one offerer, so rename one of them.",
                        declaration.name, key.name
                    )));
                }
                offerers.insert(key.name, (*key, Some(index)));
            }
        }
        Ok(offerers)
    }

    /// The services to start, each with why, resolving the selection and every hard dependency.
    fn members(
        &self,
        selection: &[&str],
        offerers: &BTreeMap<&'static str, Offerer>,
    ) -> Result<Vec<Member>, RegistryError> {
        let mut asked = Vec::new();
        for name in selection {
            let index = self
                .declarations
                .iter()
                .position(|declaration| declaration.name == *name && !declaration.core)
                .ok_or_else(|| {
                    RegistryError::new(format!(
                        "Unknown service '{name}'. The services you can start are {}. Choose one with --service <name>.",
                        self.selectable().join(", ")
                    ))
                })?;
            asked.push(index);
        }
        let mut members: Vec<Member> = Vec::new();
        let roots = self
            .declarations
            .iter()
            .enumerate()
            .filter_map(|(index, declaration)| {
                if declaration.core {
                    Some((index, Reason::Core))
                } else if selection.is_empty() || asked.contains(&index) {
                    Some((index, Reason::Asked))
                } else {
                    None
                }
            });
        for (index, reason) in roots {
            let path = if reason == Reason::Core {
                Vec::new()
            } else {
                vec![index]
            };
            members.push(Member {
                index,
                reason,
                path,
            });
        }
        let mut next = 0;
        while next < members.len() {
            let (index, path) = (members[next].index, members[next].path.clone());
            next += 1;
            let declaration = &self.declarations[index];
            for key in &declaration.integrates {
                if let Some((offered, _)) = offerers.get(key.name) {
                    check_type(declaration, key, offered)?;
                }
            }
            for key in &declaration.needs {
                let Some((offered, owner)) = offerers.get(key.name) else {
                    return Err(RegistryError::new(format!(
                        "The service '{}' needs the handle '{}', and no service offers it. Add the service that offers it, or remove the need.",
                        declaration.name, key.name
                    )));
                };
                check_type(declaration, key, offered)?;
                let Some(owner) = *owner else { continue };
                if members.iter().all(|member| member.index != owner) {
                    let mut path = path.clone();
                    path.push(owner);
                    members.push(Member {
                        index: owner,
                        reason: Reason::Dependency,
                        path,
                    });
                }
            }
        }
        Ok(members)
    }

    /// The build order: after what each needs and after each present service it integrates with.
    fn order(
        &self,
        members: &[Member],
        offerers: &BTreeMap<&'static str, Offerer>,
    ) -> Result<Vec<usize>, RegistryError> {
        let present: Vec<usize> = members.iter().map(|member| member.index).collect();
        // `after[index]` holds the services that must be built before `index`.
        let mut after: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for &index in &present {
            let declaration = &self.declarations[index];
            let earlier = declaration
                .needs
                .iter()
                .chain(&declaration.integrates)
                .filter_map(|key| offerers.get(key.name).and_then(|(_, offerer)| *offerer))
                .filter(|offerer| present.contains(offerer) && *offerer != index)
                .collect();
            after.insert(index, earlier);
        }
        let mut order = Vec::new();
        let mut waiting: Vec<usize> = present;
        waiting.sort_unstable();
        while !waiting.is_empty() {
            let ready = waiting
                .iter()
                .position(|index| after[index].iter().all(|earlier| order.contains(earlier)));
            match ready {
                Some(position) => order.push(waiting.remove(position)),
                None => return Err(self.cycle(&waiting, &after)),
            }
        }
        Ok(order)
    }

    /// Names the services in a cycle, leaving out the ones that merely wait on it.
    fn cycle(&self, waiting: &[usize], after: &BTreeMap<usize, Vec<usize>>) -> RegistryError {
        let mut inside: Vec<usize> = waiting.to_vec();
        loop {
            let before = inside.len();
            let kept: Vec<usize> = inside
                .iter()
                .copied()
                .filter(|index| {
                    inside
                        .iter()
                        .any(|other| *other != *index && after[other].contains(index))
                        || after[index].contains(index)
                })
                .collect();
            inside = kept;
            if inside.len() == before {
                break;
            }
        }
        let names: Vec<&str> = inside
            .iter()
            .map(|index| self.declarations[*index].name)
            .collect();
        RegistryError::new(format!(
            "These services depend on each other in a cycle: {}. Break the cycle by making one of the dependencies optional or by moving what they share into a third service.",
            names.join(", ")
        ))
    }

    fn roster(
        &self,
        members: &[Member],
        order: &[usize],
        offerers: &BTreeMap<&'static str, Offerer>,
    ) -> Roster {
        let name = |index: usize| self.declarations[index].name;
        let running: Vec<RunningService> = order
            .iter()
            .filter_map(|index| members.iter().find(|member| member.index == *index))
            .map(|member| {
                let declaration = &self.declarations[member.index];
                RunningService {
                    name: declaration.name,
                    summary: declaration.summary,
                    reason: member.reason,
                    path: member.path.iter().map(|index| name(*index)).collect(),
                    hosts: declaration.served_hosts().collect(),
                }
            })
            .collect();
        let integrations = order
            .iter()
            .flat_map(|index| {
                let declaration = &self.declarations[*index];
                declaration.integrates.iter().map(move |key| Integration {
                    consumer: declaration.name,
                    handle: key.name,
                    provider: offerers
                        .get(key.name)
                        .and_then(|(_, offerer)| *offerer)
                        .filter(|offerer| order.contains(offerer))
                        .map(name),
                })
            })
            .collect();
        let not_started = self
            .declarations
            .iter()
            .enumerate()
            .filter(|(index, _)| !order.contains(index))
            .map(|(_, declaration)| NotStarted {
                name: declaration.name,
                hosts: declaration.served_hosts().collect(),
                management: declaration.management,
                manifest: declaration.manifest,
                resource_types: declaration.resource_types,
            })
            .collect();
        let mut listings: Vec<Listing> = self
            .declarations
            .iter()
            .enumerate()
            .map(|(index, declaration)| Listing {
                name: declaration.name,
                title: declaration.title.unwrap_or(declaration.name),
                category: declaration.category,
                summary: declaration.summary,
                running: order.contains(&index),
            })
            .collect();
        listings.sort_by_cached_key(|listing| (listing.category, listing.title.to_lowercase()));
        Roster {
            running,
            integrations,
            not_started,
            listings,
        }
    }
}

/// Refuses a handle that is offered as one type and asked for as another.
fn check_type(consumer: &Declaration, asked: &Key, offered: &Key) -> Result<(), RegistryError> {
    if asked.type_id == offered.type_id {
        return Ok(());
    }
    Err(RegistryError::new(format!(
        "The service '{}' asks for the handle '{}' as {}, and it is offered as {}.",
        consumer.name, asked.name, asked.type_name, offered.type_name
    )))
}

/// Checks that a service offered exactly the handles it declared, and stores them.
fn offer(
    declaration: &Declaration,
    offered: Vec<(Key, Erased)>,
    handles: &mut Handles,
) -> Result<(), RegistryError> {
    let wrong = |problem: String| {
        RegistryError::new(format!("The service '{}' {problem}", declaration.name))
    };
    for key in &declaration.offers {
        if offered.iter().all(|(offer, _)| offer.name != key.name) {
            return Err(wrong(format!(
                "declares the handle '{}' but its build didn't offer it.",
                key.name
            )));
        }
    }
    for (key, value) in offered {
        if declaration
            .offers
            .iter()
            .all(|declared| declared.name != key.name)
        {
            return Err(wrong(format!(
                "offered the handle '{}' without declaring it.",
                key.name
            )));
        }
        handles.insert(key, value);
    }
    Ok(())
}

/// The handler of every stream listener the service declares. Each must have one, and no routes,
/// because the server gives its connections to the handler and never reads a request from them.
fn stream_handlers(
    declaration: &Declaration,
    provider: Option<&dyn Provider>,
) -> Result<StreamHandlers, RegistryError> {
    let mut handlers = StreamHandlers::new();
    let streams = declaration
        .endpoints
        .iter()
        .filter(|endpoint| matches!(endpoint.protocol, Protocol::Stream { .. }));
    for Endpoint { host, .. } in streams {
        let name = host.name();
        let Some(handler) = provider.and_then(|provider| provider.stream_handler(*host)) else {
            return Err(RegistryError::new(format!(
                "The service '{}' declares the stream listener '{name}' without a handler. Return one from its provider's stream_handler().",
                declaration.name
            )));
        };
        let routes = provider.map(Provider::routes).unwrap_or_default();
        if let Some(route) = routes.iter().find(|route| route.host == *host) {
            return Err(RegistryError::new(format!(
                "The service '{}' serves the route {} {} on the stream listener '{name}', which doesn't speak HTTP. Serve it on another host.",
                declaration.name, route.method, route.path
            )));
        }
        handlers.push((*host, handler));
    }
    Ok(handlers)
}

/// Refuses two services that serve a request on one host with the same method.
fn check_routes(services: &[(&'static str, Vec<Route>)]) -> Result<(), RegistryError> {
    for (position, (first, first_routes)) in services.iter().enumerate() {
        for (second, second_routes) in &services[position + 1..] {
            for a in first_routes {
                for b in second_routes {
                    if a.host == b.host
                        && a.method == b.method
                        && templates_overlap(
                            a.path,
                            b.path,
                            matches!(a.host, Host::ResourceManager),
                        )
                    {
                        return Err(RegistryError::new(format!(
                            "The services '{first}' and '{second}' both serve {} {} on the {} host ('{first}' serves {}, '{second}' serves {}). Change one of the routes so no request matches both.",
                            a.method,
                            a.path,
                            a.host.name(),
                            a.path,
                            b.path
                        )));
                    }
                }
            }
        }
    }
    Ok(())
}

/// Whether some path matches both templates.
fn templates_overlap(first: &str, second: &str, any_case: bool) -> bool {
    let (first, second): (Vec<&str>, Vec<&str>) =
        (first.split('/').collect(), second.split('/').collect());
    let is_capture = |segment: &str| segment.starts_with('{') && segment.ends_with('}');
    // The router refuses an empty segment for a capture, so a capture overlaps only a literal that
    // isn't empty: /a/ and /a/{x} share no request.
    first.len() == second.len()
        && first
            .iter()
            .zip(&second)
            .all(|(a, b)| match (is_capture(a), is_capture(b)) {
                (true, true) => true,
                (true, false) => !b.is_empty(),
                (false, true) => !a.is_empty(),
                (false, false) => crate::literal_matches(a, b, any_case),
            })
}
