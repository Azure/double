//! Assembles what one instance serves: the services the registry starts, and the parts every
//! instance has: the service clock and feature flag management operations, the request log,
//! and the registry's own report.

use std::sync::Arc;

use azure_double_ambient::{ServiceClock, Space};
use azure_double_arm::RESOURCE_GROUPS;
use azure_double_directory::{DIRECTORY, Directory};
use azure_double_flags::{FEATURE_FLAGS, Flags};
use azure_double_monitor::{CAPTURE, Capture};
use azure_double_provider::registry::{
    Built, CLOCK, Category, Declaration, Handle, Handles, Registry, SHOW_SECRETS, SPACE,
};
use azure_double_provider::resources::{RESOURCES, Resources};
use azure_double_provider::{ADMISSION, Provider, Standard};

use crate::flags::FeatureFlags;
use crate::management::{Catalog, LISTENERS, Listeners};
use crate::requests::Requests;
use crate::server::Services as Core;
use crate::service::Services;
use crate::time::Time;

/// Marks a command that answers requests.
///
/// Present among the platform's handles when the command builds the services to answer requests
/// on their listeners, as `start` does. Commands that only read what the services declare, such as
/// `--version`, `--help`, and `certificate`, leave it out, so a service applies a setting that
/// matters only to the requests it answers, such as Graph's seed, only when it will answer them.
pub const LISTENING: Handle<()> = Handle::new("platform.listening");

/// What a running instance serves.
pub(crate) struct Assembly {
    /// Every provider, in the order their operations list.
    pub(crate) providers: Vec<Arc<dyn Provider>>,
    pub(crate) catalog: Catalog,
    /// The core services every request reaches.
    pub(crate) services: Core,
    /// The tenant store, when a service that starts keeps one.
    pub(crate) directory: Option<Arc<Directory>>,
}

/// The declaration of the service clock, which every instance starts. It is core, so no selection
/// leaves it out, and it offers [`CLOCK`] to the services that need it.
pub(crate) fn clock() -> Declaration {
    Declaration::new("clock", "The instance's one service clock.", |_| {
        Ok(Built::new().offer(&CLOCK, ServiceClock::new()))
    })
    .listed("Service clock", Category::Other)
    .core()
    .offers(&CLOCK)
}

impl Assembly {
    /// Starts the services `selection` names, or every service when it's empty, and assembles
    /// what they serve with the parts every instance has. Nothing listens yet. `listening` says
    /// whether the command goes on to answer requests on their listeners, and offers
    /// [`LISTENING`] when it does. The services read where the environment is from `space`, and
    /// whether errors show secrets from `show_secrets`.
    ///
    /// # Errors
    ///
    /// Returns a message that says why the services can't start, or why their management
    /// operations can't be served.
    pub(crate) fn new(
        registry: Registry,
        selection: &[&str],
        listening: bool,
        space: Space,
        show_secrets: bool,
    ) -> Result<Self, String> {
        let endpoints = registry.endpoints().map_err(|error| error.to_string())?;
        let listeners = Listeners::declared(endpoints);
        let requests = Arc::new(Requests::default().with_listeners(listeners.clone()));
        let capture: Arc<dyn Capture> = Arc::clone(&requests) as Arc<dyn Capture>;
        let flags = Flags::new();
        let resources = Resources::default();
        let platform = Handles::new()
            .with(&CAPTURE, capture)
            .with(&FEATURE_FLAGS, flags.clone())
            .with(&LISTENERS, listeners.clone())
            .with(&RESOURCES, resources.clone())
            .with(&SHOW_SECRETS, show_secrets)
            .with(&SPACE, space);
        let platform = if listening {
            platform.with(&LISTENING, ())
        } else {
            platform
        };
        let running = registry
            .start(selection, platform)
            .map_err(|error| error.to_string())?;
        let clock = running
            .handles()
            .get(&CLOCK)
            .ok_or("Azure Double's service clock didn't start.")?;
        let directory = running.handles().get(&DIRECTORY);
        let admission = running.handles().get(&ADMISSION);
        let streams = running.stream_handlers().clone();
        let resource_groups = running.handles().get(&RESOURCE_GROUPS);
        let resource_types = running.resource_types().clone();
        let (started, roster) = running.into_parts();
        let (service_names, started): (Vec<&'static str>, Vec<_>) = started.into_iter().unzip();
        let providers: Vec<Arc<dyn Provider>> = started
            .into_iter()
            .map(Arc::from)
            .chain([
                Arc::new(Time::new(clock.clone())) as Arc<dyn Provider>,
                Arc::new(FeatureFlags::new(flags)) as Arc<dyn Provider>,
                Arc::clone(&requests) as Arc<dyn Provider>,
                Arc::new(Services::new(
                    roster.clone(),
                    resource_types,
                    resources.clone(),
                    directory.clone(),
                    resource_groups,
                )) as Arc<dyn Provider>,
            ])
            .collect();
        let catalog = Catalog::new(&providers)?
            .with_roster(roster)
            .with_listeners(listeners);
        let services = Core {
            service_clock: clock,
            requests,
            authorizer: Arc::new(Standard),
            resources,
            admission,
            streams,
            service_names,
        };
        Ok(Self {
            providers,
            catalog,
            services,
            directory,
        })
    }
}

#[cfg(test)]
mod tests {
    use azure_double_ambient::Space;
    use azure_double_flags::{FEATURE_FLAGS, Flags, TEST};
    use azure_double_provider::http::Method;
    use azure_double_provider::{
        Call, Field, Kind, Manage, ManagementError, Operation, Origins, Output, Provider, Record,
        Reply, Response, Route,
    };
    use serde_json::{Map, Value};

    use super::{Assembly, Built, Declaration, Registry, clock};
    use crate::management::{Catalog, Lookup};

    const READ_FLAG: &str = "/test-provider/flag";

    struct FlagReader(Flags);

    impl Provider for FlagReader {
        fn routes(&self) -> Vec<Route> {
            Vec::new()
        }

        fn handle(&self, _: &Call<'_>) -> Response {
            unreachable!("the test provider only serves a management operation")
        }

        fn management(&self) -> Vec<Operation> {
            vec![Operation {
                id: "test-provider-flag",
                summary: "Read the test flag from the provider's handle.",
                noun: "test-provider",
                verb: "flag",
                method: Method::GET,
                path: READ_FLAG,
                input: &[],
                output: Output::Item(&[Field {
                    name: "on",
                    kind: Kind::Boolean,
                    required: true,
                    summary: "Whether the test flag is on.",
                }]),
            }]
        }

        fn manage(&self, _: &Manage<'_>) -> Result<Reply, ManagementError> {
            Ok(Reply::Item(Record {
                fields: Map::from_iter([("on".to_owned(), Value::from(self.0.is_on("test")))]),
                version: None,
            }))
        }
    }

    fn flag_value(
        catalog: &Catalog,
        method: &Method,
        path: &str,
        mut input: Map<String, Value>,
    ) -> bool {
        let router = catalog.router().expect("the router takes every path");
        let Lookup::Operation { entry, captured } = catalog.find(&router, method, path) else {
            panic!("the assembly serves {method} {path}");
        };
        input.extend(
            captured
                .into_iter()
                .map(|(name, value)| (name.to_owned(), Value::from(value))),
        );
        let reply = entry
            .provider
            .manage(&Manage {
                operation: entry.operation.id,
                input: &input,
                if_match: None,
                origins: &Origins::default(),
            })
            .unwrap_or_else(|error| panic!("{method} {path} succeeds: {error:?}"));
        let Reply::Item(record) = reply else {
            panic!("{method} {path} returns one item");
        };
        record.fields["on"].as_bool().expect("a Boolean flag value")
    }

    #[test]
    fn a_provider_reads_feature_flag_changes_made_by_management() {
        let provider = Declaration::new("test-provider", "Reads the test flag.", |handles| {
            Ok(Built::new().provider(Box::new(FlagReader(handles.require(&FEATURE_FLAGS)?))))
        })
        .needs(&FEATURE_FLAGS);
        let assembly = Assembly::new(
            Registry::new(vec![clock(), provider]),
            &[],
            false,
            Space::default(),
            false,
        )
        .unwrap_or_else(|error| panic!("the test provider starts with FEATURE_FLAGS: {error}"));
        let catalog = &assembly.catalog;

        assert!(!flag_value(catalog, &Method::GET, READ_FLAG, Map::new()));
        assert!(flag_value(
            catalog,
            &Method::PUT,
            &format!("/flags/{TEST}"),
            Map::from_iter([("on".to_owned(), Value::Bool(true))]),
        ));
        assert!(
            flag_value(catalog, &Method::GET, READ_FLAG, Map::new()),
            "the running provider sees the management write"
        );
    }
}
