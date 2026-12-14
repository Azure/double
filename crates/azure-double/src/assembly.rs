//! Assembles what one instance serves: the services the registry starts, and the parts every
//! instance has, which are the service clock's management operations, the fault rules, the request
//! log, the registry's own report, and the host names.

use std::sync::Arc;

use azure_double_ambient::ServiceClock;
use azure_double_monitor::{CAPTURE, Capture};
use azure_double_provider::registry::{Built, CLOCK, Declaration, Handles, Registry};
use azure_double_provider::{Provider, Standard};

use crate::faults::Faults;
use crate::management::Catalog;
use crate::names::HostNames;
use crate::requests::Requests;
use crate::server::Services as Core;
use crate::service::Services;
use crate::time::Time;

/// What a running instance serves.
pub(crate) struct Assembly {
    /// Every provider, in the order their operations list.
    pub(crate) providers: Vec<Arc<dyn Provider>>,
    pub(crate) catalog: Catalog,
    /// The core services every request reaches.
    pub(crate) services: Core,
}

/// The declaration of the service clock, which every instance starts. It is core, so no selection
/// leaves it out, and it offers [`CLOCK`] to the services that need it.
pub(crate) fn clock() -> Declaration {
    Declaration::new("clock", "The instance's one service clock.", |_| {
        Ok(Built::new().offer(&CLOCK, ServiceClock::new()))
    })
    .core()
    .offers(&CLOCK)
}

impl Assembly {
    /// Starts the services `selection` names, or every service when it's empty, and assembles
    /// what they serve with the parts every instance has. Nothing listens yet.
    ///
    /// # Errors
    ///
    /// Returns a message that says why the services can't start, or why their management
    /// operations can't be served.
    pub(crate) fn new(registry: Registry, selection: &[&str]) -> Result<Self, String> {
        let requests = Arc::new(Requests::default());
        let capture: Arc<dyn Capture> = Arc::clone(&requests) as Arc<dyn Capture>;
        let platform = Handles::new().with(&CAPTURE, capture);
        let running = registry
            .start(selection, platform)
            .map_err(|error| error.to_string())?;
        let clock = running
            .handles()
            .get(&CLOCK)
            .ok_or("Azure Double's service clock didn't start.")?;
        let (started, roster) = running.into_parts();
        let faults = Arc::new(Faults::new(clock.clone()));
        // The service clock, fault rules, and the request log are part of every instance, and
        // their operations list after the services'. So does the registry's report. Host names
        // ask every other provider for its names, and list last.
        let mut providers: Vec<Arc<dyn Provider>> = started
            .into_iter()
            .map(Arc::from)
            .chain([
                Arc::new(Time::new(clock)) as Arc<dyn Provider>,
                Arc::clone(&faults) as Arc<dyn Provider>,
                Arc::clone(&requests) as Arc<dyn Provider>,
                Arc::new(Services::new(roster.clone())) as Arc<dyn Provider>,
            ])
            .collect();
        let names = HostNames::new(providers.clone());
        providers.push(Arc::new(names));
        let catalog = Catalog::new(&providers)?.with_roster(roster);
        let services = Core {
            faults,
            requests,
            authorizer: Arc::new(Standard),
        };
        Ok(Self {
            providers,
            catalog,
            services,
        })
    }
}
