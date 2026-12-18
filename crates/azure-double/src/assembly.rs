//! Assembles what one instance serves: the services the registry starts, and the parts every
//! instance has: the service clock and feature flag management operations, the request log,
//! and the registry's own report.

use std::sync::Arc;

use azure_double_ambient::ServiceClock;
use azure_double_flags::{FEATURE_FLAGS, Flags};
use azure_double_monitor::{CAPTURE, Capture};
use azure_double_provider::registry::{Built, CLOCK, Declaration, Handles, Registry};
use azure_double_provider::{Provider, Standard};

use crate::flags::FeatureFlags;
use crate::management::Catalog;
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
        let flags = Flags::new();
        let platform = Handles::new()
            .with(&CAPTURE, capture)
            .with(&FEATURE_FLAGS, flags.clone());
        let running = registry
            .start(selection, platform)
            .map_err(|error| error.to_string())?;
        let clock = running
            .handles()
            .get(&CLOCK)
            .ok_or("Azure Double's service clock didn't start.")?;
        let (started, roster) = running.into_parts();
        let providers: Vec<Arc<dyn Provider>> = started
            .into_iter()
            .map(Arc::from)
            .chain([
                Arc::new(Time::new(clock.clone())) as Arc<dyn Provider>,
                Arc::new(FeatureFlags::new(flags)) as Arc<dyn Provider>,
                Arc::clone(&requests) as Arc<dyn Provider>,
                Arc::new(Services::new(roster.clone())) as Arc<dyn Provider>,
            ])
            .collect();
        let catalog = Catalog::new(&providers)?.with_roster(roster);
        let services = Core {
            service_clock: clock,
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
