//! The `azure-double` command-line entry point.

use std::process::ExitCode;
use std::sync::Arc;

use azure_double_ambient::{Randomness, ServiceClock};
use azure_double_devops::DevOps;
use azure_double_directory::{Directory, Management};
use azure_double_provider::Provider;

/// The providers this build serves. Adding a provider adds one entry here.
///
/// `Management` serves the management operations of the one tenant store, `directory`. A provider
/// that issues or checks anything with a lifetime takes a clone of `clock`, the instance's one
/// service clock, such as `Box::new(Issuer::with_clock(clock.clone()))`. None in this build does
/// yet; the built-in fault rules and `azure-double time` already share it.
fn providers(_clock: &ServiceClock) -> Vec<Box<dyn Provider>> {
    let directory = Arc::new(Directory::new());
    vec![
        Box::new(Management::new(directory)),
        Box::new(DevOps::new(Randomness::new())),
    ]
}

fn main() -> ExitCode {
    let clock = ServiceClock::new();
    let providers = providers(&clock);
    azure_double::run(clock, providers)
}
