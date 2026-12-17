//! The `azure-double` command-line entry point.

use std::process::ExitCode;
use std::sync::Arc;

use azure_double::Faults;
use azure_double_ambient::{Randomness, ServiceClock};
use azure_double_devops::DevOps;
use azure_double_directory::{Directory, Management};
use azure_double_entra::Entra;
use azure_double_keyvault::KeyVault;
use azure_double_provider::Provider;

mod arm;
mod bearer;
mod graph;

/// The providers this build serves. Adding a provider adds one entry here.
///
/// `Management` serves the management operations of the one tenant store, `directory`.
/// Every provider that reads the Microsoft Entra directory, such as Microsoft Graph and the
/// sign-in authority, gets a clone of the same `directory`, so they all see one tenant store.
/// A provider that issues or checks anything with a lifetime takes a clone of `clock`, the
/// instance's one service clock. The DevOps provider uses it for commit and comment timestamps.
fn providers(clock: &ServiceClock) -> Vec<Box<dyn Provider>> {
    let directory = Arc::new(Directory::new());
    let faults = Faults::with_service_clock(clock.clone(), Randomness::new());
    let key_vault = KeyVault::with_clock(Arc::clone(&directory), clock.clone());
    vec![
        Box::new(arm::ResourceManager::new(
            Arc::clone(&directory),
            clock.clone(),
            key_vault.vaults(),
        )),
        Box::new(Entra::with_clock(Arc::clone(&directory), clock.clone())),
        Box::new(Management::new(Arc::clone(&directory))),
        Box::new(graph::Graph::with_clock(
            Arc::clone(&directory),
            clock.clone(),
        )),
        Box::new(key_vault),
        Box::new(faults),
        Box::new(DevOps::with_clock(Randomness::new(), clock.clone())),
    ]
}

fn main() -> ExitCode {
    let clock = ServiceClock::new();
    let providers = providers(&clock);
    azure_double::run(clock, providers)
}
